"""Build the optional industry groups. Run py -3.14 scripts/industry.py DIR.

Chen and Zimmermann (2022), Open Source Asset Pricing, IndMom.py. Equal finite signals
within a month proxy for common two-digit SIC membership. Group IDs have no meaning
across months. The projection is remote and sends no local observations.
"""

import sys
from pathlib import Path

import duckdb

rev = "ad1dfba5a6d80c4ce53ce6b8127f5a949dda1e40"
url = f"https://huggingface.co/datasets/OpenSourceAP/CrossSection/resolve/{rev}/Firm%20Level%20Characteristics/Predictors.parquet"
out = Path(sys.argv[1]) / "industry.parquet"
rows = duckdb.sql(f"""
    select permno::int as permno, yyyymm::int as ym,
           dense_rank() over (partition by yyyymm order by IndMom)::int as grp
    from '{url}' where yyyymm between 200001 and 202412 and isfinite(IndMom)
    order by ym, permno
""")
rows.write_parquet(str(out), compression="zstd")
print(duckdb.read_parquet(str(out)).aggregate("count(*), min(ym), max(ym)").fetchone())
