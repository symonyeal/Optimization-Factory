use quantum_optimization_factory::cch::Cch;
use quantum_optimization_factory::rng::Rng;
use quantum_optimization_factory::routing::Network;

#[test]
fn all_pairs_match_floyd_warshall() {
    let n = 15;
    let mut rng = Rng::new(7);
    for _ in 0..20 {
        let mut arcs = vec![];
        let mut direct = vec![vec![u128::MAX; n]; n];
        for (i, row) in direct.iter_mut().enumerate() {
            row[i] = 0;
            for (j, cost) in row.iter_mut().enumerate() {
                if i != j && rng.below(16) < 3 {
                    let w = rng.below(7);
                    *cost = u128::from(w);
                    arcs.push((i, j, w));
                }
            }
        }
        let graph = Network::new(n, arcs).unwrap();
        let alt = graph.landmarks(&[0, 4, 9]);
        let baseline = graph.landmarks(&[]);
        let far = graph.landmarks(&graph.farthest(4, 0));
        let cch = Cch::new(&graph.g);
        let metric = cch.customize(&graph.w);
        let mut d = direct.clone();
        for k in 0..n {
            for i in 0..n {
                for j in 0..n {
                    d[i][j] = d[i][j].min(d[i][k].saturating_add(d[k][j]));
                }
            }
        }
        for (i, row) in d.iter().enumerate() {
            for (j, &expected) in row.iter().enumerate() {
                for result in [
                    graph.bidirectional(i, j),
                    alt.shortest(i, j),
                    baseline.shortest(i, j),
                    far.shortest(i, j),
                    metric.query(i, j),
                ] {
                    assert_eq!(
                        result.as_ref().map(|r| r.cost),
                        (expected < u128::MAX).then_some(expected)
                    );
                    if let Some(r) = result {
                        assert_eq!(r.path.first(), Some(&i));
                        assert_eq!(r.path.last(), Some(&j));
                        assert_eq!(
                            r.path.windows(2).map(|e| direct[e[0]][e[1]]).sum::<u128>(),
                            expected
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn wide_costs_and_invalid_arcs() {
    assert!(Network::new(2, [(0, 2, 1)]).is_err());
    let g = Network::new(3, [(0, 1, u64::MAX), (1, 2, u64::MAX)]).unwrap();
    assert_eq!(
        g.bidirectional(0, 2).unwrap().cost,
        2 * u128::from(u64::MAX)
    );
}
