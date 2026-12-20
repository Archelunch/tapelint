# tapelint (Python binary distribution)

This package distributes the native `tapelint` Rust binary as a Python wheel via `maturin` (`bindings = "bin"`), with zero Python runtime dependencies.

## Build wheel from source

Run from the repository root with Rust installed.

```bash
pip install maturin
cd bindings/python && maturin build --release
```

See the root [README.md](https://github.com/Archelunch/tapelint#readme) for rule documentation, CLI options, live probes, and MCP setup.
