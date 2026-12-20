# Build and test

Use Rust 1.93 or newer. Run the commands from the repository root. The build checks use Python 3.11 or newer and Node.js 24.

```sh
python3 scripts/check-versions.py
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo package --locked --workspace
cargo build --locked --release --bin tapelint
export PATH="$PWD/target/release:$PATH"
```

The probe tests bind to loopback and use synthetic replies. No provider key is needed.

## Installation

- **Cargo** — Run `cargo install --locked --path crates/tapelint-cli`. The `tapelint` package in `bindings/cargo` installs the same command via the shared CLI entry point. Test the alias separately with `cargo install --path bindings/cargo --root target/alias`.
- **Homebrew** — The [formula](../Formula/tapelint.rb) builds from the default branch. To test in a local tap, run `brew tap-new --no-git local/tapelint`, copy the formula into its `Formula` directory, then run `brew install --HEAD local/tapelint/tapelint` followed by `brew test local/tapelint/tapelint`. If Homebrew requires trust, review the formula and use `brew trust --formula local/tapelint/tapelint` before installing.
- **Python** — Follow the [wheel instructions](../bindings/python/README.md). The Linux matrix builds both glibc and musl wheels for x86-64 and ARM64.
- **npm** — Run `npm test --prefix bindings/npm`. The [wrapper](../bindings/npm/README.md) resolves the optional package for the host platform. To stage an example on Apple Silicon, run `node scripts/pack-npm.cjs darwin-arm64 target/release/tapelint dist` and `npm pack ./bindings/npm --pack-destination dist`.

## Editor checks

Run `npm ci --ignore-scripts` in `bindings/vscode`, then `npx --yes @vscode/vsce@4.1.1 package`. Choose **Extensions → Install from VSIX** in either VS Code or Cursor.

To exercise a diagnostic and edit through an editor, run the following from the repository root. Set `editor` to the editor executable. The tests leave the file on disk unchanged.

```sh
workdir=$(mktemp -d)
cp examples/average.json "$workdir/average.json"
export TAPELINT_TEST_FILE="$workdir/average.json"
nvim --clean --headless "$TAPELINT_TEST_FILE" -c 'luafile tests/editors/neovim.lua'
"$editor" --user-data-dir="$workdir/profile" --extensions-dir="$workdir/extensions" \
  --disable-extensions --extensionDevelopmentPath="$PWD/bindings/vscode" \
  --extensionTestsPath="$PWD/tests/editors/vscode.js"
```

## Distribution checks

A manual run of [Release](../.github/workflows/release.yml) builds the archives, wheels, npm packages and VSIX without publishing. Creating a matching version tag triggers the GitHub release after those builds pass. Registry jobs additionally require their respective `ENABLE_PYPI_PUBLISH`, `ENABLE_NPM_PUBLISH` or `ENABLE_CRATES_PUBLISH` variable set to `true`. Configure PyPI trusted publishing, npm publishing credentials and a crates.io token for the registries in use.
