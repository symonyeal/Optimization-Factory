//! Root propagation for signed cardinality rows. See docs/AGENTIC-MIP.md.
use crate::Model;

/// Counts exclude columns fixed on input. A trial assumes one value of one binary.
#[derive(Debug, Default)]
pub struct Probe {
    pub rows: usize,
    pub trials: usize,
    pub fixed: usize,
    pub conflict: bool,
}

impl Model {
    /// Tighten binary bounds in place. On contradiction leave the model intact.
    /// Models with nonlinear or indicator rows stay as they are.
    /// A zero trial budget still runs ordinary propagation to closure.
    pub fn probe(&mut self, budget: usize) -> Probe {
        let mut stats = Probe::default();
        if !self.qa.is_empty() || !self.ea.is_empty() || !self.when.is_empty() {
            return stats;
        }
        let mut state = State { m: self, rows: vec![Vec::new(); self.n()], x: vec![None; self.n()], trail: Vec::new() };
        let mut queue = Vec::new();
        for i in 0..self.m() {
            let r = self.p[i] as usize..self.p[i + 1] as usize;
            if r.is_empty()
                || !self.a[r].iter().all(|a| a.abs() == 1.0)
                || !self.cols(i).all(|j| {
                    self.int[j]
                        && matches!(self.l[j], 0.0 | 1.0)
                        && matches!(self.u[j], 0.0 | 1.0)
                        && self.l[j] <= self.u[j]
                })
                || [self.lo[i], self.hi[i]].iter().any(|v| !v.is_infinite() && v.fract() != 0.0)
            {
                continue;
            }
            stats.rows += 1;
            queue.push(i);
            for j in self.cols(i) {
                state.rows[j].push(i);
                if self.l[j] == self.u[j] {
                    state.x[j] = Some(self.l[j] == 1.0);
                }
            }
        }
        stats.conflict = !state.close(queue);
        for j in 0..self.n() {
            if stats.conflict || stats.trials == budget {
                break;
            }
            if state.x[j].is_some() || state.rows[j].len() < 2 {
                continue;
            }
            for value in [true, false] {
                if stats.trials == budget {
                    break;
                }
                stats.trials += 1;
                let mark = state.trail.len();
                state.x[j] = Some(value);
                let ok = state.close(state.rows[j].clone());
                for k in state.trail.drain(mark..) {
                    state.x[k] = None;
                }
                state.x[j] = None;
                if !ok {
                    state.x[j] = Some(!value);
                    state.trail.push(j);
                    stats.conflict = !state.close(state.rows[j].clone());
                    break;
                }
            }
        }
        if !stats.conflict {
            stats.fixed = state.trail.len();
            let State { x, trail, .. } = state;
            for j in trail {
                let v = f64::from(x[j].unwrap());
                self.l[j] = v;
                self.u[j] = v;
            }
        }
        stats
    }
}

struct State<'a> {
    m: &'a Model,
    rows: Vec<Vec<usize>>,
    x: Vec<Option<bool>>,
    trail: Vec<usize>,
}

impl State<'_> {
    /// [a,b] is the exact range of the signed sum under the current assignment.
    fn close(&mut self, mut queue: Vec<usize>) -> bool {
        let m = self.m;
        while let Some(i) = queue.pop() {
            let r = m.p[i] as usize..m.p[i + 1] as usize;
            let (mut a, mut b) = (0.0, 0.0);
            for k in r.clone() {
                let c = m.a[k];
                match self.x[m.j[k] as usize] {
                    Some(v) => {
                        a += c * f64::from(v);
                        b += c * f64::from(v);
                    }
                    None => {
                        a += c.min(0.0);
                        b += c.max(0.0);
                    }
                }
            }
            if a > m.hi[i] || b < m.lo[i] {
                return false;
            }
            if a == b || (a != m.hi[i] && b != m.lo[i]) {
                continue;
            }
            for k in r {
                let j = m.j[k] as usize;
                if self.x[j].is_none() {
                    self.x[j] = Some((b == m.lo[i]) == (m.a[k] > 0.0));
                    self.trail.push(j);
                    queue.extend(self.rows[j].iter().copied().filter(|&h| h != i));
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implication() {
        let mut m = Model::new(true);
        let (x, y, z) = (m.bin(3.0), m.bin(1.0), m.bin(1.0));
        m.le([(x, 1.0), (y, -1.0)], 0.0);
        m.le([(x, 1.0), (z, -1.0)], 0.0);
        m.le([(y, 1.0), (z, 1.0)], 1.0);
        assert_eq!(m.probe(0).fixed, 0);
        let p = m.probe(1);
        assert_eq!((p.rows, p.fixed, p.trials, m.u[x]), (3, 1, 1, 0.0));
        assert_eq!(m.u[y], 1.0);
        assert_eq!(m.l[z], 0.0);
        assert_eq!(m.solve().obj, 1.0);
    }

    #[test]
    fn exhaustive() {
        // All triples of signed pair sums on a triangle, each bounded above or below.
        for mut code in 0..8_usize.pow(3) {
            let mut m = Model::new(false);
            for _ in 0..3 {
                m.bin(0.0);
            }
            for i in 0..3 {
                let s = if code & 1 == 0 { 1.0 } else { -1.0 };
                let t = [(i, 1.0), ((i + 1) % 3, s)];
                let b = ((code >> 1) & 1) as f64;
                if code & 4 == 0 {
                    m.le(t, b);
                } else {
                    m.ge(t, b);
                }
                code >>= 3;
            }
            let mut q = m.clone();
            let p = q.probe(6);
            for mask in 0..8 {
                let x = [0, 1, 2].map(|i| f64::from(mask & (1 << i) != 0));
                assert_eq!(m.viol(&x) == 0.0, !p.conflict && q.viol(&x) == 0.0);
            }
            if p.conflict {
                assert_eq!((&m.l, &m.u), (&q.l, &q.u));
            }
        }
    }

    #[test]
    fn fixed_input() {
        let mut m = Model::new(false);
        let (x, y) = (m.int(1.0, 1.0, 0.0), m.bin(0.0));
        m.eq([(x, 1.0), (y, 1.0)], 1.0);
        let mut q = m.clone();
        assert_eq!(q.probe(0).fixed, 1);
        assert_eq!(q.u[y], 0.0);
        m.ge([(y, 1.0)], 1.0);
        assert!(m.probe(0).conflict);
        assert_eq!((m.l[y], m.u[y]), (0.0, 1.0));
    }

    #[test]
    fn exclusions() {
        let mut m = Model::new(false);
        let (x, y) = (m.bin(0.0), m.var(0.0, 1.0, 0.0));
        m.le([(x, 1.0), (y, -1.0)], 0.0);
        m.le([(x, 1.0 + 1e-12)], 0.0);
        m.le([(x, 1.0)], 0.5);
        assert_eq!(m.probe(5).rows, 0);
        m.qrow(-crate::INF, [(x, 1.0)], [(x, x, -1.0)], 0.0);
        assert_eq!(m.probe(5).rows, 0);
        assert_eq!(m.u[x], 1.0);
    }
}
