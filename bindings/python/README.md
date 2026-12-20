# Tapelint for Python

The same LLM can return JSON fields in different orders on different providers. Tapelint checks dependencies in Pydantic models, dataclasses, TypedDicts and DSPy signatures without importing your application. Use [endpoint probes](https://github.com/Archelunch/tapelint#endpoint-probes) to compare providers.

The wheel installs a command-line tool. Run `tapelint check path/to/schemas.py` to see the rule and source line for each finding.

## Build wheel from source

Run from the repository root with Rust installed.

```bash
pip install maturin
cd bindings/python && maturin build --release
```

See the root [README.md](https://github.com/Archelunch/tapelint#readme) for rule documentation, CLI options, live probes, and MCP setup.
