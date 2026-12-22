# Install, build and test

## Install a release

| Environment | Install | Verify |
| --- | --- | --- |
| Python 3.9+ in a virtual environment | `python -m pip install tapelint` | `tapelint audit --demo` |
| Rust 1.93+ CLI | `cargo install tapelint --locked` | `tapelint --version` |
| Rust application | `cargo add tapelint-eval` | [Run the library example](../crates/tapelint-eval/README.md) |
| Node.js 18+ | [Build from source](#nodejs-from-source) while the npm release is pending | `npx tapelint audit --demo` |
| Standalone CLI | [Download an archive](https://github.com/Archelunch/tapelint/releases/latest), extract the executable and add its directory to PATH | `tapelint --version` |

The standalone CLI and Node builds target macOS and glibc Linux on x86-64 and ARM64, and Windows on x86-64. The Python wheels also cover musl Linux on both architectures. Match `aarch64` to ARM64 and `x86_64` to x64. Compare the archive's SHA-256 digest with `SHA256SUMS.txt` from the same release.

## Build from source

Use Rust 1.93 or newer. Run the commands from the repository root. The build checks use Python 3.11 or newer and Node.js 24.

```sh
python3 scripts/check-versions.py
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo package --locked --workspace --exclude tapelint-native
cargo build --locked --release --bin tapelint
export PATH="$PWD/target/release:$PATH"
```

The probe tests bind to loopback and use synthetic replies. No provider key is needed.

## Local installation

- **Cargo** — Run `cargo install --locked --path crates/tapelint-cli`. The `tapelint` package in `bindings/cargo` installs the same command via the shared CLI entry point. Test the alias separately with `cargo install --path bindings/cargo --root target/alias`.
- **Homebrew** — The [formula](../Formula/tapelint.rb) builds from the default branch. To test in a local tap, run `brew tap-new --no-git local/tapelint`, copy the formula into its `Formula` directory, then run `brew install --HEAD local/tapelint/tapelint` followed by `brew test local/tapelint/tapelint`. If Homebrew requires trust, review the formula and use `brew trust --formula local/tapelint/tapelint` before installing.
- **Python** — Follow the [wheel instructions](../bindings/python/README.md). The Linux matrix builds both glibc and musl wheels for x86-64 and ARM64.

### Node.js from source

Build the CLI and native library on the machine that will run them. From the repository root on macOS or glibc Linux, run the following in a POSIX shell.

```sh
cargo build --locked --release --bin tapelint
cargo build --locked --release -p tapelint-native --features node
case "$(node -p process.platform)" in
  darwin) cp target/release/lib_native.dylib target/release/tapelint.node ;;
  linux)  cp target/release/lib_native.so target/release/tapelint.node ;;
esac
platform=$(node -p 'process.platform + "-" + process.arch')
node scripts/pack-npm.cjs "$platform" target/release/tapelint dist
npm pack ./bindings/npm --pack-destination dist
```

On Windows x64, run the same Cargo commands in PowerShell, then use these commands.

```powershell
Copy-Item target/release/_native.dll target/release/tapelint.node
node scripts/pack-npm.cjs win32-x64 target/release/tapelint.exe dist
npm pack ./bindings/npm --pack-destination dist
```

In your Node project, install **both** tarballs from `dist`. For example, for an Apple Silicon build of 0.2.0, replace the paths below with the paths to your files.

```sh
npm install /path/to/tapelint-0.2.0.tgz /path/to/tapelint-darwin-arm64-0.2.0.tgz
npx tapelint audit --demo
```

The demo should report eight valid replies and seven correct answers. The [Node package](../bindings/npm/README.md) includes TypeScript declarations. When installing from the registry, keep optional dependencies enabled so npm can select the matching native build.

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

The release checks run the Rust tests and package the publishable workspace crates. They install the Python and Node artifacts on each target and compare native replay and comparison results with the installed CLI. A manual run of [Release](../.github/workflows/release.yml) builds the archives, wheels, npm packages and VSIX without publishing. On `main`, the `pypi-config` and `crates-config` jobs also report which registries are enabled. They check for a Cargo token when required. They cannot verify registry permissions.

Pushing a new matching version tag creates a GitHub release after the checks and builds pass. Enable each registry separately by setting its variable to `true`.

| Registry | Variable | Variable scope | Publishing credentials |
| --- | --- | --- | --- |
| PyPI | `ENABLE_PYPI_PUBLISH` | `pypi` environment | Trusted publisher for `Archelunch/tapelint`, workflow `release.yml`, environment `pypi` |
| crates.io | `ENABLE_CRATES_PUBLISH` | `crates` environment | `CARGO_REGISTRY_TOKEN` in `crates` with permission to publish all six crates |
| npm | `ENABLE_NPM_PUBLISH` | Repository | Trusted publishing for all six packages in the `npm` environment |

## Native development

For Rust, depend on the local `crates/tapelint-eval` path. For Python, install the wheel built in `bindings/python`. For Node, build the extension separately from the CLI. On macOS use the following commands.

```sh
cargo build --locked --bin tapelint
cargo build --locked -p tapelint-native --features node
cp target/debug/lib_native.dylib bindings/npm/tapelint.node
cargo build --locked -p tapelint-native --features python
cp target/debug/lib_native.dylib bindings/python/tapelint/_native.so
python3 tests/parity.py --offline
```

On Linux the shared library is `lib_native.so`. On Windows copy `_native.dll` to `tapelint.node` or `_native.pyd`. For platform npm packages, stage `tapelint.node` alongside the native executable before packing. Build wheels from a clean tree without development extensions. The parity test uses a recent Node with TypeScript stripping. The optional framework test, `python tests/trace_roundtrip.py --offline`, needs the debug CLI, an installed Tapelint wheel or `PYTHONPATH=bindings/python`, PydanticAI with the OpenAI provider, DSPy, `@ax-llm/ax` and a loopback port. See [the framework walkthrough](first-run.md).

### npm publishing

Keep `ENABLE_NPM_PUBLISH` unset for rehearsals and the first manual upload. Check `npm whoami`, two-factor authentication and permission to publish under `@tapelint`. Verify all five platform packages on their matching hosts. For an approved first release, publish the five public platform tarballs first and the unscoped wrapper last. [Staging a new name](https://docs.npmjs.com/staged-publishing/) can create a public placeholder.

For later releases set up [trusted publishing](https://docs.npmjs.com/trusted-publishers/) on each of the six packages. Select GitHub Actions, owner `Archelunch`, repository `tapelint`, workflow `release.yml`, environment `npm` and direct publishing. Configure it close to the first automated release so the connection can be validated within the required window. The job uses OIDC on a GitHub-hosted runner with Node 24 and npm 11.5.1 or newer. Enable the repository variable only when all six packages are ready. Never reuse a published version.
