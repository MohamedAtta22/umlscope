//! Language front-ends (C++, Java, Python). To add another language: implement
//! [`LanguageParser`] in its own file and register it in [`registry`].

pub mod cpp;
pub mod java;
pub mod python;

use crate::model::{Class, Diagram};
use std::fs;
use std::path::{Path, PathBuf};

pub trait LanguageParser: Sync {
    fn name(&self) -> &'static str;
    /// Lower-case file extensions (no dot) this parser handles.
    fn extensions(&self) -> &'static [&'static str];
    fn parse(&self, source: &str, file: &str) -> Vec<Class>;
}

pub fn registry() -> Vec<Box<dyn LanguageParser>> {
    vec![Box::new(cpp::CppParser), Box::new(java::JavaParser), Box::new(python::PythonParser)]
}

/// Skipped at any depth.
const IGNORED_DIRS: &[&str] = &["node_modules", "_deps", "CMakeFiles", "__pycache__", "venv", "site-packages", "dist-packages"];
/// Also legitimate package names, so skipped only at the scan root or next to a project file.
const OUTPUT_DIRS: &[&str] = &["target", "build", "out", "dist", "third_party", "thirdparty", "vendor", "external"];
const PROJECT_MARKERS: &[&str] = &[
    "Cargo.toml", "pom.xml", "build.gradle", "build.gradle.kts", "CMakeLists.txt", "package.json",
    "setup.py", "pyproject.toml", "Makefile",
];
const MAX_FILES: usize = 20_000;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

struct SourceFile {
    path: PathBuf,
    rel: String,
    parser: usize,
}

fn collect_files(root: &Path, parsers: &[Box<dyn LanguageParser>], warnings: &mut Vec<String>) -> Vec<SourceFile> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    'walk: while let Some(dir) = stack.pop() {
        let mut entries: Vec<_> = match fs::read_dir(&dir) {
            Ok(rd) => rd.filter_map(|e| e.ok()).collect(),
            Err(e) => {
                warnings.push(format!("cannot read {}: {}", dir.display(), e));
                continue;
            }
        };
        entries.sort_by_key(|e| e.file_name());
        let project_top = dir.as_path() == root || PROJECT_MARKERS.iter().any(|m| dir.join(m).is_file());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue; // avoid cycles
            }
            if ft.is_dir() {
                let ignored = name.starts_with('.')
                    || name.starts_with("cmake-build")
                    || IGNORED_DIRS.contains(&name.as_str())
                    || (project_top && OUTPUT_DIRS.contains(&name.as_str()));
                if !ignored {
                    stack.push(path);
                }
                continue;
            }
            let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
            let Some(pi) = parsers.iter().position(|p| p.extensions().contains(&ext.as_str())) else { continue };
            if files.len() >= MAX_FILES {
                warnings.push(format!("stopped after {MAX_FILES} files"));
                break 'walk;
            }
            if entry.metadata().map(|m| m.len()).unwrap_or(0) > MAX_FILE_BYTES {
                warnings.push(format!("skipped large file {}", path.display()));
                continue;
            }
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            files.push(SourceFile { path, rel, parser: pi });
        }
    }
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    files
}

pub fn scan_dir(root: &Path) -> std::io::Result<Diagram> {
    if !root.is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("not a directory: {}", root.display())));
    }
    let parsers = registry();
    let mut warnings = Vec::new();
    let files = collect_files(root, &parsers, &mut warnings);
    let mut classes: Vec<Class> = Vec::new();
    for f in &files {
        let Ok(bytes) = fs::read(&f.path) else { continue };
        classes.extend(parsers[f.parser].parse(&String::from_utf8_lossy(&bytes), &f.rel));
    }

    let mut diagram = crate::analyze::build(classes);
    diagram.files_scanned = files.len();
    diagram.warnings = warnings;
    diagram.backend = "built-in".to_string();
    Ok(diagram)
}
