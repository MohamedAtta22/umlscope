//! Mermaid `classDiagram` output (GitHub renders it in Markdown).

use crate::model::*;
use std::fmt::Write;

/// Removes characters Mermaid reads as syntax inside a member line.
fn clean(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            '<' | '>' => Some('~'),
            '*' => Some('∗'), // a trailing '*' would mean "abstract"
            '$' => Some('﹩'), // a trailing '$' would mean "static"
            '{' | '}' | '"' | '`' => None,
            '\n' | '\r' => Some(' '),
            c => Some(c),
        })
        .collect()
}

pub fn render(d: &Diagram) -> String {
    let mut s = String::from("classDiagram\n");
    for (i, c) in d.classes.iter().enumerate() {
        let _ = write!(s, "  class c{i}[\"{}\"]", c.qname.replace('"', ""));
        let mut body: Vec<String> = Vec::new();
        match c.kind {
            Kind::Interface => body.push("<<interface>>".into()),
            Kind::Enum => body.push("<<enumeration>>".into()),
            _ if c.external => body.push("<<external>>".into()),
            _ => {}
        }
        body.extend(c.enumerators.iter().map(|e| clean(e)));
        for f in &c.fields {
            // parentheses would turn a field into a method
            let ty = clean(&f.ty).replace('(', "[").replace(')', "]");
            let stat = if f.is_static { "$" } else { "" };
            body.push(format!("{}{} : {ty}{stat}", f.vis.symbol(), clean(&f.name)));
        }
        for m in &c.methods {
            let params: Vec<String> = m.params.iter().map(|p| clean(format!("{} {}", p.ty, p.name).trim())).collect();
            let mark = if m.is_pure { "*" } else if m.is_static { "$" } else { "" };
            let ret = if m.ret.is_empty() { String::new() } else { format!(" {}", clean(&m.ret)) };
            body.push(format!("{}{}({}){mark}{ret}", m.vis.symbol(), clean(&m.name), params.join(", ")));
        }
        if body.is_empty() {
            s.push('\n');
        } else {
            s.push_str(" {\n");
            for line in body {
                let _ = writeln!(s, "    {line}");
            }
            s.push_str("  }\n");
        }
    }
    for r in &d.relations {
        let (a, b) = (r.from, r.to);
        let line = match r.kind {
            RelKind::Inheritance => format!("c{b} <|-- c{a}"),
            RelKind::Realization => format!("c{b} <|.. c{a}"),
            RelKind::Composition => format!("c{a} *-- c{b}"),
            RelKind::Aggregation => format!("c{a} o-- c{b}"),
            RelKind::Association => format!("c{a} --> c{b}"),
            RelKind::Dependency => format!("c{a} ..> c{b}"),
            RelKind::Nested => format!("c{a} -- c{b}"),
        };
        let label = if r.kind == RelKind::Nested { "nested".to_string() } else { clean(&r.label) };
        if label.is_empty() {
            let _ = writeln!(s, "  {line}");
        } else {
            let _ = writeln!(s, "  {line} : {label}");
        }
    }
    s
}
