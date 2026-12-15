# Plan

## Goal

Beat the published baselines of Benchmarks II (`dqi`) and III (`dfthcsos`) with circuits found by MILP, MINLP and
combinatorial search, verified by the official verifiers, before the final deadline of 2027-01-20.

## Constraints

- `dqi` (`verify_submission_dqi.py`): score R(ε⁺) · Q² · T, R(ε) = ln 2 / −ln(1/2 + 2√ε). Q is the circuit's qubit
  count; T is the mean number of Toffoli-like gates (CCX, CCZ, CSWAP) per shot, a gate under a classical condition
  counting only on shots where it runs. CNOTs, CZs and measurements are free. Every shot must restore S0..S69,
  return all other qubits to |0⟩ and apply the phase (−1)^{Σ_j popcount(e_j & M_j)}; no `Z_POW`. ε⁺ is the
  one-sided Clopper–Pearson bound at confidence 1 − 2⁻¹²⁸ over N = 102,400 shots: zero failures give
  ε⁺ ≈ 8.66 × 10⁻⁴, R ≈ 1.191; ε⁺ ≥ 1/16 is rejected.
- `dfthcsos` (`SCORING_README.md`): score λ_eff · T_total · Q_total with λ_eff = √(E_gap (2Λ − E_gap)), Λ the LCU
  one-norm and E_gap = E_upper − E_SOS, E_upper = −22,140.27335 Ha. Rejected unless error_1, error_2 ≤ 20 mHa for
  the quantized words, Λ > 49.0, E_gap > 3.914898 Ha, 0 < E_gap < 2Λ, every ANGLE_k circuit has at most 128 qubits,
  and no `Z_POW`. T_total and Q_total come from `SpinFreeData_V1` and the ANGLES costs.
- Leaderboard: inferred, not confirmed, to be the geometric mean of the three baseline/score ratios. One public entry
  that improved only Benchmark I by 3.694× scored 1.54586, and 3.694^(1/3) = 1.5459. Benchmark I is outside this
  plan, so its ratio stays 1 unless its baseline is submitted.
- Runs longer than a few minutes happen on the home machine; the work laptop runs only short checks.
- The verifier code is imported from `data/`, never copied, so the cost model always matches the grader's.
- The competition's kickmix build (`data/kickmix/kickmix.so`) is a Linux extension for CPython 3.13; under 3.12 it
  fails with an undefined `PyObject_ClearManagedDict`. Elsewhere `tools/fetch.py` builds kickmix from Qualtran.
- The `dqi` verifier with one worker takes 5 min 34 s and 7.3 GB on a GitHub runner.

## Phases

### Phase 0: repository and first lever (done 2026-11-26)

- [x] Repository, CI, GF(2^m) module, certificate, ancilla-free multiplier emitter, Rust flip search.

### Phase 1: baselines, cost breakdown and the published frontier (done in CI 2026-11-26, except "home")

- [ ] Home: join the competition, add the API token, run `python tools/fetch.py`.
- [ ] Home: read the Kaggle Evaluation, Submission and Rules pages (they render only in a browser). Record how the
      benchmark scores combine, the submission layout, the daily submission limit, the team-merger deadline, the
      rules on sharing code and on using public code (Phase 2 ports Apache-2.0 code), and the winners' licence
      terms.
- [ ] Home: compare `sha256sum` of the Kaggle download with `results/baseline/data_sha256.txt`.
- [x] Both baselines reproduced with the official verifiers and the competition's kickmix (`results/baseline/`).
- [x] `dqi` cost breakdown by marked block (`results/baseline/dqi_breakdown.md`, static counts):

  | Block | Toffolis | Share of T |
  | --- | ---: | ---: |
  | forward EEA (222 steps of 9,502) | 2,109,450 | 36.8% |
  | reverse EEA | 2,109,450 | 36.8% |
  | Chien search and Forney (4,095 Forney steps of 351, plus 7,392) | 1,444,737 | 25.2% |
  | initial shift and its uncompute | 61,824 | 1.1% |
  | of all blocks, inside `gf_mul` (58,211 products of 63) | 3,667,293 | 64.1% |

  The EEA steps reach the peak of 1,893 qubits. Forney's products are inside kickmix's `gf_inverse_chain`
  (4,095 × 5). The EEA's are `ixor_gf2_mul` calls from Python, controlled (`c_gf_mul`, 63 + 12) or not, plus
  kickmix's `gf_div` in the quotient (444 × 6).
- [x] Published frontier: arXiv:2610.22367 certifies a decoder with 442,397 Toffolis and 1,837 qubits for this
      instance (m 4,095, n 70, b 12), against 5,125,070 and 1,938 for their rebuild of the arXiv:2510.10967
      decoder. It replaces the Euclidean locator solve with Berlekamp–Massey, runs a half-degree Euclid on
      σ = E² + zO² for 1/σ′ at the roots (44,000 Toffolis per direction), and scans 4,024 positions at 23 Toffolis
      each (93,000).

### Phase 2: `dqi` decoder from the published frontier (proposed 2026-11-26, owner to confirm)

- [ ] Port the discovered decoder of Gu, Kemeny, Yelin and Lukin (arXiv:2610.22367, SI I.1; `andigu/uncompute` at
      64b5a13, `tasks/dqi-reed-solomon/circuits/discovered`, Apache-2.0) to the Kaggle contract. Their certified
      counts are 442,397 Toffolis and 1,837 qubits, with 7 wrong signs in 100,000 tests. Differences to bridge:
  - field polynomial: theirs is 4331 (0x10EB), kickmix's 0x1053; constants are re-derived with their
    `gen_constants.py`, and multiplication schemes carry over by the linear isomorphism between the two fields;
  - measurement record: theirs is a fixed hashed vector c, while the verifier passes a fresh record in the
    classical registers E0..E4094 on every shot, so per-position work is conditioned on those bits;
  - registers S0..S69, E0..E4094 and the syndrome convention S_i = Σ_j e_j α^{(i+1)j};
  - their `uncompute.Builder` op stream is translated into kickmix instructions, or their builder gets a kickmix
    back end.
- [ ] Acceptance: the official verifier passes (ε⁺ < 1/16) and the score is below the baseline's; T and Q are
      compared with their certified counts.
- [ ] Before any submission: the Kaggle rules allow public, openly licensed code (Phase 1), and the Apache-2.0
      attribution is in the repository.

### Phase 3: `dqi` multiplier rank

Toffolis of c ⊕= ab equal the rank of the decomposition used (README).

- [x] Rank 42 by interpolation over the subfield GF(8) (`gf2.tower`), certified against the field tensor of
      0x1053; below the 51 of arXiv:2510.10967 and kickmix's 63 (2026-11-27).
- [ ] `tools/breakdown.py` on the ported decoder gives the share of T inside products; wire in the rank-42 scheme
      for uncontrolled and controlled products and for the inversion chains (Itoh–Tsujii: squarings are linear,
      so an inversion costs its products only).
- [ ] Below 42 (home runs): the flip graph has no edges at the tower scheme (no shared factors), so walks need
      `--band`. Not yet tried: walks restricted to schemes invariant under a symmetry of the tensor (Moosbauer and
      Poole, arXiv:2502.04514) such as the Frobenius map (order 12; the swap a ↔ b fixes every tower term, so it
      gives nothing); products of linear forms in a and b jointly, which also cost one Toffoli each and include
      every bilinear scheme.

### Phase 4: `dqi` qubits and failure budget (Q enters squared)

- [ ] Register lifetimes of the scaffolds (inversion chain, division scaffold, Forney temporaries) as a spooky
      pebble game: a measurement-based clear costs no Toffolis (kickmix `gen_gf_unmul`), which is the spooky pebble
      of Kornerup, Sadun and Soloveichik (a ghost in Quist and Laarman). For each peak budget Q_max, minimize T with
      the SAT encoding and heuristic of Quist and Laarman (RC 2023; arXiv:2401.10579) in CP-SAT, or a time-indexed
      MILP in HiGHS; take the budget with the lowest Q²·T.
- [ ] Failure budget: fewer Euclidean iterations (`n_iters`, 222 at n = 70) fail on some inputs. Enumerate n_iters
      and minimize R(ε⁺(failures)) · Q² · T(n_iters).

### Phase 5: `dfthcsos` MINLP

- Integer variables: R, B, C (factorization shape), brot (word bits), J (batch size), QROM construction per ANGLE_k
  (unary iteration or select-swap block size). Continuous variables: the factorization (U, W, one-body vectors).
  Integer angle words: (76 + R·B) × 75 values in [0, 2^brot).
- T_total and Q_total depend only on the integer variables; λ_eff and the accuracy gates depend on the
  factorization and the quantized words. λ_eff = √(E_gap (2Λ − E_gap)) grows with Λ, and with E_gap while
  E_gap < Λ. The baseline has Λ = 308.46 and E_gap = 3.9655 Ha against the floors 49.0 and 3.914898, so Λ is the
  main continuous lever; at both floors λ_eff = 19.19, against 49.30 (`SCORING_README.md`).
- [ ] Outer search over (R, B, C, brot, J) by branch and bound, using the verifier's cost model imported from
      `data/` and lower bounds on λ_eff from the inner relaxation.
- [ ] Inner problem: factorization by gradient methods (residuals plus a Λ penalty); word quantization as a
      mixed-integer QP that keeps both residuals ≤ 20 mHa and makes the ANGLES tables cheaper (SCIP).
- [ ] ANGLES circuits are 79,480 of the baseline's 93,237 Toffolis. Each ANGLE_k has at most 128 qubits; the
      baseline uses 12 selection plus J·brot = 96 word qubits, leaving 20 for workspace. Trade J against
      select-swap workspace (Low, Kliuchnikov and Schaeffer, arXiv:1812.00954), with measurement-based clears.
- [ ] Acceptance: verifier PASS and a score below 3.356 × 10⁹.

### Phase 6: submissions

- [ ] Package circuits in Kaggle's submission format; submit; commit each submission's hash and verifier JSON
      under `results/`.

## Decisions

| Decision | Reason |
| --- | --- |
| Benchmarks II and III, by MILP, MINLP and combinatorial search (owner, 2026-11-26) | Owner's choice of an operations-research entry |
| Long runs on the home machine; the laptop runs short checks (owner, 2026-11-26) | Laptop run limits |
| Private repository until the competition ends (2026-11-26) | Kaggle rules normally forbid private sharing outside a team; Phase 1 confirms |
| The multiplier lever is tensor rank (2026-11-26) | `gf2.circuit` uses one Toffoli per term and no workspace |
| Search in Rust, circuits in Python with kickmix (2026-11-26) | The walk is the hot loop; kickmix's builder is Python |
| Plus transitions only while rank ≤ best + band, band 0 by default (2026-11-26; band added 2026-11-27) | An unbounded walk lets the rank drift upward; the band lets a walk leave a scheme with no flips |
| CI takes the competition files from a public copy at a pinned commit and checks them against `results/baseline/data_sha256.txt` (2026-11-26; one copy since 2026-11-27) | CI has no Kaggle token; the first copy returns HTTP 404, and the SHA-256 check tests that the replacement serves the files the baselines used |
| Phase 2 ports the decoder of arXiv:2610.22367 rather than improving the reference decoder (proposed 2026-11-26, owner to confirm) | That decoder has 12.9× fewer Toffolis and 3% fewer qubits; rank 42 in every reference product gives only 1.27× |
| The multiplier is built algebraically (subfield interpolation), not by search from Karatsuba (2026-11-27) | Rank 42 against 52 from the flip graph; the Karatsuba scheme only cross-checked kickmix's 63, which a direct kickmix test pins |

## Evidence

- 2026-11-26: `pytest -q`: 16 passed, kickmix tests skipped on the laptop. `cargo test --release`: 3 passed;
  `cargo clippy -D warnings` and `ruff check` clean.
- 2026-11-26: flip from Karatsuba, seed 1, 120 s on the laptop: rank 63 → 52 (52 at 55.6 s; 1.47 × 10⁹ steps),
  valid for 0x1053. The scheme is in git at 9acba41 (`schemes/gf2_12_rank52.json`), superseded by rank 42.
- 2026-11-26: CI run 45908117747 (52cb86e): kickmix built from Qualtran f559b12; `pytest` 20 passed, none skipped.
  kickmix's modulus is 0x1053, its `ixor_gf2_mul` costs 63 Toffolis, and the emitted multiplier matches
  `GF2Field(12).mul` on 256 random inputs with no phase.
- 2026-11-26: CI run 45924245181 (8afa1e9): `pytest` 23 passed. The kickmix test of `tools/breakdown.py` finds two
  `gf_mul` blocks of 126 Toffolis in total and a `c_gf_mul` of 63 + 12.
- 2026-11-26: Baselines run 45925501760 (ecd93f1; competition kickmix on CPython 3.13; public copies):
  - `dqi` reference circuit (SHA-256 959471d0…, 86,051,014 instructions): PASS, 0 of 102,400 shots failed;
    Q 1,893; T 5,725,108.38 per shot (5,725,461 static); ε⁺ 8.661 × 10⁻⁴; R 1.19126; score 2.44395 × 10¹³.
    Verification 5 min 34 s, 7.3 GB, one worker.
  - `dfthcsos` sample submission: PASS, score 3,355,599,588.3155 (λ_eff 49.30137, T 93,237, Q 730, error_1
    3.19 mHa, error_2 18.64 mHa, Λ 308.46, E_gap 3.9655 Ha).
  - Breakdown total equals kickmix's static count. Only the Forney steps run under a condition (1,437,345
    Toffolis). The verifier's mean is 352.6 below the static count; skipping each position when M_j = 0
    (probability 1/4,096) would give 350.9 ± 1.1.
  - Superseded: run 45924261849 (8afa1e9) gave the same scores, but its breakdown marked every Toffoli after the
    first condition block as conditioned (fixed in ecd93f1).
- 2026-11-26: arXiv:2610.22367 v1, SI I.1 (arXiv HTML): "The discovered circuit uses 440,000 Toffolis and 1,837
  qubits"; "the 4,024-position scan costs 93,000 Toffolis, and the Euclidean pass 44,000 in each direction"; "In
  100,000 tests of the complete circuit, seven produce the wrong sign." `andigu/uncompute` 64b5a13,
  `tasks/dqi-reed-solomon`: `results.jsonl` gives 442,397 Toffolis and 1,837 qubits (discovered), 5,125,070 and
  1,938 (rebuild of arXiv:2510.10967); `contract.json` gives m 4,095, n 70, b 12, field polynomial 4331.
- 2026-11-27: arXiv:2510.10967, Section VI.2 (arXiv HTML): "For b=12, using optimized GF2 arithmetic circuits from
  [Appendix C], there are 51 PCTOF gates." A parity-controlled Toffoli is one Toffoli after free CNOTs, so 51 is
  comparable with a rank.
- 2026-11-27: `gf2.tower(0x1053, 3)`: 42 terms, sum equal to the field tensor; `gf2.circuit` adds ab on 200 random
  inputs with 42 Toffolis (`pytest`: 15 passed, 2 kickmix tests skipped). No two terms share a factor in any
  position, and every term has u = v.
- 2026-11-27: flip from the tower scheme on the laptop, all ending at rank 42: seeds 1–4, 90 s each
  (2.73–2.75 × 10⁹ steps); bands 2, 4, 6, 10, 60 s each; band 10 with restart 10⁹, and band 3 with restart 10⁸
  and plus limit 5 × 10⁴, 60 s each. Control from the Karatsuba seed (removed in 2bc9427), 60 s: 52 at 15.1 s.
- 2026-11-27: the first public copy (`harshulchess77-arch/Google-Quantum-AI-Verifiable-Quantum-Circuit-Compilation`)
  returns HTTP 404. `maxoubvd/google-quantum-ai` at a9effc3 holds the full Kaggle layout; its 17 files under
  `verifiers/` equal those of `Infinity-Coder-2009/qcc-2465-public-portfolio` at 0c40c0f by git blob hash.
- 2026-11-27: CI run 46023451043 (2bc9427): kickmix built from Qualtran f559b12; `pytest` 19 passed, none skipped,
  so the tower multiplier emitted into kickmix matches `GF2Field(12).mul` on 256 random inputs with no phase and
  42 Toffolis; `tools/gf2mul.py check` on the seeded scheme: valid for 0x1053.
- 2026-11-27: Baselines run 46023470064 (2bc9427; copy at maxoubvd a9effc3; competition kickmix on CPython 3.13):
  `sha256sum -c results/baseline/data_sha256.txt`: 33 of 33 files equal the copies used at ecd93f1. `dqi`: PASS,
  0 failures, score 24,439,463,583,672.93, T 5,725,108.38, Q 1,893, identical to run 45925501760; verification
  6 min 19 s, 7.3 GB. `dfthcsos`: PASS, score 3,355,599,588.3155, identical.
- 2026-11-27: after the audit of 2bc9427, `gf2.tower` rejects k not dividing m or 2n − 1 > 2^k (k = 2 had
  returned 33 terms that do not sum to the tensor); `pytest`: 18 passed, 2 kickmix tests skipped on the laptop.

## Status

2026-11-27: Multiplier at rank 42 (subfield interpolation over GF(8)), certified, against 51 in the published
decoder and 63 in kickmix; ten 60–90 s flip walks from it found nothing lower. `tools/fetch.py --mirror` moved to the one
surviving full public copy. Next: the owner confirms Phase 2 (port arXiv:2610.22367), then the port; Phase 3 wires
rank 42 into it.
