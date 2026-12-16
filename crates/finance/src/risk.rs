//! Tail risk from equally weighted loss observations.

/// Mean of the worst (1 - b) fraction of equally weighted losses.
/// Supply nonempty finite losses and a confidence level strictly between zero and one.
/// A fractional observation at the boundary contributes only its remaining mass.
pub fn cvar(l: &[f64], b: f64) -> f64 {
    assert!(0.0 < b && b < 1.0, "b must lie in (0, 1)");
    let mut l = l.to_vec();
    l.sort_by(f64::total_cmp);
    let s = l.len();
    let m = (1.0 - b) * s as f64;
    let k = m.floor() as usize;
    let tt: f64 = l[s - k..].iter().sum();
    let fr = m - k as f64; // fractional atom at the beta-quantile
    let atom = if fr > 0.0 { l[s - k - 1] * fr } else { 0.0 };
    (tt + atom) / m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_matches_the_minimum_over_observed_thresholds() {
        // A convex piecewise linear excess-loss objective attains a minimum at a loss.
        for i in 0..81 {
            let l = [1, 3, 9, 27].map(|j| f64::from(i / j % 3 - 1));
            for b in [0.125, 0.25, 0.5, 0.625, 0.875] {
                let expected = l
                    .iter()
                    .map(|&a| a + l.iter().map(|x| (x - a).max(0.0)).sum::<f64>() / ((1.0 - b) * 4.0))
                    .fold(f64::INFINITY, f64::min);
                assert!((cvar(&l, b) - expected).abs() < 1e-14);
            }
        }
    }

    #[test]
    fn cvar_by_sorting_hand_case() {
        // losses 1..10, b = 0.75: mass 2.5 = 10 + 9 + 0.5 * 8
        let l: Vec<f64> = (1..=10).map(f64::from).collect();
        assert!((cvar(&l, 0.75) - 23.0 / 2.5).abs() < 1e-15);
        assert_eq!(cvar(&l, 0.9), 10.0);
    }

    #[test]
    fn tiny_fractional_tail_atom_is_kept() {
        let l = [0.0, 1.0, 2.0];
        let b = 1.0 - 0.1 / 3.0;
        assert!((cvar(&l, b) - 2.0).abs() < 1e-12);
    }
}
