# Network algorithms

This page lists the network-optimization modules in the Rust core and the code they share. It records each choice, the exact oracle it was tested against and the measurements behind it. The local textbooks cover labelling, column generation, branch-and-price and knapsack symmetry. The speedup and flow methods come from the primary papers cited in each module header.

## Shared parts

Every module builds on the same pieces, so each step exists once.

| Part | Module | Used by |
| --- | --- | --- |
| Arc-list digraph with forward and backward adjacency | `graph::Digraph` | all modules below |
| Label-setting search (Dijkstra / A*) over any `Weight` (`u128`, `i64`, `i128`, `f64`) | `graph::Search`, `graph::dijkstra` | `routing`, `flow::ssp`, `mcf` pricing, `rcsp` bounds, `longest` reachability, `vrp` lengths |
| Route type and arc-to-vertex path | `routing::Route`, `routing::vertices` | `routing`, `cch` |
| Pseudo-random stream (xorshift64*) | `rng::Rng`, `rng::uniform` | `maxcut` annealing, `sdp` sampling, `vrp`, every test and the benchmark |
| Capacity sentinel `INF` | `flow::INF` | `flow`, `mcf` |
| Random Max-Cut instances and brute-force optimum | `tests/common` | `tests/maxcut.rs`, `tests/sdp.rs` |

## Modules

| Problem | Module and method | Tested against | Measured |
| --- | --- | --- | --- |
| Point-to-point shortest path | `routing`: Dijkstra, bidirectional Dijkstra, ALT with farthest landmarks (Goldberg and Harrelson 2005) | Floyd–Warshall on random graphs | EVE gate state graph, 13,776 states, 2,000 pairs: Dijkstra 632 µs, bidirectional 367 µs, ALT 121 µs per query |
| Repeated queries, one topology, many cost profiles | `cch`: customizable contraction hierarchies (Dibbelt, Strasser and Wagner 2016), minimum-degree order | Floyd–Warshall; Dijkstra on all 2,000 EVE pairs | 87 µs per query; ordering 82 ms once, customization 47 ms per cost profile |
| Minimum-cost flow | `flow::simplex`: network simplex, strongly feasible tree, block pricing | `flow::ssp` (successive shortest paths) on 3,000 random instances; HiGHS LP on 300; optimality certificate on every optimum | all three outcomes (optimal, infeasible, unbounded) agree |
| Multicommodity flow (LP) | `mcf`: path column generation, two phases, Dijkstra pricing | arc-formulation LP in HiGHS on 200 instances; `flow::simplex` for one commodity | agree within 1e-6 |
| Resource-constrained shortest path | `rcsp`: bidirectional labelling with a halfway point (Righini and Salani 2006), dominance, Dijkstra resource bounds | enumeration of simple paths, 400 instances, 0–2 resources | exact on all |
| Selective pickup and delivery, capacitated routing | `vrp`: adaptive large neighbourhood search (Ropke and Pisinger 2006), three removals, greedy and regret insertion with and without noise | enumeration, one vehicle, up to 4 requests | optimum on 199 of 200 at 300 iterations; never above it |
| Longest simple path | `longest`: s–t reachability pruning, then topological dynamic programming if acyclic, otherwise MILP with lazy cycle cuts in HiGHS | enumeration on 300 acyclic and 150 cyclic graphs | exact on all |

## Decisions

- **One routing heuristic, not two.** ALNS covers capacitated routing when every pickup is at the depot. Hybrid genetic search (Vidal 2022) would be a second engine for the same family, so it waits until a CVRPLIB comparison shows ALNS falls short.
- **No general MILP presolve.** HiGHS already presolves every model the factory sends it, so a second general-purpose presolve would duplicate it. Preprocessing in the factory is problem-specific: landmarks and contraction for routing, reachability pruning and the acyclic shortcut for longest path, and the Max-Cut reductions in `reduce`.
- **Minimum-degree order for CCH.** Breadth-first nested dissection was measured on the EVE graph. It produced 875,684 shortcut edges against 144,316, and queries took 1.1 ms against 87 µs. Inertial-flow dissection needs vertex coordinates. It is the next step for road graphs.
- **Rejected on evidence.** The O(m log^(2/3) n) single-source algorithm (Duan et al. 2025) and almost-linear minimum-cost flow (Chen et al. 2022) improve asymptotic bounds. Neither has been shown faster than the methods above on practical graphs. The factory's own QAOA trial gave no gain ([archive](../archive/quantum/README.md)).
- **The SCBench command lines stay in pure Python.** `hauling.py` and `did_he_say_jump.py` are benchmark submissions that must run without the compiled engine. The Rust modules are the factory's engine, and `examples/route_bench.rs` cross-checks them on the same EVE graph.

## Not yet done

- Benchmarks on the public instance sets: DIMACS road graphs, DIMACS minimum-cost flow, Mnetgen, CVRPLIB and Li and Lim. So far every measurement uses random instances or the EVE graph.
- Integer multicommodity flow by branch-and-price. `mcf` solves the LP relaxation only.
- A command-line entry for the new modules in `src/main.rs`.
