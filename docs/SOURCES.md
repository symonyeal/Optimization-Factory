# Sources and data

## First experiment

- Koch et al., *The Quantum Optimization Benchmarking Library* (2026), section “Maximum independent set” and Table 2. Source for the instance, original model, and published optimum of 4. The hardware protocol uses additional parameter optimization and post-processing. [Paper](https://pmc.ncbi.nlm.nih.gov/articles/PMC13293884/)
- Krpan, Povh and Pucher, *Quantum computing and the stable set problem*, §3. Their adjacency-matrix formulation counts each unordered edge twice. Here the coefficient `λ` multiplies each unordered edge once. [Paper](https://arxiv.org/abs/2405.12845)
- Farhi, Goldstone and Gutmann, *A Quantum Approximate Optimization Algorithm* (2014), §I, equations 4–7. Source for the alternating phase and mixer operators. This experiment minimizes its cost sign convention. [Paper](https://arxiv.org/abs/1411.4028)

The [QOBLIB graph](https://github.com/ZIB-AOPT/QOBLIB/blob/55384509a610f040bea517a6c16079ce5c4edf0d/07-independentset/instances/mammalia-kangaroo-interactions.gph) and [optimum witness](https://github.com/ZIB-AOPT/QOBLIB/blob/55384509a610f040bea517a6c16079ce5c4edf0d/07-independentset/solutions/mammalia-kangaroo-interactions.opt.sol) are reproduced byte-for-byte under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The graph is from the Network Repository of Ryan A. Rossi and Nesreen K. Ahmed and has 17 vertices and 91 edges. [Original network record](https://graphdata.net/mammalia-kangaroo-interactions.php)

## Biq Mac library

Wiegele, *Biq Mac Library – A collection of Max-Cut and quadratic 0-1 programming instances of medium size* (2007). 343 instances, n = 20 to 500: Beasley, GKA and Billionnet–Elloumi QUBOs, and rudy Max-Cut graphs (G05, ±1 and weighted random graphs, 2D/3D toroidal and one-dimensional Ising chains). The archive `biqmac_all.tar.gz` and the optima table `biqmaclib.tex` were retrieved on 2026-12-10 and are pinned by SHA-256 in [biqmac_sources.json](../benchmarks/biqmac_sources.json); the PDF version of the table is no longer served. The table gives optima for 328 instances and bounds for 15 (bqp500, gka*f); the library notes that the bounds are not claimed to be the best known. [Library](https://biqmac.aau.at/biqmaclib.html)

## POLIP sched instances

ZIB's [POLIP library](https://polip.zib.de/maxcut/) lists 23 Max-Cut models `sched-N-4711` (N = 6 to 50 teams) for minimising breaks in a sports schedule: sparse graphs with ±1 weights, 15 to 1,225 vertices. The ZIMPL files were retrieved on 2026-12-10 and are pinned by SHA-256 in [polip_sources.json](../benchmarks/polip_sources.json). POLIP gives optimal values for N ≤ 26 and no primal or dual value for N ≥ 28. That the table is blank does not mean the values are unknown in the literature: Elf, Jünger and Rinaldi (2003) solved break minimisation through Max-Cut, and their results have not been checked against these files.

## SecureFinAI Lab Ising instances

[SecureFinAI-Lab/Ising_Model_Instances](https://huggingface.co/datasets/SecureFinAI-Lab/Ising_Model_Instances) on Hugging Face, licence OpenMDW-1.0 (permissive; the licence text must accompany redistributed copies, so the instances are not stored in this repository). A collection of Ising models gathered from about ten machine-learning and quantum-simulation papers, about 2.7 GB, mostly Monte Carlo spin samples. The 86 files registered in [ISING.md](ISING.md) come from three of those sources: deep reinforcement learning for spin-glass ground states (DRL), variational neural annealing (VNA) and a D-Wave study of 3D spin glasses (DWAVE). They were retrieved on 2026-12-10 at revision `cc015e0015a72534b9a8d62616e8e82ab243151d` and are pinned by SHA-256 in [ising_sources.json](../benchmarks/ising_sources.json). Files give `n m` then `i j J` with real `J`; no ground energies are included.

## SHOT and its test models

[SHOT](https://github.com/coin-or/SHOT) 2.0.0 (Lundell, Kronqvist and Westerlund, *The supporting hyperplane optimization toolkit for convex MINLP*, J. Glob. Optim. 84, 2022), EPL-2.0, runs as a separate program; nothing of it is linked or stored here. The official Windows build `SHOT-2.0.0-windows-x86_64.zip` (52,089,588 bytes, SHA-256 `de80291ba809abc17192e4f14b2c3115a1f813c2cdd662a092e08bea78985f79`) was retrieved on 2026-12-26; it brings its own HiGHS, Cbc and Ipopt.

Its source tree at tag v2.0.0 (commit `dede5e5bfebf2627ac1c12efb28e9d32e808a3e1`, folder `test/data/instances`) holds the models used in [Nonlinear models](MIP.md#nonlinear-models), with reference values: 82 `.nl` files of [MINLPTests.jl](https://github.com/jump-dev/MINLPTests.jl), and 108 files in OSiL form, 105 from [SHOT_benchmark_problems](https://github.com/andreaslundell/SHOT_benchmark_problems) with values of [MINLPLib](https://www.minlplib.org) and 3 from [AMPL MP](https://github.com/ampl/mp). The OSiL files were converted to `.nl` with a script outside the repository. Fifteen appear in two or three of its groups, byte for byte, which leaves 85 different models. None is stored here.

## MINLPLib

[MINLPLib](https://www.minlplib.org) is a public library of 1,633 nonlinear models with the best known points and bounds, 1,609 of them as `.nl` files. Retrieved on 27 December 2026 and kept outside the repository:

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `minlplib_nl.zip` | 198,690,481 | `84befd1ae362e39d2cb7fcdf268bbc842f4b581b5245fac7345812f4a0c97513` |
| `minlplib.solu` | 158,980 | `1e56fab3cd3715d3608aa412019f0109bd7a79a66d55ecb58cb0f8994a8284b4` |
| `instancedata.csv` | 704,625 | `d5d14fda6236564025f56b3b90e65b0165bfcaa34a409b29baceac249a72e2e3` |

The reader takes all 1,609 files, 52 of them binary and 6 with special ordered sets, whose number agrees with `instancedata.csv`. On all, the columns, rows, integer columns and sense agree with `instancedata.csv`, which names no sense for the three models without an objective.

## Max-Cut competitors

| Solver | Status here |
| --- | --- |
| SCIP 10 (PySCIPOpt), HiGHS (highspy) | Run on the edge formulation (`solvers.py`). |
| BiqBin (Gusmeroli et al. 2022) | Linux and MPI only; run on the hosted runner for the spin-glass held-out set before Actions was switched off. |
| [ScientificMaxcutSolver](https://github.com/CharJon/ScientificMaxcutSolver) (Charfreitag, Mallach and Mutzel) | Not built: SCIP 8.0.2, NetworKit, GCC-only flags; no native Windows build. Compared by published results only. |
| [MADAM](https://github.com/HrgaT/MADAM) (Hrga and Povh, parallel ADMM-based exact Max-Cut) | Not built: C variable-length arrays, MPI, SuiteSparse; needs GCC. Compared by published results only. |
| Rehfeldt, Koch and Shinano, *Faster exact solution of sparse MaxCut and QUBO problems* (MPC 2023) | No public code found; SCIP-Jack is available on request. Compared by published results only. [Paper](https://doi.org/10.1007/s12532-023-00236-6) |

## Method references

| Source | Use |
| --- | --- |
| Rendl, Rinaldi and Wiegele, *Solving Max-Cut to optimality by intersecting semidefinite and polyhedral relaxations*, Math. Program. 121 (2010) | SDP bound with triangle inequalities, vertex branching (`crates/discrete/src/sdp.rs`). |
| Hrga and Povh, *MADAM: a parallel exact solver for max-cut based on semidefinite programming and ADMM*, Comput. Optim. Appl. 80 (2021) | ADMM with slack, tolerance schedule, separation limits, pentagonal and heptagonal search. |
| Wen, Goldfarb and Yin, *Alternating direction augmented Lagrangian methods for semidefinite programming*, Math. Program. Comput. 2 (2010) | ADMM on the dual. |
| Higham, *Accuracy and Stability of Numerical Algorithms*, 2nd ed. (2002), Thm 10.3 | Backward error of Cholesky, used to certify eigenvalue bounds. |
| Rehfeldt, Koch and Shinano (MPC 2023) | Odd-cycle separation, triangle reductions, reduced-cost fixing, Kernighan–Lin. |
| Lange, Andres and Swoboda, *Combinatorial persistency criteria for multicut and max-cut*, CVPR 2019 ([arXiv 1812.01426](https://arxiv.org/abs/1812.01426)) | Edge persistency (dominant edge, triangle) tests. |
| Burer, Monteiro and Zhang, *Rank-two relaxation heuristics for max-cut*, SIAM J. Optim. 12 (2002) | Rank-two heuristic. |
| Achterberg, Koch and Martin, *Branching rules revisited*, Oper. Res. Lett. 33 (2005) | Pseudo-cost product branching. |

## Upstream implementation references

| Source | Use in this project |
| --- | --- |
| [QOBLIB](https://github.com/ZIB-AOPT/QOBLIB) | Canonical graph fixtures, published witnesses, and comparison protocol. |
| [SMU Quantum Optimization Algorithms](https://github.com/SMU-Quantum/quantum-optimization-algorithms) | Reference for later QAOA variants and comparisons. |
| [Classiq Library](https://github.com/Classiq/classiq-library) | Reference for an optional circuit synthesis adapter. |
| [QSolvers](https://github.com/DarkStarStrix/QSolvers) | Archived experimental catalogue for exploring TSP methods. |
| [Aeneas](https://github.com/AeneasVerif/aeneas/blob/main/documentation/aeneas-overview.md) | Candidate for linking selected Rust functions to Lean specifications when the code-level proof is warranted. |

## Local reading

| Supplied volume | Reading for the factory |
| --- | --- |
| Friedrich Wagner, *Integer Optimization for Quantum Computing* (2024) | Chapter 2 for gate-based computing and annealing, chapter 4 for QUBO and QAOA, and chapter 3 for routing. |
| Baha Alzalg, *Combinatorial and Algorithmic Mathematics* (2024) | Chapter 4 for graph terminology and chapter 12 for classical SDP comparisons, including Max-Cut. |
| Brieden, Siegle and Pickl (eds.), *Graphs and Combinatorial Optimization from Theory to Applications* (CTW 2023) | Problem-family candidates, including connected vertex cover and paired matching. |
| Hassan et al. (eds.), *Quantum Computing and Supply Chain Management* (2024) | Application context for routing, inventory, and workforce scheduling experiments. |
