; For Zed. Written from the queries of editors/tree-sitter-rustim by its tests:
; change those, not this file.

; Highlighting for Rustim. A later pattern wins over an earlier one, as in
; Neovim and the tree-sitter command line tool, so this file goes from the
; general to the particular.
;
; The grammar does not say what a name means: `Vec[u8].new()` and
; `items[0]` are the same shape. The spelling does, as it does to Rustim
; itself: a Capitalized name is a type, an ALL_CAPS one a constant.

; ---- Names -----------------------------------------------------------------

(identifier) @variable

((identifier) @type
  (#match? @type "^[A-Z]"))

((identifier) @constant
  (#match? @constant "^[A-Z][A-Z0-9_]*$"))

; One capital letter is a type parameter.
((identifier) @type
  (#match? @type "^[A-Z]$"))

((identifier) @type.builtin
  (#any-of? @type.builtin
    "bool" "char" "str" "u8" "u16" "u32" "u64" "u128" "usize"
    "i8" "i16" "i32" "i64" "i128" "isize" "f32" "f64"))

(self_type) @type.builtin
(never_type) @type.builtin
(inferred_type) @type.builtin
(self) @variable.special
[(crate) (super)] @variable

; ---- Types -----------------------------------------------------------------

(struct_item name: (identifier) @type)
(enum_item name: (identifier) @type)
(union_item name: (identifier) @type)
(trait_item name: (identifier) @type)
(type_item name: (identifier) @type)
(type_parameter name: (identifier) @type)
(const_parameter name: (identifier) @constant)
(type_binding name: (identifier) @type)
(scoped_type name: (identifier) @type)
(qualified_type name: (identifier) @type)
(generic_type type: (identifier) @type)
(function_trait_type trait: (identifier) @type)
(enum_variant name: (identifier) @constant)

; A lifetime is a lowercase name where a type goes: `[a]`, `&a str`.
((type_parameter name: (identifier) @label)
  (#match? @label "^[a-z]"))
(lifetime_name (identifier) @label)
; `&raw mut dyn T`, where `raw` is a lifetime, has no name inside.
(lifetime_name) @label
(lifetime) @label
((bounds (identifier) @label)
  (#match? @label "^[a-z]"))

; A lowercase type keeps the type color only where it is known to be one.
((type_parameter name: (identifier) @type.builtin)
  (#any-of? @type.builtin "bool" "char" "str"))

; ---- Modules and paths -----------------------------------------------------

(mod_item name: (identifier) @variable)
(extern_crate_declaration name: (identifier) @variable)
(use_path (identifier) @variable)
((use_path (identifier) @type)
  (#match? @type "^[A-Z]"))
((use_path (identifier) @constant)
  (#match? @constant "^[A-Z][A-Z0-9_]*$"))
(use_wildcard) @operator

; ---- Fields ----------------------------------------------------------------

(field_declaration name: (identifier) @property)
(field_expression field: (identifier) @property)
(field_expression field: (integer_literal) @property)
(implicit_field_expression field: (identifier) @property)
(field_initializer field: (identifier) @property)
(field_pattern name: (identifier) @property)

; `Shape.Circle`, `Level.HIGH`: the spelling again.
((field_expression field: (identifier) @type)
  (#match? @type "^[A-Z]"))
((field_expression field: (identifier) @constant)
  (#match? @constant "^[A-Z][A-Z0-9_]*$"))
((pattern_path (identifier) @type)
  (#match? @type "^[A-Z]"))
((pattern_path (identifier) @constant)
  (#match? @constant "^[A-Z][A-Z0-9_]*$"))

; ---- Parameters ------------------------------------------------------------

(parameter pattern: (identifier) @variable.parameter)
(closure_expression parameters: (identifier) @variable.parameter)
(typed_parameter pattern: (identifier) @variable.parameter)
(closure_expression
  parameters: (parenthesized_expression (identifier) @variable.parameter))
(closure_expression
  parameters: (tuple_expression (identifier) @variable.parameter))

; ---- Functions -------------------------------------------------------------

(function_item name: (identifier) @function)
(function_item name: (operator_name) @operator)

(call_expression function: (identifier) @function)
(call_expression function: (field_expression field: (identifier) @function))
(call_expression function: (scoped_identifier name: (identifier) @function))
(call_expression function: (implicit_field_expression field: (identifier) @function))

; `parse[i32]()`, `into::[String]()`.
(call_expression
  function: (index_expression value: (identifier) @function))
(call_expression
  function: (index_expression
    value: (field_expression field: (identifier) @function)))
(call_expression
  function: (generic_function function: (identifier) @function))
(call_expression
  function: (generic_function
    function: (field_expression field: (identifier) @function)))

; `f(x) y => ...`
(trailing_closure_call function: (identifier) @function)
(trailing_closure_call function: (field_expression field: (identifier) @function))

; `x |> f`
(binary_expression operator: "|>" right: (identifier) @function)
(binary_expression
  operator: "|>"
  right: (field_expression field: (identifier) @function))

; `Some(x)`, `Vec2(1, 2)`: a constructor.
((call_expression function: (identifier) @constructor)
  (#match? @constructor "^[A-Z]"))
((call_expression function: (field_expression field: (identifier) @constructor))
  (#match? @constructor "^[A-Z]"))
((tuple_struct_pattern type: (identifier) @constructor)
  (#match? @constructor "^[A-Z]"))
(struct_expression name: (identifier) @type)
(struct_pattern type: (identifier) @type)

; ---- Macros ----------------------------------------------------------------

(macro_invocation macro: (identifier) @function)
(macro_invocation macro: (field_expression field: (identifier) @function))
(macro_invocation macro: (scoped_identifier name: (identifier) @function))
(macro_pattern (identifier) @function)
(macro_definition name: (identifier) @function)
(macro_invocation "!" @function)
(macro_definition "!" @function)
"macro_rules" @function

; ---- Attributes ------------------------------------------------------------

(attribute ["@" "@!"] @attribute)
(attribute_path (identifier) @attribute)

; ---- Labels ----------------------------------------------------------------

(for_expression label: (identifier) @label)
(while_expression label: (identifier) @label)
(loop_expression label: (identifier) @label)
(labeled_block label: (identifier) @label)
(break_expression label: (identifier) @label)
(continue_expression (identifier) @label)

; ---- Literals --------------------------------------------------------------

(string_literal) @string
(char_literal) @string
(integer_literal) @number
(float_literal) @number
(boolean_literal) @boolean
(test_item name: (string_literal) @string.special)

; ---- Comments --------------------------------------------------------------

[(line_comment) (block_comment)] @comment

((line_comment) @comment.doc
  (#match? @comment.doc "^//[/!]"))

; ---- Keywords --------------------------------------------------------------

[
  "as" "async" "await" "const" "do" "dyn" "extern" "in" "let" "move" "mut"
  "own" "pub" "raw" "ref" "rust" "safe" "static" "unsafe" "where"
] @keyword

"fn" @keyword
["struct" "enum" "union" "trait" "impl" "type" "test"] @keyword
["use" "mod" "crate"] @keyword
["if" "then" "else" "match"] @keyword
["for" "while" "loop" "break" "continue"] @keyword
"return" @keyword
["and" "or" "not"] @keyword

(use_path "as" @keyword)
(crate) @keyword
(super) @keyword

; `for` in `trait Shout for str` and in `for[a] Fn(&a str)`.
(trait_item "for" @keyword)
(impl_item "for" @keyword)
(higher_ranked_type "for" @keyword)

; ---- Operators and punctuation ---------------------------------------------

[
  "+" "-" "*" "/" "%" "==" "!=" "<" "<=" ">" ">=" "=" "+=" "-=" "*=" "/="
  "%=" "&" "|" "^" "<<" ">>" "&=" "|=" "^=" "<<=" ">>=" ".." "..=" "=>"
  "->" "|>" "?" "!"
] @operator

["(" ")" "[" "]" "{" "}"] @punctuation.bracket
["," ";" ":" "::" "."] @punctuation.delimiter

; `T ! E` and `T?` are part of the type.
(result_type "!" @type)
(optional_type "?" @type)

(rest_pattern) @punctuation.special
(inferred) @variable.special
