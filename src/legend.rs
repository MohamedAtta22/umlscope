//! Content of the "Legend" tab: what every symbol in the diagram means.
//! Plain data plus small sample drawings built from the same primitives as the diagram,
//! so the legend can never drift from what is actually drawn.

use crate::geometry::{self, Path};
use crate::model::RelKind;
use crate::scene::{self, Palette, Prim};

pub enum Symbol {
    /// A sample edge with its marker.
    Relation(RelKind),
    /// A short literal such as `+` or `«interface»`.
    Text(&'static str),
    Italic(&'static str),
    Underline(&'static str),
    /// A dashed class box (external class).
    DashedBox,
}

pub struct Entry {
    pub symbol: Symbol,
    pub title: &'static str,
    pub text: &'static str,
}

pub struct Section {
    pub title: &'static str,
    pub entries: Vec<Entry>,
}

fn e(symbol: Symbol, title: &'static str, text: &'static str) -> Entry {
    Entry { symbol, title, text }
}

pub fn sections() -> Vec<Section> {
    vec![
        Section {
            title: "Relationships (lines between classes)",
            entries: vec![
                e(Symbol::Relation(RelKind::Inheritance), "Inheritance", "A class extends a base class. The hollow triangle points to the base."),
                e(Symbol::Relation(RelKind::Realization), "Realization", "A class implements an interface (Java `implements`). Dashed line, hollow triangle at the interface."),
                e(Symbol::Relation(RelKind::Composition), "Composition", "The class owns the part: a by-value member, unique_ptr, or an object it creates itself (`new X()` / `X()`). The filled diamond sits at the owner."),
                e(Symbol::Relation(RelKind::Aggregation), "Aggregation", "The class holds a part that lives elsewhere: a pointer, shared_ptr, or a collection of them. Hollow diamond at the holder."),
                e(Symbol::Relation(RelKind::Association), "Association", "The class knows or uses another one: a C++ reference, or a type given as a template argument. Open arrow towards the used class."),
                e(Symbol::Relation(RelKind::Dependency), "Dependency", "The other class only appears in a method's parameters or return type. Dashed line with an open arrow."),
                e(Symbol::Relation(RelKind::Nested), "Nested", "A class declared inside another. The circled plus sits at the outer class. Hidden by default."),
                e(Symbol::Text("name"), "Label on a line", "The member that holds the relationship (for example `canvas_`)."),
                e(Symbol::Text("*"), "Multiplicity", "A `*` after the label means a collection (vector, list, map, array …)."),
            ],
        },
        Section {
            title: "Members (inside a class box)",
            entries: vec![
                e(Symbol::Text("+"), "public", "Visible to everyone."),
                e(Symbol::Text("-"), "private", "Visible only inside the class."),
                e(Symbol::Text("#"), "protected", "Visible to the class and its subclasses."),
                e(Symbol::Text("~"), "package", "Java/Python-style default or package visibility."),
                e(Symbol::Text("name: Type"), "attribute", "Upper compartment: fields and their types. For enums, the enumerators."),
                e(Symbol::Text("f(p): Ret"), "method", "Lower compartment: methods with parameters and return type. Constructors have no return type."),
                e(Symbol::Underline("underlined"), "static", "A static field or method."),
                e(Symbol::Italic("italic"), "abstract", "An abstract class name, or a pure virtual / abstract method."),
            ],
        },
        Section {
            title: "Class boxes",
            entries: vec![
                e(Symbol::Text("«interface»"), "interface", "Only abstract methods and no data (or a Java/Python interface or Protocol)."),
                e(Symbol::Text("«enumeration»"), "enumeration", "An enum; the upper compartment lists its values."),
                e(Symbol::Text("«struct»"), "struct / record / union", "C++ struct or union, Java record."),
                e(Symbol::DashedBox, "external", "A base class that is not defined in the scanned folder (for example std::runtime_error)."),
                e(Symbol::Text("Name<T>"), "template", "Template or generic parameters follow the name."),
                e(Symbol::Text("colour"), "header colour", "Classes of the same namespace / package share a colour."),
            ],
        },
        Section {
            title: "Mouse and keys",
            entries: vec![
                e(Symbol::Text("click"), "select", "Selects a class: its neighbours and lines stay lit, the rest fades. Click empty space to deselect (Esc)."),
                e(Symbol::Text("2× click"), "focus", "Centres and zooms to the class. Clicking a name in the list does the same."),
                e(Symbol::Text("drag"), "pan", "Move the diagram. Dragging the minimap jumps to that spot."),
                e(Symbol::Text("wheel"), "zoom", "Mouse wheel zooms around the pointer. Ctrl+scroll also zooms. On a touchpad enable \"Touchpad\": two-finger scroll pans."),
                e(Symbol::Text("0  1  M"), "keys", "0 fit, 1 actual size, M minimap, + / - zoom, Ctrl+F search, Ctrl+O browse."),
            ],
        },
    ]
}

/// A small edge with its marker in a `w`×`h` px box (origin top-left), for the legend rows.
pub fn relation_sample(kind: RelKind, w: f32, h: f32, pal: &Palette) -> Vec<Prim> {
    let (a, b) = ((4.0, h as f64 / 2.0), (w as f64 - 4.0, h as f64 / 2.0));
    let path = Path::Line { a, b };
    let mut out = vec![];
    let pts: Vec<(f32, f32)> = vec![(a.0 as f32, a.1 as f32), (b.0 as f32, b.1 as f32)];
    match geometry::is_dashed(kind) {
        Some((d, g)) => scene::dashed(&pts, d as f32, g as f32, pal.edge, 1.3, &mut out),
        None => out.push(Prim::Line { a: pts[0], b: pts[1], color: pal.edge, width: 1.3 }),
    }
    for sh in geometry::markers(kind, &path) {
        let m = |q: geometry::Pt| (q.0 as f32, q.1 as f32);
        let fill = |f: geometry::Fill| match f {
            geometry::Fill::None => None,
            geometry::Fill::Hollow => Some(pal.node),
            geometry::Fill::Solid => Some(pal.edge),
        };
        out.push(match sh {
            geometry::Shape::Poly { pts, closed, fill: f } => Prim::Poly { pts: pts.into_iter().map(m).collect(), closed, fill: fill(f), stroke: pal.edge, width: 1.3 },
            geometry::Shape::Circle { c, r, fill: f } => Prim::Circle { c: m(c), r: r as f32, fill: fill(f), stroke: pal.edge, width: 1.3 },
            geometry::Shape::Segment { a, b } => Prim::Line { a: m(a), b: m(b), color: pal.edge, width: 1.3 },
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_relation_kind_is_explained_exactly_once() {
        let s = sections();
        for k in RelKind::ALL {
            let n = s.iter().flat_map(|s| &s.entries).filter(|e| matches!(e.symbol, Symbol::Relation(x) if x == k)).count();
            assert_eq!(n, 1, "{k:?}");
        }
        assert!(s.iter().all(|s| !s.entries.is_empty() && s.entries.iter().all(|e| !e.title.is_empty() && !e.text.is_empty())));
    }

    #[test]
    fn every_visibility_symbol_is_documented() {
        use crate::model::Visibility::*;
        let texts: Vec<&str> = sections().iter().flat_map(|s| &s.entries).filter_map(|e| if let Symbol::Text(t) = e.symbol { Some(t) } else { None }).collect();
        for v in [Public, Protected, Private, Package] {
            assert!(texts.contains(&v.symbol().to_string().as_str()), "{v:?}");
        }
    }

    #[test]
    fn samples_draw_a_line_and_a_marker_inside_the_box() {
        let pal = Palette::new(false);
        for k in RelKind::ALL {
            let p = relation_sample(k, 72.0, 22.0, &pal);
            assert!(p.len() >= 2, "{k:?}: line + marker");
            let ok = |x: f32, y: f32| x >= -1.0 && x <= 73.0 && y >= -8.0 && y <= 30.0;
            for prim in &p {
                let inside = match prim {
                    Prim::Line { a, b, .. } => ok(a.0, a.1) && ok(b.0, b.1),
                    Prim::Poly { pts, .. } => pts.iter().all(|q| ok(q.0, q.1)),
                    Prim::Circle { c, .. } => ok(c.0, c.1),
                    _ => true,
                };
                assert!(inside, "{k:?} {prim:?}");
            }
        }
    }
}
