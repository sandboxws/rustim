// The compiler, from rustim.wasm (crates/rustim-wasm). Each function takes
// text and returns the module's answer, parsed from JSON.

export async function load(url = new URL("rustim.wasm", import.meta.url)) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  const { instance } = await WebAssembly.instantiate(await response.arrayBuffer(), {});
  const e = instance.exports;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();

  const answer = () => JSON.parse(decoder.decode(new Uint8Array(e.memory.buffer, e.answer_ptr(), e.answer_len())));
  const call = (name, text, ...rest) => {
    const bytes = encoder.encode(text);
    const at = e.alloc(bytes.length);
    new Uint8Array(e.memory.buffer, at, bytes.length).set(bytes);
    try {
      e[name](at, bytes.length, ...rest);
    } finally {
      e.dealloc(at, bytes.length);
    }
    return answer();
  };

  return {
    compile: (text, script = false) => call("compile", text, script ? 1 : 0),
    format: (text) => call("format", text),
    explain: (code) => call("explain", code),
    examples: () => (e.examples(), answer()),
  };
}
