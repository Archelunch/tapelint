"use strict";

const assert = require("node:assert/strict");
const vscode = require("vscode");

async function waitFor(predicate, message) {
  for (let i = 0; i < 300; i++) {
    if (predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert.fail(message);
}

exports.run = async () => {
  const uri = vscode.Uri.file(process.env.TAPELINT_TEST_FILE);
  const document = await vscode.workspace.openTextDocument(uri);
  await vscode.window.showTextDocument(document);
  await vscode.extensions.getExtension("Archelunch.tapelint").activate();
  const issues = () => vscode.languages.getDiagnostics(uri).filter((d) => d.source === "tapelint");
  await waitFor(() => issues().length > 0, "Missing Tapelint diagnostic");
  const [issue] = issues();
  assert.equal(issue.code, "TL001");
  assert.equal(issue.severity, vscode.DiagnosticSeverity.Warning);
  assert.equal(issue.range.start.line, 11);
  const actions = await vscode.commands.executeCommand(
    "vscode.executeCodeActionProvider", uri, issue.range, "quickfix"
  );
  const action = actions.find((a) => a.title.includes("Reorder fields in this declaration"));
  assert.ok(action?.edit, "Missing Tapelint edit");
  assert.ok(await vscode.workspace.applyEdit(action.edit));
  await waitFor(() => !issues().length, "Stale diagnostics after edit");
  assert.ok(document.isDirty);
  const props = JSON.parse(document.getText()).properties.steps.items.properties;
  assert.deepEqual(Object.keys(props), ["lhs", "op", "rhs", "result"]);
  if (process.env.TAPELINT_TEST_REPLAY) {
    const replay = vscode.Uri.file(process.env.TAPELINT_TEST_REPLAY);
    await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(replay));
    await waitFor(() => vscode.languages.getDiagnostics(replay).some(
      d => d.source === "tapelint" && d.message.includes("/steps/0/delta")
    ), "Missing saved-reply diagnostic");
  }
  console.log("Tapelint editor check passed", vscode.env.appName, vscode.version);
};
