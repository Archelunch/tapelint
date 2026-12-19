# tapelint (Python binary distribution)

This package distributes the native `tapelint` Rust binary as a Python wheel via `maturin` (`bindings = "bin"`), with zero Python runtime dependencies.

## Install

```bash
pip install tapelint
# or run without installing
uvx tapelint check .
```

## Build wheel from source

Requires Rust (`cargo`) and `maturin`:

```bash
pip install maturin
cd bindings/python && maturin build --release
```

See the root [README.md](https://github.com/Archelunch/tapelint#readme) for rule documentation, CLI options, live probes, and MCP setup.
