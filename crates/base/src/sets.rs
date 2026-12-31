//! Disjoint sets as a parent array: p[v] = v at a root.

/// The root of v's set, halving the path on the way.
pub fn root(p: &mut [usize], mut v: usize) -> usize {
    while p[v] != v {
        p[v] = p[p[v]];
        v = p[v];
    }
    v
}

#[cfg(test)]
mod tests {
    use super::root;

    #[test]
    fn halves() {
        let mut p = vec![0, 0, 1, 2];
        assert_eq!(root(&mut p, 3), 0);
        assert_eq!(p, [0, 0, 1, 1]);
    }
}
