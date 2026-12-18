//! UMLScope 2 — the native desktop UI.
//!
//! All diagram logic (scanning, layout, drawing primitives, selection, filters,
//! search, inspector data, settings) lives in the `umlscope` core crate and is
//! unit-tested there. This crate only lays out egui widgets and paints the
//! core's primitives.
//!
//! NOTE: written against the eframe/egui 0.31 documentation; it has not been
//! compiled in the environment it was authored in (no crates.io access there).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod render;

const HELP: &str = "umlscope2 [DIR]\n\nUMLScope 2: native desktop UI. DIR (optional) is scanned on start.\n";

fn main() -> eframe::Result {
    let mut dir: Option<String> = None;
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("umlscope2 {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            s if s.starts_with('-') => {
                eprintln!("error: unknown option {s}\n\n{HELP}");
                std::process::exit(2);
            }
            s => dir = Some(s.to_string()),
        }
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("UMLScope")
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([760.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native("UMLScope", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, dir)))))
}
