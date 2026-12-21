"""Check package metadata and the optional release tag before building."""
import json
import sys
import tomllib
from pathlib import Path


def load(path):
    return tomllib.loads(Path(path).read_text())


workspace = load("Cargo.toml")["workspace"]
version = workspace["package"]["version"]
alias = load("bindings/cargo/Cargo.toml")
npm = json.loads(Path("bindings/npm/package.json").read_text())
editor = json.loads(Path("bindings/vscode/package.json").read_text())
versions = {
    npm["version"], *npm["optionalDependencies"].values(), editor["version"],
    *(dep["version"] for name, dep in workspace["dependencies"].items() if name.startswith("tapelint-")),
    load("bindings/python/pyproject.toml")["project"]["version"],
    alias["package"]["version"],
    alias["dependencies"]["tapelint-cli"]["version"].removeprefix("="),
}
if versions != {version}:
    sys.exit(f"Expected {version} across all bindings, found {sorted(versions)}")
if sys.argv[1:] and sys.argv[1:] != [f"v{version}"]:
    sys.exit(f"Expected tag v{version}")
print(version)
