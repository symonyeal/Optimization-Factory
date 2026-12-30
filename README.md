# Optimization Factory

Optimization Factory is an open-source Rust library for planning problems with hard rules: delivery routes,
power-plant schedules, supplier lists, portfolios. It returns a plan and, where it can, a proof that no better plan
exists. Before solving, it tests the model for shapes that a special method handles better, such as a flow network or
independent pieces, starts that method beside the standard solvers, and re-checks every answer against the original
model.

Website: **https://symonyeal.github.io/factory/**

This repository holds a Rust library of exact algorithms (Max-Cut branch-and-cut, network flows, contraction
hierarchies, hitting-set enumeration), a model layer over HiGHS and SCIP, a MIP portfolio that races solvers in
separate processes, and the applications built on them. Every application has its own folder and README.

## Results

Each section of the web page says what the tool is for, how it works, its result against the usual tool where a
fair one exists, and its limits. Its numbers are computed from
raw results or quoted from files in this repository, and the page build stops when a file no longer says them.

| Benchmark | Result | Code | Web page |
| --- | --- | --- | --- |
| Structure-first MIP allocation | On a generated transport model with 90,000 integer columns, 10.50 s without the allocator and 1.19 s with it; no two proofs disagree across the 22 models measured | [mip](crates/mip) | [results](https://symonyeal.github.io/factory/#allocator) |
| Biq Mac exact Max-Cut and QUBO | 42 sparse held-out instances certified by the factory in 60 s (SCIP: 34) | [discrete](crates/discrete) | [results](https://symonyeal.github.io/factory/#biqmac) |
| Large sparse spin glasses | 20 of 20 2D spin-glass instances certified; SCIP and HiGHS certified none | [discrete](crates/discrete) | [results](https://symonyeal.github.io/factory/#ising) |
| Independent set on FrontierCO graphs | 3 of 4 conflict graphs certified optimal within five seconds (SciPy/HiGHS 1, SCIP 2), before the post hoc fallback | [discrete](crates/discrete) | [results](https://symonyeal.github.io/factory/#frontierco) |
| Gurobi modeling examples | All 38 cases from Gurobi's modeling-examples run on the factory's model layer in `gate.py` | [examples](apps/examples) | [results](https://symonyeal.github.io/factory/#examples) |

Each application answers one question with the shared crates:

| Problem | Result | Code | Web page |
| --- | --- | --- | --- |
| Electric fleet routing and charging | E-n22-k4, E-n23-k3, E-n30-k3 and E-n33-k4 proved optimal; on E-n33-k4 the optimum, 840.15, is shorter than the published 869.89 | [fleet](apps/fleet) | [results](https://symonyeal.github.io/factory/#fleet) |
| Electricity clearing and pricing | FERC staff case: uplift falls from $1,690 under marginal pricing to $365 under convex-hull pricing | [power](apps/power) | [results](https://symonyeal.github.io/factory/#power) |
| Battery and solar supply chains | Five single points of failure in lithium-ion supply, all in China, if plants can switch chemistry | [supply](apps/supply) | [results](https://symonyeal.github.io/factory/#supply) |
| USDA food supplier panels | 30 of 40 baskets have no panel that survives any one supplier failure, because one product has a single approved supplier | [panels](apps/panels) | [results](https://symonyeal.github.io/factory/#panels) |
| Metabolic interventions in E. coli | 79.3% of search nodes on the combined-growth search sit in dead subtrees, not repeated states | [metabolic](apps/metabolic) | [results](https://symonyeal.github.io/factory/#metabolic) |
| Road routing with traffic updates | 1.5–12.5 core-hours per billion requests for the cheapest engine (RoutingKit CH) across ten measured Korean network sizes | [roads](apps/roads) | [results](https://symonyeal.github.io/factory/#roads) |
| Return hypergraphs of US stocks | 0.71% higher mean a year for minimum CVaR with hypergraph rows (0.57% net); t = 1.33, not distinguishable from zero | [hyperport](apps/hyperport) | [results](https://symonyeal.github.io/factory/#hyperport) |
| Verifiable quantum circuit compilation | 42 Toffolis per GF(2^12) product in the subfield-interpolation scheme, down from 63 for kickmix's recursive Karatsuba | [vqcc](apps/vqcc) | [results](https://symonyeal.github.io/factory/#vqcc) |
| Hypergraph dualization (MSc thesis) | Frequency bound ε(7) = 3/7 proved, attained by the Fano plane | [dualization](apps/dualization) | [results](https://symonyeal.github.io/factory/#dualization) |
| Sparse portfolio optimization | 37.56% largest fall from a peak for the best of three optimised mixes of 12 US industry portfolios, against 49.55% for equal weights, though equal weights ended with more wealth. Solver values agree with independent recomputation (CVaR to 4 × 10⁻¹⁷); the individual-stock test waits on CRSP data | [portfolio](apps/portfolio) | [results](https://symonyeal.github.io/factory/#portfolio) |

## How a method is chosen

Before a race, `mip` tests the model as read for exact properties, each with a witness: an integral relaxation
(network matrix, interval or laminar unit rows, balanced set rows), independent or identical blocks, linking rows, a
Benders split and convexity. The method built for a property starts first. Its answer is replayed on the original rows
and joined with the general solvers' race, so a property can change how long a solve takes but not what it reports.
The idea comes from MIT Lu Lab's [Agentic Solver](https://mit-lu-lab.github.io/agentic-solver/).
[Structure and allocation](docs/MIP.md#structure-and-allocation) gives the tests, the switches and the measurements,
including where the allocator is slower.

## Get started

Use Rust 1.99.1, Python 3.14.3 and the Lean release in [lean-toolchain](lean-toolchain). The default build compiles
HiGHS with CMake and a C++ compiler, and `lp` downloads the prebuilt SCIP 10.0.2 on its first build.

```bash
git clone https://github.com/symonyeal/Optimization-Factory.git
cd Optimization-Factory
python -m pip install -r requirements.txt
cargo build --workspace --release --locked
python gate.py
```

`gate.py` is the full check (format, lint, tests, the example cases, the Lean proofs and the applications' gates); it
needs Node, Python Playwright and a browser and fetches the fleet instances. Run `git config core.hooksPath hooks`
once per clone so that `hooks/pre-push` runs it before every push; settings for one machine go in the untracked
`hooks/env.sh`. `python site.py` and then `python home.py` build the web pages in `site/`.
The [guide](docs/GUIDE.md) lists every algorithm and folder, the `factory` commands and how to rerun each benchmark.
Write-ups of the projects are on [symonyeal.github.io](https://symonyeal.github.io/).

## Citation

```bibtex
@misc{islam2026factory,
  title        = {Optimization Factory},
  author       = {Islam, Saimon Y.},
  year         = {2026},
  howpublished = {\url{https://github.com/symonyeal/Optimization-Factory}}
}
```

## Licence

The [MIT licence](LICENSE) covers the shared crates. [Supplier panels](apps/panels/LICENSE) retains GPL-3.0-or-later. The MIT crates have no dependency on that application. `apps/examples` is Apache-2.0 because its cases derive from Gurobi's Apache-licensed modeling-examples ([NOTICE](apps/examples/NOTICE)). [Hypergraph dualization](apps/dualization/LICENSE) retains GPL-3.0. `apps/supply` and `apps/vqcc` came without a licence file and have none here.
