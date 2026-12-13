//! The programs the generator makes, before they are written as Rustim and as
//! Rust. A node says what the program is; the few choices that only change
//! how the Rustim is written (an override, a pair of parentheses, a layout)
//! are marked on it, so that the two printers stay apart.

#[derive(Clone, Debug)]
pub struct File {
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub enum Item {
    /// Written the same way in every case: the declarations the generated
    /// code refers to.
    Fixed { rim: &'static str, rust: &'static str },
    Fn(Func),
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    pub body: Body,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub pat: Pat,
    pub ty: Type,
}

#[derive(Clone, Debug)]
pub enum Body {
    Block(Block),
    /// `fn f() -> T = expr`.
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let { pat: Pat, ty: Option<Type>, init: Option<Expr>, els: Option<Block> },
    Expr(Expr),
    /// `_ = expr`.
    Discard(Expr),
    /// `()` as the last line: the block has no value.
    Unit,
}

/// How a path separator is written in Rustim: `.`, or `::`, which always
/// means a path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sep {
    Dot,
    Colons,
}

/// One segment of a path in an expression: `Vec[u8]` in `Vec[u8].new()`.
#[derive(Clone, Debug)]
pub struct Seg {
    pub name: String,
    pub args: Vec<Type>,
    /// The separator before it.
    pub sep: Sep,
}

#[derive(Clone, Debug)]
pub enum Type {
    /// `i32`, `String`, `Point`, `Self`.
    Name(String),
    /// `m0.Unit0`.
    Path(Vec<String>),
    /// `Vec[T]`.
    Generic(String, Vec<Type>),
    /// `T?`.
    Option(Box<Type>),
    /// `T ! E`.
    Result(Box<Type>, Box<Type>),
    /// `&T`, `&a T`, `&mut T`.
    Ref { lifetime: Option<String>, mutable: bool, inner: Box<Type> },
    Slice(Box<Type>),
    Array(Box<Type>, usize),
    Tuple(Vec<Type>),
    /// `fn(A, B) -> R`.
    FnPtr(Vec<Type>, Option<Box<Type>>),
    /// `_`.
    Infer,
}

#[derive(Clone, Debug)]
pub enum Lit {
    /// Written the same in Rustim and in Rust: integers, floats, characters,
    /// and strings that are not format strings.
    Text(String),
    Bool(bool),
}

#[derive(Clone, Debug)]
pub enum Pat {
    Wild,
    Rest,
    Bind { name: String, by_ref: bool, mutable: bool, sub: Option<Box<Pat>> },
    Lit(Lit),
    /// `-1`.
    Neg(String),
    Tuple(Vec<Pat>),
    /// `Shape.Circle(r)`, `Some(x)`.
    TupleStruct(Vec<String>, Vec<Pat>),
    /// `Point { x, y: 0, .. }`: a field without a pattern is the shorthand.
    Struct(Vec<String>, Vec<(String, Option<Pat>)>, bool),
    /// `Shape.Empty`, `None`.
    Path(Vec<String>),
    Slice(Vec<Pat>),
    Ref { mutable: bool, pat: Box<Pat> },
    /// `1..=5`, `'a'..='z'`, `..=9`, `3..`.
    Range { start: Option<String>, end: Option<String>, inclusive: bool },
    Or(Vec<Pat>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    BitOr,
    BitXor,
    BitAnd,
    Shl,
    Shr,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UnOp {
    Neg,
    Deref,
    /// `not`.
    Not,
}

/// A piece of a format string.
#[derive(Clone, Debug)]
pub enum Piece {
    /// Literal text, unescaped: the printers double its braces.
    Text(String),
    /// `{}` or `{:spec}`.
    Next(String),
    /// `{0}` or `{0:spec}`.
    Index(usize, String),
    /// `{name}`: a named argument, or a plain name, which stays inline.
    Name(String, String),
    /// `{expr}`: code, which becomes an argument of its own.
    Code(Expr, String),
}

/// A format string with its explicit arguments.
#[derive(Clone, Debug)]
pub struct Format {
    pub pieces: Vec<Piece>,
    pub args: Vec<Expr>,
    pub named: Vec<(String, Expr)>,
}

/// The builtin macros that take a format string, and where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FormatMacro {
    Print,
    Println,
    Eprint,
    Eprintln,
    Format,
    Panic,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Lit(Lit),
    /// A local binding.
    Local(String),
    /// A path to a value, a function or a constant.
    Path(Vec<Seg>),
    /// A pair of parentheses that changes nothing, in the Rustim.
    Paren(Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Ref { mutable: bool, expr: Box<Expr> },
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Cast(Box<Expr>, Type),
    Range { start: Option<Box<Expr>>, end: Option<Box<Expr>>, inclusive: bool },
    Assign(Box<Expr>, Box<Expr>),
    /// `a += b`: the operator without its `=`.
    Compound(BinOp, Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    Method { recv: Box<Expr>, name: String, args_ty: Vec<Type>, args: Vec<Expr> },
    Field(Box<Expr>, String),
    TupleField(Box<Expr>, usize),
    Index(Box<Expr>, Box<Expr>),
    Try(Box<Expr>),
    Closure { moves: bool, params: Vec<(Pat, Option<Type>)>, ret: Option<Type>, body: Box<Expr> },
    /// A closure whose body is an indented block.
    ClosureBlock { moves: bool, params: Vec<(Pat, Option<Type>)>, ret: Option<Type>, body: Block },
    /// `if c then a else b`, on one line.
    IfThen(Box<Cond>, Box<Expr>, Box<Expr>),
    /// `if` with indented blocks.
    If(Box<Cond>, Block, Option<Else>),
    Match(Box<Expr>, Vec<Arm>),
    While { label: Option<String>, cond: Box<Cond>, body: Block },
    For { label: Option<String>, pat: Pat, iter: Box<Expr>, body: Block },
    Loop { label: Option<String>, body: Block },
    /// `do`, or `name: do`.
    Do { label: Option<String>, body: Block },
    Unsafe(Block),
    Break { label: Option<String>, value: Option<Box<Expr>> },
    Continue(Option<String>),
    Return(Option<Box<Expr>>),
    Struct { path: Vec<String>, fields: Vec<(String, Option<Expr>)>, base: Option<Box<Expr>> },
    Tuple(Vec<Expr>),
    Array(Vec<Expr>),
    Repeat(Box<Expr>, Box<Expr>),
    /// `f"..."`.
    FString(Format),
    /// `println(...)` and the other formatting builtins.
    FormatCall(FormatMacro, Format),
    /// `vec(a, b)`.
    Vec(Vec<Expr>),
    /// `assert_eq(a, b)`.
    AssertEq(Box<Expr>, Box<Expr>),
    /// `matches(x, P if guard)`.
    Matches(Box<Expr>, Pat, Option<Box<Expr>>),
}

/// The parameters of a closure, each with its type if written.
pub type Params = Vec<(Pat, Option<Type>)>;

#[derive(Clone, Debug)]
pub enum Else {
    Block(Block),
    If(Box<Cond>, Block, Option<Box<Else>>),
}

/// The condition of an `if` or a `while`.
#[derive(Clone, Debug)]
pub enum Cond {
    Expr(Expr),
    /// `let P = e`, and the conditions joined to it with `and`.
    Let(Vec<CondPart>),
}

#[derive(Clone, Debug)]
pub enum CondPart {
    Expr(Expr),
    Let(Pat, Expr),
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: ArmBody,
}

#[derive(Clone, Debug)]
pub enum ArmBody {
    Expr(Expr),
    Block(Block),
}

/// Whether a literal is a number that `.` after it would run into: `1.2`
/// is a float, and `0xff.2` no number at all. One with a type suffix ends
/// before the dot, as `1i32.abs()` does.
pub fn bare_number(e: &Expr) -> bool {
    const SUFFIXES: &[&str] =
        &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64"];
    matches!(e, Expr::Lit(Lit::Text(t)) if t.starts_with(|c: char| c.is_ascii_digit()) && !SUFFIXES.iter().any(|s| t.ends_with(s)))
}
