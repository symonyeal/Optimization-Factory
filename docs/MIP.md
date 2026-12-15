# Portfolio MIP solver and MIPLIB benchmark

`mip` ([crates/mip](../crates/mip)) solves a linear MIP in MPS format by racing several solver
configurations, called arms, on the same instance. Each arm is HiGHS 1.16.0 or SCIP 10.0.2 with its own
settings, running in its own process. The first arm to prove optimality, infeasibility or unboundedness
ends the race. `mip bench` runs a MIPLIB 2017 set this way on every core, grades each result against
the official reference values, and can resume after an interruption.

The factory does not reimplement a general MIP solver; HiGHS and SCIP stay the engines. Its contribution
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
- the instance closes when |z − zb| / max(1, |z|) ≤ 1e-4, even when no single arm
  closed it. The verdict then names no winner, and the summary counts it as `(joint)`.

An incumbent that fails replay, an infeasibility claim beside a replayed incumbent, a dual bound beyond a
replayed incumbent, or an optimality claim that does not survive the combination makes the verdict a
`conflict`. A conflict always grades as wrong.

The race stops when an arm finishes with a proof. Otherwise each arm stops itself at the time limit,
and the parent kills any arm still running after the limit plus a grace period of 5 s + 5% of the limit.
A killed arm contributes nothing, so its bounds are lost.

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

The order is a starting hypothesis. It is not tuned yet. Every arm solves at a relative gap of 1e-4.
A portfolio file (`-p`) replaces the default: either a list of arms, the same JSON as `mip portfolio`
prints, or a list of rules ([next section](#rules-on-the-constraint-hypergraph)). This file is the
interface for agentic tuning ([below](#agentic-tuning)).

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

Feature names, engines and empty arm lists are checked when the file is read, so a mistyped rule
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
split evenly among its SCIP arms as `limits/memory` (HiGHS takes no memory limit, so it is not covered). `bench` appends one JSON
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

- **wrong**: a conflict, or a result that contradicts the reference. With t(o) = max(1, |o|):
  - `=opt= o`: an incumbent better than o by more than 1e-6 · t(o); a dual bound beyond o by more than
    (1e-4 + 1e-6) · t(o); an infeasible or unbounded claim; an optimal verdict more than 1e-4 from o.
  - `=best= o`: a dual bound beyond o as above; an infeasible or unbounded claim.
  - `=inf=`: any incumbent, or an optimal or unbounded claim.
  - `=unbd=`: an optimal or infeasible claim.
- **solved**: a proof (optimal, infeasible or unbounded) that is not wrong.
- **unsolved**: everything else (limit, killed, error).

The time measure is the shifted geometric mean, shift 10 s. An unsolved or wrong instance counts at
the time limit. Times are wall seconds per instance from spawning the arms to the verdict, including MPS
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

## Next steps

- Tune the default arm order on a development subset of the 1,065-instance collection, then confirm on
  the 240-instance benchmark. Do not tune on the benchmark itself.
- Share incumbents: restart arms with the best incumbent as a start (`lp::Options::start`) after a
  first round. SCIP and HiGHS both accept a start.
- Add CP-SAT and a SAT solver as arms for pure binary feasibility instances. Both were among the tools of the agent in the OptinAGI study.
- Write `.sol` files with column names for the official MIPLIB solution checker. The `-o` file now
  uses column indices.
