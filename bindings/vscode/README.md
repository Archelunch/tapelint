# Tapelint for VS Code and Cursor

Install the [Tapelint CLI](https://github.com/Archelunch/tapelint#quick-start) and make the executable available on your PATH. Alternatively, set `tapelint.path` in user settings to its absolute path and reload the window.

Open a JSON, Python, TypeScript or JavaScript file in a trusted workspace. Review diagnostics in **Problems**. Use **Quick Fix** on a field ordering diagnostic to preview one declaration. Use **Fix All** for the document. If multiple JSON edits cannot be isolated, only Fix All is offered.

The extension starts `tapelint lsp` locally. It does not run endpoint probes.

Open a file ending in `.tapelint.jsonl` for offline line diagnostics on saved attempts. The server never edits replies or calls a model. Large studies are best reviewed with the CLI.
