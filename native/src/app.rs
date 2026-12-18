//! The egui application: widget layout and input forwarding. State and logic live in `umlscope::session`.
//!
//! Layout (all docked, nothing floats): top bar · class list (left) · diagram (centre) ·
//! details / legend tabs (right) · status bar.

use crate::render;
use eframe::egui::{self, Align, Color32, Key, Layout, PointerButton, Rect, RichText, Sense};
use std::sync::Arc;
use std::time::Duration;
use umlscope::desktop;
use umlscope::legend::{self, Symbol};
use umlscope::model::{Kind, RelKind};
use umlscope::scene::{self, Prim};
use umlscope::session::{Hit, Session};
use umlscope::settings;

const MINI: (f32, f32) = (200.0, 140.0);
const SYMBOL_W: f32 = 104.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Details,
    Legend,
}

/// A pending "Export PNG": the overlays are hidden for one frame, a screenshot is requested, and the
/// canvas region of the returned image is written to `path`.
struct PngJob {
    path: String,
    requested: bool,
    frames: u32,
}

/// A full-diagram PNG: the diagram is drawn at a readable zoom tile by tile (one canvas-sized tile per
/// screenshot) and the tiles are stitched into one image, so every class shows its full text.
struct FullJob {
    path: String,
    zoom: f64,
    ppp: f32,
    tile: (usize, usize), // tile size in physical px
    cols: usize,
    rows: usize,
    next: usize,
    requested: bool,
    frames: u32,
    out: (usize, usize),
    buf: Vec<u8>,
    saved_vp: umlscope::view::Viewport,
}

const FULL_MARGIN: f64 = 24.0;
const FULL_MIN_ZOOM: f64 = 0.8;
const FULL_MAX_PIXELS: f64 = 80_000_000.0;

pub struct App {
    s: Session,
    path: String,
    wake: Arc<dyn Fn() + Send + Sync>,
    mini_drag: bool,
    applied_dark: Option<bool>,
    tab: Tab,
    prev_selected: Option<usize>,
    canvas_rect: Option<Rect>,
    png: Option<PngJob>,
    full: Option<FullJob>,
    export_dialog: bool,
}

fn kind_letter(k: Kind) -> char {
    match k {
        Kind::Class => 'C',
        Kind::Struct => 'S',
        Kind::Interface => 'I',
        Kind::Enum => 'E',
        Kind::Union => 'U',
        Kind::Record => 'R',
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, start: Option<String>) -> App {
        let settings = settings::load();
        let ctx = cc.egui_ctx.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        let mut app = App {
            path: settings.last_path.clone(),
            s: Session::new(settings),
            wake,
            mini_drag: false,
            applied_dark: None,
            tab: Tab::Details,
            prev_selected: None,
            canvas_rect: None,
            png: None,
            full: None,
            export_dialog: false,
        };
        let first = start.or_else(|| (!app.path.is_empty() && std::path::Path::new(&app.path).is_dir()).then(|| app.path.clone()));
        if let Some(p) = first {
            app.path = p;
            app.go();
        }
        app
    }

    fn go(&mut self) {
        let p = self.path.clone();
        self.s.scan(&p, self.wake.clone());
    }

    fn browse(&mut self) {
        let start = if std::path::Path::new(&self.path).is_dir() { self.path.clone() } else { String::new() };
        match desktop::pick_folder(&start) {
            Ok(Some(p)) => {
                self.path = p;
                self.go();
            }
            Ok(None) => {}
            Err(e) => self.s.say(format!("{e}. Type the folder path instead."), true),
        }
    }

    /// Asks where to save (native dialog); falls back to the project folder when no dialog tool exists.
    fn ask_save_path(&mut self, ext: &str) -> Option<String> {
        if self.s.loaded.is_none() {
            self.s.say("Generate a diagram first.", true);
            return None;
        }
        let (dir, name) = (self.s.export_dir(), self.s.default_export_name(ext));
        match desktop::pick_save_file(&dir, &name) {
            Ok(p) => p,
            Err(_) => Some(format!("{}/{}", dir.trim_end_matches(['/', '\\']), name)),
        }
    }

    fn export_svg(&mut self) {
        if let Some(p) = self.ask_save_path("svg") {
            self.s.export_svg(&p);
        }
    }

    fn export_png(&mut self, ctx: &egui::Context) {
        if let Some(p) = self.ask_save_path("png") {
            self.png = Some(PngJob { path: p, requested: false, frames: 0 });
            ctx.request_repaint();
        }
    }

    fn export_full_png(&mut self, ctx: &egui::Context) {
        let (Some(rect), Some(l)) = (self.canvas_rect, &self.s.loaded) else { return };
        let ppp = ctx.pixels_per_point();
        let (cw, ch) = (l.layout.width + 2.0 * FULL_MARGIN, l.layout.height + 2.0 * FULL_MARGIN);
        // 100% if it fits, else shrink but never below the zoom where all text is still drawn
        let mut zoom = 1.0f64;
        let px = |z: f64| cw * z * ppp as f64 * ch * z * ppp as f64;
        if px(zoom) > FULL_MAX_PIXELS {
            zoom = (FULL_MAX_PIXELS / (cw * ch * (ppp as f64).powi(2))).sqrt().max(FULL_MIN_ZOOM);
        }
        if px(zoom) > FULL_MAX_PIXELS * 1.5 {
            self.s.say("This diagram is too large for a readable full-size PNG. Use Export SVG for the whole diagram, or Current view.", true);
            return;
        }
        let tile = (((rect.max.x * ppp).round() - (rect.min.x * ppp).round()) as usize, ((rect.max.y * ppp).round() - (rect.min.y * ppp).round()) as usize);
        if tile.0 < 50 || tile.1 < 50 {
            return;
        }
        let out = ((cw * zoom * ppp as f64).ceil() as usize, (ch * zoom * ppp as f64).ceil() as usize);
        let Some(path) = self.ask_save_path("png") else { return };
        self.full = Some(FullJob {
            path,
            zoom,
            ppp,
            tile,
            cols: out.0.div_ceil(tile.0),
            rows: out.1.div_ceil(tile.1),
            next: 0,
            requested: false,
            frames: 0,
            out,
            buf: vec![0; out.0 * out.1 * 4],
            saved_vp: self.s.vp,
        });
        ctx.request_repaint();
    }

    /// Collects tile screenshots of a full export and writes the PNG when all tiles are in.
    fn poll_full(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.full else { return };
        ctx.request_repaint();
        job.frames += 1;
        if !job.requested {
            return;
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let Some(img) = shot else {
            if job.frames > 120 {
                self.abort_full("PNG export failed: the screenshot never arrived (this graphics backend may not support it). Use Export SVG.");
            }
            return;
        };
        let Some(rect) = self.canvas_rect else { return };
        let region = img.region(&rect, Some(job.ppp));
        if region.width() != job.tile.0 || region.height() != job.tile.1 {
            self.abort_full("PNG export cancelled: the window was resized while exporting.");
            return;
        }
        let (col, row) = (job.next % job.cols, job.next / job.cols);
        let (dx, dy) = (col * job.tile.0, row * job.tile.1);
        for y in 0..region.height() {
            if dy + y >= job.out.1 {
                break;
            }
            for x in 0..region.width() {
                if dx + x >= job.out.0 {
                    break;
                }
                let px = region.pixels[y * region.width() + x].to_array();
                let o = ((dy + y) * job.out.0 + dx + x) * 4;
                job.buf[o..o + 4].copy_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        job.next += 1;
        job.requested = false;
        job.frames = 0;
        if job.next < job.cols * job.rows {
            return;
        }
        let Some(job) = self.full.take() else { return };
        self.s.vp = job.saved_vp;
        match image::save_buffer(&job.path, &job.buf, job.out.0 as u32, job.out.1 as u32, image::ColorType::Rgba8) {
            Ok(()) => self.s.say(format!("Saved {} ({}×{} px, full diagram)", job.path, job.out.0, job.out.1), false),
            Err(e) => self.s.say(format!("cannot write {}: {e}", job.path), true),
        }
    }

    fn abort_full(&mut self, msg: &str) {
        if let Some(job) = self.full.take() {
            self.s.vp = job.saved_vp;
        }
        self.s.say(msg, true);
    }

    /// The "current view or full diagram?" question shown after pressing Export PNG.
    fn export_dialog(&mut self, ctx: &egui::Context) {
        if !self.export_dialog {
            return;
        }
        let mut choice = None;
        egui::Window::new("Export PNG").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new("What should the image contain?").strong());
            ui.add_space(6.0);
            if ui.add_sized([380.0, 34.0], egui::Button::new("Current view  (exactly what the canvas shows now)")).clicked() {
                choice = Some(1);
            }
            ui.add_space(4.0);
            if ui.add_sized([380.0, 34.0], egui::Button::new("Full diagram  (every class, all text readable)")).clicked() {
                choice = Some(2);
            }
            ui.add_space(4.0);
            ui.label(RichText::new("Full diagram is captured in tiles at 100% zoom, so the window flickers for a moment. Do not resize it meanwhile.").small().weak());
            ui.add_space(4.0);
            if ui.button("Cancel").clicked() {
                choice = Some(0);
            }
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            choice = Some(0);
        }
        if let Some(c) = choice {
            self.export_dialog = false;
            match c {
                1 => self.export_png(ctx),
                2 => self.export_full_png(ctx),
                _ => {}
            }
        }
    }

    /// Finishes a PNG export when the screenshot event arrives.
    fn poll_png(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.png else { return };
        job.frames += 1;
        ctx.request_repaint();
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let timed_out = job.frames > 90;
        if shot.is_none() && !timed_out {
            return;
        }
        let Some(job) = self.png.take() else { return };
        let (Some(img), Some(rect)) = (shot, self.canvas_rect) else {
            self.s.say("PNG export failed: the screenshot never arrived (this graphics backend may not support it). Use Export SVG.", true);
            return;
        };
        let region = img.region(&rect, Some(ctx.pixels_per_point()));
        let (w, h) = (region.width() as u32, region.height() as u32);
        match image::save_buffer(&job.path, region.as_raw(), w, h, image::ColorType::Rgba8) {
            Ok(()) => self.s.say(format!("Saved {} ({w}×{h} px, the current view)", job.path), false),
            Err(e) => self.s.say(format!("cannot write {}: {e}", job.path), true),
        }
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        if self.applied_dark != Some(self.s.settings.dark) {
            ctx.set_visuals(if self.s.settings.dark { egui::Visuals::dark() } else { egui::Visuals::light() });
            self.applied_dark = Some(self.s.settings.dark);
        }
    }

    fn handle_drop_and_keys(&mut self, ctx: &egui::Context) {
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if let Some(p) = dropped.first() {
            let dir = if p.is_dir() { p.clone() } else { p.parent().map(|x| x.to_path_buf()).unwrap_or_else(|| p.clone()) };
            self.path = dir.to_string_lossy().to_string();
            self.go();
        }
        let (ctrl_f, ctrl_o) = ctx.input(|i| (i.modifiers.command && i.key_pressed(Key::F), i.modifiers.command && i.key_pressed(Key::O)));
        if ctrl_f {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("search")));
        }
        if ctrl_o {
            self.browse();
        }
        if !ctx.wants_keyboard_input() {
            let (fit, one, mini, esc, plus, minus) = ctx.input(|i| {
                (i.key_pressed(Key::Num0), i.key_pressed(Key::Num1), i.key_pressed(Key::M), i.key_pressed(Key::Escape), i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals), i.key_pressed(Key::Minus))
            });
            if fit {
                self.s.fit();
            }
            if one {
                self.s.set_zoom(1.0);
            }
            if mini {
                self.s.settings.minimap = !self.s.settings.minimap;
                self.s.save_settings();
            }
            if esc {
                self.s.select(None);
            }
            if plus {
                self.s.zoom_by(1.25);
            }
            if minus {
                self.s.zoom_by(0.8);
            }
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.strong("UMLScope");
                let edit = ui.add(egui::TextEdit::singleline(&mut self.path).hint_text("/path/to/your/project").desired_width((ui.available_width() - 600.0).max(160.0)));
                if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.go();
                }
                if ui.button("Browse…").clicked() {
                    self.browse();
                }
                egui::ComboBox::from_id_salt("backend").selected_text(format!("Parser: {}", self.s.settings.backend)).show_ui(ui, |ui| {
                    for b in ["auto", "clang", "builtin"] {
                        if ui.selectable_value(&mut self.s.settings.backend, b.to_string(), b).changed() {
                            self.s.save_settings();
                        }
                    }
                });
                if ui.checkbox(&mut self.s.settings.dependencies, "Dependencies").changed() {
                    self.s.save_settings();
                }
                let label = if self.s.scanning { "Scanning…" } else { "Generate" };
                if ui.add_enabled(!self.s.scanning, egui::Button::new(label)).clicked() {
                    self.go();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // plain text labels: egui's built-in fonts have no sun/moon glyphs
                    let theme = if self.s.settings.dark { "Light mode" } else { "Dark mode" };
                    if ui.button(theme).on_hover_text("Switch between light and dark theme").clicked() {
                        self.s.settings.dark = !self.s.settings.dark;
                        self.s.save_settings();
                    }
                    if ui.add_enabled(self.png.is_none() && self.full.is_none() && self.s.loaded.is_some(), egui::Button::new("Export PNG")).on_hover_text("Saves the diagram as an image (asks: current view or full diagram)").clicked() {
                        self.export_dialog = true;
                    }
                    if ui.button("Export SVG").on_hover_text("Saves the whole diagram as a vector image").clicked() {
                        self.export_svg();
                    }
                });
            });
            ui.add_space(4.0);
        });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(j) = &self.full {
                    ui.spinner();
                    ui.label(format!("Exporting PNG… tile {}/{}", (j.next + 1).min(j.cols * j.rows), j.cols * j.rows));
                } else if self.s.scanning {
                    ui.spinner();
                    ui.label("Scanning…");
                } else if let Some(m) = &self.s.message {
                    let color = if m.error { Color32::from_rgb(220, 70, 70) } else { ui.visuals().weak_text_color() };
                    ui.label(RichText::new(&m.text).color(color));
                } else {
                    ui.label(RichText::new("Pick a folder with C++, Java or Python sources.").weak());
                }
                if let Some(l) = &self.s.loaded {
                    let n = l.diagram.warnings.len() + usize::from(!l.diagram.backend_note.is_empty());
                    if n > 0 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut tip = l.diagram.backend_note.clone();
                            for w in l.diagram.warnings.iter().take(12) {
                                tip.push_str(&format!("\n{w}"));
                            }
                            ui.label(RichText::new(format!("Notes ({n})")).color(Color32::from_rgb(200, 140, 30))).on_hover_text(tip.trim());
                        });
                    }
                }
            });
        });
    }

    fn class_panel(&mut self, ctx: &egui::Context) {
        let mut focus: Option<usize> = None;
        let rows: Vec<(String, Vec<(usize, String)>)> = match &self.s.loaded {
            Some(l) => self
                .s
                .groups()
                .into_iter()
                .map(|g| (g.title, g.items.into_iter().map(|i| (i, format!("{}  {}", kind_letter(l.diagram.classes[i].kind), l.diagram.classes[i].display_name()))).collect()))
                .collect(),
            None => vec![],
        };
        egui::SidePanel::left("classes").default_width(250.0).min_width(180.0).resizable(true).show(ctx, |ui| {
            ui.add_space(4.0);
            let search = ui.add(egui::TextEdit::singleline(&mut self.s.query).id(egui::Id::new("search")).hint_text("Search classes (Ctrl+F)").desired_width(f32::INFINITY));
            if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                focus = rows.first().and_then(|g| g.1.first()).map(|x| x.0);
            }
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut budget = 4000usize;
                for (title, items) in &rows {
                    ui.add_space(4.0);
                    ui.label(RichText::new(title.to_uppercase()).small().weak());
                    for (i, name) in items {
                        if budget == 0 {
                            ui.label(RichText::new("… more (narrow the search)").weak());
                            return;
                        }
                        budget -= 1;
                        if ui.selectable_label(self.s.selected == Some(*i), RichText::new(name).monospace()).clicked() {
                            focus = Some(*i);
                        }
                    }
                }
                if rows.is_empty() && self.s.loaded.is_some() {
                    ui.label(RichText::new("No matches.").weak());
                }
            });
        });
        if let Some(i) = focus {
            self.s.focus(i);
        }
    }

    /// Right-hand panel: always present, with a "Class details" and a "Legend" tab.
    fn right_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("right").default_width(330.0).min_width(240.0).resizable(true).show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Details, "Class details");
                ui.selectable_value(&mut self.tab, Tab::Legend, "Legend");
            });
            ui.separator();
            match self.tab {
                Tab::Details => self.details_tab(ui),
                Tab::Legend => self.legend_tab(ui),
            }
        });
    }

    fn details_tab(&mut self, ui: &mut egui::Ui) {
        let Some(ins) = self.s.selected.and_then(|i| self.s.inspector(i)) else {
            ui.add_space(8.0);
            ui.label(RichText::new("No class selected.").strong());
            ui.label("Click a class in the diagram or in the list to see its fields, methods and relationships here. Open the Legend tab to see what the symbols mean.");
            return;
        };
        let (mut jump, mut close) = (None::<usize>, false);
        ui.horizontal(|ui| {
            ui.heading(&ins.title);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Close").on_hover_text("Deselect (Esc)").clicked() {
                    close = true;
                }
            });
        });
        ui.label(RichText::new(&ins.qname).weak().small());
        ui.horizontal_wrapped(|ui| {
            for t in &ins.tags {
                ui.label(RichText::new(t).small().code());
            }
        });
        if let Some(loc) = &ins.location {
            ui.label(RichText::new(loc).small().monospace());
        }
        if !ins.template.is_empty() {
            ui.label(format!("template <{}>", ins.template));
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let section = |ui: &mut egui::Ui, title: &str, items: &[String]| {
                if items.is_empty() {
                    return;
                }
                ui.add_space(6.0);
                ui.label(RichText::new(format!("{} ({})", title.to_uppercase(), items.len())).small().strong());
                for it in items {
                    ui.monospace(it);
                }
            };
            section(ui, "Bases", &ins.bases);
            section(ui, "Enumerators", &ins.enumerators);
            section(ui, "Fields", &ins.fields);
            section(ui, "Methods", &ins.methods);
            if !ins.relations.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("RELATIONSHIPS ({})", ins.relations.len())).small().strong());
                for r in &ins.relations {
                    let arrow = if r.outgoing { "->" } else { "<-" };
                    let extra = if r.label.is_empty() { String::new() } else { format!(" ({})", r.label) };
                    if ui.link(format!("{arrow} {} {}{extra}", r.kind.name(), r.other_name)).clicked() {
                        jump = Some(r.other);
                    }
                }
            }
        });
        if close {
            self.s.select(None);
        }
        if let Some(j) = jump {
            self.s.focus(j);
        }
    }

    fn legend_tab(&mut self, ui: &mut egui::Ui) {
        let pal = self.s.palette();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for sec in legend::sections() {
                ui.add_space(8.0);
                ui.label(RichText::new(sec.title).strong().size(17.0));
                ui.separator();
                for en in &sec.entries {
                    ui.horizontal(|ui| {
                        let size = egui::vec2(SYMBOL_W, 28.0);
                        match &en.symbol {
                            Symbol::Relation(k) => {
                                let (rect, painter) = ui.allocate_painter(size, Sense::hover());
                                render::paint(&painter, rect.rect.min, &legend::relation_sample(*k, size.x, size.y, &pal));
                            }
                            Symbol::DashedBox => {
                                let (rect, painter) = ui.allocate_painter(size, Sense::hover());
                                let ring = [(2.0, 2.0), (size.x - 2.0, 2.0), (size.x - 2.0, size.y - 2.0), (2.0, size.y - 2.0), (2.0, 2.0)];
                                let mut prims = vec![Prim::Rect { x: 2.0, y: 2.0, w: size.x - 4.0, h: size.y - 4.0, radius: 3.0, fill: pal.header("legend"), stroke: None }];
                                scene::dashed(&ring, 5.0, 3.0, pal.stroke, 1.2, &mut prims);
                                render::paint(&painter, rect.rect.min, &prims);
                            }
                            Symbol::Text(t) => {
                                ui.add_sized(size, egui::Label::new(RichText::new(*t).monospace().size(16.0)));
                            }
                            Symbol::Italic(t) => {
                                ui.add_sized(size, egui::Label::new(RichText::new(*t).monospace().size(16.0).italics()));
                            }
                            Symbol::Underline(t) => {
                                ui.add_sized(size, egui::Label::new(RichText::new(*t).monospace().size(16.0).underline()));
                            }
                        }
                        ui.label(RichText::new(en.title).strong().size(15.0));
                    });
                    ui.label(RichText::new(en.text).size(14.0));
                    ui.add_space(6.0);
                }
            }
        });
    }

    fn diagram_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| self.diagram_contents(ui));
    }

    fn diagram_contents(&mut self, ui: &mut egui::Ui) {
        // toolbar
        ui.horizontal_wrapped(|ui| {
            if ui.button("−").on_hover_text("Zoom out (-)").clicked() {
                self.s.zoom_by(0.8);
            }
            ui.label(RichText::new(format!("{:.0}%", self.s.vp.zoom * 100.0)).monospace());
            if ui.button("+").on_hover_text("Zoom in (+)").clicked() {
                self.s.zoom_by(1.25);
            }
            if ui.button("Fit").on_hover_text("Fit to window (0)").clicked() {
                self.s.fit();
            }
            if ui.button("1:1").on_hover_text("Actual size (1)").clicked() {
                self.s.set_zoom(1.0);
            }
            if ui.checkbox(&mut self.s.settings.minimap, "Minimap").on_hover_text("Overview map (M)").changed() {
                self.s.save_settings();
            }
            if ui.checkbox(&mut self.s.settings.touchpad, "Touchpad").on_hover_text("Two-finger scroll pans instead of zooming. Ctrl+scroll zooms.").changed() {
                self.s.save_settings();
            }
            if let Some(l) = &self.s.loaded {
                ui.label(RichText::new(format!("{} classes · {} relations", l.diagram.classes.iter().filter(|c| !c.external).count(), l.diagram.relations.len())).weak());
            }
        });
        // relation filter chips
        if self.s.loaded.is_some() {
            let hidden = self.s.hidden_kinds();
            let mut toggle: Option<RelKind> = None;
            ui.horizontal_wrapped(|ui| {
                for k in RelKind::ALL {
                    let n = self.s.loaded.as_ref().map_or(0, |l| l.count(k));
                    if n == 0 {
                        continue;
                    }
                    let mut on = !hidden.contains(&k);
                    if ui.checkbox(&mut on, format!("{} {n}", k.name())).changed() {
                        toggle = Some(k);
                    }
                }
            });
            if let Some(k) = toggle {
                self.s.toggle_kind(k);
            }
        }
        ui.add_space(2.0);

        // canvas: fills the remaining space
        let size = ui.available_size().max(egui::vec2(120.0, 120.0));
        let (resp, painter) = ui.allocate_painter(size, Sense::click_and_drag());
        let rect = resp.rect;
        self.canvas_rect = Some(rect);
        let pal = self.s.palette();
        painter.rect_filled(rect, egui::CornerRadius::ZERO, render::col(pal.bg));
        self.s.set_view(rect.width(), rect.height());

        if self.s.loaded.is_none() {
            let msg = if self.s.scanning { "Scanning…" } else { "Pick a folder to diagram — Browse…, type a path, or drop a folder here" };
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(15.0), render::col(pal.muted));
            return;
        }

        let exporting = self.png.is_some() || self.full.is_some();
        // full-diagram export: draw the current tile at the export zoom and capture it; no input meanwhile
        if let Some(job) = &mut self.full {
            let t = job.next.min(job.cols * job.rows - 1);
            let (col, row) = (t % job.cols, t / job.cols);
            let per_px = job.zoom * job.ppp as f64; // image px per world unit
            let (x0, y0) = ((col * job.tile.0) as f64 / per_px - FULL_MARGIN, (row * job.tile.1) as f64 / per_px - FULL_MARGIN);
            let vp = umlscope::view::Viewport { zoom: job.zoom, pan: (-x0 * job.zoom, -y0 * job.zoom) };
            self.s.vp = vp;
            render::paint(&painter, rect.min, &self.s.scene_for(vp, (rect.width(), rect.height())));
            if !job.requested {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                job.requested = true;
                job.frames = 0;
            }
            return;
        }
        let rel = |p: egui::Pos2| (p.x - rect.min.x, p.y - rect.min.y);
        let mini_rect = Rect::from_min_size(rect.right_bottom() - egui::vec2(MINI.0 + 12.0, MINI.1 + 12.0), egui::vec2(MINI.0, MINI.1));
        let show_mini = self.s.settings.minimap && !exporting;
        let in_mini = |p: egui::Pos2| show_mini && mini_rect.contains(p);

        // zoom / pan from wheel, touchpad and touch
        if resp.hovered() {
            let (events, pinch) = ui.input(|i| (i.events.clone(), i.zoom_delta()));
            let touchpad_mode = self.s.settings.touchpad;
            // `pinch` already covers Ctrl+scroll and two-finger touchscreen pinch (egui folds them together).
            let mut zoom = pinch as f64;
            for e in &events {
                if let egui::Event::MouseWheel { unit, delta, modifiers } = e {
                    if modifiers.ctrl || modifiers.command {
                        continue; // counted in `pinch`
                    }
                    let line = matches!(unit, egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page);
                    if touchpad_mode || !line {
                        // smooth (touchpad) scrolling pans; line-based scroll in touchpad mode pans in bigger steps
                        let k = if line { 40.0 } else { 1.0 };
                        self.s.pan_by(delta.x * k, delta.y * k);
                    } else {
                        zoom *= (delta.y as f64 * 0.12).exp();
                    }
                }
            }
            if (zoom - 1.0).abs() > 1e-6 {
                if let Some(h) = resp.hover_pos() {
                    self.s.zoom_at(rel(h), zoom);
                }
            }
        }
        if resp.drag_started() {
            self.mini_drag = ui.input(|i| i.pointer.press_origin()).map_or(false, in_mini);
        }
        if resp.dragged_by(PointerButton::Primary) || resp.dragged_by(PointerButton::Middle) {
            if self.mini_drag {
                if let Some(p) = resp.interact_pointer_pos() {
                    self.s.minimap_jump(MINI, (p.x - mini_rect.min.x, p.y - mini_rect.min.y));
                }
            } else {
                let d = resp.drag_delta();
                self.s.pan_by(d.x, d.y);
            }
        }
        if resp.drag_stopped() {
            self.mini_drag = false;
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                if in_mini(p) {
                    self.s.minimap_jump(MINI, (p.x - mini_rect.min.x, p.y - mini_rect.min.y));
                } else {
                    match self.s.hit(rel(p)) {
                        Hit::Node(i) => self.s.select(Some(i)),
                        _ => self.s.select(None),
                    }
                }
            }
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                if let Hit::Node(i) = self.s.hit(rel(p)) {
                    self.s.focus(i);
                }
            }
        }

        // draw
        render::paint(&painter, rect.min, &self.s.scene());
        if show_mini {
            render::paint(&painter, mini_rect.min, &self.s.minimap(MINI));
        }

        // a pending PNG export: this frame was drawn without overlays, so capture it now
        if let Some(job) = &mut self.png {
            if !job.requested {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                job.requested = true;
            }
            return;
        }

        // hover feedback
        if let Some(h) = resp.hover_pos().filter(|p| !in_mini(*p)) {
            if !resp.dragged() {
                let hit = self.s.hit(rel(h));
                if hit != Hit::Nothing {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if let Some(t) = self.s.tooltip(hit) {
                    resp.clone().on_hover_text_at_pointer(t);
                }
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.s.poll();
        if self.s.scanning {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        self.apply_theme(ctx);
        self.handle_drop_and_keys(ctx);
        self.poll_png(ctx);
        self.poll_full(ctx);
        self.top_bar(ctx);
        self.status_bar(ctx);
        self.class_panel(ctx);
        self.right_panel(ctx);
        self.diagram_panel(ctx);
        self.export_dialog(ctx);
        // selecting a class (anywhere) shows its details
        if self.s.selected != self.prev_selected {
            if self.s.selected.is_some() {
                self.tab = Tab::Details;
            }
            self.prev_selected = self.s.selected;
        }
    }
}
