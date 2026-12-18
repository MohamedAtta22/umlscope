//! Maps the core's toolkit-independent primitives onto an egui painter.

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use umlscope::scene::{Anchor, Prim, Rgba};

pub fn col(c: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c.0, c.1, c.2, c.3)
}

fn radius(r: f32) -> CornerRadius {
    CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)
}

/// Paints `prims` (screen coordinates relative to `origin`).
pub fn paint(painter: &Painter, origin: Pos2, prims: &[Prim]) {
    let at = |x: f32, y: f32| Pos2::new(origin.x + x, origin.y + y);
    for p in prims {
        match p {
            Prim::Rect { x, y, w, h, radius: r, fill, stroke } => {
                let rect = Rect::from_min_size(at(*x, *y), egui::vec2(*w, *h));
                if fill.3 > 0 {
                    painter.rect_filled(rect, radius(*r), col(*fill));
                }
                if let Some((c, width)) = stroke {
                    painter.rect_stroke(rect, radius(*r), Stroke::new(*width, col(*c)), StrokeKind::Inside);
                }
            }
            Prim::Line { a, b, color, width } => {
                painter.line_segment([at(a.0, a.1), at(b.0, b.1)], Stroke::new(*width, col(*color)));
            }
            Prim::Poly { pts, closed, fill, stroke, width } => {
                let pts: Vec<Pos2> = pts.iter().map(|q| at(q.0, q.1)).collect();
                let st = Stroke::new(*width, col(*stroke));
                match (closed, fill) {
                    (true, Some(f)) => {
                        painter.add(Shape::convex_polygon(pts, col(*f), st));
                    }
                    (true, None) => {
                        painter.add(Shape::closed_line(pts, st));
                    }
                    (false, _) => {
                        painter.add(Shape::line(pts, st));
                    }
                }
            }
            Prim::Circle { c, r, fill, stroke, width } => {
                let center = at(c.0, c.1);
                if let Some(f) = fill {
                    painter.circle_filled(center, *r, col(*f));
                }
                painter.circle_stroke(center, *r, Stroke::new(*width, col(*stroke)));
            }
            Prim::Text { x, y, anchor, text, size, color, bold, italic, underline, mono } => {
                if *size < 4.0 {
                    continue;
                }
                let font = if *mono { FontId::monospace(*size) } else { FontId::proportional(*size) };
                let align = match anchor {
                    Anchor::Center => Align2::CENTER_CENTER,
                    Anchor::Left => Align2::LEFT_CENTER,
                };
                let pos = at(*x, *y);
                let color = col(*color);
                let rect = if *italic {
                    // egui has no italic font file; a LayoutJob with `italics` shears the glyphs.
                    let mut job = egui::text::LayoutJob::default();
                    job.append(text, 0.0, egui::TextFormat { font_id: font.clone(), color, italics: true, ..Default::default() });
                    let galley = painter.layout_job(job);
                    let r = align.anchor_size(pos, galley.size());
                    painter.galley(r.min, galley, color);
                    r
                } else {
                    painter.text(pos, align, text, font.clone(), color)
                };
                if *bold {
                    // egui ships no bold font: draw twice, offset by half a pixel.
                    painter.text(pos + egui::vec2(0.6, 0.0), align, text, font, color);
                }
                if *underline {
                    painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0_f32, color));
                }
            }
        }
    }
}
