# Hyperport research direction

Status on 2026-12-15, after stage 6 (commit ac315b7). The [README](README.md) records the results. This file
records what comes next and why. Citations come from memory and have not yet been checked against the sources.

## Where the project stands

- **Best result.** The best honest net Sharpe ratio is about 0.65–0.7 over 2001–2024, against 0.51 for
  capitalisation weights (stage 5).
- **No significant difference.** After the Romano–Wolf correction, no rule is significantly better than `vw`, in
  Sharpe ratio or in six-factor alpha (stage 6).
- **Low power.** The test detects a Sharpe difference of 0.2–0.3, the size observed, only 3–9% of the time.
- **Factor exposure.** At N = 100, six-factor loadings absorb most of the market-adjusted alpha: low beta,
  profitability, investment and momentum.
- **The hypergraph so far.** Every hyperedge came from the same 252 daily returns the CVaR term already uses.
  Stages 3 and 4 found no case where the hypergraph beat its pairwise reduction. Hyperedges built from returns
  repackage the covariance; they add no information.
- **The ceiling.** The price signals in this CRSP extract cap the attainable gain at about 0.6–0.7 Sharpe
  (stage 5).

The conclusion: a better optimiser will not raise the Sharpe. Progress needs information the returns do not
contain, and the hypergraph is the natural carrier for it.

## Stage 7: hypergraphs from external structure

A hyperedge should encode a shared economic exposure that the return window may not show: a common supplier, a
downstream industry, a country or sanctions scope, a common owner, a product ecosystem. Its definition is free,
provided the data are dated and the structure is genuinely higher-order.

### Three mechanisms

1. **k-of-n cuts.** For a hyperedge e, the cut Σ_{i∈e} z_i ≤ k_e, with k_e ≥ 2 (for example, at most two of the
   six firms that rely on one supplier). Pairwise conflict constraints can only express "at most one of each
   pair", so with k ≥ 2 this cut is not graph-representable. It extends the stage 4 conformality argument from
   objectives to constraints.
2. **Hyperedge stress cuts by separation.** Each hyperedge defines a joint shock to all its members. Adding these
   scenarios to the Rockafellar–Uryasev CVaR model gives an exponentially large family of constraints. A
   separation routine adds them as cuts: find the hyperedge shock that the current portfolio violates most, add
   its row, re-solve. These cuts come from structure, not past returns, so they can protect against shocks the
   252-day window never saw.
3. **Lead–lag signals along hyperedges.** A stock's return can follow the lagged return of the other members of
   its hyperedges, which is new information. The pairwise forms are established: Menzly and Ozbas (2010),
   "Market segmentation and cross-predictability of returns", *JF* 65(4), at industry level; Cohen and Frazzini
   (2008), "Economic links and predictable returns", *JF* 63(4), for customers and suppliers.

### Data

| Source | Hyperedge | Access | Point-in-time |
| --- | --- | --- | --- |
| BEA input–output tables | the industries supplying a common downstream industry above an input share | free; `monthly_lin` has NAICS and SIC codes | yes: benchmark years 1997, 2002, 2007, 2012, 2017, used after their publication |
| Compustat customer segments | a firm and its major customers | WRDS | yes |
| Hoberg–Phillips text-based network industries | firms with similar 10-K product descriptions | free, keyed by GVKEY (needs the CRSP–Compustat link) | yes, yearly |
| SEC 13F holdings | firms held together by one institution (common ownership) | free | yes, quarterly |
| GDELT, Wikidata, published knowledge hypergraphs | country, sanctions or product scopes | free | **mostly no** |

**Look-ahead trap.** Wikidata and most published knowledge graphs are current snapshots. Using today's links to
form 2005 portfolios is look-ahead bias, and it alone can manufacture a result. Every hypergraph needs dated
edges, or a lag from the source's publication date.

### First test: BEA input–output (public data, available now)

1. **Build.** Build the supply-chain hypergraph from the BEA tables mapped to NAICS. Refresh it at each benchmark
   year, after its publication lag.
2. **Signal test.** Compute the IC of the hyperedge lead–lag signal against three controls: its clique-expansion
   version, industry momentum (IC ≈ 0 in stage 5) and the Menzly–Ozbas pairwise form. A hypergraph claim needs
   the hyperedge version to beat the clique version.
3. **Cut test.** Compare k-of-n supplier cuts and separated stress cuts against pairwise caps, using CVaR,
   drawdown and Sharpe. Measure the full sample and the supply-shock months: 2011 Tōhoku, the 2020–21 chip
   shortage, 2022 Russia. Apply the stage 6 Romano–Wolf correction and factor adjustment throughout.
4. **Necessity check.** Count how often the k-of-n cuts bind, and how often the pairwise reduction would have
   chosen the same portfolio.

**Prior.** Industry-level links are coarse, and industry momentum showed nothing in stage 5. Firm-level links
(Compustat customers, Hoberg–Phillips) carry the strongest documented effects, but they need WRDS. The BEA test
still comes first: it is free and dated, and it tests the cut mechanism itself. If the cuts fail even on genuine
economic structure, the mechanism is at fault, not the data.

## Stage 8: a factor risk model following the published USE4 methodology

The model follows Menchero, Orr and Wang (2011), "The Barra US Equity Model (USE4): methodology notes". It is not
MSCI's product and must not carry the Barra name.

- **Estimation.** Daily cross-sectional regressions weighted by the square root of market cap. Factor covariance
  from exponentially weighted estimates with Newey–West corrections, then the eigenfactor and volatility-regime
  adjustments. Specific risk shrunk toward the average of similar stocks.
- **Factors from current data.** Size and non-linear size, beta, momentum, residual volatility, liquidity
  (including bid–ask spreads), dividend yield (from DIVAMT), and industries from SIC/NAICS rather than GICS.
- **Not possible without Compustat.** Book-to-price, earnings yield, growth and leverage.
- **Hypergraph factors.** Stage 7 hyperedges enter as overlapping group factors alongside the industries.
- **Uses.** A structured covariance for the CVaR MILP, and attribution on our own universe in place of the French
  factors.
- **Validation.** Out-of-sample bias statistics (forecast against realised risk, near 1).

## Other open items

- **Statistics.**
  - Equivalence bounds for the null comparisons: Lakens (2017), "Equivalence tests", *Social Psychological and
    Personality Science* 8(4).
  - Costs other than 10 bps: Novy-Marx and Velikov (2016), "A taxonomy of anomalies and their trading costs",
    *RFS* 29(1).
  - The betting-against-beta factor (Frazzini and Pedersen 2014, *JFE* 111(1); AQR data library).
- **Runs.**
  - The 50- and 200-stock universes for stage 4.
  - `pair` and the dense `clique` months solved to optimality.
  - Co-exceedance triples that pass the stage 3 likelihood-ratio test, as a return-based check
    of higher-order structure.
- **New data (WRDS).**
  - Compustat fundamentals, with the CCM link table, link types LC and LU, and link dates. Reading:
    Novy-Marx (2013), *JFE* 108(1); Asness, Frazzini and Pedersen (2019), "Quality minus junk", *Review of
    Accounting Studies* 24(1).
  - I/B/E/S revisions, with the ICLINK table. Reading: Chan, Jegadeesh and Lakonishok (1996), "Momentum
    strategies", *JF* 51(5).
  - Short interest. Reading: Asquith, Pathak and Ritter (2005), *JFE* 78(2).
  - Signal libraries: Chen and Zimmermann (2022), *Critical Finance Review* 11(2), with code at
    openassetpricing.com. The JKP factors (Jensen, Kelly and Pedersen 2023, *JF* 78(5); jkpfactors.com) are public
    and need no stock-level data.
- **On the signals we have** (each worth a few hundredths of Sharpe at most):
  - Shrinkage of the signal combination: Kozak, Nagel and Santosh (2020), *JFE* 135(2).
  - Momentum crash control: Daniel and Moskowitz (2016), *JFE* 122(2).
  - Nonlinear covariance shrinkage: Ledoit and Wolf (2020), *Annals of Statistics* 48(5).
  - The volatility overlay checked against Cederburg et al. (2020), *JFE* 138(1).

## Resuming on another machine

The repository holds code and aggregate results only.

- **Data.** The CRSP files and every security-level output stay private, so copy them separately. Rebuild the
  Parquet data with `scripts/parquet.py`, as in the README's Run section.
- **Factors.** Stage 6 needs the two Kenneth French CSVs, which can be downloaded again.
- **Order.**
  1. Rebuild `hp` and rerun `scripts/factor.py` on one sweep, to confirm the stage 6 tables.
  2. Start stage 7, item 1: download the BEA input–output use tables, map them to NAICS, and date each benchmark
     year by its release.
