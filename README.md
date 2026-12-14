# Quantum Optimization Factory

The Rust core solves maximum independent set, integer QUBO and weighted Max-Cut. Python adapters translate benchmark inputs, run competing solvers and check witnesses. Lean covers selected mathematical steps ([scope](docs/METHOD.md)).

For Max-Cut, use `qof-auto` to select the cycle LP or the dense SDP bound. Compare against `qof` (cycle LP), `scip` and `highs` under the same budget. See the [solver review](docs/REVIEW.md) for limitations and the [archived quantum experiments](archive/quantum/README.md) for replay instructions.

## Setup

Use Rust 1.99.1, Python 3.14.3 and the Lean release in [lean-toolchain](lean-toolchain).

```text
python -m pip install -r requirements.txt
cargo build --release --locked
```

The default build compiles HiGHS with CMake and a C++ compiler. Set `LIBCLANG_PATH` to the directory containing libclang if bindgen cannot find it.

On Linux and macOS, omit the executable's `.exe` suffix.

## Run the Hugging Face conflict-graph benchmark

The [FrontierCO experiment](docs/FRONTIERCO.md) downloads four pinned DIMACS graphs into the input directory and compares Rust, SciPy/HiGHS and SCIP. A cache containing the same verified files supports an offline run. Run this after the setup above, using the directory you want to hold the data and results.

```text
python frontierco.py --engine target/release/quantum-optimization-factory.exe --inputs DATA --output DATA/pilot.json
python frontierco.py --engine target/release/quantum-optimization-factory.exe --inputs DATA --output DATA/hybrid.json --hybrid
```

The second command tests a Rust-to-SCIP fallback identified during the pilot.

## Run the Biq Mac library

`biqmac.py` downloads the pinned [Biq Mac library](docs/SOURCES.md#biq-mac-library), turns each QUBO into a Max-Cut graph with one extra vertex, and runs any solver in `solvers.py` on the development or held-out part of the 343 instances ([protocol](docs/BIQMAC.md)). Runs resume after an interruption; `--jobs` solves several one-core runs at once. `check` evaluates every witness on the original file and compares certified values with the library's table.

```text
python biqmac.py fetch DATA
python biqmac.py run DATA qof dev --seconds 60 --jobs 6 --engine target/release/quantum-optimization-factory.exe
python biqmac.py check DATA
```

## Run the large spin glasses

`ising.py` downloads 86 pinned spin glasses with 1,000 to 8,000 spins from a [Hugging Face collection](docs/SOURCES.md#securefinai-lab-ising-instances), scales the real couplings to integer Max-Cut weights, and runs the same solvers ([protocol](docs/ISING.md)). The data has no known ground energies, so `check` compares the solvers' witnesses and bounds with each other and `summary` reports certificates, gaps and best states per group.

```text
python ising.py fetch DATA
python ising.py run DATA qof --seconds 300 --jobs 6 --engine target/release/quantum-optimization-factory.exe
python ising.py check DATA
python ising.py summary DATA
```

## Check a change

```text
python gate.py
```

[Method](docs/METHOD.md) describes the algorithms, theorem scope and metrics. [Working contract](CLAUDE.md) and [Sources](docs/SOURCES.md) give the experiment rules and provenance.
