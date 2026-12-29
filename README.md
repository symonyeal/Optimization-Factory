# Optimization Factory

A Rust solver library for discrete optimization: exact Max-Cut, QUBO and maximum independent set, exact network optimization (shortest, longest and resource-constrained paths, minimum-cost flow, multicommodity flow) and heuristic pickup-and-delivery routing; a general LP/MILP/QP model layer over HiGHS and SCIP, tested on 38 Gurobi modeling examples. Python adapters download benchmark sets, run competing solvers and check every witness. Lean covers selected mathematical steps ([scope](docs/METHOD.md)).

For Max-Cut, use `qof-auto` to select the cycle LP or the dense SDP bound. Compare against `qof` (cycle LP), `scip` and `highs` under the same budget. See the [solver review](docs/REVIEW.md) for limitations and the [archived quantum experiments](archive/quantum/README.md) for replay instructions.

For linear mixed-integer models, `mip` races HiGHS, SCIP, CP-SAT and SAT configurations on every core and runs the MIPLIB 2017 benchmark with graded, replayed results ([Portfolio MIP](docs/MIP.md)). [Agentic MIP](docs/AGENTIC-MIP.md) covers binary probing, a paired MIPLIB experiment and the Hyperport integration points. The [roadmap](docs/ROADMAP.md) assesses the factory and ranks the external methods to adopt next.

## Algorithms

Every algorithm below is written in this repository. The exact ones are tested against an exact method (enumeration, Floyd–Warshall, a second algorithm or a HiGHS model); the heuristics (local search, annealing, ALNS) are tested to never beat the optimum and to reach it on most small instances; `rng` is pinned to values from an independent Python implementation. [Network algorithms](docs/ALGORITHMS.md) and [Method](docs/METHOD.md) give the oracles and measurements.

| Problem | Algorithm | Module |
| --- | --- | --- |
| [Quadratic assignment](docs/QAP.md) | Integer Gilmore–Lawler bound, Hungarian dual prices and parallel exact search on QAPLIB matrices | [`qap`](crates/discrete/src/qap.rs) |
| Weighted Max-Cut, exact | Branch-and-cut over the cycle relaxation, safe dual bound, best-bound node order, parallel workers (Barahona, Jünger and Reinelt 1989; Liers et al. 2004) | `branch` |
| Max-Cut cuts and heuristics | Exact odd-cycle separation on the doubled graph (Barahona and Mahjoub 1986); heuristics: spanning-tree rounding, relaxation-guided shrinking, local search, simulated annealing | `maxcut` |
| Max-Cut, dense | Semidefinite bound with odd-clique inequalities by ADMM, certified by a Cholesky bound on λmax; branch-and-bound on vertices (Rendl, Rinaldi and Wiegele 2010; Hrga and Povh 2021) | `sdp` |
| Max-Cut preprocessing | Isolated-vertex, dominant-edge, degree-two and triangle rules, each with a lifting step | `reduce` |
| Integer QUBO | Exhaustive enumeration and depth-first branch-and-bound with a termwise bound | `qubo` |
| Maximum independent set | Bit-parallel maximum-clique search on the complement (Prosser 2012) | `mis` |
| Shortest path | Dijkstra, bidirectional Dijkstra, ALT with farthest landmarks (Goldberg and Harrelson 2005) | `graph`, `routing` |
| Shortest path, many cost profiles | Customizable contraction hierarchies with a minimum-degree order (Dibbelt, Strasser and Wagner 2016) | `cch` |
| Minimum-cost flow | Primal network simplex with a strongly feasible tree and block pricing; successive shortest paths as a cross-check | `flow` |
| Multicommodity flow | Path column generation in two phases (LP); branch-and-price with divergence branching for one path per commodity (Barnhart, Hane and Vance 2000) | `mcf` |
| Resource-constrained shortest path | Bidirectional labelling with a halfway point and dominance (Righini and Salani 2006) | `rcsp` |
| Longest simple path | Reachability pruning; dynamic programme if acyclic, otherwise MILP with lazy cycle cuts | `longest` |
| Selective pickup and delivery, capacitated routing | Adaptive large neighbourhood search (Ropke and Pisinger 2006), a heuristic | `vrp` |
| Minimal transversals (hitting sets) | MMCS enumeration with twin reduction and a size bound (Murakami and Uno 2014); Berge's algorithm; FK-A and FK-B duality tests and dualization (Fredman and Khachiyan 1996) | `transversal` |
| Hypergraph ranking | Zhou's normalized operator and ranking (Zhou, Huang and Schölkopf 2006) | `hyper` |
| General LP, MILP, QP, MINLP | Models are built here and solved by HiGHS (linear, convex QP) or SCIP (nonconvex, MIQP, general nonlinear); lexicographic objectives; an independent solution check | `lp` |
| Dantzig–Wolfe decomposition | Branch-price-and-cut on given or detected blocks, by GCG 4.0.2 ([notes](docs/MIP.md#dantzigwolfe-arm)) | `lp` `Model::dw` |
| Benders decomposition | Branch-and-cut on a master of the integer and shared columns; parallel block LPs, in-out cuts at the root, cut right sides recomputed by weak duality (Benders 1962; Fischetti, Ljubić and Sinnl 2017; [notes](docs/MIP.md#benders-arm)) | `lp` `Model::benders` |
| Nonlinear models from `.nl` files, portfolio | The same race with SCIP and [SHOT](https://github.com/coin-or/SHOT) as engines ([notes](docs/MIP.md#nonlinear-models)) | `lp` `Model::nl`, `mip` |
| Linear MIP from MPS, portfolio | Arms (HiGHS, SCIP, with settings, GCG, Benders, CP-SAT, or Glucose SAT) race in separate processes; incumbents replayed on the original model, dual bounds combined across arms; MIPLIB benchmark runner and grader | `mip` |
| Elementary flux modes | Double description in exact integer arithmetic with a combinatorial adjacency test (Fukuda and Prodon 1996) | `apps/metabolic` `dd` |
| Random numbers for the heuristics and tests | xorshift64* (Vigna 2016) | `rng` |

## Written here and taken from libraries

- **Written here:** every algorithm in the table, the command-line program, the benchmark adapters and checkers, and the Lean proofs.
- **HiGHS** (through the `highs` crate) solves the linear programs inside `branch`, `mcf` and `longest`. This repository writes the formulations, cuts, pricing and branching; HiGHS solves each LP or MILP.
- **`lp`** builds general models (sparse rows, optional quadratic and other nonlinear terms) and sends them to HiGHS when linear or convex QP and to **SCIP** (through `russcip`, bundled SCIP 10.0.2) otherwise. The network and Max-Cut modules keep the `highs` crate because they add rows and columns to a live LP; both link the one HiGHS 1.16.1 from `highs-sys`.
- **faer** supplies the dense linear algebra for `sdp`; **rayon** runs the parallel loops; **serde_json** reads the example data.
- **SCIP, HiGHS, D-Wave samplers and SciPy** (Python) are the competing solvers in the benchmarks, not parts of the factory.

## Where things are

| Path | Contents |
| --- | --- |
| `crates/base` | The shared digraph, label-setting search (`graph`) and random stream (`rng`) |
| `crates/net` | Network modules: `routing`, `cch`, `flow`, `mcf`, `rcsp`, `longest`, `vrp`; `examples/route_bench.rs` |
| `crates/discrete` | Max-Cut, QUBO and independent set: `branch`, `maxcut`, `sdp`, `reduce`, `qubo`, `mis` |
| `crates/finance` | Portfolio and Hyperport share CVaR. Wealth and delisting returns need no solver. Enable `estimation` for moments, shrinkage and regression or `evaluation` for performance and inference. |
| `crates/lp` | The model type `Model`, `solve` (HiGHS or SCIP), lexicographic objectives and the solution check `viol` |
| `crates/hyper` | Weighted hypergraphs: Zhou's ranking operator, hMETIS export |
| `crates/transversal` | Minimal transversals (hitting sets): MMCS (Murakami and Uno 2014) with twin reduction, a checker and a search census; Berge, the FK-A and FK-B duality tests (Fredman and Khachiyan 1996) and dualization on fixed-width bitsets |
| `apps/metabolic` | Minimal cut sets of metabolic networks: elementary modes by exact double description, MMCS on `transversal`, the `mcs` program, census report and frozen results ([README](apps/metabolic/README.md)) |
| `apps/power` | Unit commitment, locational marginal, convex-hull and approximate prices, uplift and settlement on small electricity systems (`ecp`, [README](apps/power/README.md)) |
| `apps/portfolio` | Cardinality-constrained portfolio selection and index tracking, evaluated by long-horizon wealth creation (`pf`, [README](apps/portfolio/README.md)) |
| `apps/fleet` | Electric-vehicle routing and bus charging with certified bounds (`efo`, [README](apps/fleet/README.md)) |
| `apps/roads` | Shortest paths on city road networks with traffic updates (`route`, [README](apps/roads/README.md)) |
| `apps/panels` | Minimum supplier panels and certified alternatives under supplier failure (`srl`, GPL-3.0-or-later, [README](apps/panels/README.md)) |
| `apps/examples` | 38 cases from Gurobi's modeling-examples on `lp` and `hyper`, the `mmi` program and their data (Apache-2.0; [README](apps/examples/README.md)) |
| `apps/hyperport` | Return hypergraphs of US stocks (co-movement and joint-tail hyperedges, Zhou spectral clusters) inside cardinality-constrained CVaR MILPs, backtested on the CRSP daily file (`hp`, [README](apps/hyperport/README.md)) |
| `apps/supply` | Minimal disruption sets in battery and solar supply chains, capacity optimization and risk estimates; its own Cargo workspace on HiGHS 1.12 ([README](apps/supply/README.md)) |
| `apps/vqcc` | MILP, MINLP and combinatorial search for the Verifiable Quantum Circuit Compilation benchmarks ([README](apps/vqcc/README.md)) |
| `apps/dualization` | Hypergraph dualization and symmetry: Fredman-Khachiyan algorithms, MSc thesis research and Lean 4 proofs (GPL-3.0, [README](apps/dualization/README.md)) |
| `crates/cli` | The `factory` program: argument handling (`main.rs`), the network commands (`network.rs`) and the text-file reader (`text.rs`) |
| `crates/*/tests/` | Rust tests against exact oracles (`crates/discrete/tests/common` holds shared helpers) |
| `tests/` | Python tests (`test_*.py`) |
| `*.lean`, `lakefile.toml` | Lean proofs of selected steps (odd-cycle validity, safe bound, QUBO pruning, independent-set penalty, colour bound) |
| `*.py` | Benchmark adapters (`biqmac.py`, `ising.py`, `spinglass.py`, `polip.py`, `frontierco.py`), the solver runner (`solvers.py`), the results page (`site.py`) and the EVE planners |
| `benchmarks/` | Pinned source lists and hashes for every downloaded instance set |
| `docs/` | Method, protocols, sources and the network-algorithm record |
| `archive/quantum/` | The archived quantum experiments |
| `gate.py` | The full check: format, lint, tests, build, the example cases, Lean, Python, and the gates of `apps/supply`, `apps/vqcc` and `apps/dualization` |

## Setup

Use Rust 1.99.1, Python 3.14.3 and the Lean release in [lean-toolchain](lean-toolchain).

```text
python -m pip install -r requirements.txt
cargo build --workspace --release --locked
```

The default build compiles HiGHS with CMake and a C++ compiler (`.cargo/config.toml` sets `CL=/O2` for MSVC); `lp` downloads the prebuilt SCIP 10.0.2 on its first build. Set `LIBCLANG_PATH` to the directory containing libclang if bindgen cannot find it.

On Linux and macOS, omit the executable's `.exe` suffix.

## Command line

`target/release/factory` takes one command. `--maxcut`, `--sdp`, `--anneal`, `--shrunk` and `--mcf` need the default `lp` feature. The input formats are described at the top of [crates/cli/src/network.rs](crates/cli/src/network.rs); vertices are one-based.

| Command | Does |
| --- | --- |
| `GRAPH PENALTY` | QUBO search for a maximum independent set on a GPH graph |
| `--mis GRAPH NODE_LIMIT` | Maximum independent set by clique search |
| `--maxcut GRAPH SECONDS SHRINK ANNEAL NODES THREADS` | Exact Max-Cut by branch-and-cut |
| `--sdp GRAPH SECONDS NODES THREADS [PARTS]` | Exact Max-Cut by the SDP branch-and-bound |
| `--anneal GRAPH SECONDS TARGET THREADS` | Max-Cut by annealing restarts |
| `--shrunk GRAPH SECONDS SHRINK` | Branch-and-cut that records the shrunk QUBOs |
| `--path GRAPH S T METHOD` | Shortest path; METHOD is `dijkstra`, `bidirectional`, `alt` or `cch` |
| `--longest GRAPH S T` | Longest simple path |
| `--flow FILE` | Minimum-cost flow (DIMACS format) |
| `--mcf FILE MODE` | Multicommodity flow; MODE is `lp` (LP relaxation) or `integer` (one path per commodity) |
| `--rcsp FILE S T` | Resource-constrained shortest path |
| `--vrp FILE ITERATIONS SEED` | Pickup-and-delivery routing by ALNS |

## Run the Hugging Face conflict-graph benchmark

The [FrontierCO experiment](docs/FRONTIERCO.md) downloads four pinned DIMACS graphs into the input directory and compares Rust, SciPy/HiGHS and SCIP. A cache containing the same verified files supports an offline run. Run this after the setup above, using the directory you want to hold the data and results.

```text
python frontierco.py --engine target/release/factory.exe --inputs DATA --output DATA/pilot.json
python frontierco.py --engine target/release/factory.exe --inputs DATA --output DATA/hybrid.json --hybrid
```

The second command tests a Rust-to-SCIP fallback identified during the pilot.

## Run the Biq Mac library

`biqmac.py` downloads the pinned [Biq Mac library](docs/SOURCES.md#biq-mac-library), turns each QUBO into a Max-Cut graph with one extra vertex, and runs any solver in `solvers.py` on the development or held-out part of the 343 instances ([protocol](docs/BIQMAC.md)). Runs resume after an interruption; `--jobs` solves several one-core runs at once. `check` evaluates every witness on the original file and compares certified values with the library's table.

```text
python biqmac.py fetch DATA
python biqmac.py run DATA qof dev --seconds 60 --jobs 6 --engine target/release/factory.exe
python biqmac.py check DATA
```

## Run the large spin glasses

`ising.py` downloads 86 pinned spin glasses with 1,000 to 8,000 spins from a [Hugging Face collection](docs/SOURCES.md#securefinai-lab-ising-instances), scales the real couplings to integer Max-Cut weights, and runs the same solvers ([protocol](docs/ISING.md)). The data has no known ground energies, so `check` compares the solvers' witnesses and bounds with each other and `summary` reports certificates, gaps and best states per group.

```text
python ising.py fetch DATA
python ising.py run DATA qof --seconds 300 --jobs 6 --engine target/release/factory.exe
python ising.py check DATA
python ising.py summary DATA
```

## Plan EVE routes, cargo and contracts

`did_he_say_jump.py` and `hauling.py` are command-line entries for the SCBench [jump planner](https://www.scbench.ai/problems/eve_jump_planner) and [route planner](https://www.scbench.ai/problems/eve_route_planner) problems at scb-problems revision 9cd9ca3. `eve.py` reads the static data export. `cargo_plan.py` plans cargo manifests by dynamic programming over resource labels. `contracts.py` selects and routes contracts. On 2026-12-14 the jump planner passed all 31 published cases. The route planner passed 37 of 41. In three of the four failures our plan is feasible and faster or more profitable than the expected output. In the fourth, the expected output loads one contract twice.

## Network benchmark

`crates/net/examples/route_bench.rs` times every shortest-path method on a graph file and checks that all costs agree. On the EVE gate state graph (13,776 states, 2,000 random pairs), a query settles 6,791 vertices with Dijkstra, 454 with ALT and 467 with CCH; the median of five laptop runs is 704 µs, 265 µs and 120 µs per query.

```text
cargo run --release -p net --example route_bench -- GRAPH.txt 2000 16
```

## Check a change

```text
python gate.py
```

[Method](docs/METHOD.md) describes the algorithms, theorem scope and metrics. [Working contract](CLAUDE.md) and [Sources](docs/SOURCES.md) give the experiment rules and provenance.

## Application reports

Run `python site.py` and then `python home.py` from the root and open `site/index.html`: the factory's homepage, with
a band per benchmark and application and the allocator's measurements. `home.py` stops when a quoted number is no
longer in its source file. `site/spinglass.html` holds the spin-glass results. The road and supplier dashboards work locally.
The other links lead to the application documentation. Run `python gate.py` from the root with Node, Python
Playwright and a browser installed. The fleet check downloads the seven pinned E instances on first use and
checks each SHA-256 digest. The original portfolio results retain their source revision.

## Licence

The [MIT licence](LICENSE) covers the shared crates. [Supplier panels](apps/panels/LICENSE) retains GPL-3.0-or-later. The MIT crates have no dependency on that application. `apps/examples` is Apache-2.0 because its cases derive from Gurobi's Apache-licensed modeling-examples ([NOTICE](apps/examples/NOTICE)). [Hypergraph dualization](apps/dualization/LICENSE) retains GPL-3.0. `apps/supply` and `apps/vqcc` came without a licence file and have none here.

## Projects built on the factory

Each application answers one question with the shared crates. The results are copied from each application's README; the [project pages](https://symonyeal.github.io/) give the full write-ups.

| Project | Question | Factory code used | Result |
| --- | --- | --- | --- |
| [Electric Fleet Optimization](apps/fleet/README.md) | When and where should electric vans and buses recharge, and how far is each plan from optimal? | `lp`, `net`: column generation with rounded capacity cuts, Lagrangian bounds | E-n22-k4, E-n23-k3, E-n30-k3 and E-n33-k4 proved optimal; on E-n33-k4 the optimum, 840.15, is shorter than the published 869.89 |
| [Supply Chain Cuts](apps/supply/README.md) | Which losses of one country's output would cut world battery or solar production by 25%? | Recourse LP, interdiction MILP, minimal cut sets enumerated three independent ways | Five single points of failure in lithium-ion supply, all in China, if plants can switch chemistry |
| [Resilient Supplier Panels](apps/panels/README.md) | Which USDA food suppliers keep every product covered if any one supplier fails? | `transversal`: branch and bound, Berge, FK-B and MMCS | 30 of 40 baskets have no such panel, because one product has a single approved supplier |
| [Hypergraph Dualization](apps/dualization/README.md) | MSc thesis: how does symmetry affect the Fredman–Khachiyan dualization algorithms? | `transversal`: FK-A and FK-B; Lean 4 proofs | Frequency bound ε(7) = 3/7 proved, attained by the Fano plane |
| [Minimal Metabolic Interventions](apps/metabolic/README.md) | Which reaction knockouts block a target function in E. coli, and where does the search spend its time? | `transversal`: MMCS; exact double description | 79.3% of search nodes on the combined-growth search sit in dead subtrees, not repeated states |
| [Electricity Clearing and Pricing](apps/power/README.md) | How much side payment (uplift) does each electricity pricing rule leave, with the same dispatch? | Unit commitment MILP; marginal, convex-hull and average-incremental-cost prices | FERC staff case: uplift falls from $1,690 under marginal pricing to $365 under convex-hull pricing |
| [Sparse Portfolio Optimization](apps/portfolio/README.md) | Does picking at most K stocks by optimization beat picking them at random? | `lp`: mean-variance, CVaR, absolute-deviation and index-tracking models | Solver values agree with independent recomputation (CVaR to 4 × 10⁻¹⁷); the investment test waits on CRSP data |
| [Road routing](apps/roads/README.md) | How fast are shortest paths on city road networks under traffic updates? | `net`: Dijkstra, ALT, customizable contraction hierarchies | See the application README |
| [Return hypergraphs](apps/hyperport/README.md) | Do co-movement hypergraphs of US stocks improve cardinality-constrained CVaR portfolios? | `hyper`, `lp`: Zhou spectral clusters in CVaR MILPs | See the application README |
| [VQCC](apps/vqcc/README.md) | MILP, MINLP and combinatorial search for the Verifiable Quantum Circuit Compilation benchmarks | `lp` | See the application README |
| [Modeling examples](apps/examples/README.md) | 38 cases from Gurobi's modeling-examples, solved on the factory's model layer | `lp`, `hyper` | All 38 cases run in `gate.py` |
