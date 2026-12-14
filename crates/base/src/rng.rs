//! The crate's one pseudo-random stream: xorshift64* (Vigna 2016), seeded by a
//! golden-ratio multiply. Heuristics, separation sampling, tests and benchmarks
//! all draw from it, so a seed means the same sequence everywhere.

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// The next 64 output bits.
    pub fn bits(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `[0, 1)` from the top 53 bits.
    pub fn unit(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in `0..k` up to modulo bias (`k = 0` is treated as 1).
    pub fn below(&mut self, k: u64) -> u64 {
        self.bits() % k.max(1)
    }
}

/// [`Rng::unit`] as a closure, for callers that take a sampler.
pub fn uniform(seed: u64) -> impl FnMut() -> f64 {
    let mut r = Rng::new(seed);
    move || r.unit()
}
