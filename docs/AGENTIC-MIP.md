# Agentic MIP in Optimization Factory

An agent can choose a solve strategy for one instance or develop a reusable inference rule across instances.
The factory currently supports the second workflow through a Rust detector, root propagator, synthetic checks
and a paired HiGHS experiment. The agent works offline. No model service, generated code loader or solver
callback runs inside the search. Existing calls to `Model::solve`, `highs` and `solve_on` keep their defaults.

The [portfolio solver](MIP.md) is where these rules meet the benchmark: its arm file and `mip features`
are the inputs an agent tunes, and `mip bench` is the measurement.

## What to take from the two references

| Source | Decision the agent makes | Factory integration |
| --- | --- | --- |
| [OptinAGI, Agentic MIP Solvers](https://optinagi.blog/posts/agentic-mip-solvers/) | Inspect one formulation, allocate time among solvers and reformulations, save evidence before the deadline | Start from a frozen input. Compare an intervention with the default under a shared protocol and replay incumbents on the original rows. The example uses one backend. |
| [Agentic MIP Research, v1](https://arxiv.org/html/2605.09186v1), §§3–5 | Generate detectors and propagation-only SCIP handlers, test synthetic cases, then refine candidates from diagnostics | Implement a candidate in [lp](../crates/lp/src/probe.rs), retain every original constraint, test the feasible set, and measure incremental work beyond native presolve. |

OptinAGI reports 220 proven outcomes on 240 anonymized, permuted instances with 12 vCPUs, 128 GB and
two hours each. That experiment includes SCIP, HiGHS, CP-SAT and CaDiCaL. The
[portfolio](MIP.md#cp-sat-and-sat-arms) races the same kinds of engine, with Glucose in place of
CaDiCaL. Its solved count is an external target. The paper's Table 4 shows why a detector hit alone is weak evidence. Its Cardinality handler changed
little on the ten compared cases, while DisjPolyhedral reduced nodes more than time. The rule here is an
independent implementation of signed cardinality propagation with failed-literal probing.
It does not reproduce either study's full system.

## Which comparison answers which question?

The [official benchmark](https://miplib.zib.de/tag_benchmark.html) has 240 cases. Section 5 of the
[constraint-handler paper](https://arxiv.org/html/2605.09186v1) describes 1,065 instances despite
using the word benchmark. Its five plugin-only solves cannot be counted as five wins on the 240.
Appendix B also measures the cost of invoking Python callbacks throughout a tree. Count applications,
actual reductions and elapsed time separately before moving a root rule deeper into search.

[LLM4MIP](https://llm4mip.github.io/) starts from 217 open instances in a snapshot of the broader
collection. Of the 52 reported resolutions, 49 are optimal, two infeasible and one unbounded.
Its 59 primal and 136 dual improvements can overlap. The [technical report, §3](https://arxiv.org/html/2611.38194v1)
compares incumbents to MIPLIB v36 and dual bounds to ten-hour COPT runs. The homepage verification tab identifies
20 portable exact certificates. Other outcomes use different evidence, including numerical closure.
The [attribution table](https://llm4mip.github.io/evidence/) explains which conclusions depend on prior work.
Reusing a route, schedule or theorem requires an explicit mapping to the input being solved.

The [20-case skill comparison](https://llm4mip.github.io/skill/) gives each skill 150 minutes per
instance. Against historical prompting, the primal comparison records 10 wins, 9 ties and one loss.
The dual comparison records 17 wins, one tie and two losses. Its solver comparator combines the best
recorded bounds from COPT and Gurobi after the runs. Table 3 of the v1 report also lists a separate
150-minute Gurobi comparison. Keep the controls separate and charge both skill runs when reporting
combined gaps. The skills were distilled after the full study, so this comparison gives
limited evidence about transfer to unseen families.

In the factory, keep a separate record for each direction. In minimization a replayed feasible
solution lowers the upper bound. A valid relaxation raises the lower bound. A bound obtained under
an extra fixing applies to that branch alone. The [quadratic assignment example](QAP.md) uses the
same assignment solver for both directions, with different checks on its outputs.

### A paired protocol for solver changes

[minlp-bench](https://github.com/sergey-gusev94/minlp-bench) tests two versions or configurations
of one solver against MINLPLib. Its 50-case smoke and 200-case development selections and its full
1,609-case NL collection serve different purposes. They are separate from MIPLIB and QAPLIB.
The [portfolio adapter](../apps/portfolio/src/ml.rs) reads selected OSiL models. It does not expose
the full NL harness. For a future factory campaign follow the
[measurement protocol](https://github.com/sergey-gusev94/minlp-bench/blob/main/PROTOCOL.md#5-measuring-and-deciding).

1. Freeze revisions, input hashes, time limits, thread counts and the expected affected families.
   Pair fresh runs adjacently in randomized order. Repeat baseline against itself to measure noise.
2. Record where the detector applies, where it changes a decision and time spent on inactive cases.
   Keep unaffected families as controls. If both arms time out, compare primal and dual progress.
3. Classify contradictions, verified finishes, unverified claims, limits and execution errors before
   timing. A conflict between two claimed optima requires investigation even without a reference.
4. Check saved points on the original input after timing. The reference harness uses a separate ASL
   evaluator and distinguishes raw and polished points. Our MPS example shares its importer. When
   aggregating times, state the shift and timeout rule. The reference uses the ratio of shifted
   geometric means before subtracting the shift.

## Run one paired experiment

Use a **linear** instance from the [MIPLIB 2017 benchmark set](https://miplib.zib.de/tag_benchmark.html).
For example, decompress [drayage-25-23](https://miplib.zib.de/WebData/instances/drayage-25-23.mps.gz)
outside the checkout. From the repository root substitute the full input path in the second command.

```sh
cargo +1.99.1 test --release --locked -p lp probe::
cargo +1.99.1 run --release --locked -p lp --example miplib -- "/path/to/drayage-25-23.mps" 30 256
```

Arguments are the uncompressed path, seconds **per arm** and maximum number of individual value trials.
Zero trials isolates ordinary propagation. The baseline always uses native HiGHS presolve. Both runs use
the same parsed model, one HiGHS thread, default presolve settings and a requested relative gap of 1e-9.
The probe arm subtracts preprocessing time from its solver allowance. This is a soft limit. Propagation
runs to closure, and backend setup can add time. Parsing, cloning and replay are outside the clock.
If preprocessing consumes the allowance the runner exits with an error.

[Model::mps](../crates/lp/src/highs.rs) reads via the linked HiGHS C API, exporting row-wise coefficients,
bounds, objective sense, constant and integrality. Use ordinary continuous, binary or integer columns.
It rejects warnings, empty matrices, Hessians and unsupported variable kinds. Check dimensions and objective
against the original source because both arms share this importer. Treat extended MPS features such as SOS
and indicators as outside scope.

The [runner](../crates/lp/examples/miplib.rs) prints dimensions, detection counts, elapsed seconds, node count,
status, objective, dual bound and relative gap. Only a replay line denotes an available incumbent. It checks
finite values, maximum violation at most 1e-6 and objective agreement within 1e-7 times max(1, |objective|).
It also checks whether tightened bounds exclude the baseline incumbent. Equal optimal values allow different
witnesses. A limit with a feasible point gives a primal bound. Only count a solve after checking terminal
status and the official reference. Numerical replay alone cannot certify global optimality or infeasibility.

## Smoke results, 2026-12-15

Base revision `02ca906` plus this change, Rust 1.99.1 release, Windows 11, Core i5-1335U
(10 cores, 12 logical processors), HiGHS 1.16.0, one solver thread. Original MPS order, default
seed, no explicit memory limit. One baseline-first pair per row during a concurrent workspace build.
These observations test integration under load. They cannot estimate a speedup. Times are seconds,
gaps are fractions, and paired entries are baseline / intervention.

| Instance | Budget | Trials | Rows detected | Fixed | Status both | Wall time | Nodes both | Objective both | Bound | Gap |
| --- | ---: | ---: | ---: | ---: | --- | --- | ---: | ---: | --- | --- |
| drayage-25-23 | 30 | 256 | 210 | 0 | Optimal | 6.581722 / 12.394255 | 139 | 101282.64701843263 | 101282.64701843263 both | 0 |
| neos-911970 | 20 | 256 | 59 | 0 | Limit | 20.037502 / 20.016740 | 0 | 56.80999999999962 | 52.818174 / 53.041819 | 0.070266 / 0.066330 |
| academictimetablesmall | 20 | 256 | 19277 | 2628 | Limit | 20.130957 / 20.138538 | 0 | 5132 | 0 both | 1 |
| academictimetablesmall | 20 | 0 | 19277 | 2628 | Limit | 20.234111 / 21.755979 | 0 | 5132 | 0 both | 1 |

All eight incumbents replayed with maximum violation below 1.11e-9. Only drayage reached the
[published optimum](https://miplib.zib.de/tag_benchmark.html) at the displayed precision.
Ordinary propagation accounts for all 2,628 timetable fixings. The additional trials produced no
extra fixings on these inputs. The different neos bounds came from time-limited runs with unchanged
variable bounds. Keep probing opt-in. A useful next comparison is closure alone against native
presolve on held-out timetable instances, with alternating run order and no concurrent builds.

SHA-256 of the uncompressed files from the MIPLIB instance pages

```text
2d4475840547b7b7253ced6a5e692cd3fc2351799f956cee7bac772015fb201e  drayage-25-23.mps
31e8f835a9499de4897eb23838453cb83bee093abb8fab881b44f9937236eaa6  neos-911970.mps
8c1aedb6ec71b7898c1cce55c85405ee0670c3f49026ff66cd3cc69f23ce7e2c  academictimetablesmall.mps
```

## How the inference works

For each nonempty row with coefficients exactly ±1, integral or open sides and binary domains,
build a column-to-row incidence list. Fixed binaries are allowed. Models with quadratic rows skip the pass.
Each free term contributes [0,1] or [−1,0]. Fixed terms contribute their signed value to both endpoints.
If the resulting interval [a,b] misses the allowed interval [L,U], the assignment is impossible.
If a = U every free term must be at its minimum. If b = L every free term must be at its maximum.
Queue affected rows until no new variable is fixed. Every change removes a free variable, so closure terminates.

Consider x ≤ y, x ≤ z and y + z ≤ 1 for three binaries. Every row alone admits x = 1 where applicable.
Assuming x = 1 forces y = z = 1 and violates the last row. Thus x = 0 in every feasible solution.
The implementation tries 1 then 0 in column order for free columns incident to at least two detected rows.
A trail restores all temporary implications after each trial. Only a failed assumption justifies committing
its opposite, followed by another closure. Successful trials leave no changes. On conflict the original
bounds stay intact. A limited sweep can miss deductions. It cannot establish feasibility.

Storage scales with columns and detected incidences plus the row queue. Each visit rescans a row.
Dense overlapping groups can be expensive, especially when a backend already finds the same fixings.
Use the trial count to limit speculative work. Detection and ordinary propagation still run at zero.

## Integrate in a Rust application

```rust
use lp::{Backend, Model, Probe, Sol};

fn candidate(original: &Model, trials: usize) -> (Probe, Sol) {
    let mut q = original.clone();
    let stats = q.probe(trials);
    // A conflict leaves q unchanged, so the backend can check the diagnosis.
    let sol = q.solve_on(Backend::Highs);
    (stats, sol)
}
```

Use this example for linear models. Keep the original for replay. For a timed experiment use
`q.highs(&Options { time, ..Options::default() })` as in the runner. For a separate SCIP check use
`solve_on(Backend::Scip)` and record its own settings. The APIs expose different controls.

### Hyperport

[Hyperport's model](../apps/hyperport/src/model.rs) uses binary selection variables z and continuous weights w.
The total name limit and hyperedge selection caps qualify. Weight caps, scenario losses and turnover rows
do not. A family of upper caps alone generally admits the all-zero selection, so expect little propagation
without forced holdings or binding lower counts. Instrument a cloned model immediately before `m.highs`
and preserve its existing gap, candidate set and time policy. Keep the default unchanged until timing supports it.

For the [external-data study](../apps/hyperport/ROADMAP.md), attach each membership to its availability
date and issuer identifier. At formation, use only memberships already observable. Freeze the universe,
signals, costs and rebalance dates. Compare no edges, pairwise reductions and full groups on the same
held-out dates. Report net Sharpe, drawdown, turnover and uncertainty separately from runtime, gap and
node count. Retain the existing multiple-comparison controls. A faster solve cannot establish new predictive
information. This experiment adds no external memberships or return observations.

## Promote a candidate

1. Record the source revision, row predicate, inference proof, unsupported inputs and a counterexample
   to an overbroad predicate. Keep generated proposals outside the running solver until reviewed.
2. Enumerate small feasible sets before and after propagation. The triangle test checks 512 systems
   over all eight assignments. Include rollback, input fixings, malformed near-matches and contradictory rows.
3. Log the instance hash, software versions, seed, permutation, CPU, thread and memory limits and raw output.
   Separate development families from a frozen evaluation set. Alternate arm order across repetitions.
4. Across all 240 targets publish coverage, timeouts, errors, verified solves, regressions and paired
   times including detector cost. Report unsolved gaps separately. Preserve witnesses and solver logs.
   The example runs one input and prints diagnostics. A full campaign needs external scheduling and storage.
5. Reject any lost feasible witness. Require repeatable end-to-end benefit before enabling a rule by default.
   For a future solver portfolio, charge all workers against the same instance budget and require an explicit
   inverse map for every reformulation before accepting an incumbent or transferring a bound.
