//! SVG renderer. The same output is used for CLI export and embedded in the
//! GUI. Colours come from `--u-*` CSS variables with light-theme fallbacks, so
//! the page can re-theme it without re-rendering.

use crate::layout::*;
use crate::model::*;
use std::fmt::Write;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 32 && c != '\n' && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

pub fn hue_of(ns: &str) -> u32 {
    if ns.is_empty() {
        return 215;
    }
    let mut h: u32 = 2166136261;
    for b in ns.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    (h % 360) as u32
}

const CSS: &str = r#"
.u-svg{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,'Liberation Mono',monospace;font-size:12px}
.u-box{fill:var(--u-node,#fff);stroke:var(--u-stroke,#475569);stroke-width:1.2}
.u-hdr{fill:hsl(var(--h,215),55%,var(--u-hl,91%));stroke:var(--u-stroke,#475569);stroke-width:1.2}
.u-name{font-weight:700;font-size:13px;fill:var(--u-text,#0f172a)}
.u-stereo{font-size:10px;fill:var(--u-muted,#64748b)}
.u-mem{fill:var(--u-text,#0f172a)}
.u-sep{stroke:var(--u-stroke,#475569);stroke-width:1}
.u-abs{font-style:italic}
.u-static{text-decoration:underline}
.u-ext .u-box,.u-ext .u-hdr{stroke-dasharray:5 3}
.u-edge path.u-line{fill:none;stroke:var(--u-edge,#475569);stroke-width:1.3}
.u-edge.k-dependency path.u-line,.u-edge.k-realization path.u-line{stroke-dasharray:6 4}
.u-edge.k-nested path.u-line{stroke-dasharray:2 3}
.u-edge path.u-hit{fill:none;stroke:transparent;stroke-width:12}
.u-elabel{font-size:10px;fill:var(--u-muted,#64748b)}
.u-mk-line{stroke:var(--u-edge,#475569);stroke-width:1.3;fill:none}
.u-mk-white{fill:var(--u-node,#fff);stroke:var(--u-edge,#475569);stroke-width:1.3}
.u-mk-solid{fill:var(--u-edge,#475569);stroke:var(--u-edge,#475569);stroke-width:1.3}
.u-node{cursor:pointer}
.u-dim{opacity:.16}
.u-sel>.u-box,.u-sel>.u-hdr{stroke:var(--u-accent,#2563eb);stroke-width:2.6}
.u-edge.u-hl path.u-line{stroke:var(--u-accent,#2563eb);stroke-width:2.2}
"#;

const DEFS: &str = r#"<defs>
<marker id="u-tri" markerUnits="userSpaceOnUse" markerWidth="16" markerHeight="16" refX="14" refY="7" orient="auto" overflow="visible"><path class="u-mk-white" d="M0,0 L14,7 L0,14 Z"/></marker>
<marker id="u-dia-solid" markerUnits="userSpaceOnUse" markerWidth="20" markerHeight="16" refX="0" refY="7" orient="auto" overflow="visible"><path class="u-mk-solid" d="M0,7 L9,1 L18,7 L9,13 Z"/></marker>
<marker id="u-dia-hollow" markerUnits="userSpaceOnUse" markerWidth="20" markerHeight="16" refX="0" refY="7" orient="auto" overflow="visible"><path class="u-mk-white" d="M0,7 L9,1 L18,7 L9,13 Z"/></marker>
<marker id="u-arrow" markerUnits="userSpaceOnUse" markerWidth="12" markerHeight="12" refX="10" refY="5" orient="auto" overflow="visible"><path class="u-mk-line" d="M0,0 L10,5 L0,10"/></marker>
<marker id="u-nest" markerUnits="userSpaceOnUse" markerWidth="16" markerHeight="16" refX="0" refY="7" orient="auto" overflow="visible"><circle class="u-mk-white" cx="7" cy="7" r="6.5"/><path class="u-mk-line" d="M7,3.5 V10.5 M3.5,7 H10.5"/></marker>
</defs>"#;

pub fn render(d: &Diagram, l: &Layout) -> String {
    let (w, h) = (l.width.max(200.0), l.height.max(120.0));
    let mut s = String::with_capacity(64 * 1024);
    let _ = write!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" class="u-svg" viewBox="0 0 {w:.0} {h:.0}" width="{w:.0}" height="{h:.0}" data-w="{w:.0}" data-h="{h:.0}"><style>{CSS}</style>{DEFS}<g id="vp">"#
    );

    // edges first (under nodes)
    for (r, g) in d.relations.iter().zip(crate::geometry::edges(d, l)) {
        let path = g.path.d();
        let (lx, ly) = g.label;
        let (mk_start, mk_end) = match r.kind {
            RelKind::Inheritance | RelKind::Realization => ("", "url(#u-tri)"),
            RelKind::Composition => ("url(#u-dia-solid)", ""),
            RelKind::Aggregation => ("url(#u-dia-hollow)", ""),
            RelKind::Association | RelKind::Dependency => ("", "url(#u-arrow)"),
            RelKind::Nested => ("url(#u-nest)", ""),
        };
        let mut attrs = String::new();
        if !mk_start.is_empty() {
            let _ = write!(attrs, r#" marker-start="{mk_start}""#);
        }
        if !mk_end.is_empty() {
            let _ = write!(attrs, r#" marker-end="{mk_end}""#);
        }
        let (fa, fb) = (&d.classes[r.from], &d.classes[r.to]);
        let _ = write!(
            s,
            r#"<g class="u-edge k-{k}" data-from="{f}" data-to="{t}"><title>{fa} → {fb} ({k}{lab})</title><path class="u-hit" d="{path}"/><path class="u-line" d="{path}"{attrs}/>"#,
            k = r.kind.name(),
            f = esc(&fa.qname),
            t = esc(&fb.qname),
            fa = esc(&fa.name),
            fb = esc(&fb.name),
            lab = if r.label.is_empty() { String::new() } else { format!(": {}", esc(&r.label)) },
        );
        let text = crate::geometry::edge_label(r);
        if !text.is_empty() {
            let _ = write!(s, r#"<text class="u-elabel" x="{lx:.1}" y="{ly:.1}" text-anchor="middle">{}</text>"#, esc(&text));
        }
        s.push_str("</g>");
    }

    // nodes
    for (i, c) in d.classes.iter().enumerate() {
        let p = l.nodes[i];
        let hh = header_height(c);
        let hue = hue_of(&c.namespace);
        let loc = if c.external {
            "external (not defined in scanned sources)".to_string()
        } else {
            format!("{}:{}", c.file, c.line)
        };
        let _ = write!(
            s,
            r#"<g class="u-node{ext}" data-id="{id}" data-idx="{i}" style="--h:{hue}" transform="translate({x:.1},{y:.1})"><title>{qn} — {loc}</title><rect class="u-box" width="{w:.0}" height="{h:.0}" rx="4"/><rect class="u-hdr" width="{w:.0}" height="{hh:.0}" rx="4"/>"#,
            ext = if c.external { " u-ext" } else { "" },
            id = esc(&c.qname),
            qn = esc(&c.qname),
            loc = esc(&loc),
            x = p.x,
            y = p.y,
            w = p.w,
            h = p.h,
        );
        let cx = p.w / 2.0;
        let stereo = if c.external { Some("external") } else { c.kind.stereotype() };
        let mut name_y = 20.0;
        if let Some(st) = stereo {
            let _ = write!(s, r#"<text class="u-stereo" x="{cx}" y="14" text-anchor="middle">«{st}»</text>"#);
            name_y = 31.0;
        }
        let abs = if c.is_abstract && c.kind != Kind::Interface { " u-abs" } else { "" };
        let _ = write!(
            s,
            r#"<text class="u-name{abs}" x="{cx}" y="{name_y}" text-anchor="middle">{}</text>"#,
            esc(&c.display_name())
        );
        let mut y = hh;
        let attrs = attribute_rows(c);
        let meths = method_rows(c);
        for (rows, is_method) in [(&attrs, false), (&meths, true)] {
            if rows.is_empty() {
                continue;
            }
            let _ = write!(s, r#"<line class="u-sep" x1="0" y1="{y}" x2="{}" y2="{y}"/>"#, p.w);
            y += 4.0;
            for (label, is_static, is_abs) in rows.iter() {
                y += ROW_H;
                let mut cls = String::from("u-mem");
                if *is_static {
                    cls.push_str(" u-static");
                }
                if *is_abs && is_method {
                    cls.push_str(" u-abs");
                }
                let _ = write!(s, r#"<text class="{cls}" x="{PAD}" y="{:.1}">{}</text>"#, y - 5.0, esc(label));
            }
            y += 4.0;
        }
        s.push_str("</g>");
    }
    s.push_str("</g></svg>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{cpp::CppParser, LanguageParser};

    #[test]
    fn renders_well_formed_svg() {
        let d = crate::analyze::build(CppParser.parse(
            "namespace n { class A { public: virtual void f()=0; }; class B : public A { A* a_; B* self_; int x; }; }",
            "t.hpp",
        ));
        let l = crate::layout::layout(&d);
        let svg = render(&d, &l);
        assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"));
        assert!(svg.contains("k-inheritance") && svg.contains("k-aggregation"));
        assert!(svg.contains("«interface»"));
        assert!(!svg.contains("NaN") && !svg.contains("inf"));
        assert_eq!(svg.matches("<g class=\"u-node").count(), 2);
    }
}
