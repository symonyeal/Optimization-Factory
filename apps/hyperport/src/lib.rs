//! Return hypergraphs of US stocks inside sparse CVaR portfolios.
//!
//! Core (no I/O): `hg` builds hyperedges from a return window, `spec` clusters the hypergraph by
//! Zhou's normalized cut, `learn` learns a sparse k-component graph from heavy-tailed returns,
//! `formation` selects the universe and builds windows, `model` states the portfolio programs,
//! `iht` is the first-order CVaR method, `track` picks index-tracking representatives, `bt` runs
//! the monthly backtest and `stats` summarises and tests it. Shell: `panel` reads the Parquet copy
//! of the CRSP extract; `main` is the `hp` program.
//!
//! Legend
//!   X ...... return window, T × n, row-major X[t n + i]; a missing return is 0
//!   n, T ... stocks in the universe, days in the window
//!   w ...... weights, Σ w = 1, w ≥ 0          z ... selection, z_i = 1 iff stock i may be held
//!   K ...... cardinality, Σ z ≤ K             β ... CVaR level
//!   c ...... cluster of each stock, c_i ∈ 0..k

pub mod bt;
mod formation;
pub mod garch;
pub mod greedy;
pub mod hg;
pub mod iht;
pub mod kg;
pub mod learn;
pub mod model;
pub mod panel;
pub mod prop;
pub mod spec;
pub mod stats;
pub mod sweep;
pub mod track;

/// A return window X.
#[derive(Clone, Debug)]
pub struct Win {
    pub t: usize,
    pub n: usize,
    pub x: Vec<f64>,
}

impl Win {
    pub fn at(&self, t: usize, i: usize) -> f64 {
        self.x[t * self.n + i]
    }

    /// Column i, the T returns of stock i.
    pub fn col(&self, i: usize) -> Vec<f64> {
        (0..self.t).map(|t| self.at(t, i)).collect()
    }

    /// The window restricted to columns s, in that order.
    pub fn sub(&self, s: &[usize]) -> Win {
        let x = (0..self.t).flat_map(|t| s.iter().map(move |&i| self.at(t, i))).collect();
        Win { t: self.t, n: s.len(), x }
    }

    /// Scenario losses −X_t w.
    pub fn loss(&self, w: &[f64]) -> Vec<f64> {
        (0..self.t).map(|t| -(0..self.n).map(|i| self.at(t, i) * w[i]).sum::<f64>()).collect()
    }
}
