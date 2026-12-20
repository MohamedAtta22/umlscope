use std::fs;
use std::path::PathBuf;
use umlscope::model::{Diagram, RelKind};

/// Writes the files into a fresh temp folder and scans it.
fn scan(tag: &str, files: &[(&str, &str)]) -> Diagram {
    let root: PathBuf = std::env::temp_dir().join(format!("umlscope-{tag}-{}", std::process::id()));
    fs::remove_dir_all(&root).ok();
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let d = umlscope::generate(&root, true).unwrap().diagram;
    fs::remove_dir_all(&root).ok();
    d
}

fn has(d: &Diagram, name: &str) -> bool {
    d.classes.iter().any(|c| c.name == name)
}

#[test]
fn java_packages_named_like_build_folders_are_scanned() {
    let d = scan(
        "pkg",
        &[("com/acme/external/Api.java", "package com.acme.external; public class Api {}")],
    );
    assert!(has(&d, "Api"));
}

#[test]
fn build_output_next_to_a_project_file_is_skipped() {
    let d = scan(
        "out",
        &[
            ("app/pom.xml", "<project/>"),
            ("app/target/Gen.java", "public class Gen {}"),
            ("app/Main.java", "public class Main {}"),
        ],
    );
    assert!(has(&d, "Main") && !has(&d, "Gen"));
}

#[test]
fn languages_are_not_linked_to_each_other() {
    let d = scan(
        "lang",
        &[
            ("Config.java", "public class Config {}"),
            ("app.py", "class App:\n    def __init__(self):\n        self.cfg = Config()\n"),
        ],
    );
    assert!(d.relations.is_empty());
}

#[test]
fn pointers_and_references_do_not_become_composition() {
    let d = scan(
        "own",
        &[("e.hpp", "class Part {}; class Whole { Part value; Part* ptr; Part& ref; };")],
    );
    let label = |k: RelKind| d.relations.iter().find(|r| r.kind == k).map(|r| r.label.as_str());
    assert_eq!(label(RelKind::Composition), Some("value"));
    assert_eq!(label(RelKind::Aggregation), Some("ptr"));
    assert_eq!(label(RelKind::Association), Some("ref"));
}
