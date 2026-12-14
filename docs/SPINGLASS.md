# Certified spin-glass ground states

## Decision and users

Ising samplers (quantum annealers, digital annealers, GPU and learned samplers such as PQQA) are compared on residual energy, approximation ratio and time to solution. Each of these needs the exact ground-state energy of every benchmark instance. The QQA4CO benchmark on Hugging Face ships 3D Edwards–Anderson instances for L = 4, 6 and 8 with `best_known = null`, because no reference solver was run. A benchmark author or a buyer comparing Ising machines therefore cannot report how far any sampler is from optimal on those instances.

The factory supplies a proof for each instance: a spin configuration and an upper bound on the maximum cut that coincide. The question is whether it does so faster and more often than the public tools a practitioner would use.

## Formulation

Spins `s ∈ {−1, +1}^N`, `N = L³`, nearest-neighbour couplings on the periodic cubic lattice, `m = 3N` edges:

```text
H(s) = − Σ_{ij} J_ij s_i s_j
```

The generator draws `J_ij ~ N(0, 1)` (Gaussian) or `J_ij ∈ {−1, +1}` (bimodal). Every solver receives the same integer instance `w_ij = −round(10⁶ J_ij) / g`, where `g` is the gcd of the rounded weights: `g = 1` for Gaussian, `g = 10⁶` for bimodal, whose weights are ±1 (see the second amendment). With `x_ij = 1` when `s_i ≠ s_j`, `s_i s_j = 1 − 2x_ij` gives

```text
H′(s) = W − 2 C(x),   W = Σ w_ij,   C(x) = Σ w_ij x_ij,
```

where `H′` is the energy of the integer couplings `J′ = −w`. Minimising `H′` is weighted Max-Cut with weights `w`. Bimodal instances are integral after scaling. For Gaussian instances, the real ground-state energy satisfies

```text
H′₀ / 10⁶ − m / (2·10⁶)  ≤  E₀  ≤  H(s*)
```

for the certified integer optimum `H′₀` and its witness `s*`. On L = 8 the interval is narrower than 0.0008 energy units.

**Output contract.** Each run reports the best cut value `lower`, a proven upper bound `upper`, the witness sides, the time of every incumbent improvement, the time when `lower = upper` if this occurs, nodes, LP rounds and inequalities. A run is certified when `lower = upper`. The checker recomputes the witness value and both energies from the original `.npz` file.

**Operational meaning.** The model is the physics benchmark itself, not a stand-in. The same Max-Cut core applies to any sparse Ising or QUBO model. Examples are via minimisation in circuit layout (Barahona et al. 1988) and QUBO models produced by quantum-optimisation front ends. This experiment covers only the lattice family.

## Method

The cut polytope is relaxed to the cycle relaxation. It keeps `0 ≤ x ≤ 1` and the odd-cycle inequalities `x(Q) − x(C∖Q) ≤ |Q| − 1` for every cycle `C` and every `Q ⊆ C` with `|Q|` odd. [OddCycle.lean](../OddCycle.lean) proves that every cut satisfies them.

- **Separation.** Plaquettes and other chordless cycles of length at most four are checked first. When none is violated, the exact Barahona–Mahjoub shortest-path search runs over the doubled graph.
- **Bound.** Each node's bound is computed from the LP duals rounded to multiples of 2⁻²⁰ in exact integer arithmetic. This is weak duality, proved in [SafeBound.lean](../SafeBound.lean). Pruning therefore never relies on floating-point LP tolerances.
- **Heuristic.** Wagner's shrinking (2024, §4.2) contracts edges in order of relaxation confidence `|x − ½|` until `k` classes remain. The shrunk problem is a QUBO on `k − 1` bits, which the factory's exact QUBO search solves. With `k = 1` this is Barahona's spanning-tree rounding. The QUBO is the slot where a quantum sampler can be substituted.
- **Branching.** The solver branches on the edge whose `x` is nearest ½ and propagates fixings with a parity union-find. Nodes are processed best bound first. Rows that stay slack with a zero dual for ten rounds are removed between nodes.

This describes the engine of the registered runs. Changes made on 2026-12-11 are in [Biq Mac: engine changes](BIQMAC.md#engine-changes-after-the-held-out-run-2026-12-11-post-hoc).

## Pre-registration (2026-12-08, before tuning)

**Data.** QQA4CO `ea3d` at Hugging Face revision `88c7301a90eb428e9e992b1b35e616dd9946686a`. Further seeds come from an independent reimplementation of the upstream generator at QQA4CO commit `7fb7df2e9ccf7e51a94bfb6a088646ec91cdad12`. That reimplementation must reproduce the published seeds 1–5 exactly before any generated instance is used.

| Set | Seeds per (distribution, L) | Use |
| --- | --- | --- |
| Development | 1 (published), 1001–1005 (generated) | Debugging and tuning. Seed 1 was inspected while the solver was debugged. |
| Held-out | 2–5 (published), 6–10 (generated) | Run once, with the configuration frozen before the run. |

Each held-out set has 9 instances per cell over 6 cells (Gaussian and bimodal; L = 4, 6, 8), 54 in total.

**Competitors.**

| Role | Solver | Model |
| --- | --- | --- |
| General-purpose exact | SCIP 10 (PySCIPOpt 6.2.1) | Edge formulation with two inequalities per edge |
| General-purpose exact | HiGHS (highspy) | Same model |
| Specialist exact | BiqBin (GPL-3, SDP branch-and-bound) | Native Max-Cut input |
| Heuristic | Simulated annealing (the factory's deterministic implementation) and D-Wave's `dwave-samplers` SA | Time to reach the certified energy |

Every exact solver runs single-threaded with relative gap 0 and absolute gap below one unit, under the same wall-clock budget of 300 s per instance, on the same hosted Linux runner type. BiqBin needs at least three MPI processes. Its process count and CPU time are reported.

**Metrics.** Certified count; time to certificate; time to the optimal value (the first incumbent equal to the certified optimum); final gap `(upper − lower)/|lower|` when uncertified; peak memory where measured.

**Hypotheses and thresholds that matter in practice.**

1. *Certificates.* On held-out Gaussian L = 6 and L = 8, the factory certifies at least 16 of 18 instances within 300 s. The better of SCIP and HiGHS certifies at most half as many. A median time to certificate under 60 s means a 50-instance cell can be labelled on one laptop core within an hour.
2. *Specialist.* Against BiqBin under the same budget, the factory certifies more held-out L ≥ 6 instances. This is unknown in advance. A tie or loss is reported as such.
3. *Bimodal.* Degenerate ±J instances are expected to be harder. No threshold is set, and certification counts are reported as found.
4. *Quantum slot.* Replacing the exact solve of the shrunk QUBO with depth-1 QAOA sampling is not expected to improve the incumbent or the time to certificate. It is credited only if it beats uniform sampling and the exact classical solve of the same subproblem under the same shot budget.

Ideas that arise after the held-out run are labelled post hoc. They are checked on new generated seeds (11 and above) before any claim.

## Development results and frozen configuration (2026-12-08, before the held-out run)

Four configurations ran on the 36 development instances with a 60 s budget on one laptop core (Intel Family 6 Model 186, Windows). Certified counts per cell:

| Cell | Default (shrink 16) | Tree rounding (shrink 1) | No heuristic | SA start (shrink 16, 200 sweeps) |
| --- | --- | --- | --- | --- |
| Gaussian L=4 | 6/6 | 6/6 | 6/6 | 6/6 |
| Gaussian L=6 | 6/6 | 6/6 | 6/6 | 6/6 |
| Gaussian L=8 | 6/6 | 5/6 | 5/6 | 6/6 |
| Bimodal L=4 | 6/6 | 6/6 | 6/6 | 6/6 |
| Bimodal L=6 | 3/6 | 3/6 | 4/6 | 3/6 |

The default and the SA start visit the same number of nodes (40 on Gaussian L=8, summed). Without the heuristic, 235 nodes are needed and one L=8 instance ends with a 22% gap. Every open bimodal instance under the shrinking heuristic ends one unit (one ±J bond, 10⁶ in the scaled weights) from a certificate. Without it, gaps reach 47 and 59 units.

**Frozen:** shrink 16, anneal 0, `EPS = 10⁻⁶`, at most 400 cuts per round, age limit 10. This was chosen because it ties the SA start on every cell and has one setting fewer.

**Engine fix found on development data.** On bimodal-L6-s1003, HiGHS ended an LP with status Unknown. The solver now retries once from a cleared basis. If the retry also fails, it keeps the (still valid) dual bound and branches. Runs record the retry count.

## Amendment: all-core runs (2026-12-08, before the held-out run)

The owner asked for Rust code that uses every core. The branch-and-cut now runs its nodes on worker threads that share the open-node heap and the incumbent, and it separates cuts in parallel. Each worker has its own LP. With more than one worker, a child node carries its parent's binding cuts, so the worker that takes it starts with them. Without this, every worker rebuilt its cut set and 12 threads ran 0.45–1.0× the one-thread speed. With one thread the engine reproduces the sequential engine exactly: same bounds, node, round and cut counts, incumbent values and witness on five development instances under node budgets.

Measured on the laptop (development instances, 60 s budget, one run each):

| Instance | 1 thread | 4 threads | 12 threads |
| --- | --- | --- | --- |
| gaussian-L6-s0001 | 16.3 s | 4.1 s | 3.9 s |
| bimodal-L6-s1001 | 23.2 s | 7.4 s | 10.6 s |
| bimodal-L6-s1004 | 9.9 s | 5.7 s | 6.7 s |
| gaussian-L8-s1005 | 10.5 s | 12.7 s | 13.7 s |

Instances with many nodes gain 1.7–4×. Gaussian L = 8 instances close in about five nodes. Their time goes to the sequence of root LP solves, which threads cannot split, so they gain nothing.

The pre-registered one-core comparison (hypotheses 1–3) is unchanged. A second comparison gives every solver all of the runner's cores. The hosted runner for this private repository has 2 vCPUs (AMD EPYC 7763), measured in the smoke run of 2026-12-08, not the 4 assumed earlier:

| Solver | All-core setting |
| --- | --- |
| Factory B&C (`qof-par`) | One worker thread per core |
| HiGHS (`highs-par`) | `threads` = cores |
| BiqBin | Its one-core-protocol run already uses three MPI processes, which occupy both cores of the 2-vCPU runner; no separate run |
| Factory SA (`sa-par`) | One restart per core |
| SCIP (`scip-par`) | Concurrent solve (`solveConcurrent`, `parallel/maxnthreads` = cores); the PyPI build links TinyCThread |

Results from this second comparison are reported separately and labelled as the amendment.

**Runner fix found in the smoke run.** Under a time limit, the HiGHS incumbent's edge variables can understate the cut that its own spin values define, because for `w > 0` the variable `x_e` is only bounded above. `spinglass.py check` caught this as witness ≠ lower. The SCIP and HiGHS runners now report the cut value of the solver's spins as `lower`. It is a valid bound, and at least the MIP objective.

## Amendment: integer weights in lowest terms (2026-12-08, before the held-out results)

The second smoke run (48164963014, development set, 10 s) gave BiqBin bimodal L = 4 bounds such as 52,010,510 against a cut of 52,000,000. Every bimodal cut is a multiple of 10⁶, so that bound already proves optimality, but BiqBin prunes only when its bound falls below the incumbent plus one. Each solver now receives the weights divided by their gcd, so bimodal couplings are ±1 and integrality closes the last gap for every solver. Gaussian instances are unchanged (`g = 1` on all 45 development and held-out ones). No held-out result had been read when this was decided: the held-out run then in progress (48164972676) was cancelled and restarted.

The development results above were recorded on the 10⁶ scale. They are converted exactly (cut values ÷ 10⁶, proven bounds rounded down after division) and pass the checker on the reduced instances. The factory's own counts do not move: its bounds were already integral multiples of 10⁶, and a rerun of the six bimodal L = 6 instances with ±1 weights again certifies 3 of 6 (laptop, 60 s).

**Runner fix found in the smoke runs.** BiqBin under MPICH on the hosted runner started each process as a singleton (exit 6) or failed in UCX initialisation (exit 15). It is now built and launched with Open MPI. With 10 s budgets it certifies Gaussian L = 4 6/6 and L = 6 4/6. Every L = 8 run is still in its root bound at the 3·budget + 60 s kill.

## Engine change after the held-out run (2026-12-10, post hoc)

The Biq Mac trial showed a run on a dense 100-vertex graph ending at 12.5 s on a 10 s budget: the budget was checked between LP solves, and one root LP solve took over a second. Each LP solve now receives the remaining budget as its HiGHS time limit (offset by HiGHS's cumulative run time, which is what that option counts), a solve stopped by the budget is not retried, and a node keeps the smallest of its rounds' safe bounds, since a truncated solve can weaken the last one. Every round's bound is valid, so certificates are unaffected. The held-out run used the earlier engine; results from this engine are labelled with its hash and are not mixed with it.

The engine also applies exact Max-Cut reductions before branch-and-cut (`crates/discrete/src/reduce.rs`): isolated vertices, dominant edges (degree one included) and degree-two vertices are removed, and the optimal cut of the reduced graph is lifted back and re-evaluated on the original graph. `crates/discrete/tests/reduce.rs` checks on 3,000 random graphs that the reduced optimum plus the constant equals the brute-force optimum and that every lifted cut keeps its value. The head line of the engine's output now ends with the reduced vertex and edge counts. In a 10 s trial they reduced the Biq Mac instances t3g7 from 343 to 331 vertices, t2g20 from 400 to 268, ising2.5-300_5555 from 300 to 37 and ising3.0-300_5555 to none; the dense instances tried were not reduced.

## Next steps (2026-12-08, written after partial held-out results were read)

These steps were planned after the first held-out jobs finished, so they are not part of the pre-registration. Any new comparison they lead to will be registered before it runs.

1. **Finish the held-out run.** Collect the remaining jobs, run `python spinglass.py check`, evaluate H1–H4, build the site from the saved artifacts and check it in a browser. An independent review follows before the results are reported.
2. **Compare with the specialist exact solvers.** The strongest published exact methods for sparse Max-Cut are the Rehfeldt–Koch–Shinano branch-and-cut solver (Mathematical Programming Computation, 2023; arXiv 2202.02305) and McSparse (Charfreitag, Jünger, Mallach and Mutzel, ALENEX 2022). The first reports certifying L = 8 Gaussian tori in seconds. No public code was found for either, so the next step is to search again and then ask the authors.
   - If code is available, add it as a baseline in a registered amendment and rerun the held-out set.
   - If not, compare only with their published times on the same instance class, and say so: different hardware, different papers. Until then, the classical claim is limited to the general-purpose solvers (SCIP, HiGHS) and BiqBin.
3. **Larger instances, only if step 2 shows the factory is competitive.** Try L = 10 to 14 and any DIMACS or QPLIB instances that are still open; that list has not been compiled yet. Bimodal (±J) L = 8 instances are the factory's known weak spot: they have many tied optima. Tie and symmetry handling come before scaling up.
4. **Related work.** Cite Pelofske, Bärtschi and Eidenbenz (arXiv 2301.00520) and Pelofske et al. (arXiv 2312.00997, code at `lanl/QAOA_vs_QA`) in SOURCES.md. On 127-qubit heavy-hex spin glasses, quantum annealing beat shallow QAOA on hardware, and the ground truth came from CPLEX. Their instances include cubic terms, so they are not Max-Cut and are not added to this benchmark.
