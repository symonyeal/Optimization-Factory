use quantum_optimization_factory::mis::solve;

#[test]
fn certificates_enclose_exact_optimum_on_every_five_vertex_graph() {
    let pairs: Vec<_> = (0..5).flat_map(|v| (0..v).map(move |u| (u, v))).collect();
    for graph in 0u32..1 << pairs.len() {
        let edges: Vec<_> = pairs
            .iter()
            .enumerate()
            .filter_map(|(i, &edge)| (graph & (1 << i) != 0).then_some(edge))
            .collect();
        let exact = (0u32..32)
            .filter(|&mask| {
                edges
                    .iter()
                    .all(|&(u, v)| mask & (1 << u | 1 << v) != (1 << u | 1 << v))
            })
            .map(u32::count_ones)
            .max()
            .unwrap() as usize;
        for limit in [0, 1, 2, u64::MAX] {
            let result = solve(5, &edges, limit).unwrap();
            let witness = &result.vertices;
            assert!(witness.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(edges.iter().all(
                |&(u, v)| !witness.contains(&(u as usize)) || !witness.contains(&(v as usize))
            ));
            assert!(
                witness.len() <= exact && exact <= result.upper,
                "graph {graph}"
            );
            assert!(result.nodes <= limit);
            if limit == u64::MAX {
                assert_eq!(
                    (witness.len(), result.upper),
                    (exact, exact),
                    "graph {graph}"
                );
            }
        }
    }
}

#[test]
fn crosses_machine_words_and_rejects_bad_edges() {
    let result = solve(130, &[(0, 64), (64, 129)], 10_000).unwrap();
    assert_eq!(result.vertices.len(), 129);
    assert_eq!(result.upper, 129);
    assert!(!result.vertices.contains(&64));
    assert!(solve(130, &[(64, 129), (129, 64)], 100).is_err());
    assert!(solve(130, &[(64, 130)], 100).is_err());
}
