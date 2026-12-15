//! Layered (Sugiyama-style) layout. Base classes sit above derived classes;
//! owners above their parts. Connected components are laid out independently
//! and shelf-packed.

use crate::model::*;

pub const CHAR_W: f64 = 7.2;
pub const NAME_CHAR_W: f64 = 8.0;
pub const ROW_H: f64 = 18.0;
pub const PAD: f64 = 10.0;
pub const MAX_LABEL: usize = 44;
pub const MAX_ROWS: usize = 40;
const H_GAP: f64 = 36.0;
const V_GAP: f64 = 70.0;
const MARGIN: f64 = 40.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Placed {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub struct Layout {
    pub nodes: Vec<Placed>,
    pub width: f64,
    pub height: f64,
}

fn trunc(s: String) -> String {
    if s.chars().count() > MAX_LABEL {
        let mut t: String = s.chars().take(MAX_LABEL - 1).collect();
        t.push('…');
        t
    } else {
        s
    }
}

pub fn field_label(f: &Field) -> String {
    let ty = if f.ty.is_empty() { String::new() } else { format!(": {}", f.ty) };
    trunc(format!("{} {}{}", f.vis.symbol(), f.name, ty))
}

pub fn method_label(m: &Method) -> String {
    let params: Vec<String> = m
        .params
        .iter()
        .map(|p| if p.name.is_empty() { p.ty.clone() } else { format!("{} {}", p.ty, p.name) })
        .collect();
    let ret = if m.ret.is_empty() || m.is_ctor || m.is_dtor { String::new() } else { format!(": {}", m.ret) };
    trunc(format!("{} {}({}){}", m.vis.symbol(), m.name, params.join(", "), ret))
}

/// Rows shown in the attribute compartment (fields, or enumerators for enums).
pub fn attribute_rows(c: &Class) -> Vec<(String, bool, bool)> {
    let mut rows: Vec<(String, bool, bool)> = if c.kind == Kind::Enum {
        c.enumerators.iter().map(|e| (trunc(e.clone()), false, false)).collect()
    } else {
        c.fields.iter().map(|f| (field_label(f), f.is_static, false)).collect()
    };
    cap(&mut rows);
    rows
}

/// (label, is_static, is_abstract)
pub fn method_rows(c: &Class) -> Vec<(String, bool, bool)> {
    let mut rows: Vec<(String, bool, bool)> =
        c.methods.iter().map(|m| (method_label(m), m.is_static, m.is_pure)).collect();
    cap(&mut rows);
    rows
}

fn cap(rows: &mut Vec<(String, bool, bool)>) {
    if rows.len() > MAX_ROWS {
        let extra = rows.len() - MAX_ROWS;
        rows.truncate(MAX_ROWS);
        rows.push((format!("… {extra} more"), false, false));
    }
}

pub fn header_height(c: &Class) -> f64 {
    if c.kind.stereotype().is_some() || c.external {
        40.0
    } else {
        30.0
    }
}

pub fn node_size(c: &Class) -> (f64, f64) {
    let attrs = attribute_rows(c);
    let meths = method_rows(c);
    let mut w: f64 = 130.0;
    w = w.max(c.display_name().chars().count() as f64 * NAME_CHAR_W + 2.0 * PAD);
    for (s, _, _) in attrs.iter().chain(meths.iter()) {
        w = w.max(s.chars().count() as f64 * CHAR_W + 2.0 * PAD);
    }
    let mut h = header_height(c);
    if !attrs.is_empty() {
        h += attrs.len() as f64 * ROW_H + 8.0;
    }
    if !meths.is_empty() {
        h += meths.len() as f64 * ROW_H + 8.0;
    }
    if attrs.is_empty() && meths.is_empty() {
        h += 6.0;
    }
    (w.ceil(), h.ceil())
}

pub fn layout(d: &Diagram) -> Layout {
    let n = d.classes.len();
    if n == 0 {
        return Layout { nodes: vec![], width: 2.0 * MARGIN, height: 2.0 * MARGIN };
    }
    let size: Vec<(f64, f64)> = d.classes.iter().map(node_size).collect();

    // directed edges for layering + undirected neighbours
    let mut edges: Vec<(usize, usize)> = vec![];
    let mut nbrs: Vec<Vec<usize>> = vec![vec![]; n];
    for r in &d.relations {
        if r.from == r.to {
            continue;
        }
        let (a, b) = if matches!(r.kind, RelKind::Inheritance | RelKind::Realization) { (r.to, r.from) } else { (r.from, r.to) };
        edges.push((a, b));
        nbrs[a].push(b);
        nbrs[b].push(a);
    }
    edges.sort();
    edges.dedup();

    // break cycles with an iterative DFS (drop back edges)
    let mut out: Vec<Vec<usize>> = vec![vec![]; n];
    for &(a, b) in &edges {
        out[a].push(b);
    }
    let mut color = vec![0u8; n]; // 0 white 1 gray 2 black
    let mut dag: Vec<(usize, usize)> = vec![];
    for s in 0..n {
        if color[s] != 0 {
            continue;
        }
        let mut stack = vec![(s, 0usize)];
        color[s] = 1;
        while let Some(&mut (v, ref mut k)) = stack.last_mut() {
            if *k < out[v].len() {
                let w = out[v][*k];
                *k += 1;
                match color[w] {
                    0 => {
                        dag.push((v, w));
                        color[w] = 1;
                        stack.push((w, 0));
                    }
                    2 => dag.push((v, w)),
                    _ => {} // back edge: ignore
                }
            } else {
                color[v] = 2;
                stack.pop();
            }
        }
    }

    // longest-path layering (Kahn)
    let mut indeg = vec![0usize; n];
    let mut dout: Vec<Vec<usize>> = vec![vec![]; n];
    for &(a, b) in &dag {
        indeg[b] += 1;
        dout[a].push(b);
    }
    let mut layer = vec![0usize; n];
    let mut order = vec![];
    let mut q: Vec<usize> = (0..n).filter(|&v| indeg[v] == 0).collect();
    let mut deg = indeg.clone();
    while let Some(v) = q.pop() {
        order.push(v);
        for &w in &dout[v] {
            layer[w] = layer[w].max(layer[v] + 1);
            deg[w] -= 1;
            if deg[w] == 0 {
                q.push(w);
            }
        }
    }
    // pull roots down next to their children
    for &v in order.iter().rev() {
        if indeg[v] == 0 && !dout[v].is_empty() {
            let m = dout[v].iter().map(|&w| layer[w]).min().unwrap();
            layer[v] = m.saturating_sub(1);
        }
    }

    // components (union-find over undirected neighbours)
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut Vec<usize>, x: usize) -> usize {
        let mut r = x;
        while p[r] != r {
            r = p[r];
        }
        let mut c = x;
        while p[c] != r {
            let nx = p[c];
            p[c] = r;
            c = nx;
        }
        r
    }
    for &(a, b) in &edges {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb {
            parent[ra] = rb;
        }
    }
    let mut comps: Vec<Vec<usize>> = vec![];
    let mut cmap = std::collections::HashMap::new();
    for v in 0..n {
        let r = find(&mut parent, v);
        let id = *cmap.entry(r).or_insert_with(|| {
            comps.push(vec![]);
            comps.len() - 1
        });
        comps[id].push(v);
    }

    // lay out each component locally
    let mut local: Vec<(Vec<usize>, Vec<Placed>, f64, f64)> = vec![]; // nodes, boxes, w, h
    for comp in comps {
        let minl = comp.iter().map(|&v| layer[v]).min().unwrap();
        let maxl = comp.iter().map(|&v| layer[v]).max().unwrap();
        let nl = maxl - minl + 1;
        let mut layers: Vec<Vec<usize>> = vec![vec![]; nl];
        for &v in &comp {
            layers[layer[v] - minl].push(v);
        }
        for l in layers.iter_mut() {
            l.sort_by(|&a, &b| d.classes[a].qname.cmp(&d.classes[b].qname));
        }
        let mut cx = vec![0.0f64; n]; // centre x

        let pack = |l: &Vec<usize>, desired: &Vec<f64>, cx: &mut Vec<f64>| {
            // l is already in order; place left-to-right honouring gaps
            let mut xs: Vec<f64> = vec![];
            let mut cursor = f64::NEG_INFINITY;
            for (i, &v) in l.iter().enumerate() {
                let w = size[v].0;
                let left = (desired[i] - w / 2.0).max(cursor);
                xs.push(left + w / 2.0);
                cursor = left + w + H_GAP;
            }
            // recentre so average displacement is zero
            if !l.is_empty() {
                let shift: f64 =
                    l.iter().enumerate().map(|(i, _)| desired[i] - xs[i]).sum::<f64>() / l.len() as f64;
                for (i, &v) in l.iter().enumerate() {
                    cx[v] = xs[i] + shift;
                }
                // shifting may cause overlap only if desired ordering was compressed; resolve again
                let mut cursor = f64::NEG_INFINITY;
                for &v in l.iter() {
                    let w = size[v].0;
                    let left = (cx[v] - w / 2.0).max(cursor);
                    cx[v] = left + w / 2.0;
                    cursor = left + w + H_GAP;
                }
            }
        };

        // initial placement: each layer packed around 0
        for l in &layers {
            let desired: Vec<f64> = vec![0.0; l.len()];
            let tot: f64 = l.iter().map(|&v| size[v].0).sum::<f64>() + H_GAP * (l.len().saturating_sub(1)) as f64;
            let mut x = -tot / 2.0;
            for (i, &v) in l.iter().enumerate() {
                cx[v] = x + size[v].0 / 2.0;
                x += size[v].0 + H_GAP;
                let _ = desired[i];
            }
        }
        for iter in 0..10 {
            let idxs: Vec<usize> = if iter % 2 == 0 { (0..nl).collect() } else { (0..nl).rev().collect() };
            for li in idxs {
                let l = layers[li].clone();
                let mut want: Vec<(usize, f64)> = l
                    .iter()
                    .map(|&v| {
                        let ns: Vec<f64> = nbrs[v]
                            .iter()
                            .filter(|&&w| layer[w] != layer[v])
                            .map(|&w| cx[w])
                            .collect();
                        let d = if ns.is_empty() { cx[v] } else { ns.iter().sum::<f64>() / ns.len() as f64 };
                        (v, d)
                    })
                    .collect();
                want.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap().then(a.0.cmp(&b.0)));
                layers[li] = want.iter().map(|x| x.0).collect();
                let desired: Vec<f64> = want.iter().map(|x| x.1).collect();
                pack(&layers[li], &desired, &mut cx);
            }
        }

        // vertical positions
        let mut y = 0.0;
        let mut boxes: Vec<Placed> = vec![Placed::default(); comp.len()];
        let pos: std::collections::HashMap<usize, usize> = comp.iter().enumerate().map(|(i, &v)| (v, i)).collect();
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        for l in &layers {
            let lh = l.iter().map(|&v| size[v].1).fold(0.0, f64::max);
            for &v in l {
                let (w, h) = size[v];
                let x = cx[v] - w / 2.0;
                boxes[pos[&v]] = Placed { x, y, w, h };
                min_x = min_x.min(x);
                max_x = max_x.max(x + w);
            }
            y += lh + V_GAP;
        }
        for b in boxes.iter_mut() {
            b.x -= min_x;
        }
        local.push((comp, boxes, max_x - min_x, y - V_GAP));
    }

    // shelf-pack components
    local.sort_by(|a, b| b.3.partial_cmp(&a.3).unwrap().then(b.2.partial_cmp(&a.2).unwrap()));
    let area: f64 = local.iter().map(|c| (c.2 + 80.0) * (c.3 + 80.0)).sum();
    let widest = local.iter().map(|c| c.2).fold(0.0, f64::max);
    let target = widest.max(area.sqrt() * 1.4);
    let mut nodes = vec![Placed::default(); n];
    let (mut x, mut y, mut row_h) = (MARGIN, MARGIN, 0.0f64);
    let mut total_w = 0.0f64;
    for (comp, boxes, w, h) in &local {
        if x > MARGIN && x + w > target + MARGIN {
            x = MARGIN;
            y += row_h + 80.0;
            row_h = 0.0;
        }
        for (i, &v) in comp.iter().enumerate() {
            let b = boxes[i];
            nodes[v] = Placed { x: b.x + x, y: b.y + y, w: b.w, h: b.h };
        }
        x += w + 80.0;
        row_h = row_h.max(*h);
        total_w = total_w.max(x - 80.0);
    }
    Layout { nodes, width: total_w + MARGIN, height: y + row_h + MARGIN }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{cpp::CppParser, LanguageParser};

    #[test]
    fn bases_above_derived_and_no_overlap() {
        let d = crate::analyze::build(CppParser.parse(
            "class A{}; class B:public A{int x;}; class C:public A{}; class D:public B,public C{}; class Lone{};",
            "t.hpp",
        ));
        let l = layout(&d);
        let by = |n: &str| l.nodes[d.classes.iter().position(|c| c.name == n).unwrap()];
        assert!(by("A").y < by("B").y && by("B").y < by("D").y);
        for i in 0..l.nodes.len() {
            for j in i + 1..l.nodes.len() {
                let (a, b) = (l.nodes[i], l.nodes[j]);
                let overlap = a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
                assert!(!overlap, "{i} overlaps {j}");
            }
        }
    }
}
