//! UMLScope in a native window: the same UI, hosted in the operating system's
//! webview (WebKitGTK / WKWebView / WebView2) through `wry` + `tao`.
//!
//! The in-process, token-protected server from the `umlscope` crate serves the
//! UI; no browser is involved.
//!
//! NOTE: written against the wry 0.57 / tao 0.35 documentation; it has not been
//! compiled in the environment it was authored in (no crates.io access there).

use std::path::PathBuf;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop},
    window::WindowBuilder,
};
use wry::WebViewBuilder;
#[cfg(target_os = "linux")]
use {tao::platform::unix::WindowExtUnix, wry::WebViewBuilderExtUnix};

const HELP: &str = "umlscope-desktop [DIR] [--port N]\n\nOpens UMLScope in a native window.\n";

fn fail(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(2)
}

fn downloads_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(|h| PathBuf::from(h).join("Downloads"))
}

fn main() {
    let (mut dir, mut port) = (None::<String>, 7878u16);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return;
            }
            "--port" => port = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| fail("--port needs a number")),
            s if s.starts_with('-') => fail(&format!("unknown option {s}")),
            s => dir = Some(s.to_string()),
        }
    }
    let initial = dir.map(|d| std::fs::canonicalize(&d).map(|p| p.to_string_lossy().to_string()).unwrap_or(d));
    let url = umlscope::server::start(port, initial).unwrap_or_else(|e| fail(&format!("cannot start server: {e}")));

    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("UMLScope")
        .with_inner_size(LogicalSize::new(1400.0, 900.0))
        .with_min_inner_size(LogicalSize::new(640.0, 420.0))
        .build(&event_loop)
        .unwrap_or_else(|e| fail(&format!("cannot create window: {e}")));

    let builder = WebViewBuilder::new().with_url(url).with_download_started_handler(|_url, dest: &mut PathBuf| {
        // SVG / PNG exports: put them in ~/Downloads instead of failing silently.
        if let (Some(d), Some(name)) = (downloads_dir(), dest.file_name().map(|n| n.to_owned())) {
            *dest = d.join(name);
        }
        true
    });
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window);
    #[cfg(target_os = "linux")]
    let webview = builder.build_gtk(window.gtk_window());
    let webview = webview.unwrap_or_else(|e| fail(&format!("cannot create webview: {e}")));

    event_loop.run(move |event, _, control_flow| {
        let _keep_alive = &webview;
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent { event: WindowEvent::CloseRequested, .. } = event {
            *control_flow = ControlFlow::Exit;
        }
    });
}
