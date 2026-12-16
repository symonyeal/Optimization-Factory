# Hypergraph portfolios

Strategies that select groups or run greedy selection take `&History`. Pass `&form.history`
when migrating a caller from `&Form`. The realized holding returns stay on `Form` for
evaluation. The `scen` field accepts only `""` (historical) and `"fhs"` (filtered).
Rust callers use `bt::Scenarios`. Existing JSON values keep their original spelling.

Does a hypergraph built from stock returns improve a cardinality-constrained CVaR portfolio? `hp` builds, at every month end, a hypergraph of the 100 largest US common stocks from their last 252 daily returns. It tests sparse portfolios, against the traditional rules (1/n, capitalisation weights, minimum CVaR), and holds each portfolio for one month on the CRSP daily file with delisting returns. Nothing here is investment advice.

The next stages and their reading list are in [ROADMAP.md](ROADMAP.md).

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

Every MILP answer is replayed: CVaR is recomputed from the sorted scenario losses (`finance::risk::cvar`, from `crates/finance`) and compared with the solver's objective, and `lp::Model::viol` measures the largest bound, row or integrality violation.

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

## Stage 4

### Scores within a CVaR budget

Apart from the momentum preselection of `mom` and `hmom`, none of the rules above uses a return forecast. `acvar` maximises a return score subject to a risk budget (Krokhmal, Palmquist and Uryasev 2002): max μᵀw subject to CVaR(w) ≤ (1 + ρ)·CVaR*, with CVaR* the `cvar` optimum of the month, ρ = 0.25, and the same cardinality and 10% caps. Here μ is the 12-1 momentum z-score clipped to [−3, 3]. `hacvar` adds the `hcvar` rows, uses the momentum smoothed by Zhou's ranking, and takes its budget from the `hcvar` optimum, so its budget is looser than that of `acvar`. ρ and the scores were set before the full run and not varied in it. The run covers 2001 to 2024 on the top 100, with the stage 4 code of `8782fb0`. All 288 solves of each rule were optimal, with the largest replay error 1.2e-14. Mean, volatility and the gross Sharpe ratio use excess returns. Drawdown and wealth use total returns before costs. The net Sharpe ratio and net wealth charge 10 bps.

| Rule | Mean | Net of 10 bps | Volatility | Gross Sharpe | Net Sharpe | Max drawdown | Wealth of $1 | Net wealth |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| vw | 7.63% | 7.60% | 14.88% | 0.51 | 0.51 | 48.5% | 6.98 | 6.92 |
| cvar | 6.40% | 5.72% | 11.46% | 0.56 | 0.50 | 28.8% | 5.81 | 4.95 |
| hcvar | 7.09% | 6.26% | 11.23% | 0.63 | 0.56 | 25.2% | 6.89 | 5.66 |
| acvar | 8.67% | 7.80% | 12.71% | 0.68 | 0.61 | 37.6% | 9.62 | 7.83 |
| hacvar | 8.67% | 7.69% | 12.67% | 0.68 | 0.61 | 35.9% | 9.64 | 7.64 |

Net of costs, `acvar` gained 0.11 in Sharpe ratio over `cvar` (Ledoit–Wolf t 1.05) and 0.10 over `vw` (t 0.85). Gross, the gains were 0.12 (t 1.15) and 0.17 (t 1.39). Net, `hacvar` minus `acvar` was −0.01 (t −0.16). The drawdown of `acvar` lies between those of `cvar` and `vw`. Its peak was November 2007, against October 2007 for `vw`, and both troughs were February 2009.

### Sweep and held-out selection

`hp sweep` combines structures with objectives and runs every pair on the same month.

- **Structures:**
  - `plain`: no hypergraph rows.
  - `hyper`: the `hcvar` rows.
  - `pair` and `clique`: the two pairwise reductions described below.
  - `zls` and `aon`: two refined cluster sets.
  - `fplain` and `fhyper`: `plain` and `hyper` on filtered scenarios.
- **Objectives:** minimum CVaR, or the largest score within the CVaR budget. The budget is 1 + ρ times the structure's own minimum. The scores are momentum, nearness to the 52-week high, the return over the first 21 days of the window, and the z-score of their mean. Each has ρ ∈ {0.25, 0.5, 1}, so there are 13 objectives in all.

Each net series also has a volatility-managed version (Barroso and Santa-Clara 2015). Its exposure is min(1, c/σ̂). Here σ̂ is the volatility of the new weights over the last 21 days of the formation window, so the overlay uses no holding-month data, and c is the median of σ̂ over the training months. That gives 212 series.

Selection used 2001–2012 only. The highest training net Sharpe belongs to `fhyper` with momentum at ρ = 1 under the volatility overlay. From 2013 to 2024 it earned a net Sharpe ratio of 0.86, against 1.00 for `vw`. The difference is −0.13 with Ledoit–Wolf t −0.84. Its rank among the 212 series by test Sharpe was 51. Across series, the Spearman correlation between training and test Sharpe was 0.21. The deflated Sharpe ratio of the selection is 0.68 when the 212 series count as independent trials. They are correlated, and the ratio depends on the trial count: 0.84 at 13 trials and 0.59 at 1,000. The held-out result carries the conclusion. The same split for the pre-specified rules:

| Rule | Training net Sharpe | Test net Sharpe | Full net Sharpe | Test difference from vw | Ledoit–Wolf t |
| --- | ---: | ---: | ---: | ---: | ---: |
| vw | 0.05 | 1.00 | 0.51 | | |
| cvar (`plain/min`) | 0.20 | 0.75 | 0.50 | −0.25 | −1.13 |
| hcvar (`hyper/min`) | 0.29 | 0.79 | 0.56 | −0.21 | −0.97 |
| acvar (`plain/mom/0.25`) | 0.26 | 0.91 | 0.61 | −0.09 | −0.47 |

From 2001 to 2012 the optimised rules beat `vw` on the Sharpe ratio, and from 2013 to 2024 the pre-specified ones did not. Some optimised series did better in the test period, for example `fhyper/mom/0.5` at 1.005 against 0.999 for `vw`, but the training period did not pick them. No setting tried here beats capitalisation weights significantly out of sample.

### Higher-order necessity

Since weights are non-negative, the clique caps imply the hyperedge caps. The two sets of rows coincide exactly when every maximal clique of the 2-section lies inside some hyperedge, that is, when the family is conformal (Gilmore's criterion decides it). The comparisons below test whether the tail hyperedges carry information that their 2-section lacks.

- **`pair`.** It caps w_i + w_j ≤ 2θ/s̄ on every edge of the 2-section, with s̄ the mean hyperedge size. This is the reduction to pairs.
- **`clique`.** It caps each maximal clique of the 2-section at θ. Its rows depend only on the pairwise graph.

The tail families were conformal in none of the 288 months and α-acyclic in none. The 2-section had a median of 1,909 edges. In 93 months the maximal cliques exceeded the limit of 5,000, and those months are dropped from the `clique` comparisons. The other 195 months had a median of 1,249 maximal cliques. The dropped months are the densest, so the `clique` comparison does not cover them.

The `pair` model is hard for HiGHS:

- In 42 of the 288 months the minimum-CVaR solve found no incumbent within 30 s. Every objective then held 1/n, because each budget derives from that minimum.
- In another 36 holdings a score solve found no incumbent.
- Together that is 582 of the 3,744 holdings, and they are dropped.
- In another 182 holdings, 61 of them minimum-CVaR solves, it stopped at the time limit with an incumbent.
- These counts depend on machine load, because the solves ran in parallel against a wall-clock limit.

Taking each objective separately over the full sample, net:

| | Objectives where `hyper` has the higher Sharpe, of 13 | Mean Sharpe difference | Largest \|t\| |
| --- | ---: | ---: | ---: |
| `hyper` − `pair` | 8 | 0.019 | 1.23 |
| `hyper` − `pair`, both optimal | 7 | 0.009 | 1.27 |
| `hyper` − `clique` | 3 | −0.013 | 2.73 |
| `hyper` − `plain` | 10 | 0.028 | 2.45 |

The hyperedge rows did not beat either pairwise reduction. Against the clique cover, the three differences with |t| > 1.9 all favour `clique`. With 39 tests, unadjusted, that is weak evidence. In many months the binding rows coincide: for minimum CVaR, `hyper` and `clique` chose the same weights in 50 of the 195 months. The t statistics also exclude no difference smaller than about 0.1 in Sharpe ratio, so this is an absence of evidence, not an equivalence.

### Higher-order clusters

Zhou's spectral method equals a spectral method on a weighted clique expansion with the hypergraph's vertex degrees (Agarwal, Branson and Belongie 2006), so the spectral clusters are pairwise. On hyperedges of four or more vertices, no graph on the same vertices reproduces the all-or-nothing splitting function (Ihler, Wagner and Wagner 1993; Veldt, Benson and Kleinberg 2022).

`aon` and `zls` start from the same spectral clusters and refine them by the same best single-vertex moves. `aon` minimises the all-or-nothing normalised cut and `zls` minimises Zhou's.

- Each refinement lowered its own cut: Zhou's from 5.09 to 4.98, all-or-nothing from 4.62 to 4.38.
- The two partitions differed on 6.9% of vertex pairs.
- `aon` beat `zls` on 7 of 13 objectives, with mean Sharpe difference 0.005 and largest |t| 1.53.

The non-reducible cut moved the clusters but not the returns.

### Volatility-filtered scenarios

The filtered scenarios follow Barone-Adesi, Giannopoulos and Vosper (1999).

- **Model.** Each stock gets a GARCH(1,1) model with variance targeting, fitted by Gaussian QMLE.
- **Scenarios.** Each window day's standardised shock is rescaled to the stock's mean forecast variance over the holding month. Shocks from the same day stay together, which keeps the empirical tail dependence.
- **Run.** Code of `8d712b6`. Of the 7,488 holdings, 7,487 were optimal; one `fplain` holding stopped at the time limit with gap 2.1%.

Filtered scenarios raised the net Sharpe ratio in 15 of 26 paired series. The mean change was 0.014 and the largest t was 1.98.

### Verdict

The positive result is economic and comes from scores, not structure. Maximising momentum within a CVaR budget beat minimum CVaR over 2001–2024, with net Sharpe ratio 0.61 against 0.50. The difference was not significant (t 1.05). From 2013 to 2024 it trailed `vw` by 0.09 (t −0.47). On the question Codex raised, the tests find no evidence that higher-order structure is necessary:

- Hyperedge caps did not beat their pairwise reductions.
- The non-graph-reducible cut did not beat its graph-reducible control.
- No tail family was conformal, so the clique rows always differed from the hyperedge rows. They did as well as the hyperedges, or better.

A paper could report this as a negative result for one design: one universe of 100 stocks, one 24-year period, and one way to build hyperedges.

Gaps before submission:

- Romano–Wolf step-down or SPA across all of the stage 4 comparisons: the 39 structure tests, the 39 cluster tests, the 26 scenario tests and the selection. Done in stage 6.
- The universes of 50 and 200 stocks.
- `pair` and the 93 dense months of `clique` solved to optimality, with a longer limit or a warm start.
- Equivalence bounds or power for the null comparisons. Stage 6 gives the power of the Romano–Wolf test; equivalence bounds remain open.
- A hyperedge definition that might carry higher-order information, such as co-exceedance triples that pass the stage 3 likelihood-ratio test.
- Factor-adjusted returns. Done in stage 6.
- Costs other than 10 bps.

## Stage 5

### Signal strength and a Sharpe ceiling

A rule can earn a higher Sharpe ratio than the low-risk base only by forecasting cross-sectional returns. `scripts/ic.py` measures the monthly rank information coefficient (IC) of each price and volume signal against the next month's return, delisting returns included, from 2001 to 2024. The universe is the N largest stocks at the forecast date. The IC-IR is the mean IC over its standard deviation, times √12. If cross-sectional dispersion is stable, it approximates the information ratio of a costless, unconstrained long-short portfolio on the signal's ranks. A long-only, capped portfolio keeps only part of that.

| N = 100 | Mean IC | t | IC-IR | IC 2001–2012 | IC 2013–2024 | t of the change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 12-1 momentum | 0.0102 | 0.73 | 0.15 | 0.0160 | 0.0044 | −0.42 |
| 52-week high | 0.0011 | 0.08 | 0.02 | 0.0009 | 0.0012 | 0.01 |
| 1-month reversal | 0.0250 | 2.16 | 0.44 | 0.0320 | 0.0180 | −0.60 |
| Same-calendar-month seasonality | 0.0014 | 0.15 | 0.03 | −0.0003 | 0.0030 | 0.18 |
| Low 3-month volatility | 0.0113 | 0.71 | 0.15 | 0.0239 | −0.0014 | −0.80 |
| Liquidity | 0.0026 | 0.33 | 0.07 | −0.0030 | 0.0082 | 0.71 |
| Industry momentum | −0.0004 | −0.03 | −0.01 | 0.0092 | −0.0099 | −0.91 |
| `msl` (momentum, reversal, low volatility) | 0.0270 | 2.22 | 0.45 | 0.0388 | 0.0152 | −0.97 |

- **Significance.** Among the 100 largest stocks, only reversal and the `msl` composite have ICs significant at 5%. At this size no signal's IC differs significantly between the two halves. At N = 200 only liquidity's does (t 2.02).
- **Wider universes.** `ic.py` also prints N = 200 and N = 500. For N = 200, `msl` has IC-IR 0.37 for 2001–2012 forecasts and 0.31 for 2013–2024. For N = 500 the figures are 0.38 and 0.25.
- **Fitted combination.** Weights S⁻¹μ were fitted to the 2001–2012 IC series of the seven single signals, which makes the combination a portfolio of single-signal strategies. It reached IC-IR 0.73 to 1.12 on those years and only 0.05 to 0.23 from 2013 to 2024.
- **Survival.** Requiring a forward return dropped at most 0.02% of the universe a month.

**A rough ceiling.** Suppose an active signal with information ratio a is added to a base with Sharpe ratio b, and the two are independent. The combined Sharpe ratio is then at most √(b² + a²), before any loss from long-only constraints and caps. Take b ≈ 0.5 and a from that universe's `msl` IC-IR:

- **N = 100.** a runs from 0.28 (2013–2024 forecasts) to 0.45 (full sample), giving 0.57 to 0.67. The realised `msl` rows below are 0.66 and 0.67, and 0.69 at ρ = 0.5.
- **N = 200.** a runs from 0.31 to 0.34, giving 0.59 to 0.60. The realised rows are 0.67 and 0.69, and 0.74 at ρ = 0.5.

So several rows exceed the independent-signal bound. The bound is a rough guide, not a cap, and part of the realised gain is not explained by the signal's IC. One hypothesis, not tested here, is lower risk than `vw` in the 2001–2012 crashes, which the independence assumption ignores. A stronger signal would need information this extract does not hold, such as earnings, analyst revisions or short interest.

### The `msl` score

`msl` is the z-score of the mean of three z-scores, computed from the window only and clipped to [−3, 3]:

- 12-1 momentum;
- minus the last 21 days' return (Jegadeesh 1990);
- minus the root mean square daily return of the last 63 days (Ang et al. 2006).

`ic.py` computes a close analogue over calendar months, unclipped. Signs come from those sources, and the three are weighted equally. The local working plan recorded the score and the headline comparison before either sweep ran. It was written with commit `f12180a` at 05:14, and the sweeps started at 05:28 and 05:41. The headline comparison is `plain/msl/0.25` against `plain/mom/0.25` (= `acvar`) and `vw`. The plan was written, however, after a first version of the IC table for 2001–2024 had been seen. The choice of these three signals, and of equal weights over fitted ones, therefore used knowledge of the test years.

The sweeps used the code of `f12180a`: `hp sweep` with only=["plain","hyper"] and scores=["mom","msl"], for N = 100 (K = 20, m = 3) and N = 200 (K = 40, m = 6). All 4,032 MILP holdings in each run were optimal. Sharpe ratios are of excess returns net of 10 bps, and the drawdown is from month-end wealth net of costs.

| N = 100 | Net mean | Volatility | Net Sharpe | 2001–2012 | 2013–2024 | Max drawdown | Turnover |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| vw | 7.60% | 14.88% | 0.51 | 0.05 | 1.00 | 48.5% | 1.3% |
| plain/min (`cvar`) | 5.73% | 11.46% | 0.50 | 0.20 | 0.75 | 25.5% | 28.3% |
| plain/mom/0.25 (`acvar`) | 7.80% | 12.70% | 0.61 | 0.26 | 0.91 | 38.2% | 36.1% |
| plain/msl/0.25 | 7.88% | 11.81% | 0.67 | 0.37 | 0.93 | 33.7% | 60.8% |
| hyper/msl/0.25 | 7.92% | 11.96% | 0.66 | 0.40 | 0.88 | 30.9% | 64.4% |

| N = 200 | Net mean | Volatility | Net Sharpe | 2001–2012 | 2013–2024 | Max drawdown | Turnover |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| vw | 7.70% | 14.90% | 0.52 | 0.09 | 0.98 | 48.2% | 1.1% |
| plain/min | 6.54% | 11.23% | 0.58 | 0.35 | 0.79 | 31.7% | 33.4% |
| plain/mom/0.25 | 8.17% | 12.60% | 0.65 | 0.39 | 0.86 | 33.3% | 42.0% |
| plain/msl/0.25 | 7.58% | 11.40% | 0.67 | 0.48 | 0.81 | 33.7% | 64.0% |
| hyper/msl/0.25 | 7.88% | 11.43% | 0.69 | 0.48 | 0.86 | 32.4% | 65.0% |

| Headline, net (Ledoit–Wolf t) | N = 100, full | 2013–2024 | N = 200, full | 2013–2024 |
| --- | ---: | ---: | ---: | ---: |
| msl − mom | 0.05 (0.63) | 0.02 (0.16) | 0.02 (0.18) | −0.05 (−0.39) |
| msl − vw | 0.16 (1.26) | −0.07 (−0.36) | 0.15 (0.94) | −0.16 (−0.76) |
| msl − min | 0.17 (1.62) | 0.18 (1.50) | 0.08 (0.78) | 0.03 (0.19) |
| hyper − plain, msl | −0.00 (−0.11) | −0.05 (−0.75) | 0.02 (0.65) | 0.05 (1.02) |

Against momentum alone, `msl` raised the net Sharpe ratio by 0.05 at N = 100 and 0.02 at N = 200, neither significant. Turnover rose by a factor of 1.7 and 1.5. At N = 200 the net mean fell, from 8.17% to 7.58%.

As a secondary check, each run's 32 series, overlay versions included, were selected on their 2001–2012 net Sharpe ratio:

- **N = 100.** The selection was `hyper/mom/1` with the volatility overlay: 2013–2024 Sharpe 0.81 against 1.00 for `vw`, t −1.11.
- **N = 200.** The selection was `plain/msl/0.5` with the overlay. Its training Sharpe was 0.72, with deflated Sharpe 0.94 over 32 trials. That count leaves out the stage 3 and 4 trials on the same data. Its 2013–2024 Sharpe was 0.89 against 0.98 for `vw`, t −0.43, and its full-sample net Sharpe was 0.81.

Some series beat `vw` in the test years by small margins, none of them chosen in advance: `plain/msl/0.5` at 1.01 and `hyper/msl/0.5` at 1.02 against 1.00 (N = 100). The volatility-managed `vw` reached 1.09.

**Answer.**

- **Full sample, 2001–2024.** The pre-specified rules reach net Sharpe ratios of 0.61 to 0.69, against 0.51 to 0.52 for capitalisation weights. The highest full-sample figure is 0.81, from the N = 200 selection. That figure includes the years used to select it.
- **Out of sample, 2013–2024.** The two held-out selections earned 0.81 (N = 100) and 0.89 (N = 200), against 0.98 to 1.00 for `vw`. No pre-specified or selected rule beat `vw` in those years.
- **Significance.** No difference from `vw` is significant; the standard error of a 24-year Sharpe ratio is about 0.2. The whole advantage comes from 2001–2012, when `vw` earned a Sharpe ratio near zero.
- **Signals.** The IC analysis puts what these price signals add, if independent of the base, at about 0.6 to 0.7. A materially higher Sharpe ratio would need new information, not a better optimiser.

## Stage 6

### Multiple testing and factor adjustment

`scripts/factor.py` reads the stage 4 and stage 5 sweeps. It computes the net excess return of every series, each with and without the volatility overlay. The sweep's T-bill return equals French's RF in every month.

**Factor adjustment.** Each series is regressed on the five Fama–French factors and momentum (Mkt-RF, SMB, HML, RMW, CMA, Mom), from the Kenneth French Data Library. The t statistics use Newey–West standard errors with L = 6.

**Romano–Wolf.** The step-down procedure controls the familywise error rate. It studentises each statistic: a Sharpe difference uses the Ledoit–Wolf HAC delta method, and an alpha uses its Newey–West error. It resamples months by circular block bootstrap, with B = 2,000 draws and blocks of 6 and 12.

#### Size and power

`scripts/size.py` simulates 30 Gaussian series and a benchmark. They share a common factor with correlation 0.6, have AR(1) errors with coefficient 0.1, and run 288 months. It tests one-sided Sharpe differences with block 6 and B = 500, over 300 replications for each true difference d:

| Annual Sharpe difference d | False familywise rejection | True difference detected |
| ---: | ---: | ---: |
| 0 | 0.077 | — |
| 0.2 | 0.073 | 0.033 |
| 0.3 | 0.073 | 0.087 |
| 0.5 | 0.073 | 0.337 |
| 0.87 | 0.077 | 0.907 |

- **Size.** The size is about 7–8%, two standard errors above 5%. The non-rejections below therefore do not come from an under-sized test.
- **Power.** The test needs a difference of about 0.8 to reach 80% power. The largest observed differences over `vw` are 0.20 (stage 4), 0.23 (stage 5, N = 100) and 0.30 (N = 200). The test detects a difference that size only 3–9% of the time.
- **Coverage.** The simulation covers only the one-sided Sharpe family with 30 hypotheses. The two-sided masked pair family, the 211-series family and the 144-month family were not simulated.

#### Factor-adjusted returns

Full-sample alphas from 2001 to 2024, annualised, with t statistics:

| Series | N = 100 FF6 α (t) | N = 100 CAPM α (t) | N = 200 FF6 α (t) | N = 200 CAPM α (t) |
| --- | ---: | ---: | ---: | ---: |
| plain/min | −1.15% (−0.74) | 1.55% (1.08) | 0.21% (0.14) | 2.49% (1.73) |
| plain/mom/0.25 | 0.31% (0.24) | 2.87% (2.14) | 1.60% (1.02) | 3.56% (2.40) |
| plain/msl/0.25 | 0.40% (0.34) | 3.35% (2.74) | 0.64% (0.44) | 3.39% (2.28) |
| hyper/msl/0.25 | 0.18% (0.15) | 3.17% (2.80) | 0.88% (0.64) | 3.66% (2.61) |
| Series selected on 2001–2012, full sample | 1.67% (1.33)¹ | 3.47% (2.59) | 2.61% (2.03)² | 4.41% (3.38) |

¹ hyper/mom/1+vm, the stage 5 selection at N = 100. The stage 4 selection, fhyper/mom/1+vm, has FF6 α 2.45% (t 1.99).
² plain/msl/0.5+vm.

The selected rows include the training months. Over 2013–2024 alone, the FF6 alphas of the three selections are −0.23% (t −0.17), −0.93% (t −0.69) and 0.92% (t 0.48).

- **The rules without the overlay.** Against the market alone, these CVaR rules earn 1.5–3.7% a year. The six factors absorb most of this at N = 100, leaving between −1.2% and 0.4%. The rules have market betas of 0.6–0.8 and load on profitability (RMW up to 0.29), investment (CMA up to 0.32) and momentum (Mom 0.1–0.3).
- **At N = 200 and with the overlay.** Less is absorbed. The N = 200 selection keeps 2.61% of its 4.41% CAPM alpha (t 2.03), and its RMW and CMA loadings are only 0.11. At N = 100, the overlay applied to `vw` alone has a six-factor alpha over `vw` with t 2.05. Over all 32 N = 200 series, four have six-factor t above 1.96; the median alpha is 1.58% and the median t is 1.24. At N = 100, one of the 212 stage 4 series and none of the 32 stage 5 series has t above 1.96.
- **Precision.** The standard error of an alpha is about 1.3 points a year, so alphas of 2–3% can be neither excluded nor confirmed.

#### Familywise tests

Each cell gives the smallest Romano–Wolf adjusted p-value in the family, for block 6 / block 12:

| Family | Stage 4, N = 100 | Stage 5, N = 100 | Stage 5, N = 200 |
| --- | ---: | ---: | ---: |
| Every series beats `vw`, full sample (one-sided) | 0.52 / 0.48 (211) | 0.11 / 0.09 (31) | 0.20 / 0.18 (31) |
| Every series beats `vw`, 2013–2024 (one-sided) | 0.66 / 0.61 | 0.52 / 0.49 | 0.53 / 0.48 |
| Six-factor alpha > 0 (one-sided) | 0.45 / 0.40 (212) | 0.35 / 0.32 (32) | 0.20 / 0.17 (32) |
| Six-factor alpha of series − `vw` > 0 | 0.39 / 0.35 | 0.20 / 0.18 | 0.23 / 0.21 |
| Pre-specified comparisons (two-sided) | 0.57 / 0.52 (104) | 0.34 / 0.34 (5) | 0.81 / 0.76 (5) |

The number of hypotheses is in brackets.

- **Stage 4 pre-specified family.** It holds the 39 structure tests, the 39 cluster tests and the 26 scenario tests. Six of these have an unadjusted |t| above 1.96.
- **Stage 5 pre-specified family.** It holds the four headline comparisons plus plain/mom/0.25 − `vw`.
- **The families are not the whole search.** Choices made in stages 3 and 4, and the choice between N = 100 and N = 200, are outside every family. A full correction would only raise the p-values.

#### Answer

- **No significant difference.** No rule is significantly better than cap weights after correction, in Sharpe ratio or six-factor alpha. No structure (hyperedge, pair, clique, cut) and no scenario model differs significantly from its control.
- **This is not equivalence.** Most stage 5 point estimates are positive: 28 of 31 series at N = 100 and 30 of 31 at N = 200 have a higher full-sample Sharpe ratio than `vw`. In stage 4 the count is 114 of 211. The largest differences are 0.20, 0.23 and 0.30, too small for this test to detect.
- **Factor exposure.** At N = 100, the six factors absorb most of the market-adjusted alpha of the rules without the overlay, through low beta, profitability, investment and momentum. The three overlay selections keep 1.7–2.6% of unexplained alpha (t 1.3–2.0), and the median N = 200 series keeps 1.58%. None is significant after correction.
- **Not measured.** The betting-against-beta factor (Frazzini–Pedersen) is published by AQR, not in the French library. Because the rules have low betas, adding it would probably lower their six-factor alphas further; this was not measured.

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

The stage 4 sweep runs three sweeps:

```text
target/release/hp sweep DATA OUT/n100.json 200101 202412 'only=["plain","hyper","pair","clique"]'
target/release/hp sweep DATA OUT/n100-cut.json 200101 202412 'only=["zls","aon"]'
target/release/hp sweep DATA OUT/n100-fhs.json 200101 202412 'only=["plain","hyper"]' 'scen="fhs"'
py -3.14 apps/hyperport/scripts/sweep.py OUT/n100.json OUT/n100-cut.json OUT/n100-fhs.json
```

Stage 5:

```text
py -3.14 apps/hyperport/scripts/ic.py DATA
target/release/hp sweep DATA OUT/s5-n100.json 200101 202412 'only=["plain","hyper"]' 'scores=["mom","msl"]'
target/release/hp sweep DATA OUT/s5-n200.json 200101 202412 n=200 k=40 m=6 'only=["plain","hyper"]' 'scores=["mom","msl"]'
py -3.14 apps/hyperport/scripts/headline.py OUT/s5-n100.json
py -3.14 apps/hyperport/scripts/headline.py OUT/s5-n200.json
```

Stage 6 needs `F-F_Research_Data_5_Factors_2x3.csv` and `F-F_Momentum_Factor.csv` from the Kenneth French Data Library, unzipped into `FF`:

```text
py -3.14 apps/hyperport/scripts/factor.py FF OUT/n100.json OUT/n100-cut.json OUT/n100-fhs.json
py -3.14 apps/hyperport/scripts/factor.py FF OUT/s5-n100.json
py -3.14 apps/hyperport/scripts/factor.py FF OUT/s5-n200.json
py -3.14 apps/hyperport/scripts/size.py
```

With the optional local SIC file, `py -3.14 apps/hyperport/scripts/coverage.py DATA` reproduces the overlap counts.

Append `n=50 k=10 m=2` or `n=200 k=40 m=6` to the properties and run commands for the other universes. Use distinct outputs. Only aggregate results belong in the repository.
