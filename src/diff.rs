//! Markdown report of how the class design differs between two source trees.

use crate::model::{Class, Diagram};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// Above this, a diagram in a pull request comment is unreadable.
const MAX_DRAWN: usize = 40;

/// Each class (by language and name) with a description of everything it declares.
fn classes(d: &Diagram) -> BTreeMap<(&'static str, &str), BTreeSet<String>> {
    d.classes
        .iter()
        .filter(|c| !c.external)
        .map(|c| ((c.lang.name(), c.qname.as_str()), members(c)))
        .collect()
}

fn members(c: &Class) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    set.insert(format!("{}{}", if c.is_abstract { "abstract " } else { "" }, c.kind.name()));
    for f in &c.fields {
        let stat = if f.is_static { " static" } else { "" };
        set.insert(format!("{}{} : {}{stat}", f.vis.symbol(), f.name, f.ty));
    }
    for m in &c.methods {
        let types: Vec<&str> = m.params.iter().map(|p| p.ty.as_str()).collect();
        set.insert(format!("{}{}({}) {}", m.vis.symbol(), m.name, types.join(", "), m.ret).trim_end().to_string());
    }
    set.extend(c.enumerators.iter().cloned());
    set
}

fn relations(d: &Diagram) -> BTreeSet<String> {
    d.relations
        .iter()
        .map(|r| {
            let label = if r.label.is_empty() { String::new() } else { format!(" ({})", r.label) };
            format!("`{}` {} `{}`{label}", d.classes[r.from].qname, r.kind.name(), d.classes[r.to].qname)
        })
        .collect()
}

fn section(out: &mut String, title: &str, lines: Vec<String>) {
    if !lines.is_empty() {
        let _ = writeln!(out, "\n**{title}**\n");
        for l in lines {
            let _ = writeln!(out, "- {l}");
        }
    }
}

/// Takes `new` by value because it is trimmed down to draw the diagram.
pub fn report(old: &Diagram, mut new: Diagram) -> String {
    let (a, b) = (classes(old), classes(&new));
    let added: Vec<String> = b.keys().filter(|k| !a.contains_key(*k)).map(|k| format!("`{}`", k.1)).collect();
    let removed: Vec<String> = a.keys().filter(|k| !b.contains_key(*k)).map(|k| format!("`{}`", k.1)).collect();
    let mut touched: BTreeSet<String> = b.keys().filter(|k| !a.contains_key(*k)).map(|k| k.1.to_string()).collect();

    let mut changed = Vec::new();
    for (key, now) in &b {
        let Some(before) = a.get(key) else { continue };
        if before == now {
            continue;
        }
        touched.insert(key.1.to_string());
        let mut parts: Vec<String> = now.difference(before).map(|m| format!("added `{m}`")).collect();
        parts.extend(before.difference(now).map(|m| format!("removed `{m}`")));
        changed.push(format!("`{}`: {}", key.1, parts.join(", ")));
    }

    let (ra, rb) = (relations(old), relations(&new));
    let new_rel: Vec<String> = rb.difference(&ra).cloned().collect();
    let lost_rel: Vec<String> = ra.difference(&rb).cloned().collect();

    if added.is_empty() && removed.is_empty() && changed.is_empty() && new_rel.is_empty() && lost_rel.is_empty() {
        return "No class design changes.\n".to_string();
    }

    let mut out = String::from("## Class design changes\n");
    section(&mut out, "Added classes", added);
    section(&mut out, "Removed classes", removed);
    section(&mut out, "Changed classes", changed);
    section(&mut out, "Added relations", new_rel);
    section(&mut out, "Removed relations", lost_rel);

    let keep: Vec<bool> = new.classes.iter().map(|c| touched.contains(&c.qname)).collect();
    let count = keep.iter().filter(|&&k| k).count();
    drop(b);
    if count > 0 && count <= MAX_DRAWN {
        crate::focus::retain(&mut new, &keep);
        let _ = write!(out, "\n```mermaid\n{}```\n", crate::mermaid::render(&new));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{cpp::CppParser, LanguageParser};

    fn build(src: &str) -> Diagram {
        crate::analyze::build(CppParser.parse(src, "t.hpp"))
    }

    #[test]
    fn reports_what_changed() {
        let old = "class Gone {}; class A { int x; };";
        let new = "class B {}; class A { int x; B b; };";
        let r = report(&build(old), build(new));
        assert!(r.contains("**Added classes**\n\n- `B`"), "{r}");
        assert!(r.contains("**Removed classes**\n\n- `Gone`"), "{r}");
        assert!(r.contains("`A` composition `B`"), "{r}");
        assert!(r.contains("```mermaid"), "{r}");
        assert_eq!(report(&build(old), build(old)), "No class design changes.\n");
    }
}
