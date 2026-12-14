# Solver review, 2026-12-14

Reviewed main at 94bbf5e. The comparisons below come from the linked historical reports. This review did not rerun those campaigns.

## Where the factory competes

| Workload | Evidence | Decision |
| --- | --- | --- |
| [Large Ising](ISING.md) | Factory certified 20/20 2D instances, SCIP and HiGHS zero. Factory found the best observed state on all 86. Only two additional 3D instances were certified by any solver. | Keep sparse reductions and cycle LP. Report best state separately from proven optimum. |
| [Biq Mac](BIQMAC.md) | The revised all-core run certified 42/152 in its rerun subset. Six uncertified cycle LP runs ended with a weaker upper bound than their single-core counterpart. | Keep both bounds. Test parallel LP search on those six before adding more workers. |
| [Independent set](FRONTIERCO.md) | The post hoc Rust plus SCIP fallback closed four selected graphs twice. | Retain fallback. Validate on new graphs before treating four successes as general performance. |
| [Reduced QUBOs](../archive/quantum/README.md) | The depth-one sampling experiment missed its replacement criterion. | Archive the Python experiment and make Rust diagnostic retention opt-in. |

Several adapters reduce to the same Max-Cut kernel. To demonstrate a distinct capability, benchmark independent set against a specialist on held-out sparse and dense graphs. For scheduling, report the original schedule objective and verify feasibility before counting another domain.

## Local checks

On 2026-12-14, `solvers.solve` ran each solver sequentially with one thread and a two-second solver budget on two development graphs (64 vertices and 192 edges each). Each cell gives the recomputed cut and the reported upper bound. Every witness had 64 binary digits. These two cases are a smoke test. The time limits are solver settings, with no claim of equal wall time.

| EA3D instance | qof-auto (e80aecf04a34) | HiGHS 1.15.1 | SCIP 10.0 |
| --- | ---: | ---: | ---: |
| bimodal-L4-s0001 | 52 / 52 | 38 / 68 | 50 / 70 |
| gaussian-L4-s0001 | 53,885,483 / 53,885,483 | 50,195,662 / 58,998,997 | 50,846,900 / 60,735,420 |

Both annealers returned a 64-bit all-zero assignment with value zero on each graph at a zero-second budget. The spin-glass checker recomputed all 120 committed development witnesses on 30 inputs, with no contradiction against a reported upper bound. Use the pinned [EA3D sources](../benchmarks/ea3d_sources.json) and [weight convention](SPINGLASS.md). A separate legacy cache reported 186,000,000 on bimodal-L6-s0001 where the normalized cut is 186. Never combine the scales.

## External projects

* [FacetEx](https://github.com/Facetex/facetex) is the most relevant design reference. Its [verifier](https://github.com/Facetex/facetex/blob/main/facetex/verify.py) separates checking from optimization. The factory already computes a scaled integer LP dual bound in `maxcut.rs` and a Cholesky test with Gershgorin fallback in `sdp.rs`. First export small root relaxations, multipliers, fixings and graph hashes. Recompute the upper bound independently with rational arithmetic and require rejection of corrupted evidence. A root bound alone cannot certify an entire branch tree. Check the [AGPL/commercial terms](https://github.com/Facetex/facetex/blob/main/LICENSE) before any integration. Vendor speed claims were not tested.
* [Cimba](https://github.com/ambonvik/cimba) runs parallel discrete-event trials. Keep process isolation across instances and Rayon within Rust. The runner now rejects multiple all-core jobs within one invocation. For stochastic comparisons, key seeds by instance and replicate, replay across worker counts and compare distributions at a fixed total core budget. C coroutines add little to this workload.
* [WASP](https://github.com/aniruddha-seal/wasp) interpolates orbital guesses from nearby molecular geometries. A plausible analogue is warm starting a sequence of reweighted graphs with stable vertex IDs. Align complementary cuts, rescore each candidate and compare against the existing start on unseen sequences. Unrelated graphs lack the correspondence this needs.

## Risks and priorities

1. **Result integrity.** The four benchmark checkers now require one binary digit per vertex. A claimed lower bound requires a witness even when the upper bound matches. The spin-glass checker preserves zero bounds. With no time for a first restart, both annealers return the feasible zero cut. Rust rejects negative edge counts, malformed trailing data and nonfinite time limits. Python validates the declared count and endpoint range without relying on assertions. Keep objective checks in each adapter so they still exercise the original model.
2. **Resumption.** `solvers.run` skips by name, solver and budget. Changing the engine, inputs, target or host can silently reuse old rows. Use a separate results directory per configuration until a run manifest binds input and executable hashes, solver versions, target, thread policy and seed. Reject incompatible resumes and test interruptions.
3. **Resource limits.** Ordinary LP search no longer retains all reduced QUBOs. Peak memory and speed changes were not measured. Dense SDP still needs quadratic storage. The dispatch cutoff in `solvers.dense` uses at most 1,000 vertices and density at least 1/4. Measure peak resident memory and time to first feasible solution and certificate separately, counting timeouts.
4. **Trust boundaries.** Use trusted benchmark files. Large declared dimensions, extreme aggregate weights, unbounded download and decompression sizes, and native HiGHS calls remain review targets before exposing a service. Pin inputs before extraction, limit bytes and solver resources, and isolate native jobs. This source review does not establish dependency safety.
5. **Maintenance.** Keep parsers and reference scoring separate from reusable mathematics. Consolidate repeated download and pin checks only after testing each source's format. Keep historical protocols frozen, label provisional reports, and avoid adding a plugin framework until the next independent solver family needs it.

## Dependency screening

On 2026-12-14, the seven pinned releases in `requirements.txt` had no active advisories in their PyPI release JSON. Comparing the 123 distinct registry names in `Cargo.lock` with the [RustSec database](https://github.com/RustSec/advisory-db) found one outstanding maintenance notice, [RUSTSEC-2024-0436](https://rustsec.org/advisories/RUSTSEC-2024-0436.html). `cargo tree -i paste` shows `paste 1.0.15` through `faer` and `gemm`. Track upstream removal. This check did not cover transitive Python packages, bundled native code or the build toolchain.
