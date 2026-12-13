//! Built-in tolerant Java parser: packages, classes, interfaces, enums,
//! records, annotation types, generics, nested types, `extends`/`implements`.
//! Method and initializer bodies are skipped, not analysed.

use super::cpp::{join_tokens, split_top};
use super::LanguageParser;
use crate::model::*;

pub struct JavaParser;

impl LanguageParser for JavaParser {
    fn name(&self) -> &'static str {
        "Java (built-in)"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["java"]
    }
    fn parse(&self, source: &str, file: &str) -> Vec<Class> {
        let toks = tokenize(source);
        let mut p = P { toks: &toks, i: 0, out: vec![], file: file.to_string(), pkg: String::new(), outer: vec![] };
        p.top();
        p.out
    }
}

// ───────────────────────────── tokenizer ─────────────────────────────

struct Tok {
    t: String,
    line: u32,
}

fn is_id_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}
fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}
fn is_ident(t: &str) -> bool {
    t.chars().next().map_or(false, is_id_start)
}

fn tokenize(src: &str) -> Vec<Tok> {
    let s: Vec<char> = src.chars().collect();
    let n = s.len();
    let (mut i, mut line) = (0usize, 1u32);
    let mut out: Vec<Tok> = Vec::new();
    while i < n {
        let c = s[i];
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < n && s[i + 1] == '/' {
            while i < n && s[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < n && s[i + 1] == '*' {
            i += 2;
            while i + 1 < n && !(s[i] == '*' && s[i + 1] == '/') {
                if s[i] == '\n' {
                    line += 1;
                }
                i += 1;
            }
            i = (i + 2).min(n);
            continue;
        }
        if c == '"' {
            if i + 2 < n && s[i + 1] == '"' && s[i + 2] == '"' {
                // text block
                i += 3;
                while i + 2 < n && !(s[i] == '"' && s[i + 1] == '"' && s[i + 2] == '"' && s[i - 1] != '\\') {
                    if s[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
                i = (i + 3).min(n);
            } else {
                i += 1;
                while i < n && s[i] != '"' && s[i] != '\n' {
                    if s[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            out.push(Tok { t: "\"\"".into(), line });
            continue;
        }
        if c == '\'' {
            i += 1;
            while i < n && s[i] != '\'' && s[i] != '\n' {
                if s[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            out.push(Tok { t: "''".into(), line });
            continue;
        }
        if is_id_start(c) {
            let st = i;
            while i < n && is_id(s[i]) {
                i += 1;
            }
            let mut word: String = s[st..i].iter().collect();
            // join qualified names: a.b.C
            while i + 1 < n && s[i] == '.' && is_id_start(s[i + 1]) {
                word.push('.');
                i += 1;
                while i < n && is_id(s[i]) {
                    word.push(s[i]);
                    i += 1;
                }
            }
            out.push(Tok { t: word, line });
            continue;
        }
        if c.is_ascii_digit() {
            while i < n && (s[i].is_alphanumeric() || s[i] == '.' || s[i] == '_') {
                i += 1;
            }
            out.push(Tok { t: "0".into(), line });
            continue;
        }
        if c == '.' && i + 2 < n && s[i + 1] == '.' && s[i + 2] == '.' {
            i += 3;
            out.push(Tok { t: "...".into(), line });
            continue;
        }
        i += 1;
        out.push(Tok { t: c.to_string(), line });
    }
    out
}

// ───────────────────────────── parser ─────────────────────────────

#[derive(Default)]
struct Mods {
    public: bool,
    protected: bool,
    private: bool,
    is_static: bool,
    is_abstract: bool,
    default: bool,
}

impl Mods {
    fn vis(&self, in_iface: bool) -> Visibility {
        if self.private {
            Visibility::Private
        } else if self.protected {
            Visibility::Protected
        } else if self.public || in_iface {
            Visibility::Public
        } else {
            Visibility::Package
        }
    }
}

struct P<'a> {
    toks: &'a [Tok],
    i: usize,
    out: Vec<Class>,
    file: String,
    pkg: String,
    outer: Vec<String>,
}

impl<'a> P<'a> {
    fn tk(&self, i: usize) -> &'a str {
        let toks: &'a [Tok] = self.toks;
        toks.get(i).map(|t| t.t.as_str()).unwrap_or("")
    }

    /// `tk(i) == open`; returns the index just past the matching `close`.
    fn skip_balanced(&self, mut i: usize, open: &str, close: &str) -> usize {
        let mut d = 0i32;
        while i < self.toks.len() {
            let t = self.tk(i);
            if t == open {
                d += 1;
            } else if t == close {
                d -= 1;
                if d <= 0 {
                    return i + 1;
                }
            } else if open == "<" && (t == ";" || t == "{" || t == "(") {
                return i; // malformed generics: bail
            }
            i += 1;
        }
        i
    }

    fn skip_annotation(&mut self) {
        self.i += 1; // '@'
        if is_ident(self.tk(self.i)) {
            self.i += 1;
        }
        if self.tk(self.i) == "(" {
            self.i = self.skip_balanced(self.i, "(", ")");
        }
    }

    fn modifiers(&mut self) -> Mods {
        let mut m = Mods::default();
        loop {
            match self.tk(self.i) {
                "@" if self.tk(self.i + 1) != "interface" => self.skip_annotation(),
                "public" => {
                    m.public = true;
                    self.i += 1
                }
                "protected" => {
                    m.protected = true;
                    self.i += 1
                }
                "private" => {
                    m.private = true;
                    self.i += 1
                }
                "static" => {
                    m.is_static = true;
                    self.i += 1
                }
                "abstract" => {
                    m.is_abstract = true;
                    self.i += 1
                }
                "default" => {
                    m.default = true;
                    self.i += 1
                }
                "final" | "synchronized" | "native" | "transient" | "volatile" | "strictfp" | "sealed" => self.i += 1,
                "non" if self.tk(self.i + 1) == "-" && self.tk(self.i + 2) == "sealed" => self.i += 3,
                _ => break,
            }
        }
        m
    }

    fn type_kw(&self) -> Option<&'static str> {
        match self.tk(self.i) {
            "class" => Some("class"),
            "interface" => Some("interface"),
            "enum" => Some("enum"),
            "record" if is_ident(self.tk(self.i + 1)) && matches!(self.tk(self.i + 2), "(" | "<") => Some("record"),
            "@" if self.tk(self.i + 1) == "interface" => Some("@interface"),
            _ => None,
        }
    }

    fn skip_stmt(&mut self) {
        let n = self.toks.len();
        while self.i < n {
            match self.tk(self.i) {
                ";" => {
                    self.i += 1;
                    return;
                }
                "{" => {
                    self.i = self.skip_balanced(self.i, "{", "}");
                    return;
                }
                _ => self.i += 1,
            }
        }
    }

    fn top(&mut self) {
        let n = self.toks.len();
        while self.i < n {
            let start = self.i;
            match self.tk(self.i) {
                "package" => {
                    self.pkg = self.tk(self.i + 1).to_string();
                    self.skip_stmt();
                }
                "import" => self.skip_stmt(),
                ";" | "}" => self.i += 1,
                _ => {
                    let mods = self.modifiers();
                    match self.type_kw() {
                        Some(kw) => self.type_decl(&mods, kw),
                        None => self.skip_stmt(),
                    }
                }
            }
            if self.i == start {
                self.i += 1;
            }
        }
    }

    fn type_decl(&mut self, mods: &Mods, kw: &str) {
        let start = self.i;
        let line = self.toks.get(start).map_or(0, |t| t.line);
        self.i += if kw == "@interface" { 2 } else { 1 };
        let name = self.tk(self.i).to_string();
        if !is_ident(&name) {
            return;
        }
        self.i += 1;

        let mut tparams: Vec<String> = vec![];
        if self.tk(self.i) == "<" {
            let end = self.skip_balanced(self.i, "<", ">");
            let inner: Vec<&str> = (self.i + 1..end.saturating_sub(1)).map(|k| self.tk(k)).collect();
            tparams = split_top(&inner)
                .iter()
                .filter_map(|p| p.iter().find(|t| is_ident(t)).map(|t| t.to_string()))
                .collect();
            self.i = end;
        }

        let mut comps: Vec<Field> = vec![];
        if kw == "record" && self.tk(self.i) == "(" {
            let end = self.skip_balanced(self.i, "(", ")");
            let inner: Vec<&str> = (self.i + 1..end.saturating_sub(1)).map(|k| self.tk(k)).collect();
            for p in parse_params(&inner) {
                comps.push(Field { vis: Visibility::Private, name: p.name, ty: p.ty, is_static: false, owned: false });
            }
            self.i = end;
        }

        // header: extends / implements / permits lists
        let n = self.toks.len();
        let mut extends: Vec<String> = vec![];
        let mut implements: Vec<String> = vec![];
        let mut cur = "";
        let mut buf: Vec<&str> = vec![];
        let flush = |cur: &str, buf: &mut Vec<&str>, ex: &mut Vec<String>, im: &mut Vec<String>| {
            for part in split_top(buf) {
                let name = part.iter().find(|t| is_ident(t)).map(|t| t.to_string());
                if let Some(nm) = name {
                    match cur {
                        "extends" => ex.push(nm),
                        "implements" => im.push(nm),
                        _ => {}
                    }
                }
            }
            buf.clear();
        };
        while self.i < n && !matches!(self.tk(self.i), "{" | ";") {
            let t = self.tk(self.i);
            if matches!(t, "extends" | "implements" | "permits") {
                flush(cur, &mut buf, &mut extends, &mut implements);
                cur = t;
            } else if t == "@" {
                self.skip_annotation();
                continue;
            } else {
                buf.push(t);
            }
            self.i += 1;
        }
        flush(cur, &mut buf, &mut extends, &mut implements);
        if self.tk(self.i) != "{" {
            self.i += 1;
            return;
        }

        let kind = match kw {
            "interface" | "@interface" => Kind::Interface,
            "enum" => Kind::Enum,
            "record" => Kind::Record,
            _ => Kind::Class,
        };
        let mut q: Vec<&str> = vec![];
        if !self.pkg.is_empty() {
            q.push(&self.pkg);
        }
        q.extend(self.outer.iter().map(|s| s.as_str()));
        let parent_q = q.join(".");
        q.push(&name);
        let mut cls = Class::new(&name, &q.join("."), kind);
        cls.lang = Lang::Java;
        cls.namespace = self.pkg.clone();
        if !self.outer.is_empty() {
            cls.parent = Some(parent_q);
        }
        cls.file = self.file.clone();
        cls.line = line;
        cls.template_params = tparams;
        cls.is_abstract = mods.is_abstract && kind == Kind::Class;
        for e in extends {
            cls.bases.push(Base { name: e, vis: Visibility::Public, is_virtual: false, realization: false });
        }
        for e in implements {
            cls.bases.push(Base { name: e, vis: Visibility::Public, is_virtual: false, realization: true });
        }
        cls.fields.extend(comps);

        self.i += 1; // '{'
        self.outer.push(name);
        if kw == "enum" {
            self.enum_body(&mut cls);
        } else {
            self.class_body(&mut cls);
        }
        self.outer.pop();
        self.out.push(cls);
    }

    fn enum_body(&mut self, cls: &mut Class) {
        let n = self.toks.len();
        while self.i < n {
            match self.tk(self.i) {
                "@" => self.skip_annotation(),
                "}" => {
                    self.i += 1;
                    return;
                }
                ";" => {
                    self.i += 1;
                    self.class_body(cls);
                    return;
                }
                "," => self.i += 1,
                t if is_ident(t) => {
                    cls.enumerators.push(t.to_string());
                    self.i += 1;
                    if self.tk(self.i) == "(" {
                        self.i = self.skip_balanced(self.i, "(", ")");
                    }
                    if self.tk(self.i) == "{" {
                        self.i = self.skip_balanced(self.i, "{", "}");
                    }
                }
                _ => self.i += 1,
            }
        }
    }

    fn class_body(&mut self, cls: &mut Class) {
        let in_iface = cls.kind == Kind::Interface;
        let n = self.toks.len();
        while self.i < n {
            let start = self.i;
            match self.tk(self.i) {
                "}" => {
                    self.i += 1;
                    return;
                }
                ";" => self.i += 1,
                _ => {
                    let mods = self.modifiers();
                    if let Some(kw) = self.type_kw() {
                        self.type_decl(&mods, kw);
                    } else if self.tk(self.i) == "{" {
                        self.i = self.skip_balanced(self.i, "{", "}"); // initializer block
                    } else if self.tk(self.i) != "}" {
                        if self.tk(self.i) == "<" {
                            self.i = self.skip_balanced(self.i, "<", ">"); // generic method
                        }
                        self.member(cls, &mods, in_iface);
                    }
                }
            }
            if self.i == start {
                self.i += 1;
            }
        }
    }

    fn member(&mut self, cls: &mut Class, mods: &Mods, in_iface: bool) {
        let start = self.i;
        let n = self.toks.len();
        let (mut j, mut angle) = (start, 0i32);
        let mut term = "";
        while j < n {
            match self.tk(j) {
                "<" => angle += 1,
                ">" => angle = (angle - 1).max(0),
                "(" | "=" | ";" | "{" | "}" if angle == 0 => {
                    term = self.tk(j);
                    break;
                }
                _ => {}
            }
            j += 1;
        }
        match term {
            "(" => self.method(cls, mods, in_iface, start, j),
            "{" => self.i = self.skip_balanced(j, "{", "}"), // e.g. compact record constructor
            "}" => self.i = j,
            "" => self.i = n,
            _ => self.field(cls, mods, in_iface, start),
        }
    }

    fn method(&mut self, cls: &mut Class, mods: &Mods, in_iface: bool, start: usize, lp: usize) {
        let n = self.toks.len();
        let toks: Vec<&str> = (start..lp).map(|k| self.tk(k)).collect();
        let rp = self.skip_balanced(lp, "(", ")");
        let inner: Vec<&str> = (lp + 1..rp.saturating_sub(1)).map(|k| self.tk(k)).collect();
        // skip `throws ...`, `default ...`, then the body or ';'
        let (mut k, mut has_body) = (rp, false);
        while k < n {
            match self.tk(k) {
                "{" => {
                    has_body = true;
                    k = self.skip_balanced(k, "{", "}");
                    break;
                }
                ";" => {
                    k += 1;
                    break;
                }
                "}" => break,
                "(" => {
                    k = self.skip_balanced(k, "(", ")");
                    continue;
                }
                _ => k += 1,
            }
        }
        self.i = k;

        let Some(&name) = toks.last() else { return };
        if !is_ident(name) {
            return;
        }
        let ret_toks = &toks[..toks.len() - 1];
        let is_ctor = ret_toks.is_empty();
        if is_ctor && name != cls.name {
            return; // stray construct
        }
        let is_pure = mods.is_abstract || (in_iface && !has_body && !mods.default && !mods.is_static && !mods.private);
        cls.methods.push(Method {
            vis: mods.vis(in_iface),
            name: name.to_string(),
            ret: join_tokens(ret_toks),
            params: parse_params(&inner),
            is_static: mods.is_static,
            is_virtual: is_pure || !(mods.is_static || mods.private || is_ctor),
            is_pure,
            is_const: false,
            is_ctor,
            is_dtor: false,
        });
    }

    fn field(&mut self, cls: &mut Class, mods: &Mods, in_iface: bool, start: usize) {
        let n = self.toks.len();
        let (mut j, mut depth) = (start, 0i32);
        let mut stmt: Vec<&str> = vec![];
        while j < n {
            let t = self.tk(j);
            match t {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                ";" if depth == 0 => break,
                _ => {}
            }
            stmt.push(t);
            j += 1;
        }
        self.i = if self.tk(j) == ";" { j + 1 } else { j };

        let vis = mods.vis(in_iface);
        let is_static = mods.is_static || in_iface;
        let mut base_ty: Vec<&str> = vec![];
        for (pi, part) in split_top(&stmt).into_iter().enumerate() {
            let eq = part.iter().position(|t| *t == "=");
            let decl = &part[..eq.unwrap_or(part.len())];
            let owned = eq.map_or(false, |e| part.get(e + 1) == Some(&"new"));
            let mut decl: Vec<&str> = decl.to_vec();
            let mut arr = String::new();
            while decl.len() >= 2 && decl[decl.len() - 1] == "]" && decl[decl.len() - 2] == "[" {
                decl.truncate(decl.len() - 2);
                arr.push_str("[]");
            }
            let Some(&name) = decl.last() else { continue };
            if !is_ident(name) {
                continue;
            }
            let ty = if pi == 0 {
                let t = &decl[..decl.len() - 1];
                if t.is_empty() {
                    return;
                }
                base_ty = t.to_vec();
                format!("{}{}", join_tokens(t), arr)
            } else {
                format!("{}{}", join_tokens(&base_ty), arr)
            };
            cls.fields.push(Field { vis, name: name.to_string(), ty, is_static, owned });
        }
    }
}

fn parse_params(toks: &[&str]) -> Vec<Param> {
    let mut out = vec![];
    for part in split_top(toks) {
        // drop annotations and `final`
        let mut p: Vec<&str> = vec![];
        let mut k = 0;
        while k < part.len() {
            match part[k] {
                "@" => {
                    k += 2;
                    if part.get(k) == Some(&"(") {
                        let mut d = 0;
                        while k < part.len() {
                            match part[k] {
                                "(" => d += 1,
                                ")" => {
                                    d -= 1;
                                    if d == 0 {
                                        k += 1;
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            k += 1;
                        }
                    }
                }
                "final" => k += 1,
                t => {
                    p.push(t);
                    k += 1;
                }
            }
        }
        let mut arr = String::new();
        while p.len() >= 2 && p[p.len() - 1] == "]" && p[p.len() - 2] == "[" {
            p.truncate(p.len() - 2);
            arr.push_str("[]");
        }
        if p.len() < 2 {
            continue;
        }
        let name = p[p.len() - 1];
        if !is_ident(name) || name == "this" {
            continue;
        }
        out.push(Param { ty: format!("{}{}", join_tokens(&p[..p.len() - 1]), arr), name: name.to_string() });
    }
    out
}

// ───────────────────────────── tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Vec<Class> {
        JavaParser.parse(src, "T.java")
    }
    fn find<'a>(v: &'a [Class], q: &str) -> &'a Class {
        v.iter().find(|c| c.qname == q).unwrap_or_else(|| panic!("no {q}: {:?}", v.iter().map(|c| &c.qname).collect::<Vec<_>>()))
    }

    #[test]
    fn classes_generics_members() {
        let v = parse(
            r#"
            package com.acme.shapes;
            import java.util.*;
            /** doc with { braces } and class Fake */
            @SuppressWarnings({"unchecked", "rawtypes"})
            public abstract class Shape<T extends Comparable<T>> extends Base<String> implements Drawable, Comparable<Shape<T>> {
                public static final int MAX = 10;
                private final List<Point> points = new ArrayList<>();
                protected Map<String, List<Point>> index, other;
                int[] grid, flat[];
                private Engine engine = new Engine();
                static { System.out.println("init {"); }
                { int x = 1; }
                public Shape(String name, final int... sizes) throws IOException { this.name = name; }
                public abstract double area();
                public <U> U convert(Function<T, U> f, @Nullable String s) { return f.apply(null); }
                private static void helper() {}
                Runnable r = () -> { int y = 2; };
            }
            "#,
        );
        let s = find(&v, "com.acme.shapes.Shape");
        assert_eq!(s.lang, Lang::Java);
        assert_eq!(s.namespace, "com.acme.shapes");
        assert!(s.is_abstract);
        assert_eq!(s.template_params, vec!["T"]);
        let bases: Vec<(&str, bool)> = s.bases.iter().map(|b| (b.name.as_str(), b.realization)).collect();
        assert_eq!(bases, vec![("Base", false), ("Drawable", true), ("Comparable", true)]);
        let f: Vec<(&str, &str, bool, bool)> = s.fields.iter().map(|f| (f.name.as_str(), f.ty.as_str(), f.is_static, f.owned)).collect();
        assert!(f.contains(&("MAX", "int", true, false)), "{f:?}");
        assert!(f.contains(&("points", "List<Point>", false, true)), "{f:?}");
        assert!(f.contains(&("index", "Map<String, List<Point>>", false, false)), "{f:?}");
        assert!(f.contains(&("other", "Map<String, List<Point>>", false, false)), "{f:?}");
        assert!(f.contains(&("grid", "int[]", false, false)) && f.contains(&("flat", "int[][]", false, false)), "{f:?}");
        assert!(f.contains(&("engine", "Engine", false, true)), "{f:?}");
        let ctor = s.methods.iter().find(|m| m.is_ctor).unwrap();
        assert_eq!(ctor.params.len(), 2);
        assert_eq!(ctor.params[1].ty, "int...");
        let area = s.methods.iter().find(|m| m.name == "area").unwrap();
        assert!(area.is_pure && area.vis == Visibility::Public);
        let conv = s.methods.iter().find(|m| m.name == "convert").unwrap();
        assert_eq!(conv.ret, "U");
        assert_eq!(conv.params[0].ty, "Function<T, U>");
        assert_eq!(conv.params[1].ty, "String"); // annotation dropped
        assert!(s.methods.iter().any(|m| m.name == "helper" && m.is_static && m.vis == Visibility::Private));
        assert!(s.fields.iter().any(|f| f.name == "r"), "lambda initializer must not derail the parser");
    }

    #[test]
    fn interfaces_enums_records_nested() {
        let v = parse(
            r#"
            package p;
            public interface Repo<K, V> extends AutoCloseable, Iterable<V> {
                int LIMIT = 5;
                V get(K key);
                default V getOr(K key, V d) { return d; }
                static Repo<String, String> empty() { return null; }
                private void secret() {}
                interface Listener { void on(); }
            }
            enum Color implements Named {
                RED("r") { @Override String label() { return "x}"; } },
                GREEN("g"), BLUE("b");
                private final String code;
                Color(String code) { this.code = code; }
                abstract String label();
            }
            public record Point<T>(int x, @NotNull T y) implements Serializable {
                public Point { if (x < 0) throw new IllegalArgumentException(); }
                static Point<Integer> origin() { return null; }
            }
            @interface Marker { String value() default "a;b"; int[] ids() default {1, 2}; }
            class Outer { class Inner { Inner next; } static class SNested {} }
            "#,
        );
        let r = find(&v, "p.Repo");
        assert_eq!(r.kind, Kind::Interface);
        assert_eq!(r.template_params, vec!["K", "V"]);
        assert_eq!(r.bases.iter().map(|b| (b.name.as_str(), b.realization)).collect::<Vec<_>>(), vec![("AutoCloseable", false), ("Iterable", false)]);
        assert!(r.fields[0].is_static && r.fields[0].vis == Visibility::Public);
        let m = |n: &str| r.methods.iter().find(|m| m.name == n).unwrap();
        assert!(m("get").is_pure && m("get").vis == Visibility::Public);
        assert!(!m("getOr").is_pure && !m("empty").is_pure && m("empty").is_static);
        assert!(!m("secret").is_pure && m("secret").vis == Visibility::Private);
        assert_eq!(find(&v, "p.Repo.Listener").parent.as_deref(), Some("p.Repo"));

        let e = find(&v, "p.Color");
        assert_eq!(e.kind, Kind::Enum);
        assert_eq!(e.enumerators, vec!["RED", "GREEN", "BLUE"]);
        assert!(e.bases[0].realization);
        assert!(e.fields.iter().any(|f| f.name == "code") && e.methods.iter().any(|m| m.is_ctor));

        let p = find(&v, "p.Point");
        assert_eq!(p.kind, Kind::Record);
        assert_eq!(p.fields.iter().map(|f| (f.name.as_str(), f.ty.as_str())).collect::<Vec<_>>(), vec![("x", "int"), ("y", "T")]);
        assert!(p.methods.iter().any(|m| m.name == "origin"));
        assert_eq!(find(&v, "p.Marker").kind, Kind::Interface);
        assert!(find(&v, "p.Marker").methods.iter().any(|m| m.name == "ids"));
        assert_eq!(find(&v, "p.Outer.Inner").fields[0].ty, "Inner");
        assert!(v.iter().any(|c| c.qname == "p.Outer.SNested"));
    }

    #[test]
    fn default_package_and_garbage_tolerance() {
        let v = parse("class A { void f() { class Local {} } } \n ;;; } class B extends A {} @Foo class C");
        assert!(v.iter().any(|c| c.qname == "A") && v.iter().any(|c| c.qname == "B"));
        assert!(!v.iter().any(|c| c.name == "Local"));
        assert_eq!(find(&v, "B").bases[0].name, "A");
        assert!(parse("").is_empty());
    }
}
