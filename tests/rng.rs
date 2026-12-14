//! The shared stream must keep the exact values maxcut annealing and sdp sampling
//! drew before it moved to `rng.rs`. Expected numerators (of 2^53) come from an
//! independent Python implementation of xorshift64* with the same seeding.

use quantum_optimization_factory::rng::{Rng, uniform};

#[test]
fn stream_values_are_pinned() {
    let scale = (1u64 << 53) as f64;
    for (seed, top) in [
        (1, [475497915171881u64, 2982466348269523, 5920588396760897]),
        (7, [3628231399652661, 3655493058477933, 5323646424367811]),
    ] {
        let mut r = Rng::new(seed);
        let mut u = uniform(seed);
        for t in top {
            assert_eq!(r.unit(), t as f64 / scale);
            assert_eq!(u(), t as f64 / scale);
        }
    }
}

/// Full 64-bit outputs and `below`, from the same Python implementation.
#[test]
fn bits_and_below_are_pinned() {
    let mut r = Rng::new(1);
    for b in [
        973819730272012410u64,
        6108091081255984487,
        12125365036566318712,
    ] {
        assert_eq!(r.bits(), b);
    }
    let mut r = Rng::new(7);
    for k in [703u64, 604, 336] {
        assert_eq!(r.below(1000), k);
    }
}
