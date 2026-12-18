//! UI-toolkit-independent view logic for the native app: pan/zoom transform,
//! fit/focus, minimap mapping, hit-testing, neighbour highlighting and search.

use crate::geometry::{EdgeGeom, Pt};
use crate::layout::{Layout, Placed};
use crate::model::Diagram;

pub const MIN_ZOOM: f64 = 0.02;
pub const MAX_ZOOM: f64 = 4.0;

/// `screen = world * zoom + pan`, with screen coordinates relative to the canvas origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub zoom: f64,
    pub pan: Pt,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport { zoom: 1.0, pan: (0.0, 0.0) }
    }
}

impl Viewport {
    pub fn to_screen(&self, w: Pt) -> Pt {
        (w.0 * self.zoom + self.pan.0, w.1 * self.zoom + self.pan.1)
    }
    pub fn to_world(&self, s: Pt) -> Pt {
        ((s.0 - self.pan.0) / self.zoom, (s.1 - self.pan.1) / self.zoom)
    }
    pub fn pan_by(&mut self, dx: f64, dy: f64) {
        self.pan.0 += dx;
        self.pan.1 += dy;
    }
    /// Multiply the zoom by `factor`, keeping the world point under `anchor` (screen) fixed.
    pub fn zoom_at(&mut self, anchor: Pt, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let w = self.to_world(anchor);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.pan = (anchor.0 - w.0 * self.zoom, anchor.1 - w.1 * self.zoom);
    }
    /// Set an absolute zoom around the centre of a `view`-sized canvas.
    pub fn set_zoom_centered(&mut self, view: Pt, zoom: f64) {
        let c = (view.0 / 2.0, view.1 / 2.0);
        self.zoom_at(c, zoom.clamp(MIN_ZOOM, MAX_ZOOM) / self.zoom);
    }
    /// Zoom/pan so the whole `content` fits in `view` with a margin, centred. Never magnifies beyond 1.5×.
    pub fn fit(content: Pt, view: Pt, margin: f64) -> Viewport {
        let (cw, ch) = (content.0.max(1.0), content.1.max(1.0));
        let (vw, vh) = ((view.0 - 2.0 * margin).max(1.0), (view.1 - 2.0 * margin).max(1.0));
        let zoom = (vw / cw).min(vh / ch).clamp(MIN_ZOOM, 1.5);
        Viewport { zoom, pan: ((view.0 - cw * zoom) / 2.0, (view.1 - ch * zoom) / 2.0) }
    }
    /// Centre a node in the view, zooming in to at least `min_zoom`.
    pub fn focus(&mut self, node: &Placed, view: Pt, min_zoom: f64) {
        self.zoom = self.zoom.max(min_zoom).clamp(MIN_ZOOM, MAX_ZOOM);
        let c = (node.x + node.w / 2.0, node.y + node.h / 2.0);
        self.pan = (view.0 / 2.0 - c.0 * self.zoom, view.1 / 2.0 - c.1 * self.zoom);
    }
    /// The part of the world currently visible in a `view`-sized canvas.
    pub fn visible_world(&self, view: Pt) -> Placed {
        let (x, y) = self.to_world((0.0, 0.0));
        Placed { x, y, w: view.0 / self.zoom, h: view.1 / self.zoom }
    }
}

/// Maps the whole diagram into a small overview rectangle: `mini = world * scale + offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Minimap {
    pub scale: f64,
    pub offset: Pt,
}

impl Minimap {
    pub fn new(content: Pt, size: Pt, pad: f64) -> Minimap {
        let (cw, ch) = (content.0.max(1.0), content.1.max(1.0));
        let scale = ((size.0 - 2.0 * pad).max(1.0) / cw).min((size.1 - 2.0 * pad).max(1.0) / ch);
        Minimap { scale, offset: ((size.0 - cw * scale) / 2.0, (size.1 - ch * scale) / 2.0) }
    }
    pub fn to_mini(&self, w: Pt) -> Pt {
        (w.0 * self.scale + self.offset.0, w.1 * self.scale + self.offset.1)
    }
    pub fn to_world(&self, m: Pt) -> Pt {
        ((m.0 - self.offset.0) / self.scale, (m.1 - self.offset.1) / self.scale)
    }
}

/// Topmost node containing the world point.
pub fn hit_node(l: &Layout, w: Pt) -> Option<usize> {
    l.nodes.iter().rposition(|n| w.0 >= n.x && w.0 <= n.x + n.w && w.1 >= n.y && w.1 <= n.y + n.h)
}

fn seg_dist(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-12 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) };
    ((p.0 - (a.0 + t * dx)).powi(2) + (p.1 - (a.1 + t * dy)).powi(2)).sqrt()
}

/// Relation (index into `Diagram::relations`) whose line passes within `tol` world units of the point.
pub fn hit_edge(edges: &[EdgeGeom], w: Pt, tol: f64) -> Option<usize> {
    edges
        .iter()
        .filter_map(|g| {
            let pts = g.path.points(16);
            let d = pts.windows(2).map(|s| seg_dist(w, s[0], s[1])).fold(f64::INFINITY, f64::min);
            (d <= tol).then_some((g.rel, d))
        })
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(r, _)| r)
}

/// `mask[i]` is true for `sel` and every class directly related to it.
pub fn neighbour_mask(d: &Diagram, sel: usize) -> Vec<bool> {
    let mut m = vec![false; d.classes.len()];
    if sel < m.len() {
        m[sel] = true;
    }
    for r in &d.relations {
        if r.from == sel && r.to < m.len() {
            m[r.to] = true;
        } else if r.to == sel && r.from < m.len() {
            m[r.from] = true;
        }
    }
    m
}

/// Class indices matching `q` (case-insensitive), best matches first: exact, prefix, substring of the name, then of the qualified name.
pub fn search(d: &Diagram, q: &str) -> Vec<usize> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let mut hits: Vec<(u8, usize)> = d
        .classes
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let (n, qn) = (c.display_name().to_lowercase(), c.qname.to_lowercase());
            let rank = if n == q || c.name.to_lowercase() == q {
                0
            } else if n.starts_with(&q) {
                1
            } else if n.contains(&q) {
                2
            } else if qn.contains(&q) {
                3
            } else {
                return None;
            };
            Some((rank, i))
        })
        .collect();
    hits.sort();
    hits.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{cpp::CppParser, LanguageParser};

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn transforms_round_trip_and_zoom_keeps_the_anchor() {
        let mut v = Viewport { zoom: 0.7, pan: (13.0, -40.0) };
        let w = (123.0, 456.0);
        let s = v.to_screen(w);
        let b = v.to_world(s);
        assert!(near(b.0, w.0) && near(b.1, w.1));
        let anchor = (300.0, 200.0);
        let under = v.to_world(anchor);
        v.zoom_at(anchor, 1.8);
        let after = v.to_world(anchor);
        assert!(near(under.0, after.0) && near(under.1, after.1));
        assert!(near(v.zoom, 0.7 * 1.8));
    }

    #[test]
    fn zoom_is_clamped_and_bad_factors_ignored() {
        let mut v = Viewport::default();
        v.zoom_at((0.0, 0.0), 1e9);
        assert!(near(v.zoom, MAX_ZOOM));
        v.zoom_at((0.0, 0.0), 1e-12);
        assert!(near(v.zoom, MIN_ZOOM));
        let before = v;
        v.zoom_at((0.0, 0.0), f64::NAN);
        v.zoom_at((0.0, 0.0), -2.0);
        assert_eq!(v, before);
        v.set_zoom_centered((800.0, 600.0), 1.0);
        assert!(near(v.zoom, 1.0));
    }

    #[test]
    fn fit_centres_content_and_never_over_magnifies() {
        let v = Viewport::fit((1000.0, 500.0), (500.0, 500.0), 20.0);
        assert!(near(v.zoom, 0.46));
        let tl = v.to_screen((0.0, 0.0));
        let br = v.to_screen((1000.0, 500.0));
        assert!(near(tl.0, 20.0) && near(br.0, 480.0), "{tl:?} {br:?}");
        assert!(near((tl.1 + br.1) / 2.0, 250.0), "vertically centred");
        assert!(near(Viewport::fit((10.0, 10.0), (800.0, 600.0), 20.0).zoom, 1.5));
        let tiny = Viewport::fit((0.0, 0.0), (0.0, 0.0), 50.0);
        assert!(tiny.zoom.is_finite() && tiny.pan.0.is_finite());
    }

    #[test]
    fn focus_centres_node_and_visible_world_is_consistent() {
        let mut v = Viewport { zoom: 0.3, pan: (0.0, 0.0) };
        let n = Placed { x: 400.0, y: 200.0, w: 100.0, h: 60.0 };
        v.focus(&n, (800.0, 600.0), 0.8);
        assert!(near(v.zoom, 0.8));
        let c = v.to_screen((450.0, 230.0));
        assert!(near(c.0, 400.0) && near(c.1, 300.0));
        let vis = v.visible_world((800.0, 600.0));
        assert!(near(vis.w, 1000.0) && near(vis.h, 750.0));
        assert!(near(vis.x + vis.w / 2.0, 450.0));
    }

    #[test]
    fn minimap_maps_both_ways() {
        let m = Minimap::new((2000.0, 1000.0), (200.0, 120.0), 6.0);
        assert!(near(m.scale, 0.094));
        let p = (1234.0, 567.0);
        let q = m.to_world(m.to_mini(p));
        assert!(near(q.0, p.0) && near(q.1, p.1));
        let (a, b) = (m.to_mini((0.0, 0.0)), m.to_mini((2000.0, 1000.0)));
        assert!(a.0 >= 6.0 - 1e-9 && b.0 <= 194.0 + 1e-9 && a.1 >= 0.0 && b.1 <= 120.0);
    }

    fn sample() -> (Diagram, Layout) {
        let d = crate::analyze::build(CppParser.parse(
            "namespace n { class Base {}; class Mid : public Base { Leaf* l; }; class Leaf {}; class Alone {}; }",
            "t.hpp",
        ));
        let l = crate::layout::layout(&d);
        (d, l)
    }

    #[test]
    fn hit_testing_nodes_and_edges() {
        let (d, l) = sample();
        let i = d.classes.iter().position(|c| c.name == "Mid").unwrap();
        let n = l.nodes[i];
        assert_eq!(hit_node(&l, (n.x + n.w / 2.0, n.y + 5.0)), Some(i));
        assert_eq!(hit_node(&l, (-500.0, -500.0)), None);
        let e = crate::geometry::edges(&d, &l);
        let g = &e[0];
        let (a, b) = (g.path.start(), g.path.end());
        let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        assert_eq!(hit_edge(&e, mid, 3.0), Some(g.rel));
        assert_eq!(hit_edge(&e, (mid.0 + 500.0, mid.1 + 500.0), 3.0), None);
    }

    #[test]
    fn neighbours_and_search() {
        let (d, _) = sample();
        let idx = |n: &str| d.classes.iter().position(|c| c.name == n).unwrap();
        let m = neighbour_mask(&d, idx("Mid"));
        assert!(m[idx("Mid")] && m[idx("Base")] && m[idx("Leaf")] && !m[idx("Alone")]);
        assert_eq!(neighbour_mask(&d, 999).iter().filter(|b| **b).count(), 0);
        let s = search(&d, "  MID ");
        assert_eq!(s[0], idx("Mid"));
        let s = search(&d, "a");
        assert!(s.len() >= 3);
        assert_eq!(d.classes[s[0]].name, "Alone", "prefix match ranks first: {s:?}");
        assert!(search(&d, "n::le").contains(&idx("Leaf")), "qualified-name match");
        assert!(search(&d, "").is_empty() && search(&d, "zzz").is_empty());
    }
}
