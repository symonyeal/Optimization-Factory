# Depth-one QAOA experiments

Archived 2026-12-14 from commit 94bbf5e. The [spin-glass protocol](../../docs/SPINGLASS.md) requires an improvement over both uniform sampling and the exact classical subproblem solver.

The [saved rows](../../results/slot.jsonl) cover 517 shrunk 15-bit QUBOs from nine Gaussian L6 instances. Each cell below averages the probability of finding at least one minimizer over subproblems, weighting every row equally.

| Shots | Depth-one QAOA | Uniform |
| ---: | ---: | ---: |
| 64 | 0.6550% | 0.1951% |
| 1,024 | 8.0526% | 3.0767% |

Even the highest QAOA probability at 1,024 shots was below 96%. The exact search returns an optimum. The simulator already enumerates all 32,768 energies to evaluate its grid. This fails the quality criterion for replacing the exact step. Neither equal-time hardware performance nor an end-to-end speedup was measured.

Run from the repository root after [setup](../../README.md). The last command needs prepared EA3D instances and a separate output path to preserve the historical results.

```text
python -m unittest archive.quantum.test_qaoa archive.quantum.test_slot
python -m archive.quantum.benchmark --engine target/release/quantum-optimization-factory.exe --output result.json
python -m archive.quantum.slot target/release/quantum-optimization-factory.exe DATA DATA/replay.jsonl
```

The original Rust enumeration, exact shrinking heuristic and optional `--shrunk` diagnostic remain available. For the Rust library, `branch::solve` now returns an empty `shrunk` vector. Use `branch::solve_with_recording(g, set, true)` for diagnostics.
