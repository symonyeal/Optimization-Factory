"""Convert the CRSP extract (four CSV files) to typed, sorted Parquet files.

USAGE: py -3.14 scripts/parquet.py SRC DST    (monthly_dataLin.csv is optional)

Every row and column is kept; only types change: a blank becomes NULL (the extract has no CRSP letter codes) and
dates become DATE. Files are sorted
by (permno, date) and compressed with zstd, so a query on one stock or one period reads little.

Read them with DuckDB, e.g.  duckdb -c "select * from 'DST/daily.parquet' where permno = 14593 limit 5"
"""

import sys
from pathlib import Path

import duckdb

SRC, DST = map(Path, sys.argv[1:3])
DST.mkdir(parents=True, exist_ok=True)


def csv(name):
    return f"read_csv('{(SRC / name).as_posix()}', all_varchar = true, header = true)"


def num(c):
    return f"try_cast({c} as double)"


QUERIES = {
    "daily": f"""
        select cast(cast(PERMNO as double) as integer) as permno, cast(DATE as date) as date,
               cast(cast(SHRCD as double) as smallint) as shrcd, cast(cast(EXCHCD as double) as smallint) as exchcd,
               cast(cast(ACPERM as double) as integer) as acperm, {num("PRC")} as prc, {num("VOL")} as vol,
               {num("RET")} as ret, {num("SHROUT")} as shrout
        from {csv("crsp_daily_returns.csv")} order by permno, date""",
    "monthly": f"""
        select cast(cast(PERMNO as double) as integer) as permno, cast(DATE as date) as date,
               cast(cast(SHRCD as double) as smallint) as shrcd, cast(cast(EXCHCD as double) as smallint) as exchcd,
               {num("PRC")} as prc, {num("RET")} as ret,
               {num("DLRET")} as dlret, cast(YEAR as smallint) as year
        from {csv("monthly_data.csv")} order by permno, date""",
    "tbill": f"""
        select strptime(DATE, '%m/%d/%Y')::date as date, {num("RF")} as rf
        from {csv("tbill.csv")} order by date""",
    # Truncated at Excel's 1,048,576 rows (PERMNO 10000-18337); kept for its names, SIC codes and index returns.
    "monthly_lin": f"""
        select * replace (cast(PERMNO as integer) as PERMNO, strptime(DATE, '%m/%d/%Y')::date as DATE)
        from read_csv('{(SRC / "monthly_dataLin.csv").as_posix()}', header = true, all_varchar = true)
        order by PERMNO, DATE""",
}

con = duckdb.connect()
for name, q in QUERIES.items():
    if name == "monthly_lin" and not (SRC / "monthly_dataLin.csv").exists():
        continue
    out = (DST / f"{name}.parquet").as_posix()
    con.execute(f"copy ({q}) to '{out}' (format parquet, compression zstd)")
    n, cols = con.execute(
        f"select count(*), (select count(*) from parquet_schema('{out}')) - 1 from '{out}'"
    ).fetchone()
    print(f"{name}: {n} rows, {cols} columns, {Path(out).stat().st_size / 2**20:.0f} MiB")
