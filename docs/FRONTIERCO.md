# FrontierCO conflict-graph experiment

## Protocol

Test whether a specialized deterministic bit-parallel branch-and-bound solver certifies more optima within five seconds than HiGHS and SCIP on four fixed FrontierCO MIS instances. Count a case only when the returned independent set passes feasibility checks and the global bound equals its size. Record elapsed time, status, witness, lower and upper bounds and search nodes. Report individual cases because four selected benchmarks provide limited coverage.

The fixed pilot uses `C125.9`, `brock200_2`, `hamming8-4`, and `gen200_p0.9_44` from the easy test split. This covers random, adversarial, structured and planted compatibility graphs in the 125–256 vertex range. Each MIP solver receives a five-second internal solve budget with one thread. The Rust solver has a one-million-node deterministic ceiling. Credit requires optimal status within five measured wall seconds for every method. Wall times include model construction for Python baselines and process startup for Rust. A solver that times out retains its incumbent and bound if supplied. The model is unweighted and both baselines use the original edge constraints.

Each file is downloaded from a pinned Hugging Face revision and checked by SHA-256 before parsing. The benchmark card labels the repository MIT. The original DIMACS graph files remain in the local input cache. Published objectives are used to check results after solving and are never supplied to any solver. [FrontierCO instances](https://huggingface.co/datasets/CO-Bench/FrontierCO/tree/e92b9d60757ac4a6274c4b27f40e03fc70c60061/MIS/easy_test_instances) · [Published objectives](https://huggingface.co/datasets/CO-Bench/FrontierCO/blob/e92b9d60757ac4a6274c4b27f40e03fc70c60061/MIS/config.py)

## Application and algorithm

In conflict-graph optimization, a vertex represents an item and an edge prohibits selecting its two endpoints together. Applications include compatibility-constrained selection, such as choosing mutually non-conflicting assets as one stage in a portfolio process. Asset weights, turnover, and exposure constraints belong to a later model. The four DIMACS cases are controlled computational tests for this graph layer.

The Rust method searches for a maximum clique in the complement graph. It uses bit-parallel candidate intersections and the published greedy coloring bound described by Prosser. Each color class can contribute at most one vertex to a clique. Lean proves the [coloring bound](../ColorBound.lean). Rust checks the search and interval on all 1,024 labeled five-vertex graphs. The best feasible solution and the unsearched branch bounds give an interval when the node limit is reached. [Prosser, 2012, §5](https://arxiv.org/abs/1207.4616)

## What the books contribute

| Reading | Application to the factory |
| --- | --- |
| Wagner, *Integer Optimization for Quantum Computing*, §§3.2–3.4 | Use a quantum heuristic for pricing inside classical column generation and retain exact pricing to certify termination. Wagner reports that simulated annealing outperformed quantum annealing on the evaluated routing setup. |
| Wagner, §§4.2–4.4 | Use classical relaxation information to shrink the QUBO before allocating quantum resources. |
| Alzalg, *Combinatorial and Algorithmic Mathematics*, §§4.4 and 12.3.2 | Use proper color classes for a clique bound. For a future Max-Cut experiment, the SDP relaxation provides a stronger baseline than a comparison against uniform sampling alone. |
| *Graphs and Combinatorial Optimization*, CTW 2023, paired matching chapter | Model paired workers and task-dependent costs directly. Reductions can exploit the size of one part of the bipartite graph. |
| *Quantum Computing and Supply Chain Management*, ch. 1 §§3 and 6 | Routing, scheduling and inventory provide application candidates. Use measured classical baselines and published routing data to evaluate the efficiency claims. |

## Current practice

Fleet routing services model capacity, delivery windows, driver shifts, breaks, and operating costs. FrontierCO's CVRP split offers conventional capacity-only benchmarks for Wagner's pricing experiment. Production validation needs richer constraints and a strong specialist baseline such as PyVRP. [Google Route Optimization API](https://developers.google.com/maps/documentation/route-optimization/overview) · [FrontierCO CVRP files](https://huggingface.co/datasets/CO-Bench/FrontierCO/tree/main/CVRP/easy_test_instances) · [PyVRP benchmarks](https://pyvrp.org/stable/setup/benchmarks.html)

For conflict graphs, qReduMIS uses Rydberg samples to guide repeated classical reductions. A controlled follow-up can supply those signals to branch ordering and compare against a classical signal under the same budget, while keeping the exact bounds. KaMIS and CliSAT are relevant specialist comparisons for large sparse conflict graphs and difficult dense complement graphs, respectively. [qReduMIS, 2026](https://doi.org/10.1103/nh3b-1wv5) · [KaMIS](https://github.com/KarlsruheMIS/KaMIS) · [Clique methods review, 2026](https://www.nature.com/articles/s42005-026-02606-7)

## Observed results

The table reports lower–upper objective bounds from the standalone pilot on Windows. Near-integer MIP bounds are rounded here for display.

| Instance | Rust | SciPy/HiGHS | SCIP |
| --- | ---: | ---: | ---: |
| C125.9 | 34–34 | 34–41 | 34–38 |
| brock200_2 | 12–12 | 9–22 | 8–23.16 |
| hamming8-4 | 16–16 | 16–16 | 16–16 |
| gen200_p0.9_44 | 39–65 | 37–44 | 44–44 |
| Optima certified within five wall seconds | 3 | 1 | 2 |

Post hoc, the Rust-to-SCIP warm-start and upper-cut probe left the planted case open at 39–44. The independent fallback then ran SCIP against the remaining budget and retained the strongest bounds from both stages. It certified all four in two runs. The planted case took 4.83 seconds on the first run and 1.82 seconds on the second. The second run fetched all four files from an empty cache. The pilot covers four synthetic graphs and generic MIP comparators. Specialist and quantum performance are unmeasured.
