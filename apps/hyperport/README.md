# Hypergraph portfolios

Does a hypergraph built from stock returns improve a cardinality-constrained CVaR portfolio? `hp` builds, at every month end, a hypergraph of the 100 largest US common stocks from their last 252 daily returns. It tests sparse portfolios, against the traditional rules (1/n, capitalisation weights, minimum CVaR), and holds each portfolio for one month on the CRSP daily file with delisting returns. Nothing here is investment advice.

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

The private CRSP extract stays outside the repository. The Parquet converter reads three required files.

- `crsp_daily_returns.csv`: PERMNO, DATE, SHRCD, EXCHCD, PRC, VOL, RET, SHROUT, 2000-01-03 to 2024-12-31. The panel holds 14,966 PERMNOs over 6,294 trading days, 31.2 million stock-days counted from each stock's first to last day, gaps and filtered rows included. Only ordinary common shares (SHRCD 10, 11) on NYSE, AMEX and Nasdaq count. RET codes and blanks are missing; a missing return inside a window is 0.
- `monthly_data.csv`: read only for DLRET. A stock whose daily series ends during a holding month, its last day included, earns its delisting return when CRSP records one for that month or the next. Over the run, 10 holdings left with no recorded delisting return; they earn nothing after their last day, which is optimistic for performance delistings.
- `tbill.csv`: the monthly T-bill return.

`monthly_dataLin.csv` is optional. It stops at 1,048,576 rows (Excel's row limit), so it covers PERMNOs 10000 to 18337 only, and its SIC codes cannot define industries for the whole universe. The overlap check below uses its dated SIC codes only for validation.

## Original seven-rule results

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

## Stage 2

For January 2001 through December 2024 the top-100 run at `da520b6` gave the following paired differences. Means are annual percentage points. The t statistic uses gross returns and Newey-West standard errors. HiGHS reached the 30-second limit for `rcvar` in three months (largest reported gap 1.9%) and `tcvar` in two (0.84%). These estimates depend on the incumbents. Objective gaps do not bound the change in holding returns.

| Comparison | Gross | Net | t |
| --- | ---: | ---: | ---: |
| hcvar minus cvar | 0.68 | 0.54 | 1.28 |
| lcvar minus hcvar | -0.70 | -0.85 | -0.91 |
| rcvar minus hcvar | -0.50 | -0.45 | -1.21 |
| tcvar minus hcvar | 0.05 | 0.07 | 0.60 |
| htrack minus track | 0.68 | 0.28 | 0.69 |

`lcvar` uses components of a learned Student-t graph (Cardoso, Ying and Palomar). It averaged 561 edges, 10.0 components and 1,359 iterations per month. `rcvar` replaces tail caps by shared adverse shocks with budget equal to the square root of the tail-edge count. `tcvar` penalises trades from drifted holdings at 0.001/21 per dollar. Its estimated advantage was small. The Hansen SPA p-value for these three rules and `hcvar` against `cvar` was 0.284 net. The tracking rules choose representatives by p-median on hypergraph or correlation similarity, then minimise active CVaR.

On the same 288 windows, the mean of the in-sample CVaR ratios for iterative hard thresholding (`iht`) relative to the corresponding MILP was 1.0014, with maximum 1.0656. IHT reached the 15,000-step cap in 271 windows. Convergence remains unresolved.

## Stage 3

### Industry without a WRDS export

[Chen and Zimmermann (2022), Open Source Asset Pricing](https://www.openassetpricing.com/) publish [monthly firm signals](https://huggingface.co/datasets/OpenSourceAP/CrossSection/tree/ad1dfba5a6d80c4ce53ce6b8127f5a949dda1e40). Their [IndMom code](https://github.com/OpenSourceAP/CrossSection/blob/master/Signals/pyCode/Predictors/IndMom.py) assigns one weighted momentum value to each two-digit SIC group each month. We group exact equal finite values within the month **before formation**, joining by PERMNO. Singletons and missing values create no edge. This infers anonymous groups. It cannot identify SIC labels, three-digit industries or common ownership. Ties across groups, stale membership, missing source codes and retrospective revisions can cause errors. The lag does not establish historical publication dates.

For holdings from January 2001 through December 2024 the lagged signal matched every screened stock-month. For validation we compare unordered pairs within the same formation date where both local SIC prefixes are 01 through 98. The truncated file limits this check to a selected subset.

| Universe | Matched stock-months | With usable local SIC | Pairs checked | Inferred same | Local same | Both same |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 50 | 14,400 | 4,547 | 35,501 | 3,308 | 3,288 | 3,275 |
| 100 | 28,800 | 6,964 | 84,505 | 6,845 | 6,890 | 6,783 |
| 200 | 57,600 | 10,786 | 206,675 | 15,146 | 15,213 | 15,040 |

### Property tests and constraints

Each month we measure Moran's I on the next month's returns, returns less formation beta times the buy-and-hold value-weighted return, and bottom-decile indicators. Each edge contributes clique weights 1/(size - 1). We use 999 seeded node permutations per outcome. Lift subtracts the all-pair mean daily holding correlation from the mean inside edges, counting repeated pairs by incidence. The triple test fits all pair margins on formation-window lower-decile indicators by iterative proportional fitting for up to 200 distinct triples per family. Its likelihood-ratio cutoff of 3.84 is descriptive with sparse cells. Random triples provide a control.

`pcvar` permits two selections per turnover spike or lead-lag edge. Spikes exceed three times the stock's median turnover on a common day, with at least three stocks and at most 20% of the universe in an edge. Each lag edge contains a stock and up to three leaders with absolute lag-one correlation above 3/sqrt(T). Direction is discarded for packing.

`gcvar` copies `cvar` for 36 months, then tests each family with 36 available prior residual p-values, Fisher combination, Wilson-Hilferty approximation and Holm at 5%. Admitted style quintiles have cap ceil(0.3 K), cluster and industry groups have cap m, and tail edges keep the 30% exposure cap. The three (n, K, m) settings are (50, 10, 2), (100, 20, 3) and (200, 40, 6). Label permutations assume exchangeability across stocks. Heterogeneous residuals may violate that assumption, and overlapping windows may invalidate the independence approximation in the Fisher combination. Treat admissions as screening decisions.

| Industry family | Mean edges | Mean residual I | Months p < .05 of 288 | Lift | Admitted of 252 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 50 | 11.16 | 0.196 | 126 | 0.131 | 252 |
| 100 | 18.40 | 0.199 | 206 | 0.117 | 252 |
| 200 | 27.52 | 0.190 | 258 | 0.122 | 252 |

Top 100, same months. Means omit undefined statistics. The last column counts admission after warm-up.

| Family | Edges | Residual I | Months p < .05 | Lift | Admitted |
| --- | ---: | ---: | ---: | ---: | ---: |
| cluster | 10.0 | 0.145 | 206 | 0.110 | 252 |
| tail | 121.5 | 0.057 | 173 | 0.041 | 252 |
| size | 5.0 | -0.005 | 25 | 0.004 | 36 |
| amihud | 5.0 | 0.001 | 37 | 0.006 | 93 |
| volatility | 5.0 | 0.037 | 93 | 0.033 | 252 |
| momentum | 5.0 | 0.031 | 89 | 0.029 | 252 |
| turnover | 5.0 | 0.025 | 77 | 0.019 | 252 |
| attention | 36.7 | 0.040 | 61 | 0.019 | 242 |
| lead-lag | 39.1 | 0.011 | 38 | 0.027 | 121 |
| industry | 18.4 | 0.199 | 206 | 0.117 | 252 |

Industry had the largest mean residual I among the ten families in all three universes. Co-movement alone cannot establish an improvement in net returns.

### Optimisation pilot and research verdict

`greedy` adds stocks under the cluster and cardinality caps and performs a first-improvement swap pass. The support score is worst singleton CVaR minus minimum uncapped simplex CVaR. Final weights obey the 10% cap. In the `4dce222` pilot for January through March 2001, top 100, all 16 rules produced holdings without fallback. The mean greedy score divided by the cluster-only MILP score was 0.9985. The sampled submodularity ratio and its exponential transform are diagnostics. They provide no matroid approximation certificate.

**Preliminary verdict.** The rolling admission of hyperedge constraints is a candidate research contribution. [Event-driven stock selection](https://link.springer.com/article/10.1007/s10489-026-07407-7) already uses hypergraphs. Priority is unresolved. A performance claim needs the full grid, net-return SPA and Romano-Wolf tests, and robustness to factor residuals, data vintage and gate dependence. The initial three months cannot assess admission.

## Run

From the workspace root, use separate private source, data and result paths. The industry step requires DuckDB with remote Parquet support. Omitting `industry.parquet` leaves nine families.

```text
py -3.14 apps/hyperport/scripts/parquet.py SRC DATA
py -3.14 apps/hyperport/scripts/industry.py DATA
cargo +1.99.1 build --release --locked -p hp
target/release/hp properties DATA OUT/properties.json 200101 202412
target/release/hp run DATA OUT/full.json 200101 202412
target/release/hp report OUT/full.json
```

With the optional local SIC file, `py -3.14 apps/hyperport/scripts/coverage.py DATA` reproduces the overlap counts.

Append `n=50 k=10 m=2` or `n=200 k=40 m=6` to the properties and run commands for the other universes. Use distinct outputs. Only aggregate results belong in the repository.
