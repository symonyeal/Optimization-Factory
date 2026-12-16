//! Inputs shared by the portfolio strategies and the backtest.

use crate::{Win, garch, hg, panel::Panel, spec};
use hyper::Hg;
use serde::{Deserialize, Serialize};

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
