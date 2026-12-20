# UMLScope

| Version | UI | Where | Needs |
|---|---|---|---|
| **v1** (this crate, `1.0.0`) | web UI in a browser tab, an app window, or a webview window (`desktop/`) | `src/`, `assets/` | nothing: zero crates, builds offline |
| **v2** (`native/`, `2.1.0`) | fully native desktop UI built with [egui](https://github.com/emilk/egui) | `native/` → `umlscope2` | crates.io (eframe), a GPU/OpenGL driver |

Both share the same core: parsers, analysis, layout, SVG export. v2 adds nothing to the parsing, only a
different front end. v1 stays the dependency-free default.

Point it at a directory of **C++, Java or Python** source (mixed trees work) and get a UML class diagram: a CLI for scripting
and a UI with a **floating, draggable, resizable diagram panel** you can zoom and pan.
Written in Rust with **zero crate dependencies** (builds offline into one binary).

```sh
cargo build --release
./target/release/umlscope path/to/project            # opens the UI in its own app window
./target/release/umlscope path/to/project --browser  # ...or in a normal browser tab
./target/release/umlscope path/to/project --svg uml.svg
./target/release/umlscope path/to/project --json -   # model as JSON on stdout
```

## The UI

`umlscope` starts a tiny server on `127.0.0.1:7878` (next free port if busy) and opens the UI.
The diagram lives in a floating panel inside the workspace:

| Action | How |
|---|---|
| Pan | drag the canvas (or arrow keys) |
| Zoom | mouse wheel / pinch / `+` `-`, `Fit`, `1:1` (`0`, `1`) |
| Move / resize the panel | drag its header / any edge or corner; double-click header or ▢ to maximize; ▁ to collapse |
| Select a class | click it (neighbours stay lit, the rest dims; the inspector lists members and relations) |
| Focus a class | double-click it, or click it in the class list |
| Search | `/`, type, `Enter` |
| Filter relations | chips above the canvas (inheritance, realization, composition, aggregation, association, dependency, nested) |
| Minimap | bottom-right, click/drag to navigate (`M` toggles) |
| Export | `SVG ⤓` / `PNG ⤓` |
| Pick a folder | **Browse…** dialog (browsers can't hand over real paths, so the server lists folders) |

Panel geometry, theme, parser choice and hidden relation kinds are remembered. Works on phones
(the panel fills the screen, the class list becomes a drawer).

## v2: native desktop UI (`umlscope2`)

```sh
cargo build --release --manifest-path native/Cargo.toml     # needs crates.io
./native/target/release/umlscope2 path/to/project
```

No server, no port, no browser: a real window drawn with egui, with a fixed docked layout (nothing floats):
class list (left) · diagram canvas (centre, fills the space) · **Class details / Legend tabs** (right) ·
status bar. The **Legend** tab explains every arrow, relationship, `+ # - ~` visibility sign, italic/underlined
member and dashed box, with small drawn samples.

Features: wheel zoom around the pointer, drag to pan, `Fit`/`1:1`, minimap (click or drag it), relation filter
chips, click to select (neighbours stay lit), double-click to focus, tooltips, class search (`Ctrl+F`), details
with clickable relationships, dark/light mode, **Export SVG** (whole diagram) and **Export PNG** (asks: current view, or the full diagram stitched from tiles at 100% zoom with all text readable),
folder drop, native folder picker. Far away (low zoom) classes show tinted bodies and member bars instead of text.
Keys: `0` fit, `1` actual size, `+`/`-` zoom, `M` minimap, `Esc` deselect, `Ctrl+O` browse.

Touchpad: tick **Touchpad** in the toolbar so two-finger scroll pans and `Ctrl`+scroll zooms. Touchscreen pinch
works through egui; touchpad pinch gestures are only delivered by the windowing layer on some platforms and
probably not on Linux/X11 - use `Ctrl`+scroll or `+`/`-` there.

How it is built: everything except widget layout lives in the core crate and is unit-tested without a GUI:
`scene` (what to draw: level of detail, culling, dimming, markers), `session` (scan thread, selection,
filters, search, inspector data), `view` (zoom/pan/minimap/hit-testing), `settings` (persisted choices) and
`geometry` (edge routing shared with the SVG export). `native/src/render.rs` maps those primitives to egui
painter calls and `native/src/app.rs` lays out the widgets.

The `native/` crate targets **eframe/egui 0.31**. This revision (docked layout, legend, PNG export) could not be
compiled where it was written (no crates.io access); expect to fix small API drift on the first build. Linux build needs `libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev`.

## Desktop window (v1)

Three ways to run the same UI, from lightest to most native:

| Mode | How | Needs |
|---|---|---|
| **App window** (default) | `umlscope DIR` | a Chromium-based browser (Chrome, Edge, Chromium, Brave). Opens chromeless with its own profile (window size and settings are remembered, separate from your browser); closing the window quits the server. Set `UMLSCOPE_BROWSER` to pick a specific executable. If none is found it falls back to your default browser. |
| **Browser tab** | `umlscope DIR --browser` | any browser |
| **Native window** | `cargo build --release --manifest-path desktop/Cargo.toml` → `umlscope-desktop DIR` | WebKitGTK (Linux: `libwebkit2gtk-4.1-dev`), WKWebView (macOS), WebView2 (Windows). Needs crates.io (`wry`, `tao`), which is why it is a separate crate: the main crate stays dependency-free. |

**Browse…** uses the operating system's own folder dialog when it can (`zenity` or `kdialog` on Linux,
`osascript` on macOS, PowerShell on Windows) and falls back to the in-page folder browser.
In app/native mode the server requires a random per-launch token (sent once in the URL, then kept in an
`HttpOnly; SameSite=Strict` cookie), so other local processes and web pages can't drive it.
`--no-open` starts only the server, without a token, for scripts and tests.

The native-window crate (`desktop/`) was written against the wry 0.57 / tao 0.35 docs but **has not been
compiled yet** (the environment it was written in has no crates.io access); `.github/workflows/ci.yml`
builds it on Linux, macOS and Windows.

## Languages

| Language | Parser | Notes |
|---|---|---|
| C++ (`.h .hpp .cc .cpp …`) | built-in, or libclang | see *Parsers* below |
| Java (`.java`) | built-in | packages, classes, interfaces, enums, records, `@interface`, generics, nested types; `extends` → inheritance, `implements` → realization |
| Python (`.py`) | built-in | classes (nested too), bases, `ABC`/`Protocol`/`Enum`, decorators, properties, class and `self.x` attributes, type hints; module path becomes the namespace |

Types are resolved by (qualified) name across the whole scanned tree, so a Python class can only
relate to Python classes it can see; unresolved bases show up as dashed *external* boxes.
`venv`, `site-packages`, `__pycache__`, `node_modules`, `build`, `target` … are skipped.

## Parsers

The backend choice below applies to C++ only; Java and Python always use their built-in parser.

| Backend | Needs | Strengths |
|---|---|---|
| `builtin` | nothing | instant, tolerant of broken code, no include paths required |
| `clang` | a libclang shared library | real types, templates, macros |
| `auto` (default) | – | `clang` if libclang can be loaded, otherwise `builtin` |

Select with `--backend auto|clang|builtin` or the dropdown in the UI.

libclang is loaded at runtime with `dlopen` (nothing is linked at build time). It is found via
`LIBCLANG_PATH` (file or directory), then the usual names (`libclang.so`, `libclang-18.so.1`,
`/usr/lib/llvm-*/lib/…`, Homebrew/Xcode paths). Include paths come from `compile_commands.json`
(in the project root, `build/` or `out/`) plus every header directory in the tree. If clang's
builtin headers can't be located automatically, set `UMLSCOPE_CLANG_RESOURCE_DIR`
(`clang -print-resource-dir`). Files libclang can't parse fall back to the built-in parser
for just those files, and a warning is shown.

## Relationships

Derived from the code, not guessed from names alone:

* **Inheritance** (hollow triangle); **Realization** (dashed, hollow triangle): Java `implements`; unresolved bases (e.g. `std::runtime_error`) appear as dashed *external* boxes.
* **Composition** (filled diamond): value / `unique_ptr` members. **Aggregation** (hollow diamond): pointers, `shared_ptr`, `weak_ptr`.
  Java/Python: members initialised with `new X(...)` / `X(...)` are composition, containers (`List<X>`, `list[X]`) aggregation, everything else association.
  **Association**: C++ references, and classes used only as template arguments of another user class. `*` marks containers.
* **Dependency** (dashed): appears in a method's parameters or return type but isn't held as a member.
* **Nested** (⊕): nested classes. Interfaces (all-pure-virtual, no data) are labelled `«interface»`; abstract class names are italic.

## Layout of the code

```
src/model.rs          language-neutral UML model
src/parser/mod.rs     LanguageParser trait, directory scan, backend selection
src/parser/cpp.rs     built-in C++ parser
src/parser/java.rs    built-in Java parser
src/parser/python.rs  built-in Python parser (indentation-based)
src/parser/clang.rs   libclang backend (dlopen + AST visitor + compile_commands)
src/analyze.rs        type resolution and relationship inference
src/layout.rs         layered layout (components, cycle breaking, barycentre ordering)
src/svg.rs            SVG renderer (also embedded by the UI; theme via --u-* CSS variables)
src/server.rs         std-only localhost HTTP server + JSON API (token auth, heartbeat, native picker endpoint)
src/geometry.rs       edge routing + relationship markers (shared by SVG and native UI)
src/view.rs           zoom/pan/fit, minimap, hit-testing, search (UI-independent)
src/scene.rs          drawing primitives for the native UI (LOD, culling, dimming)
src/session.rs        native UI controller (scan thread, selection, filters, inspector)
src/settings.rs       persisted native-UI settings
native/               v2 native UI crate (egui), separate Cargo package
src/desktop.rs        app-window launcher and native folder pickers (std only)
desktop/              optional native window crate (wry + tao), separate Cargo package
assets/index.html     the whole UI (no external assets)
```

## Adding another language

Implement `LanguageParser` (see `java.rs` for a brace language, `python.rs` for an indentation one)
and add it to `parser::registry()`. Fill the same model (`Kind`, `bases`, `namespace`, `parent`, `lang`);
`analyze`, layout, rendering and the UI need no changes beyond a `Lang` variant.

## Limitations (known)

* The UI is web technology (SVG + JS). The app-window mode is verified on Linux (Chrome under Xvfb); macOS and Windows
  browser detection, native folder pickers and the `desktop/` native window are untested. In the native window,
  SVG/PNG export relies on the webview's download support (saved to `~/Downloads`) and is unverified.
* Edges are straight lines clipped to box borders; in dense diagrams a line can pass behind another box.
* Java/Python parsers are structural, not compilers: no type inference, method bodies are ignored (Python only reads `self.x = …` assignments), no cross-file import resolution (names are matched by simple/qualified name).
* Built-in C++ parser: no preprocessing; types are resolved by name; out-of-class method definitions are ignored.
* libclang backend: verified on Linux x86-64 with libclang 18 only. macOS paths are untested and Windows isn't
  supported yet (`dlopen`). Parsing costs roughly 0.5 s per file (parallelised), so it's slower than `builtin`.
  Missing `#include`s degrade types to `int`; the structure survives.
* Large projects (thousands of classes) produce large SVGs; performance there hasn't been tuned.

## Tests

```sh
cargo test      # 66 tests: C++/Java/Python parsers, analysis, layout, SVG, server, JSON, libclang flags,
                # scene/session/view/geometry/settings logic of the native UI, sample project, desktop helpers (browser/picker command lines), token and header protection of the
                # server, and a builtin-vs-clang parity check (skipped without libclang)
```
