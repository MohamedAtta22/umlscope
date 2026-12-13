//! Language front-ends (C++, Java, Python). To add another language: implement
//! [`LanguageParser`] in its own file and register it in [`registry`].
//!
//! C++ has two interchangeable backends: the built-in tolerant parser
//! (`cpp`, zero setup) and libclang (`clang`, exact types, needs the library).

pub mod clang;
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
    /// True if libclang can parse this language's files.
    fn clang_capable(&self) -> bool {
        false
    }
}

pub fn registry() -> Vec<Box<dyn LanguageParser>> {
    vec![Box::new(cpp::CppParser), Box::new(java::JavaParser), Box::new(python::PythonParser)]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Backend {
    /// Use libclang when it can be loaded, otherwise the built-in parser.
    #[default]
    Auto,
    /// Require libclang (error if unavailable).
    Clang,
    /// Always use the built-in parser.
    Builtin,
}

impl Backend {
    pub fn parse(s: &str) -> Option<Backend> {
        match s.to_ascii_lowercase().as_str() {
            "auto" | "" => Some(Backend::Auto),
            "clang" | "libclang" => Some(Backend::Clang),
            "builtin" | "built-in" => Some(Backend::Builtin),
            _ => None,
        }
    }
}

const IGNORED_DIRS: &[&str] = &[
    "node_modules", "target", "build", "out", "dist", "third_party", "thirdparty", "vendor",
    "external", "_deps", "CMakeFiles", "__pycache__", "venv", "site-packages", "dist-packages",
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
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_symlink() {
                continue; // avoid cycles
            }
            if ft.is_dir() {
                let ignored = name.starts_with('.') || name.starts_with("cmake-build") || IGNORED_DIRS.contains(&name.as_str());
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

pub fn scan_dir(root: &Path, backend: Backend) -> std::io::Result<Diagram> {
    if !root.is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("not a directory: {}", root.display())));
    }
    let parsers = registry();
    let mut warnings = Vec::new();
    let files = collect_files(root, &parsers, &mut warnings);
    let mut per_file: Vec<Option<Vec<Class>>> = vec![None; files.len()];
    let mut backend_name = String::from("built-in");
    let mut backend_note = String::new();

    if backend != Backend::Builtin {
        let idx: Vec<usize> = (0..files.len()).filter(|&i| parsers[files[i].parser].clang_capable()).collect();
        if !idx.is_empty() {
            match clang::Lib::get() {
                Ok(lib) => {
                    let input: Vec<(PathBuf, String)> = idx.iter().map(|&i| (files[i].path.clone(), files[i].rel.clone())).collect();
                    let out = clang::parse_files(&lib, root, &input);
                    warnings.extend(out.warnings);
                    let mut failed = 0;
                    for (k, res) in out.per_file.into_iter().enumerate() {
                        match res {
                            Some(c) => per_file[idx[k]] = Some(c),
                            None => failed += 1,
                        }
                    }
                    if failed > 0 {
                        warnings.push(format!("libclang could not parse {failed} file(s); used the built-in parser for those"));
                    }
                    backend_name = format!("clang {}", lib.version);
                }
                Err(e) => {
                    if backend == Backend::Clang {
                        return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, e));
                    }
                    backend_note = format!("libclang unavailable ({e}); used the built-in parser");
                }
            }
        }
    }

    let mut classes: Vec<Class> = Vec::new();
    for (i, f) in files.iter().enumerate() {
        match per_file[i].take() {
            Some(c) => classes.extend(c),
            None => {
                let Ok(bytes) = fs::read(&f.path) else { continue };
                classes.extend(parsers[f.parser].parse(&String::from_utf8_lossy(&bytes), &f.rel));
            }
        }
    }

    let mut diagram = crate::analyze::build(classes);
    diagram.files_scanned = files.len();
    diagram.warnings = warnings;
    diagram.backend = backend_name;
    diagram.backend_note = backend_note;
    Ok(diagram)
}
