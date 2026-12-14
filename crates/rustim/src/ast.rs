//! Syntax tree for Rustim source files.

use crate::lexer::StrKind;
use crate::span::Span;

#[derive(Clone, Debug, Default)]
pub struct File {
    /// `//!` lines and `@!attr` attributes at the top of the file.
    pub inner: Vec<Meta>,
    /// Where each of `inner` is, for the comments and blank lines among them.
    pub inner_spans: Vec<Span>,
    pub items: Vec<Item>,
    /// The top-level statements of a single-file program. They become the
    /// body of `main`.
    pub script: Vec<Stmt>,
    /// What the file declares that reading a name depends on. Code in the
    /// braces of a format string is read on its own, and with this.
    pub declared: Declared,
}

/// The names a file declares that spec 3 and spec 5 read by.
#[derive(Clone, Debug, Default)]
pub struct Declared {
    /// Types with names that do not look like types: `struct point`.
    pub types: std::collections::HashSet<String>,
    /// Constants and statics, which brackets after index: `Table[0]`.
    pub values: std::collections::HashSet<String>,
}

/// A doc comment or attribute attached to an item, field or variant.
#[derive(Clone, Debug)]
pub enum Meta {
    Doc { inner: bool, text: String },
    Attr { inner: bool, text: String },
}

#[derive(Clone, Debug)]
pub struct Item {
    pub meta: Vec<Meta>,
    /// Visibility in Rust spelling: `pub`, `pub(crate)`, or empty.
    pub vis: String,
    pub kind: ItemKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ItemKind {
    Use(UseTree),
    Mod { name: String, items: Option<Vec<Item>> },
    /// `extern crate name` with an optional `as alias`.
    ExternCrate { name: String, alias: Option<String> },
    /// `unsafe extern "C"` with a block of foreign declarations.
    Extern { header: String, items: Vec<Item> },
    Fn(FnDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Trait(TraitDecl),
    Impl(ImplDecl),
    TypeAlias { name: String, generics: Generics, bounds: Vec<Bound>, ty: Option<Type> },
    Const { name: String, ty: Type, value: Option<Expr> },
    /// `qualifiers` is `safe ` or `unsafe ` in an `unsafe extern` block, or empty.
    Static { qualifiers: String, mutable: bool, name: String, ty: Type, value: Option<Expr> },
    Test { name: String, body: Block },
    RawRust(String),
    /// An item-position macro call such as `thread_local! { ... }`.
    Macro(Expr),
}

#[derive(Clone, Debug)]
pub enum UseTree {
    /// `a.b.c` or `a.b.c as d`
    Path { segments: Vec<String>, alias: Option<String> },
    /// `a.b.*`
    Glob { segments: Vec<String> },
    /// `a.b.{c, d as e}`
    Group { segments: Vec<String>, children: Vec<UseTree> },
}

#[derive(Clone, Debug, Default)]
pub struct Generics {
    pub params: Vec<GenericParam>,
    pub where_preds: Vec<WherePred>,
}

#[derive(Clone, Debug)]
pub enum GenericParam {
    Lifetime { name: String, bounds: Vec<String> },
    Type { name: String, bounds: Vec<Bound>, default: Option<Type> },
    Const { name: String, ty: Type, default: Option<Expr> },
}

#[derive(Clone, Debug)]
pub enum Bound {
    Lifetime(String),
    Trait { maybe: bool, hrtb: Vec<String>, path: Type },
    /// `use[a, T]`: the generics an `impl Trait` may capture. The flag marks a lifetime.
    Use(Vec<(String, bool)>),
}

#[derive(Clone, Debug)]
pub struct WherePred {
    pub hrtb: Vec<String>,
    pub subject: WhereSubject,
    pub bounds: Vec<Bound>,
}

#[derive(Clone, Debug)]
pub enum WhereSubject {
    Lifetime(String),
    Type(Type),
}

#[derive(Clone, Debug)]
pub struct Type {
    pub kind: TypeKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeKind {
    Path(Path),
    Ref { lifetime: Option<String>, mutable: bool, inner: Box<Type> },
    Ptr { mutable: bool, inner: Box<Type> },
    Slice(Box<Type>),
    Array(Box<Type>, Box<Expr>),
    Tuple(Vec<Type>),
    Paren(Box<Type>),
    /// `fn(A, B) -> C`, with qualifiers such as `unsafe extern "C"` kept as text.
    /// A parameter may carry attributes and a name, which only documents it. The
    /// qualifiers start with `for<'a> ` when the type was `for[a] fn(&a T)`.
    FnPtr {
        qualifiers: String,
        params: Vec<(Vec<Meta>, Option<String>, Type)>,
        /// `fn(fmt: *const c_char, ...)`
        variadic: bool,
        ret: Option<Box<Type>>,
    },
    Dyn(Vec<Bound>),
    ImplTrait(Vec<Bound>),
    /// `T?`
    Option(Box<Type>),
    /// `T ! E`
    Result(Box<Type>, Box<Type>),
    Never,
    Infer,
    /// `name! { tokens }`: a macro that stands for a type. The body is Rust
    /// tokens, braces included.
    Macro { path: Path, body: String },
    /// `(T as Trait).Name`
    Qualified { ty: Box<Type>, trait_: Path, rest: Vec<PathSeg> },
}

#[derive(Clone, Debug, Default)]
pub struct Path {
    pub segments: Vec<PathSeg>,
}

#[derive(Clone, Debug)]
pub struct PathSeg {
    pub name: String,
    pub args: Vec<GenericArg>,
    /// `Fn(A, B) -> C` sugar.
    pub fn_sugar: Option<(Vec<Type>, Option<Box<Type>>)>,
}

#[derive(Clone, Debug)]
pub enum GenericArg {
    Lifetime(String),
    Type(Type),
    Const(Expr),
    /// `Item = T`, or `Item[u8] = T` for an associated type with generics.
    Binding(String, Vec<GenericArg>, Type),
    /// `Item: Bound`
    Constraint(String, Vec<Bound>),
}

#[derive(Clone, Debug)]
pub struct FnDecl {
    /// `const`, `async`, `unsafe`, `extern "C"` in Rust order, space separated.
    pub qualifiers: String,
    pub name: String,
    pub generics: Generics,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    pub body: Option<Block>,
}

#[derive(Clone, Debug)]
pub enum Param {
    /// `self`, `mut self`, `own self`, `own mut self`, or `self: Type`.
    Receiver { own: bool, mutable: bool, ty: Option<Type> },
    /// `&a self`, `&a mut self`: a borrowed receiver with a named lifetime.
    RefReceiver { lifetime: String, mutable: bool },
    Typed { meta: Vec<Meta>, pat: Pat, ty: Type },
    /// `...` at the end of a foreign function's parameters.
    Variadic,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub meta: Vec<Meta>,
    pub vis: String,
    /// `None` for tuple struct fields.
    pub name: Option<String>,
    pub ty: Type,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Fields {
    Unit,
    Tuple(Vec<Field>),
    Named(Vec<Field>),
}

/// Things that live in the body of a struct or enum next to the data.
#[derive(Clone, Debug)]
pub enum Member {
    /// A method, associated function, constant or type alias.
    Item(Item),
    /// A nested `impl Trait` block implementing a trait for the enclosing type.
    TraitImpl(ImplDecl),
}

#[derive(Clone, Debug)]
pub struct StructDecl {
    /// A `union` rather than a `struct`.
    pub union: bool,
    pub name: String,
    pub generics: Generics,
    pub fields: Fields,
    pub members: Vec<Member>,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub meta: Vec<Meta>,
    pub name: String,
    pub fields: Fields,
    pub discriminant: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: String,
    pub generics: Generics,
    pub variants: Vec<Variant>,
    pub members: Vec<Member>,
}

#[derive(Clone, Debug)]
pub struct TraitDecl {
    pub qualifiers: String,
    pub name: String,
    pub generics: Generics,
    pub supertraits: Vec<Bound>,
    /// `trait Name for Type`: an extension trait, declared and implemented
    /// for this type in one item.
    pub target: Option<Type>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub struct ImplDecl {
    pub qualifiers: String,
    pub generics: Generics,
    /// The trait being implemented, if any.
    pub trait_: Option<Type>,
    /// The implementing type. `None` for an `impl Trait` nested in a type body.
    pub self_ty: Option<Type>,
    pub items: Vec<Item>,
    /// The doc comments of an `impl Trait` nested in a type body. A
    /// top-level impl has its own, with its other attributes.
    pub docs: Vec<Meta>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    /// Attributes written above the statement.
    pub attrs: Vec<Meta>,
    pub kind: StmtKind,
    pub span: Span,
}

/// One `for` or `if` of a comprehension.
#[derive(Clone, Debug)]
pub enum Clause {
    For { pat: Pat, iter: Expr },
    If(Expr),
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let { pat: Pat, ty: Option<Type>, init: Option<Expr>, else_: Option<Block> },
    Expr(Expr),
    Item(Box<Item>),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    /// Numbers, chars, `true`, `false`: text is already valid Rust.
    Lit(String),
    Str { kind: StrKind, raw: String },
    Ident(String),
    /// `base.name`: either field access or a path step, decided when emitting.
    Field { base: Box<Expr>, name: String },
    /// `base::name`: always a path step.
    PathSeg { base: Box<Expr>, name: String },
    /// `base[T, U]` used as generic arguments.
    Generic { base: Box<Expr>, args: Vec<GenericArg> },
    Index { base: Box<Expr>, index: Box<Expr> },
    /// `semi` is true for the `vec(0; n)` form.
    Call { callee: Box<Expr>, args: Vec<Expr>, semi: bool },
    MacroCall { path: Box<Expr>, body: MacroBody },
    /// `matches(expr, pattern if guard)`
    Matches { expr: Box<Expr>, pat: Pat, guard: Option<Box<Expr>> },
    StructLit { path: Box<Expr>, fields: Vec<FieldInit>, base: Option<Box<Expr>>, rest: bool },
    Unary { op: &'static str, expr: Box<Expr> },
    Not(Box<Expr>),
    Ref { mutable: bool, expr: Box<Expr> },
    /// `op_span` is where the operator is written, which rustc points at
    /// when it cannot apply it.
    Binary { op: &'static str, op_span: Span, lhs: Box<Expr>, rhs: Box<Expr> },
    Assign { op: &'static str, lhs: Box<Expr>, rhs: Box<Expr> },
    Range { lo: Option<Box<Expr>>, hi: Option<Box<Expr>>, inclusive: bool },
    Cast { expr: Box<Expr>, ty: Type },
    Try(Box<Expr>),
    Await(Box<Expr>),
    /// `.name.len()` as a call argument: a closure of one parameter, which
    /// `It` stands for inside the body.
    DotClosure(Box<Expr>),
    /// The parameter of the enclosing `DotClosure`.
    It,
    /// `expr for pat in iter if cond`, inside parentheses or, `bare`, as the
    /// only argument of a call. An iterator, or a loop when it is the bare
    /// argument of the builtin `vec`: `vec((x for x in xs))` is a `Vec` of
    /// one iterator.
    Comprehension { element: Box<Expr>, clauses: Vec<Clause>, moves: bool, bare: bool },
    /// `value |> f(args)`, already rewritten to the call `f(value, args)`
    /// it stands for (with any `?` or `.await` around it).
    Pipe(Box<Expr>),
    Tuple(Vec<Expr>),
    Array(Vec<Expr>),
    ArrayRepeat(Box<Expr>, Box<Expr>),
    Paren(Box<Expr>),
    /// `@cfg(unix) value`: an attribute on one element of a list or one
    /// argument of a call.
    Meta { meta: Vec<Meta>, expr: Box<Expr> },
    /// `let PAT = expr` inside an `if` or `while` condition.
    Let { pat: Pat, expr: Box<Expr> },
    If { cond: Box<Expr>, then: Block, else_: Option<Box<Expr>> },
    Match { scrutinee: Box<Expr>, arms: Vec<Arm> },
    While { label: Option<String>, cond: Box<Expr>, body: Block },
    Loop { label: Option<String>, body: Block },
    For { label: Option<String>, pat: Pat, iter: Box<Expr>, body: Block },
    /// A block used as an expression: the body of an `else`, a closure, `unsafe` or `async`.
    Block { prefix: &'static str, block: Block },
    /// `name: do`, a block that `break name value` can leave.
    LabeledBlock { label: String, block: Block },
    Closure { prefix: String, params: Vec<(Pat, Option<Type>)>, ret: Option<Type>, body: Box<Expr> },
    Return(Option<Box<Expr>>),
    Break { label: Option<String>, value: Option<Box<Expr>> },
    Continue { label: Option<String> },
}

/// `name: value` in a struct literal, or `name` alone. Attributes may come
/// first: `@cfg(unix) fd: 0`.
#[derive(Clone, Debug)]
pub struct FieldInit {
    pub meta: Vec<Meta>,
    pub name: String,
    pub value: Option<Expr>,
}

#[derive(Clone, Debug)]
pub enum MacroBody {
    /// `name!(a, b)` or `name![a; b]`: arguments written in Rustim.
    Args { open: char, args: Vec<Expr>, seps: Vec<char> },
    /// `name! { ... }`: Rust tokens passed through untouched.
    Raw(String),
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub meta: Vec<Meta>,
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Clone, Debug)]
pub struct Pat {
    pub kind: PatKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum PatKind {
    Wild,
    Rest,
    Binding { by_ref: bool, mutable: bool, name: String, sub: Option<Box<Pat>> },
    /// A literal, possibly negative. Text is valid Rust.
    Lit(String),
    Range { lo: Option<Box<Pat>>, hi: Option<Box<Pat>>, inclusive: bool },
    /// A constant or unit variant such as `Shape.Empty` or `None`.
    Path(Vec<String>),
    TupleStruct { path: Vec<String>, pats: Vec<Pat> },
    /// `S { a, b: 0, .. }`; a field may have attributes: `S { @cfg(unix) fd, .. }`.
    Struct { path: Vec<String>, fields: Vec<(Vec<Meta>, String, Option<Pat>)>, rest: bool },
    Tuple(Vec<Pat>),
    Slice(Vec<Pat>),
    Ref { mutable: bool, pat: Box<Pat> },
    Or(Vec<Pat>),
    Paren(Box<Pat>),
}
