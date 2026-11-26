# Plan

## Goal

Beat the published baselines of Benchmarks II (`dqi`) and III (`dfthcsos`) with circuits found by MILP, MINLP and
combinatorial search, verified by the official verifiers, before the final deadline of 2027-01-20.

## Constraints

- Scores: `dqi` R(ε⁺)·Q²·T; `dfthcsos` λ_eff·T_total·Q_total (README). T is the mean number of Toffoli-like gates
  (CCX, CCZ, CSWAP) executed per shot; a gate conditioned on a measured bit counts only on shots where it runs.
  CNOTs, CZs and measurements are free.
- `dqi`: every shot must restore the syndromes and clean the workspace; ε⁺ is a Clopper–Pearson upper bound at
  confidence 1 − 2⁻¹²⁸ over N = 102,400 shots, so zero failures already give ε⁺ ≈ 8.7 × 10⁻⁴, R ≈ 1.19;
  ε⁺ ≥ 1/16 scores nothing.
- `dfthcsos`: error_1, error_2 ≤ 20 mHa for the quantized words; Λ > 49.0; E_gap > 3.914898 Ha; each ANGLE_k
  circuit at most 128 qubits; no Z_POW.
- Leaderboard: inferred, not confirmed, to be the geometric mean of the three baseline/score ratios. One public
  entry that improved only Benchmark I by 3.694× scored 1.54586, and 3.694^(1/3) = 1.5459. Benchmark I is outside
  this plan, so its ratio stays 1 unless its baseline is submitted.
- Runs longer than a few minutes happen on the home machine; the work laptop is not for long runs.
- The verifier code is imported from `data/`, never copied, so the cost model always matches the grader's.

## Phases

### Phase 0: repository and first lever (done 2026-11-26)

- [x] Repository, CI, GF(2^m) module, certificate, ancilla-free multiplier emitter, Rust flip search.
- [x] Rank-52 scheme for GF(2¹²) multiplication (kickmix: 63).

### Phase 1: home setup and baselines

- [ ] Join the competition, add the API token, run `python tools/fetch.py`.
- [ ] Read the Kaggle Evaluation, Submission and Rules pages. Confirm how the benchmark scores combine, the
      submission layout, the daily submission limit, the team-merger deadline, rules on sharing code and the
      winners' licence terms. Record them here.
- [ ] Diff the official verifier files against the mirror copies read in Phase 0.
- [ ] `pytest -q` with kickmix installed (runs `tests/test_kick.py`).
- [ ] Reproduce both baselines with the official verifiers: `dqi/dqi_reference_circuit.py` then
      `dqi/verify_submission_dqi.py` (Q 1,893, T 5,725,461); `dfthcsos/verify.py` on
      `sample_submission/dfthcsos` (3,355,599,588.3).
- [ ] `dqi` cost breakdown by `builder.mark` section (`forward_eea`, `chien_forney_mbuc`, `reverse_eea`,
      `quotient_div`, `sweep_positions`, `forney_step`, ...): Toffolis per shot, multiplications per section and
      live qubits at the peak. This sets the order of Phases 2 and 3.

### Phase 2: `dqi` Toffolis through multiplier rank

- [ ] Long flip runs, one seed per core, on the 12 × 12 × 12 field tensor. Also search the 12 × 12 × 23
      polynomial-product tensor (Chen and Kauers' setting) and reduce mod p; the two landscapes differ.
- [ ] A decoder build that keeps the reference decoder's gate sequence except multiplication:
  - a controlled product computed as a temporary product (r Toffolis), 12 controlled XORs (12 Toffolis) and a
    measurement-based clear (0 Toffolis);
  - Itoh–Tsujii inversion (5 products) and division on the same scheme.

  Either rebuild these routines in Python on `vqcc.kick`, or patch kickmix's `gen_gf_mul` to take a scheme
  table: the verifier scores the `.kmb` file, however it was built. Decide after Phase 1.
- [ ] Acceptance: the official verifier passes with zero failures, Q is unchanged and T is below 5,725,461.
  If multiplications are a fraction f of T, the rank-52 scheme should cut T by about f · 11/63.

### Phase 3: `dqi` qubits and failure budget (Q enters squared)

- [ ] Register-lifetime model of the scaffolds (Itoh–Tsujii chain, division scaffold, Forney temporaries) as a
      reversible pebbling game. A measurement-based clear costs no Toffolis (kickmix `gen_gf_unmul`), which is
      the spooky pebble of Kornerup, Sadun and Soloveichik. For each peak budget Q_max, minimize T with a
      time-indexed SAT or MILP model (Meuli et al., DATE 2019, SAT pebbling) in CP-SAT or HiGHS; take the budget
      with the lowest Q²·T. SCIP certifies optimality on small instances.
- [ ] Failure budget: fewer Euclidean iterations (`n_iters`, 222 at n = 70) fail on some inputs. Enumerate
      n_iters and minimize R(ε⁺(failures)) · Q² · T(n_iters).

### Phase 4: `dfthcsos` MINLP

- Integer variables: R, B, C (factorization shape), brot (word bits), J (batch size), QROM construction per
  ANGLE_k (unary iteration or select-swap block size). Continuous variables: the factorization (U, W, one-body
  vectors). Integer angle words: (76 + R·B) × 75 values in [0, 2^brot).
- T_total and Q_total depend only on the integer variables: the verifier's `SpinFreeData_V1` plus the ANGLES
  QROM cost. λ_eff and the accuracy gates depend on the factorization and the quantized words.
- [ ] Outer search over (R, B, C, brot, J) by branch and bound, using the verifier's cost model imported from
      `data/` and lower bounds on λ_eff from the inner relaxation.
- [ ] Inner problem: factorization by gradient methods (residuals plus a Λ penalty; the dfthc-sos starter kit
      trainer if the data ships it); word quantization as a mixed-integer QP that keeps both residuals ≤ 20 mHa
      and makes the ANGLES tables cheaper (SCIP).
- [ ] ANGLES circuits are 79,480 of the baseline's 93,237 Toffolis. Each ANGLE_k has 128 qubits at most; the
      baseline uses 12 selection plus J·brot = 96 word qubits, which leaves 20 for workspace. Trade J against
      select-swap workspace (Low, Kliuchnikov and Schaeffer, arXiv:1812.00954), with measurement-based clears.
- [ ] Acceptance: verifier PASS and a score below 3.356 × 10⁹.

### Phase 5: submissions

- [ ] Package circuits in Kaggle's submission format; submit; commit each submission's hash and verifier JSON
      under `results/`.

## Decisions

- 2026-11-26: Benchmarks II and III, by MILP, MINLP and combinatorial search (owner).
- 2026-11-26: long runs on the home machine (owner); the laptop runs only short checks.
- 2026-11-26: private repository until the competition ends. Kaggle rules normally forbid private code sharing
  outside a team; Phase 1 confirms.
- 2026-11-26: the multiplier's Toffoli count equals the tensor rank under `gf2.circuit`'s ancilla-free
  construction, so rank is the lever. The search is in Rust because it is the hot loop; circuits are built in
  Python with kickmix.
- 2026-11-26: plus transitions only while rank ≤ best rank. The text read of Arai et al. does not bound the walk's
  rank, and an unbounded walk lets the rank drift upward.

## Evidence

- 2026-11-26: `pytest -q`: 16 passed, `tests/test_kick.py` skipped (no kickmix on the laptop).
- 2026-11-26: `cargo test --release`: 3 passed; `cargo clippy -D warnings` and `ruff check` clean.
- 2026-11-26: flip, seed 1, 120 s on the laptop: rank 63 → 52 (52 reached at 55.6 s; 1.47 × 10⁹ steps).
  `tools/gf2mul.py check`: valid for modulus 0x1053.
- 2026-11-26: building kickmix on the laptop was blocked by the session's permission policy; the kickmix tests
  run in CI.
- 2026-11-26: CI run 45908117747 (commit 52cb86e) passed: kickmix built from Qualtran f559b12; `pytest` 20
  passed, none skipped. This confirms kickmix's modulus is 0x1053, its `ixor_gf2_mul` costs 63 Toffolis, and the
  emitted multiplier matches `GF2Field(12).mul` on 256 random inputs with no phase.

## Status

2026-11-26: Phase 0 done; the rank-52 GF(2¹²) multiplier is certified against the field tensor but not yet used
in a decoder. Next: Phase 1 on the home machine.
