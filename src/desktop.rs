//! Desktop integration with no extra crates:
//! * open the UI in a chromeless "app window" (Chrome / Edge / Chromium / Brave `--app=`),
//! * native folder pickers via the OS's own tools (zenity/kdialog, osascript, PowerShell).
//!
//! Everything OS-specific is a pure function (candidate paths, command lines,
//! output parsing) so it can be unit-tested on any machine.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn real_env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

// ───────────────────────── app window ─────────────────────────

/// Browser executables to try, in order. Bare names are looked up in `PATH`.
pub fn browser_candidates(os: &str, env: Env) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if let Some(b) = env("UMLSCOPE_BROWSER") {
        v.push(b);
    }
    match os {
        "macos" => {
            for app in ["Google Chrome", "Microsoft Edge", "Chromium", "Brave Browser"] {
                v.push(format!("/Applications/{app}.app/Contents/MacOS/{app}"));
            }
        }
        "windows" => {
            let rels = [
                ("ProgramFiles", r"Google\Chrome\Application\chrome.exe"),
                ("ProgramFiles(x86)", r"Google\Chrome\Application\chrome.exe"),
                ("LocalAppData", r"Google\Chrome\Application\chrome.exe"),
                ("ProgramFiles(x86)", r"Microsoft\Edge\Application\msedge.exe"),
                ("ProgramFiles", r"Microsoft\Edge\Application\msedge.exe"),
                ("ProgramFiles", r"BraveSoftware\Brave-Browser\Application\brave.exe"),
            ];
            for (var, rel) in rels {
                if let Some(base) = env(var) {
                    v.push(format!(r"{base}\{rel}"));
                }
            }
        }
        _ => {
            for n in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "microsoft-edge-stable", "brave-browser"] {
                v.push(n.to_string());
            }
        }
    }
    v
}

fn which(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    if p.components().count() > 1 {
        return p.is_file().then(|| p.to_path_buf());
    }
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let c = dir.join(name);
        if c.is_file() {
            return Some(c);
        }
        if cfg!(windows) {
            let e = dir.join(format!("{name}.exe"));
            if e.is_file() {
                return Some(e);
            }
        }
    }
    None
}

pub fn find_browser() -> Option<PathBuf> {
    browser_candidates(std::env::consts::OS, &real_env).iter().find_map(|c| which(c))
}

/// Where the app window keeps its own profile (window size, localStorage), separate from the user's browser.
pub fn profile_dir(os: &str, env: Env) -> PathBuf {
    let home = env("HOME").or_else(|| env("USERPROFILE")).unwrap_or_else(|| ".".into());
    match os {
        "macos" => PathBuf::from(home).join("Library/Application Support/umlscope/profile"),
        "windows" => PathBuf::from(env("APPDATA").unwrap_or(home)).join(r"umlscope\profile"),
        _ => match env("XDG_DATA_HOME") {
            Some(x) => PathBuf::from(x).join("umlscope/profile"),
            None => PathBuf::from(home).join(".local/share/umlscope/profile"),
        },
    }
}

pub fn app_args(url: &str, profile: &Path) -> Vec<String> {
    vec![
        format!("--app={url}"),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--window-size=1400,900".into(),
    ]
}

/// Opens `url` in a standalone window. The returned child lives as long as the window does
/// (unless the browser hands off to an already-running instance; the caller must handle that).
pub fn launch_app(url: &str) -> Result<Child, String> {
    let exe = find_browser().ok_or("no Chrome, Edge, Chromium or Brave found (set UMLSCOPE_BROWSER to a Chromium-based browser)")?;
    let profile = profile_dir(std::env::consts::OS, &real_env);
    let _ = std::fs::create_dir_all(&profile);
    Command::new(&exe)
        .args(app_args(url, &profile))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", exe.display()))
}

// ───────────────────────── native folder picker ─────────────────────────

pub fn picker_commands(os: &str, start: &str) -> Vec<(String, Vec<String>)> {
    let s = |x: &str| x.to_string();
    match os {
        "macos" => {
            let esc = start.replace('\\', "\\\\").replace('"', "\\\"");
            let script = if start.is_empty() {
                r#"POSIX path of (choose folder with prompt "Select a project folder")"#.to_string()
            } else {
                format!(r#"POSIX path of (choose folder with prompt "Select a project folder" default location POSIX file "{esc}")"#)
            };
            vec![(s("osascript"), vec![s("-e"), script])]
        }
        "windows" => {
            let esc = start.replace('\'', "''");
            let script = format!(
                "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
                 $d.Description = 'Select a project folder'; if ('{esc}') {{ $d.SelectedPath = '{esc}' }}; \
                 if ($d.ShowDialog() -eq 'OK') {{ [Console]::Out.Write($d.SelectedPath) }}"
            );
            vec![(s("powershell"), vec![s("-NoProfile"), s("-STA"), s("-Command"), script])]
        }
        _ => {
            let mut z = vec![s("--file-selection"), s("--directory"), s("--title=Select a project folder")];
            let mut k = vec![s("--getexistingdirectory")];
            if !start.is_empty() {
                let dir = if start.ends_with('/') { start.to_string() } else { format!("{start}/") };
                z.push(format!("--filename={dir}"));
                k.push(dir);
            }
            vec![(s("zenity"), z), (s("kdialog"), k)]
        }
    }
}

pub fn parse_picker_output(out: &str) -> Option<String> {
    let t = out.trim();
    if t.is_empty() {
        return None;
    }
    let keep_root = t.len() <= 1 || (t.len() == 3 && t.ends_with(":\\"));
    Some(if keep_root { t.to_string() } else { t.trim_end_matches(['/', '\\']).to_string() })
}

pub fn picker_available() -> bool {
    picker_commands(std::env::consts::OS, "").iter().any(|(p, _)| match std::env::consts::OS {
        "macos" | "windows" => true,
        _ => which(p).is_some(),
    })
}

/// `Ok(Some(path))` chosen, `Ok(None)` cancelled, `Err` if no picker works here.
pub fn pick_folder(start: &str) -> Result<Option<String>, String> {
    run_dialog(picker_commands(std::env::consts::OS, start), "no native folder picker found (install zenity or kdialog)")
}

/// "Save as" command lines. `dir` is the initial folder (may be empty), `name` the suggested file name.
pub fn save_commands(os: &str, dir: &str, name: &str) -> Vec<(String, Vec<String>)> {
    let s = |x: &str| x.to_string();
    let full = if dir.is_empty() { name.to_string() } else { format!("{}/{}", dir.trim_end_matches(['/', '\\']), name) };
    match os {
        "macos" => {
            let esc = name.replace('\\', "\\\\").replace('"', "\\\"");
            vec![(s("osascript"), vec![s("-e"), format!(r#"POSIX path of (choose file name with prompt "Save diagram" default name "{esc}")"#)])]
        }
        "windows" => {
            let n = name.replace('\'', "''");
            let d = dir.replace('\'', "''");
            let ext = name.rsplit_once('.').map(|(_, e)| e.replace('\'', "")).unwrap_or_else(|| "*".into());
            let script = format!(
                "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.SaveFileDialog; \
                 $d.FileName = '{n}'; $d.Filter = '{} (*.{ext})|*.{ext}|All files (*.*)|*.*'; $d.OverwritePrompt = $true; \
                 if ('{d}') {{ $d.InitialDirectory = '{d}' }}; if ($d.ShowDialog() -eq 'OK') {{ [Console]::Out.Write($d.FileName) }}",
                ext.to_uppercase()
            );
            vec![(s("powershell"), vec![s("-NoProfile"), s("-STA"), s("-Command"), script])]
        }
        _ => vec![
            (s("zenity"), vec![s("--file-selection"), s("--save"), s("--confirm-overwrite"), s("--title=Save diagram"), format!("--filename={full}")]),
            (s("kdialog"), vec![s("--getsavefilename"), full]),
        ],
    }
}

/// Native "save as" dialog. Same result convention as [`pick_folder`].
pub fn pick_save_file(dir: &str, name: &str) -> Result<Option<String>, String> {
    run_dialog(save_commands(std::env::consts::OS, dir, name), "no native save dialog found (install zenity or kdialog)")
}

fn run_dialog(cmds: Vec<(String, Vec<String>)>, none_found: &str) -> Result<Option<String>, String> {
    let mut last_err = none_found.to_string();
    for (prog, args) in cmds {
        let out = match Command::new(&prog).args(&args).stdin(Stdio::null()).output() {
            Ok(o) => o,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                last_err = format!("{prog}: {e}");
                continue;
            }
        };
        if out.status.success() {
            return Ok(parse_picker_output(&String::from_utf8_lossy(&out.stdout)));
        }
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        if err.is_empty() || err.to_ascii_lowercase().contains("cancel") {
            return Ok(None);
        }
        last_err = format!("{prog}: {}", err.lines().next().unwrap_or(err));
    }
    Err(last_err)
}

// ───────────────────────── tests ─────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| pairs.iter().find(|(a, _)| *a == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn browser_candidates_per_os() {
        let e = env_of(&[("UMLSCOPE_BROWSER", "/opt/b"), ("ProgramFiles", r"C:\PF"), ("LocalAppData", r"C:\L")]);
        let l = browser_candidates("linux", &e);
        assert_eq!(l[0], "/opt/b", "override first");
        assert!(l.contains(&"chromium".to_string()) && l.contains(&"microsoft-edge".to_string()));
        let m = browser_candidates("macos", &env_of(&[]));
        assert!(m[0].starts_with("/Applications/Google Chrome.app/"));
        let w = browser_candidates("windows", &e);
        assert!(w.contains(&r"C:\PF\Google\Chrome\Application\chrome.exe".to_string()));
        assert!(w.contains(&r"C:\L\Google\Chrome\Application\chrome.exe".to_string()));
        assert!(!w.iter().any(|c| c.contains("(x86)")), "unset env vars are skipped");
    }

    #[test]
    fn profile_dirs() {
        assert_eq!(profile_dir("linux", &env_of(&[("HOME", "/h")])), PathBuf::from("/h/.local/share/umlscope/profile"));
        assert_eq!(profile_dir("linux", &env_of(&[("HOME", "/h"), ("XDG_DATA_HOME", "/x")])), PathBuf::from("/x/umlscope/profile"));
        assert_eq!(profile_dir("macos", &env_of(&[("HOME", "/Users/a")])), PathBuf::from("/Users/a/Library/Application Support/umlscope/profile"));
    }

    #[test]
    fn app_window_arguments() {
        let a = app_args("http://127.0.0.1:7878/?t=x", Path::new("/p"));
        assert_eq!(a[0], "--app=http://127.0.0.1:7878/?t=x");
        assert!(a.contains(&"--user-data-dir=/p".to_string()) && a.contains(&"--no-first-run".to_string()));
    }

    #[test]
    fn picker_command_lines() {
        let l = picker_commands("linux", "/home/me/proj");
        assert_eq!(l[0].0, "zenity");
        assert!(l[0].1.contains(&"--filename=/home/me/proj/".to_string()));
        assert_eq!(l[1].1, vec!["--getexistingdirectory", "/home/me/proj/"]);
        assert!(picker_commands("linux", "")[0].1.iter().all(|a| !a.starts_with("--filename")));
        let m = picker_commands("macos", r#"/a"b"#);
        assert!(m[0].1[1].contains(r#"POSIX file "/a\"b""#));
        let w = picker_commands("windows", "C:\\it's");
        assert!(w[0].1[3].contains("'C:\\it''s'"), "single quotes are doubled for PowerShell");
    }

    #[test]
    fn save_dialog_command_lines() {
        let l = save_commands("linux", "/home/me/", "uml.svg");
        assert_eq!(l[0].0, "zenity");
        assert!(l[0].1.contains(&"--save".to_string()) && l[0].1.contains(&"--filename=/home/me/uml.svg".to_string()));
        assert_eq!(l[1].1, vec!["--getsavefilename", "/home/me/uml.svg"]);
        assert!(save_commands("linux", "", "uml.svg")[0].1.contains(&"--filename=uml.svg".to_string()));
        assert!(save_commands("macos", "", r#"a"b.svg"#)[0].1[1].contains(r#"default name "a\"b.svg""#));
        let w = save_commands("windows", "C:\\it's", "x.svg");
        assert!(w[0].1[3].contains("'C:\\it''s'") && w[0].1[3].contains("SaveFileDialog") && w[0].1[3].contains("SVG (*.svg)|*.svg"));
        assert!(save_commands("windows", "", "x.png")[0].1[3].contains("PNG (*.png)|*.png"));
    }

    #[test]
    fn picker_output_is_normalised() {
        assert_eq!(parse_picker_output("/home/me/proj/\n").as_deref(), Some("/home/me/proj"));
        assert_eq!(parse_picker_output("C:\\Users\\me\\").as_deref(), Some("C:\\Users\\me"));
        assert_eq!(parse_picker_output("C:\\").as_deref(), Some("C:\\"));
        assert_eq!(parse_picker_output("/\n").as_deref(), Some("/"));
        assert_eq!(parse_picker_output("  \n"), None);
    }
}
