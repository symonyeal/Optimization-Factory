//! Inputs shared by the portfolio strategies and the backtest.

use crate::Win;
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
