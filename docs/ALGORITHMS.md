# Network algorithms

This page lists the network-optimization modules in the Rust core and the code they share. It records each choice, the exact oracle it was tested against and the measurements behind it. The local textbooks cover labelling, column generation, branch-and-price and knapsack symmetry. The speedup and flow methods come from the primary papers cited in each module header.

## Shared parts

Every module builds on the same pieces, so each step exists once.

| Part | Module | Used by |
| --- | --- | --- |
| Arc-list digraph with forward and backward adjacency | `graph::Digraph` | all modules below |
| Label-setting search (Dijkstra / A*) over any `Weight` (`u128`, `i64`, `i128`, `f64`) | `graph::Search`, `graph::dijkstra` | `routing`, `flow::ssp`, `mcf` pricing, `rcsp` bounds, `longest` reachability, `vrp` lengths, `maxcut` odd-cycle separation |
| Route type and arc-to-vertex path | `routing::Route`, `routing::vertices` | `routing`, `cch` |
| Pseudo-random stream (xorshift64*) | `rng::Rng`, `rng::uniform` | `maxcut` annealing, `sdp` sampling, `vrp`, the Rust tests and the benchmark |
| Linear congruential stream (Knuth MMIX) for seeded test models | `rng::Lcg` | tests in `lp`, `examples`, `fleet`, `hyperport`, `panels`, `portfolio`, `power` |
| Capacity sentinel `INF` | `flow::INF` | `flow`, `mcf` |
| Random Max-Cut instances and brute-force optimum | `crates/discrete/tests/common` | `crates/discrete/tests/maxcut.rs`, `crates/discrete/tests/sdp.rs` |

## Modules

| Problem | Module and method | Tested against | Measured |
| --- | --- | --- | --- |
| Point-to-point shortest path | `routing`: Dijkstra, bidirectional Dijkstra, ALT with farthest landmarks (Goldberg and Harrelson 2005) | Floyd–Warshall on random graphs | EVE gate state graph, 13,776 states, 2,000 pairs. Vertices settled per query: Dijkstra 6,791, bidirectional 3,340, ALT 454. Median time of 5 runs (range): 704 µs (651–993), 581 µs (417–595), 265 µs (137–434) |
| Repeated queries, one topology, many cost profiles | `cch`: customizable contraction hierarchies (Dibbelt, Strasser and Wagner 2016), minimum-degree order | Floyd–Warshall; Dijkstra on all 2,000 EVE pairs | 467 vertices settled per query; median 120 µs (89–244); 144,316 edges; ordering 136 ms (87–186) once, customization 85 ms (48–139) per cost profile |
| Minimum-cost flow | `flow::simplex`: network simplex, strongly feasible tree, block pricing | `flow::ssp` (successive shortest paths) on 3,000 random instances; HiGHS LP on 300; optimality certificate on every optimum | all three outcomes (optimal, infeasible, unbounded) agree |
| Multicommodity flow (LP) | `mcf`: path column generation, two phases, Dijkstra pricing | arc-formulation LP in HiGHS on 200 instances; `flow::simplex` for one commodity | agree within 1e-6 |
| Multicommodity flow, one path per commodity | `mcf::integer`: branch-and-price, divergence branching (Barnhart, Hane and Vance 2000), shared column pool, depth-first with integer-cost pruning | arc MILP in HiGHS (binary arc variables) on 300 instances | equal optimum or both infeasible on all 300; 71 optimal, 20 of them needed branching |
| Integer multicommodity flow that may split | `mcf::integer` on one unit commodity per unit of demand | arc MILP with integer arc flows on 150 instances | equal on all 150: 55 optimal, 95 infeasible |
| Resource-constrained shortest path | `rcsp`: bidirectional labelling with a halfway point (Righini and Salani 2006), dominance, Dijkstra resource bounds | enumeration of simple paths: 400 instances, and 3,000 with 0/1 costs and uses where ties are common; 0–2 resources | exact cost on all; the walk the two label sides can form is cut to a simple path |
| Selective pickup and delivery, capacitated routing | `vrp`: adaptive large neighbourhood search (Ropke and Pisinger 2006), three removals, greedy and regret-2 insertion (best route against second-best route) with and without noise | enumeration, one vehicle: 200 instances with Manhattan lengths, 75 with arbitrary asymmetric lengths | 300 iterations: optimum on 200 of 200 and 74 of 75; never above it |
| Longest simple path | `longest`: s–t reachability pruning, then topological dynamic programming if acyclic, otherwise MILP with lazy cycle cuts in HiGHS | enumeration on 300 acyclic and 150 cyclic graphs | exact on all |

## Decisions

- **One routing heuristic, not two.** ALNS covers capacitated routing when every pickup is at the depot. Hybrid genetic search (Vidal 2022) would be a second engine for the same family, so it waits until a CVRPLIB comparison shows ALNS falls short.
- **No general MILP presolve.** HiGHS already presolves every model the factory sends it, so a second general-purpose presolve would duplicate it. Preprocessing in the factory is problem-specific: landmarks and contraction for routing, reachability pruning and the acyclic shortcut for longest path, and the Max-Cut reductions in `reduce`.
- **Minimum-degree order for CCH.** Breadth-first nested dissection was measured on the EVE graph. In a prototype run during development (its code was not kept), it produced 875,684 shortcut edges against 144,316, and queries took 1.1 ms against 87 µs. Inertial-flow dissection needs vertex coordinates. It is the next step for road graphs.
- **Rejected on evidence.** The O(m log^(2/3) n) single-source algorithm (Duan et al. 2025) and almost-linear minimum-cost flow (Chen et al. 2022) improve asymptotic bounds. Neither paper reports an implementation or running times, so there is no practical evidence that either beats the methods above. The factory's own QAOA trial gave no gain ([archive](../archive/quantum/README.md)).
- **The SCBench command lines stay in pure Python.** `hauling.py` and `did_he_say_jump.py` are benchmark submissions that must run without the compiled engine. The Rust modules are the factory's engine, and `crates/net/examples/route_bench.rs` cross-checks them on the same EVE graph.

## Not yet done

- Benchmarks on the public instance sets: DIMACS road graphs, DIMACS minimum-cost flow, Mnetgen, CVRPLIB and Li and Lim. So far every measurement uses random instances or the EVE graph.
