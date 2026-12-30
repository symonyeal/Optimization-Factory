# Portfolio MIP solver and MIPLIB benchmark

`mip` ([crates/mip](../crates/mip)) solves a linear MIP in MPS format, or a [nonlinear model](#nonlinear-models) in AMPL's `.nl`
format, by racing several solver configurations, called arms, on the same instance. Each arm is HiGHS 1.16.1, SCIP 10.0.2, the
branch-and-price solver GCG 4.0.2 ([below](#dantzigwolfe-arm)), the factory's Benders decomposition ([below](#benders-arm)),
CP-SAT (OR-Tools 9.15), the SAT solver Glucose 4.2 or SHOT 2.0.0 (nonlinear models) with its own settings, running in its own process.
CP-SAT and Glucose take integer models only ([below](#cp-sat-and-sat-arms)). The first arm to prove optimality, infeasibility or unboundedness
ends the race. An unbounded verdict needs two checked pieces of evidence: a feasible point, which
the race replays like any incumbent, and an improving recession direction d of the continuous
relaxation. HiGHS finds d from the cone LP: minimize the objective over d, with each row side and
bound made homogeneous and each free component of d boxed to [-1, 1]; a negative optimum gives d.
In one probe on neos-3230376-yser the cone LP took 0.7 s and the relaxation's own simplex ray
311 s. The race checks d itself: scaled to max|d| = 1, a component may cross a finite bound by
1e-9, a row activity may cross 0 on a finite side by 1e-9 times the sum of its terms' absolute
values, and the objective must improve by more than 1e-6 · max(1, max|c|). With rational data an
exact point and direction prove the MIP unbounded (Meyer 1974); the race's check is in floating
point, so it certifies the claim only up to these tolerances. When HiGHS or SCIP reports only that no optimum exists (infeasible or
unbounded), or reports unbounded without a point, the arm solves the model with objective 0 in its
remaining time to find the point; an infeasible objective-0 model proves the first kind
infeasible. A claim without a checked direction keeps its point as an incumbent and the race goes
on. Nonlinear models, quadratic ones included, never get an unbounded verdict. `-o` writes no file
for an unbounded verdict. Each command runs
on a thread with a 1 GiB stack reservation, as SCIP overflowed the 1 MiB Windows default on
supportcase31. `mip bench` runs a MIPLIB 2017 set this way on every core, grades each result against
the official reference values, and can resume after an interruption.

The factory does not reimplement a general MIP solver; existing solvers stay the engines. Its contribution
on MIPLIB is the portfolio: arm selection, process control, combination of bounds across arms,
independent replay of every incumbent, and a grading protocol that counts wrong answers.

## Why a portfolio

MIP solve times vary widely with the random seed and with variable or constraint order on the same
instance (performance variability), and engines differ from one instance to the next. With k cores free for one instance, running k
different arms and keeping the first proof turns that variability into speed. Process isolation is the
mechanism:

- HiGHS fixes its thread pool at the first solve in a process, so each arm runs in its own process,
  with one thread unless its settings ask for more (`threads` of HiGHS, `num_workers` of CP-SAT).
- A finished race kills the other arms and frees their memory at once. A crash in one arm leaves the others running.
- Every arm reads the same original MPS, so the bounds of all arms are valid for the instance (below).

## Reading a model

`lp::Model::mps` ([mps.rs](../crates/lp/src/mps.rs)) reads uncompressed linear MPS, fixed or free, with
`OBJSENSE`, `RANGES`, integer markers, `LAZYCONS` rows and `INDICATORS`. It takes the whole model or
refuses the file: an unknown section (`SOS` is one), a duplicate entry, a semi-continuous column, a negative upper bound
without a lower one, a coefficient of 1e20 and more, or a name with spaces is an error. The set names of
`RHS`, `RANGES` and `BOUNDS` are ignored. It replaced the HiGHS reader on 26 December 2026. On the 690
collection models of up to 12 MB, 652 read identically in every field, 34 more now read, and 4 are refused
by both for a coefficient of 1e20 or more. Two of the 34, bc and bc1, are refused before solving (below).
With all files cached it took 18 s for the 690, the HiGHS reader 75 s. Of the 289 files of 12 to 120 MB, 271 read identically, 2 are
refused by both and 16 more now read, 3 of which are then refused because the engines would drop coefficients of 1e-9 and less; it took 102 s, the HiGHS reader 347 s. The 86 files above 120 MB have not been compared.

An indicator row holds only where its binary column has the given value. The replay checks that rule
as written. The engines get `Model::flat`, the same columns with each indicator row in big-M form, M taken from the column
bounds. An infinite M is an error, except for SCIP, which then takes the rows as its own indicator constraints and branches on
them without an M. With SCIP alone on 18 development models, 60 s, the big-M form proved 6 and SCIP's own rows 2, with points on 11 and 5. One of the 6,
rpp22falsei, took 59 s and ended without a point in a rerun. Because a binary at distance e from an integer
frees M·e of its row, the engines' tolerance shrinks with the largest M, to 1e-9 at the least. Above
M = 1000 that no longer holds M·e to 1e-6; the replay and the [strict value](#grading) catch what is left.

HiGHS and SCIP drop coefficients of 1e-9 and less. `Model::fits` refuses a model where they can move a row by
more than 1e-7 over the column bounds, as in bc and bc1. On momentum1 and var-smallemery-m6j6 they cannot.

## Combining arms

Write s = +1 when minimising and −1 when maximising, z for an incumbent value and zb for a dual bound.
An arm's dual bound is a bound on the original model's optimum, whatever that arm's presolve did. So

- the primal bound is the best z among incumbents that **replay** on the original model: finite,
  integrality violation at most 1e-6, every bound or row side b missed by at most 1e-6 · max(1, |b|)
  (an absolute 1e-6 test rejected a point SCIP reported on mas76: row c2, side 157344.61033, missed by
  1.0e-6, which is 6e-12 relative),
  and the objective recomputed from x equal to the arm's report within 1e-6 · max(1, |z|);
- the dual bound is the best zb (largest s·zb) among arms that ended at a limit or an optimum;
- the instance closes when |z − zb| / max(1, |z|) ≤ 1e-9, even when no single arm
  closed it. The verdict then names no winner, and the summary counts it as `(joint)`.

On a linear model an infeasible limit point marks that arm as `conflict` and excludes its point and bound; on a
[nonlinear one](#nonlinear-models) only the point goes.
A feasible vector with a missing or inconsistent value, a failed proof replay, incompatible proof claims or a dual bound crossing a replayed point by more
than the feasibility tolerance makes the verdict a conflict. A verdict conflict grades as wrong.
An open numerical gap remains unsolved. Numerical closure does not certify an exact optimum.

The parent checks completed reports together before stopping on a proof. The instance clock starts
before the parent reads the model. Worker budgets reserve 250 ms plus the parent's read time,
at most a quarter of the limit, for reporting, and 50 ms for cleanup. Engines overran their own
limit by 0.9 to 11.5 s on three large models. In a 480 s race on 79 large development models,
250 ms alone let every arm that ran to the deadline be killed (HiGHS on 72 models, the SCIP rerun on
43); with the read time added, HiGHS was still killed on 30 and the SCIP rerun on 20. The overrun is
engine time: in a traced 120 s race on shs1023 (2026-12-21), SCIP built its model for 0.8 s before
its clock started and then ran 2.5 s past its own limit in the root phase; HiGHS, which emits no
trace, never reported. So HiGHS and SCIP arms also stream their points: the engine hands each
improving point to the arm (HiGHS's improving-solution callback, SCIP's best-solution event), and
every 0.5 s the arm prints the best point found since its last print as a `limit` report, before its
final report. The parent kills unfinished arms 50 ms before the deadline and keeps each arm's last
complete line of output. An arm killed at the deadline, or one that exits with an error, contributes
its last printed point, replayed like any other, and no bound; a point found in its last 0.5 s is
lost. An engine panic (a rejected setting) ends the arm with an error at once. Checked 2026-12-21
on a1c1s1, 20 s race, arms whose engine limit was set past the deadline: both were killed, and the
race replayed the SCIP point (13780.39, presolve on) and the HiGHS point (12237.99). Parsing, process creation, polling, cleanup and replay can exceed the
requested limit.

### Point exchange

The streamed points also go to the other arms while they run. The parent replays each point on the
original model and sends one that beats every earlier point to all other arms whose engine takes
points, as a line on their standard input. An engine picks up the latest point it was sent:

| Engine | Gives | Takes |
| --- | --- | --- |
| `highs` | improving-solution callback | user-solution callback, at the root and before every dive |
| `scip` | best-solution event | a heuristic plugin, called between presolve rounds, LPs and nodes |
| `jump` | each point found | moves to the point and then has to beat its objective |
| `cpsat` | solution callback | nothing: the search has no entry for a point once it runs |
| `sat` | nothing | nothing |

HiGHS and SCIP check a received point again on the original problem, then prune with its objective
like any incumbent of their own. A rejected point changes nothing. Only points are exchanged. Bounds
stay with their arms and meet in the parent. An arm's report counts the points it took (`fed`).
`-x 0` turns the exchange off.

**Measured on 26 December 2026**, exchange off against on: 60 development models, the first four default
arms, 60 s, three models at a time, 2,500 MB for the SCIP arms of a model, the two variants alternating
in blocks of six models.

| | `-x 0` | `-x 1` |
| --- | ---: | ---: |
| Solved | 15 | 14 |
| Graded wrong | 0 | 1 (dale-cta, reference error, [Grading](#grading)) |
| Shifted geometric mean time | 47.4 s | 46.3 s |
| With a point | 57 | 57 |
| At the reference value | 23 | 26 |
| Points taken by arms | 0 | 595 |

Fourteen models were proved by both. Their time ratio on to off, each time shifted by 10 s, is 0.91
(geometric mean, 95% interval 0.79 to 1.05), and the median is near 1; disctom (11.3 s to 0.8 s) and
pigeon-10 (17.3 s to 4.7 s) carry the difference. Off alone proved brasil in 52 s, on alone dale-cta in
18 s. Of the 44 that neither proved, 14 ended with a better point with exchange and 12 with a worse one.
A gain is not established at 60 s. The rule fixed before the run was no fewer proofs and no wrong answer.
Exchange meets it only with dale-cta counted as proved, which was decided after the run on the evidence
under [Grading](#grading). It stays on for that reason. Builds, tests and Max-Cut runs at the lowest
priority overlapped both variants. A first run of the same comparison is void, because a point arriving during
presolve crashed SCIP: SCIP 10.0.2 prints the heuristic that found the best solution after each presolve
stage without testing for none. The arms now name their own heuristic, and the test `fed_presolve` covers it.

Set `MIP_TRACE=1` for diagnostic stderr records keyed by process ID. Capture receipt times on
one monotonic clock and drain stderr continuously. SCIP emits up to 512 progress events per arm.
Concurrent writes can interleave. Treat malformed records and absent events as missing. A point
event precedes validation. Only replay on the original model can validate that point.

## Default arms

`mip portfolio -k K` prints the default arms for K cores. Below 8 cores they are the first K arms of the table,
one thread each. From 8 on, HiGHS runs on four threads (arm highs-t4) in place of arm 2, beside arms 1, 3, 4 and 5,
and further cores go to the arms from 6 on. Settings use the solvers' own
names (HiGHS options; SCIP parameters, plus `heuristics`, `presolving` and `separating` set to
`default`, `aggressive`, `fast` or `off`, and `emphasis` set to `cpsolver`, `easycip`, `feasibility`,
`hardlp`, `optimality` or `numerics` for SCIP's preset of the whole search). In SCIP 10.0.2 `separating aggressive` and `optimality`
also switch on the Lagromory separator, which SCIP's defaults leave off. It can cut off the optimum of a model with a quadratic
objective: SCIP's own program with this one setting changed ended with a worse optimum on 12 of 1,900 small random integer models
with a convex quadratic objective and on none of 1,900 linear ones. The factory keeps it off in every preset; a setting of its own can switch it on.

| # | Arm | Engine | Settings |
| ---: | --- | --- | --- |
| 1 | scip | SCIP | defaults |
| 2 | highs | HiGHS | defaults |
| 3 | scip-heur | SCIP | heuristics aggressive, seed shift 1 |
| 4 | scip-perm2 | SCIP | variable and constraint permutation seed 2, seed shift 2 |
| 5 | highs-s1 | HiGHS | random_seed 1, mip_heuristic_effort 0.3 |
| 6 | scip-sepa | SCIP | separating aggressive (no Lagromory cuts), seed shift 3 |
| 7 | scip-pre | SCIP | presolving aggressive, seed shift 4 |
| 8 | highs-s2 | HiGHS | random_seed 2 |
| 9+ | scip-perm*i*, i = 8, 9, … | SCIP | permutation seed i, seed shift i |

**Measured on 26 and 27 December 2026**, 60 s a model. Seventeen configurations, among them presets of SCIP that no arm used,
first ran by themselves (14 on one core, 3 on four) on 24 development models that the default arms had not proved in 20 s. No single one stood out, so the four that
complemented each other best became the candidate for four cores. The candidate for eight had won on 30 other models before
(8 proofs against 7, time ratio 0.783). Both then met the default on development models that had not chosen them, without those the
default had proved in under 2 s. The default had run on all of these models before, which favours it. The rule was fixed before these
runs: a candidate needs no new wrong answer, no fewer proofs, and either more proofs or less time where both prove.

| | 4 cores | 8 cores |
| --- | --- | --- |
| Candidate | highs, scip-heur, scip-pre and SCIP with emphasis `easycip` | highs-t4, scip, scip-heur, scip-perm2, highs-s1 |
| Models | 60 | 30 |
| Proofs, default and candidate | 27 and 25 | 14 and 15 |
| Candidate's time over the default's where both prove, geometric mean (95% interval) | 0.855 (0.721 to 1.013) on 25 | 0.807 (0.748 to 0.871) on 14 |
| Outcome | default stays | candidate is the default from 8 cores on |

The proofs include dale-cta and, on eight cores, australia-abs-cta, whose reference values are wrong ([Grading](#grading)). dale-cta is
one of the two that only the four-core default proved. Low-priority builds and tests ran on the same laptop. The eight-core default of that time included
scip-sepa with Lagromory cuts still on; neither candidate has that arm. Line-ups for more than eight cores are not measured, nor are longer limits. Native MIP arms request relative gap 1e-9 and absolute gap zero by default.
A portfolio file (`-p`) replaces the default: either a list of arms, the same JSON as `mip portfolio`
prints, or a list of rules ([next section](#rules-on-the-constraint-hypergraph)). This file is the
interface for agentic tuning ([below](#agentic-tuning)).

## CP-SAT and SAT arms

The OptinAGI study ([Agentic MIP](AGENTIC-MIP.md)) gave its agent CP-SAT and CaDiCaL beside SCIP
and HiGHS. Both take integer data, so these arms solve the **integer form** of the model
([ip.rs](../crates/mip/src/ip.rs)):

1. Bounds of integer columns are tightened by activity-based propagation on the rows (at most 20
   passes), rounded inward. Every feasible point satisfies the new bounds; an empty domain proves the
   model infeasible, and the form becomes the single row 0 ≥ 1.
2. A fixed column (l = u) becomes a constant on the row sides. Every other column must be integer
   with finite bounds after step 1; a free continuous column, or an unbounded integer column, means
   no integer form.
3. Each row and the objective are scaled by the least 10^k, k ≤ 6, that makes their coefficients
   integer, and the sides round inward. A value within two units in the last place of an integer
   counts as that integer: that is the error of reading a decimal into a double and multiplying by
   10^k, and nothing larger is absorbed.

Because the activity of an integer point is an integer, the form has the model's feasible set and
optimum as doubles hold them. A proof on it is a proof on the model. If the objective has no such
scaling, or its value could overflow 64-bit integers, the form decides feasibility only and the arm
reports no optimality or dual bound. Incumbents still replay on the original model like any other
arm's: each arm reports the model objective of its point, not the scaled one.

| Engine | Arm JSON | Solver | Applies to | Settings |
| --- | --- | --- | --- | --- |
| `cpsat` | `{"name": "cpsat", "engine": "cpsat"}` | OR-Tools CP-SAT through its Python package | any model with an integer form | CP-SAT parameters by name, e.g. `[["num_workers", "8"]]`; one worker by default |
| `sat` | `{"name": "sat", "engine": "sat"}` | Glucose 4.2 through RustSAT 0.7.5 | pure binary models with an integer form | none |
| `jump` | `{"name": "jump", "engine": "jump"}` | weighted local search after Feasibility Jump, in this crate ([jump.rs](../crates/mip/src/jump.rs)) | linear models | `seed` (default 0); `moves`, a move cap that ends the search before the deadline, so a run does not depend on machine load |

- **CP-SAT** prints a new best point as it finds it, at most one per 0.5 s. It runs as `python -c` with the embedded [cpsat.py](../crates/mip/src/cpsat.py); the race spawns
  Python directly, so a finished race kills it like any arm. The interpreter is `MIP_PYTHON`, else
  `python`, and it needs `pip install ortools`. An unknown parameter makes the arm fail. Point
  `MIP_PYTHON` at the interpreter itself, not a launcher or venv shim, or a kill may leave CP-SAT
  running. A parameter such as `relative_gap_limit` makes CP-SAT stop with a gap and still say
  OPTIMAL; the race then reports a conflict, so leave such limits to `-t`.
- **SAT** encodes each row as pseudo-Boolean constraints: the generalized totalizer when the weights
  sum to at most 4096, a binary adder otherwise. It minimises by linear search: each solution of value
  v adds the constraint c·y ≤ v − 1, so UNSAT proves the last solution optimal, and UNSAT before any
  solution proves infeasibility. An encoding past 2·10⁷ clauses is abandoned, and the search stops at
  a limit once the objective constraints pass it. rustsat-cadical 0.7.5 did not build here under MSVC
  (its source includes `unistd.h`); rustsat-glucose did.
- **Jump** searches for points only and never reports a bound. From x = 0 clamped into the bounds,
  it takes a random violated row, tries up to 24 of its columns at the value that minimises the
  weighted violation, moves the best one if it lowers that violation, and otherwise adds 1 to the
  row's weight. Each feasible
  point, its own or one from another arm, tightens an objective cutoff row. It reports `limit` with
  the best point it found itself.
- None of these arms reads `-m`; the memory budget is split among the SCIP and decomposition arms.

An arm whose model has no integer form reports `error` at once and the race continues. None of these engines
is in the default schedule; a rule routes them, for example
`{"name": "pure-integer", "when": {"continuous": [0, 0]}, "arms": [...]}`.

A 60 s race on this laptop, one core per arm (`scip`, `highs`, `cpsat`, `sat`), on the three
smoke-set instances without continuous columns:

| Instance | scip | highs | cpsat | sat | Reference |
| --- | ---: | ---: | ---: | ---: | ---: |
| qap10 | 454 | 482 | **354** | 542 | 340 (opt) |
| academictimetablesmall | — | 5132 | — | — | 0 (opt) |
| gen-ip002 | −4783.73 | −4762.79 | no form | no form | −4783.73 (opt) |

Entries are incumbents at the limit; no arm proved optimality. gen-ip002 has no integer form: 41 of
its columns have only a lower bound (`LI` in the MPS), so their domains are unbounded; its
coefficients also carry eight decimals, past the k ≤ 6 scaling. One run of three instances is evidence that the arms work, not
a measure of their value on the benchmark. A check with a 13-pigeon, 12-hole instance, which HiGHS
refutes at once and CP-SAT without presolve does not, ended the race in 0.20 s with the CP-SAT arm
killed and no Python process running `cp_model` left (rerun 2026-12-15 after the audit fixes).

## Dantzig–Wolfe arm

`{"name": "dw", "engine": "dw"}` runs [GCG](https://gcg.or.rwth-aachen.de/) 4.0.2, the branch-price-and-cut
solver of the SCIP Optimization Suite 10, through its C interface ([dw.rs](../crates/lp/src/dw.rs)). It
comes in the same bundle as SCIP, so it adds no download. Settings are SCIP's and GCG's parameters.

Order the rows so that the model reads min Σₖ cₖ'xₖ with Σₖ Aₖxₖ ≥ b, the linking rows, and xₖ ∈ Xₖ, the
blocks. The decomposition replaces each Xₖ by the convex hull of its points and generates those points by
solving one small MIP per block. Its root bound is at least the LP bound, and can only be better where some
block's LP relaxation has a fractional vertex (Geoffrion 1974). GCG then branches and cuts on that master problem.

- **Blocks.** `lp::Model::dw(opts, master)` takes the linking rows from the caller, which knows them when it
  built the model. The arm passes none, and GCG searches for a structure on the presolved rows.
- **No blocks.** With fewer than two blocks the arm stops at once with `stop` = `blocks`, and its core is free.
- **Points and bounds** go through the same replay, combination and streaming as the other arms'. It sends its
  points to the other arms and takes none.
- **Continuous columns.** On a model with one, the arm reports its best point and claims nothing, with `stop` = `continuous`. GCG 4.0.2 ended
  beasleyC1 as optimal at 102, where the optimum is 85, and gave arki001 a bound of 7603032 above its optimum 7580813. Those are 2 of the 23
  bounds it gave on such models among the 110 below; none of its 8 bounds on integer models was false. The arm fails on both
  with GCG's setting for continuous columns (`relaxing/gcg/mipdiscretization`) on or off. GCG's own program gives the same 102 when it runs `optimize`
  alone; after a separate `detect` it claimed nothing false in 40 s.

`MIP_TRACE=1` prints the number of blocks and GCG's max-white score. The score does not say whether the
decomposition pays: over 25 models in 10 s it was 0.97 on ab71-20-100, where the arm ended 32% from its bound,
and 0.13 on gap-8-48, which only this arm proves in 30 s. So no rule on the score is in the default schedule.

Measured on 26 and 27 December 2026, before the rule on continuous columns:

- **Race** on 15 generated models with blocks, fresh seeds, four cores, 30 s. The default arms proved 12 with a shifted geometric mean of 3.4 s;
  with this arm in place of `scip-perm2` they proved 14 in 2.0 s.
- **Alone** on the 110 MIPLIB models of the [Benders test](#benders-arm), one core, 20 s. This arm called 15 optimal, SCIP 39 and HiGHS 42. One of
  the 15 is false (beasleyC1), and 10 of them have continuous columns, so the arm would now claim 5. SCIP's and HiGHS's counts include rocI-3-11,
  which grades as wrong (see the reference optima below). On opt1217 the arm found the optimum with an infinite bound, which graded as a conflict.
  Of the 110 models 16 come from the 58 held back for a final test, so this comparison chooses no default arm.

The arm won 6 of the 15 races, all on integer models. So it belongs in a rule or a caller's portfolio for assignment, packing and
similar models, and not in the default schedule.

GCG's Benders mode (`relaxing/gcg/mode` = 1) does not run in this bundle: GCG 4.0.2 asks SCIP for the
parameter `benders/gcg/lnscheck`, which SCIP 10.0.2 does not have. GCG's own program fails the same way.

The factory stays on this bundle although a newer one exists. On 26 December 2026 the bundle v0.15.0 (SCIP 10.1.1,
GCG 4.1.0) ran against v0.12.0 (SCIP 10.0.2, GCG 4.0.2) with the same `mip`. The rule, fixed first: replace the old one with no new wrong
answer, no crash and no fewer proofs.

| Test | v0.12.0 | v0.15.0 |
| --- | --- | --- |
| `dw`, 30 structured models, one core, 30 s | 25 proved | 23 proved, time ratio on the 23 proved by both 1.007 (95% interval 0.915 to 1.107) |
| `scip`, 48 development models, one core, 60 s | 16 proved | 20 proved, time ratio on 16 0.902 (0.765 to 1.064) |
| Graded wrong | 1: australia-abs-cta | 3: australia-abs-cta, dale-cta and amaze22012-06-28i |

The first two are [known errors of the reference values](#grading). The third is new and real: 10.1.1 calls the model `infeasible`, and a
point of value 0 replays on it.

SCIP's own program reproduces the wrong answer on the problem as our arm builds it, written to a file: 10.1.1 returns `infeasible`
at default settings, 10.0.2 the optimum 0, and so does 10.1.1 with `misc/usesymmetry` = 0. Given the point, 10.1.1 accepts it. On the
original MPS file 10.1.1 found the optimum in all six runs tried, so the fault depends on how the same model is written down.

## Benders arm

`{"name": "benders", "engine": "benders", "set": [["threads", "4"]]}` splits a model the other way: few *columns* tie the blocks
together ([benders.rs](../crates/lp/src/benders.rs), written here on HiGHS and SCIP). Write the model as
min c'y + Σₖ dₖ'xₖ with loₖ ≤ Tₖy + Wₖxₖ ≤ hiₖ. Once y is fixed the blocks are separate LPs with values Qₖ(y), and the master keeps y
and one column θₖ ≥ Qₖ(y) per block, known through cuts from the blocks' LP duals (Benders 1962).

- **Master.** The integer columns, the continuous columns the caller names in `lp::Model::benders(opts, link)`, and every row on
  them alone. Without names, the continuous columns in the most rows join if that at least halves the largest block, such as a
  capacity that every period shares. The blocks are the connected parts of the rest. A block is an LP, so integer
  second-stage decisions stay in the master: always correct, not always fast.
- **Cuts.** The right side of each cut is recomputed from the multipliers by weak duality, so a cut does not inherit the LP
  solver's error. Two tolerances remain: the rounding of that sum, and reduced costs and coefficients of 10⁻⁹ and less on a column
  without a bound, which count as 0. A ray of an infeasible block gives a cut the same way. A model found infeasible at the root
  rests on HiGHS's status, as in the HiGHS arm.
- **Root.** Cuts at points between the master's optimum and the best known point (Ben-Ameur and Neto 2007; Fischetti, Ljubić and
  Sinnl 2017) until the LP bound stops moving.
- **Tree.** SCIP solves the master and asks for cuts at each integer point through `Options::lazy`, rows on demand, which any model
  can use. The blocks' solutions complete each point to one of the whole model.
- **Threads.** The block LPs of one point are solved at the same time, each from its last basis.
- **No blocks.** Without a continuous column outside the master the arm stops with `stop` = `blocks`. `stop` = `tolerance` means SCIP
  closed the master but the point costs more than 10⁻⁶ relative above its bound; the arm then claims no optimum. `stop` = `numerics` means a block gave no usable cut.

Measured on 26 December 2026 on 14 generated models with fresh seeds, 30 s, a machine with 8 cores; the mean has shift 1 s and
counts an open model at 30 s. These are the families the
method is made for: location with and without capacities and demand scenarios, network design under scenarios, and capacity
expansion with storage. They say nothing about other models.

| Engine | Cores | Proved | Shifted geometric mean |
| --- | --- | --- | --- |
| Benders | 4 | 13 of 14 | 1.5 s |
| Benders | 1 | 13 of 14 | 2.7 s |
| HiGHS | 4 | 11 of 14 | 4.4 s |
| SCIP | 1 | 9 of 14 | 7.1 s |

Every optimum agreed. The gains grow with size: plant-25-50-100 (25 sites, 50 customers, 100 scenarios) took 4.3 s on 4 cores,
where HiGHS and SCIP ended 100% from their bounds. plant-30-60-200 stayed open at 1.5%.

On 110 MIPLIB models, none in the benchmark set, it gave no wrong answer in 10 s on one core and
proved 8. 32 had no block. In 17 the race ended the arm at the deadline before it could report its bound; run again, that
happened to 8 of the 17, and with SCIP's arm in its place to 3. Some of these
models were used to fix the arm, and 16 come from the 58 held back for a final test, so this is no independent test. On general models it is weak, as expected, so it is not in the default schedule. A rule file or the caller chooses it.

## Nonlinear models

`lp::Model` takes nonlinear terms in rows and objective ([expr.rs](../crates/lp/src/expr.rs)): sums, products, constant powers,
exp, log, absolute value, sine and cosine, stored as a list of steps so that a shared subexpression is kept once. Constants, linear terms,
squares of a column and products of two columns that are terms of a sum join the model's linear and quadratic parts, so a linear model written
with expressions stays linear. Nothing is multiplied out: (x − 1)² stays a nonlinear step, which HiGHS does not take.

**Files.** `mip` reads `.nl` files in text and binary form, the format AMPL, Pyomo and JuMP write ([nl.rs](../crates/lp/src/nl.rs)). Division, square
root, minimum, maximum, tangent, the hyperbolic functions and their inverses are built from the steps above, and a^b with a variable
exponent becomes exp(b log a), which asks for a > 0. A file with anything else (arcsine, arctangent, floor, if-then-else, logical
or complementarity rows, imported functions, AMPL's own sets for piecewise-linear terms) is refused with the place and the reason.

**Special ordered sets.** Of a set's columns, in their order, at most k = 1 or 2 neighbours may be nonzero
(Beale and Tomlin 1970). `lp::Model::sos` holds them. In an `.nl` file the columns with the same value of the suffix `sosno` form a set,
of type 1 where it is positive and type 2 where it is negative, ordered by the suffix `ref`. The replay counts the largest |x_j| outside
the best k neighbours as the violation, with no scaling. `lp` gives SCIP the sets as constraints of its own. `Model::flat`, which the other engines need, writes them with binaries: a binary y_w for each window w of k
neighbours, Σ y_w = 1, and l_j Y_j ≤ x_j ≤ u_j Y_j, where Y_j sums the y_w of the windows that hold column j. A set of type 1 over binaries is
the row Σ x_j ≤ 1. A column without a finite bound gets the one that a linear row implies from the bounds of its other columns, and
is an error where none does. SCIP's arm in `mip` takes the flat form too and the sets themselves only where such a bound is missing. This was decided on the six
MINLPLib models that have sets (all of type 1), in three orders of rows and columns, 30 s, one core. Neither form proved one, the flat form left the smaller
gap in 12 of the 18 pairs, the least that the rule fixed before asked for, and it found a point in 15 against 16. The models come from one family, so this says little about others.

**Engines.** Two take these models:

- **SCIP** searches for the global optimum by spatial branch-and-bound, convex or not. Its proofs can fail (false optima, below). Each step becomes one SCIP expression.
- **SHOT 2.0.0** ([shot.rs](../crates/mip/src/shot.rs), [source](SOURCES.md#shot-and-its-test-models)) works by outer approximation: a sequence of MIPs with
  supporting hyperplanes, and NLPs for points. It proves optima of convex models. On nonconvex ones it is mainly a source of
  points. The race writes the model as an `.nl` file and starts the program that `MIP_SHOT` names directly, so a finished race ends it. It reports once, at its end, and
  takes no points; its point then goes to the arms still running.

```sh
export MIP_SHOT=/opt/SHOT/SHOT     # without it the default schedule has SCIP arms only
mip solve model.nl -k 4 -t 600
```

Without a rule file, a nonlinear model gets the SCIP arms of the default schedule with SHOT second. HiGHS, GCG, Benders, CP-SAT, Glucose
and the local search refuse it, except that HiGHS takes a convex quadratic objective over linear rows and continuous columns.

**What is accepted from SHOT.** It gives columns without bounds a bound of its own (2·10⁹ for integers, 10¹² for the variable that
stands for a nonlinear objective), and its bound and its infeasibility proof hold only inside those. So its bound counts only when every integer column
is bounded within 2·10⁹, by its own bounds or by the linear rows, and the bound is below 10¹² in size, and infeasibility only when the objective is not nonlinear as well. Infeasibility
that SHOT marks as local is a limit here.

**Points that miss the replay.** On a nonlinear model such a point is dropped, whichever engine gave it, and the arm's bound stays, since it does not rest on the point; the
race goes on. The size of the miss does not matter: on MINLPLib SCIP's points missed by 2.8e-6 to 4.3, the last on a model with values of 3·10⁹. So the bound is
trusted as far as that of an arm without a point, and a point with a value that is not finite is still a conflict. On a linear one the arm loses its bound as well, and a claimed optimum makes the verdict a conflict ([above](#combining-arms)).

**Tolerances.** Rows hold to 1e-6, so a point can pass the true optimum by 1e-6 times a row's price, and two correct engines can
disagree by that much. The engines stop at a gap of 1e-6, a nonlinear model closes at 1e-5 instead of 1e-9, and bounds that cross
conflict from 1e-4 instead of 1e-6. Its grade allows 1e-4 for the same reason. Points replay as before, and a row without a value at a
point, such as the logarithm of a negative number, counts as violated.

**Measured on 27 December 2026** on [SHOT's own test models](SOURCES.md#shot-and-its-test-models) with known optima: 85 converted from OSiL (by
SHOT's own folders 59 convex, 23 nonconvex and 3 without a label), and the 82 of MINLPTests.jl, which are small. 20 s a model, 8 cores in use, the times as in [Grading](#grading).

| Arms | Cores a model | Proved, of 85 | Time (s) | Proved, of 82 | Time (s) |
| --- | ---: | ---: | ---: | ---: | ---: |
| scip | 1 | 72 | 3.00 | 80 | 0.41 |
| shot | 1 | 67 | 4.07 | 54 | 4.64 |
| scip, scip-heur | 2 | 74 | 2.72 | 80 | 0.40 |
| scip, shot | 2 | 79 | 2.05 | 80 | 0.38 |
| scip, scip-heur, scip-perm2, scip-sepa | 4 | 78 | 2.21 | 80 | 0.37 |
| scip, shot, scip-heur, scip-perm2 | 4 | 78 and one false | 1.87 | 80 | 0.37 |

- **SHOT in the second place.** On two cores it proved five models of the 85 that scip-heur in its place did not, and lost none; where both prove, the
  time ratio is 0.85 (95% interval 0.71 to 1.01). On four cores the counts are equal: the line-up with SHOT gains one model and makes a false claim on another,
  ex1252a, which the SCIP arms proved. Its time ratio is 0.83 (0.73 to 0.94) on the 77 both prove. Each line-up ran once; a repeat of scip and shot on
  two cores proved 78, because nvs05 closes only at the time limit. The models are SHOT's own choice and favour it. More than four cores are not measured.
- **Agreement.** 114 models are proved by each engine alone, and on them the optima agree within 9.4e-7 relative. Apart from the false one
  every proved optimum is within 2.4e-6 of its reference. On fo7 SHOT alone returned a point that failed the replay, so it was dropped.
- **False optima.** SCIP 10.0.2 can lose the optimum of a nonconvex model. In the last line of the table scip-perm2 called 131,564.57 optimal
  for ex1252a, whose optimum is 128,893.74. Points are replayed, but nothing checks a bound: the race notices only if some arm finds a better
  point before it ends. On one
  core under four permutations of rows and columns SCIP gave 621 correct proofs in 668 runs and 2 false ones, both on ex1252a. SCIP's own program does
  the same: on a file of that model it ended 3 of 12 permutations within 40 s, 2 of them with a false optimum. The factory's arm made 7 false claims in 12
  permutations of 45 s; what separates the two rates is not known beyond a dependence on the last digits of the coefficients.
- **What was tried against it**, same runs. A feasibility tolerance of 1e-8 gave 623 correct proofs and 2 false ones, on nvs21 instead. Without cutting
  planes there was no false one but only 592 correct; without Gomory, strong Chvátal–Gomory and aggregation cuts, 614 and 1 false. The rule, fixed before the cut runs, was
  the fewest false proofs with at most 1% fewer correct ones, so SCIP's settings stay. Where a nonconvex optimum matters, solve it again
  with `separating` set to `off` (1.32 times the time here). Another seed that ends elsewhere exposes a false optimum, but two that agree do not rule one
  out: on ex1252a two permutations gave the same false value.

**Measured on MINLPLib, 27 December 2026.** The [library](SOURCES.md#minlplib)'s 1,609 `.nl` files with scip and shot, and 800 of them, drawn at random, also with scip-heur in
SHOT's place: 20 s a model, two cores each, four models at a time, one run per line-up, engine of commit ecdddad. A proof counts as correct when it agrees with the
library's values within 1e-4. Time is the shifted mean as in [Grading](#grading), and the time ratio, with shot over without, is over the models that both prove, where a time
below 0.1 s counts as 0.1 s. Without that floor the ratio is 0.82 (0.76 to 0.88) on the sample and 0.95 (0.88 to 1.004) on the models that are not convex, so the gain in time on those is not established.

| Models | Number | Proved with shot | Time (s) | Proved with scip-heur | Time (s) | Time ratio (95% interval) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Sample | 800 | 346 | 10.49 | 313 | 11.27 | 0.81 (0.75 to 0.86) |
| convex by the library | 195 | 130 | 7.32 | 107 | 9.47 | 0.65 (0.55 to 0.74) |
| not convex | 585 | 206 | 11.77 | 196 | 12.01 | 0.93 (0.87 to 0.98) |
| no convexity given | 20 | 10 | 7.77 | 10 | 8.51 | 0.52 (0.26 to 0.91) |
| All | 1,609 | 715 | 10.39 | | | |

- **SHOT keeps the second place**, by the rule fixed before the run: at least as many correct proofs on the sample and no more wrong claims. 36 models are proved only with it and
  3 only without it, all three from the gastrans582 family. Neither line-up made a wrong claim on the sample.
- **All models.** 942 of the 1,562 models with a known value end within 1e-4 of it or better, not counting two of the results below. 44 of the 715 proofs are on models that the library lists without a proven
  optimum. They agree with its bounds, but rest on one floating-point run.
- **Five results contradict the library.** SCIP calls glider50, glider100 and glider200 infeasible, which have known points. ex1243 ended as a conflict because SCIP's point
  missed the replay although its value was right; with the rule above it closes at 83402.5064, the library's optimum.
  On sepasequ_convent SHOT's point of 436.18 lies below the library's bound of 481.12. It misses no row by more than 1.3e-8, yet it is not a solution: with its
  binaries no feasible point has every column within 3e-5 max(1, abs(x)) of it. `mip strict` proves that in under a second, and a separate program in exact rational
  arithmetic confirms it. So the point is a product of the tolerances, and the library stands.
- **Special ordered sets.** The run counted the six models with sets as errors, since the reader refused them. Read now, with scip and shot, they all end at the time limit with a point, 1.4% to 50% above the best known value over two runs.
- **The points held exactly.** The [check of nonlinear points](#nonlinear-points) ran on 27 December 2026 on 710 of the models proved above, solved again with scip and shot at 20 s, two cores a model and four models at a time.
  698 ended optimal: 607 (87%) have a proof of an exact point, 75 a point that holds to 1e-9, 12 are undecided, and for 4 no feasible point lies near.
  - The 4 are maxmineig2, ex7_3_5 and kall_congruentcircles_c52 and c72. Their optima hold only by the tolerance of 1e-6. A program in rational arithmetic confirms each, at the point of a separate SCIP run.
  - The interval of a proved objective is at most 1.4e-10 wide, relative to max(1, abs(z)). For 5 models it lies more than 1e-4 from the reported optimum: emfl050_3_3 by 1.1e-3, prolog, hybriddynamic_varcc, parallel and hybriddynamic_fixedcc by less.
  - For 571 of the 607 the library lists a proven optimum, for 34 a proven bound. No proved point is better than either by more than 3.1e-7, relative to max(1, abs(z)).
- **A false optimum the check cannot see.** In that run SCIP called 42.34 optimal on waterno2_02, whose optimum is 39.571; the run above had it right. The point is feasible, so the check passes it. SCIP alone, without a point from SHOT,
  ends at a false optimum with 13 of 24 random seeds. The cause is not known. A single proof by SCIP on a nonconvex model is therefore weaker evidence than two runs with different seeds that agree.

## Structure and allocation

Before the race, `mip` tests the model as read for properties that a specialised method can use, and starts that
method first. The idea comes from MIT Lu Lab's [Agentic Solver](https://mit-lu-lab.github.io/agentic-solver/), whose
solvers each rest on one property that a general solver does not use. Here every property is proved on the stored
data by an exact test with a witness, in about linear time, and no test branches on an instance's name, size or
family ([structure.rs](../crates/mip/src/structure.rs), [allot.rs](../crates/mip/src/allot.rs)).

| Property | Exact test | Arm started first |
| --- | --- | --- |
| Integral relaxation, network | entries ±1, at most two per column, row signs found by union–find with parity (Heller and Tompkins 1956); integral bounds and sides | `relax-flow`: network simplex in integers (`net::flow`), node potentials certify the optimum |
| Integral relaxation, unit rows or columns | rows of equal unit coefficients over consecutive columns, or columns over consecutive rows (shift covering), or a laminar family of either: totally unimodular | `relax`: HiGHS simplex on the relaxation |
| Integral relaxation, balanced | binary columns, set rows with side 1 forming a β-acyclic hypergraph (Anstee and Farber 1984; Fulkerson, Hoffman and Oppenheim 1974) | `relax` |
| Blocks and twins | connected components of the constraint hypergraph, joined also by quadratic, nonlinear, indicator and SOS terms; twins equal coefficient by coefficient | `blocks`: the blocks solved in parallel, each class of twins once |
| Linking rows | the fewest long rows whose removal leaves two or more blocks, no block above 90% of the rows; all columns integer | `dw` (GCG still detects its own blocks; the rows only decide that the arm runs) |
| Benders parts | two or more components of two or more continuous columns once the integer columns are fixed | `benders` |
| Feasibility | binary columns only, zero objective | `sat` |
| Convexity | Gershgorin dominance or interval symmetric elimination with positive pivots on every quadratic form; refuted by a negative 1×1 or 2×2 minor (`lp::Model::convex`) | `highs-qp` on a continuous convex QP; `shot` on a convex nonlinear model when `MIP_SHOT` is set |

A property only decides which arm starts first; it never changes a reported answer. Each kernel's point is replayed
on the original rows like any arm's, its bound comes from its own certificate, and its result joins the race through
`join`. The integral shortcut certifies itself: an LP optimum that is integral is a MIP optimum whatever made it
integral. With k ≥ 2 cores the kernels take at most k − 1 of them and the default schedule fills the rest; `blocks`
takes up to half of the remaining cores for its threads. With k = 1 a kernel that leaves the model open hands over to
the default schedule for the remaining time, seeded with its point and bound; the plan is then named `auto:X>default`.
A rule file (`-p`) that matches the model's shape takes precedence. `-a 0` turns the allocator off, `-n relax,benders`
leaves out the named kernels. The plan's name (`auto:flow+blocks`, or `default`) is the verdict's `rule`.

`mip structure FILE|DIR -k K` prints one JSON line per model: the properties, the detection time beside the read
time, and the plan and arms for K cores; the last line counts each property. `mip features` gains the shape fields
`twins`, `integral`, `network`, `linking`, `parts`, `hinges` and `convex`, so rule files can route on them.
`mmi mps FILE` writes a linear modelling example as MPS and `mmi convex FILE...` prints each example's convexity.

### Measurements, 2026-12-29

On this laptop (12 logical cores), on 53 linear modelling examples (the 8 nonlinear ones are not written as MPS) and
the 13 MIPLIB 2017 benchmark instances kept locally:

| Set | Models | Integral | Blocks | Twins | Linking | Benders parts | Kernel plan | Detection / read time |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Modelling examples | 53 | 1 (network) | 3 | 2 | 11 | 6 | 14 | median 0.11, max 1.11 (5 ms) |
| MIPLIB 2017 benchmark, local | 13 | 0 | 0 | 0 | 4 | 1 | 2 | median 0.33, max 0.76 (0.09 s) |

Of the 8 nonlinear examples, `mmi convex` proves 2 convex (portfolio, best subset) and refutes 6 by a negative
minor. The tests found what general MIPs are expected to hold: integral relaxations and twins are rare on MIPLIB.

Paired runs, allocator on (`-a 1`) and off (`-a 0`), 4 cores, 60 s, three repetitions, on the 14 examples whose plan
names a kernel: every run proved optimality, and no two proofs disagree. The median time fell on 10 and rose on 4;
the geometric mean of the ratio of median times, shifted by 1 s, is 1.087 in favour of the allocator. The largest
gain is yield_management (Benders, 2.85 s to 0.76 s). These models solve in about half a second either way, so the
process start dominates.

Generated families with a property by construction (`crates/mip/tools/gen.py`, fixed seeds; same protocol):

| Model | Property | Plan | Median off | Median on | Note |
| --- | --- | --- | --- | --- | --- |
| transport-100 (10,000 integer columns) | network | `auto:flow` | 0.99 s | 0.69 s | |
| transport-300 (90,000 integer columns) | network | `auto:flow` | 10.50 s | 1.19 s | network simplex in integers |
| shifts-500 (2,465 columns) | interval columns | `auto:relax` | 0.56 s | 0.64 s | slower: SCIP and HiGHS also stop at the root |
| shifts-2000 (9,965 columns) | interval columns | `auto:relax` | 1.05 s | 0.86 s | |
| twins-8 (8 equal 60-item knapsacks) | blocks, 7 twins | `auto:blocks` | no proof in 60 s, 3 of 3 | 39.66 s, 3 of 3 proved | one knapsack solved instead of eight |
| mixed-8 (8 different knapsacks) | blocks | `auto:blocks` | no proof, no bound | no proof; bound in 2 of 3 runs | incumbent 14780, bound 14836; off: 14662 |

On the two MIPLIB instances with a kernel plan (120 s, one run): binkar10_1 (`auto:benders`) proved optimal in
61.9 s on and 70.0 s off, within run-to-run variation; academictimetablesmall (`auto:dw`) reached the limit with the
same incumbent either way. Across all 22 models no two proofs disagree.

**Where it is not faster.** customer_assignment took 0.32 s off and 0.50 s on: the `dw` arm took a core from HiGHS's
four-thread arm, and GCG did not finish first. drone_network, electrical_power_1 and fantasy_basketball were slower by
at most 8%, and shifts-500 by 15%. What a kernel costs is the default arm it displaces: on k − 1 cores the default
schedule drops its last arm or gives HiGHS fewer threads. At the time limit the default schedule reported no bound in 5 of
its 6 runs on mixed-8 and twins-8; that comes from the race's deadline handling, not from the allocator.

## Rules on the constraint hypergraph

`mip features FILE` reads the instance as a hypergraph H: one vertex per column, one hyperedge per row,
holding the row's columns. It prints the shape of H in one JSON line:

| Feature | Meaning |
| --- | --- |
| `n`, `m`, `nz` | columns, rows, nonzeros |
| `binary`, `integer`, `continuous` | columns by type |
| `equality` | rows with equal sides |
| `nonlinear` | rows with a quadratic or other nonlinear term; they are in none of the classes below |
| `setppc`, `varbound`, `knapsack`, `general` | row classes, tested in this order: unit coefficients on binaries with a side of 1; two columns; binaries with integral coefficients of one sign and one finite side; the rest. A coarse form of the MIPLIB 2017 classification |
| `blocks`, `largest` | connected components of H that hold a row, and the share of all rows in the biggest one. Empty rows belong to no block |
| `edge_max`, `edge_mean` | row lengths |
| `degree_max`, `degree_mean` | rows per column |
| `cardinality_rows`, `fixed_by_propagation`, `conflict` | the `lp::probe` detector of [Agentic MIP](AGENTIC-MIP.md) without trials; printed only, not usable in rules |

`-g FILE.hgr` also writes H in hMETIS format, the input of KaHyPar and Mt-KaHyPar, for partitioning
experiments outside the solver. Empty rows are left out of that file.

A rule file is a list of rules. Each names a closed range for any of the features above except the three probe counts, and the arms to race
when every range holds. The first matching rule wins. A rule without `when` matches everything, so it
serves as the fallback; if no rule matches, the default portfolio runs. `-k` caps the cores: the rule's arms
start in order while their threads fit, and the first always starts.

```json
[
  {"name": "split", "when": {"blocks": [2, 1e9]},
   "arms": [{"name": "scip", "engine": "scip"}, {"name": "highs", "engine": "highs"}]},
  {"name": "packing", "when": {"setppc": [1000, 1e9], "continuous": [0, 0]},
   "arms": [{"name": "scip-heur", "engine": "scip", "set": [["heuristics", "aggressive"]]},
            {"name": "scip", "engine": "scip"}]},
  {"name": "rest", "arms": [{"name": "scip", "engine": "scip"}, {"name": "highs", "engine": "highs"}]}
]
```

Feature names, engines, empty arm lists and settings on a `sat` arm are checked when the file is read, so a mistyped rule
fails at once instead of silently never matching. Unknown solver settings fail in the arm. Each verdict
records the rule that chose its arms, and the summary prints a tally per rule. These rules are examples
of the format, not tuned choices.

## Commands

Build once: `cargo +1.99.1 build --release --locked -p mip`. The binary is `target/release/mip`.

```sh
# Fetch the 240 benchmark instances (uncompressed), benchmark-v2.test and miplib2017-v38.solu.
python miplib.py /data/miplib
# One instance, 8 cores, one hour.
mip solve /data/miplib/neos-911970.mps -k 8 -t 3600
# The benchmark: all cores, 4 arms per instance (so cores/4 instances at a time), two hours each.
mip bench /data/miplib -s /data/miplib/miplib2017-v38.solu -l /data/miplib/benchmark-v2.test -t 7200 -k 4 -o run.jsonl
# Counts and the shifted geometric mean of an existing results file.
mip summary run.jsonl -s /data/miplib/miplib2017-v38.solu -t 7200
# Instance features, the rule a portfolio file picks, and the hypergraph in hMETIS format.
mip features /data/miplib/pk1.mps -p rules.json -g pk1.hgr
```

`-k` sets the cores of one instance, `-c` the cores of the whole run (default: all logical processors) and `-m` the memory in MB per instance,
split evenly among its SCIP, GCG and Benders arms as `limits/memory` (HiGHS takes no memory limit, so neither its arms nor the
block LPs of Benders are covered).
SCIP counts its own allocations plus an estimate for its LP solver. On large models the share can
run out before presolve ends. When every SCIP arm has stopped at its memory limit and at least a
tenth of the time remains, the race runs the first SCIP arm again, once, with the whole `-m` budget,
as `<arm>-mem`; `-r 0` turns this off. Each arm's report names the limit that stopped it (`stop`: time, memory, nodes, gap
and so on). `mip summary` lists the instances where a memory limit stopped an arm. `bench` appends one JSON
verdict per instance to the results file and flushes it at once. A rerun skips instances already in
the file, so an interrupted run resumes. `miplib.py` writes `sha256.txt` with the hash of every
uncompressed instance. Keep it beside the results.

### Choosing k

With C cores and k cores per instance, ⌊C/k⌋ instances run at once.
Larger k gives each instance more diversity but runs fewer instances at a time. For a fixed time
limit per instance, the solved count is the main measure, and wall time decides how long the campaign takes.
The OptinAGI study cited in [Agentic MIP](AGENTIC-MIP.md) used 12 vCPUs per instance for two hours.
A comparable run sets `-k 12 -c 12` per instance stream. Memory, not cores, is usually the limit on
the large instances. Give each concurrent instance enough RAM (`-m`), or lower ⌊C/k⌋.

### Threads inside one arm

HiGHS's `threads` option sets how many workers search its tree. Measured on 26 December 2026 with
one HiGHS arm on ten development models, 60 s, one model at a time, on 16 logical processors:

| Threads | Solved | Speedup where 1 thread and this count both solve | Node rate against 1 thread on the other five |
| ---: | ---: | --- | ---: |
| 1 | 6 of 10 | | |
| 4 | 5 of 10 | geometric mean 1.59 on 5 models, 1.27 to 2.08 | 2.55 |
| 8 | 5 of 10 | geometric mean 2.05 on 5 models, 1.59 to 2.61 | 3.86 |

pigeon-13 closed in 57.0 s on one thread and on neither larger count. Small Max-Cut jobs at the lowest
priority ran on the same machine during part of this, so the larger counts may be understated.

## Grading

`mip summary` and the end of `mip bench` print the tally. Every instance gets one grade against its
`.solu` entry (`=opt=`, `=best=`, `=inf=`, `=unbd=` or `=unkn=`):

- **wrong**: a conflict, an optimal verdict missing a finite point value or bound or exceeding a relative gap of 1e-4, or a result that contradicts the reference. With t(o) = max(1, |o|):
  - `=opt= o`: an incumbent better than o by more than 1e-6 · t(o); a dual bound beyond o by more than
    (1e-4 + 1e-6) · t(o); an infeasible or unbounded claim; an optimal verdict with |z − o| above 1e-4 · t(z).
  - `=best= o`: a dual bound beyond o as above; an infeasible or unbounded claim.
  - `=inf=`: any incumbent, or an optimal or unbounded claim.
  - `=unbd=`: an optimal or infeasible claim.
  - A [nonlinear model](#nonlinear-models)'s incumbent may pass o by 1e-4 · t(o).
- **solved**: a proof (optimal, infeasible or unbounded) that is not wrong.
- **unsolved**: everything else (limit, killed, error).

**Five reference optima are not attained by an exact point, or appear not to be.** The `.solu` file takes the best objective
among MIPLIB's solutions, which may miss integrality and rows by the usual tolerance. The instance pages
also list each solution's exact objective. Checked on 26 December 2026 after a wrong grade:

| Instance | `.solu` | Integrality violation | Exact, same solution | Factory |
| --- | ---: | ---: | ---: | --- |
| [australia-abs-cta](https://miplib.zib.de/instance_details_australia-abs-cta.html) | 106.0589 | 8e-6 | 106.9047 | optimal at 106.90466814, SCIP and HiGHS bounds agree |
| [binkar10_1](https://miplib.zib.de/instance_details_binkar10_1.html) | 6741.3800 | 8e-7 | 6742.2 | HiGHS point 6742.200024, bound 6741.5395 at the 1e-4 gap of that run |
| [shiftreg5-1](https://miplib.zib.de/instance_details_shiftreg5-1.html) | 520.2562 | 6e-7 | 522.7033; another listed point, exactly integral, has 522.5230 | HiGHS bound 520.8399 in 60 s |
| [dale-cta](https://miplib.zib.de/instance_details_dale-cta.html) | 0 | no solution listed | | optimal at 0.49637985 (SCIP); HiGHS finds the same optimum on 15,374 of the 20,097 rows, a lower bound for all; both prove the model infeasible with every priced column at 0 |
| [rocI-3-11](https://miplib.zib.de/instance_details_rocI-3-11.html) | -50403 | 0; it violates a row by 1e-6 | not listed | SCIP and HiGHS each end optimal at -50303 |

All five still grade as wrong here because the grade follows the `.solu` file, and that rule stays. A
report with a wrong grade on one of them should cite this table. The other references have not been
checked for this.

**Strict value.** The factory's own optima could fail the same way, so a race that ends optimal checks its
point once more after the clock stops. `mip strict` rounds the integer columns, drops the rows whose
indicator is off and solves the continuous columns again with HiGHS at tolerance 1e-9, for at most 10 s in
a process of its own. The verdict records the result as `strict`: `{"at": z}` or `"infeasible"`, and
nothing for an unfinished LP. Nonlinear models have [their own check](#nonlinear-points). `mip summary` prints a `TOLERANCE` line where it is
infeasible, proved away or differs from the optimum by more than 1e-4. It does not change the grade. This is the repair
step of exact SCIP ([Eifler and Gleixner 2021](https://arxiv.org/abs/2101.09141), section 3) with a
floating-point LP, so it tests the point more sharply and proves nothing about the bound.

The time measure is the shifted geometric mean, shift 10 s. An unsolved or wrong instance counts at
the time limit. Times are wall seconds per instance from the parent read through the verdict, including MPS
parsing in each arm. The summary also counts proofs by winning arm, which feeds arm selection.

Report the CPU, cores, k, time limit, memory, the `.solu` version, the factory commit and `sha256.txt`
with every result.

### Nonlinear points

On a nonlinear model `mip strict` fixes the integer columns the same way and asks
`lp::Model::hold` what lies next to the point. The answer is one of:

| `strict` | Meaning |
| --- | --- |
| `{"proved": [a, b]}` | A point meets every row and bound exactly, each column within 0.02 max(1, abs(x)) of the point, and its objective lies between a and b |
| `{"at": z}` | A point misses nothing by more than 1e-9 max(1, abs(b)) in floating point, b being the side or bound. No proof |
| `{"away": d}` | No feasible point has these integer values and every column within d max(1, abs(x)) of the point. Not given for a model with special ordered sets |
| nothing | Undecided in the 10 s |

- **Repair.** Linear programs on the linearized rows, in shrinking neighbourhoods, move the point until it holds to 1e-9.
- **Proof of a point.** The equations and the tight inequalities are solved for as many columns as there are rows, the other columns stay. Krawczyk's
  test in interval arithmetic proves that a solution exists in a small box, and every other row is checked over the whole box
  ([Kearfott 1998](https://www.reliable-computing.org/archive/preprints/constrai.pdf); [Domes and Neumaier 2015](https://link.springer.com/doi/10.1007/s10898-014-0158-2)).
- **Proof that there is none.** Over a box around the point each row lies between linear functions. A linear program finds multipliers that show them to
  contradict each other, and interval arithmetic checks the multipliers, so the linear program is not trusted
  ([Neumaier and Shcherbina 2004](https://link.springer.com/doi/10.1007/s10107-003-0433-3)).
- **What the proofs cover.** The model as stored, with its coefficients rounded to f64. The columns that a special ordered set leaves out at the point stay 0. The proofs assume that the
  platform's exp, log, sin, cos and power are wrong by at most 4 units in the last place and that its fused multiply-add is rounded correctly; sums, products and roots are rounded outward. A proved point is feasible, not optimal: the bound still rests on the engine.
  Neither answer changes the grade.

## Smoke runs on this laptop, 2026-12-15

A pipeline check, not a performance result. Core i5-1335U (10 cores, 12 logical processors), Windows 11,
Rust 1.99.1 release, HiGHS 1.16.0, SCIP 10.0.2, the factory at the commit that adds this section.
Thirteen instances of the 240-instance benchmark set;
default portfolio, `-k 4 -t 60`, so three instances at a time on 12 arms; no memory limit;
`miplib2017-v38.solu`.

```sh
mip bench bench -s bench/miplib2017-v38.solu -t 60 -k 4 -o smoke.jsonl
```

| Instance | Status | Seconds | Incumbent | Dual bound | Reference | Proof by |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| academictimetablesmall | limit | 61.8 | 5132 | 0 | 0 (opt) |  |
| beasleyC3 | limit | 60.5 | 755 | 752.9451867 | 753.9999999999128 (opt) |  |
| binkar10_1 | limit | 60.9 | 6742.200024 | 6720.948127 | 6741.38002393972 (opt) |  |
| drayage-25-23 | optimal | 12.2 | 101282.647 | 101282.647 | 101282.647018 (opt) | highs |
| fiball | limit | 62.7 | 167 | 138 | 138 (opt) |  |
| gen-ip002 | limit | 61.3 | -4783.733392 | -4820.928321 | -4783.733392 (opt) |  |
| glass4 | limit | 60.8 | 1700013700 | 800005218.3 | 1200012599.972384 (opt) |  |
| markshare_4_0 | limit | 61.0 | 1 | 9.094947018e-13 | 1 (opt) |  |
| mas76 | limit | 61.0 | 40005.05403 | 39229.9748 | 40005.05398999999 (opt) |  |
| neos-1445765 | limit | 61.0 | -15259 | -18631 | -17783 (opt) |  |
| neos-911970 | optimal | 48.4 | 54.76 | 54.75529412 | 54.76 (opt) | highs |
| pk1 | limit | 60.9 | 13.999947 | 0.8489476942 | 11 (opt) |  |
| qap10 | limit | 61.6 | 444 | 334 | 339.9999999983871 (opt) |  |

Tally: 13 instances, 2 solved, 11 unsolved, 0 wrong; shifted geometric mean 53.2 s. Both proofs came
from the HiGHS arm. A first run of the same command graded mas76 wrong: the replay then used an absolute
1e-6 test and rejected the SCIP point described in [Combining arms](#combining-arms). After the
change to the relative test, mas76 ends at the limit with an incumbent within 1e-9 relative (3.7e-5 absolute) of the optimum.
Sixty seconds is 1/120 of MIPLIB's two-hour limit, so these counts say nothing about the solved count
on the full benchmark. The table shows that racing, replay, combination and grading work end to end.

## Agentic tuning

The agentic methods in [Agentic MIP](AGENTIC-MIP.md) fit here at three points. None runs inside a solve.

1. **Arm selection.** An agent (an LLM or a person) reads `mip features` for a development set and the
   per-arm and per-rule tallies of earlier runs, then writes rules. A rule is a few lines of JSON keyed
   on named hypergraph features, so a model can propose it, read its effect in `mip summary`, and revise
   it without touching code. Test a candidate with `mip bench -p` on the development set, then once on
   held-out instances, under the paired protocol in Agentic MIP. The default schedule changes only after that.
2. **Settings.** The same file carries any HiGHS option or SCIP parameter, so a new emphasis or seed
   strategy is one JSON entry and needs no code change.
3. **Reformulation and inference.** A detector or propagator such as `lp::probe` runs before the arms
   start. It must keep every original row, and incumbents still replay on the original model. The probe
   stays opt-in until a paired run shows a net gain.

## Allocation check

On six held-out development families outside the benchmark, the first four arms and the first
two each returned six limits and zero wrong grades at five seconds. Both had 5000 MB for SCIP
and ran one instance at a time. Four arms returned five replayed incumbents and two arms
returned four. The smaller portfolio used less CPU time. Neither configuration consistently
met the external deadline. This small comparison leaves the default arm order unchanged.

## Next steps

[Where the portfolio gets stuck](MIP-FAILURES.md) sorts the 80 unsolved or wrong baseline instances
into failure classes and orders the features below and new ones (memory-aware arm planning, a primal
arm, a root-LP arm, point repair) by the failures each addresses.

- Tune the default arm order on a development subset of the 1,065-instance collection, then confirm on
  the 240-instance benchmark. Do not tune on the benchmark itself.
- Widen the integer form: detect implied integer continuous columns (an objective variable defined by
  an integer row, for example), so CP-SAT and SAT reach instances such as mas76 and markshare_4_0.
- Measure CP-SAT with several workers against the same cores spent on SCIP arms.
- Write `.sol` files with column names for the official MIPLIB solution checker. The `-o` file now
  uses column indices.
- Find why the default schedule reports no bound at the time limit on mixed-8 and twins-8
  ([Where it is not faster](#measurements-2026-12-29)).
- Run the allocator ablation (`-a 1` against `-a 0`) on the full benchmark on the home station. The 13 local
  instances show what the tests find, not what the kernel plans gain at scale.
