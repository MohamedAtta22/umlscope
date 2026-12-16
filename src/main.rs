use std::path::PathBuf;
use std::process::exit;

const HELP: &str = "\
umlscope — generate UML class diagrams from a source tree (C++, Java, Python)

USAGE:
    umlscope [DIR] [OPTIONS]

With no output option the interactive UI opens in its own app window
(Chrome/Edge/Chromium/Brave in app mode; falls back to your default browser).

OPTIONS:
    --svg <FILE>     Write the diagram as a standalone SVG and exit
    --json <FILE>    Write the model (classes, relations, layout) as JSON; '-' = stdout
    --gui            Launch the UI even when exporting
    --browser        Open the UI in a normal browser tab instead of an app window
    --port <N>       UI port (default 7878; next free port is used if busy)
    --no-open        Only start the server (no window, no access token); prints the URL
    --no-deps        Omit dependency (parameter/return type) relations
    --backend <B>    Parser: auto (default; libclang if found), clang, or builtin
    -h, --help       Show this help

ENVIRONMENT:
    UMLSCOPE_BROWSER   path of a Chromium-based browser to use for the app window
    -V, --version    Show version
";

fn die(msg: &str) -> ! {
    eprintln!("error: {msg}\n\nTry 'umlscope --help'.");
    exit(2)
}

fn main() {
    let mut dir: Option<String> = None;
    let mut svg: Option<String> = None;
    let mut json: Option<String> = None;
    let mut gui = false;
    let mut open = true;
    let mut browser_tab = false;
    let mut deps = true;
    let mut port: u16 = 7878;
    let mut backend = umlscope::Backend::Auto;

    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().unwrap_or_else(|| die(&format!("{name} needs a value")));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return;
            }
            "-V" | "--version" => {
                println!("umlscope {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--svg" => svg = Some(value("--svg")),
            "--json" => json = Some(value("--json")),
            "--gui" => gui = true,
            "--no-open" => open = false,
            "--browser" => browser_tab = true,
            "--no-deps" => deps = false,
            "--backend" => {
                let v = value("--backend");
                backend = umlscope::Backend::parse(&v).unwrap_or_else(|| die("--backend must be auto, clang or builtin"));
            }
            "--port" => port = value("--port").parse().unwrap_or_else(|_| die("--port must be a number 1-65535")),
            s if s.starts_with('-') => die(&format!("unknown option {s}")),
            s => {
                if dir.replace(s.to_string()).is_some() {
                    die("only one directory may be given");
                }
            }
        }
    }

    let exporting = svg.is_some() || json.is_some();
    if exporting {
        let root = PathBuf::from(dir.clone().unwrap_or_else(|| ".".into()));
        let out = match umlscope::generate_with(&root, &umlscope::Options { dependencies: deps, backend }) {
            Ok(o) => o,
            Err(e) => die(&format!("{}: {e}", root.display())),
        };
        if let Some(f) = &svg {
            std::fs::write(f, &out.svg).unwrap_or_else(|e| die(&format!("cannot write {f}: {e}")));
            eprintln!("wrote {f}");
        }
        if let Some(f) = &json {
            let j = umlscope::json::model_json(&out.diagram, &out.layout, None, &[]);
            if f == "-" {
                println!("{j}");
            } else {
                std::fs::write(f, j).unwrap_or_else(|e| die(&format!("cannot write {f}: {e}")));
                eprintln!("wrote {f}");
            }
        }
        eprintln!(
            "{} classes, {} relations from {} files ({})",
            out.diagram.classes.iter().filter(|c| !c.external).count(),
            out.diagram.relations.len(),
            out.diagram.files_scanned,
            out.diagram.backend
        );
        if !out.diagram.backend_note.is_empty() {
            eprintln!("note: {}", out.diagram.backend_note);
        }
        for w in &out.diagram.warnings {
            eprintln!("warning: {w}");
        }
    }
    if gui || !exporting {
        let initial = dir.map(|d| {
            std::fs::canonicalize(&d).map(|p| p.to_string_lossy().to_string()).unwrap_or(d)
        });
        use umlscope::server::{Config, Mode};
        let mode = if !open {
            Mode::Browser { open: false }
        } else if browser_tab {
            Mode::Browser { open: true }
        } else {
            Mode::Desktop
        };
        if let Err(e) = umlscope::server::serve(Config { port, initial, mode }) {
            die(&format!("cannot start UI: {e}"));
        }
    }
}
