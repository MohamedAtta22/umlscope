use std::path::PathBuf;
use std::process::exit;

const HELP: &str = "\
umlscope — UML class diagrams from C++, Java and Python source

USAGE:
    umlscope [DIR] [OPTIONS]
    umlscope diff <OLD_DIR> <NEW_DIR>    Markdown report of design changes

With no output option, writes umlscope.html.

OPTIONS:
    --html <FILE>     Interactive report in a single file
    --png <FILE>      Image
    --svg <FILE>      Vector image
    --mermaid <FILE>  Mermaid class diagram; '-' = stdout
    --json <FILE>     Model as JSON; '-' = stdout
    --focus <NAME>    Only this class or package and its neighbors
    --depth <N>       How far --focus reaches (default 1)
    --no-deps         Omit parameter/return type relations
    -h, --help        Show this help
    -V, --version     Show version
";

fn die(msg: &str) -> ! {
    eprintln!("error: {msg}\n\nTry 'umlscope --help'.");
    exit(2)
}

fn save(path: &str, text: &str) {
    if path == "-" {
        println!("{text}");
    } else {
        std::fs::write(path, text).unwrap_or_else(|e| die(&format!("cannot write {path}: {e}")));
        eprintln!("wrote {path}");
    }
}

fn diff(dirs: &[String]) {
    let [old, new] = dirs else { die("diff needs two directories") };
    let load = |dir: &str| umlscope::generate(dir.as_ref(), true).unwrap_or_else(|e| die(&format!("{dir}: {e}"))).diagram;
    print!("{}", umlscope::diff::report(&load(old), load(new)));
}

fn main() {
    let all: Vec<String> = std::env::args().skip(1).collect();
    if all.first().is_some_and(|a| a == "diff") {
        return diff(&all[1..]);
    }

    let mut dir: Option<String> = None;
    let (mut html, mut png, mut svg, mut mermaid, mut json) = (None, None, None, None, None);
    let mut deps = true;
    let mut focus: Option<String> = None;
    let mut depth: usize = 1;

    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| die(&format!("{a} needs a value")));
        match a.as_str() {
            "-h" | "--help" => return print!("{HELP}"),
            "-V" | "--version" => return println!("umlscope {}", env!("CARGO_PKG_VERSION")),
            "--html" => html = Some(value()),
            "--png" => png = Some(value()),
            "--svg" => svg = Some(value()),
            "--mermaid" => mermaid = Some(value()),
            "--json" => json = Some(value()),
            "--no-deps" => deps = false,
            "--focus" => focus = Some(value()),
            "--depth" => depth = value().parse().unwrap_or_else(|_| die("--depth needs a whole number")),
            s if s.starts_with('-') => die(&format!("unknown option {s}")),
            s => {
                if dir.replace(s.to_string()).is_some() {
                    die("only one directory may be given");
                }
            }
        }
    }
    if html.is_none() && png.is_none() && svg.is_none() && mermaid.is_none() && json.is_none() {
        html = Some("umlscope.html".to_string());
    }

    let root = PathBuf::from(dir.unwrap_or_else(|| ".".into()));
    let mut out = umlscope::generate(&root, deps).unwrap_or_else(|e| die(&format!("{}: {e}", root.display())));
    if let Some(name) = &focus {
        umlscope::focus::apply(&mut out.diagram, name, depth).unwrap_or_else(|e| die(&e));
        out.layout = umlscope::layout::layout(&out.diagram);
        out.svg = umlscope::svg::render(&out.diagram, &out.layout);
    }

    if let Some(f) = &html {
        save(f, &umlscope::html::render(&out, &root));
    }
    if let Some(f) = &svg {
        save(f, &out.svg);
    }
    if let Some(f) = &mermaid {
        save(f, &umlscope::mermaid::render(&out.diagram));
    }
    if let Some(f) = &json {
        save(f, &umlscope::json::model_json(&out.diagram, &out.layout, None, &[]));
    }
    if let Some(f) = &png {
        let scale = umlscope::png::write(&out.svg, f).unwrap_or_else(|e| die(&format!("cannot write {f}: {e}")));
        eprintln!("wrote {f}");
        if scale < 0.5 {
            eprintln!("warning: the image was shrunk to {:.0}%; scan a smaller folder for readable text", scale * 100.0);
        }
    }

    eprintln!(
        "{} classes, {} relations from {} files",
        out.diagram.classes.iter().filter(|c| !c.external).count(),
        out.diagram.relations.len(),
        out.diagram.files_scanned
    );
    for w in &out.diagram.warnings {
        eprintln!("warning: {w}");
    }
}
