use discrete::qubo::Qubo;

/// Signed qubos match direct polynomials.
#[test]
fn signed_qubo() {
    for code in 0..3i64.pow(6) {
        let [a, b, c, d, e, f] = std::array::from_fn(|i| (code / 3i64.pow(i as u32)) % 3 - 1);
        let qubo = Qubo::new(7, &[a, b, c], &[(0, 1, d), (0, 2, e), (1, 2, f)]).unwrap();
        let expected: Vec<_> = (0..8)
            .map(|mask| {
                let (x, y, z) = (mask & 1, (mask >> 1) & 1, (mask >> 2) & 1);
                7 + a * x + b * y + c * z + d * x * y + e * x * z + f * y * z
            })
            .collect();
        assert_eq!(qubo.energies().collect::<Vec<_>>(), expected, "case {code}");
        let best = qubo.solve();
        let energy = *expected.iter().min().unwrap();
        let mask = expected.iter().position(|&value| value == energy).unwrap();
        assert_eq!(best.energy, energy, "case {code}");
        assert_eq!(best.mask, mask as u64, "case {code}");
    }
}

/// Handles empty and full width boundaries.
#[test]
fn width_limits() {
    let empty = Qubo::new(-4, &[], &[]).unwrap();
    assert_eq!(empty.energies().collect::<Vec<_>>(), [-4]);
    assert_eq!(empty.solve().energy, -4);
    let mut linear = [0; 63];
    linear[62] = i64::MIN / 2;
    let best = Qubo::new(i64::MIN / 2 + 1, &linear, &[]).unwrap().solve();
    assert_eq!(best.mask, 1u64 << 62);
    assert_eq!(best.energy, i64::MIN + 1);
}

/// Rejects ambiguous quadratic terms.
#[test]
fn ambiguous_terms() {
    assert!(Qubo::new(0, &[0, 0], &[(0, 1, 1), (1, 0, 2)]).is_err());
    assert!(Qubo::new(0, &[0, 0], &[(0, 0, 1)]).is_err());
    assert!(Qubo::new(0, &[0, 0], &[(0, 2, 1)]).is_err());
    assert!(Qubo::new(0, &[0; 64], &[]).is_err());
    assert!(Qubo::new(1, &[i64::MAX], &[]).is_err());
    assert!(Qubo::new(0, &[i64::MIN], &[]).is_err());
}

/// Text lists nonzero terms by mask.
#[test]
fn text_format() {
    // E(x) = 7 − 3x₀ + 5x₀x₂ (x₁'s zero coefficient is dropped); slot.py parses this form.
    let q = Qubo::new(7, &[-3, 0, 0], &[(2, 0, 5)]).unwrap();
    assert_eq!(q.text(), "3 7 1:-3 5:5");
}
