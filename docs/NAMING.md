# Naming refactor (December 2026): finish on the home machine

Status, 23 December 2026: renames are on `main` in every GitHub repository except 20 Portfolio, finance and lp
source files in this repository, held back in [naming/held.patch](naming/held.patch). The work laptop cannot
build HiGHS, so it could not rerun the Portfolio certificates those files feed.

## Rule

A name states the mathematical notation or domain concept, never the implementation. Aim for 12 characters,
14 at most, and two words at most. A test name identifies its subject among its siblings; its claim goes in a
one-line comment above it. Agent-kit's `math-style` skill carries the rule; `develop/scripts/names.py` reports
long names.

## Pushed

| Repository | Commit | Gate |
| --- | --- | --- |
| agent-kit | 0c29706 | passed |
| symonyeal.github.io | 3eb313d | passed |
| Football-Hypergraph-Analytics | 939a52a | passed |
| cobol-to-rust | c142e4f | passed |
| Canada-Data-Factory | 2e5c8f0 | passed |
| MMA-Career-Rankings | e861a61 | passed; release manifest records the new source hashes, rankings unchanged |
| Open-Source-Watch | 0c7d708 | passed |
| Optimization-Factory | this commit | not run: Rust does not build on the work laptop |

For this repository, the work laptop checked:

- `cargo fmt --all --check` passes.
- No new duplicate function names in the 167 changed files.
- pytest collects the same tests as `bde4327`: dualization 657, roads 35, supply 119, vqcc 19, tests 13 (3
  collection errors on both).
- roads 35 passed and vqcc 18 passed. Supply has 96 passed and 1 failed, and the same test fails on `bde4327`
  (`test_severity.py` scenario bundle; the subprocess fails).

[naming/renames.csv](naming/renames.csv) lists this repository's 757 renames (original, final, reason). The line
numbers refer to the tree before the rebase onto `bde4327`.

## To finish on the home machine

1. `git pull`, then `cargo +1.99.1 test --workspace --locked --release` to compile the renames pushed here.
2. Apply the held renames: `git apply docs/naming/held.patch`.
3. Rerun the Portfolio certificates, which these source files' digest invalidates. Set
   `COMPUTERNAME=windows-i5-1335u`, then in `apps/portfolio` run
   `cargo +1.99.1 run --locked --release -p pf -- bench --run --jobs 3 --time 60 --allow-long` (about 30 min).
4. Run `python gate.py`. Commit the renames and the refreshed certificates, then push.
5. Delete `docs/naming/held.patch` and mark this file finished.

## Not on GitHub

The work laptop still holds 20 local checkouts that no GitHub repository matches: 13 under
`Useful Misc\Claude Func Folder\repos\` (Electric-Fleet-Optimization, Electricity-Clearing-and-Pricing,
Exact-Maze-Routing, Hypergraph-Dualization, MILP-Misc-Implementations, Minimal-Metabolic-Interventions,
Optimization-Kernels, ple-harness, Renter-Cost-Burden, Resilient-Supplier-Panels, Sparse-Portfolio-Optimization,
Supply-Chain-Cuts, VQCC-Optimization) and 7 under `My Projects\` (Canada-Atlas, MILP-Misc-Implementations,
Electric-Fleet-Model, Electricity-Market-Model, Football Era Lab, Sparse-Portfolio-Model, UFC-Rank-Engine).
Their renames were not pushed. Deleting them waits on the owner's confirmation.

The full audit record (parity replay, review samples, per-repository checks) stays on the work laptop in
`Useful Misc\Claude Func Folder\naming-audit-20261222\final-pass\README.md`.
