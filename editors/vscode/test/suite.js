// What `run.js` has VS Code run, inside its extension host. No test
// framework: each check throws if it fails, and the first one that does
// fails the run.

const assert = require("assert");
const path = require("path");
const vscode = require("vscode");

const folder = () => vscode.workspace.workspaceFolders[0].uri.fsPath;
const file = (name) => vscode.Uri.file(path.join(folder(), "src", name));

/// Ask again until `ready` accepts the answer: the server answers some
/// requests only once cargo and rust-analyzer have read the project.
async function eventually(what, ask, ready, seconds = 120) {
  const end = Date.now() + seconds * 1000;
  let last;
  for (;;) {
    try {
      last = await ask();
      if (ready(last)) {
        return last;
      }
    } catch (error) {
      last = error;
    }
    if (Date.now() > end) {
      throw new Error(`${what}: gave up after ${seconds}s; last answer: ${JSON.stringify(last, null, 1)}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
}

function text(hover) {
  return hover.contents.map((part) => (typeof part === "string" ? part : part.value)).join("\n");
}

const checks = {
  async "a .rim file is Rustim, with its grammar and settings"() {
    const document = await vscode.workspace.openTextDocument(file("main.rim"));
    assert.strictEqual(document.languageId, "rustim");
    const extension = vscode.extensions.getExtension("rustim.rustim");
    assert.ok(extension, "the extension is installed");
    const grammar = extension.packageJSON.contributes.grammars[0];
    assert.strictEqual(grammar.scopeName, "source.rustim");
    const config = vscode.workspace.getConfiguration("editor", document);
    assert.strictEqual(config.get("tabSize"), 2);
    assert.strictEqual(config.get("insertSpaces"), true);
  },

  async "opening a file starts the server"() {
    await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(file("main.rim")));
    const extension = vscode.extensions.getExtension("rustim.rustim");
    await eventually("activation", async () => extension.isActive, (active) => active, 30);
    const commands = await vscode.commands.getCommands(true);
    assert.ok(commands.includes("rustim.restartServer"));
  },

  async "a syntax error is shown where it is"() {
    const uri = file("broken.rim");
    await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(uri));
    const found = await eventually(
      "diagnostics",
      async () => vscode.languages.getDiagnostics(uri),
      (list) => list.length > 0,
      60
    );
    assert.strictEqual(found[0].severity, vscode.DiagnosticSeverity.Error);
    assert.strictEqual(found[0].range.start.line, 1, found[0].message);
    assert.match(found[0].source || "", /rim/);
    // The code of the error, which `rim explain` has a page for.
    assert.strictEqual(found[0].code, "RIM0001", found[0].message);
  },

  async "formatting is rim fmt"() {
    const uri = file("untidy.rim");
    const document = await vscode.workspace.openTextDocument(uri);
    await vscode.window.showTextDocument(document);
    const edits = await eventually(
      "formatting",
      async () => vscode.commands.executeCommand("vscode.executeFormatDocumentProvider", uri, { tabSize: 2, insertSpaces: true }),
      (list) => Array.isArray(list) && list.length > 0,
      60
    );
    const change = new vscode.WorkspaceEdit();
    change.set(uri, edits);
    assert.ok(await vscode.workspace.applyEdit(change));
    assert.strictEqual(document.getText(), "fn untidy(a: i32, b: i32) -> i32\n  a + b\n");
  },

  async "the outline lists the items"() {
    const uri = file("main.rim");
    const symbols = await eventually(
      "outline",
      async () => vscode.commands.executeCommand("vscode.executeDocumentSymbolProvider", uri),
      (list) => Array.isArray(list) && list.length > 0,
      60
    );
    assert.deepStrictEqual(symbols.map((s) => s.name), ["Shape", "largest", "main"]);
    assert.deepStrictEqual(symbols[0].children.map((s) => s.name), ["name", "sides"]);
  },

  async "a lens over fn main runs the program in a terminal"() {
    const uri = file("main.rim");
    const lenses = await eventually(
      "code lenses",
      async () => vscode.commands.executeCommand("vscode.executeCodeLensProvider", uri),
      (list) => Array.isArray(list) && list.length > 0,
      60
    );
    assert.strictEqual(lenses.length, 1);
    assert.strictEqual(lenses[0].range.start.line, 7, "the line of `fn main`");
    const { command, arguments: [runnable] } = lenses[0].command;
    assert.strictEqual(command, "rustim.run");
    assert.deepStrictEqual(runnable.args, ["run"]);
    await vscode.commands.executeCommand(command, runnable);
    assert.ok(vscode.window.terminals.some((t) => t.name === runnable.label), "a terminal runs it");
  },

  async "hover comes from rust-analyzer, in Rustim spelling"() {
    const uri = file("main.rim");
    await vscode.window.showTextDocument(await vscode.workspace.openTextDocument(uri));
    // `largest` where it is called, on line 10.
    const position = new vscode.Position(9, 21);
    const hovers = await eventually(
      "hover",
      async () => vscode.commands.executeCommand("vscode.executeHoverProvider", uri, position),
      (list) => Array.isArray(list) && list.some((hover) => text(hover).includes("largest")),
      180
    );
    const shown = hovers.map(text).join("\n");
    assert.ok(shown.includes("fn largest(shapes: &[Shape]) -> &Shape?"), shown);
  },

  async "no error is left in a file that is right"() {
    const uri = file("main.rim");
    const document = await vscode.workspace.openTextDocument(uri);
    await document.save();
    await new Promise((resolve) => setTimeout(resolve, 3000));
    const errors = vscode.languages.getDiagnostics(uri).filter((d) => d.severity === vscode.DiagnosticSeverity.Error);
    assert.deepStrictEqual(errors.map((d) => d.message), []);
  },
};

/// `run.js` shows the lines that start with this, and hides VS Code's own.
function say(text) {
  for (const line of String(text).split("\n")) {
    console.log(`rustim: ${line}`);
  }
}

async function run() {
  for (const [name, check] of Object.entries(checks)) {
    try {
      await check();
      say(`ok   ${name}`);
    } catch (error) {
      say(`FAIL ${name}`);
      say(error.stack || error);
      throw error;
    }
  }
  say(`${Object.keys(checks).length} checks passed`);
}

module.exports = { run };
