//! Tiny persisted settings for the native app: `key=value` lines in the user's config directory.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub last_path: String,
    pub backend: String,
    pub dark: bool,
    pub hidden_kinds: Vec<String>,
    pub minimap: bool,
    pub dependencies: bool,
    /// Two-finger scroll pans instead of zooming (touchpads).
    pub touchpad: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { last_path: String::new(), backend: "auto".into(), dark: false, hidden_kinds: vec!["nested".into()], minimap: true, dependencies: true, touchpad: false }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "last_path" => s.last_path = v.to_string(),
                "backend" if matches!(v, "auto" | "clang" | "builtin") => s.backend = v.to_string(),
                "dark" => s.dark = v == "true",
                "minimap" => s.minimap = v != "false",
                "dependencies" => s.dependencies = v != "false",
                "touchpad" => s.touchpad = v == "true",
                "hidden_kinds" => s.hidden_kinds = v.split(',').map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect(),
                _ => {}
            }
        }
        s
    }

    pub fn serialize(&self) -> String {
        format!(
            "last_path={}\nbackend={}\ndark={}\nminimap={}\ndependencies={}\ntouchpad={}\nhidden_kinds={}\n",
            self.last_path.replace(['\n', '\r'], " "),
            self.backend,
            self.dark,
            self.minimap,
            self.dependencies,
            self.touchpad,
            self.hidden_kinds.join(",")
        )
    }
}

pub fn config_path(os: &str, env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let home = env("HOME").or_else(|| env("USERPROFILE")).unwrap_or_else(|| ".".into());
    match os {
        "macos" => PathBuf::from(home).join("Library/Application Support/umlscope/settings.conf"),
        "windows" => PathBuf::from(env("APPDATA").unwrap_or(home)).join(r"umlscope\settings.conf"),
        _ => match env("XDG_CONFIG_HOME") {
            Some(x) => PathBuf::from(x).join("umlscope/settings.conf"),
            None => PathBuf::from(home).join(".config/umlscope/settings.conf"),
        },
    }
}

fn real_env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

pub fn load() -> Settings {
    std::fs::read_to_string(config_path(std::env::consts::OS, &real_env)).map(|t| Settings::parse(&t)).unwrap_or_default()
}

/// Best effort; failures are ignored (settings are a convenience).
pub fn save(s: &Settings) {
    let p = config_path(std::env::consts::OS, &real_env);
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, s.serialize());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_tolerates_garbage() {
        let s = Settings { last_path: "/home/me/my proj=x".into(), backend: "builtin".into(), dark: true, hidden_kinds: vec!["nested".into(), "dependency".into()], minimap: false, dependencies: false, touchpad: true };
        assert_eq!(Settings::parse(&s.serialize()), s);
        let g = Settings::parse("nonsense\nbackend=weird\ndark=maybe\n=\nhidden_kinds=\nlast_path=/x\n");
        assert_eq!(g.backend, "auto", "unknown backend ignored");
        assert!(!g.dark && g.hidden_kinds.is_empty() && g.last_path == "/x");
        assert_eq!(Settings::parse(""), Settings::default());
        assert!(!Settings { last_path: "a\nb".into(), ..Settings::default() }.serialize().contains("a\nb"));
    }

    #[test]
    fn config_locations() {
        let e = |k: &str| match k {
            "HOME" => Some("/h".to_string()),
            "XDG_CONFIG_HOME" => Some("/x".to_string()),
            "APPDATA" => Some(r"C:\Roaming".to_string()),
            _ => None,
        };
        assert_eq!(config_path("linux", &e), PathBuf::from("/x/umlscope/settings.conf"));
        assert_eq!(config_path("linux", &|k| (k == "HOME").then(|| "/h".to_string())), PathBuf::from("/h/.config/umlscope/settings.conf"));
        assert_eq!(config_path("macos", &e), PathBuf::from("/h/Library/Application Support/umlscope/settings.conf"));
        // (joining onto a Windows-style base on Linux uses '/', so compare modulo separators)
        assert_eq!(config_path("windows", &e).to_string_lossy().replace('/', "\\"), r"C:\Roaming\umlscope\settings.conf");
    }
}
