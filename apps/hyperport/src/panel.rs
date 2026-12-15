//! The CRSP extract, read from the Parquet files of `scripts/parquet.py`. Shell only; the core sees
//! `Panel`.
//!
//! Inputs, in directory DIR (column names as written by the script):
//!   daily.parquet    permno, date, shrcd, exchcd, prc, ret, shrout
//!   monthly.parquet  permno, date, dlret          (read for the delisting return only)
//!   tbill.parquet    date, rf                     (monthly, decimal)
//!
//! A daily row counts only for ordinary common shares (SHRCD 10, 11) on NYSE, AMEX or Nasdaq
//! (EXCHCD 1, 2, 3); other rows keep their date with a missing return and capitalisation. A blank
//! return is missing. A negative PRC is CRSP's bid-ask midpoint, so |PRC| is used; the
//! capitalisation is |PRC| × SHROUT in $1000s. The delisting return of a stock is the last one
//! recorded for it, with its month.

use arrow_array::cast::AsArray;
use arrow_array::types::{Date32Type, Float64Type, Int16Type, Int32Type};
use arrow_array::{Array, RecordBatch};
use parquet::arrow::ProjectionMask;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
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

/// yyyymmdd of a day count since 1970-01-01 (Hinnant's civil-from-days).
fn ymd(z: i32) -> u32 {
    let z = z as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y * 10_000 + m * 100 + d) as u32
}

/// The record batches of columns `cols` of file f.
fn batches(f: &Path, cols: &[&str]) -> Vec<RecordBatch> {
    let b = ParquetRecordBatchReaderBuilder::try_new(File::open(f).unwrap_or_else(|e| panic!("{}: {e}", f.display())))
        .expect("Parquet file");
    let m = ProjectionMask::columns(b.parquet_schema(), cols.iter().copied());
    b.with_projection(m).with_batch_size(1 << 16).build().expect("Parquet reader").map(|r| r.expect("batch")).collect()
}

fn f64s(b: &RecordBatch, c: &str) -> Vec<f64> {
    let a = b.column_by_name(c).unwrap_or_else(|| panic!("column {c} missing")).as_primitive::<Float64Type>();
    a.iter().map(|v| v.unwrap_or(f64::NAN)).collect()
}

fn i32s(b: &RecordBatch, c: &str) -> Vec<i32> {
    let a = b.column_by_name(c).unwrap_or_else(|| panic!("column {c} missing")).as_primitive::<Int32Type>();
    assert_eq!(a.null_count(), 0, "{c} has nulls");
    a.values().to_vec()
}

fn i16s(b: &RecordBatch, c: &str) -> Vec<i16> {
    let a = b.column_by_name(c).unwrap_or_else(|| panic!("column {c} missing")).as_primitive::<Int16Type>();
    a.iter().map(|v| v.unwrap_or(-1)).collect()
}

fn days(b: &RecordBatch, c: &str) -> Vec<u32> {
    let a = b.column_by_name(c).unwrap_or_else(|| panic!("column {c} missing")).as_primitive::<Date32Type>();
    assert_eq!(a.null_count(), 0, "{c} has nulls");
    a.values().iter().map(|&z| ymd(z)).collect()
}

/// Read the three files of the extract in directory `d`.
pub fn read(d: &Path) -> Panel {
    let mut rows: HashMap<u32, Rows> = HashMap::new();
    let mut cal = BTreeSet::new();
    for b in batches(&d.join("daily.parquet"), &["permno", "date", "shrcd", "exchcd", "prc", "ret", "shrout"]) {
        let (id, t, sh, ex) = (i32s(&b, "permno"), days(&b, "date"), i16s(&b, "shrcd"), i16s(&b, "exchcd"));
        let (prc, ret, so) = (f64s(&b, "prc"), f64s(&b, "ret"), f64s(&b, "shrout"));
        for j in 0..b.num_rows() {
            let (r, c) = if matches!(sh[j], 10 | 11) && matches!(ex[j], 1..=3) {
                let c = prc[j].abs() * so[j];
                (ret[j] as f32, if c > 0.0 { c as f32 } else { f32::NAN })
            } else {
                (f32::NAN, f32::NAN)
            };
            cal.insert(t[j]);
            rows.entry(id[j] as u32).or_default().push((t[j], r, c));
        }
    }
    let day: Vec<u32> = cal.into_iter().collect();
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
    // The file is sorted by (permno, date), so the last insert is the latest delisting return.
    let mut dl: HashMap<u32, (u32, f32)> = HashMap::new();
    for b in batches(&d.join("monthly.parquet"), &["permno", "date", "dlret"]) {
        let (id, t, v) = (i32s(&b, "permno"), days(&b, "date"), f64s(&b, "dlret"));
        for j in (0..b.num_rows()).filter(|&j| v[j].is_finite()) {
            dl.insert(id[j] as u32, (t[j] / 100, v[j] as f32));
        }
    }
    p.dl = p.id.iter().map(|k| dl.get(k).copied()).collect();
    for b in batches(&d.join("tbill.parquet"), &["date", "rf"]) {
        for (t, v) in days(&b, "date").into_iter().zip(f64s(&b, "rf")) {
            p.rf.insert(t / 100, v);
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!((ymd(0), ymd(10_957), ymd(11_016), ymd(-1)), (19700101, 20000101, 20000229, 19691231));
    }

    /// tests/data holds the Parquet files `scripts/parquet.py` writes from tests/data/csv.
    #[test]
    fn reads_and_filters_the_extract() {
        let p = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data"));
        assert_eq!(p.day, vec![20000103, 20000104, 20000105]);
        assert_eq!((p.id.clone(), p.s0.clone()), (vec![1, 2], vec![0, 1]));
        // Stock 1: no row on 01-04 (missing), a blank return on 01-05 (missing); cap 10 × 100.
        assert_eq!(p.r[0][0], 0.01);
        assert!(p.r[0][1].is_nan() && p.r[0][2].is_nan());
        assert_eq!(p.cap[0][0], 1000.0);
        // Stock 2: SHRCD 73 on 01-04 is filtered out.
        assert!(p.r[1][0].is_nan() && p.r[1][1] == 0.03);
        assert_eq!((p.dl[0], p.dl[1]), (None, Some((200001, -0.3))));
        assert_eq!(p.rf[&200001], 0.0041);
    }
}
