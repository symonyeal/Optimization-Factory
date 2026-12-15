"""Validate lagged IndMom groups on the available SIC overlap. Run with DATA as argument.

Use the same screen as bt::form for the three fixed universes. Rank at formation,
join the previous month by security, then compare unordered pairs within date.
"""

import os
import sys

import duckdb

os.chdir(sys.argv[1])
duckdb.sql("""
    set threads=4;
    set memory_limit='4GB';
    create temp table u as
    with days as (select distinct date from 'daily.parquet'),
    cal as (
        select date, row_number() over(order by date) d, lead(date) over(order by date) nxt from days
    ), r as (
        select permno, date, d, nxt,
            if(shrcd in (10,11) and exchcd in (1,2,3), (abs(prc)*shrout)::float, null) cap,
            count(*) filter(where shrcd in (10,11) and exchcd in (1,2,3) and isfinite(ret))
                over(partition by permno order by d range between 251 preceding and current row) n,
            min(d) over(partition by permno) d0
        from 'daily.parquet' join cal using(date)
    ), a as (
        select permno,date,year(date)*100+month(date) ym,
               row_number() over(partition by date order by cap desc,permno) j
        from r where n>=227 and d-d0>=251 and cap>0 and isfinite(cap) and month(date)!=month(nxt)
            and date between '2000-12-01' and '2024-11-30'
        qualify j<=200
    ), codes as (
        select permno,date,if(count(distinct siccd)=1,min(siccd),null) siccd
        from 'monthly_lin.parquet' group by permno,date
    )
    select a.*, g.grp, try_cast(l.siccd as int)//100 sic
    from a left join 'industry.parquet' g on a.permno=g.permno and g.ym=a.ym-if(a.ym%100=1,89,1)
    left join codes l on a.permno=l.permno and l.date=a.date
""")
print("n observations months matched usable pairs inferred local both")
for k in (50, 100, 200):
    coverage = duckdb.sql(f"""
        select count(*),count(distinct date),count(grp),count(*) filter(where sic between 1 and 98)
        from u where j<={k}
    """).fetchone()
    pairs = duckdb.sql(f"""
        with b as (select * from u where j<={k} and sic between 1 and 98 and grp is not null)
        select count(*),count(*) filter(where l.grp=r.grp),count(*) filter(where l.sic=r.sic),
               count(*) filter(where l.grp=r.grp and l.sic=r.sic)
        from b l join b r on l.ym=r.ym and l.permno<r.permno
    """).fetchone()
    print(k, *coverage, *pairs)
