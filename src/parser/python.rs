//! Built-in tolerant Python parser. Works on indentation-based logical lines:
//! classes (nested too), bases, decorators, methods, properties, class-level
//! and `self.x` attributes, Enum / Protocol / ABC detection.
//! Types come from annotations, constructor calls and annotated parameters.

use super::LanguageParser;
use crate::model::*;

pub struct PythonParser;

impl LanguageParser for PythonParser {
    fn name(&self) -> &'static str {
        "Python (built-in)"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["py"]
    }
    fn parse(&self, source: &str, file: &str) -> Vec<Class> {
        parse_py(source, file)
    }
}

// ───────────────────────── logical lines ─────────────────────────

struct Line {
    indent: usize,
    text: String,
    line: u32,
}

fn logical_lines(src: &str) -> Vec<Line> {
    let src = src.replace("\r\n", "\n").replace('\r', "\n");
    let s: Vec<char> = src.chars().collect();
    let n = s.len();
    let (mut i, mut line) = (0usize, 1u32);
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut depth, mut indent, mut start) = (0i32, 0usize, 1u32);
    let mut fresh = true;
    while i < n {
        if fresh {
            let mut ind = 0;
            while i < n && (s[i] == ' ' || s[i] == '\t') {
                ind += if s[i] == '\t' { 4 } else { 1 };
                i += 1;
            }
            if i >= n {
                break;
            }
            if s[i] == '\n' {
                i += 1;
                line += 1;
                continue;
            }
            if s[i] == '#' {
                while i < n && s[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            indent = ind;
            start = line;
            fresh = false;
        }
        let c = s[i];
        match c {
            '\\' if i + 1 < n && s[i + 1] == '\n' => {
                i += 2;
                line += 1;
                cur.push(' ');
            }
            '#' => {
                while i < n && s[i] != '\n' {
                    i += 1;
                }
            }
            '\n' => {
                i += 1;
                line += 1;
                if depth > 0 {
                    cur.push(' ');
                } else {
                    let t = cur.trim();
                    if !t.is_empty() {
                        out.push(Line { indent, text: t.to_string(), line: start });
                    }
                    cur.clear();
                    fresh = true;
                }
            }
            '"' | '\'' => {
                if i + 2 < n && s[i + 1] == c && s[i + 2] == c {
                    i += 3;
                    while i < n && !(s[i] == c && i + 2 < n + 0 && s.get(i + 1) == Some(&c) && s.get(i + 2) == Some(&c) && s[i - 1] != '\\') {
                        if s[i] == '\n' {
                            line += 1;
                        }
                        i += 1;
                    }
                    i = (i + 3).min(n);
                    cur.push_str("\"\"");
                } else {
                    let st = i + 1;
                    i += 1;
                    while i < n && s[i] != c && s[i] != '\n' {
                        if s[i] == '\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                    let body: String = s[st..i.min(n)].iter().collect();
                    i += 1;
                    if body.len() <= 80 && body.chars().all(|x| x.is_alphanumeric() || "_.[], |".contains(x)) {
                        cur.push('"');
                        cur.push_str(&body);
                        cur.push('"');
                    } else {
                        cur.push_str("\"\"");
                    }
                }
            }
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(c);
                i += 1;
            }
            ')' | ']' | '}' => {
                depth = (depth - 1).max(0);
                cur.push(c);
                i += 1;
            }
            _ => {
                cur.push(c);
                i += 1;
            }
        }
    }
    let t = cur.trim();
    if !t.is_empty() {
        out.push(Line { indent, text: t.to_string(), line: start });
    }
    out
}

// ───────────────────────── string helpers ─────────────────────────

fn ident_prefix(s: &str) -> &str {
    let end = s.char_indices().find(|&(k, c)| !(c.is_alphanumeric() || c == '_' || (k > 0 && false))).map_or(s.len(), |(k, _)| k);
    if s[..end].chars().next().map_or(false, |c| c.is_ascii_digit()) {
        ""
    } else {
        &s[..end]
    }
}

fn dotted_prefix(s: &str) -> &str {
    let end = s.char_indices().find(|&(_, c)| !(c.is_alphanumeric() || c == '_' || c == '.')).map_or(s.len(), |(k, _)| k);
    &s[..end]
}

/// Index of the first `ch` at bracket depth 0 and outside strings.
fn find_top(s: &str, ch: u8) -> Option<usize> {
    let b = s.as_bytes();
    let (mut d, mut q) = (0i32, 0u8);
    let mut k = 0;
    while k < b.len() {
        let c = b[k];
        if q != 0 {
            if c == q {
                q = 0;
            }
        } else {
            match c {
                b'"' | b'\'' => q = c,
                b'(' | b'[' | b'{' => d += 1,
                b')' | b']' | b'}' => d -= 1,
                _ if c == ch && d == 0 => {
                    if ch == b'=' {
                        let nxt = b.get(k + 1).copied().unwrap_or(0);
                        let prv = if k > 0 { b[k - 1] } else { 0 };
                        if nxt == b'=' || b"=!<>:+-*/%&|^@".contains(&prv) {
                            k += 1;
                            continue;
                        }
                    }
                    return Some(k);
                }
                _ => {}
            }
        }
        k += 1;
    }
    None
}

fn split_commas(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let (mut d, mut q, mut st) = (0i32, 0u8, 0usize);
    let mut out = vec![];
    for k in 0..b.len() {
        let c = b[k];
        if q != 0 {
            if c == q {
                q = 0;
            }
            continue;
        }
        match c {
            b'"' | b'\'' => q = c,
            b'(' | b'[' | b'{' => d += 1,
            b')' | b']' | b'}' => d -= 1,
            b',' if d == 0 => {
                out.push(s[st..k].trim());
                st = k + 1;
            }
            _ => {}
        }
    }
    if st <= s.len() && !s[st..].trim().is_empty() {
        out.push(s[st..].trim());
    }
    out
}

/// Index just past the bracket matching the opener at `s[0]`.
fn matching(s: &str, open: u8, close: u8) -> Option<usize> {
    let (mut d, mut q) = (0i32, 0u8);
    for (k, &c) in s.as_bytes().iter().enumerate() {
        if q != 0 {
            if c == q {
                q = 0;
            }
        } else if c == b'"' || c == b'\'' {
            q = c;
        } else if c == open {
            d += 1;
        } else if c == close {
            d -= 1;
            if d == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

fn clean_ty(s: &str) -> String {
    s.trim().replace(['"', '\''], "")
}

fn vis_of(name: &str) -> Visibility {
    if name.starts_with("__") && !name.ends_with("__") {
        Visibility::Private
    } else if name.starts_with('_') && !name.starts_with("__") {
        Visibility::Protected
    } else {
        Visibility::Public
    }
}

/// `Foo(...)`, `pkg.Foo(...)` → ("Foo"/"pkg.Foo"); lower-case callables are not types.
fn ctor_call(value: &str) -> Option<String> {
    let v = value.trim();
    let d = dotted_prefix(v);
    if d.is_empty() || !v[d.len()..].starts_with('(') {
        return None;
    }
    let last = d.rsplit('.').next().unwrap_or("");
    last.chars().next().filter(|c| c.is_uppercase()).map(|_| d.to_string())
}

fn module_of(file: &str) -> String {
    let f = file.trim_end_matches(".py");
    let mut parts: Vec<&str> = f.split('/').filter(|p| !p.is_empty()).collect();
    if parts.last() == Some(&"__init__") {
        parts.pop();
    }
    parts.join(".")
}

// ───────────────────────── parser ─────────────────────────

enum Scope {
    Class(usize),
    Method { cls: usize, selfname: String, params: Vec<(String, String)> },
    Other,
}

struct Entry {
    indent: usize,
    scope: Scope,
}

const NOT_ASSIGN: &[&str] = &[
    "if", "else", "elif", "for", "while", "try", "except", "finally", "with", "return", "pass", "import", "from", "raise", "assert", "del",
    "global", "nonlocal", "yield", "await", "lambda", "match", "case", "break", "continue", "print", "async",
];

fn parse_py(src: &str, file: &str) -> Vec<Class> {
    let module = module_of(file);
    let mut classes: Vec<Class> = Vec::new();
    let mut is_enum: Vec<bool> = Vec::new();
    let mut stack: Vec<Entry> = Vec::new();
    let mut decos: Vec<String> = Vec::new();

    for ln in logical_lines(src) {
        while stack.last().map_or(false, |e| e.indent >= ln.indent) {
            stack.pop();
        }
        let text = ln.text.as_str();
        if let Some(d) = text.strip_prefix('@') {
            decos.push(d.trim().to_string());
            continue;
        }
        let d = std::mem::take(&mut decos);
        let top_class = match stack.last() {
            Some(Entry { scope: Scope::Class(ci), .. }) => Some(*ci),
            _ => None,
        };
        let at_module = stack.is_empty();

        if let Some(rest) = text.strip_prefix("class ") {
            if !(at_module || top_class.is_some()) {
                stack.push(Entry { indent: ln.indent, scope: Scope::Other });
                continue;
            }
            let name = ident_prefix(rest.trim_start());
            if name.is_empty() {
                continue;
            }
            let mut rest = rest.trim_start()[name.len()..].trim_start();
            let mut tparams: Vec<String> = vec![];
            if rest.starts_with('[') {
                let end = matching(rest, b'[', b']').unwrap_or(rest.len());
                tparams = split_commas(&rest[1..end.saturating_sub(1)]).iter().map(|p| ident_prefix(p.trim_start_matches('*')).to_string()).filter(|p| !p.is_empty()).collect();
                rest = rest[end..].trim_start();
            }
            let (qn, parent) = match top_class {
                Some(pc) => (format!("{}.{}", classes[pc].qname, name), Some(classes[pc].qname.clone())),
                None if module.is_empty() => (name.to_string(), None),
                None => (format!("{}.{}", module, name), None),
            };
            let mut cls = Class::new(name, &qn, Kind::Class);
            cls.lang = Lang::Python;
            cls.namespace = module.clone();
            cls.parent = parent;
            cls.file = file.to_string();
            cls.line = ln.line;
            let mut enumish = false;
            if rest.starts_with('(') {
                let end = matching(rest, b'(', b')').unwrap_or(rest.len());
                for arg in split_commas(&rest[1..end.saturating_sub(1)]) {
                    if let Some(eq) = find_top(arg, b'=') {
                        if arg[..eq].trim() == "metaclass" && arg[eq + 1..].contains("ABCMeta") {
                            cls.is_abstract = true;
                        }
                        continue;
                    }
                    let (head, sub) = match arg.find('[') {
                        Some(k) => (&arg[..k], &arg[k + 1..arg.rfind(']').unwrap_or(arg.len())]),
                        None => (arg, ""),
                    };
                    let head = head.trim();
                    match head.rsplit('.').next().unwrap_or("") {
                        "" | "object" | "NamedTuple" | "TypedDict" => {}
                        "ABC" => cls.is_abstract = true,
                        "Generic" => {
                            if tparams.is_empty() {
                                tparams = split_commas(sub).iter().map(|s| s.to_string()).collect();
                            }
                        }
                        "Protocol" => cls.kind = Kind::Interface,
                        "Enum" | "IntEnum" | "StrEnum" | "Flag" | "IntFlag" | "ReprEnum" => {
                            cls.kind = Kind::Enum;
                            enumish = true;
                        }
                        _ => cls.bases.push(Base { name: head.to_string(), vis: Visibility::Public, is_virtual: false, realization: false }),
                    }
                }
            }
            cls.template_params = tparams;
            classes.push(cls);
            is_enum.push(enumish);
            stack.push(Entry { indent: ln.indent, scope: Scope::Class(classes.len() - 1) });
            continue;
        }

        let def_rest = text.strip_prefix("async def ").or_else(|| text.strip_prefix("def "));
        if let Some(rest) = def_rest {
            let ci = match top_class {
                Some(ci) => ci,
                None => {
                    stack.push(Entry { indent: ln.indent, scope: Scope::Other });
                    continue;
                }
            };
            let rest = rest.trim_start();
            let name = ident_prefix(rest);
            let mut after = rest[name.len()..].trim_start();
            if after.starts_with('[') {
                after = after[matching(after, b'[', b']').unwrap_or(after.len())..].trim_start();
            }
            if name.is_empty() || !after.starts_with('(') {
                stack.push(Entry { indent: ln.indent, scope: Scope::Other });
                continue;
            }
            let end = matching(after, b'(', b')').unwrap_or(after.len());
            let inner = &after[1..end.saturating_sub(1)];
            let tail = after[end..].trim_start();
            let ret = tail.strip_prefix("->").map(|r| clean_ty(&r[..find_top(r, b':').unwrap_or(r.len())])).unwrap_or_default();

            let has = |k: &str| d.iter().any(|x| x == k || x.ends_with(&format!(".{k}")));
            let is_static = has("staticmethod") || has("classmethod");
            let is_prop = has("property") || has("cached_property");
            let is_setter = d.iter().any(|x| x.ends_with(".setter") || x.ends_with(".deleter"));
            let is_abs = has("abstractmethod");
            let is_overload = has("overload");

            let mut params: Vec<(String, String)> = vec![];
            for p in split_commas(inner) {
                let p = p.trim_start_matches('*').trim();
                let pn = ident_prefix(p);
                if pn.is_empty() {
                    continue;
                }
                let rest = p[pn.len()..].trim_start();
                let ty = match rest.strip_prefix(':') {
                    Some(t) => clean_ty(&t[..find_top(t, b'=').unwrap_or(t.len())]),
                    None => String::new(),
                };
                params.push((pn.to_string(), ty));
            }
            let mut selfname = String::new();
            if !has("staticmethod") && !params.is_empty() {
                selfname = params.remove(0).0;
            }

            if !(is_setter || is_overload) {
                let vis = vis_of(name);
                if is_prop {
                    let ty = if ret.is_empty() { "Any".to_string() } else { ret.clone() };
                    if !classes[ci].fields.iter().any(|f| f.name == name) {
                        classes[ci].fields.push(Field { vis, name: name.to_string(), ty, is_static: false, owned: false });
                    }
                } else {
                    let is_ctor = name == "__init__";
                    let pure = is_abs || classes[ci].kind == Kind::Interface;
                    let mname = if is_ctor { classes[ci].name.clone() } else { name.to_string() };
                    classes[ci].methods.push(Method {
                        vis,
                        name: mname,
                        ret: if is_ctor { String::new() } else { ret },
                        params: params.iter().map(|(n, t)| Param { ty: t.clone(), name: n.clone() }).collect(),
                        is_static,
                        is_virtual: pure,
                        is_pure: pure,
                        is_const: false,
                        is_ctor,
                        is_dtor: false,
                    });
                }
            }
            stack.push(Entry { indent: ln.indent, scope: Scope::Method { cls: ci, selfname, params } });
            continue;
        }

        // ── plain statements ──
        match stack.last() {
            Some(Entry { scope: Scope::Class(ci), .. }) => {
                let ci = *ci;
                let first = ident_prefix(text);
                if first.is_empty() || NOT_ASSIGN.contains(&first) {
                    continue;
                }
                let Some((ty, value)) = split_assign(&text[first.len()..]) else { continue };
                if is_enum[ci] {
                    if !first.starts_with('_') && !classes[ci].enumerators.iter().any(|e| e == first) {
                        classes[ci].enumerators.push(first.to_string());
                    }
                    continue;
                }
                let (mut ty, mut is_static) = (ty, false);
                if let Some(k) = ty.find("ClassVar") {
                    is_static = true;
                    let t = &ty[k + 8..];
                    ty = t.strip_prefix('[').and_then(|t| t.strip_suffix(']')).unwrap_or("").trim().to_string();
                }
                if ty.is_empty() && !is_static {
                    is_static = true; // unannotated class attribute
                }
                add_field(&mut classes[ci], first, ty, &value, is_static, &[]);
            }
            Some(Entry { scope: Scope::Method { cls, selfname, params }, .. }) => {
                if selfname.is_empty() {
                    continue;
                }
                let Some(after) = text.strip_prefix(selfname.as_str()).and_then(|t| t.strip_prefix('.')) else { continue };
                let attr = ident_prefix(after);
                if attr.is_empty() {
                    continue;
                }
                let Some((ty, value)) = split_assign(&after[attr.len()..]) else { continue };
                add_field(&mut classes[*cls], attr, ty, &value, false, params);
            }
            _ => {}
        }
    }

    for c in &mut classes {
        if c.kind == Kind::Class && c.methods.iter().any(|m| m.is_pure) {
            c.is_abstract = true;
        }
    }
    classes
}

/// `: T = v`, `: T`, `= v` → (type, value). `==`, `+=`, `.attr` etc. → None.
fn split_assign(rest: &str) -> Option<(String, String)> {
    let r = rest.trim_start();
    if let Some(a) = r.strip_prefix(':') {
        if a.starts_with('=') {
            return None;
        }
        return Some(match find_top(a, b'=') {
            Some(eq) => (clean_ty(&a[..eq]), a[eq + 1..].trim().to_string()),
            None => (clean_ty(a), String::new()),
        });
    }
    let v = r.strip_prefix('=')?;
    if v.starts_with('=') {
        return None;
    }
    Some((String::new(), v.trim().to_string()))
}

fn add_field(cls: &mut Class, name: &str, mut ty: String, value: &str, is_static: bool, params: &[(String, String)]) {
    let mut owned = false;
    if let Some(c) = ctor_call(value) {
        owned = true;
        if ty.is_empty() {
            ty = c;
        }
    }
    if ty.is_empty() {
        if let Some((_, pt)) = params.iter().find(|(n, _)| n == value.trim()) {
            ty = pt.clone();
        }
    }
    let known = !ty.is_empty();
    if ty.is_empty() {
        ty = "Any".into();
    }
    if let Some(f) = cls.fields.iter_mut().find(|f| f.name == name) {
        if f.ty == "Any" && known {
            f.ty = ty;
        }
        f.owned |= owned;
        return;
    }
    cls.fields.push(Field { vis: vis_of(name), name: name.to_string(), ty, is_static, owned });
}

// ───────────────────────── tests ─────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Vec<Class> {
        PythonParser.parse(src, "pkg/shapes.py")
    }
    fn find<'a>(v: &'a [Class], q: &str) -> &'a Class {
        v.iter().find(|c| c.qname == q).unwrap_or_else(|| panic!("no {q}: {:?}", v.iter().map(|c| &c.qname).collect::<Vec<_>>()))
    }

    #[test]
    fn classes_members_and_attributes() {
        let v = parse(
            r#"
import abc
from typing import ClassVar, Optional

class Shape(abc.ABC):
    """Docstring mentioning class Fake(Base): and def nope(self):"""
    count: ClassVar[int] = 0
    registry = {}
    name: str

    def __init__(self, name: str, engine: "Engine",
                 tags: list[str] = None) -> None:
        self.name = name
        self._engine = engine
        self.__secret: int = 3
        self.pos = Point(0, 0)   # owned
        self.items = []
        if tags:
            self.tags = tags

    @abc.abstractmethod
    def area(self) -> float: ...

    @staticmethod
    def make(kind: str) -> "Shape":
        return None

    @property
    def label(self) -> Optional[str]:
        return self.name

    @label.setter
    def label(self, v): self.name = v

    def _helper(self, other: Shape, *args, **kw): pass

class Circle(Shape, Mixin, pkg.Other[int]):
    def area(self) -> float:
        def inner(self):
            self.ghost = 1
        return 3.14
"#,
        );
        let s = find(&v, "pkg.shapes.Shape");
        assert_eq!(s.lang, Lang::Python);
        assert_eq!(s.namespace, "pkg.shapes");
        assert!(s.is_abstract);
        assert!(s.bases.is_empty(), "ABC must not be a base: {:?}", s.bases.iter().map(|b| &b.name).collect::<Vec<_>>());
        let f = |n: &str| s.fields.iter().find(|f| f.name == n).unwrap_or_else(|| panic!("no field {n}"));
        assert!(f("count").is_static && f("count").ty == "int");
        assert!(f("registry").is_static);
        assert!(!f("name").is_static && f("name").ty == "str");
        assert_eq!(f("_engine").ty, "Engine");
        assert_eq!(f("_engine").vis, Visibility::Protected);
        assert_eq!(f("__secret").vis, Visibility::Private);
        assert!(f("pos").owned && f("pos").ty == "Point");
        assert_eq!(f("tags").ty, "list[str]");
        assert_eq!(f("label").ty, "Optional[str]");
        assert!(!s.fields.iter().any(|f| f.name == "ghost"), "nested function attrs must be ignored");
        let ctor = s.methods.iter().find(|m| m.is_ctor).unwrap();
        assert_eq!(ctor.name, "Shape");
        assert_eq!(ctor.params.iter().map(|p| (p.name.as_str(), p.ty.as_str())).collect::<Vec<_>>(), vec![("name", "str"), ("engine", "Engine"), ("tags", "list[str]")]);
        assert!(s.methods.iter().find(|m| m.name == "area").unwrap().is_pure);
        let mk = s.methods.iter().find(|m| m.name == "make").unwrap();
        assert!(mk.is_static && mk.ret == "Shape");
        assert_eq!(s.methods.iter().filter(|m| m.name == "label").count(), 0, "property is a field, setter ignored");
        assert_eq!(s.methods.iter().find(|m| m.name == "_helper").unwrap().params.len(), 3 - 1 + 1 - 1 + 1); // other, args, kw
        assert!(!v.iter().any(|c| c.name == "Fake"));

        let c = find(&v, "pkg.shapes.Circle");
        assert_eq!(c.bases.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), vec!["Shape", "Mixin", "pkg.Other"]);
    }

    #[test]
    fn enums_protocols_nested_dataclasses() {
        let v = parse(
            r#"
from enum import Enum, auto
from typing import Protocol, Generic, TypeVar

class Color(Enum):
    RED = 1
    GREEN = auto()
    _ignore_ = 0
    def describe(self): return self.name

class Drawable(Protocol):
    def draw(self, canvas: "Canvas") -> None: ...

class Box(Generic[T], Base):
    class Meta:
        ordering: list[str] = []
    def __init__(self):
        self.meta = Box.Meta()

@dataclass
class Item:
    id: int
    owner: "Box"
    tags: list["Tag"] = field(default_factory=list)

def top_level():
    class Local: pass
    return Local

class A: pass
"#,
        );
        let c = find(&v, "pkg.shapes.Color");
        assert_eq!(c.kind, Kind::Enum);
        assert_eq!(c.enumerators, vec!["RED", "GREEN"]);
        assert!(c.bases.is_empty());
        let d = find(&v, "pkg.shapes.Drawable");
        assert_eq!(d.kind, Kind::Interface);
        assert!(d.methods[0].is_pure && d.methods[0].params[0].ty == "Canvas");
        let b = find(&v, "pkg.shapes.Box");
        assert_eq!(b.template_params, vec!["T"]);
        assert_eq!(b.bases.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["Base"]);
        let m = find(&v, "pkg.shapes.Box.Meta");
        assert_eq!(m.parent.as_deref(), Some("pkg.shapes.Box"));
        assert_eq!(m.fields[0].ty, "list[str]");
        assert!(b.fields.iter().any(|f| f.name == "meta" && f.owned && f.ty == "Box.Meta"));
        let i = find(&v, "pkg.shapes.Item");
        assert_eq!(i.fields.iter().map(|f| (f.name.as_str(), f.ty.as_str(), f.is_static)).collect::<Vec<_>>(), vec![("id", "int", false), ("owner", "Box", false), ("tags", "list[Tag]", false)]);
        assert!(!v.iter().any(|c| c.name == "Local"));
        assert!(v.iter().any(|c| c.name == "A"));
    }

    #[test]
    fn module_names_and_tolerance() {
        assert_eq!(module_of("a/b/__init__.py"), "a.b");
        assert_eq!(module_of("x.py"), "x");
        assert_eq!(module_of("__init__.py"), "");
        let v = PythonParser.parse("class A(\n    B,\n    C,\n):\n    x = (1,\n         2)\n\n  \tclass !!! ((\nclass D(E): y: int\n", "m.py");
        assert!(v.iter().any(|c| c.qname == "m.A" && c.bases.len() == 2));
        assert!(PythonParser.parse("", "e.py").is_empty());
        assert!(PythonParser.parse("\u{feff}\n\t\t\n# only comment", "e.py").is_empty());
    }
}
