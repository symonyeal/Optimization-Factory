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
- The competition's kickmix build (`data/kickmix/kickmix.so`) is a Linux extension for CPython 3.13; under 3.12 it
  fails with an undefined `PyObject_ClearManagedDict`. Elsewhere `tools/fetch.py` builds kickmix from Qualtran.
- The `dqi` verifier with one worker takes 5 min 40 s and 7.2 GB of memory on a GitHub runner.

## Phases

### Phase 0: repository and first lever (done 2026-11-26)

- [x] Repository, CI, GF(2^m) module, certificate, ancilla-free multiplier emitter, Rust flip search.
- [x] Rank-52 scheme for GF(2¹²) multiplication (kickmix: 63).

### Phase 1: baselines, cost breakdown and the published frontier

Done in CI from the public copies of the competition files (Decisions); the two items marked "home" need the
owner's Kaggle account.

- [ ] Home: join the competition, add the API token, run `python tools/fetch.py`.
- [ ] Home: read the Kaggle Evaluation, Submission and Rules pages, which render only in a browser. Confirm how
      the benchmark scores combine, the submission layout, the daily submission limit, the team-merger deadline,
      the rules on sharing code and on using public code (Phase 2 ports Apache-2.0 code), and the winners'
      licence terms. Record them here. The competition paper (arXiv:2610.23832 v2) defines each benchmark's score
      but not the leaderboard's combination.
- [ ] Home: compare `sha256sum` of the Kaggle download with `results/baseline/data_sha256.txt` (the public
      copies). The two public copies already agree on all 17 files under `verifiers/` (Evidence).
- [x] `pytest -q` with kickmix installed: CI (Evidence).
- [x] Both baselines reproduced with the official verifiers and the competition's kickmix build
      (`results/baseline/`): `dqi` PASS, 0 failures, Q 1,893, T 5,725,108.4 per shot (5,725,461 static),
      score 2.4440 × 10¹³; `dfthcsos` PASS, score 3,355,599,588.3.
- [x] `dqi` cost breakdown by marked block (`results/baseline/dqi_breakdown.md`):

  | Block | Toffolis (static) | Share of T |
  | --- | ---: | ---: |
  | forward EEA (222 steps of 9,502) | 2,109,450 | 36.8% |
  | reverse EEA | 2,109,450 | 36.8% |
  | Chien search and Forney MBUC (4,095 positions of 351) | 1,444,737 | 25.2% |
  | initial shift and its uncompute | 61,824 | 1.1% |
  | inside `gf_mul` (58,211 products of 63) | 3,667,293 | 64.1% |

  The EEA steps reach the peak of 1,893 qubits. With rank 52 in every product T falls by 58,211 × 11 = 640,321
  to 5,085,140, a 1.13× better score; rank 51 (arXiv:2510.10967) gives 5,026,929.
- [x] Published frontier: arXiv:2610.22367 certifies a decoder with 442,397 Toffolis and 1,837 qubits for this
      instance (m 4,095, n 70, b 12), against 5,125,070 and 1,938 for their rebuild of the arXiv:2510.10967
      decoder (`andigu/uncompute` `tasks/dqi-reed-solomon/results.jsonl`). It replaces the Euclidean locator
      solve with Berlekamp–Massey, runs a half-degree Euclid on σ = E² + zO² for 1/σ′ at the roots (44,000
      Toffolis per direction), and scans 4,024 positions at 23 Toffolis each (93,000).

### Phase 2: `dqi` decoder from the published frontier (proposed 2026-11-26, owner to confirm)

The reference decoder is 12× above the best published decoder in Toffolis (Decisions), so the OR levers of
Phases 3 and 4 start from that decoder.

- [ ] Port the discovered decoder of Gu, Kemeny, Yelin and Lukin (arXiv:2610.22367, SI I.1;
      `andigu/uncompute` at 64b5a13, `tasks/dqi-reed-solomon/circuits/discovered`, Apache-2.0) to the Kaggle
      contract. Their certified counts are 442,397 Toffolis and 1,837 qubits, with 7 wrong signs in 100,000
      tests. Differences to bridge:
  - field polynomial: theirs is 4331 (0x10EB), kickmix's is 0x1053, so constants are re-derived with their
    `gen_constants.py`;
  - measurement record: theirs is a fixed hashed vector c, while the verifier passes a fresh record in the
    classical registers E0..E4094 on every shot, so per-position work is conditioned on those bits;
  - registers S0..S69 and E0..E4094 and the syndrome convention S_i = Σ e_j α^{(i+1)j} of
    `verify_submission_dqi.py`;
  - their `uncompute.Builder` op stream is translated into kickmix instructions, or their builder gets a
    kickmix back end.
- [ ] Acceptance: the official verifier passes (ε⁺ < 1/16) and the score is below the baseline's; T and Q are
      compared with their certified counts.
- [ ] Before any submission: the Kaggle rules allow public, openly licensed code (Phase 1), and the
      Apache-2.0 attribution is in the repository.

### Phase 3: `dqi` multiplier rank

- [ ] `tools/breakdown.py` on the ported decoder gives the share of T inside `gf_mul`. If it matters, run long
      flip searches (one seed per core, 12 × 12 × 12 field tensor; also the 12 × 12 × 23 polynomial-product
      tensor reduced mod p) for rank ≤ 50, below the 51 of arXiv:2510.10967, and swap the scheme into the
      decoder's products.

### Phase 4: `dqi` qubits and failure budget (Q enters squared)

- [ ] Register-lifetime model of the scaffolds (Itoh–Tsujii chain, division scaffold, Forney temporaries) as a
      reversible pebbling game. A measurement-based clear costs no Toffolis (kickmix `gen_gf_unmul`), which is
      the spooky pebble of Kornerup, Sadun and Soloveichik. For each peak budget Q_max, minimize T with a
      time-indexed SAT or MILP model (Meuli et al., DATE 2019, SAT pebbling) in CP-SAT or HiGHS; take the budget
      with the lowest Q²·T. SCIP certifies optimality on small instances.
- [ ] Failure budget: fewer Euclidean iterations (`n_iters`, 222 at n = 70) fail on some inputs. Enumerate
      n_iters and minimize R(ε⁺(failures)) · Q² · T(n_iters).

### Phase 5: `dfthcsos` MINLP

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

### Phase 6: submissions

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
- 2026-11-26: CI takes the competition files from two public GitHub copies at pinned commits (`tools/fetch.py
  --mirror`), because CI has no Kaggle token. Results from them stay labelled as such until the home hash
  comparison in Phase 1.
- 2026-11-26 (proposed, owner to confirm): Phase 2 ports the published decoder of arXiv:2610.22367 rather than
  putting the rank-52 multiplier into the reference decoder. With every product at rank 52 the reference decoder
  scores 1.13× better than the baseline; the published decoder has 12.9× fewer Toffolis and 3% fewer qubits.
  Multiplier rank, qubit pebbling and the failure budget then apply to that decoder (Phases 3 and 4).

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
- 2026-11-26: the two public copies of the competition files, compared by git blob hash through the GitHub API:
  all 17 files under `verifiers/` that both hold are equal. `kickmix.so` has the same size in both (3,220,392
  bytes); its hashes were not compared, because one copy splits it into parts.
- 2026-11-26: CI run 45924245181 (commit 8afa1e9): `pytest` 23 passed, none skipped. The kickmix test of
  `tools/breakdown.py` finds two `gf_mul` blocks of 126 Toffolis in total and a `c_gf_mul` of 63 + 12.
- 2026-11-26: Baselines run 45925501760 (commit ecd93f1; competition kickmix on CPython 3.13; public copies):
  - `dqi` reference circuit (SHA-256 959471d0…, 86,051,014 instructions): PASS, 0 of 102,400 shots failed;
    Q 1,893; T 5,725,108.38 per shot (5,725,461 static); ε⁺ 8.661 × 10⁻⁴; R 1.19126; score 2.44395 × 10¹³.
    The verification took 5 min 34 s and 7.3 GB with one worker.
  - `dfthcsos` sample submission: PASS, score 3,355,599,588.3155 (λ_eff 49.30137, T 93,237, Q 730, error_1
    3.19 mHa, error_2 18.64 mHa, E_gap 3.9655 Ha).
  - Breakdown: its Toffoli total equals kickmix's static count. Only the Forney steps run under a condition
    (1,437,345 Toffolis). The verifier's mean is 352.6 below the static count; skipping each position when its
    record M_j is 0 (probability 1/4,096) would give 350.9 ± 1.1.
  - Superseded: run 45924261849 (commit 8afa1e9) gave the same scores, but its breakdown marked every Toffoli
    after the first condition block as conditioned (fixed in ecd93f1).
- 2026-11-26: arXiv:2610.22367 v1, SI I.1, read in the arXiv HTML: "The discovered circuit uses 440,000 Toffolis
  and 1,837 qubits"; "the 4,024-position scan costs 93,000 Toffolis, and the Euclidean pass 44,000 in each
  direction"; "In 100,000 tests of the complete circuit, seven produce the wrong sign." `andigu/uncompute` at
  64b5a13, `tasks/dqi-reed-solomon`: `results.jsonl` gives 442,397 Toffolis and 1,837 qubits (discovered) and
  5,125,070 and 1,938 (their rebuild of arXiv:2510.10967); `contract.json` gives m 4,095, n 70, b 12 and
  field polynomial 4331.

## Status

2026-11-26: Phase 1 done in CI except the three home items (Kaggle account, Kaggle rules, hash comparison with
the official download). Both baselines reproduce. Multiplications are 64.1% of `dqi` T, so rank 52 alone gives
a 1.13× better `dqi` score. The published decoder (arXiv:2610.22367) has 12.9× fewer Toffolis. Next: the owner
confirms the proposed Phase 2 (port that decoder), then the port.
