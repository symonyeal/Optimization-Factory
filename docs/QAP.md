# Quadratic assignment and portfolio risk

Use [discrete::qap](../crates/discrete/src/qap.rs) when every facility must take exactly one distinct location
and the cost of a placement depends on other placements. Use [portfolio](../apps/portfolio/README.md)
when the decisions are weights. A matrix of pairwise costs appears in both problems. Their feasible sets
determine which bounds and optimality checks are valid.

## Run the integer solver

[QAP Frontier](https://qapfrontier.org/) illustrates the search on `nug12`. The factory accepts the
[QAPLIB](https://qaplib.mgi.polymtl.ca/) text format for pure quadratic assignment. Supply an order
from 1 to 256 followed by exactly two square row-major matrices of signed 32-bit integers. Whitespace
separates entries. The first matrix indexes facilities, the second locations. The CLI prints one-based
locations in facility order. The Rust API uses zero-based indices.

From the checkout root, substitute a local path to [nug12](https://raw.githubusercontent.com/0816keisuke/qaplib/9045465b65c25230d3235f81aced5cb090a03c62/instance/nug12/nug12.txt)
or [chr12a](https://raw.githubusercontent.com/0816keisuke/qaplib/9045465b65c25230d3235f81aced5cb090a03c62/instance/chr12a/chr12a.txt).

```sh
cargo +1.99.1 test --release --locked -p discrete qap::
cargo +1.99.1 run --release --locked -p discrete --example qap -- nug12.dat
cargo +1.99.1 run --release --locked -p discrete --example qap -- nug12.dat --exact
```

The default run returns a lower bound and a feasible permutation. A positive gap leaves optimality open.
Use `--exact` only on small cases. It searches to completion without a timeout or checkpoint and can take
factorial time. Set `RAYON_NUM_THREADS=1` for serial measurement. The [driver](../crates/discrete/examples/qap.rs)
times the computation after parsing and thread initialization and checks the witness before printing it.
For MIPLIB's linearized `qap10` MPS use the [MIP runner](AGENTIC-MIP.md). The matrix reader has no
linear side constraints or constant offset.

## What the factory proves

For a permutation p, minimize the ordered sum

```text
z(p) = Σᵢ Σⱼ Aᵢⱼ Bₚ₍ᵢ₎ₚ₍ⱼ₎.
```

Include the diagonal and both directions even when the matrices happen to be symmetric. In Rust,
`Qap::new(n, &a, &b)?` borrows the matrices. Call `root()` for the relaxation or `solve()` for search.
The returned `Assignment` has `lower`, `cost`, `p` and `nodes`. A completed search returns one optimum.
`cost(&p)` requires a bijection. Products widen to i128 before multiplication. At most 65,536 products
of magnitude at most 2⁶² contribute to a cost. The diagnostic node count saturates at u128::MAX.

### From a prefix to a lower bound

Let F be the fixed facilities, R the remaining facilities and S the free locations. Add the fixed-fixed
cost once. For each i in R and u in S form the assignment cost

```text
Cᵢᵤ = Aᵢᵢ Bᵤᵤ + Σⱼ∈F (Aᵢⱼ Bᵤₚ₍ⱼ₎ + Aⱼᵢ Bₚ₍ⱼ₎ᵤ)
    + dot(sort↑(Aᵢ,R∖{i}), sort↓(Bᵤ,S∖{u})).
```

The last term lets each row choose its own cheapest matching of the other entries. Opposite sorting
minimizes that dot product by rearrangement, including for signed values. Every completion induces
a feasible linear assignment whose relaxed cost is no greater than its true cost. Solving this
assignment by the Hungarian algorithm gives the [Gilmore–Lawler lower bound](https://nathanbrixius.com/blog/quadratic-assignment-problems-bounds).
Re-evaluating its permutation on A and B gives the upper bound. These two numbers usually differ.

### Which children can be omitted

Let L include the fixed cost and the assignment optimum. Hungarian dual prices u and v satisfy
uᵢ + vⱼ ≤ Cᵢⱼ. Any completion using cell (i,j) must pay at least L + Cᵢⱼ − uᵢ − vⱼ because
every other reduced cost in its assignment is nonnegative. Skip the child when this reaches the
incumbent. Index the reduced costs in the same order as the reordered free locations. A price from
one relaxation may only augment its own bound. Combine independent valid bounds by maximum.

The factory splits the first facility's possible locations across Rayon workers. Each shard starts with
the same root witness and keeps its own incumbent. Below that first split it branches in facility order
and tests the child bounds before recursion. It merges equal-cost shard results by permutation order.
The tests enumerate all descendants of every prefix for one signed directed instance at each order
1 through 7, checking both the parent bound and the individual child estimates. A separate six-facility
test uses the two complete bipartite graphs in [Brixius §4.2](https://arxiv.org/html/2612.09820v1).
If t members of the first group land in the first half, the cost is 2(t² + (3−t)²), minimized at 10.

## Two QAPLIB checks, 2026-12-15

Rust 1.99.1 release on Windows 11, Core i5-1335U, 10 cores, 12 Rayon threads for exact search and
one thread for the root. Inputs came from the pinned mirror above. No known incumbent was supplied.
The website's browser demonstration starts `nug12` at 580. Here the initial witness costs 850.
Node counts include the root and count calls to the relaxation. Children skipped by prices cost no
additional relaxation. The first measurement preceded the reduced-cost change on the same machine.

| Case | Root lower | Root witness | Nodes before | Nodes with child bounds | Final lower = cost | QAPLIB optimum |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| nug12 | 493 | 850 | 93,092 | 55,782 | 578 | 578 |
| chr12a | 7,245 | 44,232 | 4,580 | 1,346 | 9,552 | 9,552 |

Repeating the final search with one Rayon thread returned the same two permutations and node counts.
Both permutations were also checked independently by evaluating trace(Aᵀ B[p,p]) in NumPy.
This checks feasibility and cost. The lower bound depends on the search and its pruning logic.
Two selected instances give no estimate of general runtime improvement.

```text
nug12   2 10 6 5 1 11 8 4 3 9 7 12
chr12a  7 5 12 2 1 3 9 11 10 6 8 4

SHA-256
968bc950f443c56f2ee698c56c7424eae114e5c1c5493f3629e67a978732d305  nug12.dat
2dfb8b92a112150f9ad543e7839011fe7edb776f5bee0e341c7ce7c2facfb39b  chr12a.dat
```

## What changes at QAP Frontier scale

The [project release](https://qapfrontier.org/) credits Fujii and colleagues with the earlier
`tho40` proof. It treats the new run as a confirmation and identifies `wil50`, `tai50b` and
`tai60b` as the three new proofs. The older wording of [the v1 search paper](https://arxiv.org/html/2612.09816v1)
groups all four together. Its 82.8-second `nug30` run started with the optimum 6,124 on eight M2 Pro
workers. Finding a solution and proving a supplied incumbent optimal are different experiments.

The factory implements the inexpensive assignment baseline and the paired bound/price principle.
The following are research directions from the two papers. The factory has no DNN+ implementation.

1. **Screen cheaply.** The cognac solver uses a quadratic programming bound (QPB) with Frank–Wolfe
   iterations, then a doubly nonnegative relaxation (DNN) and selectively DNN+ near the cutoff.
   Measure how often the next stage closes a node and its incremental CPU cost by depth.
2. **Lift binary events.** In the [bound paper](https://arxiv.org/html/2612.09820v1), the lifted
   matrix is positive semidefinite and entrywise nonnegative. A facility's assignment into a region
   is binary. Regional triangle inequalities link triples of these events. Test the six-facility
   example first. Plain DNN gives 9 there and one regional triple raises the bound to 10.
3. **Certify before pruning.** An intermediate ADMM objective can exceed the optimum. Reconstruct
   a dual bound with the cut multipliers, bound residual positive eigenvalues on the projected face,
   solve the two-level assignment bound and account for floating-point error. Stop on the certified
   value. The authors describe numerical safeguards and extensive checks, without a formal interval proof.
4. **Choose branches by family.** Compare the current fixed order against limited lookahead,
   marginal concentration and covariance-based rules on held-out grid and clustered families.
   A better rule for one family may regress on the other.
5. **Make work recoverable.** candor groups siblings, stores their common parent state once and
   replays completed work after interruption. A distributed extension would need unique work IDs,
   duplicate-safe merges, re-evaluated incumbents and an audit of every outstanding subtree.
   Report CPU time and wall time separately. A narrow tree can leave most paid workers idle.

## Portfolio interpretation

### Continuous weights

[RiskHub's worked example](https://riskhub.org/blogs/quadratic-programming-in-portfolio-construction)
maximizes μᵀw − γ wᵀΣw/2 with budget 1 and box constraints. For positive semidefinite Σ and
γ > 0 the KKT conditions suffice. Check the budget and bounds, then g = μ − γΣw.
Free coordinates have gᵢ = ν, lower-bound coordinates have gᵢ ≤ ν and capped ones have gᵢ ≥ ν
for distinct floors and caps. Multipliers vanish off their bounds. With additional active rows,
include their prices in stationarity. Test a shadow price by relaxing one cap a small amount and
re-solving. Its slope need not predict removal of the cap. Changing return units also rescales γ.

[The factory's F1 model](../apps/portfolio/src/mv.rs) minimizes λ wᵀΣw − (1−λ) μᵀw.
For the same feasible set, units and λ < 1, dividing by 1−λ gives γ = 2λ/(1−λ).
RiskHub's illustrative γ = 3 corresponds to λ = 0.6. At λ = 1 the factory minimizes variance.
The current continuous frontier checker includes a target-return equality. The simple budget-only
test above does not account for that extra multiplier.

[Brenndoerfer's five-asset example](https://mbrenndoerfer.com/writing/quadratic-programming-portfolio-optimization/example)
derives the equality-constrained minimum-variance weights by solving Σx = 1 and normalizing x.
That derivation assumes invertibility. The printed cash row and column are zero. The matrix is singular,
and with the stated long-only budget and no return target, all cash attains zero variance.
Even for invertible positive definite Σ, check the normalized solution against the bounds.
Negative weights require a constrained solve under a long-only policy. Convexity alone allows ties.

### Discrete selections and non-trading data

The [sparse portfolio model](../apps/portfolio/src/mv.rs) links weights to binary selections.
Its perspective formulation tightens a relaxation using wᵢ² ≤ tᵢ zᵢ. A continuous KKT check on a fixed
support cannot certify that the support is globally best. Keep the incumbent, global dual bound and gap.
The [MINLPLib adapter](../apps/portfolio/src/ml.rs) already checks selected portfolio instances.

For [Hyperport](../apps/hyperport/ROADMAP.md), distinguish a selection zᵢ from the count of selected
issuers in an external group. The count may exceed one. To use a binary event for group exposure,
introduce yₑ with yₑ ≥ zᵢ for every i in e and yₑ ≤ Σᵢ∈ₑ zᵢ. Only then do triangle rules for binary
events apply to lifted pair products. Before adding a lift, establish that group interactions occur
in the objective or constraints and compare against the existing direct group caps.

For a separate convex risk experiment, use an as-of issuer-by-group exposure matrix H from dated
non-trading data and a positive semidefinite group risk matrix F. The added risk wᵀHFHᵀw is convex
because it equals (Hᵀw)ᵀF(Hᵀw). It is still pairwise in issuer weights. Compare it against full
group restrictions, a matched pairwise control and no external data on the same holdout dates.
Record net Sharpe, turnover, drawdown and uncertainty independently of proof time and optimality gap.
No external issuer data or new return series enters the QAP experiment.
