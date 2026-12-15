//! Summary statistics of the backtest, per rule, from the monthly holding returns.
//!
//! Excess return e_m = r_m − rf_m. Annualised mean 12 ē, volatility √12 s(e), Sharpe ratio their
//! quotient. CVaR_0.95 of the monthly losses −r (`pf::cv::cvar`). Maximum drawdown of the wealth
//! Π(1 + r_m). Turnover in month m: ½ Σ_i |w_i(m) − d_i(m − 1)|, d the drifted weights of the
//! month before (the first month counts from cash, so it is excluded from the mean). The net mean
//! charges C = 10 basis points per dollar traded on both sides: 12 · 2 · turnover · C a year.
//!
//! `diff` gives the annualised mean of e_a − e_b with its Newey–West t statistic (Bartlett kernel,
//! L = 6 lags; Newey and West 1987).

use crate::bt::{Hold, Month, RULES};
use pf::cv::cvar;
use std::collections::HashMap;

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
        rep: mx(&|h| (h.cvar - h.obj).abs()),
        viol: mx(&|h| h.viol),
        secs: hs.iter().map(|h| h.secs).sum::<f64>() / n,
    }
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

/// The results as Markdown: one table of returns and risk, one of solves, one of paired differences.
pub fn table(ms: &[Month]) -> String {
    let rows: Vec<Row> = RULES.iter().map(|r| row(ms, r)).collect();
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
    s += "\n| Comparison | Mean difference | Net of 10 bps | Newey–West t (gross) |\n| --- | ---: | ---: | ---: |\n";
    let turn = |r: &str| rows.iter().find(|w| w.rule == r).map_or(0.0, |w| w.turn);
    for (x, y) in [("hcvar", "cvar"), ("hmom", "mom"), ("herc", "ew"), ("cvar", "ew"), ("cvar", "vw"), ("hcvar", "vw")]
    {
        let (m, t) = diff(ms, x, y);
        let net = m - 12.0 * 2.0 * (turn(x) - turn(y)) * C;
        s += &format!("| {x} − {y} | {:.2}% | {:.2}% | {:.2} |\n", 100.0 * m, 100.0 * net, t);
    }
    let edges = ms.iter().map(|m| m.edges as f64).sum::<f64>() / ms.len() as f64;
    let tails = ms.iter().map(|m| m.tails as f64).sum::<f64>() / ms.len() as f64;
    let nc = ms.iter().map(|m| m.ncut).sum::<f64>() / ms.len() as f64;
    let nodl: usize = ms.iter().map(|m| m.nodl).sum();
    s += &format!(
        "\nHypergraph per formation window, mean: {edges:.0} hyperedges ({tails:.0} tail), Ncut of the clusters {nc:.2}. \
         Universe members that left CRSP during a holding month with no delisting return: {nodl}.\n"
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
            viol: 0.0,
            secs: 0.0,
        }
    }

    #[test]
    fn row_hand_case() {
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
    }
}
