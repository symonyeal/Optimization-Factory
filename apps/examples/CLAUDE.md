# Working contract

- A case is one module in `apps/examples/src` (data struct, `model`, `run`) plus one `data/*.json`.
  Register it in `examples::run` and `examples::model`. Its header states the problem, its source and the
  formulation in the source's notation. Formulations come from a cited source, never from memory.
- Shared structure has one home: model building and solving (HiGHS, SCIP) in `crates/lp`, hypergraphs in `crates/hyper`, rows that
  more than one case uses in `src/lib.rs` (`stock`, `grid`, `Names`).
- `lp` and `hyper` do no I/O. Only `main.rs` and `tools/` read or write files.
- Acceptance is `Out::pass`: optimal, `Model::viol` ≤ 1e-6, and every recorded Gurobi objective interval met to
  1e-6 relative. `cargo test --release -p examples` runs it on every data file. Never weaken an oracle to pass.
- Checks before a commit: the workspace `gate.py` at the repository root.
