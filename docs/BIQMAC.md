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

## Held-out results (2026-12-10)

258 held-out instances, frozen configuration, 60 s, one thread per solver, six instances at once, run once. `biqmac.py check` passed on all 1,029 runs (development and held-out): every witness recomputes on the original file and every certified value agrees with the table. Two Sparse-Portfolio-Optimization builds and test runs, at idle priority, overlapped part of the qof and SCIP held-out runs.

| Solver | Sparse certified | Sparse sgm (s) | Dense certified | Dense sgm (s) |
| --- | --- | --- | --- | --- |
| qof | 42/64 | 5.81 | 36/194 | 29.81 |
| SCIP 10 | 34/64 | 12.70 | 13/194 | 51.91 |
| HiGHS 1.15.1 | 33/64 | 15.83 | 12/194 | 54.41 |

**Hypothesis 1 (sparse): holds.** qof certified 42 against SCIP's 34, the better general-purpose solver, in a shifted geometric mean of 5.81 s, below half of SCIP's 12.70 s.

**Hypothesis 2 (dense), as found.** qof certified 36 dense instances against 13 and 12. All 23 held-out Ising chains account for most of the difference: qof certified every one and neither SCIP nor HiGHS certified any.

**Hypothesis 3 (open instances).** No solver certified any of the open instances in the held-out set.

**By family (certified, qof / SCIP / HiGHS).** The factory leads on toroidal grids (t2g 5/3/3, t3g 6/2/2), w instances (5/0/0) and Ising chains (23/0/0), and certifies gka3d where the others do not. SCIP leads on pm1s (7/10/9) and certifies gka9b, which qof does not. bqp50, bqp100 and the easy GKA instances are certified by all three. No solver certified any be, g05, pm1d, pw, bqp250 or bqp500 instance in 60 s.

Hypothesis 4 and the all-core comparison are pending.

## Engine changes after the held-out run (2026-12-11, post hoc)

The held-out and published-specialist comparison showed the gap to BiqBin, MADAM and Rehfeldt et al. Every change below was made after that run, so any held-out result with the new engine is post hoc. Each was checked against brute force on small graphs (`tests/maxcut.rs`, `tests/reduce.rs`, `tests/sdp.rs`) and by mutants the tests must reject. None was timed when this section was written.

**Cycle relaxation (`--maxcut`).**

- *Separation* (Rehfeldt, Koch & Shinano 2023, §2): the exact shortest-path search runs every round, stops at length 1, prunes a vertex when its twin rules out a violated path, adds the twin-pair cycles and splits each cycle at its chords into minimal violated cycles.
- *Triangle reduction* (Lange, Andres & Swoboda 2019; Rehfeldt et al., Props. 2–3, stated as one flip test in `src/reduce.rs`).
- *Reduced-cost fixing* from the same exact dual as the safe bound; fixings pass down the subtree.
- *Heuristics*: the rank-two relaxation of Burer, Monteiro & Zhang (2002) at the start, Kernighan–Lin on every new incumbent, and the rank-two heuristic on idle workers while the root is processed.
- *Branching* on the fractional edge with the best pseudo-cost product (Achterberg, Koch & Martin 2005); with no history it is the previous rule, the edge nearest ½.

**Semidefinite bound (`--sdp`, `src/sdp.rs`).** The relaxation of Rendl, Rinaldi & Wiegele (2010) with triangle inequalities, solved by ADMM with the slack form of MADAM (Hrga & Povh 2021) and its tolerance schedule, iteration caps and separation limits. Branch-and-bound on vertices with folding, branching on the vertex least correlated with vertex 0, Goemans–Williamson rounding at every node, and all workers sharing one tree. Each bound is `n λ̄ + eᵀY + dᵀU` with the duals on a dyadic grid and `λ̄` an integer upper bound on the largest eigenvalue, certified by a floating-point Cholesky factorization whose rounding error is bounded by Higham (2002, Thm 10.3). The certificate does not depend on ADMM's accuracy; MADAM uses no such margin. Three optional parts, off by default until the dev comparison decides: `early` (stop cutting when the last round's progress cannot reach the incumbent), `odd` (pentagonal and heptagonal inequalities by local search, after three triangle rounds) and `warm` (children start from the parent's active inequalities).

**Solvers.** `qof-sdp[-PARTS]` runs the SDP bound with the parts joined by `+`; `qof-auto` uses the SDP bound on graphs with average degree above 12 and at most 1000 vertices (the class split of this protocol) and the cycle relaxation otherwise. Each has an all-core `-par` form.

**Protocol for the next runs.** On the 85 development instances, 60 s, one thread, six at once: `qof` with the new engine against the frozen-engine runs, and `qof-sdp` with each part alone and all three together. The default SDP parts and the `qof-auto` rule are fixed from these runs and recorded here before any held-out run. Then one held-out run of `qof-auto` and `qof-auto-par`, labelled post hoc, compared with the frozen results above and with the published specialists.
