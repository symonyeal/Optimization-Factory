//! Formation families for the Hyperport stage 3 protocol. Each edge e is a set of
//! column indices. A selection row limits its names to b. Tail rows limit weight.
//! dv is dollar volume, to is turnover. IndMom groups come from Chen and Zimmermann.
//! Only the T formation days enter the transformations below.

use crate::{
    Win,
    formation::{Cfg, History},
};
use std::collections::BTreeMap;

pub struct Family {
    pub name: &'static str,
    pub e: Vec<Vec<usize>>,
    pub cap: Option<usize>,
}

fn partition(labels: impl Iterator<Item = Option<usize>>) -> Vec<Vec<usize>> {
    let mut groups = BTreeMap::<usize, Vec<usize>>::new();
    for (i, k) in labels.enumerate() {
        if let Some(k) = k {
            groups.entry(k).or_default().push(i);
        }
    }
    groups.into_values().filter(|e| e.len() > 1).collect()
}

fn quintiles(v: &[f64]) -> Vec<Vec<usize>> {
    let mut o: Vec<_> = (0..v.len()).filter(|&i| v[i].is_finite()).collect();
    o.sort_by(|&i, &j| v[i].total_cmp(&v[j]));
    let mut q = vec![None; v.len()];
    for (k, &i) in o.iter().enumerate() {
        q[i] = Some(k * 5 / o.len());
    }
    partition(q.into_iter())
}

fn attention(to: &Win, max: usize) -> Vec<Vec<usize>> {
    let med: Vec<_> = (0..to.n)
        .map(|i| {
            let mut a = to.col(i);
            a.retain(|v| v.is_finite());
            a.sort_by(f64::total_cmp);
            let n = a.len();
            if n == 0 { f64::NAN } else { (a[(n - 1) / 2] + a[n / 2]) / 2.0 }
        })
        .collect();
    (0..to.t)
        .map(|t| (0..to.n).filter(|&i| to.at(t, i) > 3.0 * med[i]).collect::<Vec<_>>())
        .filter(|h| (3..=max).contains(&h.len()))
        .collect()
}

fn lag(x: &Win) -> Vec<Vec<usize>> {
    let normalized = |start| {
        (0..x.n)
            .map(|i| {
                let mut a: Vec<_> = (start..start + x.t - 1).map(|t| x.at(t, i)).collect();
                let m = a.iter().sum::<f64>() / a.len() as f64;
                let s = a.iter().map(|v| (v - m).powi(2)).sum::<f64>().sqrt();
                for v in &mut a {
                    *v = if s > 0.0 { (*v - m) / s } else { 0.0 };
                }
                a
            })
            .collect::<Vec<_>>()
    };
    let head = normalized(0);
    let mut e = vec![];
    for (j, y) in normalized(1).iter().enumerate() {
        let mut r: Vec<_> = head
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != j)
            .map(|(i, a)| (i, a.iter().zip(y).map(|(u, v)| u * v).sum::<f64>().abs()))
            .filter(|&(_, r)| r > 3.0 / (x.t as f64).sqrt())
            .collect();
        r.sort_by(|a, b| b.1.total_cmp(&a.1));
        if !r.is_empty() {
            e.push(r.iter().take(3).map(|x| x.0).chain([j]).collect());
        }
    }
    e
}

pub fn momentum(x: &Win) -> Vec<f64> {
    (0..x.n).map(|i| (0..x.t.saturating_sub(21)).map(|t| 1.0 + x.at(t, i)).product::<f64>() - 1.0).collect()
}

pub fn build(f: &History, c: &Cfg, mo: &[f64]) -> Vec<Family> {
    let x = &f.x;
    let mut ill = vec![];
    let mut vol = vec![];
    let mut turnover = vec![];
    for i in 0..x.n {
        let mean = |a: Vec<f64>| a.iter().sum::<f64>() / a.len() as f64;
        let m = mean(x.col(i));
        vol.push(mean(x.col(i).iter().map(|r| (r - m).powi(2)).collect()).sqrt());
        ill.push(mean((0..x.t).filter(|&t| f.dv.at(t, i) > 0.0).map(|t| x.at(t, i).abs() / f.dv.at(t, i)).collect()));
        turnover.push(mean(f.to.col(i).into_iter().filter(|v| v.is_finite()).collect()));
    }
    let b = Some((3 * c.k).div_ceil(10));
    let mut families = vec![
        Family { name: "cluster", e: partition(f.cl.iter().copied().map(Some)), cap: Some(c.m) },
        Family { name: "tail", e: f.e.clone(), cap: None },
        Family { name: "size", e: quintiles(&f.vw), cap: b },
        Family { name: "amihud", e: quintiles(&ill), cap: b },
        Family { name: "volatility", e: quintiles(&vol), cap: b },
        Family { name: "momentum", e: quintiles(mo), cap: b },
        Family { name: "turnover", e: quintiles(&turnover), cap: b },
        Family { name: "attention", e: attention(&f.to, (c.s * x.n as f64) as usize), cap: Some(2) },
        Family { name: "lead-lag", e: lag(x), cap: Some(2) },
    ];
    if !f.industry.is_empty() {
        families.push(Family { name: "industry", e: partition(f.industry.iter().copied()), cap: Some(c.m) });
    }
    for g in &mut families {
        for h in &mut g.e {
            h.sort_unstable();
        }
        if matches!(g.name, "attention" | "lead-lag") {
            g.e.sort();
            g.e.dedup();
        }
    }
    families
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Missing is no group.
    #[test]
    fn missing_group() {
        assert_eq!(partition([None, Some(1), None, Some(1), Some(2)].into_iter()), [vec![1, 3]]);
        assert_eq!(quintiles(&[1.0; 10]).len(), 5);
    }
    /// Spikes are strict and market days drop.
    #[test]
    fn strict_spikes() {
        let to =
            Win { t: 5, n: 4, x: vec![4., 4., 4., 3., 4., 4., 4., 4., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1.] };
        assert_eq!(attention(&to, 3), [vec![0, 1, 2]]);
    }
}
