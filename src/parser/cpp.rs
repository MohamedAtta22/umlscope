//! Built-in tolerant C++ structural parser. It does not preprocess or
//! type-check: it recognises class/struct/union/enum definitions, their bases
//! and members, and skips everything else. Works with no setup.

use super::LanguageParser;
use crate::model::*;

pub struct CppParser;

impl LanguageParser for CppParser {
    fn name(&self) -> &'static str {
        "C++ (built-in)"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &[
            "h", "hh", "hpp", "hxx", "h++", "c", "cc", "cpp", "cxx", "c++", "inl", "ipp", "tpp",
            "ixx",
        ]
    }
    fn clang_capable(&self) -> bool {
        true
    }
    fn parse(&self, source: &str, file: &str) -> Vec<Class> {
        let toks = tokenize(source);
        let mut p = Parser {
            toks: &toks,
            i: 0,
            out: vec![],
            file: file.to_string(),
            ns: vec![],
            outer: vec![],
            template: None,
        };
        p.scope(false);
        p.out
    }
}

// ───────────────────────────── tokenizer ─────────────────────────────

#[derive(Debug, Clone)]
pub struct Tok {
    pub t: String,
    pub line: u32,
}

fn is_id_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}
fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

pub fn tokenize(src: &str) -> Vec<Tok> {
    let s: Vec<char> = src.chars().collect();
    let n = s.len();
    let mut i = 0;
    let mut line = 1u32;
    let mut out: Vec<Tok> = Vec::new();
    let mut line_start = true;

    macro_rules! push {
        ($t:expr) => {{
            out.push(Tok { t: $t, line });
            line_start = false;
        }};
    }

    while i < n {
        let c = s[i];
        if c == '\n' {
            line += 1;
            i += 1;
            line_start = true;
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
        if c == '#' && line_start {
            while i < n {
                if s[i] == '\n' {
                    let cont = (i > 0 && s[i - 1] == '\\')
                        || (i > 1 && s[i - 1] == '\r' && s[i - 2] == '\\');
                    if cont {
                        line += 1;
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            let q = c;
            i += 1;
            while i < n && s[i] != q {
                if s[i] == '\\' {
                    i += 1;
                }
                if i < n && s[i] == '\n' {
                    line += 1;
                }
                i += 1;
            }
            i += 1;
            push!(format!("{q}{q}"));
            continue;
        }
        if is_id_start(c) {
            let st = i;
            while i < n && is_id(s[i]) {
                i += 1;
            }
            let word: String = s[st..i].iter().collect();
            // raw string literal: R"delim( ... )delim"
            if matches!(word.as_str(), "R" | "LR" | "u8R" | "uR" | "UR") && i < n && s[i] == '"' {
                let mut k = i + 1;
                let mut delim = String::new();
                while k < n && s[k] != '(' && delim.len() < 16 {
                    delim.push(s[k]);
                    k += 1;
                }
                let end: Vec<char> = format!("){delim}\"").chars().collect();
                k += 1;
                while k < n && !(k + end.len() <= n && s[k..k + end.len()] == end[..]) {
                    if s[k] == '\n' {
                        line += 1;
                    }
                    k += 1;
                }
                i = (k + end.len()).min(n);
                push!("\"\"".to_string());
                continue;
            }
            let mut word = word;
            while i + 2 < n && s[i] == ':' && s[i + 1] == ':' && is_id_start(s[i + 2]) {
                word.push_str("::");
                i += 2;
                while i < n && is_id(s[i]) {
                    word.push(s[i]);
                    i += 1;
                }
            }
            push!(word);
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && i + 1 < n && s[i + 1].is_ascii_digit()) {
            let st = i;
            while i < n {
                let d = s[i];
                let exp_sign = (d == '+' || d == '-')
                    && i > st
                    && matches!(s[i - 1], 'e' | 'E' | 'p' | 'P');
                if d.is_alphanumeric() || d == '.' || d == '_' || exp_sign
                    || (d == '\'' && i + 1 < n && s[i + 1].is_alphanumeric())
                {
                    i += 1;
                } else {
                    break;
                }
            }
            push!(s[st..i].iter().collect());
            continue;
        }
        if c == '-' && i + 1 < n && s[i + 1] == '>' {
            i += 2;
            push!("->".to_string());
            continue;
        }
        if c == ':' && i + 1 < n && s[i + 1] == ':' {
            i += 2;
            push!("::".to_string());
            continue;
        }
        i += 1;
        push!(c.to_string());
    }
    out
}

// ───────────────────────────── helpers ─────────────────────────────

fn is_ident(t: &str) -> bool {
    t.chars().next().map_or(false, is_id_start)
}

fn is_body_prev(prev: &str) -> bool {
    matches!(
        prev,
        ")" | "const" | "noexcept" | "override" | "final" | "volatile" | "&" | "try" | "}" | "else"
    )
}

fn is_macro_name(t: &str) -> bool {
    t.len() >= 3
        && t.chars().next().map_or(false, |c| c.is_ascii_uppercase())
        && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn wordy(s: &str) -> bool {
    s.chars().next().map_or(false, |c| c.is_alphanumeric() || c == '_' || c == '"' || c == '\'')
}

pub fn join_tokens<T: AsRef<str>>(toks: &[T]) -> String {
    let mut out = String::new();
    let mut prev: &str = "";
    for t in toks {
        let t = t.as_ref();
        if !out.is_empty() {
            let space = (wordy(prev) && wordy(t))
                || prev == ","
                || (wordy(t) && matches!(prev, "*" | "&" | ">"));
            if space {
                out.push(' ');
            }
        }
        out.push_str(t);
        prev = t;
    }
    out
}

/// Split at top-level commas (not inside (), [], {}, <>).
pub(crate) fn split_top<T: AsRef<str>>(toks: &[T]) -> Vec<&[T]> {
    let mut out = vec![];
    let (mut p, mut a) = (0i32, 0i32);
    let mut start = 0;
    for (k, t) in toks.iter().enumerate() {
        match t.as_ref() {
            "(" | "[" | "{" => p += 1,
            ")" | "]" | "}" => p = (p - 1).max(0),
            "<" => a += 1,
            ">" => a = (a - 1).max(0),
            "," if p == 0 && a == 0 => {
                out.push(&toks[start..k]);
                start = k + 1;
            }
            _ => {}
        }
    }
    if !toks.is_empty() {
        out.push(&toks[start..]);
    }
    out
}

fn strip_angles<'a>(toks: &[&'a str]) -> Vec<&'a str> {
    let mut out = vec![];
    let mut d = 0;
    for t in toks {
        match *t {
            "<" => d += 1,
            ">" if d > 0 => d -= 1,
            _ if d == 0 => out.push(*t),
            _ => {}
        }
    }
    out
}

/// Remove [[attr]], __attribute__((..)), __declspec(..), alignas(..).
fn strip_attrs(stmt: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(stmt.len());
    let mut i = 0;
    while i < stmt.len() {
        let t = stmt[i].as_str();
        if t == "[" && stmt.get(i + 1).map(|s| s.as_str()) == Some("[") {
            let mut d = 0;
            while i < stmt.len() {
                match stmt[i].as_str() {
                    "[" => d += 1,
                    "]" => {
                        d -= 1;
                        if d == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        if matches!(t, "__attribute__" | "__declspec" | "alignas") && stmt.get(i + 1).map(|s| s.as_str()) == Some("(") {
            let mut d = 0;
            i += 1;
            while i < stmt.len() {
                match stmt[i].as_str() {
                    "(" => d += 1,
                    ")" => {
                        d -= 1;
                        if d == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        out.push(stmt[i].clone());
        i += 1;
    }
    out
}

fn parse_bases(toks: &[&str], default_vis: Visibility) -> Vec<Base> {
    split_top(toks)
        .into_iter()
        .filter_map(|part| {
            let mut vis = default_vis;
            let mut virt = false;
            let mut rest: Vec<&str> = vec![];
            for t in part {
                match *t {
                    "public" => vis = Visibility::Public,
                    "protected" => vis = Visibility::Protected,
                    "private" => vis = Visibility::Private,
                    "virtual" => virt = true,
                    other => rest.push(other),
                }
            }
            let end = rest.iter().position(|t| *t == "<").unwrap_or(rest.len());
            let name = rest[..end].join("");
            let name = name.trim_start_matches("::").to_string();
            if name.is_empty() || !is_ident(&name) {
                None
            } else {
                Some(Base { name, vis, is_virtual: virt, realization: false })
            }
        })
        .collect()
}

fn template_param_names(inner: &[&str]) -> Vec<String> {
    split_top(inner)
        .into_iter()
        .filter_map(|part| {
            let cut = part.iter().position(|t| *t == "=").unwrap_or(part.len());
            part[..cut].iter().rev().find(|t| is_ident(t)).map(|t| t.to_string())
        })
        .filter(|n| !matches!(n.as_str(), "typename" | "class" | "struct"))
        .collect()
}

// ───────────────────────────── parser ─────────────────────────────

struct Parser<'a> {
    toks: &'a [Tok],
    i: usize,
    out: Vec<Class>,
    file: String,
    ns: Vec<String>,
    outer: Vec<String>,
    template: Option<Vec<String>>,
}

impl<'a> Parser<'a> {
    fn tk(&self, i: usize) -> &'a str {
        let toks: &'a [Tok] = self.toks;
        toks.get(i).map(|t| t.t.as_str()).unwrap_or("")
    }
    fn line(&self, i: usize) -> u32 {
        self.toks.get(i).map(|t| t.line).unwrap_or(0)
    }

    fn skip_braces(&self, mut i: usize) -> usize {
        let mut d = 0i32;
        while i < self.toks.len() {
            match self.tk(i) {
                "{" => d += 1,
                "}" => {
                    d -= 1;
                    if d <= 0 {
                        return i + 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        i
    }

    fn skip_angles(&self, mut i: usize) -> usize {
        let mut d = 0i32;
        while i < self.toks.len() {
            match self.tk(i) {
                "<" => d += 1,
                ">" => {
                    d -= 1;
                    if d <= 0 {
                        return i + 1;
                    }
                }
                ";" | "{" => return i, // malformed; bail
                _ => {}
            }
            i += 1;
        }
        i
    }

    fn scope(&mut self, until_brace: bool) {
        while self.i < self.toks.len() {
            let start = self.i;
            match self.tk(self.i) {
                "}" => {
                    self.i += 1;
                    if until_brace {
                        return;
                    }
                }
                ";" => self.i += 1,
                "namespace" => self.namespace(),
                "inline" if self.tk(self.i + 1) == "namespace" => self.i += 1,
                "extern" if self.tk(self.i + 1).starts_with('"') && self.tk(self.i + 2) == "{" => {
                    self.i += 3;
                    self.scope(true);
                }
                "template" => self.template_header(),
                "class" | "struct" | "union" | "enum" => {
                    if !self.type_decl() {
                        self.skip_statement();
                    }
                }
                _ => self.skip_statement(),
            }
            if self.i == start {
                self.i += 1;
            }
        }
    }

    fn namespace(&mut self) {
        self.i += 1;
        let mut names: Vec<String> = vec![];
        if is_ident(self.tk(self.i)) {
            names = self.tk(self.i).split("::").map(String::from).collect();
            self.i += 1;
            // nested `namespace a::b` is already one token; C++17 `inline` etc. ignored
        }
        match self.tk(self.i) {
            "=" => self.skip_statement(),
            "{" => {
                self.i += 1;
                let n = names.len();
                self.ns.extend(names);
                self.scope(true);
                let l = self.ns.len();
                self.ns.truncate(l - n);
            }
            _ => {}
        }
    }

    fn template_header(&mut self) {
        self.i += 1;
        let mut names = vec![];
        if self.tk(self.i) == "<" {
            let end = self.skip_angles(self.i);
            let inner: Vec<&str> = (self.i + 1..end.saturating_sub(1)).map(|k| self.tk(k)).collect();
            names = template_param_names(&inner);
            self.i = end;
        }
        self.template = Some(names);
    }

    fn skip_statement(&mut self) {
        self.template = None;
        let mut paren = 0i32;
        let mut arrow = false;
        let n = self.toks.len();
        while self.i < n {
            match self.tk(self.i) {
                "(" | "[" => paren += 1,
                ")" | "]" => paren = (paren - 1).max(0),
                ";" if paren == 0 => {
                    self.i += 1;
                    return;
                }
                "}" if paren == 0 => return,
                "->" if paren == 0 => arrow = true,
                "{" if paren == 0 => {
                    let prev = if self.i > 0 { self.tk(self.i - 1) } else { "" };
                    let body = arrow || is_body_prev(prev);
                    self.i = self.skip_braces(self.i);
                    if self.tk(self.i) == ";" {
                        self.i += 1;
                        return;
                    }
                    if body {
                        return;
                    }
                    continue;
                }
                _ => {}
            }
            self.i += 1;
        }
    }

    /// At `class|struct|union|enum`. Returns true if a definition was consumed.
    fn type_decl(&mut self) -> bool {
        let start = self.i;
        let kw = self.tk(start);
        let n = self.toks.len();
        let mut j = start + 1;
        while j < n && !matches!(self.tk(j), "{" | ";" | "(" | ")" | "=") {
            j += 1;
        }
        if j >= n || self.tk(j) != "{" {
            return false;
        }
        let header: Vec<&str> = (start + 1..j).map(|k| self.tk(k)).collect();
        let is_enum = kw == "enum";
        let mut h: &[&str] = &header;
        if is_enum && matches!(h.first(), Some(&"class") | Some(&"struct")) {
            h = &h[1..];
        }
        let colon = h.iter().position(|t| *t == ":");
        let (head, base_toks): (&[&str], &[&str]) = match colon {
            Some(c) => (&h[..c], &h[c + 1..]),
            None => (h, &h[0..0]),
        };
        let head = strip_angles(head);
        let Some(name) = head
            .iter()
            .rev()
            .find(|t| is_ident(t) && !matches!(**t, "final" | "alignas" | "class" | "struct"))
            .map(|t| t.to_string())
        else {
            return false;
        };
        let simple = name.rsplit("::").next().unwrap_or(&name).to_string();

        let kind = match kw {
            "struct" => Kind::Struct,
            "union" => Kind::Union,
            "enum" => Kind::Enum,
            _ => Kind::Class,
        };
        let default_vis = if kind == Kind::Class { Visibility::Private } else { Visibility::Public };

        let mut qparts: Vec<&str> = self.ns.iter().map(|s| s.as_str()).collect();
        let outer_q = self.outer.clone();
        qparts.extend(outer_q.iter().map(|s| s.as_str()));
        qparts.push(&name);
        let qname = qparts.join("::");

        let mut cls = Class::new(&simple, &qname, kind);
        cls.namespace = self.ns.join("::");
        if !self.outer.is_empty() {
            let mut pp: Vec<&str> = self.ns.iter().map(|s| s.as_str()).collect();
            pp.extend(self.outer.iter().map(|s| s.as_str()));
            cls.parent = Some(pp.join("::"));
        }
        cls.file = self.file.clone();
        cls.line = self.line(start);
        cls.template_params = self.template.take().unwrap_or_default();
        if !is_enum {
            cls.bases = parse_bases(base_toks, default_vis);
        }

        self.i = j + 1;
        if is_enum {
            self.enum_body(&mut cls);
        } else {
            self.outer.push(simple);
            self.class_body(&mut cls, default_vis);
            self.outer.pop();
        }
        self.skip_after_type();
        self.out.push(cls);
        true
    }

    fn skip_after_type(&mut self) {
        let n = self.toks.len();
        while self.i < n {
            match self.tk(self.i) {
                ";" => {
                    self.i += 1;
                    return;
                }
                "}" | "namespace" | "class" | "struct" | "enum" | "template" | "typedef" | "using"
                | "public" | "private" | "protected" => return,
                "{" => self.i = self.skip_braces(self.i),
                _ => self.i += 1,
            }
        }
    }

    fn enum_body(&mut self, cls: &mut Class) {
        let n = self.toks.len();
        let mut expect = true;
        let mut depth = 0i32;
        while self.i < n {
            let t = self.tk(self.i);
            match t {
                "}" if depth == 0 => {
                    self.i += 1;
                    return;
                }
                "(" | "{" | "[" => depth += 1,
                ")" | "}" | "]" => depth -= 1,
                "," if depth == 0 => expect = true,
                _ => {
                    if expect && depth == 0 && is_ident(t) {
                        cls.enumerators.push(t.to_string());
                        expect = false;
                    }
                }
            }
            self.i += 1;
        }
    }

    fn class_body(&mut self, cls: &mut Class, default_vis: Visibility) {
        let mut vis = default_vis;
        let n = self.toks.len();
        while self.i < n {
            let start = self.i;
            let t = self.tk(self.i);
            match t {
                "}" => {
                    self.i += 1;
                    return;
                }
                ";" => self.i += 1,
                "public" | "private" | "protected" => {
                    let k = if self.tk(self.i + 1) == ":" {
                        Some(self.i + 1)
                    } else if self.tk(self.i + 2) == ":"
                        && matches!(self.tk(self.i + 1), "slots" | "signals" | "Q_SLOTS" | "Q_SIGNALS")
                    {
                        Some(self.i + 2)
                    } else {
                        None
                    };
                    if let Some(k) = k {
                        vis = match t {
                            "public" => Visibility::Public,
                            "protected" => Visibility::Protected,
                            _ => Visibility::Private,
                        };
                        self.i = k + 1;
                    } else {
                        self.member(cls, vis);
                    }
                }
                "signals" | "Q_SIGNALS" if self.tk(self.i + 1) == ":" => {
                    vis = Visibility::Public;
                    self.i += 2;
                }
                "slots" | "Q_SLOTS" if self.tk(self.i + 1) == ":" => self.i += 2,
                "template" => self.template_header(),
                "class" | "struct" | "union" | "enum" => {
                    if !self.type_decl() {
                        self.member(cls, vis);
                    }
                }
                "friend" | "using" | "typedef" | "static_assert" => self.skip_statement(),
                _ if t.starts_with("Q_") && self.tk(self.i + 1) != "(" => self.i += 1,
                _ if is_macro_name(t) && self.tk(self.i + 1) == "(" && t != cls.name => {
                    // function-like macro used as a declaration: skip the call
                    let mut d = 0;
                    let mut k = self.i + 1;
                    while k < n {
                        match self.tk(k) {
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
                    self.i = k;
                    if self.tk(self.i) == ";" {
                        self.i += 1;
                    }
                }
                _ => self.member(cls, vis),
            }
            if self.i == start {
                self.i += 1;
            }
        }
    }

    fn member(&mut self, cls: &mut Class, vis: Visibility) {
        let mut stmt: Vec<String> = vec![];
        let mut paren = 0i32;
        let mut arrow = false;
        let n = self.toks.len();
        while self.i < n {
            let t = self.tk(self.i);
            match t {
                "(" | "[" => paren += 1,
                ")" | "]" => paren = (paren - 1).max(0),
                ";" if paren == 0 => {
                    self.i += 1;
                    break;
                }
                "}" if paren == 0 => break,
                "->" if paren == 0 => arrow = true,
                "{" if paren == 0 => {
                    let prev = stmt.last().map(|s| s.as_str()).unwrap_or("");
                    let body = arrow || is_body_prev(prev);
                    self.i = self.skip_braces(self.i);
                    stmt.push("{}".into());
                    if body {
                        if self.tk(self.i) == ";" {
                            self.i += 1;
                        }
                        break;
                    }
                    continue;
                }
                _ => {}
            }
            stmt.push(t.to_string());
            self.i += 1;
        }
        self.template = None;
        classify(cls, vis, strip_attrs(stmt));
    }
}

// ───────────────────────── member classification ─────────────────────────

fn matching_paren(stmt: &[String], lp: usize) -> usize {
    let mut d = 0;
    for (k, t) in stmt.iter().enumerate().skip(lp) {
        match t.as_str() {
            "(" => d += 1,
            ")" => {
                d -= 1;
                if d == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    stmt.len()
}

fn classify(cls: &mut Class, vis: Visibility, stmt: Vec<String>) {
    if stmt.is_empty() {
        return;
    }
    if stmt.iter().any(|t| t == "friend" || t == "typedef" || t == "using") {
        return;
    }
    let op_idx = stmt.iter().position(|s| s == "operator");

    // locate first top-level '(' and '='
    let (mut paren, mut angle) = (0i32, 0i32);
    let (mut lp, mut eq) = (None, None);
    if op_idx.is_none() {
        for (k, t) in stmt.iter().enumerate() {
            match t.as_str() {
                "<" if paren == 0 => angle += 1,
                ">" if paren == 0 => angle = (angle - 1).max(0),
                "(" => {
                    if paren == 0 && angle == 0 && lp.is_none() {
                        lp = Some(k);
                    }
                    paren += 1;
                }
                ")" => paren = (paren - 1).max(0),
                "=" if paren == 0 && angle == 0 && eq.is_none() => eq = Some(k),
                _ => {}
            }
        }
    }

    if let Some(o) = op_idx {
        let lp = if stmt.get(o + 1).map(|s| s.as_str()) == Some("(") && stmt.get(o + 2).map(|s| s.as_str()) == Some(")") {
            o + 3
        } else {
            match stmt.iter().skip(o + 1).position(|s| s == "(") {
                Some(p) => o + 1 + p,
                None => return,
            }
        };
        let name = format!("operator{}", join_tokens(&stmt[o + 1..lp]));
        method(cls, vis, &stmt, o, lp, name);
        return;
    }

    let is_func = match (lp, eq) {
        (Some(l), Some(e)) => l < e,
        (Some(_), None) => true,
        _ => false,
    };
    if is_func {
        let l = lp.unwrap();
        // function pointer field: `void (*cb)(int)`
        if matches!(stmt.get(l + 1).map(|s| s.as_str()), Some("*") | Some("&")) {
            if let Some(name) = stmt.get(l + 2).filter(|s| is_ident(s)) {
                let ty = format!("{}(*)()", join_tokens(&stmt[..l]));
                cls.fields.push(Field { vis, name: name.clone(), ty, is_static: false, owned: false });
            }
            return;
        }
        if l == 0 {
            return;
        }
        let mut ni = l - 1;
        let mut name = stmt[ni].clone();
        if !is_ident(&name) {
            return;
        }
        if ni > 0 && stmt[ni - 1] == "~" {
            name = format!("~{name}");
            ni -= 1;
        }
        method(cls, vis, &stmt, ni, l, name);
    } else {
        field(cls, vis, stmt, eq);
    }
}

fn method(cls: &mut Class, vis: Visibility, stmt: &[String], name_idx: usize, lp: usize, name: String) {
    let before = &stmt[..name_idx];
    let (mut is_static, mut is_virtual) = (false, false);
    let mut ret: Vec<&str> = vec![];
    for t in before {
        match t.as_str() {
            "static" => is_static = true,
            "virtual" => is_virtual = true,
            "inline" | "explicit" | "constexpr" | "consteval" | "extern" | "constinit" => {}
            "friend" => return,
            other => ret.push(other),
        }
    }
    let rp = matching_paren(stmt, lp);
    let params_toks = if rp > lp + 1 { &stmt[lp + 1..rp] } else { &stmt[0..0] };
    let trailing = if rp + 1 <= stmt.len() { &stmt[(rp + 1).min(stmt.len())..] } else { &stmt[0..0] };

    let (mut is_const, mut is_pure, mut deleted) = (false, false, false);
    let mut trailing_ret: Option<String> = None;
    let mut k = 0;
    while k < trailing.len() {
        match trailing[k].as_str() {
            "const" => is_const = true,
            "=" => match trailing.get(k + 1).map(|s| s.as_str()) {
                Some("0") => is_pure = true,
                Some("delete") => deleted = true,
                _ => {}
            },
            "->" => {
                let rest: Vec<&str> = trailing[k + 1..]
                    .iter()
                    .map(|s| s.as_str())
                    .take_while(|s| *s != "=" && *s != "{}")
                    .collect();
                trailing_ret = Some(join_tokens(&rest));
                break;
            }
            _ => {}
        }
        k += 1;
    }
    if deleted {
        return;
    }
    let is_dtor = name.starts_with('~');
    let is_ctor = !is_dtor && name == cls.name;
    let mut ret_s = join_tokens(&ret);
    if let Some(tr) = trailing_ret {
        if ret_s == "auto" || ret_s.is_empty() {
            ret_s = tr;
        }
    }
    if ret_s.is_empty() && !is_ctor && !is_dtor && !name.starts_with("operator") {
        return; // macro invocation or unknown construct
    }

    let mut params = vec![];
    for part in split_top(params_toks) {
        let cut = part.iter().position(|t| t == "=").unwrap_or(part.len());
        let mut p: Vec<&str> = part[..cut]
            .iter()
            .map(|s| s.as_str())
            .filter(|s| !matches!(*s, "class" | "struct" | "enum" | "union" | "typename"))
            .collect();
        if p.is_empty() || p == ["void"] {
            continue;
        }
        if p == ["."; 3] || p == ["..."] {
            params.push(Param { ty: "...".into(), name: String::new() });
            continue;
        }
        // trailing array suffix
        let mut suffix = String::new();
        if p.last() == Some(&"]") {
            if let Some(op) = p.iter().rposition(|t| *t == "[") {
                suffix = "[]".into();
                p.truncate(op);
            }
        }
        let type_kw = [
            "int", "char", "long", "short", "double", "float", "bool", "void", "unsigned", "signed",
            "const", "auto", "volatile",
        ];
        let name_ok = p.len() >= 2
            && p.last().map_or(false, |t| is_ident(t) && !type_kw.contains(t))
            && !matches!(p[p.len() - 2], "::" | "<" | ",");
        let (ty_toks, pname) = if name_ok {
            (&p[..p.len() - 1], p[p.len() - 1].to_string())
        } else {
            (&p[..], String::new())
        };
        params.push(Param { ty: format!("{}{}", join_tokens(ty_toks), suffix), name: pname });
    }

    cls.methods.push(Method {
        vis,
        name,
        ret: ret_s,
        params,
        is_static,
        is_virtual: is_virtual || is_pure,
        is_pure,
        is_const,
        is_ctor,
        is_dtor,
    });
}

fn field(cls: &mut Class, vis: Visibility, stmt: Vec<String>, eq: Option<usize>) {
    let _ = eq;
    if stmt.is_empty() {
        return;
    }
    // Split into declarators first, then cut each one at its own initializer
    // ('=' / '{}') or bitfield width (':'), so `double x = 0, y = 0;` yields both.
    let cut_decl = |part: &[String]| -> Vec<String> {
        let (mut p, mut a) = (0i32, 0i32);
        let mut cut = part.len();
        for (k, t) in part.iter().enumerate() {
            match t.as_str() {
                "(" | "[" => p += 1,
                ")" | "]" => p = (p - 1).max(0),
                "<" if p == 0 => a += 1,
                ">" if p == 0 => a = (a - 1).max(0),
                "=" | ":" | "{}" if p == 0 && a == 0 => {
                    cut = k;
                    break;
                }
                _ => {}
            }
        }
        part[..cut].to_vec()
    };
    let decl: Vec<Vec<String>> = split_top(&stmt).into_iter().map(|p| cut_decl(p)).collect();
    let parts: Vec<&[String]> = decl.iter().map(|v| v.as_slice()).collect();
    let mut is_static = false;
    let mut base_ty: Vec<String> = vec![];

    for (pi, part) in parts.iter().enumerate() {
        let mut toks: Vec<&str> = vec![];
        for t in part.iter() {
            match t.as_str() {
                "static" => is_static = true,
                "mutable" | "constexpr" | "inline" | "extern" | "thread_local" | "register"
                | "typename" | "constinit" | "struct" | "class" | "enum" | "union" => {}
                o => toks.push(o),
            }
        }
        // trailing array dims
        let mut suffix = String::new();
        while toks.last() == Some(&"]") {
            if let Some(op) = toks.iter().rposition(|t| *t == "[") {
                toks.truncate(op);
                suffix.push_str("[]");
            } else {
                break;
            }
        }
        if pi == 0 {
            if toks.len() < 2 {
                return;
            }
            let name = toks[toks.len() - 1];
            if !is_ident(name) || matches!(name, "const" | "int" | "char" | "long" | "short" | "double" | "float" | "bool" | "unsigned" | "signed" | "void") {
                return;
            }
            let ty_toks = &toks[..toks.len() - 1];
            // base type for following declarators: strip trailing * and &
            let mut bt: Vec<&str> = ty_toks.to_vec();
            while matches!(bt.last(), Some(&"*") | Some(&"&")) {
                bt.pop();
            }
            base_ty = bt.iter().map(|s| s.to_string()).collect();
            cls.fields.push(Field {
                vis,
                name: name.to_string(),
                ty: format!("{}{}", join_tokens(ty_toks), suffix),
                is_static,
                owned: false,
            });
        } else {
            let marks: Vec<&str> = toks.iter().copied().take_while(|t| matches!(*t, "*" | "&")).collect();
            let Some(name) = toks.last().filter(|t| is_ident(t)) else { continue };
            let mut ty: Vec<&str> = base_ty.iter().map(|s| s.as_str()).collect();
            ty.extend(marks);
            cls.fields.push(Field {
                vis,
                name: name.to_string(),
                ty: format!("{}{}", join_tokens(&ty), suffix),
                is_static,
                owned: false,
            });
        }
    }
}

// ───────────────────────────── tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Vec<Class> {
        CppParser.parse(src, "t.hpp")
    }
    fn find<'a>(v: &'a [Class], n: &str) -> &'a Class {
        v.iter().find(|c| c.qname == n).unwrap_or_else(|| panic!("no class {n}: {:?}", v.iter().map(|c| &c.qname).collect::<Vec<_>>()))
    }

    #[test]
    fn classes_bases_namespaces() {
        let v = parse(
            r#"
            #include <vector>
            namespace gfx { namespace ui {
              // comment { with brace
              class Shape { public: virtual ~Shape(); virtual double area() const = 0; protected: int id_; };
              class Circle final : public Shape, private Other<int> {
               public: Circle(double r); double area() const override { return 3; }
               static int count; private: double r_ = 1.0; std::vector<Shape*> kids_, *extra_;
              };
            }}
            "#,
        );
        let s = find(&v, "gfx::ui::Shape");
        assert_eq!(s.namespace, "gfx::ui");
        assert_eq!(s.fields.len(), 1);
        assert_eq!(s.fields[0].vis, Visibility::Protected);
        assert!(s.methods.iter().any(|m| m.name == "area" && m.is_pure && m.is_const));
        assert!(s.methods.iter().any(|m| m.is_dtor && m.is_virtual));
        let c = find(&v, "gfx::ui::Circle");
        assert_eq!(c.bases.len(), 2);
        assert_eq!(c.bases[0].name, "Shape");
        assert_eq!(c.bases[1].name, "Other");
        assert_eq!(c.bases[1].vis, Visibility::Private);
        assert!(c.methods.iter().any(|m| m.is_ctor && m.params.len() == 1 && m.params[0].name == "r"));
        assert!(c.fields.iter().any(|f| f.name == "count" && f.is_static));
        // multiple declarators, each with its own initializer / pointer marks
        let v2 = parse("struct P { double x = 0, y = 0; int *a = nullptr, b{3}; unsigned f : 3, g : 4; };");
        let p = find(&v2, "P");
        let got: Vec<(&str, &str)> = p.fields.iter().map(|f| (f.name.as_str(), f.ty.as_str())).collect();
        assert_eq!(got, vec![("x", "double"), ("y", "double"), ("a", "int*"), ("b", "int"), ("f", "unsigned"), ("g", "unsigned")]);
        let kids = c.fields.iter().find(|f| f.name == "kids_").unwrap();
        assert_eq!(kids.ty, "std::vector<Shape*>");
        let extra = c.fields.iter().find(|f| f.name == "extra_").unwrap();
        assert_eq!(extra.ty, "std::vector<Shape*>*");
    }

    #[test]
    fn structs_enums_nested_templates() {
        let v = parse(
            r#"
            enum class Color : int { Red = 1, Green, Blue };
            template <typename T, int N = 4> struct Buf { T data[N]; void push(const T& v) { data[0] = v; } struct Node { Node* next; }; };
            struct fwd; class Fwd2;
            void free_fn(int x) { if (x) { } }
            "#,
        );
        let e = find(&v, "Color");
        assert_eq!(e.kind, Kind::Enum);
        assert_eq!(e.enumerators, vec!["Red", "Green", "Blue"]);
        let b = find(&v, "Buf");
        assert_eq!(b.kind, Kind::Struct);
        assert_eq!(b.template_params, vec!["T", "N"]);
        assert_eq!(b.fields[0].vis, Visibility::Public);
        assert_eq!(b.methods[0].params[0].ty, "const T&");
        let n = find(&v, "Buf::Node");
        assert_eq!(n.parent.as_deref(), Some("Buf"));
        assert!(!v.iter().any(|c| c.name == "fwd" || c.name == "Fwd2"));
    }

    #[test]
    fn ctor_init_lists_operators_and_noise() {
        let v = parse(
            r#"
            class A { public:
              A() : x_{1}, y_(2) {}
              A& operator=(const A&) = default;
              bool operator==(const A& o) const { return x_ == o.x_; }
              int operator()(int a) const;
              Q_OBJECT
              DECLARE_SOMETHING(A)
              [[nodiscard]] auto f() const -> int { return 1; }
              void (*cb)(int);
              friend class B;
              using T = int;
              int after;
             private: int x_{0}; int y_;
            };
            "#,
        );
        let a = find(&v, "A");
        let names: Vec<&str> = a.methods.iter().map(|m| m.name.as_str()).collect();
        assert!(names.contains(&"A") && names.contains(&"operator=") && names.contains(&"operator==") && names.contains(&"operator()") && names.contains(&"f"), "{names:?}");
        assert_eq!(a.methods.iter().find(|m| m.name == "f").unwrap().ret, "int");
        let f: Vec<&str> = a.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(f, vec!["cb", "after", "x_", "y_"]);
    }
}
