# Baselines

Output of the Baselines workflow (`.github/workflows/baseline.yml`), run
[45925501760](https://github.com/symonyeal/VQCC-Optimization/actions/runs/45925501760) at commit ecd93f1, on
2026-11-26. The competition files came from the two public copies `tools/fetch.py` pinned at that commit, not from Kaggle. The
competition's kickmix build ran under CPython 3.13.

| File | Contents |
| --- | --- |
| `data_sha256.txt` | SHA-256 of every competition file used, for comparison with the Kaggle download |
| `dqi_build.txt` | Output of `dqi_reference_circuit.py` |
| `dqi_baseline.json` | `verify_submission_dqi.py` on the reference circuit, one worker |
| `dqi_time.txt` | `/usr/bin/time -v` of that verification |
| `dqi_breakdown.json`, `dqi_breakdown.md` | `tools/breakdown.py` on the reference circuit |
| `dfthcsos_baseline.json` | `dfthcsos/verify.py` on `sample_submission/dfthcsos` |
