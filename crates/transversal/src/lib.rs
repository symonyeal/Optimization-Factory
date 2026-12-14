//! Minimal transversals (minimal hitting sets) of hypergraphs.
//!
//! On dynamic bitsets (`bits`): normalization and twin reduction (`hg`), MMCS enumeration with an optional size bound
//! (`srch`), an independent checker (`chk`) and a census of search effort (`cen`).
//!
//! On fixed-width bitsets (`word`): Berge's transversal, FK-A and FK-B duality tests and the dualization loop
//! (`dual`), under a cooperative deadline (`clock`).
//!
//! Names follow the sources' notation (`H`, `Tr`), hence upper-case locals.
#![allow(non_snake_case)]

pub mod bits;
pub mod cen;
pub mod chk;
pub mod clock;
#[allow(clippy::collapsible_if)] // Keep the transcription of the thesis code line for line.
pub mod dual;
pub mod hg;
pub mod srch;
pub mod word;
