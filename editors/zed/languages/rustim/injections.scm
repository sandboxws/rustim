; For Zed. Written from the queries of editors/tree-sitter-rustim by its tests:
; change those, not this file.

; A `rust` block holds Rust.
((raw_block
  (raw_text) @injection.content)
  (#set! injection.language "rust"))
