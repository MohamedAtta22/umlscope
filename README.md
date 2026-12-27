# UMLScope

UML class diagrams from C++, Java and Python source code, from one command. No server, no configuration.

## Install

You need a recent [Rust toolchain](https://rustup.rs). From a clone of this repository:

    cargo install --path .

## Use

    umlscope path/to/project                      # writes umlscope.html
    umlscope path/to/project --png diagram.png
    umlscope path/to/project --mermaid diagram.mmd
    umlscope path/to/project --focus Order --depth 2

| Option | Result |
|---|---|
| `--html FILE` | Interactive diagram in one file, opens in any browser |
| `--png FILE`, `--svg FILE` | Image |
| `--mermaid FILE` | Mermaid `classDiagram`, which GitHub renders in Markdown |
| `--json FILE` | The parsed model |
| `--focus NAME` | Only that class or package and its neighbors |
| `--depth N` | How many relations away `--focus` reaches (default 1) |
| `--no-deps` | Hide relations that come only from parameter and return types |

## Review design changes

    umlscope diff path/to/old path/to/new

Prints a Markdown report of added, removed and changed classes and relations, with a Mermaid diagram of the affected classes. To post it on pull requests, copy `.github/workflows/design-diff.yml`.

## Limitations

The parsers read source text and do not compile it, so treat the diagram as a guide.

- C++: the preprocessor is not run, so code inside `#if` blocks is included even when disabled. Type aliases are not followed, and some C++20 syntax (such as `requires` clauses on methods) is missed.
- Python: tuple assignments such as `self.a, self.b = ...` are missed.
- Types are matched by name, so two classes with the same name can be confused.
- Large projects make large diagrams. Use `--focus`.

## Development

    cargo test

After an intended change to parser output, update the snapshots and review the diff:

    UPDATE_GOLDEN=1 cargo test --test golden
