use std::path::Path;
use umlscope::model::{Kind, RelKind};

fn sample_with(backend: umlscope::Backend) -> umlscope::Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cpp_sample");
    umlscope::generate_with(&root, &umlscope::Options { dependencies: true, backend }).expect("scan sample")
}

/// Deterministic: always the built-in parser.
fn sample() -> umlscope::Output {
    sample_with(umlscope::Backend::Builtin)
}

fn has_rel(o: &umlscope::Output, from: &str, to: &str, kind: RelKind) -> bool {
    o.diagram
        .relations
        .iter()
        .any(|r| o.diagram.classes[r.from].qname == from && o.diagram.classes[r.to].qname == to && r.kind == kind)
}

#[test]
fn finds_all_sample_classes() {
    let o = sample();
    let names: Vec<&str> = o.diagram.classes.iter().filter(|c| !c.external).map(|c| c.qname.as_str()).collect();
    for expect in [
        "gfx::Shape", "gfx::Circle", "gfx::Rect", "gfx::Square", "gfx::Drawable", "gfx::Canvas",
        "gfx::Canvas::Layer", "gfx::Window", "gfx::Style", "gfx::Point", "gfx::Color", "gfx::Registry",
        "app::AppError", "app::Application",
    ] {
        assert!(names.contains(&expect), "missing {expect}; have {names:?}");
    }
    assert_eq!(o.diagram.files_scanned, 3);
}

#[test]
fn derives_expected_relationships() {
    let o = sample();
    assert!(has_rel(&o, "gfx::Circle", "gfx::Shape", RelKind::Inheritance));
    assert!(has_rel(&o, "gfx::Square", "gfx::Rect", RelKind::Inheritance));
    assert!(has_rel(&o, "gfx::Shape", "gfx::Drawable", RelKind::Inheritance));
    assert!(has_rel(&o, "app::AppError", "std::runtime_error", RelKind::Inheritance));
    assert!(has_rel(&o, "gfx::Canvas", "gfx::Shape", RelKind::Aggregation)); // vector<shared_ptr<Shape>>
    assert!(has_rel(&o, "gfx::Canvas", "gfx::Style", RelKind::Composition));
    assert!(has_rel(&o, "gfx::Application", "gfx::Window", RelKind::Aggregation) || has_rel(&o, "app::Application", "gfx::Window", RelKind::Aggregation));
    assert!(has_rel(&o, "gfx::Canvas", "gfx::Canvas::Layer", RelKind::Nested) || has_rel(&o, "gfx::Canvas", "gfx::Canvas::Layer", RelKind::Composition));
}

#[test]
fn kinds_and_modifiers() {
    let o = sample();
    let get = |q: &str| o.diagram.classes.iter().find(|c| c.qname == q).unwrap();
    assert_eq!(get("gfx::Drawable").kind, Kind::Interface);
    assert_eq!(get("gfx::Color").kind, Kind::Enum);
    assert_eq!(get("gfx::Color").enumerators, ["Red", "Green", "Blue"]);
    assert!(get("gfx::Shape").is_abstract);
    assert_eq!(get("gfx::Registry").template_params, ["T"]);
    assert!(get("gfx::Shape").fields.iter().any(|f| f.is_static && f.name == "count_"));
}

#[test]
fn layout_has_no_overlaps_and_svg_is_sane() {
    let o = sample();
    let n = &o.layout.nodes;
    assert_eq!(n.len(), o.diagram.classes.len());
    for i in 0..n.len() {
        for j in i + 1..n.len() {
            let (a, b) = (n[i], n[j]);
            assert!(!(a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h), "{i} overlaps {j}");
        }
        assert!(n[i].x >= 0.0 && n[i].y >= 0.0 && n[i].x + n[i].w <= o.layout.width && n[i].y + n[i].h <= o.layout.height);
    }
    assert!(o.svg.starts_with("<svg") && o.svg.ends_with("</svg>"));
    assert!(!o.svg.contains("NaN"));
}

#[test]
fn json_export_is_valid_json_shape() {
    let o = sample();
    let j = umlscope::json::model_json(&o.diagram, &o.layout, Some(&o.svg), &[]);
    // brace/bracket balance outside of strings
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    for c in j.chars() {
        if in_str {
            if esc { esc = false } else if c == '\\' { esc = true } else if c == '"' { in_str = false }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            _ => {}
        }
        assert!(depth >= 0);
    }
    assert_eq!(depth, 0);
    assert!(!in_str);
}

#[test]
fn missing_directory_is_an_error_not_a_panic() {
    assert!(umlscope::generate(Path::new("/definitely/not/here"), true).is_err());
}

#[test]
fn empty_directory_yields_empty_diagram() {
    let d = std::env::temp_dir().join(format!("umlscope-empty-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let o = umlscope::generate(&d, true).unwrap();
    assert!(o.diagram.classes.is_empty());
    assert!(o.svg.starts_with("<svg"));
    std::fs::remove_dir_all(&d).ok();
}

/// Both backends must agree on the sample. Skipped when libclang isn't installed.
#[test]
fn clang_backend_matches_builtin_when_available() {
    let Ok(lib) = umlscope::parser::clang::Lib::get() else {
        eprintln!("libclang not available; skipping");
        return;
    };
    let summarize = |o: &umlscope::Output| {
        let d = &o.diagram;
        let mut v: Vec<String> = d
            .classes
            .iter()
            .map(|c| format!("C {} {} bases={:?} f={} m={}", c.qname, c.kind.name(), c.bases.iter().map(|b| &b.name).collect::<Vec<_>>(), c.fields.len(), c.methods.len()))
            .collect();
        v.extend(d.relations.iter().map(|r| format!("R {}-{}->{} {}", d.classes[r.from].qname, r.kind.name(), d.classes[r.to].qname, r.label)));
        v.sort();
        v
    };
    let clang = sample_with(umlscope::Backend::Clang);
    assert!(clang.diagram.backend.starts_with("clang"), "backend was {}", clang.diagram.backend);
    assert!(clang.diagram.backend.contains(&lib.version));
    assert_eq!(summarize(&sample()), summarize(&clang));
}

#[test]
fn forced_clang_errors_cleanly_when_unavailable() {
    if umlscope::parser::clang::Lib::get().is_ok() {
        return; // only meaningful on machines without libclang
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/cpp_sample");
    let r = umlscope::generate_with(&root, &umlscope::Options { dependencies: true, backend: umlscope::Backend::Clang });
    assert!(r.is_err());
}

fn gen(dir: &str) -> umlscope::model::Diagram {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
    umlscope::generate_with(&root, &umlscope::Options { dependencies: true, backend: umlscope::Backend::Builtin }).unwrap().diagram
}

fn rel_in(d: &umlscope::model::Diagram, from: &str, to: &str, k: umlscope::model::RelKind) -> bool {
    d.relations.iter().any(|r| d.classes[r.from].qname == from && d.classes[r.to].qname == to && r.kind == k)
}

#[test]
fn java_sample_relations() {
    use umlscope::model::{Kind, RelKind::*};
    let d = gen("examples/java_sample");
    assert!(d.classes.iter().all(|c| c.lang == umlscope::model::Lang::Java));
    let p = "com.acme.shop.Product";
    assert!(rel_in(&d, "com.acme.shop.Book", p, Inheritance));
    assert!(rel_in(&d, p, "com.acme.shop.Entity", Realization));
    assert!(rel_in(&d, p, "com.acme.shop.Priced", Realization));
    assert!(rel_in(&d, p, "com.acme.shop.Product.Review", Composition), "owned list of Review");
    assert!(rel_in(&d, "com.acme.shop.Customer", "com.acme.shop.Cart", Composition));
    assert!(rel_in(&d, "com.acme.shop.Cart", "com.acme.shop.Customer", Association));
    assert!(rel_in(&d, "com.acme.shop.Cart", "com.acme.shop.PaymentGateway", Dependency));
    assert_eq!(d.classes.iter().find(|c| c.qname == p).unwrap().is_abstract, true);
    assert_eq!(d.classes.iter().find(|c| c.qname == "com.acme.shop.Receipt").unwrap().kind, Kind::Record);
    assert_eq!(d.classes.iter().find(|c| c.qname == "com.acme.shop.Product.Category").unwrap().kind, Kind::Enum);
}

#[test]
fn python_sample_relations() {
    use umlscope::model::{Kind, RelKind::*};
    let d = gen("examples/py_sample");
    assert!(d.classes.iter().all(|c| c.lang == umlscope::model::Lang::Python));
    assert!(rel_in(&d, "shop.models.Product", "shop.models.Entity", Inheritance));
    assert!(rel_in(&d, "shop.gateway.CardGateway", "shop.gateway.Gateway", Inheritance));
    assert!(rel_in(&d, "shop.models.Order", "shop.models.History", Composition));
    assert!(rel_in(&d, "shop.models.Order", "shop.models.Customer", Association));
    assert!(rel_in(&d, "shop.models.Order", "shop.models.Line", Aggregation));
    assert!(rel_in(&d, "shop.gateway.Gateway", "shop.models.Order", Dependency));
    assert_eq!(d.classes.iter().find(|c| c.qname == "shop.models.Status").unwrap().kind, Kind::Enum);
    assert_eq!(d.classes.iter().find(|c| c.qname == "shop.models.Priced").unwrap().kind, Kind::Interface);
    assert!(d.classes.iter().find(|c| c.qname == "shop.models.Entity").unwrap().is_abstract);
}

#[test]
fn mixed_language_tree_is_scanned_together() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let d = umlscope::generate_with(&root, &umlscope::Options { dependencies: true, backend: umlscope::Backend::Builtin }).unwrap().diagram;
    use umlscope::model::Lang::*;
    for l in [Cpp, Java, Python] {
        assert!(d.classes.iter().any(|c| c.lang == l), "missing {l:?}");
    }
}
