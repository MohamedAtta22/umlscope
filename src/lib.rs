//! UMLScope core: parse source trees into a language-neutral UML model,
//! lay it out, and render it (SVG / JSON). The CLI and the GUI server are
//! thin shells around [`generate`].

pub mod analyze;
pub mod desktop;
pub mod geometry;
pub mod json;
pub mod jsonparse;
pub mod layout;
pub mod legend;
pub mod model;
pub mod parser;
pub mod scene;
pub mod settings;
pub mod server;
pub mod session;
pub mod svg;
pub mod view;

use std::path::Path;

pub struct Output {
    pub diagram: model::Diagram,
    pub layout: layout::Layout,
    pub svg: String,
}

pub use parser::Backend;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub dependencies: bool,
    pub backend: Backend,
}

impl Default for Options {
    fn default() -> Self {
        Options { dependencies: true, backend: Backend::Auto }
    }
}

/// Scan `root`, build the model, lay it out and render the SVG.
pub fn generate_with(root: &Path, opts: &Options) -> std::io::Result<Output> {
    let mut diagram = parser::scan_dir(root, opts.backend)?;
    if !opts.dependencies {
        diagram.relations.retain(|r| r.kind != model::RelKind::Dependency);
    }
    let layout = layout::layout(&diagram);
    let svg = svg::render(&diagram, &layout);
    Ok(Output { diagram, layout, svg })
}

/// Convenience wrapper using the default backend selection (`Auto`).
pub fn generate(root: &Path, include_dependencies: bool) -> std::io::Result<Output> {
    generate_with(root, &Options { dependencies: include_dependencies, ..Options::default() })
}
