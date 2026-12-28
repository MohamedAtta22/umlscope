//! Edge geometry and relationship markers, shared by the SVG renderer and the
//! native (egui) UI so both draw exactly the same diagram.

use crate::layout::{Layout, Placed};
use crate::model::*;
use std::collections::HashMap;

pub type Pt = (f64, f64);

#[derive(Clone, Debug, PartialEq)]
pub enum Path {
    Line { a: Pt, b: Pt },
    /// Cubic Bézier, used for self-references.
    Loop { p0: Pt, c1: Pt, c2: Pt, p3: Pt },
}

#[derive(Clone, Debug)]
pub struct EdgeGeom {
    /// Index into `Diagram::relations`.
    pub rel: usize,
    pub path: Path,
    pub label: Pt,
}

fn unit(a: Pt, b: Pt) -> Pt {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = (dx * dx + dy * dy).sqrt();
    if l < 1e-9 {
        (1.0, 0.0)
    } else {
        (dx / l, dy / l)
    }
}

impl Path {
    pub fn start(&self) -> Pt {
        match self {
            Path::Line { a, .. } => *a,
            Path::Loop { p0, .. } => *p0,
        }
    }
    pub fn end(&self) -> Pt {
        match self {
            Path::Line { b, .. } => *b,
            Path::Loop { p3, .. } => *p3,
        }
    }
    /// Unit direction of travel at the start / end of the path.
    pub fn start_dir(&self) -> Pt {
        match self {
            Path::Line { a, b } => unit(*a, *b),
            Path::Loop { p0, c1, .. } => unit(*p0, *c1),
        }
    }
    pub fn end_dir(&self) -> Pt {
        match self {
            Path::Line { a, b } => unit(*a, *b),
            Path::Loop { c2, p3, .. } => unit(*c2, *p3),
        }
    }
    /// SVG path data.
    pub fn d(&self) -> String {
        match self {
            Path::Line { a, b } => format!("M{:.1},{:.1} L{:.1},{:.1}", a.0, a.1, b.0, b.1),
            Path::Loop { p0, c1, c2, p3 } => {
                format!("M{:.1},{:.1} C{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}", p0.0, p0.1, c1.0, c1.1, c2.0, c2.1, p3.0, p3.1)
            }
        }
    }
    /// Sampled polyline (for drawing and hit-testing).
    pub fn points(&self, steps: usize) -> Vec<Pt> {
        match self {
            Path::Line { a, b } => vec![*a, *b],
            Path::Loop { p0, c1, c2, p3 } => (0..=steps)
                .map(|i| {
                    let t = i as f64 / steps as f64;
                    let u = 1.0 - t;
                    let f = |a: f64, b: f64, c: f64, d: f64| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
                    (f(p0.0, c1.0, c2.0, p3.0), f(p0.1, c1.1, c2.1, p3.1))
                })
                .collect(),
        }
    }
}

/// Distance along direction (dx,dy) from an interior point p to the rect edge.
pub fn exit_t(px: f64, py: f64, dx: f64, dy: f64, r: &Placed) -> f64 {
    let mut t = f64::INFINITY;
    if dx > 1e-9 {
        t = t.min((r.x + r.w - px) / dx);
    } else if dx < -1e-9 {
        t = t.min((r.x - px) / dx);
    }
    if dy > 1e-9 {
        t = t.min((r.y + r.h - py) / dy);
    } else if dy < -1e-9 {
        t = t.min((r.y - py) / dy);
    }
    if t.is_finite() {
        t.max(0.0)
    } else {
        0.0
    }
}

/// Geometry for every relation, in `d.relations` order.
pub fn edges(d: &Diagram, l: &Layout) -> Vec<EdgeGeom> {
    let key = |a: usize, b: usize| if a < b { (a, b) } else { (b, a) };
    let mut pair_count: HashMap<(usize, usize), usize> = HashMap::new();
    let mut pair_total: HashMap<(usize, usize), usize> = HashMap::new();
    for r in &d.relations {
        *pair_total.entry(key(r.from, r.to)).or_default() += 1;
    }
    let mut out = Vec::with_capacity(d.relations.len());
    for (ri, r) in d.relations.iter().enumerate() {
        let (a, b) = (l.nodes[r.from], l.nodes[r.to]);
        let k = key(r.from, r.to);
        let idx = {
            let c = pair_count.entry(k).or_default();
            *c += 1;
            *c - 1
        };
        let total = pair_total[&k] as f64;
        if r.from == r.to {
            let (x, y) = (a.x + a.w, a.y);
            out.push(EdgeGeom {
                rel: ri,
                path: Path::Loop { p0: (x, y + 16.0), c1: (x + 52.0, y + 16.0), c2: (x - 26.0, y - 54.0), p3: (x - 26.0, y) },
                label: (x + 30.0, y - 14.0),
            });
            continue;
        }
        let (acx, acy) = (a.x + a.w / 2.0, a.y + a.h / 2.0);
        let (bcx, bcy) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
        let (dx, dy) = (bcx - acx, bcy - acy);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (ux, uy) = (dx / len, dy / len);
        // perpendicular offset for parallel edges; edges stored in opposite
        // directions get opposite sign so they separate
        let sign = if r.from < r.to { 1.0 } else { -1.0 };
        let off = (idx as f64 - (total - 1.0) / 2.0) * 16.0 * sign;
        let (ox, oy) = (-uy * off, ux * off);
        let (p, q) = ((acx + ox, acy + oy), (bcx + ox, bcy + oy));
        let t1 = exit_t(p.0, p.1, ux, uy, &a);
        let t2 = exit_t(q.0, q.1, -ux, -uy, &b);
        let (x1, y1) = (p.0 + ux * t1, p.1 + uy * t1);
        let (x2, y2) = (q.0 - ux * t2, q.1 - uy * t2);
        out.push(EdgeGeom {
            rel: ri,
            path: Path::Line { a: (x1, y1), b: (x2, y2) },
            // placed below, once every line is known
            label: (x2, y2),
        });
    }
    place_labels(d, l, &mut out);
    out
}

/// Area a label covers: (left, top, right, bottom).
type Rect = (f64, f64, f64, f64);

/// Estimated box of a label whose SVG anchor is `at` (middle of the text baseline).
fn label_rect(at: Pt, text: &str) -> Rect {
    let half = text.chars().count() as f64 * 3.0 + 2.0; // 10px monospace
    (at.0 - half, at.1 - 9.5, at.0 + half, at.1 + 2.5)
}

fn overlap(a: Rect, b: Rect) -> f64 {
    (a.2.min(b.2) - a.0.max(b.0)).max(0.0) * (a.3.min(b.3) - a.1.max(b.1)).max(0.0)
}

/// Whether the segment a-b passes through the box (Liang-Barsky clipping).
fn crosses(a: Pt, b: Pt, r: Rect) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, a.0 - r.0), (dx, r.2 - a.0), (-dy, a.1 - r.1), (dy, r.3 - a.1)] {
        if p.abs() < 1e-9 {
            if q < 0.0 {
                return false;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    t0 <= t1
}

/// Puts each label beside its line, preferably near the target, where it covers
/// no earlier label and no class box.
fn place_labels(d: &Diagram, l: &Layout, edges: &mut [EdgeGeom]) {
    let boxes: Vec<Rect> = l.nodes.iter().map(|n| (n.x, n.y, n.x + n.w, n.y + n.h)).collect();
    let mut taken: Vec<Rect> = Vec::new();
    let lines: Vec<(Pt, Pt)> = edges.iter().map(|e| (e.path.start(), e.path.end())).collect();
    for e in edges.iter_mut() {
        let text = edge_label(&d.relations[e.rel]);
        if text.is_empty() {
            continue;
        }
        let Path::Line { a, b } = e.path else {
            taken.push(label_rect(e.label, &text));
            continue;
        };
        let (ux, uy) = unit(a, b);
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let r = label_rect((0.0, 0.0), &text);
        let (half_w, half_h) = ((r.2 - r.0) / 2.0, (r.3 - r.1) / 2.0);
        // distance from the line that keeps the whole box clear of it
        let clear = half_w * uy.abs() + half_h * ux.abs() + 3.0;

        let mut best: Option<(f64, Pt)> = None;
        'search: for back in [30.0, 46.0, 62.0, 78.0, len * 0.5, len * 0.65, len * 0.8] {
            let back = f64::min(back, len);
            for side in [1.0, -1.0] {
                let cx = b.0 - ux * back - uy * clear * side;
                let cy = b.1 - uy * back + ux * clear * side;
                let at = (cx, cy + 3.5);
                let rect = label_rect(at, &text);
                let mut cost: f64 = taken.iter().chain(&boxes).map(|&o| overlap(rect, o)).sum();
                // crossing a line is less bad than covering text
                cost += 20.0 * lines.iter().filter(|(p, q)| crosses(*p, *q, rect)).count() as f64;
                if best.map_or(true, |(c, _)| cost < c) {
                    best = Some((cost, at));
                }
                if cost == 0.0 {
                    break 'search;
                }
            }
        }
        if let Some((_, at)) = best {
            e.label = at;
            taken.push(label_rect(at, &text));
        }
    }
}

/// Text shown next to an edge (member name and multiplicity), may be empty.
pub fn edge_label(r: &Relation) -> String {
    let mut text = String::new();
    if matches!(r.kind, RelKind::Composition | RelKind::Aggregation | RelKind::Association) {
        text = r.label.split(", ").next().unwrap_or("").to_string();
        if text.chars().count() > 18 {
            text = text.chars().take(17).collect::<String>() + "…";
        }
    }
    if !r.mult.is_empty() {
        text = format!("{text} {}", r.mult).trim().to_string();
    }
    text
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    None,
    /// Filled with the node background colour.
    Hollow,
    /// Filled with the edge colour.
    Solid,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Poly { pts: Vec<Pt>, closed: bool, fill: Fill },
    Circle { c: Pt, r: f64, fill: Fill },
    Segment { a: Pt, b: Pt },
}

/// Marker shapes for a relation, in world coordinates. Same geometry as the SVG `<marker>` defs.
pub fn markers(kind: RelKind, path: &Path) -> Vec<Shape> {
    // local marker coords (u along the path, v across) → world, relative to `ref_` at `anchor`
    let place = |anchor: Pt, dir: Pt, ref_: Pt, p: Pt| -> Pt {
        let (u, v) = (p.0 - ref_.0, p.1 - ref_.1);
        (anchor.0 + u * dir.0 - v * dir.1, anchor.1 + u * dir.1 + v * dir.0)
    };
    let (s, e) = (path.start(), path.end());
    let (sd, ed) = (path.start_dir(), path.end_dir());
    match kind {
        RelKind::Inheritance | RelKind::Realization => {
            let pts = [(0.0, 0.0), (14.0, 7.0), (0.0, 14.0)].iter().map(|&p| place(e, ed, (14.0, 7.0), p)).collect();
            vec![Shape::Poly { pts, closed: true, fill: Fill::Hollow }]
        }
        RelKind::Composition | RelKind::Aggregation => {
            let pts = [(0.0, 7.0), (9.0, 1.0), (18.0, 7.0), (9.0, 13.0)].iter().map(|&p| place(s, sd, (0.0, 7.0), p)).collect();
            let fill = if kind == RelKind::Composition { Fill::Solid } else { Fill::Hollow };
            vec![Shape::Poly { pts, closed: true, fill }]
        }
        RelKind::Association | RelKind::Dependency => {
            let pts = [(0.0, 0.0), (10.0, 5.0), (0.0, 10.0)].iter().map(|&p| place(e, ed, (10.0, 5.0), p)).collect();
            vec![Shape::Poly { pts, closed: false, fill: Fill::None }]
        }
        RelKind::Nested => {
            let r0 = (0.0, 7.0);
            vec![
                Shape::Circle { c: place(s, sd, r0, (7.0, 7.0)), r: 6.5, fill: Fill::Hollow },
                Shape::Segment { a: place(s, sd, r0, (7.0, 3.5)), b: place(s, sd, r0, (7.0, 10.5)) },
                Shape::Segment { a: place(s, sd, r0, (3.5, 7.0)), b: place(s, sd, r0, (10.5, 7.0)) },
            ]
        }
    }
}

pub fn is_dashed(kind: RelKind) -> Option<(f64, f64)> {
    match kind {
        RelKind::Dependency | RelKind::Realization => Some((6.0, 4.0)),
        RelKind::Nested => Some((2.0, 3.0)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{cpp::CppParser, LanguageParser};

    fn near(a: Pt, b: Pt) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    #[test]
    fn triangle_tip_sits_on_path_end_and_diamond_on_start() {
        let p = Path::Line { a: (0.0, 0.0), b: (100.0, 0.0) };
        let Shape::Poly { pts, closed, fill } = &markers(RelKind::Inheritance, &p)[0] else { panic!() };
        assert!(*closed && *fill == Fill::Hollow);
        assert!(near(pts[1], (100.0, 0.0)), "tip at the end: {pts:?}");
        assert!(near(pts[0], (86.0, -7.0)) && near(pts[2], (86.0, 7.0)));
        let Shape::Poly { pts, fill, .. } = &markers(RelKind::Composition, &p)[0] else { panic!() };
        assert_eq!(*fill, Fill::Solid);
        assert!(near(pts[0], (0.0, 0.0)) && near(pts[2], (18.0, 0.0)), "{pts:?}");
        // rotated: a path going down puts the triangle above the end point
        let q = Path::Line { a: (0.0, 0.0), b: (0.0, 50.0) };
        let Shape::Poly { pts, .. } = &markers(RelKind::Inheritance, &q)[0] else { panic!() };
        assert!(near(pts[1], (0.0, 50.0)) && pts[0].1 < 50.0 && pts[2].1 < 50.0);
    }

    #[test]
    fn every_kind_has_finite_markers_including_self_loops() {
        let kinds = [RelKind::Inheritance, RelKind::Realization, RelKind::Composition, RelKind::Aggregation, RelKind::Association, RelKind::Dependency, RelKind::Nested];
        let paths = [
            Path::Line { a: (0.0, 0.0), b: (0.0, 0.0) }, // zero length must not give NaN
            Path::Loop { p0: (10.0, 16.0), c1: (62.0, 16.0), c2: (-16.0, -54.0), p3: (-16.0, 0.0) },
        ];
        for k in kinds {
            for p in &paths {
                for sh in markers(k, p) {
                    let ok = match sh {
                        Shape::Poly { pts, .. } => pts.iter().all(|q| q.0.is_finite() && q.1.is_finite()),
                        Shape::Circle { c, r, .. } => c.0.is_finite() && r > 0.0,
                        Shape::Segment { a, b } => a.0.is_finite() && b.1.is_finite(),
                    };
                    assert!(ok, "{k:?} {p:?}");
                }
            }
        }
        assert_eq!(paths[1].points(8).len(), 9);
        assert!(near(paths[1].points(8)[8], paths[1].end()));
    }

    #[test]
    fn labels_of_parallel_edges_do_not_overlap() {
        let d = crate::analyze::build(CppParser.parse(
            "class Canvas {}; class Window { Canvas canvas_; Canvas* mirror_; Canvas& other_; };",
            "t.hpp",
        ));
        let l = crate::layout::layout(&d);
        let rects: Vec<Rect> = edges(&d, &l).iter().map(|g| label_rect(g.label, &edge_label(&d.relations[g.rel]))).collect();
        assert_eq!(rects.len(), 3);
        for (i, &a) in rects.iter().enumerate() {
            for &b in &rects[i + 1..] {
                assert_eq!(overlap(a, b), 0.0, "{rects:?}");
            }
        }
    }

    #[test]
    fn edges_match_relations_and_separate_parallel_ones() {
        let d = crate::analyze::build(CppParser.parse(
            "class B; class A { B* b1; B& b2; A* self; }; class B : public A { A* a; };",
            "t.hpp",
        ));
        let l = crate::layout::layout(&d);
        let e = edges(&d, &l);
        assert_eq!(e.len(), d.relations.len());
        assert!(e.iter().any(|g| matches!(g.path, Path::Loop { .. })), "self reference");
        let svg_d: Vec<String> = e.iter().map(|g| g.path.d()).collect();
        assert!(svg_d.iter().all(|s| s.starts_with('M') && !s.contains("NaN")));
        assert!(e.iter().enumerate().all(|(i, g)| g.rel == i));
    }
}
