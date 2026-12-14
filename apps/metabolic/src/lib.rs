//! Minimal cut sets of metabolic networks: elementary modes by double description (`dd`, `net`); minimal hitting sets
//! by MMCS, the independent checker and the search census come from the `transversal` crate of Optimization-Kernels and
//! keep their paths here. File formats and I/O live in the `mcs` binary.

pub mod dd;
pub mod net;

pub use transversal::{bits, cen, chk, hg, srch};
