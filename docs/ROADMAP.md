# Assessment and product roadmap

Written 19 December 2026 against main 1c449bb. Not independently reviewed. Figures from the MIPLIB runs
come from `G:\Factory\work\miplib` (plan 20261215-mip-benchmark); method claims are the cited authors'
own, not measured here.

## Where the factory stands

**Consolidation is complete.** GitHub and the local clone held the same main (30e2b82) on 19 December.
Supply-Chain-Cuts, VQCC-Optimization and Hypergraph-Dualization no longer exist on GitHub; their history
lives in `apps/supply`, `apps/vqcc` and `apps/dualization`. The only unmerged work was the reviewed MIP
repair from the 18 December campaign, now commit 1c449bb.

**Strengths.**

- Every answer is checked. Incumbents are replayed on the original model, dual bounds are combined
  across arms, and Portfolio refuses to write results from a dirty tree. A solver product can be
  built on this design without changing it.
- The repository covers a wide range: exact Max-Cut (cycle LP and SDP), network optimization,
  minimal transversals with FK-A/FK-B duality, elementary modes, and eleven applications with
  pinned results.
- One Rust workspace with a single gate.

**Weaknesses that matter for a product.**

| # | Finding | Evidence |
| --- | --- | --- |
| 1 | The MIP portfolio solved 160 of 240, with 3 wrong, using 4 single-thread arms at 7200 s. Mittelmann's table of 20 November 2026 (12 threads, perturbed instances, not matched) puts that between HiGHS's two columns (158 and 179) and below FiberSCIP (173) and COPT (225). | `full-7200.jsonl`, `mittelmann-12threads.res` |
| 2 | The portfolio races two engines, HiGHS and SCIP, and they share no information. The published evidence on whether racing seeds scales is inconclusive. | research-2026-12-15.md §1 |
| 3 | The 80 failures fall into a few patterns. In the largest, every SCIP arm stopped before 3600 s on 23 large models, so HiGHS ran on alone; memory is the likely cause but is not confirmed. | [MIP-FAILURES.md](MIP-FAILURES.md) |
| 4 | 1c449bb closes at a relative gap of 1e-9 and treats contradictory reports as conflicts. The cost in solved instances has not been measured at scale; a 12-run paired check found no change in proof status. binkar10_1 is still wrong at this closure, because its HiGHS incumbent misses the optimum by 0.82 and its dual bound lies above the optimum. | docs/MIP.md; 18 December campaign report (benchmark machine) |
| 5 | Two HiGHS builds are in use: 1.16 in the workspace and a vendored 1.12.0 in `apps/supply`. | Cargo.toml; `apps/supply/crates/sc-model/README.md` |
| 6 | Licenses are mixed. `apps/panels` and `apps/dualization` are GPL-3.0, so a single product binary that links them would be GPL. `apps/supply` and `apps/vqcc` have no license file. | LICENSE files, README |
| 7 | The only interfaces are a CLI and JSON. There is no Python package, no modeling-language bridge (Pyomo, JuMP, linopy) and no service API. | crates/cli |
| 8 | Runbooks have drifted from the code. `pf` takes its root from the working directory unless `--root` is given, so a run from the repository root uses the wrong root and refuses to write bundles. | apps/portfolio/src/storage.rs, main.rs |
| 9 | The machine has 8 cores (16 threads), 28 GB of RAM and no NVIDIA GPU, so GPU methods can only run in the cloud. | `Win32_Processor`, missing `nvidia-smi` |

## Methods on GitHub that can materially help

The ranking orders methods by how directly they address the failures, divided by effort. The
"Claimed result" column reports the authors' own results, not gains measured on this portfolio. Each
method enters as an arm or a stage behind the existing replay check, so none can produce a wrong
answer that goes undetected.

| Rank | Method and source | Addresses | Claimed result | License, activity | Effort |
| --- | --- | --- | --- | --- | --- |
| 1 | **Local-MIP**, a local-search MIP solver ([shaowei-cai-group/Local-MIP](https://github.com/shaowei-cai-group/Local-MIP); CP 2024, AIJ 2025) | 3 | 4 new records on open MIPLIB instances (CP 2024 paper) | MIT, pushed 2026-12-05 | S: run as a process arm and replay its point |
| 2 | **Feasibility Jump**, a weighted-violation jump heuristic ([sintef/feasibilityjump](https://github.com/sintef/feasibilityjump); Luteberget and Sartor, MPC 2023) | 3 | fast first solutions without an LP | MIT, pushed 2026-09-25 | S: C++ header, call through FFI or run as a process |
| 3 | **Incumbent sharing and cutoff rows** (already candidate C in the research note) | 2 | removing in-solver solution exchange cost SCIP 124 → 115 proofs (Mexi and Rehfeldt; SCIP 11 pre-release, 10 threads, 600 s; not checked against the paper) | own code | S–M |
| 4 | **SCIP 10 exact mode with VIPR certificates** ([SCIP 10 docs](https://scipopt.org/doc/html/EXACT.php), [scipopt/vipr](https://github.com/scipopt/vipr)) | 4 | rational MILP solve, with a certificate that an independent checker verifies. With cut separation on, the certificate must first be completed with `viprcomp`. | SCIP is Apache-2.0; exact mode needs GMP, MPFR, Boost and an exact LP solver | M: a `certify` stage after a 1e-4 closure |
| 5 | **HiGHS interior point (IPX, HiPO) and PDLP**, with crossover; versions to be confirmed against the HiGHS changelog | the 6 models that never left the root ([MIP-FAILURES.md](MIP-FAILURES.md) §2); large LPs in roads, power and mcf | new solvers inside the HiGHS already linked | MIT | S: option change, then a paired benchmark |
| 6 | **NVIDIA cuOpt**: GPU PDLP and GPU primal heuristics ([NVIDIA/cuopt](https://github.com/NVIDIA/cuopt)) | 3 | 4 open MIPLIB instances improved (NVIDIA developer blog, seen only in search results) | Apache-2.0, pushed 2026-12-18; needs an NVIDIA GPU | M: a remote arm on a cloud GPU |
| 7 | **Predict-and-search** (ConPaS, ICML 2024), which learns from past solutions of recurring instance families | power unit commitment, fleet and portfolio rebalancing | better solution quality and speed than earlier ML methods, as claimed by the authors | no official repository found in a web search on 19 December 2026 | L: only where instances recur |
| 8 | **PartiMIP domain splitting** (CP 2025) | 2 | gains at 128 cores | — | L: wait for more cores |

Not recommended: learned configuration selection (BenLOC reports 2.69 % gain) and more permutation-seed arms.

### What changes for weakness 4

Restore the arms to MIPLIB's 1e-4 closure. When an instance closes, accept the answer only if either:

- a second engine's dual bound agrees with it, or
- for answers to be published, SCIP exact mode with a VIPR check (method 4) confirms it.

Measure this against 1c449bb on the development set (253 training models). Both variants must have
zero wrong grades.

## Product path

The product is **certified optimization**: each answer comes with a replayed point, a combined bound,
and the engine, versions and input hashes that produced them. Commercial solvers do not return this.

1. **Core release.** Build one `factory` binary and a Python wheel (PyO3, maturin) under MIT. Leave
   the GPL apps out. Expose `solve(model) -> {point, bound, status, certificate}` for MPS and LP files
   and for `lp::Model`. Publish a versioned JSON certificate schema. Move `apps/supply` onto the
   workspace HiGHS (weakness 5).
2. **Interfaces.** Write a linopy or Pyomo writer to MPS, and a MathOptInterface wrapper later. Add
   an MCP and HTTP server around `mip`, `lp`, `transversal` and `qubo`. This is the planned "kernels as
   harness tools" phase: an agent's solver calls return certificates rather than unchecked numbers.
3. **Engine work** in the order set by the failure analysis
   ([MIP-FAILURES.md](MIP-FAILURES.md), Order of work):
   1. memory-aware arm planning;
   2. a primal arm (CP-SAT or SAT by rule, then FJ or Local-MIP);
   3. a root-LP arm;
   4. an exact reader and point repair;
   5. thread reallocation and sharing;
   6. the 1e-4 closure with certification.

   Each change is a paired run on the development set with zero wrong grades. Only after all of them
   are in, rerun the 240-instance benchmark at a matched setup.
4. **Distribution.** Tagged releases with prebuilt Windows and Linux binaries, a Docker image, and
   the results page generated from admitted runs. An optional cloud GPU arm (cuOpt) for paid
   workloads.

### First experiment

**Memory-aware arm planning.** Measured 2026-12-20, one run per setting: the rerun passes (6
solved against 4, 0 wrong, on 79 development models) and stays on. The third setting ran HiGHS
seeds in place of the missing root-LP arm, and root-LP completion was not recorded; details in
MIP-FAILURES, finding 1. Started 2026-12-19 (f77e57d). Each arm record now names the limit that
stopped it, and a race whose SCIP arms all stop on memory reruns the first one with the whole
budget. The rerun rule has no fitted parameter. Its diagnosis used benchmark models (MIP-FAILURES,
finding 1), so its effect must be measured on the development models. On the development models
with more than 1 M nonzeros, compare three settings at the same total memory and core count:

- three SCIP arms sharing the budget, as in the baseline;
- the same, with the rerun;
- one SCIP arm given the whole budget, with the freed cores running a root-LP arm.

Admission requires 0 wrong grades and, in addition, either more proofs or more models whose root
LP completes.

**Leakage rule:** do not use any of the 240 benchmark instances.
