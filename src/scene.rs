//! Toolkit-independent drawing: turns a laid-out diagram plus a viewport into a
//! flat list of screen-space primitives. The native UI only has to map
//! [`Prim`]s onto its painter. Level of detail, culling, selection dimming,
//! colours, dashes and relationship markers are all decided here (and tested).

use crate::geometry::{self, Fill, Shape};
use crate::layout::{self, Layout, Placed, PAD, ROW_H};
use crate::model::*;
use crate::svg::hue_of;
use crate::view::{Minimap, Viewport};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    pub fn alpha(self, f: f32) -> Rgba {
        Rgba(self.0, self.1, self.2, (self.3 as f32 * f.clamp(0.0, 1.0)).round() as u8)
    }
    pub fn css(self) -> String {
        format!("rgba({},{},{},{:.3})", self.0, self.1, self.2, self.3 as f32 / 255.0)
    }
}

pub fn hsl(h: f32, s: f32, l: f32) -> Rgba {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgba(to(r), to(g), to(b), 255)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub bg: Rgba,
    pub node: Rgba,
    pub stroke: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub edge: Rgba,
    pub accent: Rgba,
}

impl Palette {
    pub fn new(dark: bool) -> Palette {
        if dark {
            Palette {
                dark,
                bg: Rgba(15, 23, 42, 255),
                node: Rgba(30, 41, 59, 255),
                stroke: Rgba(148, 163, 184, 255),
                text: Rgba(226, 232, 240, 255),
                muted: Rgba(148, 163, 184, 255),
                edge: Rgba(148, 163, 184, 255),
                accent: Rgba(96, 165, 250, 255),
            }
        } else {
            Palette {
                dark,
                bg: Rgba(248, 250, 252, 255),
                node: Rgba(255, 255, 255, 255),
                stroke: Rgba(71, 85, 105, 255),
                text: Rgba(15, 23, 42, 255),
                muted: Rgba(100, 116, 139, 255),
                edge: Rgba(71, 85, 105, 255),
                accent: Rgba(37, 99, 235, 255),
            }
        }
    }
    pub fn header(&self, ns: &str) -> Rgba {
        hsl(hue_of(ns) as f32, 0.55, if self.dark { 0.28 } else { 0.91 })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Center,
    Left,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Rect { x: f32, y: f32, w: f32, h: f32, radius: f32, fill: Rgba, stroke: Option<(Rgba, f32)> },
    Line { a: (f32, f32), b: (f32, f32), color: Rgba, width: f32 },
    /// Convex polygon; `closed == false` is an open polyline (arrow head) and is never filled.
    Poly { pts: Vec<(f32, f32)>, closed: bool, fill: Option<Rgba>, stroke: Rgba, width: f32 },
    Circle { c: (f32, f32), r: f32, fill: Option<Rgba>, stroke: Rgba, width: f32 },
    /// `(x, y)` is the vertical centre of the text; `size` in screen px, monospace unless `mono` is false.
    Text { x: f32, y: f32, anchor: Anchor, text: String, size: f32, color: Rgba, bold: bool, italic: bool, underline: bool, mono: bool },
}

pub struct Params<'a> {
    pub diagram: &'a Diagram,
    pub layout: &'a Layout,
    pub edges: &'a [geometry::EdgeGeom],
    pub vp: Viewport,
    /// Canvas size in screen px.
    pub view: (f32, f32),
    pub palette: Palette,
    pub hidden: &'a [RelKind],
    pub selected: Option<usize>,
}

/// Zoom thresholds (level of detail).
pub const ZOOM_NAMES: f64 = 0.4;
pub const ZOOM_MEMBERS: f64 = 0.7;
/// Below this zoom class boxes are plain tinted rectangles; between this and `ZOOM_MEMBERS` members are drawn as grey bars.
pub const ZOOM_BARS: f64 = 0.1;
pub const ZOOM_LABELS: f64 = 0.7;

fn f(v: f64) -> f32 {
    v as f32
}

/// Dashed polyline as separate segments (screen space).
pub fn dashed(pts: &[(f32, f32)], dash: f32, gap: f32, color: Rgba, width: f32, out: &mut Vec<Prim>) {
    let (mut on, mut left) = (true, dash);
    for w in pts.windows(2) {
        let (mut a, b) = (w[0], w[1]);
        let mut seg = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if seg < 1e-6 {
            continue;
        }
        let (ux, uy) = ((b.0 - a.0) / seg, (b.1 - a.1) / seg);
        while seg > 1e-4 {
            let step = left.min(seg);
            let e = (a.0 + ux * step, a.1 + uy * step);
            if on {
                out.push(Prim::Line { a, b: e, color, width });
            }
            a = e;
            seg -= step;
            left -= step;
            if left <= 1e-6 {
                on = !on;
                left = if on { dash } else { gap };
            }
        }
    }
}

fn node_screen_rect(vp: &Viewport, n: &Placed) -> (f32, f32, f32, f32) {
    let (x, y) = vp.to_screen((n.x, n.y));
    (f(x), f(y), f(n.w * vp.zoom), f(n.h * vp.zoom))
}

fn intersects(r: (f32, f32, f32, f32), view: (f32, f32), pad: f32) -> bool {
    r.0 + r.2 >= -pad && r.1 + r.3 >= -pad && r.0 <= view.0 + pad && r.1 <= view.1 + pad
}

pub fn build(p: &Params) -> Vec<Prim> {
    let (d, l, vp, pal) = (p.diagram, p.layout, p.vp, p.palette);
    let z = vp.zoom;
    let mut out: Vec<Prim> = Vec::new();

    let dim_mask: Option<Vec<bool>> = p.selected.map(|s| crate::view::neighbour_mask(d, s));
    let node_alpha = |i: usize| match &dim_mask {
        Some(m) if !m.get(i).copied().unwrap_or(false) => 0.16,
        _ => 1.0,
    };

    // ── edges (under nodes) ──
    for g in p.edges {
        let r = &d.relations[g.rel];
        if p.hidden.contains(&r.kind) {
            continue;
        }
        let pts_w = g.path.points(16);
        let pts: Vec<(f32, f32)> = pts_w.iter().map(|&q| {
            let s = vp.to_screen(q);
            (f(s.0), f(s.1))
        }).collect();
        let (minx, maxx) = pts.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.0), a.1.max(q.0)));
        let (miny, maxy) = pts.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q.1), a.1.max(q.1)));
        if !intersects((minx - 30.0, miny - 30.0, maxx - minx + 60.0, maxy - miny + 60.0), p.view, 0.0) {
            continue;
        }
        let incident = p.selected.map_or(false, |s| r.from == s || r.to == s);
        let (color, width) = match p.selected {
            Some(_) if incident => (pal.accent, 2.2),
            Some(_) => (pal.edge.alpha(0.16), 1.3),
            None => (pal.edge, 1.3),
        };
        match geometry::is_dashed(r.kind) {
            Some((da, ga)) => dashed(&pts, f(da * z).max(2.0), f(ga * z).max(1.5), color, width, &mut out),
            None => out.extend(pts.windows(2).map(|w| Prim::Line { a: w[0], b: w[1], color, width })),
        }
        for sh in geometry::markers(r.kind, &g.path) {
            let m = |q: geometry::Pt| {
                let s = vp.to_screen(q);
                (f(s.0), f(s.1))
            };
            let fill_of = |fl: Fill| match fl {
                Fill::None => None,
                Fill::Hollow => Some(pal.node.alpha(if p.selected.is_some() && !incident { 0.16 } else { 1.0 })),
                Fill::Solid => Some(color),
            };
            match sh {
                Shape::Poly { pts, closed, fill } => out.push(Prim::Poly { pts: pts.into_iter().map(m).collect(), closed, fill: fill_of(fill), stroke: color, width: 1.3 }),
                Shape::Circle { c, r, fill } => out.push(Prim::Circle { c: m(c), r: f(r * z), fill: fill_of(fill), stroke: color, width: 1.3 }),
                Shape::Segment { a, b } => out.push(Prim::Line { a: m(a), b: m(b), color, width: 1.3 }),
            }
        }
        if z >= ZOOM_LABELS {
            let text = geometry::edge_label(r);
            if !text.is_empty() {
                let s = vp.to_screen(g.label);
                out.push(Prim::Text { x: f(s.0), y: f(s.1), anchor: Anchor::Center, text, size: f(10.0 * z), color: if incident || p.selected.is_none() { pal.muted } else { pal.muted.alpha(0.16) }, bold: false, italic: false, underline: false, mono: true });
            }
        }
    }

    // ── nodes ──
    for (i, c) in d.classes.iter().enumerate() {
        let n = &l.nodes[i];
        let (x, y, w, h) = node_screen_rect(&vp, n);
        if !intersects((x, y, w, h), p.view, 2.0) {
            continue;
        }
        let a = node_alpha(i);
        let selected = p.selected == Some(i);
        let stroke_c = if selected { pal.accent } else { pal.stroke.alpha(a) };
        let stroke_w = if selected { 2.6 } else { 1.2 };
        let hh = f(layout::header_height(c) * z);
        out.push(Prim::Rect { x, y, w, h, radius: f(4.0 * z), fill: pal.node.alpha(a), stroke: None });
        out.push(Prim::Rect { x, y, w, h: hh, radius: f(4.0 * z), fill: pal.header(&c.namespace).alpha(a), stroke: None });
        if z < ZOOM_NAMES {
            // far away: tint the body with the namespace colour so classes are not blank white boxes
            out.push(Prim::Rect { x, y: y + hh, w, h: (h - hh).max(0.0), radius: 0.0, fill: pal.header(&c.namespace).alpha(0.55 * a), stroke: None });
        }
        if c.external && !selected {
            let (r, b) = ((x + w, y + h), (x, y));
            let ring = [(b.0, b.1), (r.0, b.1), (r.0, r.1), (b.0, r.1), (b.0, b.1)];
            dashed(&ring, f(5.0 * z).max(2.0), f(3.0 * z).max(1.5), stroke_c, stroke_w, &mut out);
        } else {
            out.push(Prim::Rect { x, y, w, h, radius: f(4.0 * z), fill: Rgba(0, 0, 0, 0), stroke: Some((stroke_c, stroke_w)) });
        }
        let cx = x + w / 2.0;
        if z >= ZOOM_NAMES {
            let stereo = if c.external { Some("external") } else { c.kind.stereotype() };
            let mut name_y = 15.0;
            if let Some(st) = stereo {
                out.push(Prim::Text { x: cx, y: y + f(11.0 * z), anchor: Anchor::Center, text: format!("«{st}»"), size: f(10.0 * z), color: pal.muted.alpha(a), bold: false, italic: false, underline: false, mono: true });
                name_y = 27.0;
            }
            out.push(Prim::Text {
                x: cx,
                y: y + f(name_y * z),
                anchor: Anchor::Center,
                text: c.display_name(),
                size: f(13.0 * z),
                color: pal.text.alpha(a),
                bold: true,
                italic: c.is_abstract && c.kind != Kind::Interface,
                underline: false,
                mono: true,
            });
        }
        if z < ZOOM_BARS {
            continue;
        }
        let mut ry = layout::header_height(c);
        for (rows, is_method) in [(layout::attribute_rows(c), false), (layout::method_rows(c), true)] {
            if rows.is_empty() {
                continue;
            }
            let sy = y + f(ry * z);
            out.push(Prim::Line { a: (x, sy), b: (x + w, sy), color: pal.stroke.alpha(a), width: 1.0 });
            ry += 4.0;
            for (label, is_static, is_abs) in rows {
                if z >= ZOOM_MEMBERS {
                    out.push(Prim::Text {
                        x: x + f(PAD * z),
                        y: y + f((ry + ROW_H / 2.0) * z),
                        anchor: Anchor::Left,
                        text: label,
                        size: f(12.0 * z),
                        color: pal.text.alpha(a),
                        bold: false,
                        italic: is_abs && is_method,
                        underline: is_static,
                        mono: true,
                    });
                } else {
                    // too small to read: a grey bar as long as the text would be
                    let len = (label.chars().count() as f64 * layout::CHAR_W).min(n.w - 2.0 * PAD);
                    out.push(Prim::Rect {
                        x: x + f(PAD * z),
                        y: y + f((ry + ROW_H / 2.0) * z) - f(2.5 * z).max(0.75),
                        w: f(len * z).max(1.0),
                        h: f(5.0 * z).max(1.5),
                        radius: 1.0,
                        fill: pal.muted.alpha(0.5 * a),
                        stroke: None,
                    });
                }
                ry += ROW_H;
            }
            ry += 4.0;
        }
    }
    out
}

/// Overview map in its own coordinates (`size` px, origin top-left): background, class boxes and the visible-area frame.
pub fn build_minimap(d: &Diagram, l: &Layout, vp: &Viewport, view: (f32, f32), size: (f32, f32), pal: &Palette) -> Vec<Prim> {
    let mm = Minimap::new((l.width, l.height), (size.0 as f64, size.1 as f64), 6.0);
    let mut out = vec![Prim::Rect { x: 0.0, y: 0.0, w: size.0, h: size.1, radius: 6.0, fill: pal.node.alpha(0.92), stroke: Some((pal.stroke.alpha(0.6), 1.0)) }];
    for (i, c) in d.classes.iter().enumerate() {
        let n = &l.nodes[i];
        let (x, y) = mm.to_mini((n.x, n.y));
        out.push(Prim::Rect { x: f(x), y: f(y), w: f((n.w * mm.scale).max(1.5)), h: f((n.h * mm.scale).max(1.5)), radius: 0.0, fill: hsl(hue_of(&c.namespace) as f32, 0.55, if pal.dark { 0.45 } else { 0.7 }), stroke: None });
    }
    let vis = vp.visible_world((view.0 as f64, view.1 as f64));
    let (x, y) = mm.to_mini((vis.x, vis.y));
    out.push(Prim::Rect { x: f(x), y: f(y), w: f(vis.w * mm.scale), h: f(vis.h * mm.scale), radius: 0.0, fill: pal.accent.alpha(0.12), stroke: Some((pal.accent, 1.5)) });
    out
}

/// Primitives as a standalone SVG (for tests and visual checks; not the export format).
pub fn to_svg(prims: &[Prim], w: f32, h: f32, bg: Rgba) -> String {
    use std::fmt::Write;
    let mut s = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="{}"/>"#, bg.css());
    for p in prims {
        match p {
            Prim::Rect { x, y, w, h, radius, fill, stroke } => {
                let st = stroke.map_or(String::new(), |(c, sw)| format!(r#" stroke="{}" stroke-width="{sw}""#, c.css()));
                let _ = write!(s, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{radius}" fill="{}"{st}/>"#, fill.css());
            }
            Prim::Line { a, b, color, width } => {
                let _ = write!(s, r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{}" stroke-width="{width}"/>"#, a.0, a.1, b.0, b.1, color.css());
            }
            Prim::Poly { pts, closed, fill, stroke, width } => {
                let pts_s: Vec<String> = pts.iter().map(|q| format!("{},{}", q.0, q.1)).collect();
                let tag = if *closed { "polygon" } else { "polyline" };
                let _ = write!(s, r#"<{tag} points="{}" fill="{}" stroke="{}" stroke-width="{width}"/>"#, pts_s.join(" "), fill.map_or("none".to_string(), |c| c.css()), stroke.css());
            }
            Prim::Circle { c, r, fill, stroke, width } => {
                let _ = write!(s, r#"<circle cx="{}" cy="{}" r="{r}" fill="{}" stroke="{}" stroke-width="{width}"/>"#, c.0, c.1, fill.map_or("none".to_string(), |c| c.css()), stroke.css());
            }
            Prim::Text { x, y, anchor, text, size, color, bold, italic, underline, .. } => {
                let anc = if *anchor == Anchor::Center { "middle" } else { "start" };
                let _ = write!(
                    s,
                    r#"<text x="{x}" y="{y}" text-anchor="{anc}" dominant-baseline="central" font-family="monospace" font-size="{size}" fill="{}"{}{}{}>{}</text>"#,
                    color.css(),
                    if *bold { r#" font-weight="bold""# } else { "" },
                    if *italic { r#" font-style="italic""# } else { "" },
                    if *underline { r#" text-decoration="underline""# } else { "" },
                    crate::svg::esc(text)
                );
            }
        }
    }
    s.push_str("</svg>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{cpp::CppParser, LanguageParser};

    fn setup() -> (Diagram, Layout, Vec<geometry::EdgeGeom>) {
        let d = crate::analyze::build(CppParser.parse(
            "namespace n { class Base { public: virtual void f()=0; static int count; }; class Mid : public Base { Leaf* l; Mid* self; }; class Leaf { int x; }; class Alone {}; struct S {}; }",
            "t.hpp",
        ));
        let l = crate::layout::layout(&d);
        let e = geometry::edges(&d, &l);
        (d, l, e)
    }

    fn params<'a>(d: &'a Diagram, l: &'a Layout, e: &'a [geometry::EdgeGeom], zoom: f64, hidden: &'a [RelKind], sel: Option<usize>) -> Params<'a> {
        Params { diagram: d, layout: l, edges: e, vp: Viewport { zoom, pan: (10.0, 10.0) }, view: (2000.0, 2000.0), palette: Palette::new(false), hidden, selected: sel }
    }

    fn texts(p: &[Prim]) -> Vec<&str> {
        p.iter().filter_map(|x| if let Prim::Text { text, .. } = x { Some(text.as_str()) } else { None }).collect()
    }

    #[test]
    fn hsl_matches_known_colours() {
        assert_eq!(hsl(0.0, 1.0, 0.5), Rgba(255, 0, 0, 255));
        assert_eq!(hsl(120.0, 1.0, 0.5), Rgba(0, 255, 0, 255));
        assert_eq!(hsl(240.0, 1.0, 0.5), Rgba(0, 0, 255, 255));
        assert_eq!(hsl(0.0, 0.0, 1.0), Rgba(255, 255, 255, 255));
        assert_eq!(hsl(360.0, 1.0, 0.5), hsl(0.0, 1.0, 0.5));
    }

    #[test]
    fn level_of_detail_follows_zoom() {
        let (d, l, e) = setup();
        let full = build(&params(&d, &l, &e, 1.0, &[], None));
        let t = texts(&full);
        assert!(t.contains(&"Mid") && t.contains(&"«struct»") && t.iter().any(|s| s.contains("count")), "{t:?}");
        let mid = build(&params(&d, &l, &e, 0.6, &[], None));
        let t = texts(&mid);
        assert!(t.contains(&"Mid") && !t.iter().any(|s| s.contains("count")), "names but no members: {t:?}");
        let far = build(&params(&d, &l, &e, 0.2, &[], None));
        assert!(texts(&far).is_empty(), "no text when zoomed far out");
        assert!(far.iter().any(|p| matches!(p, Prim::Rect { .. })), "boxes remain");
    }

    #[test]
    fn hidden_relation_kinds_are_not_drawn() {
        let (d, l, e) = setup();
        let count = |h: &[RelKind]| build(&params(&d, &l, &e, 1.0, h, None)).iter().filter(|p| matches!(p, Prim::Poly { .. } | Prim::Circle { .. })).count();
        let all = count(&[]);
        assert!(all >= 3, "inheritance triangle + aggregation diamond(s): {all}");
        assert!(count(&[RelKind::Inheritance]) < all);
        assert_eq!(count(&RelKind::ALL), 0);
    }

    #[test]
    fn selection_highlights_neighbours_and_dims_the_rest() {
        let (d, l, e) = setup();
        let mid = d.classes.iter().position(|c| c.name == "Mid").unwrap();
        let p = build(&params(&d, &l, &e, 1.0, &[], Some(mid)));
        let pal = Palette::new(false);
        assert!(p.iter().any(|x| matches!(x, Prim::Rect { stroke: Some((c, w)), .. } if *c == pal.accent && *w > 2.5)), "selected outline");
        assert!(p.iter().any(|x| matches!(x, Prim::Line { color, width, .. } if *color == pal.accent && *width > 2.0)), "incident edge");
        let alone_hdr = pal.header("n").alpha(0.16);
        assert!(p.iter().any(|x| matches!(x, Prim::Rect { fill, .. } if *fill == alone_hdr)), "unrelated class dimmed");
    }

    #[test]
    fn offscreen_nodes_are_culled() {
        let (d, l, e) = setup();
        let mut pr = params(&d, &l, &e, 1.0, &[], None);
        pr.vp.pan = (-100000.0, -100000.0);
        assert!(build(&pr).is_empty());
    }

    #[test]
    fn dashes_alternate_and_cover_the_length() {
        let mut out = vec![];
        dashed(&[(0.0, 0.0), (100.0, 0.0)], 10.0, 5.0, Rgba(0, 0, 0, 255), 1.0, &mut out);
        assert_eq!(out.len(), 7, "{out:?}"); // 10 on /5 off ×6 + trailing 10
        let Prim::Line { a, b, .. } = &out[1] else { panic!() };
        assert!((a.0 - 15.0).abs() < 1e-3 && (b.0 - 25.0).abs() < 1e-3);
    }

    #[test]
    fn minimap_and_svg_dump_are_well_formed() {
        let (d, l, _) = setup();
        let vp = Viewport::fit((l.width, l.height), (800.0, 600.0), 20.0);
        let m = build_minimap(&d, &l, &vp, (800.0, 600.0), (200.0, 140.0), &Palette::new(true));
        assert_eq!(m.len(), d.classes.len() + 2);
        let svg = to_svg(&m, 200.0, 140.0, Rgba(0, 0, 0, 255));
        assert!(svg.starts_with("<svg") && svg.ends_with("</svg>") && !svg.contains("NaN"));
        if let Ok(dir) = std::env::var("UMLSCOPE_SCENE_OUT") {
            let (d, l, e) = (&d, &l, geometry::edges(&d, &l));
            for (name, z) in [("full", 1.0), ("mid", 0.6), ("far", 0.25)] {
                let pr = Params { diagram: d, layout: l, edges: &e, vp: Viewport { zoom: z, pan: (20.0, 20.0) }, view: (900.0, 600.0), palette: Palette::new(false), hidden: &[], selected: None };
                let _ = std::fs::write(format!("{dir}/scene_{name}.svg"), to_svg(&build(&pr), 900.0, 600.0, Palette::new(false).bg));
            }
        }
    }
    /// Visual check helper: `UMLSCOPE_SCENE_OUT=/dir cargo test dump_examples` writes SVGs of the sample projects.
    #[test]
    fn dump_examples() {
        let Ok(dir) = std::env::var("UMLSCOPE_SCENE_OUT") else { return };
        for (name, src, sel) in [("cpp", "examples/cpp_sample", "Canvas"), ("java", "examples/java_sample", "Product")] {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(src);
            let out = crate::generate_with(&root, &crate::Options { dependencies: true, backend: crate::Backend::Builtin }).unwrap();
            let e = geometry::edges(&out.diagram, &out.layout);
            let sel_i = out.diagram.classes.iter().position(|c| c.name == sel);
            for (tag, z, s) in [("full", 1.0, None), ("sel", 0.8, sel_i), ("far", 0.3, None)] {
                let vp = Viewport { zoom: z, pan: (20.0, 20.0) };
                let pr = Params { diagram: &out.diagram, layout: &out.layout, edges: &e, vp, view: (1400.0, 900.0), palette: Palette::new(false), hidden: &[], selected: s };
                let _ = std::fs::write(format!("{dir}/{name}_{tag}.svg"), to_svg(&build(&pr), 1400.0, 900.0, Palette::new(false).bg));
            }
        }
    }
    #[test]
    fn far_away_classes_are_tinted_and_show_member_bars() {
        let (d, l, e) = setup();
        let pal = Palette::new(false);
        let far = build(&params(&d, &l, &e, 0.25, &[], None));
        let tinted = far.iter().filter(|p| matches!(p, Prim::Rect { fill, radius, .. } if *radius == 0.0 && fill.3 > 0 && fill.3 < 255 && *fill == pal.header("n").alpha(0.55))).count();
        assert_eq!(tinted, d.classes.len(), "every box body is tinted");
        let bars = far.iter().filter(|p| matches!(p, Prim::Rect { fill, radius, .. } if *radius == 1.0 && fill.0 == pal.muted.0)).count();
        let members: usize = d.classes.iter().map(|c| layout::attribute_rows(c).len() + layout::method_rows(c).len()).sum();
        assert_eq!(bars, members, "one bar per member row");
        let tiny = build(&params(&d, &l, &e, 0.05, &[], None));
        assert!(!tiny.iter().any(|p| matches!(p, Prim::Rect { radius, .. } if *radius == 1.0)), "no bars when boxes are tiny");
        let near = build(&params(&d, &l, &e, 1.0, &[], None));
        assert!(!near.iter().any(|p| matches!(p, Prim::Rect { radius, .. } if *radius == 1.0)), "text, not bars, when readable");
    }
}
