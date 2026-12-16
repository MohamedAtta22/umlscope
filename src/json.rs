//! Tiny JSON writer (no serde).

use crate::layout::Layout;
use crate::model::*;
use crate::svg::hue_of;
use std::fmt::Write;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub fn model_json(d: &Diagram, l: &Layout, svg: Option<&str>, extra: &[(&str, String)]) -> String {
    let mut s = String::with_capacity(32 * 1024);
    s.push('{');
    for (k, v) in extra {
        let _ = write!(s, "{}:{},", esc(k), v);
    }
    let _ = write!(
        s,
        r#""stats":{{"files":{},"classes":{},"relations":{},"width":{:.0},"height":{:.0}}},"backend":{},"backendNote":{},"#,
        d.files_scanned,
        d.classes.iter().filter(|c| !c.external).count(),
        d.relations.len(),
        l.width,
        l.height,
        esc(&d.backend),
        esc(&d.backend_note)
    );
    s.push_str("\"classes\":[");
    for (i, c) in d.classes.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let b = l.nodes[i];
        let _ = write!(
            s,
            r#"{{"id":{},"name":{},"ns":{},"kind":{},"lang":{},"abstract":{},"external":{},"file":{},"line":{},"hue":{},"template":{},"bases":{},"box":{{"x":{:.1},"y":{:.1},"w":{:.1},"h":{:.1}}},"#,
            esc(&c.qname),
            esc(&c.display_name()),
            esc(&c.namespace),
            esc(c.kind.name()),
            esc(c.lang.name()),
            c.is_abstract,
            c.external,
            esc(&c.file),
            c.line,
            hue_of(&c.namespace),
            esc(&c.template_params.join(", ")),
            arr(c.bases.iter().map(|b| esc(&b.name))),
            b.x, b.y, b.w, b.h
        );
        s.push_str("\"fields\":[");
        for (j, f) in c.fields.iter().enumerate() {
            if j > 0 {
                s.push(',');
            }
            let _ = write!(
                s,
                r#"{{"vis":{},"name":{},"type":{},"static":{}}}"#,
                esc(f.vis.name()), esc(&f.name), esc(&f.ty), f.is_static
            );
        }
        s.push_str("],\"methods\":[");
        for (j, m) in c.methods.iter().enumerate() {
            if j > 0 {
                s.push(',');
            }
            let _ = write!(
                s,
                r#"{{"vis":{},"sig":{},"static":{},"abstract":{}}}"#,
                esc(m.vis.name()),
                esc(&crate::layout::method_label(m)),
                m.is_static,
                m.is_pure
            );
        }
        let _ = write!(s, "],\"enumerators\":{}}}", arr(c.enumerators.iter().map(|e| esc(e))));
    }
    s.push_str("],\"relations\":[");
    for (i, r) in d.relations.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let _ = write!(
            s,
            r#"{{"from":{},"to":{},"kind":{},"label":{},"mult":{}}}"#,
            esc(&d.classes[r.from].qname),
            esc(&d.classes[r.to].qname),
            esc(r.kind.name()),
            esc(&r.label),
            esc(&r.mult)
        );
    }
    let _ = write!(s, "],\"warnings\":{}", arr(d.warnings.iter().map(|w| esc(w))));
    if let Some(svg) = svg {
        let _ = write!(s, ",\"svg\":{}", esc(svg));
    }
    s.push('}');
    s
}

pub fn arr(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(","))
}
