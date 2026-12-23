//! Summary statistics of the backtest, per rule, from the monthly holding returns.
//!
//! Excess return e_m = r_m − rf_m. Annualised mean 12 ē, volatility √12 s(e), Sharpe ratio their
//! quotient. CVaR_0.95 of the monthly losses −r (`finance::risk::cvar`). Maximum drawdown of the wealth
//! Π(1 + r_m). Turnover in month m: ½ Σ_i |w_i(m) − d_i(m − 1)|, d the drifted weights of the
//! month before (the first month counts from cash, so it is excluded from the mean). The net mean
//! charges C = 10 basis points per dollar traded on both sides: 12 · 2 · turnover · C a year.
//!
//! `diff` gives the annualised mean of e_a − e_b with its Newey–West t statistic (Bartlett kernel,
//! L = 6 lags; Newey and West 1987).
//!
//! `sharpe` tests SR_a = SR_b by the HAC delta method of Ledoit and Wolf (2008, §3.1): with
//! v_t = (e_a, e_b, e_a², e_b²) and SR = μ/√(γ − μ²), the difference has standard error
//! √(∇fᵀ Ψ ∇f / T), Ψ the Bartlett HAC covariance of v_t (L = 6).
//!
//! `spa` is the test of superior predictive ability of Hansen (2005): H0 says no rule of a family
//! beats a benchmark in mean monthly net excess return. Statistic max(0, max_k √T d̄_k/ω_k); the
//! consistent p-value recentres each d̄_k at 0 unless d̄_k < −ω_k √(2 ln ln T / T), and resamples the
//! `romano_wolf` adjusts one-sided net-return tests against cvar by stepdown max-t, using the same
//! joint stationary bootstrap. Property rows average each month's family diagnostics; stage 2 JSON
//! has default-empty property fields and remains reportable.
//!
//! differences by the stationary bootstrap of Politis and Romano (1994), mean block 6 months,
//! B = 10 000 draws, fixed seed. Net returns charge C on the dollars traded each month (the first
//! month, bought from cash, is not charged for any rule).

use crate::bt::{Hold, Month, RULES};
use base::rng::Rng;
use finance::risk::cvar;
use std::collections::{BTreeMap, HashMap};

const C: f64 = 0.001;

/// One rule's row: months, annual mean excess, volatility, Sharpe, monthly CVaR, maximum drawdown,
/// final wealth, mean turnover and holdings; for MILPs the counts of optimal, limit and fallback
/// solves, the largest gap, |CVaR replay − objective| and violation, and the mean seconds.
#[derive(Debug)]
pub struct Row {
    pub rule: String,
    pub n: usize,
    pub mu: f64,
    pub vol: f64,
    pub sr: f64,
    pub cvar: f64,
    pub mdd: f64,
    pub wealth: f64,
    pub turn: f64,
    pub names: f64,
    pub opt: usize,
    pub lim: usize,
    pub none: usize,
    pub gap: f64,
    pub rep: f64,
    pub viol: f64,
    pub secs: f64,
}

fn hold<'a>(m: &'a Month, rule: &str) -> &'a Hold {
    m.h.iter().find(|h| h.rule == rule).unwrap_or_else(|| panic!("rule {rule} missing in {}", m.ym))
}

fn excess(ms: &[Month], rule: &str) -> Vec<f64> {
    ms.iter().map(|m| hold(m, rule).ret - m.rf).collect()
}

/// Dollars traded in each month, Σ_i |w_i(m) − d_i(m − 1)|; 0 in the first month.
fn traded(ms: &[Month], rule: &str) -> Vec<f64> {
    let mut v = vec![0.0];
    v.extend(ms.windows(2).map(|p| {
        let d: HashMap<u32, f64> = hold(&p[0], rule).d.iter().copied().collect();
        let a: HashMap<u32, f64> = hold(&p[1], rule).w.iter().copied().collect();
        let k: std::collections::HashSet<u32> = d.keys().chain(a.keys()).copied().collect();
        k.iter().map(|i| (a.get(i).unwrap_or(&0.0) - d.get(i).unwrap_or(&0.0)).abs()).sum::<f64>()
    }));
    v.truncate(ms.len());
    v
}

/// Monthly excess return net of C per dollar traded.
pub fn net(ms: &[Month], rule: &str) -> Vec<f64> {
    excess(ms, rule).iter().zip(traded(ms, rule)).map(|(e, t)| e - C * t).collect()
}

/// The Bartlett HAC covariance (L = 6) of the series a and b.
fn hac(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len();
    let (ma, mb) = (a.iter().sum::<f64>() / n as f64, b.iter().sum::<f64>() / n as f64);
    let g = |k: usize| {
        (k..n).map(|t| (a[t] - ma) * (b[t - k] - mb) + (a[t - k] - ma) * (b[t] - mb)).sum::<f64>() / (2 * n) as f64
    };
    let l = 6;
    g(0) + 2.0 * (1..=l.min(n - 1)).map(|k| (1.0 - k as f64 / (l + 1) as f64) * g(k)).sum::<f64>()
}

/// Annualised SR_a − SR_b and its Ledoit–Wolf HAC t statistic.
pub fn sharpe(ms: &[Month], a: &str, b: &str) -> (f64, f64) {
    let (x, y) = (excess(ms, a), excess(ms, b));
    let n = x.len() as f64;
    let v = [x.iter().map(|r| r * r).collect::<Vec<_>>(), y.iter().map(|r| r * r).collect(), x, y];
    let m: Vec<f64> = v.iter().map(|s| s.iter().sum::<f64>() / n).collect();
    // m = (γ_a, γ_b, μ_a, μ_b)
    let (sa, sb) = (m[0] - m[2] * m[2], m[1] - m[3] * m[3]);
    let d = m[2] / sa.sqrt() - m[3] / sb.sqrt();
    if d == 0.0 {
        return (0.0, 0.0);
    }
    let gr = [-m[2] / (2.0 * sa.powf(1.5)), m[3] / (2.0 * sb.powf(1.5)), m[0] / sa.powf(1.5), -m[1] / sb.powf(1.5)];
    let var: f64 =
        (0..4).flat_map(|i| (0..4).map(move |j| (i, j))).map(|(i, j)| gr[i] * gr[j] * hac(&v[i], &v[j])).sum();
    (12f64.sqrt() * d, d / (var / n).sqrt())
}

/// Tracking error and information ratio of a rule against vw, annualised.
pub fn active(ms: &[Month], rule: &str) -> (f64, f64) {
    let a: Vec<f64> = ms.iter().map(|m| hold(m, rule).ret - hold(m, "vw").ret).collect();
    let n = a.len() as f64;
    let mu = a.iter().sum::<f64>() / n;
    let te = 12f64.sqrt() * (a.iter().map(|x| (x - mu) * (x - mu)).sum::<f64>() / (n - 1.0)).sqrt();
    (te, 12.0 * mu / te)
}

/// Hansen's consistent SPA p-value of the family `rules` against `bench` on net excess returns.
/// Joint stationary-bootstrap means; each step starts a new block with probability 1/6.
fn stationary_means(d: &[Vec<f64>], draws: usize, seed: u64) -> Vec<Vec<f64>> {
    let n = d.first().map_or(0, Vec::len);
    let kk = d.len();
    let nf = n as f64;
    let mut rng = Rng::new(seed);
    (0..draws)
        .map(|_| {
            let mut s = vec![0.0; kk];
            let mut i = rng.below(n as u64) as usize;
            for _ in 0..n {
                for k in 0..kk {
                    s[k] += d[k][i];
                }
                i = if rng.unit() < 1.0 / 6.0 { rng.below(n as u64) as usize } else { (i + 1) % n };
            }
            s.iter().map(|x| x / nf).collect()
        })
        .collect()
}

pub fn spa(ms: &[Month], rules: &[&str], bench: &str) -> f64 {
    let b = net(ms, bench);
    let d: Vec<Vec<f64>> = rules.iter().map(|r| net(ms, r).iter().zip(&b).map(|(x, y)| x - y).collect()).collect();
    let (n, kk) = (b.len(), d.len());
    let nf = n as f64;
    let db: Vec<f64> = d.iter().map(|v| v.iter().sum::<f64>() / nf).collect();
    let bm = stationary_means(&d, 10_000, 20_051);
    let om: Vec<f64> = (0..kk)
        .map(|k| (nf * bm.iter().map(|m| (m[k] - db[k]).powi(2)).sum::<f64>() / bm.len() as f64).sqrt())
        .collect();
    let stat = |m: &dyn Fn(usize) -> f64| (0..kk).map(|k| nf.sqrt() * m(k) / om[k]).fold(0.0, f64::max);
    let t = stat(&|k| db[k]);
    let g: Vec<f64> =
        (0..kk).map(|k| if db[k] >= -om[k] * (2.0 * nf.ln().ln() / nf).sqrt() { 0.0 } else { db[k] }).collect();
    let hits = bm.iter().filter(|m| stat(&|k| m[k] - db[k] + g[k]) >= t).count();
    hits as f64 / bm.len() as f64
}

/// Romano\u{2013}Wolf one-sided stepdown max-t adjusted p-values for net returns versus a benchmark.
/// The joint stationary bootstrap preserves dependence across rules and adjacent months.
pub fn romano_wolf(ms: &[Month], rules: &[&str], bench: &str) -> Vec<(String, f64)> {
    if rules.is_empty() || ms.is_empty() {
        return Vec::new();
    }
    let b = net(ms, bench);
    let d: Vec<Vec<f64>> = rules.iter().map(|r| net(ms, r).iter().zip(&b).map(|(x, y)| x - y).collect()).collect();
    let n = b.len();
    let nf = n as f64;
    let means: Vec<f64> = d.iter().map(|v| v.iter().sum::<f64>() / nf).collect();
    let boot = stationary_means(&d, 10_000, 20_051);
    let se: Vec<f64> = (0..rules.len())
        .map(|k| (boot.iter().map(|x| (x[k] - means[k]).powi(2)).sum::<f64>() / boot.len() as f64).sqrt())
        .collect();
    let observed: Vec<f64> = means.iter().zip(&se).map(|(m, s)| if *s > 0.0 { m / s } else { 0.0 }).collect();
    let mut order: Vec<usize> = (0..rules.len()).collect();
    order.sort_by(|&a, &b| observed[b].total_cmp(&observed[a]).then(a.cmp(&b)));
    let mut adjusted = vec![1.0; rules.len()];
    let mut previous: f64 = 0.0;
    for (rank, &k) in order.iter().enumerate() {
        let remaining = &order[rank..];
        let hits = boot
            .iter()
            .filter(|sample| {
                remaining.iter().any(|&j| {
                    let t = if se[j] > 0.0 { (sample[j] - means[j]) / se[j] } else { 0.0 };
                    t >= observed[k]
                })
            })
            .count();
        let p = (hits + 1) as f64 / (boot.len() + 1) as f64;
        previous = previous.max(p);
        adjusted[k] = previous;
    }
    rules.iter().enumerate().map(|(k, r)| ((*r).to_string(), adjusted[k])).collect()
}

pub fn row(ms: &[Month], rule: &str) -> Row {
    let e = excess(ms, rule);
    let n = e.len() as f64;
    let mu = e.iter().sum::<f64>() / n;
    let sd = (e.iter().map(|x| (x - mu) * (x - mu)).sum::<f64>() / (n - 1.0)).sqrt();
    let r: Vec<f64> = ms.iter().map(|m| hold(m, rule).ret).collect();
    let (mut w, mut pk, mut mdd) = (1.0f64, 1.0f64, 0.0f64);
    for x in &r {
        w *= 1.0 + x;
        pk = pk.max(w);
        mdd = mdd.max(1.0 - w / pk);
    }
    let turn: Vec<f64> = ms
        .windows(2)
        .map(|p| {
            let d: HashMap<u32, f64> = hold(&p[0], rule).d.iter().copied().collect();
            let a: HashMap<u32, f64> = hold(&p[1], rule).w.iter().copied().collect();
            let k: std::collections::HashSet<u32> = d.keys().chain(a.keys()).copied().collect();
            0.5 * k.iter().map(|i| (a.get(i).unwrap_or(&0.0) - d.get(i).unwrap_or(&0.0)).abs()).sum::<f64>()
        })
        .collect();
    let hs: Vec<&Hold> = ms.iter().map(|m| hold(m, rule)).collect();
    let st = |s: &str| hs.iter().filter(|h| h.st.as_deref() == Some(s)).count();
    let solved: Vec<&&Hold> = hs.iter().filter(|h| h.st.as_deref().is_some_and(|s| s != "None")).collect();
    let mx = |f: &dyn Fn(&Hold) -> f64| solved.iter().map(|h| f(h)).fold(0.0, f64::max);
    Row {
        rule: rule.into(),
        n: e.len(),
        mu: 12.0 * mu,
        vol: 12f64.sqrt() * sd,
        sr: 12f64.sqrt() * mu / sd,
        cvar: cvar(&r.iter().map(|x| -x).collect::<Vec<_>>(), 0.95),
        mdd,
        wealth: w,
        turn: turn.iter().sum::<f64>() / turn.len().max(1) as f64,
        names: hs.iter().map(|h| h.w.len() as f64).sum::<f64>() / n,
        opt: st("Optimal"),
        lim: st("Limit"),
        none: st("None"),
        gap: mx(&|h| h.gap),
        rep: mx(&|h| h.replay().abs()),
        viol: mx(&|h| h.viol),
        secs: hs.iter().map(|h| h.secs).sum::<f64>() / n,
    }
}

/// IHT against the cvar MILP on the months the MILP proved optimal: the in-sample CVaR ratio
/// iht/cvar (mean and largest), the months within 10⁻⁶ relative, IHT's mean steps and seconds.
fn iht(ms: &[Month]) -> String {
    let p: Vec<(&Hold, &Hold)> = ms
        .iter()
        .map(|m| (hold(m, "iht"), hold(m, "cvar")))
        .filter(|(_, c)| c.st.as_deref() == Some("Optimal"))
        .collect();
    let r: Vec<f64> = p.iter().map(|(i, c)| i.cvar / c.cvar).collect();
    let k = r.len().max(1) as f64;
    format!(
        "\nIHT (Beck 2014, §9.5) against the cvar MILP, {} months the MILP proved optimal: in-sample CVaR ratio \
         mean {:.4}, largest {:.4}; within 10⁻⁶ in {} months; {:.0} steps and {:.2} s a month.\n",
        r.len(),
        r.iter().sum::<f64>() / k,
        r.iter().copied().fold(0.0, f64::max),
        r.iter().filter(|&&x| x <= 1.0 + 1e-6).count(),
        p.iter().map(|(i, _)| i.nodes as f64).sum::<f64>() / k,
        p.iter().map(|(i, _)| i.secs).sum::<f64>() / k,
    )
}

/// Annualised mean of e_a − e_b and its Newey–West t statistic.
pub fn diff(ms: &[Month], a: &str, b: &str) -> (f64, f64) {
    let d: Vec<f64> = excess(ms, a).iter().zip(excess(ms, b)).map(|(x, y)| x - y).collect();
    let n = d.len();
    let m = d.iter().sum::<f64>() / n as f64;
    let g = |k: usize| (k..n).map(|t| (d[t] - m) * (d[t - k] - m)).sum::<f64>() / n as f64;
    let l = 6;
    let s = g(0) + 2.0 * (1..=l.min(n - 1)).map(|k| (1.0 - k as f64 / (l + 1) as f64) * g(k)).sum::<f64>();
    (12.0 * m, m / (s / n as f64).sqrt())
}

/// Aggregate per-family hypergraph diagnostics; empty means a stage 2 report without property rows.
fn property_table(ms: &[Month]) -> String {
    let mut families: BTreeMap<String, Vec<&crate::prop::Prop>> = BTreeMap::new();
    for m in ms {
        for p in &m.props {
            families.entry(p.name.clone()).or_default().push(p);
        }
    }
    if families.is_empty() {
        return "\nHypergraph property diagnostics: unavailable in this legacy stage 2 report.\n".into();
    }
    let avg = |v: Vec<f64>| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let mut out = String::from(
        "\nHypergraph properties by family (month means; Moran outcomes: return, \u{03B2}-residual, crash):\n\n| Family | Edges | Laminar | \u{03B1} | \u{03B2} | I return | p<.05 | I residual | p<.05 | I crash | p<.05 | Triple excess | Triple frac | Random excess | Random frac | Lift | Gate admitted |\n| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n",
    );
    for (name, ps) in families {
        let show = |v: Vec<f64>| if v.is_empty() { "\u{2014}".into() } else { format!("{:.3}", avg(v)) };
        let edges = avg(ps.iter().map(|p| p.edges as f64).collect());
        let indicator = |b: bool| if b { 1.0 } else { 0.0 };
        let laminar = avg(ps.iter().map(|p| indicator(p.crossings == 0)).collect());
        let alpha = avg(ps.iter().map(|p| indicator(p.alpha)).collect());
        let beta = avg(ps.iter().map(|p| indicator(p.beta)).collect());
        let stat = |k: usize| show(ps.iter().filter_map(|p| p.i[k]).collect());
        let sig = |k: usize| show(ps.iter().filter_map(|p| p.p[k].map(|x| if x < 0.05 { 1.0 } else { 0.0 })).collect());
        let opt = |f: fn(&crate::prop::Prop) -> Option<f64>| show(ps.iter().filter_map(|p| f(p)).collect());
        let gate = ms.iter().filter(|m| m.admitted.contains(&name)).count() as f64 / ms.len().max(1) as f64;
        out += &format!(
            "| {name} | {edges:.1} | {:.3} | {:.3} | {:.3} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {gate:.3} |\n",
            laminar,
            alpha,
            beta,
            stat(0),
            sig(0),
            stat(1),
            sig(1),
            stat(2),
            sig(2),
            opt(|p| p.excess),
            opt(|p| p.frac),
            opt(|p| p.random_excess),
            opt(|p| p.random_frac),
            opt(|p| p.lift)
        );
    }
    out
}

/// The results as Markdown: one table of returns and risk, one of solves, one of paired differences.
pub fn table(ms: &[Month]) -> String {
    let available: Vec<&str> =
        RULES.iter().copied().filter(|r| ms.first().is_some_and(|m| m.h.iter().any(|h| h.rule == *r))).collect();
    let rows: Vec<Row> = available.iter().map(|r| row(ms, r)).collect();
    let (a, b) = (ms.first().map_or(0, |m| m.ym), ms.last().map_or(0, |m| m.ym));
    let mut s =
        format!("Holding months {a} to {b} ({} months). Returns in excess of the T-bill; annualised.\n\n", ms.len());
    s += "| Rule | Mean | Mean net of 10 bps | Volatility | Sharpe | Monthly CVaR 95% | Max drawdown | Wealth of $1 | Turnover | Names |\n";
    s += "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n";
    for r in &rows {
        s += &format!(
            "| {} | {:.2}% | {:.2}% | {:.2}% | {:.2} | {:.2}% | {:.1}% | {:.2} | {:.1}% | {:.1} |\n",
            r.rule,
            100.0 * r.mu,
            100.0 * (r.mu - 12.0 * 2.0 * r.turn * C),
            100.0 * r.vol,
            r.sr,
            100.0 * r.cvar,
            100.0 * r.mdd,
            r.wealth,
            100.0 * r.turn,
            r.names
        );
    }
    s += "\n| Rule | Optimal | Time limit | No solution (held 1/n) | Largest gap | Largest replay error | Largest violation | Mean seconds |\n";
    s += "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n";
    for r in rows.iter().filter(|r| r.opt + r.lim + r.none > 0) {
        s += &format!(
            "| {} | {} | {} | {} | {:.1e} | {:.1e} | {:.1e} | {:.1} |\n",
            r.rule, r.opt, r.lim, r.none, r.gap, r.rep, r.viol, r.secs
        );
    }
    s += "\n| Comparison | Mean difference | Net of 10 bps | Newey–West t (gross) | Sharpe difference | Ledoit–Wolf t |\n";
    s += "| --- | ---: | ---: | ---: | ---: | ---: |\n";
    let turn = |r: &str| rows.iter().find(|w| w.rule == r).map_or(0.0, |w| w.turn);
    for (x, y) in [
        ("hcvar", "cvar"),
        ("gcvar", "cvar"),
        ("pcvar", "cvar"),
        ("greedy", "hcvar"),
        ("cvar", "iht"),
        ("lcvar", "hcvar"),
        ("rcvar", "hcvar"),
        ("tcvar", "hcvar"),
        ("acvar", "cvar"),
        ("hacvar", "acvar"),
        ("hacvar", "hcvar"),
        ("hmom", "mom"),
        ("herc", "ew"),
        ("htrack", "track"),
        ("cvar", "vw"),
        ("hcvar", "vw"),
        ("tcvar", "vw"),
        ("acvar", "vw"),
        ("hacvar", "vw"),
    ] {
        if !available.contains(&x) || !available.contains(&y) {
            continue;
        }
        let (m, t) = diff(ms, x, y);
        let (ds, ts) = sharpe(ms, x, y);
        let net = m - 12.0 * 2.0 * (turn(x) - turn(y)) * C;
        s +=
            &format!("| {x} \u{2212} {y} | {:.2}% | {:.2}% | {:.2} | {ds:.2} | {ts:.2} |\n", 100.0 * m, 100.0 * net, t);
    }
    s += "\n| Rule | Tracking error vs vw | Information ratio |\n| --- | ---: | ---: |\n";
    for r in available.iter().copied().filter(|&r| r != "vw") {
        let (te, ir) = active(ms, r);
        s += &format!("| {r} | {:.2}% | {ir:.2} |\n", 100.0 * te);
    }
    let others: Vec<&str> = available.iter().copied().filter(|&r| r != "vw").collect();
    let rw_rules: Vec<&str> = ["hcvar", "lcvar", "rcvar", "tcvar", "pcvar", "gcvar", "greedy"]
        .into_iter()
        .filter(|&r| ms.iter().all(|m| m.h.iter().any(|h| h.rule == r)))
        .collect();
    s += &format!(
        "\nHansen SPA p-values net of 10 bps. All alternatives against vw {:.3}. {} against cvar {:.3}.\n",
        spa(ms, &others, "vw"),
        rw_rules.join(", "),
        spa(ms, &rw_rules, "cvar")
    );
    if available.contains(&"iht") && available.contains(&"cvar") {
        s += &iht(ms);
    } else {
        s += "\nIHT comparison: unavailable in this report.\n";
    }
    let properties = property_table(ms);
    s += &properties;
    if !rw_rules.is_empty() {
        s += "\nRomano\u{2013}Wolf one-sided stepdown max-t adjusted p-values for net returns against cvar:\n\n| Rule | Adjusted p |\n| --- | ---: |\n";
        for (r, p) in romano_wolf(ms, &rw_rules, "cvar") {
            s += &format!("| {r} | {p:.3} |\n");
        }
    }
    let gammas: Vec<f64> = ms.iter().filter_map(|m| m.greedy.gamma).collect();
    let ratios: Vec<f64> = ms.iter().filter_map(|m| m.greedy.ratio).collect();
    if !gammas.is_empty() || !ratios.is_empty() {
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
        let bounds: Vec<f64> = gammas.iter().map(|g| 1.0 - (-g).exp()).collect();
        s += &format!(
            "\nGreedy partition-matroid diagnostic: mean gamma-hat {:.3}, heuristic 1 \u{2212} e^(-gamma-hat) {:.3}, realised ratio to MILP {:.3}.\n",
            mean(&gammas),
            mean(&bounds),
            mean(&ratios)
        );
    }
    let edges = ms.iter().map(|m| m.edges as f64).sum::<f64>() / ms.len() as f64;
    let tails = ms.iter().map(|m| m.tails as f64).sum::<f64>() / ms.len() as f64;
    let nc = ms.iter().map(|m| m.ncut).sum::<f64>() / ms.len() as f64;
    let nodl: usize = ms.iter().map(|m| m.nodl).sum();
    s += &format!(
        "\nHypergraph per formation window, mean: {edges:.0} hyperedges ({tails:.0} tail), Ncut of the clusters {nc:.2}. \
         Universe members that left CRSP during a holding month with no delisting return: {nodl}.\n"
    );
    let k = ms.len() as f64;
    s += &format!(
        "Learned graph, mean: ν {:.1}, {:.0} iterations, {:.0} edges, {:.1} components (zero Laplacian eigenvalues).\n",
        ms.iter().map(|m| m.lnu).sum::<f64>() / k,
        ms.iter().map(|m| m.liters as f64).sum::<f64>() / k,
        ms.iter().map(|m| m.ledges as f64).sum::<f64>() / k,
        ms.iter().map(|m| m.lcomps as f64).sum::<f64>() / k,
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(rule: &str, ret: f64, w: Vec<(u32, f64)>, d: Vec<(u32, f64)>) -> Hold {
        Hold {
            rule: rule.into(),
            w,
            d,
            ret,
            st: None,
            obj: 0.0,
            bound: 0.0,
            gap: 0.0,
            nodes: -1,
            cvar: 0.0,
            pen: 0.0,
            viol: 0.0,
            secs: 0.0,
            cap: 0.0,
        }
    }

    /// Row hand case.
    #[test]
    fn hand_metrics() {
        // Returns 10%, −20%, 10% at rf 0: wealth 0.968, drawdown 20%; turnover from {1: 1} drifted
        // to {1: 1} into {2: 1} is 1, then {2: 1} to {2: 1} is 0.
        let ms: Vec<Month> = [(0.1, 1), (-0.2, 2), (0.1, 2)]
            .iter()
            .enumerate()
            .map(|(k, &(r, i))| Month {
                ym: 202001 + k as u32,
                rf: 0.0,
                edges: 0,
                tails: 0,
                ncut: 0.0,
                cutnet: 0.0,
                nodl: 0,
                lnu: 0.0,
                liters: 0,
                lcomps: 0,
                ledges: 0,
                props: vec![],
                admitted: vec![],
                greedy: Default::default(),
                h: vec![h("x", r, vec![(i, 1.0)], vec![(i, 1.0)])],
            })
            .collect();
        let r = row(&ms, "x");
        assert!((r.wealth - 1.1 * 0.8 * 1.1).abs() < 1e-12);
        assert!((r.mdd - 0.2).abs() < 1e-12);
        assert!((r.turn - 0.5).abs() < 1e-12);
        assert!((r.mu - 12.0 * 0.0).abs() < 1e-12);
        // Monthly CVaR 95% of losses (−0.1, 0.2, −0.1): the worst loss.
        assert!((r.cvar - 0.2).abs() < 1e-12);
        let (m, _) = diff(&ms, "x", "x");
        assert_eq!(m, 0.0);
        // Net: the second month trades 2 dollars (sell 1, buy 2), the third none.
        let e = net(&ms, "x");
        assert!((e[0] - 0.1).abs() < 1e-15 && (e[1] - (-0.2 - 2.0 * C)).abs() < 1e-15 && (e[2] - 0.1).abs() < 1e-15);
    }

    fn months(a: &[f64], b: &[f64]) -> Vec<Month> {
        a.iter()
            .zip(b)
            .enumerate()
            .map(|(k, (&x, &y))| Month {
                ym: 200001 + k as u32,
                rf: 0.0,
                edges: 0,
                tails: 0,
                ncut: 0.0,
                cutnet: 0.0,
                nodl: 0,
                lnu: 0.0,
                liters: 0,
                lcomps: 0,
                ledges: 0,
                props: vec![],
                admitted: vec![],
                greedy: Default::default(),
                h: vec![h("a", x, vec![(1, 1.0)], vec![(1, 1.0)]), h("b", y, vec![(1, 1.0)], vec![(1, 1.0)])],
            })
            .collect()
    }

    /// Legacy months without stage3 fields still report.
    #[test]
    fn legacy_months() {
        let m: Month = serde_json::from_value(serde_json::json!({
            "ym": 202001,
            "rf": 0.0,
            "edges": 0,
            "tails": 0,
            "ncut": 0.0,
            "cutnet": 0.0,
            "nodl": 0,
            "lnu": 0.0,
            "liters": 0,
            "lcomps": 0,
            "ledges": 0,
            "h": []
        }))
        .unwrap();
        assert!(m.props.is_empty());
        assert!(m.admitted.is_empty());
        assert!(m.greedy.gamma.is_none());
        assert!(property_table(&[m]).contains("unavailable in this legacy stage 2 report"));
    }

    // Sharpe test and spa on known series.
    #[test]
    fn sharpe_and_spa() {
        let mut r = Rng::new(7);
        let a: Vec<f64> = (0..600).map(|_| 0.02 + 0.04 * (r.unit() - 0.5)).collect();
        let b: Vec<f64> = (0..600).map(|_| 0.04 * (r.unit() - 0.5)).collect();
        let ms = months(&a, &b);
        // Identical series: no difference.
        assert_eq!(sharpe(&ms, "a", "a"), (0.0, 0.0));
        // a: monthly Sharpe ≈ 0.02/0.0115 ≈ 1.7, b ≈ 0: a large, significant difference.
        let (d, t) = sharpe(&ms, "a", "b");
        assert!(d > 4.0 && t > 10.0, "{d} {t}");
        assert!(spa(&ms, &["a"], "b") < 0.01);
        assert!(spa(&ms, &["b"], "a") > 0.5);
        let rw = romano_wolf(&ms, &["a", "b"], "b");
        assert!(rw[0].1 < 0.01, "{rw:?}");
        assert_eq!(rw[1].1, 1.0, "{rw:?}");
    }
}
