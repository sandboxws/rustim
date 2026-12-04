// Tests of the playground's editing, run with `node tests/playground.mjs`.
// They take the functions from website/index.html as they are written there.

import { readFileSync } from "node:fs";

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
let failed = 0;
for (const [line, want] of cases) {
  if (opensBlock(line) !== want) {
    failed++;
    console.error(`opensBlock(${JSON.stringify(line)}) should be ${want}`);
  }
}
console.log(`${cases.length - failed} of ${cases.length} passed`);
process.exit(failed ? 1 : 0);
