; For Helix. Written from the queries of editors/tree-sitter-rustim by its tests:
; change those, not this file.

; A `rust` block holds Rust.
((raw_block
  (raw_text) @injection.content)
  (#set! injection.language "rust"))

((line_comment) @injection.content
  (#set! injection.language "comment"))

((block_comment) @injection.content
  (#set! injection.language "comment"))
