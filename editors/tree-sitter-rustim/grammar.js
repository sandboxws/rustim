/**
 * Tree-sitter grammar for Rustim (.rim), for editors that highlight with
 * tree-sitter: Neovim, Helix, Zed.
 *
 * It follows docs/spec.md, with one freedom: it does not decide what a name
 * means. `Vec[u8].new()` and `items[0]` are the same shape here, as they are
 * to Rustim's own parser until it looks at the spelling. The queries do that
 * part (a Capitalized name is a type).
 *
 * Layout is the scanner's (src/scanner.c): it gives the line ends and the
 * indents and dedents, strings, and the raw text of `rust` blocks and of
 * macro bodies.
 */

const PREC = {
  closure: -3,
  assign: -2,
  flow: -1,
  pipe: 1,
  range: 2,
  or: 3,
  and: 4,
  not: 5,
  compare: 6,
  bitor: 7,
  bitxor: 8,
  bitand: 9,
  shift: 10,
  add: 11,
  mul: 12,
  cast: 13,
  unary: 14,
  try: 15,
  call: 16,
  field: 17,
};

const IDENTIFIER = /(r#)?[_\p{XID_Start}][_\p{XID_Continue}]*/;

const commaSep = rule => optional(commaSep1(rule));
const commaSep1 = rule => seq(rule, repeat(seq(',', rule)), optional(','));

// The elements of a list of values. The end of a block may stand for the
// comma (the scanner's `_block_end`).
const elements = ($, rule) => optional(elements1($, rule));
const elements1 = ($, rule) => seq(rule, repeat(seq(choice(',', $._block_end), rule)), optional(','));

module.exports = grammar({
  name: 'rustim',

  externals: $ => [
    $._newline,
    $._indent,
    $._dedent,
    $.string_literal,
    $.raw_text,
    $._test_kw,
    $._rust_kw,
    $._union_kw,
    $._safe_kw,
    $._block_end,
    $._matches_kw,
    $._range_end_mark,
    $._raw_kw,
    $.block_comment,
    $._layout_done,
    $._error_sentinel,
  ],

  extras: $ => [/\s/, $.line_comment, $.block_comment, $._layout_done],

  word: $ => $.identifier,

  // `fetch.await`: the `.` after a path may start `.await`.
  inline: $ => [$._pipe_target],

  conflicts: $ => [
    [$._expression, $.struct_expression, $.break_expression],
    [$._expression, $.struct_expression],
    [$._bound_type, $.lifetime_name, $.tuple_struct_pattern],
    [$._name, $._expression],
    [$._expression, $.break_expression, $._break_label],
    [$._bound_type, $.lifetime_name, $.pattern_path],
    [$._bound_type, $.lifetime_name],
    [$.function_modifiers, $.foreign_mod_item],
    [$.range_expression],
    [$.return_expression],
    [$.break_expression],
    [$._bound_type, $._pattern, $.binding_pattern],
    [$.tuple_type, $.tuple_pattern],
    [$.inferred_type, $._pattern],
    [$._bound_type, $._pattern],
    [$.closure_expression],
    [$._bound_type, $.type_binding],
    [$._pattern, $.binding_pattern],
    [$._bound_type, $.macro_pattern],
    [$._bound_type, $.tuple_struct_pattern],
    [$._bound_type, $.pattern_path],
    [$.const_item, $._label],
    [$._expression, $._label, $.break_expression],
    // `(name: loop ...)` is a labelled loop, `(x: u8) => x` a parameter.
    [$._expression, $._label],
  ],

  rules: {
    source_file: $ => repeat(seq($._line, $._newline)),

    _line: $ => choice(seq(repeat1($.attribute), optional($._statement)), $._statement),

    block: $ => seq($._indent, repeat1(seq($._line, $._newline)), $._dedent),

    _statement: $ => choice($._item, $.let_declaration, $._expression),

    // ---- Comments and names ----------------------------------------------

    line_comment: _ => token(seq('//', /[^\n]*/)),

    identifier: _ => IDENTIFIER,

    // ---- Attributes ----------------------------------------------------------

    attribute: $ => seq(
      choice('@', '@!'),
      field('path', $.attribute_path),
      optional(choice(
        field('arguments', alias($._immediate_paren_tree, $.token_tree)),
        seq('=', field('value', $._expression)),
      )),
    ),
    // No space inside: `@rustfmt.skip ::std.f64.consts.PI` is the path
    // `rustfmt.skip` and then a value.
    attribute_path: $ => prec.right(seq(
      optional('::'),
      $.identifier,
      repeat(seq(
        // Before a `.` that starts the next argument: `f(@a.b .x)`.
        choice(token.immediate(prec(1, '.')), token.immediate(prec(1, '::'))),
        alias(token.immediate(IDENTIFIER), $.identifier),
      )),
    )),

    _immediate_paren_tree: $ => seq(token.immediate('('), repeat($._token), ')'),
    token_tree: $ => choice(
      seq('(', repeat($._token), ')'),
      seq('[', repeat($._token), ']'),
      seq('{', repeat($._token), '}'),
    ),
    _token: $ => choice($.token_tree, $.string_literal, $.char_literal, $.raw_token),
    raw_token: _ => token(prec(-1, /[^\s()\[\]{}"']+|'/)),

    // ---- Items -------------------------------------------------------------

    _item: $ => choice(
      $.function_item,
      $.struct_item,
      $.enum_item,
      $.union_item,
      $.trait_item,
      $.impl_item,
      $.mod_item,
      $.use_declaration,
      $.const_item,
      $.static_item,
      $.type_item,
      $.foreign_mod_item,
      $.extern_crate_declaration,
      $.test_item,
      $.raw_block,
      $.macro_definition,
    ),

    visibility_modifier: $ => prec.right(seq(
      'pub',
      optional(seq(token.immediate('('), choice('crate', 'super', 'self', seq('in', $._path)), ')')),
    )),

    function_modifiers: $ => repeat1(choice(
      'async',
      'const',
      'unsafe',
      alias($._safe_kw, 'safe'),
      $.extern_modifier,
    )),
    extern_modifier: $ => prec.right(seq('extern', optional($.string_literal))),

    function_item: $ => prec.right(seq(
      optional($.visibility_modifier),
      optional($.function_modifiers),
      'fn',
      field('name', choice($.identifier, $.operator_name)),
      optional($.type_parameters),
      field('parameters', $.parameters),
      optional(seq('->', field('return_type', $._type))),
      optional($.where_clause),
      optional(choice(seq('=', field('body', $._expression)), field('body', $.block))),
    )),
    operator_name: _ => choice(
      '+', '-', '*', '/', '%', '&', '|', '^', '<<', '>>',
      '+=', '-=', '*=', '/=', '%=', '&=', '|=', '^=', '<<=', '>>=',
      '==', 'not', seq('[', ']'),
    ),

    parameters: $ => seq(token.immediate('('), commaSep(seq(repeat($.attribute), $._parameter)), ')'),
    _parameter: $ => choice($.self_parameter, $.parameter, $.variadic_parameter, $._type),
    self_parameter: $ => seq(
      optional('own'),
      optional(seq('&', optional(choice($.lifetime, $.lifetime_name, alias('_', $.lifetime))))),
      optional('mut'),
      $.self,
      optional(seq(':', field('type', $._type))),
    ),
    parameter: $ => seq(field('pattern', $._pattern), ':', field('type', $._type)),
    variadic_parameter: _ => '...',

    type_parameters: $ => seq(token.immediate('['), commaSep1(seq(repeat($.attribute), $._type_parameter)), ']'),
    _type_parameter: $ => choice($.type_parameter, $.const_parameter),
    type_parameter: $ => seq(
      field('name', $.identifier),
      optional(seq(':', field('bounds', $.bounds))),
      optional(seq('=', field('default', $._type))),
    ),
    const_parameter: $ => seq(
      'const',
      field('name', $.identifier),
      ':',
      field('type', $._type),
      optional(seq('=', field('default', choice($._literal, $.identifier, $.negative_literal)))),
    ),

    // No comma after the last one: a line that ends in a comma goes on.
    where_clause: $ => prec.right(seq('where', $.where_predicate, repeat(seq(',', $.where_predicate)))),
    where_predicate: $ => seq(field('left', $._type), ':', field('bounds', $.bounds)),

    bounds: $ => prec.right(seq($._bound, repeat(seq('+', $._bound)))),
    // `?` after a bound is the whole type's: `&dyn A + B?` is optional.
    _bound: $ => choice($._bound_type, $.maybe_bound, $.use_bound),
    maybe_bound: $ => seq('?', $._type_no_bounds),
    use_bound: $ => seq('use', token.immediate('['), commaSep($._type_argument), ']'),

    struct_item: $ => prec.right(seq(
      optional($.visibility_modifier),
      'struct',
      field('name', $.identifier),
      optional($.type_parameters),
      optional($.tuple_fields),
      optional($.where_clause),
      optional(choice(seq('{', '}'), field('body', $.type_body))),
    )),
    union_item: $ => prec.right(seq(
      optional($.visibility_modifier),
      alias($._union_kw, 'union'),
      field('name', $.identifier),
      optional($.type_parameters),
      optional($.where_clause),
      optional(field('body', $.type_body)),
    )),
    enum_item: $ => prec.right(seq(
      optional($.visibility_modifier),
      'enum',
      field('name', $.identifier),
      optional($.type_parameters),
      optional($.where_clause),
      optional(field('body', $.type_body)),
    )),

    tuple_fields: $ => seq(
      token.immediate('('),
      commaSep(seq(repeat($.attribute), choice(
        seq(optional($.visibility_modifier), $._type),
        seq(
          alias('pub', $.visibility_modifier),
          alias($._adjacent_qualified_type, $.qualified_type),
          optional($.type_arguments),
        ),
      ))),
      ')',
    ),

    // Fields or variants first, then methods and trait implementations.
    type_body: $ => seq($._indent, repeat1(seq($._type_line, $._newline)), $._dedent),
    _type_line: $ => choice(
      seq(repeat1($.attribute), optional($._type_member)),
      $._type_member,
    ),
    _type_member: $ => choice(
      $.field_declaration,
      $.enum_variant,
      $._item,
      alias($._member_macro_invocation, $.macro_invocation),
    ),
    // A macro that writes members: `bitflags_methods!(...)`.
    _member_macro_invocation: $ => seq(
      field('macro', choice($.identifier, alias($._member_macro_path, $.field_expression))),
      token.immediate('!'),
      optional(choice(alias($._immediate_paren_tree, $.token_tree), $.token_tree, $.raw_text)),
    ),
    _member_macro_path: $ => seq(
      field('value', choice($.identifier, alias($._member_macro_path, $.field_expression))),
      choice('.', '::'),
      field('field', $.identifier),
    ),

    field_declaration: $ => seq(
      optional($.visibility_modifier),
      field('name', $.identifier),
      ':',
      field('type', $._type),
    ),
    enum_variant: $ => seq(
      field('name', $.identifier),
      optional(choice($.tuple_fields, $.variant_fields)),
      optional(seq('=', field('value', $._expression))),
    ),
    variant_fields: $ => seq('{', commaSep(seq(repeat($.attribute), $.field_declaration)), '}'),

    trait_item: $ => prec.right(seq(
      optional($.visibility_modifier),
      optional($.function_modifiers),
      'trait',
      field('name', $.identifier),
      optional($.type_parameters),
      optional(seq(':', field('bounds', $.bounds))),
      optional(seq('for', field('type', $._type))),
      optional($.where_clause),
      optional(field('body', $.block)),
    )),

    impl_item: $ => prec.right(seq(
      optional($.function_modifiers),
      'impl',
      optional($.type_parameters),
      field('trait_or_type', $._type),
      optional(seq('for', field('type', $._type))),
      optional($.where_clause),
      optional(field('body', $.block)),
    )),

    mod_item: $ => prec.right(seq(
      optional($.visibility_modifier),
      'mod',
      field('name', $.identifier),
      optional(field('body', $.block)),
    )),

    use_declaration: $ => seq(optional($.visibility_modifier), 'use', $._use_tree),
    _use_tree: $ => choice($.use_path, $.use_list, $.use_wildcard),
    use_path: $ => prec.right(seq(
      optional('::'),
      choice($.identifier, $.self, $.super, $.crate),
      repeat(seq(choice('.', '::'), choice($.identifier, $.self, $.super))),
      optional(choice(
        seq(choice('.', '::'), choice($.use_list, $.use_wildcard)),
        seq('as', field('alias', choice($.identifier, '_'))),
      )),
    )),
    use_list: $ => seq('{', commaSep($._use_tree), '}'),
    use_wildcard: _ => '*',

    const_item: $ => prec.right(seq(
      optional($.visibility_modifier),
      'const',
      field('name', choice($.identifier, '_')),
      ':',
      field('type', $._type),
      optional(seq('=', field('value', $._expression))),
    )),
    static_item: $ => prec.right(seq(
      optional($.visibility_modifier),
      optional($.function_modifiers),
      'static',
      optional('mut'),
      field('name', $.identifier),
      ':',
      field('type', $._type),
      optional(seq('=', field('value', $._expression))),
    )),
    type_item: $ => prec.right(seq(
      optional($.visibility_modifier),
      'type',
      field('name', $.identifier),
      optional($.type_parameters),
      optional(seq(':', field('bounds', $.bounds))),
      optional($.where_clause),
      optional(seq('=', field('type', $._type))),
      optional($.where_clause),
    )),

    foreign_mod_item: $ => seq(optional('unsafe'), $.extern_modifier, field('body', $.block)),
    extern_crate_declaration: $ => seq(
      optional($.visibility_modifier),
      'extern',
      'crate',
      field('name', choice($.identifier, $.self)),
      optional(seq('as', field('alias', choice($.identifier, '_')))),
    ),

    test_item: $ => seq(alias($._test_kw, 'test'), field('name', $.string_literal), field('body', $.block)),

    raw_block: $ => seq(alias($._rust_kw, 'rust'), $.raw_text),

    macro_definition: $ => seq(
      'macro_rules',
      token.immediate('!'),
      field('name', $.identifier),
      choice($.raw_text, $.token_tree),
    ),

    // ---- Types ---------------------------------------------------------------

    _type: $ => choice($._type_no_bounds, $.result_type, $.dyn_type, $.impl_type),
    _type_no_bounds: $ => choice($._bound_type, $.optional_type),
    _bound_type: $ => choice(
      $.identifier,
      $.self_type,
      $.scoped_type,
      $.generic_type,
      $.function_trait_type,
      $.reference_type,
      $.pointer_type,
      $.array_type,
      $.tuple_type,
      $.function_type,
      $.higher_ranked_type,
      $.qualified_type,
      $.macro_type,
      $.never_type,
      $.inferred_type,
      $.lifetime,
    ),
    self_type: _ => 'Self',
    never_type: _ => '!',
    inferred_type: _ => '_',
    lifetime: _ => choice("'_", 'static'),

    scoped_type: $ => prec(PREC.field, seq(
      optional(field('path', choice($._bound_type, $.crate, $.super, $.self))),
      choice('.', '::'),
      field('name', $.identifier),
    )),
    // Nothing goes on after a `?`: `T?.Item` and `Vec?[u8]` are no types.
    generic_type: $ => prec(PREC.call, seq(field('type', $._bound_type), field('arguments', $.type_arguments))),
    type_arguments: $ => seq(token.immediate('['), commaSep1($._type_argument), ']'),
    _type_argument: $ => choice($._type, $.type_binding, $._literal, $.negative_literal, $.const_argument),
    const_argument: $ => seq('{', $._expression, '}'),
    type_binding: $ => seq(
      field('name', $.identifier),
      optional($.type_arguments),
      choice(seq('=', field('type', choice($._type, $._literal))), seq(':', field('bounds', $.bounds))),
    ),
    // `Fn(A) -> B`. A `?` at the end is the return type's: `Fn(A) -> B?`.
    function_trait_type: $ => prec.right(PREC.call, seq(
      field('trait', $._bound_type),
      seq(token.immediate('('), commaSep($._type), ')'),
      optional($._trait_return),
    )),
    _trait_return: $ => prec.right(seq('->', field('return_type', $._type_no_bounds))),
    // `?` applies to everything on its left: `&T?` is an optional reference,
    // and `&dyn A + B?` an optional reference to `dyn A + B`.
    optional_type: $ => prec(PREC.cast, seq(choice($._type_no_bounds, $.dyn_type, $.impl_type), '?')),
    result_type: $ => prec.left(seq(field('ok', $._type), '!', field('error', $._type))),
    // `&T`, `&mut T`, `&a T`, `&a mut T`.
    reference_type: $ => prec.right(PREC.unary, choice(
      seq(
        '&',
        // `&_ ! E` is a reference to an inferred type: `'_` keeps its `'`.
        optional(field('lifetime', choice($.lifetime, $.lifetime_name))),
        optional('mut'),
        field('type', choice($._type_no_bounds, $.dyn_type, $.impl_type)),
      ),
      seq(
        '&',
        field('lifetime', $.lifetime_name),
        field('type', alias($._adjacent_qualified_type, $.qualified_type)),
      ),
    )),
    lifetime_name: $ => $.identifier,
    pointer_type: $ => prec.right(PREC.unary, seq(
      '*',
      choice('const', 'mut'),
      field('type', choice($._type_no_bounds, $.dyn_type, $.impl_type)),
    )),
    // Where a type and a value may both stand, `*const x` is the value, as
    // `&x` is: `[*const 1]` dereferences a `const` block.
    _pointer_type_only: $ => prec.right(PREC.unary, choice(
      seq('*', 'mut', field('type', choice($._type_no_bounds, $.dyn_type, $.impl_type))),
      seq('*', 'const', field('type', choice(
        $.dyn_type,
        $.impl_type,
        $.function_type,
        $.never_type,
        $.higher_ranked_type,
        alias($._reference_type_only, $.reference_type),
        alias($._pointer_type_only, $.pointer_type),
      ))),
    )),
    array_type: $ => seq('[', field('element', $._type), optional(seq(';', field('length', $._expression))), ']'),
    tuple_type: $ => seq('(', commaSep($._type), ')'),
    // Rust's qualifiers of a function pointer: a `repeat` of them would
    // take the `const` of `(const const 1)`.
    function_type: $ => prec.right(seq(
      optional('unsafe'),
      optional($.extern_modifier),
      'fn',
      seq(token.immediate('('), commaSep(seq(repeat($.attribute), choice($.parameter, $.variadic_parameter, $._type))), ')'),
      optional(seq('->', field('return_type', $._type_no_bounds))),
    )),
    higher_ranked_type: $ => prec.right(seq('for', $.type_parameters, field('type', $._type_no_bounds))),
    dyn_type: $ => prec.right(seq('dyn', $.bounds)),
    impl_type: $ => prec.right(seq('impl', $.bounds)),
    // `(T as Trait).Item`.
    qualified_type: $ => seq(
      '(', field('type', $._type), 'as', field('trait', $._type), ')',
      choice('.', '::'),
      field('name', $.identifier),
    ),
    // The same right after a word, as the formatter writes it:
    // `&a(T as Trait).Item`, `pub(T as Trait).Item`.
    _adjacent_qualified_type: $ => seq(
      token.immediate('('), field('type', $._type), 'as', field('trait', $._type), ')',
      choice('.', '::'),
      field('name', $.identifier),
    ),
    macro_type: $ => prec(PREC.field, seq($._bound_type, token.immediate('!'), $.token_tree)),

    // ---- Patterns ---------------------------------------------------------

    _pattern: $ => choice(
      $.identifier,
      $.self_type,
      '_',
      $.rest_pattern,
      $._literal_pattern,
      $.pattern_path,
      $.tuple_pattern,
      $.tuple_struct_pattern,
      $.struct_pattern,
      $.slice_pattern,
      $.reference_pattern,
      $.binding_pattern,
      $.captured_pattern,
      $.range_pattern,
      $.or_pattern,
      $.macro_pattern,
    ),
    // `Shape.Circle`, `Level::High`.
    pattern_path: $ => prec.left(choice(
      seq(
        choice($.identifier, $.self_type, $.self, $.crate, $.super),
        repeat1(seq(choice('.', '::'), $.identifier)),
      ),
      seq('::', $.identifier, repeat(seq(choice('.', '::'), $.identifier))),
    )),
    macro_pattern: $ => seq(choice($.identifier, $.pattern_path), token.immediate('!'), $.token_tree),
    rest_pattern: _ => '..',
    _literal_pattern: $ => choice($._literal, $.negative_literal),
    negative_literal: $ => seq('-', choice($.integer_literal, $.float_literal)),
    tuple_pattern: $ => seq('(', commaSep($._pattern), ')'),
    tuple_struct_pattern: $ => seq(
      field('type', choice($.identifier, $.pattern_path, $.self_type)),
      token.immediate('('),
      commaSep($._pattern),
      ')',
    ),
    struct_pattern: $ => seq(
      field('type', choice($.identifier, $.pattern_path, $.self_type)),
      '{',
      commaSep(seq(repeat($.attribute), choice($.field_pattern, $.rest_pattern))),
      '}',
    ),
    field_pattern: $ => choice(
      seq(
        optional('ref'),
        optional('mut'),
        field('name', $.identifier),
        optional(seq(':', field('pattern', $._pattern))),
      ),
      seq(field('name', $.integer_literal), ':', field('pattern', $._pattern)),
    ),
    slice_pattern: $ => seq('[', commaSep($._pattern), ']'),
    reference_pattern: $ => prec.right(seq('&', optional('mut'), $._pattern)),
    binding_pattern: $ => seq(choice(seq('ref', optional('mut')), 'mut'), $.identifier),
    // `&mut x @ p` is `&mut (x @ p)`, as in Rust.
    captured_pattern: $ => prec.right(1, seq(choice($.identifier, $.binding_pattern), '@', $._pattern)),
    range_pattern: $ => prec.right(PREC.range, choice(
      seq($._range_bound, '..', optional($._range_bound)),
      seq($._range_bound, '..=', $._range_bound),
      seq(choice('..', '..='), $._range_bound),
    )),
    _range_bound: $ => choice($._literal_pattern, $.identifier, $.pattern_path),
    or_pattern: $ => prec.left(-1, seq($._pattern, '|', $._pattern)),

    // ---- Statements -------------------------------------------------------------

    let_declaration: $ => prec.right(seq(
      'let',
      field('pattern', $._pattern),
      optional(seq(':', field('type', $._type))),
      optional(seq('=', field('value', $._expression))),
      optional(seq('else', field('alternative', $.block))),
    )),

    // ---- Expressions -----------------------------------------------------------

    _expression: $ => choice(
      $._literal,
      $.identifier,
      $.self,
      $.self_type,
      $.super,
      $.crate,
      alias('_', $.inferred),
      $.scoped_identifier,
      $.field_expression,
      $.implicit_field_expression,
      $.await_expression,
      $.call_expression,
      $.trailing_closure_call,
      $.index_expression,
      $.generic_function,
      $.struct_expression,
      $.unary_expression,
      $.reference_expression,
      $.raw_reference_expression,
      $.binary_expression,
      $.cast_expression,
      $.range_expression,
      $.try_expression,
      $.assignment_expression,
      $.compound_assignment_expression,
      $.closure_expression,
      $.if_expression,
      $.match_expression,
      $.while_expression,
      $.for_expression,
      $.loop_expression,
      $.labeled_block,
      $.unsafe_expression,
      $.async_block,
      $.do_block,
      $.const_block,
      $.return_expression,
      $.break_expression,
      $.continue_expression,
      $.parenthesized_expression,
      $.tuple_expression,
      $.unit_expression,
      $.array_expression,
      $.comprehension,
      $.macro_invocation,
    ),

    _literal: $ => choice(
      $.string_literal,
      $.char_literal,
      $.integer_literal,
      $.float_literal,
      $.boolean_literal,
    ),
    boolean_literal: _ => choice('true', 'false'),
    integer_literal: _ => token(seq(
      choice(/[0-9][0-9_]*/, /0x[0-9a-fA-F_]+/, /0b[01_]+/, /0o[0-7_]+/),
      optional(choice('u8', 'i8', 'u16', 'i16', 'u32', 'i32', 'u64', 'i64', 'u128', 'i128', 'isize', 'usize', 'f32', 'f64')),
    )),
    float_literal: _ => token(seq(
      /[0-9][0-9_]*/,
      choice(
        seq('.', /[0-9][0-9_]*/, optional(/[eE][+-]?[0-9_]+/)),
        /[eE][+-]?[0-9_]+/,
      ),
      optional(choice('f32', 'f64')),
    )),
    char_literal: _ => token(seq(
      optional('b'),
      "'",
      choice(/[^'\\\n]/, /\\[^xu]/, /\\x[0-9a-fA-F]{2}/, /\\u\{[0-9a-fA-F_]+\}/),
      "'",
    )),

    self: _ => 'self',
    super: _ => 'super',
    crate: _ => 'crate',

    // `a::b`, and `::a`: always a path.
    scoped_identifier: $ => prec(PREC.field, choice(
      seq(field('path', $._expression), '::', field('name', $.identifier)),
      seq('::', field('name', $.identifier)),
    )),
    _path: $ => choice($.identifier, $.self, $.super, $.crate, $.scoped_identifier, $.field_expression),

    // `a.b`: a path or member access, which only the spelling tells apart.
    field_expression: $ => prec(PREC.field, seq(
      field('value', $._expression),
      '.',
      field('field', choice($.identifier, alias(token.immediate(/[0-9]+/), $.integer_literal))),
    )),
    // `.name` where an argument starts: a closure of one parameter.
    implicit_field_expression: $ => prec(PREC.field, seq(
      '.',
      field('field', choice($.identifier, alias(token.immediate(/[0-9]+/), $.integer_literal))),
    )),
    await_expression: $ => prec(PREC.field, seq($._expression, '.', 'await')),

    call_expression: $ => choice(
      prec(PREC.call, seq(field('function', $._expression), field('arguments', $.arguments))),
      // `matches(x, Some(n) if n > 1)` is always the macro, and its second
      // argument is a pattern.
      prec(PREC.call, seq(
        field('function', alias($._matches_kw, $.identifier)),
        field('arguments', alias($._matches_arguments, $.arguments)),
      )),
    ),
    _matches_arguments: $ => seq(
      token.immediate('('),
      repeat($.attribute),
      $._expression,
      ',',
      $.guarded_pattern,
      optional(','),
      ')',
    ),
    arguments: $ => seq(
      token.immediate('('),
      optional(choice(
        elements1($, seq(repeat($.attribute), $._argument)),
        // `vec(0u8; 16)`.
        seq($._expression, ';', $._expression),
      )),
      ')',
    ),
    _argument: $ => choice($._expression, $._pattern_only, $.comprehension_body),
    // `Some(n) if n > 1` in `matches(x, Some(n) if n > 1)`.
    guarded_pattern: $ => seq($._pattern, optional(seq('if', $._condition))),

    // `f(x) y => ...`: the closure is the last argument.
    trailing_closure_call: $ => prec.right(PREC.closure, seq(
      field('function', choice(
        $.identifier,
        $.self,
        $.self_type,
        $.implicit_field_expression,
        $.field_expression,
        $.scoped_identifier,
        $.call_expression,
        $.index_expression,
        $.generic_function,
      )),
      field('closure', $.closure_expression),
    )),

    index_expression: $ => prec(PREC.call, seq(
      field('value', $._expression),
      token.immediate('['),
      commaSep1($._index_element),
      ']',
    )),
    // `name::[4]()`.
    generic_function: $ => prec(PREC.call, seq(
      field('function', $._expression),
      '::',
      token.immediate('['),
      commaSep1($._index_element),
      ']',
    )),

    // Generic arguments are read as expressions (`Vec[u8].new()` and
    // `items[0]` are one shape). These are the types that no expression
    // looks like: `into[Box[dyn Error]]()`, `size_of[*const u8]()`,
    // `leak[&static str]()`, `collect[Vec[u8] ! Error]()`.
    _index_element: $ => choice($._expression, $._type_only),
    _type_only: $ => choice(
      $.never_type,
      $.higher_ranked_type,
      $.dyn_type,
      $.impl_type,
      alias($._pointer_type_only, $.pointer_type),
      $.function_type,
      $.const_argument,
      alias("'_", $.lifetime),
      alias($._reference_type_only, $.reference_type),
      alias($._result_type_only, $.result_type),
    ),
    _reference_type_only: $ => prec.right(PREC.unary, choice(
      seq('&', field('lifetime', $.lifetime), optional('mut'), field('type', $._type)),
      seq('&', field('lifetime', alias($._name, $.lifetime_name)), optional('mut'), field('type', $._type)),
      // `&raw mut dyn Iterator`, for a lifetime named `raw`.
      seq('&', field('lifetime', alias($._raw_kw, $.lifetime_name)), 'mut', field('type', choice(
        $.dyn_type,
        $.impl_type,
        $.function_type,
        alias($._reference_type_only, $.reference_type),
      ))),
      seq('&', optional('mut'), field('type', choice(
        $.dyn_type,
        $.impl_type,
        $.function_type,
        alias($._reference_type_only, $.reference_type),
      ))),
    )),
    _result_type_only: $ => prec.left(PREC.range, seq(
      field('ok', $._expression),
      '!',
      field('error', choice($._expression, $._type_only)),
    )),

    // The name is a path: `match *x {}` is not `*(x {})`.
    struct_expression: $ => seq(
      field('name', choice(
        $.identifier,
        $.self_type,
        $.field_expression,
        $.scoped_identifier,
        $.index_expression,
        $.generic_function,
      )),
      field('body', $.field_initializer_list),
    ),
    field_initializer_list: $ => seq(
      '{',
      elements($, seq(repeat($.attribute), choice($.field_initializer, $.base_field_initializer))),
      '}',
    ),
    // `ref` and `mut`: the parameters of a closure are read as values.
    field_initializer: $ => seq(
      optional('ref'),
      optional('mut'),
      field('field', choice($.identifier, $.integer_literal)),
      optional(seq(':', field('value', choice($._expression, $._pattern_only)))),
    ),
    base_field_initializer: $ => seq('..', optional($._expression)),

    unary_expression: $ => prec(PREC.unary, seq(choice('-', '*', '!'), $._expression)),
    reference_expression: $ => prec(PREC.unary, choice(
      seq('&', optional('mut'), field('value', choice($._expression, alias($._ref_binding, $.binding_pattern)))),
      seq('&', 'mut', field('value', alias($._mut_binding, $.binding_pattern))),
      seq('&', field('value', alias($._named_trailing_call, $.trailing_closure_call))),
    )),
    // Where a type may stand too, `&f _` may be a reference type with the
    // lifetime `f`: both read the name the same way until `=>` tells them
    // apart, as in `(&f _ => 1)`. A closure after a bare name starts with
    // a name, `_` or `move` (spec 7).
    _name: $ => $.identifier,
    _named_trailing_call: $ => prec.right(PREC.closure, seq(
      field('function', $._name),
      field('closure', alias($._bare_closure, $.closure_expression)),
    )),
    _bare_closure: $ => prec.right(PREC.closure, seq(
      choice(
        field('parameters', choice($.identifier, alias('_', $.inferred))),
        seq(
          'move',
          field('parameters', choice(
            $.identifier,
            alias('_', $.inferred),
            $.parenthesized_expression,
            $.tuple_expression,
            $.unit_expression,
          )),
          optional(seq('->', field('return_type', $._type))),
        ),
      ),
      '=>',
      field('body', choice($._expression, $.block)),
    )),
    // `&ref x` and `&mut mut x` in a closure's parameters. `&mut x` is a
    // reference to `x`.
    _ref_binding: $ => seq('ref', optional('mut'), $.identifier),
    _mut_binding: $ => seq('mut', $.identifier),
    // `&raw const x`, `&raw mut x`. `raw` is a name anywhere else.
    raw_reference_expression: $ => prec(PREC.unary, seq(
      '&',
      alias($._raw_kw, 'raw'),
      choice('const', 'mut'),
      field('value', $._expression),
    )),

    binary_expression: $ => {
      const table = [
        [PREC.or, 'or'],
        [PREC.and, 'and'],
        [PREC.compare, choice('==', '!=', '<', '<=', '>', '>=')],
        [PREC.bitor, '|'],
        [PREC.bitxor, '^'],
        [PREC.bitand, '&'],
        [PREC.shift, choice('<<', '>>')],
        [PREC.add, choice('+', '-')],
        [PREC.mul, choice('*', '/', '%')],
      ];
      return choice(
        prec(PREC.not, seq(field('operator', 'not'), field('right', $._expression))),
        // The right side of `|>` is a path or a call of one, and may end in
        // `?` or `.await`: in `if let Some(n) = text |> parse and n > 0` the
        // pipe ends at `and`.
        prec.left(PREC.pipe, seq(field('left', $._expression), field('operator', '|>'), field('right', $._pipe_target))),
        ...table.map(([precedence, operator]) => prec.left(precedence, seq(
          field('left', $._expression),
          field('operator', operator),
          field('right', $._expression),
        ))),
      );
    },

    cast_expression: $ => prec.left(PREC.cast, seq(field('value', $._expression), 'as', field('type', $._type_no_bounds))),

    range_expression: $ => choice(
      prec.left(PREC.range, seq($._expression, choice('..', '..='), $._expression)),
      // `..[1, 2]`, `0..(n)`: brackets right after `..` start its end. The
      // scanner marks them, for a `..` that ends the range would take them
      // as an index or a call of it.
      prec.left(PREC.range, seq($._expression, '..', $._range_end_mark, $._expression)),
      // `1.. if x > 2` in a comprehension: what follows may be a clause.
      prec.dynamic(-1, prec(PREC.range, seq($._expression, '..'))),
      prec.right(PREC.range, seq(choice('..', '..='), $._expression)),
      prec.right(PREC.range, seq('..', $._range_end_mark, $._expression)),
      prec.dynamic(-1, prec(PREC.range, '..')),
    ),

    try_expression: $ => prec(PREC.try, seq($._expression, '?')),
    // The rules of a pipe's right side are their own, so that the parser
    // never has to choose between them and an expression's. What comes
    // after a part of it goes on with it, not with the whole pipe.
    _pipe_target: $ => choice(
      $._pipe_path,
      alias($._pipe_call, $.call_expression),
      alias($._pipe_trailing, $.trailing_closure_call),
      alias($._pipe_try, $.try_expression),
      alias($._pipe_await, $.await_expression),
    ),
    _pipe_path: $ => choice(
      $.identifier,
      $.self,
      $.self_type,
      $.super,
      $.crate,
      alias($._pipe_field, $.field_expression),
      alias($._pipe_scoped, $.scoped_identifier),
      alias($._pipe_index, $.index_expression),
      alias($._pipe_generic, $.generic_function),
    ),
    _pipe_field: $ => prec(PREC.field, seq(
      field('value', $._pipe_path),
      '.',
      field('field', choice($.identifier, alias(token.immediate(/[0-9]+/), $.integer_literal))),
    )),
    _pipe_scoped: $ => prec(PREC.field, choice(
      seq(field('path', $._pipe_path), '::', field('name', $.identifier)),
      seq('::', field('name', $.identifier)),
    )),
    _pipe_index: $ => prec(PREC.field, seq(
      field('value', $._pipe_path), token.immediate('['), commaSep1($._index_element), ']',
    )),
    _pipe_generic: $ => prec(PREC.field, seq(
      field('function', $._pipe_path), '::', token.immediate('['), commaSep1($._index_element), ']',
    )),
    _pipe_call: $ => prec(PREC.field, seq(field('function', $._pipe_path), field('arguments', $.arguments))),
    // `x |> retry(3) n => n * 2`: a call with a trailing closure.
    _pipe_trailing: $ => prec.right(PREC.closure, seq(
      field('function', choice($._pipe_path, alias($._pipe_call, $.call_expression))),
      field('closure', $.closure_expression),
    )),
    _pipe_try: $ => prec(PREC.field, seq($._pipe_target, '?')),
    _pipe_await: $ => prec(PREC.field, seq($._pipe_target, '.', 'await')),

    assignment_expression: $ => prec.right(PREC.assign, seq(
      field('left', $._expression),
      '=',
      field('right', $._expression),
    )),
    compound_assignment_expression: $ => prec.right(PREC.assign, seq(
      field('left', $._expression),
      field('operator', choice('+=', '-=', '*=', '/=', '%=', '&=', '|=', '^=', '<<=', '>>=')),
      field('right', $._expression),
    )),

    // The parameters are read as an expression: `(a, b)` is a tuple until
    // `=>` says otherwise. What a parameter may be and a value may not
    // (`x: u8`, `mut x`) is allowed inside parentheses for this.
    closure_expression: $ => prec.right(PREC.closure, seq(
      optional('async'),
      optional('move'),
      field('parameters', choice(
        $.identifier,
        alias('_', $.inferred),
        $.parenthesized_expression,
        $.tuple_expression,
        $.unit_expression,
      )),
      optional(seq('->', field('return_type', $._type))),
      '=>',
      field('body', choice($._expression, $.block)),
    )),
    // The parameters of a closure are read as values, and the patterns
    // that are none go where an element goes: `(Some(ref x), y @ 1..) => x`.
    _element: $ => choice($._expression, $._pattern_only, $.typed_parameter, $._type_only),
    _pattern_only: $ => choice($.binding_pattern, $.captured_pattern),
    typed_parameter: $ => seq(
      field('pattern', choice($._expression, $._pattern_only)),
      ':',
      field('type', $._type),
    ),

    // `if c` + block, or `if c then a else b` on a line.
    if_expression: $ => prec.right(PREC.flow, seq(
      'if',
      field('condition', $._condition),
      choice(
        seq(
          field('consequence', $.block),
          optional(seq('else', field('alternative', choice($.block, $.if_expression)))),
        ),
        seq(
          'then',
          field('consequence', $._expression),
          optional(seq('else', field('alternative', $._expression))),
        ),
      ),
    )),
    // A condition may bind: `if let Some(x) = a and x > 1`.
    _condition: $ => choice($._expression, $.let_condition, $.let_chain),
    let_condition: $ => seq(
      'let',
      field('pattern', $._pattern),
      '=',
      field('value', choice(prec.left(PREC.and, $._expression), alias($._let_range, $.range_expression))),
    ),
    // `if let r = 0..n and n > 2`: the end of the range ends before `and`,
    // and a range without one before `if`: `(x for x in xs if let _ = .. if c)`.
    _let_range: $ => prec.left(PREC.and, choice(
      seq($._expression, choice('..', '..='), $._expression),
      seq($._expression, '..', $._range_end_mark, $._expression),
      seq($._expression, '..'),
      seq(choice('..', '..='), $._expression),
      seq('..', $._range_end_mark, $._expression),
      '..',
    )),
    let_chain: $ => prec.left(PREC.and, choice(
      seq($.let_chain, 'and', $.let_condition),
      seq($.let_chain, 'and', $._expression),
      seq($.let_condition, 'and', $._expression),
      seq($.let_condition, 'and', $.let_condition),
      seq($._expression, 'and', $.let_condition),
    )),

    match_expression: $ => prec.right(PREC.flow, seq(
      'match',
      field('value', $._expression),
      field('body', choice($.match_block, $.empty_match_block)),
    )),
    empty_match_block: _ => seq('{', '}'),
    match_block: $ => seq($._indent, repeat1(seq($._match_line, $._newline)), $._dedent),
    _match_line: $ => choice(seq(repeat1($.attribute), optional($.match_arm)), $.match_arm),
    match_arm: $ => seq(
      field('pattern', $._pattern),
      optional(seq('if', field('guard', $._condition))),
      '->',
      field('value', choice($._expression, $.block)),
    ),

    _label: $ => seq(field('label', $.identifier), ':'),
    while_expression: $ => prec.right(PREC.flow, seq(
      optional($._label),
      'while',
      field('condition', $._condition),
      field('body', $.block),
    )),
    for_expression: $ => prec.right(PREC.flow, seq(
      optional($._label),
      'for',
      field('pattern', $._pattern),
      'in',
      field('value', $._expression),
      field('body', $.block),
    )),
    loop_expression: $ => prec.right(PREC.flow, seq(optional($._label), 'loop', field('body', $.block))),
    labeled_block: $ => seq($._label, 'do', field('body', $.block)),

    unsafe_expression: $ => prec.right(PREC.flow, seq('unsafe', choice($._expression, $.block))),
    async_block: $ => prec.right(PREC.flow, seq('async', optional('move'), $.block)),
    do_block: $ => seq('do', $.block),
    const_block: $ => prec.right(PREC.flow, seq('const', choice($._expression, $.block))),

    // Without a value, `return` and `break` end before a comprehension's
    // next clause: `vec(return for x in xs)`.
    return_expression: $ => choice(
      prec.right(PREC.flow, seq('return', $._expression)),
      prec.dynamic(-1, prec(PREC.flow, 'return')),
    ),
    break_expression: $ => choice(
      prec.right(PREC.flow, seq('break', $._expression)),
      // A label is read as a value is, until what follows tells them
      // apart: `break outer &mut x`. Where both read, the value is likelier.
      prec.dynamic(-1, prec.right(PREC.flow, seq('break', field('label', $._break_label), $._expression))),
      prec.dynamic(-1, prec(PREC.flow, seq('break', optional(field('label', $.identifier))))),
    ),
    _break_label: $ => $.identifier,
    continue_expression: $ => prec.right(PREC.flow, seq('continue', optional($.identifier))),

    parenthesized_expression: $ => seq('(', $._element, ')'),
    tuple_expression: $ => seq(
      '(',
      seq(repeat($.attribute), $._element),
      choice(
        seq(',', elements($, seq(repeat($.attribute), $._element))),
        seq($._block_end, elements1($, seq(repeat($.attribute), $._element))),
      ),
      ')',
    ),
    unit_expression: _ => seq('(', ')'),
    array_expression: $ => seq(
      '[',
      optional(choice(
        elements1($, seq(repeat($.attribute), $._expression)),
        seq($._index_element, ';', $._expression),
      )),
      ']',
    ),

    // `(x * x for x in xs if x > 0)`, and without its own parentheses as
    // the only argument of a call.
    comprehension: $ => seq('(', $.comprehension_body, ')'),
    comprehension_body: $ => seq(
      optional('move'),
      field('element', $._expression),
      repeat1($.for_clause),
    ),
    for_clause: $ => prec.right(seq(
      'for',
      field('pattern', $._pattern),
      'in',
      field('value', $._expression),
      repeat($.if_clause),
    )),
    if_clause: $ => seq('if', field('condition', $._condition)),

    macro_invocation: $ => prec.right(PREC.call, seq(
      field('macro', $._expression),
      token.immediate('!'),
      optional(choice($.arguments, $.macro_list, $.token_tree, $.raw_text)),
    )),
    macro_list: $ => seq(
      token.immediate('['),
      optional(choice(
        elements1($, seq(repeat($.attribute), $._expression)),
        seq($._expression, ';', $._expression),
      )),
      ']',
    ),
  },
});
