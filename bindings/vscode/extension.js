"use strict";

const { workspace } = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");
const { activationEvents } = require("./package.json");

let client;

exports.activate = async () => {
  const command = workspace.getConfiguration("tapelint").get("path");
  const languages = activationEvents.map((event) => event.split(":")[1]);
  const documentSelector = languages.flatMap((language) =>
    ["file", "untitled"].map((scheme) => ({ language, scheme }))
  );
  client = new LanguageClient(
    "tapelint",
    "Tapelint",
    { command, args: ["lsp"] },
    { documentSelector }
  );
  await client.start();
};

exports.deactivate = () => client?.stop();
