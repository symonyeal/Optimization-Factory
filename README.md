# VQCC-Optimization

An operations-research entry for the Google Quantum AI
[Verifiable Quantum Circuit Compilation](https://www.kaggle.com/competitions/google-verifiable-quantum-circuit-compilation)
competition: Benchmark II (`dqi`, a reversible Reed–Solomon decoder for Decoded Quantum Interferometry) and
Benchmark III (`dfthcsos`, a block encoding of the FeMoCo Hamiltonian). Circuits are kickmix circuits scored by the
organizers' verifiers; lower is better. The plan, decisions and evidence are in [docs/plan.md](docs/plan.md).

| Benchmark | Score | Baseline (official verifier, `results/baseline/`) |
| --- | --- | --- |
| II `dqi` | R(ε⁺) · Q² · T, R(ε) = ln 2 / −ln(1/2 + 2√ε) | 1.19126 × 1,893² × 5,725,108.4 = 2.4439 × 10¹³ |
| III `dfthcsos` | λ_eff · T_total · Q_total | 49.30137 × 93,237 × 730 = 3.3556 × 10⁹ |

In `dqi`, Q is the circuit's qubit count, T the mean number of Toffoli-like gates (CCX, CCZ, CSWAP) per shot and ε⁺
the Clopper–Pearson upper bound on the shot failure rate; CNOTs and measurements are free. In `dfthcsos`, T_total and
Q_total come from the verifier's cost model, and λ_eff from the factorization the circuits load.

## GF(2¹²) multiplication: Toffolis equal tensor rank

The `dqi` decoder multiplies in K = GF(2)[x]/p, p = x¹² + x⁶ + x⁴ + x + 1 (kickmix's modulus 0x1053). In the
reference decoder 58,211 products c ⊕= ab carry 3,667,293 of the 5,725,461 Toffolis, 64.1%
([dqi_breakdown.md](results/baseline/dqi_breakdown.md)).

The product is a bilinear map with tensor T[i, j, k] = [x^k](x^(i+j) mod p). A decomposition
T = Σ_{t=1}^r u_t ⊗ v_t ⊗ w_t over GF(2) gives c ⊕= Σ_t (u_t · a)(v_t · b) w_t, and `gf2.circuit` realizes each term
with one Toffoli: CNOTs gather u_t · a and v_t · b into one qubit each, spread the output over the support of w_t,
and are undone. The circuit uses r Toffolis and no workspace, so minimizing Toffolis is minimizing rank.

**Subfield interpolation (`gf2.tower`).** K contains F = GF(8), and K = F[x]/g with deg g = 4. Write a = A(x),
b = B(x) with A, B ∈ F[y] of degree ≤ 3. The product AB has degree ≤ 6, so Lagrange interpolation at seven points
α ∈ F gives

  ab = Σ_α A(α) B(α) L_α(x),  L_α(y) = Π_{β ≠ α} (y − β)/(α − β).

Each A(α)B(α) is one product in F, of rank 6 over GF(2) (`gf2.pairs(3)`), and everything else is GF(2)-linear,
so r = 7 · 6 = 42. Both factors are optimal for their own map. By Winograd and de Groote, the bilinear complexity
of GF(qⁿ) over GF(q) is at least 2n − 1, with equality iff n ≤ q/2 + 1: GF(8⁴) over GF(8) needs exactly 7
products, and GF(8) over GF(2) at least 6, since 3 > 2/2 + 1, which `pairs(3)` attains. The product 42 is the
classical tower bound and is not claimed to be new or optimal; it has been compared only with the multipliers
below, not with the literature on the bilinear complexity of GF(2¹²).

**Flip graphs (`flip/`).** A random walk on decompositions over GF(2) with flips, reductions and plus transitions
(Kauers and Moosbauer, arXiv:2212.01175; Arai, Ichikawa and Hukushima, arXiv:2312.16960, Definitions 2.5, 2.6 and
4.1). A flip needs two terms sharing a factor. No two terms of the tower scheme do, so it has no flips, and only plus
transitions leave it; with `--band B` the walk reaches at most rank best + B + 1.

| Multiplier | Rank = Toffolis | Source |
| --- | ---: | --- |
| kickmix `gen_gf_mul`, recursive Karatsuba | 63 | Qualtran f559b12; CI test |
| Flip graph from Karatsuba, 120 s | 52 | Evidence, 2026-11-26; scheme in git at 9acba41 |
| Decoder of arXiv:2510.10967 | 51 | Section VI.2: "51 PCTOF gates" (parity-controlled Toffolis) |
| Subfield interpolation, `gf2.tower(0x1053, 3)` | **42** | certified against T; CI simulates it in kickmix |
| Flip graph from the tower scheme, 10 walks of 60–90 s | no gain | Evidence, 2026-11-27 |

Every isomorphic copy of K has the same rank, so the scheme carries over to another modulus (such as 0x10EB) by
a linear change of basis. Rank 42 applied to every product of the reference decoder would give
T = 5,725,461 − 58,211 × 21 = 4,503,030 Toffolis (static count). This figure is not measured: the decoder's
controlled products and kickmix's built-in inversion chains do not yet use the scheme.

## Layout

| Path | Contents |
| --- | --- |
| `vqcc/gf2.py` | Field arithmetic, multiplication tensor, `pairs`, `tower`, circuit emitter and simulator |
| `vqcc/kick.py` | Writes emitted gates into a kickmix `CircuitBuilder` |
| `flip/` | Rust flip-graph search: `flip IN.json OUT.json [--seconds S] [--seed N] [--plus L] [--restart T] [--band B]` |
| `tools/gf2mul.py` | `seed` writes the tower scheme (the search's start); `check` certifies a scheme against T |
| `tools/fetch.py` | Competition data from Kaggle, or `--mirror` from a pinned public copy; makes kickmix importable |
| `tools/breakdown.py` | Toffolis of a kickmix circuit by marked block |
| `results/baseline/` | Baseline verifier outputs, breakdown and data hashes, with the run that produced them |
| `.github/workflows/` | `ci.yml` (Rust, ruff, pytest with kickmix built from Qualtran); `baseline.yml` (manual: both baselines) |

`data/` (competition files) and `runs/` (search output, circuits, clones) are not tracked.

## Setup and run

1. Join the competition on kaggle.com, accept its rules and put an API token in `~/.kaggle/kaggle.json`.
2. `pip install -e ".[dev]" kaggle`
3. `python tools/fetch.py` downloads the data into `data/` and prints the `PYTHONPATH` for the verifiers. It uses
   the competition's kickmix build where it imports (Linux, CPython 3.13 only) and otherwise builds kickmix from
   Qualtran (C++20 compiler). Without a token, `--mirror` uses the public copy pinned in the script.
4. `cargo build --release --manifest-path flip/Cargo.toml`

```bash
python tools/gf2mul.py seed runs/start.json          # rank 42
for s in 1 2 3 4 5 6 7 8; do                         # one walk per core; OUT is rewritten at each new best
  flip/target/release/flip runs/start.json runs/flip_s$s.json --seconds 14400 --seed $s --band 6 &
done; wait
python tools/gf2mul.py check runs/flip_s1.json
```

The `dqi` baseline and its breakdown, with the competition's kickmix on `PYTHONPATH`:

```bash
python data/verifiers/dqi/dqi_reference_circuit.py runs/dqi_ref.kmb
python data/verifiers/dqi/verify_submission_dqi.py runs/dqi_ref.kmb
python tools/breakdown.py runs/dqi_ref.kmb runs/dqi_breakdown.json
```

Checks: `ruff check .`, `pytest -q` (on Windows with `--basetemp` inside the work folder), and in `flip/`
`cargo fmt --check`, `cargo clippy --release --all-targets -- -D warnings`, `cargo test --release`.

## Limits

- Only the two baselines have been scored by the official verifiers. The rank-42 multiplier is certified and
  simulated, but no decoder uses it yet.
- The kickmix tests (`tests/test_kick.py`, one test in `tests/test_breakdown.py`) run only in CI.
- The competition files come from a public copy, not from Kaggle. CI checks the copy against
  `results/baseline/data_sha256.txt` (33 of 33 equal, run 46023470064); comparing with the official download is a
  Phase 1 home item.
- `tools/breakdown.py` counts statically. Conditioned instructions are counted apart; the verifier's per-shot mean
  is lower by the conditioned instructions that do not run.

## References

- Competition paper: arXiv:2610.23832 v2 (scores, baselines). Verifiers: `dqi/verify_submission_dqi.py`,
  `dfthcsos/SCORING_README.md` in the competition data.
- Khattar et al., arXiv:2510.10967 (the reference decoder; 51-gate multiplier, Section VI.2).
- Gu, Kemeny, Yelin, Lukin, arXiv:2610.22367 v1, SI I.1; `andigu/uncompute` 64b5a13 (published `dqi` frontier:
  442,397 Toffolis, 1,837 qubits).
- Kauers and Moosbauer, arXiv:2212.01175; Arai, Ichikawa and Hukushima, arXiv:2312.16960 (flip graphs, plus
  transitions); Moosbauer and Poole, arXiv:2502.04514 (flip graphs with symmetry).
- Ballet, Pieltant, Rambaud and Sijsling, arXiv:1601.00126, Section 1.2 (the Winograd–de Groote bound).
- kickmix: Qualtran `kickmix/src/kickmix/gen/gf_arithmetic/gen_gf_mul.cc` and `util/gf2_field.cc` at f559b12.
