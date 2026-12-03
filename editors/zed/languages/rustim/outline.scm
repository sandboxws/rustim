(struct_item
  (visibility_modifier)? @context
  "struct" @context
  name: (identifier) @name) @item

(enum_item
  (visibility_modifier)? @context
  "enum" @context
  name: (identifier) @name) @item

(union_item
  (visibility_modifier)? @context
  "union" @context
  name: (identifier) @name) @item

(enum_variant
  name: (identifier) @name) @item

(trait_item
  (visibility_modifier)? @context
  "trait" @context
  name: (identifier) @name) @item

(impl_item
  "impl" @context
  trait_or_type: (_) @name
  "for"? @context
  type: (_)? @name) @item

(function_item
  (visibility_modifier)? @context
  (function_modifiers)? @context
  "fn" @context
  name: (_) @name) @item

(mod_item
  (visibility_modifier)? @context
  "mod" @context
  name: (identifier) @name) @item

(type_item
  (visibility_modifier)? @context
  "type" @context
  name: (identifier) @name) @item

(const_item
  (visibility_modifier)? @context
  "const" @context
  name: (_) @name) @item

(static_item
  (visibility_modifier)? @context
  "static" @context
  name: (identifier) @name) @item

(test_item
  "test" @context
  name: (string_literal) @name) @item

(macro_definition
  "macro_rules" @context
  name: (identifier) @name) @item

(field_declaration
  (visibility_modifier)? @context
  name: (identifier) @name) @item
