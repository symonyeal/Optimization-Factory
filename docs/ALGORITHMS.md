# Algorithm choices for the network families

Each problem family gets three candidates, in order of preference. Choices favour methods that lead current computational studies and can be written as plain Rust array code without a framework. The local textbooks cover labelling, column generation, branch-and-price and knapsack symmetry. Speedup techniques and flow algorithms come from the primary papers listed. A choice is adopted only after it matches an exact baseline on every test pair and beats the incumbent on a named instance set.

| Family | 1st | 2nd | 3rd | Instances |
| --- | --- | --- | --- | --- |
| Point-to-point shortest path | Customizable contraction hierarchies (Dibbelt, Strasser and Wagner 2016), one nested-dissection order, cheap re-weighting per ship | Contraction hierarchies (Geisberger et al. 2008) | ALT (Goldberg and Harrelson 2005), built | DIMACS 9th challenge road graphs, EVE state graph |
| Resource-constrained shortest path | Bidirectional labelling with a dynamic halfway point (Righini and Salani 2006; Tilk et al. 2017) | Pulse algorithm (Lozano and Medaglia 2013) | Lagrangian bound and path ranking, with learned feasibility pruning (Ondei, Ceselli and Trubian, CTW 2023, pp. 135–150) | SPPRC pricing instances, EVE jump planner |
| Longest path | Directed acyclic graph: topological dynamic programming, exact and O(m) | General graph: MILP with lazy cycle-elimination cuts in the factory's branch-and-cut | Bounded length k: colour coding (Alon, Yuster and Zwick 1995) | Random and DIMACS graphs, against brute force |
| Minimum-cost flow | Network simplex with block-search pivoting (Király and Kovács 2012 study) | Cost-scaling push-relabel (Goldberg 1997) | Successive shortest paths with potentials, for small cases and as the test oracle | DIMACS NETGEN, GRIDGEN and GOTO, against LEMON and HiGHS |
| Multicommodity flow | Path-based column generation with shortest-path pricing (Wagner, ch. 3), branch-and-price for integer flows | Lagrangian relaxation with a bundle method (Frangioni and Gallo 1999) | Arc formulation solved by HiGHS interior point, as the baseline | Mnetgen and PDS |
| Routing with pickups, capacity and selection | Hybrid genetic search (Vidal 2022) | Adaptive large neighbourhood search (Ropke and Pisinger 2006) | Branch-price-and-cut with ng-route labelling (Baldacci, Mingozzi and Roberti 2011; Ropke and Cordeau 2009) | CVRPLIB X set, Li and Lim PDPTW, SCBench contracts |
| MILP presolve and strengthening | Presolve reductions from Achterberg et al. 2020: dominated columns, dual fixing, coefficient tightening, probing | Symmetry handling with orbitopes and sub-symmetry callbacks (Hojny et al., CTW 2023, pp. 95–113) | Knapsack cover, flow cover and MIR cuts, plus conflict analysis | MIPLIB 2017 subsets for each family |

Three faster methods were rejected. The deterministic O(m log^(2/3) n) single-source algorithm (Duan et al. 2025) and almost-linear minimum-cost flow (Chen et al. 2022) improve asymptotic bounds, but have not been shown to beat the methods above on practical graphs. Quantum and quantum-inspired heuristics from the supply-chain book were rejected because the factory's own QAOA trial gave no gain ([archive](../archive/quantum/README.md)).

## Fit with the factory

Each family is one Rust module over integer arrays, such as `routing`, `rcsp`, `flow`, `mcf` and `vrp`. Thin Python entries parse files, call the Rust executable and write results. Tests compare each algorithm with an exact oracle on random small cases, such as brute force, Floyd–Warshall or a HiGHS model. Benchmarks record instance hashes, settings, and both primal and dual bounds where the method gives them. HiGHS stays the LP engine. Its presolve runs before the factory's problem-specific reductions.
