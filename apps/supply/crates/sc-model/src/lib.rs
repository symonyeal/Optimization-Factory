//! Native transcription of the time-expanded recourse LP in docs/MODEL.md.
// V: country/product nodes; u: monthly capacities; a: input/output coefficients.
// d: monthly final demand; h: stock months; sigma: spare fraction; L: ramp months.
// R: production recipes; E/f: inventory equalities; A/b: inequality rows; c: shortfall cost.
// D: disruption months; f_loss: node capacity loss fractions; phi: cumulative shortfall.
// n: internal nodes; k: blocks; ell: block lengths; nr: production variables per block.
// m/s: input edges/inventory stocks; cap: capacity row indices; mcap: capacity-dual bounds.
mod highs;
pub use highs::version;

use highs::{Csc, Lp, Matrix};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

// (country, product)
type Node = (String, String);
// (layer replaced, endpoint recipe)
type Layer = (&'static str, Recipe);

#[derive(Clone)]
struct Recipe {
    name: String,
    output: String,
    inputs: BTreeMap<String, f64>,
}

pub struct Model {
    v: Vec<(String, String)>,
    ends: Vec<usize>,
    total: f64,
    a: Matrix,
    b: Vec<f64>,
    e: Matrix,
    primal: RefCell<Lp>,
    dual: RefCell<Lp>,
    f: Vec<f64>,
    c: Vec<f64>,
    cap: Vec<Vec<usize>>,
    u: Vec<Vec<f64>>,
}

fn number(value: &Value, key: &str, default: f64) -> Result<f64, String> {
    match value.get(key) {
        Some(x) => x
            .as_f64()
            .filter(|x| x.is_finite())
            .ok_or_else(|| format!("Invalid {key}")),
        None => Ok(default),
    }
}

fn required(value: &Value, key: &str) -> Result<f64, String> {
    value
        .get(key)
        .and_then(Value::as_f64)
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("Missing finite {key}"))
}

fn array<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("Missing {key} array"))
}

/// Recourse options: stock months h, spare fraction sigma, ramp months L, horizon T.
struct Recourse {
    h: f64,
    sigma: f64,
    ramp_l: f64,
    horizon: usize,
    aggregate: bool,
    choice: bool,
}

fn recourse(config: &Value) -> Result<Recourse, String> {
    for key in ["aggregate", "choice", "dual"] {
        if config.get(key).is_some_and(|x| !x.is_boolean()) {
            return Err(format!("Invalid {key}: boolean required"));
        }
    }
    let h = number(config, "h", 0.0)?;
    let sigma = number(config, "sigma", 0.0)?;
    let ramp_l = number(config, "L", 6.0)?;
    let horizon = number(config, "T", 24.0)?;
    if h < 0.0 || sigma < 0.0 || ramp_l <= 0.0 || horizon < 1.0 || horizon.fract() != 0.0 {
        return Err("Nonnegative recourse, positive L and positive integer T required".into());
    }
    let flag = |key, default| config.get(key).and_then(Value::as_bool).unwrap_or(default);
    Ok(Recourse {
        h,
        sigma,
        ramp_l,
        horizon: horizon as usize,
        aggregate: flag("aggregate", true),
        choice: flag("choice", false),
    })
}

/// Distinct nodes V and their monthly capacities u.
fn nodes(network: &Value) -> Result<(Vec<Node>, Vec<f64>), String> {
    let mut v = Vec::new();
    let mut original_u = Vec::new();
    for node in array(network, "nodes")? {
        let country = node["country"]
            .as_str()
            .ok_or("Missing country")?
            .to_owned();
        let product = node["product"]
            .as_str()
            .ok_or("Missing product")?
            .to_owned();
        let u = required(node, "capacity")?;
        if u < 0.0 {
            return Err("Nonnegative capacity required".into());
        }
        v.push((country, product));
        original_u.push(u);
    }
    if v.is_empty() || v.iter().collect::<BTreeSet<_>>().len() != v.len() {
        return Err("Distinct nonempty nodes required".into());
    }
    Ok((v, original_u))
}

/// Final products and the positive annual requirements R_p.
fn demand(network: &Value) -> Result<(Vec<String>, BTreeMap<String, f64>), String> {
    let finals: Vec<String> = array(network, "finals")?
        .iter()
        .map(|x| {
            x.as_str()
                .map(str::to_owned)
                .ok_or_else(|| "Invalid final product".to_string())
        })
        .collect::<Result<_, _>>()?;
    if finals.is_empty() {
        return Err("At least one final product required".into());
    }
    let requirement = network["requirement"]
        .as_object()
        .ok_or("Missing requirements")?
        .iter()
        .map(|(key, x)| {
            x.as_f64()
                .filter(|x| x.is_finite() && *x > 0.0)
                .map(|x| (key.clone(), x))
                .ok_or_else(|| "Positive requirements required".to_string())
        })
        .collect::<Result<_, _>>()?;
    Ok((finals, requirement))
}

/// Input coefficients in requirement units, a'[p,q] = a[p,q] R_q / R_p.
fn coefficients(
    network: &Value,
    requirement: &BTreeMap<String, f64>,
) -> Result<BTreeMap<(String, String), f64>, String> {
    let mut coefficients = BTreeMap::new();
    for row in array(network, "a")? {
        let row = row.as_array().ok_or("Invalid input arc")?;
        if row.len() != 3 {
            return Err("Input arc needs three entries".into());
        }
        let p = row[0].as_str().ok_or("Invalid input product")?.to_owned();
        let q = row[1].as_str().ok_or("Invalid output product")?.to_owned();
        let x = row[2]
            .as_f64()
            .filter(|x| x.is_finite() && *x > 0.0)
            .ok_or("Positive input coefficients required")?;
        let rp = *requirement.get(&p).ok_or("Missing input requirement")?;
        let rq = *requirement.get(&q).ok_or("Missing output requirement")?;
        if coefficients.insert((p, q), x * rq / rp).is_some() {
            return Err("Duplicate input coefficient coordinate".into());
        }
    }
    Ok(coefficients)
}

/// Delivered NCM share bounds 0 <= lo <= hi <= 1.
fn shares(config: &Value) -> Result<(f64, f64), String> {
    let share = config.get("shares").cloned().unwrap_or(json!([0, 1]));
    let share = share
        .as_array()
        .filter(|x| x.len() == 2)
        .ok_or("Two shares required")?;
    let lo = share[0].as_f64().ok_or("Invalid share")?;
    let hi = share[1].as_f64().ok_or("Invalid share")?;
    if !(0.0..=1.0).contains(&lo) || !(lo..=1.0).contains(&hi) {
        return Err("Chemistry shares require 0 <= lo <= hi <= 1".into());
    }
    Ok((lo, hi))
}

/// One endpoint chemistry's cathode and cell recipes in requirement units, with its cathode
/// mass per kWh.
fn endpoint(
    b: &Value,
    name: &str,
    requirement: &BTreeMap<String, f64>,
) -> Result<(f64, Vec<Layer>), String> {
    let cam = required(b, "cam_kg_kwh")?;
    let output = format!("cam_{name}");
    let mut cam_inputs =
        BTreeMap::from([("li_carbonate".to_string(), required(b, "lce_kg_kwh")? / cam)]);
    if name == "ncm" {
        cam_inputs.insert("pcam".into(), required(b, "pcam_kg_kwh")? / cam);
    }
    let cell_inputs = BTreeMap::from([
        (output.clone(), cam),
        ("aam".into(), required(&b["kg_kwh"], "Graphite")?),
        ("refined_cu".into(), required(&b["kg_kwh"], "Cu")?),
        ("aluminium".into(), required(&b["kg_kwh"], "Al")?),
    ]);
    let mut out = Vec::new();
    for (layer, output, inputs) in [
        ("cam", output, cam_inputs),
        ("cell", "cell".to_string(), cell_inputs),
    ] {
        let inputs = inputs
            .into_iter()
            .map(|(p, x)| {
                let rp = *requirement
                    .get(&p)
                    .ok_or("Missing recipe input requirement")?;
                let rq = *requirement
                    .get(&output)
                    .ok_or("Missing recipe output requirement")?;
                Ok((p, x * rq / rp))
            })
            .collect::<Result<_, String>>()?;
        out.push((
            layer,
            Recipe {
                name: name.into(),
                output,
                inputs,
            },
        ));
    }
    Ok((cam, out))
}

/// Recipes by layer, the requirements R_p they are written in and the reference stock inputs
/// (input, layer) per unit of layer capacity.
struct Chain {
    requirement: BTreeMap<String, f64>,
    recipes: BTreeMap<String, Vec<Recipe>>,
    stock: BTreeMap<(String, String), f64>,
}

impl Chain {
    /// One recipe per layer of the nodes v from the input coefficients, which are also the
    /// reference stock.
    fn new(
        v: &[Node],
        requirement: BTreeMap<String, f64>,
        coefficients: &BTreeMap<(String, String), f64>,
    ) -> Self {
        let layers: BTreeSet<&String> = v.iter().map(|(_, p)| p).collect();
        let recipes = layers
            .into_iter()
            .map(|p| {
                let inputs = coefficients
                    .iter()
                    .filter(|((_, q), _)| q == p)
                    .map(|((q, _), &x)| (q.clone(), x))
                    .collect();
                (
                    p.clone(),
                    vec![Recipe {
                        name: p.clone(),
                        output: p.clone(),
                        inputs,
                    }],
                )
            })
            .collect();
        Self {
            requirement,
            recipes,
            stock: coefficients.clone(),
        }
    }

    /// Replace the cathode and cell layers by the LFP and NCM endpoint recipes
    /// (chokepoint/chemistry.py); returns the share bounds (lo, hi).
    fn chemistry(
        &mut self,
        network: &Value,
        config: &Value,
        finals: &[String],
    ) -> Result<(f64, f64), String> {
        if network["ncm"].as_f64() != Some(0.5) || !finals.iter().any(|p| p == "cell") {
            return Err("Chemistry choice requires the 50% reference cell network".into());
        }
        let (lo, hi) = shares(config)?;
        let bom = array(network, "recipe_bom")?;
        if bom.len() != 2 {
            return Err("Two endpoint recipe BOMs required".into());
        }
        let cam_req = *self
            .requirement
            .get("cam")
            .ok_or("Missing cam requirement")?;
        self.requirement.insert("cam_lfp".into(), cam_req);
        self.requirement.insert("cam_ncm".into(), cam_req);
        self.recipes.insert("cam".into(), Vec::new());
        self.recipes.insert("cell".into(), Vec::new());
        self.stock.retain(|(_, q), _| q != "cam" && q != "cell");
        let blend_cam = (required(&bom[0], "cam_kg_kwh")? + required(&bom[1], "cam_kg_kwh")?) / 2.0;
        for (name, b) in ["lfp", "ncm"].into_iter().zip(bom) {
            let (cam, layers) = endpoint(b, name, &self.requirement)?;
            for (layer, recipe) in layers {
                let weight = if layer == "cam" {
                    cam / (2.0 * blend_cam)
                } else {
                    0.5
                };
                for (p, &x) in &recipe.inputs {
                    *self.stock.entry((p.clone(), layer.to_owned())).or_default() += weight * x;
                }
                self.recipes.get_mut(layer).unwrap().push(recipe);
            }
        }
        for rs in self.recipes.values_mut() {
            rs.retain(|r| {
                !(r.output == "cell"
                    && ((hi == 0.0 && r.name == "ncm") || (lo == 1.0 && r.name != "ncm")))
            });
        }
        Ok((lo, hi))
    }
}

/// M_p: the largest rate of p that one unit of final demand can use, over the acyclic
/// product graph in reverse topological order.
fn bounds(
    products: &BTreeSet<String>,
    finals: &[String],
    arcs: &[(String, String, f64)],
) -> Result<BTreeMap<String, f64>, String> {
    let mut remaining = products.clone();
    let mut order = Vec::new();
    while !remaining.is_empty() {
        let next: Vec<String> = remaining
            .iter()
            .filter(|p| {
                !arcs
                    .iter()
                    .any(|(r, q, _)| q == *p && remaining.contains(r))
            })
            .cloned()
            .collect();
        if next.is_empty() {
            return Err("Product graph must be acyclic".into());
        }
        for p in next {
            remaining.remove(&p);
            order.push(p);
        }
    }
    let mut bound: BTreeMap<String, f64> = products
        .iter()
        .map(|p| (p.clone(), if finals.contains(p) { 1.0 } else { 0.0 }))
        .collect();
    for p in order.iter().rev() {
        let x = arcs
            .iter()
            .filter(|(r, _, _)| r == p)
            .map(|(_, q, x)| bound[q] / x)
            .fold(bound[p], f64::max);
        bound.insert(p.clone(), x);
    }
    Ok(bound)
}

/// Dual-bound scale gamma: a share bound lo or hi can force 1/lo or 1/(1 - hi) times the rate.
fn gamma(shares: &[(String, f64, f64)]) -> f64 {
    shares.iter().fold(1.0_f64, |z, (_, lo, hi)| {
        z.max(if *lo > 0.0 && *lo < 1.0 {
            1.0 / lo
        } else {
            1.0
        })
        .max(if *hi > 0.0 && *hi < 1.0 {
            1.0 / (1.0 - hi)
        } else {
            1.0
        })
    })
}

/// Block ends on which capacity and demand are constant: disruption ends, ramp months, T.
fn ends(config: &Value, r: &Recourse) -> Result<Vec<usize>, String> {
    let mut ends = BTreeSet::from([r.horizon]);
    let durations = config
        .get("durations")
        .cloned()
        .unwrap_or(json!([3, 6, 12]));
    let durations = durations.as_array().ok_or("Invalid durations")?;
    if durations.is_empty() {
        return Err("Nonempty duration grid required".into());
    }
    let mut previous = 0;
    for d in durations {
        let d = d
            .as_u64()
            .filter(|x| *x > 0)
            .ok_or("Positive integer durations required")?;
        if d <= previous || d > r.horizon as u64 {
            return Err("Durations must increase strictly within the horizon".into());
        }
        previous = d;
        if d < r.horizon as u64 {
            ends.insert(d as usize);
        }
    }
    if r.sigma != 0.0 {
        ends.extend(1..=r.horizon.min(r.ramp_l.ceil() as usize));
    }
    Ok(ends.into_iter().collect())
}

/// One block's columns [y, x, I, g]: production (node, recipe), shipments and inventories on
/// input edges (q, node), and final shortfalls; v/u are the LP's (possibly aggregated) nodes.
struct Layout<'a> {
    v: &'a [(String, String)],
    u: &'a [f64],
    production: Vec<(usize, Recipe)>,
    edges: Vec<(String, usize)>,
    products: &'a [String],
    finals: &'a [String],
    shares: &'a [(String, f64, f64)],
}

impl<'a> Layout<'a> {
    fn new(
        v: &'a [(String, String)],
        u: &'a [f64],
        recipes: &BTreeMap<String, Vec<Recipe>>,
        products: &'a [String],
        finals: &'a [String],
        shares: &'a [(String, f64, f64)],
    ) -> Self {
        let mut production = Vec::new();
        let mut edges = Vec::new();
        for (i, (_, p)) in v.iter().enumerate() {
            for r in &recipes[p] {
                production.push((i, r.clone()));
            }
            let inputs: BTreeSet<String> = recipes[p]
                .iter()
                .flat_map(|r| r.inputs.keys().cloned())
                .collect();
            for q in inputs {
                edges.push((q, i));
            }
        }
        Self {
            v,
            u,
            production,
            edges,
            products,
            finals,
            shares,
        }
    }

    /// Ax <= b, Ex = f and cost c over blocks of lengths ell, with capacity multipliers ramp
    /// and initial inventories h * stock * u.
    fn assemble(
        &self,
        h: f64,
        stock: &BTreeMap<(String, String), f64>,
        ell: &[f64],
        ramp: &[f64],
    ) -> (Matrix, Matrix, Vec<f64>, Vec<f64>, Vec<f64>) {
        let (production, edges, products, finals) =
            (&self.production, &self.edges, self.products, self.finals);
        let (n, k, finals_n) = (self.v.len(), ell.len(), finals.len());
        let nr = production.len();
        let m = edges.len();
        let s = edges.len();
        let block_n = nr + m + s + finals_n;
        let inequality_n =
            k * (n + products.len() + finals_n + self.shares.len()) + 2 * self.shares.len();
        let mut a = Matrix::new(inequality_n, k * block_n);
        let mut e = Matrix::new(k * s, k * block_n);
        let mut b = vec![0.0; inequality_n];
        let mut f = vec![0.0; k * s];
        let mut c = vec![0.0; k * block_n];
        for t in 0..k {
            let offset = t * block_n;
            for (i, &u) in self.u.iter().enumerate() {
                b[t * n + i] = u * ramp[t];
            }
            for (i, (v, recipe)) in production.iter().enumerate() {
                a.set(t * n + v, offset + i, 1.0);
                let r =
                    k * n + t * products.len() + products.binary_search(&recipe.output).unwrap();
                a.set(r, offset + i, -1.0);
            }
            for (i, (q, _)) in edges.iter().enumerate() {
                let r = k * n + t * products.len() + products.binary_search(q).unwrap();
                a.set(r, offset + nr + i, 1.0);
            }
            for (l, q) in finals.iter().enumerate() {
                let r = k * (n + products.len()) + t * finals_n + l;
                for (i, (_, recipe)) in production.iter().enumerate() {
                    if &recipe.output == q {
                        a.set(r, offset + i, -1.0);
                    }
                }
                a.set(r, offset + nr + m + s + l, -1.0);
                b[r] = -1.0 / 12.0;
                c[offset + nr + m + s + l] = ell[t];
            }
            for (i, (q, w)) in edges.iter().enumerate() {
                let r = t * s + i;
                e.set(r, offset + nr + m + i, 1.0);
                if t != 0 {
                    e.set(r, offset - block_n + nr + m + i, -1.0);
                } else {
                    let coefficient = *stock
                        .get(&(q.clone(), self.v[*w].1.clone()))
                        .unwrap_or(&0.0);
                    f[r] = h * coefficient * self.u[*w];
                }
                e.set(r, offset + nr + i, -ell[t]);
                for (j, (v, recipe)) in production.iter().enumerate() {
                    if v == w {
                        e.set(r, offset + j, ell[t] * recipe.inputs.get(q).unwrap_or(&0.0));
                    }
                }
            }
            for (l, (q, lo, hi)) in self.shares.iter().enumerate() {
                let r = k * (n + products.len() + finals_n) + t * self.shares.len() + l;
                b[r] = 1.0 / 12.0;
                for (i, (_, recipe)) in production.iter().enumerate() {
                    if &recipe.output == q {
                        a.set(r, offset + i, 1.0);
                        let r0 = k * (n + products.len() + finals_n + self.shares.len()) + 2 * l;
                        let ncm = if recipe.name == "ncm" { 1.0 } else { 0.0 };
                        a.set(r0, offset + i, ell[t] * (lo - ncm));
                        a.set(r0 + 1, offset + i, ell[t] * (ncm - hi));
                    }
                }
            }
        }
        (a, e, b, f, c)
    }
}

/// The bounded dual of min c'x, Ax <= b, Ex = f, x >= 0: its columns are the multipliers of
/// a's rows (>= 0, capacity rows <= mcap) and of e's (free).
fn dual(
    a: &Matrix,
    e: &Matrix,
    columns: usize,
    cap: &[Vec<usize>],
    mcap: &[Vec<f64>],
) -> Result<Lp, String> {
    let (ma, me) = (a.rows.len(), e.rows.len());
    let mut at = Matrix::new(columns, ma + me);
    for (i, row) in a.rows.iter().enumerate() {
        for (&j, &x) in row {
            at.set(j, i, -x);
        }
    }
    for (i, row) in e.rows.iter().enumerate() {
        for (&j, &x) in row {
            at.set(j, ma + i, x);
        }
    }
    let mut lower = vec![0.0; ma];
    lower.extend(vec![f64::NEG_INFINITY; me]);
    let mut upper = vec![f64::INFINITY; ma + me];
    for (rows, bounds) in cap.iter().zip(mcap) {
        for (&i, &x) in rows.iter().zip(bounds) {
            upper[i] = x;
        }
    }
    Lp::new(Csc::new(&at, &Matrix::new(0, ma + me))?, &lower, &upper)
}

impl Model {
    pub fn nodes(&self) -> &[(String, String)] {
        &self.v
    }
    pub fn ends(&self) -> &[usize] {
        &self.ends
    }
    pub fn total(&self) -> f64 {
        self.total
    }

    pub fn from_network(network: &Value, config: &Value) -> Result<Self, String> {
        let r = recourse(config)?;
        let horizon = r.horizon;
        let (v, original_u) = nodes(network)?;
        let (finals, requirement) = demand(network)?;
        let coefficients = coefficients(network, &requirement)?;
        let mut chain = Chain::new(&v, requirement, &coefficients);
        let mut shares = Vec::new();
        if r.choice {
            let (lo, hi) = chain.chemistry(network, config, &finals)?;
            shares.push(("cell".to_string(), lo, hi));
        }
        let Chain { recipes, stock, .. } = chain;
        let arcs: Vec<(String, String, f64)> = recipes
            .values()
            .flatten()
            .flat_map(|r| {
                r.inputs
                    .iter()
                    .map(|(p, &x)| (p.clone(), r.output.clone(), x))
            })
            .collect();
        let products: BTreeSet<String> = recipes
            .values()
            .flatten()
            .map(|r| r.output.clone())
            .chain(arcs.iter().map(|(p, _, _)| p.clone()))
            .chain(finals.iter().cloned())
            .collect();
        let bound = bounds(&products, &finals, &arcs)?;
        let gamma = gamma(&shares);
        let ends = ends(config, &r)?;
        let ell: Vec<f64> = ends
            .iter()
            .enumerate()
            .map(|(t, &e)| (e - if t == 0 { 0 } else { ends[t - 1] }) as f64)
            .collect();
        let ramp: Vec<f64> = ends
            .iter()
            .map(|&e| 1.0 + r.sigma * (e as f64 / r.ramp_l).min(1.0))
            .collect();
        let aggregate = r.h == 0.0 && r.aggregate;
        let (internal_v, internal_u) = if aggregate {
            let mut u: BTreeMap<String, f64> = BTreeMap::new();
            for ((_, p), &x) in v.iter().zip(&original_u) {
                *u.entry(p.clone()).or_default() += x;
            }
            let internal_v = u.keys().map(|p| ("ALL".to_string(), p.clone())).collect();
            (internal_v, u.values().copied().collect::<Vec<_>>())
        } else {
            (v.clone(), original_u.clone())
        };
        let products: Vec<String> = products.into_iter().collect();
        let layout = Layout::new(
            &internal_v,
            &internal_u,
            &recipes,
            &products,
            &finals,
            &shares,
        );
        let (a, e, b, f, c) = layout.assemble(r.h, &stock, &ell, &ramp);
        let n = internal_v.len();
        let mapping: Vec<usize> = v
            .iter()
            .enumerate()
            .map(|(i, (_, p))| {
                if aggregate {
                    internal_v.iter().position(|(_, q)| q == p).unwrap()
                } else {
                    i
                }
            })
            .collect();
        let cap: Vec<Vec<usize>> = (0..ends.len())
            .map(|t| mapping.iter().map(|&i| t * n + i).collect())
            .collect();
        let u = ramp
            .iter()
            .map(|&r| original_u.iter().map(|&x| x * r).collect())
            .collect();
        let mv: Vec<f64> = v
            .iter()
            .map(|(_, p)| {
                gamma
                    * recipes[p]
                        .iter()
                        .map(|r| bound[&r.output])
                        .fold(f64::NEG_INFINITY, f64::max)
            })
            .collect();
        let mcap: Vec<Vec<f64>> = ell
            .iter()
            .map(|&t| mv.iter().map(|&x| t * x).collect())
            .collect();
        let primal = Lp::new(
            Csc::new(&a, &e)?,
            &vec![0.0; c.len()],
            &vec![f64::INFINITY; c.len()],
        )?;
        let dual = dual(&a, &e, c.len(), &cap, &mcap)?;
        Ok(Self {
            v,
            ends,
            total: finals.len() as f64 * (horizon as f64 / 12.0),
            a,
            b,
            e,
            primal: RefCell::new(primal),
            dual: RefCell::new(dual),
            f,
            c,
            cap,
            u,
        })
    }

    /// b(D): capacity rows (1 - f_v [t <= D_v]) U_tv for outage months D and loss fractions f.
    fn rhs(&self, state: &[f64], loss: Option<&[f64]>) -> Result<Vec<f64>, String> {
        if state.len() != self.v.len()
            || state.iter().any(|x| {
                !x.is_finite()
                    || *x < 0.0
                    || (*x > 0.0 && !self.ends.iter().any(|&d| d as f64 == *x))
            })
        {
            return Err("One nonnegative block-end duration per node required".into());
        }
        let ones = vec![1.0; self.v.len()];
        let loss = loss.unwrap_or(&ones);
        if loss.len() != self.v.len()
            || loss
                .iter()
                .any(|x| !x.is_finite() || !(0.0..=1.0).contains(x))
        {
            return Err("One finite loss fraction in [0,1] per node required".into());
        }
        let mut b = self.b.clone();
        for row in &self.cap {
            for &i in row {
                b[i] = 0.0;
            }
        }
        for (t, &end) in self.ends.iter().enumerate() {
            for (v, &d) in state.iter().enumerate() {
                let active = if end as f64 <= d { 1.0 } else { 0.0 };
                b[self.cap[t][v]] += self.u[t][v] * (1.0 - loss[v] * active);
            }
        }
        Ok(b)
    }

    /// Largest violation of Ax <= b, Ex = f and x >= 0, with Python's +0 on a zero maximum.
    fn residual(&self, b: &[f64], x: &[f64]) -> f64 {
        let mut residual = 0.0_f64;
        for (ax, &rhs) in self.a.mul(x).iter().zip(b) {
            residual = residual.max(ax - rhs);
        }
        for (ex, &rhs) in self.e.mul(x).iter().zip(&self.f) {
            residual = residual.max((ex - rhs).abs());
        }
        for &x in x {
            residual = residual.max(-x);
        }
        // Python max starts with +0 and retains its first operand on a zero tie.
        // Rust f64::max may instead retain -0 from a negated primal variable.
        if residual == 0.0 {
            residual = 0.0;
        }
        residual
    }

    pub fn solve(&self, state: &[f64], dual: bool, loss: Option<&[f64]>) -> Result<Value, String> {
        let b = self.rhs(state, loss)?;
        let result = self.primal.borrow_mut().solve(&self.c, &b, &self.f)?;
        if result.status != "optimal" {
            return Ok(json!({"status": result.status}));
        }
        let residual = self.residual(&b, &result.x);
        let mut out = json!({"status":"optimal", "message":"Optimization terminated successfully. (HiGHS Status 7: Optimal)",
            "phi":result.fun, "dual":null, "gap":null, "residual":residual});
        if dual {
            let objective: Vec<f64> = b.iter().copied().chain(self.f.iter().map(|x| -x)).collect();
            let result_dual = self.dual.borrow_mut().solve(&objective, &self.c, &[])?;
            if result_dual.status != "optimal" {
                return Ok(json!({"status":format!("dual_{}", result_dual.status)}));
            }
            out["dual"] = json!(-result_dual.fun);
            out["gap"] = json!((result.fun + result_dual.fun).abs());
        }
        Ok(out)
    }

    /// Certified verdict on a state against the failure threshold `theta`; see `verdict`.
    pub fn fails(&self, state: &[f64], theta: f64) -> Result<bool, String> {
        verdict(
            &self.solve(state, false, None)?,
            || self.solve(state, true, None),
            theta,
        )
    }

    pub fn shape(&self) -> [usize; 3] {
        [self.a.rows.len(), self.e.rows.len(), self.c.len()]
    }
}

/// Verdict tolerance: gap and residual may reach 10 EPS.
pub const EPS: f64 = 1e-7;

fn num(solved: &Value, key: &str) -> f64 {
    solved[key].as_f64().unwrap_or(f64::NAN)
}

/// A solved state survives when its primal is feasible (residual <= 10 EPS) and phi <= theta + EPS:
/// the primal value bounds the minimum from above.
pub fn survives(solved: &Value, theta: f64) -> bool {
    solved["status"] == "optimal"
        && num(solved, "residual") <= 10.0 * EPS
        && num(solved, "phi") <= theta + EPS
}

/// A solved state fails when the dual value, a lower bound on the minimum, exceeds theta + EPS
/// with gap and residual <= 10 EPS.
pub fn certified_failure(solved: &Value, theta: f64) -> bool {
    solved["status"] == "optimal"
        && num(solved, "dual") > theta + EPS
        && num(solved, "gap") <= 10.0 * EPS
        && num(solved, "residual") <= 10.0 * EPS
}

/// Ok(false) if `primal` survives, Ok(true) if the dual solve certifies failure; any other
/// outcome (non-optimal status, residual, unresolved boundary) is an Err. `dual` runs only for a
/// primal that does not survive.
pub fn verdict(
    primal: &Value,
    dual: impl FnOnce() -> Result<Value, String>,
    theta: f64,
) -> Result<bool, String> {
    if survives(primal, theta) {
        return Ok(false);
    }
    if primal["status"] != "optimal" || num(primal, "residual") > 10.0 * EPS {
        return Err(format!("Recourse solve: {primal}"));
    }
    let solved = dual()?;
    if solved["status"] != "optimal" {
        return Err(format!("Recourse dual solve: {solved}"));
    }
    if certified_failure(&solved, theta) {
        Ok(true)
    } else {
        Err(format!("Unresolved boundary state: {solved}"))
    }
}

pub fn evaluate(network: &Value, config: &Value, states: &[Vec<f64>]) -> Result<Value, String> {
    let model = Model::from_network(network, config)?;
    let loss = config
        .get("f")
        .map(|x| {
            x.as_array()
                .ok_or("Loss vector required")?
                .iter()
                .map(|x| x.as_f64().ok_or("Invalid loss fraction"))
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let dual = config.get("dual").and_then(Value::as_bool).unwrap_or(true);
    let mut out = Vec::new();
    for state in states {
        let mut row = model.solve(state, dual, loss.as_deref())?;
        row["D"] = json!(state);
        out.push(row);
    }
    Ok(
        json!({"ends":model.ends, "total":model.total, "shape":model.shape(), "states":out,
        "highs":version()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solved(phi: f64, dual: f64, gap: f64, residual: f64) -> Value {
        json!({"status":"optimal","phi":phi,"dual":dual,"gap":gap,"residual":residual})
    }

    /// Primal theta plus 2e7 with dual theta minus 8e7 is refused.
    #[test]
    fn boundary_refused() {
        let theta = 5.0;
        let crafted = solved(theta + 2e-7, theta - 8e-7, 1e-6, 0.0);
        let r = verdict(&crafted, || Ok(crafted.clone()), theta);
        assert!(r.unwrap_err().starts_with("Unresolved boundary state"));
        let r = verdict(
            &crafted,
            || Ok(solved(theta + 3e-7, theta + 3e-7, 0.0, 0.0)),
            theta,
        );
        assert_eq!(r, Ok(true));
        assert!(!certified_failure(&crafted, theta));
    }

    /// Faults are errors not verdicts.
    #[test]
    fn faults() {
        let theta = 5.0;
        let primal = solved(theta + 1.0, theta + 1.0, 0.0, 0.0);
        let numerical = json!({"status":"numerical"});
        let residual = solved(theta + 1.0, theta + 1.0, 0.0, 2e-6);
        let gap = solved(theta + 1.0, theta + 1.0, 2e-6, 0.0);
        for b in [&numerical, &residual] {
            assert!(verdict(b, || Ok(primal.clone()), theta).is_err());
        }
        for b in [&numerical, &residual, &gap] {
            assert!(verdict(&primal, || Ok(b.clone()), theta).is_err());
        }
        assert_eq!(
            verdict(&solved(theta, theta, 0.0, 0.0), || unreachable!(), theta),
            Ok(false)
        );
    }
}
