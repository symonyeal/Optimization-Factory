# Certified spin-glass ground states

## Decision and users

Ising samplers (quantum annealers, digital annealers, GPU and learned samplers such as PQQA) are compared on residual energy, approximation ratio and time to solution. Each of these needs the exact ground-state energy of every benchmark instance. The QQA4CO benchmark on Hugging Face ships 3D Edwards–Anderson instances for L = 4, 6 and 8 with `best_known = null`, because no reference solver was run. A benchmark author or a buyer comparing Ising machines therefore cannot report how far any sampler is from optimal on those instances.

The factory supplies a proof for each instance: a spin configuration and an upper bound on the maximum cut that coincide. The question is whether it does so faster and more often than the public tools a practitioner would use.

## Formulation

Spins `s ∈ {−1, +1}^N`, `N = L³`, nearest-neighbour couplings on the periodic cubic lattice, `m = 3N` edges:

```text
H(s) = − Σ_{ij} J_ij s_i s_j
```

The generator draws `J_ij ~ N(0, 1)` (Gaussian) or `J_ij ∈ {−1, +1}` (bimodal). Every solver receives the same integer instance `w_ij = −round(10⁶ J_ij)`. With `x_ij = 1` when `s_i ≠ s_j`, `s_i s_j = 1 − 2x_ij` gives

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
