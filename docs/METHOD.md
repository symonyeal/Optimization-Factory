# Maximum independent set experiment

## Formulation

Let `x_i ∈ {0,1}` indicate membership of vertex `i`. The binary linear model maximizes `Σ_i x_i` subject to `x_i + x_j ≤ 1` for each undirected edge. The binary quadratic model minimizes

```text
E(x) = −Σ_i x_i + λ Σ_{(i,j)∈E} x_i x_j
```

Each unordered edge contributes once. The first experiment sets integer `λ = 2`. Deleting one endpoint of any violated edge loses one selected vertex and removes at least one violation. When `λ > 1`, this strictly decreases energy. On an independent set the energy is the negative cardinality. The source treatment of the penalty and the graph's provenance are in [Sources](SOURCES.md).

## Reusable Rust algorithms

`Qubo` accepts an integer offset, one linear coefficient per bit, and signed quadratic coefficients with one entry per unordered pair. Coefficients are 32-bit and aggregates are 64-bit. Even a dense 63-variable instance has at most 2,016 terms, so the sum with the offset fits in a signed 64-bit integer. The solver evaluates all assignments in mask order or returns the smallest mask among the global minimizers using depth-first branch-and-bound.

At a search node, an inactive term contributes zero and an active term contributes its coefficient. A term still undecided contributes the minimum of zero and its coefficient. The sum is a lower bound for every completion. The search visits the most significant undecided bit first and explores zero before one. Later masks are larger, so pruning at equality preserves the smallest optimal mask. Exhaustive evaluation and branch-and-bound both have exponential worst-case cost. The first application limits input graphs to 20 vertices.

The graph executable accepts a one-based QOBLIB GPH file and an integer penalty. Its CSV stream starts with the branch-and-bound mask, energy, visited nodes and pruned nodes. Subsequent rows contain cardinality, violated-edge count and QUBO energy in ascending mask order. Vertex 1 uses the least significant bit.

## Proof and implementation checks

| Claim | Evidence |
| --- | --- |
| Every global minimizer of the unweighted integer-penalty model for `λ > 1` is a maximum independent set | [IndependentSet.lean](../IndependentSet.lean) proves strict improvement on erasure and optimal cardinality among admissible duplicate-free subsets. |
| Pruning by the sum of per-term lower bounds preserves the incumbent's optimality claim | [QuboBound.lean](../QuboBound.lean) proves that a completion consistent with the partial term states cannot beat the incumbent. |
| Rust's signed arithmetic, pair handling, witness and enumeration agree with direct evaluation | [Integration tests](../tests/qubo.rs) cover 729 signed three-variable polynomials and boundary inputs. The experiment checks every emitted score against the original binary rows and cross-checks the witness with enumeration, HiGHS and the published result. |
| Cross-architecture output equality on the kangaroo fixture | The [RV64 CI job](../.github/workflows/verify.yml) compares every solver output byte, including the witness, node counts and all 131,072 score rows. It also runs the Rust test suite under RV64 emulation. |
| The simulator implements the specified unitary on a small case | [Simulator tests](../tests/test_qaoa.py) compare to a dense matrix calculation and a one-bit ground state. |

The Lean theorems cover the mathematical definitions. The Rust bit-mask translation, parser, recursion and Python floating-point operations are tested at their interfaces. The RV64 comparison covers the integer solver's compiled behavior on one fixture. Quantum floating-point results and physical RISC-V hardware are outside its scope. [Rust RV64 target](https://doc.rust-lang.org/rustc/platform-support/riscv64gc-unknown-linux-gnu.html) · [QEMU user-mode emulation](https://www.qemu.org/docs/master/user/main.html)

## Protocol and interpretation

Depth-one QAOA starts from the uniform superposition, applies the phase from the diagonal `E`, and applies an X mixer. Minimize expected penalized energy over an 8-by-8 grid on `[0, 2π) × [0, π)`. Evaluate exactly the feasible and optimal probabilities of the selected statevector and of the uniform distribution. Draw 4,096 shots per method from independently seeded streams. Score each draw under the original graph constraints and report the best feasible cardinality, absolute gap, and raw histogram.

The test is whether this fixed depth-one protocol raises the probability of sampling an optimum above the uniform baseline. A rate at or below uniform fails that criterion. Feasibility probability and best observed cardinality describe distinct outcomes. The first experiment covers one graph, one grid and one ideal simulator, with hardware performance and scaling unmeasured.
