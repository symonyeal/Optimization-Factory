# Biq Mac library: exact Max-Cut and QUBO against open-source solvers

## Question

How does the factory's branch-and-cut compare with the open-source exact solvers a practitioner would use, on the standard library of medium-size Max-Cut and 0-1 QUBO instances? The answer separates sparse from dense instances, because the factory's cycle relaxation is built for sparse graphs and the library was assembled for SDP-based solvers, most of whose instances are dense.

## Data and formulation

The [Biq Mac library](SOURCES.md#biq-mac-library), 343 instances, pinned by SHA-256. A QUBO `min yᵀQy` becomes Max-Cut on n + 1 vertices with `w_ij = Q_ij` and `w_0i = −Σ_j Q_ij`, so `min yᵀQy = −(maximum cut)` (`biqmac.py`; checked by enumeration on 120 random matrices in `tests/test_biqmac.py`). Every solver receives the same integer graph. `biqmac.py check` maps each witness back to the original file and compares certified values with the library's table.

**Classes.** *Sparse*: average degree `2m/n ≤ 12` in the graph the solvers receive (2D/3D tori, pm1s, w01, pw01, bqp50, bqp100 and the sparse GKA instances). *Dense*: the rest, including the one-dimensional Ising chains, which are complete graphs. The class is computed from the file, not from the family name.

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

The specialist exact codes (BiqBin, MADAM, ScientificMaxcutSolver, Rehfeldt–Koch–Shinano) do not build natively on this Windows machine or have no public code ([Sources](SOURCES.md#max-cut-competitors)). They are compared only through their published results on the same named instances, labelled as different hardware and different papers.

**Budget and host.** 60 s wall-clock per instance, relative gap 0, absolute gap below one unit. One-core comparison: every solver single-threaded, six instances at once (`--jobs 6`) on the laptop (Intel Family 6 Model 186, 12 logical CPUs, Windows 11), the same for every solver. All-core comparison: one instance at a time with all threads, on the held-out instances that no one-core run certified and on the 15 open instances.

**Metrics.** Certified count per class; shifted geometric mean of time to certificate (shift 1 s, uncertified runs counted at the budget); final gap `(upper − lower)/|lower|` when uncertified.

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

Reductions (isolated vertex, dominant edge, degree two; `crates/discrete/src/reduce.rs`) were added during development and decided on the development results: they double the dense certificates, almost all on Ising chains, and leave the sparse results unchanged. **Frozen configuration:** the engine of the commit that adds this section, with reductions and default settings (`biqmac.py run DATA qof heldout --seconds 60 --jobs 6`); SCIP and HiGHS as in development. The held-out run uses this configuration once.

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

## All-core results and published specialists (2026-12-11)

179 instances: the 176 held-out instances that no one-core run of any solver certified, and the 3 open instances outside the held-out set (the other 12 open instances are among the 176). Frozen configuration with all 16 threads (`qof-par`), 60 s, one instance at a time, run once. 14 runs overran the budget by more than a second, all uncertified: gka4f took 209.4 s, gka3f 114.0 s and the others at most 67.4 s; the frozen engine checks the clock only between nodes. `biqmac.py check` passed on all 1,208 runs.

**Change to the protocol (2026-12-11, during the run).** The SCIP and HiGHS all-core runs were dropped at the owner's request; the run was stopped as SCIP's first instance started, and neither wrote a result. The all-core set compares the factory with published specialist times only; the comparison with SCIP and HiGHS rests on the one-core results above.

| Solver | Sparse certified | Sparse sgm (s) | Dense certified | Dense sgm (s) |
| --- | --- | --- | --- | --- |
| qof-par | 12/19 | 30.02 | 2/160 | 59.83 |

Certified: pw01_100.{0,1,2,5,6,7}, pm1s_100.{0,7,8,9}, w01_100.{3,5}, be120.3.7 and gka10b. **Hypothesis 3:** no open instance was certified.

**Hypothesis 4 (published specialists).** 51 held-out instances have a time in Rehfeldt, Koch & Shinano (2023, with the McSparse times they quote), Gusmeroli et al. (BiqBin, 2022) or Hrga & Povh (MADAM, 2021). The factory certified four of them: gka2c, gka5c and gka7a on one core, and pw01_100.0 on all cores. On each of the four a specialist's published time is shorter or equal. The factory certified none of the other 47 in 60 s; on each, the shortest published serial time lies between 10.6 s (w09_100.5) and 494.1 s (g05_100.1). The all-core final gaps are 2.5–9.5% on be, bqp250 and gka4d, 13–43% on g05, pw05, pw09 and pm1s_100.3, and 76–247% on w05, w09 and pm1d. All cores do not always help: 24 uncertified all-core runs end with a larger gap than the one-core run, in the table pm1s_100.3 (6.3% on one core, 39.6% on all), with the same lower bound and a weaker upper bound. The two columns also differ in load: the one-core runs ran six at once, the all-core runs one at a time.

The specialists ran on other hardware (listed with each source) under limits the sources mostly do not state; serial times are CPU time in the MADAM paper. The table states each time as published and no speed ratio is derived from it. Rehfeldt et al. were read in arXiv v1 (2202.02305), which may differ from the journal version. Two of their rows are matched by name only: they print 2010 edges for gka4d and 3277 for be250.3, where the library files have 2100 and 3279. The serial columns take MADAM's own times; the BiqMac, BiqCrunch and BiqBin times re-run by the MADAM authors are not used.

| Instance | qof 1 core | qof all cores | MADAM | BiqBin | Rehfeldt | McSparse | Best parallel |
|---|---|---|---|---|---|---|---|
| be120.3.5 | >60 (26.8%) | >60 (3.9%) |  |  | 62.4 | 257.7 |  |
| be250.3 | >60 (8.9%) | >60 (2.5%) |  |  | 212.0 | 841.0 |  |
| bqp250-3 | >60 (6.3%) | >60 (4.3%) |  |  | 85.8 | 414.1 |  |
| g05_100.0 | >60 (23.2%) | >60 (17.2%) | 98.3 |  |  |  |  |
| g05_100.1 | >60 (28.4%) | >60 (20.4%) | 494.1 | 951.2 |  |  | 23.9 (madam 48) |
| g05_100.2 | >60 (26.8%) | >60 (21.2%) | 40.1 |  |  |  |  |
| g05_100.5 | >60 (25.2%) | >60 (18.1%) | 28.6 |  |  |  |  |
| g05_100.7 | >60 (25.1%) | >60 (17.6%) | 75.3 |  |  |  |  |
| g05_100.8 | >60 (24.5%) | >60 (18.0%) | 35.8 |  |  |  |  |
| g05_100.9 | >60 (24.1%) | >60 (16.5%) | 47.3 |  |  |  |  |
| gka2c | 1.6 | not run |  |  | 0.3 | 0.5 |  |
| gka4d | >60 (9.6%) | >60 (9.5%) |  |  | 61.9 | 219.6 |  |
| gka5c | 0.3 | not run |  |  | 0.1 | 0.1 |  |
| gka7a | 0.0 | not run |  |  | 0.0 | 0.0 |  |
| pm1d_100.2 | >60 (242.3%) | >60 (226.2%) | 185.1 | 372.8 |  |  | 16.7 (biqbin 48) |
| pm1d_100.3 | >60 (235.2%) | >60 (217.1%) | 51.0 |  |  |  |  |
| pm1d_100.4 | >60 (269.9%) | >60 (246.7%) | 142.0 | 357.2 |  |  | 23.8 (biqbin 48) |
| pm1d_100.5 | >60 (202.9%) | >60 (189.6%) | 57.6 |  |  |  |  |
| pm1d_100.6 | >60 (246.3%) | >60 (221.5%) | 36.8 |  |  |  |  |
| pm1d_100.7 | >60 (274.1%) | >60 (243.9%) | 25.8 |  |  |  |  |
| pm1d_100.9 | >60 (230.2%) | >60 (207.7%) | 55.5 |  |  |  |  |
| pm1s_100.3 | >60 (6.3%) | >60 (39.6%) |  |  | 48.0 | 48.2 |  |
| pw01_100.0 | >60 (1.1%) | 24.4 |  |  | 8.5 | 20.0 |  |
| pw05_100.0 | >60 (21.1%) | >60 (14.7%) | 274.0 | 487.9 |  |  | 10.7 (madam 48) |
| pw05_100.1 | >60 (22.0%) | >60 (14.6%) | 102.0 |  |  |  |  |
| pw05_100.3 | >60 (21.4%) | >60 (14.9%) | 30.9 |  |  |  |  |
| pw05_100.4 | >60 (24.7%) | >60 (15.6%) | 133.7 |  |  |  |  |
| pw05_100.5 | >60 (22.9%) | >60 (14.5%) | 33.1 |  |  |  |  |
| pw05_100.8 | >60 (23.4%) | >60 (13.1%) | 23.1 |  |  |  |  |
| pw09_100.0 | >60 (51.5%) | >60 (42.7%) | 107.2 |  |  |  |  |
| pw09_100.1 | >60 (49.8%) | >60 (40.6%) | 153.8 | 349.4 |  |  | 24.6 (biqbin 48) |
| pw09_100.2 | >60 (50.4%) | >60 (41.8%) | 47.0 |  |  |  |  |
| pw09_100.3 | >60 (49.5%) | >60 (40.5%) | 34.7 |  |  |  |  |
| pw09_100.5 | >60 (50.2%) | >60 (42.0%) | 129.7 | 260.5 |  |  | 38.1 (biqbin 24) |
| pw09_100.6 | >60 (49.6%) | >60 (41.4%) | 72.7 |  |  |  |  |
| pw09_100.7 | >60 (51.2%) | >60 (42.6%) | 182.1 | 312.7 |  |  | 36.4 (biqbin 48) |
| pw09_100.9 | >60 (49.6%) | >60 (39.9%) | 68.1 |  |  |  |  |
| w05_100.1 | >60 (140.2%) | >60 (97.6%) | 41.8 |  |  |  |  |
| w05_100.4 | >60 (156.5%) | >60 (106.8%) | 168.0 | 371.7 |  |  | 29.6 (biqbin 48) |
| w05_100.5 | >60 (163.6%) | >60 (110.6%) | 150.8 | 310.4 |  |  | 35.7 (biqbin 48) |
| w05_100.8 | >60 (160.4%) | >60 (112.3%) | 150.4 | 293.6 |  |  | 29.5 (biqbin 48) |
| w05_100.9 | >60 (108.8%) | >60 (76.1%) | 17.7 |  |  |  |  |
| w09_100.0 | >60 (246.0%) | >60 (209.7%) | 119.9 |  |  |  |  |
| w09_100.2 | >60 (194.0%) | >60 (165.0%) | 222.7 | 357.4 |  |  | 11.0 (madam 48) |
| w09_100.3 | >60 (284.0%) | >60 (244.0%) | 263.8 | 444.2 |  |  | 15.2 (madam 48) |
| w09_100.4 | >60 (261.9%) | >60 (230.3%) | 138.7 | 297.5 |  |  | 43.5 (biqbin 48) |
| w09_100.5 | >60 (210.4%) | >60 (179.7%) | 10.6 |  |  |  |  |
| w09_100.6 | >60 (223.1%) | >60 (193.8%) | 35.4 |  |  |  |  |
| w09_100.7 | >60 (234.8%) | >60 (207.0%) | 76.6 |  |  |  |  |
| w09_100.8 | >60 (245.8%) | >60 (211.3%) | 76.3 |  |  |  |  |
| w09_100.9 | >60 (239.9%) | >60 (216.2%) | 113.4 |  |  |  |  |

Times in seconds; `>60 (g%)` is an uncertified run with final gap `g`. Specialist columns are serial times as published; "Best parallel" is the shortest parallel time with its worker count. Hardware: Rehfeldt et al., Xeon Gold 5122, one thread; McSparse, EPYC 7543P, one thread (as quoted by Rehfeldt et al.); BiqBin and MADAM, Xeon E5-2680 v3 clusters. No other solver appears in this table.

## Engine changes after the held-out run (2026-12-11, post hoc)

The held-out and published-specialist comparison showed the gap to BiqBin, MADAM and Rehfeldt et al. Every change below was made after that run, so any held-out result with the new engine is post hoc. Each was checked against brute force on small graphs (`crates/discrete/tests/maxcut.rs`, `crates/discrete/tests/reduce.rs`, `crates/discrete/tests/sdp.rs`) and by mutants the tests must reject. None was timed when this section was written.

**Cycle relaxation (`--maxcut`).**

- *Separation* (Rehfeldt, Koch & Shinano 2023, §2): the exact shortest-path search runs every round, stops at length 1, prunes a vertex when its twin rules out a violated path, adds the twin-pair cycles and splits each cycle at its chords into minimal violated cycles.
- *Triangle reduction* (Lange, Andres & Swoboda 2019; Rehfeldt et al., Props. 2–3, stated as one flip test in `crates/discrete/src/reduce.rs`).
- *Reduced-cost fixing* from the same exact dual as the safe bound; fixings pass down the subtree.
- *Heuristics*: the rank-two relaxation of Burer, Monteiro & Zhang (2002) at the start, Kernighan–Lin on every new incumbent, and the rank-two heuristic on idle workers while the root is processed.
- *Branching* on the fractional edge with the best pseudo-cost product (Achterberg, Koch & Martin 2005); with no history it is the previous rule, the edge nearest ½.

**Semidefinite bound (`--sdp`, `crates/discrete/src/sdp.rs`).** The relaxation of Rendl, Rinaldi & Wiegele (2010) with triangle inequalities, solved by ADMM with the slack form of MADAM (Hrga & Povh 2021) and its tolerance schedule, iteration caps and separation limits. Branch-and-bound on vertices with folding, branching on the vertex least correlated with vertex 0, Goemans–Williamson rounding at every node, and all workers sharing one tree. Each bound is `n λ̄ + eᵀY + dᵀU` with the duals on a dyadic grid and `λ̄` an integer upper bound on the largest eigenvalue, certified by a floating-point Cholesky factorization whose rounding error is bounded by Higham (2002, Thm 10.3). The certificate does not depend on ADMM's accuracy; MADAM uses no such margin. Three optional parts, off by default until the dev comparison decides: `early` (stop cutting when the last round's progress cannot reach the incumbent), `odd` (pentagonal and heptagonal inequalities by local search, after three triangle rounds) and `warm` (children start from the parent's active inequalities).

**Solvers.** `qof-sdp[-PARTS]` runs the SDP bound with the parts joined by `+`; `qof-auto` uses the SDP bound on graphs with average degree above 12 and at most 1000 vertices (the class split of this protocol) and the cycle relaxation otherwise (replaced by an edge-density rule under "Development decisions"). Each has an all-core `-par` form.

**Protocol for the next runs.** On the 85 development instances, 60 s, one thread, six at once: `qof` with the new engine against the frozen-engine runs, and `qof-sdp` with each part alone and all three together. The default SDP parts and the `qof-auto` rule are fixed from these runs and recorded here before any held-out run. Then one held-out run of `qof-auto` and `qof-auto-par`, labelled post hoc, compared with the frozen results above and with the published specialists.

## Development decisions (2026-12-11, before the post hoc held-out run)

All on the 85 development instances, 60 s, one thread, six at once; `biqmac.py check` passed on every run.

**First comparison (engine ce1b16d).**

| Solver | Sparse certified | Sparse sgm (s) | Dense certified | Dense sgm (s) |
| --- | --- | --- | --- | --- |
| qof | 19/22 | 3.97 | 13/63 | 32.08 |
| qof-sdp | 7/22 | 30.43 | 10/63 | 34.18 |
| qof-sdp-early | 7/22 | 33.33 | 8/63 | 36.62 |
| qof-sdp-odd | 8/22 | 29.56 | 10/63 | 35.11 |
| qof-sdp-warm | 8/22 | 27.45 | 12/63 | 33.91 |
| qof-sdp-early+odd+warm | 7/22 | 33.05 | 11/63 | 35.77 |

Median final gap per family (each family whole):

| Solver | be | g05 | pm1d | pw05 | pw09 | w |
| --- | --- | --- | --- | --- | --- | --- |
| qof | 111.9% | 17.6% | 258.1% | 22.2% | 45.9% | 120.7% |
| qof-sdp-warm | 0.99% | 0.21% | 2.01% | 0.60% | 0.33% | 2.61% |

The SDP bound is far tighter on these families but certified few of them in 60 s. It certified g05_60.0, g05_60.7, pm1d_80.6, pm1d_100.8 and pm1s_100.2, which the LP did not. With `warm` it lost six of the seven toroidal grids (the LP certified those six), all five bqp100 instances, pw01_100.4, and five of the nine small gka instances the LP certified.

**Defects found and fixed (engines 39ae315 and f187700).**

- *SDP bound on gka8b and gka4b*: upper bounds from 204 to 348,861 over the five variants, against optima of 145 and 129. These QUBO-derived graphs have weights of −3,500 to −5,200 on the extra vertex's edges and an optimum small against them, and the certificate loses `n` times the dual infeasibility. MADAM's tolerance floor of 1e-3 and its stop on a round without new inequalities are dropped; the tolerance keeps falling by 0.6 for all 12 rounds. With `warm` at 60 s, the bound of gka8b fell from 13,325 to 472, while gka4b's rose from 620 to 894; neither is certified by the SDP engine.
- *LP engine on gka3f* (n = 501, density ½): no bound in 88 s on a 60 s budget. The rank-two heuristic ran without a time limit, the triangle reduction recomputed weight sums in its inner loop, and the short-cycle pre-pass enumerated 7.8·10⁹ steps. The heuristic now stops at a tenth of the budget, the reduction caches the sums (same output), and the pre-pass stops at 2²⁶ steps. A first cap of 256·m steps cost gka8b its certificate and was replaced.
- The LP engine still overruns the 60 s budget by up to 2.5 s: by 1.9–2.5 s on five be100 and be120 instances, where HiGHS takes 57–58 s of the run, and by 0.5–1.8 s on gka3f, gka4e, bqp500-4 and some be150 and be200 instances, where separation or the pre-pass takes the time. Recorded, not fixed.

**After the fixes.**

| Solver | Engine | Sparse certified | Sparse sgm (s) | Dense certified | Dense sgm (s) |
| --- | --- | --- | --- | --- | --- |
| qof | f187700 | 19/22 | 2.77 | 13/63 | 30.12 |
| qof-sdp-warm | 39ae315 | 12/22 | 22.35 | 15/63 | 32.99 |

f187700 and 39ae315 differ only in the short-cycle cap, which the SDP engine does not use. The LP certifies the same instances as ce1b16d. The SDP engine with `warm` gains be100.10, bqp100-1, gka2d, gka3a, gka6d, pw01_100.3 and pw01_100.4.

**Decisions.**

1. Default SDP parts: `warm` alone. It certified the most of the five variants; `early` lost certificates and `odd` changed little.
2. `qof-auto` uses the SDP bound when the edge density `2m/(n(n−1))` is at least ¼ and `n ≤ 1000`, the cycle relaxation otherwise. Every threshold from 0.15 to 0.35 gives the same count; the dev densities nearest ¼ are 0.22 (gka5a, gka2d) and 0.30. Average degree above 12, the earlier rule, certifies 34: it sends gka1e and bqp100-6 to the SDP bound, which does not certify them. From the runs above (`qof` of f187700, `qof-sdp-warm` of 39ae315; `qof-auto` itself was not run on dev), the rule certifies 36 of 85 dev instances, against 32 for `qof` and 27 for `qof-sdp-warm` alone. The better engine per instance would certify 40: the rule misroutes gka4b and gka8b (to the SDP bound) and pm1s_100.2 and pw01_100.3 (to the LP).
3. The held-out run uses engine f187700, once, labelled post hoc: first `biqmac.py run DATA qof-auto heldout --seconds 60 --jobs 6`, then `qof-auto-par allcore --jobs 1`. The all-core set is recomputed after the first run (held-out instances that no one-core run, `qof-auto` included, certified, and the open instances), so it is a subset of the 179 of the frozen all-core run; the two all-core runs are compared on the instances both attempted.

## Post hoc held-out results (2026-12-11)

Engine f187700 with the decisions above, run once on the held-out set after its results were known: `qof-auto` on the 258 held-out instances (60 s, one thread, six at once), then `qof-auto-par` on the recomputed all-core set (60 s, all 16 threads, one at a time). `biqmac.py check` passed on all 1,618 runs: every witness recomputes on the original file and every certified value agrees with the table. These results were obtained after the frozen held-out results and are not a test of the pre-registered hypotheses.

| Solver | Engine | Sparse certified | Sparse sgm (s) | Dense certified | Dense sgm (s) |
| --- | --- | --- | --- | --- | --- |
| qof | frozen (binary 679a8863) | 42/64 | 5.81 | 36/194 | 29.81 |
| qof-auto | f187700 (binary 150f3730) | 50/64 | 5.50 | 54/194 | 29.79 |
| SCIP 10 | | 34/64 | 12.70 | 13/194 | 51.91 |
| HiGHS 1.15.1 | | 33/64 | 15.83 | 12/194 | 54.41 |

The rule sent 167 held-out instances to the SDP bound and 91 to the cycle relaxation; the SDP bound certified 53 of its 167 and the cycle relaxation 51 of its 91. Against the frozen `qof`, `qof-auto` gains 30 instances: g05_60.{1,2,3,4,5,6,8,9}, g05_80.{1,2,5,6,7,8}, pm1d_80.{0,2,3,4,8,9}, pm1s_100.{7,9}, pm1s_80.{2,6,8}, pw01_100.5, w01_100.{3,5}, w09_100.5 and gka8d. It loses four: gka3b, gka5b, gka6b and gka7b. All four were sent to the SDP bound, which ended with upper bounds of 148, 256, 4,889 and 382 against lower bounds of 118 to 160, the looseness of the certificate on QUBO-derived "b" graphs found on development. All 23 Ising chains go to the SDP bound and are still certified. No be, bqp250, bqp500 or pw05/pw09 instance is certified on one core.

One-core overruns: 36 above 0.5 s and 11 above 1 s, the largest 4.5 s (gka5f); the frozen held-out run of `qof` had 62 and 26, the largest 85 s (gka4f).

**All cores.** The recomputed all-core set has 152 instances (the held-out instances no one-core run of any solver certified, and the open instances), a subset of the 179 of the frozen all-core run.

| Solver | Engine | Sparse certified | Sparse sgm (s) | Dense certified | Dense sgm (s) |
| --- | --- | --- | --- | --- | --- |
| qof-auto-par | f187700 | 11/14 | 26.34 | 31/138 | 51.81 |

On the 152 instances both runs attempted, `qof-par` (frozen) certified 9 and `qof-auto-par` 42; the five others `qof-par` certified (pm1s_100.{7,9}, pw01_100.5, w01_100.{3,5}) are certified by `qof-auto` on one core. `qof-auto-par` lost gka10b, which `qof-par` certified. Two runs overran the budget by more than a second, by at most 2.2 s (gka4f). No open instance was certified. On 39 of the 107 uncertified all-core runs with a one-core `qof-auto` run to compare (bqp500-4, bqp500-8 and gka3f have none), the final gap is larger than on one core, always with a weaker upper bound (in two, be150.8.7 and bqp250-2, the lower bound is better) (w09_100.2: 2,929 on all cores, 2,791 on one). 34 of the 39 were sent to the SDP bound; the cause there is fixed in engine 2039cea (see "All-core re-run with the bound fix" below).

**Published specialists.** Of the 51 held-out instances with a published time, the factory now certifies 24: gka2c, gka5c, gka7a and w09_100.5 on one core, and 20 on all cores. On 13 of the 24, all certified on 16 threads, the factory's wall time is at most the shortest published one-thread time of the four sources in the table (MADAM, BiqBin, Rehfeldt et al., McSparse), all of them pm1d_100, w05_100 and w09_100 instances; for 11 of the 13 the only published time is MADAM's, which is CPU time. Two of the 13 (w05_100.8, w09_100.4) also have a published parallel time (BiqBin, 48 workers), and on both it is shorter than the factory's. The other 11 certified instances (three g05, three gka, pw01_100.0, two pw05, w05_100.9 and w09_100.5) have a shorter published time. 27 remain uncertified in 60 s, including every pw09 instance, with final gaps of 0.2–5.4% on one core and 0.0–22.5% on all cores. The caveats of the frozen comparison apply unchanged: other hardware, limits mostly unstated, and MADAM's serial times are CPU time. The factory's all-core times use 16 threads; the "serial" comparison sets a 16-thread wall time against a published one-thread time, and is not a per-core speed comparison.

| Instance | qof 1 core | qof all cores | qof-auto 1 core | qof-auto all cores | MADAM | BiqBin | Rehfeldt | McSparse | Best parallel |
|---|---|---|---|---|---|---|---|---|---|
| be120.3.5 | >60 (26.8%) | >60 (3.9%) | >60 (0.4%) | >60 (0.5%) |  |  | 62.4 | 257.7 |  |
| be250.3 | >60 (8.9%) | >60 (2.5%) | >60 (3.4%) | >60 (6.6%) |  |  | 212.0 | 841.0 |  |
| bqp250-3 | >60 (6.3%) | >60 (4.3%) | >60 (1.7%) | >60 (0.7%) |  |  | 85.8 | 414.1 |  |
| g05_100.0 | >60 (23.2%) | >60 (17.2%) | >60 (0.4%) | >60 (0.9%) | 98.3 |  |  |  |  |
| g05_100.1 | >60 (28.4%) | >60 (20.4%) | >60 (1.8%) | >60 (1.1%) | 494.1 | 951.2 |  |  | 23.9 (madam 48) |
| g05_100.2 | >60 (26.8%) | >60 (21.2%) | >60 (0.6%) | 49.2 | 40.1 |  |  |  |  |
| g05_100.5 | >60 (25.2%) | >60 (18.1%) | >60 (0.3%) | 49.5 | 28.6 |  |  |  |  |
| g05_100.7 | >60 (25.1%) | >60 (17.6%) | >60 (0.3%) | >60 (1.2%) | 75.3 |  |  |  |  |
| g05_100.8 | >60 (24.5%) | >60 (18.0%) | >60 (0.3%) | >60 (6.2%) | 35.8 |  |  |  |  |
| g05_100.9 | >60 (24.1%) | >60 (16.5%) | >60 (1.0%) | 58.0 | 47.3 |  |  |  |  |
| gka2c | 1.6 | not run | 9.0 | certified on 1 core |  |  | 0.3 | 0.5 |  |
| gka4d | >60 (9.6%) | >60 (9.5%) | >60 (0.2%) | >60 (0.4%) |  |  | 61.9 | 219.6 |  |
| gka5c | 0.3 | not run | 0.8 | certified on 1 core |  |  | 0.1 | 0.1 |  |
| gka7a | 0.0 | not run | 2.5 | certified on 1 core |  |  | 0.0 | 0.0 |  |
| pm1d_100.2 | >60 (242.3%) | >60 (226.2%) | >60 (3.1%) | >60 (6.2%) | 185.1 | 372.8 |  |  | 16.7 (biqbin 48) |
| pm1d_100.3 | >60 (235.2%) | >60 (217.1%) | >60 (1.8%) | 36.7 | 51.0 |  |  |  |  |
| pm1d_100.4 | >60 (269.9%) | >60 (246.7%) | >60 (3.0%) | >60 (10.2%) | 142.0 | 357.2 |  |  | 23.8 (biqbin 48) |
| pm1d_100.5 | >60 (202.9%) | >60 (189.6%) | >60 (5.0%) | 23.5 | 57.6 |  |  |  |  |
| pm1d_100.6 | >60 (246.3%) | >60 (221.5%) | >60 (4.9%) | 23.9 | 36.8 |  |  |  |  |
| pm1d_100.7 | >60 (274.1%) | >60 (243.9%) | >60 (0.8%) | 17.5 | 25.8 |  |  |  |  |
| pm1d_100.9 | >60 (230.2%) | >60 (207.7%) | >60 (1.7%) | 31.3 | 55.5 |  |  |  |  |
| pm1s_100.3 | >60 (6.3%) | >60 (39.6%) | >60 (5.4%) | >60 (22.5%) |  |  | 48.0 | 48.2 |  |
| pw01_100.0 | >60 (1.1%) | 24.4 | >60 (0.4%) | 8.9 |  |  | 8.5 | 20.0 |  |
| pw05_100.0 | >60 (21.1%) | >60 (14.7%) | >60 (0.6%) | >60 (9.5%) | 274.0 | 487.9 |  |  | 10.7 (madam 48) |
| pw05_100.1 | >60 (22.0%) | >60 (14.6%) | >60 (0.5%) | >60 (1.3%) | 102.0 |  |  |  |  |
| pw05_100.3 | >60 (21.4%) | >60 (14.9%) | >60 (0.2%) | 37.9 | 30.9 |  |  |  |  |
| pw05_100.4 | >60 (24.7%) | >60 (15.6%) | >60 (2.2%) | >60 (0.8%) | 133.7 |  |  |  |  |
| pw05_100.5 | >60 (22.9%) | >60 (14.5%) | >60 (0.2%) | 50.2 | 33.1 |  |  |  |  |
| pw05_100.8 | >60 (23.4%) | >60 (13.1%) | >60 (0.2%) | >60 (0.0%) | 23.1 |  |  |  |  |
| pw09_100.0 | >60 (51.5%) | >60 (42.7%) | >60 (0.4%) | >60 (1.1%) | 107.2 |  |  |  |  |
| pw09_100.1 | >60 (49.8%) | >60 (40.6%) | >60 (0.4%) | >60 (0.7%) | 153.8 | 349.4 |  |  | 24.6 (biqbin 48) |
| pw09_100.2 | >60 (50.4%) | >60 (41.8%) | >60 (0.2%) | >60 (0.0%) | 47.0 |  |  |  |  |
| pw09_100.3 | >60 (49.5%) | >60 (40.5%) | >60 (0.2%) | >60 (0.0%) | 34.7 |  |  |  |  |
| pw09_100.5 | >60 (50.2%) | >60 (42.0%) | >60 (0.3%) | >60 (0.7%) | 129.7 | 260.5 |  |  | 38.1 (biqbin 24) |
| pw09_100.6 | >60 (49.6%) | >60 (41.4%) | >60 (0.3%) | >60 (0.0%) | 72.7 |  |  |  |  |
| pw09_100.7 | >60 (51.2%) | >60 (42.6%) | >60 (0.4%) | >60 (0.9%) | 182.1 | 312.7 |  |  | 36.4 (biqbin 48) |
| pw09_100.9 | >60 (49.6%) | >60 (39.9%) | >60 (0.2%) | >60 (0.8%) | 68.1 |  |  |  |  |
| w05_100.1 | >60 (140.2%) | >60 (97.6%) | >60 (1.0%) | 27.0 | 41.8 |  |  |  |  |
| w05_100.4 | >60 (156.5%) | >60 (106.8%) | >60 (2.3%) | >60 (5.0%) | 168.0 | 371.7 |  |  | 29.6 (biqbin 48) |
| w05_100.5 | >60 (163.6%) | >60 (110.6%) | >60 (2.5%) | >60 (4.6%) | 150.8 | 310.4 |  |  | 35.7 (biqbin 48) |
| w05_100.8 | >60 (160.4%) | >60 (112.3%) | >60 (2.7%) | 56.1 | 150.4 | 293.6 |  |  | 29.5 (biqbin 48) |
| w05_100.9 | >60 (108.8%) | >60 (76.1%) | >60 (0.3%) | 21.5 | 17.7 |  |  |  |  |
| w09_100.0 | >60 (246.0%) | >60 (209.7%) | >60 (5.5%) | 37.5 | 119.9 |  |  |  |  |
| w09_100.2 | >60 (194.0%) | >60 (165.0%) | >60 (1.9%) | >60 (7.0%) | 222.7 | 357.4 |  |  | 11.0 (madam 48) |
| w09_100.3 | >60 (284.0%) | >60 (244.0%) | >60 (3.2%) | >60 (10.1%) | 263.8 | 444.2 |  |  | 15.2 (madam 48) |
| w09_100.4 | >60 (261.9%) | >60 (230.3%) | >60 (2.1%) | 44.5 | 138.7 | 297.5 |  |  | 43.5 (biqbin 48) |
| w09_100.5 | >60 (210.4%) | >60 (179.7%) | 28.3 | certified on 1 core | 10.6 |  |  |  |  |
| w09_100.6 | >60 (223.1%) | >60 (193.8%) | >60 (5.0%) | 17.6 | 35.4 |  |  |  |  |
| w09_100.7 | >60 (234.8%) | >60 (207.0%) | >60 (2.2%) | 24.6 | 76.6 |  |  |  |  |
| w09_100.8 | >60 (245.8%) | >60 (211.3%) | >60 (1.0%) | 28.0 | 76.3 |  |  |  |  |
| w09_100.9 | >60 (239.9%) | >60 (216.2%) | >60 (1.6%) | 32.5 | 113.4 |  |  |  |  |

As in the frozen table: times in seconds, `>60 (g%)` an uncertified run with final gap `g`, "not run" an instance outside that all-core set, and "certified on 1 core" an instance `qof-auto` certified on one core, so outside the recomputed all-core set. No other solver appears in this table.

## All-core re-run with the bound fix (2026-12-11, post hoc)

**Cause.** A node taken just before the deadline still runs at least one ADMM step from zero duals, and its safe bound after so few steps can be far above its parent's. The node's children inherited that bound, and the reported bound is the largest over the open nodes. With 16 threads about 16 nodes are in flight at the deadline, so the all-core run was exposed to this far more than the one-core run.

**Fix (engine 2039cea).** A node now keeps the smaller of its own bound and its parent's, which is valid because the node's subproblem is a restriction of its parent's: every cut feasible at the node is feasible at the parent. `crates/discrete/tests/sdp.rs` runs a 90-vertex graph on 16 threads with budgets that end while nodes are in flight and checks that the reported bound never exceeds the root bound. The old code fails it (893, 861 and 842 against 799 in three runs) and the fix passes.

**Re-run.** `qof-auto-par` with engine 2039cea on the same 152 instances, 60 s, one at a time, in a separate data folder whose all-core set recomputes to the same 152. `biqmac.py check` passed on all 1,184 runs in that folder.

| Solver | Engine | Sparse certified | Sparse sgm (s) | Dense certified | Dense sgm (s) |
| --- | --- | --- | --- | --- | --- |
| qof-auto-par | f187700 | 11/14 | 26.34 | 31/138 | 51.81 |
| qof-auto-par | 2039cea | 11/14 | 25.16 | 31/138 | 51.91 |

Both runs certify the same 42 instances. Of the 107 uncertified runs with a one-core `qof-auto` run to compare, 39 ended with a higher upper bound than one core before the fix and 6 after it. Among those sent to the SDP bound the count falls from 34 to 0. The six left (be250.3, be250.8, bqp250-2, pm1s_100.1, pm1s_100.3 and pm1s_100.6) were sent to the cycle relaxation, which this fix does not touch; five of them were above one core before the fix as well. On the 110 instances neither run certified, the re-run's upper bound is lower on 69 and higher on 22. w09_100.2 now ends at 2,749, against 2,929 before the fix and 2,791 on one core. Two runs overran the budget by more than a second, by at most 1.8 s (gka5f). The specialist table and the gap ranges in the post hoc section keep the f187700 run and are not updated: the re-run certifies the same instances, but 22 of the 27 uncertified gaps in its all-core column change (w09_100.2 from 7.0% to 0.4%).

## Separation, stall rule and annealing (2026-12-26, post hoc)

**Cause.** On the 38-team [POLIP model](SOURCES.md#polip-sched-instances) the committed engine (3de2eed) spent 63 of 65 s in separation and ended at 674 to 730; MINLPLib lists 682 as the optimum (sporttournament38). Every start of the shortest-path separation rebuilt all its violated walks, up to n² a round. At a nearly integral LP point many cycles tie at cost near 0, and the search returned long ones. The root also stopped cutting after three rounds without progress in the rounded bound.

**Changes** in `crates/discrete/src/maxcut.rs` and `branch.rs`:

- *Walk cap.* A start rebuilds its four shortest violated walks, and a start that lies on a cycle already found in the round is skipped. A violated point still always yields a cut.
- *Pulled point.* The shortest-path search runs first at ½ + 0.9(x − ½), and at x only when neither that nor the short cycles tested before it gave a cut. The point ½ satisfies every odd-cycle inequality, so one violated at the pulled point is violated by more at x. Fractional costs there favour short cycles. This is a fixed-step variant of in-out separation ([Ben-Ameur & Neto 2007](https://doi.org/10.1002/net.20137)) with ½ as the inner point.
- *Stall rule.* Progress is read from the LP value instead of the bound rounded to the weights' common divisor, over ten rounds at the root and three below it.
- *Annealing.* Where the shrinking heuristic is on, the solver anneals from a new seed at rounds 1, 2, 4, … with 64r² sweeps at round r, at most 2²⁵ vertex visits.
- *Parent bound.* A node keeps the smaller of its own bound and its parent's, as the SDP solver does since 2039cea. `tree_bound` in `crates/discrete/tests/maxcut.rs` fails without it (478 against a root bound of 471).

**Check.** The committed and the new build side by side, one thread each, 20 s, on 27 development instances: at most three of each family's harder ones, drawn with seed 20261226 from the names whose SHA-256 is divisible by 4, and the POLIP models of 22, 28, 34 and 44 teams. The machine also ran MIP timings, so the times are only comparable within a pair.

| | 3de2eed | New |
| --- | ---: | ---: |
| Certified | 4 | 5 |
| Better cut than the other build | 0 | 9 |
| Tighter upper bound than the other build | 4 | 11 |

On the four instances both certify the time ratio is 0.68 (geometric mean), nearly all of it from t3g6_7777; the other three are near 1. The gain is on sparse graphs: 28 teams 2.0 s against no certificate in 20 s, 34 teams 554 to 558 against 548 to 613, 44 teams 920 to 936 against 916 to 1,170, t3g6_7777 1.1 s against 5.3 s. On dense graphs neither bound moves much, and `qof-auto` sends those to the semidefinite bound. The walk cap and the root window were chosen on the 38-team model, the pull factor on the 34- and 38-team models, and earlier variants also ran on these 27, which include the 34-team model. So this is a development result, not an independent test; the held-out set was not run again.

**Tournament models.** The [POLIP models](SOURCES.md#polip-sched-instances) of 28 to 50 teams, 60 s, the two builds side by side on 8 threads each
(27 December 2026). Each cell is the best cut and the upper bound. The last column is the best known value in MINLPLib's
sporttournament models. The 28-, 34-, 38- and 44-team models had already run during development.

| Teams | 3de2eed | New | Best known |
| ---: | --- | --- | ---: |
| 28 | optimal at 384 in 6.5 s | optimal at 384 in 1.1 s | not listed |
| 30 | 422 to 434 | 422 to 423 | 422 |
| 32 | 478 to 489 | 478 to 482 | 478 |
| 34 | 552 to 562 | 554 to 557 | 554 |
| 36 | 600 to 604 | 602 to 605 | 602 |
| 38 | 682 to 692 | 682 to 686 | 682 |
| 40 | 742 to 766 | 746 to 756 | 746 |
| 42 | 846 to 887 | 850 to 861 | 850 |
| 44 | 920 to 967 | 920 to 932 | 922 |
| 46 | 1,030 to 1,090 | 1,034 to 1,044 | 1,034 |
| 48 | 1,148 to 1,235 | 1,150 to 1,167 | 1,154 |
| 50 | 1,192 to 1,348 | 1,196 to 1,215 | 1,198 |

The new build finds the best known value on 8 of the 11 listed models and the old one on 3; on the 8 not run before, 6 and 2. Its upper bound is lower on 10 of the 11; the 36-team model is the exception, 605 against 604.

**Pulled point alone.** The same 27 instances, one thread, 20 s, with the pulled point and without it, the rest equal (27 December 2026). Both
certify the same 6. The gain is on the larger tournament models: 28 teams 0.9 s against 6.8 s, 44 teams 920 to 934 against 920 to 1,029.
It costs time on the 22-team model, 16.0 s against 7.8 s, and its upper bound is looser on 12 instances, by at most 0.7%. It is tighter on 4. It stays.

**Development protocol.** `qof` with the new code on the 85 development instances, 60 s, one thread, six at once: 32 certified, the same
instances as engine f187700, a better cut on 16 and a worse one on none. `biqmac.py check` passed. Upper bounds of runs
that hit the time limit cannot be compared across days. On 48 instances the new run's is looser, but on eight of those, run again side by side,
f187700 was looser than in its own earlier run on all eight. There the new code, 3de2eed and f187700 differ by at most 0.7%.
