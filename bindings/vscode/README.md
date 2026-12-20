# Tapelint for VS Code and Cursor

Install the [Tapelint CLI](https://github.com/Archelunch/tapelint#try-it-on-a-copy) and make the executable available on your PATH. Alternatively, set `tapelint.path` in user settings to its absolute path and reload the window.

Open a JSON, Python, TypeScript or JavaScript file in a trusted workspace. Review diagnostics in **Problems**. Use **Quick Fix** on a field ordering diagnostic to preview the document-wide edit. The **Fix All** action uses the same field ordering rules.

The extension starts `tapelint lsp` locally. It does not run endpoint probes.
