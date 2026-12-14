//! Single-file programs (spec 12): statements at the top of the file, the
//! body of `main`, with items among them; and the last of them, which may
//! never end, so that no `Ok(())` follows it.

use super::modules::path_of;
use super::*;

impl Gen {
    /// The statements of a single-file program, at the top of the file,
    /// with some of the items moved among them, where they may stand too.
    /// An import of a block would take a builtin's name in the whole file
    /// here: there is none.
    pub(super) fn script(&mut self, items: &mut Vec<Item>) -> Vec<Stmt> {
        self.clear_generics();
        self.scopes.push(Vec::new());
        // A `return` of `main` with a value, or a bare one, now and then.
        self.returns = self.r.one_in(3);
        let outer_body = self.body(true);
        let mut stmts: Vec<Stmt> = (0..self.r.below(5) + 1).map(|_| self.stmt(3)).collect();
        if self.r.one_in(2) {
            self.script_end(items, &mut stmts);
        }
        self.restore_body(outer_body);
        self.scopes.pop();
        self.returns = false;
        // A macro called at the top of a program is a statement there.
        let mut i = 0;
        while i < items.len() {
            if let Item::Macro(..) = items[i] {
                let Item::Macro(path, args) = items.remove(i) else { unreachable!() };
                let at = self.r.below(stmts.len() + 1);
                stmts.insert(at, Stmt::Expr(Expr::Macro(path, args)));
            } else {
                i += 1;
            }
        }
        let first = items.iter().take_while(|i| matches!(i, Item::Inner(_))).count();
        let keep = first + self.r.below(items.len() - first + 1);
        for item in items.split_off(keep) {
            let at = self.r.below(stmts.len() + 1);
            stmts.insert(at, Stmt::Item(Box::new(item)));
        }
        stmts
    }

    /// A last statement that never ends, or one that looks like one and
    /// ends: `process.exit` of a local, or a builtin's name that a function
    /// or a local takes.
    fn script_end(&mut self, items: &mut Vec<Item>, stmts: &mut Vec<Stmt>) {
        let call = match self.r.below(8) {
            0 => {
                let value = if self.returns { Some(Box::new(self.expr(1))) } else { None };
                stmts.push(Stmt::Expr(Expr::Return(value)));
                return;
            }
            1 => {
                // Taken by a local or a function, it is a call of that.
                let name = *self.r.pick::<&str>(&["todo", "unimplemented", "unreachable"]);
                self.call_taken(name, 1).unwrap_or(Expr::Builtin(name, Vec::new()))
            }
            2 => Expr::FormatCall(FormatMacro::Panic, self.format(1, true)),
            3 => {
                let root: &[&str] = if self.r.one_in(3) { &["", "std"] } else { &["std"] };
                let (name, args) = self.exit();
                let path = [root, &["process", name]].concat();
                Expr::Call(Box::new(self.path(&path, &[])), args)
            }
            4 => {
                let tree = match self.r.below(5) {
                    0 => UseTree::Name(path_of(&["std", "process"]), None),
                    1 => UseTree::Name(path_of(&["", "std", "process"]), None),
                    2 => UseTree::Name(path_of(&["std", "process"]), Some("process".into())),
                    3 => UseTree::List(
                        path_of(&["std"]),
                        vec![UseTree::Name(path_of(&["io"]), None), UseTree::Name(path_of(&["process"]), None)],
                    ),
                    _ => UseTree::List(
                        path_of(&["std", "process"]),
                        vec![UseTree::Name(path_of(&["self"]), None), UseTree::Name(path_of(&["abort"]), None)],
                    ),
                };
                items.push(Item::Use(Box::new(UseDef { attrs: Vec::new(), public: None, tree })));
                let (name, args) = self.exit();
                Expr::Call(Box::new(self.path(&["process", name], &[])), args)
            }
            5 => {
                // A local named `process`, whose method this is, if the
                // module is imported too.
                if self.r.one_in(2) {
                    let tree = UseTree::Name(path_of(&["std", "process"]), None);
                    items.push(Item::Use(Box::new(UseDef { attrs: Vec::new(), public: None, tree })));
                }
                let init = Some(self.expr(1));
                let pat = Pat::Bind { name: "process".into(), by_ref: false, mutable: false, sub: None };
                stmts.push(Stmt::Let { attrs: Vec::new(), pat, ty: None, init, els: None });
                self.bind("process");
                let (name, args) = self.exit();
                let recv = Box::new(Expr::Local("process".into()));
                Expr::Method { recv, name: name.into(), args_ty: Vec::new(), args }
            }
            6 => {
                // A function of the file that returns `!`, generic or not.
                let name = self.fn_name();
                let generic = self.r.one_in(2);
                let (generics, params) = if generic {
                    let pat = Pat::Bind { name: "v".into(), by_ref: false, mutable: false, sub: None };
                    let param = Param { attrs: Vec::new(), pat, ty: Type::Name("T".into()) };
                    (vec![GenericParam::Type("T".into(), Vec::new(), None)], vec![param])
                } else {
                    (Vec::new(), Vec::new())
                };
                let stop = Format { pieces: vec![Piece::Text("stop".into())], args: Vec::new(), named: Vec::new() };
                let body = Body::Block(Block { stmts: vec![Stmt::Expr(Expr::FormatCall(FormatMacro::Panic, stop))] });
                let f = Func {
                    attrs: Vec::new(),
                    name: name.clone(),
                    public: None,
                    quals: Quals::default(),
                    generics,
                    receiver: None,
                    params,
                    ret: Some(Type::Never),
                    preds: Vec::new(),
                    body,
                };
                items.push(Item::Fn(Box::new(f)));
                let (args_ty, args) = if generic { (vec![Type::Name("u8".into())], vec![self.expr(1)]) } else { (Vec::new(), Vec::new()) };
                Expr::Call(Box::new(self.path(&[&name], &args_ty)), args)
            }
            _ => {
                // A `loop` that no `break` leaves: one of a loop inside it
                // is still a `break` in it.
                self.breakables.push(None);
                let body = self.block(2, false);
                self.breakables.pop();
                stmts.push(Stmt::Expr(Expr::Loop { label: None, body }));
                return;
            }
        };
        // A pipe is a call of its target (spec 7).
        let call = if self.r.one_in(3) { self.piped(call) } else { call };
        let call = if self.r.one_in(5) { Expr::Paren(Box::new(call)) } else { call };
        stmts.push(Stmt::Expr(call));
    }

    /// A call written as a pipe, `a |> f(b)` for `f(a, b)`, where it has an
    /// argument to pipe.
    fn piped(&mut self, call: Expr) -> Expr {
        // A closure in shorthand is one only as an argument (spec 7).
        if matches!(&call, Expr::Call(_, args) | Expr::Method { args, .. } if matches!(args.first(), Some(Expr::Shorthand(_)))) {
            return call;
        }
        let (mut func, mut args) = match call {
            Expr::Call(f, args) if !args.is_empty() => match *f {
                Expr::Path(segs) => (PipeFn::Path(segs), args),
                Expr::Local(name) => (PipeFn::Local(name), args),
                f => return Expr::Call(Box::new(f), args),
            },
            Expr::Method { recv, name, args_ty, args } if !args.is_empty() => (PipeFn::Method { recv, name, args_ty }, args),
            other => return other,
        };
        // An attribute goes before an argument, not before the value of a
        // pipe. A comprehension that was the only argument, with no
        // parentheses of its own, takes them there.
        let value = match args.remove(0) {
            Expr::Attributed(_, x) => *x,
            x => x,
        };
        let value = match value {
            Expr::Comprehension { eager, moves, element, clauses, .. } => {
                Expr::Comprehension { eager, moves, bare: false, element, clauses }
            }
            x => x,
        };
        let args = if args.is_empty() && self.r.one_in(2) { None } else { Some(args) };
        // With no call after it, `g3[T]` is an index: `g3::[T]` (spec 5).
        if args.is_none()
            && let PipeFn::Path(segs) = &mut func
        {
            for s in segs.iter_mut().filter(|s| !s.args.is_empty()) {
                s.turbofish = true;
            }
        }
        Expr::Pipe(Box::new(value), Box::new(PipeTarget { func, args, tries: 0, closure: None }))
    }

    /// `exit` and its code, or `abort`.
    fn exit(&mut self) -> (&'static str, Vec<Expr>) {
        if self.r.one_in(2) { ("exit", vec![self.expr(1)]) } else { ("abort", Vec::new()) }
    }
}
