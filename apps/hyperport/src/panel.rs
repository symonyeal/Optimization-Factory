//! The CRSP extract: reading, filtering and a binary cache. Shell only; the core sees `Panel`.
//!
//! Inputs (column names as in the extract):
//!   daily   PERMNO, DATE (yyyy-mm-dd), SHRCD, EXCHCD, ACPERM, PRC, VOL, RET, SHROUT
//!   monthly PERMNO, DATE, SHRCD, EXCHCD, PRC, RET, DLRET, YEAR   (read for DLRET only)
//!   tbill   DATE (m/d/yyyy), RF (monthly, decimal)
//!
//! A daily row counts only for ordinary common shares (SHRCD 10, 11) on NYSE, AMEX or Nasdaq
//! (EXCHCD 1, 2, 3); other rows keep their date with a missing return and capitalisation. RET codes
//! (B, C) and blanks are missing. A negative PRC is CRSP's bid-ask midpoint, so |PRC| is used; the
//! capitalisation is |PRC| × SHROUT in $1000s.

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

/// One stock's daily rows: (yyyymmdd, return, capitalisation).
type Rows = Vec<(u32, f32, f32)>;

/// Stocks k on the trading-day calendar `day`. Stock k's series starts at day s0[k]; r[k][j] and
/// cap[k][j] belong to day s0[k] + j and are NaN when missing. `dl[k]` is the delisting return and
/// its month (yyyymm); `rf` maps yyyymm to the monthly T-bill return.
pub struct Panel {
    pub day: Vec<u32>,
    pub id: Vec<u32>,
    pub s0: Vec<usize>,
    pub r: Vec<Vec<f32>>,
    pub cap: Vec<Vec<f32>>,
    pub dl: Vec<Option<(u32, f32)>>,
    pub rf: HashMap<u32, f64>,
}

impl Panel {
    /// The series of stock k ends before the calendar does.
    pub fn end(&self, k: usize) -> usize {
        self.s0[k] + self.r[k].len()
    }
}

/// The positions of columns k in header h.
fn cols<const N: usize>(h: &csv::StringRecord, k: [&str; N]) -> [usize; N] {
    k.map(|k| h.iter().position(|c| c == k).unwrap_or_else(|| panic!("column {k} missing")))
}

fn field(r: &csv::ByteRecord, i: usize) -> &str {
    std::str::from_utf8(&r[i]).unwrap_or("")
}

fn num(s: &str) -> f64 {
    s.trim().parse().unwrap_or(f64::NAN)
}

/// yyyymmdd from "yyyy-mm-dd" or "m/d/yyyy".
fn date(s: &str) -> u32 {
    let p: Vec<u32> = s.split(['-', '/']).map(|x| x.parse().unwrap_or(0)).collect();
    if s.contains('-') { p[0] * 10000 + p[1] * 100 + p[2] } else { p[2] * 10000 + p[0] * 100 + p[1] }
}

/// Read the three files of the extract in directory `d`.
pub fn read(d: &Path) -> Panel {
    let mut rd = csv::Reader::from_reader(BufReader::with_capacity(
        1 << 22,
        File::open(d.join("crsp_daily_returns.csv")).expect("daily file"),
    ));
    let [ip, it, is, ie, ic, ir, io] =
        cols(rd.headers().expect("header"), ["PERMNO", "DATE", "SHRCD", "EXCHCD", "PRC", "RET", "SHROUT"]);
    let mut rows: HashMap<u32, Rows> = HashMap::new();
    let mut days = BTreeSet::new();
    let mut b = csv::ByteRecord::new();
    while rd.read_byte_record(&mut b).expect("daily row") {
        let id = num(field(&b, ip)) as u32;
        let t = date(field(&b, it));
        let ok = matches!(num(field(&b, is)) as i32, 10 | 11) && matches!(num(field(&b, ie)) as i32, 1..=3);
        let (r, c) = if ok {
            let c = num(field(&b, ic)).abs() * num(field(&b, io));
            (num(field(&b, ir)) as f32, if c > 0.0 { c as f32 } else { f32::NAN })
        } else {
            (f32::NAN, f32::NAN)
        };
        days.insert(t);
        rows.entry(id).or_default().push((t, r, c));
    }
    let day: Vec<u32> = days.into_iter().collect();
    let ix: HashMap<u32, usize> = day.iter().enumerate().map(|(i, &t)| (t, i)).collect();
    let mut p = Panel { day, id: vec![], s0: vec![], r: vec![], cap: vec![], dl: vec![], rf: HashMap::new() };
    let mut rows: Vec<(u32, Rows)> = rows.into_iter().collect();
    rows.sort_by_key(|x| x.0);
    for (id, mut v) in rows {
        v.sort_by_key(|x| x.0);
        let a = ix[&v[0].0];
        let e = ix[&v.last().unwrap().0];
        let mut r = vec![f32::NAN; e - a + 1];
        let mut c = vec![f32::NAN; e - a + 1];
        for (t, x, y) in v {
            r[ix[&t] - a] = x;
            c[ix[&t] - a] = y;
        }
        p.id.push(id);
        p.s0.push(a);
        p.r.push(r);
        p.cap.push(c);
    }
    let mut dl: HashMap<u32, (u32, f32)> = HashMap::new();
    let mut rd = csv::Reader::from_reader(BufReader::with_capacity(
        1 << 22,
        File::open(d.join("monthly_data.csv")).expect("monthly file"),
    ));
    let [ip, it, id] = cols(rd.headers().expect("header"), ["PERMNO", "DATE", "DLRET"]);
    while rd.read_byte_record(&mut b).expect("monthly row") {
        let v = num(field(&b, id));
        if v.is_finite() {
            dl.insert(num(field(&b, ip)) as u32, (date(field(&b, it)) / 100, v as f32));
        }
    }
    p.dl = p.id.iter().map(|k| dl.get(k).copied()).collect();
    let mut rd = csv::Reader::from_reader(File::open(d.join("tbill.csv")).expect("tbill file"));
    for r in rd.records() {
        let r = r.expect("tbill row");
        p.rf.insert(date(&r[0]) / 100, num(&r[1]));
    }
    p
}

const MAGIC: &[u8; 4] = b"HPC1";

fn put(o: &mut impl Write, v: &[u8]) {
    o.write_all(&(v.len() as u64).to_le_bytes()).unwrap();
    o.write_all(v).unwrap();
}

fn get(i: &mut impl Read) -> Vec<u8> {
    let mut n = [0u8; 8];
    i.read_exact(&mut n).expect("cache truncated");
    let mut v = vec![0u8; u64::from_le_bytes(n) as usize];
    i.read_exact(&mut v).expect("cache truncated");
    v
}

fn u32s(v: impl IntoIterator<Item = u32>) -> Vec<u8> {
    v.into_iter().flat_map(u32::to_le_bytes).collect()
}

fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn de<const N: usize, T>(b: &[u8], f: fn([u8; N]) -> T) -> Vec<T> {
    b.as_chunks::<N>().0.iter().map(|&c| f(c)).collect()
}

/// Write the cache: calendar, ids, starts, delistings, rf, then each stock's r and cap.
pub fn save(p: &Panel, f: &Path) {
    let mut o = BufWriter::new(File::create(f).expect("cache file"));
    o.write_all(MAGIC).unwrap();
    put(&mut o, &u32s(p.day.iter().copied()));
    put(&mut o, &u32s(p.id.iter().copied()));
    put(&mut o, &u32s(p.s0.iter().map(|&s| s as u32)));
    put(&mut o, &u32s(p.dl.iter().flat_map(|d| d.map_or([0, f32::NAN.to_bits()], |(m, v)| [m, v.to_bits()]))));
    let mut rf: Vec<(u32, f64)> = p.rf.iter().map(|(&m, &v)| (m, v)).collect();
    rf.sort_by_key(|x| x.0);
    put(
        &mut o,
        &rf.iter()
            .flat_map(|&(m, v)| [m.to_le_bytes().to_vec(), v.to_le_bytes().to_vec()].concat())
            .collect::<Vec<_>>(),
    );
    for k in 0..p.id.len() {
        put(&mut o, &f32s(&p.r[k]));
        put(&mut o, &f32s(&p.cap[k]));
    }
}

pub fn load(f: &Path) -> Panel {
    let mut i = BufReader::with_capacity(1 << 22, File::open(f).expect("cache file"));
    let mut m = [0u8; 4];
    i.read_exact(&mut m).expect("cache truncated");
    assert_eq!(&m, MAGIC, "not an hp cache");
    let day = de(&get(&mut i), u32::from_le_bytes);
    let id = de(&get(&mut i), u32::from_le_bytes);
    let s0 = de(&get(&mut i), u32::from_le_bytes).into_iter().map(|s| s as usize).collect();
    let dl = de(&get(&mut i), u32::from_le_bytes)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| if c[0] == 0 { None } else { Some((c[0], f32::from_bits(c[1]))) })
        .collect();
    let rf = get(&mut i)
        .as_chunks::<12>()
        .0
        .iter()
        .map(|c| (u32::from_le_bytes(c[..4].try_into().unwrap()), f64::from_le_bytes(c[4..].try_into().unwrap())))
        .collect();
    let (mut r, mut cap) = (vec![], vec![]);
    for _ in 0..id.len() {
        r.push(de(&get(&mut i), f32::from_le_bytes));
        cap.push(de(&get(&mut i), f32::from_le_bytes));
    }
    Panel { day, id, s0, r, cap, dl, rf }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_filters_and_round_trips_the_cache() {
        let d = std::env::temp_dir().join(format!("hp-panel-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("crsp_daily_returns.csv"),
            "PERMNO,DATE,SHRCD,EXCHCD,ACPERM,PRC,VOL,RET,SHROUT\n\
             1,2000-01-03,11,1,,-10.0,5,0.01,100\n1,2000-01-05,11,1,,11.0,5,C,100\n\
             2,2000-01-04,73,3,,5.0,5,0.02,10\n2,2000-01-05,11,3,,5.0,5,0.03,10\n",
        )
        .unwrap();
        std::fs::write(d.join("monthly_data.csv"), "PERMNO,DATE,SHRCD,EXCHCD,PRC,RET,DLRET,YEAR\n2.0,2000-01-31,11.0,3.0,5.0,0.1,-0.3,2000\n1.0,2000-01-31,11.0,1.0,5.0,0.1,,2000\n").unwrap();
        std::fs::write(d.join("tbill.csv"), "DATE,RF\n1/31/2000,0.0041\n").unwrap();
        let p = read(&d);
        assert_eq!(p.day, vec![20000103, 20000104, 20000105]);
        assert_eq!((p.id.clone(), p.s0.clone()), (vec![1, 2], vec![0, 1]));
        // Stock 1: no row on 01-04 (missing), RET code C on 01-05 (missing); cap 10 × 100.
        assert_eq!(p.r[0][0], 0.01);
        assert!(p.r[0][1].is_nan() && p.r[0][2].is_nan());
        assert_eq!(p.cap[0][0], 1000.0);
        // Stock 2: SHRCD 73 on 01-04 is filtered out.
        assert!(p.r[1][0].is_nan() && p.r[1][1] == 0.03);
        assert_eq!((p.dl[0], p.dl[1]), (None, Some((200001, -0.3))));
        assert_eq!(p.rf[&200001], 0.0041);
        let f = d.join("c.bin");
        save(&p, &f);
        let q = load(&f);
        assert_eq!((q.day, q.id, q.s0, q.dl, q.rf), (p.day, p.id, p.s0, p.dl, p.rf));
        assert_eq!(q.cap[0][0], 1000.0);
        assert!(q.r[0][1].is_nan());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
