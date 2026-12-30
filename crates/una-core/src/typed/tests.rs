//! Core IR given by hand, right and broken: no front end stands between a broken form and the
//! rule that refuses it.

use una_syntax::Span;

use super::prims::{Ints, Seen, signature};
use super::shape::{Place, Shape, Subst};
use super::*;
use crate::{
    BitSetOp, DataVariant, DecimalOp, ExitTag, FixedOp, FloatOp, FloatResult, Fun, HashMapOp,
    HashSetOp, IntType, Label, MapOp, Module, OnStop, Prim, PriorityOp, SeqOp, SetOp, ShapeFun,
    Signature,
};

fn span() -> Span {
    Span::new(una_syntax::SourceDb::new().add("m.una", b""), 0, 0)
}

fn ty(base: Base) -> Type {
    Type::Base {
        base,
        refinements: Vec::new(),
        label: Label::public(),
    }
}

fn int() -> Type {
    ty(Base::Int)
}

fn text() -> Type {
    ty(Base::Text)
}

fn unit() -> Type {
    ty(Base::Unit)
}

fn named(module: &str, name: &str, args: Vec<Type>) -> Type {
    ty(Base::Named {
        module: module.to_owned(),
        name: name.to_owned(),
        args,
    })
}

fn option_of(arg: Type) -> Type {
    named(PRELUDE_MODULE, "Option", vec![arg])
}

fn list_of(arg: Type) -> Type {
    named(PRELUDE_MODULE, "List", vec![arg])
}

fn function(params: Vec<Type>, result: Type) -> Type {
    Type::Fn {
        params,
        result: Box::new(result),
        uses: Vec::new(),
        fails: None,
        label: Label::public(),
    }
}

fn var(name: &str) -> Atom {
    Atom::Var(name.to_owned())
}

fn number(digits: &str) -> Atom {
    Atom::Int(digits.to_owned())
}

fn atom(atom: Atom) -> Expr {
    Expr::Atom { atom, span: span() }
}

/// `let name: ty = value in body`.
fn bind(name: &str, ty: Type, value: Rhs, body: Expr) -> Expr {
    Expr::Let {
        name: name.to_owned(),
        ty,
        value: Box::new(Bound::Rhs(value)),
        body: Box::new(body),
        span: span(),
        written: false,
    }
}

/// `let r: ty = value in r`.
fn gives(ty: Type, value: Rhs) -> Expr {
    bind("r", ty, value, atom(var("r")))
}

fn prim(prim: Prim, args: Vec<Atom>) -> Rhs {
    Rhs::Prim {
        prim,
        args,
        arg_spans: Vec::new(),
        span: span(),
    }
}

fn apply(callee: &str, args: Vec<Atom>) -> Rhs {
    Rhs::Apply {
        callee: var(callee),
        args,
        arg_spans: Vec::new(),
        span: span(),
    }
}

fn call(module: &str, name: &str, type_args: Vec<Type>, args: Vec<Atom>) -> Rhs {
    Rhs::Call {
        function: path(module, name),
        type_args,
        args,
        arg_spans: Vec::new(),
        span: span(),
    }
}

fn path(module: &str, name: &str) -> Path {
    Path {
        module: module.to_owned(),
        name: name.to_owned(),
    }
}

fn names(params: Vec<(&str, Type)>) -> Vec<(Name, Type)> {
    let own = params.into_iter().map(|(name, ty)| (name.to_owned(), ty));
    own.collect()
}

fn fun(name: &str, params: Vec<(&str, Type)>, result: Type, body: Expr) -> Fun {
    Fun {
        name: name.to_owned(),
        type_params: Vec::new(),
        constraints: Vec::new(),
        params: names(params),
        result,
        edits: 0,
        uses: Vec::new(),
        uses_of: Vec::new(),
        locks: Vec::new(),
        fails: None,
        error: None,
        requires: Vec::new(),
        ensures: Vec::new(),
        body,
        span: span(),
        public: true,
    }
}

/// A program of one module, `m`, with `decls` and a function of `params`, `result` and `body`.
fn program(decls: Vec<Decl>, params: Vec<(&str, Type)>, result: Type, body: Expr) -> Program {
    let mut decls = decls;
    decls.push(Decl::Fun(Box::new(fun("f", params, result, body))));
    Program {
        modules: vec![Module {
            path: "m".to_owned(),
            decls,
            ..Module::default()
        }],
        ..Program::default()
    }
}

/// What the first mistype of a function is, if it has one.
fn found(params: Vec<(&str, Type)>, result: Type, body: Expr) -> Option<&'static str> {
    let found = mistyped(&program(Vec::new(), params, result, body));
    found.first().map(|mistype| mistype.what)
}

fn stack(item: Type) -> Type {
    named(COLLECTIONS, "Stack", vec![item])
}

const COLLECTIONS: &str = crate::COLLECTIONS_MODULE;

#[test]
fn a_unit_stands_only_for_a_unit() {
    let what = Some("the value of a body");
    assert_eq!(found(vec![], int(), atom(Atom::Unit)), what);
    assert_eq!(found(vec![], unit(), atom(Atom::Unit)), None);
    let branch = |otherwise| Expr::If {
        cond: Atom::Bool(true),
        then: Box::new(atom(number("1"))),
        otherwise: Box::new(atom(otherwise)),
    };
    assert_eq!(found(vec![], int(), branch(Atom::Unit)), what);
    assert_eq!(found(vec![], int(), branch(number("2"))), None);
    let bound = |ty| gives(ty, Rhs::Atom(Atom::Unit));
    let what = Some("a value bound to a name");
    assert_eq!(found(vec![], int(), bound(int())), what);
    assert_eq!(found(vec![], unit(), bound(unit())), None);
    // `(params..., result)`: the tuple of a function with an `edit` parameter.
    let pair = || ty(Base::Tuple(vec![unit(), int()]));
    let tuple = |items| gives(pair(), Rhs::Tuple(items));
    let what = Some("an item of a tuple");
    let wrong = tuple(vec![Atom::Unit, Atom::Unit]);
    assert_eq!(found(vec![], pair(), wrong), what);
    assert_eq!(found(vec![], pair(), tuple(vec![Atom::Unit])), what);
    let right = tuple(vec![Atom::Unit, number("1")]);
    assert_eq!(found(vec![], pair(), right), None);
}

#[test]
fn an_option_is_not_a_value_of_what_it_holds() {
    // `r` typed `Int` holds what `s.pop()` gives, an `Option[Int]`.
    let peek = |result: Type| {
        let read = prim(Prim::Seq(SeqOp::PeekFront), vec![var("s")]);
        gives(result, read)
    };
    let params = || vec![("s", stack(int()))];
    let wrong = found(params(), int(), peek(int()));
    assert_eq!(wrong, Some("the result of a primitive"));
    let right = found(params(), option_of(int()), peek(option_of(int())));
    assert_eq!(right, None);
}

/// `kind Inner` with `tag: Int` and `q: fn(Int) -> Text`, and `kind Outer` with `a: Inner` and
/// `q: fn(Bool) -> Bool`.
fn inner_and_outer() -> Vec<Decl> {
    let record = |name: &str, fields: Vec<(&str, Type)>| Decl::Data {
        name: name.to_owned(),
        params: Vec::new(),
        variants: vec![DataVariant {
            name: name.to_owned(),
            fields: names(fields),
        }],
        record: true,
    };
    vec![
        record("Inner", vec![("tag", int()), ("q", on_number())]),
        record("Outer", vec![("a", inner()), ("q", on_flag())]),
    ]
}

fn inner() -> Type {
    named("m", "Inner", vec![])
}

fn outer() -> Type {
    named("m", "Outer", vec![])
}

/// `fn(Int) -> Text`.
fn on_number() -> Type {
    function(vec![int()], text())
}

/// `fn(Bool) -> Bool`.
fn on_flag() -> Type {
    function(vec![ty(Base::Bool)], ty(Base::Bool))
}

fn field(value: &str, field: &str, index: usize) -> Rhs {
    Rhs::Field {
        value: var(value),
        field: field.to_owned(),
        index,
    }
}

/// `const r = edit s.pop()` with `if none use outer`, then `r.a.q(3)`, where `pop` is the
/// binding of `r`: with `r` an `Option[Outer]` under the type `Outer`, `r.a.q` reads the field
/// `q` of `Outer`, a function with one argument too.
#[test]
fn a_removal_without_its_clause_is_refused() {
    let read = || prim(Prim::Seq(SeqOp::PeekFront), vec![var("s")]);
    let rest = || {
        let call = bind("t", text(), apply("g", vec![number("3")]), atom(var("t")));
        let g = bind("g", on_number(), field("i", "q", 1), call);
        bind("i", inner(), field("r", "a", 0), g)
    };
    let run = |body| {
        let params = vec![("s", stack(outer())), ("outer", outer())];
        let found = mistyped(&program(inner_and_outer(), params, text(), body));
        found.first().map(|mistype| mistype.what)
    };
    let dropped = bind("r", outer(), read(), rest());
    assert_eq!(run(dropped), Some("the result of a primitive"));
    // The same slip through a binder of the right type.
    let copied = bind("r", outer(), Rhs::Atom(var("o")), rest());
    let copied = bind("o", option_of(outer()), read(), copied);
    assert_eq!(run(copied), Some("a value bound to a name"));
    // The clause as it is written: the item, or `outer`.
    let unwrap = Expr::Case {
        scrutinee: var("o"),
        arms: vec![crate::Arm {
            ctor: Ctor {
                kind: path(PRELUDE_MODULE, "Option"),
                name: "Some".to_owned(),
                index: 0,
            },
            binds: vec![Some("item".to_owned())],
            body: atom(var("item")),
        }],
        otherwise: Some(Box::new(atom(var("outer")))),
    };
    let r = Expr::Let {
        name: "r".to_owned(),
        ty: outer(),
        value: Box::new(Bound::Expr(unwrap)),
        body: Box::new(rest()),
        span: span(),
        written: false,
    };
    assert_eq!(run(bind("o", option_of(outer()), read(), r)), None);
}

/// Two function types of one arity are different types wherever they stand.
#[test]
fn functions_of_one_arity_differ_by_their_types() {
    let wraps: [fn(Type) -> Type; 6] = [
        |ty| ty,
        list_of,
        option_of,
        |ty| named(PRELUDE_MODULE, "Result", vec![ty, text()]),
        |own| ty(Base::Tuple(vec![int(), own])),
        |ty| function(vec![list_of(ty)], int()),
    ];
    let bound = Some("a value bound to a name");
    for wrap in wraps {
        let run = |to: Type| {
            let body = gives(to.clone(), Rhs::Atom(var("g")));
            found(vec![("g", wrap(on_number()))], to, body)
        };
        assert_eq!(run(wrap(on_number())), None);
        assert_eq!(run(wrap(on_flag())), bound);
        // Only the argument, and only the result.
        assert_eq!(run(wrap(function(vec![text()], text()))), bound);
        assert_eq!(run(wrap(function(vec![int()], int()))), bound);
        assert_eq!(run(wrap(function(vec![int()], unit()))), bound);
    }
    // In the field of a record, read and built.
    let run = |params, result: Type, value| {
        let body = gives(result.clone(), value);
        let found = mistyped(&program(inner_and_outer(), params, result, body));
        found.first().map(|mistype| mistype.what)
    };
    let of = || vec![("o", outer())];
    assert_eq!(run(of(), on_flag(), field("o", "q", 1)), None);
    let wrong = run(of(), on_number(), field("o", "q", 1));
    assert_eq!(wrong, Some("the value of a field"));
    let build = || Rhs::Construct {
        ctor: Ctor {
            kind: path("m", "Inner"),
            name: "Inner".to_owned(),
            index: 0,
        },
        args: vec![number("1"), var("g")],
        arg_spans: Vec::new(),
    };
    assert_eq!(run(vec![("g", on_number())], inner(), build()), None);
    let wrong = run(vec![("g", on_flag())], inner(), build());
    assert_eq!(wrong, Some("a field of a constructor"));
    // An item of a list.
    let items = || Rhs::List(vec![var("g")]);
    let wrong = run(vec![("g", on_flag())], list_of(on_number()), items());
    assert_eq!(wrong, Some("an item of a list"));
}

#[test]
fn a_function_value_is_called_as_its_type_says() {
    let of = || function(vec![int(), text()], int());
    let run = |args, result: Type| {
        let body = gives(result.clone(), apply("g", args));
        found(vec![("g", of())], result, body)
    };
    let word = || Atom::Text("a".to_owned());
    assert_eq!(run(vec![number("1"), word()], int()), None);
    let argument = Some("an argument of a function value");
    assert_eq!(run(vec![number("1")], int()), argument);
    assert_eq!(run(vec![number("1"), word(), word()], int()), argument);
    assert_eq!(run(vec![word(), number("1")], int()), argument);
    let result = Some("the result of a function value");
    assert_eq!(run(vec![number("1"), word()], option_of(int())), result);
    // A value that is no function.
    let body = gives(int(), apply("n", vec![]));
    let called = found(vec![("n", int())], int(), body);
    assert_eq!(called, Some("a value that is called"));
}

#[test]
fn a_function_value_has_the_type_of_its_binder() {
    let lambda = |params: Vec<(&str, Type)>, body| Rhs::Lambda {
        params: names(params),
        body: Box::new(atom(body)),
        function: None,
    };
    let run = |value| {
        let of = function(vec![int()], int());
        found(vec![], of.clone(), gives(of, value))
    };
    assert_eq!(run(lambda(vec![("x", int())], var("x"))), None);
    let parameter = Some("a parameter of a function value");
    assert_eq!(run(lambda(vec![("x", text())], number("1"))), parameter);
    assert_eq!(run(lambda(vec![], number("1"))), parameter);
    let body = Some("the value of a body");
    assert_eq!(run(lambda(vec![("x", int())], Atom::Unit)), body);
    // A function whose result is an option is no function whose result is what it holds.
    let give = found(
        vec![("g", function(vec![int()], option_of(int())))],
        function(vec![int()], int()),
        atom(var("g")),
    );
    assert_eq!(give, body);
}

#[test]
fn a_call_has_the_types_of_its_declaration() {
    let library = Signature {
        path: path(PRELUDE_MODULE, "first"),
        type_params: vec!["T".to_owned()],
        constraints: Vec::new(),
        params: names(vec![("xs", list_of(ty(Base::Param("T".to_owned()))))]),
        result: option_of(ty(Base::Param("T".to_owned()))),
        requires: Vec::new(),
        ensures: Vec::new(),
    };
    let run = |name, type_args, args, result: Type| {
        let body = gives(result.clone(), call(PRELUDE_MODULE, name, type_args, args));
        let mut program = program(vec![], vec![("xs", list_of(int()))], result, body);
        program.library.push(library.clone());
        mistyped(&program).first().map(|mistype| mistype.what)
    };
    let xs = || vec![var("xs")];
    assert_eq!(run("first", vec![int()], xs(), option_of(int())), None);
    let argument = Some("an argument of a call");
    let wrong = run("first", vec![text()], xs(), option_of(text()));
    assert_eq!(wrong, argument);
    assert_eq!(
        run("first", vec![int()], vec![], option_of(int())),
        argument
    );
    let result = Some("the result of a call");
    assert_eq!(run("first", vec![int()], xs(), int()), result);
    let arity = Some("the type arguments of a call");
    assert_eq!(run("first", vec![], xs(), option_of(int())), arity);
    let unknown = Some("a function that is called");
    assert_eq!(run("last", vec![int()], xs(), int()), unknown);
}

#[test]
fn a_parsed_decimal_has_the_scale_of_its_argument() {
    let parse = Signature {
        path: path(PRELUDE_MODULE, "parse_decimal"),
        type_params: Vec::new(),
        constraints: Vec::new(),
        params: names(vec![("t", text()), ("scale", int())]),
        result: ty(Base::Decimal(0)),
        requires: Vec::new(),
        ensures: Vec::new(),
    };
    let run = |scale| {
        let args = vec![var("t"), number("2")];
        let result = ty(Base::Decimal(scale));
        let value = call(PRELUDE_MODULE, "parse_decimal", vec![], args);
        let body = gives(result.clone(), value);
        let mut program = program(vec![], vec![("t", text())], result, body);
        program.library.push(parse.clone());
        mistyped(&program).len()
    };
    assert_eq!((run(2), run(0), run(3)), (0, 1, 1));
}

#[test]
fn a_constructor_and_a_field_have_the_types_of_the_kind() {
    let kind = || Decl::Data {
        name: "Pair".to_owned(),
        params: vec!["A".to_owned()],
        variants: vec![DataVariant {
            name: "Pair".to_owned(),
            fields: vec![
                ("left".to_owned(), ty(Base::Param("A".to_owned()))),
                ("right".to_owned(), text()),
            ],
        }],
        record: true,
    };
    let ctor = |name: &str| Ctor {
        kind: path("m", "Pair"),
        name: name.to_owned(),
        index: 0,
    };
    let pair = || named("m", "Pair", vec![int()]);
    let run = |params, result: Type, value| {
        let body = gives(result.clone(), value);
        let found = mistyped(&program(vec![kind()], params, result, body));
        found.first().map(|mistype| mistype.what)
    };
    let build = |name, args| Rhs::Construct {
        ctor: ctor(name),
        args,
        arg_spans: Vec::new(),
    };
    let word = || Atom::Text("a".to_owned());
    let right = build("Pair", vec![number("1"), word()]);
    assert_eq!(run(vec![], pair(), right), None);
    let field = Some("a field of a constructor");
    let wrong = build("Pair", vec![word(), number("1")]);
    assert_eq!(run(vec![], pair(), wrong), field);
    let short = build("Pair", vec![number("1")]);
    assert_eq!(run(vec![], pair(), short), field);
    let other = build("Couple", vec![number("1"), word()]);
    assert_eq!(run(vec![], pair(), other), Some("a constructor"));
    let elsewhere = build("Pair", vec![number("1"), word()]);
    let wrong = run(vec![], option_of(int()), elsewhere);
    assert_eq!(wrong, Some("a constructed value"));

    let read = |field: &str, index| Rhs::Field {
        value: var("p"),
        field: field.to_owned(),
        index,
    };
    let p = || vec![("p", pair())];
    assert_eq!(run(p(), int(), read("left", 0)), None);
    assert_eq!(run(p(), text(), read("right", 1)), None);
    let value = Some("the value of a field");
    assert_eq!(run(p(), text(), read("left", 0)), value);
    assert_eq!(run(p(), int(), read("left", 1)), Some("a field"));
}

#[test]
fn an_arm_binds_the_fields_of_its_variant() {
    let some = |index, binds: Vec<Option<Name>>| Expr::Case {
        scrutinee: var("o"),
        arms: vec![crate::Arm {
            ctor: Ctor {
                kind: path(PRELUDE_MODULE, "Option"),
                name: "Some".to_owned(),
                index,
            },
            binds,
            body: atom(var("v")),
        }],
        otherwise: Some(Box::new(atom(number("7")))),
    };
    let v = || vec![Some("v".to_owned())];
    let of = |held| vec![("o", option_of(held))];
    assert_eq!(found(of(int()), int(), some(0, v())), None);
    let body = Some("the value of a body");
    assert_eq!(found(of(text()), int(), some(0, v())), body);
    let variant = Some("the variant of an arm");
    assert_eq!(found(of(int()), int(), some(1, v())), variant);
    let fields = Some("the fields of an arm");
    assert_eq!(found(of(int()), int(), some(0, vec![])), fields);
    let value = Some("the value of a `case`");
    let wrong = found(vec![("o", int())], int(), some(0, v()));
    assert_eq!(wrong, value);
}

#[test]
fn a_loop_keeps_the_types_of_its_state() {
    let state = || names(vec![("n", int())]);
    let tuple = || ty(Base::Tuple(vec![int()]));
    let end = |item| bind("t", tuple(), Rhs::Tuple(vec![item]), atom(var("t")));
    let exit = |item| Expr::Exit {
        tag: ExitTag::Next,
        state: vec![item],
        span: span(),
    };
    let over = |init, var_ty, body| Expr::Loop {
        source: Box::new(LoopSource::List(var("xs"))),
        var: Box::new(("x".to_owned(), var_ty)),
        state: state(),
        init: vec![init],
        body: Box::new(body),
        on_stop: None,
        span: span(),
    };
    let run = |body| found(vec![("xs", list_of(int()))], tuple(), body);
    let zero = || number("0");
    assert_eq!(run(over(zero(), int(), end(var("x")))), None);
    assert_eq!(run(over(zero(), int(), exit(var("x")))), None);
    let before = Some("the state before a loop");
    assert_eq!(run(over(Atom::Unit, int(), end(var("x")))), before);
    let list = Some("the list of a loop");
    assert_eq!(run(over(zero(), text(), end(zero()))), list);
    let item = Some("an item of a tuple");
    assert_eq!(run(over(zero(), int(), end(Atom::Unit))), item);
    let ends = Some("the state at a `stop` or a `skip`");
    assert_eq!(run(over(zero(), int(), exit(Atom::Unit))), ends);
    // Outside a loop no iteration can end.
    assert_eq!(run(exit(zero())), ends);
    let last = |state: Vec<(&str, Type)>| Expr::Loop {
        source: Box::new(LoopSource::Ever { within: None }),
        var: Box::new(("x".to_owned(), unit())),
        state: names(vec![("n", int())]),
        init: vec![zero()],
        body: Box::new(end(var("n"))),
        on_stop: Some(Box::new(OnStop {
            state: names(state),
            body: Expr::Unreachable {
                span: span(),
                goal: String::new(),
            },
        })),
        span: span(),
    };
    assert_eq!(run(last(vec![("m", int())])), None);
    let after = Some("the state after a loop");
    assert_eq!(run(last(vec![("m", text())])), after);
}

#[test]
fn tasks_and_an_attempt_give_the_type_around_them() {
    let each = |task| Expr::TogetherFor {
        source: Box::new(LoopSource::Range {
            low: number("0"),
            high: number("3"),
            inclusive: false,
        }),
        var: Box::new(("i".to_owned(), int())),
        task: Box::new(atom(task)),
        span: span(),
    };
    let body = Some("the value of a body");
    assert_eq!(found(vec![], list_of(int()), each(var("i"))), None);
    assert_eq!(found(vec![], list_of(int()), each(Atom::Unit)), body);
    let list = Some("the list of a block's tasks");
    assert_eq!(found(vec![], int(), each(var("i"))), list);
    let all = |tasks: Vec<Atom>| Expr::Together {
        tasks: tasks.into_iter().map(atom).collect(),
        span: span(),
    };
    let pair = || ty(Base::Tuple(vec![int(), unit()]));
    let right = all(vec![number("1"), Atom::Unit]);
    assert_eq!(found(vec![], pair(), right), None);
    let swapped = all(vec![Atom::Unit, number("1")]);
    assert_eq!(found(vec![], pair(), swapped), body);
    let tasks = Some("the tasks of a block");
    assert_eq!(found(vec![], pair(), all(vec![number("1")])), tasks);
    let attempt = |value| Expr::Attempt {
        body: Box::new(atom(value)),
        span: span(),
    };
    let result = || named(PRELUDE_MODULE, "Result", vec![int(), text()]);
    assert_eq!(found(vec![], result(), attempt(number("1"))), None);
    assert_eq!(found(vec![], result(), attempt(Atom::Unit)), body);
    let value = Some("the value of an `attempt`");
    assert_eq!(found(vec![], int(), attempt(number("1"))), value);
}

#[test]
fn a_name_that_nothing_binds_has_no_type() {
    let body = Some("the value of a body");
    assert_eq!(found(vec![], int(), atom(var("ghost"))), body);
    let open = ty(Base::Unknown);
    assert_eq!(found(vec![], open, atom(var("ghost"))), body);
}

/// What the types do not say, and this pass does not refuse: a value that does not meet a
/// refinement, and a function value that keeps one. The obligations of the verifier decide
/// both.
#[test]
fn refinements_are_not_compared() {
    let refined = Type::Base {
        base: Base::Int,
        refinements: vec![crate::Refinement {
            name: "Positive".to_owned(),
            clause: crate::Clause {
                term: crate::Term::Bool(false),
                text: String::new(),
                span: None,
            },
        }],
        label: Label::public(),
    };
    assert_eq!(found(vec![], refined.clone(), atom(number("0"))), None);
    let narrow = function(vec![refined], int());
    let wide = function(vec![int()], int());
    let give = found(vec![("g", narrow)], wide, atom(var("g")));
    assert_eq!(give, None);
}

/// Every primitive, each family by its own list. A primitive added to Core IR does not compile
/// until [`signature`] has a line for it; one that is missing here is not tried below.
fn all_prims() -> Vec<Prim> {
    let mut all = vec![
        Prim::Add,
        Prim::Sub,
        Prim::Mul,
        Prim::Div,
        Prim::Mod,
        Prim::Neg,
        Prim::Eq,
        Prim::Ne,
        Prim::Lt,
        Prim::Le,
        Prim::Gt,
        Prim::Ge,
        Prim::Not,
        Prim::Len,
        Prim::Concat,
        Prim::ToText,
        Prim::Convert(None),
    ];
    for int in IntType::ALL {
        all.push(Prim::Convert(Some(int)));
        all.extend(FixedOp::ALL.map(|op| Prim::Fixed(op, int)));
    }
    let maps = [
        MapOp::Has,
        MapOp::Get,
        MapOp::With,
        MapOp::Without,
        MapOp::Keys,
        MapOp::Values,
        MapOp::Entries,
    ];
    all.extend(maps.map(Prim::Map));
    all.extend(SeqOp::ALL.map(Prim::Seq));
    all.extend(SetOp::ALL.map(Prim::Set));
    all.extend(HashMapOp::ALL.map(Prim::HashMap));
    all.extend(HashSetOp::ALL.map(Prim::HashSet));
    all.extend(PriorityOp::ALL.map(Prim::Priority));
    all.extend(BitSetOp::ALL.map(Prim::BitSet));
    all.extend(FloatOp::ALL.map(Prim::Float));
    all.extend(FloatOp::ALL.map(Prim::Float32));
    let shapes = [
        ShapeFun::Rows,
        ShapeFun::Columns,
        ShapeFun::Rank,
        ShapeFun::Count,
        ShapeFun::Size,
    ];
    all.extend(shapes.map(Prim::Shape));
    let decimals = [
        DecimalOp::Add(1, 2),
        DecimalOp::Sub(1, 2),
        DecimalOp::Mul,
        DecimalOp::Neg,
        DecimalOp::Eq(1, 2),
        DecimalOp::Ne(1, 2),
        DecimalOp::Lt(1, 2),
        DecimalOp::Le(1, 2),
        DecimalOp::Gt(1, 2),
        DecimalOp::Ge(1, 2),
        DecimalOp::Widen(1, 2),
        DecimalOp::Rescale(2, 1),
        DecimalOp::RescaleExact(2, 1),
        DecimalOp::Divide(1, 2, 3),
        DecimalOp::Remainder(1, 2, 3),
        DecimalOp::ToInt(2),
        DecimalOp::Abs,
        DecimalOp::Coefficient,
        DecimalOp::FromInt,
        DecimalOp::FromF64(2),
        DecimalOp::ToF64(2),
        DecimalOp::FromF32(2),
        DecimalOp::ToF32(2),
        DecimalOp::ToText(2),
        DecimalOp::Parse(2),
        DecimalOp::FromJson(2),
        DecimalOp::ToJson(2),
    ];
    all.extend(decimals.map(Prim::Decimal));
    all
}

/// The primitives that Core IR writes in another way: they have no right use.
fn never_written(prim: Prim) -> bool {
    matches!(
        prim,
        Prim::Decimal(DecimalOp::Parse(_) | DecimalOp::FromJson(_))
            | Prim::Float(FloatOp::ToF64)
            | Prim::Float32(FloatOp::ToF32)
    )
}

/// Values whose type decides what a primitive takes.
fn receivers() -> Vec<Type> {
    let dense = |name| named(PRELUDE_MODULE, name, vec![ty(Base::F64)]);
    let collection = |name, args| named(COLLECTIONS, name, args);
    vec![
        int(),
        text(),
        ty(Base::Decimal(2)),
        named(PRELUDE_MODULE, "Map", vec![text(), int()]),
        stack(int()),
        collection("Set", vec![text()]),
        collection("HashMap", vec![text(), int()]),
        collection("HashSet", vec![text()]),
        collection("PriorityQueue", vec![text(), int()]),
        dense("Matrix"),
        dense("Tensor"),
        dense("Lu"),
    ]
}

/// The type of an operand or a result of `shape`.
fn one_of(shape: &Shape<'_>) -> Type {
    shape.to_type().unwrap_or_else(int)
}

#[test]
fn every_primitive_has_a_signature_that_the_pass_holds_it_to() {
    let receivers = receivers();
    let target = int();
    for prim in all_prims() {
        let uses = receivers.iter().find_map(|receiver| {
            let seen = [Seen::Typed(receiver), Seen::Typed(receiver)];
            signature(prim, &seen, &target, Ints::Code).ok()
        });
        let Some((operands, result)) = uses else {
            assert!(never_written(prim), "no use of {prim:?} is right");
            continue;
        };
        assert!(!never_written(prim), "{prim:?} has a right use");
        let operands: Vec<Type> = operands.iter().map(one_of).collect();
        let result = one_of(&result);
        let run = |operands: &[Type], result: &Type| {
            let own: Vec<String> = (0..operands.len()).map(|i| format!("a{i}")).collect();
            let params = own.iter().map(String::as_str);
            let params = params.zip(operands.iter().cloned()).collect();
            let args = own.iter().map(|name| var(name)).collect();
            let value = gives(result.clone(), self::prim(prim, args));
            found(params, result.clone(), value)
        };
        assert_eq!(run(&operands, &result), None, "{prim:?}");
        // No primitive takes or gives a keyed hash but `to_text`, which takes any value.
        let other = ty(Base::Hashed);
        assert!(run(&operands, &other).is_some(), "{prim:?}: its result");
        if prim != Prim::ToText {
            for index in 0..operands.len() {
                let mut wrong = operands.clone();
                wrong[index] = other.clone();
                let refused = run(&wrong, &result).is_some();
                assert!(refused, "{prim:?}: operand {index}");
            }
        }
        // `concat` takes any number of texts.
        if prim != Prim::Concat {
            let mut more = operands.clone();
            more.push(operands[0].clone());
            assert!(run(&more, &result).is_some(), "{prim:?}: one more operand");
            let fewer = &operands[1..];
            assert!(run(fewer, &result).is_some(), "{prim:?}: one operand less");
        }
    }
}

#[test]
fn a_float_operation_has_the_operands_and_the_result_of_its_method() {
    for op in FloatOp::METHODS {
        for (single, own) in [(false, Base::F64), (true, Base::F32)] {
            let prim = if single {
                Prim::Float32(op)
            } else {
                Prim::Float(op)
            };
            let target = int();
            let (operands, result) = signature(prim, &[], &target, Ints::Code).unwrap();
            assert_eq!(operands.len(), 1 + op.params().len(), "{prim:?}");
            let bits = if single { IntType::U32 } else { IntType::U64 };
            let gives = match op.result() {
                FloatResult::F64 => ty(own),
                FloatResult::Bool => ty(Base::Bool),
                FloatResult::U64 => ty(Base::Fixed(bits)),
                FloatResult::OptionInt => option_of(int()),
                FloatResult::Other => ty(if single { Base::F64 } else { Base::F32 }),
            };
            assert_eq!(one_of(&result), gives, "{prim:?}");
        }
    }
}

#[test]
fn a_type_parameter_is_its_argument_only_in_its_declaration() {
    let t = || ty(Base::Param("T".to_owned()));
    let params = ["T".to_owned()];
    let args = [t()];
    let list = list_of(t());
    // The caller's own `T` in place of the callee's.
    let subst = Subst::new(&params, Some(&args)).unwrap();
    let place = Place {
        wide: false,
        dead: false,
    };
    assert!(Shape::Of(&list, subst).has_type(&list_of(t()), place));
    let args = [int()];
    let subst = Subst::new(&params, Some(&args)).unwrap();
    assert!(Shape::Of(&list, subst).has_type(&list_of(int()), place));
    assert!(!Shape::Of(&list, subst).has_type(&list_of(t()), place));
    assert!(!Shape::Of(&list, Subst::NONE).has_type(&list_of(int()), place));
    assert!(Subst::new(&params, Some(&[])).is_none());
}

fn open() -> Type {
    ty(Base::Unknown)
}

fn fixed(int: IntType) -> Type {
    ty(Base::Fixed(int))
}

/// `fail None`, a failure of a kind that the prelude declares.
fn fails() -> Expr {
    Expr::Fail {
        ctor: none(),
        args: Vec::new(),
        arg_spans: Vec::new(),
        span: span(),
    }
}

fn none() -> Ctor {
    Ctor {
        kind: path(PRELUDE_MODULE, "Option"),
        name: "None".to_owned(),
        index: 1,
    }
}

/// `let name: ty = value in body`, with an expression as the value.
fn bind_expr(name: &str, ty: Type, value: Expr, body: Expr) -> Expr {
    Expr::Let {
        name: name.to_owned(),
        ty,
        value: Box::new(Bound::Expr(value)),
        body: Box::new(body),
        span: span(),
        written: false,
    }
}

/// `body`, where `e` is the failure of an expression around it, which has no type in Core IR.
fn handled(body: Expr) -> Expr {
    Expr::Handle {
        body: Box::new(fails()),
        error: "e".to_owned(),
        handler: Box::new(body),
    }
}

/// What does not depend on the operand whose type is not known is compared all the same.
#[test]
fn an_operand_with_no_type_leaves_the_rest_compared() {
    let boolean = || ty(Base::Bool);
    let run = |result: Type, value| found(vec![], result.clone(), handled(gives(result, value)));
    let operand = Some("an operand of a primitive");
    let result = Some("the result of a primitive");
    let same = |other| prim(Prim::Eq, vec![var("e"), other]);
    assert_eq!(run(boolean(), same(number("1"))), None);
    assert_eq!(run(boolean(), same(var("e"))), None);
    assert_eq!(run(int(), same(number("1"))), result);
    assert_eq!(run(boolean(), same(var("ghost"))), operand);
    let three = prim(Prim::Eq, vec![var("e"), number("1"), number("1")]);
    assert_eq!(run(boolean(), three), operand);
    let length = || prim(Prim::Len, vec![var("e")]);
    assert_eq!(run(int(), length()), None);
    assert_eq!(run(text(), length()), result);
    // The receiver of a method: its own kind, the number of its operands and its result.
    let get = |args| prim(Prim::Map(MapOp::Get), args);
    let key = || vec![var("e"), number("1")];
    assert_eq!(run(option_of(text()), get(key())), None);
    assert_eq!(run(text(), get(key())), result);
    assert_eq!(run(option_of(text()), get(vec![var("e")])), operand);
    // A function value, and a record.
    let argument = Some("an argument of a function value");
    assert_eq!(run(int(), apply("e", vec![number("1")])), None);
    assert_eq!(run(int(), apply("e", vec![var("ghost")])), argument);
    assert_eq!(run(int(), field("e", "code", 0)), None);
    // Its value is bound under the type that the checker gave it, never under an open one.
    let bound = Some("a value bound to a name");
    assert_eq!(run(int(), Rhs::Atom(var("e"))), None);
    assert_eq!(run(open(), Rhs::Atom(var("e"))), bound);
    let result = Some("the result of a function value");
    assert_eq!(run(open(), apply("e", vec![])), result);
    let read = Some("the value of a field");
    assert_eq!(run(open(), field("e", "code", 0)), read);
}

/// A binder whose type inference left open takes no value, so what is under it never runs.
#[test]
fn an_open_type_takes_no_value_that_is_reached() {
    let bound = Some("a value bound to a name");
    let run = |ty: Type, value| {
        let params = vec![("n", int()), ("xs", list_of(int()))];
        found(params, int(), bind("y", ty, value, atom(number("1"))))
    };
    assert_eq!(run(open(), Rhs::Atom(number("1"))), bound);
    assert_eq!(run(open(), Rhs::Atom(var("n"))), bound);
    assert_eq!(run(list_of(open()), Rhs::Atom(var("xs"))), bound);
    let item = Some("an item of a list");
    assert_eq!(run(list_of(open()), Rhs::List(vec![number("1")])), item);
    assert_eq!(run(list_of(open()), Rhs::List(vec![])), None);
    let sum = prim(Prim::Add, vec![number("1"), var("n")]);
    assert_eq!(run(open(), sum), Some("an operand of a primitive"));
    let unit = prim(Prim::Not, vec![Atom::Bool(true)]);
    assert_eq!(run(open(), unit), Some("the result of a primitive"));
    let body = Some("the value of a body");
    assert_eq!(found(vec![], open(), atom(Atom::Unit)), body);

    // `const y = if c then fail A else fail B`, and then what the checker lets through.
    let never = |rest| {
        let value = Expr::If {
            cond: Atom::Bool(true),
            then: Box::new(fails()),
            otherwise: Box::new(fails()),
        };
        let y = bind_expr("y", open(), value, rest);
        found(vec![("g", function(vec![int()], int()))], int(), y)
    };
    let after = |name: &str, ty, value| bind(name, ty, value, atom(number("3")));
    assert_eq!(never(atom(var("y"))), None);
    // `var a = y`, then `a = 5`.
    let assigned = bind("a", open(), Rhs::Atom(number("5")), atom(var("a")));
    assert_eq!(never(assigned), None);
    assert_eq!(
        never(after("l", list_of(open()), Rhs::List(vec![var("y")]))),
        None
    );
    let of = || function(vec![int()], open());
    assert_eq!(never(after("f", of(), Rhs::Atom(var("g")))), None);
    let lambda = Rhs::Lambda {
        params: names(vec![("k", int())]),
        body: Box::new(atom(var("y"))),
        function: None,
    };
    assert_eq!(never(after("f", of(), lambda)), None);
    let less = prim(Prim::Lt, vec![var("y"), number("3")]);
    assert_eq!(never(after("b", ty(Base::Bool), less)), None);
    // What has a type is compared there too.
    let wrong = after("b", ty(Base::Bool), Rhs::Atom(number("3")));
    assert_eq!(never(wrong), bound);
    // One path that gives a value is enough to refuse the binder.
    let value = Expr::If {
        cond: Atom::Bool(true),
        then: Box::new(fails()),
        otherwise: Box::new(atom(number("1"))),
    };
    let y = bind_expr("y", open(), value, atom(var("y")));
    assert_eq!(found(vec![], int(), y), body);
}

#[test]
fn an_integer_literal_is_a_value_of_its_type() {
    let run = |to: Type, value| found(vec![], to.clone(), gives(to, value));
    let literal = |digits| Rhs::Atom(number(digits));
    let bound = Some("a value bound to a name");
    assert_eq!(run(fixed(IntType::U8), literal("255")), None);
    assert_eq!(run(fixed(IntType::U8), literal("256")), bound);
    assert_eq!(run(fixed(IntType::U8), literal("-1")), bound);
    assert_eq!(run(int(), literal("4294967296000000000000")), None);
    // The least value of a signed type is the negation of one that the type does not have.
    let least = prim(Prim::Neg, vec![number("128")]);
    assert_eq!(run(fixed(IntType::I8), least), None);
    let sum = prim(Prim::Add, vec![number("256"), number("1")]);
    let operand = Some("an operand of a primitive");
    assert_eq!(run(fixed(IntType::U8), sum), operand);
}

fn checked(value: &str, predicate: Expr) -> Rhs {
    Rhs::Checked {
        value: var(value),
        it: "it".to_owned(),
        predicate: Box::new(predicate),
        formula: crate::Term::Bool(true),
        ctor: none(),
        args: Vec::new(),
        arg_spans: Vec::new(),
        span: span(),
    }
}

/// `spec/18 §2` rule 4: the predicate of `checked` computes on integers without their widths.
#[test]
fn the_predicate_of_checked_mixes_the_integer_types() {
    let short = || fixed(IntType::U32);
    let boolean = || ty(Base::Bool);
    // `it * 4294967296 > limit`.
    let test = |product: Type| {
        let more = prim(Prim::Gt, vec![var("p"), var("limit")]);
        let times = prim(Prim::Mul, vec![var("it"), number("4294967296")]);
        bind("p", product, times, gives(boolean(), more))
    };
    let params = || vec![("x", short()), ("limit", fixed(IntType::U8))];
    let run = |predicate| found(params(), short(), gives(short(), checked("x", predicate)));
    assert_eq!(run(test(int())), None);
    let operand = Some("an operand of a primitive");
    // The same expression in code, and after the `checked`.
    let code = found(
        vec![("it", short()), ("limit", fixed(IntType::U8))],
        boolean(),
        test(int()),
    );
    assert_eq!(code, operand);
    let sum = prim(Prim::Add, vec![var("x"), var("limit")]);
    let after = bind("c", short(), checked("x", test(int())), gives(int(), sum));
    assert_eq!(found(params(), int(), after), operand);
    // Only integers mix.
    let words = prim(Prim::Eq, vec![var("it"), Atom::Text("a".to_owned())]);
    assert_eq!(run(gives(boolean(), words)), operand);
    let body = Some("the value of a body");
    assert_eq!(run(atom(var("it"))), body);
    let value = found(
        vec![("x", text())],
        short(),
        gives(short(), checked("x", test(int()))),
    );
    assert_eq!(value, Some("a checked value"));
}

#[test]
fn the_body_of_a_predicate_is_a_bool() {
    let short = || fixed(IntType::U32);
    // `x + 4294967296 > 8589934590`: a reflect predicate computes exactly on its own types.
    let past = |reflect| {
        let more = prim(Prim::Gt, vec![var("t"), number("8589934590")]);
        let sum = prim(Prim::Add, vec![var("x"), number("4294967296")]);
        let body = bind("t", short(), sum, gives(ty(Base::Bool), more));
        predicate(reflect, vec![("x", short())], body)
    };
    let run = |decl| {
        let program = program(vec![decl], vec![], unit(), atom(Atom::Unit));
        mistyped(&program).first().map(|mistype| mistype.what)
    };
    let operand = Some("an operand of a primitive");
    assert_eq!(run(past(true)), None);
    assert_eq!(run(past(false)), operand);
    let wrong = predicate(false, vec![], atom(number("1")));
    assert_eq!(run(wrong), Some("the value of a body"));
}

fn predicate(reflect: bool, params: Vec<(&str, Type)>, body: Expr) -> Decl {
    Decl::Pred {
        name: "p".to_owned(),
        reflect,
        params: names(params),
        body,
        formula: None,
        span: span(),
    }
}

/// `cap name { op put(k: Int) -> result }`.
fn capability(name: &str, result: Type) -> Decl {
    Decl::Cap {
        name: name.to_owned(),
        ops: vec![CapOp {
            name: "put".to_owned(),
            params: names(vec![("k", int())]),
            result,
            fails: None,
            error: None,
            requires: Vec::new(),
            ensures: Vec::new(),
            accepts: None,
        }],
    }
}

/// `handler name(n: Int) for of { ops }`, each operation with its parameters and its body.
fn handler(name: &str, of: &str, ops: Vec<(&str, Vec<&str>, Expr)>) -> Decl {
    let ops = ops.into_iter().map(|(name, params, body)| HandlerOp {
        name: name.to_owned(),
        params: params.into_iter().map(str::to_owned).collect(),
        body,
    });
    Decl::Handler {
        name: name.to_owned(),
        params: names(vec![("n", int())]),
        capability: of.to_owned(),
        capability_path: path("m", of),
        uses: Vec::new(),
        ops: ops.collect(),
    }
}

/// `cap.put(args)` of the capability `of`.
fn put(cap: &str, of: &str, args: Vec<Atom>) -> Rhs {
    Rhs::Op {
        cap: cap.to_owned(),
        capability: of.to_owned(),
        capability_path: path("m", of),
        op: "put".to_owned(),
        args,
        arg_spans: Vec::new(),
        labels: Vec::new(),
        outcome: Label::public(),
        span: span(),
    }
}

fn with(cap: &str, source: Source, body: Expr) -> Expr {
    Expr::With {
        cap: cap.to_owned(),
        source,
        body: Box::new(body),
    }
}

/// `name(args)` installed by a `with`.
fn installed(module: &str, name: &str, args: Vec<Atom>) -> Source {
    Source::Handler {
        handler: path(module, name),
        args,
        arg_spans: Vec::new(),
        given: false,
        span: span(),
    }
}

/// `Log` and `Store`, two capabilities whose operation `put` differs only in its result, and a
/// handler of each.
fn log_and_store() -> Vec<Decl> {
    vec![
        capability("Log", int()),
        capability("Store", text()),
        handler("logs", "Log", vec![("put", vec!["k"], atom(var("k")))]),
        handler(
            "stores",
            "Store",
            vec![("put", vec!["k"], atom(Atom::Text("a".to_owned())))],
        ),
    ]
}

#[test]
fn an_operation_is_one_of_the_capability_that_its_reference_holds() {
    let run = |result: Type, body| {
        let found = mistyped(&program(log_and_store(), vec![], result, body));
        found.first().map(|mistype| mistype.what)
    };
    let one = || vec![number("1")];
    let logs = || installed("m", "logs", one());
    let stores = || installed("m", "stores", one());
    let log = |cap| gives(int(), put(cap, "Log", one()));
    let store = |cap| gives(text(), put(cap, "Store", one()));
    assert_eq!(run(int(), with("s", logs(), log("s"))), None);
    let other = Some("the capability of an operation");
    assert_eq!(run(int(), with("s", stores(), log("s"))), other);
    // The nearest binding counts, and one that takes the capability of another name.
    let inner = with("s", logs(), log("s"));
    assert_eq!(run(int(), with("s", stores(), inner)), None);
    let again = |body| with("t", Source::Rebind("s".to_owned()), body);
    assert_eq!(run(int(), with("s", logs(), again(log("t")))), None);
    assert_eq!(run(text(), with("s", logs(), again(store("t")))), other);
    // A binding ends with the expression it scopes over.
    let first = with("s", stores(), store("s"));
    let after = with("s", logs(), bind_expr("a", text(), first, log("s")));
    assert_eq!(run(int(), after), None);
    let argument = Some("an argument of an operation");
    let wrong = gives(int(), put("s", "Log", vec![Atom::Unit]));
    assert_eq!(run(int(), with("s", logs(), wrong)), argument);
    let result = Some("the result of an operation");
    let wrong = gives(text(), put("s", "Log", one()));
    assert_eq!(run(text(), with("s", logs(), wrong)), result);
    let installs = Some("an argument of a handler");
    let wrong = installed("m", "logs", vec![Atom::Unit]);
    assert_eq!(run(int(), with("s", wrong, log("s"))), installs);
    let limits = |args| {
        with(
            "s",
            installed(LIMIT_MODULE, LIMITER, args),
            atom(number("1")),
        )
    };
    assert_eq!(run(int(), limits(vec![number("1"); 3])), None);
    assert_eq!(run(int(), limits(one())), installs);
}

#[test]
fn a_function_has_the_capabilities_that_its_header_uses() {
    let run = |capability: &str| {
        let body = gives(int(), put("log", "Log", vec![number("1")]));
        let mut own = fun("f", vec![], int(), body);
        own.uses.push(Use {
            cap: "log".to_owned(),
            capability: capability.to_owned(),
            ops: vec!["put".to_owned()],
            gives: Vec::new(),
            conds: Vec::new(),
        });
        let mut program = program(log_and_store(), vec![], unit(), atom(Atom::Unit));
        program.modules[0].decls.push(Decl::Fun(Box::new(own)));
        mistyped(&program).first().map(|mistype| mistype.what)
    };
    assert_eq!(run("Log"), None);
    assert_eq!(run("Store"), Some("the capability of an operation"));
}

#[test]
fn a_handler_has_each_operation_of_its_capability_once() {
    let run = |ops| {
        let decls = vec![capability("Log", int()), handler("logs", "Log", ops)];
        let found = mistyped(&program(decls, vec![], unit(), atom(Atom::Unit)));
        found.first().map(|mistype| mistype.what)
    };
    let own = || ("put", vec!["k"], atom(var("k")));
    assert_eq!(run(vec![own()]), None);
    let operation = Some("an operation of a handler");
    assert_eq!(run(vec![]), operation);
    assert_eq!(run(vec![own(), own()]), operation);
    assert_eq!(run(vec![("puts", vec!["k"], atom(var("k")))]), operation);
    assert_eq!(run(vec![("put", vec![], atom(number("1")))]), operation);
    let body = Some("the value of a body");
    assert_eq!(run(vec![("put", vec!["k"], atom(Atom::Unit))]), body);
}

#[test]
fn a_policy_call_has_the_two_sides_of_the_policy() {
    let run = |via_takes: Type, arg, result: Type| {
        let policy = Decl::Policy {
            name: "shown".to_owned(),
            from: int(),
            to: text(),
            via: path("m", "written"),
        };
        let word = atom(Atom::Text("a".to_owned()));
        let via = fun("written", vec![("k", via_takes)], text(), word);
        let call = Rhs::Declassify {
            policy: path("m", "shown"),
            via: path("m", "written"),
            arg,
            arg_span: span(),
            span: span(),
        };
        let decls = vec![policy, Decl::Fun(Box::new(via))];
        let found = mistyped(&program(decls, vec![], result.clone(), gives(result, call)));
        found.first().map(|mistype| mistype.what)
    };
    assert_eq!(run(int(), number("1"), text()), None);
    let function = Some("the function of a policy");
    assert_eq!(run(text(), number("1"), text()), function);
    let argument = Some("the argument of a policy");
    assert_eq!(run(int(), Atom::Unit, text()), argument);
    let result = Some("the result of a policy");
    assert_eq!(run(int(), number("1"), int()), result);
}

#[test]
fn a_case_has_an_arm_for_each_variant() {
    let arm = |ctor: Ctor, binds| crate::Arm {
        ctor,
        binds,
        body: atom(number("1")),
    };
    let some = || Ctor {
        name: "Some".to_owned(),
        index: 0,
        ..none()
    };
    let run = |scrutinee: &str, arms, otherwise: Option<Expr>| {
        let case = Expr::Case {
            scrutinee: var(scrutinee),
            arms,
            otherwise: otherwise.map(Box::new),
        };
        found(vec![("o", option_of(int()))], int(), case)
    };
    let both = || vec![arm(some(), vec![None]), arm(none(), vec![])];
    assert_eq!(run("o", both(), None), None);
    let arms = Some("the arms of a `case`");
    assert_eq!(run("o", vec![arm(some(), vec![None])], None), arms);
    assert_eq!(
        run("o", vec![arm(none(), vec![]), arm(none(), vec![])], None),
        arms
    );
    assert_eq!(run("o", vec![], None), arms);
    let rest = || Some(atom(number("2")));
    assert_eq!(run("o", vec![arm(none(), vec![])], rest()), None);
    let value = Some("the value of a `case`");
    assert_eq!(run("ghost", vec![], rest()), value);
}

#[test]
fn the_other_expressions_give_the_type_around_them() {
    let body = Some("the value of a body");
    let one = || atom(number("1"));
    let run = |expr| found(vec![("s", text())], int(), expr);
    let quiet = |inner| Expr::Quiet {
        body: Box::new(inner),
        timing: false,
        span: span(),
    };
    assert_eq!(run(quiet(one())), None);
    assert_eq!(run(quiet(atom(Atom::Unit))), body);
    let race = |tasks| Expr::FirstOf {
        tasks,
        span: span(),
    };
    assert_eq!(run(race(vec![one(), one()])), None);
    assert_eq!(run(race(vec![one(), atom(Atom::Unit)])), body);
    let tasks = |bound, inner| Expr::Tasks {
        bound: Some((bound, span())),
        body: Box::new(inner),
        span: span(),
    };
    assert_eq!(run(tasks(number("2"), one())), None);
    assert_eq!(run(tasks(var("s"), one())), Some("the bound of `tasks`"));
    assert_eq!(run(tasks(number("2"), atom(Atom::Unit))), body);
    let start = |task| Expr::Start {
        task: Box::new(task),
        rights: Vec::new(),
        span: span(),
    };
    assert_eq!(found(vec![], unit(), start(atom(Atom::Unit))), None);
    assert_eq!(found(vec![], unit(), start(one())), body);
    assert_eq!(run(start(atom(Atom::Unit))), Some("the value of a `start`"));
    let within = |deadline, timeout, inner| Expr::Within {
        deadline,
        deadline_span: span(),
        body: Box::new(inner),
        timeout: Box::new(timeout),
        wrap: None,
        span: span(),
    };
    assert_eq!(run(within(number("9"), none(), one())), None);
    assert_eq!(run(within(var("s"), none(), one())), Some("a deadline"));
    assert_eq!(run(within(number("9"), none(), atom(Atom::Unit))), body);
    let some = Ctor {
        name: "Some".to_owned(),
        index: 0,
        ..none()
    };
    let failure = Some("the failure of a deadline");
    assert_eq!(run(within(number("9"), some.clone(), one())), failure);
    // Both the expression whose failure is handled and what handles it.
    let handle = |inner, handler| Expr::Handle {
        body: Box::new(inner),
        error: "e".to_owned(),
        handler: Box::new(handler),
    };
    assert_eq!(run(handle(one(), one())), None);
    assert_eq!(run(handle(atom(Atom::Unit), one())), body);
    assert_eq!(run(handle(one(), atom(Atom::Unit))), body);
    let fail = |ctor, args| Expr::Fail {
        ctor,
        args,
        arg_spans: Vec::new(),
        span: span(),
    };
    assert_eq!(run(fail(some.clone(), vec![number("1")])), None);
    let field = Some("a field of a failure");
    assert_eq!(run(fail(some.clone(), vec![])), field);
    assert_eq!(run(fail(some, vec![var("ghost")])), field);
}

#[test]
fn a_tuple_is_taken_apart_and_a_condition_is_a_bool() {
    let apart = |binders: Vec<(&str, Type)>| Expr::LetTuple {
        names: names(binders),
        value: var("t"),
        body: Box::new(atom(var("a"))),
        span: span(),
    };
    let of = || vec![("t", ty(Base::Tuple(vec![int(), text()])))];
    assert_eq!(
        found(of(), int(), apart(vec![("a", int()), ("b", text())])),
        None
    );
    let tuple = Some("a tuple taken apart");
    assert_eq!(
        found(of(), int(), apart(vec![("a", int()), ("b", int())])),
        tuple
    );
    assert_eq!(found(of(), int(), apart(vec![("a", int())])), tuple);
    let until = |cond| Expr::Loop {
        source: Box::new(LoopSource::Until {
            cond: Box::new(cond),
            holds: None,
            measure: Box::new(crate::Clause {
                term: crate::Term::Int("1".to_owned()),
                text: String::new(),
                span: None,
            }),
            decreases: span(),
        }),
        var: Box::new(("x".to_owned(), unit())),
        state: names(vec![("n", int())]),
        init: vec![number("0")],
        body: Box::new(Expr::Exit {
            tag: ExitTag::Next,
            state: vec![var("n")],
            span: span(),
        }),
        on_stop: None,
        span: span(),
    };
    let result = || ty(Base::Tuple(vec![int()]));
    let below = gives(ty(Base::Bool), prim(Prim::Lt, vec![var("n"), number("9")]));
    assert_eq!(found(vec![], result(), until(below)), None);
    let body = Some("the value of a body");
    assert_eq!(found(vec![], result(), until(atom(var("n")))), body);
}

#[test]
fn a_test_its_expectations_and_a_constant_are_compared() {
    let typed = |result: Type, test: Expr, check: Expr, constant: Expr| {
        let mut program = program(vec![], vec![], unit(), atom(Atom::Unit));
        program.modules[0].examples.push(crate::Example {
            name: "t".to_owned(),
            body: test,
            result,
            expectations: vec![Expectation::Holds {
                result: "result".to_owned(),
                check,
                text: String::new(),
                line: 1,
            }],
            stop_after: None,
        });
        program.modules[0].constants.push(crate::ConstantCheck {
            name: "most".to_owned(),
            body: constant,
            span: span(),
        });
        let found = mistyped(&program);
        found.iter().map(|mistype| mistype.what).collect::<Vec<_>>()
    };
    let run = |test, check, constant| typed(int(), test, check, constant);
    let one = || atom(number("1"));
    let two = || prim(Prim::Eq, vec![var("result"), number("2")]);
    let holds = || gives(ty(Base::Bool), two());
    assert!(run(one(), holds(), one()).is_empty());
    let wrong = || gives(int(), Rhs::Atom(Atom::Unit));
    let bound = "a value bound to a name";
    assert_eq!(run(wrong(), holds(), one()), [bound]);
    assert_eq!(run(one(), holds(), wrong()), [bound]);
    assert_eq!(run(one(), one(), one()), ["the value of a body"]);
    let compared = gives(int(), two());
    assert_eq!(run(one(), compared, one()), ["the result of a primitive"]);
    // The `do` line has the type of the test, and so has `result` in each `expect` line.
    let body = "the value of a body";
    assert_eq!(run(atom(Atom::Unit), holds(), one()), [body]);
    let operand = "an operand of a primitive";
    let line = || atom(Atom::Text("a".to_owned()));
    assert_eq!(typed(text(), line(), holds(), one()), [operand]);
    let itself = || atom(var("result"));
    assert_eq!(run(one(), itself(), one()), [body]);
    let truth = atom(Atom::Bool(true));
    assert!(typed(ty(Base::Bool), truth, itself(), one()).is_empty());
    // A `do` line that never completes has an open type, and no `expect` line is reached.
    assert!(typed(open(), fails(), holds(), one()).is_empty());
    assert_eq!(typed(open(), one(), holds(), one()), [body]);
}

/// The walk is a loop: Core IR as deep as the checker lets through does not use the stack.
#[test]
fn deep_core_is_walked_without_recursion() {
    let mut body = atom(Atom::Unit);
    for index in 0..100_000 {
        body = bind(&format!("x{index}"), unit(), Rhs::Atom(Atom::Unit), body);
    }
    let program = program(vec![], vec![], unit(), body);
    let found = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let found = mistyped(&program).len();
            // The derived `Drop` recurses.
            std::mem::forget(program);
            found
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(found, 0);
}
