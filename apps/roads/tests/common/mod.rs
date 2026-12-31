//! The test oracle that shares no code with the searches.

/// Distances from s by Bellman–Ford relaxation to a fixed point.
pub fn bellman(n: usize, arcs: &[(u32, u32, f64)], s: usize) -> Vec<f64> {
    let mut d = vec![f64::INFINITY; n];
    d[s] = 0.0;
    for _ in 1..n {
        let mut changed = false;
        for &(u, v, w) in arcs {
            if d[u as usize] + w < d[v as usize] {
                d[v as usize] = d[u as usize] + w;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    d
}
