"""Size and power of the Romano-Wolf step-down of factor.py on simulated Sharpe differences.

Usage: py -3.14 apps/hyperport/scripts/size.py

K = 30 series and a benchmark share a common factor (correlation 0.6) with AR(1) 0.1 errors, T = 288 months,
monthly volatility 4% and annual Sharpe 0.5. Under the null every series - benchmark difference is zero. For
power, series 0 gets an extra annual Sharpe d. One-sided tests, block 6, B = 500, R = 300 replications per d.
Printed: the familywise rate of false rejections (series 1..K-1, all K under the null) and the share of
replications rejecting series 0, at the 5% level. Gaussian errors: heavy tails and volatility clustering are
not modelled.
"""

import math

import factor
import numpy as np

T, K, R = 288, 30, 300
factor.B = 500


def draw(rng, d):
    f = rng.standard_normal((T, 1))
    e = rng.standard_normal((T, K + 1))
    for t in range(1, T):
        e[t] += 0.1 * e[t - 1]
    x = 0.04 * (math.sqrt(0.6) * f + math.sqrt(0.4) * e) + 0.04 * 0.5 / math.sqrt(12)
    x[:, 1] += 0.04 * d / math.sqrt(12)
    return x[:, 1:], x[:, :1]


print("| Annual Sharpe difference d | False familywise rejection | Series 0 rejected |\n| ---: | ---: | ---: |")
for d in [0.0, 0.2, 0.3, 0.5, 0.87]:
    rng = np.random.default_rng(7)
    fw = hit = 0
    for _ in range(R):
        A, b = draw(rng, d)
        one = np.ones_like(A)
        _, p = factor.romano_wolf(lambda i, A=A, b=b, one=one: factor.sharpe(A[i], b[i], one), T, 6, False)
        fw += bool((p[1:] < 0.05).any()) if d else bool((p < 0.05).any())
        hit += bool(p[0] < 0.05)
    print(f"| {d:.2f} | {fw / R:.3f} | {hit / R:.3f} |")
