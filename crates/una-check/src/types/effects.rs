//! Effect polymorphism of function parameters (ADR 0062): how a body mentions a parameter,
//! for the inference of `uses of p` and `fails of p` in private functions (`spec/04 §5`).

use una_diag::Code;
use una_syntax::Span;
use una_syntax::ast::{
    Arg, Block, BlockExpr, Body, CapBindingValue, ElseBranch, Expr, ExprKind, ForSource, Handled,
    HandlingKind, Ident, LetValue, Literal, Stmt, TextPart,
};

use super::check::Checker;
use super::label::Label;
use super::ty::{Flagged, Shared, Ty};

/// How a body mentions a parameter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mentions {
    /// Called, as `p(x)`, or passed on directly as an argument, as `f(each: p)`, outside
    /// lambdas.
    pub(crate) run: bool,
    /// Mentioned any other way: bound, stored, returned or inside a lambda.
    pub(crate) other: bool,
    /// A call of it whose failure `if error pass` passes.
    pub(crate) passed: bool,
    /// The body fails on its own: a `fail`, an `if error fail` or `if none fail`, or `if error
    /// pass` on another call.
    pub(crate) own_failures: bool,
    /// The body holds a `tasks` statement or a `first of`, at any depth, lambdas included.
    pub(crate) constructs: bool,
}

/// Whether `body` holds a `tasks` statement or a `first of`, at any depth, lambdas included: one
/// pass over the body, O(its size) (ADR 0116 P9, #1148). A parameter name no identifier has
/// makes [`mentions`] scan for nothing else.
pub(crate) fn holds_task_construct(body: &Body, text: &dyn Fn(&Ident) -> String) -> bool {
    mentions(body, "\u{0}", text).constructs
}

/// How `body` mentions the parameter `name`; `text` gives the text of an identifier.
pub(crate) fn mentions(body: &Body, name: &str, text: &dyn Fn(&Ident) -> String) -> Mentions {
    let mut scan = Scan {
        name,
        text,
        found: Mentions::default(),
        lambda: 0,
        top: false,
    };
    match body {
        Body::Line(expr) => scan.top_expr(expr),
        Body::Block(block) => scan.block(block),
    }
    scan.found
}

struct Scan<'n, 't> {
    name: &'n str,
    text: &'t dyn Fn(&Ident) -> String,
    found: Mentions,
    /// How many lambdas enclose the expression scanned.
    lambda: usize,
    /// Whether the expression scanned is the whole expression of a statement, a `let` or a
    /// one-line body, where a call with effects may stand (`spec/04 §4`).
    top: bool,
}

impl Scan<'_, '_> {
    fn is_param(&self, expr: &Expr) -> bool {
        matches!(&expr.kind, ExprKind::Name(ident) if (self.text)(ident) == self.name)
    }

    fn block(&mut self, block: &Block) {
        for stmt in &block.stmts {
            self.stmt(stmt);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let(stmt) => self.value(&stmt.value),
            Stmt::Assign(stmt) => {
                self.expr(&stmt.place);
                self.value(&stmt.value);
            }
            Stmt::IfThen(stmt) => {
                self.expr(&stmt.condition);
                self.block(&stmt.block);
            }
            Stmt::For(stmt) => {
                self.source(&stmt.source);
                self.block(&stmt.block);
            }
            // Each branch is a statement of its own (`spec/19 §2` rule 4).
            Stmt::Together(stmt) => {
                for branch in &stmt.body {
                    self.stmt(branch);
                }
            }
            Stmt::Handled(handled) => self.handled(handled),
            Stmt::BlockExpr(expr) => self.block_expr(expr),
            Stmt::Stop(stmt) => {
                if let Some(condition) = &stmt.condition {
                    self.expr(condition);
                }
            }
            Stmt::Skip(_) => {}
            // The measure is never evaluated (ADR 0116 rule 7).
            Stmt::Until(stmt) => {
                self.expr(&stmt.condition);
                self.block(&stmt.block);
            }
            Stmt::Ever(stmt) => {
                // The deadline is evaluated once, before the first iteration (`spec/26 §7`).
                if let Some(within) = &stmt.within {
                    self.expr(within);
                }
                self.block(&stmt.block);
                if let Some(on_stop) = &stmt.on_stop {
                    self.block(&on_stop.block);
                }
            }
            Stmt::OnStop(on_stop) => self.block(&on_stop.block),
            // The bound is evaluated once; a started expression is a statement of its own
            // (`spec/27 §7`).
            Stmt::Tasks(stmt) => {
                self.found.constructs = true;
                if let Some(bound) = &stmt.bound {
                    self.expr(bound);
                }
                self.block(&stmt.block);
            }
            Stmt::Start(stmt) => self.handled(&stmt.handled),
        }
    }

    fn source(&mut self, source: &ForSource) {
        match source {
            ForSource::List(list) => self.expr(list),
            ForSource::Range { low, high, .. } => {
                self.expr(low);
                self.expr(high);
            }
        }
    }

    fn value(&mut self, value: &LetValue) {
        match value {
            LetValue::Handled(handled) => self.handled(handled),
            LetValue::BlockExpr(expr) => self.block_expr(expr),
        }
    }

    /// `expr` as the whole expression of a statement, a `let` or a one-line body.
    fn top_expr(&mut self, expr: &Expr) {
        self.top = true;
        self.expr(expr);
        self.top = false;
    }

    fn handled(&mut self, handled: &Handled) {
        let of_param =
            matches!(&handled.expr.kind, ExprKind::Call { callee, .. } if self.is_param(callee));
        // A `within` passes its time-out as the function's own `TimedOut` (ADR 0117 rule 5): a
        // failure of the function itself, whatever it passes on besides.
        if handled.within.is_some()
            && handled
                .handlings
                .iter()
                .any(|h| matches!(h.kind, HandlingKind::ErrorPass))
        {
            self.found.own_failures = true;
        }
        for handling in &handled.handlings {
            match &handling.kind {
                HandlingKind::ErrorPass if of_param => self.found.passed = true,
                HandlingKind::ErrorPass
                | HandlingKind::ErrorFail(_)
                | HandlingKind::NoneFail(_) => self.found.own_failures = true,
                HandlingKind::ErrorUse(_) | HandlingKind::NoneUse(_) => {}
            }
        }
        self.top_expr(&handled.expr);
        for binding in &handled.with {
            if let CapBindingValue::Handler(call) = &binding.value {
                self.args(&call.args, false);
            }
        }
        if let Some(within) = &handled.within {
            self.expr(within);
        }
        for handling in &handled.handlings {
            match &handling.kind {
                HandlingKind::ErrorUse(expr) | HandlingKind::NoneUse(expr) => self.expr(expr),
                HandlingKind::ErrorFail(variant) | HandlingKind::NoneFail(variant) => {
                    self.args(&variant.args, false);
                }
                HandlingKind::ErrorPass => {}
            }
        }
    }

    fn block_expr(&mut self, expr: &BlockExpr) {
        match expr {
            BlockExpr::If(block) => {
                self.expr(&block.condition);
                self.block(&block.then_block);
                match block.otherwise.as_ref() {
                    ElseBranch::Block(otherwise) => self.block(otherwise),
                    ElseBranch::If(next) => self.block_expr(&BlockExpr::If(next.as_ref().clone())),
                }
            }
            BlockExpr::When(when) => {
                self.expr(&when.scrutinee);
                // An arm's pattern holds no expression: its literal is a constant, since
                // interpolating in it is U4008 (`spec/07 §7` rule 3, S-28), so walking the
                // scrutinee and the bodies is complete.
                for arm in &when.arms {
                    match &arm.body {
                        Body::Line(expr) => self.expr(expr),
                        Body::Block(block) => self.block(block),
                    }
                }
            }
            BlockExpr::TogetherFor(together) => {
                self.source(&together.source);
                self.block(&together.block);
            }
            // Each branch is a statement of its own (ADR 0117 rule 6).
            BlockExpr::FirstOf(first) => {
                self.found.constructs = true;
                for branch in &first.body {
                    self.stmt(branch);
                }
            }
        }
    }

    /// Arguments of a call: a parameter given directly is passed on; `top` tells whether the
    /// call is the whole expression of its statement.
    fn args(&mut self, args: &[Arg], top: bool) {
        for arg in args {
            if self.is_param(&arg.value) {
                self.note_run(top);
            } else {
                self.expr(&arg.value);
            }
        }
    }

    /// A call of the parameter, or a call that passes it on: `top` tells whether that call is
    /// the whole expression of its statement, where its effects may stand.
    fn note_run(&mut self, top: bool) {
        if self.lambda == 0 && top {
            self.found.run = true;
        } else {
            self.found.other = true;
        }
    }

    fn expr(&mut self, expr: &Expr) {
        // Only the expression itself is at the top; its parts are not.
        let top = std::mem::replace(&mut self.top, false);
        match &expr.kind {
            ExprKind::Name(ident) => {
                if (self.text)(ident) == self.name {
                    self.found.other = true;
                }
            }
            ExprKind::Call { callee, args } => {
                if self.is_param(callee) {
                    self.note_run(top);
                } else {
                    self.expr(callee);
                }
                self.args(args, top);
            }
            ExprKind::MethodCall { target, args, .. } => {
                self.expr(target);
                self.args(args, top);
            }
            ExprKind::CapOp { args, .. } => {
                for arg in args {
                    self.expr(&arg.value);
                }
            }
            ExprKind::Lambda { params, body } => {
                if params.iter().any(|p| (self.text)(&p.name) == self.name) {
                    return;
                }
                self.lambda += 1;
                self.expr(body);
                self.lambda -= 1;
            }
            // `attempt f(x)` and `(f(x))` stand where the call does (#270).
            ExprKind::Paren(inner)
            | ExprKind::Attempt {
                operand: inner,
                within: None,
            } => {
                self.top = top;
                self.expr(inner);
            }
            ExprKind::Attempt {
                operand: inner,
                within: Some(within),
            } => {
                self.top = top;
                self.expr(inner);
                self.top = false;
                self.expr(within);
            }
            // `is` reads only its value: its literal is a constant, since interpolating in it is
            // U4008 (`spec/07 §7` rule 3, S-28), so walking `value` alone is complete.
            ExprKind::Old(inner)
            | ExprKind::Unary { operand: inner, .. }
            | ExprKind::Field { target: inner, .. }
            | ExprKind::Is { value: inner, .. }
            | ExprKind::In { value: inner, .. } => self.expr(inner),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::IfLine {
                condition,
                then,
                otherwise,
            } => {
                self.expr(condition);
                self.expr(then);
                self.expr(otherwise);
            }
            ExprKind::Checked {
                value, predicate, ..
            } => {
                self.expr(value);
                self.expr(predicate);
            }
            ExprKind::Fail(variant) => {
                if self.lambda == 0 {
                    self.found.own_failures = true;
                }
                for arg in &variant.args {
                    self.expr(&arg.value);
                }
            }
            ExprKind::List(items) => {
                for item in items {
                    self.expr(item);
                }
            }
            ExprKind::Literal(Literal::Text(text)) => {
                for part in &text.parts {
                    if let TextPart::Interpolation(inner) = part {
                        self.expr(inner);
                    }
                }
            }
            ExprKind::Literal(_)
            | ExprKind::UpperName(_)
            | ExprKind::CapRef(_)
            | ExprKind::Result
            | ExprKind::It
            | ExprKind::Error => {}
        }
    }
}

/// What the arguments of one call of a function with `of` clauses contribute to it.
#[derive(Clone, Debug, Default)]
pub(crate) struct OfFound {
    /// An argument for a `uses of` parameter performs effects.
    pub(crate) effects: bool,
    /// The error kind an argument for the `fails of` parameter fails with.
    pub(crate) fails: Option<Ty>,
}

/// The callee of the call whose arguments are being checked, for its `of` clauses.
#[derive(Clone, Debug)]
pub(crate) struct OfCallee {
    pub(crate) uses_of: Vec<usize>,
    pub(crate) fails_of: Option<usize>,
    /// Its own error kind, `fails E`, which an argument for `fails of` must share (ADR 0062
    /// E5).
    pub(crate) own_fails: Option<Ty>,
    /// For a prelude function, its name, whose calls `spec/07 §7` rule 9 describes.
    pub(crate) prelude: Option<String>,
    /// For a function of the package, the label each `of` parameter's argument runs under, by
    /// parameter: its decisions on type parameters, instantiated (ADR 0067 amendment).
    pub(crate) raises: std::collections::BTreeMap<usize, Label>,
}

/// The argument being checked, given for a parameter that an `of` clause names.
#[derive(Clone, Debug)]
pub(crate) struct OfArgument {
    /// The parameter it is given for.
    pub(crate) target: usize,
    /// Whether the parameter is named by `uses of`, so the argument may perform effects.
    pub(crate) uses: bool,
    /// Whether it is named by `fails of`, so the argument may fail.
    pub(crate) fails: bool,
    /// The error kind it must fail with, the callee's own.
    pub(crate) kind: Option<Ty>,
    /// The call the argument is given to.
    pub(crate) call: Span,
    /// The label the callee runs it under, or `None` while an argument that decides it is not
    /// checked: there is no label to read then.
    decided: Option<OfDecided>,
    /// Whether every other argument of the call is checked.
    complete: bool,
}

/// What decides how an argument for an `of` parameter runs, once it is known.
#[derive(Clone, Debug)]
pub(crate) struct OfDecided {
    /// The label that raises the program counter of a lambda's body: for the prelude, what
    /// decides how often it runs.
    raise: Label,
    /// For `first_where`, whose calls stop at the first accepted element: the lambda's result
    /// label raises the program counter of its effects too.
    by_result: bool,
    /// What `raise` was resolved from, resolved again once the declaration ends (#2853).
    source: OfRaise,
}

impl OfArgument {
    /// What decides how a function value or a parameter passed on runs, when every argument of
    /// the call is checked: until then, it waits as an [`OfPending`].
    fn settled(&self) -> Option<OfDecided> {
        self.decided.clone().filter(|_| self.complete)
    }

    /// The argument with what decides how a lambda runs, when that is known. A lambda is
    /// checked after the arguments that are not lambdas.
    pub(crate) fn running(self) -> Option<(Self, OfDecided)> {
        let decided = self.decided.clone()?;
        Some((self, decided))
    }
}

/// An argument for an `of` parameter that was checked before another argument of its call. The
/// label it runs under is decided by the call's arguments, in whatever order they are written
/// (`spec/07 §3` rule 4, `§7` rule 9), so what that label decides waits for the last of them.
#[derive(Clone, Debug)]
pub(crate) struct OfPending {
    /// The parameter it is given for.
    pub(crate) target: usize,
    /// The program counter and the floors where it is written, as in a branch of an `if`.
    pub(crate) ctx: super::check::Ctx,
    pub(crate) span: Span,
    pub(crate) what: OfGiven,
}

/// What an [`OfPending`] argument is.
#[derive(Clone, Debug)]
pub(crate) enum OfGiven {
    /// A function value, of this type.
    Function(Ty),
    /// A parameter of the function being checked that an `of` clause names, passed on: its
    /// name, its index and its type.
    Param(String, usize, Ty),
}

/// What decides the label an argument for an `of` parameter runs under. A type variable in it
/// can rise after the argument is checked, by a later argument or by the argument itself, so
/// the label is resolved again with the declaration's final labels (#2853).
#[derive(Clone, Debug)]
pub(crate) enum OfRaise {
    /// Nothing raises it.
    Public,
    /// A function of the package: its decisions on type parameters, instantiated.
    Decided(Label),
    /// `map`, `filter` and `fold`, and the dense methods: the top labels of the values they
    /// visit.
    Top(Vec<Ty>),
    /// `first_where`: the deep label of the list.
    Deep(Ty),
    /// The `update` of a map: the map's top label, its key position's labels and the key's.
    Update(Ty, Option<Ty>),
    /// A standard function whose raise is not declared ([`Decides::of`]): every label of its
    /// other arguments, so an undeclared one is raised too much, never too little.
    Every(Vec<Ty>),
}

impl OfCallee {
    /// Whether an `of` clause names the parameter `target`. O(u) for `u` such parameters.
    pub(crate) fn names(&self, target: usize) -> bool {
        self.fails_of == Some(target) || self.uses_of.contains(&target)
    }
}

/// What decides how often, and whether, a standard function calls its function argument
/// (`spec/07 §7` rule 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decides {
    /// The top label of the first argument, whose elements it visits in order.
    First,
    /// The labels of the first argument and of its elements, and of the function's own result,
    /// since it stops at the first element the function accepts.
    Accepted,
    /// The map's top label, its key position's labels and the key's (ADR 0119 IF7).
    Key,
    /// The top labels of the dense values it visits, by parameter (ADR 0120 IF5).
    Shapes(&'static [&'static str]),
}

impl Decides {
    /// What decides the calls that the standard function `name` makes of its function argument.
    /// Every standard function with a parameter of function type is listed here
    /// (`every_standard_function_argument_has_a_declared_raise`).
    pub(crate) fn of(name: &str) -> Option<Self> {
        Some(match name {
            "map" | "filter" | "fold" => Self::First,
            "first_where" => Self::Accepted,
            "update" => Self::Key,
            "dense_array_map" | "dense_array_update" | "dense_array_fold" => Self::Shapes(&["a"]),
            "dense_array_zip_map" => Self::Shapes(&["a", "with_"]),
            "dense_matrix_map" | "dense_matrix_update" | "dense_matrix_fold" => {
                Self::Shapes(&["m"])
            }
            "dense_matrix_zip_map" => Self::Shapes(&["m", "with_"]),
            "dense_tensor_map" | "dense_tensor_update" | "dense_tensor_fold" => {
                Self::Shapes(&["t"])
            }
            "dense_tensor_zip_map" => Self::Shapes(&["t", "with_"]),
            _ => return None,
        })
    }

    /// Whether one of the arguments that decide those calls is a parameter of the standard
    /// function `name` that `waits` holds of: while one is not checked, no label is known. For
    /// a function that is not listed, every parameter but `target`, the function argument,
    /// decides them.
    fn undecided(
        name: &str,
        target: usize,
        params: &[super::env::ParamDef<'_>],
        waits: impl Fn(usize) -> bool,
    ) -> bool {
        let named = |param: &str| {
            params
                .iter()
                .position(|p| p.name == param)
                .is_some_and(&waits)
        };
        match Self::of(name) {
            Some(Self::First | Self::Accepted) => waits(0),
            Some(Self::Key) => waits(0) || named("key"),
            Some(Self::Shapes(names)) => names.iter().any(|name| named(name)),
            None => (0..params.len()).any(|index| index != target && waits(index)),
        }
    }

    /// Whether the standard function `name` may stop by the result of its function argument, as
    /// `first_where` does: also when it is not listed, since nothing says that it does not.
    fn by_result(name: &str) -> bool {
        Self::of(name).is_none_or(|decides| decides == Self::Accepted)
    }
}

/// What raises the program counter of the function argument of the standard function `name`,
/// from the arguments `checked`, among them each one that decides it ([`Decides::undecided`]):
/// the one place that says so, for the checks of the argument's effects and for the `quiet`
/// mark of the call. `target` is the function argument, when the call's other ones do not
/// matter. A call without an argument that decides the raise is rejected for it.
pub(crate) fn standard_raise(
    name: &str,
    target: Option<usize>,
    params: &[super::env::ParamDef<'_>],
    checked: &[super::call::Checked<'_>],
) -> OfRaise {
    let argument = |param: &str| {
        checked
            .iter()
            .find(|(_, _, _, name)| *name == param)
            .map(|(_, found, _, _)| found.clone())
    };
    let first = || params.first().and_then(|first| argument(first.name));
    let raise = match Decides::of(name) {
        Some(Decides::First) => first().map(|list| OfRaise::Top(vec![list])),
        Some(Decides::Accepted) => first().map(OfRaise::Deep),
        Some(Decides::Key) => first().map(|map| OfRaise::Update(map, argument("key"))),
        Some(Decides::Shapes(names)) => names
            .iter()
            .map(|name| argument(name))
            .collect::<Option<Vec<Ty>>>()
            .map(OfRaise::Top),
        None => {
            let own = target
                .and_then(|target| params.get(target))
                .map(|param| param.name);
            let others = checked
                .iter()
                .filter(|(_, _, _, name)| Some(*name) != own)
                .map(|(_, found, _, _)| found.clone())
                .collect();
            Some(OfRaise::Every(others))
        }
    };
    raise.unwrap_or(OfRaise::Public)
}

/// A call of a standard function that applies a function argument, kept until the declaration
/// ends, when the labels that raise that argument's program counter are final
/// ([`Checker::settle_callbacks`]).
#[derive(Clone, Debug)]
pub(crate) struct CallbackCall {
    span: Span,
    callee: usize,
    raise: OfRaise,
    /// The types of the function arguments.
    functions: Vec<Ty>,
    /// Whether the call stops by the function's result, as `first_where` does.
    by_result: bool,
}

impl OfRaise {
    /// Whether a type variable in it can still rise.
    fn varies(&self) -> bool {
        match self {
            Self::Public => false,
            Self::Decided(label) => label.symbols.iter().any(|s| s.starts_with('?')),
            Self::Top(tys) | Self::Every(tys) => tys.iter().any(varies),
            Self::Deep(ty) | Self::Update(ty, None) => varies(ty),
            Self::Update(map, Some(key)) => varies(map) || varies(key),
        }
    }
}

/// Whether `ty` holds a type variable, or a label that names one, which can still rise.
fn varies(ty: &Ty) -> bool {
    let flags = ty.flags();
    flags.var || flags.var_label
}

/// How an argument for an `of` parameter that ran effects or failures was given.
#[derive(Clone, Debug)]
pub(crate) enum OfSite {
    /// A lambda; whether its body performs effects.
    Lambda(bool),
    /// A function value: its type, whose own label raises the label it runs under.
    Function(Ty),
    /// A parameter of the function being checked that an `of` clause names, passed on: its
    /// name and its index.
    Param(String, usize),
}

/// An argument for an `of` parameter that ran effects or failures under a label resolved
/// while a type variable in it could still rise, checked again once the declaration ends
/// ([`Checker::settle_raises`], #2853).
#[derive(Clone, Debug)]
pub(crate) struct UnsettledRaise {
    span: Span,
    source: OfRaise,
    site: OfSite,
    /// The call the argument is given to.
    call: Span,
    /// Whether labels were checked where it was given; otherwise the raise only feeds the
    /// function's summary.
    labels: bool,
    /// The program counter it was checked under: the caller's, joined with the raise.
    checked: Label,
    /// For `first_where`: the type of the argument's result, and its top label as checked.
    result: Option<(Ty, Label)>,
}

/// A lambda checked in its caller's context, as the argument of an `of` parameter.
#[derive(Clone, Debug)]
pub(crate) struct OfLambda {
    pub(crate) argument: OfArgument,
    /// The lambda depth of its body.
    pub(crate) depth: usize,
    /// Whether its body performs effects.
    pub(crate) effects: bool,
    /// The error kind its body fails with.
    pub(crate) fails: Option<Ty>,
}

impl Checker<'_, '_, '_> {
    /// The lambda depth that counts for authority: lambdas checked in their caller's context
    /// do not count (ADR 0062).
    pub(crate) fn own_depth(&self) -> usize {
        self.lambda_depth.saturating_sub(self.inherited)
    }

    /// Notes that the code being checked performs an effect, for the lambda of an `of`
    /// parameter whose body it is.
    pub(crate) fn note_effect(&mut self) {
        let depth = self.lambda_depth;
        if let Some(lambda) = self.of_lambdas.last_mut()
            && lambda.depth == depth
        {
            lambda.effects = true;
        }
    }

    /// For a failure of kind `kind` raised directly in the body of the lambda of a `fails of`
    /// parameter: records it, and tells whether it was handled here.
    pub(crate) fn of_lambda_fails(&mut self, kind: Option<usize>, span: Span) -> bool {
        let depth = self.lambda_depth;
        let Some(lambda) = self.of_lambdas.last_mut() else {
            return false;
        };
        if lambda.depth != depth || !lambda.argument.fails {
            return false;
        }
        // With the callee's own kind, the ordinary check of `fail` compares with it.
        if let Some(own) = lambda.argument.kind.clone() {
            lambda.fails = Some(own);
            return false;
        }
        let Some(kind) = kind else {
            return true;
        };
        let raised = Ty::Kind(kind, Vec::new().into());
        match lambda.fails.clone() {
            Some(Ty::Kind(first, _)) if first != kind => {
                let (first, kind) = (self.env.kind_display(first), self.env.kind_display(kind));
                self.report.error(
                    Code::U3009,
                    span,
                    format!("this lambda already fails with `{first}`, so it cannot fail with a variant of `{kind}`"),
                );
            }
            Some(_) => {}
            None => {
                if let Some(lambda) = self.of_lambdas.last_mut() {
                    lambda.fails = Some(raised);
                }
            }
        }
        true
    }

    /// The index of the parameter `name` of the function being checked when an `of` clause
    /// names it and `name` still means it.
    pub(crate) fn of_param(&self, name: &str) -> Option<usize> {
        let def = self.current.and_then(|id| self.env.functions.get(id))?;
        let index = def.params.iter().position(|param| param.name == name)?;
        if self.local_index(name) != Some(index) {
            return None;
        }
        (def.uses_of.contains(&index) || def.fails_of == Some(index)).then_some(index)
    }

    /// The error kind of the function being checked when it fails by `fails of p`: its own
    /// `fails E`, or the kind of its argument, a hidden parameter in its body (ADR 0062).
    pub(crate) fn of_kind(&self) -> Option<Ty> {
        let def = self.current.and_then(|id| self.env.functions.get(id))?;
        def.fails_of?;
        Some(
            def.fails
                .clone()
                .unwrap_or(Ty::Param(def.type_params.len())),
        )
    }

    /// The effects and failure of the parameter `index` of the function being checked, run
    /// or passed on at `span`: allowed only under a public program counter (ADR 0062 E4), for
    /// its effects under a public timing floor too (`spec/27 §5` rule 8, `§6` rule 8), with the
    /// label `raise` of the callee that it is passed on to, and in the function's own context.
    /// O(1) besides the labels it compares.
    pub(crate) fn run_of_param(
        &mut self,
        name: &str,
        index: usize,
        span: Span,
        raise: &Label,
        own: &Label,
    ) -> OfFound {
        let Some(def) = self
            .current
            .and_then(|id| self.env.functions.get(id))
            .cloned()
        else {
            return OfFound::default();
        };
        let effects = def.uses_of.contains(&index);
        let fails = (def.fails_of == Some(index))
            .then(|| self.of_kind())
            .flatten();
        // The callee runs the parameter under `raise`. Its part that is a decision on this
        // function's own type parameters is this function's callers' to check, as for a call
        // of the parameter here (ADR 0067 amendment); the rest is checked now.
        let raise = &self.top_of(&Ty::Bool.with_label(raise));
        let (decided, rest) = self.split_decisions(raise);
        self.raise_of(index, &decided);
        let raise = &rest;
        if self.pass == super::authority::Pass::Check {
            if self.own_depth() > 0 {
                self.report.error(
                    Code::U3006,
                    span,
                    format!("`{name}` runs the effects its caller chose, so it is called or passed on only in the body itself, not in a lambda"),
                );
            } else if !self.ctx.pc.is_public() {
                let pc = self.ctx.pc.clone();
                let mut diagnostic = self.report.make(
                    Code::U4002,
                    span,
                    format!("`{name}` runs effects that this function cannot see, so it is called only under a `public` condition, and this one is `{pc}`"),
                );
                if let Some(from) = self.ctx.pc_from {
                    diagnostic
                        .related
                        .push(self.report.related(from, "the condition that raises it"));
                }
                self.name_answer(
                    &mut diagnostic,
                    super::flow::Carrier::Condition,
                    &pc,
                    &Label::public(),
                );
                self.report.push(diagnostic);
            } else if effects
                && self.labels()
                && let Some((t, within, construct)) =
                    self.ctx.timing.clone().filter(|(t, _, _)| !t.is_public())
            {
                // The timing floor of `e within d` and of a branch of `first of` (`spec/27 §5`
                // rule 8, `§6` rule 8; ADR 0117 IF2, IF3): a call with effects inside it runs
                // under `pc ⊔ t`. The effects of `p` are not known here, so their bound is
                // `public`, as under the program counter above, and any `t` above it is U4002,
                // for a call of `p` and for passing it on (`spec/07 §7` rule 9).
                let place = construct.place();
                let words = construct.words();
                let mut diagnostic = self.report.make(
                    Code::U4002,
                    span,
                    format!("`{name}` runs effects that this function cannot see, and it runs them {place}, depending on `{t}` timing, which whether they happen would reveal"),
                );
                diagnostic
                    .related
                    .push(self.report.related(within, format!("the `{words}`")));
                self.report.push(diagnostic);
            } else if effects && self.depth_effect(span, &Label::public(), &Label::public()) {
                // ADR 0117 amendment of 2026-12-11 (B.4): the effects of `p` are not known
                // here, so their bound is `public`, and the depth floor of a started task above
                // it was reported.
            } else if !own.is_public() {
                // A call of a function value labeled `own` is a call under `pc ⊔ own`
                // (`spec/07 §3` rule 4, #216), and passing it on runs it there too.
                self.flow_error(
                    Code::U4002,
                    span,
                    format!("`{name}` is a `{own}` function that runs effects this function cannot see, so running it is running them under a `{own}` condition, which they would reveal"),
                    super::flow::Carrier::Condition,
                    own,
                    &Label::public(),
                );
            } else if !raise.is_public() {
                // Passed on to a function that runs it under its own raised program counter,
                // as the prelude does over a labeled list (`spec/07 §7` rule 9).
                self.flow_error(
                    Code::U4002,
                    span,
                    format!("`{name}` runs effects and failures that this function cannot see, and the callee runs it under a `{raise}` condition that the call's other arguments decide, which they would reveal"),
                    super::flow::Carrier::Condition,
                    raise,
                    &Label::public(),
                );
            }
        }
        if effects {
            self.note_effect();
        }
        OfFound { effects, fails }
    }
}

impl<'a> Checker<'_, 'a, '_> {
    /// The argument for parameter `target` of `of`, when an `of` clause names it, with the
    /// label that raises the program counter of a lambda given there (`spec/07 §7` rule 9).
    /// `waiting` are the arguments of the call that are not in `checked` yet, each with its
    /// parameter: while one of them decides the label, there is none.
    pub(crate) fn of_slot(
        &self,
        of: &OfCallee,
        target: usize,
        checked: &[super::call::Checked<'a>],
        waiting: &[(usize, &Arg, Option<usize>)],
        params: &[super::env::ParamDef<'a>],
        call: Span,
    ) -> Option<OfArgument> {
        let uses = of.uses_of.contains(&target);
        let fails = of.fails_of == Some(target);
        if !uses && !fails {
            return None;
        }
        let undecided = of.prelude.as_deref().is_some_and(|name| {
            Decides::undecided(name, target, params, |index| {
                waiting.iter().any(|(_, _, other)| *other == Some(index))
            })
        });
        let source = || match of.prelude.as_deref() {
            Some(name) => (
                standard_raise(name, Some(target), params, checked),
                Decides::by_result(name),
            ),
            // A function of the package decides on its type parameters, whose variables are
            // resolved again once the declaration ends ([`Checker::settle_raises`]).
            None => (
                of.raises
                    .get(&target)
                    .map_or(OfRaise::Public, |raise| OfRaise::Decided(raise.clone())),
                false,
            ),
        };
        let decided = (!undecided).then(|| {
            let (source, by_result) = source();
            OfDecided {
                raise: self.of_raise(&source),
                by_result,
                source,
            }
        });
        Some(OfArgument {
            target,
            uses,
            fails,
            kind: if fails { of.own_fails.clone() } else { None },
            call,
            decided,
            complete: waiting.iter().all(|(_, _, other)| other.is_none()),
        })
    }

    /// Checks each of `pending`, the arguments for `of` parameters that another argument of the
    /// call at `call` followed, under the label that every argument, now in `checked`, decides.
    /// The diagnostics are at the argument, as when it is written last. O(p · n) for `p` such
    /// arguments of `n`.
    pub(crate) fn settle_pending(
        &mut self,
        of: &OfCallee,
        pending: Vec<OfPending>,
        checked: &[super::call::Checked<'a>],
        params: &[super::env::ParamDef<'a>],
        call: Span,
    ) {
        for argument in pending {
            let Some(slot) = self.of_slot(of, argument.target, checked, &[], params, call) else {
                continue;
            };
            let span = argument.span;
            let Some(decided) = slot.settled() else {
                self.report.error(
                    Code::U8001,
                    span,
                    "internal error: every argument of this call is checked, and the label its callee runs this one under is not known",
                );
                continue;
            };
            self.within(argument.ctx, |checker| match &argument.what {
                OfGiven::Function(found) => {
                    checker.function_value_runs(span, found, &slot, &decided);
                }
                OfGiven::Param(name, index, ty) => {
                    checker.of_param_given(name, *index, span, ty, &slot);
                }
            });
        }
    }

    /// The label that raises the program counter of an argument for an `of` parameter,
    /// resolved from `source` with the labels its variables have now (`spec/07 §7` rule 9).
    pub(crate) fn of_raise(&self, source: &OfRaise) -> Label {
        match source {
            OfRaise::Public => Label::public(),
            OfRaise::Decided(raise) => self.top_of(&Ty::Bool.with_label(raise)),
            // The prelude's functions call their argument once per element of `xs`, and
            // `first_where` stops at the first accepted one.
            OfRaise::Top(values) => values.iter().fold(Label::public(), |label, value| {
                label.join(&self.top_of(value))
            }),
            OfRaise::Deep(list) => self.deep(list),
            // The `update` of a map or a hash map calls `change` once, with the stored value
            // or `initial` depending on whether the map holds the key: under the map's top
            // label, its key position's labels and the key's (ADR 0119 IF7).
            OfRaise::Update(map, key) => {
                let map = self.labeled(map);
                let keys = match map.unlabeled() {
                    Ty::Map(key, _) => self.raise_of_every(key),
                    Ty::Coll(una_core::Coll::HashMap, kv) => kv
                        .first()
                        .map_or_else(Label::public, |key| self.raise_of_every(key)),
                    _ => Label::public(),
                };
                let key = key
                    .as_ref()
                    .map_or_else(Label::public, |key| self.deep(key));
                map.top_label().join(&keys).join(&key)
            }
            OfRaise::Every(values) => values.iter().fold(Label::public(), |label, value| {
                label.join(&self.raise_of_every(&self.labeled(value)))
            }),
        }
    }

    /// Every label of `ty`, for the raise of an `of` parameter's argument: starred, with the
    /// plain `ℓ_T` of its own positions beside it, which [`Self::split_decisions`] leaves to
    /// be checked in this function (U4002) rather than at its callers.
    fn raise_of_every(&self, ty: &Ty) -> Label {
        let kinds = &self.env.kind_labels;
        ty.every_label(kinds).join(&ty.compared_label(kinds))
    }

    /// Records the call at `span` of `def`, a standard function that applies a function
    /// argument, with the arguments `checked`: the argument runs under the call's program
    /// counter joined with what decides its calls and with its own label (`spec/07 §3` rule 4,
    /// `§7` rule 9), and the call is `quiet` when that is above `public` (`spec/26 §6` rule 4),
    /// in whatever form the function is given.
    pub(crate) fn callback_call(
        &mut self,
        span: Span,
        callee: usize,
        def: &super::env::FnDef<'_>,
        checked: &[super::call::Checked<'_>],
    ) {
        if self.pass != super::authority::Pass::Check
            || !super::timing::applies_function(self.env, def)
        {
            return;
        }
        self.callback_calls.push(CallbackCall {
            span,
            callee,
            raise: standard_raise(def.name, None, &def.params, checked),
            functions: checked
                .iter()
                .filter(|(_, _, param, _)| matches!(param.unlabeled(), Ty::Fn(_)))
                .map(|(_, found, _, _)| found.clone())
                .collect(),
            by_result: Decides::by_result(def.name),
        });
    }

    /// Marks each [`CallbackCall`] of the declaration whose function argument runs under a label
    /// above `public`, with the final labels of the declaration's variables. No program is
    /// known whose labels rise between the call and this point, since this pass starts with
    /// the solved labels of each `var`; the mark is made here so that it need not rely on that.
    /// Labels only rise, and a mark refuses nothing, so reading them here is no read of a
    /// lambda parameter's labels (#3101). O(C × S) for `C` such calls with arguments of size `S`.
    pub(crate) fn settle_callbacks(&mut self) {
        let calls = std::mem::take(&mut self.callback_calls);
        if calls.is_empty() {
            return;
        }
        let saved = self.vars.set_mode(super::unify::ReadMode::Off);
        for call in calls {
            let mut raise = self.of_raise(&call.raise);
            for function in &call.functions {
                let function = self.labeled(function);
                raise = raise.join(&function.top_label());
                if call.by_result
                    && let Ty::Fn(function) = function.unlabeled()
                {
                    raise = raise.join(&function.result.top_label());
                }
            }
            if !raise.is_public() {
                self.findings.quiet_calls.insert(call.span, call.callee);
            }
        }
        self.vars.set_mode(saved);
    }

    /// Records that the argument at `span` for an `of` parameter of the call at `call` ran
    /// effects or failures under the program counter `checked`, its raise resolved from
    /// `source` while a type variable in it could still rise (#2853). A parameter passed on
    /// is recorded in every pass, `via` bodies included, since its final raise feeds the
    /// function's summary; the other arguments only where labels are checked.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn unsettled_raise(
        &mut self,
        span: Span,
        call: Span,
        source: &OfRaise,
        site: OfSite,
        checked: Label,
        result: Option<(Ty, Label)>,
    ) {
        let labels = self.labels();
        let value = matches!(&site, OfSite::Function(ty) if varies(ty));
        let result_varies = result.as_ref().is_some_and(|(ty, _)| varies(ty));
        let param = matches!(site, OfSite::Param(..));
        if !(labels || param) || !(source.varies() || value || result_varies) {
            return;
        }
        self.unsettled_raises.push(UnsettledRaise {
            span,
            source: source.clone(),
            site,
            call,
            labels,
            checked,
            result,
        });
    }

    /// Resolves again, with the final labels of the declaration's variables, the label each
    /// argument recorded by [`Checker::unsettled_raise`] runs under (`spec/07 §7` rules 2, 8
    /// and 9).
    /// - A parameter passed on: the part of the final raise that is a decision on the
    ///   function's own type parameters joins its summary, in pass 1, as a call of the
    ///   parameter does (ADR 0067 amendment), so its callers check their arguments under it;
    ///   the summaries' fixpoint runs again when it grows. The rest is U4002 when it is not
    ///   below the rest as checked, which the parameter's own check requires to be `public`.
    /// - Any other argument: a raise not below the program counter it was checked under is
    ///   U4003 at a lambda with effects, and U4002 otherwise, as the effect or failure would
    ///   have been had the labels been final then.
    ///
    /// O(R × S + D log D) for `R` such arguments of types of size `S` and `D` diagnostics of
    /// the declaration, whose U4002 and U4003 places are gathered once.
    pub(crate) fn settle_raises(&mut self) {
        if self.unsettled_raises.is_empty() {
            return;
        }
        let raises = std::mem::take(&mut self.unsettled_raises);
        let top = self.top();
        let mut refused: std::collections::BTreeSet<una_diag::Location> = self
            .report
            .diagnostics
            .get(self.started..)
            .unwrap_or_default()
            .iter()
            .filter(|d| d.code == Code::U4002 || d.code == Code::U4003)
            .map(|d| d.primary.clone())
            .collect();
        for raise in raises {
            let mut now = self.of_raise(&raise.source);
            let mut checked = raise.checked.clone();
            match &raise.site {
                OfSite::Function(ty) => now = value_raise(&now, &self.vars.resolve_labels(ty).0),
                OfSite::Param(_, index) => {
                    let (decided, rest) = self.split_decisions(&now);
                    self.raise_of(*index, &decided);
                    now = rest;
                    checked = self.split_decisions(&checked).1;
                }
                OfSite::Lambda(_) => {}
            }
            if !raise.labels || self.pass != super::authority::Pass::Check {
                continue;
            }
            let (what, code) = match &raise.site {
                OfSite::Lambda(true) => ("this lambda".to_owned(), Code::U4003),
                OfSite::Lambda(false) => ("this lambda".to_owned(), Code::U4002),
                OfSite::Function(_) => ("this function".to_owned(), Code::U4002),
                OfSite::Param(name, _) => (format!("`{name}`"), Code::U4002),
            };
            let place = self.report.location(raise.span);
            if !super::flow::below(&now, &checked, &top) {
                if refused.insert(place) {
                    let mut diagnostic = self.report.make(
                        code,
                        raise.span,
                        format!("the callee runs {what} under a `{now}` condition, and its effects and failures were checked under `{checked}`, before a type variable that decides the condition rose, which they would reveal"),
                    );
                    diagnostic.related.push(self.report.related(
                        raise.call,
                        "the call, whose type variable rose after this argument was checked",
                    ));
                    self.name_answer(
                        &mut diagnostic,
                        super::flow::Carrier::Condition,
                        &now,
                        &checked,
                    );
                    self.report.push(diagnostic);
                }
                continue;
            }
            if let Some((ty, label)) = &raise.result {
                let result = self.top_of(ty);
                if !super::flow::below(&result, label, &top) && !refused.contains(&place) {
                    refused.insert(place);
                    self.stops_by_result(raise.span, &result, &what);
                }
            }
        }
    }

    /// Records what an argument for an `of` parameter contributes to the call: its effects
    /// when the parameter's `uses of` allows them, its failure when its `fails of` does.
    pub(crate) fn record_of(&mut self, slot: &OfArgument, found: OfFound, span: Span, what: &str) {
        if self.pass == super::authority::Pass::Check {
            if found.effects && !slot.uses {
                self.report.error(
                    Code::U3003,
                    span,
                    format!("{what} performs effects, and its parameter has no `uses of` clause, so they would exceed the callee's header"),
                );
            }
            match (&found.fails, slot.fails, &slot.kind) {
                (Some(_), false, _) => self.report.error(
                    Code::U3009,
                    span,
                    format!("{what} can fail, and its parameter has no `fails of` clause, so the callee cannot pass the failure"),
                ),
                (Some(found_kind), true, Some(kind)) if self.resolve_unlabeled(found_kind) != self.resolve_unlabeled(kind) => {
                    let (found_kind, kind) = (self.show(found_kind), self.show(kind));
                    self.report.error(
                        Code::U3009,
                        span,
                        format!("{what} fails with `{found_kind}`, and the callee fails with `{kind}`, which its argument must share"),
                    );
                }
                _ => {}
            }
        }
        if let Some(total) = self.of_found.last_mut() {
            total.effects |= found.effects && slot.uses;
            if slot.fails && found.fails.is_some() {
                total.fails = found.fails;
            }
        }
    }

    /// A function value given for the `of` parameter of `slot` at `span`: the callee performs its
    /// effects and failures, so its `uses` are needed here, under the program counter that the
    /// call raises ([`Self::function_value_runs`]), and are taken out of the type that flows
    /// into the parameter.
    pub(crate) fn of_function_value(
        &mut self,
        span: Span,
        found: &Ty,
        named: bool,
        slot: &OfArgument,
    ) -> Ty {
        // The labels stay: those of the value's parameter and result types, symbolic ones of
        // type parameters included, flow into the parameter's type as for any argument (#210).
        let (label, Ty::Fn(function)) = self.vars.resolve_labels(found) else {
            return found.clone();
        };
        let mut function = (*function).clone();
        let value = OfFound {
            effects: !function.uses.is_empty(),
            fails: function.fails.clone(),
        };
        // A named function's `uses` were needed where it is named, which is here.
        if slot.uses && !named && !function.uses.is_empty() {
            let level = self.frames.len();
            self.needs_site("this function", &function.uses, span, level);
        }
        match slot.settled() {
            Some(decided) => self.function_value_runs(span, found, slot, &decided),
            None => self.of_pending.push(OfPending {
                target: slot.target,
                ctx: self.ctx.clone(),
                span,
                what: OfGiven::Function(found.clone()),
            }),
        }
        self.record_of(slot, value, span, "this function");
        if slot.uses {
            function.uses = Vec::new();
        }
        if slot.fails {
            function.fails = None;
        }
        Ty::Fn(Shared::new(function)).with_label(&label)
    }

    /// The callee runs the function value `found`, given at `span`, under the program counter
    /// raised by `slot`: its effects and its failure are checked there, as for a call
    /// (`spec/07 §7` rule 9).
    fn function_value_runs(
        &mut self,
        span: Span,
        found: &Ty,
        slot: &OfArgument,
        decided: &OfDecided,
    ) {
        let (label, Ty::Fn(function)) = self.vars.resolve_labels(found) else {
            return;
        };
        // Running a labeled function value is running it under its label (`spec/07 §3` rule 4).
        let raise = &value_raise(&decided.raise, &label);
        let effects: &[super::ty::FnUse] = if slot.uses { &function.uses } else { &[] };
        let fallible = slot.fails && function.fails.is_some();
        if !effects.is_empty() || fallible {
            self.call_under_pc(span, "this function", effects, fallible, false, raise);
        }
        // As for a lambda: `first_where` stops at the first element the function accepts, so
        // its effects and failures reveal its labeled result (ADR 0067 L4).
        let result = (decided.by_result && (!function.uses.is_empty() || function.fails.is_some()))
            .then(|| self.top_of(&function.result).join(&label));
        if let Some(result) = &result {
            self.stops_by_result(span, result, "this function");
        }
        // A variable in the raise, the value's type or its result may rise after this point
        // (#2853).
        if !effects.is_empty() || fallible || result.is_some() {
            let checked = self.ctx.pc.join(raise);
            let result = result.map(|label| (function.result.clone(), label));
            self.unsettled_raise(
                span,
                slot.call,
                &decided.source,
                OfSite::Function(found.clone()),
                checked,
                result,
            );
        }
    }

    /// The parameter `name` of the function being checked, of type `ty` and named by an `of`
    /// clause, given at `span` for the `of` parameter of `slot`: the callee runs it there.
    pub(crate) fn of_param_given(
        &mut self,
        name: &str,
        index: usize,
        span: Span,
        ty: &Ty,
        slot: &OfArgument,
    ) {
        // Another argument of the call is still to come, and may decide the label that the
        // callee runs the parameter under.
        let Some(decided) = slot.settled() else {
            self.of_pending.push(OfPending {
                target: slot.target,
                ctx: self.ctx.clone(),
                span,
                what: OfGiven::Param(name.to_owned(), index, ty.clone()),
            });
            return;
        };
        let own = self.top_of(ty);
        let found = self.run_of_param(name, index, span, &decided.raise, &own);
        if found.effects || found.fails.is_some() {
            // As for a lambda: `first_where` stops at the first element the parameter accepts,
            // so its effects and failures reveal its labeled result (ADR 0067 L4). The part
            // that is a decision on this function's own type parameters is its callers' to
            // check, as for the raise.
            if decided.by_result
                && let (_, Ty::Fn(function)) = self.vars.resolve_labels(ty)
            {
                let result = self.top_of(&function.result);
                let (own_decisions, rest) = self.split_decisions(&result);
                self.raise_of(index, &own_decisions);
                self.stops_by_result(span, &rest, &format!("`{name}`"));
            }
            // The raise as resolved now; a variable in it may rise later (#2853). The result's
            // label is declared, so it cannot.
            let checked = self.top_of(&Ty::Bool.with_label(&decided.raise));
            let site = OfSite::Param(name.to_owned(), index);
            self.unsettled_raise(span, slot.call, &decided.source, site, checked, None);
        }
        self.record_of(slot, found, span, &format!("`{name}`"));
    }
}

impl<'a> Checker<'_, 'a, '_> {
    /// A lambda given for an `of` parameter, checked in its caller's context: its operations
    /// use the caller's capabilities, under the caller's program counter raised by `raise`
    /// (`spec/07 §7` rule 9), and they count for the call (ADR 0062). `types` are its
    /// parameter types, already bound from `mark` on, their labels as the body reads them
    /// watched when they were bound (`spec/07 §7` rule 2, #2793, #3101).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn inherited_lambda(
        &mut self,
        (argument, decided): (OfArgument, OfDecided),
        _params: &[una_syntax::ast::LambdaParam],
        body: &Expr,
        span: Span,
        types: Vec<Ty>,
        result: Option<Ty>,
        mark: usize,
    ) -> Ty {
        let pc_from = if decided.raise.is_public() {
            self.ctx.pc_from
        } else {
            Some(span)
        };
        let ctx = super::check::Ctx {
            fails: argument.kind.clone(),
            top: true,
            pc: self.ctx.pc.join(&decided.raise),
            pc_from,
            // No `result`, `it` or `error` in the body, as for any lambda (`spec/02 §8`), and
            // labels checked in a lambda written in a `via` body (D5.2).
            ..self.ctx.for_lambda()
        };
        // A lambda's body is code of `Λ`, not of the parts around it (ADR 0116 P1, P3).
        let parts = std::mem::take(&mut self.parts);
        self.lambda_depth += 1;
        self.inherited += 1;
        self.of_lambdas.push(OfLambda {
            argument: argument.clone(),
            depth: self.lambda_depth,
            effects: false,
            fails: None,
        });
        // A lambda's body never runs before the place where it is written, so it starts under
        // the depth floor there; what its own calls raise ends with it, since the call that runs
        // it raises that floor after it (ADR 0117 amendment of 2026-12-24).
        let depth_outside = self.depth_lambda();
        self.depth_lambdas.push(span);
        let body_ty = self.within(ctx, |checker| {
            let found = checker.expr(body, result.as_ref());
            if let Some(result) = &result {
                checker.flow(body.span, &found, result, "the result of this lambda");
                checker.fn_flow(body.span, result, &found);
            }
            found
        });
        self.depth_lambdas.pop();
        self.depth_lambda_end(depth_outside);
        let lambda = self.of_lambdas.pop();
        self.inherited -= 1;
        self.lambda_depth -= 1;
        self.parts = parts;
        self.locals.truncate(mark);
        let (effects, fails) = lambda.map_or((false, None), |l| (l.effects, l.fails));
        // `first_where` stops at the first element its lambda accepts, so the lambda's
        // effects and failures run under the label of its result too (`spec/07 §7` rule 9,
        // ADR 0067 L4).
        let stops =
            (decided.by_result && (effects || fails.is_some())).then(|| self.top_of(&body_ty));
        if let Some(label) = &stops {
            self.stops_by_result(span, label, "this lambda");
        }
        // The body was checked under the raise as it was then: a later argument, or the
        // lambda's own result, may raise a variable in it (#2853).
        if effects || fails.is_some() {
            let checked = self.ctx.pc.join(&decided.raise);
            let stops = stops.map(|label| (body_ty.clone(), label));
            self.unsettled_raise(
                span,
                argument.call,
                &decided.source,
                OfSite::Lambda(effects),
                checked,
                stops,
            );
        }
        if self.pass == super::authority::Pass::Check {
            self.findings
                .of_lambdas
                .push((span, effects, fails.is_some()));
        }
        self.record_of(&argument, OfFound { effects, fails }, span, "this lambda");
        Ty::Fn(Shared::new(super::ty::FnTy {
            params: types,
            result: result.unwrap_or(body_ty),
            uses: Vec::new(),
            fails: None,
            refinements: super::ty::FnRefinements::default(),
        }))
    }
}

impl Checker<'_, '_, '_> {
    /// `label` split into the deep symbolic labels `ℓ*_T` of the enclosing function's own type
    /// parameters, and the rest (ADR 0067 amendment).
    pub(crate) fn split_decisions(&self, label: &Label) -> (Label, Label) {
        let names = &self.type_params;
        let own = |s: &std::sync::Arc<str>| {
            s.strip_suffix('*')
                .is_some_and(|name| names.contains(&name))
        };
        let mut decided = label.clone();
        decided.symbols.retain(own);
        decided.level = una_core::Level::Public;
        decided.categories.clear();
        let mut rest = label.clone();
        rest.symbols.retain(|s| !own(s));
        (decided, rest)
    }

    /// U4002 for a predicate of `first_where`, `what`, whose effects or failures run only up
    /// to the first element it accepts, when its result is labeled `label`.
    fn stops_by_result(&mut self, span: Span, label: &Label, what: &str) {
        // One U4002 at the predicate is enough, when the program counter already raised one.
        if self.pass != super::authority::Pass::Check
            || label.is_public()
            || self.report.has(Code::U4002, span)
        {
            return;
        }
        self.flow_error(
            Code::U4002,
            span,
            format!("`first_where` stops at the first element {what} accepts, so its effects reveal its `{label}` result; perform them in a `for` loop over the elements instead"),
            super::flow::Carrier::Condition,
            label,
            &Label::public(),
        );
    }
}

/// The program counter under which a callee runs a function value given for an `of`
/// parameter: the callee's `raise`, joined with the value's own top label, since a call of a
/// value labeled `l` is a call under `pc ⊔ l` (`spec/07 §3` rule 4, #216).
fn value_raise(raise: &Label, value: &Label) -> Label {
    raise.join(value)
}

#[cfg(test)]
mod tests {
    use una_core::Level;

    use super::*;

    fn at(level: Level) -> Label {
        Label {
            level,
            categories: una_core::Names::new(),
            symbols: una_core::Names::new(),
        }
    }

    /// The standard functions with a parameter of function type, by a scan of the signatures of
    /// `src/std`.
    fn standard_functions_with_a_function_parameter() -> std::collections::BTreeSet<String> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/std");
        let mut found = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir(dir).expect("the standard sources") {
            let path = entry.expect("an entry").path();
            if path.extension().is_none_or(|e| e != "una") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("a source");
            let code: Vec<&str> = text
                .lines()
                .map(|line| line.split("--").next().unwrap_or(""))
                .collect();
            for item in code.join("\n").split("\npub ").skip(1) {
                let word = item.split_whitespace().next().unwrap_or("");
                if matches!(
                    word,
                    "kind" | "capability" | "handler" | "predicate" | "policy"
                ) {
                    continue;
                }
                let Some((name, rest)) = item.split_once('(') else {
                    continue;
                };
                let mut depth = 1usize;
                let params: String = rest
                    .chars()
                    .take_while(|c| {
                        match c {
                            '(' => depth += 1,
                            ')' => depth -= 1,
                            _ => {}
                        }
                        depth > 0
                    })
                    .collect();
                if params.contains("fn(") {
                    found.insert(name.split('[').next().unwrap_or("").trim().to_owned());
                }
            }
        }
        found
    }

    #[test]
    fn every_standard_function_argument_has_a_declared_raise() {
        // A standard function that takes a function value says what decides its calls
        // (`spec/07 §7` rule 9). An undeclared one is raised by every label of its arguments.
        let found = standard_functions_with_a_function_parameter();
        assert!(found.len() >= 17, "{found:?}");
        let undeclared: Vec<&String> = found.iter().filter(|n| Decides::of(n).is_none()).collect();
        assert!(undeclared.is_empty(), "{undeclared:?}");
        assert!(Decides::of("a_function_of_no_module").is_none());
        let every = standard_raise("a_function_of_no_module", None, &[], &[]);
        assert!(matches!(every, OfRaise::Every(_)));
        assert!(Decides::by_result("a_function_of_no_module"));
    }

    #[test]
    fn a_function_value_runs_under_its_own_label() {
        // #216: a labeled function value is refused where it is given (U4001); the join is
        // checked here on its own.
        let secret = at(Level::Secret);
        assert_eq!(value_raise(&Label::public(), &secret), secret);
        assert_eq!(value_raise(&secret, &Label::public()), secret);
        assert_eq!(
            value_raise(&at(Level::Internal), &at(Level::Confidential)),
            at(Level::Confidential)
        );
    }
}
