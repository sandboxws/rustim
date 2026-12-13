// The parts of Rustim that a grammar cannot describe:
//
// - line ends, indents and dedents (docs/spec.md, "Layout");
// - strings, whose format braces may hold quotes of their own;
// - block comments, which nest;
// - the raw text of a `rust` block or of a macro body written as a block;
// - four words that are keywords only where they start an item
//   (`test "..."`, `rust`, `union Name`, `safe fn`);
// - the `*` of `*const T` and `*mut T`, which is not a dereference.

#include "tree_sitter/alloc.h"
#include "tree_sitter/parser.h"

#include <string.h>

enum TokenType {
  NEWLINE,
  INDENT,
  DEDENT,
  STRING_LITERAL,
  RAW_TEXT,
  TEST_KW,
  RUST_KW,
  UNION_KW,
  SAFE_KW,
  BLOCK_END,
  POINTER_STAR,
  BLOCK_COMMENT,
  ERROR_SENTINEL,
};

#define MAX_DEPTH 100
#define NO_LINE 0xffff

// What the token before was, where the next one depends on it.
enum Last { NOTHING, DEDENT_GIVEN, COMMENT_GIVEN };

typedef struct {
  uint16_t indents[MAX_DEPTH];
  uint8_t depth;
  // The parser keeps this state only when the scanner gives a token, so
  // `last` stays set while tokens of the grammar are read. `column` is
  // where the token ended: it tells whether `last` is still the last one.
  uint8_t last;
  uint16_t column;
  // After a comment that started a line: the indentation of that line,
  // which is the indentation of the code after the comment.
  uint16_t line_indent;
} Scanner;

static inline void advance(TSLexer *lexer) { lexer->advance(lexer, false); }
static inline void skip(TSLexer *lexer) { lexer->advance(lexer, true); }

static inline bool is_word(int32_t c) {
  return c == '_' || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c >= 0x80;
}

static uint16_t top(const Scanner *scanner) { return scanner->depth ? scanner->indents[scanner->depth - 1] : 0; }

void *tree_sitter_rustim_external_scanner_create(void) {
  Scanner *scanner = ts_calloc(1, sizeof(Scanner));
  return scanner;
}

void tree_sitter_rustim_external_scanner_destroy(void *payload) { ts_free(payload); }

static unsigned put(char *buffer, unsigned size, uint16_t value) {
  buffer[size] = (char)(value & 0xff);
  buffer[size + 1] = (char)(value >> 8);
  return size + 2;
}

static uint16_t get(const char *buffer, unsigned at) {
  return (uint16_t)((uint8_t)buffer[at] | ((uint8_t)buffer[at + 1] << 8));
}

#define HEADER 5

unsigned tree_sitter_rustim_external_scanner_serialize(void *payload, char *buffer) {
  Scanner *scanner = payload;
  unsigned size = 0;
  buffer[size++] = (char)scanner->last;
  size = put(buffer, size, scanner->column);
  size = put(buffer, size, scanner->line_indent);
  for (uint8_t i = 0; i < scanner->depth && size + 2 <= TREE_SITTER_SERIALIZATION_BUFFER_SIZE; i++) {
    size = put(buffer, size, scanner->indents[i]);
  }
  return size;
}

void tree_sitter_rustim_external_scanner_deserialize(void *payload, const char *buffer, unsigned length) {
  Scanner *scanner = payload;
  scanner->depth = 0;
  scanner->last = NOTHING;
  scanner->column = 0;
  scanner->line_indent = NO_LINE;
  if (length < HEADER) {
    return;
  }
  scanner->last = (uint8_t)buffer[0];
  scanner->column = get(buffer, 1);
  scanner->line_indent = get(buffer, 3);
  for (unsigned i = HEADER; i + 1 < length && scanner->depth < MAX_DEPTH; i += 2) {
    scanner->indents[scanner->depth++] = get(buffer, i);
  }
}

// ---- Strings ----------------------------------------------------------------

// The braces of a format string hold code, which may have quotes of its
// own: `"{lookup("key")} items"`. Rustim reads a format string that way if
// the whole of it can be read that way, with each `{...}` on one line; if
// not, the string ends at its first quote (`format_string_end` in
// crates/rustim/src/lexer.rs).
//
// Which strings are format strings depends on where they stand, which is
// not known here, so every string is tried. `mark_end` is what makes it
// possible: the end is marked at the first quote, the reading goes on, and
// the mark is moved if the other reading works out.

static bool is_line_end(TSLexer *lexer) { return lexer->eof(lexer) || lexer->lookahead == '\n'; }

// Read a string of the code inside braces, after its opening quote.
static bool inner_string(TSLexer *lexer) {
  while (!is_line_end(lexer)) {
    int32_t c = lexer->lookahead;
    advance(lexer);
    if (c == '"') {
      return true;
    }
    if (c == '\\' && !is_line_end(lexer)) {
      advance(lexer);
    }
  }
  return false;
}

// After a `{` in a string: read the code up to its `}`. False if this is
// not code after all. `marked` says the string's first quote was seen, and
// its end by the plain reading is marked.
static bool braces(TSLexer *lexer, bool *marked) {
  // Code does not start with a space.
  if (lexer->lookahead == ' ') {
    return false;
  }
  bool first = true;
  int depth = 0;
  while (!is_line_end(lexer)) {
    int32_t c = lexer->lookahead;
    advance(lexer);
    if (c == '\'') {
      // A character of the code: `'"'`, `'\''`, `'\u{1F600}'`.
      if (lexer->lookahead == '\\') {
        advance(lexer);
        while (!is_line_end(lexer) && lexer->lookahead != '\'') {
          advance(lexer);
        }
        if (lexer->lookahead == '\'') {
          advance(lexer);
        }
        first = false;
        continue;
      }
      if (is_line_end(lexer)) {
        break;
      }
      int32_t inside = lexer->lookahead;
      advance(lexer);
      if (lexer->lookahead == '\'') {
        advance(lexer);
        first = false;
        continue;
      }
      // Not a character: a lifetime, or an apostrophe. Look at what came
      // after it on its own.
      c = inside;
    }
    if (c == '"') {
      if (!*marked) {
        lexer->mark_end(lexer);
        *marked = true;
      }
      // `"{"` is a string that holds a brace: what follows it is not text.
      int32_t after = lexer->lookahead;
      if (first && (is_line_end(lexer) || after == ')' || after == ',' || after == ']' || after == ' ' || after == ';' || after == '.')) {
        return false;
      }
      if (!inner_string(lexer)) {
        return false;
      }
    } else if (c == '(' || c == '[' || c == '{') {
      depth++;
    } else if (c == ')' || c == ']') {
      if (depth == 0) {
        return false;
      }
      depth--;
    } else if (c == '}') {
      if (depth == 0) {
        return true;
      }
      depth--;
    } else if (c == '\\' && !is_line_end(lexer)) {
      advance(lexer);
    }
    first = false;
  }
  // The line ended inside the braces.
  return false;
}

// Read to the end of a string whose opening quote was read, and mark it.
static bool rest_of_string(TSLexer *lexer) {
  bool nested = true;
  bool marked = false;
  while (!lexer->eof(lexer)) {
    int32_t c = lexer->lookahead;
    advance(lexer);
    if (c == '"') {
      lexer->mark_end(lexer);
      return true;
    }
    if (c == '\\' && !lexer->eof(lexer)) {
      advance(lexer);
    } else if (c == '{' && nested) {
      if (lexer->lookahead == '{') {
        advance(lexer);
      } else if (!braces(lexer, &marked)) {
        // Not a format string: it ends at its first quote.
        if (marked) {
          return true;
        }
        nested = false;
      }
    }
  }
  return marked;
}

// A string with its prefix: `"..."`, `f"..."`, `b"..."`, `c"..."`,
// `r"..."`, `r#"..."#`, `br"..."`, `cr"..."`. `raw` says an `r` was read.
static bool string(TSLexer *lexer, bool raw) {
  if (raw) {
  } else if (lexer->lookahead == 'b' || lexer->lookahead == 'c') {
    advance(lexer);
    if (lexer->lookahead == 'r') {
      raw = true;
      advance(lexer);
    }
  } else if (lexer->lookahead == 'f') {
    advance(lexer);
  }
  if (raw) {
    unsigned hashes = 0;
    while (lexer->lookahead == '#') {
      hashes++;
      advance(lexer);
    }
    if (lexer->lookahead != '"') {
      return false;
    }
    advance(lexer);
    while (!lexer->eof(lexer)) {
      int32_t c = lexer->lookahead;
      advance(lexer);
      if (c != '"') {
        continue;
      }
      unsigned seen = 0;
      while (seen < hashes && lexer->lookahead == '#') {
        seen++;
        advance(lexer);
      }
      if (seen == hashes) {
        lexer->mark_end(lexer);
        return true;
      }
    }
    return false;
  }
  if (lexer->lookahead != '"') {
    return false;
  }
  advance(lexer);
  return rest_of_string(lexer);
}

// ---- Words --------------------------------------------------------------------

// Whether the text here is `text` as a whole word. Reads it.
static bool starts_with_word(TSLexer *lexer, const char *text) {
  for (const char *c = text; *c; c++) {
    if (lexer->lookahead != (int32_t)*c) {
      return false;
    }
    advance(lexer);
  }
  return !is_word(lexer->lookahead);
}

static void spaces(TSLexer *lexer) {
  while (lexer->lookahead == ' ' || lexer->lookahead == '\t') {
    advance(lexer);
  }
}

// The keywords of Rustim (`KEYWORDS` in crates/rustim/src/parser/mod.rs).
static const char *const KEYWORDS[] = {
  "fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "trait", "impl", "type", "const",
  "static", "if", "then", "else", "match", "for", "in", "while", "loop", "break", "continue",
  "return", "and", "or", "not", "as", "async", "await", "move", "unsafe", "where", "dyn", "true",
  "false", "do",
};

// Whether the word ahead is a keyword. Reads it.
static bool keyword_ahead(TSLexer *lexer) {
  char word[16];
  size_t length = 0;
  while (is_word(lexer->lookahead)) {
    if (lexer->lookahead > 127 || length == sizeof word - 1) {
      return false;
    }
    word[length++] = (char)lexer->lookahead;
    advance(lexer);
  }
  word[length] = 0;
  for (size_t i = 0; i < sizeof KEYWORDS / sizeof KEYWORDS[0]; i++) {
    if (strcmp(word, KEYWORDS[i]) == 0) {
      return true;
    }
  }
  return false;
}

// A word that is a keyword only here. `read` is its first letter if that
// was read already, or 0.
static bool soft_keyword(TSLexer *lexer, const bool *valid, int32_t read) {
  int32_t first = read ? read : lexer->lookahead;
  enum TokenType found;
  switch (first) {
    case 't':
      // `test "description"`, or `test r"description"`.
      if (!valid[TEST_KW] || !starts_with_word(lexer, read ? "est" : "test")) {
        return false;
      }
      lexer->mark_end(lexer);
      spaces(lexer);
      if (lexer->lookahead == 'r') {
        lexer->advance(lexer, false);
        if (lexer->lookahead != '"' && lexer->lookahead != '#') {
          return false;
        }
      } else if (lexer->lookahead != '"') {
        return false;
      }
      found = TEST_KW;
      break;
    case 'r': {
      // `rust` alone on its line, maybe with a comment, and followed by
      // lines deeper than it: otherwise it is the name `rust`.
      uint32_t column = lexer->get_column(lexer) - (read ? 1 : 0);
      if (!valid[RUST_KW] || !starts_with_word(lexer, read ? "ust" : "rust")) {
        return false;
      }
      lexer->mark_end(lexer);
      spaces(lexer);
      if (lexer->lookahead != '\n' && lexer->lookahead != '\r' && lexer->lookahead != '/' && !lexer->eof(lexer)) {
        return false;
      }
      while (lexer->lookahead != '\n' && !lexer->eof(lexer)) {
        advance(lexer);
      }
      uint32_t deeper = 0;
      while (!lexer->eof(lexer)) {
        advance(lexer);  // the '\n'
        uint32_t indent = 0;
        while (lexer->lookahead == ' ') {
          indent++;
          advance(lexer);
        }
        if (lexer->lookahead == '\r') {
          advance(lexer);
        }
        if (lexer->lookahead == '\n') {
          continue;
        }
        deeper = !lexer->eof(lexer) && indent > column;
        break;
      }
      if (!deeper) {
        return false;
      }
      found = RUST_KW;
      break;
    }
    case 'u':
      // `union Name`. Before a keyword `union` is a name: `union as u64`.
      if (!valid[UNION_KW] || !starts_with_word(lexer, "union")) {
        return false;
      }
      lexer->mark_end(lexer);
      if (lexer->lookahead != ' ') {
        return false;
      }
      spaces(lexer);
      if (!is_word(lexer->lookahead) || (lexer->lookahead >= '0' && lexer->lookahead <= '9')) {
        return false;
      }
      if (keyword_ahead(lexer)) {
        return false;
      }
      found = UNION_KW;
      break;
    case 's':
      // `safe fn`, `safe static`.
      if (!valid[SAFE_KW] || !starts_with_word(lexer, "safe")) {
        return false;
      }
      lexer->mark_end(lexer);
      spaces(lexer);
      if (lexer->lookahead != 'f' && lexer->lookahead != 's') {
        return false;
      }
      found = SAFE_KW;
      break;
    default:
      return false;
  }
  lexer->result_symbol = found;
  return true;
}

// ---- Raw text and comments ----------------------------------------------------

// The rest of this line and the lines after it that are indented deeper
// than `base`: the body of `rust`, or of `name!`. Blank lines inside it
// are part of it.
static void raw_text(TSLexer *lexer, uint16_t base) {
  for (;;) {
    while (!lexer->eof(lexer) && lexer->lookahead != '\n') {
      advance(lexer);
    }
    lexer->mark_end(lexer);
    uint16_t indent = 0;
    for (;;) {
      if (lexer->eof(lexer)) {
        return;
      }
      int32_t c = lexer->lookahead;
      if (c == '\n') {
        indent = 0;
      } else if (c == ' ' || c == '\t') {
        indent++;
      } else if (c != '\r') {
        break;
      }
      advance(lexer);
    }
    if (indent <= base) {
      return;
    }
  }
}

// The rest of a block comment, after its `/`. Comments nest.
static void block_comment(TSLexer *lexer) {
  advance(lexer);
  int depth = 1;
  while (!lexer->eof(lexer) && depth > 0) {
    int32_t c = lexer->lookahead;
    advance(lexer);
    if (c == '/' && lexer->lookahead == '*') {
      advance(lexer);
      depth++;
    } else if (c == '*' && lexer->lookahead == '/') {
      advance(lexer);
      depth--;
    }
  }
  lexer->mark_end(lexer);
}

// ---- Layout ---------------------------------------------------------------------

// What comes next, looking past blank space, and line comments if asked.
typedef struct {
  bool line_ended;     // a line break was passed on the way
  bool at_end;         // there is no more text
  bool consumed;       // text was read on the way: no other token can start here
  bool block_comment;  // a block comment starts here, and its `/` was read
  uint16_t indent;
  int32_t first;       // the first character
} Next;

// Blank space is skipped, so that a token can start after it. A comment is
// not: it is a token of its own, and from the first one on the text is only
// looked at.
static Next look_ahead(TSLexer *lexer, bool past_comments) {
  Next next = {false, false, false, false, 0, 0};
  uint16_t indent = 0;
  bool counting = false;
  for (;;) {
    if (lexer->eof(lexer)) {
      next.line_ended = true;
      next.at_end = true;
      return next;
    }
    int32_t c = lexer->lookahead;
    if (c == '\n') {
      next.line_ended = true;
      indent = 0;
      counting = true;
    } else if (c == ' ' || c == '\t') {
      if (counting) {
        indent++;
      }
    } else if (c == '/') {
      next.indent = indent;
      next.first = c;
      advance(lexer);
      if (lexer->lookahead == '*') {
        next.block_comment = true;
        return next;
      }
      next.consumed = true;
      if (lexer->lookahead != '/' || !past_comments) {
        return next;
      }
      while (!lexer->eof(lexer) && lexer->lookahead != '\n') {
        advance(lexer);
      }
      continue;
    } else if (c != '\r') {
      break;
    }
    if (next.consumed) {
      advance(lexer);
    } else {
      skip(lexer);
    }
  }
  next.indent = indent;
  next.first = lexer->lookahead;
  return next;
}

// Whether the line that starts here goes on with the statement before it:
// it starts with `.`, `|>`, `and`, `or`, `where` or `then`. With `follows`,
// also `else`. `read` is set to the first character if text was read.
static bool continues(TSLexer *lexer, bool follows, int32_t *read) {
  int32_t c = lexer->lookahead;
  switch (c) {
    case '.':
      *read = c;
      advance(lexer);
      return lexer->lookahead != '.';
    case '|':
      *read = c;
      advance(lexer);
      return lexer->lookahead == '>';
    case 'a':
      *read = c;
      return starts_with_word(lexer, "and");
    case 'o':
      *read = c;
      return starts_with_word(lexer, "or");
    case 'w':
      *read = c;
      return starts_with_word(lexer, "where");
    case 'e':
      if (!follows) {
        return false;
      }
      *read = c;
      return starts_with_word(lexer, "else");
    case 't':
      // `then`, and not `test`, which is looked at later.
      *read = c;
      advance(lexer);
      return lexer->lookahead == 'h' && starts_with_word(lexer, "hen");
    default:
      return false;
  }
}

static bool give(TSLexer *lexer, enum TokenType token) {
  lexer->result_symbol = token;
  return true;
}

static bool give_dedent(Scanner *scanner, TSLexer *lexer, uint16_t column) {
  scanner->depth--;
  scanner->last = DEDENT_GIVEN;
  scanner->column = column;
  return give(lexer, DEDENT);
}

bool tree_sitter_rustim_external_scanner_scan(void *payload, TSLexer *lexer, const bool *valid) {
  Scanner *scanner = payload;
  bool recovering = valid[ERROR_SENTINEL];
  bool layout = valid[NEWLINE] || valid[INDENT] || valid[DEDENT] || valid[RAW_TEXT];

  uint16_t column = scanner->last != NOTHING || valid[DEDENT] ? (uint16_t)lexer->get_column(lexer) : 0;
  uint8_t last = scanner->column == column ? scanner->last : NOTHING;
  uint16_t line_indent = last == COMMENT_GIVEN ? scanner->line_indent : NO_LINE;
  scanner->last = NOTHING;
  scanner->line_indent = NO_LINE;

  // Between the elements of a list in brackets, the end of a block stands
  // for the comma: `Point {\n  x: match n\n    0 -> 1\n  y: 2 }`.
  bool block_end = last == DEDENT_GIVEN && valid[BLOCK_END] && !recovering;

  // A token of the layout has no text: it ends here, where it starts.
  lexer->mark_end(lexer);
  Next next = look_ahead(lexer, layout || block_end);
  if (line_indent != NO_LINE && !next.line_ended) {
    // The code after a comment that started the line.
    next.line_ended = true;
    next.indent = line_indent;
  }
  uint16_t current = top(scanner);
  int32_t c = next.first;
  int32_t read = 0;

  // After `rust` or `name!`: deeper lines are its body, as they are.
  if (valid[RAW_TEXT] && !recovering && next.line_ended && !next.at_end && next.indent > current) {
    raw_text(lexer, current);
    return give(lexer, RAW_TEXT);
  }

  // A block comment comes before what follows it is looked at.
  if (next.block_comment) {
    if (next.consumed) {
      return false;
    }
    block_comment(lexer);
    scanner->last = COMMENT_GIVEN;
    scanner->column = (uint16_t)lexer->get_column(lexer);
    scanner->line_indent = next.line_ended ? next.indent : NO_LINE;
    return give(lexer, BLOCK_COMMENT);
  }

  // Not where the element goes on (`else`, `.method()`), or the list ends.
  // Nor where a comprehension's clauses follow its element:
  // `(loop\n  break x * 2\nfor x in xs)`.
  if (block_end && next.line_ended && !next.at_end) {
    if (c == ',' || c == ';' || c == ')' || c == ']' || c == '}' || next.first == '/' || continues(lexer, true, &read)) {
      return false;
    }
    if (c == 'f' && starts_with_word(lexer, "for")) {
      return false;
    }
    return give(lexer, BLOCK_END);
  }

  if (layout && next.line_ended) {
    if (!next.at_end && next.indent >= current && (valid[NEWLINE] || valid[INDENT]) && next.first != '/') {
      // `else` goes on with an `if` of this block, not of a block inside it.
      bool follows = next.indent == current || !valid[INDENT];
      if (continues(lexer, follows, &read)) {
        return false;
      }
    }
    if (valid[INDENT] && !next.at_end && next.indent > current && scanner->depth < MAX_DEPTH) {
      scanner->indents[scanner->depth++] = next.indent;
      return give(lexer, INDENT);
    }
    if (valid[NEWLINE]) {
      return give(lexer, NEWLINE);
    }
    // A line that starts with what no statement starts with ends the
    // block too, however it is indented: `[const\n  f()\n  ; 4]`.
    bool closes = c == ')' || c == ']' || c == '}' || c == ';' || c == ',';
    if (valid[DEDENT] && scanner->depth > 0 && (next.indent < current || (closes && !next.at_end))) {
      return give_dedent(scanner, lexer, column);
    }
  } else if (layout && !recovering && (c == ')' || c == ']' || c == '}')) {
    // Still on the line. A closing bracket ends the blocks that were
    // opened inside its brackets: `f(x =>\n  a\n  b)`.
    if (valid[NEWLINE]) {
      return give(lexer, NEWLINE);
    }
    if (valid[DEDENT] && scanner->depth > 0) {
      return give_dedent(scanner, lexer, column);
    }
  }
  if (next.consumed || next.at_end) {
    return false;
  }
  if (read) {
    // Part of a word was read: only `test` can still be found.
    return read == 't' && !recovering && soft_keyword(lexer, valid, read);
  }

  // `*const T`, `*mut T`: the `*` of a pointer type.
  if (c == '*' && valid[POINTER_STAR] && !recovering) {
    advance(lexer);
    lexer->mark_end(lexer);
    spaces(lexer);
    bool pointer = lexer->lookahead == 'c' ? starts_with_word(lexer, "const") : starts_with_word(lexer, "mut");
    return pointer && give(lexer, POINTER_STAR);
  }

  // `r` starts a raw string, or the word `rust`.
  if (c == 'r' && (valid[STRING_LITERAL] || valid[RUST_KW])) {
    advance(lexer);
    if (lexer->lookahead == '"' || lexer->lookahead == '#') {
      return valid[STRING_LITERAL] && string(lexer, true) && give(lexer, STRING_LITERAL);
    }
    return !recovering && soft_keyword(lexer, valid, 'r');
  }

  if (valid[STRING_LITERAL] && (c == '"' || c == 'b' || c == 'c' || c == 'f')) {
    // A letter may be the start of a name instead. Then nothing is found
    // here, and the grammar reads the name.
    return string(lexer, false) && give(lexer, STRING_LITERAL);
  }

  if (!recovering && (valid[TEST_KW] || valid[UNION_KW] || valid[SAFE_KW])) {
    return soft_keyword(lexer, valid, 0);
  }
  return false;
}
