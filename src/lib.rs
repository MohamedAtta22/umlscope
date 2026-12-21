//! UMLScope core: parse source trees into a language-neutral UML model,
//! lay it out, and render it (SVG / JSON). The CLI and the GUI server are
//! thin shells around [`generate`].

pub mod analyze;
pub mod diff;
pub mod focus;
pub mod geometry;
pub mod html;
pub mod json;
pub mod layout;
pub mod mermaid;
pub mod model;
pub mod parser;
pub mod png;
pub mod svg;

use std::path::Path;

pub struct Output {
    pub diagram: model::Diagram,
    pub layout: layout::Layout,
    pub svg: String,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub dependencies: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { dependencies: true }
    }
}

/// Scan `root`, build the model, lay it out and render the SVG.
pub fn generate_with(root: &Path, opts: &Options) -> std::io::Result<Output> {
    let mut diagram = parser::scan_dir(root)?;
    if !opts.dependencies {
        diagram.relations.retain(|r| r.kind != model::RelKind::Dependency);
    }
    let layout = layout::layout(&diagram);
    let svg = svg::render(&diagram, &layout);
    Ok(Output { diagram, layout, svg })
}

/// Convenience wrapper.
pub fn generate(root: &Path, include_dependencies: bool) -> std::io::Result<Output> {
    generate_with(root, &Options { dependencies: include_dependencies })
}
