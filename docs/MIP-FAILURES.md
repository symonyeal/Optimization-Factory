# Where the portfolio gets stuck on MIPLIB 2017

This analysis covers the 80 instances that the 17 December baseline did not solve or graded wrong. It
describes what each one lacked and how its arms ended, and it names a feature to test for each
pattern. It is diagnostic only. None of these instances may be used to tune settings (MIP.md,
Benchmark protocol); every feature named here is tested on the development collection first.

**Inputs**

- **The baseline run**, `full-7200.jsonl`. Frozen engine 309a53c, 240 instances, the default
  portfolio (`scip`, `highs`, `scip-heur`, `scip-perm2`), single-threaded arms, 7200 s, 5000 MB
  per instance split evenly across the three SCIP arms (1667 MB each, `race` in main.rs), 4
  instances at a time on 16 logical processors.
- **Mittelmann's 12-thread table of 20 November 2026.** It uses perturbed `p_` instances on another
  CPU. It says only which solvers closed each instance. An entry counts as closed when it gives a
  time; timeout, abort and fail entries count as open. It is not a matched comparison.
- **Static features of each MPS**, read through highspy 1.15: sizes, variable types, simplified
  MIPLIB row classes, coefficient ranges, duplicate columns, connected components over columns
  that appear in a row, and objective integrality.

Scripts and outputs are in `G:\Factory\work\miplib\stuck` on the benchmark machine (README there).

## What each instance lacked

The "lacked" column comes from substituting the reference value (`timeouts-2026-12-18.csv`). It
shows whether the incumbent, the bound, or both fall short of the optimum at the 1e-4 rule.

"SCIP stopped early" means all three SCIP arms ended before 3600 s, so HiGHS was the only arm still
running. A dash means no Mittelmann solver in that category closed the instance.

| Lacked | SCIP stopped early | Count | Closed by open 12-thread solver | Closed by COPT or optverse only | Closed by none |
| --- | --- | ---: | ---: | ---: | ---: |
| incumbent | yes | 4 | – | 4 | – |
| incumbent | no | 6 | 4 | 2 | – |
| bound | yes | 1 | – | 1 | – |
| bound | no | 20 | 14 | 5 | 1 |
| both | yes | 16 | 6 | 4 | 6 |
| both | no | 25 | 16 | 8 | 1 |
| infeasibility proof | yes | 1 | – | – | 1 |
| infeasibility proof | no | 1 | 1 | – | – |
| bound on best known | yes | 1 | – | – | 1 |
| reader rejected the model | – | 2 | 1 | 1 | – |
| graded wrong | – | 3 | 3 | – | – |
| **total** | 23 yes | **80** | **45** | **25** | **10** |

- "Open 12-thread solver" means HiGHS, SCIP or FiberSCIP in Mittelmann's table.
- At least one HiGHS column closed 29 of the 80.
- COPT closed 66 of the 80.

## Findings and features to test

### 1. SCIP stopped early on 23 large models

On all 23 instances, every SCIP arm ended before 3600 s:

- On 16 of them, every arm ended by 105 s.
- On the other 7, arms ran to between 248 s and 3237 s.

Across the 240 instances, 27 have more than 1.2 M nonzeros. On 20 of those 27, SCIP stopped early.
Six of the 27 were solved, among them k1mushroom, neos-3402294-bobin and ns1644855.

**Cause: memory, confirmed 2026-12-19.** The baseline arms reported only `limit`. The first SCIP
arm was rerun alone on the 33 baseline models where every SCIP arm stopped before 3600 s: the 23
above and 10 that HiGHS solved. At the 1667 MB share it stops neos-848589 with SCIP status
`MemoryLimit` at 2 s, before presolve. SCIP counts its own allocations plus an estimate for its LP
solver. With the whole 5000 MB and 600 s, the same arm:

- ran to the 600 s time limit on 25 models and solved fiball and k1mushroom;
- still stopped on memory on 6, all within 100 s: neos-2075418-temuka, neos-3402454-bohle,
  neos-5114902-kasavu, square41, square47 and supportcase19.

When the 27 ended, SCIP's measure was 1630 to 4818 MB (SCIP's MB of 2^20 bytes), above the
1667 MB share on 26. The exception, neos-4647030-tutaki, ran 2849 s in the baseline before its
stop. Whether they stay within 5000 MB for two hours was not measured. Size alone does not predict
the stop: co-100, with 2.0 M nonzeros, kept SCIP running for 7202 s. The probe and its records are
in the work folder `miplib/stops`.

**Feature: memory-aware arm planning.**

1. Done (f77e57d): each arm record names the limit that stopped it (`stop`), and `mip summary`
   lists memory stops.
2. Done (f77e57d): when every SCIP arm stops at its memory share with a tenth of the time left, the
   race reruns the first SCIP arm once with the whole budget.
3. Done (2026-12-20, binary 5e4d6c3): on the 79 collection-only models above 1 M nonzeros where the
   first SCIP arm stops on memory at 1667 MB within 60 s, three settings ran at `-t 480 -m 5000`,
   4 arms and 5000 MB per model, 16 processes on the machine at a time:

   | Setting | Solved | Wrong | Incumbent at the end | Shifted geometric mean |
   | --- | --- | --- | --- | --- |
   | A: default arms, `-r 0` | 4 | 0 | 7 | 425.7 s |
   | B: default arms with the rerun | 6 | 0 | 11 | 408.8 s |
   | C: one SCIP arm with 5000 MB, three HiGHS arms | 6 | 0 | 7 | 418.7 s |

   Solved counts one infeasibility proof (neos-5157194-moruya, by HiGHS in all three). B and C add
   the same two optimality proofs, supportcase43 and neos-5129192-manaia, both found by SCIP with
   the whole budget. B's status and incumbent are never worse than A's; it also ends with an
   incumbent on mining, scpn2 and the two proved models. An arm killed at the deadline reports no
   incumbent or bound, so the incumbent column is a lower bound on what each setting found. On
   nb10tb this costs B the dual bound A kept: the HiGHS arm stopped itself in A and was killed in
   B. C ends with no incumbent on four models where A and B have one: on square31 and zeil it came
   from scip-heur, which C drops; on fhnw-schedule-pairb400 and sorrell4 it came from the first
   SCIP arm, which C keeps but which was killed at the deadline. The rerun started on 74 of the
   79: it hit the deadline on 40, stopped on memory again on 29, failed on 3 and solved 2. In C
   the single SCIP arm also stopped on memory on 26 models, so 5000 MB is short for a third of this
   set. B passes the admission rule (0 wrong, two more proofs) and stays the default. Each setting
   ran once, with one seed; the shifted geometric means differ by about 4 % with no noise
   estimate. The comparison was not run as the roadmap wrote it: root-LP completion was not
   recorded, and C gave its freed cores to HiGHS seeds, since the root-LP arm does not exist yet.
   Two of the 79 passed the 60 s screen limit (63 and 65 s) before their memory stop.
4. Open: the six models above need more than 5000 MB or a smaller SCIP footprint.

**Found during the comparison.**

- neos-3230376-yser and neos-3230516-zala are `=unbd=` in the reference. SCIP ended presolve with
  `Inforunbd` and HiGHS with model status 9 (infeasible or unbounded); both were mapped to
  `error`. In C every arm erred, so the race reported `error`; in A and B the memory-stopped arms
  made it `limit`. Both were traced in setting C alone. Changed 2026-12-20: such an arm now solves
  the objective-0 model; in setting C alone, yser ends `unbounded` at 53 s and zala at 100 s, each
  from a HiGHS arm's feasible point that the race replayed. That verdict still trusted the
  engine's claim that no optimum exists, so a second change the same day made an unbounded
  verdict also need an improving recession direction, found by a cone LP and checked by the race
  (docs/MIP.md); an engine's claim without one leaves only an incumbent. In two runs in setting C
  alone, -t 300 (the first before the row-relative tolerance), yser ended `unbounded` at 41 and
  52 s and zala at 65 and 85 s, each from a HiGHS arm. The time is mostly the objective-0 solve
  and varies between runs; the ray check does not shorten it.
- supportcase31 (`=best=`): the SCIP child overflowed its main-thread stack (exit 0xC00000FD), at
  79 s in C's 480 s run and at 28 s in the traced rerun; B's rerun ended in `error` at 51 s,
  untraced. The SCIP arms of A and B stopped on memory at about 16 s, before reaching it. Changed
  2026-12-20 to a 1 GiB stack reservation: in one 150 s run in setting C alone the SCIP arm did not
  overflow and was still running at the deadline, with root bound -3721177.8. Longer runs are
  untested.

### 2. Zero nodes in two hours (6 models)

The six models are:

| Model | Nonzeros |
| --- | --- |
| gfd-schedulen180f7d50m30k18 | 1.2 M |
| neos-5104907-jarama | 2.1 M |
| ns1760995 | 1.9 M |
| s100 | 1.8 M |
| savsched1 | 1.8 M |
| supportcase19 | 4.3 M |

On each, HiGHS reported 0 nodes after 7200 s and every SCIP arm had stopped at node 0.

- s100 and savsched1 still found incumbents.
- The record does not show where the time went: presolve, root LP, cuts or heuristics.
- An open solver at 12 threads closed ns1760995 and savsched1.

**Feature:** record HiGHS's root-LP time and status. If the root LP turns out to dominate, add a
root-LP arm using interior point with crossover (IPX, or HiPO from HiGHS 1.12) instead of dual
simplex.

### 3. Thirteen limit instances ended without a point

Of the 77 limit verdicts, 13 have no replayed point:

- **Lacking an incumbent (4):** cryptanalysiskb128n5obj16, neos-1354092 (set partitioning),
  peg-solitaire-a3 and gfd-schedulen180f7d50m30k18.
- **Bound on best known (1):** supportcase22.
- **Lacking both incumbent and bound (6):** neos-3656078-kumeu, neos-5104907-jarama,
  neos-5114902-kasavu, ns1760995, square47 and supportcase19.
- **Reference status infeasible (2):** cryptanalysiskb128n5obj14 and neos-3402454-bohle. Here a
  missing point is correct, and what is lacking is the infeasibility proof.

The other instances lacking only the incumbent hold a point that is not good enough:

- academictimetablesmall, whose root bound is already optimal;
- highschool1-aigio;
- neos-1171737;
- neos-4647030-tutaki;
- radiationm40-10-02;
- supportcase12.

With `-k 4` the default portfolio contains no CP-SAT or SAT arm. This holds for the default rules
only; a `-p` rules file could add one.

**Feature: a primal arm.**

- Let the rule table put CP-SAT, or the SAT arm, in place of `scip-perm2` on all-integer models.
- Add a feasibility-first heuristic arm, Feasibility Jump or Local-MIP (both MIT licensed), whose
  point is replayed like any other.

Done 2026-12-21: the `jump` engine (docs/MIP.md), a weighted local search after Feasibility Jump.
Alone at 120 s on 68 collection models that had no point after a 480 s default race, it found a
replayed point on 33, mostly far from the reference value (relative distance 0.05 to above 50). That
default race ran with the short reserve described below; with it fixed, the default arms find a
point on 27 of the 68, and 14 of jump's 33 are on models where they find none. In a paired 480 s race
on the 79 large development models (`-k 4 -m 5000`), jump in place of `scip-perm2` found points on 52
models against 38. In that race jump held the best incumbent on 25 models and was the only arm with a
point on 14, but the race solved 7 against 8. The one difference is neos-5129192-manaia: in the
default race scip-mem proved it at 280 s; with jump, scip and scip-heur ran to 224 and 219 s before
stopping on memory, and scip-mem was killed at the deadline. One model in one run, with different
SCIP arms on each side, so the cause is not isolated. By the rule registered before the run (no
fewer solved), jump stays out of the default portfolio; a rules file can add it.

The first paired race found that the race reserve of about 0.3 s (2026-12-19) was shorter than the
engines' overrun of their own limit, so every HiGHS and SCIP arm that ran to the deadline was killed
and its incumbent lost (HiGHS on 72 of 79 models). The reserve now adds the parent's read time; in
the second race HiGHS was still killed on 30 and the SCIP rerun on 20. Development comparisons run
between 2026-12-19 and 2026-12-21 lost such incumbents (shown on the 79 large models); the full
benchmark ran before that change, with a grace of 5 s plus 5% of the limit.

A traced 120 s race on shs1023 showed why: SCIP built its model for 0.8 s off its own clock and then
ran 2.5 s past its limit in the root phase, and HiGHS never reported. Since 2026-12-21 HiGHS and SCIP
arms stream their best point to the race every 0.5 s, so a killed arm keeps its last printed point
(docs/MIP.md).
How many points this recovers on the 79 models is not measured yet.

### 4. Integral objectives close to closing (5 instances)

Thirty unsolved instances have integral objective coefficients on integer columns only. Twenty-three
of them have both a point and a bound. Rounding each bound up to the next integer closes none of the
23.

Five of the 23 are within three units of closing:

| Instance | Incumbent | Bound | Bound rounded up |
| --- | ---: | ---: | ---: |
| chromaticindex1024-7 | 4 | 3 | 3 |
| neos-5052403-cygnet | 182 | 181 | 181 |
| seymour | 423 | 419.55 | 420 |
| sorrell3 | −16 | −19 | −19 |
| supportcase10 | 7 | 4 | 4 |

The analysis assumes a lattice step of 1; it did not check the gcd of the objective coefficients.

**Feature: lattice-step proofs.** When the gap is a few units, run CP-SAT or SAT on the feasibility
model with `objective ≤ z − 1` added. Campaign 3 tried a lattice cut on synthetic models without an
unrestricted proof, so this needs testing on real development instances.

neos-5052403-cygnet also splits into 6 independent components, the largest holding 17 % of the
columns. Solving them separately is a candidate test, with no measured benefit yet.

### 5. Open solvers at 12 threads closed most bound-limited failures

Of the 21 instances lacking only the bound, open 12-thread solvers closed 14. Of the 41 lacking
both, they closed 22. Our HiGHS arm runs on one thread. This analysis cannot separate the effects of
threads, solver version and the perturbed instances.

**Feature: thread reallocation.**

- Once a race is still undecided at a set fraction of the limit, stop the arms whose bound and
  incumbent have not moved.
- Give their cores to the leading arm.
- Compare against the plain race on the development set at the same total core count.

### 6. Reader rejections and wrong grades (5 instances)

- **Reader:** momentum1 and var-smallemery-m6j6 are rejected because HiGHS drops small coefficients
  when it reads them. Fixed on 26 December 2026 by a [native reader](MIP.md#reading-a-model); neither
  has been run again.
- **Replay:** neos-4954672-berkel and rocII-5-11 grade as conflicts. One SCIP point violated rows by
  9.4e-6 on the first and by 1.0e-6 on the second, under a replay tolerance of 1e-6.
- **binkar10_1:** graded wrong because the HiGHS incumbent is 0.82 above the reference value and its
  dual bound lies above it too. The reference belongs to a point that misses integrality by 8e-7;
  MIPLIB lists 6742.2 as its exact objective, which the incumbent matches ([Grading](MIP.md#grading)).

**Features:**

- An exact MPS reader in `lp` (done).
- Point repair before rejection: fix the integer columns, re-solve the LP at a tighter feasibility
  tolerance, and replay the result.

binkar10_1 stays graded wrong under the 1e-9 closure (campaign report), since the grade follows the
reference file.

## Static features: solved versus unsolved

The table compares 160 solved instances with 80 unsolved or wrong ones. No significance tests were
run. Row classes follow the MIPLIB 2017 classification, simplified.

"Knapsack-type" rows cover four classes:

- knapsack: binary rows with general coefficients;
- equation knapsack;
- integer knapsack: integer rows without continuous columns;
- invariant knapsack: binary rows of ones.

The third row of the table combines the mixed-binary, variable-bound and continuous row classes.

| Feature | Solved | Unsolved |
| --- | ---: | ---: |
| nonzeros (median) | 64 000 | 298 000 |
| MPS size (median) | 2.9 MB | 22.1 MB |
| MPS over 50 MB | 5 % | 28 % |
| knapsack-type rows (median share) | 2.9 % | 11.8 % |
| mixed-binary, variable-bound and continuous rows (median share) | 24.8 % | 3.3 % |
| general integers present | 28 % | 36 % |
| integral objective | 39 % | 38 % |
| coefficient range of 10⁶ or more | 9 % | 5 % |
| duplicate columns present | 20 % | 12 % |
| decomposes (largest component under 90 % of columns) | 2 % | 4 % |

Solved count per decile of nonzeros (24 instances each):

| Nonzeros | Solved |
| --- | ---: |
| 123 – 3 138 | 18 |
| 3 408 – 11 408 | 20 |
| 11 751 – 27 203 | 20 |
| 27 383 – 56 400 | 20 |
| 57 301 – 109 706 | 20 |
| 110 790 – 200 055 | 18 |
| 200 601 – 335 643 | 10 |
| 338 324 – 549 920 | 17 |
| 549 920 – 1 318 607 | 12 |
| 1 440 672 – 27 329 856 | 5 |

Size is the strongest contrast. The rows are also mixed differently: unsolved models have a larger
median share of knapsack-type rows and a smaller share of mixed-binary rows. But the row mix is
confounded with size, and the solve rates by dominant row class are close together (0.50 to 0.81).
Any arm rule built on the row mix therefore needs its own test.

## Order of work

| Order | Feature | Instances showing the pattern (overlapping, not predicted solves) | Effort |
| ---: | --- | ---: | --- |
| 1 | SCIP stop-status record and memory-aware arm planning | 23 | S |
| 2 | Primal arm (CP-SAT or SAT by rule, then FJ or Local-MIP) | 13 without a point; 10 lacking only the incumbent | S–M |
| 3 | Root-LP timing, then a root-LP arm if the root dominates | 6 | S |
| 4 | Exact MPS reader and point repair | 4 | S |
| 5 | Thread reallocation | 62 lacking the bound; 36 of them closed by open solvers | M |
| 6 | Lattice-step proofs; component split for neos-5052403-cygnet | 5 | M |

Each feature follows the protocol in MIP.md: one change per variant, the development collection only,
and zero wrong grades.
