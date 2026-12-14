# Public benchmark run: all OR-Library cases and MINLPLib portfolio instances

Registered on 10 December 2026, before the run. [PLAN](PLAN.md) is unchanged; this run tests the implementation on public data and makes no empirical claim about CRSP stocks.

## Question

How far does the HiGHS and SCIP stack get on the public finance instances, at the largest sizes the libraries offer? Two sets:

1. **OR-Library.** Every case `pf bench` defines (`bench::cases`). Before this run, only the port1 and indtrack1 cases had bundles; this adds G1 on port2 to port5, RQ5 on port1 to port5 at K = 5 and 10 (port1 at K = 5 already ran), the Chang comparison on port1, F2 and F3 at K = 10, F4 on indtrack2 to indtrack8 (up to 2,151 stocks, at Canakgoz and Beasley's K) and F5 at K = 3 and 10.
2. **MINLPLib (D6, new).** Ten portfolio instances solved by SCIP from the library's OSiL files ([DATA](DATA.md#d6-minlplib-portfolio-instances)):

| Instance | Source | Assets | Library gap |
| --- | --- | --- | --- |
| portfol_classical050_1, classical200_2 | Vielma et al. (2008), mean-variance | 50, 200 | closed; 5.5% |
| portfol_robust050_34, robust100_09, robust200_03 | Vielma et al., robust | 50, 100, 200 | closed; closed; 1.9e-5 |
| portfol_shortfall050_68, shortfall100_04, shortfall200_05 | Vielma et al., shortfall | 50, 100, 200 | closed; 1.0e-6; 1.1% |
| meanvar-orl400_05_e_7, _e_8 | Frangioni, mean-variance on OR-Library data | 400 | closed |

The library's primal and dual bounds (instancedata.csv, retrieved 10 December 2026) come from other solvers (BARON, CPLEX, Gurobi, SCIP and others).

## Settings

- `pf bench --run --time 600 --jobs 4 --allow-long`, one thread per solve, from a clean commit, on the laptop recorded in each bundle. It starts after the Quantum-Optimization-Factory runs on the same laptop finish, so the solves do not share cores with them.
- MINLPLib solves use SCIP's defaults except `numerics/feastol = 1e-8`, the violation MINLPLib accepts for a primal point. Seen before registration: at SCIP's default 1e-6, portfol_classical050_1 ended "optimal" 3.4e-6 (relative) below the library's dual bound in 15 s; at 1e-8 it agreed with the library but had a 0.28% gap after 120 s (under load).
- 600 s per solve; the Chang case runs 50 solves (`bench::cost`).

## What is reported

- For every MINLPLib instance: status, primal value, dual bound, gap, and whether the certificate **agrees** with the library (primal value not below the library's dual bound, dual bound not above its primal value, within 1e-7 relative). A disagreement is a defect to investigate, not a result.
- Whether SCIP improves either library bound on the two open instances (classical200_2, shortfall200_05). None is expected at 600 s on one thread.
- For OR-Library: the existing tables, with every limit reported with its achieved gap. F4 out-of-sample tracking is listed against Canakgoz and Beasley's K only; their Table 1 values are not transcribed here, so no comparison with their numbers is made.

Ideas that arise after the run are labelled post hoc.

**Deviation (2026-12-11, after the first full run).** In the first run of this protocol (commit `d4236ca`), SCIP stopped on `ml-portfol_classical050_1` with unresolved numerical trouble in an LP (node 101047, feastol 1e-8). russcip turned the error into a panic, which ended the run. The other 50 cases finished. The code now records a SCIP error as status `numerical`, with no primal value or bound, instead of panicking. Nothing else changed, but any source change un-admits every bundle, so the protocol is run again in full, unchanged. The first run's 50 bundles are kept outside the repository for comparison, and its results were seen before the rerun.
