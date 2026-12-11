# Large sparse spin glasses from Hugging Face

## Question

How far does the factory's exact branch-and-cut get on spin glasses 3 to 25 times larger than the Biq Mac tori, against SCIP and HiGHS on the same integer instances and the same budget? Where no solver certifies, which one proves the tighter bound and finds the better state?

## Data and formulation

[SecureFinAI-Lab/Ising_Model_Instances](SOURCES.md#securefinai-lab-ising-instances) at revision `cc015e00`, OpenMDW-1.0, each file pinned by SHA-256 in `benchmarks/ising_sources.json`. A file lists couplings `J_ij` (real). The energy is `E(s) = −Σ J_ij s_i s_j` (Edwards–Anderson sign), so a ground state is a maximum cut of `w = −J` and `E = −ΣJ − 2·cut`. Every solver receives `w_ij = round(−10⁵·J_ij)`; an integer certificate therefore fixes the real ground energy to within `m/10⁵` (`ising.py`; checked by enumeration in `tests/test_ising.py`). A few couplings below `5·10⁻⁶` in absolute value round to zero and drop out, within that bound. The dataset ships no ground energies; results compare the solvers with each other.

**Registered instances (86).** The first ten files of each size, by the dataset's own numbering:

| Group | Lattice | Spins | Couplings | Files |
| --- | --- | --- | --- | --- |
| 2d-ea40 | 2D, open boundary (VNA) | 1,600 | 3,120 | seed1–10 |
| 2d-drl35 | 2D torus (DRL) | 1,225 | 2,450 | ID0–9 |
| 3d-drl10, -15, -20 | 3D torus (DRL) | 1,000; 3,375; 8,000 | 3n | ID0–9 |
| 3d-dwave | D-Wave hardware graph (DWAVE) | 263–5,627 non-isolated | 1,590–40,279 | all 6 |
| 4d-drl6, -7, -8 | 4D torus (DRL) | 1,296; 2,401; 4,096 | 4n | ID0–9 |

## Pre-registration (2026-12-10, before any full run)

Seen before this protocol: the directory listing, file headers and shapes of all 86 instances, and one 30 s single-thread factory run each on 2d-ea40 seed1 (certified in 15.5 s), 3d-drl10 ID0 (4% gap), 3d-drl20 ID0 (16% gap) and 4d-drl8 ID0 (40% gap).

**No tuning.** This is an evaluation set only. The engine is the one frozen for the Biq Mac held-out run (commit `07a6328`, reductions on, default settings) and is not changed for it.

**Solvers.** `qof` (one thread), SCIP 10 (PySCIPOpt 6.3.0) and HiGHS 1.15.1 (highspy) on the edge formulation, as in [BIQMAC.md](BIQMAC.md).

**Budget and host.** 300 s wall-clock per instance, one thread per solver, six instances at once (`--jobs 6`), on the laptop recorded in each row (AMD Family 25 Model 68, 16 logical CPUs, Windows 11). The run starts after the Biq Mac held-out run ends, so the two do not share cores.

**Metrics.** Per group: certified count; median relative gap `(upper − lower)/|lower|`, a run without a proven bound counted as infinite; the number of instances on which each solver's state is the best any solver found.

**Hypotheses.**

1. *2D (20 instances).* The factory certifies all 20 and at least as many as the better of SCIP and HiGHS.
2. *3D and 4D (66 instances).* In each of the seven groups, the factory's median relative gap is below both SCIP's and HiGHS's.
3. *States.* Best-state counts are reported as found; no threshold.

`ising.py check` must pass before any result is read: every witness's integer cut equals its reported value, its real energy agrees with the scaled cut within `m/10⁵`, and no witness exceeds any solver's proven bound on the same instance.

Ideas that arise after the run are labelled post hoc.

## Results (2026-12-11)

86 instances, three solvers, 300 s, one thread each, six at once, run once. `ising.py check` passed on all 258 runs: every witness recomputes on the original file and no witness exceeds any solver's proven bound. A photo-editing job from another session (`recipes.py`) shared the CPU until about 02:45, which covers the factory and SCIP runs and the first two thirds of the HiGHS run.

| Group | Certified (qof / SCIP / HiGHS) | Median gap qof | Median gap SCIP | Median gap HiGHS | Best state (qof / SCIP / HiGHS) |
| --- | --- | --- | --- | --- | --- |
| 2d-ea40 | 10 / 0 / 0 | 0 | 8.4e-2 | 9.3e-2 | 10 / 0 / 0 |
| 2d-drl35 | 10 / 0 / 0 | 0 | 7.3e-2 | 8.1e-2 | 10 / 0 / 0 |
| 3d-drl10 | 2 / 0 / 0 | 3.3e-3 | 3.2e-1 | 4.9e-1 | 10 / 0 / 0 |
| 3d-drl15 | 0 / 0 / 0 | 6.0e-2 | 3.7e8 | 4.3e3 | 10 / 0 / 0 |
| 3d-drl20 | 0 / 0 / 0 | 9.7e-2 | 9.2e8 | 4.2e2 | 10 / 0 / 0 |
| 3d-dwave | 0 / 0 / 0 | 2.9e-1 | 1.1e2 | 2.4 | 6 / 0 / 0 |
| 4d-drl6 | 0 / 0 / 0 | 1.4e-1 | 1.8e8 | 1.0 | 10 / 0 / 0 |
| 4d-drl7 | 0 / 0 / 0 | 2.0e-1 | 3.5e8 | 1.7e1 | 10 / 0 / 0 |
| 4d-drl8 | 0 / 0 / 0 | 2.6e-1 | 6.3e8 | 3.0e3 | 10 / 0 / 0 |

**Hypothesis 1 (2D): holds.** The factory certified all 20 2D instances; SCIP and HiGHS certified none.

**Hypothesis 2 (3D and 4D): holds.** In each of the seven groups the factory's median gap is below both SCIP's and HiGHS's. On most 3D and 4D instances SCIP's best cut stayed at 0, the trivial state with every spin on one side; `ising.py summary` divides by `max(|lower|, 1)`, so those gaps are the upper bound itself and read as the scaled bound, not a fraction.

**Hypothesis 3 (states), as found.** The factory's state was the best found on all 86 instances, with no ties.

Outside 2D and two 3d-drl10 instances, no solver certified, so these results compare solvers with each other, not with ground energies.
