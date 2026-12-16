# Quantum optimization working contract

Use the shared agent-kit methods. This file owns the project-specific rules for the Codex and Claude sessions.

- **Experiments.** Start an agent task with the source and revision, mathematical claim, supported inputs, exact baseline, metrics, and command that can falsify the claim. Read [method and proof boundaries](docs/METHOD.md) before changing the formulation, solver or simulator.
- **Rust.** Put generic discrete algorithms in the Rust core. Keep parsers, storage and experiment orchestration outside it. Preserve the documented mask order and tie-break rule. Add another problem adapter before generalizing an interface beyond binary quadratic objectives.
- **Lean.** State the domain and implementation assumptions beside each claim. Check the axioms and the implementation against independent cases before reporting what the theorem establishes.
- **Structure.** For cross-module changes, run the local Sentrux Factory profile before and after when available. Trace new cycles to imports and check package boundaries with Cargo. Verify solver behavior separately.
- **Results.** Preserve input hashes, the raw measurement histogram, solver bounds, and the exact benchmark settings. Read [source and data provenance](docs/SOURCES.md) before adding an input or vendor adapter.
- **Review.** Give the reviewer the patch, the claim, and a falsification target. Record the check and the observed result with the experiment. `python gate.py` is the integration gate.
