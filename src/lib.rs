//! Minimal transversals (minimal hitting sets) of hypergraphs: normalization and twin reduction (`hg`), MMCS
//! enumeration with an optional size bound (`srch`), an independent checker (`chk`) and a census of search effort
//! (`cen`), over dense bitsets (`bits`).

pub mod bits;
pub mod cen;
pub mod chk;
pub mod hg;
pub mod srch;
