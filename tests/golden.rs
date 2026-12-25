//! Snapshot tests: what the parsers find in each example must not change by accident.
//! After an intended change, run `UPDATE_GOLDEN=1 cargo test --test golden`
//! and review the diff before committing.

use std::fs;
use std::path::Path;

fn summary(dir: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join(dir);
    let d = umlscope::generate(&root, true).unwrap().diagram;
    let mut lines = Vec::new();
    for c in &d.classes {
        let q = &c.qname;
        lines.push(format!("class {q} {} abstract={} external={}", c.kind.name(), c.is_abstract, c.external));
        for f in &c.fields {
            lines.push(format!("field {q} {}{} : {} static={}", f.vis.symbol(), f.name, f.ty, f.is_static));
        }
        for m in &c.methods {
            let params: Vec<String> = m.params.iter().map(|p| format!("{} {}", p.ty, p.name)).collect();
            lines.push(format!("method {q} {}{}({}) : {}", m.vis.symbol(), m.name, params.join(", "), m.ret));
        }
        for e in &c.enumerators {
            lines.push(format!("value {q} {e}"));
        }
    }
    for r in &d.relations {
        let (from, to) = (&d.classes[r.from].qname, &d.classes[r.to].qname);
        lines.push(format!("rel {from} {} {to} [{}] {}", r.kind.name(), r.label, r.mult));
    }
    lines.sort();
    lines.join("\n") + "\n"
}

fn check(dir: &str) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{dir}.txt"));
    let now = summary(dir);
    if std::env::var_os("UPDATE_GOLDEN").is_some() || !file.exists() {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, &now).unwrap();
        eprintln!("wrote {}: commit it", file.display());
        return;
    }
    // Windows checkouts may convert line endings
    let expected = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
    assert_eq!(now, expected, "{dir} changed");
}

#[test]
fn cpp_example() {
    check("cpp_sample");
}

#[test]
fn java_example() {
    check("java_sample");
}

#[test]
fn python_example() {
    check("py_sample");
}
