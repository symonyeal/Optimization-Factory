# Quantum Optimization Factory

This workspace develops reusable Rust algorithms for discrete optimization and checks the mathematical transformations in Lean. Python runs quantum experiments and calls independent classical solvers.

The first case uses QOBLIB's 17-vertex kangaroo graph. Rust lowers maximum independent set to a binary quadratic objective and solves it by enumeration and branch-and-bound. SciPy/HiGHS independently solves the original binary linear model. The same exact Rust energies drive a noiseless depth-one QAOA simulation and a uniform-sampling comparison.

## Run the first case

Use Rust 1.99.1, Python 3.14.3, and the Lean release in [lean-toolchain](lean-toolchain).

```text
python -m pip install -r requirements.txt
cargo build --release --locked
python benchmark.py --engine target/release/quantum-optimization-factory.exe --output result.json
```

On Linux and macOS, omit the executable's `.exe` suffix. The JSON result contains both exact classical answers, the branch-and-bound witness, the simulation settings, input hashes, and the raw sample histograms.

## Run the Hugging Face conflict-graph benchmark

The [FrontierCO experiment](docs/FRONTIERCO.md) downloads four pinned DIMACS graphs into the input directory and compares Rust, SciPy/HiGHS and SCIP. A cache containing the same verified files supports an offline run. Run this after the setup above, using the directory you want to hold the data and results.

```text
python frontierco.py --engine target/release/quantum-optimization-factory.exe --inputs DATA --output DATA/pilot.json
python frontierco.py --engine target/release/quantum-optimization-factory.exe --inputs DATA --output DATA/hybrid.json --hybrid
```

The second command tests a Rust-to-SCIP fallback identified during the pilot.

## Check a change

```text
cargo fmt --check
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked --release
lake build
lake env leanchecker IndependentSet QuboBound ColorBound
python -m ruff check .
python -m ruff format --check .
python -m unittest discover -s tests -v
```

The [GitHub workflow](.github/workflows/verify.yml) runs the checks and retains the benchmark result. Its RV64 job cross-compiles the exact Rust solver, runs the Rust tests with QEMU, and compares the full solver output against x86-64 Linux. [Method](docs/METHOD.md) describes the algorithms, theorem scope and metrics. [Working contract](CLAUDE.md) and [Sources](docs/SOURCES.md) give the experiment rules and provenance.
