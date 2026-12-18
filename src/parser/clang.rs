//! libclang backend. Loads libclang at runtime with `dlopen` (no crates, no
//! link-time dependency), parses each file as a C++ translation unit and maps
//! declarations that live in the file being parsed into the UML model.
//!
//! Compared with the built-in parser it resolves real types, templates and
//! macros. It needs a libclang shared library on the machine; if it is missing
//! the caller falls back to the built-in parser.

use crate::jsonparse::{self, Value};
use crate::model::*;
use std::collections::{BTreeSet, HashMap};
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

// ───────────────────────── C ABI mirrors ─────────────────────────

#[repr(C)]
#[derive(Clone, Copy)]
struct CXCursor {
    kind: c_int,
    xdata: c_int,
    data: [*const c_void; 3],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CXString {
    data: *const c_void,
    flags: c_uint,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CXType {
    kind: c_int,
    data: [*const c_void; 2],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CXSourceLocation {
    ptr: [*const c_void; 2],
    int_data: c_uint,
}

// CXCursorKind values (verified against libclang-18 via clang_getCursorKindSpelling)
const K_STRUCT: c_int = 2;
const K_UNION: c_int = 3;
const K_CLASS: c_int = 4;
const K_ENUM: c_int = 5;
const K_FIELD: c_int = 6;
const K_ENUM_CONST: c_int = 7;
const K_VAR: c_int = 9;
const K_PARM: c_int = 10;
const K_METHOD: c_int = 21;
const K_NAMESPACE: c_int = 22;
const K_LINKAGE: c_int = 23;
const K_CTOR: c_int = 24;
const K_DTOR: c_int = 25;
const K_CONV: c_int = 26;
const K_TPARAM_TYPE: c_int = 27;
const K_TPARAM_NONTYPE: c_int = 28;
const K_TPARAM_TEMPLATE: c_int = 29;
const K_FUNC_TEMPLATE: c_int = 30;
const K_CLASS_TEMPLATE: c_int = 31;
const K_BASE_SPEC: c_int = 44;
const K_TU: c_int = 350;

const VISIT_CONTINUE: c_int = 1;

// CXTranslationUnit_* options
const TU_INCOMPLETE: c_uint = 0x02;
const TU_SKIP_FUNCTION_BODIES: c_uint = 0x40;
const TU_KEEP_GOING: c_uint = 0x200;

type Visitor = extern "C" fn(CXCursor, CXCursor, *mut c_void) -> c_int;

// ───────────────────────── dynamic loading ─────────────────────────

#[cfg(unix)]
mod dl {
    use std::ffi::{c_char, c_int, c_void};
    extern "C" {
        pub fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    pub const RTLD_NOW: c_int = 2;
}

#[cfg(unix)]
unsafe fn sym<T: Copy>(h: *mut c_void, name: &str) -> Result<T, String> {
    assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<*mut c_void>());
    let c = CString::new(name).unwrap();
    let p = dl::dlsym(h, c.as_ptr());
    if p.is_null() {
        Err(format!("libclang is missing symbol {name}"))
    } else {
        Ok(std::mem::transmute_copy::<*mut c_void, T>(&p))
    }
}

#[cfg(unix)]
unsafe fn opt_sym<T: Copy>(h: *mut c_void, name: &str) -> Option<T> {
    sym::<T>(h, name).ok()
}

macro_rules! fns {
    ($($f:ident : $name:literal : $ty:ty),* $(,)?) => {
        struct Fns { $($f: $ty,)* }
        #[cfg(unix)]
        impl Fns {
            unsafe fn load(h: *mut c_void) -> Result<Fns, String> {
                Ok(Fns { $($f: sym::<$ty>(h, $name)?,)* })
            }
        }
    };
}

fns! {
    create_index: "clang_createIndex": unsafe extern "C" fn(c_int, c_int) -> *mut c_void,
    dispose_index: "clang_disposeIndex": unsafe extern "C" fn(*mut c_void),
    parse_tu: "clang_parseTranslationUnit": unsafe extern "C" fn(*mut c_void, *const c_char, *const *const c_char, c_int, *mut c_void, c_uint, c_uint) -> *mut c_void,
    dispose_tu: "clang_disposeTranslationUnit": unsafe extern "C" fn(*mut c_void),
    tu_cursor: "clang_getTranslationUnitCursor": unsafe extern "C" fn(*mut c_void) -> CXCursor,
    visit: "clang_visitChildren": unsafe extern "C" fn(CXCursor, Visitor, *mut c_void) -> c_uint,
    kind: "clang_getCursorKind": unsafe extern "C" fn(CXCursor) -> c_int,
    spelling: "clang_getCursorSpelling": unsafe extern "C" fn(CXCursor) -> CXString,
    cstring: "clang_getCString": unsafe extern "C" fn(CXString) -> *const c_char,
    dispose_string: "clang_disposeString": unsafe extern "C" fn(CXString),
    location: "clang_getCursorLocation": unsafe extern "C" fn(CXCursor) -> CXSourceLocation,
    spelling_loc: "clang_getSpellingLocation": unsafe extern "C" fn(CXSourceLocation, *mut *mut c_void, *mut c_uint, *mut c_uint, *mut c_uint),
    is_main: "clang_Location_isFromMainFile": unsafe extern "C" fn(CXSourceLocation) -> c_int,
    cursor_type: "clang_getCursorType": unsafe extern "C" fn(CXCursor) -> CXType,
    type_spelling: "clang_getTypeSpelling": unsafe extern "C" fn(CXType) -> CXString,
    result_type: "clang_getCursorResultType": unsafe extern "C" fn(CXCursor) -> CXType,
    num_args: "clang_Cursor_getNumArguments": unsafe extern "C" fn(CXCursor) -> c_int,
    get_arg: "clang_Cursor_getArgument": unsafe extern "C" fn(CXCursor, c_uint) -> CXCursor,
    m_static: "clang_CXXMethod_isStatic": unsafe extern "C" fn(CXCursor) -> c_uint,
    m_virtual: "clang_CXXMethod_isVirtual": unsafe extern "C" fn(CXCursor) -> c_uint,
    m_pure: "clang_CXXMethod_isPureVirtual": unsafe extern "C" fn(CXCursor) -> c_uint,
    m_const: "clang_CXXMethod_isConst": unsafe extern "C" fn(CXCursor) -> c_uint,
    access: "clang_getCXXAccessSpecifier": unsafe extern "C" fn(CXCursor) -> c_int,
    sem_parent: "clang_getCursorSemanticParent": unsafe extern "C" fn(CXCursor) -> CXCursor,
    is_def: "clang_isCursorDefinition": unsafe extern "C" fn(CXCursor) -> c_uint,
    tmpl_kind: "clang_getTemplateCursorKind": unsafe extern "C" fn(CXCursor) -> c_int,
    virt_base: "clang_isVirtualBase": unsafe extern "C" fn(CXCursor) -> c_uint,
    version: "clang_getClangVersion": unsafe extern "C" fn() -> CXString,
    num_diag: "clang_getNumDiagnostics": unsafe extern "C" fn(*mut c_void) -> c_uint,
    get_diag: "clang_getDiagnostic": unsafe extern "C" fn(*mut c_void, c_uint) -> *mut c_void,
    diag_sev: "clang_getDiagnosticSeverity": unsafe extern "C" fn(*mut c_void) -> c_int,
    diag_spelling: "clang_getDiagnosticSpelling": unsafe extern "C" fn(*mut c_void) -> CXString,
    dispose_diag: "clang_disposeDiagnostic": unsafe extern "C" fn(*mut c_void),
}

pub struct Lib {
    _handle: *mut c_void,
    pub path: String,
    pub version: String,
    f: Fns,
    m_deleted: Option<unsafe extern "C" fn(CXCursor) -> c_uint>,
    resource_dir: Option<String>,
}

// The handle and function pointers are immutable after load; libclang supports
// concurrent use of separate CXIndex objects.
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

fn candidates() -> Vec<String> {
    let mut v = vec![];
    const NAMES: &[&str] = &["libclang.so", "libclang.so.1", "libclang.dylib"];
    if let Ok(p) = std::env::var("LIBCLANG_PATH") {
        let pb = PathBuf::from(&p);
        if pb.is_dir() {
            for n in NAMES {
                v.push(pb.join(n).to_string_lossy().into_owned());
            }
            if let Ok(rd) = std::fs::read_dir(&pb) {
                let mut names: Vec<String> = rd
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.starts_with("libclang") && !n.contains("cpp"))
                    .collect();
                names.sort();
                names.reverse();
                v.extend(names.into_iter().map(|n| pb.join(n).to_string_lossy().into_owned()));
            }
        } else {
            v.push(p);
        }
    }
    for n in NAMES {
        v.push((*n).to_string());
    }
    for n in (10..=25).rev() {
        v.push(format!("libclang-{n}.so.1"));
        v.push(format!("libclang-{n}.so"));
        v.push(format!("/usr/lib/llvm-{n}/lib/libclang.so.1"));
        v.push(format!("/usr/lib/llvm-{n}/lib/libclang.so"));
    }
    for p in [
        "/usr/lib64/libclang.so",
        "/usr/lib/libclang.so",
        "/opt/homebrew/opt/llvm/lib/libclang.dylib",
        "/usr/local/opt/llvm/lib/libclang.dylib",
        "/Library/Developer/CommandLineTools/usr/lib/libclang.dylib",
        "/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/lib/libclang.dylib",
    ] {
        v.push(p.to_string());
    }
    v
}

impl Lib {
    /// Load libclang once per process. Returns the reason on failure.
    pub fn get() -> Result<Arc<Lib>, String> {
        static CELL: OnceLock<Result<Arc<Lib>, String>> = OnceLock::new();
        CELL.get_or_init(Lib::load).clone()
    }

    #[cfg(not(unix))]
    fn load() -> Result<Arc<Lib>, String> {
        Err("libclang loading is only implemented on Unix-like systems".into())
    }

    #[cfg(unix)]
    fn load() -> Result<Arc<Lib>, String> {
        let mut last = String::from("no candidate library names");
        let mut tried = 0;
        for cand in candidates() {
            let Ok(c) = CString::new(cand.clone()) else { continue };
            let h = unsafe { dl::dlopen(c.as_ptr(), dl::RTLD_NOW) };
            if h.is_null() {
                continue;
            }
            tried += 1;
            match unsafe { Fns::load(h) } {
                Ok(f) => {
                    let m_deleted = unsafe { opt_sym(h, "clang_CXXMethod_isDeleted") };
                    let mut lib = Lib {
                        _handle: h,
                        path: cand,
                        version: String::new(),
                        f,
                        m_deleted,
                        resource_dir: None,
                    };
                    lib.version = lib.parse_version();
                    lib.resource_dir = find_resource_dir(&lib);
                    return Ok(Arc::new(lib));
                }
                Err(e) => last = format!("{cand}: {e}"),
            }
        }
        if tried == 0 {
            Err("libclang not found (install clang/libclang, or set LIBCLANG_PATH to the library or its directory)".into())
        } else {
            Err(last)
        }
    }

    fn parse_version(&self) -> String {
        let full = self.string(unsafe { (self.f.version)() });
        full.split("clang version ")
            .nth(1)
            .and_then(|s| s.split_whitespace().next())
            .unwrap_or(full.trim())
            .to_string()
    }

    fn string(&self, s: CXString) -> String {
        unsafe {
            let p = (self.f.cstring)(s);
            let r = if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() };
            (self.f.dispose_string)(s);
            r
        }
    }
    fn kind(&self, c: CXCursor) -> c_int {
        unsafe { (self.f.kind)(c) }
    }
    fn name(&self, c: CXCursor) -> String {
        self.string(unsafe { (self.f.spelling)(c) })
    }
    fn type_str(&self, t: CXType) -> String {
        tidy_type(&self.string(unsafe { (self.f.type_spelling)(t) }))
    }
    fn is_main(&self, c: CXCursor) -> bool {
        unsafe { (self.f.is_main)((self.f.location)(c)) != 0 }
    }
    fn line(&self, c: CXCursor) -> u32 {
        let (mut file, mut line, mut col, mut off) = (std::ptr::null_mut(), 0, 0, 0);
        unsafe { (self.f.spelling_loc)((self.f.location)(c), &mut file, &mut line, &mut col, &mut off) };
        line
    }
    fn vis(&self, c: CXCursor, default: Visibility) -> Visibility {
        match unsafe { (self.f.access)(c) } {
            1 => Visibility::Public,
            2 => Visibility::Protected,
            3 => Visibility::Private,
            _ => default,
        }
    }
}

/// clang prints `const Foo &` / `Bar *`; normalise to the compact style the
/// built-in parser uses (`const Foo&`, `Bar*`) so both backends read alike.
fn tidy_type(s: &str) -> String {
    s.replace(" *", "*").replace(" &", "&").replace("* >", "*>").replace("& >", "&>").replace(" >", ">")
}

/// libclang finds its builtin headers (stddef.h, ...) relative to the shared
/// library, which breaks when the library lives in a multiarch directory.
/// Locate a usable resource dir explicitly.
fn find_resource_dir(lib: &Lib) -> Option<String> {
    if let Ok(d) = std::env::var("UMLSCOPE_CLANG_RESOURCE_DIR") {
        return Some(d);
    }
    let ok = |d: &str| Path::new(d).join("include/stddef.h").is_file();
    let major = lib.version.split('.').next().unwrap_or("").to_string();
    let mut bins: Vec<String> = vec![];
    if !major.is_empty() {
        bins.push(format!("clang-{major}"));
    }
    bins.push("clang".into());
    for b in bins {
        if let Ok(out) = std::process::Command::new(&b).arg("-print-resource-dir").output() {
            let d = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if out.status.success() && ok(&d) {
                return Some(d);
            }
        }
    }
    let mut guesses = vec![];
    if let Some(dir) = Path::new(&lib.path).parent() {
        for up in [dir.to_path_buf(), dir.join("..")] {
            if let Ok(rd) = std::fs::read_dir(up.join("clang")) {
                guesses.extend(rd.flatten().map(|e| e.path().to_string_lossy().into_owned()));
            }
        }
    }
    if !major.is_empty() {
        guesses.push(format!("/usr/lib/llvm-{major}/lib/clang/{major}"));
        guesses.push(format!("/usr/lib/clang/{major}"));
    }
    guesses.into_iter().find(|d| ok(d))
}

// ───────────────────────── compiler flags ─────────────────────────

fn split_command(s: &str) -> Vec<String> {
    let (mut out, mut cur) = (vec![], String::new());
    let (mut quote, mut has) = (None::<char>, false);
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match (quote, c) {
            (None, '"') | (None, '\'') => {
                quote = Some(c);
                has = true;
            }
            (Some(q), c) if c == q => quote = None,
            (_, '\\') if quote != Some('\'') => {
                if let Some(n) = it.next() {
                    cur.push(n);
                    has = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (_, c) => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

/// Keep only flags that change parsing; make paths absolute against `dir`.
fn keep_flags(args: &[String], dir: &Path) -> Vec<String> {
    let abs = |p: &str| -> String {
        let pb = Path::new(p);
        if pb.is_absolute() { p.to_string() } else { dir.join(pb).to_string_lossy().into_owned() }
    };
    let mut out = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "-I" | "-isystem" | "-iquote" | "-idirafter" => {
                if let Some(v) = args.get(i + 1) {
                    out.push(format!("{a}{}", abs(v)));
                    i += 1;
                }
            }
            "-D" | "-U" => {
                if let Some(v) = args.get(i + 1) {
                    out.push(format!("{a}{v}"));
                    i += 1;
                }
            }
            "-include" => {
                if let Some(v) = args.get(i + 1) {
                    out.push("-include".into());
                    out.push(abs(v));
                    i += 1;
                }
            }
            _ => {
                for p in ["-isystem", "-iquote", "-idirafter", "-I"] {
                    if let Some(rest) = a.strip_prefix(p) {
                        if !rest.is_empty() {
                            out.push(format!("{p}{}", abs(rest)));
                        }
                        break;
                    }
                }
                if a.starts_with("-D") || a.starts_with("-U") || a.starts_with("-std=") || a.starts_with("-stdlib=")
                    || matches!(a, "-fno-exceptions" | "-fno-rtti" | "-fms-extensions" | "-fPIC" | "-fpermissive")
                {
                    if !a.starts_with("-fPIC") {
                        out.push(a.to_string());
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn load_compile_db(root: &Path) -> Vec<(PathBuf, Vec<String>)> {
    let mut entries = vec![];
    for rel in ["compile_commands.json", "build/compile_commands.json", "out/compile_commands.json"] {
        let p = root.join(rel);
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        let Ok(v) = jsonparse::parse(&text) else { continue };
        let Some(arr) = v.as_arr() else { continue };
        for e in arr {
            let dir = PathBuf::from(e.get("directory").and_then(Value::as_str).unwrap_or(""));
            let dir = if dir.as_os_str().is_empty() { root.to_path_buf() } else { dir };
            let Some(file) = e.get("file").and_then(Value::as_str) else { continue };
            let args: Vec<String> = match e.get("arguments").and_then(Value::as_arr) {
                Some(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
                None => split_command(e.get("command").and_then(Value::as_str).unwrap_or("")),
            };
            if args.is_empty() {
                continue;
            }
            let fpath = if Path::new(file).is_absolute() { PathBuf::from(file) } else { dir.join(file) };
            let key = fpath.canonicalize().unwrap_or(fpath);
            entries.push((key, keep_flags(&args[1..], &dir)));
        }
        break; // first database wins
    }
    entries
}

struct Flags {
    base: Vec<String>,
    per_file: HashMap<PathBuf, Vec<String>>,
    union: Vec<String>,
}

const HEADER_EXTS: &[&str] = &["h", "hh", "hpp", "hxx", "h++", "inl", "ipp", "tpp"];

impl Flags {
    fn build(lib: &Lib, root: &Path, files: &[(PathBuf, String)]) -> Flags {
        let mut base: Vec<String> = vec!["-x".into(), "c++".into(), "-std=gnu++20".into(), "-w".into(), "-ferror-limit=0".into()];
        if let Some(rd) = &lib.resource_dir {
            base.push("-resource-dir".into());
            base.push(rd.clone());
        }
        // Make `#include "dir/x.h"` work no matter where the include root is.
        let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
        dirs.insert(root.to_path_buf());
        for (p, _) in files {
            let is_header = p.extension().and_then(|e| e.to_str()).map_or(false, |e| HEADER_EXTS.contains(&e.to_ascii_lowercase().as_str()));
            if let Some(d) = p.parent() {
                if is_header || d == root {
                    dirs.insert(d.to_path_buf());
                    if let Some(pp) = d.parent() {
                        if pp.starts_with(root) {
                            dirs.insert(pp.to_path_buf());
                        }
                    }
                }
            }
        }
        for d in dirs.into_iter().take(300) {
            base.push(format!("-I{}", d.display()));
        }

        let db = load_compile_db(root);
        let mut union: Vec<String> = vec![];
        let mut seen_std = false;
        for (_, fl) in &db {
            for f in fl {
                if f.starts_with("-std=") {
                    if seen_std {
                        continue;
                    }
                    seen_std = true;
                }
                if !union.contains(f) {
                    union.push(f.clone());
                }
            }
        }
        Flags { base, per_file: db.into_iter().collect(), union }
    }

    fn for_file(&self, path: &Path) -> Vec<CString> {
        let key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let extra = self.per_file.get(&key).unwrap_or(&self.union);
        self.base
            .iter()
            .chain(extra.iter())
            .filter_map(|s| CString::new(s.as_str()).ok())
            .collect()
    }
}

// ───────────────────────── AST → model ─────────────────────────

struct Ctx<'a> {
    lib: &'a Lib,
    file: &'a str,
    out: Vec<Class>,
}

extern "C" fn top_visitor(c: CXCursor, _parent: CXCursor, data: *mut c_void) -> c_int {
    // SAFETY: `data` is the `&mut Ctx` passed to clang_visitChildren below and
    // outlives the (synchronous) visit.
    let ctx = unsafe { &mut *(data as *mut Ctx) };
    ctx.decl(c, data);
    VISIT_CONTINUE
}

impl<'a> Ctx<'a> {
    fn decl(&mut self, c: CXCursor, data: *mut c_void) {
        let lib = self.lib;
        match lib.kind(c) {
            K_NAMESPACE | K_LINKAGE => {
                // Only descend into scopes written in this file (skips std and friends).
                if lib.is_main(c) {
                    unsafe { (lib.f.visit)(c, top_visitor, data) };
                }
            }
            K_STRUCT | K_UNION | K_CLASS | K_ENUM | K_CLASS_TEMPLATE => self.record(c),
            _ => {}
        }
    }

    fn record(&mut self, c: CXCursor) {
        let lib = self.lib;
        if !lib.is_main(c) || unsafe { (lib.f.is_def)(c) } == 0 {
            return;
        }
        let name = lib.name(c);
        if name.is_empty() || name.starts_with('(') {
            return; // anonymous
        }
        let raw_kind = lib.kind(c);
        let kind = match raw_kind {
            K_STRUCT => Kind::Struct,
            K_UNION => Kind::Union,
            K_ENUM => Kind::Enum,
            K_CLASS_TEMPLATE => match unsafe { (lib.f.tmpl_kind)(c) } {
                K_STRUCT => Kind::Struct,
                K_UNION => Kind::Union,
                _ => Kind::Class,
            },
            _ => Kind::Class,
        };

        // Walk semantic parents to build the qualified name.
        let mut chain: Vec<(c_int, String)> = vec![];
        let mut p = unsafe { (lib.f.sem_parent)(c) };
        for _ in 0..64 {
            let k = lib.kind(p);
            if k == K_TU || !(1..70).contains(&k) {
                break;
            }
            let n = lib.name(p);
            if !n.is_empty() && !n.starts_with('(') {
                chain.push((k, n));
            }
            p = unsafe { (lib.f.sem_parent)(p) };
        }
        chain.reverse();
        let ns: Vec<&str> = chain.iter().filter(|(k, _)| *k == K_NAMESPACE).map(|(_, n)| n.as_str()).collect();
        let outer: Vec<&str> = chain.iter().filter(|(k, _)| *k != K_NAMESPACE).map(|(_, n)| n.as_str()).collect();
        let mut q: Vec<&str> = chain.iter().map(|(_, n)| n.as_str()).collect();
        q.push(&name);

        let mut cls = Class::new(&name, &q.join("::"), kind);
        cls.namespace = ns.join("::");
        if !outer.is_empty() {
            cls.parent = Some(chain.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join("::"));
        }
        cls.file = self.file.to_string();
        cls.line = lib.line(c);

        let mut m = Members {
            lib,
            cls: &mut cls,
            nested: vec![],
            default_vis: if kind == Kind::Class { Visibility::Private } else { Visibility::Public },
        };
        unsafe { (lib.f.visit)(c, member_visitor, &mut m as *mut Members as *mut c_void) };
        let nested = std::mem::take(&mut m.nested);
        self.out.push(cls);
        for n in nested {
            self.record(n);
        }
    }
}

struct Members<'a> {
    lib: &'a Lib,
    cls: &'a mut Class,
    nested: Vec<CXCursor>,
    default_vis: Visibility,
}

extern "C" fn member_visitor(c: CXCursor, _parent: CXCursor, data: *mut c_void) -> c_int {
    // SAFETY: see top_visitor.
    let m = unsafe { &mut *(data as *mut Members) };
    let lib = m.lib;
    let dv = m.default_vis;
    match lib.kind(c) {
        K_BASE_SPEC => {
            let full = lib.type_str(unsafe { (lib.f.cursor_type)(c) });
            let mut name = full.split('<').next().unwrap_or("").trim().to_string();
            for p in ["class ", "struct ", "union "] {
                if let Some(r) = name.strip_prefix(p) {
                    name = r.to_string();
                }
            }
            if !name.is_empty() {
                m.cls.bases.push(Base {
                    name,
                    vis: lib.vis(c, if m.cls.kind == Kind::Class { Visibility::Private } else { Visibility::Public }),
                    is_virtual: unsafe { (lib.f.virt_base)(c) } != 0,
                    realization: false,
                });
            }
        }
        K_FIELD | K_VAR => {
            let name = lib.name(c);
            if !name.is_empty() {
                m.cls.fields.push(Field {
                    vis: lib.vis(c, dv),
                    name,
                    ty: lib.type_str(unsafe { (lib.f.cursor_type)(c) }),
                    is_static: lib.kind(c) == K_VAR,
                    owned: false,
                });
            }
        }
        K_METHOD | K_CTOR | K_DTOR | K_CONV | K_FUNC_TEMPLATE => method(m, c),
        K_STRUCT | K_UNION | K_CLASS | K_ENUM | K_CLASS_TEMPLATE => m.nested.push(c),
        K_ENUM_CONST => m.cls.enumerators.push(lib.name(c)),
        K_TPARAM_TYPE | K_TPARAM_NONTYPE | K_TPARAM_TEMPLATE => {
            let n = lib.name(c);
            if !n.is_empty() {
                m.cls.template_params.push(n);
            }
        }
        _ => {}
    }
    VISIT_CONTINUE
}

extern "C" fn parm_visitor(c: CXCursor, _parent: CXCursor, data: *mut c_void) -> c_int {
    let (lib, out) = unsafe { &mut *(data as *mut (&Lib, Vec<Param>)) };
    if lib.kind(c) == K_PARM {
        out.push(Param { ty: lib.type_str(unsafe { (lib.f.cursor_type)(c) }), name: lib.name(c) });
    }
    VISIT_CONTINUE
}

fn method(m: &mut Members, c: CXCursor) {
    let lib = m.lib;
    if let Some(del) = lib.m_deleted {
        if unsafe { del(c) } != 0 {
            return;
        }
    }
    let k = lib.kind(c);
    let name = lib.name(c);
    let (is_ctor, is_dtor) = (k == K_CTOR, k == K_DTOR);
    let ret = if is_ctor || is_dtor { String::new() } else { lib.type_str(unsafe { (lib.f.result_type)(c) }) };

    let n = unsafe { (lib.f.num_args)(c) };
    let params = if n >= 0 {
        (0..n as c_uint)
            .map(|i| {
                let a = unsafe { (lib.f.get_arg)(c, i) };
                Param { ty: lib.type_str(unsafe { (lib.f.cursor_type)(a) }), name: lib.name(a) }
            })
            .collect()
    } else {
        // function templates: read ParmDecl children instead
        let mut acc: (&Lib, Vec<Param>) = (lib, vec![]);
        unsafe { (lib.f.visit)(c, parm_visitor, &mut acc as *mut (&Lib, Vec<Param>) as *mut c_void) };
        acc.1
    };
    let is_method_kind = k != K_FUNC_TEMPLATE;
    let flag = |f: unsafe extern "C" fn(CXCursor) -> c_uint| is_method_kind && unsafe { f(c) } != 0;
    let is_pure = flag(lib.f.m_pure);
    m.cls.methods.push(Method {
        vis: lib.vis(c, m.default_vis),
        name,
        ret,
        params,
        is_static: flag(lib.f.m_static),
        is_virtual: flag(lib.f.m_virtual) || is_pure,
        is_pure,
        is_const: flag(lib.f.m_const),
        is_ctor,
        is_dtor,
    });
}

// ───────────────────────── driver ─────────────────────────

pub struct ClangOutput {
    /// One entry per input file; `None` means libclang could not parse it.
    pub per_file: Vec<Option<Vec<Class>>>,
    pub warnings: Vec<String>,
}

struct OneParse {
    classes: Vec<Class>,
    errors: usize,
    sample: Option<String>,
}

fn parse_one(lib: &Lib, index: *mut c_void, path: &Path, rel: &str, args: &[CString]) -> Option<OneParse> {
    let src = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    let argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
    unsafe {
        let tu = (lib.f.parse_tu)(
            index,
            src.as_ptr(),
            argv.as_ptr(),
            argv.len() as c_int,
            std::ptr::null_mut(),
            0,
            TU_INCOMPLETE | TU_SKIP_FUNCTION_BODIES | TU_KEEP_GOING,
        );
        if tu.is_null() {
            return None;
        }
        let (mut errors, mut sample) = (0usize, None);
        for i in 0..(lib.f.num_diag)(tu).min(200) {
            let d = (lib.f.get_diag)(tu, i);
            if (lib.f.diag_sev)(d) >= 3 {
                errors += 1;
                if sample.is_none() {
                    sample = Some(lib.string((lib.f.diag_spelling)(d)));
                }
            }
            (lib.f.dispose_diag)(d);
        }
        let mut ctx = Ctx { lib, file: rel, out: vec![] };
        (lib.f.visit)((lib.f.tu_cursor)(tu), top_visitor, &mut ctx as *mut Ctx as *mut c_void);
        (lib.f.dispose_tu)(tu);
        Some(OneParse { classes: ctx.out, errors, sample })
    }
}

/// Parse `files` (absolute path, root-relative name) with libclang on a small
/// thread pool.
pub fn parse_files(lib: &Lib, root: &Path, files: &[(PathBuf, String)]) -> ClangOutput {
    let flags = Flags::build(lib, root, files);
    let n = files.len();
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<Vec<Class>>>> = Mutex::new(vec![None; n]);
    let with_errors = AtomicUsize::new(0);
    let sample: Mutex<Option<String>> = Mutex::new(None);
    let workers = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(2).clamp(1, 8).min(n.max(1));

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let index = unsafe { (lib.f.create_index)(0, 0) };
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    let (path, rel) = &files[i];
                    if let Some(r) = parse_one(lib, index, path, rel, &flags.for_file(path)) {
                        if r.errors > 0 {
                            with_errors.fetch_add(1, Ordering::Relaxed);
                            let mut g = sample.lock().unwrap();
                            if g.is_none() {
                                *g = r.sample.map(|m| format!("{rel}: {m}"));
                            }
                        }
                        results.lock().unwrap()[i] = Some(r.classes);
                    }
                }
                unsafe { (lib.f.dispose_index)(index) };
            });
        }
    });

    let mut warnings = vec![];
    let e = with_errors.load(Ordering::Relaxed);
    if e > 0 {
        warnings.push(format!(
            "clang reported errors in {e} file(s) (usually missing include paths); types may be approximate. Provide a compile_commands.json for best results. First error: {}",
            sample.lock().unwrap().clone().unwrap_or_default()
        ));
    }
    ClangOutput { per_file: results.into_inner().unwrap(), warnings }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidies_clang_type_spelling() {
        assert_eq!(tidy_type("const gfx::Style &"), "const gfx::Style&");
        assert_eq!(tidy_type("std::vector<gfx::Shape *>"), "std::vector<gfx::Shape*>");
        assert_eq!(tidy_type("std::map<int, Foo *> *"), "std::map<int, Foo*>*");
        assert_eq!(tidy_type("Foo &&"), "Foo&&");
    }

    #[test]
    fn flags_are_filtered_and_absolutised() {
        let a: Vec<String> = ["-I", "inc", "-Ilib", "-DX=1", "-D", "Y", "-std=c++17", "-O2", "-isystem/usr/foo", "-o", "a.o"]
            .iter().map(|s| s.to_string()).collect();
        let f = keep_flags(&a, Path::new("/proj/build"));
        assert_eq!(f, ["-I/proj/build/inc", "-I/proj/build/lib", "-DX=1", "-DY", "-std=c++17", "-isystem/usr/foo"]);
    }

    #[test]
    fn splits_shell_commands() {
        // shell semantics: quotes group words and are removed
        assert_eq!(split_command(r#"c++ -DNAME="a b" -I"my dir" 'x y' z"#), ["c++", "-DNAME=a b", "-Imy dir", "x y", "z"]);
        // backslash-escaped quotes (as found in compile_commands.json) stay literal
        assert_eq!(split_command(r#"cc -DV=\"1.0\" -c a.cpp"#), ["cc", "-DV=\"1.0\"", "-c", "a.cpp"]);
    }
}
