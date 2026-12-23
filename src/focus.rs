//! Cuts a diagram down to one class or package and its neighbors.

use crate::model::{Class, Diagram};

fn matches(c: &Class, target: &str) -> bool {
    c.name == target
        || c.qname == target
        || c.qname.strip_prefix(target).is_some_and(|rest| rest.starts_with('.') || rest.starts_with("::"))
}

/// Keeps the classes matching `target` plus everything within `depth` relations of them.
pub fn apply(d: &mut Diagram, target: &str, depth: usize) -> Result<(), String> {
    let mut keep: Vec<bool> = d.classes.iter().map(|c| matches(c, target)).collect();
    if !keep.contains(&true) {
        return Err(format!("no class or package named '{target}'"));
    }
    for _ in 0..depth {
        let mut next = keep.clone();
        for r in &d.relations {
            if keep[r.from] || keep[r.to] {
                next[r.from] = true;
                next[r.to] = true;
            }
        }
        if next == keep {
            break;
        }
        keep = next;
    }

    retain(d, &keep);
    Ok(())
}

/// Drops the classes not flagged in `keep`, along with their relations.
pub fn retain(d: &mut Diagram, keep: &[bool]) {
    // relations point at classes by position, so renumber them
    let mut new_index = vec![0; keep.len()];
    let mut count = 0;
    for (i, &k) in keep.iter().enumerate() {
        new_index[i] = count;
        count += usize::from(k);
    }
    d.relations.retain(|r| keep[r.from] && keep[r.to]);
    for r in &mut d.relations {
        r.from = new_index[r.from];
        r.to = new_index[r.to];
    }
    let mut flags = keep.iter();
    d.classes.retain(|_| *flags.next().unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{cpp::CppParser, LanguageParser};

    #[test]
    fn keeps_neighbors_up_to_depth() {
        let src = "class C {}; class B { C c; }; class A { B b; }; class Lone {};";
        let mut d = crate::analyze::build(CppParser.parse(src, "t.hpp"));
        apply(&mut d, "A", 1).unwrap();
        let mut names: Vec<&str> = d.classes.iter().map(|c| c.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["A", "B"]);
        assert_eq!(d.relations.len(), 1);
        assert!(d.relations.iter().all(|r| r.from < 2 && r.to < 2));
        assert!(apply(&mut d, "Missing", 1).is_err());
    }
}
