//! Turns a bag of parsed classes into a `Diagram`: dedupes, classifies
//! interfaces, resolves type names and derives relationships.

use crate::model::*;
use std::collections::{BTreeMap, HashMap, HashSet};

const CONTAINERS: &[&str] = &[
    // Java / Python collections
    "List", "ArrayList", "LinkedList", "Set", "HashSet", "TreeSet", "LinkedHashSet", "Map", "HashMap", "TreeMap",
    "Collection", "Iterable", "Queue", "Deque", "ArrayDeque", "Stream", "Sequence", "Mapping", "Iterator",
    "list", "dict", "set", "frozenset", "tuple", "deque", "Dict", "Tuple", "FrozenSet", "DefaultDict", "defaultdict",
    "vector", "list", "deque", "set", "map", "multimap", "multiset", "unordered_map",
    "unordered_set", "unordered_multimap", "unordered_multiset", "array", "forward_list", "queue",
    "stack", "priority_queue", "span", "QList", "QVector", "QSet", "QMap", "QHash",
];
const WEAK_OWNERS: &[&str] = &["shared_ptr", "weak_ptr", "intrusive_ptr", "observer_ptr"];

pub fn build(classes: Vec<Class>) -> Diagram {
    // 1. dedupe by qualified name, keeping the richer definition
    let mut by_q: HashMap<(Lang, String), usize> = HashMap::new();
    let mut list: Vec<Class> = Vec::new();
    for c in classes {
        match by_q.get(&(c.lang, c.qname.clone())) {
            Some(&i) => {
                let weight = |c: &Class| c.fields.len() + c.methods.len() + c.enumerators.len();
                if weight(&c) > weight(&list[i]) {
                    list[i] = c;
                }
            }
            None => {
                by_q.insert((c.lang, c.qname.clone()), list.len());
                list.push(c);
            }
        }
    }

    // 2. abstract / interface
    for c in &mut list {
        if c.kind == Kind::Enum {
            continue;
        }
        c.is_abstract = c.is_abstract || c.methods.iter().any(|m| m.is_pure);
        let only_pure = c
            .methods
            .iter()
            .filter(|m| !m.is_ctor && !m.is_dtor)
            .all(|m| m.is_pure);
        let has_data = c.fields.iter().any(|f| !f.is_static);
        if c.is_abstract && only_pure && !has_data {
            c.kind = Kind::Interface;
        }
    }

    let mut index: HashMap<String, Vec<usize>> = HashMap::new();
    let mut by_q: HashMap<(Lang, String), usize> = HashMap::new();
    for (i, c) in list.iter().enumerate() {
        index.entry(c.name.clone()).or_default().push(i);
        by_q.insert((c.lang, c.qname.clone()), i);
    }
    let resolver = Resolver { index, by_q };

    let mut relations: Vec<Relation> = Vec::new();
    // one entry per (owner, target, kind), so a pointer never merges into a composition
    let mut strong: BTreeMap<(usize, usize, u8), (RelKind, Vec<String>, String)> = BTreeMap::new();
    let mut linked: HashSet<(usize, usize)> = HashSet::new();
    let mut deps: BTreeMap<(usize, usize), ()> = BTreeMap::new();
    let mut seen_inherit: HashSet<(usize, usize)> = HashSet::new();
    let mut externals: Vec<Class> = Vec::new();
    let mut ext_index: HashMap<String, usize> = HashMap::new();
    let n = list.len();

    for ci in 0..n {
        let c = list[ci].clone();

        // inheritance
        for b in &c.bases {
            let target = match resolver.resolve(&b.name, &c, &list) {
                Some(t) => t,
                None => {
                    let key = b.name.clone();
                    let idx = *ext_index.entry(key.clone()).or_insert_with(|| {
                        let (ns, simple) = split_qname(&key);
                        let mut e = Class::new(&simple, &key, Kind::Class);
                        e.namespace = ns;
                        e.lang = c.lang;
                        e.external = true;
                        externals.push(e);
                        n + externals.len() - 1
                    });
                    idx
                }
            };
            if target != ci && seen_inherit.insert((ci, target)) {
                relations.push(Relation {
                    from: ci,
                    to: target,
                    kind: if b.realization { RelKind::Realization } else { RelKind::Inheritance },
                    label: String::new(),
                    mult: String::new(),
                });
            }
        }

        // nesting
        if let Some(p) = &c.parent {
            if let Some(&pi) = resolver.by_q.get(&(c.lang, p.clone())) {
                relations.push(Relation {
                    from: pi,
                    to: ci,
                    kind: RelKind::Nested,
                    label: String::new(),
                    mult: String::new(),
                });
            }
        }

        // fields → composition / aggregation / association
        for f in &c.fields {
            let (kind0, mult) = field_relation(c.lang, f);
            for (id, enclosing) in idents_ctx(&f.ty) {
                if c.template_params.contains(&id) {
                    continue;
                }
                // `Registry<Shape>`: Shape is only a template argument of a user
                // class, so the owner doesn't hold it directly.
                let under_user_tpl = enclosing
                    .as_deref()
                    .map_or(false, |e| resolver.resolve(e, &c, &list).is_some());
                let kind = if under_user_tpl { RelKind::Association } else { kind0 };
                if let Some(t) = resolver.resolve(&id, &c, &list) {
                    linked.insert((ci, t));
                    let e = strong.entry((ci, t, rank(kind))).or_insert((kind, vec![], mult.clone()));
                    if !e.1.contains(&f.name) {
                        e.1.push(f.name.clone());
                    }
                    if e.2.is_empty() {
                        e.2 = mult.clone();
                    }
                }
            }
        }

        // method signatures → dependency
        for m in &c.methods {
            let mut tys: Vec<&str> = vec![m.ret.as_str()];
            tys.extend(m.params.iter().map(|p| p.ty.as_str()));
            for ty in tys {
                for id in idents(ty) {
                    if c.template_params.contains(&id) {
                        continue;
                    }
                    if let Some(t) = resolver.resolve(&id, &c, &list) {
                        if t != ci {
                            deps.insert((ci, t), ());
                        }
                    }
                }
            }
        }
    }

    for ((from, to, _), (kind, labels, mult)) in strong.iter() {
        relations.push(Relation {
            from: *from,
            to: *to,
            kind: *kind,
            label: labels.join(", "),
            mult: mult.clone(),
        });
    }
    for ((from, to), _) in deps.iter() {
        let has_other = linked.contains(&(*from, *to))
            || seen_inherit.contains(&(*from, *to))
            || seen_inherit.contains(&(*to, *from));
        if !has_other {
            relations.push(Relation {
                from: *from,
                to: *to,
                kind: RelKind::Dependency,
                label: String::new(),
                mult: String::new(),
            });
        }
    }

    list.extend(externals);
    Diagram { classes: list, relations, ..Default::default() }
}

fn rank(k: RelKind) -> u8 {
    match k {
        RelKind::Composition => 3,
        RelKind::Aggregation => 2,
        RelKind::Association => 1,
        _ => 0,
    }
}

/// Classify how a field holds its target.
fn field_relation(lang: Lang, f: &Field) -> (RelKind, String) {
    let ty = f.ty.as_str();
    let ids = idents(ty);
    let last = |s: &String| s.rsplit(|c| c == ':' || c == '.').next().unwrap_or(s).to_string();
    let container = ids.iter().any(|i| CONTAINERS.contains(&last(i).as_str())) || ty.contains("[]") || ty.ends_with("...");
    let mult = if container { "*".to_string() } else { String::new() };
    if lang != Lang::Cpp {
        // Reference languages have no pointer/value split: ownership comes from the
        // code (the owner constructs the value), collections are aggregations.
        let kind = if f.owned {
            RelKind::Composition
        } else if container {
            RelKind::Aggregation
        } else {
            RelKind::Association
        };
        return (kind, mult);
    }
    let smart_weak = ids.iter().any(|i| WEAK_OWNERS.contains(&last(i).as_str()));
    let kind = if ty.contains('*') || smart_weak {
        RelKind::Aggregation
    } else if ty.contains('&') {
        RelKind::Association
    } else {
        RelKind::Composition
    };
    (kind, mult)
}

/// Split a qualified name at its last `::` or `.` into (namespace, simple name).
pub fn split_qname(q: &str) -> (String, String) {
    match q.rfind(|c| c == '.' || c == ':') {
        Some(i) => (q[..i].trim_end_matches(|c| c == '.' || c == ':').to_string(), q[i + 1..].to_string()),
        None => (String::new(), q.to_string()),
    }
}

/// Identifier-ish tokens (with `::`) in a type string.
pub fn idents(ty: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for c in ty.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() || c == '_' || c == ':' || c == '.' {
            cur.push(c);
        } else if !cur.is_empty() {
            let t = cur.trim_matches(|c| c == ':' || c == '.');
            if t.chars().next().map_or(false, |x| x.is_alphabetic() || x == '_') {
                out.push(t.to_string());
            }
            cur.clear();
        }
    }
    out
}

/// Like [`idents`], but also reports the innermost enclosing template name,
/// e.g. `Registry<Shape>` yields (`Registry`, None) and (`Shape`, Some(`Registry`)).
pub fn idents_ctx(ty: &str) -> Vec<(String, Option<String>)> {
    let mut out = vec![];
    let mut stack: Vec<Option<String>> = vec![];
    let mut cur = String::new();
    let mut last_ident: Option<String> = None;
    let chars: Vec<char> = ty.chars().chain(std::iter::once(' ')).collect();
    for &c in &chars {
        if c.is_alphanumeric() || c == '_' || c == ':' || c == '.' {
            cur.push(c);
            continue;
        }
        if !cur.is_empty() {
            let t = cur.trim_matches(|c| c == ':' || c == '.').to_string();
            if t.chars().next().map_or(false, |x| x.is_alphabetic() || x == '_') {
                let enclosing = stack.iter().rev().flatten().next().cloned();
                out.push((t.clone(), enclosing));
                last_ident = Some(t);
            }
            cur.clear();
        }
        match c {
            '<' => stack.push(last_ident.take()),
            '>' => {
                stack.pop();
            }
            _ => {}
        }
    }
    out
}

struct Resolver {
    index: HashMap<String, Vec<usize>>,
    by_q: HashMap<(Lang, String), usize>,
}

fn segs(s: &str) -> Vec<&str> {
    s.split(|c| c == ':' || c == '.').filter(|x| !x.is_empty()).collect()
}

/// Names that belong to standard libraries, never to the scanned project.
const FOREIGN: &[&str] = &["std::", "java.", "javax.", "typing.", "collections.", "abc.", "dataclasses.", "enum.", "builtins."];

impl Resolver {
    fn resolve(&self, name: &str, from: &Class, classes: &[Class]) -> Option<usize> {
        let name = name.trim_start_matches(|c| c == ':' || c == '.');
        if FOREIGN.iter().any(|p| name.starts_with(p)) {
            return None;
        }
        if let Some(&i) = self.by_q.get(&(from.lang, name.to_string())) {
            return Some(i);
        }
        let want = segs(name);
        let last = *want.last()?;
        let cands = self.index.get(last)?;
        let from_segs = segs(&from.qname);
        let mut best: Option<(usize, usize)> = None;
        for &c in cands {
            if classes[c].lang != from.lang {
                continue;
            }
            let qs = segs(&classes[c].qname);
            if want.len() > 1 && !qs.ends_with(&want) {
                continue;
            }
            // prefer the class sharing the longest namespace/package prefix with the referrer
            let score = qs.iter().zip(from_segs.iter()).take_while(|(a, b)| a == b).count();
            if best.map_or(true, |(_, s)| score > s) {
                best = Some((c, score));
            }
        }
        best.map(|(c, _)| c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{cpp::CppParser, LanguageParser};

    fn diagram(src: &str) -> Diagram {
        build(CppParser.parse(src, "t.hpp"))
    }
    fn rel(d: &Diagram, from: &str, to: &str) -> Option<RelKind> {
        d.relations
            .iter()
            .find(|r| d.classes[r.from].name == from && d.classes[r.to].name == to)
            .map(|r| r.kind)
    }

    #[test]
    fn relations_are_derived() {
        let d = diagram(
            r#"
            class Shape { public: virtual double area() const = 0; virtual ~Shape(); };
            class Style {};
            class Canvas;
            class Circle : public Shape, public std::exception {
              Style style_; Canvas* canvas_; std::vector<Style> history_;
            public: void draw(Canvas& c) const;
            };
            class Canvas { public: void add(Shape* s); std::shared_ptr<Circle> owner_; };
            "#,
        );
        assert_eq!(d.classes.iter().find(|c| c.name == "Shape").unwrap().kind, Kind::Interface);
        assert_eq!(rel(&d, "Circle", "Shape"), Some(RelKind::Inheritance));
        assert_eq!(rel(&d, "Circle", "exception"), Some(RelKind::Inheritance));
        assert!(d.classes.iter().any(|c| c.name == "exception" && c.external));
        assert_eq!(rel(&d, "Circle", "Style"), Some(RelKind::Composition));
        assert_eq!(rel(&d, "Circle", "Canvas"), Some(RelKind::Aggregation));
        assert_eq!(rel(&d, "Canvas", "Shape"), Some(RelKind::Dependency));
        assert_eq!(rel(&d, "Canvas", "Circle"), Some(RelKind::Aggregation));
        let h = d.relations.iter().find(|r| r.label.contains("history_")).unwrap();
        assert_eq!(h.mult, "*");
        // the draw(Canvas&) dependency is subsumed by the stronger aggregation
        assert_eq!(d.relations.iter().filter(|r| d.classes[r.from].name == "Circle" && d.classes[r.to].name == "Canvas").count(), 1);
    }
}
