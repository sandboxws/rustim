// The compiler, from rustim.wasm (crates/rustim-wasm). Each function takes
// text and returns the module's answer, parsed from JSON.

export async function load(url = new URL("rustim.wasm", import.meta.url)) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  const module = await WebAssembly.compile(await response.arrayBuffer());
  let e = (await WebAssembly.instantiate(module, {})).exports;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();

  // A panic in the compiler, which is a bug, traps: the instance stops where
  // it was, its memory as the panic left it. The page is told, and the calls
  // after that go to a fresh instance of the module.
  const failed = (message) => ({
    ok: false,
    error: { code: "", title: "", message, help: null, start: { line: 1, column: 1 }, end: { line: 1, column: 1 } },
  });
  const stopped = (trap) => {
    e = null;
    WebAssembly.instantiate(module, {}).then((instance) => (e = instance.exports));
    return failed(`Rustim stopped on an internal error, which is a bug: ${trap.message}`);
  };

  const answer = () => JSON.parse(decoder.decode(new Uint8Array(e.memory.buffer, e.answer_ptr(), e.answer_len())));
  const call = (name, text, ...rest) => {
    if (!e) return failed("Rustim is starting again after an internal error.");
    try {
      const bytes = encoder.encode(text);
      const at = e.alloc(bytes.length);
      new Uint8Array(e.memory.buffer, at, bytes.length).set(bytes);
      e[name](at, bytes.length, ...rest);
      e.dealloc(at, bytes.length);
      return answer();
    } catch (trap) {
      if (trap instanceof WebAssembly.RuntimeError) return stopped(trap);
      throw trap;
    }
  };

  return {
    compile: (text, script = false) => call("compile", text, script ? 1 : 0),
    format: (text) => call("format", text),
    explain: (code) => call("explain", code),
    examples: () => (e.examples(), answer()),
  };
}
