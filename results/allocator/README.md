# Allocator measurements, 2026-12-29

Raw rows behind [Structure and allocation](../../docs/MIP.md#structure-and-allocation) and the allocator section of
the homepage (`home.py`). One laptop, 12 logical cores, `mip` built from the commit that adds this folder.

| File | Rows |
| --- | --- |
| `structure-apps.jsonl` | `mip structure DIR -k 8` on the 53 linear modelling examples, written by `mmi mps` |
| `structure-miplib.jsonl` | the same on the 13 MIPLIB 2017 benchmark instances kept on this laptop |
| `structure-gen.jsonl` | `-k 4` on the generated families of `crates/mip/tools/gen.py` (fixed seeds) |
| `ablate-apps.jsonl` | `crates/mip/tools/ablate.py`: `-a 1` against `-a 0` (and `-n K` for each kernel of a two-kernel plan), 4 cores, 60 s, 3 repetitions |
| `ablate-gen.jsonl` | the same on the generated families |
| `ablate-miplib.jsonl` | the same on the two MIPLIB instances with a kernel plan, 120 s, one repetition |

The last line of each `structure-*.jsonl` counts the properties. `crates/mip/tools/summarize.py FILE...` prints the
medians, the speedups and any disagreement between proofs. An unsolved run counts as its time limit.

```text
mmi mps apps/examples/data/CASE.json > apps/CASE.mps        # for each case; nonlinear cases are refused
python crates/mip/tools/gen.py gen
mip structure apps -k 8 > structure-apps.jsonl
python crates/mip/tools/ablate.py target/release/mip structure-apps.jsonl apps ablate-apps.jsonl -t 60 -k 4 -r 3
python crates/mip/tools/summarize.py ablate-apps.jsonl
```
