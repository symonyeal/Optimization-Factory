# Hypergraph portfolios

Does a hypergraph built from stock returns improve a cardinality-constrained CVaR portfolio? `hp` builds, at every month end, a hypergraph of the 100 largest US common stocks from their last 252 daily returns. It uses that hypergraph in three ways, against the traditional rules (1/n, capitalisation weights, minimum CVaR), and holds each portfolio for one month on the CRSP daily file with delisting returns. Nothing here is investment advice.

## Hypergraph

- **Co-movement hyperedges.** One per stock: the stock and the 5 stocks most correlated with it. This is the k-nearest-neighbour rule of Feng et al., "Hypergraph neural networks" (AAAI 2019), used here without a neural network.
- **Tail hyperedges.** One per day: the stocks that were in their own lower 5% tail that day. Days with more than 20 such stocks are market-wide and are left to the CVaR term; days with a single stock carry no relation and are dropped. Unlike a correlation, a tail hyperedge records which stocks fell together.
- **Clusters.** Spectral clustering of the hypergraph into 10 clusters by Zhou, Huang and Schölkopf (NIPS 2006): the top eigenvectors of their operator Θ (`crates/hyper`), then k-means. The run reports the normalized hypergraph cut and the cut-net weight (the objective of the TILOS partitioning benchmark).

## Rules

| Rule | Definition |
| --- | --- |
| `ew`, `vw` | 1/n and capitalisation weights over the 100 stocks |
| `cvar` | Minimum 95% CVaR of daily losses (Rockafellar and Uryasev 2000) with at most K = 20 names, each at most 10%: a MILP on HiGHS through `crates/lp` |
| `hcvar` | `cvar` plus the hypergraph rows: at most 3 names per cluster, and at most 30% of the weight in any tail hyperedge |
| `herc` | After hierarchical equal risk (Raffinot 2018), with one level of hypergraph clusters in place of a dendrogram: within a cluster w ∝ 1/CVaR of each stock, across clusters ∝ 1/CVaR of each cluster portfolio |
| `mom` | `cvar` over the top half of stocks by 12-1 momentum |
| `hmom` | `cvar` over the top half by momentum smoothed over the hypergraph by Zhou's ranking, f = (1 − α)(I − αΘ)⁻¹y, α = 0.5 |

Every MILP answer is replayed: CVaR is recomputed from the sorted scenario losses (`pf::cv::cvar`, from `apps/portfolio`) and compared with the solver's objective, and `lp::Model::viol` measures the largest bound, row or integrality violation.

## Data

The CRSP extract stays outside the repository; `hp cache DIR CACHE` reads three files from `DIR`:

- `crsp_daily_returns.csv`: PERMNO, DATE, SHRCD, EXCHCD, PRC, RET, SHROUT, 2000-01-03 to 2024-12-31. The cache holds 14,966 PERMNOs over 6,294 trading days, 31.2 million stock-days counted from each stock's first to last day, gaps and filtered rows included. Only ordinary common shares (SHRCD 10, 11) on NYSE, AMEX and Nasdaq count. RET codes and blanks are missing; a missing return inside a window is 0.
- `monthly_data.csv`: read only for DLRET. A stock whose daily series ends during a holding month, its last day included, earns its delisting return when CRSP records one for that month or the next. Over the run, 10 holdings left with no recorded delisting return; they earn nothing after their last day, which is optimistic for performance delistings.
- `tbill.csv`: the monthly T-bill return.

`monthly_dataLin.csv` is not used. It stops at 1,048,576 rows (Excel's row limit), so it covers PERMNOs 10000 to 18337 only, and its SIC codes cannot define industries for the whole universe. Industry hyperedges would need the full file.

## Results

Run `3c72977`, 288 holding months, January 2001 to December 2024, HiGHS 1.16.0. Mean, volatility, Sharpe and the comparisons use returns in excess of the T-bill, annualised. Monthly CVaR, drawdown and wealth use total returns. The net columns charge 10 basis points per dollar traded on both sides. The parameters are the defaults in `bt::Cfg`, committed before the first full run; no other values were tried. A pilot on 2001 checked that the solves finish.

| Rule | Mean | Net of 10 bps | Volatility | Sharpe | Monthly CVaR 95% | Max drawdown | Wealth of $1 | Turnover | Names |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| ew | 7.02% | 6.90% | 15.09% | 0.47 | 9.65% | 51.3% | 5.99 | 5.1% | 100.0 |
| vw | 7.63% | 7.60% | 14.88% | 0.51 | 9.30% | 48.5% | 6.98 | 1.3% | 100.0 |
| cvar | 6.38% | 5.69% | 11.47% | 0.56 | 6.96% | 28.8% | 5.77 | 28.4% | 16.4 |
| hcvar | 7.09% | 6.26% | 11.23% | 0.63 | 6.65% | 25.2% | 6.89 | 34.5% | 15.8 |
| herc | 7.26% | 6.90% | 13.42% | 0.54 | 8.33% | 45.3% | 6.71 | 14.7% | 100.0 |
| mom | 6.11% | 5.18% | 12.20% | 0.50 | 7.60% | 33.7% | 5.31 | 38.8% | 14.6 |
| hmom | 6.65% | 5.72% | 12.29% | 0.54 | 7.66% | 33.6% | 6.02 | 39.0% | 14.5 |

| Comparison | Mean difference | Net of 10 bps | Newey–West t (gross) |
| --- | ---: | ---: | ---: |
| hcvar − cvar | 0.71% | 0.57% | 1.33 |
| hmom − mom | 0.54% | 0.54% | 1.33 |
| herc − ew | 0.24% | 0.00% | 0.40 |
| cvar − vw | −1.25% | −1.90% | −0.59 |
| hcvar − vw | −0.54% | −1.34% | −0.26 |

Solves: HiGHS reported optimal (within its gap tolerance; largest reported gap 1.8e-4) in 285 of 288 months for `cvar`, 287 for `hcvar` and all 288 for `mom` and `hmom`. The other four stopped at the 30 s limit with gaps of at most 0.69%. Their incumbents depend on timing, so a rerun can differ in those months. The largest replay error (CVaR from sorted losses against the objective) was 6.4e-8, and the largest violation 8.0e-7. Each formation window had 222 hyperedges on average, 122 of them tail hyperedges.

What the numbers support:

- Adding the hypergraph rows to minimum CVaR lowered every risk measure (volatility, monthly CVaR, drawdown 28.8% to 25.2%) and raised the mean by 0.71% a year (0.57% net). The t statistic of 1.33 does not reject equal means.
- Smoothing momentum over the hypergraph raised the mean by 0.54% a year, t = 1.33: the same conclusion.
- As point estimates, every optimised rule earned less than capitalisation weights after costs. `cvar` and `hcvar` did so with higher Sharpe ratios (0.56 and 0.63 against 0.51) and about half the drawdown (28.8% and 25.2% against 48.5%). Neither difference from `vw` is distinguishable from zero (t = −0.59 and −0.26). This is one universe (the largest 100 stocks) over one 24-year period.

## Run

From the workspace root, with the extract in `DATA`:

```text
cargo build --release --locked -p hp
target/release/hp cache DATA G:/Factory/work/hyperport/crsp.bin
target/release/hp run G:/Factory/work/hyperport/crsp.bin full.json [FROM TO]
target/release/hp report full.json
```

Months are formed in parallel, one HiGHS thread each. `cargo test -p hp` checks the reader, hyperedges, clustering on a planted hypergraph, the MILP rows and replay, the delisting rule (including a delisting on the month's last day) and the statistics on synthetic data.

## Not included

The stock hypergraph papers in the literature (hypergraph attention networks for stock selection, AAAI 2021; HGTAN; MaGNet, 2025) learn hyperedges or weights by training neural networks or reinforcement-learning policies. Event and text hypergraphs (Hyper-Extract, HyperGraphRAG, TIEM) need filings or news and LLM calls. Both are outside this project. Learning a sparse graph from heavy-tailed returns by convex optimization (Cardoso, Ying and Palomar, NeurIPS 2021; `convexfi/fingraph`) fits its methods and is the natural next hypergraph source.
