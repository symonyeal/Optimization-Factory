# Biq Mac library: exact Max-Cut and QUBO against open-source solvers

## Question

How does the factory's branch-and-cut compare with the open-source exact solvers a practitioner would use, on the standard library of medium-size Max-Cut and 0-1 QUBO instances? The answer separates sparse from dense instances, because the factory's cycle relaxation is built for sparse graphs and the library was assembled for SDP-based solvers, most of whose instances are dense.

## Data and formulation

The [Biq Mac library](SOURCES.md#biq-mac-library), 343 instances, pinned by SHA-256. A QUBO `min yáµ€Qy` becomes Max-Cut on n + 1 vertices with `w_ij = Q_ij` and `w_0i = âˆ’Î£_j Q_ij`, so `min yáµ€Qy = âˆ’(maximum cut)` (`biqmac.py`; checked by enumeration on 120 random matrices in `tests/test_biqmac.py`). Every solver receives the same integer graph. `biqmac.py check` maps each witness back to the original file and compares certified values with the library's table.

**Classes.** *Sparse*: average degree `2m/n â‰¤ 12` in the graph the solvers receive (2D/3D tori, pm1s, w01, pw01, bqp50, bqp100 and the sparse GKA instances). *Dense*: the rest, including the one-dimensional Ising chains, which are complete graphs. The class is computed from the file, not from the family name.

**Open instances.** The table gives bounds, not optima, for bqp500-1 to -10 and gka1f to gka5f.

## Pre-registration (2026-12-10, before any run on this data beyond the five-instance trial)

The five-instance trial of 2026-12-10 (t3g7_5555, t2g20_5555, ising2.5-300_5555, pm1s_100.0, g05_100.0) and the three convention checks (bqp50-1, bqp50-10, gka1a) were seen before this protocol was written.

**Sets.** Development: instances whose name's SHA-256, read as an integer, is divisible by 4 (85 instances). Held-out: the other 258. Tuning uses development instances only. The configuration is frozen and recorded here before the held-out run, which runs once.

**Solvers.**

| Role | Solver | Model |
| --- | --- | --- |
| Factory | `qof` (one thread), `qof-par` (all threads) | Native Max-Cut, cycle relaxation, safe bounds |
| General-purpose exact | SCIP 10 (PySCIPOpt 6.3.0) | Edge formulation, `y_0 = 0` |
| General-purpose exact | HiGHS 1.15.1 (highspy) | Same model |

The specialist exact codes (BiqBin, MADAM, ScientificMaxcutSolver, Rehfeldtâ€“Kochâ€“Shinano) do not build natively on this Windows machine or have no public code ([Sources](SOURCES.md#max-cut-competitors)). They are compared only through their published results on the same named instances, labelled as different hardware and different papers.

**Budget and host.** 60 s wall-clock per instance, relative gap 0, absolute gap below one unit. One-core comparison: every solver single-threaded, six instances at once (`--jobs 6`) on the laptop (Intel Family 6 Model 186, 12 logical CPUs, Windows 11), the same for every solver. All-core comparison: one instance at a time with all threads, on the held-out instances that no one-core run certified and on the 15 open instances.

**Metrics.** Certified count per class; shifted geometric mean of time to certificate (shift 1 s, uncertified runs counted at the budget); final gap `(upper âˆ’ lower)/|lower|` when uncertified.

**Hypotheses.**

1. *Sparse.* On held-out sparse instances the factory certifies at least as many as the better of SCIP and HiGHS, with a shifted geometric mean time at most half of that solver's.
2. *Dense.* No threshold. The cycle relaxation is weak on dense graphs; counts and gaps are reported as found.
3. *Open instances.* Any certificate on the 15 open instances is reported with its witness and bound after `check`; none is expected.
4. *Published specialists.* Where BiqBin, MADAM, ScientificMaxcutSolver or Rehfeldt et al. report times on held-out instances, those are listed beside the factory's, with their hardware.

Ideas that arise after the held-out run are labelled post hoc and checked on instances outside the library before any claim.

**Correction to the host (2026-12-10, before the held-out run).** The runs record the host as AMD Family 25 Model 68 with 16 logical CPUs (Windows 11), not the Intel machine named above, which was copied from the spin-glass protocol. Every solver ran on the same host.

## Development results and frozen configuration (2026-12-10, before the held-out run)

85 development instances, 60 s, one thread per solver, six instances at once. `biqmac.py check` passed on every run: each witness recomputes on the original file and no certified value disagrees with the table.

| Solver | Sparse certified | Sparse sgm (s) | Dense certified | Dense sgm (s) |
| --- | --- | --- | --- | --- |
| qof, with reductions | 18/22 | 3.38 | 13/63 | 31.2 |
| qof, no reductions | 18/22 | 3.16 | 6/63 | 50.0 |
| SCIP 10 | 13/22 | 9.51 | 4/63 | 51.8 |
| HiGHS 1.15.1 | 13/22 | 14.45 | 3/63 | 53.9 |

Reductions (isolated vertex, dominant edge, degree two; `src/reduce.rs`) were added during development and decided on the development results: they double the dense certificates, almost all on Ising chains, and leave the sparse results unchanged. **Frozen configuration:** the engine of the commit that adds this section, with reductions and default settings (`biqmac.py run DATA qof heldout --seconds 60 --jobs 6`); SCIP and HiGHS as in development. The held-out run uses this configuration once.
