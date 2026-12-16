//! Solver-independent analysis of returns, losses and wealth.
//! Risk and wealth use only the standard library. Enable estimation for matrices
//! and evaluation for resampling and statistical inference.
#![forbid(unsafe_code)]

#[cfg(feature = "estimation")]
pub mod estimation;
#[cfg(feature = "evaluation")]
pub mod evaluation;
pub mod risk;
pub mod wealth;
