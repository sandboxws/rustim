//! The programs the generator makes, before they are written as Rustim and as
//! Rust. A node says what the program is; the few choices that only change
//! how the Rustim is written (an override, a pair of parentheses, a layout)
//! are marked on it, so that the two printers stay apart.

#[derive(Clone, Debug)]
pub struct File {
    pub items: Vec<Item>,
    /// A single-file program's statements (spec 12), in the order written,
    /// with any items among them: the statements are the body of `main`.
    pub script: Option<Vec<Stmt>>,
    /// The seed of how the Rustim is laid out, which changes nothing in the
    /// program: where comments go (spec 2). Zero lays it out plainly.
    pub layout: u64,
}

impl File {
    /// The items of the file, those among a program's statements too, in
    /// the order written.
    pub fn all_items(&self) -> Vec<Item> {
        let mut items = self.items.clone();
        if let Some(stmts) = &self.script {
            items.extend(stmts.iter().filter_map(|s| match s {
                Stmt::Item(i) => Some((**i).clone()),
                _ => None,
            }));
        }
        items
    }
}

#[derive(Clone, Debug)]
pub enum Item {
    /// Written the same way in every case: the declarations the generated
    /// code refers to.
    Fixed { rim: &'static str, rust: &'static str },
    Fn(Box<Func>),
    /// A struct, an enum or a union, with what its body defines.
    Type(Box<TypeDef>),
    Trait(Box<TraitDef>),
    Impl(Box<ImplDef>),
    /// `const LIM_3: T = v`, `static lim3: T = v`, `const _: T = v`.
    Value(Box<ValueDef>),
    /// `type Alias3[T] = Vec[T]`.
    Alias(Box<AliasDef>),
    /// `mod m1`, with the items it holds.
    Mod(Box<ModDef>),
    /// `use m0.inner.{self, f1}`.
    Use(Box<UseDef>),
    /// `@!allow(dead_code)` or `//! text`: an attribute of what it is in,
    /// at the top of a file, of a module or of a function's body.
    Inner(Attr),
    /// `unsafe extern "C"` and the functions and statics it declares.
    Extern(Box<ExternBlock>),
    /// `extern crate core as kern`: the same in both languages.
    ExternCrate { public: Option<&'static str>, name: &'static str, rename: Option<&'static str> },
    /// `test "adds two"`: a function of the module `rim_tests` at the end
    /// of its module, named after what its string says (spec 6, "Tests").
    Test(Box<TestDef>),
    /// A `rust` block among the items, passed through (spec 10).
    Raw(Raw),
    /// `macro_rules! name` and its rules, raw (spec 9).
    MacroRules(String, MacroRules),
    /// A macro call where an item is expected (spec 9).
    Macro(Vec<String>, MacroArgs),
}

/// The rules of a `macro_rules!`, as they are written after its name.
#[derive(Clone, Copy, Debug)]
pub enum MacroRules {
    /// An indented block, in braces in Rust.
    Block(Raw),
    /// `{ rules }`, `( rules )` or `[ rules ]` on one line, the same in
    /// both languages, with a `;` after the last two in Rust.
    Tree(char, &'static str),
}

/// A test, wherever its module has it.
#[derive(Clone, Debug)]
pub struct TestDef {
    pub attrs: Vec<Attr>,
    /// The string as the Rustim writes it: `"caf\u{e9}"`, `r#"a "b""#`.
    pub rim: String,
    /// What the string says: `café`, `a "b"`.
    pub says: String,
    pub body: Block,
}

/// An `extern` block: `unsafe extern "C"`, then what it declares.
#[derive(Clone, Debug)]
pub struct ExternBlock {
    pub attrs: Vec<Attr>,
    pub is_unsafe: bool,
    /// `extern` or `extern "C"`: the same in both languages.
    pub abi: &'static str,
    pub items: Vec<Foreign>,
}

/// A function or a static that an `extern` block declares.
#[derive(Clone, Debug)]
pub struct Foreign {
    pub attrs: Vec<Attr>,
    pub public: Option<&'static str>,
    /// `safe` or `unsafe`, in an `unsafe extern` block.
    pub safety: Option<&'static str>,
    pub name: String,
    pub kind: ForeignKind,
}

#[derive(Clone, Debug)]
pub enum ForeignKind {
    /// `fn printf(format: *const u8, ...) -> i32`.
    Fn { params: Vec<(String, Type)>, variadic: bool, ret: Option<Type> },
    /// `static mut COUNT: u32`.
    Static { mutable: bool, ty: Type },
}

/// An attribute or a doc comment, as Rustim and as Rust. One `on_line`
/// goes before what it belongs to, on its line: `@inline fn f()`; the
/// others take a line of their own above it, as a doc comment does.
#[derive(Clone, Copy, Debug)]
pub struct Attr {
    pub rim: &'static str,
    pub rust: &'static str,
    pub on_line: bool,
}

/// Builtin macros that the generator calls like functions, with a name that
/// a function the file defines or imports by name takes over (spec 9).
pub const FREE_BUILTINS: &[&str] = &["dbg", "todo", "unimplemented", "unreachable", "assert", "debug_assert"];

/// All the builtins whose name a function may take over in a generated
/// file: those above, and some the generator has forms of its own for.
/// `panic` is left out: a `let ... else` may need it.
pub const TAKEN_OVER: &[&str] =
    &["dbg", "todo", "unimplemented", "unreachable", "assert", "debug_assert", "vec", "format", "println", "assert_eq"];

/// Whether an expression's Rust starts with the `::` of a path from a
/// crate. After `break 'l`, syn reads that `:` as a label's, as in `break
/// 'l: loop {}`, and fails, where rustc does not: such a value goes in
/// parentheses, as Rust tools need it.
pub fn starts_global(e: &Expr) -> bool {
    match e {
        Expr::Path(segs) => segs[0].name.is_empty(),
        Expr::Method { recv: x, .. }
        | Expr::Field(x, _)
        | Expr::TupleField(x, _)
        | Expr::Try(x)
        | Expr::Await(x)
        | Expr::Cast(x, _)
        | Expr::Call(x, _)
        | Expr::Index(x, _)
        | Expr::Binary(_, x, _)
        | Expr::Assign(x, _)
        | Expr::Compound(_, x, _)
        | Expr::Trailing { call: x, .. }
        | Expr::Range { start: Some(x), .. } => starts_global(x),
        Expr::Pipe(_, t) => matches!(&t.func, PipeFn::Path(segs) if segs[0].name.is_empty()),
        _ => false,
    }
}

#[derive(Clone, Debug)]
pub struct ModDef {
    pub attrs: Vec<Attr>,
    pub public: Option<&'static str>,
    pub name: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub struct UseDef {
    pub attrs: Vec<Attr>,
    pub public: Option<&'static str>,
    pub tree: UseTree,
}

/// What a `use` names. A path whose first segment is empty starts with
/// `::`: `::std.mem`.
#[derive(Clone, Debug)]
pub enum UseTree {
    /// `m0.f0`, `m0.f0 as dbg`, `m0.f0 as _`, and `self` in a list.
    Name(Vec<String>, Option<String>),
    /// `m0.*`.
    Glob(Vec<String>),
    /// `std.io.{self, Read}`, or `{std.fmt, std.rc.*}` with no path.
    List(Vec<String>, Vec<UseTree>),
}

#[derive(Clone, Debug)]
pub struct ValueDef {
    pub attrs: Vec<Attr>,
    pub public: Option<&'static str>,
    /// `const`, `static` or `static mut`.
    pub keyword: &'static str,
    /// What the file declares this way is a value whatever its spelling
    /// (spec 3): `lim3.pow(2)`, `Lim3[0]`.
    pub name: String,
    pub ty: Type,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub struct AliasDef {
    pub attrs: Vec<Attr>,
    pub public: Option<&'static str>,
    pub name: String,
    pub generics: Vec<GenericParam>,
    pub preds: Vec<Pred>,
    /// The `where` clause after the type, rather than before the `=`.
    pub where_after: bool,
    pub ty: Type,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub attrs: Vec<Attr>,
    pub name: String,
    /// `pub`, `pub(crate)`: the same in both languages.
    pub public: Option<&'static str>,
    pub quals: Quals,
    pub generics: Vec<GenericParam>,
    /// A method's: before the parameters.
    pub receiver: Option<Receiver>,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    pub preds: Vec<Pred>,
    pub body: Body,
}

/// What comes between the visibility and `fn`, in Rust's order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quals {
    pub is_const: bool,
    pub is_async: bool,
    pub is_unsafe: bool,
    /// `extern` or `extern "C"`: the same in both languages.
    pub abi: Option<&'static str>,
}

/// The receiver of a method (spec 6, "Receivers").
#[derive(Clone, Debug)]
pub enum Receiver {
    /// `self`; `&self`.
    Ref,
    /// `mut self`; `&mut self`.
    RefMut,
    /// `own self`; `self`.
    Own,
    /// `own mut self`; `mut self`.
    OwnMut,
    /// `&a self`, `&a mut self`; `&'a self`, `&'a mut self`.
    RefLife(String, bool),
    /// `self: Box[Self]`; the same.
    Typed(Type),
}

/// A parameter in `[...]` after a name. Lifetimes come first, and the
/// parameters with defaults last; only types and traits have defaults.
#[derive(Clone, Debug)]
pub enum GenericParam {
    /// `a`, `b: a + static`.
    Lifetime(String, Vec<Lifetime>),
    /// `T`, `T: Clone + a`, `T = i32`.
    Type(String, Vec<Bound>, Option<Type>),
    /// `const N: usize`, `const N: usize = 3`.
    Const(String, Type, Option<String>),
}

/// A `struct`, `enum` or `union` (spec 6, "Structs and enums"). It becomes
/// the type, an inherent impl for its members, and an impl for each nested
/// `impl`.
#[derive(Clone, Debug)]
pub struct TypeDef {
    /// Doc comments, the type's alone.
    pub docs: Vec<Attr>,
    /// `@derive(Debug)`, `@repr(C)`: the type's alone.
    pub attrs: Vec<&'static str>,
    /// `@cfg(unix)`: the type's, and each impl's.
    pub cfg: Option<&'static str>,
    pub public: Option<&'static str>,
    pub name: String,
    pub generics: Vec<GenericParam>,
    pub preds: Vec<Pred>,
    pub shape: Shape,
    pub members: Vec<Member>,
    pub impls: Vec<NestedImpl>,
}

#[derive(Clone, Debug)]
pub enum Shape {
    /// `struct S` with its fields, a line each.
    Fields(Vec<Field>),
    /// `struct S(T, pub U)`.
    Tuple(Vec<(Option<&'static str>, Type)>),
    /// `struct S`.
    Unit,
    /// `struct S {}`, which takes no body.
    Braces,
    Enum(Vec<Variant>),
    Union(Vec<Field>),
}

#[derive(Clone, Debug)]
pub struct Field {
    pub attrs: Vec<Attr>,
    pub public: Option<&'static str>,
    pub name: String,
    pub ty: Type,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub attrs: Vec<Attr>,
    pub name: String,
    pub shape: VariantShape,
    /// `A = 1`.
    pub value: Option<String>,
}

#[derive(Clone, Debug)]
pub enum VariantShape {
    Unit,
    Tuple(Vec<Type>),
    Fields(Vec<Field>),
}

/// What a type body, a trait or an impl holds besides fields and variants.
#[derive(Clone, Debug)]
pub enum Member {
    Fn(Func),
    /// A function named by an operator, in a type body or an `impl Type`
    /// block: its name is the operator, `+`, `+=`, `not`, `[]` or `==`
    /// (spec 6, "Operator functions").
    Op(Func),
    /// `const NAME: T = v`, or without a value in a trait.
    Const { public: Option<&'static str>, name: String, ty: Type, value: Option<Expr> },
    /// `type Item: Clone` in a trait, `type Item = T` in an impl.
    Type { name: String, bounds: Vec<Bound>, value: Option<Type> },
    /// A `rust` block among the members (spec 10).
    Raw(Raw),
    /// A macro call among the members (spec 9).
    Macro(Vec<String>, MacroArgs),
}

/// An `impl Trait` in a type body.
#[derive(Clone, Debug)]
pub struct NestedImpl {
    /// A doc comment, the one attribute it takes.
    pub doc: Option<&'static str>,
    pub is_unsafe: bool,
    pub generics: Vec<GenericParam>,
    pub trait_ref: TraitRef,
    pub preds: Vec<Pred>,
    pub members: Vec<Member>,
}

#[derive(Clone, Debug)]
pub struct TraitDef {
    pub attrs: Vec<Attr>,
    pub public: Option<&'static str>,
    pub is_unsafe: bool,
    pub name: String,
    pub generics: Vec<GenericParam>,
    /// `trait A: Clone + Send`.
    pub supers: Vec<Bound>,
    pub preds: Vec<Pred>,
    pub members: Vec<Member>,
    /// `trait Shout for str`: an extension trait, which is the trait and
    /// its impl for the type, and has functions with bodies alone (spec 6).
    pub for_ty: Option<Type>,
}

/// A top-level `impl Type` or `impl Trait for Type`.
#[derive(Clone, Debug)]
pub struct ImplDef {
    pub attrs: Vec<Attr>,
    pub is_unsafe: bool,
    pub generics: Vec<GenericParam>,
    pub trait_ref: Option<TraitRef>,
    pub self_ty: Type,
    pub preds: Vec<Pred>,
    pub members: Vec<Member>,
}

/// One predicate of a `where` clause.
#[derive(Clone, Debug)]
pub enum Pred {
    /// `T: Clone + Debug`, `Vec[T]: Debug`, `for[a] F: Fn(&a u8)`.
    Type(Type, Vec<Bound>),
    /// `b: a`.
    Lifetime(String, Vec<Lifetime>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lifetime {
    /// `static`; `'static`.
    Static,
    /// `'_` in both. As a generic argument in a signature Rustim may write
    /// it `_` (spec 5), which is what `underscore` marks.
    Anon { underscore: bool },
    /// `a`; `'a`. Only a name that a parameter list around declared.
    Named(String),
}

#[derive(Clone, Debug)]
pub enum Bound {
    Trait(TraitRef),
    /// `?Sized`.
    Maybe(String),
    Lifetime(Lifetime),
    /// `use[a, T]`, after `impl`: lifetimes and type parameters.
    Use(Vec<GenericArg>),
    /// `for[x] Fn(&x str) -> &x str`.
    ForAll(Vec<String>, TraitRef),
}

#[derive(Clone, Debug)]
pub enum TraitRef {
    /// `Clone`, `Iterator[Item = u8]`, `std.fmt.Display`.
    Path(Vec<String>, Vec<GenericArg>),
    /// `Fn(A, B) -> R`, `FnMut()`, `FnOnce(T)`.
    Fn(String, Vec<Type>, Option<Box<Type>>),
}

#[derive(Clone, Debug)]
pub enum GenericArg {
    Type(Type),
    Lifetime(Lifetime),
    /// `Item = u8`.
    Binding(String, Type),
    /// `Item: Clone`.
    Constraint(String, Vec<Bound>),
    /// `3`, `-1`, `{2 + 1}`, `N`: the same in both languages.
    Const(String),
}

/// `unsafe extern "C" fn(width: u32, ...) -> i32`.
#[derive(Clone, Debug)]
pub struct FnPtr {
    pub is_unsafe: bool,
    /// `extern` or `extern "C"`.
    pub abi: Option<&'static str>,
    /// Each parameter, with the name that only documents it.
    pub params: Vec<(Option<&'static str>, Type)>,
    /// `...` at the end, after an `extern "C"` and a parameter.
    pub variadic: bool,
    pub ret: Option<Type>,
}

#[derive(Clone, Debug)]
pub struct Param {
    /// On the parameter's line: `@allow(unused) v1: i32`.
    pub attrs: Vec<Attr>,
    pub pat: Pat,
    pub ty: Type,
}

#[derive(Clone, Debug)]
pub enum Body {
    Block(Block),
    /// `fn f() -> T = expr`.
    Expr(Expr),
    /// None: a required method of a trait.
    Decl,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let { attrs: Vec<Attr>, pat: Pat, ty: Option<Type>, init: Option<Expr>, els: Option<Block> },
    Expr(Expr),
    /// `_ = expr`.
    Discard(Expr),
    /// `()` as the last line: the block has no value.
    Unit,
    /// An item in a block: a `use` or a function.
    Item(Box<Item>),
    /// A `rust` block among the statements, passed through (spec 10).
    Raw(Raw),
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
    /// Whether its arguments are written `::[...]`, which always means
    /// generic arguments (spec 5).
    pub turbofish: bool,
}

/// What the right side of `|>` calls (spec 7).
#[derive(Clone, Debug)]
pub enum PipeFn {
    /// A function, a constructor or a variant by its path: `f`, `m0.f0`,
    /// `Shape.Circle`, `Vec[u8].from`.
    Path(Vec<Seg>),
    /// A closure or a function pointer in a local.
    Local(String),
    /// A method of a local value, or of its field: `list.push`,
    /// `self.a.max`.
    Method { recv: Box<Expr>, name: String, args_ty: Vec<Type> },
    /// `dbg`, the one builtin macro that takes a value first.
    Dbg,
}

/// The right side of `|>`: what it calls, the arguments after the value if
/// written in parentheses, how many `?` follow, and a closure written
/// after it.
#[derive(Clone, Debug)]
pub struct PipeTarget {
    pub func: PipeFn,
    pub args: Option<Vec<Expr>>,
    pub tries: usize,
    /// The call's last argument, written after it (spec 7):
    /// `x |> retry(3) n => n * 2`. Its body goes as far as a trailing
    /// closure's, so no `?` follows.
    pub closure: Option<Box<Expr>>,
}

/// Whether a pipe's target may have its closure after the function's name,
/// with no parentheses: the closure starts with a parameter name, `_` or
/// `move`, and the function is a plain name (spec 7).
pub fn bare_target(t: &PipeTarget) -> bool {
    let named = match &t.func {
        PipeFn::Path(segs) => segs.iter().all(|s| s.args.is_empty()),
        PipeFn::Local(_) => true,
        PipeFn::Method { args_ty, .. } => args_ty.is_empty(),
        PipeFn::Dbg => false,
    };
    named
        && matches!(t.closure.as_deref(), Some(Expr::Closure { moves, params, ret, .. })
            if *moves || bare_params(params, ret.as_ref()))
}

/// Whether a closure's parameters are written without parentheses: one
/// name or `_`, with no type, and no return type.
pub fn bare_params(params: &[(Pat, Option<Type>)], ret: Option<&Type>) -> bool {
    params.len() == 1
        && params[0].1.is_none()
        && ret.is_none()
        && matches!(params[0].0, Pat::Wild | Pat::Bind { by_ref: false, mutable: false, sub: None, .. })
}

/// The call a pipe means: `value |> f(args)` calls `f` with the value as
/// its first argument, and a `?` after the target applies to the call
/// (spec 7).
pub fn pipe_call(value: &Expr, t: &PipeTarget) -> Expr {
    let mut args = vec![value.clone()];
    args.extend(t.args.iter().flatten().cloned());
    args.extend(t.closure.iter().map(|c| (**c).clone()));
    let mut call = match &t.func {
        PipeFn::Path(segs) => Expr::Call(Box::new(Expr::Path(segs.clone())), args),
        PipeFn::Local(name) => Expr::Call(Box::new(Expr::Local(name.clone())), args),
        PipeFn::Method { recv, name, args_ty } => {
            Expr::Method { recv: recv.clone(), name: name.clone(), args_ty: args_ty.clone(), args }
        }
        PipeFn::Dbg => Expr::Builtin("dbg", args),
    };
    for _ in 0..t.tries {
        call = Expr::Try(Box::new(call));
    }
    call
}

#[derive(Clone, Debug)]
pub enum Type {
    /// `i32`, `String`, `Point`, `Self`, `T`.
    Name(String),
    /// `m0.Unit0`.
    Path(Vec<String>),
    /// `Vec[T]`, `std.collections.HashMap[K, V]`.
    Generic(Vec<String>, Vec<GenericArg>),
    /// `T?`.
    Option(Box<Type>),
    /// `T ! E`.
    Result(Box<Type>, Box<Type>),
    /// `&T`, `&a T`, `&mut T`.
    Ref { lifetime: Option<Lifetime>, mutable: bool, inner: Box<Type> },
    /// `*const T`, `*mut T`.
    Ptr { mutable: bool, inner: Box<Type> },
    Slice(Box<Type>),
    /// `[T; 3]`, `[T; N]`: the length is the same in both languages.
    Array(Box<Type>, String),
    Tuple(Vec<Type>),
    FnPtr(Box<FnPtr>),
    Dyn(Vec<Bound>),
    Impl(Vec<Bound>),
    /// `for[a] fn(&a str) -> &a str`, and `for[a] F` before the `:` of a
    /// `where` predicate.
    ForAll(Vec<String>, Box<Type>),
    /// `(T as Trait).Name`.
    Qualified(Box<Type>, TraitRef, &'static str),
    /// A type in parentheses that need not be there: `(u8)`, `&(dyn A)`.
    Paren(Box<Type>),
    /// `!`.
    Never,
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
    /// A field may have attributes; the `..` has none, as in Rust.
    Struct(Vec<String>, Vec<FieldPat>, bool),
    /// `Shape.Empty`, `None`.
    Path(Vec<String>),
    Slice(Vec<Pat>),
    Ref { mutable: bool, pat: Box<Pat> },
    /// `1..=5`, `'a'..='z'`, `..=9`, `3..`, `0..=LIMIT`, `i32.MIN..=-1`.
    Range { start: Option<RangeEnd>, end: Option<RangeEnd>, inclusive: bool },
    Or(Vec<Pat>),
}

/// A field of a struct pattern: `x`, `ref mut x`, `@cfg(unix) y: 0`.
/// `ref` and `mut` go on the shorthand only.
#[derive(Clone, Debug)]
pub struct FieldPat {
    pub attrs: Vec<Attr>,
    pub by_ref: bool,
    pub mutable: bool,
    pub name: String,
    pub pat: Option<Pat>,
}

impl FieldPat {
    pub fn new(name: &str, pat: Option<Pat>) -> FieldPat {
        FieldPat { attrs: Vec::new(), by_ref: false, mutable: false, name: name.to_string(), pat }
    }
}

/// An end of a range pattern: a literal, `-1`, or a path to a constant.
#[derive(Clone, Debug)]
pub enum RangeEnd {
    Lit(String),
    Path(Vec<String>),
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
    /// `&x`, `&mut x`, and with `raw`, `&raw const x` and `&raw mut x`.
    Ref { raw: bool, mutable: bool, expr: Box<Expr> },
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
    /// `value |> target`.
    Pipe(Box<Expr>, Box<PipeTarget>),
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
    /// `async` or `async move` + block: `async { ... }`. Its last line is
    /// its value, as a closure's is.
    Async { moves: bool, body: Block },
    /// `const` + block: `const { ... }`.
    ConstBlock(Block),
    /// `const expr`: `const { expr }`. It takes in what follows it on its
    /// line, as `return` does.
    ConstLine(Box<Expr>),
    /// `x.await`.
    Await(Box<Expr>),
    /// `match x {}`: a `match` with no arms, on its line.
    MatchNone(Box<Expr>),
    Break { label: Option<String>, value: Option<Box<Expr>> },
    Continue(Option<String>),
    Return(Option<Box<Expr>>),
    Struct { path: Vec<String>, fields: Vec<FieldInit>, base: Option<Box<Expr>> },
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
    /// `dbg(x)`, `assert(c)`, `todo()`: a builtin macro called like a
    /// function, where no function takes its name.
    Builtin(&'static str, Vec<Expr>),
    /// An attribute before an element of a list or a tuple, or before an
    /// argument of a call: `@cfg(unix) a + b`. It belongs to all of it.
    Attributed(Attr, Box<Expr>),
    /// A comprehension (spec 7): lazy, `(e for p in it if c)`, or eager,
    /// `vec(e for p in it for q in it2)`. Its first clause is a `for`. A
    /// lazy one that is `bare` is the only argument of a call and has no
    /// parentheses of its own.
    Comprehension { eager: bool, moves: bool, bare: bool, element: Box<Expr>, clauses: Vec<Clause> },
    /// A closure in shorthand (spec 7): a call argument that starts with
    /// `.`, its one parameter. Its body starts with a member of `It`, and
    /// it stands only as an argument of a call, with no attribute.
    Shorthand(Box<Expr>),
    /// The parameter of the innermost shorthand around, before a field or
    /// a method: the `.` in the Rustim.
    It,
    /// A call or a method whose last argument, a closure, is written after
    /// it (spec 7): `fold(0, 1) (a, b) => a + b`, or after the function's
    /// name when `bare` and nothing else is passed, `for_each x => ...`.
    /// The Rust is the call. A closure with a block makes it a block form.
    Trailing { call: Box<Expr>, bare: bool },
    /// A call of a macro that is not a builtin (spec 9): its path, with
    /// dots in Rustim and `::` in Rust, and what follows its `!`.
    Macro(Vec<String>, MacroArgs),
}

/// What follows the `!` of a macro that is not a builtin (spec 9).
#[derive(Clone, Debug)]
pub enum MacroArgs {
    /// `(a, b)` or `[a, b]`, and the last comma if written: Rustim
    /// expressions, which the macro sees as they are in Rust.
    List { brackets: bool, args: Vec<Expr>, comma: bool },
    /// `[x; n]`.
    Repeat(Box<Expr>, Box<Expr>),
    /// `{ tokens }`: raw, the same in both languages.
    Braces(&'static str),
    /// An indented block of raw tokens, in braces in Rust. It ends its line.
    Block(Raw),
}

/// Raw Rust, the same in both languages: the lines of a `rust` block or of
/// a macro's indented body (spec 9, 10). Each line is written after the
/// block's indentation, but one that starts with `LEFT`, a line of a
/// string over several lines, is written as it is, left of the block. A
/// line loses the indentation the block as a whole loses, or all of its
/// own when it has less: the Rust of a `LEFT` line has none.
pub type Raw = &'static [&'static str];

/// Marks a line of `Raw` that is written left of its block.
pub const LEFT: char = '\u{1}';

/// The Rust of a line of raw text.
pub fn raw_rust(line: &str) -> &str {
    match line.strip_prefix(LEFT) {
        Some(rest) => rest.trim_start_matches(' '),
        None => line,
    }
}

/// A clause of a comprehension, after its element.
#[derive(Clone, Debug)]
pub enum Clause {
    /// `for p in it`.
    For(Pat, Expr),
    /// `if c`: a condition, a `let`, or a chain of them.
    If(Cond),
}

/// A field of a struct literal: `x: 1`, or `x` for the local `x`.
#[derive(Clone, Debug)]
pub struct FieldInit {
    pub attr: Option<Attr>,
    pub name: String,
    pub value: Option<Expr>,
}

/// The binary operators a type may define, with their traits and methods:
/// each is also an assignment operator, `+=` for `AddAssign` and
/// `add_assign` (spec 6).
pub const OPERATORS: &[(&str, &str, &str)] = &[
    ("+", "Add", "add"),
    ("-", "Sub", "sub"),
    ("*", "Mul", "mul"),
    ("/", "Div", "div"),
    ("%", "Rem", "rem"),
    ("&", "BitAnd", "bitand"),
    ("|", "BitOr", "bitor"),
    ("^", "BitXor", "bitxor"),
    ("<<", "Shl", "shl"),
    (">>", "Shr", "shr"),
];

/// The impl an operator function is, read off its signature by the table
/// of spec 6.
pub struct OpImpl {
    /// `core::ops::Add`, `core::cmp::PartialEq`.
    pub path: String,
    /// The trait's argument: the parameter's type, without its `&` for `==`.
    pub arg: Option<Type>,
    pub method: String,
    /// Implemented for a reference to the type: an operator that takes `self`.
    pub for_ref: bool,
    pub output: Option<Type>,
    /// The method's receiver in Rust.
    pub receiver: Receiver,
}

/// What an operator function means in Rust, or `None` when its signature
/// is not one the table gives a meaning to.
pub fn op_impl(f: &Func) -> Option<OpImpl> {
    if f.public.is_some() || f.quals != Quals::default() {
        return None;
    }
    let receiver = f.receiver.as_ref()?;
    let param = match &f.params[..] {
        [] => None,
        [p] => Some(&p.ty),
        _ => return None,
    };
    let by_value = matches!(receiver, Receiver::Own | Receiver::OwnMut);
    let for_ref = matches!(receiver, Receiver::Ref);
    let op = |path: String, method: &str, for_ref: bool, output: Option<Type>, receiver: Receiver| OpImpl {
        path,
        arg: param.cloned(),
        method: method.to_string(),
        for_ref,
        output,
        receiver,
    };
    // `own self` implements the operator for the type and `self` for a
    // reference to it, which the method takes by value.
    let taken = if for_ref { Receiver::Own } else { receiver.clone() };
    let name = f.name.as_str();
    if let Some((_, tr, m)) = OPERATORS.iter().find(|(s, ..)| *s == name)
        && param.is_some()
        && (by_value || for_ref)
    {
        return Some(op(format!("core::ops::{tr}"), m, for_ref, Some(f.ret.clone()?), taken));
    }
    if let Some((_, tr, m)) = OPERATORS.iter().find(|(s, ..)| format!("{s}=") == name) {
        if param.is_none() || !matches!(receiver, Receiver::RefMut) || f.ret.is_some() {
            return None;
        }
        return Some(op(format!("core::ops::{tr}Assign"), &format!("{m}_assign"), false, None, Receiver::RefMut));
    }
    if let Some((tr, m)) = match name {
        "-" => Some(("Neg", "neg")),
        "not" => Some(("Not", "not")),
        _ => None,
    } && param.is_none()
        && (by_value || for_ref)
    {
        let mut o = op(format!("core::ops::{tr}"), m, for_ref, Some(f.ret.clone()?), taken);
        o.arg = None;
        return Some(o);
    }
    match name {
        // `self` returns `&R` and is `Index`, `mut self` returns `&mut R`
        // and is `IndexMut`; the `Output` is `R`.
        "[]" if param.is_some() => match (receiver, &f.ret) {
            (Receiver::Ref, Some(Type::Ref { mutable: false, inner, .. })) => {
                Some(op("core::ops::Index".into(), "index", false, Some((**inner).clone()), Receiver::Ref))
            }
            (Receiver::RefMut, Some(Type::Ref { mutable: true, .. })) => {
                Some(op("core::ops::IndexMut".into(), "index_mut", false, None, Receiver::RefMut))
            }
            _ => None,
        },
        "==" if matches!(receiver, Receiver::Ref) && matches!(&f.ret, Some(Type::Name(b)) if b == "bool") => {
            let Some(Type::Ref { mutable: false, inner, .. }) = param else { return None };
            let mut o = op("core::cmp::PartialEq".into(), "eq", false, None, Receiver::Ref);
            o.arg = Some((**inner).clone());
            Some(o)
        }
        _ => None,
    }
}

/// The type a definition makes, with its own parameters as arguments:
/// `Data0[a, T, N]`.
pub fn own_type(name: &str, generics: &[GenericParam]) -> Type {
    if generics.is_empty() {
        return Type::Name(name.to_string());
    }
    let args = generics
        .iter()
        .map(|g| match g {
            GenericParam::Lifetime(n, _) => GenericArg::Lifetime(Lifetime::Named(n.clone())),
            GenericParam::Type(n, ..) => GenericArg::Type(Type::Name(n.clone())),
            GenericParam::Const(n, ..) => GenericArg::Const(n.clone()),
        })
        .collect();
    Type::Generic(vec![name.to_string()], args)
}

/// Whether an attribute before the expression's Rust belongs to all of it.
/// Rust takes none before a binary operation, a cast, a range or an
/// assignment, and gives `#[a] x + y` to `x` alone. A trailing call, and a
/// pipe into one, is written in parentheses after an attribute, which the
/// Rust keeps.
pub fn one_term(e: &Expr) -> bool {
    !matches!(
        e,
        Expr::Binary(..)
            | Expr::Cast(..)
            | Expr::Range { .. }
            | Expr::Assign(..)
            | Expr::Compound(..)
            | Expr::Trailing { .. }
            | Expr::MatchNone(_)
    ) && !matches!(e, Expr::Pipe(_, t) if t.closure.is_some())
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
    pub attrs: Vec<Attr>,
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
