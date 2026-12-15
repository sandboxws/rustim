// Starts `rim lsp` for Rustim files and connects VS Code to it.
// Highlighting and indentation need none of this: they come from the
// grammar and the language configuration.

const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

function serverOptions() {
  const config = vscode.workspace.getConfiguration("rustim");
  const args = ["lsp"];
  if (!config.get("rustAnalyzer.enable")) {
    args.push("--no-rust-analyzer");
  } else if (config.get("rustAnalyzer.path")) {
    args.push("--rust-analyzer", config.get("rustAnalyzer.path"));
  }
  return { command: config.get("server.path") || "rim", args };
}

async function start() {
  client = new LanguageClient("rustim", "Rustim", serverOptions(), {
    documentSelector: [{ scheme: "file", language: "rustim" }],
  });
  try {
    await client.start();
  } catch (error) {
    client = undefined;
    vscode.window.showWarningMessage(
      `Rustim: could not start the language server (${error.message}). ` +
        "Install `rim` or set `rustim.server.path`. Highlighting still works."
    );
  }
}

// Runs what a code lens of the server carries: `rim` with its arguments, in
// the directory it names, in a terminal of its own. Running the same thing
// again takes the place of the last run.
function run(runnable) {
  const rim = vscode.workspace.getConfiguration("rustim").get("server.path") || "rim";
  for (const old of vscode.window.terminals.filter((t) => t.name === runnable.label)) {
    old.dispose();
  }
  const terminal = vscode.window.createTerminal({
    name: runnable.label,
    cwd: runnable.cwd,
    shellPath: rim,
    shellArgs: runnable.args,
  });
  terminal.show();
}

async function stop() {
  const running = client;
  client = undefined;
  if (running) {
    await running.stop();
  }
}

function activate(context) {
  context.subscriptions.push(
    vscode.commands.registerCommand("rustim.restartServer", async () => {
      await stop();
      await start();
    }),
    vscode.commands.registerCommand("rustim.run", run),
    vscode.workspace.onDidChangeConfiguration(async (event) => {
      if (event.affectsConfiguration("rustim")) {
        await stop();
        await start();
      }
    })
  );
  return start();
}

function deactivate() {
  return stop();
}

module.exports = { activate, deactivate };
