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

## Check a change

```text
cargo fmt --check
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked --release
lake build
lake env leanchecker IndependentSet QuboBound
python -m ruff check .
python -m ruff format --check .
python -m unittest discover -s tests -v
```

The [GitHub workflow](.github/workflows/verify.yml) runs the checks and retains the benchmark result. Its RV64 job cross-compiles the exact Rust solver, runs the Rust tests with QEMU, and compares the full solver output against x86-64 Linux. [Method](docs/METHOD.md) describes the algorithms, theorem scope and metrics. [Working contract](CLAUDE.md) and [Sources](docs/SOURCES.md) give the experiment rules and provenance.
