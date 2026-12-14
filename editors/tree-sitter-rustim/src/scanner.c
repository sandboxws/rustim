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
  MATCHES_KW,
  RANGE_END_MARK,
  RAW_KW,
  BLOCK_COMMENT,
  LAYOUT_DONE,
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
  // After a comment that started a line, with code after it on the line:
  // the indentation of that line, which is the indentation of the code, and
  // the code's first character and its column. The layout of that code is
  // given at the code, and takes no room, so this holds for the scans there.
  uint16_t line_indent;
  uint16_t line_first;
  uint16_t line_first_column;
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

#define HEADER 9

unsigned tree_sitter_rustim_external_scanner_serialize(void *payload, char *buffer) {
  Scanner *scanner = payload;
  unsigned size = 0;
  buffer[size++] = (char)scanner->last;
  size = put(buffer, size, scanner->column);
  size = put(buffer, size, scanner->line_indent);
  size = put(buffer, size, scanner->line_first);
  size = put(buffer, size, scanner->line_first_column);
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
  scanner->line_first = 0;
  scanner->line_first_column = 0;
  if (length < HEADER) {
    return;
  }
  scanner->last = (uint8_t)buffer[0];
  scanner->column = get(buffer, 1);
  scanner->line_indent = get(buffer, 3);
  scanner->line_first = get(buffer, 5);
  scanner->line_first_column = get(buffer, 7);
  for (unsigned i = HEADER; i + 1 < length && scanner->depth < MAX_DEPTH; i += 2) {
    scanner->indents[scanner->depth++] = get(buffer, i);
  }
}

// ---- Strings ----------------------------------------------------------------

// The braces of a format string hold code on one line, which may have
// literals of its own, read whole: `"{pad('"')}"`, and format strings with
// braces of their own, `"{f"{x:?}"}"`. Rustim reads a format string that way
// if the whole of it can be read that way; if not, the string ends at its
// first quote (`format_string_end` and `read_code` in
// crates/rustim/src/lexer.rs).
//
// Which strings are format strings depends on where they stand, which is
// not known here, so every string is tried. `mark_end` is what makes it
// possible: the end is marked at the first quote, the reading goes on, and
// the mark is moved if the other reading works out. In the code, where it
// is known, a string is a format string as it is in Rustim: `f"..."`, and
// the format string of a formatting builtin.

// How deep format strings may stand in the braces of one another.
#define FORMAT_NESTING 16
// How many brackets the code in braces may open.
#define CODE_BRACKETS 32

static bool is_line_end(TSLexer *lexer) { return lexer->eof(lexer) || lexer->lookahead == '\n'; }

// A reading of a string as a format string. The plain reading ends at the
// first quote that no backslash escapes, and its end is marked there.
typedef struct {
  bool marked;
  bool escaped;
} Reading;

// Read a character of the format string, following the plain reading.
static void take(TSLexer *lexer, Reading *reading) {
  int32_t c = lexer->lookahead;
  advance(lexer);
  if (reading->escaped) {
    reading->escaped = false;
  } else if (c == '\\') {
    reading->escaped = true;
  } else if (c == '"' && !reading->marked) {
    lexer->mark_end(lexer);
    reading->marked = true;
  }
}

// The formatting builtins, and the index of the format string among their
// arguments (`format_arg_index` in crates/rustim/src/resolve.rs); -1 for
// any other name.
static int format_index(const char *name) {
  static const char *const FIRST[] = {"print", "println", "eprint", "eprintln", "format", "panic",
                                      "todo", "unimplemented", "unreachable", NULL};
  static const char *const SECOND[] = {"write", "writeln", "assert", "debug_assert", NULL};
  static const char *const THIRD[] = {"assert_eq", "assert_ne", "debug_assert_eq", "debug_assert_ne", NULL};
  const char *const *const lists[] = {FIRST, SECOND, THIRD};
  for (int index = 0; index < 3; index++) {
    for (const char *const *n = lists[index]; *n; n++) {
      if (strcmp(name, *n) == 0) {
        return index;
      }
    }
  }
  return -1;
}

static bool code(TSLexer *lexer, Reading *reading, unsigned nesting);

// Read a string of the code inside braces, after its opening quote.
static bool inner_string(TSLexer *lexer, Reading *reading) {
  while (!is_line_end(lexer)) {
    int32_t c = lexer->lookahead;
    take(lexer, reading);
    if (c == '"') {
      return true;
    }
    if (c == '\\' && !is_line_end(lexer)) {
      take(lexer, reading);
    }
  }
  return false;
}

// Read a format string of the code inside braces, after its opening quote.
static bool inner_format_string(TSLexer *lexer, Reading *reading, unsigned nesting) {
  if (nesting > FORMAT_NESTING) {
    return false;
  }
  while (!is_line_end(lexer)) {
    int32_t c = lexer->lookahead;
    take(lexer, reading);
    if (c == '"') {
      return true;
    }
    if (c == '\\' && !is_line_end(lexer)) {
      take(lexer, reading);
    } else if (c == '{') {
      if (lexer->lookahead == '{') {
        take(lexer, reading);
      } else if (!code(lexer, reading, nesting + 1)) {
        return false;
      }
    }
  }
  return false;
}

// After the `r` of a raw string in the code inside braces: read the string.
// 1 if one was read, 0 if there is none here (`r#type`), -1 if it does not
// end on its line.
static int inner_raw_string(TSLexer *lexer, Reading *reading) {
  unsigned hashes = 0;
  while (lexer->lookahead == '#') {
    hashes++;
    take(lexer, reading);
  }
  if (lexer->lookahead != '"') {
    return 0;
  }
  take(lexer, reading);
  while (!is_line_end(lexer)) {
    int32_t c = lexer->lookahead;
    take(lexer, reading);
    if (c != '"') {
      continue;
    }
    unsigned seen = 0;
    while (seen < hashes && lexer->lookahead == '#') {
      seen++;
      take(lexer, reading);
    }
    if (seen == hashes) {
      return 1;
    }
  }
  return -1;
}

// After `c`, the first letter of a word in the code inside braces: read the
// string it is the prefix of, if any: `f"..."`, `b"..."`, `c"..."`,
// `r"..."`, `r#"..."#`, `br"..."`, `cr"..."`. 1 if a string was read, 0 if
// there is none here, -1 if it does not read.
static int prefixed_string(TSLexer *lexer, int32_t c, Reading *reading, unsigned nesting) {
  if (c == 'f' || c == 'b' || c == 'c') {
    if (lexer->lookahead == '"') {
      take(lexer, reading);
      bool read = c == 'f' ? inner_format_string(lexer, reading, nesting) : inner_string(lexer, reading);
      return read ? 1 : -1;
    }
    if (c == 'f' || lexer->lookahead != 'r') {
      return 0;
    }
    take(lexer, reading);
  } else if (c != 'r') {
    return 0;
  }
  if (lexer->lookahead != '"' && lexer->lookahead != '#') {
    return 0;
  }
  return inner_raw_string(lexer, reading);
}

// After a `{` in a string: read the code up to its `}`. False if this is
// not code after all. `nesting` counts the format strings the code is in.
static bool code(TSLexer *lexer, Reading *reading, unsigned nesting) {
  // Code does not start with a space.
  if (lexer->lookahead == ' ') {
    return false;
  }
  bool first = true;
  // The brackets open. For each, the index of the format string among the
  // arguments if it is the `(` of a formatting builtin, else -1, and the
  // commas so far.
  int8_t format[CODE_BRACKETS];
  uint8_t commas[CODE_BRACKETS];
  unsigned depth = 0;
  // The word being read: its letters, as many as fit, and whether a `.` or
  // a `::` came before it, as in a method call or a path.
  char word[16];
  unsigned length = 0;
  bool in_word = false;
  bool after_path = false;
  // The colons and the dots just read, spaces aside: `::` and a lone `.`
  // come before a path or a method, where `..` ends a range.
  unsigned colons = 0;
  unsigned dots = 0;
  // After a word: the index of the format string among the arguments if a
  // `(` after it calls a formatting builtin, else -1.
  int call = -1;
  // The last character that is not a space.
  int32_t last = 0;
  while (!is_line_end(lexer)) {
    int32_t c = lexer->lookahead;
    take(lexer, reading);
    bool path = dots == 1 || colons >= 2;
    if (c != ' ') {
      colons = c == ':' ? colons + 1 : 0;
      dots = c == '.' ? dots + 1 : 0;
    }
    if (in_word && !is_word(c)) {
      in_word = false;
      bool fits = length < sizeof word;
      word[fits ? length : 0] = 0;
      call = fits && !after_path ? format_index(word) : -1;
    }
    if (c == '/' && lexer->lookahead == '*') {
      // A comment in the code, which stays on its line: `{m! { a /* } */ }}`.
      take(lexer, reading);
      unsigned comments = 1;
      while (comments > 0 && !is_line_end(lexer)) {
        int32_t d = lexer->lookahead;
        take(lexer, reading);
        if (d == '/' && lexer->lookahead == '*') {
          take(lexer, reading);
          comments++;
        } else if (d == '*' && lexer->lookahead == '/') {
          take(lexer, reading);
          comments--;
        }
      }
      if (comments > 0) {
        return false;
      }
      continue;
    }
    if (c == '\'' && !is_line_end(lexer)) {
      // A character of the code: `'"'`, `'\''`, `'\x41'`, `'\u{1F600}'`.
      int32_t inside = lexer->lookahead;
      take(lexer, reading);
      if (inside == '\\' && !is_line_end(lexer)) {
        int32_t escaped = lexer->lookahead;
        take(lexer, reading);
        if (escaped == 'u') {
          while (!is_line_end(lexer) && lexer->lookahead != '}') {
            take(lexer, reading);
          }
          if (lexer->lookahead == '}') {
            take(lexer, reading);
          }
        } else if (escaped == 'x') {
          for (int i = 0; i < 2 && !is_line_end(lexer); i++) {
            take(lexer, reading);
          }
        }
      }
      if (inside == '\\' || (inside != '\'' && lexer->lookahead == '\'')) {
        if (lexer->lookahead == '\'') {
          take(lexer, reading);
        }
        first = false;
        last = '\'';
        call = -1;
        continue;
      }
      // Not a character: a lifetime, or an apostrophe. Look at what came
      // after it on its own.
      last = '\'';
      path = false;
      colons = inside == ':';
      dots = inside == '.';
      c = inside;
    }
    if (is_word(c)) {
      if (!in_word) {
        int read = prefixed_string(lexer, c, reading, nesting);
        if (read < 0) {
          return false;
        }
        if (read > 0) {
          first = false;
          last = '"';
          call = -1;
          continue;
        }
        in_word = true;
        length = 0;
        after_path = path;
      }
      if (length < sizeof word) {
        word[length] = (char)c;
      }
      length++;
      first = false;
      last = c;
      continue;
    }
    if (c == ' ') {
      continue;
    }
    int index = c == '(' ? call : -1;
    call = -1;
    if (c == '"') {
      // `"{"` is a string that holds a brace: what follows it is not text.
      int32_t after = lexer->lookahead;
      if (nesting == 1 && first &&
          (is_line_end(lexer) || after == ')' || after == ',' || after == ']' || after == ' ' || after == ';' ||
           after == '.')) {
        return false;
      }
      bool formats = depth > 0 && format[depth - 1] >= 0 && format[depth - 1] == commas[depth - 1] &&
                     (last == '(' || last == ',');
      if (!(formats ? inner_format_string(lexer, reading, nesting) : inner_string(lexer, reading))) {
        return false;
      }
    } else if (c == '(' || c == '[' || c == '{') {
      if (depth == CODE_BRACKETS) {
        return false;
      }
      format[depth] = (int8_t)index;
      commas[depth] = 0;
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
    } else if (c == ',') {
      if (depth > 0 && commas[depth - 1] < 255) {
        commas[depth - 1]++;
      }
    } else if (c == '\\' && !is_line_end(lexer)) {
      take(lexer, reading);
    }
    first = false;
    last = c;
  }
  // The line ended inside the braces.
  return false;
}

// Read to the end of a string whose opening quote was read, and mark it.
static bool rest_of_string(TSLexer *lexer) {
  bool nested = true;
  Reading reading = {false, false};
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
      } else if (!code(lexer, &reading, 1)) {
        // Not a format string: it ends at its first quote.
        if (reading.marked) {
          return true;
        }
        nested = false;
      }
    }
  }
  return reading.marked;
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
// The rest of a block comment, after its `/`. Comments nest.
static void comment_rest(TSLexer *lexer) {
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
}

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
      uint32_t column = lexer->get_column(lexer) - (read ? 1 : 0);
      // `&raw const x`, `&raw mut x`. Before them `raw` is a name:
      // `&src mut T` carries the lifetime `src`.
      if (valid[RAW_KW] && starts_with_word(lexer, read ? "aw" : "raw")) {
        lexer->mark_end(lexer);
        spaces(lexer);
        bool raw = lexer->lookahead == 'c' ? starts_with_word(lexer, "const") : starts_with_word(lexer, "mut");
        if (!raw) {
          return false;
        }
        found = RAW_KW;
        break;
      }
      // `rust` alone on its line, maybe with a comment, and followed by
      // lines deeper than it: otherwise it is the name `rust`.
      if (!valid[RUST_KW] || !starts_with_word(lexer, read ? "ust" : "rust")) {
        return false;
      }
      lexer->mark_end(lexer);
      spaces(lexer);
      // Only comments follow it on the line: `rust / 2` divides.
      while (lexer->lookahead == '/') {
        advance(lexer);
        if (lexer->lookahead == '/') {
          break;
        }
        if (lexer->lookahead != '*') {
          return false;
        }
        comment_rest(lexer);
        spaces(lexer);
      }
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
    case 'm':
      // `matches(`: the macro, always.
      if (!valid[MATCHES_KW] || !starts_with_word(lexer, "matches")) {
        return false;
      }
      lexer->mark_end(lexer);
      if (lexer->lookahead != '(') {
        return false;
      }
      found = MATCHES_KW;
      break;
    case 's':
      // `safe fn`, `safe static`.
      if (!valid[SAFE_KW] || !starts_with_word(lexer, "safe")) {
        return false;
      }
      lexer->mark_end(lexer);
      spaces(lexer);
      if (!(lexer->lookahead == 'f' ? starts_with_word(lexer, "fn") : starts_with_word(lexer, "static"))) {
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

// Whether a string or a block comment of raw Rust is open at the end of a
// line, as the compiler reads it (`StringLines` in its lexer): the lines it
// runs on to are its text, however they are indented.
typedef struct {
  int comments;  // how many block comments are open
  bool string;   // a string is open
  bool raw;      // and it is raw,
  int hashes;    // with this many `#`s
} RawScan;

// The last characters of the line read so far, for the `r` and the `#`s
// before a quote: `r#"`.
typedef struct {
  int32_t before;  // the character before the `#`s
  int hashes;      // how many `#`s are just before
} Behind;

static int32_t take_raw(TSLexer *lexer, Behind *behind) {
  int32_t c = lexer->lookahead;
  advance(lexer);
  if (c == '#') {
    behind->hashes++;
  } else {
    behind->before = c;
    behind->hashes = 0;
  }
  return c;
}

static inline bool line_goes_on(TSLexer *lexer) { return !lexer->eof(lexer) && lexer->lookahead != '\n'; }

// The rest of a line of raw Rust, read as the compiler reads it.
static void raw_line(TSLexer *lexer, RawScan *scan) {
  Behind behind = {0, 0};
  while (line_goes_on(lexer)) {
    Behind at = behind;
    int32_t c = take_raw(lexer, &behind);
    int32_t next = lexer->lookahead;
    if (scan->string) {
      if (c == '\\' && !scan->raw) {
        if (line_goes_on(lexer)) {
          take_raw(lexer, &behind);
        }
      } else if (c == '"') {
        int found = 0;
        while (found < scan->hashes && lexer->lookahead == '#') {
          take_raw(lexer, &behind);
          found++;
        }
        if (found == scan->hashes) {
          scan->string = false;
        }
      }
      continue;
    }
    if (scan->comments > 0) {
      if (c == '/' && next == '*') {
        take_raw(lexer, &behind);
        scan->comments++;
      } else if (c == '*' && next == '/') {
        take_raw(lexer, &behind);
        scan->comments--;
      }
      continue;
    }
    if (c == '/' && next == '/') {
      while (line_goes_on(lexer)) {
        advance(lexer);
      }
      return;
    }
    if (c == '/' && next == '*') {
      take_raw(lexer, &behind);
      scan->comments = 1;
      continue;
    }
    if (c == '"') {
      scan->string = true;
      scan->raw = at.before == 'r';
      scan->hashes = scan->raw ? at.hashes : 0;
      continue;
    }
    if (c != '\'' || !line_goes_on(lexer)) {
      continue;
    }
    // A character, `'a'` or `'\n'`; anything else is a lifetime.
    if (next == '\\') {
      take_raw(lexer, &behind);
      if (line_goes_on(lexer)) {
        take_raw(lexer, &behind);
      }
      while (line_goes_on(lexer) && lexer->lookahead != '\'') {
        take_raw(lexer, &behind);
      }
      if (line_goes_on(lexer)) {
        take_raw(lexer, &behind);
      }
      continue;
    }
    if (next == '\'') {
      continue;
    }
    int32_t inside = take_raw(lexer, &behind);
    if (lexer->lookahead == '\'') {
      take_raw(lexer, &behind);
      continue;
    }
    // A lifetime: what was read after the quote is read as code.
    if (inside == '/' && lexer->lookahead == '/') {
      while (line_goes_on(lexer)) {
        advance(lexer);
      }
      return;
    }
    if (inside == '/' && lexer->lookahead == '*') {
      take_raw(lexer, &behind);
      scan->comments = 1;
    } else if (inside == '"') {
      scan->string = true;
      scan->raw = false;
      scan->hashes = 0;
    }
  }
}

// The rest of this line and the lines after it that are indented deeper
// than `base`: the body of `rust`, or of `name!`. Blank lines inside it
// are part of it, and so is every line that a string or a block comment
// runs on to.
static void raw_text(TSLexer *lexer, uint16_t base) {
  RawScan scan = {0, false, false, 0};
  for (;;) {
    raw_line(lexer, &scan);
    lexer->mark_end(lexer);
    if (scan.string || scan.comments > 0) {
      if (lexer->eof(lexer)) {
        return;
      }
      advance(lexer);
      continue;
    }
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

// The rest of a block comment, after its `/`, as a token.
static void block_comment(TSLexer *lexer) {
  comment_rest(lexer);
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

// The code after a comment that started its line is laid out: a token of
// no text, which the grammar skips, keeps that for the scans after it, so
// that no later one takes itself for that code.
static bool layout_done(Scanner *scanner, TSLexer *lexer, const bool *valid) {
  scanner->line_indent = NO_LINE;
  return valid[LAYOUT_DONE] && give(lexer, LAYOUT_DONE);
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

  bool kept = scanner->last != NOTHING || scanner->line_indent != NO_LINE;
  uint16_t column = kept || valid[DEDENT] ? (uint16_t)lexer->get_column(lexer) : 0;
  uint8_t last = scanner->column == column ? scanner->last : NOTHING;
  uint16_t line_indent = scanner->column == column ? scanner->line_indent : NO_LINE;
  uint16_t line_first = scanner->line_first;
  uint16_t line_first_column = scanner->line_first_column;
  scanner->last = NOTHING;
  scanner->line_indent = NO_LINE;

  // `..[1, 2]`: the brackets start the end of the range.
  if (valid[RANGE_END_MARK] && !recovering && (lexer->lookahead == '[' || lexer->lookahead == '(')) {
    lexer->mark_end(lexer);
    return give(lexer, RANGE_END_MARK);
  }

  // Between the elements of a list in brackets, the end of a block stands
  // for the comma: `Point {\n  x: match n\n    0 -> 1\n  y: 2 }`.
  bool block_end = last == DEDENT_GIVEN && valid[BLOCK_END] && !recovering;

  // A token of the layout has no text: it ends here, where it starts.
  lexer->mark_end(lexer);
  Next next = look_ahead(lexer, layout || block_end);
  // The code after a comment that started the line. Its first character,
  // and where it is, tell it from a later scan that starts where the
  // comment ended. A `/` was read.
  bool after_comment = line_indent != NO_LINE && !next.line_ended && (uint16_t)next.first == line_first &&
                       (uint16_t)(lexer->get_column(lexer) - (next.first == '/' ? 1 : 0)) == line_first_column;
  if (after_comment) {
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

  // A block comment comes before what follows it is looked at. When it
  // starts a line with code after it, the code is laid out where it starts,
  // with the line's indentation.
  if (next.block_comment) {
    if (next.consumed) {
      return false;
    }
    block_comment(lexer);
    scanner->last = COMMENT_GIVEN;
    scanner->column = (uint16_t)lexer->get_column(lexer);
    if (next.line_ended) {
      // The token has ended: what follows is only looked at.
      spaces(lexer);
      int32_t first = lexer->lookahead;
      uint16_t first_column = (uint16_t)lexer->get_column(lexer);
      bool code = !lexer->eof(lexer) && first != '\n' && first != '\r';
      if (first == '/') {
        advance(lexer);
        code = lexer->lookahead != '/';
      }
      if (code && layout) {
        scanner->line_indent = next.indent;
        scanner->line_first = (uint16_t)first;
        scanner->line_first_column = first_column;
      }
    }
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
    if (after_comment) {
      scanner->line_indent = line_indent;
      scanner->line_first = line_first;
      scanner->line_first_column = line_first_column;
      scanner->column = column;
    }
    if (!next.at_end && next.indent >= current && (valid[NEWLINE] || valid[INDENT]) && next.first != '/') {
      // `else` goes on with an `if` of this block, not of a block inside it.
      bool follows = next.indent == current || !valid[INDENT];
      if (continues(lexer, follows, &read)) {
        return after_comment && layout_done(scanner, lexer, valid);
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
    scanner->line_indent = NO_LINE;
    if (after_comment && !recovering) {
      return layout_done(scanner, lexer, valid);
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

  // `r` starts a raw string, or the word `rust`.
  if (c == 'r' && (valid[STRING_LITERAL] || valid[RUST_KW] || valid[RAW_KW])) {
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

  if (!recovering && (valid[TEST_KW] || valid[UNION_KW] || valid[SAFE_KW] || valid[MATCHES_KW])) {
    return soft_keyword(lexer, valid, 0);
  }
  return false;
}
