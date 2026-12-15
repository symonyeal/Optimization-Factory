//! The monthly backtest.
//!
//! At each month end τ the universe is the n largest stocks by capitalisation whose series covers
//! the last T trading days with at least 90% of the returns present. Every rule sees only the window
//! X of those T days (a missing return is 0) and holds its weights, buy-and-hold, to the next month
//! end τ'. A stock whose series ends before τ' earns its compounded daily returns and then its CRSP
//! delisting return, when one is recorded for its last month or the month after; otherwise nothing
//! more, and the month counts it in `nodl`.
//!
//! Rules (ew, vw, cvar are the traditional process; the rest use the hypergraph G of `hg::build`,
//! its clusters C and tail hyperedges E, or the learned graph of `learn`):
//!   ew ..... 1/n                                vw ..... capitalisation weights
//!   cvar ... min CVaR, Σ z ≤ K                  hcvar .. cvar with the cluster rows of C and caps on E
//!   herc ... C-cluster HERC                     mom .... cvar over the top half by momentum
//!   hmom ... cvar over the top half by momentum smoothed on G by Zhou's ranking
//!   lcvar .. hcvar with the clusters of the heavy-tailed learned graph in place of C
//!   rcvar .. cvar with the cluster rows of C and the robust hyperedge term on E in place of the caps:
//!            δ_i = s_i/√T (the standard error of stock i's mean daily return), Γ = √|E|
//!   tcvar .. hcvar plus the rebalancing cost κ Σ|w − w⁰|, w⁰ its own drifted holdings, κ = C/21
//!            (C per dollar traded, spread over a month of trading days); months run in order
//!   iht .... the cvar program by iterative hard thresholding on smoothed CVaR (Beck 2014, §9.5),
//!            from the K largest capitalisations: the first-order point against the MILP's optimum
//!   acvar .. max μᵀw over the cvar constraints with CVaR at most (1 + ρ) times cvar's minimum,
//!            μ the cross-sectional z-score of momentum clipped to [−3, 3]: the mean–CVaR frontier
//!            point with a return forecast (Jegadeesh and Titman 1993) and a fixed risk budget
//!   hacvar . acvar over hcvar's rows with μ the z-score of the momentum smoothed on G (as hmom),
//!            budget (1 + ρ) times hcvar's minimum
//!   track .. min CVaR of the return relative to vw over K representatives chosen by the p-median
//!            model on correlations                 htrack . the same with Zhou's Θ of G as similarity
//! Momentum is the window's compound return without its last 21 days (12-1 momentum when T = 252).

use crate::model::{Out, Spec, herc, solve};
use crate::panel::Panel;
use crate::{Win, garch, greedy, hg, iht, kg, learn, prop, spec, track};
use hyper::Hg;
use pf::cv::cvar;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;

/// n, T, K, β, ū; kn neighbours per co-movement hyperedge; tail hyperedges of at most s·n stocks;
/// nc clusters (and learned-graph components) with at most m names each; tail exposure θ; ranking
/// α; seconds per MILP; cost C per dollar traded (tcvar); CVaR budget ρ above the minimum (acvar);
/// the CVaR scenarios; the sweep's structures (`sweep`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cfg {
    pub n: usize,
    pub t: usize,
    pub k: usize,
    pub b: f64,
    pub ub: f64,
    pub kn: usize,
    pub s: f64,
    pub nc: usize,
    pub m: usize,
    pub th: f64,
    pub alpha: f64,
    pub time: f64,
    #[serde(default)]
    pub cost: f64,
    #[serde(default)]
    pub rho: f64,
    /// CVaR scenarios: "" the window itself, "fhs" volatility-filtered (`garch`).
    #[serde(default)]
    pub scen: String,
    /// The sweep's structures to run; empty runs all.
    #[serde(default)]
    pub only: Vec<String>,
    /// The sweep's scores to run; empty runs all.
    #[serde(default)]
    pub scores: Vec<String>,
}

impl Default for Cfg {
    fn default() -> Cfg {
        Cfg {
            n: 100,
            t: 252,
            k: 20,
            b: 0.95,
            ub: 0.10,
            kn: 5,
            s: 0.2,
            nc: 10,
            m: 3,
            th: 0.3,
            alpha: 0.5,
            time: 30.0,
            cost: 0.001,
            rho: 0.25,
            only: vec![],
            scores: vec![],
            scen: String::new(),
        }
    }
}

pub const RULES: [&str; 18] = [
    "ew", "vw", "cvar", "iht", "hcvar", "herc", "mom", "hmom", "lcvar", "rcvar", "tcvar", "track", "htrack", "pcvar",
    "greedy", "acvar", "hacvar", "gcvar",
];

/// One rule's month: weights at τ and drifted to τ' (PERMNO, weight; nonzero only), the holding
/// return, and for a MILP its status, objective, bound, gap, nodes, replayed CVaR and extra terms
/// (objective = cvar + pen), violation, seconds; `cap` is the CVaR budget of acvar and hacvar, whose
/// objective is pen alone (−μᵀw), and 0 otherwise.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hold {
    pub rule: String,
    pub w: Vec<(u32, f64)>,
    pub d: Vec<(u32, f64)>,
    pub ret: f64,
    pub st: Option<String>,
    pub obj: f64,
    pub bound: f64,
    pub gap: f64,
    pub nodes: i64,
    pub cvar: f64,
    #[serde(default)]
    pub pen: f64,
    pub viol: f64,
    pub secs: f64,
    #[serde(default)]
    pub cap: f64,
}

impl Hold {
    /// The replayed objective less the solver's.
    pub fn replay(&self) -> f64 {
        (if self.cap > 0.0 { 0.0 } else { self.cvar }) + self.pen - self.obj
    }
}

/// A holding month ym (yyyymm) with its T-bill return and the hypergraph of its formation window:
/// edge and tail-edge counts, Ncut and cut-net of the clusters; the learned graph's ν, iterations,
/// components (zero eigenvalues of its Laplacian) and edges.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Month {
    pub ym: u32,
    pub rf: f64,
    pub edges: usize,
    pub tails: usize,
    pub ncut: f64,
    pub cutnet: f64,
    pub nodl: usize,
    #[serde(default)]
    pub lnu: f64,
    #[serde(default)]
    pub liters: usize,
    #[serde(default)]
    pub lcomps: usize,
    #[serde(default)]
    pub ledges: usize,
    #[serde(default)]
    pub props: Vec<prop::Prop>,
    #[serde(default)]
    pub admitted: Vec<String>,
    #[serde(default)]
    pub greedy: greedy::Diag,
    pub h: Vec<Hold>,
}

/// The index of the last trading day of each month.
pub fn ends(day: &[u32]) -> Vec<usize> {
    (0..day.len()).filter(|&i| i + 1 == day.len() || day[i + 1] / 100 != day[i] / 100).collect()
}

pub(crate) fn z(v: &[f64]) -> Vec<f64> {
    let n = v.len() as f64;
    let m = v.iter().sum::<f64>() / n;
    let s = (v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / n).sqrt();
    v.iter().map(|x| if s > 0.0 { (x - m) / s } else { 0.0 }).collect()
}

/// The top half of v, as a mask.
fn top(v: &[f64]) -> Vec<bool> {
    let mut o: Vec<usize> = (0..v.len()).collect();
    o.sort_by(|&a, &b| v[b].total_cmp(&v[a]).then(a.cmp(&b)));
    let mut a = vec![false; v.len()];
    o[..v.len() / 2].iter().for_each(|&i| a[i] = true);
    a
}

/// The formation at τ for the holding month to τ': universe (PERMNOs), window, holding growth,
/// capitalisation weights, hypergraph, tail hyperedges and clusters, and the CVaR scenarios xs (X,
/// or X volatility-filtered to the holding period when Cfg scen is "fhs").
pub struct Form {
    pub ym: u32,
    pub rf: f64,
    pub id: Vec<u32>,
    pub x: Win,
    pub xs: Win,
    pub dv: Win,
    pub to: Win,
    pub xh: Win,
    pub industry: Vec<Option<usize>>,
    pub g: Vec<f64>,
    pub nodl: usize,
    pub vw: Vec<f64>,
    pub gh: Hg,
    pub e: Vec<Vec<usize>>,
    pub cl: Vec<usize>,
    pub seed: u64,
}

/// None when fewer than n stocks qualify.
pub fn form(p: &Panel, c: &Cfg, tau: usize, tau1: usize) -> Option<Form> {
    let t0 = (tau + 1).checked_sub(c.t)?;
    let at = |k: usize, d: usize| -> f32 { if d >= p.s0[k] && d < p.end(k) { p.r[k][d - p.s0[k]] } else { f32::NAN } };
    let mut u: Vec<(usize, f32)> = (0..p.id.len())
        .filter(|&k| p.s0[k] <= t0 && p.end(k) > tau)
        .filter_map(|k| {
            let cap = p.cap[k][tau - p.s0[k]];
            let ok = (t0..=tau).filter(|&d| at(k, d).is_finite()).count() as f64 >= 0.9 * c.t as f64;
            (cap.is_finite() && ok).then_some((k, cap))
        })
        .collect();
    if u.len() < c.n {
        return None;
    }
    u.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    u.truncate(c.n);
    let n = c.n;
    let ks: Vec<usize> = u.iter().map(|x| x.0).collect();
    let x = Win {
        t: c.t,
        n,
        x: (t0..=tau)
            .flat_map(|d| ks.iter().map(move |&k| at(k, d)))
            .map(|r| if r.is_finite() { r as f64 } else { 0.0 })
            .collect(),
    };
    // Holding growth g_i over (τ, τ'] with the delisting rule.
    let ym = |d: usize| p.day[d] / 100;
    let next = |m: u32| if m % 100 == 12 { m + 89 } else { m + 1 };
    let mut nodl = 0;
    let g: Vec<f64> = ks
        .iter()
        .map(|&k| {
            let mut g: f64 =
                (tau + 1..=tau1).map(|d| at(k, d)).filter(|r| r.is_finite()).map(|r| 1.0 + r as f64).product();
            // The series ends within (τ, τ'] (its last day may be τ' itself), and not at the
            // end of the calendar, where every surviving series stops.
            if p.end(k) <= tau1 + 1 && p.end(k) < p.day.len() {
                let m = ym(p.end(k) - 1);
                match p.dl[k] {
                    Some((dm, v)) if dm == m || dm == next(m) => g *= 1.0 + v as f64,
                    _ => nodl += 1,
                }
            }
            g
        })
        .collect();
    let (gh, e) = hg::build(&x, c.kn, c.b, ((c.s * n as f64) as usize).max(2));
    let seed = p.day[tau] as u64;
    let cl = spec::part(&gh, c.nc, seed);
    let f = u.iter().map(|x| x.1 as f64).sum::<f64>();
    let window = |a: &[Vec<f32>]| Win {
        t: c.t,
        n,
        x: (t0..=tau).flat_map(|d| ks.iter().map(move |&k| a[k][d - p.s0[k]] as f64)).collect(),
    };
    let xh = Win {
        t: tau1 - tau,
        n,
        x: (tau + 1..=tau1)
            .flat_map(|d| ks.iter().map(move |&k| at(k, d)))
            .map(|r| if r.is_finite() { r as f64 } else { 0.0 })
            .collect(),
    };
    let m = ym(tau);
    let lag = if m % 100 == 1 { m - 89 } else { m - 1 };
    Some(Form {
        dv: window(&p.dv),
        to: window(&p.to),
        xh,
        industry: if p.industry.is_empty() {
            vec![]
        } else {
            ks.iter().map(|&k| p.industry.get(&(lag, p.id[k])).map(|&g| g as usize)).collect()
        },
        ym: ym(tau1),
        rf: p.rf.get(&ym(tau1)).copied().unwrap_or(f64::NAN),
        id: ks.iter().map(|&k| p.id[k]).collect(),
        vw: u.iter().map(|x| x.1 as f64 / f).collect(),
        xs: if c.scen == "fhs" { garch::fhs(&x, tau1 - tau) } else { x.clone() },
        x,
        g,
        nodl,
        gh,
        e,
        cl,
        seed,
    })
}

impl Form {
    /// The month of weights w: its holding return and drifted weights, with the solve o.
    pub(crate) fn hold(&self, rule: &str, w: Vec<f64>, o: Option<Out>, secs: f64) -> Hold {
        let n = w.len();
        let ret: f64 = (0..n).map(|i| w[i] * (self.g[i] - 1.0)).sum();
        let pick = |v: &dyn Fn(usize) -> f64| (0..n).filter(|&i| w[i] > 1e-9).map(|i| (self.id[i], v(i))).collect();
        let (st, obj, bound, gap, nodes, cvar, pen, viol) = o.map_or((None, 0.0, 0.0, 0.0, -1, 0.0, 0.0, 0.0), |o| {
            (Some(format!("{:?}", o.st)), o.obj, o.bound, o.gap, o.nodes, o.cvar, o.pen, o.viol)
        });
        Hold {
            rule: rule.into(),
            w: pick(&|i| w[i]),
            d: pick(&|i| w[i] * self.g[i] / (1.0 + ret)),
            ret,
            st,
            obj,
            bound,
            gap,
            nodes,
            cvar,
            pen,
            viol,
            secs,
            cap: 0.0,
        }
    }

    /// No feasible point within the limit: hold 1/n and record it.
    pub(crate) fn none(&self, rule: &str, secs: f64) -> Hold {
        let n = self.x.n;
        Hold { st: Some("None".into()), ..self.hold(rule, vec![1.0 / n as f64; n], None, secs) }
    }

    pub(crate) fn milp(&self, rule: &str, s: Spec, t: Instant) -> Hold {
        match solve(&self.xs, &s) {
            Some(o) => self.hold(rule, o.w.clone(), Some(o), t.elapsed().as_secs_f64()),
            None => self.none(rule, t.elapsed().as_secs_f64()),
        }
    }

    /// The IHT point of the cvar program from the K largest capitalisations: its exact CVaR in
    /// `cvar` and `obj`, its steps in `nodes`.
    fn iht(&self, c: &Cfg) -> Hold {
        let t = Instant::now();
        let (w, steps) = iht::iht(&self.x, c.b, c.k, c.ub, &self.vw);
        let cv = cvar(&self.x.loss(&w), c.b);
        let secs = t.elapsed().as_secs_f64();
        Hold { st: Some("Iht".into()), obj: cv, cvar: cv, nodes: steps as i64, ..self.hold("iht", w, None, secs) }
    }

    /// max μᵀw over the rows of s with CVaR at most c; no solve when the minimum c is unknown (0).
    pub(crate) fn scored(&self, rule: &str, s: Spec, mu: &[f64], c: f64) -> Hold {
        let t = Instant::now();
        if c <= 0.0 {
            return self.none(rule, 0.0);
        }
        Hold { cap: c, ..self.milp(rule, Spec { mu: Some((mu, c)), ..s }, t) }
    }

    /// index tracking of vw over the p-median representatives of similarity ρ.
    fn track(&self, rule: &str, c: &Cfg, rho: &[f64]) -> Hold {
        let t = Instant::now();
        let n = self.x.n;
        match track::reps(rho, n, c.k, c.time) {
            Some(r) => {
                let mut a = vec![false; n];
                r.iter().for_each(|&i| a[i] = true);
                let s = Spec { cand: Some(&a), bench: Some(&self.vw), ..Spec::new(c.b, c.k, c.ub, c.time) };
                self.milp(rule, s, t)
            }
            None => self.none(rule, t.elapsed().as_secs_f64()),
        }
    }

    fn constrained(&self, rule: &str, c: &Cfg, groups: &[kg::Family], use_group: impl Fn(&str) -> bool) -> Hold {
        let mut zp = vec![];
        let mut e = None;
        for g in groups.iter().filter(|g| use_group(g.name)) {
            if let Some(cap) = g.cap {
                zp.extend(g.e.iter().filter(|h| h.len() > cap).map(|h| (h.clone(), cap)));
            } else {
                e = Some((g.e.as_slice(), c.th));
            }
        }
        self.milp(rule, Spec { zp: Some(&zp), e, ..Spec::new(c.b, c.k, c.ub, c.time) }, Instant::now())
    }

    /// tcvar from the drifted holdings `prev` of its previous month (PERMNO, weight).
    fn tcvar(&self, c: &Cfg, prev: &[(u32, f64)]) -> Hold {
        let d: HashMap<u32, f64> = prev.iter().copied().collect();
        let w0: Vec<f64> = self.id.iter().map(|k| d.get(k).copied().unwrap_or(0.0)).collect();
        let s = Spec {
            c: Some((&self.cl, c.m)),
            e: Some((&self.e, c.th)),
            w0: Some((&w0, c.cost / 21.0)),
            ..Spec::new(c.b, c.k, c.ub, c.time)
        };
        self.milp("tcvar", s, Instant::now())
    }
}

/// The month formed at τ and held to τ', every rule but tcvar and gcvar; None when fewer than n stocks qualify.
pub fn step(p: &Panel, c: &Cfg, tau: usize, tau1: usize) -> Option<Month> {
    let f = form(p, c, tau, tau1)?;
    let (x, n) = (&f.x, f.x.n);
    let mo = kg::momentum(x);
    let families = kg::build(&f, c, &mo);
    let props = prop::measure(&f, &families);
    let sm = f.gh.rank(&z(&mo), c.alpha);
    let clip = |v: Vec<f64>| v.into_iter().map(|a| a.clamp(-3.0, 3.0)).collect::<Vec<_>>();
    let (mu, hmu) = (clip(z(&mo)), clip(z(&sm)));
    let lg = learn::learn(x, c.nc, f.seed);
    let sd: Vec<f64> = (0..n)
        .map(|i| {
            let v = x.col(i);
            let m = v.iter().sum::<f64>() / c.t as f64;
            (v.iter().map(|r| (r - m) * (r - m)).sum::<f64>() / (c.t - 1) as f64 / c.t as f64).sqrt()
        })
        .collect();
    let base = Spec::new(c.b, c.k, c.ub, c.time);
    let (am, ah) = (top(&mo), top(&sm));
    let theta = spec::theta(&f.gh);
    let th: Vec<f64> = (0..n * n).map(|q| theta[(q / n, q % n)]).collect();
    let now = Instant::now;
    let mut h = vec![
        f.hold("ew", vec![1.0 / n as f64; n], None, 0.0),
        f.hold("vw", f.vw.clone(), None, 0.0),
        f.milp("cvar", base, now()),
        f.iht(c),
        f.milp("hcvar", Spec { c: Some((&f.cl, c.m)), e: Some((&f.e, c.th)), ..base }, now()),
        f.hold("herc", herc(x, &f.cl, c.b), None, 0.0),
        f.milp("mom", Spec { cand: Some(&am), ..base }, now()),
        f.milp("hmom", Spec { cand: Some(&ah), ..base }, now()),
        f.milp("lcvar", Spec { c: Some((&lg.c, c.m)), e: Some((&f.e, c.th)), ..base }, now()),
        f.milp(
            "rcvar",
            Spec {
                c: Some((&f.cl, c.m)),
                rob: (!f.e.is_empty()).then_some((&f.e[..], &sd[..], (f.e.len() as f64).sqrt())),
                ..base
            },
            now(),
        ),
        f.track("track", c, &hg::corr(x)),
        f.track("htrack", c, &th),
    ];
    h.push(f.constrained("pcvar", c, &families, |g| matches!(g, "attention" | "lead-lag")));
    let start = now();
    let (o, greedy) = greedy::run(&f, c);
    let secs = start.elapsed().as_secs_f64();
    h.push(match o {
        Some(o) => Hold { st: Some("Greedy".into()), ..f.hold("greedy", o.w.clone(), Some(o), secs) },
        None => f.none("greedy", secs),
    });
    // A rule held at 1/n has cvar 0 in its record, so its budget is unknown.
    let budget = |r: &str| {
        let h = h.iter().find(|h| h.rule == r).unwrap();
        if h.st.as_deref() == Some("None") { 0.0 } else { (1.0 + c.rho) * h.cvar }
    };
    let (ba, bh) = (budget("cvar"), budget("hcvar"));
    h.push(f.scored("acvar", base, &mu, ba));
    h.push(f.scored("hacvar", Spec { c: Some((&f.cl, c.m)), e: Some((&f.e, c.th)), ..base }, &hmu, bh));
    Some(Month {
        greedy,
        props,
        admitted: vec![],
        ym: f.ym,
        rf: f.rf,
        edges: f.gh.e.len(),
        tails: f.e.len(),
        ncut: spec::ncut(&f.gh, &f.cl),
        cutnet: spec::cutnet(&f.gh, &f.cl),
        nodl: f.nodl,
        lnu: lg.nu,
        liters: lg.iters,
        lcomps: lg.comps,
        ledges: lg.edges,
        h,
    })
}

/// Every holding month in from..=to (yyyymm): the months formed in parallel, then tcvar month by
/// month from its own drifted holdings (from cash in the first month). `done` is called per month
/// and per tcvar solve.
pub fn run(p: &Panel, c: &Cfg, from: u32, to: u32, done: impl Fn(&str, u32) + Sync) -> Vec<Month> {
    let e = ends(&p.day);
    let span: Vec<(usize, usize)> =
        e.windows(2).filter(|w| (from..=to).contains(&(p.day[w[1]] / 100))).map(|w| (w[0], w[1])).collect();
    let mut v: Vec<(usize, Month)> = span
        .par_iter()
        .enumerate()
        .filter_map(|(j, &(a, b))| {
            let m = step(p, c, a, b)?;
            done("month", m.ym);
            Some((j, m))
        })
        .collect();
    v.sort_by_key(|x| x.0);
    let mut prev: Vec<(u32, f64)> = vec![];
    let mut history = vec![];
    for (j, m) in &mut v {
        let (a, b) = span[*j];
        let f = form(p, c, a, b).expect("formed in the parallel pass");
        let h = f.tcvar(c, &prev);
        prev = h.d.clone();
        let at = RULES.iter().position(|&r| r == "tcvar").unwrap();
        m.h.insert(at, h);
        done("tcvar", m.ym);
        m.admitted = prop::admit(&history);
        let gc = if m.admitted.is_empty() {
            let base = m.h.iter().find(|h| h.rule == "cvar").unwrap();
            Hold { rule: "gcvar".into(), secs: 0.0, ..base.clone() }
        } else {
            let groups = kg::build(&f, c, &kg::momentum(&f.x));
            f.constrained("gcvar", c, &groups, |g| m.admitted.iter().any(|r| r == g))
        };
        m.h.push(gc);
        history.push(m.props.as_slice());
        done("gcvar", m.ym);
    }
    v.into_iter().map(|x| x.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use base::rng::Rng;
    use std::collections::HashMap;

    /// 30 stocks over 400 trading days (20 per month); stock 0 delists on day 370 with −50%.
    fn panel() -> Panel {
        let (nd, ns) = (400, 30);
        let day: Vec<u32> = (0..nd)
            .map(|d| 20000101 + (d / 20) as u32 / 12 * 10000 + (d / 20) as u32 % 12 * 100 + (d % 20) as u32)
            .collect();
        let mut r = Rng::new(11);
        let mut rr = vec![vec![0f32; nd]; ns];
        for d in 0..nd {
            let f = r.unit() - 0.5;
            for k in 0..ns {
                rr[k][d] = (0.01 * f * (1 + k % 3) as f64 + 0.01 * (r.unit() - 0.5) + 0.0003) as f32;
            }
        }
        rr[0].truncate(371);
        let cap = (0..ns).map(|k| vec![(100 + k) as f32; rr[k].len()]).collect();
        let dm = day[370] / 100;
        let mut dl = vec![None; ns];
        dl[0] = Some((dm, -0.5));
        let dv = rr.iter().map(|r| vec![100.0; r.len()]).collect();
        let mut to: Vec<_> = rr.iter().map(|r| vec![0.01; r.len()]).collect();
        for a in &mut to[12..15] {
            for d in [80, 180, 280] {
                a[d] = 0.05;
            }
        }
        Panel {
            day,
            dv,
            to,
            industry: HashMap::new(),
            id: (1..=ns as u32).collect(),
            s0: vec![0; ns],
            r: rr,
            cap,
            dl,
            rf: HashMap::new(),
        }
    }

    #[test]
    fn industry_lags_formation_and_skips_missing() {
        let mut p = panel();
        let e = ends(&p.day);
        let c = Cfg { n: 20, t: 200, nc: 4, ..Cfg::default() };
        p.industry.insert((200012, 30), 7);
        p.industry.insert((200101, 30), 8);
        let f = form(&p, &c, e[12], e[13]).unwrap();
        assert_eq!(f.industry[0], Some(7));
        assert!(f.industry[1..].iter().all(Option::is_none));
    }

    #[test]
    fn ends_are_month_boundaries() {
        assert_eq!(ends(&[20000103, 20000131, 20000201, 20000229, 20000301]), vec![1, 3, 4]);
    }

    #[test]
    fn month_applies_the_delisting_return_and_replays_solves() {
        let p = panel();
        let c = Cfg { n: 20, t: 200, k: 5, ub: 0.3, nc: 4, m: 2, th: 0.6, time: 30.0, ..Cfg::default() };
        let e = ends(&p.day);
        // Hold over month 18 (days 360..380) where stock 0 delists; stock 0 has the smallest cap
        // among the top 20 only if included: caps rise with k, so the universe is stocks 10..30.
        let m = step(&p, &c, e[17], e[18]).unwrap();
        assert_eq!(m.nodl, 0);
        assert!(m.props.iter().any(|p| p.name == "attention" && p.edges == 1));
        // tcvar and gcvar are added by run, month by month.
        assert_eq!(m.h.len(), RULES.len() - 2);
        for h in &m.h {
            let s: f64 = h.w.iter().map(|x| x.1).sum();
            assert!((s - 1.0).abs() < 1e-9, "{} sums to {s}", h.rule);
            let s: f64 = h.d.iter().map(|x| x.1).sum();
            assert!((s - 1.0).abs() < 1e-9, "{} drifts to {s}", h.rule);
            if let Some(st) = &h.st {
                assert!(
                    st == "Optimal" || (st == "Greedy" && h.rule == "greedy") || (st == "Iht" && h.rule == "iht"),
                    "{}: {st}",
                    h.rule
                );
                assert!(h.viol < 1e-6 && h.replay().abs() < 1e-6, "{} replay", h.rule);
                assert!(h.cap == 0.0 || h.cvar <= h.cap + 1e-6, "{} budget", h.rule);
                assert!(h.w.len() <= c.k);
            }
        }
        // The equal-weight return is the mean of the compounded returns.
        let ks: Vec<usize> = (10..30).collect();
        let g: f64 =
            ks.iter().map(|&k| (e[17] + 1..=e[18]).map(|d| 1.0 + p.r[k][d] as f64).product::<f64>() - 1.0).sum::<f64>()
                / 20.0;
        assert!((m.h[0].ret - g).abs() < 1e-12);
    }

    #[test]
    fn run_adds_tcvar_in_order_from_its_own_holdings() {
        let p = panel();
        let c = Cfg { n: 20, t: 200, k: 5, ub: 0.3, nc: 4, m: 2, th: 0.6, time: 30.0, ..Cfg::default() };
        let ms = run(&p, &c, 0, u32::MAX, |_, _| ());
        assert_eq!(ms.len(), 10);
        let tc = RULES.iter().position(|&r| r == "tcvar").unwrap();
        for (j, m) in ms.iter().enumerate() {
            assert_eq!(m.h.iter().map(|h| h.rule.as_str()).collect::<Vec<_>>(), RULES);
            assert!(m.admitted.is_empty());
            assert_eq!(m.h.last().unwrap().w, m.h.iter().find(|h| h.rule == "cvar").unwrap().w);
            let h = &m.h[tc];
            assert!(h.viol < 1e-6 && (h.cvar + h.pen - h.obj).abs() < 1e-6);
            if j > 0 {
                // The cost term is κ Σ|w − w⁰| with w⁰ the previous month's drifted tcvar weights.
                let d: HashMap<u32, f64> = ms[j - 1].h[tc].d.iter().copied().collect();
                let w: HashMap<u32, f64> = h.w.iter().copied().collect();
                let keys: std::collections::BTreeSet<u32> = d.keys().chain(w.keys()).copied().collect();
                let tv: f64 = keys.iter().map(|k| (w.get(k).unwrap_or(&0.0) - d.get(k).unwrap_or(&0.0)).abs()).sum();
                assert!(h.pen <= c.cost / 21.0 * tv + 1e-9, "month {j}: pen {} vs {}", h.pen, c.cost / 21.0 * tv);
            }
        }
    }

    #[test]
    fn delisted_stock_earns_its_delisting_return() {
        // All 30 stocks: stock 0 (smallest cap) is in the universe and delists inside the month.
        let p = panel();
        let c = Cfg { n: 30, t: 200, k: 5, ub: 0.3, nc: 4, m: 2, th: 0.6, time: 30.0, ..Cfg::default() };
        let e = ends(&p.day);
        let m = step(&p, &c, e[17], e[18]).unwrap();
        let g0 = (e[17] + 1..=370).map(|d| 1.0 + p.r[0][d] as f64).product::<f64>() * 0.5;
        let rest: f64 = (1..30).map(|k| (e[17] + 1..=e[18]).map(|d| 1.0 + p.r[k][d] as f64).product::<f64>()).sum();
        assert!((m.h[0].ret - ((g0 + rest) / 30.0 - 1.0)).abs() < 1e-12);
    }

    #[test]
    fn delisting_on_the_last_day_of_the_month_counts() {
        // Stock 0 trades through τ' itself and delists there.
        let mut p = panel();
        let e = ends(&p.day);
        let mut r = p.r[0].clone();
        r.resize(e[18] + 1, 0.001);
        p.to[0].resize(r.len(), 0.01);
        p.dv[0].resize(r.len(), 100.0);
        p.r[0] = r;
        p.cap[0] = vec![100.0; e[18] + 1];
        p.dl[0] = Some((p.day[e[18]] / 100, -0.5));
        let c = Cfg { n: 30, t: 200, k: 5, ub: 0.3, nc: 4, m: 2, th: 0.6, time: 30.0, ..Cfg::default() };
        let m = step(&p, &c, e[17], e[18]).unwrap();
        let g = |k: usize| (e[17] + 1..=e[18]).map(|d| 1.0 + p.r[k][d] as f64).product::<f64>();
        let rest: f64 = (1..30).map(g).sum();
        assert!((m.h[0].ret - ((g(0) * 0.5 + rest) / 30.0 - 1.0)).abs() < 1e-12);
        // At the end of the calendar no series is a delisting.
        assert_eq!(m.nodl, 0);
    }
}
