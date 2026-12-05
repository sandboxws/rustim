// Tests of the playground, run with `node tests/playground.mjs`. They take
// the functions from website/index.html as they are written there, and the
// compiler's wrapper from website/rustim.js.

import { readFileSync } from "node:fs";

let checks = 0;
let failed = 0;
const check = (ok, message) => {
  checks++;
  if (!ok) {
    failed++;
    console.error(message);
  }
};

const html = readFileSync(new URL("../website/index.html", import.meta.url), "utf8");
const take = (name, end) => {
  const start = html.indexOf(`function ${name}`);
  return new Function(`${html.slice(start, html.indexOf(end, start))}; return ${name};`)();
};

// Enter goes one deeper after a line that opens a block.
const opensBlock = take("opensBlock", "// Rustim is indented with spaces");
const cases = [
  ["fn main()", true],
  ["pub fn f(x: u8) -> u8", true],
  ["fn f() = 1", false],
  ["pub(crate) fn g()", true],
  ["struct Point", true],
  ["impl[T] Show for T", true],
  ['test "adds"', true],
  ["if x > 1", true],
  ["if let Some(v) = maybe", true],
  ["while let Some(v) = it.next()", true],
  ["let x = match y", true],
  ["let x = if c", true],
  ["let x = if c then 1 else 2", false],
  ["total = match kind", true],
  ["return match kind", true],
  ["do", true],
  ["found: do", true],
  ["outer: loop", true],
  ["async move", true],
  ["Some(x) ->", true],
  ["Some(x) -> x + 1", false],
  ["xs.map(x =>", true],
  ["else", true],
  ["else if a >= b", true],
  ["else 0", false],
  ["elif x", false],
  ["for x in xs", true],
  ["match x  // which", true],
  ["let y = 2", false],
  ['println("{x}")', false],
  ["type X = u8", false],
];
for (const [line, want] of cases) {
  check(opensBlock(line) === want, `opensBlock(${JSON.stringify(line)}) should be ${want}`);
}

// A panic in the compiler traps. The page gets an error for that call, and
// the calls after it go to a fresh instance of the module. The module here
// stands in for rustim.wasm: its `compile` traps, its `format` answers.
const wasm = (() => {
  const uleb = (n) => {
    const out = [];
    do {
      let byte = n & 0x7f;
      n >>>= 7;
      if (n) byte |= 0x80;
      out.push(byte);
    } while (n);
    return out;
  };
  const vec = (items) => [...uleb(items.length), ...items.flat()];
  const section = (id, bytes) => [id, ...uleb(bytes.length), ...bytes];
  const name = (text) => vec([...new TextEncoder().encode(text)]);
  const i32 = 0x7f;
  const types = [
    [0x60, 1, i32, 1, i32], // (i32) -> i32
    [0x60, 2, i32, i32, 0], // (i32, i32)
    [0x60, 0, 1, i32], // () -> i32
    [0x60, 3, i32, i32, i32, 0], // (i32, i32, i32)
  ];
  const answer = [...new TextEncoder().encode('{"ok":true}')];
  const constant = (n) => [0x41, ...uleb(n)]; // i32.const, for n < 64
  const functions = [
    ["alloc", 0, constant(32)],
    ["dealloc", 1, []],
    ["answer_ptr", 2, constant(0)],
    ["answer_len", 2, constant(answer.length)],
    ["compile", 3, [0x00]], // unreachable
    ["format", 1, []],
  ];
  return new Uint8Array([
    ...[0x00, 0x61, 0x73, 0x6d, 1, 0, 0, 0],
    ...section(1, vec(types)),
    ...section(3, vec(functions.map(([, type]) => [type]))),
    ...section(5, vec([[0x00, 1]])),
    ...section(7, vec([[...name("memory"), 2, 0], ...functions.map(([n], i) => [...name(n), 0, i])])),
    ...section(10, vec(functions.map(([, , code]) => vec([0, ...code, 0x0b].map((b) => [b]))))),
    ...section(11, vec([[0x00, ...constant(0), 0x0b, ...vec(answer.map((b) => [b]))]])),
  ]);
})();
// rustim.js is a module, which no package.json here says: imported as text
// of that type, it is read as one by every version of Node.
const wrapper = readFileSync(new URL("../website/rustim.js", import.meta.url));
const { load } = await import(`data:text/javascript;base64,${wrapper.toString("base64")}`);
const rim = await load(`data:application/wasm;base64,${Buffer.from(wasm).toString("base64")}`);
check(rim.format("x").ok === true, "the module answers before a trap");
const trapped = rim.compile("x");
check(
  trapped.ok === false && trapped.error.message.startsWith("Rustim stopped on an internal error"),
  `a trap is an error for its call: ${JSON.stringify(trapped)}`,
);
const meanwhile = rim.format("x");
check(
  meanwhile.ok === false && meanwhile.error.message.includes("starting again"),
  `a call while the module starts again says so: ${JSON.stringify(meanwhile)}`,
);
let after = meanwhile;
for (let tries = 0; tries < 100 && !after.ok; tries++) {
  await new Promise((done) => setTimeout(done, 10));
  after = rim.format("x");
}
check(after.ok === true, `after a trap, the calls go to a fresh instance: ${JSON.stringify(after)}`);

console.log(`${checks - failed} of ${checks} passed`);
process.exit(failed ? 1 : 0);
