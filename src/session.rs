//! UI-independent application state for the native app: background scanning,
//! selection and focus, relation filters, search, inspector data, hit-testing
//! and export. The egui layer only forwards input here and draws the result.

use crate::geometry::{self, EdgeGeom};
use crate::layout::{self, Layout};
use crate::model::*;
use crate::scene::{self, Palette, Prim};
use crate::settings::{self, Settings};
use crate::view::{self, Minimap, Viewport};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

pub struct Loaded {
    pub root: String,
    pub diagram: Diagram,
    pub layout: Layout,
    pub edges: Vec<EdgeGeom>,
    pub svg: String,
    pub ms: u128,
}

impl Loaded {
    pub fn count(&self, k: RelKind) -> usize {
        self.diagram.relations.iter().filter(|r| r.kind == k).count()
    }
}

pub struct Message {
    pub text: String,
    pub error: bool,
}

pub struct ClassGroup {
    pub title: String,
    pub items: Vec<usize>,
}

pub struct InspectorRel {
    pub kind: RelKind,
    /// True if the selected class is the `from` side.
    pub outgoing: bool,
    pub other: usize,
    pub other_name: String,
    pub label: String,
}

pub struct Inspector {
    pub title: String,
    pub qname: String,
    pub tags: Vec<String>,
    pub location: Option<String>,
    pub template: String,
    pub bases: Vec<String>,
    pub fields: Vec<String>,
    pub methods: Vec<String>,
    pub enumerators: Vec<String>,
    pub relations: Vec<InspectorRel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Node(usize),
    /// Index into `Diagram::relations`.
    Edge(usize),
    Nothing,
}

pub struct Session {
    pub settings: Settings,
    pub loaded: Option<Loaded>,
    pub vp: Viewport,
    /// Canvas size in px (set every frame by the UI).
    pub view: (f32, f32),
    pub selected: Option<usize>,
    pub query: String,
    pub scanning: bool,
    pub message: Option<Message>,
    rx: Option<Receiver<Result<Loaded, String>>>,
    want_fit: bool,
}

impl Session {
    pub fn new(settings: Settings) -> Session {
        Session { settings, loaded: None, vp: Viewport::default(), view: (800.0, 600.0), selected: None, query: String::new(), scanning: false, message: None, rx: None, want_fit: false }
    }

    pub fn say(&mut self, text: impl Into<String>, error: bool) {
        self.message = Some(Message { text: text.into(), error });
    }

    pub fn save_settings(&self) {
        settings::save(&self.settings);
    }

    // ── scanning ──

    /// Starts scanning `path` on a worker thread; `wake` is called when a result is ready (to repaint).
    pub fn scan(&mut self, path: &str, wake: Arc<dyn Fn() + Send + Sync>) {
        let path = path.trim().to_string();
        if path.is_empty() {
            self.say("Enter a folder path or use Browse…", true);
            return;
        }
        let opts = crate::Options { dependencies: self.settings.dependencies, backend: crate::Backend::parse(&self.settings.backend).unwrap_or_default() };
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.scanning = true;
        std::thread::spawn(move || {
            let res = (|| {
                let root = crate::server::canonical_dir(&path)?;
                let t = std::time::Instant::now();
                let out = std::panic::catch_unwind(|| crate::generate_with(&root, &opts))
                    .map_err(|_| "internal error while parsing this directory".to_string())?
                    .map_err(|e| e.to_string())?;
                let edges = geometry::edges(&out.diagram, &out.layout);
                Ok(Loaded { root: root.to_string_lossy().to_string(), diagram: out.diagram, layout: out.layout, edges, svg: out.svg, ms: t.elapsed().as_millis() })
            })();
            let _ = tx.send(res);
            wake();
        });
    }

    /// Collects a finished scan. Returns true if state changed.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        match rx.try_recv() {
            Ok(Ok(l)) => {
                self.rx = None;
                self.scanning = false;
                self.settings.last_path = l.root.clone();
                self.save_settings();
                let n = l.diagram.classes.iter().filter(|c| !c.external).count();
                let mut text = format!("{n} classes, {} relations from {} files in {} ms ({})", l.diagram.relations.len(), l.diagram.files_scanned, l.ms, l.diagram.backend);
                if n == 0 {
                    text = "No classes found in that folder.".into();
                }
                self.selected = None;
                self.query.clear();
                self.loaded = Some(l);
                self.want_fit = true;
                self.say(text, n == 0);
                true
            }
            Ok(Err(e)) => {
                self.rx = None;
                self.scanning = false;
                self.say(e, true);
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                self.scanning = false;
                self.say("The scan stopped unexpectedly.", true);
                true
            }
        }
    }

    // ── view ──

    /// Called every frame with the canvas size; performs a pending fit once a size is known.
    pub fn set_view(&mut self, w: f32, h: f32) {
        self.view = (w, h);
        if self.want_fit && w > 50.0 && h > 50.0 {
            self.want_fit = false;
            self.fit();
        }
    }
    fn view64(&self) -> (f64, f64) {
        (self.view.0 as f64, self.view.1 as f64)
    }
    pub fn fit(&mut self) {
        if let Some(l) = &self.loaded {
            self.vp = Viewport::fit((l.layout.width, l.layout.height), self.view64(), 24.0);
        }
    }
    pub fn set_zoom(&mut self, z: f64) {
        let v = self.view64();
        self.vp.set_zoom_centered(v, z);
    }
    pub fn zoom_by(&mut self, factor: f64) {
        let v = self.view64();
        self.vp.zoom_at((v.0 / 2.0, v.1 / 2.0), factor);
    }
    pub fn zoom_at(&mut self, screen: (f32, f32), factor: f64) {
        self.vp.zoom_at((screen.0 as f64, screen.1 as f64), factor);
    }
    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        self.vp.pan_by(dx as f64, dy as f64);
    }

    // ── selection ──

    pub fn select(&mut self, idx: Option<usize>) {
        let n = self.loaded.as_ref().map_or(0, |l| l.diagram.classes.len());
        self.selected = idx.filter(|&i| i < n);
    }
    pub fn focus(&mut self, idx: usize) {
        self.select(Some(idx));
        if let (Some(l), Some(_)) = (&self.loaded, self.selected) {
            let node = l.layout.nodes[idx];
            let v = (self.view.0 as f64, self.view.1 as f64);
            self.vp.focus(&node, v, 0.8);
        }
    }

    pub fn hit(&self, screen: (f32, f32)) -> Hit {
        let Some(l) = &self.loaded else { return Hit::Nothing };
        let w = self.vp.to_world((screen.0 as f64, screen.1 as f64));
        if let Some(i) = view::hit_node(&l.layout, w) {
            return Hit::Node(i);
        }
        let hidden = self.hidden_kinds();
        let visible: Vec<EdgeGeom> = l.edges.iter().filter(|g| !hidden.contains(&l.diagram.relations[g.rel].kind)).cloned().collect();
        view::hit_edge(&visible, w, 6.0 / self.vp.zoom).map_or(Hit::Nothing, Hit::Edge)
    }

    pub fn tooltip(&self, hit: Hit) -> Option<String> {
        let l = self.loaded.as_ref()?;
        match hit {
            Hit::Node(i) => {
                let c = &l.diagram.classes[i];
                Some(if c.external { format!("{} — external (not defined in scanned sources)", c.qname) } else { format!("{} — {}:{}", c.qname, c.file, c.line) })
            }
            Hit::Edge(r) => {
                let r = &l.diagram.relations[r];
                let lab = if r.label.is_empty() { String::new() } else { format!(": {}", r.label) };
                Some(format!("{} → {} ({}{})", l.diagram.classes[r.from].name, l.diagram.classes[r.to].name, r.kind.name(), lab))
            }
            Hit::Nothing => None,
        }
    }

    // ── filters ──

    pub fn hidden_kinds(&self) -> Vec<RelKind> {
        self.settings.hidden_kinds.iter().filter_map(|n| RelKind::from_name(n)).collect()
    }
    pub fn toggle_kind(&mut self, k: RelKind) {
        let n = k.name().to_string();
        if let Some(p) = self.settings.hidden_kinds.iter().position(|x| *x == n) {
            self.settings.hidden_kinds.remove(p);
        } else {
            self.settings.hidden_kinds.push(n);
        }
        self.save_settings();
    }

    // ── lists ──

    pub fn groups(&self) -> Vec<ClassGroup> {
        let Some(l) = &self.loaded else { return vec![] };
        let d = &l.diagram;
        if !self.query.trim().is_empty() {
            return vec![ClassGroup { title: "Results".into(), items: view::search(d, &self.query) }];
        }
        let mut by: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
        for (i, c) in d.classes.iter().enumerate() {
            let title = if c.external {
                "(external)".to_string()
            } else if c.namespace.is_empty() {
                "(global)".to_string()
            } else {
                c.namespace.clone()
            };
            by.entry(title).or_default().push(i);
        }
        by.into_iter()
            .map(|(title, mut items)| {
                items.sort_by_key(|&i| d.classes[i].display_name().to_lowercase());
                ClassGroup { title, items }
            })
            .collect()
    }

    pub fn inspector(&self, idx: usize) -> Option<Inspector> {
        let l = self.loaded.as_ref()?;
        let c = l.diagram.classes.get(idx)?;
        let mut tags = vec![c.kind.name().to_string(), c.lang.name().to_string()];
        if c.is_abstract {
            tags.push("abstract".into());
        }
        if c.external {
            tags.push("external".into());
        }
        let relations = l
            .diagram
            .relations
            .iter()
            .filter(|r| r.from == idx || r.to == idx)
            .map(|r| {
                let outgoing = r.from == idx;
                let other = if outgoing { r.to } else { r.from };
                InspectorRel { kind: r.kind, outgoing, other, other_name: l.diagram.classes[other].display_name(), label: r.label.clone() }
            })
            .collect();
        Some(Inspector {
            title: c.display_name(),
            qname: c.qname.clone(),
            tags,
            location: (!c.external).then(|| format!("{}:{}", c.file, c.line)),
            template: c.template_params.join(", "),
            bases: c.bases.iter().map(|b| format!("{}{}", if b.realization { "implements " } else { "" }, b.name)).collect(),
            fields: c.fields.iter().map(layout::field_label).collect(),
            methods: c.methods.iter().map(layout::method_label).collect(),
            enumerators: c.enumerators.clone(),
            relations,
        })
    }

    // ── drawing ──

    pub fn palette(&self) -> Palette {
        Palette::new(self.settings.dark)
    }

    pub fn scene(&self) -> Vec<Prim> {
        let Some(l) = &self.loaded else { return vec![] };
        let hidden = self.hidden_kinds();
        scene::build(&scene::Params { diagram: &l.diagram, layout: &l.layout, edges: &l.edges, vp: self.vp, view: self.view, palette: self.palette(), hidden: &hidden, selected: self.selected })
    }

    /// The scene for an arbitrary viewport and canvas size, with no selection or dimming (used for full-diagram PNG tiles).
    pub fn scene_for(&self, vp: Viewport, view: (f32, f32)) -> Vec<Prim> {
        let Some(l) = &self.loaded else { return vec![] };
        let hidden = self.hidden_kinds();
        scene::build(&scene::Params { diagram: &l.diagram, layout: &l.layout, edges: &l.edges, vp, view, palette: self.palette(), hidden: &hidden, selected: None })
    }

    pub fn minimap(&self, size: (f32, f32)) -> Vec<Prim> {
        match &self.loaded {
            Some(l) => scene::build_minimap(&l.diagram, &l.layout, &self.vp, self.view, size, &self.palette()),
            None => vec![],
        }
    }

    /// Centre the main view on the world point under minimap position `pos` (minimap px).
    pub fn minimap_jump(&mut self, size: (f32, f32), pos: (f32, f32)) {
        let Some(l) = &self.loaded else { return };
        let mm = Minimap::new((l.layout.width, l.layout.height), (size.0 as f64, size.1 as f64), 6.0);
        let w = mm.to_world((pos.0 as f64, pos.1 as f64));
        self.vp.pan = (self.view.0 as f64 / 2.0 - w.0 * self.vp.zoom, self.view.1 as f64 / 2.0 - w.1 * self.vp.zoom);
    }

    // ── export ──

    pub fn default_export_name(&self, ext: &str) -> String {
        let base = self.loaded.as_ref().and_then(|l| Path::new(&l.root).file_name().map(|n| n.to_string_lossy().to_string())).unwrap_or_else(|| "diagram".into());
        format!("uml-{base}.{ext}")
    }
    pub fn export_dir(&self) -> String {
        self.loaded.as_ref().map(|l| l.root.clone()).unwrap_or_default()
    }
    pub fn export_svg(&mut self, path: &str) {
        let r = match &self.loaded {
            Some(l) => std::fs::write(path, &l.svg).map_err(|e| format!("cannot write {path}: {e}")),
            None => Err("nothing to export yet".into()),
        };
        match r {
            Ok(()) => self.say(format!("Saved {path}"), false),
            Err(e) => self.say(e, true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn dir(p: &str) -> String {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(p).to_string_lossy().to_string()
    }

    fn loaded(path: &str) -> Session {
        let mut s = Session::new(Settings { backend: "builtin".into(), ..Settings::default() });
        // keep tests from writing the user's real config
        std::env::set_var("XDG_CONFIG_HOME", std::env::temp_dir().join("umlscope-test-cfg"));
        s.scan(&dir(path), Arc::new(|| {}));
        assert!(s.scanning);
        let t = Instant::now();
        while s.scanning && t.elapsed() < Duration::from_secs(20) {
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        s.set_view(1000.0, 700.0);
        s
    }

    #[test]
    fn scans_in_the_background_and_fits_the_view() {
        let s = loaded("examples/java_sample");
        let l = s.loaded.as_ref().expect("loaded");
        assert!(l.diagram.classes.iter().any(|c| c.name == "Product"));
        assert!(!s.message.as_ref().unwrap().error, "{:?}", s.message.as_ref().map(|m| &m.text));
        assert!(s.vp.zoom > 0.0 && s.vp.zoom <= 1.5);
        let tl = s.vp.to_screen((0.0, 0.0));
        let br = s.vp.to_screen((l.layout.width, l.layout.height));
        assert!(tl.0 >= 0.0 && br.0 <= 1000.0 + 1e-6 && tl.1 >= 0.0 && br.1 <= 700.0 + 1e-6, "{tl:?} {br:?}");
    }

    #[test]
    fn bad_paths_report_errors_instead_of_crashing() {
        let mut s = Session::new(Settings::default());
        s.scan("   ", Arc::new(|| {}));
        assert!(s.message.as_ref().unwrap().error && !s.scanning);
        s.scan("/definitely/not/here", Arc::new(|| {}));
        let t = Instant::now();
        while s.scanning && t.elapsed() < Duration::from_secs(5) {
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        let m = s.message.as_ref().unwrap();
        assert!(m.error && m.text.contains("/definitely/not/here"), "{}", m.text);
        assert!(s.loaded.is_none());
    }

    #[test]
    fn selection_focus_hit_testing_and_tooltips() {
        let mut s = loaded("examples/java_sample");
        let idx = s.loaded.as_ref().unwrap().diagram.classes.iter().position(|c| c.name == "Cart").unwrap();
        s.focus(idx);
        assert_eq!(s.selected, Some(idx));
        let n = s.loaded.as_ref().unwrap().layout.nodes[idx];
        let c = s.vp.to_screen((n.x + n.w / 2.0, n.y + 8.0));
        assert!((c.0 - 500.0).abs() < n.w * s.vp.zoom && s.vp.zoom >= 0.8);
        assert_eq!(s.hit((c.0 as f32, c.1 as f32)), Hit::Node(idx));
        let tip = s.tooltip(Hit::Node(idx)).unwrap();
        assert!(tip.contains("com.acme.shop.Cart") && tip.contains("Cart.java"), "{tip}");
        assert_eq!(s.hit((-9999.0, -9999.0)), Hit::Nothing);
        s.select(Some(10_000));
        assert_eq!(s.selected, None, "out-of-range selection is ignored");
    }

    #[test]
    fn filters_toggle_and_persist_in_settings() {
        let mut s = loaded("examples/java_sample");
        assert!(s.hidden_kinds().contains(&RelKind::Nested));
        s.toggle_kind(RelKind::Nested);
        s.toggle_kind(RelKind::Dependency);
        assert!(!s.hidden_kinds().contains(&RelKind::Nested) && s.hidden_kinds().contains(&RelKind::Dependency));
        let all = s.scene().len();
        s.toggle_kind(RelKind::Inheritance);
        assert!(s.scene().len() < all || s.loaded.as_ref().unwrap().count(RelKind::Inheritance) == 0);
    }

    #[test]
    fn groups_search_and_inspector() {
        let mut s = loaded("examples/java_sample");
        let g = s.groups();
        assert!(g.iter().any(|g| g.title == "com.acme.shop" && g.items.len() >= 8), "{:?}", g.iter().map(|g| (&g.title, g.items.len())).collect::<Vec<_>>());
        s.query = "cart".into();
        let g = s.groups();
        assert_eq!(g.len(), 1);
        let l = s.loaded.as_ref().unwrap();
        assert_eq!(l.diagram.classes[g[0].items[0]].name, "Cart");
        let p = l.diagram.classes.iter().position(|c| c.name == "Product").unwrap();
        let i = s.inspector(p).unwrap();
        assert!(i.tags.contains(&"abstract".to_string()) && i.tags.contains(&"java".to_string()));
        assert!(i.bases.iter().any(|b| b == "implements Priced"), "{:?}", i.bases);
        assert!(i.methods.iter().any(|m| m.contains("describe")) && i.location.as_deref().unwrap().contains("Product.java"));
        assert!(i.relations.iter().any(|r| r.kind == RelKind::Realization && r.outgoing));
        assert!(i.relations.iter().any(|r| r.kind == RelKind::Inheritance && !r.outgoing && r.other_name == "Book"));
        assert!(s.inspector(99_999).is_none());
    }

    #[test]
    fn zoom_pan_minimap_and_export() {
        let mut s = loaded("examples/py_sample");
        let z0 = s.vp.zoom;
        s.zoom_by(2.0);
        assert!((s.vp.zoom - (z0 * 2.0).min(crate::view::MAX_ZOOM)).abs() < 1e-9);
        s.set_zoom(1.0);
        assert!((s.vp.zoom - 1.0).abs() < 1e-9);
        s.pan_by(30.0, -20.0);
        let before = s.vp.pan;
        s.minimap_jump((200.0, 140.0), (100.0, 70.0));
        assert_ne!(before, s.vp.pan);
        assert_eq!(s.minimap((200.0, 140.0)).len(), s.loaded.as_ref().unwrap().diagram.classes.len() + 2);
        let out = std::env::temp_dir().join(format!("umlscope-test-{}.svg", std::process::id()));
        s.export_svg(out.to_str().unwrap());
        assert!(!s.message.as_ref().unwrap().error);
        assert!(std::fs::read_to_string(&out).unwrap().starts_with("<svg"));
        let _ = std::fs::remove_file(&out);
        assert_eq!(s.default_export_name("svg"), "uml-py_sample.svg");
        assert_eq!(s.default_export_name("png"), "uml-py_sample.png");
        s.export_svg("/definitely/not/here/x.svg");
        assert!(s.message.as_ref().unwrap().error);
    }
}
