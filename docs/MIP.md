# Portfolio MIP solver and MIPLIB benchmark

`mip` ([crates/mip](../crates/mip)) solves a linear MIP in MPS format by racing several solver
configurations, called arms, on the same instance. Each arm is HiGHS 1.16.1, SCIP 10.0.2, CP-SAT
(OR-Tools 9.15) or the SAT solver Glucose 4.2 with its own settings, running in its own process.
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
on. Models with quadratic objectives or rows never get an unbounded verdict. `-o` writes no file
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

- HiGHS fixes its thread pool at the first solve in a process, and every factory model uses one
  thread. Each arm runs single-threaded in its own process.
- A finished race kills the other arms and frees their memory at once. A crash in one arm leaves the others running.
- Every arm reads the same original MPS, so the bounds of all arms are valid for the instance (below).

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

An infeasible limit point marks that arm as `conflict` and excludes its point and bound.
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

Set `MIP_TRACE=1` for diagnostic stderr records keyed by process ID. Capture receipt times on
one monotonic clock and drain stderr continuously. SCIP emits up to 512 progress events per arm.
Concurrent writes can interleave. Treat malformed records and absent events as missing. A point
event precedes validation. Only replay on the original model can validate that point.

## Default arms

`mip portfolio -k K` prints the first K arms of the default schedule. Settings use the solvers' own
names (HiGHS options; SCIP parameters, plus `heuristics`, `presolving` and `separating` set to
`default`, `aggressive`, `fast` or `off` for SCIP's emphasis settings).

| # | Arm | Engine | Settings |
| ---: | --- | --- | --- |
| 1 | scip | SCIP | defaults |
| 2 | highs | HiGHS | defaults |
| 3 | scip-heur | SCIP | heuristics aggressive, seed shift 1 |
| 4 | scip-perm2 | SCIP | variable and constraint permutation seed 2, seed shift 2 |
| 5 | highs-s1 | HiGHS | random_seed 1, mip_heuristic_effort 0.3 |
| 6 | scip-sepa | SCIP | separating aggressive, seed shift 3 |
| 7 | scip-pre | SCIP | presolving aggressive, seed shift 4 |
| 8 | highs-s2 | HiGHS | random_seed 2 |
| 9+ | scip-perm*i*, i = 8, 9, … | SCIP | permutation seed i, seed shift i |

The order is a starting hypothesis. It is not tuned yet. Native MIP arms request relative gap 1e-9 and absolute gap zero by default.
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
| `jump` | `{"name": "jump", "engine": "jump"}` | weighted local search after Feasibility Jump, in this crate ([jump.rs](../crates/mip/src/jump.rs)) | linear models | `seed` (default 0) |

- **CP-SAT** runs as `python -c` with the embedded [cpsat.py](../crates/mip/src/cpsat.py); the race spawns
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
  point tightens an objective cutoff row. It reports `limit` with its best replayed point.
- None of these arms reads `-m`; the memory budget is split among SCIP arms only.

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

## Rules on the constraint hypergraph

`mip features FILE` reads the instance as a hypergraph H: one vertex per column, one hyperedge per row,
holding the row's columns. It prints the shape of H in one JSON line:

| Feature | Meaning |
| --- | --- |
| `n`, `m`, `nz` | columns, rows, nonzeros |
| `binary`, `integer`, `continuous` | columns by type |
| `equality` | rows with equal sides |
| `setppc`, `varbound`, `knapsack`, `general` | row classes, tested in this order: unit coefficients on binaries with a side of 1; two columns; binaries with integral coefficients of one sign and one finite side; the rest. A coarse form of the MIPLIB 2017 classification |
| `blocks`, `largest` | connected components of H that hold a row, and the share of all rows in the biggest one. Empty rows belong to no block |
| `edge_max`, `edge_mean` | row lengths |
| `degree_max`, `degree_mean` | rows per column |
| `cardinality_rows`, `fixed_by_propagation`, `conflict` | the `lp::probe` detector of [Agentic MIP](AGENTIC-MIP.md) without trials; printed only, not usable in rules |

`-g FILE.hgr` also writes H in hMETIS format, the input of KaHyPar and Mt-KaHyPar, for partitioning
experiments outside the solver. Empty rows are left out of that file.

A rule file is a list of rules. Each names a closed range for any of the features above except the three probe counts, and the arms to race
when every range holds. The first matching rule wins. A rule without `when` matches everything, so it
serves as the fallback; if no rule matches, the default portfolio runs. `-k` still caps the arms per instance.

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
# One instance, 8 arms, one hour.
mip solve /data/miplib/neos-911970.mps -k 8 -t 3600
# The benchmark: all cores, 4 arms per instance (so cores/4 instances at a time), two hours each.
mip bench /data/miplib -s /data/miplib/miplib2017-v38.solu -l /data/miplib/benchmark-v2.test -t 7200 -k 4 -o run.jsonl
# Counts and the shifted geometric mean of an existing results file.
mip summary run.jsonl -s /data/miplib/miplib2017-v38.solu -t 7200
# Instance features, the rule a portfolio file picks, and the hypergraph in hMETIS format.
mip features /data/miplib/pk1.mps -p rules.json -g pk1.hgr
```

`-c` sets the core count (default: all logical processors) and `-m` the memory in MB per instance,
split evenly among its SCIP arms as `limits/memory` (HiGHS takes no memory limit, so it is not covered).
SCIP counts its own allocations plus an estimate for its LP solver. On large models the share can
run out before presolve ends. When every SCIP arm has stopped at its memory limit and at least a
tenth of the time remains, the race runs the first SCIP arm again, once, with the whole `-m` budget,
as `<arm>-mem`; `-r 0` turns this off. Each arm's report names the limit that stopped it (`stop`: time, memory, nodes, gap
and so on). `mip summary` lists the instances where a memory limit stopped an arm. `bench` appends one JSON
verdict per instance to the results file and flushes it at once. A rerun skips instances already in
the file, so an interrupted run resumes. `miplib.py` writes `sha256.txt` with the hash of every
uncompressed instance. Keep it beside the results.

### Choosing k

Total arms running = cores. With C cores and k arms per instance, ⌊C/k⌋ instances run at once.
Larger k gives each instance more diversity but runs fewer instances at a time. For a fixed time
limit per instance, the solved count is the main measure, and wall time decides how long the campaign takes.
The OptinAGI study cited in [Agentic MIP](AGENTIC-MIP.md) used 12 vCPUs per instance for two hours.
A comparable run sets `-k 12 -c 12` per instance stream. Memory, not cores, is usually the limit on
the large instances. Give each concurrent instance enough RAM (`-m`), or lower ⌊C/k⌋.

## Grading

`mip summary` and the end of `mip bench` print the tally. Every instance gets one grade against its
`.solu` entry (`=opt=`, `=best=`, `=inf=`, `=unbd=` or `=unkn=`):

- **wrong**: a conflict, an optimal verdict missing a finite point value or bound or exceeding a relative gap of 1e-4, or a result that contradicts the reference. With t(o) = max(1, |o|):
  - `=opt= o`: an incumbent better than o by more than 1e-6 · t(o); a dual bound beyond o by more than
    (1e-4 + 1e-6) · t(o); an infeasible or unbounded claim; an optimal verdict with |z − o| above 1e-4 · t(z).
  - `=best= o`: a dual bound beyond o as above; an infeasible or unbounded claim.
  - `=inf=`: any incumbent, or an optimal or unbounded claim.
  - `=unbd=`: an optimal or infeasible claim.
- **solved**: a proof (optimal, infeasible or unbounded) that is not wrong.
- **unsolved**: everything else (limit, killed, error).

The time measure is the shifted geometric mean, shift 10 s. An unsolved or wrong instance counts at
the time limit. Times are wall seconds per instance from the parent read through the verdict, including MPS
parsing in each arm. The summary also counts proofs by winning arm, which feeds arm selection.

Report the CPU, cores, k, time limit, memory, the `.solu` version, the factory commit and `sha256.txt`
with every result.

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
- Share incumbents: restart arms with the best incumbent as a start (`lp::Options::start`) after a
  first round. SCIP and HiGHS both accept a start.
- Widen the integer form: detect implied integer continuous columns (an objective variable defined by
  an integer row, for example), so CP-SAT and SAT reach instances such as mas76 and markshare_4_0.
- Measure CP-SAT with several workers against the same cores spent on SCIP arms.
- Write `.sol` files with column names for the official MIPLIB solution checker. The `-o` file now
  uses column indices.
