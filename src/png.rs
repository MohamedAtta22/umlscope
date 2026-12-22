//! PNG export: renders the SVG off screen with resvg.

use resvg::{tiny_skia, usvg};

const MAX_PIXELS: f32 = 80e6;

/// resvg cannot read CSS variables, so replace them with their fallback colors.
fn static_colors(svg: &str) -> String {
    let svg = svg.replace("fill:hsl(var(--h,215),55%,var(--u-hl,91%));", "");

    // give every header the color of its namespace
    let mut parts = svg.split("style=\"--h:");
    let mut out = parts.next().unwrap_or("").to_string();
    for part in parts {
        let hue: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        out.push_str("style=\"--h:");
        out.push_str(&part.replacen(
            "<rect class=\"u-hdr\"",
            &format!("<rect class=\"u-hdr\" fill=\"hsl({hue},55%,91%)\""),
            1,
        ));
    }

    // only the stylesheet uses var(); leave member text untouched
    let end = out.find("</style>").unwrap_or(0);
    let mut css = out[..end].to_string();
    while let Some(start) = css.find("var(--") {
        let Some(close) = css[start..].find(')').map(|i| start + i) else { break };
        let fallback = css[start..close].split_once(',').map_or("", |(_, f)| f.trim()).to_string();
        css.replace_range(start..=close, &fallback);
    }
    css + &out[end..]
}

/// Writes `svg` to `path` as a PNG and returns the scale used.
pub fn write(svg: &str, path: &str) -> Result<f32, String> {
    let mut opt = usvg::Options::default();
    opt.fontdb_mut().load_system_fonts();
    let tree = usvg::Tree::from_str(&static_colors(svg), &opt).map_err(|e| e.to_string())?;
    let size = tree.size();
    let scale = (MAX_PIXELS / (size.width() * size.height())).sqrt().min(2.0);
    let w = (size.width() * scale).floor().max(1.0) as u32;
    let h = (size.height() * scale).floor().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("image too large")?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.save_png(path).map_err(|e| e.to_string())?;
    Ok(scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_become_literal_colors() {
        let svg = concat!(
            "<svg><style>.a{fill:var(--u-node,#fff)}.u-hdr{fill:hsl(var(--h,215),55%,var(--u-hl,91%));}</style>",
            "<g style=\"--h:42\"><rect class=\"u-hdr\"/><text>var(--x,1)</text></g></svg>"
        );
        let out = static_colors(svg);
        assert!(out.contains(".a{fill:#fff}"));
        assert!(out.contains("fill=\"hsl(42,55%,91%)\""));
        assert!(out.contains("<text>var(--x,1)</text>"));
    }
}
