# UMLScope

Point it at a directory of **C++, Java or Python** source (mixed trees work) and get a UML class diagram:
an interactive HTML report, a PNG or SVG image, or a Mermaid diagram. One command-line program, no server
and no runtime to install.

![Interactive report with the Canvas class selected](docs/images/report.png)

## Install

You need a recent [Rust toolchain](https://rustup.rs).

```sh
cargo install --git https://github.com/MohamedAtta22/umlscope
```

Or from a clone: `cargo build --release`, which puts the program in `target/release/`.

## Use

```sh
umlscope path/to/project                         # writes umlscope.html
umlscope path/to/project --png diagram.png
umlscope path/to/project --svg diagram.svg
umlscope path/to/project --mermaid diagram.mmd
umlscope path/to/project --json -                # model as JSON on stdout
```

| Option | Result |
|---|---|
| `--html FILE` | Interactive diagram in one file, opens in any browser |
| `--png FILE`, `--svg FILE` | Image |
| `--mermaid FILE` | Mermaid `classDiagram`, which GitHub renders in Markdown (`-` = stdout) |
| `--json FILE` | The parsed model (`-` = stdout) |
| `--focus NAME` | Only that class or package and its neighbours |
| `--depth N` | How many relations away `--focus` reaches (default 1) |
| `--no-deps` | Hide relations that come only from parameter and return types |

## The interactive report

The diagram lives in a floating panel inside the page:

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

Panel geometry, theme and hidden relation kinds are remembered. On phones the panel fills the screen and the
class list becomes a drawer.

## Examples

The C++, Java and Python projects in [`examples/`](examples), scanned together:

```sh
umlscope examples --png overview.png
```

![Class diagram of the three example projects](docs/images/overview.png)

One class and its direct neighbours:

```sh
umlscope examples --focus Canvas --png focus.png
```

<img src="docs/images/focus.png" alt="Canvas and its direct neighbours" width="600">

## Review design changes

```sh
umlscope diff path/to/old path/to/new
```

This prints a Markdown report of added, removed and changed classes and relations, with a Mermaid diagram of
the affected classes. Here a `Coupon` class was added to the Java example:

<img src="docs/images/diff.png" alt="Cart now refers to the new Coupon class" width="420">

To post the report on pull requests, see [the workflow](.github/workflows/design-diff.yml).

## Languages

| Language | Notes |
|---|---|
| C++ (`.h .hpp .cc .cpp …`) | classes, structs, namespaces, templates, nested types |
| Java (`.java`) | packages, classes, interfaces, enums, records, `@interface`, generics, nested types; `extends` → inheritance, `implements` → realization |
| Python (`.py`) | classes (nested too), bases, `ABC`/`Protocol`/`Enum`, decorators, properties, class and `self.x` attributes, type hints; module path becomes the namespace |

All three use built-in parsers. Types are resolved by (qualified) name across the whole scanned tree, only
within the same language; unresolved bases show up as dashed *external* boxes.

Hidden folders, `node_modules`, `venv`, `site-packages` and `__pycache__` are always skipped. `build`, `target`,
`out`, `dist`, `vendor`, `external` and `third_party` are skipped only at the top of the scanned folder or next
to a project file (such as `pom.xml` or `Cargo.toml`), so Java packages with those names are still read.

## Relationships

Derived from the code, not guessed from names alone:

* **Inheritance** (hollow triangle); **Realization** (dashed, hollow triangle): Java `implements`; unresolved bases (e.g. `std::runtime_error`) appear as dashed *external* boxes.
* **Composition** (filled diamond): value / `unique_ptr` members. **Aggregation** (hollow diamond): pointers, `shared_ptr`, `weak_ptr`.
  Java/Python: members initialised with `new X(...)` / `X(...)` are composition, containers (`List<X>`, `list[X]`, arrays) aggregation, everything else association.
  **Association**: C++ references, and classes used only as template arguments of another user class. `*` marks containers.
* **Dependency** (dashed): appears in a method's parameters or return type but isn't held as a member.
* **Nested** (⊕): nested classes. Interfaces (all-pure-virtual, no data) are labelled `«interface»`; abstract class names are italic.

Each kind of relation between two classes is drawn as its own line.

## Layout of the code

```
src/model.rs          language-neutral UML model
src/parser/mod.rs     LanguageParser trait and directory scan
src/parser/cpp.rs     C++ parser
src/parser/java.rs    Java parser
src/parser/python.rs  Python parser (indentation-based)
src/analyze.rs        type resolution and relationship inference
src/layout.rs         layered layout (components, cycle breaking, barycentre ordering)
src/geometry.rs       edge routing and relationship markers
src/svg.rs            SVG renderer
src/png.rs            PNG export (resvg)
src/html.rs           single-file interactive report
src/mermaid.rs        Mermaid output
src/focus.rs          --focus filtering
src/diff.rs           design change report
src/json.rs           JSON output
assets/index.html     the report's viewer
```

## Adding another language

Implement `LanguageParser` (see `java.rs` for a brace language, `python.rs` for an indentation one)
and add it to `parser::registry()`. Fill the same model (`Kind`, `bases`, `namespace`, `parent`, `lang`);
analysis, layout and rendering need no changes beyond a `Lang` variant.

## Limitations (known)

* Edges are straight lines clipped to box borders; in dense diagrams a line can pass behind another box, and labels can crowd.
* The parsers are structural, not compilers: no type inference and method bodies are ignored (Python only reads `self.x = …` assignments). Names are matched by simple or qualified name, not by following imports.
* C++: the preprocessor is not run, type aliases are not followed, out-of-class method definitions are ignored, and some C++20 syntax (such as `requires` clauses on methods) is missed.
* Python: tuple assignments such as `self.a, self.b = …` are missed.
* Large projects produce very large diagrams. Use `--focus`.

## Tests

```sh
cargo test      # parsers, analysis, layout, SVG, PNG colours, focus, diff and the sample projects
```

## License

[MIT](LICENSE)
