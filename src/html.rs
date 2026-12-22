//! Single-file HTML report: the viewer with the diagram data embedded.

use crate::json::{esc, model_json};
use crate::Output;
use std::path::Path;

const VIEWER: &str = include_str!("../assets/index.html");

/// Controls that needed the old local server.
const HIDE: &str = "<style>#scanForm,#browseBtn,#backend,#hintBrowse{display:none!important}</style>";

pub fn render(out: &Output, root: &Path) -> String {
    // only the folder name: a shared report should not reveal local paths
    let name = root
        .canonicalize()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "project".into());
    let extra = [("root", esc(&name)), ("ms", "0".to_string())];
    // "<\/" keeps source text such as "</script>" from ending the script block
    let data = model_json(&out.diagram, &out.layout, Some(&out.svg), &extra).replace("</", "<\\/");
    let tail = format!("{HIDE}\n<script>window.__umlscope.load({data});</script>\n");
    let at = VIEWER.rfind("</body>").unwrap_or(VIEWER.len());
    format!("{}{}{}", &VIEWER[..at], tail, &VIEWER[at..])
}
