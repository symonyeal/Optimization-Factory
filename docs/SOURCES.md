# Sources and data

## First experiment

- Koch et al., *The Quantum Optimization Benchmarking Library* (2026), section “Maximum independent set” and Table 2. Source for the instance, original model, and published optimum of 4. The hardware protocol uses additional parameter optimization and post-processing. [Paper](https://pmc.ncbi.nlm.nih.gov/articles/PMC13293884/)
- Krpan, Povh and Pucher, *Quantum computing and the stable set problem*, §3. Their adjacency-matrix formulation counts each unordered edge twice. Here the coefficient `λ` multiplies each unordered edge once. [Paper](https://arxiv.org/abs/2405.12845)
- Farhi, Goldstone and Gutmann, *A Quantum Approximate Optimization Algorithm* (2014), §I, equations 4–7. Source for the alternating phase and mixer operators. This experiment minimizes its cost sign convention. [Paper](https://arxiv.org/abs/1411.4028)

The [QOBLIB graph](https://github.com/ZIB-AOPT/QOBLIB/blob/55384509a610f040bea517a6c16079ce5c4edf0d/07-independentset/instances/mammalia-kangaroo-interactions.gph) and [optimum witness](https://github.com/ZIB-AOPT/QOBLIB/blob/55384509a610f040bea517a6c16079ce5c4edf0d/07-independentset/solutions/mammalia-kangaroo-interactions.opt.sol) are reproduced byte-for-byte under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The graph is from the Network Repository of Ryan A. Rossi and Nesreen K. Ahmed and has 17 vertices and 91 edges. [Original network record](https://graphdata.net/mammalia-kangaroo-interactions.php)

## Upstream implementation references

| Source | Use in this project |
| --- | --- |
| [QOBLIB](https://github.com/ZIB-AOPT/QOBLIB) | Canonical graph fixtures, published witnesses, and comparison protocol. |
| [SMU Quantum Optimization Algorithms](https://github.com/SMU-Quantum/quantum-optimization-algorithms) | Reference for later QAOA variants and comparisons. |
| [Classiq Library](https://github.com/Classiq/classiq-library) | Reference for an optional circuit synthesis adapter. |
| [QSolvers](https://github.com/DarkStarStrix/QSolvers) | Archived experimental catalogue for exploring TSP methods. |
| [Aeneas](https://github.com/AeneasVerif/aeneas/blob/main/documentation/aeneas-overview.md) | Candidate for linking selected Rust functions to Lean specifications when the code-level proof is warranted. |

## Local reading

| Supplied volume | Reading for the factory |
| --- | --- |
| Friedrich Wagner, *Integer Optimization for Quantum Computing* (2024) | Chapter 2 for gate-based computing and annealing, chapter 4 for QUBO and QAOA, and chapter 3 for routing. |
| Baha Alzalg, *Combinatorial and Algorithmic Mathematics* (2024) | Chapter 4 for graph terminology and chapter 12 for classical SDP comparisons, including Max-Cut. |
| Brieden, Siegle and Pickl (eds.), *Graphs and Combinatorial Optimization from Theory to Applications* (CTW 2023) | Problem-family candidates, including connected vertex cover and paired matching. |
| Hassan et al. (eds.), *Quantum Computing and Supply Chain Management* (2024) | Application context for routing, inventory, and workforce scheduling experiments. |
