# VQCC-Optimization

A combinatorial-optimization entry for the Google Quantum AI
[Verifiable Quantum Circuit Compilation](https://www.kaggle.com/competitions/google-verifiable-quantum-circuit-compilation)
Kaggle competition. It covers Benchmark II (`dqi`, a reversible Reed–Solomon decoder for Decoded Quantum
Interferometry) and Benchmark III (`dfthcsos`, a block encoding of the FeMoCo Hamiltonian). Circuits are kickmix
circuits, scored by the organizers' verifiers. Lower scores are better.

| Benchmark | Score | Baseline |
| --- | --- | --- |
| II `dqi` | R(ε⁺) · Q² · T, with R(ε) = ln 2 / −ln(1/2 + 2√ε) | Q = 1,893 qubits, T = 5,725,461 Toffolis, ε⁺ ≈ 8.7 × 10⁻⁴ |
| III `dfthcsos` | λ_eff · T_total · Q_total | 49.301369 × 93,237 × 730 = 3.356 × 10⁹ |

The work plan, decisions and evidence are in [docs/plan.md](docs/plan.md).

## Method so far: GF(2¹²) multiplication by tensor rank

The `dqi` decoder multiplies in GF(2¹²) throughout: the controlled products in the Euclidean algorithm, and the
Itoh–Tsujii inversions and divisions in the Chien–Forney stage. kickmix multiplies with recursive Karatsuba, which
costs 63 Toffolis at m = 12. In the reference decoder, 58,211 products account for 3,667,293 of the 5,725,461
Toffolis, or 64.1% (`results/baseline/dqi_breakdown.md`).

A product c ⊕= a·b in GF(2)[x]/p is a bilinear map. A decomposition of its m × m × m tensor into r rank-one terms
gives a circuit with exactly r Toffolis and no workspace (`vqcc/gf2.py`, `circuit`). Each term gathers the two
linear forms into one qubit each with CNOTs, applies one Toffoli, and spreads the result over the output
coordinates with CNOTs. CNOTs do not enter either score.

`flip/` searches for low-rank decompositions by random walks in the flip graph over GF(2). It applies flips,
reductions and plus transitions as defined by Arai, Ichikawa and Hukushima (arXiv:2312.16960, Definitions 2.5,
2.6 and 4.1), and starts from kickmix's Karatsuba scheme. A two-minute run on a laptop reached rank 52
([schemes/gf2_12_rank52.json](schemes/gf2_12_rank52.json)), 17% below 63. `tools/gf2mul.py check` certifies a
scheme by comparing its sum with the field tensor of kickmix's modulus x¹² + x⁶ + x⁴ + x + 1 (0x1053).

Rank 52 is not yet better than the literature. The decoder paper that the baseline follows (arXiv:2510.10967)
used a hand-tuned 51-Toffoli multiplier, as the competition paper reports (arXiv:2610.23832, Section III.B.2).
A gain over published work needs rank 50 or less.

## Layout

| Path | Contents |
| --- | --- |
| `vqcc/gf2.py` | Field arithmetic, multiplication tensor, kickmix's Karatsuba scheme, certificate, circuit emitter and simulator |
| `vqcc/kick.py` | Writes emitted gates into a kickmix `CircuitBuilder` |
| `flip/` | Rust flip-graph search (`flip IN.json OUT.json --seconds S --seed N`) |
| `tools/fetch.py` | Downloads the competition data (Kaggle, or `--mirror` for the public copies) and makes kickmix importable |
| `tools/gf2mul.py` | `seed` writes the Karatsuba start scheme; `check` certifies a scheme |
| `tools/breakdown.py` | Toffolis of a kickmix circuit by marked block (`builder.mark` and kickmix's own routines) |
| `schemes/` | Certified multiplication schemes (checked in CI) |
| `results/` | Verifier outputs and cost breakdowns, each with the run that produced it |
| `tests/` | pytest suite; the kickmix tests run only where kickmix is installed (CI builds it) |
| `.github/workflows/baseline.yml` | Manual CI job: scores both baselines with the official verifiers and writes the `dqi` breakdown |

`data/` (competition files) and `runs/` (search output, circuits) are not tracked.

## Setup

1. Join the competition on kaggle.com and accept its rules. Put an API token in `~/.kaggle/kaggle.json`.
2. `pip install -e ".[dev]" kaggle`
3. `python tools/fetch.py`. This downloads the data (FeMoCo integrals and verifiers) into `data/`. It then uses the
   competition's kickmix build if that imports on this machine, or builds kickmix from Qualtran (needs a C++20
   compiler). It prints the `PYTHONPATH` for the verifiers. The competition's build is a Linux extension for
   CPython 3.13, so it is used only under Linux (or WSL) with Python 3.13. Without a token,
   `python tools/fetch.py --mirror` takes the files from two public GitHub copies at pinned commits (about 70 MB of
   downloads, 128 MB unpacked).
4. `cargo build --release --manifest-path flip/Cargo.toml`

The `dqi` baseline and its breakdown, with the competition's kickmix on `PYTHONPATH`:

```bash
python data/verifiers/dqi/dqi_reference_circuit.py runs/dqi_ref.kmb
python data/verifiers/dqi/verify_submission_dqi.py runs/dqi_ref.kmb
python tools/breakdown.py runs/dqi_ref.kmb runs/dqi_breakdown.json
```

## Run

```bash
python tools/gf2mul.py seed runs/start.json
# one walk per core, different seeds; each rewrites its output at every new best rank
for s in 1 2 3 4 5 6 7 8; do
  flip/target/release/flip runs/start.json runs/flip_s$s.json --seconds 14400 --seed $s &
done; wait
python tools/gf2mul.py check runs/flip_s1.json
```

A walk can restart from an earlier result: pass its output as `IN.json`.

Checks: `ruff check .`, `pytest -q` (Windows needs `--basetemp` inside the work folder), and `cargo fmt --check`,
`cargo clippy --release --all-targets -- -D warnings` and `cargo test --release` in `flip/`.

## Limits

- Only the two baselines have been scored by the official verifiers (`results/baseline/`). The rank-52
  multiplier has been checked against the field tensor and in simulation, but it is not yet wired into a decoder.
- The kickmix cross-checks (`tests/test_kick.py`, `tests/test_breakdown.py`) run only in CI, where kickmix is
  built from Qualtran at the commit pinned in `tools/fetch.py`. The baselines job uses the competition's build.
- The competition files used so far come from two public copies, not from Kaggle:
  `harshulchess77-arch/Google-Quantum-AI-Verifiable-Quantum-Circuit-Compilation` and
  `Infinity-Coder-2009/qcc-2465-public-portfolio`. The 17 files under `verifiers/` that both copies hold are
  byte-identical (equal git blob hashes), and the dfthcsos verifier checks the FCIDUMP's SHA-256. Phase 1 of the
  plan compares them with the official download (`results/baseline/data_sha256.txt`).
- `tools/breakdown.py` counts Toffolis statically. Instructions under a classical condition are counted apart;
  the verifier's per-shot mean is lower by the conditioned instructions that do not run.

## Sources

| Item | Value | Source |
| --- | --- | --- |
| `dqi` score and baseline | R(ε⁺)·Q²·T; Q = 1,893, T = 5,725,461 | arXiv:2610.23832 v2 (2026-10-21); `dqi/verify_submission_dqi.py` |
| `dfthcsos` score and baseline | 3,355,599,588.3 | `dfthcsos/SCORING_README.md` (competition data) |
| Earlier GF(2¹²) multiplier | 51 Toffolis, hand-tuned, in the decoder of arXiv:2510.10967 | arXiv:2610.23832 v2, Section III.B.2 |
| kickmix multiplier | recursive Karatsuba, k = ⌈n/2⌉ | Qualtran `kickmix/src/kickmix/gen/gf_arithmetic/gen_gf_mul.cc` at f559b12 |
| Field modulus for m = 12 | 0x1053 | Qualtran `kickmix/src/kickmix/util/gf2_field.cc`, `search_primitive_poly` |
| Flip, reduction, plus transition; plus limit L = 5,000 | Definitions 2.5, 2.6, 4.1; Algorithm 3 | Arai, Ichikawa, Hukushima, arXiv:2312.16960 |
| Flip graphs | random walks on schemes | Kauers, Moosbauer, arXiv:2212.01175; Chen, Kauers, arXiv:2502.06264 |
| Published `dqi` frontier | 442,397 Toffolis, 1,837 qubits (field polynomial 0x10EB, fixed record c) | Gu, Kemeny, Yelin, Lukin, arXiv:2610.22367 v1, SI I.1; `andigu/uncompute` 64b5a13 |
