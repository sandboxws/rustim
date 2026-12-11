// Runs the extension in a real VS Code and checks what it does there:
//
//   node test/run.js
//
// It needs VS Code (the `code` command, or VSCODE set to the program) and a
// built `rim` (RIM set to it, or target/debug/rim of this repository). VS
// Code is started with a profile of its own in a temporary directory, so
// the one you use is not touched.
//
// RIM_VSCODE_EXTENSION runs the checks on another copy of the extension,
// such as the `extension` directory of an unzipped .vsix: what the
// marketplace would install.

const cp = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

const extension = path.resolve(process.env.RIM_VSCODE_EXTENSION || path.join(__dirname, ".."));
const repository = path.resolve(__dirname, "../../..");

function fail(message) {
  console.error(message);
  process.exit(2);
}

/// The VS Code program itself, not the `code` launcher, which returns at once.
function vscode() {
  if (process.env.VSCODE) {
    return process.env.VSCODE;
  }
  const which = cp.spawnSync(process.platform === "win32" ? "where" : "which", ["code"], { encoding: "utf8" });
  const launcher = which.status === 0 ? fs.realpathSync(which.stdout.split(/\r?\n/)[0].trim()) : "";
  if (!launcher) {
    fail("VS Code was not found: put `code` on PATH or set VSCODE to the program");
  }
  // <root>/bin/code, where <root> is `Contents/Resources/app` on macOS and
  // the directory VS Code is installed in on Windows and Linux.
  const root = path.resolve(launcher, "../..");
  const candidates =
    process.platform === "darwin"
      ? ["../../MacOS/Electron", "../../MacOS/Code"]
      : process.platform === "win32"
        ? ["Code.exe"]
        : ["code"];
  for (const candidate of candidates) {
    const program = path.resolve(root, candidate);
    if (fs.existsSync(program)) {
      return program;
    }
  }
  fail(`the VS Code program was not found next to ${launcher}; set VSCODE to it`);
}

function rim() {
  const name = process.platform === "win32" ? "rim.exe" : "rim";
  const program = process.env.RIM || path.join(repository, "target", "debug", name);
  if (!fs.existsSync(program)) {
    fail(`${program} does not exist: run \`cargo build -p rustim-cli\` or set RIM`);
  }
  return program;
}

function copy(from, to) {
  fs.mkdirSync(to, { recursive: true });
  for (const entry of fs.readdirSync(from, { withFileTypes: true })) {
    const [a, b] = [path.join(from, entry.name), path.join(to, entry.name)];
    if (entry.isDirectory()) {
      copy(a, b);
    } else {
      fs.copyFileSync(a, b);
    }
  }
}

const program = vscode();
const temp = fs.mkdtempSync(path.join(os.tmpdir(), "rustim-vscode-"));
const workspace = path.join(temp, "project");
copy(path.join(__dirname, "project"), workspace);
// Two files that are wrong on purpose are written here and not kept in the
// repository, where every Rustim file is expected to parse and be formatted.
fs.writeFileSync(path.join(workspace, "src", "broken.rim"), "fn broken()\n  let = 1\n");
fs.writeFileSync(path.join(workspace, "src", "untidy.rim"), "fn   untidy( a:i32,b:i32 )->i32\n  a+b\n");
fs.mkdirSync(path.join(workspace, ".vscode"));
fs.writeFileSync(
  path.join(workspace, ".vscode", "settings.json"),
  JSON.stringify({ "rustim.server.path": rim() }, null, 2)
);

const args = [
  workspace,
  `--extensionDevelopmentPath=${extension}`,
  `--extensionTestsPath=${path.join(__dirname, "suite.js")}`,
  `--user-data-dir=${path.join(temp, "user")}`,
  `--extensions-dir=${path.join(temp, "extensions")}`,
  "--disable-workspace-trust",
  "--disable-updates",
  "--skip-welcome",
  "--skip-release-notes",
  "--no-sandbox",
];
const env = { ...process.env };
// Set when this is run from a terminal inside VS Code: they would make the
// new one a helper of the old.
delete env.ELECTRON_RUN_AS_NODE;
delete env.VSCODE_IPC_HOOK_CLI;

// VS Code writes a good deal of its own to the terminal: only the lines of
// the checks are shown. RIM_VSCODE_VERBOSE shows everything.
const ours = /^rustim: /;
function relay(stream, to) {
  let pending = "";
  stream.setEncoding("utf8");
  stream.on("data", (chunk) => {
    const lines = (pending + chunk).split("\n");
    pending = lines.pop();
    for (const line of lines) {
      if (process.env.RIM_VSCODE_VERBOSE) {
        to.write(line + "\n");
      } else if (ours.test(line)) {
        to.write(line.replace(ours, "") + "\n");
      }
    }
  });
  stream.on("end", () => process.env.RIM_VSCODE_VERBOSE && pending && to.write(pending + "\n"));
}

const child = cp.spawn(program, args, { env, stdio: ["ignore", "pipe", "pipe"] });
relay(child.stdout, process.stdout);
relay(child.stderr, process.stderr);
const timer = setTimeout(() => {
  console.error("timed out after 5 minutes");
  child.kill();
}, 5 * 60 * 1000);
child.on("exit", (code, signal) => {
  clearTimeout(timer);
  fs.rmSync(temp, { recursive: true, force: true, maxRetries: 5 });
  if (code !== 0) {
    console.error(`failed (${signal || `exit code ${code}`}); RIM_VSCODE_VERBOSE=1 shows what VS Code said`);
  }
  process.exit(code === 0 ? 0 : 1);
});
