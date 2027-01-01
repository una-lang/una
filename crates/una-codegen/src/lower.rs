//! The body of one function of Core IR, as Cranelift instructions over words (`spec/16 §4`).
//!
//! **Reference counting** (NB-2). A word that a binder holds is either owned, and released at
//! the end of the binder's scope, or borrowed from a value that outlives the binder:
//! - a `let` owns what its right-hand side makes, and every right-hand side returns an owned
//!   word, retaining a borrowed one;
//! - parameters, captured values and the fields that a `case` arm binds are borrowed from the
//!   caller, the closure and the scrutinee, except the parameters a function owns (below);
//! - literals are borrowed from the runtime, which keeps them for the whole run;
//! - calls borrow their arguments, but for owned parameters, and return an owned word.
//!
//! Each path through an expression ends with its result: it retains the result, then releases
//! every word its scope owns.
//!
//! **Moves** (#30, `spec/16 §4` rule 7). At its last use in a path, a word the scope owns moves
//! instead of being borrowed: to `let b = a`, out as the result, into `append` and `set`, which
//! update a list in place when nothing else holds it, into a record of its kind rebuilt there,
//! into a loop as its initial state, or into a nested expression that uses it last. A loop's
//! iteration owns its state. A binding something borrows from (a `when` scrutinee, a `let (...)`
//! tuple, a list a loop visits) never moves. A tuple the scope owns that one `let (...)` alone
//! borrows from is unpacked at its last use instead: the scope takes its components over and
//! releases it, so the result of an `edit` call or of a branch that carries `edit` state out
//! can be updated in place (#3026).
//!
//! **Owned parameters** (ADR 0072, #262). A function of the package owns the parameters it
//! consumes, by borrow inference (`owned`): a call gives each of them a reference, by moving
//! an argument at its last use, or by retaining it otherwise. An owned parameter belongs to
//! the body's scope, which releases or moves it like a `let` binding.
//!
//! **Unboxed options** (ADR 0107 amendment of 2026-12-20, rule 12 step A, #3161). A `let` of
//! the prelude's `at` over a list of a word-sized type, whose every use in the body is
//! `or_else`, `is_some`, a `case`, or `==` and `!=` with another such option
//! ([`unboxable_at_results`], #3162), holds no `Option` object: its binder holds the tag, and
//! the scope owns the payload, which a `Some(x)` arm binds as `x`. Two such options compare
//! inline, by rule 3a's "Canonical results" ([`Lowerer::unboxed_equal`]). Any other use keeps
//! today's heap option.
//!
//! **Failures** are returned values (`spec/16 §4` rule 3). A body returns its value and a flag,
//! 1 when the value is a failure. A failure releases what the code owns since the innermost
//! [`Catch`] was installed, and goes to it: a handling clause, `attempt`, or the body's return.

use std::collections::{BTreeMap, BTreeSet};

use cranelift_codegen::cursor::{Cursor, FuncCursor};
use cranelift_codegen::entity::EntitySet;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::immediates::Ieee64;
use cranelift_codegen::ir::{
    AbiParam, Block, Function, Inst, InstBuilder, MemFlagsData, StackSlot, Value, types,
};
use cranelift_codegen::isa::TargetFrontendConfig;
use cranelift_frontend::FunctionBuilder;
use cranelift_module::Module;
use una_core::{
    Atom, Base, Bound, Constraint, Ctor, Decl, Descriptor, ExitTag, Expr, FieldReads, HOST_MODULE,
    Label, LoopSource, MapOp, Name, PRELUDE_MODULE, Path, PreludeField, Prim, Rhs, Source, Type,
    field_reads, prelude_variants, vars,
};
use una_syntax::Span;

use crate::abi::{self, Shape};
use crate::check_point::{self, Check};
use crate::{Abi, CodegenError, Emitter, describe, range};

/// The integers a tagged word holds: `[-2^62, 2^62)`.
const SMALL: std::ops::RangeInclusive<i64> = -(1 << 62)..=(1 << 62) - 1;

/// What a word holds, as far as the code needs to know. Ordered only to key the cleanup
/// ladders of the failure paths ([`Lowerer::ladders`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    /// A tagged integer or a handle to a big one.
    Int,
    /// 0 or 1.
    Bool,
    /// A handle to a text.
    Text,
    /// 0.
    Unit,
    /// A variant or a record: an immediate without fields, else a handle.
    Data,
    /// A handle to a list.
    List,
    /// A handle to a map (`spec/21`).
    Map,
    /// A handle to a closure, or to an instance of a capability.
    Fn,
    /// A handle to a keyed hash.
    Hashed,
    /// A handle to a reply right of `std.host` (ADR 0123 rule 4): the runtime's word of the
    /// run's table, which `==` compares and interpolation writes `<reply-right>`.
    Right,
    /// A handle to a boxed `F64` (ADR 0114 rule 9.6).
    F64,
    /// An `F32`: the tagged word of the key of totalOrder of its canonical bits, which fits 63
    /// bits, so it never allocates (ADR 0120 rule 10). Never a handle.
    F32,
    /// A handle to a tuple: the state of a loop, or the results of a call with `edit`
    /// parameters (`spec/17 §4`).
    Tuple,
    /// A handle to a dense value, an `Array`, `Matrix`, `Tensor` or `Lu` (`spec/29 §17`, ADR
    /// 0120 rule 28): the runtime's header over its store.
    Dense,
    /// A handle to a collection of `std.collections`: a `Stack`, a `Queue`, a `Set`, a
    /// `HashMap`, a `HashSet`, a `PriorityQueue` or a `BitSet` (ADR 0119 rule 19).
    Coll,
    /// A value of a type parameter: any of the above.
    Any,
}

impl Kind {
    /// Whether the word may be a handle, which reference counting tracks.
    fn counted(self) -> bool {
        !matches!(self, Kind::Bool | Kind::Unit | Kind::F32)
    }

    /// Whether the word is always a handle.
    fn handle(self) -> bool {
        matches!(
            self,
            Kind::Text
                | Kind::List
                | Kind::Map
                | Kind::Fn
                | Kind::Hashed
                | Kind::Right
                | Kind::Tuple
                | Kind::F64
                | Kind::Dense
                | Kind::Coll
        )
    }

    /// Whether a value of the kind may be updated in place when nothing else holds it (`spec/16
    /// §4` rule 7): a list, a map, a text, a record or a variant, a dense value, a collection,
    /// or a value of a type parameter, which may be any of them.
    fn updates_in_place(self) -> bool {
        matches!(
            self,
            Kind::List | Kind::Map | Kind::Text | Kind::Data | Kind::Dense | Kind::Coll | Kind::Any
        )
    }
}

fn unsupported(what: impl Into<String>) -> CodegenError {
    CodegenError::Unsupported(what.into())
}

fn internal(what: impl Into<String>) -> CodegenError {
    CodegenError::Internal(what.into())
}

/// The operations that the runtime performs, those of the host's capabilities (`spec/14 §3`) and
/// of `std.limit` (ADR 0117 rule 9): the module, the capability, the operation and the function
/// of the runtime. Whether one fails is not here: its declaration says so.
const HOST_OPERATIONS: [(&str, &str, &str, &str); 14] = [
    (
        una_core::LIMIT_MODULE,
        "Limit",
        "acquire",
        "una_rt_limit_acquire",
    ),
    (HOST_MODULE, "Console", "print", "una_rt_console_print"),
    (HOST_MODULE, "Clock", "now", "una_rt_clock_now"),
    (HOST_MODULE, "Env", "get", "una_rt_env_get"),
    (HOST_MODULE, "Files", "read", "una_rt_files_read"),
    (HOST_MODULE, "Files", "write", "una_rt_files_write"),
    (HOST_MODULE, "Keys", "hmac", "una_rt_keys_hmac"),
    (HOST_MODULE, "Http", "get", "una_rt_http_get"),
    (HOST_MODULE, "Http", "post", "una_rt_http_post"),
    (HOST_MODULE, "Http", "put", "una_rt_http_put"),
    (HOST_MODULE, "Http", "delete", "una_rt_http_delete"),
    // ADR 0123 rules 1 to 4: over the run's serve engine (`una_rt::serve`).
    (HOST_MODULE, "HttpServer", "next", "una_rt_serve_next"),
    (HOST_MODULE, "HttpServer", "reply", "una_rt_serve_reply"),
    (HOST_MODULE, "HttpServer", "close", "una_rt_serve_close"),
];

/// The function of the runtime that performs `op` of `capability`, one of [`HOST_OPERATIONS`].
fn host_function(capability: &Path, op: &str) -> Option<&'static str> {
    HOST_OPERATIONS
        .iter()
        .find(|(module, name, own, _)| {
            *module == capability.module && *name == capability.name && *own == op
        })
        .map(|(_, _, _, function)| *function)
}

/// The runtime's code of the collection operation `prim`, its position in its kind's `ALL`, and
/// whether it gives a new collection built from its receiver (ADR 0119 rule 1).
fn collection_code(prim: Prim) -> Result<(i64, bool), CodegenError> {
    fn position<T: PartialEq>(all: &[T], op: &T) -> Option<i64> {
        all.iter()
            .position(|x| x == op)
            .and_then(|i| i64::try_from(i).ok())
    }
    let found = match prim {
        Prim::Seq(op) => position(&una_core::SeqOp::ALL, &op).map(|code| (code, op.rebuilds())),
        Prim::Set(op) => position(&una_core::SetOp::ALL, &op).map(|code| (code, op.rebuilds())),
        Prim::Priority(op) => {
            position(&una_core::PriorityOp::ALL, &op).map(|code| (code, op.rebuilds()))
        }
        Prim::BitSet(op) => {
            position(&una_core::BitSetOp::ALL, &op).map(|code| (code, op.rebuilds()))
        }
        Prim::HashMap(op) => {
            position(&una_core::HashMapOp::ALL, &op).map(|code| (code, op.rebuilds()))
        }
        Prim::HashSet(op) => {
            position(&una_core::HashSetOp::ALL, &op).map(|code| (code, op.rebuilds()))
        }
        _ => None,
    };
    found.ok_or_else(|| internal(format!("`{}` is no collection operation", prim.as_str())))
}

/// The number of operands of a collection operation, its receiver included; `None` for any other
/// primitive. No wildcard over the operations, so a new one is decided here.
fn collection_operands(prim: Prim) -> Option<usize> {
    use una_core::{BitSetOp, HashMapOp, HashSetOp, PriorityOp, SeqOp, SetOp};
    Some(match prim {
        Prim::Seq(op) => match op {
            SeqOp::PushFront | SeqOp::PushBack => 2,
            SeqOp::PopFront
            | SeqOp::PopBack
            | SeqOp::PeekFront
            | SeqOp::PeekBack
            | SeqOp::Items => 1,
        },
        Prim::Set(op) => match op {
            SetOp::Between => 3,
            SetOp::Has
            | SetOp::With
            | SetOp::Without
            | SetOp::Union
            | SetOp::Intersection
            | SetOp::Difference
            | SetOp::IsSubset => 2,
            SetOp::First | SetOp::Last | SetOp::Items => 1,
        },
        Prim::HashMap(op) => match op {
            HashMapOp::With => 3,
            HashMapOp::Has | HashMapOp::Get | HashMapOp::Without | HashMapOp::SameEntries => 2,
            HashMapOp::Keys | HashMapOp::Values | HashMapOp::Entries => 1,
        },
        Prim::HashSet(op) => match op {
            HashSetOp::Has
            | HashSetOp::With
            | HashSetOp::Without
            | HashSetOp::Union
            | HashSetOp::Intersection
            | HashSetOp::Difference
            | HashSetOp::IsSubset
            | HashSetOp::SameItems => 2,
            HashSetOp::Items => 1,
        },
        Prim::Priority(op) => match op {
            PriorityOp::Push => 3,
            PriorityOp::Pop
            | PriorityOp::Peek
            | PriorityOp::PeekPriority
            | PriorityOp::PeekRanked
            | PriorityOp::Items => 1,
        },
        Prim::BitSet(op) => match op {
            BitSetOp::Has
            | BitSetOp::With
            | BitSetOp::Without
            | BitSetOp::Union
            | BitSetOp::Intersection
            | BitSetOp::Difference
            | BitSetOp::IsSubset => 2,
            BitSetOp::Size | BitSetOp::First | BitSetOp::Last | BitSetOp::Items => 1,
        },
        _ => return None,
    })
}

/// The kind of a value of type `ty`, or what the backend does not compile yet.
fn kind(ty: &Type) -> Result<Kind, CodegenError> {
    match ty {
        Type::Base { base, .. } => match base {
            Base::Int => Ok(Kind::Int),
            Base::Bool => Ok(Kind::Bool),
            Base::Text => Ok(Kind::Text),
            Base::Unit => Ok(Kind::Unit),
            Base::Hashed => Ok(Kind::Hashed),
            Base::ReplyRight => Ok(Kind::Right),
            // A fixed-width integer is an integer word: its range is proven, so arithmetic on
            // it never leaves the type (`spec/18 §3`).
            Base::Fixed(_) => Ok(Kind::Int),
            // Boxed until the raw cells of ADR 0107 land (ADR 0114 rule 9.6).
            Base::F64 => Ok(Kind::F64),
            // A decimal is its coefficient, an integer word; its scale is static (ADR 0120
            // rule 20).
            Base::Decimal(_) => Ok(Kind::Int),
            Base::F32 => Ok(Kind::F32),
            Base::Named { module, name, .. } if module == PRELUDE_MODULE && name == "List" => {
                Ok(Kind::List)
            }
            Base::Named { module, name, .. } if module == PRELUDE_MODULE && name == "Map" => {
                Ok(Kind::Map)
            }
            // A counted handle to the runtime's header (`spec/29 §17`, ADR 0120 rule 28).
            Base::Named { module, name, .. }
                if module == PRELUDE_MODULE
                    && matches!(name.as_str(), "Array" | "Matrix" | "Tensor" | "Lu") =>
            {
                Ok(Kind::Dense)
            }
            // The collections of `std.collections`: one object each, with a layout of its own in
            // the runtime (`spec/28`, ADR 0119 rule 19).
            Base::Named { module, name, .. }
                if module == una_core::COLLECTIONS_MODULE
                    && una_core::Coll::from_name(name).is_some() =>
            {
                Ok(Kind::Coll)
            }
            Base::Tuple(_) => Ok(Kind::Tuple),
            Base::Named { .. } => Ok(Kind::Data),
            Base::Param(_) | Base::Unknown => Ok(Kind::Any),
        },
        Type::Fn { .. } => Ok(Kind::Fn),
    }
}

/// What the word of the result of `body` holds: by its declared type, or a `Bool` for a
/// predicate, which declares none.
pub(crate) fn result_kind(body: &Body<'_>) -> Result<Kind, CodegenError> {
    body.result.as_ref().map_or(Ok(Kind::Bool), kind)
}

/// Whether a word that holds a `returned` may be bound as a `bound`: the same kind, or either a
/// type parameter's, which stands for any type of the surface language and so never for a Core
/// tuple. O(1).
fn same_word(returned: Kind, bound: Kind) -> bool {
    let open = |a: Kind, b: Kind| a == Kind::Any && b != Kind::Tuple;
    returned == bound || open(returned, bound) || open(bound, returned)
}

/// Whether the prelude function `name` is a constructor or a method of dense values
/// (`spec/29 §17`), as the interpreter's `is_dense`.
pub(crate) fn is_dense(name: &str) -> bool {
    matches!(
        name,
        "array"
            | "array_filled"
            | "matrix"
            | "matrix_filled"
            | "matrix_diagonal"
            | "tensor"
            | "tensor_filled"
    ) || name.starts_with("dense_")
}

/// The method of the dense prelude function `name` after its type's prefix, without a
/// tensor's rank: `dense_tensor_get_3` is `get`, as the interpreter's `method_of`.
pub(crate) fn dense_method(name: &str) -> &str {
    let method = [
        "dense_array_",
        "dense_matrix_",
        "dense_tensor_",
        "dense_lu_",
    ]
    .iter()
    .find_map(|prefix| name.strip_prefix(prefix))
    .unwrap_or(name);
    match method.rsplit_once('_') {
        Some((base, rank))
            if name.starts_with("dense_tensor_")
                && rank
                    .parse::<usize>()
                    .is_ok_and(|rank| (1..=8).contains(&rank)) =>
        {
            base
        }
        _ => method,
    }
}

/// Whether the dense prelude function `name` takes its receiver by `edit` (ADR 0120 rule 31):
/// at the receiver's last use it moves in, and is updated in place when held once.
pub(crate) fn dense_edits(name: &str) -> bool {
    name.starts_with("dense_")
        && matches!(
            dense_method(name),
            "set" | "update" | "add_product" | "add_scaled" | "scale"
        )
}

/// The binding of the type descriptor of the type parameter `param` (`spec/20 §7`): `$T`, which
/// no source name can be.
pub(crate) fn descriptor_name(param: &str) -> String {
    format!("${param}")
}

/// The type of a type descriptor's binding: an immediate, which reference counting skips.
pub(crate) fn descriptor_type() -> Type {
    base(Base::Bool)
}

/// The descriptor that a type parameter under `constraint` takes when `ty` instantiates it, or
/// `None` when `ty` is a type parameter, whose own descriptor is passed on (`spec/20 §7`). A
/// sum's and a structural descriptor carry the index of the type's description, by `index`,
/// which interpolation writes the value by (ADR 0068).
pub(crate) fn constant_descriptor(
    ty: &Type,
    constraint: Constraint,
    index: &mut dyn FnMut(&Type) -> usize,
) -> Option<Descriptor> {
    let Type::Base { base, .. } = ty else {
        return Some(Descriptor::Structural(index(ty)));
    };
    Some(match base {
        Base::Param(_) => return None,
        // A type that holds a type parameter takes a composite descriptor, built at run time
        // from the caller's descriptors (ADR 0068 D6).
        _ if constraint < Constraint::Ord && !type_params(ty).is_empty() => return None,
        Base::Int => Descriptor::Int,
        Base::Fixed(int) => Descriptor::Fixed(*int),
        Base::Text => Descriptor::Text,
        Base::F64 => Descriptor::F64,
        Base::Decimal(_) => Descriptor::Decimal(index(ty)),
        Base::F32 => Descriptor::F32,
        // A kind satisfies `Ord` only as a sum whose variants have no payload (`spec/20 §1`).
        Base::Named { module, .. } if module != PRELUDE_MODULE && constraint >= Constraint::Ord => {
            Descriptor::Sum(index(ty))
        }
        _ => Descriptor::Structural(index(ty)),
    })
}

/// The type parameters that `ty` holds, by first occurrence.
fn type_params(ty: &Type) -> Vec<String> {
    fn walk(ty: &Type, out: &mut Vec<String>) {
        match ty {
            Type::Base { base, .. } => match base {
                Base::Param(name) => {
                    if !out.contains(name) {
                        out.push(name.clone());
                    }
                }
                Base::Named { args, .. } => args.iter().for_each(|arg| walk(arg, out)),
                Base::Tuple(items) => items.iter().for_each(|item| walk(item, out)),
                _ => {}
            },
            Type::Fn { params, result, .. } => {
                params.iter().for_each(|param| walk(param, out));
                walk(result, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(ty, &mut out);
    out
}

/// A type of no known base: a value the code only passes on.
fn unknown() -> Type {
    base(Base::Unknown)
}

fn base(base: Base) -> Type {
    Type::Base {
        base,
        refinements: Vec::new(),
        label: Label::public(),
    }
}

/// `ty` with each type parameter of `params` replaced by its argument in `args`.
fn substitute(ty: &Type, params: &[String], args: &[Type]) -> Type {
    match ty {
        Type::Base {
            base: Base::Param(name),
            ..
        } => params
            .iter()
            .position(|p| p == name)
            .and_then(|i| args.get(i))
            .cloned()
            .unwrap_or_else(|| ty.clone()),
        Type::Base {
            base:
                Base::Named {
                    module,
                    name,
                    args: inner,
                },
            refinements,
            label,
        } => Type::Base {
            base: Base::Named {
                module: module.clone(),
                name: name.clone(),
                args: inner.iter().map(|t| substitute(t, params, args)).collect(),
            },
            refinements: refinements.clone(),
            label: label.clone(),
        },
        Type::Base { .. } => ty.clone(),
        Type::Fn {
            params: inner,
            result,
            uses,
            fails,
            label,
        } => Type::Fn {
            params: inner.iter().map(|t| substitute(t, params, args)).collect(),
            result: Box::new(substitute(result, params, args)),
            uses: uses.clone(),
            fails: fails.clone(),
            label: label.clone(),
        },
    }
}

/// The binders in scope, with their words and types, and the capabilities in scope, keyed
/// `@name`, with their instances.
type Env = BTreeMap<String, (Value, Type)>;

/// The key of the capability `name` in an [`Env`].
fn cap_key(name: &str) -> String {
    format!("@{name}")
}

/// The words a scope owns, released at the end of each of its paths.
type Scope = Vec<(Value, Kind)>;

/// Where a failure goes, as a returned value that nothing unwinds (`spec/16 §4` rule 3): the
/// block of the innermost handling clause, `attempt` or function return, whose parameter is the
/// failure, with the words to release on the way.
#[derive(Clone)]
struct Catch {
    /// The block.
    block: Block,
    /// The words that enclosing expressions own since the catch was installed.
    outer: Scope,
    /// Where the words of the current scope since the catch was installed start.
    base: usize,
    /// Where `skip` and `stop` go, inside a loop's body (`spec/26 §3`).
    exit: Option<Exit>,
}

/// The blocks that `skip` and `stop` of the innermost loop jump to, whose parameters are the
/// loop's state, with the words to release on the way: those of the body's scopes, never the
/// loop's own, which it keeps for its next iteration.
#[derive(Clone)]
struct Exit {
    /// The block of the next iteration.
    next: Block,
    /// The block that ends the loop.
    stop: Block,
    /// The kinds of the state.
    kinds: Vec<Kind>,
    /// For each item of the state, its raw type when it travels raw (ADR 0107 rules 1 and 6,
    /// #3353): the blocks' parameter holds the raw value, not a word, and is never counted.
    /// `None` for a word item. As long as `kinds`.
    raws: Vec<Option<RawTy>>,
    /// The words that enclosing expressions of the body own.
    outer: Scope,
    /// Where the words of the current scope that the body owns start.
    base: usize,
}

impl Catch {
    /// The catch of an expression nested in the one whose scope is `scope`: the nested
    /// expression's scope starts empty.
    fn nested(&self, scope: &Scope) -> Catch {
        let mut outer = self.outer.clone();
        outer.extend(scope.iter().skip(self.base).copied());
        Catch {
            block: self.block,
            outer,
            base: 0,
            exit: self.exit.as_ref().map(|exit| {
                let mut outer = exit.outer.clone();
                outer.extend(scope.iter().skip(exit.base).copied());
                Exit {
                    outer,
                    base: 0,
                    ..exit.clone()
                }
            }),
        }
    }
}

/// What a closure or a handler instance holds, in its cells' order: values with their types,
/// then capabilities, by name.
pub(crate) type Cells = (Vec<(Name, Type)>, Vec<Name>);

/// A body to compile: a function or predicate of the package, a lambda, or an operation of a
/// handler.
pub(crate) struct Body<'p> {
    /// For a closure or a handler's operation, whose first parameter is the closure or the
    /// instance: the values it holds, then the capabilities, by name, in its cells' order.
    pub(crate) this: Option<Cells>,
    /// The constraint of each type parameter of a function; its `params` end with the type
    /// descriptors of the constrained ones (`spec/20 §7`).
    pub(crate) constraints: Vec<Constraint>,
    /// Which of `params` the body owns (ADR 0072 D2): it releases them at the end of its
    /// scope, or moves them at their last use. The others, and any past its end, are borrowed.
    pub(crate) owned: Vec<bool>,
    /// The parameters.
    pub(crate) params: Vec<(Name, Type)>,
    /// The capabilities a function takes after its parameters, by name (`spec/16 §4` rule 4).
    pub(crate) uses: Vec<Name>,
    /// The result type, when it is declared.
    pub(crate) result: Option<Type>,
    /// Whether its integer arithmetic is exact, with no machine-width shortcut: where the
    /// verifier makes no `overflow` obligation (#180).
    pub(crate) exact: bool,
    /// The shape of its entry (ADR 0107 rule 6, #1497): [`Shape::Pair`] but for a function
    /// that [`marked`] marks, whose entry `Emitter::function_entry` declared with its items.
    /// The lowering checks it against the signature, never recomputes it from the body.
    pub(crate) shape: Shape,
    /// For a marked function, the count k of its results, the items of its Core result tuple;
    /// else 0.
    pub(crate) items: usize,
    /// Whether it is the word-only entry of a function that `exact` code calls, directly or
    /// through other word-only entries (ADR 0107 rules 1 and 4, ruling Q2 of #3319): its
    /// arithmetic carries its `overflow` tests as anywhere else, but a fixed-width type there is
    /// not a proof that a value fits it, since `exact` code computes past the type
    /// (`spec/18 §2.4`). So it holds no raw value and takes no machine-width shortcut on a
    /// word, as `exact` code does not, and its own calls take word-only entries too.
    pub(crate) word_only: bool,
    /// For the raw entry of a function or predicate of the package (ADR 0107 rules 1, 4 and 7,
    /// P2b of #3319), the raw type of each declared parameter, in order, `None` at a word
    /// position; empty for every other entry. Never longer than the declared parameters: a
    /// type descriptor or a capability after them is always a word.
    pub(crate) raw_params: Vec<Option<RawTy>>,
    /// For the raw entry of a function or predicate whose result is raw, its raw type: the
    /// entry returns `[tag, result, payload]` with the result in its machine type (rule 7
    /// items 1 and 4).
    pub(crate) raw_result: Option<RawTy>,
    /// The body.
    pub(crate) body: &'p Expr,
}

/// The raw type of a parameter or result of a package function at a direct call (ADR 0107
/// rules 1, 4 and 7, P2b of #3319): a fixed-width type (`I64` and `U64` since #3320), `F64`
/// (#3336), or `Bool`, decided from the callee's declared type alone (rule 1), never from a
/// caller's substituted one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RawTy {
    /// A fixed-width type.
    Int(una_core::IntType),
    /// `F64`, in a float register, canonical (ADR 0107's note of 2026-10-16, ADR 0114 rule 6.1).
    F64,
    /// `Bool`, whose word is already its raw 0 or 1: a word that crosses into a raw `Bool`
    /// position is tested to be 0 or 1 (rule 4, "`Bool` (0 or 1 only)", ruling Q8).
    Bool,
}

impl RawTy {
    /// The machine type a raw value of this type is passed and returned in (rule 7 item 1,
    /// ruling Q1 of #3319): `I8`, `I16`, `I32` or `I64` for an integer type of that width, and
    /// `I8` for `Bool`. Inside a body a raw value is a 64-bit value, as in P1: the caller
    /// narrows it at the call, and the callee widens it at its entry; an `I64` or a `U64` is
    /// passed as it is, and an `F64` as an `F64`.
    pub(crate) fn machine(self) -> types::Type {
        match self {
            RawTy::Int(int) => match int.bits() {
                8 => types::I8,
                16 => types::I16,
                32 => types::I32,
                _ => types::I64,
            },
            RawTy::F64 => types::F64,
            RawTy::Bool => types::I8,
        }
    }

    /// Whether a raw value of this type has the 64 bits of a word: `I64` and `U64` (#3320), and
    /// `F64` (#3336). Its word may be an object, so it is made only for a binder that a word use
    /// reads ([`wordless_binders`]); and a call and a return pass the very value that a body
    /// holds, so [`raw_crossing`] checks these positions of each.
    fn is_64_bits(self) -> bool {
        match self {
            RawTy::Int(int) => wide(int),
            RawTy::F64 => true,
            RawTy::Bool => false,
        }
    }

    /// The kind of the word of a value of this type.
    fn kind(self) -> Kind {
        match self {
            RawTy::Int(_) => Kind::Int,
            RawTy::F64 => Kind::F64,
            RawTy::Bool => Kind::Bool,
        }
    }
}

/// The raw type of a declared parameter or result type `ty` ([`RawTy`]): `None` for every
/// type but a fixed-width type, refined or not, `F64` and `Bool`.
pub(crate) fn raw_ty(ty: &Type) -> Option<RawTy> {
    match ty {
        Type::Base {
            base: Base::Bool, ..
        } => Some(RawTy::Bool),
        Type::Base {
            base: Base::F64, ..
        } => Some(RawTy::F64),
        _ => raw_int(ty).map(RawTy::Int),
    }
}

/// The raw positions of a function or predicate of the package at a direct call (ADR 0107
/// rule 7, P2b of #3319): one entry per declared parameter, then the result. Computed once
/// per function by `Emitter::raw_sig`, and read by both the caller and the callee's raw
/// entry, so they never disagree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawSig {
    /// The raw type of each declared parameter, `None` at a word position.
    pub(crate) params: Vec<Option<RawTy>>,
    /// The raw type of the result, `None` for a word.
    pub(crate) result: Option<RawTy>,
}

impl RawSig {
    /// The raw type of the parameter at `index`, `None` for a word position.
    pub(crate) fn param(&self, index: usize) -> Option<RawTy> {
        self.params.get(index).copied().flatten()
    }
}

struct Lowerer<'e, 'p, 'b> {
    emitter: &'e mut Emitter<'p>,
    builder: FunctionBuilder<'b>,
    /// The bindings that other words borrow from: the scrutinees of `case`, the tuples of
    /// `let (...)` and the lists that loops visit, each with the number of expressions that
    /// borrow from it. Their values are never moved (#30); a tuple that one `let (...)` alone
    /// borrows from is unpacked at its last use instead (`unpacking`, #3026).
    pinned: BTreeMap<String, usize>,
    /// The block that returns the status 2 of a stopped task at once (`spec/19 §6` rule 4), for
    /// an abort found where the words in scope are not at hand (U6003, U6004, U6005 and the
    /// faults of the prelude): the run, or the task, ends, and the task's heap with it. A
    /// cancellation, which a task survives inside a `within`, takes the failure path with
    /// [`STOPPED`] instead.
    stop: Block,
    /// Whether the code being lowered computes integers exactly (`Body::exact`): a fixed-width
    /// type there is not a proof that a value fits it.
    exact: bool,
    /// Whether the body is a word-only entry ([`Body::word_only`]).
    word_only: bool,
    /// The site words of the calls that stand under a raised program counter (ADR 0117
    /// amendment of 2026-12-11, D; `Program::raised_calls`): their calls enter with
    /// `una_rt_enter_raised` and leave with `una_rt_leave_raised`.
    raised_sites: BTreeSet<Value>,
    /// For each call of a function entered and not yet left, whether it entered raised: the
    /// leave of [`Lowerer::call_function`] pairs with the enter of [`Lowerer::enter`].
    entered_raised: Vec<bool>,
    /// The binders of the body whose `at` result stays an unboxed option, a tag and a payload
    /// (ADR 0107 amendment of 2026-12-20, rules 3a and 5a, rule 12 step A):
    /// [`unboxable_at_results`].
    unboxable: BTreeSet<String>,
    /// The unboxed options lowered so far, by the word of their tag, which their binder holds
    /// in the [`Env`]. The scope owns the payload; the tag is never counted, and is never a
    /// word of type `Option`: [`Lowerer::atom`] and [`Lowerer::counted_closure`] refuse it.
    unboxed: BTreeMap<Value, Unboxed>,
    /// The raw fixed-width values lowered so far (ADR 0107 rules 1 and 4, P1), by the canonical
    /// word that their binder holds in the [`Env`]: a method of `spec/18 §5` on a type of 32
    /// bits or fewer, outside `exact` code, computes its result raw ([`fixed_raw`]) and makes
    /// that word beside it. Another such method reads the raw value here instead of untagging
    /// the word; every other use reads the word, through [`Lowerer::atom`], which tests its
    /// range first ([`Lowerer::raw_operand`] untags a word it does not find here). Since #3320
    /// `I64` and `U64` are raw too: their word may be a promoted `Int` ([`Lowerer::box_wide`]),
    /// which the scope owns, and a binder that no word use reads holds its raw value itself
    /// ([`Lowerer::wordless_values`]).
    raw: BTreeMap<Value, Raw>,
    /// Every raw value of the body, made by [`Lowerer::raw_value`] and by no other path (ADR
    /// 0107 rules 1 and 4, P2a of #3319, #3351): a raw value is never a word, so none may reach
    /// a call, a block's arguments or a return, where only words go. [`raw_crossing`] checks
    /// that of the whole body once it is lowered.
    raw_values: EntitySet<Value>,
    /// The block parameters that hold a raw value (ADR 0107 rules 1 and 6, #3353): the items
    /// of a loop's state of a raw type ([`Exit::raws`]) and the parameter of a join whose
    /// value is of a raw type ([`Lowerer::raw_joins`]). Each is in [`Lowerer::raw_values`]
    /// too. [`raw_crossing`] checks that a jump passes a raw value to exactly these
    /// parameters, and a word to every other one.
    raw_params: EntitySet<Value>,
    /// The join blocks whose parameter is raw, with its type (ADR 0107 rules 1 and 4, #3353):
    /// a branch passes the raw value of its result, and the join's value is the canonical word
    /// of that raw value. Looked up, never iterated.
    raw_joins: BTreeMap<Block, RawTy>,
    /// The raw type of the value of the next [`Lowerer::expr`], when it is one and a join
    /// may carry it raw (#3353): set by a `let` of a raw type just before its expression,
    /// taken by `expr` at its entry, and used by the `if` or `when` the expression ends in.
    join_raw: Option<RawTy>,
    /// The calls that take a raw value, the slow paths of the boxing of an `I64` or a `U64`
    /// past the tagged range ([`Lowerer::box_wide`], #3320): the only calls [`raw_crossing`]
    /// lets a raw value reach, since the runtime reads it as the integer it is.
    boxings: BTreeSet<Inst>,
    /// The calls of a raw entry with a parameter of `I64` or `U64` (#3320), each with the
    /// positions of those arguments in the call: [`raw_crossing`] checks that a raw value stands
    /// at exactly these positions. Looked up, never iterated.
    raw_calls: BTreeMap<Inst, BTreeSet<usize>>,
    /// The binders whose raw `I64` or `U64` value is never boxed, since no read of theirs is
    /// a word use ([`wordless_binders`], #3320), and those of a raw `F64` (#3336): of a `let`,
    /// a raw parameter, an item of a loop's state, in its body and after the loop, and a value
    /// of a join; empty outside trusted code.
    wordless: BTreeSet<String>,
    /// Whether the right-hand side being lowered is bound to a binder of [`Lowerer::wordless`]:
    /// [`Lowerer::boxed`] takes it, and then makes no word.
    wordless_next: bool,
    /// The raw values that their binders hold in the [`Env`] in place of a word (#3320): each
    /// is its own key in the [`Lowerer::raw`] map, or is an `F64` register (#3336)
    /// ([`Lowerer::bare`]). [`Lowerer::atom`] refuses
    /// them, and [`raw_crossing`] holds them, like every raw value, off each word position of a
    /// call, a branch and a return.
    wordless_values: EntitySet<Value>,
    /// The raw `F64` values lowered so far (ADR 0107 rules 1 and 4 and its note of 2026-10-16,
    /// #3336), by the word of their boxing: an operation of [`raw_float_op`], outside `exact`
    /// code, computes its result in a float register, canonical (ADR 0114 rule 6.1), and the
    /// word it makes of it, a new boxed `F64` (`una_rt_box_f64`), is a handle that the scope
    /// owns. Another such operation reads the raw value here instead of unboxing the word. Only
    /// a word made beside its raw value is a key, so the raw value dominates every read.
    /// Whether a word is a handle never depends on this map ([`Lowerer::never_a_handle`]).
    floats: BTreeMap<Value, Value>,
    /// The `Bool` words known to be 0 or 1 by how they were made: a literal, a comparison's
    /// flag ([`Lowerer::flag`]), and a raw `Bool` parameter or call result (P2b of #3319).
    /// Crossing into a raw `Bool` position, any other `Bool` word is tested first (ADR 0107
    /// rule 4, ruling Q8). A type descriptor, typed `Bool`, is never one of them. O(1).
    bools: EntitySet<Value>,
    /// For the raw entry of a function whose result is raw, its raw type
    /// ([`Body::raw_result`]): the entry returns `[tag, result, payload]`.
    raw_result: Option<RawTy>,
    /// The cleanup ladders of the failure paths (#3345), shared by every exit of the body: the
    /// rung keyed `(parent, word, kind)` takes the failure as its one parameter, releases `word`
    /// under `kind`, and jumps to `parent` with the failure. A catch's block is the root of its
    /// ladder; the rung of a sequence of owned words is reached from the root through one rung
    /// per counted word, in the scope's order. [`Lowerer::fail`] jumps once to the rung of the
    /// words it releases, so the exits that own the same words share their releases: the body
    /// holds one rung per distinct sequence prefix, not one release per owned word at each
    /// exit. Only looked up, never iterated, so the rungs are numbered in the lowering's order.
    ladders: BTreeMap<(Block, Value, Kind), Block>,
    /// Whether the next [`Lowerer::expr`] lowers a tail (ADR 0107 rule 6, #1497): of a loop's
    /// body, which only the loops arm, just before their body, or of a marked function's body,
    /// which [`function`] arms. `expr` takes it at its entry and keeps it only through the
    /// continuations that [`TAIL_CONTINUES`] lists, so every other nested expression sees
    /// [`Tail::None`]. Where it holds, the tuple `let t = (items) in t` of the right arity is
    /// lowered as the jump of a `skip` with the items ([`tail_state`]), or as the return of the
    /// items ([`Lowerer::lower_return`]); where it does not, the tuple is built as before.
    tail: Tail,
    /// For a marked function, how it returns its items (ADR 0107 rule 6, #1497, R6b).
    returns: Option<Returns>,
    /// For a raw entry whose result is raw, the function's failure block: a raw tail under
    /// any other catch is a lowering bug ([`Lowerer::lower_raw_return`]).
    raw_failed: Option<Block>,
    /// The function's one stack slot for the results of the calls of [`Shape::Sret`] entries,
    /// made at the first and grown to the largest (`abi::Entry::call`).
    sret: Option<StackSlot>,
    /// How many times each binder of the body is read, in it and in the lambdas, predicates and
    /// tasks it makes: computed once per body, O(|body|), and read in O(log n) at each `let`
    /// whose tuple a loop's or a call's items may bind directly ([`loop_value`],
    /// [`call_value`]). Counted by name, so a name bound twice counts the reads of both
    /// bindings: more reads, never fewer, so a direct binding is only ever missed, never wrong.
    reads: BTreeMap<String, usize>,
    /// The join blocks of the `if` and `when` constructs whose values travel as block
    /// parameters (ADR 0107 rule 6, amendment of 2026-12-20 on joins, #3359), by block: the
    /// kinds of their items, and whether a branch reached the block. O(log n) per lookup.
    joins: BTreeMap<Block, JoinItems>,
    /// The address of the thread's record of a check point, once one was lowered
    /// ([`Lowerer::hot`]).
    hot: Option<Value>,
    /// The blocks where the tests of a check point begin, which read `hot`
    /// ([`check_point::sink`]).
    points: Vec<Block>,
}

/// A join block whose parameters are the values of an `if` or a `when` ([`Lowerer::joins`]).
struct JoinItems {
    /// The kinds of the items, in the order of the Core tuple `(value, names...)`.
    kinds: Vec<Kind>,
    /// For each item, its raw type when it travels raw (#3320, [`Lowerer::raw_value_item`]);
    /// `None` for a word. As long as `kinds`.
    raws: Vec<Option<RawTy>>,
    /// Whether a branch jumps to the block.
    reached: bool,
}

/// Which tail a [`Lowerer::expr`] lowers ([`Lowerer::tail`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tail {
    /// None: a tuple is a value.
    #[default]
    None,
    /// The tail of a loop's body, whose tuple is the next state.
    Loop,
    /// The tail of a marked function's body, whose tuple is its results.
    Return,
    /// The tail of the body of a raw entry whose result is raw (ADR 0107 rule 7, P2b of
    /// #3319), an atom: its raw value is returned at once, with no boxing.
    Raw,
    /// The tail of a branch of an `if` or a `when` whose values go to the join block, whose
    /// tuple is those values (ADR 0107 rule 6, amendment of 2026-12-20 on joins, #3359): its
    /// items go to the block as its parameters ([`Lowerer::lower_join`]).
    Join(Block),
}

/// The constructs through which [`Lowerer::expr`] carries a function's tail on, and so the ones
/// [`returned_items`] follows (ADR 0107 rule 6, #1497, R6b): the continuations of `let`, `let
/// (...)` and `with`, and the branches of `if` and `case`. A tail is one of them, the tuple of
/// the results, `fail` or `unreachable`; any other form (`if error use`, `attempt`, `within`,
/// `quiet`, a loop, a task construct, an atom) is not, and leaves the function unmarked. The
/// loop's tail of R6a stops at `with` as before.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const TAIL_CONTINUES: &[&str] = &["let", "let (...)", "with", "if", "case"];

/// How a marked function returns (ADR 0107 rule 7 item 4): `[tag, r1..rk, payload]`.
#[derive(Clone)]
struct Returns {
    /// `Regs` or `Sret`.
    shape: Shape,
    /// The kinds of the k results, from the result tuple's components.
    kinds: Vec<Kind>,
    /// For a `Sret`, the address of the caller's slot.
    slot: Option<Value>,
    /// The function's failure block: a tail under any other catch is a lowering bug.
    failed: Block,
}

/// What a call of a package function gives, once its status is checked: one word, or the k
/// items of a marked function (ADR 0107 rule 6, #1497, R6b), each owned.
enum Returned {
    /// The value, and what its word holds by the callee's declared result type.
    Word(Value, Kind),
    /// The items, in the order of the Core result tuple.
    Items(Vec<Value>),
}

/// A raw fixed-width value of P1 of ADR 0107 rules 1 and 4: an integer of `int`, a type of 32
/// bits or fewer, held in a 64-bit Cranelift value as the integer itself, sign-extended for a
/// signed type and zero-extended for an unsigned one, with no tag.
#[derive(Clone, Copy)]
struct Raw {
    /// The value, as the 64-bit integer it is.
    value: Value,
    /// Its type, whose range the boxing of the value tests (ADR 0107 rule 9, ruling D-A1).
    int: una_core::IntType,
}

/// The payload of an unboxed option of step A (ADR 0107 amendment of 2026-12-20, rule 3a):
/// under `Some`, the word of the item, with one reference that the scope owns, under the kind
/// of the option's type argument; under `None`, 0, which is never counted.
#[derive(Clone, Copy)]
struct Unboxed {
    /// The payload's word.
    payload: Value,
}

/// The final state of a loop at its exit block, before the loop's value is made of it (ADR
/// 0107 rule 6, #1497): one value per item, each word with one reference that the code after
/// the loop owns.
struct Finals {
    /// The items' words; for an `I64` or a `U64` item that travels raw, its raw value with no
    /// word ([`Lowerer::bare`], #3320), which [`Lowerer::worded`] boxes where a word is read.
    values: Vec<Value>,
    /// Their kinds, from the loop's state.
    kinds: Vec<Kind>,
    /// For a `for ever` with `on stop`, the copy of the state from before the loop that `on
    /// stop` runs on after a failure, which the loop's end releases; else empty.
    saved: Vec<Value>,
}

/// Compiles `body` into `builder`'s function.
pub(crate) fn function<'p>(
    emitter: &mut Emitter<'p>,
    mut builder: FunctionBuilder<'_>,
    body: &Body<'p>,
    config: TargetFrontendConfig,
) -> Result<(), CodegenError> {
    // ADR 0107 rule 6 (#1497, R6b): the shape comes from the declaration, which
    // `Emitter::function_entry` made from the mark; the signature must say the same, and the
    // entry block take the slot's address (for a `Sret`), the closure or instance, the
    // parameters, the descriptors and the capabilities, no more and no fewer.
    if abi::shape_of(&builder.func.signature, config.default_call_conv) != Some(body.shape) {
        return Err(internal(format!(
            "a body of shape {:?} has the signature {}",
            body.shape, builder.func.signature
        )));
    }
    let block = builder.create_block();
    builder.append_block_params_for_function_params(block);
    builder.switch_to_block(block);
    builder.seal_block(block);
    let expected = usize::from(body.shape == Shape::Sret)
        + usize::from(body.this.is_some())
        + body.params.len()
        + body.uses.len();
    if builder.block_params(block).len() != expected {
        return Err(internal(format!(
            "a body of {expected} parameters has an entry block of {}",
            builder.block_params(block).len()
        )));
    }
    let mut params = builder.block_params(block).to_vec().into_iter();
    let slot = match body.shape {
        Shape::Sret => Some(
            params
                .next()
                .ok_or_else(|| internal("a body lost its result slot"))?,
        ),
        Shape::Pair | Shape::Regs => None,
    };
    let stop = builder.create_block();
    let mut pinned = BTreeMap::new();
    borrowed_from(body.body, &mut pinned);
    let unboxable = unboxable_at_results(body.body);
    let mut reads = BTreeMap::new();
    una_core::read_counts(body.body, &mut reads);
    let wordless = if body.exact || body.word_only {
        BTreeSet::new()
    } else {
        wordless_binders(body, &reads, &mut |path| direct_sig(emitter, path))
    };
    let mut lowerer = Lowerer {
        emitter,
        builder,
        pinned,
        stop,
        exact: body.exact,
        word_only: body.word_only,
        raised_sites: BTreeSet::new(),
        entered_raised: Vec::new(),
        unboxable,
        unboxed: BTreeMap::new(),
        raw: BTreeMap::new(),
        tail: Tail::None,
        ladders: BTreeMap::new(),
        returns: None,
        raw_failed: None,
        sret: None,
        reads,
        raw_values: EntitySet::new(),
        raw_params: EntitySet::new(),
        raw_joins: BTreeMap::new(),
        join_raw: None,
        boxings: BTreeSet::new(),
        raw_calls: BTreeMap::new(),
        wordless,
        wordless_next: false,
        wordless_values: EntitySet::new(),
        floats: BTreeMap::new(),
        bools: EntitySet::new(),
        raw_result: body.raw_result,
        joins: BTreeMap::new(),
        hot: None,
        points: Vec::new(),
    };
    // A raw result is returned as `[tag, result, payload]` in registers, never by a marked
    // function, whose result is a tuple; any other entry but a marked one is a `Pair`.
    if body.raw_params.len() > body.params.len()
        || (body.raw_result.is_some() && (body.items > 0 || body.shape != Shape::Regs))
        || (body.shape != Shape::Pair) != (body.items > 0 || body.raw_result.is_some())
    {
        return Err(internal(
            "a raw entry's positions do not match its parameters or its shape",
        ));
    }
    let mut env = Env::new();
    if let Some((values, caps)) = &body.this {
        let this = params
            .next()
            .ok_or_else(|| internal("a closure lost its parameter"))?;
        for (index, (name, ty)) in values.iter().enumerate() {
            kind(ty)?;
            let value = lowerer.field(this, index)?;
            env.insert(name.clone(), (value, ty.clone()));
        }
        // The closure or the instance holds every capability of its environment (E-Lam,
        // `spec/11 §4`), and the entry loads those the body reads: all of them when it makes a
        // lambda or a task, which keeps them in turn. One left out here that the body did read
        // is an internal error where it is read, never another instance.
        let read = una_core::capabilities_read(body.body, &lowerer.emitter.capabilities);
        for (index, name) in caps.iter().enumerate() {
            if read
                .as_ref()
                .is_some_and(|read| !read.contains(name.as_str()))
            {
                continue;
            }
            let value = lowerer.field(this, values.len() + index)?;
            env.insert(cap_key(name), (value, unknown()));
        }
    }
    let mut scope = Scope::new();
    for (index, (name, ty)) in body.params.iter().enumerate() {
        let parameter = kind(ty)?;
        let value = params
            .next()
            .ok_or_else(|| internal("a body lost a parameter"))?;
        // ADR 0107 rules 1, 4 and 7 (P2b of #3319): a raw parameter arrives in its machine
        // type, which the caller narrowed, and is widened here to the 64-bit raw value of P1,
        // with its canonical word in the raw map. The caller gives no reference with it (the
        // raw entry's ownership masks it, `Emitter::function_entry`). The word of a type of 32
        // bits or fewer is never a handle, so no scope owns it; that of an `I64` or a `U64`
        // (#3320), or of an `F64` (#3336), made here only when the body reads a word, may be an
        // object, which this body made and its scope owns. A raw `Bool`, already 0 or 1, is
        // its word.
        match body.raw_params.get(index).copied().flatten() {
            Some(raw) => {
                lowerer.wordless_next = lowerer.wordless.contains(name);
                let word = lowerer.raw_result_word(value, raw)?;
                lowerer.wordless_next = false;
                env.insert(name.clone(), (word, ty.clone()));
                if raw.is_64_bits() && !lowerer.never_a_handle(word) {
                    scope.push((word, parameter));
                }
            }
            None => {
                env.insert(name.clone(), (value, ty.clone()));
                if body.owned.get(index).copied().unwrap_or(false) {
                    scope.push((value, parameter));
                }
            }
        }
    }
    for name in &body.uses {
        let value = params
            .next()
            .ok_or_else(|| internal("a body lost a capability"))?;
        env.insert(cap_key(name), (value, unknown()));
    }
    if let Some(result) = &body.result {
        kind(result)?;
    }
    // Every body returns its value and whether it failed, the value being then the failure.
    let failed = lowerer.join();
    let catch = Catch {
        block: failed,
        outer: Scope::new(),
        base: 0,
        exit: None,
    };
    if body.items > 0 {
        let kinds = match &body.result {
            Some(Type::Base {
                base: Base::Tuple(components),
                ..
            }) if components.len() == body.items => components
                .iter()
                .map(|component| kind(&range::unrefined(component)))
                .collect::<Result<Vec<_>, _>>()?,
            _ => {
                return Err(internal(format!(
                    "a function marked for {} results has another result type",
                    body.items
                )));
            }
        };
        lowerer.returns = Some(Returns {
            shape: body.shape,
            kinds,
            slot,
            failed,
        });
        lowerer.tail = Tail::Return;
    }
    // ADR 0107 rule 7 (P2b of #3319): each tail of a raw result's body that is an atom
    // returns its raw value at once ([`Lowerer::lower_raw_return`]); any other tail reaches the
    // return below as a word, unboxed with its check.
    if body.raw_result.is_some() {
        lowerer.raw_failed = Some(failed);
        lowerer.tail = Tail::Raw;
    }
    match lowerer.expr(body.body, &mut env, &mut scope, &catch)? {
        Some(result) if body.items == 0 => match body.raw_result {
            None => {
                let ok = lowerer.builder.ins().iconst(types::I64, 0);
                lowerer.builder.ins().return_(&[result, ok]);
            }
            // ADR 0107 rule 7 items 1 and 4 (P2b of #3319): the raw result in its machine
            // type, after the tag 0, with a payload of 0 that is never read. A word that is
            // not the boxing of a raw value is unboxed with its check (rule 9): an integer of
            // 32 bits or fewer is a small integer of the range, never a handle, so nothing is
            // left to release. The word of an `I64` or a `U64` (#3320) or of an `F64` (#3336),
            // owned here, may be an object: it is released once its bits are read.
            Some(raw) => {
                let value = lowerer.unboxed_word(result, raw)?;
                lowerer.release_unboxed(result, raw);
                let narrow = lowerer.narrowed(value, raw);
                let zero = lowerer.builder.ins().iconst(types::I64, 0);
                lowerer.give_back(zero, Some(&[narrow]), zero)?;
            }
        },
        // The signature has changed already: a missed tail is a lowering bug, never a value
        // returned in the wrong shape.
        Some(_) => {
            return Err(internal(
                "a marked function's tail was not lowered as its results",
            ));
        }
        None => {}
    }
    // A failure returns status 1; a stop, which reaches here as [`STOPPED`] once every frame of
    // the body has released its words, returns status 2. A marked function returns them as its
    // tag and payload, its results 0 and never read (ADR 0107 rule 7 item 4).
    lowerer.builder.switch_to_block(failed);
    let failure = lowerer.param(failed)?;
    let stopped = lowerer.stopped(failure);
    let one = lowerer.builder.ins().iconst(types::I64, 1);
    let status = lowerer.builder.ins().iadd(one, stopped);
    lowerer.give_back(status, None, failure)?;
    lowerer.builder.switch_to_block(stop);
    let word = lowerer.builder.ins().iconst(types::I64, STOPPED);
    let two = lowerer.builder.ins().iconst(types::I64, 2);
    lowerer.give_back(two, None, word)?;
    lowerer.builder.seal_all_blocks();
    if let Some(hot) = lowerer.hot {
        check_point::sink(lowerer.builder.func, hot, &lowerer.points);
    }
    // ADR 0107 rule 4 (P2a of #3319, #3351): a raw value never crosses into a word position,
    // and a word never into a raw block parameter (#3353).
    if let Some((inst, value)) = raw_crossing(
        lowerer.builder.func,
        &lowerer.raw_values,
        &lowerer.raw_params,
        &lowerer.boxings,
        &lowerer.raw_calls,
        body.raw_result.is_some_and(RawTy::is_64_bits),
    ) {
        return Err(internal(format!(
            "the value {value} crosses between a raw and a word position at `{}`",
            lowerer.builder.func.dfg.display_inst(inst)
        )));
    }
    lowerer.builder.finalize(config);
    Ok(())
}

/// The first instruction of `func` that passes a value of `raw` where only words go, or a
/// word where only raw values go, with that value (ADR 0107 rule 4: a raw value is boxed at
/// every word position; P2a of #3319, #3351):
/// - a call's argument is raw exactly at the positions that `raw_calls` gives for the call,
///   the `I64`, `U64` and `F64` parameters of a raw entry (rule 7 item 1, #3320, #3336), and a
///   word elsewhere;
/// - a returned value is raw exactly when it is the result, after the tag, of a raw entry
///   whose result is an `I64`, a `U64` or an `F64` (`raw_result`, rule 7 items 1 and 4, #3320,
///   #3336);
/// - a branch's condition is a word;
/// - a block argument of a branch or a jump is raw exactly when the parameter it is passed to
///   is in `raw_params`, the raw items of a loop's state and the raw joins (rules 1 and 6,
///   #3353). Every parameter in `raw_params` is in `raw` too, so a raw parameter passed on
///   to a call, a return or a word parameter is found as any raw value is.
///
/// Raw values are read only by the instructions that compute on them, box them or test them;
/// the calls of `boxings`, which box an `I64` or a `U64` past the tagged range (#3320), are the
/// one exception. A raw value of 32 bits or fewer crosses a call or a return in its machine
/// type, another value, which the verifier of the code holds to its position. O(n log b) in
/// the instructions of `func` and the b boxings and raw calls.
fn raw_crossing(
    func: &Function,
    raw: &EntitySet<Value>,
    raw_params: &EntitySet<Value>,
    boxings: &BTreeSet<Inst>,
    raw_calls: &BTreeMap<Inst, BTreeSet<usize>>,
    raw_result: bool,
) -> Option<(Inst, Value)> {
    func.layout.blocks().find_map(|block| {
        func.layout.block_insts(block).find_map(|inst| {
            if boxings.contains(&inst) {
                return None;
            }
            let data = &func.dfg.insts[inst];
            let opcode = data.opcode();
            if opcode.is_branch() {
                if let Some(&value) = func.dfg.inst_args(inst).iter().find(|v| raw.contains(**v)) {
                    return Some((inst, value));
                }
                let pool = &func.dfg.value_lists;
                return data
                    .branch_destination(&func.dfg.jump_tables, &func.dfg.exception_tables)
                    .iter()
                    .find_map(|call| {
                        let params = func.dfg.block_params(call.block(pool));
                        call.args(pool).enumerate().find_map(|(index, arg)| {
                            let value = arg.as_value()?;
                            let to_raw = params
                                .get(index)
                                .is_some_and(|param| raw_params.contains(*param));
                            (raw.contains(value) != to_raw).then_some((inst, value))
                        })
                    });
            }
            if !(opcode.is_call() || opcode.is_return()) {
                return None;
            }
            let positions = raw_calls.get(&inst);
            func.dfg
                .inst_values(inst)
                .enumerate()
                .find(|(index, value)| {
                    let to_raw = if opcode.is_return() {
                        raw_result && *index == 1
                    } else {
                        positions.is_some_and(|positions| positions.contains(index))
                    };
                    raw.contains(*value) != to_raw
                })
                .map(|(_, value)| (inst, value))
        })
    })
}

impl<'p> Lowerer<'_, 'p, '_> {
    /// The owned word of `expr`, or `None` when its block ends without a value (an unreachable
    /// branch). `scope` holds the words to release at the end of each path, and a failure goes
    /// to `catch`.
    fn expr(
        &mut self,
        expr: &'p Expr,
        env: &mut Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Option<Value>, CodegenError> {
        let mut expr = expr;
        // Whether `expr` is the tail of a loop's body or of a marked function's (`Lowerer::tail`).
        let mut tail = std::mem::take(&mut self.tail);
        // The raw type of `expr`'s value, when an `if` or a `when` it ends in may join it raw
        // (#3353): kept through the continuations below, which give their body's value.
        let join_raw = self.join_raw.take();
        loop {
            // The tail of a marked function's body, `let t = (items) in t` with its arity (ADR
            // 0107 rule 6, #1497, R6b): the items are returned as multiple results, with no
            // tuple, as a loop's tail goes to its next iteration.
            if tail == Tail::Return
                && let Some(arity) = self.returns.as_ref().map(|returns| returns.kinds.len())
                && let Some(items) = tail_state(expr, arity)
            {
                self.lower_return(items, env, scope, catch)?;
                return Ok(None);
            }
            // The tail of a raw result's body, an atom (ADR 0107 rule 7, P2b of #3319): its raw
            // value is returned at once, as a marked function's items are.
            if tail == Tail::Raw
                && let Expr::Atom { atom, .. } = expr
            {
                self.lower_raw_return(atom, env, scope, catch)?;
                return Ok(None);
            }
            // The tail of a loop's body, `let t = (items) in t` with the loop's arity (ADR 0107
            // rule 6, #1497): the items go to the next iteration as a `skip` sends them, with no
            // tuple. Each item takes over the body's reference to its word, or is retained, and
            // the body's other words are released ([`Lowerer::pass_on`], #3378): the same net
            // references as the tuple's pushes, its unpacking and its release.
            if tail == Tail::Loop
                && let Some(state) = catch
                    .exit
                    .as_ref()
                    .and_then(|exit| tail_state(expr, exit.kinds.len()))
            {
                self.lower_exit(ExitTag::Next, state, env, scope, catch)?;
                return Ok(None);
            }
            // The tail of a branch of an `if` or a `when` whose values travel to its join, `let
            // t = (items) in t` with the join's arity (ADR 0107 rule 6, amendment of 2026-12-20
            // on joins, #3359): the items go to the join block as its parameters, with no
            // tuple, as a loop's tail goes to its next iteration.
            if let Tail::Join(join) = tail
                && let Some(arity) = self.joins.get(&join).map(|items| items.kinds.len())
                && let Some(items) = tail_state(expr, arity)
            {
                self.lower_join(join, items, env, scope)?;
                return Ok(None);
            }
            match expr {
                // `let (x, ...) = t in e` (`spec/17 §4`): the components are borrowed from the
                // tuple, which its own binding keeps alive until the end of the scope. At the
                // last use of a tuple the scope owns, which nothing else borrows from, the
                // components are taken over instead: each moves out of the tuple, or is
                // retained when something else holds the tuple, and is owned by the scope; then
                // the tuple is released, so a component the tuple held once is held once by its
                // binding and can move into an update in place (#3026, #2982, #3307).
                Expr::LetTuple {
                    names, value, body, ..
                } => {
                    let (tuple, _) = self.atom(value, env)?;
                    let unpacked = self.unpacking(value, env, scope, catch, body);
                    for (index, (name, ty)) in names.iter().enumerate() {
                        let ty = range::unrefined(ty);
                        let component_kind = kind(&ty)?;
                        // Taken over, a counted component moves out of the tuple when nothing
                        // else holds the tuple, so no retain is paid for it and the tuple's
                        // release then frees only its shell; else it is retained (#3307).
                        let component = if unpacked.is_some() && component_kind.counted() {
                            let at = i64::try_from(index).map_err(crate::internal)?;
                            let at = self.builder.ins().iconst(types::I64, at);
                            self.call("una_rt_take_field", &[tuple, at])?
                        } else {
                            self.field(tuple, index)?
                        };
                        if unpacked.is_some() {
                            scope.push((component, component_kind));
                        }
                        env.insert(name.clone(), (component, ty));
                    }
                    // The components are pushed after `position`, which therefore still names
                    // the tuple's entry.
                    if let Some(position) = unpacked {
                        let (owned, owned_kind) = scope.remove(position);
                        self.release(owned, owned_kind);
                    }
                    expr = body;
                }
                Expr::Loop { .. } => return self.lower_loop(expr, env, scope, catch),
                Expr::Together { .. } | Expr::TogetherFor { .. } | Expr::FirstOf { .. } => {
                    return self.together(expr, env, scope, catch);
                }
                Expr::Tasks { bound, body, span } => {
                    return self.tasks(bound.as_ref(), body, *span, env, scope, catch);
                }
                Expr::Start { task, rights, span } => {
                    // ADR 0123 rule 4.2: the runtime moves the rights that the captures reach,
                    // looking only when one of them can hold a right.
                    return self.start(task, !rights.is_empty(), *span, env, scope, catch);
                }
                Expr::Quiet { body, timing, .. } => {
                    return self.quiet(body, *timing, env, scope, catch);
                }
                // The value of a binder that no word use reads, an `I64` or a `U64` (#3320) or
                // an `F64` (#3336), through a raw join or alone: the raw value of the atom,
                // read before the words of the scope are released. It holds no reference, so
                // nothing is moved or retained for it.
                Expr::Atom { atom, .. }
                    if let Some(raw) = join_raw
                        && raw.is_64_bits() =>
                {
                    let value = self.raw_atom(atom, raw, env)?;
                    let value = self.bare(value, raw);
                    for &(owned, kind) in scope.iter().rev() {
                        self.release(owned, kind);
                    }
                    return Ok(Some(value));
                }
                Expr::Atom { atom, .. } => {
                    // A raw value of the type that a raw join takes (#3353) goes to the join
                    // raw ([`Lowerer::branch_in`]): no word use, so its word is not tested.
                    let joining = match (join_raw, atom) {
                        (Some(RawTy::Int(int)), Atom::Var(name)) => env
                            .get(name.as_str())
                            .map(|&(word, _)| word)
                            .filter(|word| self.raw.get(word).is_some_and(|raw| raw.int == int)),
                        _ => None,
                    };
                    let (value, kind) = match joining {
                        Some(word) => (word, Kind::Int),
                        None => self.atom(atom, env)?,
                    };
                    // A binding the scope owns moves out as the result; another word is
                    // retained, and the scope released (#30).
                    // An alias `let b = a` that does not move shares `a`'s word, with its own
                    // reference: one entry moves out, and any other is released.
                    let mut moved = matches!(atom, Atom::Var(_))
                        .then(|| scope.iter().rposition(|&(owned, _)| owned == value))
                        .flatten();
                    // ADR 0107 rule 1, "never retained, released" (#3353): the word of a raw
                    // value of 32 bits or fewer is a small integer, never a handle, which no
                    // scope owns. That of an `I64` or a `U64` may be a promoted `Int` that an
                    // enclosing scope owns, so it is retained as any word (#3320).
                    if moved.is_none() && !self.never_a_handle(value) {
                        self.retain(value, kind);
                    }
                    for (position, &(owned, kind)) in scope.iter().enumerate().rev() {
                        if moved == Some(position) {
                            moved = None;
                            continue;
                        }
                        self.release(owned, kind);
                    }
                    return Ok(Some(value));
                }
                Expr::Let {
                    name,
                    ty,
                    value,
                    body,
                    written,
                    ..
                } => {
                    // A written type is an obligation; another binding's refinements are not
                    // proven of every value (`range`).
                    let ty = &if *written {
                        ty.clone()
                    } else {
                        range::unrefined(ty)
                    };
                    // ADR 0107 rule 5a, step A: an `at` whose every use is unboxed reads its
                    // tag and payload with one call and no object. The tag stays in `env`, the
                    // scope owns the payload.
                    if self.unboxable.contains(name.as_str())
                        && let Bound::Rhs(Rhs::Call { function, args, .. }) = value.as_ref()
                        && function.module == PRELUDE_MODULE
                        && function.name == "at"
                        && let Some(payload_kind) = unboxed_kind(ty)
                    {
                        let (tag, payload) = self.at_unboxed(args, env)?;
                        self.unboxed.insert(tag, Unboxed { payload });
                        env.insert(name.clone(), (tag, ty.clone()));
                        scope.push((payload, payload_kind));
                        expr = body;
                        continue;
                    }
                    // ADR 0107 rule 6 (#1497): `let t = <loop> in let (names) = t in rest`, with
                    // `t` read nowhere else and no `on stop`, binds the loop's final state to
                    // `names` directly, each owned by the scope, as the tuple's unpacking at its
                    // last use would own it (#3026), and builds no tuple.
                    if let Bound::Expr(inner) = value.as_ref()
                        && let Some((names, rest)) = loop_value(name, inner, body, &self.reads)
                    {
                        let mut owned = self.handed_down(inner, body, env, scope, catch);
                        let nested = catch.nested(scope);
                        let finals = self.loop_items(inner, env, &mut owned, &nested)?;
                        for &(word, owned_kind) in owned.iter().rev() {
                            self.release(word, owned_kind);
                        }
                        if finals.values.len() != names.len() {
                            return Err(internal(format!(
                                "a loop of {} state items bound to {} names",
                                finals.values.len(),
                                names.len()
                            )));
                        }
                        for ((item, item_ty), &value) in names.iter().zip(&finals.values) {
                            let item_ty = range::unrefined(item_ty);
                            let item_kind = kind(&item_ty)?;
                            // An `I64`, a `U64` (#3320) or an `F64` (#3336) that left the loop
                            // raw is boxed here when a word use reads its name, else never.
                            let value = if self.wordless.contains(item) {
                                value
                            } else {
                                self.worded(value)?
                            };
                            // A raw item's canonical word is never counted (#3353); a wide
                            // word may be a handle, and is counted (#3320).
                            if !self.never_a_handle(value) {
                                scope.push((value, item_kind));
                            }
                            env.insert(item.clone(), (value, item_ty));
                        }
                        expr = rest;
                        continue;
                    }
                    // ADR 0107 rule 6 (#1497, R6b): `let t = f(edit ..) in let (names) = t in
                    // rest`, with `f` marked and `t` read only there, binds `f`'s results to
                    // `names` directly, each owned by the scope, as the tuple's unpacking at its
                    // last use would own it (#3026), and builds no tuple.
                    if let Bound::Rhs(rhs) = value.as_ref()
                        && let Some((names, rest)) =
                            call_value(name, rhs, body, &self.reads, |path| {
                                self.emitter.marked_items(path)
                            })
                    {
                        let items = self.call_items(rhs, env, scope, catch, body)?;
                        if items.len() != names.len() {
                            return Err(internal(format!(
                                "a call of {} results bound to {} names",
                                items.len(),
                                names.len()
                            )));
                        }
                        for ((item, item_ty), &value) in names.iter().zip(&items) {
                            let item_ty = range::unrefined(item_ty);
                            let item_kind = kind(&item_ty)?;
                            scope.push((value, item_kind));
                            env.insert(item.clone(), (value, item_ty));
                        }
                        expr = rest;
                        continue;
                    }
                    // ADR 0107 rule 6 (#1497, R6c): `let t = set(xs, i, v) in let (list, unit)
                    // = t in rest`, with `t` read only there, binds the new list and `unit`
                    // directly, the list owned by the scope as the tuple's unpacking at its last
                    // use would own it (#3026), and builds no tuple, in the runtime or here.
                    if let Bound::Rhs(rhs) = value.as_ref()
                        && let Some((names, rest)) = set_value(name, rhs, body, &self.reads)
                    {
                        let items = self.set_items(rhs, env, scope, catch, body)?;
                        for ((item, item_ty), &value) in names.iter().zip(&items) {
                            let item_ty = range::unrefined(item_ty);
                            let item_kind = kind(&item_ty)?;
                            scope.push((value, item_kind));
                            env.insert(item.clone(), (value, item_ty));
                        }
                        expr = rest;
                        continue;
                    }
                    // ADR 0107 rule 6, amendment of 2026-12-20 on joins (#3359): `let t = <if
                    // or when> in let (value, names...) = t in rest`, with `t` read only there,
                    // the join of elaboration (`spec/17 §4`), binds the values each branch
                    // carries to `value` and `names` directly, as block parameters, each owned
                    // by the scope, as the tuple's unpacking at its last use would own it
                    // (#3026), and builds no tuple.
                    if let Bound::Expr(inner) = value.as_ref()
                        && let Some((names, rest)) = join_value(name, ty, inner, body, &self.reads)
                    {
                        let mut owned = self.handed_down(inner, body, env, scope, catch);
                        let nested = catch.nested(scope);
                        let Some(items) =
                            self.join_items(inner, names, env, &mut owned, &nested)?
                        else {
                            return Ok(None);
                        };
                        for ((item, item_ty), &value) in names.iter().zip(&items) {
                            let item_ty = range::unrefined(item_ty);
                            let item_kind = kind(&item_ty)?;
                            // A raw `I64`, `U64` or `F64` holds no reference (#3320, #3336).
                            if !self.never_a_handle(value) {
                                scope.push((value, item_kind));
                            }
                            env.insert(item.clone(), (value, item_ty));
                        }
                        expr = rest;
                        continue;
                    }
                    let kind = kind(ty)?;
                    let bound = match value.as_ref() {
                        Bound::Rhs(rhs) => {
                            // #3320, #3336: a binder that no word use reads keeps its raw value
                            // alone.
                            self.wordless_next = self.wordless.contains(name);
                            let bound = self.rhs(rhs, ty, env, scope, catch, body);
                            self.wordless_next = false;
                            bound?
                        }
                        Bound::Expr(inner) => {
                            // A binding the nested expression uses for the last time moves into
                            // its scope, so a branch can update it in place (#30).
                            let mut owned = self.handed_down(inner, body, env, scope, catch);
                            let nested = catch.nested(scope);
                            // ADR 0107 rules 1 and 4 (#3353): an `if` or a `when` of a raw
                            // type joins its value raw.
                            self.join_raw = self.raw_item(name, ty);
                            match self.expr(inner, &mut env.clone(), &mut owned, &nested)? {
                                Some(value) => value,
                                None => return Ok(None),
                            }
                        }
                    };
                    env.insert(name.clone(), (bound, ty.clone()));
                    // ADR 0107 rule 1, "never retained, released" (P2a of #3319, #3351): the
                    // word made from a raw value of 32 bits or fewer is a small integer, never a
                    // handle, so no scope owns it and no failure path tests it for a release.
                    // That of an `I64` or a `U64` may be a promoted `Int` (#3320), owned here.
                    if !self.never_a_handle(bound) {
                        scope.push((bound, kind));
                    }
                    expr = body;
                }
                Expr::If {
                    cond,
                    then,
                    otherwise,
                } => {
                    let (condition, _) = self.atom(cond, env)?;
                    let then_block = self.builder.create_block();
                    let else_block = self.builder.create_block();
                    let join = self.join_of(join_raw);
                    self.builder
                        .ins()
                        .brif(condition, then_block, &[], else_block, &[]);
                    let mut reached = false;
                    for (block, branch) in [(then_block, then), (else_block, otherwise)] {
                        self.builder.switch_to_block(block);
                        self.tail = tail;
                        self.join_raw = join_raw;
                        reached |= self.branch(branch, env, scope, join, catch)?;
                    }
                    return self.joined(join, reached);
                }
                Expr::Case {
                    scrutinee,
                    arms,
                    otherwise,
                } => {
                    let ty = self.atom_type(scrutinee, env);
                    // An unboxed option is matched by its tag, checked first (rule 9 item 7),
                    // and its `Some` arm binds the payload, borrowed from the option.
                    let unboxed = self.unboxed_of(scrutinee, env);
                    let (value, tag) = match unboxed {
                        Some((tag, option)) => {
                            self.check_unboxed(tag, option.payload);
                            (None, tag)
                        }
                        None => {
                            let (value, _) = self.atom(scrutinee, env)?;
                            (Some(value), self.tag(value)?)
                        }
                    };
                    let join = self.join_of(join_raw);
                    let mut reached = false;
                    for arm in arms {
                        let arm_block = self.builder.create_block();
                        let next = self.builder.create_block();
                        let index = i64::try_from(arm.ctor.index).map_err(crate::internal)?;
                        let matches = self.builder.ins().icmp_imm_s(IntCC::Equal, tag, index);
                        self.builder.ins().brif(matches, arm_block, &[], next, &[]);
                        self.builder.switch_to_block(arm_block);
                        let mut inner = env.clone();
                        for (position, bind) in arm.binds.iter().enumerate() {
                            if let Some(name) = bind {
                                let field_ty =
                                    range::unrefined(&self.field_type(&ty, &arm.ctor, position)?);
                                kind(&field_ty)?;
                                let field = match (value, unboxed) {
                                    (Some(value), _) => self.field(value, position)?,
                                    (None, Some((_, option)))
                                        if arm.ctor.index == 0 && position == 0 =>
                                    {
                                        option.payload
                                    }
                                    _ => {
                                        return Err(internal(
                                            "an arm binds a field an unboxed option lacks",
                                        ));
                                    }
                                };
                                inner.insert(name.clone(), (field, field_ty));
                            }
                        }
                        self.tail = tail;
                        self.join_raw = join_raw;
                        reached |= self.branch_in(&arm.body, &mut inner, scope, join, catch)?;
                        self.builder.switch_to_block(next);
                    }
                    match otherwise {
                        Some(otherwise) => {
                            self.tail = tail;
                            self.join_raw = join_raw;
                            reached |= self.branch(otherwise, env, scope, join, catch)?;
                        }
                        // The checker proves the arms exhaustive.
                        None => {
                            self.builder.ins().trap(TRAP);
                        }
                    }
                    return self.joined(join, reached);
                }
                Expr::Unreachable { .. } => {
                    // The `exhaustive` obligation proves this branch is never taken.
                    self.builder.ins().trap(TRAP);
                    return Ok(None);
                }
                Expr::Fail { ctor, args, .. } => {
                    let failure = self.construct(ctor, args, env)?;
                    self.fail(failure, scope, catch);
                    return Ok(None);
                }
                // `skip` or `stop`: the state, owned, goes to the loop's block for it, and the
                // body's words are released (`spec/26 §3`).
                Expr::Exit { tag, state, .. } => {
                    self.lower_exit(*tag, state, env, scope, catch)?;
                    return Ok(None);
                }
                Expr::Handle {
                    body,
                    error,
                    handler,
                } => {
                    // The body's value is the clause's; its failure goes to the handler, which
                    // owns it.
                    let join = self.join();
                    let handling = self.join();
                    let inner = Catch {
                        block: handling,
                        outer: Scope::new(),
                        base: scope.len(),
                        exit: catch.exit.clone(),
                    };
                    let mut reached = self.branch(body, env, scope, join, &inner)?;
                    self.builder.switch_to_block(handling);
                    let failure = self.param(handling)?;
                    // A stop is no failure to handle: it goes on, out of this frame too.
                    self.pass_stop(failure, scope, catch);
                    let mut handler_env = env.clone();
                    handler_env.insert(error.clone(), (failure, unknown()));
                    let mut handler_scope = scope.clone();
                    handler_scope.push((failure, Kind::Any));
                    reached |=
                        self.branch_in(handler, &mut handler_env, &handler_scope, join, catch)?;
                    return self.joined(join, reached);
                }
                Expr::Attempt { body, .. } => {
                    return self.attempt(body, env, scope, catch).map(Some);
                }
                Expr::Within {
                    deadline,
                    body,
                    timeout,
                    wrap,
                    ..
                } => {
                    return self.within(
                        deadline,
                        body,
                        timeout,
                        wrap.as_deref(),
                        env,
                        scope,
                        catch,
                    );
                }
                Expr::With { cap, source, body } => {
                    let instance = match source {
                        // E-Rebind shares the instance.
                        Source::Rebind(other) => {
                            env.get(&cap_key(other))
                                .ok_or_else(|| internal(format!("no capability `@{other}`")))?
                                .0
                        }
                        Source::Handler {
                            handler,
                            args,
                            given,
                            ..
                        } => {
                            if *given {
                                return Err(unsupported("examples"));
                            }
                            let instance = self.install(handler, args, env)?;
                            scope.push((instance, Kind::Fn));
                            instance
                        }
                    };
                    env.insert(cap_key(cap), (instance, unknown()));
                    // Only `let` and `let (...)` carry the tail of a loop's body on; a
                    // function's tail goes on through `with` too, whose instance the scope
                    // releases with the rest (`TAIL_CONTINUES`).
                    if tail == Tail::Loop {
                        tail = Tail::None;
                    }
                    expr = body;
                }
            }
        }
    }

    /// `skip` (`ExitTag::Next`) or `stop` with `state`, the new values of the innermost loop's
    /// state, or the tail of its body, which is a `skip` with the body's tuple's items (ADR 0107
    /// rule 6, #1497): each item, owned, goes to the loop's block for the tag, moved out of the
    /// body's words or retained, and the body's other words are released (`spec/26 §3`,
    /// [`Lowerer::pass_on`], #3378). The state must have the loop's arity: a mismatch is a
    /// lowering bug, never truncated to the shorter of the two.
    fn lower_exit(
        &mut self,
        tag: ExitTag,
        state: &[Atom],
        env: &Env,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<(), CodegenError> {
        let exit = catch
            .exit
            .clone()
            .ok_or_else(|| internal("an exit outside a loop"))?;
        if state.len() != exit.kinds.len() || exit.raws.len() != exit.kinds.len() {
            return Err(internal(format!(
                "an exit carries {} state items to a loop of {}",
                state.len(),
                exit.kinds.len()
            )));
        }
        let mut values: Vec<cranelift_codegen::ir::BlockArg> = Vec::new();
        let mut words = Vec::new();
        for ((atom, &kind), &raw) in state.iter().zip(&exit.kinds).zip(&exit.raws) {
            let value = match raw {
                // ADR 0107 rule 6, "in its representation of rule 1" (#3353): a raw item
                // goes as its raw value, with no boxing, and nothing is retained for it. A
                // word is unboxed with its check before the scope, which may own it (#3320),
                // releases it.
                Some(raw) => self.raw_atom(atom, raw, env)?,
                None => {
                    let (value, _) = self.atom(atom, env)?;
                    words.push((value, kind));
                    value
                }
            };
            values.push(value.into());
        }
        let owned = scope.iter().skip(exit.base).rev();
        self.pass_on(&words, owned.chain(exit.outer.iter().rev()).copied());
        let block = match tag {
            ExitTag::Next => exit.next,
            ExitTag::Stop => exit.stop,
        };
        self.builder.ins().jump(block, &values);
        Ok(())
    }

    /// The tail of a marked function's body, its result tuple's `items` (ADR 0107 rule 6,
    /// #1497, R6b): each item, owned, is returned as one of the function's results, moved out
    /// of the body's words or retained, and the body's other words are released, as
    /// [`Lowerer::lower_exit`] does for a loop ([`Lowerer::pass_on`], #3378). Every retain
    /// comes before any release, so an item borrowed from a word of the scope (a `case` field, a
    /// record) outlives its release. The count must be the function's, and the catch its own: a
    /// mismatch is a lowering bug, never truncated.
    fn lower_return(
        &mut self,
        items: &[Atom],
        env: &Env,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<(), CodegenError> {
        let returns = self
            .returns
            .clone()
            .ok_or_else(|| internal("a return of results from an unmarked function"))?;
        if items.len() != returns.kinds.len() {
            return Err(internal(format!(
                "a tail returns {} results from a function of {}",
                items.len(),
                returns.kinds.len()
            )));
        }
        if catch.block != returns.failed || catch.exit.is_some() {
            return Err(internal("a function's tail lies under another catch"));
        }
        let mut values = Vec::with_capacity(items.len());
        let mut words = Vec::with_capacity(items.len());
        for (atom, &kind) in items.iter().zip(&returns.kinds) {
            let (value, _) = self.atom(atom, env)?;
            words.push((value, kind));
            values.push(value);
        }
        let owned = scope.iter().rev().chain(catch.outer.iter().rev());
        self.pass_on(&words, owned.copied());
        let zero = self.builder.ins().iconst(types::I64, 0);
        self.give_back(zero, Some(&values), zero)
    }

    /// The tail `atom` of the body of a raw entry whose result is raw (ADR 0107 rule 7 items 1
    /// and 4, P2b of #3319): its raw value, read with no boxing when the lowering holds it raw
    /// (a raw parameter, a raw call result, the result of a raw operation), a literal of the
    /// range, else the unboxing of its word with its check ([`Lowerer::unboxed_word`]), is
    /// returned narrowed to its machine type after the tag 0, and the body's words are
    /// released, as [`Lowerer::lower_return`] does. A raw value is an integer or a `Bool`, so
    /// nothing is retained for it; the word of an `I64` or a `U64` (#3320), which the scope may
    /// own, is read before its release. O(1) besides the releases.
    fn lower_raw_return(
        &mut self,
        atom: &Atom,
        env: &Env,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<(), CodegenError> {
        let (Some(raw), Some(failed)) = (self.raw_result, self.raw_failed) else {
            return Err(internal("a raw return from a function of no raw result"));
        };
        if catch.block != failed || catch.exit.is_some() {
            return Err(internal("a function's raw tail lies under another catch"));
        }
        let held = match raw {
            RawTy::Int(int) => self.raw_of(atom, env, int).map(|found| found.value),
            RawTy::F64 | RawTy::Bool => None,
        };
        let value = match (held, raw, atom) {
            (Some(value), _, _) => value,
            (None, RawTy::Int(_), Atom::Int(_)) | (None, RawTy::F64, Atom::F64(_)) => {
                self.raw_atom(atom, raw, env)?
            }
            (None, _, Atom::Var(name)) => {
                let (word, _) = *env
                    .get(name.as_str())
                    .ok_or_else(|| internal(format!("`{name}` is not bound")))?;
                self.unboxed_word(word, raw)?
            }
            (None, _, _) => {
                let (word, _) = self.atom(atom, env)?;
                self.unboxed_word(word, raw)?
            }
        };
        let narrow = self.narrowed(value, raw);
        for &(owned, kind) in scope.iter().rev() {
            self.release(owned, kind);
        }
        for &(owned, kind) in catch.outer.iter().rev() {
            self.release(owned, kind);
        }
        let zero = self.builder.ins().iconst(types::I64, 0);
        self.give_back(zero, Some(&[narrow]), zero)
    }

    /// Returns the tag `tag` with `items`, or with 0 for each result when they are `None`, and
    /// `payload`, in the shape of the function: `(payload, tag)` for a `Pair`, whose one item
    /// is never given here; `[tag, items.., payload]` in registers for a `Regs`; stored at the
    /// slot's offsets for a `Sret`, the payload only when there are no items (ADR 0107 rule 7
    /// item 4: a success's payload and a failure's results are never read).
    fn give_back(
        &mut self,
        tag: Value,
        items: Option<&[Value]>,
        payload: Value,
    ) -> Result<(), CodegenError> {
        let Some(returns) = self.returns.clone() else {
            // The raw entry of a function whose result is raw (ADR 0107 rule 7 items 1 and 4,
            // P2b of #3319): `[tag, result, payload]`, the result in its machine type, 0 and
            // never read on a failure or a stop.
            if let Some(raw) = self.raw_result {
                let result = match items {
                    Some(&[item]) => item,
                    Some(_) => return Err(internal("a raw result of more than one value")),
                    None => {
                        let zero = if raw == RawTy::F64 {
                            self.builder.ins().f64const(Ieee64::with_bits(0))
                        } else {
                            self.builder.ins().iconst(raw.machine(), 0)
                        };
                        // So that each return of the entry has a raw value there
                        // ([`raw_crossing`], #3320).
                        if raw.is_64_bits() {
                            self.raw_value(zero)
                        } else {
                            zero
                        }
                    }
                };
                self.builder.ins().return_(&[tag, result, payload]);
                return Ok(());
            }
            if items.is_some() {
                return Err(internal("results returned from an unmarked function"));
            }
            self.builder.ins().return_(&[payload, tag]);
            return Ok(());
        };
        let count = returns.kinds.len();
        match returns.shape {
            Shape::Regs => {
                let mut slots = Vec::with_capacity(count + 2);
                slots.push(tag);
                match items {
                    Some(items) => slots.extend_from_slice(items),
                    None => {
                        let zero = self.builder.ins().iconst(types::I64, 0);
                        slots.extend(std::iter::repeat_n(zero, count));
                    }
                }
                slots.push(payload);
                self.builder.ins().return_(&slots);
            }
            Shape::Sret => {
                let slot = returns
                    .slot
                    .ok_or_else(|| internal("a function returning through a slot lost it"))?;
                let flags = MemFlagsData::trusted();
                self.builder.ins().store(flags, tag, slot, abi::offset(0)?);
                match items {
                    Some(items) => {
                        for (index, &item) in items.iter().enumerate() {
                            self.builder
                                .ins()
                                .store(flags, item, slot, abi::offset(index + 1)?);
                        }
                    }
                    None => {
                        self.builder
                            .ins()
                            .store(flags, payload, slot, abi::offset(count + 1)?);
                    }
                }
                self.builder.ins().return_(&[]);
            }
            Shape::Pair => return Err(internal("a marked function of the two-word shape")),
        }
        Ok(())
    }

    /// `quiet e` (S-39, `spec/26 §6` rule 4): `e` between the runtime's count of the task's
    /// `quiet` expressions and its restoration, on every way out of `e`. A failure or a stop of
    /// the task leaves `e` through a catch of its own, which restores the count, then goes on to
    /// `catch`; `e`'s words are released on the way, as `catch` would. An `exit` of an
    /// enclosing loop, which crosses a `tasks` statement in `e`, leaves through blocks of their
    /// own, which restore the count and go on to the loop's: the exit has released its words
    /// already.
    fn quiet(
        &mut self,
        body: &'p Expr,
        timing: bool,
        env: &mut Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Option<Value>, CodegenError> {
        // A `quiet` that a timing floor alone marked keeps its operations' events (S-42).
        let hush = self.builder.ins().iconst(types::I64, i64::from(!timing));
        self.runtime("una_rt_quiet_enter", &[hush]);
        let leaving = self.join();
        let crossing = catch.exit.as_ref().map(|outer| {
            let next = self.builder.create_block();
            let stop = self.builder.create_block();
            self.item_params(next, &outer.raws);
            self.item_params(stop, &outer.raws);
            (outer.clone(), next, stop)
        });
        // The body's failures release what `catch` would release of `scope`, and the restoring
        // block then what it would release of the enclosing expressions.
        let inner = Catch {
            block: leaving,
            outer: Scope::new(),
            base: catch.base,
            exit: crossing.as_ref().map(|(outer, next, stop)| Exit {
                next: *next,
                stop: *stop,
                ..outer.clone()
            }),
        };
        let done = self.join();
        let reached = match self.expr(body, env, scope, &inner)? {
            Some(value) => {
                self.runtime("una_rt_quiet_leave", &[hush]);
                self.builder.ins().jump(done, &[value.into()]);
                true
            }
            None => false,
        };
        self.builder.switch_to_block(leaving);
        let failure = self.param(leaving)?;
        self.runtime("una_rt_quiet_leave", &[hush]);
        self.fail(failure, &Scope::new(), catch);
        if let Some((outer, next, stop)) = crossing {
            for (block, target) in [(next, outer.next), (stop, outer.stop)] {
                self.builder.switch_to_block(block);
                let state: Vec<Value> = self.builder.block_params(block).to_vec();
                self.runtime("una_rt_quiet_leave", &[hush]);
                let args: Vec<cranelift_codegen::ir::BlockArg> =
                    state.iter().map(|&value| value.into()).collect();
                self.builder.ins().jump(target, &args);
            }
        }
        self.joined(done, reached)
    }

    /// A join block with one parameter, the value of the construct.
    fn join(&mut self) -> Block {
        self.join_of(None)
    }

    /// A join block with one parameter, the value of an `if` or a `when`: with `raw`, the raw
    /// value of that type, which each branch passes with no boxing ([`Lowerer::branch_in`])
    /// and the construct's value is the canonical word of ([`Lowerer::joined`]): ADR 0107 rules
    /// 1 and 4, #3353. The parameter is never counted. O(log n) to record.
    fn join_of(&mut self, raw: Option<RawTy>) -> Block {
        let join = self.builder.create_block();
        match raw {
            Some(raw) => {
                self.item_param(join, Some(raw));
                self.raw_joins.insert(join, raw);
            }
            None => {
                self.builder.append_block_param(join, types::I64);
            }
        }
        join
    }

    /// The raw type that an item of type `ty` bound to `name`, of a loop's state or of a join,
    /// travels in: a fixed-width type, refined or not ([`raw_int`]), or `F64`, in trusted code only
    /// ([`Lowerer::trusted`]); `None` for a word (ADR 0107 rules 1 and 6, #3353). `Bool` is a
    /// word of 0 or 1 already, which is its raw value, and is never counted.
    ///
    /// An `I64` or a `U64` item (#3320), and an `F64` item (#3336), travels raw when no word use
    /// reads `name` ([`wordless_binders`]). With a word use it stays a word, which its maker
    /// boxed once: a raw item would be boxed at every iteration, also when the iteration keeps
    /// its value.
    fn raw_item(&self, name: &str, ty: &Type) -> Option<RawTy> {
        if self.trusted() {
            raw_ty(ty).filter(|raw| match raw {
                RawTy::Int(int) if raw_type(*int) => true,
                RawTy::Int(_) | RawTy::F64 => self.wordless.contains(name),
                RawTy::Bool => false,
            })
        } else {
            None
        }
    }

    /// The raw types of the items of a loop's `state` ([`Lowerer::raw_item`]), as many.
    fn raw_items(&self, state: &[(Name, Type)]) -> Vec<Option<RawTy>> {
        state
            .iter()
            .map(|(name, ty)| self.raw_item(name, ty))
            .collect()
    }

    /// The raw type of the value that a join of several values binds to `name` (ADR 0107 rule
    /// 6, amendment of 2026-12-20 on joins, #3359): that of an `I64` or a `U64` (#3320), or of an
    /// `F64` (#3336), that no word use reads, whose word may allocate; `None` for every other
    /// value, a word.
    fn raw_value_item(&self, name: &str, ty: &Type) -> Option<RawTy> {
        self.raw_item(name, ty).filter(|raw| raw.is_64_bits())
    }

    /// Appends to `block` the parameter of one item of type `raw` ([`Lowerer::raw_item`]): for
    /// a raw item, a raw value of the body, recorded in [`Lowerer::raw_params`] (#3353).
    fn item_param(&mut self, block: Block, raw: Option<RawTy>) -> Value {
        let ty = if raw == Some(RawTy::F64) {
            types::F64
        } else {
            types::I64
        };
        let param = self.builder.append_block_param(block, ty);
        if raw.is_some() {
            self.raw_value(param);
            self.raw_params.insert(param);
        }
        param
    }

    /// The value a loop passes into its first iteration for the item `atom` of kind `kind` and
    /// raw type `raw`, which the loop owns: for a word item, a binding at its last use before
    /// `rest` moves in, any other word is retained (#30); for a raw item, its raw value
    /// ([`Lowerer::raw_atom`]), with nothing moved or retained, since it holds no
    /// reference (ADR 0107 rule 6, #3353).
    #[allow(clippy::too_many_arguments)]
    fn initial_item(
        &mut self,
        atom: &Atom,
        kind: Kind,
        raw: Option<RawTy>,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> Result<Value, CodegenError> {
        if let Some(raw) = raw {
            return self.raw_atom(atom, raw, env);
        }
        let (value, _) = self.atom(atom, env)?;
        match self.moving(atom, env, scope, catch, rest) {
            Some(position) => {
                scope.remove(position);
            }
            None => self.retain(value, kind),
        }
        Ok(value)
    }

    /// Binds in `env` each item of a loop's `state` to its parameter in `params`
    /// ([`Lowerer::item_word`]), of the types `types` and the raw types `raws` (#3353).
    fn bind_items(
        &mut self,
        env: &mut Env,
        state: &[(Name, Type)],
        params: &[Value],
        types: &[Type],
        raws: &[Option<RawTy>],
    ) {
        for ((((name, _), &value), ty), &raw) in state.iter().zip(params).zip(types).zip(raws) {
            let word = self.item_word(value, raw);
            env.insert(name.clone(), (word, ty.clone()));
        }
    }

    /// The words of a loop's final state at its exit block `exit`, of the raw types `raws`
    /// ([`Lowerer::item_word`]): a word item's parameter, owned, and a raw item's canonical
    /// word, which nothing owns (#3353), or, for an `I64`, a `U64` or an `F64`, its raw value
    /// (#3320, #3336).
    fn item_words(&mut self, exit: Block, raws: &[Option<RawTy>]) -> Vec<Value> {
        let params = self.builder.block_params(exit).to_vec();
        params
            .into_iter()
            .zip(raws)
            .map(|(value, &raw)| self.item_word(value, raw))
            .collect()
    }

    /// The words of `values`, of kinds `kinds`, that a scope owns: all but the canonical words
    /// of raw values of 32 bits or fewer, which are never counted (ADR 0107 rule 1, #3353;
    /// [`Lowerer::never_a_handle`], #3320).
    fn owned_words(&self, values: &[Value], kinds: &[Kind]) -> Scope {
        values
            .iter()
            .zip(kinds)
            .filter(|(value, _)| !self.never_a_handle(**value))
            .map(|(&value, &kind)| (value, kind))
            .collect()
    }

    /// Appends to `block` one parameter per item of a loop's state, of the raw types `raws`.
    fn item_params(&mut self, block: Block, raws: &[Option<RawTy>]) {
        for &raw in raws {
            self.item_param(block, raw);
        }
    }

    /// The word a binding of an item holds, from `value`, the item's parameter: for a raw
    /// item, the canonical word of the raw value ([`Lowerer::boxed`]), which the mid-end removes
    /// when no word use reads it, so a raw use reads the raw value with no unboxing; for a
    /// word item, `value` itself (#3353). An `I64`, a `U64` (#3320) or an `F64` (#3336) travels
    /// raw only to a binder that no word use reads ([`Lowerer::raw_item`]), which holds the raw
    /// value itself.
    fn item_word(&mut self, value: Value, raw: Option<RawTy>) -> Value {
        match raw {
            Some(RawTy::Int(int)) if raw_type(int) => self.boxed(value, int),
            Some(raw) => self.bare(value, raw),
            None => value,
        }
    }

    /// The word of `value`, an item of a loop's final state: of a raw `I64` or `U64` with no
    /// word ([`Lowerer::bare`]), its canonical boxing, which the caller owns as any `Int` word
    /// (#3320), and of such an `F64`, a new boxed `F64` (#3336); any other value is its word.
    /// O(1), and one allocation, for an integer past the tagged range only.
    fn worded(&mut self, value: Value) -> Result<Value, CodegenError> {
        if !self.wordless_values.contains(value) {
            return Ok(value);
        }
        match self.raw.get(&value).copied() {
            Some(raw) => Ok(self.boxed(raw.value, raw.int)),
            None => self.boxed_float(value),
        }
    }

    /// The words of the items `values`, of kinds `kinds`, that a scope owns: the word items
    /// only, since a raw item is never counted (ADR 0107 rule 6, "raw items need nothing",
    /// #3353).
    fn owned_items(values: &[Value], kinds: &[Kind], raws: &[Option<RawTy>]) -> Scope {
        values
            .iter()
            .zip(kinds)
            .zip(raws)
            .filter(|(_, raw)| raw.is_none())
            .map(|((&value, &kind), _)| (value, kind))
            .collect()
    }

    /// Lowers `branch` in the current block, with its own copies of `env` and `scope`, and
    /// jumps to `join` with its value; whether it reaches `join`.
    fn branch(
        &mut self,
        branch: &'p Expr,
        env: &Env,
        scope: &Scope,
        join: Block,
        catch: &Catch,
    ) -> Result<bool, CodegenError> {
        self.branch_in(branch, &mut env.clone(), scope, join, catch)
    }

    fn branch_in(
        &mut self,
        branch: &'p Expr,
        env: &mut Env,
        scope: &Scope,
        join: Block,
        catch: &Catch,
    ) -> Result<bool, CodegenError> {
        match self.expr(branch, env, &mut scope.clone(), catch)? {
            Some(value) => {
                // A raw join takes the branch's raw value (#3353): the one the lowering holds
                // for the word, else the unboxing of the word with its check. That proves the
                // word of a type of 32 bits or fewer a small integer, with no reference to
                // release; the word of an `I64` or a `U64` (#3320) or of an `F64` (#3336),
                // which the branch owns when it ends in no atom, is released once its bits are
                // read.
                let value = match self.raw_joins.get(&join).copied() {
                    Some(raw) => {
                        let joined = self.unboxed_word(value, raw)?;
                        self.release_unboxed(value, raw);
                        joined
                    }
                    None => value,
                };
                self.builder.ins().jump(join, &[value.into()]);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Continues at `join`, whose parameter is the construct's value, when a branch reaches it:
    /// for a raw join, the canonical word of its raw value (#3353), or, for an `I64`, a `U64` or
    /// an `F64`, the raw value itself (#3320, #3336): neither has an owner.
    fn joined(&mut self, join: Block, reached: bool) -> Result<Option<Value>, CodegenError> {
        self.builder.switch_to_block(join);
        if !reached {
            // No branch returns: the join is never reached.
            self.builder.ins().trap(TRAP);
            return Ok(None);
        }
        let value = self.param(join)?;
        let raw = self.raw_joins.get(&join).copied();
        Ok(Some(self.item_word(value, raw)))
    }

    /// The values of the `if` or `when` `inner`, the tuple that elaboration binds and `names`
    /// unpacks (ADR 0107 rule 6, amendment of 2026-12-20 on joins, #3359): each branch passes
    /// them to one join block as its parameters, one per item, with no tuple, and the
    /// parameters are the values, each word with one reference that the caller's scope owns, and
    /// a value that no word use reads raw, with none (#3320, #3336); `None` when no branch
    /// reaches the join. Every branch's tail is the tuple `let t = (items) in t`,
    /// which jumps with the items ([`Lowerer::lower_join`]), or ends its path otherwise (a
    /// `fail`, an exit, `unreachable`); a branch that reaches the end of `inner` with a tuple
    /// object is a lowering bug (#3470). Linear in the size of `inner`, as the tuple's lowering.
    fn join_items(
        &mut self,
        inner: &'p Expr,
        names: &[(Name, Type)],
        env: &Env,
        owned: &mut Scope,
        catch: &Catch,
    ) -> Result<Option<Vec<Value>>, CodegenError> {
        let kinds = names
            .iter()
            .map(|(_, item_ty)| kind(&range::unrefined(item_ty)))
            .collect::<Result<Vec<_>, _>>()?;
        let raws: Vec<_> = names
            .iter()
            .map(|(name, ty)| self.raw_value_item(name, ty))
            .collect();
        let join = self.builder.create_block();
        self.item_params(join, &raws);
        self.joins.insert(
            join,
            JoinItems {
                kinds,
                raws: raws.clone(),
                reached: false,
            },
        );
        self.tail = Tail::Join(join);
        let tuple = self.expr(inner, &mut env.clone(), owned, catch)?;
        self.tail = Tail::None;
        if tuple.is_some() {
            // INVARIANT: elaboration ends every branch of a join with `let t = (value,
            // names...) in t` of the join's arity (`wrap_tail` of una-check's `types/elab.rs`,
            // `spec/17 §4`; a name it cannot find makes the program broken, never lowered), or
            // with a path that ends otherwise (`fail`, a `skip` or `stop` exit, `unreachable`),
            // and closes it with `let` and `let (...)` alone, through which `expr` carries
            // `Tail::Join` ([`TAIL_CONTINUES`]). So [`Lowerer::lower_join`] lowers every tail
            // that reaches the join, and no branch reaches the end of `inner` with a value
            // (#3470, the unit test
            // `a_join_branch_ending_in_a_tuple_object_is_an_internal_error_3470`).
            return Err(internal(
                "a branch of a join reaches its end with a tuple object, not its items",
            ));
        }
        let reached = self
            .joins
            .remove(&join)
            .ok_or_else(|| internal("a join block lost its items"))?
            .reached;
        self.builder.switch_to_block(join);
        if !reached {
            // No branch reaches the join: it is never reached.
            self.builder.ins().trap(TRAP);
            return Ok(None);
        }
        Ok(Some(self.item_words(join, &raws)))
    }

    /// The tail of a branch of an `if` or a `when` whose values travel to `join`, the tuple's
    /// `items` (ADR 0107 rule 6, amendment of 2026-12-20 on joins, #3359): each item, owned,
    /// goes to `join` as its parameter, retained as a tuple's field was, or as its raw value
    /// (#3320, [`Lowerer::raw_value_item`]), with no reference, and the branch's words
    /// are released, as the tail `t` of the tuple releases them, so the reference counts are
    /// the tuple's, less its allocation and its release. Every item is retained before any
    /// word is released, so an item borrowed from a word of the scope (a `case` field, a
    /// record) outlives its release. The count must be the join's: a mismatch is a lowering
    /// bug, never truncated. O(k) in the k items, besides the releases.
    fn lower_join(
        &mut self,
        join: Block,
        items: &[Atom],
        env: &Env,
        scope: &Scope,
    ) -> Result<(), CodegenError> {
        let (kinds, raws) = self
            .joins
            .get(&join)
            .map(|join_items| (join_items.kinds.clone(), join_items.raws.clone()))
            .ok_or_else(|| internal("a branch's tail reaches no join"))?;
        if items.len() != kinds.len() || raws.len() != kinds.len() {
            return Err(internal(format!(
                "a branch carries {} values to a join of {}",
                items.len(),
                kinds.len()
            )));
        }
        let mut values: Vec<cranelift_codegen::ir::BlockArg> = Vec::new();
        for ((atom, &item_kind), &raw) in items.iter().zip(&kinds).zip(&raws) {
            let value = match raw {
                Some(raw) => self.raw_atom(atom, raw, env)?,
                None => {
                    let (value, _) = self.atom(atom, env)?;
                    self.retain(value, item_kind);
                    value
                }
            };
            values.push(value.into());
        }
        for &(owned, owned_kind) in scope.iter().rev() {
            self.release(owned, owned_kind);
        }
        self.builder.ins().jump(join, &values);
        self.reach(join)
    }

    /// Records that a branch reaches the join block `join` ([`Lowerer::joins`]).
    fn reach(&mut self, join: Block) -> Result<(), CodegenError> {
        self.joins
            .get_mut(&join)
            .map(|join_items| join_items.reached = true)
            .ok_or_else(|| internal("a branch reaches a join block of no items"))
    }

    /// A `for ever` loop with its `on stop` (`spec/26 §5`): as [`Self::lower_until`], without
    /// a condition. `on stop` runs on the final state, its value the loop's; after a failure of
    /// the body it runs on a copy of the state from before the loop, which the loop keeps for
    /// it, and the failure then goes on to `catch` (ADR 0116 rule 10). Without `on stop`, the
    /// loop's value is the tuple of its final state.
    fn lower_ever(
        &mut self,
        expr: &'p Expr,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Option<Value>, CodegenError> {
        let Expr::Loop { on_stop, .. } = expr else {
            return Err(internal("a loop that is not one"));
        };
        let finals = self.lower_ever_items(expr, env, scope, catch)?;
        let tuple = match on_stop {
            Some(on_stop) => {
                for (value, kind) in self.owned_words(&finals.saved, &finals.kinds) {
                    self.release(value, kind);
                }
                match self.lower_on_stop(
                    on_stop,
                    env,
                    &finals.values,
                    &finals.kinds,
                    catch,
                    scope,
                )? {
                    Some(tuple) => tuple,
                    None => return Ok(None),
                }
            }
            None => self.state_tuple(&finals)?,
        };
        for &(owned, kind) in scope.iter().rev() {
            self.release(owned, kind);
        }
        Ok(Some(tuple))
    }

    /// A `for ever` loop up to its exit block, where its final state is, owned ([`Finals`]): the
    /// loop of [`Self::lower_ever`], whose `on stop` after a failure of the body it lowers too,
    /// but not the loop's value. The caller then releases `scope`.
    fn lower_ever_items(
        &mut self,
        expr: &'p Expr,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Finals, CodegenError> {
        // The runtime starts its threads before `main` (#1145).
        self.emitter.threads = true;
        let Expr::Loop {
            source,
            var,
            state,
            init,
            body,
            on_stop,
            span,
        } = expr
        else {
            return Err(internal("a loop that is not one"));
        };
        // `within d` (`spec/26 §7`): evaluated once, before the first iteration; the runtime
        // arms the deadline at each iteration and drops it when the loop ends.
        let within = match source.as_ref() {
            LoopSource::Ever { within } => within.as_ref(),
            _ => None,
        };
        if let Some((deadline, _)) = within {
            let (word, _) = self.atom(deadline, env)?;
            self.runtime("una_rt_deadline_enter", &[word]);
        }
        let types: Vec<Type> = state.iter().map(|(_, ty)| range::unrefined(ty)).collect();
        let kinds: Vec<Kind> = types.iter().map(kind).collect::<Result<_, _>>()?;
        // With `on stop`, which reads the state as words, before the loop and after it, an item
        // of 64 bits stays a word (#3320, #3336, [`Flows::walk`]).
        let raws: Vec<_> = self
            .raw_items(state)
            .into_iter()
            .map(|raw| raw.filter(|raw| !raw.is_64_bits() || on_stop.is_none()))
            .collect();
        let mut initial: Vec<cranelift_codegen::ir::BlockArg> = Vec::new();
        let mut saved: Vec<Value> = Vec::new();
        for ((atom, &kind), &raw) in init.iter().zip(&kinds).zip(&raws) {
            let item = self.initial_item(atom, kind, raw, env, scope, catch, body)?;
            // The copy that `on stop` runs on after a failure: for a raw item, the canonical
            // word of its raw value, which is never counted (#3353).
            if on_stop.is_some() {
                let value = match raw {
                    Some(_) => self.item_word(item, raw),
                    None => {
                        self.retain(item, kind);
                        item
                    }
                };
                saved.push(value);
            }
            initial.push(item.into());
        }
        let site = self.site(*span);
        let head = self.builder.create_block();
        let following = self.builder.create_block();
        let exit = self.builder.create_block();
        let failing = self.join();
        self.item_params(head, &raws);
        self.item_params(following, &raws);
        self.item_params(exit, &raws);
        // The iterations this instance of the loop has started, from 0 at each entry: the
        // budget of `--stop-after-iterations` is per loop instance (ADR 0116 rule 19, #1472).
        let count = self.builder.declare_var(types::I64);
        let none_started = self.builder.ins().iconst(types::I64, 0);
        self.builder.def_var(count, none_started);
        self.builder.ins().jump(head, &initial);

        // An iteration starts: a host stop, or the end of this instance's budget, ends the
        // loop there (ADR 0116 rules 14 and 19), then the deadline's budget, then the body,
        // which owns the state, with its exits.
        self.builder.switch_to_block(head);
        let current = self.builder.block_params(head).to_vec();
        let so_far = self.builder.use_var(count);
        let host_stop = self.call("una_rt_ever_start", &[so_far])?;
        let started = self.builder.create_block();
        let current_arguments: Vec<cranelift_codegen::ir::BlockArg> =
            current.iter().map(|&v| v.into()).collect();
        self.builder
            .ins()
            .brif(host_stop, exit, &current_arguments, started, &[]);
        self.builder.switch_to_block(started);
        let one_more = self.builder.ins().iadd_imm_s(so_far, 1);
        self.builder.def_var(count, one_more);
        if within.is_some() {
            self.runtime("una_rt_deadline_iteration", &[]);
        }
        let mut inner = env.clone();
        self.bind_items(&mut inner, state, &current, &types, &raws);
        let unit_value = self.builder.ins().iconst(types::I64, 0);
        inner.insert(var.0.clone(), (unit_value, range::unrefined(&var.1)));
        let exits = Exit {
            next: following,
            stop: exit,
            kinds: kinds.clone(),
            raws: raws.clone(),
            outer: Scope::new(),
            base: 0,
        };
        // A failure of the body leaves the body (ADR 0116 rule 14), then goes to `on stop`
        // first, when there is one.
        let nested = Catch {
            block: failing,
            outer: Scope::new(),
            base: 0,
            exit: Some(exits),
        };
        let mut owned = Self::owned_items(&current, &kinds, &raws);
        // The iteration's budget: a stop there leaves as a failure of the body would.
        self.iteration(site, &owned, &nested)?;
        self.tail = Tail::Loop;
        if let Some(tuple) = self.expr(body, &mut inner, &mut owned, &nested)? {
            self.unpack_state(tuple, &kinds, &raws, following)?;
        }

        // The next iteration, from the end of the body or a `skip`.
        self.builder.switch_to_block(following);
        let next: Vec<cranelift_codegen::ir::BlockArg> = self
            .builder
            .block_params(following)
            .iter()
            .map(|&v| v.into())
            .collect();
        self.builder.ins().jump(head, &next);

        // After a failure: out of the body, `on stop` on the saved state, then the failure goes
        // on.
        self.builder.switch_to_block(failing);
        let failure = self.param(failing)?;
        self.runtime("una_rt_ever_end", &[]);
        if within.is_some() {
            self.runtime("una_rt_deadline_leave", &[]);
        }
        match on_stop {
            Some(on_stop) => {
                // A stop of the task: a cancellation, as a `within` around the loop whose
                // deadline passed, ends the loop as after a failure, with `on stop` shielded
                // from it (ADR 0116 rule 15, ADR 0117 rule 5); an abort goes on at once, the
                // saved state released.
                let stopped = self.stopped(failure);
                let stopping = self.builder.create_block();
                let failing_on = self.builder.create_block();
                self.builder
                    .ins()
                    .brif(stopped, stopping, &[], failing_on, &[]);
                self.builder.switch_to_block(failing_on);
                let result = self.lower_on_stop(on_stop, env, &saved, &kinds, catch, scope)?;
                if let Some(result) = result {
                    self.release(result, Kind::Tuple);
                    self.fail(failure, scope, catch);
                }
                self.builder.switch_to_block(stopping);
                let polled = self.call("una_rt_poll", &[])?;
                let aborted = self.call("una_rt_stopped", &[])?;
                let cancelling = self.builder.ins().icmp_imm_s(IntCC::NotEqual, polled, 0);
                let healthy = self.builder.ins().icmp_imm_s(IntCC::Equal, aborted, 0);
                let run = self.builder.ins().band(cancelling, healthy);
                let run = self.flag(run);
                let running = self.builder.create_block();
                let skipping = self.builder.create_block();
                self.builder.ins().brif(run, running, &[], skipping, &[]);
                self.builder.switch_to_block(skipping);
                for (value, kind) in self.owned_words(&saved, &kinds) {
                    self.release(value, kind);
                }
                self.fail(failure, scope, catch);
                self.builder.switch_to_block(running);
                self.runtime("una_rt_operation_begin", &[]);
                // The shield ends on every way out of `on stop`: a failure out of it, an abort
                // today, ends it before going on to `catch` with the loop's scope.
                let unshield = self.join();
                let shielded = Catch {
                    block: unshield,
                    outer: Scope::new(),
                    base: 0,
                    exit: None,
                };
                let result =
                    self.lower_on_stop(on_stop, env, &saved, &kinds, &shielded, &Scope::new())?;
                if let Some(result) = result {
                    self.release(result, Kind::Tuple);
                    self.runtime("una_rt_operation_end", &[]);
                    self.fail(failure, scope, catch);
                }
                self.builder.switch_to_block(unshield);
                let out = self.param(unshield)?;
                self.runtime("una_rt_operation_end", &[]);
                self.fail(out, scope, catch);
            }
            None => self.fail(failure, scope, catch),
        }

        // The final state, out of the body, which goes through `on stop` when there is one.
        self.builder.switch_to_block(exit);
        let values = self.item_words(exit, &raws);
        if within.is_some() {
            self.runtime("una_rt_deadline_leave", &[]);
        }
        self.runtime("una_rt_ever_end", &[]);
        Ok(Finals {
            values,
            kinds,
            saved,
        })
    }

    /// The tuple of the final state `finals`, which takes over their references: the loop's
    /// value where it is needed whole (`spec/17 §4`). A tuple holds words, so an item that left
    /// the loop raw is boxed first ([`Lowerer::worded`], #3320).
    fn state_tuple(&mut self, finals: &Finals) -> Result<Value, CodegenError> {
        let words: Vec<Value> = finals
            .values
            .iter()
            .map(|&value| self.worded(value))
            .collect::<Result<_, _>>()?;
        self.tuple_of(&words, &finals.kinds)
    }

    /// The tuple of the owned words `values` of kinds `kinds`, which takes over their
    /// references: a push adds the tuple's own, then each word's is released.
    fn tuple_of(&mut self, values: &[Value], kinds: &[Kind]) -> Result<Value, CodegenError> {
        if values.len() != kinds.len() {
            return Err(internal(format!(
                "a tuple of {} words with {} kinds",
                values.len(),
                kinds.len()
            )));
        }
        let zero = self.builder.ins().iconst(types::I64, 0);
        let tuple = self.call("una_rt_data", &[zero])?;
        for (&value, &kind) in values.iter().zip(kinds) {
            // The canonical word of a raw item of 32 bits or fewer (#3353) is tested at this word
            // use, as [`Lowerer::atom`] tests one (rule 9), and holds no reference to give up.
            // That of an `I64` or a `U64` may be a promoted `Int`, owned as any word (#3320).
            let narrow = self
                .raw
                .get(&value)
                .copied()
                .filter(|raw| raw_type(raw.int));
            if let Some(raw) = narrow {
                let inside = self.small_in(value, raw.int.least(), raw.int.greatest());
                self.builder.ins().trapz(inside, TRAP);
            }
            self.runtime("una_rt_push", &[tuple, value]);
            if !self.never_a_handle(value) {
                self.release(value, kind);
            }
        }
        Ok(tuple)
    }

    /// The owned word of what a call `returned`, whose result has type `ty`: its value, or, for
    /// the items of a marked function, the tuple of them, where the result is used whole (ADR
    /// 0107 rule 6, #1497, R6b: a fallback site; the follow-up card #3379 lists them). A word
    /// of another kind than `ty` is an internal error: no code reads it as what it is not.
    fn returned_word(&mut self, returned: Returned, ty: &Type) -> Result<Value, CodegenError> {
        match returned {
            Returned::Word(value, returned) => {
                let bound = kind(ty)?;
                if !same_word(returned, bound) {
                    return Err(internal(format!(
                        "a call returns a word of kind {returned:?}, bound as {bound:?}"
                    )));
                }
                Ok(value)
            }
            Returned::Items(items) => {
                let kinds = tuple_kinds(ty, items.len())?;
                self.tuple_of(&items, &kinds)
            }
        }
    }

    /// The end of a loop's body whose tail was not lowered as a jump: `tuple`, owned, holds the
    /// new state, whose items, retained, go to `following`, and the tuple is released. A raw
    /// item (`raws`, #3353) goes as the unboxing of its field with its check, read before the
    /// tuple, which owns the field, is released, so nothing is retained for it.
    fn unpack_state(
        &mut self,
        tuple: Value,
        kinds: &[Kind],
        raws: &[Option<RawTy>],
        following: Block,
    ) -> Result<(), CodegenError> {
        if raws.len() != kinds.len() {
            return Err(internal("a loop's state has raw types of another arity"));
        }
        let mut next: Vec<cranelift_codegen::ir::BlockArg> = Vec::new();
        for (index, (&kind, &raw)) in kinds.iter().zip(raws).enumerate() {
            let value = self.field(tuple, index)?;
            let value = match raw {
                Some(raw) => self.unboxed_word(value, raw)?,
                None => {
                    self.retain(value, kind);
                    value
                }
            };
            next.push(value.into());
        }
        self.release(tuple, Kind::Tuple);
        self.builder.ins().jump(following, &next);
        Ok(())
    }

    /// The `on stop` block on the owned state `values`: its tuple, owned, or `None` when it
    /// never ends normally. A failure in it goes to `catch` with the words of `scope`.
    fn lower_on_stop(
        &mut self,
        on_stop: &'p una_core::OnStop,
        env: &Env,
        values: &[Value],
        kinds: &[Kind],
        catch: &Catch,
        scope: &Scope,
    ) -> Result<Option<Value>, CodegenError> {
        let mut inner = env.clone();
        for ((name, ty), &value) in on_stop.state.iter().zip(values) {
            inner.insert(name.clone(), (value, range::unrefined(ty)));
        }
        let mut owned = self.owned_words(values, kinds);
        let mut nested = catch.nested(scope);
        nested.exit = None;
        self.expr(&on_stop.body, &mut inner, &mut owned, &nested)
    }

    /// A `for until` loop (`spec/26 §4`): as [`Self::lower_loop`], without an item, and with
    /// its condition evaluated before each iteration, with the state it owns borrowed. Its value
    /// is the tuple of its final state.
    fn lower_until(
        &mut self,
        expr: &'p Expr,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Option<Value>, CodegenError> {
        let finals = self.lower_until_items(expr, env, scope, catch)?;
        let tuple = self.state_tuple(&finals)?;
        for &(owned, kind) in scope.iter().rev() {
            self.release(owned, kind);
        }
        Ok(Some(tuple))
    }

    /// A `for until` loop up to its exit block, where its final state is, owned ([`Finals`]).
    /// The caller then releases `scope`.
    fn lower_until_items(
        &mut self,
        expr: &'p Expr,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Finals, CodegenError> {
        let Expr::Loop {
            source,
            var,
            state,
            init,
            body,
            span,
            ..
        } = expr
        else {
            return Err(internal("a loop that is not one"));
        };
        let LoopSource::Until { cond, .. } = source.as_ref() else {
            return Err(internal("an `until` loop without its condition"));
        };
        let types: Vec<Type> = state.iter().map(|(_, ty)| range::unrefined(ty)).collect();
        let kinds: Vec<Kind> = types.iter().map(kind).collect::<Result<_, _>>()?;
        // The loop owns its initial state: a binding at its last use moves in, any other word
        // is retained (#30).
        let raws = self.raw_items(state);
        let mut initial: Vec<cranelift_codegen::ir::BlockArg> = Vec::new();
        for ((atom, &kind), &raw) in init.iter().zip(&kinds).zip(&raws) {
            let item = self.initial_item(atom, kind, raw, env, scope, catch, body)?;
            initial.push(item.into());
        }
        let site = self.site(*span);
        let head = self.builder.create_block();
        let iteration = self.builder.create_block();
        let following = self.builder.create_block();
        let exit = self.builder.create_block();
        self.item_params(head, &raws);
        self.item_params(following, &raws);
        self.item_params(exit, &raws);
        self.builder.ins().jump(head, &initial);

        // The head: the condition, with the state borrowed; a failure releases the state.
        self.builder.switch_to_block(head);
        let current = self.builder.block_params(head).to_vec();
        let mut inner = env.clone();
        self.bind_items(&mut inner, state, &current, &types, &raws);
        let owned_state = Self::owned_items(&current, &kinds, &raws);
        let mut guarded = catch.nested(scope);
        guarded.outer.extend(owned_state.iter().copied());
        guarded.exit = None;
        let mut cond_env = inner.clone();
        let holds = self.expr(cond, &mut cond_env, &mut Scope::new(), &guarded)?;
        let state_arguments: Vec<cranelift_codegen::ir::BlockArg> =
            current.iter().map(|&v| v.into()).collect();
        if let Some(holds) = holds {
            self.builder
                .ins()
                .brif(holds, exit, &state_arguments, iteration, &[]);
        }

        // An iteration: its budget, then the body, which owns the state, with its exits. A stop
        // at the budget leaves as a failure of the body would, the state released.
        self.builder.switch_to_block(iteration);
        let unit_value = self.builder.ins().iconst(types::I64, 0);
        inner.insert(var.0.clone(), (unit_value, range::unrefined(&var.1)));
        let mut nested = catch.nested(scope);
        nested.exit = Some(Exit {
            next: following,
            stop: exit,
            kinds: kinds.clone(),
            raws: raws.clone(),
            outer: Scope::new(),
            base: 0,
        });
        let mut owned = owned_state;
        self.iteration(site, &owned, &nested)?;
        self.tail = Tail::Loop;
        if let Some(tuple) = self.expr(body, &mut inner, &mut owned, &nested)? {
            self.unpack_state(tuple, &kinds, &raws, following)?;
        }

        // The next iteration, from the end of the body or a `skip`.
        self.builder.switch_to_block(following);
        let next: Vec<cranelift_codegen::ir::BlockArg> = self
            .builder
            .block_params(following)
            .iter()
            .map(|&v| v.into())
            .collect();
        self.builder.ins().jump(head, &next);

        // The final state, which the exit owns.
        self.builder.switch_to_block(exit);
        let values = self.item_words(exit, &raws);
        Ok(Finals {
            values,
            kinds,
            saved: Vec::new(),
        })
    }

    /// A `for` loop (`spec/17 §4`): the loop owns the current values of its state, passes them
    /// to each iteration with the item, and takes the new values at the end of the body (ADR
    /// 0107 rule 6, #1497), or from the tuple the body returns when its tail is not lowered as
    /// a jump. Iterations are not calls, so each checks the memory budget at the loop instead
    /// (ADR 0061 rule 2). The loop's value, the tuple of the final state, is the value of the
    /// expression whose scope is `scope`, which the loop releases at its end.
    fn lower_loop(
        &mut self,
        expr: &'p Expr,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Option<Value>, CodegenError> {
        let Expr::Loop { source, .. } = expr else {
            return Err(internal("a loop that is not one"));
        };
        // `for until` and `for ever` take their initial state themselves: taking it here too
        // would retain each word once more, and leak it (#1198).
        match source.as_ref() {
            LoopSource::Until { .. } => return self.lower_until(expr, env, scope, catch),
            LoopSource::Ever { .. } => return self.lower_ever(expr, env, scope, catch),
            LoopSource::List(_) | LoopSource::Range { .. } => {}
        }
        let finals = self.lower_for_items(expr, env, scope, catch)?;
        let tuple = self.state_tuple(&finals)?;
        for &(owned, kind) in scope.iter().rev() {
            self.release(owned, kind);
        }
        Ok(Some(tuple))
    }

    /// The final state of the loop `expr` without `on stop`, owned, at its exit block, with no
    /// tuple (ADR 0107 rule 6, #1497): what [`Self::lower_loop`] builds its value from. The
    /// caller then releases `scope`. A loop with `on stop` is an internal error here: its value
    /// is the value of its `on stop` ([`Self::lower_ever`]).
    fn loop_items(
        &mut self,
        expr: &'p Expr,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Finals, CodegenError> {
        let Expr::Loop {
            source, on_stop, ..
        } = expr
        else {
            return Err(internal("a loop that is not one"));
        };
        if on_stop.is_some() {
            return Err(internal("the items of a loop with `on stop`"));
        }
        match source.as_ref() {
            LoopSource::Until { .. } => self.lower_until_items(expr, env, scope, catch),
            LoopSource::Ever { .. } => self.lower_ever_items(expr, env, scope, catch),
            LoopSource::List(_) | LoopSource::Range { .. } => {
                self.lower_for_items(expr, env, scope, catch)
            }
        }
    }

    /// A `for` loop over a list or a range up to its exit block, where its final state is,
    /// owned ([`Finals`]). The caller then releases `scope`.
    fn lower_for_items(
        &mut self,
        expr: &'p Expr,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Finals, CodegenError> {
        let Expr::Loop {
            source,
            var,
            state,
            init,
            body,
            span,
            ..
        } = expr
        else {
            return Err(internal("a loop that is not one"));
        };
        let types: Vec<Type> = state.iter().map(|(_, ty)| range::unrefined(ty)).collect();
        let kinds: Vec<Kind> = types.iter().map(kind).collect::<Result<_, _>>()?;
        // The loop owns its initial state: a binding at its last use moves in, any other word
        // is retained (#30).
        let raws = self.raw_items(state);
        let mut initial = Vec::new();
        for ((atom, &kind), &raw) in init.iter().zip(&kinds).zip(&raws) {
            initial.push(self.initial_item(atom, kind, raw, env, scope, catch, body)?);
        }
        let site = self.site(*span);
        // What the loop visits: the items of a list, by index, or the integers of a range, by
        // an owned cursor from the low bound up to the high bound, which the loop also owns:
        // the source is evaluated once, and the body may update the binding that names it
        // (`spec/17 §4`, #182).
        let (list, bound, start) = match source.as_ref() {
            LoopSource::List(list) => {
                let (list, _) = self.atom(list, env)?;
                let count = self.call("una_rt_count", &[list])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                (Some(list), count, zero)
            }
            LoopSource::Range { low, high, .. } => {
                let (low, _) = self.atom(low, env)?;
                let (high, _) = self.atom(high, env)?;
                self.retain(low, Kind::Int);
                self.retain(high, Kind::Int);
                (None, high, low)
            }
            LoopSource::Until { .. } | LoopSource::Ever { .. } => {
                return Err(internal("a `for until` or `for ever` lowered as a `for`"));
            }
        };
        let inclusive = matches!(
            source.as_ref(),
            LoopSource::Range {
                inclusive: true,
                ..
            }
        );
        let head = self.builder.create_block();
        let iteration = self.builder.create_block();
        let leave = self.builder.create_block();
        let exit = self.builder.create_block();
        self.builder.append_block_param(head, types::I64);
        self.item_params(head, &raws);
        self.item_params(exit, &raws);
        let mut arguments: Vec<cranelift_codegen::ir::BlockArg> = vec![start.into()];
        arguments.extend(
            initial
                .iter()
                .map(|&v| cranelift_codegen::ir::BlockArg::from(v)),
        );
        self.builder.ins().jump(head, &arguments);

        self.builder.switch_to_block(head);
        let params = self.builder.block_params(head).to_vec();
        let (Some(&cursor), current) = (params.first(), params.get(1..).unwrap_or(&[])) else {
            return Err(internal("a loop lost its cursor"));
        };
        let current = current.to_vec();
        let more = match list {
            Some(_) => {
                let flag = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThan, cursor, bound);
                self.flag(flag)
            }
            None => {
                let cc = if inclusive {
                    IntCC::SignedLessThanOrEqual
                } else {
                    IntCC::SignedLessThan
                };
                self.compare_ints(cc, cursor, bound)?
            }
        };
        self.builder.ins().brif(more, iteration, &[], leave, &[]);

        // The loop ends: a range's cursor is released, and the state goes to the exit.
        self.builder.switch_to_block(leave);
        if list.is_none() {
            self.release(cursor, Kind::Int);
        }
        let state_arguments: Vec<cranelift_codegen::ir::BlockArg> =
            current.iter().map(|&v| v.into()).collect();
        self.builder.ins().jump(exit, &state_arguments);

        self.builder.switch_to_block(iteration);
        let item = match list {
            Some(list) => self.call("una_rt_field", &[list, cursor])?,
            None => cursor,
        };
        let mut inner = env.clone();
        inner.insert(var.0.clone(), (item, range::unrefined(&var.1)));
        self.bind_items(&mut inner, state, &current, &types, &raws);
        // The iteration owns the current state, which its body releases at its end or moves to
        // its last use, so `acc = acc.append(item: x)` updates the list in place (#30). A
        // failure in the body releases the state with the body's scope, and the cursor; a
        // `skip` or a `stop` releases the body's scope only (`spec/26 §3`).
        let following = self.builder.create_block();
        let stopping = self.builder.create_block();
        self.item_params(following, &raws);
        self.item_params(stopping, &raws);
        let mut nested = catch.nested(scope);
        if list.is_none() {
            nested.outer.push((bound, Kind::Int));
            nested.outer.push((cursor, Kind::Int));
        }
        nested.exit = Some(Exit {
            next: following,
            stop: stopping,
            kinds: kinds.clone(),
            raws: raws.clone(),
            outer: Scope::new(),
            base: 0,
        });
        let mut owned = Self::owned_items(&current, &kinds, &raws);
        // The iteration's budget: a stop there leaves as a failure of the body would, the state
        // and a range's cursor released.
        self.iteration(site, &owned, &nested)?;
        self.tail = Tail::Loop;
        if let Some(tuple) = self.expr(body, &mut inner, &mut owned, &nested)? {
            self.unpack_state(tuple, &kinds, &raws, following)?;
        }

        // `stop`: a range's cursor is released, and the state goes to the exit.
        self.builder.switch_to_block(stopping);
        let stopped: Vec<cranelift_codegen::ir::BlockArg> = self
            .builder
            .block_params(stopping)
            .iter()
            .map(|&v| v.into())
            .collect();
        if list.is_none() {
            self.release(cursor, Kind::Int);
        }
        self.builder.ins().jump(exit, &stopped);

        // The next iteration, from the end of the body or a `skip`.
        self.builder.switch_to_block(following);
        {
            let next = self.builder.block_params(following).to_vec();
            let mut next_arguments: Vec<cranelift_codegen::ir::BlockArg> =
                next.iter().map(|&v| v.into()).collect();
            match list {
                Some(_) => {
                    let step = self.builder.ins().iadd_imm_s(cursor, 1);
                    next_arguments.insert(0, step.into());
                    self.builder.ins().jump(head, &next_arguments);
                }
                None => {
                    // The successor of the upper bound is never computed, so a range up to the
                    // greatest value of a type stops there, as the interpreter does.
                    let last = self.compare_ints(IntCC::Equal, cursor, bound)?;
                    let stop = self.builder.create_block();
                    let step = self.builder.create_block();
                    self.builder.ins().brif(last, stop, &[], step, &[]);
                    self.builder.switch_to_block(stop);
                    self.release(cursor, Kind::Int);
                    let final_arguments: Vec<cranelift_codegen::ir::BlockArg> =
                        next.iter().map(|&v| v.into()).collect();
                    self.builder.ins().jump(exit, &final_arguments);
                    self.builder.switch_to_block(step);
                    let one = self.builder.ins().iconst(types::I64, (1 << 1) | 1);
                    let successor = self.arithmetic(Prim::Add, cursor, one)?;
                    self.release(cursor, Kind::Int);
                    next_arguments.insert(0, successor.into());
                    self.builder.ins().jump(head, &next_arguments);
                }
            }
        }

        // The final state, which the exit owns.
        self.builder.switch_to_block(exit);
        if list.is_none() {
            self.release(bound, Kind::Int);
        }
        let values = self.item_words(exit, &raws);
        Ok(Finals {
            values,
            kinds,
            saved: Vec::new(),
        })
    }

    /// The position in `scope` of the binding `atom` names, when this is its last use, before
    /// `rest`, and its value can move: the scope owns it since `catch` was installed, and no
    /// other word borrows from it (#30).
    fn moving(
        &self,
        atom: &Atom,
        env: &Env,
        scope: &Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> Option<usize> {
        let Atom::Var(name) = atom else {
            return None;
        };
        if self.pinned.contains_key(name) {
            return None;
        }
        let (value, _) = env.get(name.as_str())?;
        let position = scope
            .iter()
            .enumerate()
            .skip(catch.base)
            .find(|(_, (owned, _))| owned == value)
            .map(|(position, _)| position)?;
        let mut later = BTreeSet::new();
        vars(rest, &mut later);
        self.unheld(*value, env, &later, &[]).then_some(position)
    }

    /// Whether `let x = r.f`, with `r` the record `atom` names and `index` the position of `f`,
    /// may take the field out of the record before `rest` (#3065): the scope owns the record's
    /// word since `catch` was installed, so a failure releases it and nothing after the failure
    /// reads it, and every binding of that word, the one in use and its aliases, is not pinned
    /// (no `when` arm, `let (...)` or loop borrows from it) and reads neither the record whole
    /// nor its field `f` in `rest`. Other fields of it may still be read. At run time the field
    /// moves only when nothing else holds the record (`una_rt_take_field`), and is retained
    /// otherwise.
    fn takes_field(
        &self,
        atom: &Atom,
        index: usize,
        env: &Env,
        scope: &Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> bool {
        let Atom::Var(name) = atom else {
            return false;
        };
        let Some((value, _)) = env.get(name.as_str()) else {
            return false;
        };
        if !scope
            .iter()
            .skip(catch.base)
            .any(|(owned, _)| owned == value)
        {
            return false;
        }
        let mut reads = FieldReads::default();
        field_reads(rest, &mut reads);
        self.holders(*value, env)
            .all(|name| !self.pinned.contains_key(name) && !reads.reads_field(name, index))
    }

    /// The position in `scope` of the tuple `atom` names, when `let (...) = atom in rest` can
    /// take its components over (#3026): this is the tuple's last use before `rest`, the scope
    /// owns it since `catch` was installed, this `let (...)` is the only expression of the body
    /// that borrows from it, and no other binding of its word is read later or borrowed from.
    /// `moving`'s test, but for the pin that this very `let (...)` puts on the tuple: on this
    /// path it borrows nothing, so no borrowed word outlives the tuple's release.
    fn unpacking(
        &self,
        atom: &Atom,
        env: &Env,
        scope: &Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> Option<usize> {
        let Atom::Var(name) = atom else {
            return None;
        };
        if self.pinned.get(name.as_str()).copied() != Some(1) {
            return None;
        }
        let (value, _) = env.get(name.as_str())?;
        let position = scope
            .iter()
            .enumerate()
            .skip(catch.base)
            .find(|(_, (owned, _))| owned == value)
            .map(|(position, _)| position)?;
        let mut later = BTreeSet::new();
        vars(rest, &mut later);
        self.holders(*value, env)
            .all(|other| {
                !later.contains(other) && (other == name || !self.pinned.contains_key(other))
            })
            .then_some(position)
    }

    /// The names of `env` that hold `word`: those bound to it, and each unboxed option whose
    /// payload it is (ADR 0107 amendment of 2026-12-20, step A). A `Some(x)` arm binds `x` to
    /// the payload itself, which the option's entry in the scope owns, so the option holds it
    /// as long as it is read. O(|env|).
    fn holders<'a>(&'a self, word: Value, env: &'a Env) -> impl Iterator<Item = &'a String> {
        env.iter()
            .filter(move |(_, (value, _))| {
                *value == word
                    || self
                        .unboxed
                        .get(value)
                        .is_some_and(|option| option.payload == word)
            })
            .map(|(name, _)| name)
    }

    /// Whether no binding holds `word` after this point: every name bound to it, the one in
    /// use and its aliases, is dead in `later`, not pinned, and not named by `args` (#181). A
    /// `let` of another binding at its last use shares the word, so a dead name and a live
    /// alias can hold the same word, and an unboxed option holds its payload
    /// ([`Lowerer::holders`]).
    fn unheld(&self, word: Value, env: &Env, later: &BTreeSet<String>, args: &[Atom]) -> bool {
        self.holders(word, env).all(|name| {
            !later.contains(name)
                && !self.pinned.contains_key(name)
                && !args
                    .iter()
                    .any(|arg| matches!(arg, Atom::Var(n) if n == name))
        })
    }

    /// The entries of `scope` that `inner`, a nested expression, uses for the last time before
    /// `rest`, removed from `scope`: the nested expression's scope starts with them (#30).
    fn handed_down(
        &self,
        inner: &Expr,
        rest: &Expr,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Scope {
        let mut used = BTreeSet::new();
        vars(inner, &mut used);
        let mut later = BTreeSet::new();
        vars(rest, &mut later);
        let mut handed = Scope::new();
        let mut position = scope.len();
        while position > catch.base {
            position -= 1;
            let Some(&(owned, kind)) = scope.get(position) else {
                break;
            };
            // Every binding of the word: an alias that did not move shares it, and an unboxed
            // option holds its payload.
            let moves = self.holders(owned, env).any(|name| used.contains(name))
                && self.unheld(owned, env, &later, &[]);
            if moves {
                scope.remove(position);
                handed.push((owned, kind));
            }
        }
        handed
    }

    /// A binding of type `ty` that dies before `rest`, which `args` does not name, and whose
    /// value can move: its object and its position in `scope`.
    fn reusable(
        &self,
        ty: &Type,
        args: &[Atom],
        env: &Env,
        scope: &Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> Option<(Value, usize)> {
        let Type::Base {
            base: Base::Named { module, name, .. },
            ..
        } = ty
        else {
            return None;
        };
        let mut later = BTreeSet::new();
        vars(rest, &mut later);
        scope
            .iter()
            .enumerate()
            .skip(catch.base)
            .rev()
            .find_map(|(position, &(owned, _))| {
                let (_, (_, binding_ty)) = env.iter().find(|(_, (value, _))| *value == owned)?;
                let same_kind = matches!(
                    binding_ty,
                    Type::Base { base: Base::Named { module: m, name: n, .. }, .. }
                        if m == module && n == name
                );
                (same_kind && self.unheld(owned, env, &later, args)).then_some((owned, position))
            })
    }

    /// A new closure of the lambda `params` to `body`, which captures the values of `env` that
    /// `body` uses and every capability in scope (`spec/11 §4`).
    fn closure(
        &mut self,
        params: &'p [(Name, Type)],
        body: &'p Expr,
        env: &Env,
    ) -> Result<Value, CodegenError> {
        Ok(self.counted_closure(params, body, env)?.0)
    }

    /// [`Lowerer::closure`], and how many values it captures, which come before the instances of
    /// its capabilities in its environment.
    fn counted_closure(
        &mut self,
        params: &'p [(Name, Type)],
        body: &'p Expr,
        env: &Env,
    ) -> Result<(Value, usize), CodegenError> {
        let mut names = BTreeSet::new();
        vars(body, &mut names);
        // The type descriptors in scope too: the lambda's body may compare values of a type
        // parameter, or call a constrained function with one (`spec/20 §7`).
        names.extend(env.keys().filter(|key| key.starts_with('$')).cloned());
        let captures: Vec<(Name, Type)> = names
            .into_iter()
            .filter(|name| !name.starts_with('@'))
            .filter(|name| !params.iter().any(|(p, _)| p == name))
            .filter_map(|name| {
                let ty = env.get(&name)?.1.clone();
                Some((name, ty))
            })
            .collect();
        // A lambda keeps the capabilities in scope where it is made (E-Lam, `spec/11 §4`).
        let caps: Vec<Name> = env
            .keys()
            .filter_map(|key| key.strip_prefix('@'))
            .map(str::to_owned)
            .collect();
        // Rule 3a: a closure's environment is a uniform position, which takes no unboxed
        // option in step A.
        if let Some((name, _)) = captures.iter().find(|(name, _)| {
            env.get(name)
                .is_some_and(|(value, _)| self.unboxed.contains_key(value))
        }) {
            return Err(internal(format!(
                "the unboxed option `{name}` is captured as a word"
            )));
        }
        let count = captures.len();
        // A closure's environment is a word position (ADR 0107 rule 4): each captured value is
        // read through `atom`, so the word of a raw value is tested as at every other word use
        // (rule 9, #3340). A type descriptor `$T` and a capability's instance are no integer,
        // and are read as they are.
        let mut values: Vec<Value> = Vec::with_capacity(count + caps.len());
        for (name, _) in &captures {
            if name.starts_with('$') {
                values.extend(env.get(name).map(|(value, _)| *value));
            } else {
                values.push(self.atom(&Atom::Var(name.clone()), env)?.0);
            }
        }
        values.extend(
            caps.iter()
                .filter_map(|name| env.get(&cap_key(name)).map(|(value, _)| *value)),
        );
        let id = self
            .emitter
            .lambda(params, body, captures, caps, (self.exact, self.word_only))?;
        let address = abi::address_of(&mut self.emitter.module, &mut self.builder, id)?;
        // The lambda takes the closure and `params`, as `Emitter::lambda` declares it: the
        // runtime checks this arity before it calls the code on a task's thread (#424).
        let arity = i64::try_from(params.len()).map_err(crate::internal)?;
        let arity = self.builder.ins().iconst(types::I64, arity);
        let closure = self.call("una_rt_closure", &[address, arity])?;
        for value in values {
            self.runtime("una_rt_push", &[closure, value]);
        }
        Ok((closure, count))
    }

    /// `together`, `together for` (`spec/19`) and `first of` (`spec/27 §6`), as the value of
    /// the expression whose scope is `scope`: each task is a closure of the bindings before the
    /// block, which the runtime runs on a coroutine of its own (`tasks`). The block fails with
    /// the failure of the lowest-indexed task that failed, which for `first of` is only when
    /// every branch failed, and stops when its task must.
    fn together(
        &mut self,
        expr: &'p Expr,
        env: &Env,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<Option<Value>, CodegenError> {
        // The runtime starts its threads before `main` (#1145).
        self.emitter.threads = true;
        let value = match expr {
            Expr::Together { tasks, span } => {
                let site = self.site(*span);
                let closures = self.call("una_rt_list", &[])?;
                for task in tasks {
                    let closure = self.closure(&[], task, env)?;
                    self.runtime("una_rt_push", &[closures, closure]);
                    self.release(closure, Kind::Fn);
                }
                let value = self.call("una_rt_together", &[closures, site])?;
                self.release(closures, Kind::List);
                value
            }
            // `first of` (`spec/27 §6`): each branch a closure, as a `together` task; the
            // runtime races them and gives the winner's value, or the lowest-indexed failure
            // when every branch fails.
            Expr::FirstOf { tasks, span } => {
                let site = self.site(*span);
                let closures = self.call("una_rt_list", &[])?;
                for task in tasks {
                    let closure = self.closure(&[], task, env)?;
                    self.runtime("una_rt_push", &[closures, closure]);
                    self.release(closure, Kind::Fn);
                }
                let value = self.call("una_rt_first_of", &[closures, site])?;
                self.release(closures, Kind::List);
                value
            }
            Expr::TogetherFor {
                source,
                var,
                task,
                span,
            } => {
                let site = self.site(*span);
                let (items, owned) = match source.as_ref() {
                    LoopSource::List(list) => (self.atom(list, env)?.0, false),
                    LoopSource::Range {
                        low,
                        high,
                        inclusive,
                        ..
                    } => {
                        let (low, _) = self.atom(low, env)?;
                        let (high, _) = self.atom(high, env)?;
                        let inclusive =
                            self.builder.ins().iconst(types::I64, i64::from(*inclusive));
                        (
                            self.call("una_rt_range", &[site, low, high, inclusive])?,
                            true,
                        )
                    }
                    LoopSource::Until { .. } | LoopSource::Ever { .. } => {
                        return Err(internal(
                            "a `together for` with an `until` or `ever` source",
                        ));
                    }
                };
                let closure = self.closure(std::slice::from_ref(var.as_ref()), task, env)?;
                let value = self.call("una_rt_together_for", &[closure, items, site])?;
                self.release(closure, Kind::Fn);
                if owned {
                    self.release(items, Kind::List);
                }
                value
            }
            _ => return Err(internal("a `together` that is not one")),
        };
        // A block stopped, status 2, goes on as [`STOPPED`] by the failure path.
        let status = self.call("una_rt_together_status", &[])?;
        let stopped = self.builder.ins().icmp_imm_s(IntCC::Equal, status, 2);
        let word = self.builder.ins().iconst(types::I64, STOPPED);
        let value = self.builder.ins().select(stopped, word, value);
        self.check(value, status, scope, catch);
        for &(owned, kind) in scope.iter().rev() {
            self.release(owned, kind);
        }
        Ok(Some(value))
    }

    /// `tasks(b) body` (`spec/27 §7`, ADR 0117 rule 7): the runtime opens the statement
    /// (`una_rt_tasks_begin`), `body` runs in this task, and every way out of it ends the
    /// statement (`una_rt_tasks_end`), which waits for the tasks it started: its value, after
    /// they ran to their end; its failure or stop, after they were cancelled; and an exit of an
    /// enclosing loop, which crosses the statement, after they ran to their end.
    ///
    /// `body` is lowered with a scope of its own, as `within` lowers its expression, so it
    /// borrows the words of `scope`, which are released here on every path.
    #[allow(clippy::too_many_arguments)]
    fn tasks(
        &mut self,
        bound: Option<&(Atom, Span)>,
        body: &'p Expr,
        span: Span,
        env: &mut Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Option<Value>, CodegenError> {
        // The runtime starts its threads before `main` (#1145).
        self.emitter.threads = true;
        let site = self.site(span);
        let (word, bounded) = match bound {
            Some((atom, _)) => {
                let (word, _) = self.atom(atom, env)?;
                (word, self.builder.ins().iconst(types::I64, 1))
            }
            None => {
                let zero = self.builder.ins().iconst(types::I64, 0);
                (zero, zero)
            }
        };
        let begun = self.call("una_rt_tasks_begin", &[word, bounded, site])?;
        // A task that stops before the block runs goes on as [`STOPPED`].
        let stop = self.builder.ins().iconst(types::I64, STOPPED);
        self.check(stop, begun, scope, catch);
        let succeeded = self.join();
        let failed = self.join();
        let done = self.join();
        // The exits of an enclosing loop leave the block through blocks of their own, which
        // end the statement first.
        let crossing = catch.exit.as_ref().map(|outer| {
            let next = self.builder.create_block();
            let stop = self.builder.create_block();
            self.item_params(next, &outer.raws);
            self.item_params(stop, &outer.raws);
            (outer.clone(), next, stop)
        });
        let inner = Catch {
            block: failed,
            outer: Scope::new(),
            base: 0,
            exit: crossing.as_ref().map(|(outer, next, stop)| Exit {
                next: *next,
                stop: *stop,
                kinds: outer.kinds.clone(),
                raws: outer.raws.clone(),
                outer: Scope::new(),
                base: 0,
            }),
        };
        let reached = self.branch(body, env, &Scope::new(), succeeded, &inner)?;

        // The block ended: its tasks run to their end.
        self.builder.switch_to_block(succeeded);
        if reached {
            let value = self.param(succeeded)?;
            let keep = self.builder.ins().iconst(types::I64, 0);
            self.runtime("una_rt_tasks_end", &[keep]);
            for &(owned, kind) in scope.iter().rev() {
                self.release(owned, kind);
            }
            self.builder.ins().jump(done, &[value.into()]);
        } else {
            self.builder.ins().trap(TRAP);
        }

        // The block failed or stops: its tasks are cancelled, then the failure or the stop goes
        // on.
        self.builder.switch_to_block(failed);
        let failure = self.param(failed)?;
        let cancel = self.builder.ins().iconst(types::I64, 1);
        self.runtime("una_rt_tasks_end", &[cancel]);
        self.fail(failure, scope, catch);

        // An exit of an enclosing loop: the statement ends, then the exit goes on with the
        // loop's state, releasing what the loop's own exit releases.
        if let Some((outer, next, stop)) = crossing {
            for (block, target) in [(next, outer.next), (stop, outer.stop)] {
                self.builder.switch_to_block(block);
                let state: Vec<Value> = self.builder.block_params(block).to_vec();
                let keep = self.builder.ins().iconst(types::I64, 0);
                self.runtime("una_rt_tasks_end", &[keep]);
                for &(owned, kind) in scope.iter().skip(outer.base).rev() {
                    self.release(owned, kind);
                }
                for &(owned, kind) in outer.outer.iter().rev() {
                    self.release(owned, kind);
                }
                let args: Vec<cranelift_codegen::ir::BlockArg> =
                    state.iter().map(|&value| value.into()).collect();
                self.builder.ins().jump(target, &args);
            }
        }

        self.builder.switch_to_block(done);
        if reached {
            Ok(Some(self.param(done)?))
        } else {
            self.builder.ins().trap(TRAP);
            Ok(None)
        }
    }

    /// `start task` (`spec/27 §7`, ADR 0117 rule 7): `task` as a closure over the bindings it
    /// reads, as a `together` task is, which the runtime starts as a task of the innermost
    /// `tasks` statement, then the code goes on. A start that stops the task, by an abort or
    /// a cancellation, goes on as [`STOPPED`]. Its value is `unit`.
    fn start(
        &mut self,
        task: &'p Expr,
        moves: bool,
        span: Span,
        env: &Env,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<Option<Value>, CodegenError> {
        // The runtime starts its threads before `main` (#1145); a `start` stands only inside
        // a `tasks` statement, which sets it too.
        self.emitter.threads = true;
        let site = self.site(span);
        let (closure, count) = self.counted_closure(&[], task, env)?;
        // The closure's values come first, in the order of their names, then the instances of
        // the capabilities in scope, which are no captured values: the runtime walks the values
        // only, for the reply rights to move (ADR 0123 rule 4.2, `spec/31 §1` rule 3).
        let captures = if moves {
            i64::try_from(count).map_err(crate::internal)?
        } else {
            0
        };
        let captures = self.builder.ins().iconst(types::I64, captures);
        // ADR 0117 amendment of 2026-12-24 (D): a task that writes no events.
        let silent = self.emitter.program.silent_starts.contains(&span);
        let silent = self.builder.ins().iconst(types::I64, i64::from(silent));
        let status = self.call("una_rt_start_task", &[closure, site, captures, silent])?;
        self.release(closure, Kind::Fn);
        let stop = self.builder.ins().iconst(types::I64, STOPPED);
        self.check(stop, status, scope, catch);
        for &(owned, kind) in scope.iter().rev() {
            self.release(owned, kind);
        }
        let (unit, _) = self.atom(&Atom::Unit, env)?;
        Ok(Some(unit))
    }

    /// `attempt body`: `Ok` of the body's value, or `Err` of its failure (`spec/11 §4`), as the
    /// value of the expression whose scope is `scope`.
    fn attempt(
        &mut self,
        body: &'p Expr,
        env: &Env,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<Value, CodegenError> {
        let succeeded = self.join();
        let failed = self.join();
        let done = self.join();
        // Core puts no `skip` or `stop` in the body of `attempt`, a handled expression.
        let inner = Catch {
            block: failed,
            outer: Scope::new(),
            base: scope.len(),
            exit: None,
        };
        // The body's path releases the whole scope when it ends; a failure releases what the
        // body made, and the scope is released here.
        let reached = self.branch(body, env, scope, succeeded, &inner)?;
        self.builder.switch_to_block(succeeded);
        if reached {
            let value = self.param(succeeded)?;
            let ok = self.wrap(0, value)?;
            self.builder.ins().jump(done, &[ok.into()]);
        } else {
            self.builder.ins().trap(TRAP);
        }
        self.builder.switch_to_block(failed);
        let failure = self.param(failed)?;
        // A stop is no failure to hold: it goes on, with the scope still owned.
        self.pass_stop(failure, scope, catch);
        let err = self.wrap(1, failure)?;
        for &(owned, kind) in scope.iter().rev() {
            self.release(owned, kind);
        }
        self.builder.ins().jump(done, &[err.into()]);
        self.builder.switch_to_block(done);
        self.param(done)
    }

    /// `e within d` (`spec/27 §5`, ADR 0117 rule 5): `body` bounded by the deadline
    /// `deadline`. The runtime arms it (`una_rt_within_enter`), and every way out of `body`
    /// ends it (`una_rt_within_end`), which says whether `body`'s outcome stands, the deadline
    /// passed (the time-out `timeout`), or the task stops on.
    ///
    /// `body` is lowered with a scope of its own, so it borrows the words of `scope` and never
    /// releases them: a value that returned too late becomes the time-out with `scope` still
    /// owned, which is released here on every path.
    ///
    /// A passed deadline cancels `body` at a check point. The cancellation leaves each frame of
    /// `body` by the path a failure takes, as [`STOPPED`], so every frame releases what it
    /// owns, and reaches `failed` here, where the `within` turns it into its time-out, or passes
    /// it on.
    #[allow(clippy::too_many_arguments)]
    fn within(
        &mut self,
        deadline: &Atom,
        body: &'p Expr,
        timeout: &Ctor,
        wrap: Option<&Ctor>,
        env: &mut Env,
        scope: &mut Scope,
        catch: &Catch,
    ) -> Result<Option<Value>, CodegenError> {
        // The runtime starts its threads before `main` (#1145): a `within` counts as a task
        // construct for P8, so its cost never depends on whether earlier code started them.
        self.emitter.threads = true;
        let (ms, _) = self.atom(deadline, env)?;
        let id = self.call("una_rt_within_enter", &[ms])?;
        let succeeded = self.join();
        let failed = self.join();
        let done = self.join();
        // A failure of `body` in time, or its stop, goes to `failed`, which releases what
        // `body` made; Core puts no `skip` or `stop` in a handled expression.
        let inner = Catch {
            block: failed,
            outer: Scope::new(),
            base: 0,
            exit: None,
        };
        let reached = self.branch(body, env, &Scope::new(), succeeded, &inner)?;
        let timeout_index = i64::try_from(timeout.index).map_err(crate::internal)?;
        // The time-out: a variant without fields, an immediate word.
        let timed_out = |lowerer: &mut Self| {
            lowerer
                .builder
                .ins()
                .iconst(types::I64, (timeout_index << 1) | 1)
        };

        // `body` returned, in time or not.
        self.builder.switch_to_block(succeeded);
        if reached {
            let value = self.param(succeeded)?;
            let zero = self.builder.ins().iconst(types::I64, 0);
            let outcome = self.call("una_rt_within_end", &[id, zero])?;
            let late = self.builder.create_block();
            let stands = self.builder.create_block();
            self.builder.ins().brif(outcome, late, &[], stands, &[]);
            self.builder.switch_to_block(stands);
            for &(owned, kind) in scope.iter().rev() {
                self.release(owned, kind);
            }
            self.builder.ins().jump(done, &[value.into()]);
            self.builder.switch_to_block(late);
            self.release(value, Kind::Any);
            self.end_within(outcome, timed_out, scope, catch);
        } else {
            self.builder.ins().trap(TRAP);
        }

        // `body` failed with `x`, or stopped. In time, `wrap(x)` or `x`; late, the time-out; a
        // stop, this deadline's time-out, or a stop that goes on.
        self.builder.switch_to_block(failed);
        let failure = self.param(failed)?;
        let stopped = self.stopped(failure);
        let outcome = self.call("una_rt_within_end", &[id, stopped])?;
        let ended = self.builder.create_block();
        let stands = self.builder.create_block();
        self.builder.ins().brif(outcome, ended, &[], stands, &[]);
        self.builder.switch_to_block(stands);
        let passed = match wrap {
            Some(wrap) => {
                let index = i64::try_from(wrap.index).map_err(crate::internal)?;
                self.wrap(index, failure)?
            }
            None => failure,
        };
        self.fail(passed, scope, catch);
        self.builder.switch_to_block(ended);
        self.release(failure, Kind::Any);
        self.end_within(outcome, timed_out, scope, catch);

        self.builder.switch_to_block(done);
        if reached {
            Ok(Some(self.param(done)?))
        } else {
            self.builder.ins().trap(TRAP);
            Ok(None)
        }
    }

    /// The end of a `within` whose `una_rt_within_end` gave `outcome`, 1 or 2, with `scope`
    /// still owned: 1 fails with the time-out that `timed_out` makes, 2 goes on with the stop.
    fn end_within(
        &mut self,
        outcome: Value,
        timed_out: impl Fn(&mut Self) -> Value,
        scope: &Scope,
        catch: &Catch,
    ) {
        let stopping = self.builder.ins().icmp_imm_s(IntCC::Equal, outcome, 2);
        let stopping = self.flag(stopping);
        self.stop_or_fail(stopping, scope, catch);
        let failure = timed_out(self);
        self.fail(failure, scope, catch);
    }

    /// The variant at position `tag` of `Result` or `Option` holding `value`, which it takes
    /// from the caller.
    fn wrap(&mut self, tag: i64, value: Value) -> Result<Value, CodegenError> {
        let tag = self.builder.ins().iconst(types::I64, tag);
        let wrapped = self.call("una_rt_data", &[tag])?;
        self.runtime("una_rt_push", &[wrapped, value]);
        self.release(value, Kind::Any);
        Ok(wrapped)
    }

    /// Fails with `failure`, which the code owns: releases what the code owns since `catch` was
    /// installed, and goes to it.
    ///
    /// The releases are those of `catch.outer` and then of `scope` since `catch.base`, each
    /// once, the last owned first, as `spec/16 §4` rule 3 returns a failure through every frame
    /// with nothing unwound. They run in the rungs of the catch's ladder ([`Lowerer::ladders`]):
    /// the exit jumps once to the rung of its owned words, made here when no earlier exit made
    /// it, and each rung releases one word and goes on to the rung of the words before it, down
    /// to the catch's block. A word that is never counted (`Kind::counted`) has no rung, as its
    /// release emits nothing. So each exit costs O(1) instructions, and the body holds one rung
    /// per distinct prefix of the exits' owned sequences, where one release per owned word at
    /// each exit made the sum of their lengths (#3345). A scope that only grows or shrinks at
    /// its end between exits, as a body of `n` sequential operations does, gives O(n) rungs
    /// where the inline releases were O(n^2); a word that moves out from under `j` later words
    /// makes at most `j` new rungs once, for the next exit. Finding the rung walks the `k` owned
    /// words, in O(k log r) for `r` rungs, at compile time only; the run executes the same
    /// releases as before, in the same order.
    ///
    /// Every exit that reaches a rung owns its word in scope, so the word's definition
    /// dominates each of those exits, and so the rung, which only they and the rungs of longer
    /// sequences through it reach.
    fn fail(&mut self, failure: Value, scope: &Scope, catch: &Catch) {
        let mut rung = catch.block;
        let mut made = Vec::new();
        let owned = catch.outer.iter().chain(scope.iter().skip(catch.base));
        for &(word, kind) in owned.filter(|(_, kind)| kind.counted()) {
            let parent = rung;
            rung = match self.ladders.get(&(parent, word, kind)) {
                Some(&rung) => rung,
                None => {
                    let rung = self.builder.create_block();
                    let passed = self.builder.append_block_param(rung, types::I64);
                    self.ladders.insert((parent, word, kind), rung);
                    made.push((rung, passed, parent, word, kind));
                    rung
                }
            };
        }
        self.builder.ins().jump(rung, &[failure.into()]);
        for (rung, passed, parent, word, kind) in made {
            self.builder.switch_to_block(rung);
            self.release(word, kind);
            self.builder.ins().jump(parent, &[passed.into()]);
        }
    }

    /// Continues when `failed` is 0, and fails with `value` otherwise.
    fn check(&mut self, value: Value, failed: Value, scope: &Scope, catch: &Catch) {
        let failing = self.builder.create_block();
        let next = self.builder.create_block();
        self.builder.ins().brif(failed, failing, &[], next, &[]);
        self.builder.switch_to_block(failing);
        self.fail(value, scope, catch);
        self.builder.switch_to_block(next);
    }

    /// The owned value `ctor(args)`.
    fn construct(&mut self, ctor: &Ctor, args: &[Atom], env: &Env) -> Result<Value, CodegenError> {
        let index = i64::try_from(ctor.index).map_err(crate::internal)?;
        // The representation invariant that keeps a failure from equalling [`STOPPED`].
        debug_assert!(index >= 0 && (index << 1) | 1 != STOPPED);
        if args.is_empty() {
            return Ok(self.builder.ins().iconst(types::I64, (index << 1) | 1));
        }
        let tag = self.builder.ins().iconst(types::I64, index);
        let object = self.call("una_rt_data", &[tag])?;
        for arg in args {
            let (value, _) = self.atom(arg, env)?;
            self.runtime("una_rt_push", &[object, value]);
        }
        Ok(object)
    }

    /// The references a call of `function` gives its owned parameters (ADR 0072 D2): an
    /// argument at its last use moves out of `scope`, unless its word is also another argument,
    /// which the callee borrows; any other argument is retained. The callee releases them.
    /// Returns whether the call takes the function's borrowed entry instead (#284): when no
    /// argument of an owned parameter would move, each would be retained only for the callee
    /// to release it, so the call gives nothing, and the entry that borrows every parameter
    /// copies a value only where it consumes it, as the owned entry would copy the retained one.
    ///
    /// At a raw-ABI call (`raw`, P2b of #3319) a raw position is never owned: its value is an
    /// integer or a `Bool`, never a handle, and the raw entry masks it as well
    /// (`Emitter::function_entry`), so neither side counts it. The word that an `I64` or a
    /// `U64` argument (#3320), or an `F64` one (#3336), was unboxed from stays with the
    /// caller's scope, which releases it.
    #[allow(clippy::too_many_arguments)]
    fn give(
        &mut self,
        function: &Path,
        raw: Option<&RawSig>,
        args: &[Atom],
        values: &[Value],
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> Result<bool, CodegenError> {
        let mut owned = self.emitter.owned(function);
        if let Some(raw) = raw {
            for (index, owns) in owned.iter_mut().enumerate() {
                if raw.param(index).is_some() {
                    *owns = false;
                }
            }
        }
        if owned.contains(&true)
            && !(0..args.len()).any(|index| {
                owned.get(index).copied().unwrap_or(false)
                    && self.moves(index, args, values, env, scope, catch, rest)
            })
        {
            return Ok(true);
        }
        self.hand_over(&owned, args, values, env, scope, catch, rest)?;
        Ok(false)
    }

    /// Whether the argument at `index` moves into the callee: it is at its last use in `scope`,
    /// and its word is no other argument, which the callee borrows.
    #[allow(clippy::too_many_arguments)]
    fn moves(
        &self,
        index: usize,
        args: &[Atom],
        values: &[Value],
        env: &Env,
        scope: &Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> bool {
        let (Some(arg), Some(value)) = (args.get(index), values.get(index)) else {
            return false;
        };
        let shared = values
            .iter()
            .enumerate()
            .any(|(other, word)| other != index && word == value);
        !shared && self.moving(arg, env, scope, catch, rest).is_some()
    }

    /// [`Lowerer::give`] for the parameters `owned` says are owned, of a function or of a
    /// lambda.
    #[allow(clippy::too_many_arguments)]
    fn hand_over(
        &mut self,
        owned: &[bool],
        args: &[Atom],
        values: &[Value],
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> Result<(), CodegenError> {
        for (index, arg) in args.iter().enumerate() {
            if !owned.get(index).copied().unwrap_or(false) {
                continue;
            }
            let (value, kind) = self.atom(arg, env)?;
            let shared = values
                .iter()
                .enumerate()
                .any(|(other, word)| other != index && *word == value);
            match self.moving(arg, env, scope, catch, rest) {
                Some(position) if !shared => {
                    scope.remove(position);
                }
                _ => self.retain(value, kind),
            }
        }
        Ok(())
    }

    /// The owned result of a call of the function or predicate `function` with `args` at
    /// `span`, through its borrowed entry when `borrowed` (#284); its failure goes to `catch`.
    ///
    /// With `raw`, the raw positions [`Lowerer::raw_call`] gave, the call takes the callee's
    /// raw entry (ADR 0107 rule 7, P2b of #3319): `args` holds each raw argument in its machine
    /// type ([`Lowerer::raw_argument`]), and a raw result comes back as `[tag, result,
    /// payload]`, read only after the tag is checked.
    ///
    /// With `policy`, `function` is the `via` of a policy that is called: after the call's own
    /// check point, which [`Lowerer::enter`] made, the call is one step for the other tasks
    /// under virtual time (`spec/27 §8` rule 2). The callee returns on every way out of it,
    /// with a status that is checked below, so one leave right after it serves a value, a
    /// failure and a stop.
    #[allow(clippy::too_many_arguments)]
    fn call_function(
        &mut self,
        function: &Path,
        policy: bool,
        borrowed: bool,
        raw: Option<&RawSig>,
        type_args: &[Type],
        args: &[Value],
        env: &Env,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<Returned, CodegenError> {
        // From `exact` code, or from a word-only entry, the callee's word-only entry
        // (ruling Q2 of #3319): an argument may lie outside its fixed-width type there.
        // Elsewhere, its raw entry when it has a raw position, else its word entry.
        let abi = if self.exact || self.word_only {
            Abi::WordOnly
        } else if raw.is_some() {
            Abi::Raw
        } else {
            Abi::Word
        };
        let callee = self.emitter.function_entry(function, borrowed, abi)?;
        // The caller and the callee read the same record (`Emitter::raw_sig`).
        if callee.raw.as_ref() != raw {
            return Err(internal(format!(
                "a call of `{}` disagrees with its entry on the raw positions",
                function.qualified()
            )));
        }
        let mut args = args.to_vec();
        // After the arguments, the type descriptor of each constrained type parameter: a
        // constant for a known type, the caller's own for its type parameter (`spec/20 §7`).
        for (index, &constraint) in callee.constraints.iter().enumerate() {
            if constraint == Constraint::None {
                continue;
            }
            let ty = type_args.get(index).ok_or_else(|| {
                internal(format!(
                    "a call of `{}` lacks a type argument",
                    function.qualified()
                ))
            })?;
            args.push(self.descriptor(ty, constraint, env)?);
        }
        for name in &callee.uses {
            let (instance, _) = env
                .get(&cap_key(name))
                .ok_or_else(|| internal(format!("no capability `@{name}` to pass")))?;
            args.push(*instance);
        }
        // The one way to call an entry, whatever its shape (ADR 0107 rule 6, #1497, R6b).
        let entry = callee.entry;
        let policy = policy && self.emitter.started_tasks;
        if policy {
            self.runtime("una_rt_policy_enter", &[]);
        }
        let called = entry.call(
            &mut self.emitter.module,
            &mut self.builder,
            &args,
            &mut self.sret,
        )?;
        // The verifier of the code cannot tell a raw `I64` or `U64` from a word, so the call
        // is recorded with the positions of 64 bits for [`raw_crossing`] (#3320): the parameters in
        // order, after the address of the result slot, if there is one.
        if let Some(raw) = raw {
            let first = usize::from(entry.shape() == Shape::Sret);
            let positions: BTreeSet<usize> = raw
                .params
                .iter()
                .enumerate()
                .filter(|(_, ty)| ty.is_some_and(RawTy::is_64_bits))
                .map(|(index, _)| first + index)
                .collect();
            if !positions.is_empty() {
                let call = self
                    .last_call()
                    .ok_or_else(|| internal("a call of a raw entry is not in its block"))?;
                self.raw_calls.insert(call, positions);
            }
        }
        if policy {
            self.runtime("una_rt_policy_leave", &[]);
        }
        // The leave of the enter of [`Lowerer::enter`], raised as it was (D).
        let leave = if self.entered_raised.pop().unwrap_or(false) {
            "una_rt_leave_raised"
        } else {
            "una_rt_leave"
        };
        self.leave(leave)?;
        // A callee that stopped returns [`STOPPED`] with status 2, a failure to pass on.
        // Every callee returns whether it failed, 0 when it cannot: a function with `fails of
        // p` fails when the function value given for `p` does, which its declaration does not
        // say, so every call checks (#267). A marked callee's results are read only after the
        // check, on success; a failure reads only the payload (ADR 0107 rule 7 item 4).
        match called {
            abi::Called::Word { value, status } => {
                self.check(value, status, scope, catch);
                Ok(Returned::Word(value, callee.result))
            }
            abi::Called::Items {
                tag,
                items,
                payload,
            } => {
                if items.len() != entry.items() {
                    return Err(internal(format!(
                        "a call of `{}` gave {} results of {}",
                        function.qualified(),
                        items.len(),
                        entry.items()
                    )));
                }
                self.check(payload, tag, scope, catch);
                if let Some(result) = raw.and_then(|raw| raw.result) {
                    let &[item] = items.as_slice() else {
                        return Err(internal("a raw result of more than one value"));
                    };
                    let word = self.raw_result_word(item, result)?;
                    return Ok(Returned::Word(word, callee.result));
                }
                Ok(Returned::Items(items))
            }
        }
    }

    /// The raw positions of a direct call of the package function or predicate `function`
    /// from here (ADR 0107 rule 7, P2b of #3319): `None` in `exact` code and in a word-only
    /// entry, which pass words (ruling Q2), for a function of the prelude or of
    /// `std.collections`, and for a function with no raw position.
    fn raw_call(&mut self, function: &Path) -> Option<RawSig> {
        if !self.trusted() {
            return None;
        }
        direct_sig(self.emitter, function)
    }

    /// The last call of the block being lowered: the one that `abi::Entry::call` has just made,
    /// which only the loads of its results follow. O(results).
    fn last_call(&self) -> Option<Inst> {
        let func = &self.builder.func;
        let mut at = func.layout.last_inst(self.builder.current_block()?);
        while let Some(inst) = at {
            if func.dfg.insts[inst].opcode().is_call() {
                return Some(inst);
            }
            at = func.layout.prev_inst(inst);
        }
        None
    }

    /// The words of a call's `args` for [`Lowerer::give`], which compares them and hands the
    /// owned ones over: at a raw position of `raw`, the binding's word read with no word use,
    /// since the argument is passed raw and never boxed (ADR 0107 rule 4, P2b of #3319), or
    /// the raw constant of an `I64`, a `U64` (#3320) or an `F64` literal (#3336), whose word may
    /// be an object of the runtime; at any other, its word ([`Lowerer::atom`]). A raw value
    /// among them is only compared, never counted nor passed in a word position.
    fn call_words(
        &mut self,
        args: &[Atom],
        raw: Option<&RawSig>,
        env: &Env,
    ) -> Result<Vec<Value>, CodegenError> {
        let mut words = Vec::with_capacity(args.len());
        for (index, arg) in args.iter().enumerate() {
            let at_raw = raw.and_then(|raw| raw.param(index));
            let word = match (arg, at_raw) {
                (Atom::Var(name), Some(_)) => {
                    env.get(name.as_str())
                        .ok_or_else(|| internal(format!("`{name}` is not bound")))?
                        .0
                }
                (Atom::Int(_) | Atom::F64(_), Some(raw)) if raw.is_64_bits() => {
                    self.raw_atom(arg, raw, env)?
                }
                _ => self.atom(arg, env)?.0,
            };
            words.push(word);
        }
        Ok(words)
    }

    /// The values a call passes: `words`, with each raw position of `raw` replaced by its raw
    /// argument in its machine type ([`Lowerer::raw_argument`]).
    fn raw_arguments(
        &mut self,
        args: &[Atom],
        words: &[Value],
        raw: Option<&RawSig>,
        env: &Env,
    ) -> Result<Vec<Value>, CodegenError> {
        let Some(raw) = raw else {
            return Ok(words.to_vec());
        };
        let mut passed = Vec::with_capacity(words.len());
        for (index, (arg, &word)) in args.iter().zip(words).enumerate() {
            passed.push(match raw.param(index) {
                Some(ty) => self.raw_argument(arg, word, ty, env)?,
                None => word,
            });
        }
        Ok(passed)
    }

    /// The two results of the prelude's `set` of a list, `rhs`, whose tuple [`set_value`] binds
    /// directly (ADR 0107 rule 6, #1497, R6c): the new list, with its own reference, and
    /// `unit`. At the list's last use in `rest`, the scope gives it up and the runtime updates
    /// it in place when nothing else holds it (`una_rt_set_owned_list`, #30); otherwise it is
    /// copied (`una_rt_set_list`). The same arguments, site and stop check as [`Lowerer::rhs`],
    /// with no tuple.
    fn set_items(
        &mut self,
        rhs: &Rhs,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> Result<Vec<Value>, CodegenError> {
        let Rhs::Call { args, span, .. } = rhs else {
            return Err(internal("the results of a `set` that is no call"));
        };
        let values = self.call_words(args, None, env)?;
        let moved = args
            .first()
            .and_then(|list| self.moving(list, env, scope, catch, rest));
        let entry = match moved {
            Some(position) => {
                scope.remove(position);
                "una_rt_set_owned_list"
            }
            None => "una_rt_set_list",
        };
        let list = self.set(entry, &values, *span)?;
        let (unit, _) = self.atom(&Atom::Unit, env)?;
        Ok(vec![list, unit])
    }

    /// The items of a call of a marked function `rhs`, a call or a `declassify`, whose tuple
    /// [`call_value`] binds directly (ADR 0107 rule 6, #1497, R6b): the same enter, hand-over
    /// and call as [`Lowerer::rhs`], with `rest` the code after the binding.
    fn call_items(
        &mut self,
        rhs: &'p Rhs,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
        rest: &'p Expr,
    ) -> Result<Vec<Value>, CodegenError> {
        let returned = match rhs {
            Rhs::Call {
                function,
                type_args,
                args,
                span,
                ..
            } => {
                let raw = self.raw_call(function);
                let values = self.call_words(args, raw.as_ref(), env)?;
                let site = self.site(*span);
                self.enter(site, scope, catch)?;
                let borrowed = self.give(
                    function,
                    raw.as_ref(),
                    args,
                    &values,
                    env,
                    scope,
                    catch,
                    rest,
                )?;
                let passed = self.raw_arguments(args, &values, raw.as_ref(), env)?;
                self.call_function(
                    function,
                    false,
                    borrowed,
                    raw.as_ref(),
                    type_args,
                    &passed,
                    env,
                    scope,
                    catch,
                )?
            }
            Rhs::Declassify { via, arg, span, .. } => {
                let raw = self.raw_call(via);
                let args = std::slice::from_ref(arg);
                let values = self.call_words(args, raw.as_ref(), env)?;
                let site = self.site(*span);
                self.enter(site, scope, catch)?;
                let borrowed =
                    self.give(via, raw.as_ref(), args, &values, env, scope, catch, rest)?;
                let passed = self.raw_arguments(args, &values, raw.as_ref(), env)?;
                self.call_function(
                    via,
                    true,
                    borrowed,
                    raw.as_ref(),
                    &[],
                    &passed,
                    env,
                    scope,
                    catch,
                )?
            }
            _ => return Err(internal("the items of a binding that is no call")),
        };
        match returned {
            Returned::Items(items) => Ok(items),
            Returned::Word(..) => Err(internal("a marked function returned one word")),
        }
    }

    /// `c.o(a, ...)` (E-OpHost, E-OpHandler, `spec/11 §4`), whose result has type `ty`: records
    /// the operation's event, performs it on the instance bound to `c`, a host instance through
    /// the runtime or a handler's through its code, and ends the event with its outcome; a
    /// failure then goes to `catch`.
    fn op(
        &mut self,
        rhs: &'p Rhs,
        ty: &Type,
        env: &Env,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<Value, CodegenError> {
        let Rhs::Op {
            cap,
            capability,
            capability_path,
            op,
            args,
            labels,
            outcome,
            span,
            ..
        } = rhs
        else {
            return Err(internal("an operation that is not one"));
        };
        let ops = self
            .emitter
            .capability(capability_path)
            .ok_or_else(|| internal(format!("no capability `{}`", capability_path.qualified())))?;
        let (index, declared) = ops
            .iter()
            .enumerate()
            .find(|(_, o)| o.name == *op)
            .ok_or_else(|| internal(format!("`{capability}` has no operation `{op}`")))?;
        let (instance, _) = *env
            .get(&cap_key(cap))
            .ok_or_else(|| internal(format!("no capability `@{cap}`")))?;
        // What the event records: the arguments, redacted by their static labels, the result,
        // redacted by its type's label, and the failure (`spec/11 §5`).
        let mut values = Vec::new();
        let mut shown = Vec::new();
        for (position, arg) in args.iter().enumerate() {
            values.push(self.atom(arg, env)?.0);
            let arg_type = self.atom_type(arg, env);
            let label = labels
                .get(position)
                .cloned()
                .ok_or_else(|| internal("an argument of an operation without its label"))?;
            shown.push(serde_json::json!({
                "type": self.emitter.types.of(&arg_type),
                "redacted": redaction(&label),
            }));
        }
        let result = serde_json::json!({
            "type": self.emitter.types.of(ty),
            "redacted": redaction(&ty.deep_label()),
        });
        // S-45 (#1552, `spec/11 §5`): the level an outcome labeled above `public` is written at,
        // `redacted`, joined with the binder's label as the interpreter joins it.
        let outcome = redaction(&outcome.join(&ty.deep_label()));
        let error = match (&declared.fails, &declared.error) {
            (None, _) => None,
            (Some(_), Some(kind)) => Some(self.emitter.types.of(&base(Base::Named {
                module: kind.module.clone(),
                name: kind.name.clone(),
                args: Vec::new(),
            }))),
            (Some(_), None) => {
                return Err(internal(format!(
                    "the error kind of `{capability}.{op}` is not resolved"
                )));
            }
        };
        let params: Vec<String> = declared
            .params
            .iter()
            .map(|(name, _)| source_name(name))
            .collect();
        let site = i64::try_from(self.emitter.ops.len()).map_err(crate::internal)?;
        // Where an abort at the operation is reported, a value of its event whose text does not
        // fit the memory budget (`spec/11 §7`, #1223), as the interpreter reports it.
        let position = self.emitter.sites.len();
        self.emitter.sites.push(*span);
        self.emitter.ops.push(serde_json::json!({
            "capability": capability,
            "op": op,
            "params": params,
            "args": shown,
            "result": result,
            "outcome": outcome,
            "error": error,
            "site": position,
        }));
        let site = self.builder.ins().iconst(types::I64, site);
        // A cancelled task stops before its next operation (`spec/19 §6` rule 4).
        let stopping = self.call("una_rt_poll", &[])?;
        self.stop_or_fail(stopping, scope, catch);
        // From here the operation is in progress: it completes, and keeps its own outcome,
        // whatever cancellation comes meanwhile (`spec/19 §6` rule 4, `§7` rule 3).
        self.runtime("una_rt_operation_begin", &[]);
        let slot = self.call("una_rt_event", &[site, instance])?;
        for (position, &value) in values.iter().enumerate() {
            let position = i64::try_from(position).map_err(crate::internal)?;
            let position = self.builder.ins().iconst(types::I64, position);
            self.runtime("una_rt_event_arg", &[site, slot, position, value]);
        }
        // An argument whose text does not fit the memory budget stopped the task (`spec/11 §7`,
        // #1223): the operation does not start, as in the interpreter; in `main`'s thread the
        // run has ended.
        if !values.is_empty() {
            let stopped = self.call("una_rt_stopped", &[])?;
            self.stop_if(stopped);
        }
        let index = i64::try_from(index).map_err(crate::internal)?;
        let index = self.builder.ins().iconst(types::I64, index);
        let code = self.call("una_rt_op_code", &[instance, index])?;
        let host = self.builder.create_block();
        let handled = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, types::I64);
        self.builder.append_block_param(done, types::I64);
        self.builder.ins().brif(code, handled, &[], host, &[]);

        // A host instance has no code: the runtime performs the operation (`spec/14 §3`); so
        // does the instance of `limiter` of `std.limit` (ADR 0117 rule 9, `spec/27 §10`).
        self.builder.switch_to_block(host);
        let limit = capability_path.module == una_core::LIMIT_MODULE;
        if capability_path.module == HOST_MODULE || limit {
            let function = host_function(capability_path, op)
                .ok_or_else(|| unsupported(format!("`{capability}.{op}`")))?;
            if capability_path.name == "Http" && !limit {
                self.emitter.http = true;
            }
            if capability_path.name == "HttpServer" {
                self.emitter.serve = true;
            }
            let sited = limit
                || matches!(
                    (capability_path.name.as_str(), op.as_str()),
                    ("Http" | "HttpServer", _) | ("Env", "get") | ("Files", "read")
                );
            let value = if sited {
                // The call's site, where a header value with a control character aborts with
                // U6004, and host text that is not valid UTF-8 with U6005 (S-16, ADR
                // 0086); a task stopped by it stops here, as one whose wait at a `limiter`
                // was interrupted does.
                let site = self.site(*span);
                let mut operands = vec![site];
                // `acquire` takes its instance, whose bucket the runtime holds.
                if limit {
                    operands.push(instance);
                }
                operands.extend_from_slice(&values);
                let value = self.call(function, &operands)?;
                let stopped = self.call("una_rt_stopped", &[])?;
                self.stop_if(stopped);
                value
            } else {
                self.call(function, &values)?
            };
            // Whether the operation can fail is what its declaration says.
            let failed = if declared.fails.is_some() {
                self.call("una_rt_host_failed", &[])?
            } else {
                self.builder.ins().iconst(types::I64, 0)
            };
            self.runtime("una_rt_operation_end", &[]);
            self.builder
                .ins()
                .jump(done, &[value.into(), failed.into()]);
        } else {
            // Only `una run` makes host instances, of host capabilities.
            self.builder.ins().trap(TRAP);
        }

        // A handler's operation counts toward the maximum depth, as a call does.
        self.builder.switch_to_block(handled);
        let call_site = self.site(*span);
        let mut signature = self.emitter.module.make_signature();
        for _ in 0..=values.len() {
            signature.params.push(AbiParam::new(types::I64));
        }
        signature.returns.push(AbiParam::new(types::I64));
        signature.returns.push(AbiParam::new(types::I64));
        let signature = self.builder.import_signature(signature);
        let mut operands = vec![instance];
        operands.extend_from_slice(&values);
        // A task that stops at the operation's call, by U6003 alone since the operation shields
        // cancellations, or inside it, ends the operation with [`STOPPED`] and status 2, which
        // leaves its event as it was, `aborted`, and goes on as a failure.
        let (enter, leave) = self.entry(call_site);
        let refused = self.builder.create_block();
        let calling = self.builder.create_block();
        let stopping = self.entered(enter, call_site, calling)?;
        self.builder
            .ins()
            .brif(stopping, refused, &[], calling, &[]);
        self.builder.switch_to_block(refused);
        self.runtime("una_rt_operation_end", &[]);
        let word = self.builder.ins().iconst(types::I64, STOPPED);
        let two = self.builder.ins().iconst(types::I64, 2);
        self.builder.ins().jump(done, &[word.into(), two.into()]);
        self.builder.switch_to_block(calling);
        let call = self.builder.ins().call_indirect(signature, code, &operands);
        let results = self.builder.inst_results(call).to_vec();
        self.leave(leave)?;
        self.runtime("una_rt_operation_end", &[]);
        let (Some(&value), Some(&failed)) = (results.first(), results.get(1)) else {
            return Err(internal("an operation lost its result"));
        };
        self.builder
            .ins()
            .jump(done, &[value.into(), failed.into()]);

        self.builder.switch_to_block(done);
        let results = self.builder.block_params(done).to_vec();
        let (Some(&value), Some(&failed)) = (results.first(), results.get(1)) else {
            return Err(internal("an operation lost its result"));
        };
        self.runtime("una_rt_event_end", &[site, slot, value, failed]);
        // An outcome whose text does not fit the memory budget stopped the task (`spec/11 §7`,
        // #1223): it stops here, before it uses the value, as in the interpreter. An operation
        // that ended with status 2 stopped at or in its call and goes on as a failure.
        let stopped = self.call("una_rt_stopped", &[])?;
        let ended = self.builder.ins().icmp_imm_s(IntCC::NotEqual, failed, 2);
        let ended = self.builder.ins().uextend(types::I64, ended);
        let stopping = self.builder.ins().band(stopped, ended);
        self.stop_if(stopping);
        // An operation that cannot fail returns 0 as its failure flag, so every operation
        // checks it, as every call does (#267).
        self.check(value, failed, scope, catch);
        Ok(value)
    }

    /// A new instance of `handler` (E-Handler, `spec/11 §4`): the code of each operation of its
    /// capability, in the capability's order, then the values `args` and the instances of its
    /// own capabilities, from those in scope.
    fn install(&mut self, handler: &Path, args: &[Atom], env: &Env) -> Result<Value, CodegenError> {
        // `limiter` of `std.limit` (ADR 0117 rule 9, `spec/27 §10`): the runtime makes the
        // instance, one bucket over the run's clock, from `at_most`, `per` and `waiting`.
        if handler.module == una_core::LIMIT_MODULE && handler.name == una_core::LIMITER {
            let mut operands = Vec::new();
            for arg in args {
                operands.push(self.atom(arg, env)?.0);
            }
            return self.call("una_rt_limiter_instance", &operands);
        }
        let info = self
            .emitter
            .handler(handler)
            .ok_or_else(|| internal(format!("no handler `{}`", handler.qualified())))?;
        let ops = self
            .emitter
            .capability(info.capability)
            .ok_or_else(|| internal(format!("no capability `{}`", info.capability.qualified())))?;
        let name = self.literal("una_rt_text_literal", &handler.name)?;
        let instance = self.call("una_rt_handler_instance", &[name])?;
        for op in ops {
            // Made in `exact` code or a word-only entry, its operations are word-only too
            // (ruling Q2 of #3319).
            let word_only = self.exact || self.word_only;
            let id = self.emitter.handler_op(handler, op, word_only)?;
            let address = abi::address_of(&mut self.emitter.module, &mut self.builder, id)?;
            self.runtime("una_rt_push_op", &[instance, address]);
        }
        for arg in args {
            let (value, _) = self.atom(arg, env)?;
            self.runtime("una_rt_push", &[instance, value]);
        }
        for need in info.uses {
            let (value, _) = *env
                .get(&cap_key(&need.cap))
                .ok_or_else(|| internal(format!("no capability `@{}`", need.cap)))?;
            self.runtime("una_rt_push", &[instance, value]);
        }
        Ok(instance)
    }

    /// The owned word of a right-hand side bound to a binder of type `ty`; a failure goes to
    /// `catch`.
    fn rhs(
        &mut self,
        rhs: &'p Rhs,
        ty: &Type,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
        rest: &'p Expr,
    ) -> Result<Value, CodegenError> {
        match rhs {
            Rhs::Tuple(items) => {
                let zero = self.builder.ins().iconst(types::I64, 0);
                let tuple = self.call("una_rt_data", &[zero])?;
                for item in items {
                    let (value, _) = self.atom(item, env)?;
                    self.runtime("una_rt_push", &[tuple, value]);
                }
                Ok(tuple)
            }
            // `let b: I64 = a`, where no word use reads `b` (#3320), and so for an `F64`
            // (#3336): the raw value of `a`, a constant for a literal, which shares no
            // reference with it.
            Rhs::Atom(atom)
                if self.wordless_next
                    && let Some(raw) = raw_ty(ty)
                    && raw.is_64_bits() =>
            {
                let value = self.raw_atom(atom, raw, env)?;
                Ok(self.bare(value, raw))
            }
            Rhs::Atom(atom) => {
                let (value, kind) = self.atom(atom, env)?;
                // `let b = a` at the last use of `a` moves it to `b` (#30).
                if let Some(position) = self.moving(atom, env, scope, catch, rest) {
                    scope.remove(position);
                    return Ok(value);
                }
                self.retain(value, kind);
                Ok(value)
            }
            // A map's methods (`spec/21 §2`): `with` and `without` at the map's last use take it
            // over, and update it in place when nothing else holds it (`§5` rule 2).
            Rhs::Prim {
                prim: Prim::Map(op),
                args,
                ..
            } => {
                let mut values = Vec::new();
                for arg in args {
                    values.push(self.atom(arg, env)?.0);
                }
                let moved = match (op, args.first()) {
                    (MapOp::With | MapOp::Without, Some(map)) => {
                        self.moving(map, env, scope, catch, rest)
                    }
                    _ => None,
                };
                if let Some(position) = moved {
                    scope.remove(position);
                }
                let runtime = match (op, moved.is_some()) {
                    (MapOp::Has, _) => "una_rt_map_has",
                    (MapOp::Get, _) => "una_rt_map_get",
                    (MapOp::With, false) => "una_rt_map_with",
                    (MapOp::With, true) => "una_rt_map_with_owned",
                    (MapOp::Without, false) => "una_rt_map_without",
                    (MapOp::Without, true) => "una_rt_map_without_owned",
                    (MapOp::Keys | MapOp::Values | MapOp::Entries, _) => {
                        let part = match op {
                            MapOp::Keys => 0,
                            MapOp::Values => 1,
                            _ => 2,
                        };
                        let part = self.builder.ins().iconst(types::I64, part);
                        values.push(part);
                        "una_rt_map_list"
                    }
                };
                self.call(runtime, &values)
            }
            // The methods of the collections of `std.collections` (`spec/28`): an operation that
            // gives a new collection takes its receiver over at its last use, and updates it in
            // place when nothing else holds it (ADR 0119 rule 1), unless the receiver is also
            // another argument, which the update would change.
            Rhs::Prim {
                prim:
                    prim @ (Prim::Seq(_)
                    | Prim::Set(_)
                    | Prim::HashMap(_)
                    | Prim::HashSet(_)
                    | Prim::Priority(_)
                    | Prim::BitSet(_)),
                args,
                span,
                ..
            } => {
                let mut values = Vec::new();
                for arg in args {
                    values.push(self.atom(arg, env)?.0);
                }
                let (code, rebuilds) = collection_code(*prim)?;
                // An operand that is missing would pass as the word 0 below.
                if collection_operands(*prim) != Some(args.len()) {
                    return Err(internal(format!(
                        "`{}` of a collection with {} operands",
                        prim.as_str(),
                        args.len()
                    )));
                }
                let moved = match args.split_first() {
                    Some((receiver, others)) if rebuilds && !others.contains(receiver) => {
                        self.moving(receiver, env, scope, catch, rest)
                    }
                    _ => None,
                };
                if let Some(position) = moved {
                    scope.remove(position);
                }
                let owned = moved.is_some();
                // A hash table hashes its keys by the descriptor of its key type, the first type
                // argument of the receiver's type (`spec/28 §1` rule 2): a word does not say its
                // type.
                let desc = match prim {
                    Prim::HashMap(_) | Prim::HashSet(_) => {
                        let ty = match args.first() {
                            Some(receiver) => self.atom_type(receiver, env),
                            None => unknown(),
                        };
                        let key = match &ty {
                            Type::Base {
                                base:
                                    Base::Named {
                                        args: type_args, ..
                                    },
                                ..
                            } => type_args.first().cloned(),
                            _ => None,
                        }
                        .ok_or_else(|| internal("a hash table without its key type"))?;
                        Some(self.descriptor(&key, Constraint::Eq, env)?)
                    }
                    _ => None,
                };
                let code = self.builder.ins().iconst(types::I64, code);
                let zero = self.builder.ins().iconst(types::I64, 0);
                let word = |i: usize| values.get(i).copied().unwrap_or(zero);
                let (receiver, a, b) = (word(0), word(1), word(2));
                match prim {
                    Prim::Seq(_) => {
                        let function = if owned {
                            "una_rt_seq_op_owned"
                        } else {
                            "una_rt_seq_op"
                        };
                        self.call(function, &[code, receiver, a])
                    }
                    Prim::Set(_) => {
                        let function = if owned {
                            "una_rt_set_op_owned"
                        } else {
                            "una_rt_set_op"
                        };
                        self.call(function, &[code, receiver, a, b])
                    }
                    Prim::Priority(_) => {
                        let function = if owned {
                            "una_rt_priority_op_owned"
                        } else {
                            "una_rt_priority_op"
                        };
                        self.call(function, &[code, receiver, a, b])
                    }
                    // A hash table compares keys within the memory budget, as `==` does, so it
                    // takes the call's site and stops after it on U6003.
                    Prim::HashMap(_) => {
                        let function = if owned {
                            "una_rt_hash_map_op_owned"
                        } else {
                            "una_rt_hash_map_op"
                        };
                        let desc =
                            desc.ok_or_else(|| internal("a hash table without its key type"))?;
                        self.set(function, &[code, desc, receiver, a, b], *span)
                    }
                    Prim::HashSet(_) => {
                        let function = if owned {
                            "una_rt_hash_set_op_owned"
                        } else {
                            "una_rt_hash_set_op"
                        };
                        let desc =
                            desc.ok_or_else(|| internal("a hash table without its key type"))?;
                        self.set(function, &[code, desc, receiver, a], *span)
                    }
                    // A bit set's precondition aborts at the call, with U8001 (ADR 0119 rule
                    // 14), so it takes the call's site and stops after it.
                    _ => {
                        let function = if owned {
                            "una_rt_bit_set_op_owned"
                        } else {
                            "una_rt_bit_set_op"
                        };
                        self.set(function, &[code, receiver, a], *span)
                    }
                }
            }
            Rhs::Prim {
                prim, args, span, ..
            } => {
                // ADR 0107 amendment of 2026-12-20, rule 3a, "Canonical results" (#3162): `==`
                // and `!=` of two unboxed options compare them inline, unboxed and borrowed.
                // `unboxable_at_results` unboxes the two sides of such a comparison together,
                // so one side unboxed alone is a mixed form, which `atom` refuses below.
                if matches!(prim, Prim::Eq | Prim::Ne)
                    && let [a, b] = args.as_slice()
                    && let Some(a_option) = self.unboxed_of(a, env)
                    && let Some(b_option) = self.unboxed_of(b, env)
                {
                    let ty = self.atom_type(a, env);
                    return self.unboxed_equal(*prim, a_option, b_option, &ty);
                }
                // ADR 0107 rules 1 and 4 and its note of 2026-10-16 (#3336): an operation of
                // `F64` of [`raw_float_op`], outside `exact` code, computes raw and inline.
                if let Prim::Float(op) = *prim
                    && self.trusted()
                    && let Some(value) = self.float_raw(op, args, env)?
                {
                    return Ok(value);
                }
                // ADR 0107 rules 1 and 4, P1: a method of `spec/18 §5`, outside `exact` code,
                // computes raw and inline, with no runtime call (`I64` and `U64` since #3320).
                if let Prim::Fixed(op, int) = *prim
                    && self.trusted()
                {
                    return self.fixed_inline(op, int, args, env, *span);
                }
                // ADR 0107 rules 1 and 4, P2a (#3351): `+`, `-`, `*`, unary `-`, comparisons
                // and conversions on a raw operand compute raw, inline.
                if self.trusted()
                    && let Some(value) = self.raw_prim(*prim, args, ty, env, *span)?
                {
                    return Ok(value);
                }
                // On values of a constrained type parameter, comparisons and `to_int()` read the
                // parameter's type descriptor (`spec/20 §7`).
                if let Some(desc) = args
                    .first()
                    .and_then(|first| self.descriptor_of(first, env))
                {
                    let mut operands = vec![desc];
                    for arg in args {
                        operands.push(self.atom(arg, env)?.0);
                    }
                    return self.generic_prim(*prim, &operands, *span);
                }
                // Interpolation of a value other than an integer, a `Bool` or a `Text` writes
                // it by its type's description (`spec/11 §5`, ADR 0068).
                if *prim == Prim::ToText
                    && let Some(first) = args.first()
                {
                    let ty = self.atom_type(first, env);
                    if !matches!(
                        &ty,
                        Type::Base {
                            base: Base::Int | Base::Fixed(_) | Base::Bool | Base::Text,
                            ..
                        }
                    ) {
                        let (value, _) = self.atom(first, env)?;
                        // The site, where a text that does not fit the memory budget aborts
                        // the run (`spec/11 §7`, #1223); a task stopped by it stops here.
                        let site = self.site(*span);
                        // A type that holds type parameters is written through its composite
                        // descriptor (ADR 0068 D6).
                        if !type_params(&ty).is_empty() {
                            let desc = self.descriptor(&ty, Constraint::Eq, env)?;
                            let text = self.call("una_rt_generic_write", &[site, desc, value])?;
                            return self.stopped_after(text);
                        }
                        let index =
                            i64::try_from(self.emitter.types.of(&ty)).map_err(crate::internal)?;
                        let index = self.builder.ins().iconst(types::I64, index);
                        let text = self.call("una_rt_write", &[site, index, value])?;
                        return self.stopped_after(text);
                    }
                }
                // `"{t}..."` at the last use of the text of `t` takes it over, with every owned
                // reference to it, as `t` beside the temporary of its conversion to text, and
                // appends to it in place when nothing else holds it (ADR 0070 X10, #261). Not
                // when a later part is the same text, which the first append would change.
                if *prim == Prim::Concat
                    && let Some((first, parts)) = args.split_first()
                    && !parts.is_empty()
                    && let Some(position) = self.moving(first, env, scope, catch, rest)
                {
                    let (text, _) = self.atom(first, env)?;
                    let mut values = Vec::new();
                    for part in parts {
                        values.push(self.atom(part, env)?.0);
                    }
                    if !values.contains(&text) {
                        scope.remove(position);
                        while let Some(other) = scope
                            .iter()
                            .enumerate()
                            .skip(catch.base)
                            .find(|(_, (owned, _))| *owned == text)
                            .map(|(other, _)| other)
                        {
                            scope.remove(other);
                            self.release(text, Kind::Text);
                        }
                        // Each growth or copy is reserved against the memory budget at the
                        // interpolation (`spec/11 §7`, #3229).
                        let site = self.site(*span);
                        let mut text = text;
                        for part in values {
                            text = self.call("una_rt_text_append_owned", &[site, text, part])?;
                            self.stop_if_refused(text);
                        }
                        return Ok(text);
                    }
                }
                let mut operands = Vec::new();
                let mut machine = true;
                for arg in args {
                    operands.push(self.atom(arg, env)?);
                    machine &= match arg {
                        Atom::Int(digits) => {
                            digits.parse::<i64>().is_ok_and(|n| SMALL.contains(&n))
                        }
                        Atom::Var(name) => env
                            .get(name.as_str())
                            .is_some_and(|(_, ty)| range::machine_width(ty)),
                        _ => false,
                    };
                }
                // A machine-width shortcut on a word needs the type to prove the value fits.
                let width = Width {
                    operands: machine && self.trusted(),
                    result: range::machine_width(ty) && self.trusted(),
                    fixed: match ty {
                        Type::Base {
                            base: Base::Fixed(int),
                            ..
                        } if !self.exact => Some(*int),
                        _ => None,
                    },
                    unsigned_remainder: match (prim, args.as_slice()) {
                        (Prim::Mod, [dividend, divisor]) if machine && self.trusted() => {
                            unsigned_remainder(dividend, divisor, env)
                        }
                        _ => None,
                    },
                };
                self.prim(*prim, &operands, width, *span)
            }
            Rhs::Call {
                function,
                type_args,
                args,
                span,
                ..
            } => {
                // ADR 0107 rule 5a, step A: `or_else` and `is_some` on an unboxed option read
                // its tag, checked first (rule 9 item 7), with no call.
                if function.module == PRELUDE_MODULE
                    && matches!(function.name.as_str(), "or_else" | "is_some")
                    && let Some((tag, option)) =
                        args.first().and_then(|first| self.unboxed_of(first, env))
                {
                    self.check_unboxed(tag, option.payload);
                    let some = self.builder.ins().icmp_imm_s(IntCC::Equal, tag, 0);
                    if function.name == "is_some" {
                        return Ok(self.flag(some));
                    }
                    // `default` is an atom, so it was evaluated before the call whatever the
                    // option is (`spec/14 §1`); the select keeps that order.
                    let default = args
                        .get(1)
                        .ok_or_else(|| internal("`or_else` lacks its default"))?;
                    let (default, _) = self.atom(default, env)?;
                    let chosen = self.builder.ins().select(some, option.payload, default);
                    // As `una_rt_or_else`, the result holds a reference of its own.
                    self.retain(chosen, kind(ty)?);
                    return Ok(chosen);
                }
                // ADR 0107 rule 7 (P2b of #3319): a function of the package with a raw
                // position takes its raw arguments with no boxing.
                let raw = self.raw_call(function);
                let values = self.call_words(args, raw.as_ref(), env)?;
                // `min` and `max` of integers compare inline (#3313).
                if function.module == PRELUDE_MODULE
                    && let ("min" | "max", [a, b]) = (function.name.as_str(), values.as_slice())
                    && let Some(chosen) =
                        self.integer_extreme(&function.name, type_args.first(), *a, *b, env)?
                {
                    return Ok(chosen);
                }
                // The generic functions of the prelude take the descriptor of their type
                // argument first (`spec/20 §6`, `§7`). In edition 0.1, `min`, `max` and `sum`
                // are on `Int` and `contains` compares structurally, with no type argument.
                if function.module == PRELUDE_MODULE {
                    let generic = match function.name.as_str() {
                        "min" => Some(("una_rt_generic_min", Constraint::Ord, Descriptor::Int)),
                        "max" => Some(("una_rt_generic_max", Constraint::Ord, Descriptor::Int)),
                        "sort" => Some(("una_rt_generic_sort", Constraint::Ord, Descriptor::Int)),
                        "sum" => Some(("una_rt_generic_sum", Constraint::Integer, Descriptor::Int)),
                        "contains" => Some((
                            "una_rt_generic_contains_at",
                            Constraint::Eq,
                            Descriptor::Structural(0),
                        )),
                        _ => None,
                    };
                    if let Some((runtime, constraint, default)) = generic {
                        let desc = match type_args.first() {
                            Some(ty) => self.descriptor(ty, constraint, env)?,
                            None => self.builder.ins().iconst(types::I64, default.word()),
                        };
                        // `contains` compares within the memory budget, at this call's site.
                        if runtime == "una_rt_generic_contains_at" {
                            let mut operands = vec![desc];
                            operands.extend(values);
                            return self.set(runtime, &operands, *span);
                        }
                        let mut operands = vec![desc];
                        operands.extend(values);
                        return self.call(runtime, &operands);
                    }
                }
                // Dense values (`spec/29 §17`, ADR 0120): the runtime's entry points.
                if function.module == PRELUDE_MODULE && is_dense(&function.name) {
                    return self.dense_call(
                        &function.name,
                        args,
                        &values,
                        *span,
                        env,
                        scope,
                        catch,
                        rest,
                    );
                }
                if function.module == PRELUDE_MODULE {
                    // `append` and `set` at the last use of their list take it over, and update
                    // it in place when nothing else holds it (#30).
                    let owned = match function.name.as_str() {
                        "append" => Some("una_rt_append_owned"),
                        "set" => Some("una_rt_set_owned"),
                        _ => None,
                    };
                    if let (Some(owned), Some(list)) = (owned, args.first())
                        && let Some(position) = self.moving(list, env, scope, catch, rest)
                    {
                        scope.remove(position);
                        if function.name == "set" {
                            return self.set(owned, &values, *span);
                        }
                        return self.append(owned, &values, *span);
                    }
                    // `fold` hands its state to the step as owned: an initial value at
                    // its last use moves in, unless it is the list folded over, which the loop
                    // still reads.
                    if function.name == "fold" {
                        let shared = values.get(1).is_some() && values.first() == values.get(1);
                        let moved = match args.get(1) {
                            Some(initial) if !shared => {
                                self.moving(initial, env, scope, catch, rest)
                            }
                            _ => None,
                        };
                        if let Some(position) = moved {
                            scope.remove(position);
                        }
                        let site = self.site(*span);
                        return self.higher_order(
                            "fold",
                            &values,
                            site,
                            moved.is_some(),
                            scope,
                            catch,
                        );
                    }
                    // `or_else` at the last use of its option takes the option over, so the value
                    // under `Some` is held once by its new binding, and its next update can
                    // happen in place (#3302).
                    if function.name == "or_else"
                        && let Some(value) =
                            self.or_else_owned(args, &values, ty, env, scope, catch, rest)?
                    {
                        return Ok(value);
                    }
                    return self.prelude(&function.name, &values, *span, scope, catch);
                }
                // The functions of `std.collections` whose bodies are native (`spec/28`).
                if function.module == una_core::COLLECTIONS_MODULE
                    && let Some(made) =
                        self.collections(&function.name, &values, type_args, *span, env)?
                {
                    return Ok(made);
                }
                // `spec/11 §7`: each call counts toward the maximum depth, which the runtime
                // checks against the call's site before the arguments are given, so a stop
                // there leaves with every word still in scope.
                let site = self.site(*span);
                self.enter(site, scope, catch)?;
                let borrowed = self.give(
                    function,
                    raw.as_ref(),
                    args,
                    &values,
                    env,
                    scope,
                    catch,
                    rest,
                )?;
                let passed = self.raw_arguments(args, &values, raw.as_ref(), env)?;
                let returned = self.call_function(
                    function,
                    false,
                    borrowed,
                    raw.as_ref(),
                    type_args,
                    &passed,
                    env,
                    scope,
                    catch,
                )?;
                self.returned_word(returned, ty)
            }
            Rhs::Apply {
                callee, args, span, ..
            } => {
                let (callee, _) = self.atom(callee, env)?;
                let mut values = Vec::new();
                for arg in args {
                    values.push(self.atom(arg, env)?.0);
                }
                // A lambda owns every parameter: each argument moves at its last use,
                // and is retained otherwise.
                let owned = vec![true; args.len()];
                self.hand_over(&owned, args, &values, env, scope, catch, rest)?;
                let site = self.site(*span);
                let (value, failed) = self.apply(callee, &values, site)?;
                // A function value's type does not say whether it fails when it is the parameter
                // of a `fails of` clause, so every call of one checks (#267).
                self.check(value, failed, scope, catch);
                Ok(value)
            }
            Rhs::Op { .. } => self.op(rhs, ty, env, scope, catch),
            Rhs::Construct { ctor, args, .. } if !args.is_empty() => {
                // A value of the same kind that dies here lends its object, when nothing else
                // holds it: a field edit `r.f = v` rebuilds `r` (#30).
                if let Some((old, position)) = self.reusable(ty, args, env, scope, catch, rest) {
                    scope.remove(position);
                    let index = i64::try_from(ctor.index).map_err(crate::internal)?;
                    let tag = self.builder.ins().iconst(types::I64, index);
                    let object = self.call("una_rt_reuse", &[old, tag])?;
                    for arg in args {
                        let (value, _) = self.atom(arg, env)?;
                        self.runtime("una_rt_push", &[object, value]);
                    }
                    return Ok(object);
                }
                self.construct(ctor, args, env)
            }
            Rhs::Construct { ctor, args, .. } => self.construct(ctor, args, env),
            Rhs::Field { value, index, .. } => {
                let (record, _) = self.atom(value, env)?;
                // A field nothing reads again, of a record the scope owns, moves out of it when
                // nothing else holds the record (#3065).
                if self.takes_field(value, *index, env, scope, catch, rest) {
                    let at = i64::try_from(*index).map_err(crate::internal)?;
                    let at = self.builder.ins().iconst(types::I64, at);
                    return self.call("una_rt_take_field", &[record, at]);
                }
                let field = self.field(record, *index)?;
                self.retain(field, kind(ty)?);
                Ok(field)
            }
            Rhs::List(items) => {
                let list = self.call("una_rt_list", &[])?;
                for item in items {
                    let (value, _) = self.atom(item, env)?;
                    self.runtime("una_rt_push", &[list, value]);
                }
                Ok(list)
            }
            Rhs::Lambda { params, body, .. } => self.closure(params, body, env),
            Rhs::Checked {
                value,
                it,
                predicate,
                ctor,
                args,
                ..
            } => {
                // The value when the predicate holds of it, else the failure `ctor(args)`.
                let (checked, kind) = self.atom(value, env)?;
                let mut inner = env.clone();
                inner.insert(it.clone(), (checked, self.atom_type(value, env)));
                let nested = catch.nested(scope);
                // The verifier reads the predicate as its formula, exact, with no `overflow`
                // obligation, so it is computed exactly (#180).
                let outer = std::mem::replace(&mut self.exact, true);
                let holds = self.expr(predicate, &mut inner, &mut Scope::new(), &nested);
                self.exact = outer;
                let Some(holds) = holds? else {
                    // The predicate never returns, and nothing after it runs.
                    let unreachable = self.builder.create_block();
                    self.builder.switch_to_block(unreachable);
                    return Ok(self.builder.ins().iconst(types::I64, 0));
                };
                let passed = self.builder.create_block();
                let failing = self.builder.create_block();
                self.builder.ins().brif(holds, passed, &[], failing, &[]);
                self.builder.switch_to_block(failing);
                let failure = self.construct(ctor, args, env)?;
                self.fail(failure, scope, catch);
                self.builder.switch_to_block(passed);
                self.retain(checked, kind);
                Ok(checked)
            }
            Rhs::Declassify { via, arg, span, .. } => {
                let raw = self.raw_call(via);
                let args = std::slice::from_ref(arg);
                let values = self.call_words(args, raw.as_ref(), env)?;
                let site = self.site(*span);
                self.enter(site, scope, catch)?;
                let borrowed =
                    self.give(via, raw.as_ref(), args, &values, env, scope, catch, rest)?;
                let passed = self.raw_arguments(args, &values, raw.as_ref(), env)?;
                let returned = self.call_function(
                    via,
                    true,
                    borrowed,
                    raw.as_ref(),
                    &[],
                    &passed,
                    env,
                    scope,
                    catch,
                )?;
                self.returned_word(returned, ty)
            }
        }
    }

    /// `or_else(option, default)`, of type `ty`, at the last use of the option in the scope that
    /// owns it (#3302): the option leaves the scope, and its value under `Some` moves out of it
    /// when nothing else holds the option, or is retained otherwise (`una_rt_take_field`); then
    /// the option is released. So a value that only the option held is held once by the result,
    /// where a read that keeps the option (`una_rt_or_else`) leaves the option holding it to the
    /// end of the scope, and its next update copies it. `default` moves too at its last use, and
    /// is released under `Some`. `None` when the call reads the option as before:
    /// - the option is read later, borrowed from, or not the scope's own ([`Lowerer::moving`]);
    /// - the two arguments share a word;
    /// - the result is of a kind that no update changes in place ([`Kind::updates_in_place`]).
    ///
    /// Nothing between the two arguments leaving the scope and the result entering it can fail
    /// or stop, so no failure path sees them in neither place. O(1).
    #[allow(clippy::too_many_arguments)]
    fn or_else_owned(
        &mut self,
        args: &[Atom],
        values: &[Value],
        ty: &Type,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> Result<Option<Value>, CodegenError> {
        let ([option_atom, default_atom], &[option, default]) = (args, values) else {
            return Err(internal("`or_else` takes an option and its default"));
        };
        let value_kind = kind(ty)?;
        if option == default || !value_kind.updates_in_place() {
            return Ok(None);
        }
        let Some(position) = self.moving(option_atom, env, scope, catch, rest) else {
            return Ok(None);
        };
        let (_, option_kind) = scope.remove(position);
        let default_moves = match self.moving(default_atom, env, scope, catch, rest) {
            Some(position) => {
                scope.remove(position);
                true
            }
            None => false,
        };
        let some = self.builder.create_block();
        let none = self.builder.create_block();
        let done = self.join();
        let tag = self.tag(option)?;
        let absent = self.builder.ins().icmp_imm_s(IntCC::NotEqual, tag, 0);
        self.builder.ins().brif(absent, none, &[], some, &[]);

        self.builder.switch_to_block(some);
        let first = self.builder.ins().iconst(types::I64, 0);
        let value = self.call("una_rt_take_field", &[option, first])?;
        if default_moves {
            self.release(default, value_kind);
        }
        self.release(option, option_kind);
        self.builder.ins().jump(done, &[value.into()]);

        // `None` is an immediate, with no reference to release.
        self.builder.switch_to_block(none);
        if !default_moves {
            self.retain(default, value_kind);
        }
        self.builder.ins().jump(done, &[default.into()]);

        self.builder.switch_to_block(done);
        self.param(done).map(Some)
    }

    /// The borrowed word of an atom, and its kind.
    fn atom(&mut self, atom: &Atom, env: &Env) -> Result<(Value, Kind), CodegenError> {
        Ok(match atom {
            Atom::Var(name) => {
                let (value, ty) = env
                    .get(name.as_str())
                    .ok_or_else(|| internal(format!("`{name}` is not bound")))?;
                // Rule 3a: the lowering never passes an unboxed option's tag where a word of
                // type `Option` is expected.
                if self.unboxed.contains_key(value) {
                    return Err(internal(format!(
                        "the unboxed option `{name}` is used as a word"
                    )));
                }
                // ADR 0107 rule 4, P1: the word of a raw value is its boxing, tested at each
                // word use against its type's range (rule 9, ruling D-A1, in every build until
                // #1980): a failed test is the internal fault of generated code.
                // The word of an `I64` or a `U64` is the join of its tag and the runtime's
                // canonical boxing ([`Lowerer::box_wide`], #3320), a handle past the tagged
                // range, so it has no such test.
                if self.wordless_values.contains(*value) {
                    return Err(internal(format!(
                        "the raw value of `{name}`, which no word use reads, is used as a word"
                    )));
                }
                if let Some(raw) = self.raw.get(value).copied()
                    && !wide(raw.int)
                {
                    let inside = self.small_in(*value, raw.int.least(), raw.int.greatest());
                    self.builder.ins().trapz(inside, TRAP);
                }
                (*value, kind(ty)?)
            }
            Atom::Bool(value) => {
                let word = self.builder.ins().iconst(types::I64, i64::from(*value));
                self.bools.insert(word);
                (word, Kind::Bool)
            }
            Atom::Unit => (self.builder.ins().iconst(types::I64, 0), Kind::Unit),
            Atom::Int(digits) => match digits.parse::<i64>() {
                Ok(small) if SMALL.contains(&small) => (
                    self.builder.ins().iconst(types::I64, (small << 1) | 1),
                    Kind::Int,
                ),
                _ => (self.literal("una_rt_int_literal", digits)?, Kind::Int),
            },
            Atom::Text(text) => (self.literal("una_rt_text_literal", text)?, Kind::Text),
            // A literal is made once by the runtime and borrowed, as an integer literal is. In
            // trusted code its raw value, a constant, stands beside it (#3336).
            Atom::F64(bits) => {
                let word_bits = self
                    .builder
                    .ins()
                    .iconst(types::I64, i64::from_ne_bytes(bits.to_ne_bytes()));
                let word = self.call("una_rt_f64_literal", &[word_bits])?;
                if self.trusted() {
                    let raw = self.float_literal(*bits);
                    self.floats.insert(word, raw);
                }
                (word, Kind::F64)
            }
            // A decimal literal is its coefficient's word (ADR 0120 rule 20).
            Atom::Decimal { coefficient, .. } => match coefficient.parse::<i64>() {
                Ok(small) if SMALL.contains(&small) => (
                    self.builder.ins().iconst(types::I64, (small << 1) | 1),
                    Kind::Int,
                ),
                _ => (self.literal("una_rt_int_literal", coefficient)?, Kind::Int),
            },
            // The tagged word of its totalOrder key, an immediate (ADR 0120 rule 10).
            Atom::F32(bits) => {
                let key = i64::from(una_core::float32::order_key(f32::from_bits(*bits)));
                (
                    self.builder.ins().iconst(types::I64, (key << 1) | 1),
                    Kind::F32,
                )
            }
        })
    }

    /// The type of an atom.
    /// The word of the type descriptor for `ty` under `constraint` (`spec/20 §7`).
    fn descriptor(
        &mut self,
        ty: &Type,
        constraint: Constraint,
        env: &Env,
    ) -> Result<Value, CodegenError> {
        let types = &mut self.emitter.types;
        match constant_descriptor(ty, constraint, &mut |ty| types.of(ty)) {
            Some(descriptor) => Ok(self.builder.ins().iconst(types::I64, descriptor.word())),
            None => {
                if let Type::Base {
                    base: Base::Param(param),
                    ..
                } = ty
                {
                    return env
                        .get(&descriptor_name(param))
                        .map(|(value, _)| *value)
                        .ok_or_else(|| internal(format!("no type descriptor for `{param}`")));
                }
                // A composite: the description of `ty` with its type parameters as slots, and
                // the caller's descriptor of each (ADR 0068 D6).
                let params = type_params(ty);
                let slots: Vec<Type> = (0..params.len())
                    .map(|position| base(Base::Param(crate::describe::slot_name(position))))
                    .collect();
                let described = substitute(ty, &params, &slots);
                let index =
                    i64::try_from(self.emitter.types.of(&described)).map_err(crate::internal)?;
                let list = self.call("una_rt_list", &[])?;
                for param in &params {
                    let desc = env
                        .get(&descriptor_name(param))
                        .map(|(value, _)| *value)
                        .ok_or_else(|| internal(format!("no type descriptor for `{param}`")))?;
                    self.runtime("una_rt_push", &[list, desc]);
                }
                let index = self.builder.ins().iconst(types::I64, index);
                let desc = self.call("una_rt_descriptor_composite", &[index, list])?;
                self.release(list, Kind::List);
                Ok(desc)
            }
        }
    }

    /// The type descriptor of the type parameter that `atom` has as its type, when it has one.
    fn descriptor_of(&self, atom: &Atom, env: &Env) -> Option<Value> {
        match self.atom_type(atom, env) {
            Type::Base {
                base: Base::Param(param),
                ..
            } => env.get(&descriptor_name(&param)).map(|(value, _)| *value),
            _ => None,
        }
    }

    fn atom_type(&self, atom: &Atom, env: &Env) -> Type {
        match atom {
            Atom::Var(name) => env
                .get(name.as_str())
                .map_or_else(unknown, |(_, ty)| ty.clone()),
            Atom::Int(_) => base(Base::Int),
            Atom::Bool(_) => base(Base::Bool),
            Atom::Text(_) => base(Base::Text),
            Atom::F64(_) => base(Base::F64),
            Atom::Decimal { scale, .. } => base(Base::Decimal(*scale)),
            Atom::F32(_) => base(Base::F32),
            Atom::Unit => base(Base::Unit),
        }
    }

    /// The type of field `position` of `ctor`, a variant of the kind `ty`. A field whose type
    /// neither Core nor the tables below give is an internal error (U8001) that names it.
    fn field_type(&self, ty: &Type, ctor: &Ctor, position: usize) -> Result<Type, CodegenError> {
        let missing = || {
            internal(format!(
                "no type for field {position} of `{}` of the kind `{}`",
                ctor.name,
                ctor.kind.qualified()
            ))
        };
        let args: &[Type] = match ty {
            Type::Base {
                base: Base::Named { args, .. },
                ..
            } => args,
            _ => &[],
        };
        if ctor.kind.module == PRELUDE_MODULE {
            // JSON (`spec/23 §1`): `Json` holds itself through its arrays and objects.
            let named = |name: &str, args: Vec<Type>| Type::Base {
                base: Base::Named {
                    module: PRELUDE_MODULE.to_owned(),
                    name: name.to_owned(),
                    args,
                },
                refinements: Vec::new(),
                label: Label::public(),
            };
            let json = || named("Json", Vec::new());
            match (ctor.kind.name.as_str(), ctor.name.as_str()) {
                ("Json", "Boolean") => return Ok(base(Base::Bool)),
                ("Json", "Number") | ("JsonError", _) => return Ok(base(Base::Int)),
                ("Json", "Decimal" | "Str") => return Ok(base(Base::Text)),
                ("Json", "Array") => return Ok(named("List", vec![json()])),
                ("Json", "Object") => return Ok(named("Map", vec![base(Base::Text), json()])),
                _ => {}
            }
            // The kinds that Core leaves to the engines, from the one table that the verifier
            // and the interpreter read them by. The other kinds of the prelude that Core holds,
            // as `Response` (`spec/24 §1`), are read from their declarations below.
            let held = prelude_variants(&ctor.kind.name)
                .and_then(|variants| variants.get(ctor.index))
                .and_then(|(_, fields)| fields.get(position));
            match held {
                Some((_, PreludeField::Arg(index))) => {
                    return args.get(*index).cloned().ok_or_else(missing);
                }
                Some((_, PreludeField::Int)) => return Ok(base(Base::Int)),
                None => {}
            }
        }
        self.emitter
            .program
            .modules
            .iter()
            .filter(|module| module.path == ctor.kind.module)
            .flat_map(|module| &module.decls)
            .find_map(|decl| match decl {
                Decl::Data {
                    name,
                    params,
                    variants,
                    ..
                } if *name == ctor.kind.name => {
                    let field = variants.get(ctor.index)?.fields.get(position)?;
                    Some(substitute(&field.1, params, args))
                }
                _ => None,
            })
            .ok_or_else(missing)
    }

    /// The word that the runtime function `function` makes of the literal `text`.
    fn literal(&mut self, function: &'static str, text: &str) -> Result<Value, CodegenError> {
        let id = self.emitter.bytes(text)?;
        let global = self
            .emitter
            .module
            .declare_data_in_func(id, self.builder.func);
        let address = self.builder.ins().symbol_value(types::I64, global);
        let len = i64::try_from(text.len()).map_err(crate::internal)?;
        let len = self.builder.ins().iconst(types::I64, len);
        self.call(function, &[address, len])
    }

    /// Calls the runtime function `name` with `args`; its result, if it has one.
    fn runtime(&mut self, name: &'static str, args: &[Value]) -> Option<Value> {
        let id = *self.emitter.runtime.get(name)?;
        let callee = self
            .emitter
            .module
            .declare_func_in_func(id, self.builder.func);
        let call = self.builder.ins().call(callee, args);
        self.builder.inst_results(call).first().copied()
    }

    /// The runtime function `name` applied to `args`, which returns a word.
    fn call(&mut self, name: &'static str, args: &[Value]) -> Result<Value, CodegenError> {
        self.runtime(name, args)
            .ok_or_else(|| internal(format!("`{name}` returns nothing")))
    }

    /// The runtime function `name` of `crate::RUNTIME_PAIRS` applied to `args`: its two
    /// words, which the runtime returns as a `#[repr(C)]` pair of words, in two registers.
    fn runtime_pair(
        &mut self,
        name: &'static str,
        args: &[Value],
    ) -> Result<(Value, Value), CodegenError> {
        let id = *self
            .emitter
            .runtime
            .get(name)
            .ok_or_else(|| internal(format!("`{name}` is not imported")))?;
        let callee = self
            .emitter
            .module
            .declare_func_in_func(id, self.builder.func);
        let call = self.builder.ins().call(callee, args);
        match *self.builder.inst_results(call) {
            [first, second] => Ok((first, second)),
            _ => Err(internal(format!("`{name}` does not return two words"))),
        }
    }

    /// `at(xs, index)` read as an unboxed option (ADR 0107 rule 5a, step A): one call of
    /// `una_rt_at_read`, which makes no object and reads a tagged index with no `BigInt`. Its
    /// tag, 0 for `Some` and 1 for `None`, and its payload, the item with one reference that
    /// the caller owns, or 0.
    fn at_unboxed(&mut self, args: &[Atom], env: &Env) -> Result<(Value, Value), CodegenError> {
        let [list, index] = args else {
            return Err(internal("`at` takes a list and an index"));
        };
        let (list, _) = self.atom(list, env)?;
        let (index, _) = self.atom(index, env)?;
        self.runtime_pair("una_rt_at_read", &[list, index])
    }

    /// The unboxed option that `atom` names, if it names one: its tag and its payload.
    fn unboxed_of(&self, atom: &Atom, env: &Env) -> Option<(Value, Unboxed)> {
        let Atom::Var(name) = atom else {
            return None;
        };
        let (tag, _) = env.get(name.as_str())?;
        self.unboxed.get(tag).map(|option| (*tag, *option))
    }

    /// The check at each use of an unboxed option's tag (ADR 0107 amendment of 2026-12-20,
    /// rule 9 item 7): the tag is 0 or 1, and the payload is 0 under `None`. A failed check
    /// goes to the internal fault of generated code, the trap that `Expr::Unreachable` lowers
    /// to, never on. Every build carries it: one test and one conditional trap.
    fn check_unboxed(&mut self, tag: Value, payload: Value) {
        let wrong = unboxed_fault(&mut self.builder, tag, payload);
        self.builder.ins().trapnz(wrong, TRAP);
    }

    /// `a == b`, or `a != b` for `Prim::Ne`, of two unboxed options of type `ty`, as a `Bool`
    /// word, inline (ADR 0107 amendment of 2026-12-20, rule 3a, "Canonical results", #3162):
    /// the tags first, then, under `Some`, the payloads. Each tag is checked first (rule 9
    /// item 7). Both options are borrowed: nothing is retained, moved or released.
    ///
    /// - A payload whose word is its value ([`payload_words_compare`]) compares as a word.
    ///   Under `None` it is 0 on both sides, so the tags and the payloads compare at once. A
    ///   `Bool` payload is one in every body, `exact` code and word-only entries included: its
    ///   word is its raw 0 or 1 (ADR 0107 rule 1), never a tagged integer, so the comparison
    ///   of integers would take it for a handle (#3335). It compares as a whole 64-bit word,
    ///   so a word other than 0 or 1 never equals one by its low bits.
    /// - Any other payload is an integer word, which may be a promoted handle: an `Int`, an
    ///   `I64` or a `U64`, and in `exact` code or a word-only entry any integer type. Under
    ///   two `Some` it compares through [`Lowerer::compare_ints`]: inline when both are
    ///   tagged, by the runtime's order of integers otherwise, so two handles of one value
    ///   are equal. Otherwise the options are equal when their tags are.
    ///
    /// O(1) on the inline path; a promoted payload costs the runtime's comparison.
    fn unboxed_equal(
        &mut self,
        prim: Prim,
        (a_tag, a): (Value, Unboxed),
        (b_tag, b): (Value, Unboxed),
        ty: &Type,
    ) -> Result<Value, CodegenError> {
        self.check_unboxed(a_tag, a.payload);
        self.check_unboxed(b_tag, b.payload);
        let same = self.builder.ins().icmp(IntCC::Equal, a_tag, b_tag);
        let equal = if payload_words_compare(ty, self.trusted()) {
            let payloads = self.builder.ins().icmp(IntCC::Equal, a.payload, b.payload);
            let both = self.builder.ins().band(same, payloads);
            self.flag(both)
        } else {
            let some = self.builder.create_block();
            let other = self.builder.create_block();
            let done = self.join();
            // The tags are 0 or 1 (checked above), so their union is 0 under two `Some`.
            let tags = self.builder.ins().bor(a_tag, b_tag);
            let both_some = self.builder.ins().icmp_imm_s(IntCC::Equal, tags, 0);
            self.builder.ins().brif(both_some, some, &[], other, &[]);

            self.builder.switch_to_block(some);
            let value = self.compare_ints(IntCC::Equal, a.payload, b.payload)?;
            self.builder.ins().jump(done, &[value.into()]);

            self.builder.switch_to_block(other);
            let value = self.flag(same);
            self.builder.ins().jump(done, &[value.into()]);

            self.builder.switch_to_block(done);
            self.param(done)?
        };
        Ok(if prim == Prim::Ne {
            self.builder.ins().bxor_imm_s(equal, 1)
        } else {
            equal
        })
    }

    /// The borrowed word of field, item or captured value `index` of `object`.
    fn field(&mut self, object: Value, index: usize) -> Result<Value, CodegenError> {
        let index = i64::try_from(index).map_err(crate::internal)?;
        let index = self.builder.ins().iconst(types::I64, index);
        self.call("una_rt_field", &[object, index])
    }

    /// The index of the call site at `span`, for `una_rt_enter`.
    fn site(&mut self, span: Span) -> Value {
        let site = i64::try_from(self.emitter.sites.len()).unwrap_or(i64::MAX);
        self.emitter.sites.push(span);
        let word = self.builder.ins().iconst(types::I64, site);
        // ADR 0117 amendment of 2026-12-11 (D): a call under a raised program counter.
        if self.emitter.program.raised_calls.contains(&span) {
            self.raised_sites.insert(word);
        }
        word
    }

    /// The runtime functions that enter and leave the call at `site`: those that count a frame
    /// entered under a raised program counter for one the checker marked (ADR 0117 amendment
    /// of 2026-12-11, D). O(log n).
    fn entry(&self, site: Value) -> (&'static str, &'static str) {
        if self.raised_sites.contains(&site) {
            ("una_rt_enter_raised", "una_rt_leave_raised")
        } else {
            ("una_rt_enter", "una_rt_leave")
        }
    }

    /// The address to call for the function value `callee` with `arity` arguments at `site`
    /// (`una_rt_closure_code`).
    ///
    /// The runtime compares the word's kind and the lambda's arity where it looks the code up: a
    /// word that is no function of this arity aborts with U8001, and what is called then is the
    /// runtime's refusal, which returns the status of a stop. The code here is the same. A
    /// closure of this arity and of another function type passes: nothing here knows its types,
    /// which the checker answers for.
    fn closure_code(
        &mut self,
        callee: Value,
        arity: usize,
        site: Value,
    ) -> Result<Value, CodegenError> {
        let arity = i64::try_from(arity).map_err(crate::internal)?;
        let arity = self.builder.ins().iconst(types::I64, arity);
        self.call("una_rt_closure_code", &[callee, arity, site])
    }

    /// [`Lowerer::closure_code`] of `function`, which a built-in loop over `count` elements
    /// applies to each, read once before the first (#3561): with no element the code goes to
    /// `exit` with `initial`, the state the loop starts with, and reads and checks nothing, as
    /// no application would. Else it goes on in a new block, which comes before the whole loop.
    ///
    /// One read stands for every application, since `function` is one word, which the caller
    /// holds for the whole call, and a closure keeps its code and its arity from its creation to
    /// its end (`Object::Closure` of `una-rt`). O(1) per loop, where it was O(1) per element.
    fn loop_code(
        &mut self,
        function: Value,
        arity: usize,
        site: Value,
        count: Value,
        exit: Block,
        initial: Value,
    ) -> Result<Value, CodegenError> {
        let some = self.builder.create_block();
        let any = self
            .builder
            .ins()
            .icmp_imm_s(IntCC::SignedGreaterThan, count, 0);
        self.builder
            .ins()
            .brif(any, some, &[], exit, &[initial.into()]);
        self.builder.switch_to_block(some);
        self.closure_code(function, arity, site)
    }

    /// The owned result of the closure `callee` applied to `args`, a call that counts toward the
    /// maximum depth at `site`, and whether it failed.
    fn apply(
        &mut self,
        callee: Value,
        args: &[Value],
        site: Value,
    ) -> Result<(Value, Value), CodegenError> {
        let code = self.closure_code(callee, args.len(), site)?;
        self.apply_code(callee, code, args, site)
    }

    /// [`Lowerer::apply`] with `code`, the address that [`Lowerer::closure_code`] gave for
    /// `callee` and as many arguments.
    fn apply_code(
        &mut self,
        callee: Value,
        code: Value,
        args: &[Value],
        site: Value,
    ) -> Result<(Value, Value), CodegenError> {
        let mut signature = self.emitter.module.make_signature();
        for _ in 0..=args.len() {
            signature.params.push(AbiParam::new(types::I64));
        }
        signature.returns.push(AbiParam::new(types::I64));
        signature.returns.push(AbiParam::new(types::I64));
        let signature = self.builder.import_signature(signature);
        let mut values = vec![callee];
        values.extend_from_slice(args);
        // A lambda owns its parameters: when the task stops before the call, the arguments
        // given to it are released here, and the stop comes back as a failure, [`STOPPED`]
        // with status 2, which the caller passes on as a callee's.
        let returned = self.builder.create_block();
        self.builder.append_block_param(returned, types::I64);
        self.builder.append_block_param(returned, types::I64);
        let (enter, leave) = self.entry(site);
        let refused = self.builder.create_block();
        let calling = self.builder.create_block();
        let stopping = self.entered(enter, site, calling)?;
        self.builder
            .ins()
            .brif(stopping, refused, &[], calling, &[]);
        self.builder.switch_to_block(refused);
        for &arg in args {
            self.release(arg, Kind::Any);
        }
        let word = self.builder.ins().iconst(types::I64, STOPPED);
        let two = self.builder.ins().iconst(types::I64, 2);
        self.builder
            .ins()
            .jump(returned, &[word.into(), two.into()]);
        self.builder.switch_to_block(calling);
        let call = self.builder.ins().call_indirect(signature, code, &values);
        let results = self.builder.inst_results(call).to_vec();
        self.leave(leave)?;
        match (results.first(), results.get(1)) {
            (Some(&value), Some(&failed)) => {
                self.builder
                    .ins()
                    .jump(returned, &[value.into(), failed.into()]);
                self.builder.switch_to_block(returned);
                let results = self.builder.block_params(returned).to_vec();
                match (results.first(), results.get(1)) {
                    (Some(&value), Some(&failed)) => Ok((value, failed)),
                    _ => Err(internal("a closure lost its result")),
                }
            }
            _ => Err(internal("a closure lost its result")),
        }
    }

    /// Enters the call at `site` (`spec/11 §7`), before its arguments are given, or leaves the
    /// frame by the failure path when the runtime says the task stops.
    fn enter(&mut self, site: Value, scope: &Scope, catch: &Catch) -> Result<(), CodegenError> {
        let (enter, _) = self.entry(site);
        self.entered_raised.push(enter == "una_rt_enter_raised");
        let next = self.builder.create_block();
        let stopping = self.entered(enter, site, next)?;
        self.stop_or_go_on(stopping, next, scope, catch);
        Ok(())
    }

    /// The word of the runtime function `enter`, which enters the call at `site`, not 0 when the
    /// task stops instead. The check point of a call (`spec/11 §7`) is first tested in place
    /// (ADR 0102, amendment of 2026-12-25): the code goes straight to `next`, the call entered,
    /// when every test passes, and the word is that of the other path, which this leaves as the
    /// current block. A call under a raised program counter is always the runtime's.
    fn entered(
        &mut self,
        enter: &'static str,
        site: Value,
        next: Block,
    ) -> Result<Value, CodegenError> {
        // Read once: the tests and the runtime judge the same position (item 3).
        let mut position = self.builder.ins().get_stack_pointer(types::I64);
        if enter == "una_rt_enter" {
            let ask = self.check_point(Check::Enter(position), next)?;
            position = self
                .builder
                .block_params(ask)
                .first()
                .copied()
                .ok_or_else(|| internal("a call's check point lost its stack position"))?;
        }
        self.call(enter, &[site, position])
    }

    /// Leaves a call by the runtime function `leave`, or in place when that is `una_rt_leave`.
    fn leave(&mut self, leave: &'static str) -> Result<(), CodegenError> {
        if leave != "una_rt_leave" {
            self.runtime(leave, &[]);
            return Ok(());
        }
        let next = self.builder.create_block();
        self.check_point(Check::Leave, next)?;
        self.runtime(leave, &[]);
        self.builder.ins().jump(next, &[]);
        self.builder.switch_to_block(next);
        Ok(())
    }

    /// The check point of an iteration of the loop at `site` (ADR 0061 rule 2), in place or by the
    /// runtime: a stop there leaves the body as its failure does, with the words of `scope`.
    fn iteration(&mut self, site: Value, scope: &Scope, catch: &Catch) -> Result<(), CodegenError> {
        let next = self.builder.create_block();
        self.check_point(Check::Iteration, next)?;
        let stopping = self.call("una_rt_budget", &[site])?;
        self.stop_or_go_on(stopping, next, scope, catch);
        Ok(())
    }

    /// The tests of `check` in place: to `next` when all pass, and else on, in the block it gives,
    /// where nothing has changed and the runtime is called.
    fn check_point(&mut self, check: Check, next: Block) -> Result<Block, CodegenError> {
        let hot = self.hot()?;
        let ask = self.builder.create_block();
        self.points.extend(self.builder.current_block());
        check_point::emit(&mut self.builder, hot, check, next, ask);
        self.builder.switch_to_block(ask);
        Ok(ask)
    }

    /// The address of the thread's record of a check point: read at most once per activation, at
    /// the function's entry, from where [`check_point::sink`] moves it nearer to the check points
    /// once all are known, and only in a function with one. It holds across every call,
    /// since the record never moves and a task never changes its thread (item 5).
    fn hot(&mut self) -> Result<Value, CodegenError> {
        if let Some(hot) = self.hot {
            return Ok(hot);
        }
        let id = *self
            .emitter
            .runtime
            .get(una_core::check_point::RECORD)
            .ok_or_else(|| internal("the record of a check point is not imported"))?;
        let callee = self
            .emitter
            .module
            .declare_func_in_func(id, self.builder.func);
        self.builder.ensure_inserted_block();
        let entry = self
            .builder
            .func
            .layout
            .entry_block()
            .ok_or_else(|| internal("a function with a check point has no entry block"))?;
        let mut cursor = FuncCursor::new(self.builder.func).at_first_insertion_point(entry);
        let call = cursor.ins().call(callee, &[]);
        let hot = self
            .builder
            .func
            .dfg
            .inst_results(call)
            .first()
            .copied()
            .ok_or_else(|| internal("the record of a check point has no address"))?;
        self.hot = Some(hot);
        Ok(hot)
    }

    /// `set` of the prelude, by `function` (`una_rt_set` or `una_rt_set_owned`), at the call's
    /// site: an index outside the list aborts there with U8001, as the interpreter's fault does
    /// (#480, `spec/17 §7.3`), and a task stopped by it stops here. `slice` and `replace` call
    /// their runtime functions the same way, for their own `requires` (#693).
    fn set(
        &mut self,
        function: &'static str,
        args: &[Value],
        span: Span,
    ) -> Result<Value, CodegenError> {
        let site = self.site(span);
        self.sited(function, site, args)
    }

    /// `append` of the prelude, by `function` (`una_rt_append` or `una_rt_append_owned`), at
    /// the call's site: a growth or a copy of the list over the memory budget stops the run or
    /// the task with U6003 there (`spec/11 §7`, #3199). The runtime then answers 0, which no
    /// list is (a handle is at least 2), so a stopped task leaves here on that answer alone: an
    /// `append` that fits costs one comparison and no runtime call more than before.
    fn append(
        &mut self,
        function: &'static str,
        args: &[Value],
        span: Span,
    ) -> Result<Value, CodegenError> {
        self.made_at(function, args, span)
    }

    /// The runtime function `function` applied to the call's `site`, then `args`, for a text
    /// function of the prelude that makes a text or a list of texts (`split`, `join`, `trim`,
    /// `trim_start`, `trim_end`, `to_upper`, `to_lower` and `chars`), or an `append`: what it
    /// allocates is reserved against the memory budget at `site`, and over it the run or the task
    /// stops with U6003 there (`spec/11 §7`, #3199, #3443). The runtime then answers 0, which no
    /// handle is, so a stopped task leaves here on that answer alone, with one comparison and no
    /// runtime call more.
    fn made_at(
        &mut self,
        function: &'static str,
        args: &[Value],
        span: Span,
    ) -> Result<Value, CodegenError> {
        let site = self.site(span);
        let mut operands = vec![site];
        operands.extend_from_slice(args);
        let made = self.call(function, &operands)?;
        self.stop_if_refused(made);
        Ok(made)
    }

    /// The runtime function `function` applied to the call's `site`, then `args`, as [`set`]
    /// calls it: a task stopped by it stops here.
    ///
    /// [`set`]: Self::set
    fn sited(
        &mut self,
        function: &'static str,
        site: Value,
        args: &[Value],
    ) -> Result<Value, CodegenError> {
        let mut operands = vec![site];
        operands.extend_from_slice(args);
        let value = self.call(function, &operands)?;
        let stopped = self.call("una_rt_stopped", &[])?;
        self.stop_if(stopped);
        Ok(value)
    }

    /// 1 when the failure word `failure` is [`STOPPED`], else 0.
    fn stopped(&mut self, failure: Value) -> Value {
        let stopped = self
            .builder
            .ins()
            .icmp_imm_s(IntCC::Equal, failure, STOPPED);
        self.flag(stopped)
    }

    /// Goes on with [`STOPPED`] to `catch`, releasing the words of `scope` since it, when
    /// `failure` is the stop of the task; continues otherwise.
    fn pass_stop(&mut self, failure: Value, scope: &Scope, catch: &Catch) {
        let stopped = self.stopped(failure);
        self.stop_or_fail(stopped, scope, catch);
    }

    /// Leaves the frame by the failure path with [`STOPPED`] when `stopping` is not 0: the
    /// words of `scope` since `catch` was installed are released, as a failure releases them
    /// (`spec/19 §6` rule 4).
    fn stop_or_fail(&mut self, stopping: Value, scope: &Scope, catch: &Catch) {
        let next = self.builder.create_block();
        self.stop_or_go_on(stopping, next, scope, catch);
    }

    /// [`Lowerer::stop_or_fail`] that goes on in `next`.
    fn stop_or_go_on(&mut self, stopping: Value, next: Block, scope: &Scope, catch: &Catch) {
        let failing = self.builder.create_block();
        self.builder.ins().brif(stopping, failing, &[], next, &[]);
        self.builder.switch_to_block(failing);
        let word = self.builder.ins().iconst(types::I64, STOPPED);
        self.fail(word, scope, catch);
        self.builder.switch_to_block(next);
    }

    /// A JSON call stopped at one of its check points (`stopping` not 0), by the memory budget
    /// or a cancellation: its value is released, and the frame left by the failure path.
    fn json_stop(&mut self, stopping: Value, value: Value, scope: &Scope, catch: &Catch) {
        let failing = self.builder.create_block();
        let next = self.builder.create_block();
        self.builder.ins().brif(stopping, failing, &[], next, &[]);
        self.builder.switch_to_block(failing);
        self.release(value, Kind::Any);
        let word = self.builder.ins().iconst(types::I64, STOPPED);
        self.fail(word, scope, catch);
        self.builder.switch_to_block(next);
    }

    /// `value`, once the task has been checked for a stop that a runtime call raised at its
    /// site, as a text that does not fit the memory budget does (`spec/11 §7`, #1223): a stopped
    /// task leaves here, before it uses the value.
    fn stopped_after(&mut self, value: Value) -> Result<Value, CodegenError> {
        let stopped = self.call("una_rt_stopped", &[])?;
        self.stop_if(stopped);
        Ok(value)
    }

    /// Stops the task when the runtime answered `value` 0, which no handle is (a handle is at
    /// least 2): its call refused an allocation over the memory budget and already stopped the
    /// run or the task with U6003 at its site (`spec/11 §7`, #3229). A call that fits costs one
    /// comparison and no runtime call more.
    fn stop_if_refused(&mut self, value: Value) {
        let refused = self.builder.ins().icmp_imm_s(IntCC::Equal, value, 0);
        self.stop_if(refused);
    }

    /// Stops the task at once when `stopping` is not 0: for an abort only (see `stop`).
    fn stop_if(&mut self, stopping: Value) {
        let next = self.builder.create_block();
        self.builder.ins().brif(stopping, self.stop, &[], next, &[]);
        self.builder.switch_to_block(next);
    }

    /// The one parameter of a join block.
    fn param(&self, block: Block) -> Result<Value, CodegenError> {
        self.builder
            .block_params(block)
            .first()
            .copied()
            .ok_or_else(|| internal("a join block lost its parameter"))
    }

    /// Whether `word` is the word of a raw value of a type of 32 bits or fewer
    /// ([`Lowerer::raw`], [`raw_type`]): a small integer, never a handle, or a raw value that
    /// its binder holds with no word ([`Lowerer::bare`]). The word of an `I64` or a `U64` is not
    /// one of them (#3320). O(log n).
    ///
    /// This one test decides what is counted. A raw `I64` or `U64` may be any 64 bits (a raw
    /// `F64`, #3336, is no integer register, which the verifier of the code sees), so a
    /// place that took one for a word could follow it as a handle. The places that retain,
    /// release, unwind, store or pass a value on, and how each knows which it holds:
    /// - a retain or a release: [`Lowerer::counting`] and [`Lowerer::pass_on`], by this test;
    /// - a scope, whose words each exit and each failure path releases: a raw parameter, a
    ///   `let`, a loop's final state and a join's values enter it by this test;
    /// - a loop's state: [`Exit::raws`] says which items are raw, and [`Lowerer::owned_items`]
    ///   gives the scope of the body the others only;
    /// - the value of an `if` or a `when`: [`Lowerer::raw_joins`], and for several values
    ///   [`JoinItems::raws`];
    /// - a call and a return: the callee's [`RawSig`], the one record of both sides;
    /// - a store, in an object, a closure, a handler's cell, a task, a trace or a failure: the
    ///   value comes from [`Lowerer::atom`], which refuses a raw value, or, for a loop's final
    ///   state, from [`Lowerer::worded`].
    ///
    /// [`raw_crossing`] then checks every call, jump and return of the code.
    fn never_a_handle(&self, word: Value) -> bool {
        self.raw.get(&word).is_some_and(|raw| raw_type(raw.int))
            || self.wordless_values.contains(word)
    }

    /// A Bool word from a comparison's flag.
    fn flag(&mut self, flag: Value) -> Value {
        let word = self.builder.ins().uextend(types::I64, flag);
        // 0 or 1 by construction, so a raw `Bool` position takes it untested (P2b of #3319).
        self.bools.insert(word);
        word
    }

    /// Calls the runtime function `name` on `value` when it is a handle. A word made from a raw
    /// value of 32 bits or fewer ([`Lowerer::raw`]) is a small integer, never a handle, so it is
    /// never counted (ADR 0107 rule 1, P2a of #3319, #3351); that of an `I64` or a `U64` is
    /// tested as any `Int` word (#3320) ([`Lowerer::never_a_handle`]).
    fn counting(&mut self, name: &'static str, value: Value, kind: Kind) {
        if !kind.counted() || self.never_a_handle(value) {
            return;
        }
        if kind.handle() {
            self.runtime(name, &[value]);
            return;
        }
        let counted = self.builder.create_block();
        let done = self.builder.create_block();
        let low = self.builder.ins().band_imm_s(value, 1);
        let even = self.builder.ins().icmp_imm_s(IntCC::Equal, low, 0);
        let nonzero = self.builder.ins().icmp_imm_s(IntCC::NotEqual, value, 0);
        let handle = self.builder.ins().band(even, nonzero);
        self.builder.ins().brif(handle, counted, &[], done, &[]);
        self.builder.switch_to_block(counted);
        self.runtime(name, &[value]);
        self.builder.ins().jump(done, &[]);
        self.builder.switch_to_block(done);
    }

    /// Gives each of `items` one reference of its own, at the end of a path that releases the
    /// words `owned`, in that order (ADR 0107 rule 6, #3378). A reference that the path would
    /// release passes to an item of the same word instead, a move, so neither a retain nor a
    /// release runs for it. An item with no such reference left, such as a word borrowed from
    /// another one, a literal or the second of two items that share a word, is retained.
    ///
    /// After the path every count is what a retain of each item and a release of each owned word
    /// give, and nothing between them reads a count to decide on an update in place, so no later
    /// update changes. Every retain comes before any release, so an item borrowed from an owned
    /// word outlives that word's release.
    ///
    /// For k items and m owned words, it lowers in O((k + m) log k) time and O(k + m) space, and
    /// emits at most k retains and m releases.
    fn pass_on(&mut self, items: &[(Value, Kind)], owned: impl Iterator<Item = (Value, Kind)>) {
        // How many references of each word the items still need. A kind that is not counted and
        // a small integer need none, as in [`Lowerer::counting`].
        let mut needed: BTreeMap<Value, usize> = BTreeMap::new();
        for &(value, kind) in items {
            if kind.counted() && !self.never_a_handle(value) {
                *needed.entry(value).or_default() += 1;
            }
        }
        let mut released = Scope::new();
        for (word, kind) in owned {
            match needed.get_mut(&word) {
                Some(count) if *count > 0 && kind.counted() => *count -= 1,
                _ => released.push((word, kind)),
            }
        }
        for &(value, kind) in items {
            if let Some(count) = needed.get_mut(&value)
                && *count > 0
                && kind.counted()
            {
                *count -= 1;
                self.retain(value, kind);
            }
        }
        for (word, kind) in released {
            self.release(word, kind);
        }
    }

    /// Adds a reference to `value`.
    fn retain(&mut self, value: Value, kind: Kind) {
        self.counting("una_rt_retain", value, kind);
    }

    /// Releases a reference to `value`.
    fn release(&mut self, value: Value, kind: Kind) {
        self.counting("una_rt_release", value, kind);
    }

    /// The position of the variant `value` in its kind: its own word for a variant without
    /// fields, else the runtime's.
    fn tag(&mut self, value: Value) -> Result<Value, CodegenError> {
        let immediate = self.builder.create_block();
        let object = self.builder.create_block();
        let done = self.join();
        let low = self.builder.ins().band_imm_s(value, 1);
        self.builder.ins().brif(low, immediate, &[], object, &[]);
        self.builder.switch_to_block(immediate);
        let tag = self.builder.ins().sshr_imm_s(value, 1);
        self.builder.ins().jump(done, &[tag.into()]);
        self.builder.switch_to_block(object);
        let tag = self.call("una_rt_tag", &[value])?;
        self.builder.ins().jump(done, &[tag.into()]);
        self.builder.switch_to_block(done);
        self.param(done)
    }

    /// A call of a function of `std.collections` whose body is native (`spec/28`, ADR 0119), on
    /// borrowed arguments at `span`: its owned result, or `None` for a function the module
    /// declares in Una.
    fn collections(
        &mut self,
        name: &str,
        args: &[Value],
        type_args: &[Type],
        span: Span,
        env: &Env,
    ) -> Result<Option<Value>, CodegenError> {
        let arg = |i: usize| {
            args.get(i)
                .copied()
                .ok_or_else(|| internal(format!("`{name}` lacks an argument")))
        };
        let made = match name {
            // O(1): an empty collection allocates no buffer.
            "empty_stack" | "empty_queue" => self.call("una_rt_seq_empty", &[])?,
            "empty_set" => self.call("una_rt_set_empty", &[])?,
            "lowest_first" | "highest_first" => {
                let highest = i64::from(name == "highest_first");
                let highest = self.builder.ins().iconst(types::I64, highest);
                self.call("una_rt_priority_empty", &[highest])?
            }
            // O(size / 64), within the memory budget, and U8001 for a negative size, at the call.
            "empty_bit_set" => self.set("una_rt_bit_set_empty", &[arg(0)?], span)?,
            // The conversions of a list (`spec/28 §10`): O(n), and O(n log n) for a set.
            "to_stack" | "to_queue" => {
                let stack = i64::from(name == "to_stack");
                let stack = self.builder.ins().iconst(types::I64, stack);
                self.call("una_rt_seq_of", &[arg(0)?, stack])?
            }
            "to_set" => self.call("una_rt_set_of", &[arg(0)?])?,
            // A new table under a key of its own (`spec/28 §1` rule 4), at the call: U6003 when
            // the run's table counter is exhausted. The run reads the process key before `main`
            // (ADR 0119 rule 9).
            "empty_hash_map" | "empty_hash_set" => {
                self.emitter.hashing = true;
                let set = i64::from(name == "empty_hash_set");
                let set = self.builder.ins().iconst(types::I64, set);
                self.set("una_rt_hash_empty", &[set], span)?
            }
            // O(n · |k|) expected, the keys hashed by the descriptor of the key type, the first
            // type argument, and compared within the memory budget.
            "to_hash_set" | "to_hash_map" => {
                self.emitter.hashing = true;
                let key = type_args
                    .first()
                    .ok_or_else(|| internal(format!("`{name}` lacks its key type")))?;
                let desc = self.descriptor(key, Constraint::Eq, env)?;
                let set = i64::from(name == "to_hash_set");
                let set = self.builder.ins().iconst(types::I64, set);
                self.set("una_rt_hash_of_list", &[set, desc, arg(0)?], span)?
            }
            _ => return Ok(None),
        };
        Ok(Some(made))
    }

    /// A call of the prelude (`spec/14 §1`), on borrowed arguments.
    fn prelude(
        &mut self,
        name: &str,
        args: &[Value],
        span: Span,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<Value, CodegenError> {
        let arg = |i: usize| {
            args.get(i)
                .copied()
                .ok_or_else(|| internal(format!("`{name}` lacks an argument")))
        };
        let function = match name {
            "is_some" | "is_ok" => {
                let tag = self.tag(arg(0)?)?;
                let flag = self.builder.ins().icmp_imm_s(IntCC::Equal, tag, 0);
                return Ok(self.flag(flag));
            }
            "map" | "filter" | "first_where" | "fold" => {
                // The interpreter applies the function at the prelude call's site.
                let site = self.site(span);
                return self.higher_order(name, args, site, false, scope, catch);
            }
            // A failure of `parse_int` goes to `catch` (`spec/22 §4`).
            "parse_int" => {
                let t = arg(0)?;
                let failure = self.call("una_rt_parse_failure", &[t])?;
                let failed = self.builder.ins().icmp_imm_s(IntCC::NotEqual, failure, 0);
                self.check(failure, failed, scope, catch);
                return self.call("una_rt_parse_int", &[t]);
            }
            // A failure of `parse_decimal` goes to `catch`, as `parse_int`'s (`spec/29 §16`).
            "parse_decimal" => {
                let (t, scale) = (arg(0)?, arg(1)?);
                let failure = self.call("una_rt_parse_decimal_failure", &[t, scale])?;
                let failed = self.builder.ins().icmp_imm_s(IntCC::NotEqual, failure, 0);
                self.check(failure, failed, scope, catch);
                return self.call("una_rt_parse_decimal", &[t, scale]);
            }
            "as_decimal" => "una_rt_as_decimal",
            // Elaboration writes `json_decimal(x)` as an operation with the scale of `x`.
            "json_decimal" => {
                return Err(internal(
                    "`json_decimal` called without the scale of its argument",
                ));
            }
            "split" => return self.made_at("una_rt_split", args, span),
            "join" => return self.made_at("una_rt_join", args, span),
            "ends_with" => "una_rt_ends_with",
            "contains_text" => "una_rt_contains_text",
            "find" => "una_rt_find",
            // Outside their `requires`, they abort at the call's site as `set` does (#693); a
            // result over the memory budget stops the run or the task there with U6003 too, which
            // the check of a stop after the call already sees (#3443).
            "replace" => return self.set("una_rt_replace", args, span),
            "slice" => return self.set("una_rt_slice", args, span),
            "to_upper" => return self.made_at("una_rt_to_upper", args, span),
            "to_lower" => return self.made_at("una_rt_to_lower", args, span),
            "chars" => return self.made_at("una_rt_chars", args, span),
            "trim_start" => return self.made_at("una_rt_trim_start", args, span),
            "trim_end" => return self.made_at("una_rt_trim_end", args, span),
            "bytes" => "una_rt_bytes",
            "abs" => "una_rt_abs",
            "min" => "una_rt_min",
            "max" => "una_rt_max",
            "is_digits" => "una_rt_is_digits",
            "starts_with" => "una_rt_starts_with",
            "trim" => return self.made_at("una_rt_trim", args, span),
            "to_int" => "una_rt_to_int",
            "is_empty" => "una_rt_is_empty",
            "first" => "una_rt_first",
            "at" => "una_rt_at",
            "append" => return self.append("una_rt_append", args, span),
            // Its comparisons check the memory budget at this call's site (#815).
            "contains" => return self.set("una_rt_contains_at", args, span),
            "set" => return self.set("una_rt_set", args, span),
            "sum" => "una_rt_sum",
            "or_else" => "una_rt_or_else",
            "empty_map" => "una_rt_map_empty",
            // JSON (`spec/23`): `parse_json` reports its failure as a host operation does.
            // Both check the memory budget at this call's site as they go: over it, the run
            // aborts with U6003 there, or the task stops.
            "parse_json" => {
                let site = self.site(span);
                let value = self.call("una_rt_parse_json", &[arg(0)?, site])?;
                let stopping = self.call("una_rt_json_stopped", &[])?;
                self.json_stop(stopping, value, scope, catch);
                let failed = self.call("una_rt_host_failed", &[])?;
                self.check(value, failed, scope, catch);
                return Ok(value);
            }
            "to_json" => {
                let site = self.site(span);
                let value = self.call("una_rt_to_json", &[arg(0)?, site])?;
                let stopping = self.call("una_rt_json_stopped", &[])?;
                self.json_stop(stopping, value, scope, catch);
                return Ok(value);
            }
            "quote_json" => "una_rt_quote_json",
            "is_json_number" => "una_rt_is_json_number",
            // The functions of `F64` (`spec/29`, ADR 0114 rule 3.9).
            "nan" => {
                let bits = self.builder.ins().iconst(
                    types::I64,
                    i64::from_ne_bytes(una_core::float::CANONICAL_NAN.to_ne_bytes()),
                );
                let word = self.call("una_rt_f64_literal", &[bits])?;
                self.retain(word, Kind::F64);
                return Ok(word);
            }
            "infinity" => {
                let bits = self.builder.ins().iconst(
                    types::I64,
                    i64::from_ne_bytes(f64::INFINITY.to_bits().to_ne_bytes()),
                );
                let word = self.call("una_rt_f64_literal", &[bits])?;
                self.retain(word, Kind::F64);
                return Ok(word);
            }
            "f64_from_bits" => "una_rt_f64_from_bits",
            // The functions of `F32` (ADR 0120 rule 5).
            "f32_from_bits" => "una_rt_f32_from_bits",
            "parse_f32" => {
                let t = arg(0)?;
                let failure = self.call("una_rt_parse_f64_failure", &[t])?;
                let failed = self.builder.ins().icmp_imm_s(IntCC::NotEqual, failure, 0);
                self.check(failure, failed, scope, catch);
                return self.call("una_rt_parse_f32", &[t]);
            }
            // A failure of `parse_f64` goes to `catch`, as `parse_int`'s does.
            "parse_f64" => {
                let t = arg(0)?;
                let failure = self.call("una_rt_parse_f64_failure", &[t])?;
                let failed = self.builder.ins().icmp_imm_s(IntCC::NotEqual, failure, 0);
                self.check(failure, failed, scope, catch);
                return self.call("una_rt_parse_f64", &[t]);
            }
            "as_f64" => "una_rt_as_f64",
            "json_number" => "una_rt_json_number",
            other => return Err(unsupported(format!("`{other}` of the prelude"))),
        };
        self.call(function, args)
    }

    /// `map`, `filter`, `first_where` and `fold`: a loop over the list's items that applies the
    /// function to each, in order.
    /// In edition 0.2 the function may fail (ADR 0062): its failure stops the loop, releases what
    /// the loop made, and goes to `catch`, after the effects already performed.
    /// Every call of the function gives it its arguments as owned: an item is retained
    /// for it, and `fold`'s state moves into it, which returns the next state; `initial_owned`
    /// says that the initial state moved into the loop already. The function's code is read once,
    /// before the first item ([`Lowerer::loop_code`], #3561).
    fn higher_order(
        &mut self,
        name: &str,
        args: &[Value],
        site: Value,
        initial_owned: bool,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<Value, CodegenError> {
        let (Some(&list), Some(&function)) = (args.first(), args.last()) else {
            return Err(internal(format!("`{name}` lacks an argument")));
        };
        let count = self.call("una_rt_count", &[list])?;
        // The loop carries the item's index and, for `fold`, the accumulator; `first_where`
        // leaves it with what it found.
        let head = self.builder.create_block();
        let body = self.builder.create_block();
        let exit = self.join();
        self.builder.append_block_param(head, types::I64);
        self.builder.append_block_param(head, types::I64);
        let zero = self.builder.ins().iconst(types::I64, 0);
        let (initial, out) = match name {
            "fold" => {
                let initial = args
                    .get(1)
                    .copied()
                    .ok_or_else(|| internal("`fold` lacks its initial value"))?;
                if !initial_owned {
                    self.retain(initial, Kind::Any);
                }
                (initial, None)
            }
            "first_where" => (self.builder.ins().iconst(types::I64, NONE), None),
            _ => {
                let out = self.call("una_rt_list", &[])?;
                (out, Some(out))
            }
        };
        let arity = if name == "fold" { 2 } else { 1 };
        let code = self.loop_code(function, arity, site, count, exit, initial)?;
        self.builder
            .ins()
            .jump(head, &[zero.into(), initial.into()]);

        self.builder.switch_to_block(head);
        let params = self.builder.block_params(head).to_vec();
        let (Some(&index), Some(&carried)) = (params.first(), params.get(1)) else {
            return Err(internal("a loop lost its parameters"));
        };
        let more = self.builder.ins().icmp(IntCC::SignedLessThan, index, count);
        self.builder
            .ins()
            .brif(more, body, &[], exit, &[carried.into()]);

        self.builder.switch_to_block(body);
        let item = self.call("una_rt_field", &[list, index])?;
        // The function owns the item it is given, and the list keeps its own.
        self.retain(item, Kind::Any);
        let next_index = self.builder.ins().iadd_imm_s(index, 1);
        match name {
            "map" => {
                let (mapped, failed) = self.apply_code(function, code, &[item], site)?;
                self.stop_on_failure(mapped, failed, &[(carried, Kind::List)], scope, catch);
                self.runtime("una_rt_push", &[carried, mapped]);
                self.release(mapped, Kind::Any);
                self.builder
                    .ins()
                    .jump(head, &[next_index.into(), carried.into()]);
            }
            "filter" | "first_where" => {
                let (keep, failed) = self.apply_code(function, code, &[item], site)?;
                // `filter` owns the list it builds; `first_where` carries `None`, an immediate.
                self.stop_on_failure(keep, failed, &[(carried, Kind::Any)], scope, catch);
                let kept = self.builder.create_block();
                let next = self.builder.create_block();
                self.builder.ins().brif(keep, kept, &[], next, &[]);
                self.builder.switch_to_block(kept);
                if name == "filter" {
                    self.runtime("una_rt_push", &[carried, item]);
                    self.builder.ins().jump(next, &[]);
                } else {
                    let zero = self.builder.ins().iconst(types::I64, 0);
                    let found = self.call("una_rt_data", &[zero])?;
                    self.runtime("una_rt_push", &[found, item]);
                    self.builder.ins().jump(exit, &[found.into()]);
                }
                self.builder.switch_to_block(next);
                self.builder
                    .ins()
                    .jump(head, &[next_index.into(), carried.into()]);
            }
            _ => {
                // The state moves into the step, which releases it on a failure too.
                let (step, failed) = self.apply_code(function, code, &[carried, item], site)?;
                self.stop_on_failure(step, failed, &[], scope, catch);
                self.builder
                    .ins()
                    .jump(head, &[next_index.into(), step.into()]);
            }
        }

        self.builder.switch_to_block(exit);
        match out {
            Some(out) => Ok(out),
            None => self.param(exit),
        }
    }

    /// A dense function of the prelude (`spec/29 §17`, ADR 0120; design note
    /// `docs/plan/0120-s6-design.md`): its entry point `una_rt_<name>`, the call's site first,
    /// so a refusal of the memory budget (U6003) or a precondition that fails (U8001) stops
    /// there. A method that takes its receiver by `edit`, at the receiver's last use, takes it
    /// over through its `_owned` entry point, which updates it in place when it and its store
    /// are held once (D3, rule 31). `map`, `zip_map`, `update` and `fold` are loops
    /// ([`Self::dense_loop`], D6).
    #[allow(clippy::too_many_arguments)]
    fn dense_call(
        &mut self,
        name: &str,
        args: &[Atom],
        values: &[Value],
        span: Span,
        env: &Env,
        scope: &mut Scope,
        catch: &Catch,
        rest: &Expr,
    ) -> Result<Value, CodegenError> {
        let method = dense_method(name);
        if name.starts_with("dense_") && matches!(method, "map" | "zip_map" | "update" | "fold") {
            // The receiver of `update`, and the initial state of `fold` unless it is the value
            // folded over, which the loop still reads, move in at their last use.
            let moving = match method {
                "update" => args.first(),
                "fold" if values.get(1).is_some() && values.first() != values.get(1) => args.get(1),
                _ => None,
            };
            let moved = match moving {
                Some(atom) => self.moving(atom, env, scope, catch, rest),
                None => None,
            };
            if let Some(position) = moved {
                scope.remove(position);
            }
            let site = self.site(span);
            return self.dense_loop(method, values, site, moved.is_some(), scope, catch);
        }
        let mut runtime = format!("una_rt_{name}");
        if dense_edits(name)
            && let Some(position) = args
                .first()
                .and_then(|receiver| self.moving(receiver, env, scope, catch, rest))
        {
            scope.remove(position);
            runtime.push_str("_owned");
        }
        let function = self
            .emitter
            .runtime
            .get_key_value(runtime.as_str())
            .map(|(function, _)| *function)
            .ok_or_else(|| unsupported(format!("`{name}` of the prelude")))?;
        self.set(function, values, span)
    }

    /// `map`, `zip_map`, `update` and `fold` of a dense value (design note D6): a loop over its
    /// elements in row-major order that applies the function to each through the uniform word,
    /// as a function value that is not an inline lambda is (ADR 0120 rule 35). `map` and
    /// `zip_map` store each result in a builder of the receiver's kind and shape, whose store
    /// the first result chooses and reserves; `update` writes each into the receiver held once
    /// (rule 31), which `moved` says the caller gave up; `fold` carries its state, which
    /// `moved` says moved in. A failure of the function stops the loop, releases what it made,
    /// and goes to `catch`, as the prelude's loops over lists do (ADR 0062). The function's code
    /// is read once, before the first element ([`Lowerer::loop_code`], #3561). O(size) calls.
    fn dense_loop(
        &mut self,
        method: &str,
        args: &[Value],
        site: Value,
        moved: bool,
        scope: &Scope,
        catch: &Catch,
    ) -> Result<Value, CodegenError> {
        let (Some(&dense), Some(&function)) = (args.first(), args.last()) else {
            return Err(internal(format!("`{method}` lacks an argument")));
        };
        let second = || {
            args.get(1)
                .copied()
                .ok_or_else(|| internal(format!("`{method}` lacks an argument")))
        };
        let (source, initial) = match method {
            "map" => (dense, self.sited("una_rt_dense_builder", site, &[dense])?),
            "zip_map" => {
                let other = second()?;
                let builder = self.sited("una_rt_dense_zip_builder", site, &[dense, other])?;
                (dense, builder)
            }
            "update" => {
                // The call takes a reference: the caller's when it moved in.
                if !moved {
                    self.retain(dense, Kind::Dense);
                }
                let owned = self.sited("una_rt_dense_unique", site, &[dense])?;
                (owned, owned)
            }
            _ => {
                let initial = second()?;
                if !moved {
                    self.retain(initial, Kind::Any);
                }
                (dense, initial)
            }
        };
        let count = self.call("una_rt_dense_count", &[source])?;
        let head = self.builder.create_block();
        let body = self.builder.create_block();
        let exit = self.join();
        self.builder.append_block_param(head, types::I64);
        self.builder.append_block_param(head, types::I64);
        let arity = if matches!(method, "zip_map" | "fold") {
            2
        } else {
            1
        };
        let code = self.loop_code(function, arity, site, count, exit, initial)?;
        let zero = self.builder.ins().iconst(types::I64, 0);
        self.builder
            .ins()
            .jump(head, &[zero.into(), initial.into()]);

        self.builder.switch_to_block(head);
        let params = self.builder.block_params(head).to_vec();
        let (Some(&index), Some(&carried)) = (params.first(), params.get(1)) else {
            return Err(internal("a loop lost its parameters"));
        };
        let more = self.builder.ins().icmp(IntCC::SignedLessThan, index, count);
        self.builder
            .ins()
            .brif(more, body, &[], exit, &[carried.into()]);

        self.builder.switch_to_block(body);
        // The function owns the element it is given: a new boxed `F64`, or the word retained.
        let item = self.call("una_rt_dense_item", &[source, index])?;
        let next_index = self.builder.ins().iadd_imm_s(index, 1);
        match method {
            "map" | "zip_map" => {
                let mut operands = vec![item];
                if method == "zip_map" {
                    let other = second()?;
                    operands.push(self.call("una_rt_dense_item", &[other, index])?);
                }
                let (mapped, failed) = self.apply_code(function, code, &operands, site)?;
                self.stop_on_failure(mapped, failed, &[(carried, Kind::Dense)], scope, catch);
                self.sited("una_rt_dense_push", site, &[carried, mapped])?;
                self.release(mapped, Kind::Any);
                self.builder
                    .ins()
                    .jump(head, &[next_index.into(), carried.into()]);
            }
            "update" => {
                let (new, failed) = self.apply_code(function, code, &[item], site)?;
                self.stop_on_failure(new, failed, &[(carried, Kind::Dense)], scope, catch);
                self.runtime("una_rt_dense_write", &[carried, index, new]);
                self.release(new, Kind::Any);
                self.builder
                    .ins()
                    .jump(head, &[next_index.into(), carried.into()]);
            }
            _ => {
                // The state moves into the step, which releases it on a failure too.
                let (step, failed) = self.apply_code(function, code, &[carried, item], site)?;
                self.stop_on_failure(step, failed, &[], scope, catch);
                self.builder
                    .ins()
                    .jump(head, &[next_index.into(), step.into()]);
            }
        }

        self.builder.switch_to_block(exit);
        let result = self.param(exit)?;
        if method != "update" {
            return Ok(result);
        }
        // The new value of the `edit` receiver, with the result, `unit` (`spec/17 §4`).
        let zero = self.builder.ins().iconst(types::I64, 0);
        let tuple = self.call("una_rt_data", &[zero])?;
        self.runtime("una_rt_push", &[tuple, result]);
        self.release(result, Kind::Dense);
        self.runtime("una_rt_push", &[tuple, zero]);
        Ok(tuple)
    }

    /// The owned result of `prim` on `args`, whose operands and result `width` says are proven
    /// to fit a tagged word (`range`).
    /// Continues when `failed` is 0; otherwise releases `owned`, what a loop of the prelude
    /// made, and fails with `value`.
    fn stop_on_failure(
        &mut self,
        value: Value,
        failed: Value,
        owned: &[(Value, Kind)],
        scope: &Scope,
        catch: &Catch,
    ) {
        let failing = self.builder.create_block();
        let next = self.builder.create_block();
        self.builder.ins().brif(failed, failing, &[], next, &[]);
        self.builder.switch_to_block(failing);
        for &(word, kind) in owned {
            self.release(word, kind);
        }
        self.fail(value, scope, catch);
        self.builder.switch_to_block(next);
    }

    /// `prim` on values of a constrained type parameter, whose descriptor comes first in
    /// `operands` (`spec/20 §7`).
    fn generic_prim(
        &mut self,
        prim: Prim,
        operands: &[Value],
        span: Span,
    ) -> Result<Value, CodegenError> {
        let cc = match prim {
            Prim::Convert(_) => return self.call("una_rt_generic_to_int", operands),
            // Interpolation, by the type that instantiates the parameter (ADR 0068), at its
            // site, where a text that does not fit the memory budget aborts the run (`spec/11
            // §7`, #1223).
            Prim::ToText => {
                let mut sited = vec![self.site(span)];
                sited.extend_from_slice(operands);
                let text = self.call("una_rt_generic_write", &sited)?;
                return self.stopped_after(text);
            }
            Prim::Eq => IntCC::Equal,
            Prim::Ne => IntCC::NotEqual,
            Prim::Lt => IntCC::SignedLessThan,
            Prim::Le => IntCC::SignedLessThanOrEqual,
            Prim::Gt => IntCC::SignedGreaterThan,
            Prim::Ge => IntCC::SignedGreaterThanOrEqual,
            _ => {
                return Err(internal(format!(
                    "`{}` on a type parameter, which its constraint never allows",
                    prim.as_str()
                )));
            }
        };
        let &[desc, a, b] = operands else {
            return Err(internal(format!("`{}` lacks an operand", prim.as_str())));
        };
        let slow = self.tagged_integers(desc, a, b);
        let done = self.join();
        let flag = self.builder.ins().icmp(cc, a, b);
        let value = self.flag(flag);
        self.builder.ins().jump(done, &[value.into()]);

        self.builder.switch_to_block(slow);
        let value = match prim {
            Prim::Eq | Prim::Ne => {
                // Within the memory budget, at the comparison's site (#815).
                let equal = self.set("una_rt_generic_equal_at", operands, span)?;
                if prim == Prim::Eq {
                    equal
                } else {
                    self.builder.ins().bxor_imm_s(equal, 1)
                }
            }
            _ => {
                let order = self.call("una_rt_generic_compare", operands)?;
                let flag = self.builder.ins().icmp_imm_s(cc, order, 0);
                self.flag(flag)
            }
        };
        self.builder.ins().jump(done, &[value.into()]);

        self.builder.switch_to_block(done);
        self.param(done)
    }

    /// Branches on whether the descriptor `desc` is of `Int` or of a fixed-width type and `a`
    /// and `b` are tagged words in its range, whose order is that of their integers (#3313).
    /// The builder is then in the block where they are; the block given, cold, takes every
    /// other case, for the runtime, which checks the descriptor against the values.
    /// O(1) instructions.
    fn tagged_integers(&mut self, desc: Value, a: Value, b: Value) -> Block {
        let tagged = self.builder.create_block();
        let fixed = self.builder.create_block();
        let fast = self.builder.create_block();
        let slow = self.builder.create_block();
        self.builder.set_cold_block(slow);
        let both = self.builder.ins().band(a, b);
        let both = self.builder.ins().band_imm_s(both, 1);
        self.builder.ins().brif(both, tagged, &[], slow, &[]);

        self.builder.switch_to_block(tagged);
        let int = Descriptor::Int.word();
        let int = self.builder.ins().icmp_imm_s(IntCC::Equal, desc, int);
        self.builder.ins().brif(int, fast, &[], fixed, &[]);

        self.builder.switch_to_block(fixed);
        let outside = outside_fixed(&mut self.builder, desc, a, b);
        self.builder.ins().brif(outside, slow, &[], fast, &[]);

        self.builder.switch_to_block(fast);
        slow
    }

    /// `min(a, b)` or `max(a, b)` of the prelude, by `name`, at the type argument `ty` (`Int` in
    /// edition 0.1, which has none): an owned word, `a` when they are equal (`spec/20 §6`).
    /// `None` on a type other than `Int`, a fixed-width type or a type parameter: the runtime
    /// orders a `Text`, a float, a `Decimal` or a kind by its descriptor.
    ///
    /// O(1) for tagged words; a promoted integer costs the runtime's comparison.
    fn integer_extreme(
        &mut self,
        name: &str,
        ty: Option<&Type>,
        a: Value,
        b: Value,
        env: &Env,
    ) -> Result<Option<Value>, CodegenError> {
        let (cc, runtime) = if name == "min" {
            (IntCC::SignedLessThan, "una_rt_generic_min")
        } else {
            (IntCC::SignedGreaterThan, "una_rt_generic_max")
        };
        match ty {
            None
            | Some(Type::Base {
                base: Base::Int | Base::Fixed(_),
                ..
            }) => {
                let takes_b = self.compare_ints(cc, b, a)?;
                let chosen = self.builder.ins().select(takes_b, b, a);
                // As the runtime's, the result holds a reference of its own.
                self.retain(chosen, Kind::Int);
                Ok(Some(chosen))
            }
            Some(
                ty @ Type::Base {
                    base: Base::Param(_),
                    ..
                },
            ) => {
                let desc = self.descriptor(ty, Constraint::Ord, env)?;
                let slow = self.tagged_integers(desc, a, b);
                let done = self.join();
                // Two tagged words, which hold no reference.
                let takes_b = self.builder.ins().icmp(cc, b, a);
                let chosen = self.builder.ins().select(takes_b, b, a);
                self.builder.ins().jump(done, &[chosen.into()]);

                self.builder.switch_to_block(slow);
                let chosen = self.call(runtime, &[desc, a, b])?;
                self.builder.ins().jump(done, &[chosen.into()]);

                self.builder.switch_to_block(done);
                self.param(done).map(Some)
            }
            Some(_) => Ok(None),
        }
    }

    fn prim(
        &mut self,
        prim: Prim,
        args: &[(Value, Kind)],
        width: Width,
        span: Span,
    ) -> Result<Value, CodegenError> {
        let first = args.first().copied();
        let second = args.get(1).copied();
        let operand = |i: Option<(Value, Kind)>| {
            i.ok_or_else(|| internal(format!("`{}` lacks an operand", prim.as_str())))
        };
        // An `F64` or an `F32` reaches only its own operations, equality, interpolation and
        // `to_decimal`: integer arithmetic or a word comparison on its handle would compute on
        // an address.
        if !matches!(
            prim,
            Prim::Float(_)
                | Prim::Float32(_)
                | Prim::Eq
                | Prim::Ne
                | Prim::ToText
                | Prim::Decimal(una_core::DecimalOp::FromF64(_) | una_core::DecimalOp::FromF32(_))
        ) && args
            .iter()
            .any(|(_, kind)| matches!(kind, Kind::F64 | Kind::F32))
        {
            return Err(internal(format!("`{}` on a float", prim.as_str())));
        }
        match prim {
            // A conversion keeps the value: a narrowing one carries an `overflow` obligation that
            // proves it fits (`spec/18 §4`), and its range is tested all the same, as the
            // interpreter tests it (#2461).
            Prim::Convert(target) => {
                let (a, kind) = operand(first)?;
                // `to_int()` on a type parameter needs its type descriptor (`spec/20 §7`).
                if kind == Kind::Any {
                    return Err(unsupported("`to_int()` on a type parameter (spec/20 §7)"));
                }
                if let Some(int) = target {
                    self.convert_test(a, int, span)?;
                }
                self.retain(a, kind);
                Ok(a)
            }
            // Lowered with their arguments' ownership, in `rhs`.
            Prim::Map(op) => Err(internal(format!("map `{}` out of place", op.as_str()))),
            // Every operation of `F64` is the runtime's, over boxed values (ADR 0114 rule 9.6):
            // the same routines of `una-core` as the interpreter's, so the bits agree.
            Prim::Float(op) => {
                let code = una_core::FloatOp::ALL
                    .iter()
                    .position(|x| *x == op)
                    .and_then(|i| i64::try_from(i).ok())
                    .ok_or_else(|| internal("an unknown operation of `F64`"))?;
                let code = self.builder.ins().iconst(types::I64, code);
                let zero = self.builder.ins().iconst(types::I64, 0);
                let word = |i: usize| args.get(i).map_or(zero, |(value, _)| *value);
                let (a, b, c) = (word(0), word(1), word(2));
                self.call("una_rt_f64_op", &[code, a, b, c])
            }
            // The shape functions of a dense value (`spec/29 §17`, ADR 0120 rules 33 and 38), by
            // the runtime: an axis's length, -1 for the rank, -2 for the number of elements. An
            // `Lu[T]` of size n holds n + 1 rows of n, so its size is its columns.
            Prim::Shape(fun) => {
                let (a, _) = operand(first)?;
                let axis = match fun {
                    una_core::ShapeFun::Rows => 0,
                    una_core::ShapeFun::Columns | una_core::ShapeFun::Size => 1,
                    una_core::ShapeFun::Rank => -1,
                    una_core::ShapeFun::Count => -2,
                };
                let axis = self.builder.ins().iconst(types::I64, axis);
                self.call("una_rt_dense_shape", &[a, axis])
            }
            // Every operation of `Decimal` is the runtime's, on coefficients, with the
            // operation's static scales, its conversions with `F64` on boxed values and with
            // `F32` on tagged words (`spec/29 §16`).
            Prim::Decimal(op) => {
                let (index, packed) = op.code();
                let mut words = vec![
                    self.builder.ins().iconst(types::I64, index),
                    self.builder.ins().iconst(types::I64, packed),
                ];
                // `to_text` and `json_decimal` take one operand: the second word is their
                // site, where a text that does not fit the memory budget aborts the run
                // (`spec/11 §7`, #1223); a task stopped by it stops after the call.
                let writes = matches!(
                    op,
                    una_core::DecimalOp::ToText(_) | una_core::DecimalOp::ToJson(_)
                );
                // `rescale_exact`, which takes one operand, aborts at its site when it would drop
                // a nonzero digit, which its precondition excludes (#2461): the second word is
                // that site, and a task stopped by it stops after the call.
                let rescales = matches!(op, una_core::DecimalOp::RescaleExact(..));
                // A zero divisor, which the `division` obligation excludes, aborts as in the
                // interpreter (#2461): a decimal is zero when its coefficient is.
                if matches!(
                    op,
                    una_core::DecimalOp::Divide(..) | una_core::DecimalOp::Remainder(..)
                ) {
                    let divisor = operand(second)?.0;
                    self.fault_on_zero(divisor, una_core::Fault::DecimalByZero, span);
                }
                for i in 0..3 {
                    words.push(match args.get(i) {
                        Some((word, _)) => *word,
                        None if (writes || rescales) && i == 1 => self.site(span),
                        None => self.builder.ins().iconst(types::I64, 1),
                    });
                }
                let value = self.call("una_rt_decimal", &words)?;
                if writes || rescales {
                    return self.stopped_after(value);
                }
                Ok(value)
            }
            // Lowered with their receiver's ownership, in `rhs`.
            Prim::Seq(_)
            | Prim::Set(_)
            | Prim::HashMap(_)
            | Prim::HashSet(_)
            | Prim::Priority(_)
            | Prim::BitSet(_) => Err(internal(format!(
                "collection `{}` out of place",
                prim.as_str()
            ))),
            // The operations of `F32`, over its tagged words (ADR 0120 rules 9 and 10): the
            // routines of `una_core::float32`, as in the interpreter.
            Prim::Float32(op) => {
                let code = una_core::FloatOp::ALL
                    .iter()
                    .position(|x| *x == op)
                    .and_then(|i| i64::try_from(i).ok())
                    .ok_or_else(|| internal("an unknown operation of `F32`"))?;
                let code = self.builder.ins().iconst(types::I64, code);
                let zero = self.builder.ins().iconst(types::I64, 0);
                let word = |i: usize| args.get(i).map_or(zero, |(value, _)| *value);
                let (a, b, c) = (word(0), word(1), word(2));
                self.call("una_rt_f32_op", &[code, a, b, c])
            }
            Prim::Fixed(op, int) => {
                let a = operand(first)?.0;
                let b = match second {
                    Some((b, _)) => b,
                    None => self.builder.ins().iconst(types::I64, 1),
                };
                // A shift by an amount outside the width, which a precondition excludes, aborts
                // as in the interpreter (#2461).
                if op.shift() {
                    let inside = self.small_in(b, 0, i128::from(int.bits()) - 1);
                    self.fault_unless(inside, una_core::Fault::Shift(op, int), Some(b), span);
                }
                let op = una_core::FixedOp::ALL
                    .iter()
                    .position(|x| *x == op)
                    .and_then(|i| i64::try_from(i).ok())
                    .ok_or_else(|| internal("an unknown fixed-width method"))?;
                let int = una_core::IntType::ALL
                    .iter()
                    .position(|x| *x == int)
                    .and_then(|i| i64::try_from(i).ok())
                    .ok_or_else(|| internal("an unknown fixed-width type"))?;
                let op = self.builder.ins().iconst(types::I64, op);
                let int = self.builder.ins().iconst(types::I64, int);
                self.call("una_rt_fixed", &[op, int, a, b])
            }
            // A fixed-width result is tested against its type's range after the operation
            // (`Lowerer::overflow_test`, #2482), so the operation computes it exactly: the
            // unchecked machine operation only where any two operands of the type give a result
            // in the tagged range.
            Prim::Add | Prim::Sub | Prim::Mul => {
                let (a, b) = (operand(first)?.0, operand(second)?.0);
                let result = if width.operands
                    && width.result
                    && width.fixed.is_none_or(|int| exact_in_tagged(prim, int))
                {
                    self.unchecked(prim, a, b)
                } else {
                    self.arithmetic(prim, a, b)?
                };
                self.overflow_test(result, prim, width, span)
            }
            // A zero divisor, which the `division` obligation excludes, aborts as in the
            // interpreter: the zero-divisor test stays in every build (ADR 0112, #2461).
            Prim::Div => {
                let (a, b) = (operand(first)?.0, operand(second)?.0);
                self.fault_on_zero(b, una_core::Fault::Div, span);
                let result = self.call("una_rt_int_div", &[a, b])?;
                self.overflow_test(result, prim, width, span)
            }
            // On a dividend proven non-negative, RB-7's defined form (ADR 0106, #1983): the
            // unsigned remainder of the untagged words, with no sign correction and no runtime
            // call ([`unsigned_remainder_word`]). The zero-divisor test and the range test of a
            // fixed-width result stay.
            Prim::Mod => {
                let (a, b) = (operand(first)?.0, operand(second)?.0);
                self.fault_on_zero(b, una_core::Fault::Mod, span);
                let result = match width.unsigned_remainder {
                    Some(divisor) => unsigned_remainder_word(&mut self.builder, a, b, divisor),
                    None => self.call("una_rt_int_mod", &[a, b])?,
                };
                self.overflow_test(result, prim, width, span)
            }
            Prim::Neg => {
                let a = operand(first)?.0;
                let result = self.call("una_rt_int_neg", &[a])?;
                self.overflow_test(result, prim, width, span)
            }
            Prim::Not => {
                let a = operand(first)?.0;
                let flag = not_word(&mut self.builder, a);
                Ok(self.flag(flag))
            }
            Prim::Eq | Prim::Ne | Prim::Lt | Prim::Le | Prim::Gt | Prim::Ge => {
                let (a, kind) = operand(first)?;
                let b = operand(second)?.0;
                let cc = match prim {
                    Prim::Eq => IntCC::Equal,
                    Prim::Ne => IntCC::NotEqual,
                    Prim::Lt => IntCC::SignedLessThan,
                    Prim::Le => IntCC::SignedLessThanOrEqual,
                    Prim::Gt => IntCC::SignedGreaterThan,
                    _ => IntCC::SignedGreaterThanOrEqual,
                };
                let equality = matches!(prim, Prim::Eq | Prim::Ne);
                match kind {
                    Kind::Int if width.operands => {
                        // Both are tagged words, which order as their integers.
                        let flag = self.builder.ins().icmp(cc, a, b);
                        Ok(self.flag(flag))
                    }
                    Kind::Int => self.compare_ints(cc, a, b),
                    Kind::Bool | Kind::Unit => {
                        let flag = self.builder.ins().icmp(cc, a, b);
                        Ok(self.flag(flag))
                    }
                    Kind::Text if !equality => {
                        let order = self.call("una_rt_text_compare", &[a, b])?;
                        let flag = self.builder.ins().icmp_imm_s(cc, order, 0);
                        Ok(self.flag(flag))
                    }
                    // Variants order by their position in the kind (`spec/03 §1`).
                    Kind::Data if !equality => {
                        let (x, y) = (self.tag(a)?, self.tag(b)?);
                        let flag = self.builder.ins().icmp(cc, x, y);
                        Ok(self.flag(flag))
                    }
                    _ if equality => {
                        // `equal` is 1 when equal; as an order, 0 when equal. It compares within
                        // the memory budget, at the comparison's site (#815).
                        let equal = self.set("una_rt_equal_at", &[a, b], span)?;
                        let order = self.builder.ins().bxor_imm_s(equal, 1);
                        let flag = self.builder.ins().icmp_imm_s(cc, order, 0);
                        Ok(self.flag(flag))
                    }
                    _ => Err(unsupported("this comparison")),
                }
            }
            Prim::Len => {
                let (a, kind) = operand(first)?;
                match kind {
                    Kind::Text => self.call("una_rt_text_len", &[a]),
                    Kind::List => self.call("una_rt_list_len", &[a]),
                    Kind::Map => self.call("una_rt_map_len", &[a]),
                    // An array's length, its one axis (`spec/29 §17`).
                    Kind::Dense => {
                        let axis = self.builder.ins().iconst(types::I64, 0);
                        self.call("una_rt_dense_shape", &[a, axis])
                    }
                    // O(1) for every collection with a native layout (`spec/28`).
                    Kind::Coll => self.call("una_rt_collection_len", &[a]),
                    _ => Err(unsupported("this length")),
                }
            }
            // The text is made once, with no intermediate text: the runtime sizes all the parts,
            // reserves the whole text against the memory budget at the interpolation and
            // allocates it once (`spec/11 §7`, #3229, #3444), as the interpreter does. A refused
            // text is 0, which stops the task there. O(n + total bytes) for n parts.
            Prim::Concat => match args {
                [] => {
                    let empty = self.literal("una_rt_text_literal", "")?;
                    self.retain(empty, Kind::Text);
                    Ok(empty)
                }
                [(text, _)] => {
                    self.retain(*text, Kind::Text);
                    Ok(*text)
                }
                [(a, _), (b, _)] => {
                    let site = self.site(span);
                    let joined = self.call("una_rt_text_concat", &[site, *a, *b])?;
                    self.stop_if_refused(joined);
                    Ok(joined)
                }
                // Three parts or more reach the runtime in a list of them, which the run
                // releases before a refused text stops the task.
                _ => {
                    let site = self.site(span);
                    let parts = self.call("una_rt_list", &[])?;
                    for &(part, _) in args {
                        self.runtime("una_rt_push", &[parts, part]);
                    }
                    let joined = self.call("una_rt_text_concat_all", &[site, parts])?;
                    self.release(parts, Kind::List);
                    self.stop_if_refused(joined);
                    Ok(joined)
                }
            },
            Prim::ToText => {
                let (a, kind) = operand(first)?;
                match kind {
                    // At its site, where a text that does not fit the memory budget aborts the
                    // run (`spec/11 §7`, #1223).
                    Kind::Int => {
                        let site = self.site(span);
                        let text = self.call("una_rt_int_text", &[site, a])?;
                        self.stopped_after(text)
                    }
                    Kind::Bool => self.call("una_rt_bool_text", &[a]),
                    Kind::F64 => {
                        let code = una_core::FloatOp::ALL
                            .iter()
                            .position(|x| *x == una_core::FloatOp::ToText)
                            .and_then(|i| i64::try_from(i).ok())
                            .ok_or_else(|| internal("an unknown operation of `F64`"))?;
                        let code = self.builder.ins().iconst(types::I64, code);
                        let zero = self.builder.ins().iconst(types::I64, 0);
                        self.call("una_rt_f64_op", &[code, a, zero, zero])
                    }
                    Kind::F32 => {
                        let code = una_core::FloatOp::ALL
                            .iter()
                            .position(|x| *x == una_core::FloatOp::ToText)
                            .and_then(|i| i64::try_from(i).ok())
                            .ok_or_else(|| internal("an unknown operation of `F32`"))?;
                        let code = self.builder.ins().iconst(types::I64, code);
                        let zero = self.builder.ins().iconst(types::I64, 0);
                        self.call("una_rt_f32_op", &[code, a, zero, zero])
                    }
                    Kind::Text => {
                        self.retain(a, Kind::Text);
                        Ok(a)
                    }
                    _ => Err(unsupported("this value as text")),
                }
            }
        }
    }

    /// Whether the word `a` is a small integer of `[least, greatest]` ([`small_in_word`]).
    fn small_in(&mut self, a: Value, least: i128, greatest: i128) -> Value {
        small_in_word(&mut self.builder, a, least, greatest)
    }

    /// The method `op` of `spec/18 §5` on operands of `int`, any fixed-width type (`I64` and `U64`
    /// since #3320), outside `exact` code (ADR 0107 rules 1 and 4, P1): computed raw by
    /// [`fixed_raw`], with no runtime call, and returned as its canonical word
    /// ([`Lowerer::boxed`]), which the [`Lowerer::raw`] map ties to the raw result. A shift's
    /// amount, an `Int` word, is tested first, as before: outside `0` to `w - 1` the run aborts at
    /// `span` with the interpreter's message (#2461). O(1): a few instructions and no branch past
    /// that test.
    fn fixed_inline(
        &mut self,
        op: una_core::FixedOp,
        int: una_core::IntType,
        args: &[Atom],
        env: &Env,
        span: Span,
    ) -> Result<Value, CodegenError> {
        let [receiver, rest @ ..] = args else {
            return Err(internal(format!("`{}` lacks its receiver", op.as_str())));
        };
        let second = if op.shift() {
            let amount = rest
                .first()
                .ok_or_else(|| internal(format!("`{}` lacks its amount", op.as_str())))?;
            let (amount, _) = self.atom(amount, env)?;
            // A shift by an amount outside the width, which a precondition excludes, aborts
            // as in the interpreter (#2461).
            let inside = self.small_in(amount, 0, i128::from(int.bits()) - 1);
            self.fault_unless(inside, una_core::Fault::Shift(op, int), Some(amount), span);
            let amount = self.builder.ins().sshr_imm_s(amount, 1);
            Some(self.raw_value(amount))
        } else {
            match rest.first() {
                Some(operand) => Some(self.raw_operand(operand, int, env)?),
                None => None,
            }
        };
        let a = self.raw_operand(receiver, int, env)?;
        let b = match second {
            Some(b) => b,
            None if op == una_core::FixedOp::BitNot => a,
            None => return Err(internal(format!("`{}` lacks its operand", op.as_str()))),
        };
        let value = fixed_raw(&mut self.builder, op, int, a, b);
        Ok(self.boxed(value, int))
    }

    /// `value`, recorded as a raw value of the body ([`Lowerer::raw_values`]): the one path by
    /// which the lowering makes a raw value that another instruction reads as an integer of a
    /// fixed-width type, or that the [`Lowerer::raw`] map holds. O(1).
    fn raw_value(&mut self, value: Value) -> Value {
        self.raw_values.insert(value);
        value
    }

    /// Whether a fixed-width type here is a proof that a value fits it: outside `exact` code
    /// and outside a word-only entry ([`Body::word_only`]). Only there does the lowering hold
    /// a value raw (ADR 0107 rules 1 and 4), or take a machine-width shortcut on its word.
    fn trusted(&self) -> bool {
        !self.exact && !self.word_only
    }

    /// The canonical word of `value`, a raw value of `int`, the tagged integer `(value << 1) |
    /// 1`, which the [`Lowerer::raw`] map ties to `value`: a value of a type of 32 bits or
    /// fewer always fits a tagged word, so its boxing never allocates (`spec/18 §7`). Two
    /// instructions, which the mid-end removes when no word use reads the word; each word use
    /// tests its range first ([`Lowerer::atom`]).
    ///
    /// For `I64` and `U64` (#3320) the word is [`Lowerer::box_wide`]'s, which allocates a
    /// promoted `Int` for a value past the tagged range: such a word may be a handle, so the
    /// scope owns it as any `Int` word, and its word uses are not tested.
    fn boxed(&mut self, value: Value, int: una_core::IntType) -> Value {
        // A binder that no word use reads holds the raw value itself, with no word (#3320).
        if wide(int) && std::mem::take(&mut self.wordless_next) {
            return self.bare(value, RawTy::Int(int));
        }
        let value = self.raw_value(value);
        let word = if wide(int) {
            self.box_wide(value, int)
        } else {
            let twice = self.builder.ins().ishl_imm_s(value, 1);
            self.builder.ins().bor_imm_s(twice, 1)
        };
        self.raw.insert(word, Raw { value, int });
        word
    }

    /// `value`, a raw value of `I64` or `U64`, as what a binder of [`Lowerer::wordless`] holds
    /// (#3320): the raw value itself, its own key in the [`Lowerer::raw`] map, with no word and
    /// no reference. A value of the code has one type there, so a conversion between the two
    /// types, which keeps the bits, gives the new binder a value of its own. A raw `F64`
    /// (#3336) is itself, known by its register's type. O(log n).
    fn bare(&mut self, value: Value, raw: RawTy) -> Value {
        let RawTy::Int(int) = raw else {
            let value = self.raw_value(value);
            self.wordless_values.insert(value);
            return value;
        };
        let value = match self.raw.get(&value) {
            Some(known) if known.int != int => self.builder.ins().iadd_imm_s(value, 0),
            _ => value,
        };
        let value = self.raw_value(value);
        self.raw.insert(value, Raw { value, int });
        self.wordless_values.insert(value);
        value
    }

    /// Releases `word`, owned, once its raw value of type `raw` is read: the word of an `I64`
    /// or a `U64`, which may be a promoted `Int` (#3320), or of an `F64` (#3336). That of any
    /// other raw type is a small integer or a `Bool`, and a raw value is no word: neither holds
    /// a reference.
    fn release_unboxed(&mut self, word: Value, raw: RawTy) {
        if raw.is_64_bits() {
            self.release(word, raw.kind());
        }
    }

    /// `value`, a raw value of `int` in its machine type, in the 64 bits it has in a body (ADR
    /// 0107 rule 7 item 1, P2b of #3319): sign- or zero-extended, or as it is (#3320). O(1).
    fn widened(&mut self, value: Value, int: una_core::IntType) -> Value {
        if wide(int) {
            value
        } else if int.signed() {
            self.builder.ins().sextend(types::I64, value)
        } else {
            self.builder.ins().uextend(types::I64, value)
        }
    }

    /// `value`, a raw value of `raw` in the 64 bits it has in a body, in its machine type
    /// ([`RawTy::machine`]), the converse of [`Lowerer::widened`]. O(1).
    fn narrowed(&mut self, value: Value, raw: RawTy) -> Value {
        if raw.is_64_bits() {
            value
        } else {
            self.builder.ins().ireduce(raw.machine(), value)
        }
    }

    /// The canonical word of `value`, a raw value of `I64` or `U64` (ADR 0107 rule 4, "Boxing
    /// is canonical", #3320), owned: the tagged word when the integer lies in the tagged range,
    /// `[-2^62, 2^62 - 1]`, else, on a cold path, a promoted `Int` that the runtime allocates
    /// (`una_rt_box_i64` or `una_rt_box_u64`, through `values::int_word`, the one maker of an
    /// `Int` object). So a boxed raw value and the same integer computed as an `Int` are the
    /// same word, and equality, ordering and map keys agree between them. O(1): a test and a
    /// branch, and one allocation past the tagged range only.
    fn box_wide(&mut self, value: Value, int: una_core::IntType) -> Value {
        let fits = if int.signed() {
            let twice = self.builder.ins().ishl_imm_s(value, 1);
            let back = self.builder.ins().sshr_imm_s(twice, 1);
            self.builder.ins().icmp(IntCC::Equal, back, value)
        } else {
            let greatest = i64::try_from(TAGGED.1).unwrap_or(i64::MAX);
            self.builder
                .ins()
                .icmp_imm_s(IntCC::UnsignedLessThanOrEqual, value, greatest)
        };
        let tagged = self.builder.create_block();
        let promoted = self.builder.create_block();
        let done = self.builder.create_block();
        let boxed = self.builder.append_block_param(done, types::I64);
        self.builder.ins().brif(fits, tagged, &[], promoted, &[]);
        self.builder.switch_to_block(tagged);
        let twice = self.builder.ins().ishl_imm_s(value, 1);
        let word = self.builder.ins().bor_imm_s(twice, 1);
        self.builder.ins().jump(done, &[word.into()]);
        self.builder.switch_to_block(promoted);
        self.builder.set_cold_block(promoted);
        let name = if int.signed() {
            "una_rt_box_i64"
        } else {
            "una_rt_box_u64"
        };
        let id = self.emitter.runtime.get(name).copied();
        let word = match id {
            Some(id) => {
                let callee = self
                    .emitter
                    .module
                    .declare_func_in_func(id, self.builder.func);
                let call = self.builder.ins().call(callee, &[value]);
                self.boxings.insert(call);
                self.builder.inst_results(call).first().copied()
            }
            None => None,
        };
        // An unimported boxing is a build of the runtime table without it: never reached at
        // run time, so the branch traps instead of computing a wrong word.
        match word {
            Some(word) => {
                self.builder.ins().jump(done, &[word.into()]);
            }
            None => {
                self.builder.ins().trap(TRAP);
            }
        }
        self.builder.switch_to_block(done);
        boxed
    }

    /// The raw value of the integer word `word` of `I64` or `U64` (ADR 0107 rule 4, #3320):
    /// the untag of a small integer of the range, else, on a cold path, the runtime's test that
    /// the word is an integer of the range (`una_rt_int_fits`), then its 64 bits
    /// (`una_rt_int_bits`), read from the promoted `Int`. A word outside the range, which the
    /// type system rules out, is the internal fault of generated code: never truncated (rule 4,
    /// "Unboxing never truncates"). O(1); two calls past the tagged range only.
    fn unbox_wide(&mut self, word: Value, int: una_core::IntType) -> Result<Value, CodegenError> {
        let small = self.small_in(word, int.least(), int.greatest());
        let tagged = self.builder.create_block();
        let promoted = self.builder.create_block();
        let done = self.join();
        self.builder.ins().brif(small, tagged, &[], promoted, &[]);
        self.builder.switch_to_block(tagged);
        let untagged = self.builder.ins().sshr_imm_s(word, 1);
        self.builder.ins().jump(done, &[untagged.into()]);
        self.builder.switch_to_block(promoted);
        self.builder.set_cold_block(promoted);
        let index = una_core::IntType::ALL
            .iter()
            .position(|x| *x == int)
            .and_then(|i| i64::try_from(i).ok())
            .ok_or_else(|| internal("an unknown fixed-width type"))?;
        let index = self.builder.ins().iconst(types::I64, index);
        let fits = self.call("una_rt_int_fits", &[word, index])?;
        self.builder.ins().trapz(fits, TRAP);
        let bits = self.call("una_rt_int_bits", &[word])?;
        self.builder.ins().jump(done, &[bits.into()]);
        self.builder.switch_to_block(done);
        let value = self.param(done)?;
        Ok(self.raw_value(value))
    }

    /// `op` of `F64` on `args` computed raw, inline, in a float register (ADR 0107 rules 1 and 4
    /// and its note of 2026-10-16, ADR 0114 rules 5, 6.1 and 9.4, #3336), or `None` for the
    /// runtime's path (`una_rt_f64_op`). The caller lowers it only in trusted code.
    ///
    /// - The operations of [`raw_float_op`]: `+`, `-`, `*`, `/`, unary `-`, `abs` and `sqrt`,
    ///   each one IEEE 754 instruction in roundTiesToEven, the routine's result, then made
    ///   canonical ([`Lowerer::canonical_f64`]), so every raw `F64` the lowering holds is
    ///   canonical and every store of it is too (rule 6.1); `==` and `!=` on the bits, `<`,
    ///   `<=`, `>` and `>=` on the totalOrder key of the bits (rule 9.4), `is_nan`, and
    ///   `to_bits`, whose `U64` is boxed as any raw `U64` ([`Lowerer::boxed`]).
    /// - An operand is raw when it is a literal, a raw value of [`Lowerer::floats`] or a
    ///   binder of [`Lowerer::wordless`]; any other is a word, unboxed by
    ///   `una_rt_f64_bits` once per operation.
    /// - An `F64` result is boxed by `una_rt_box_f64`, one allocation, as the runtime's path
    ///   allocates one, unless its binder is wordless: then it is never boxed.
    /// - The raw path is taken when it does no more work than the runtime's path, counting each
    ///   runtime call and each allocation as one: that path is one call, which allocates for an
    ///   `F64` result. So a comparison of two words, or an `F64` result of two words that is
    ///   boxed, stays on the runtime's path. A wordless operand or binder is always raw: its
    ///   value has no word for the runtime's path to read.
    ///
    /// O(1): a few instructions, at most two unboxing calls and one boxing call.
    fn float_raw(
        &mut self,
        op: una_core::FloatOp,
        args: &[Atom],
        env: &Env,
    ) -> Result<Option<Value>, CodegenError> {
        use una_core::FloatOp;
        if !raw_float_op(op) {
            return Ok(None);
        }
        let float_result = raw_float_result(op);
        let arity = if matches!(
            op,
            FloatOp::Neg | FloatOp::Abs | FloatOp::Sqrt | FloatOp::IsNan | FloatOp::ToBits
        ) {
            1
        } else {
            2
        };
        if args.len() != arity {
            return Err(internal(format!(
                "`{}` takes {arity} operands, not {}",
                op.as_str(),
                args.len()
            )));
        }
        let wordless = float_result && std::mem::take(&mut self.wordless_next);
        let mut words: Vec<Value> = Vec::new();
        let mut forced = wordless;
        for arg in args {
            match arg {
                Atom::F64(_) => {}
                Atom::Var(name) => {
                    let (value, _) = env
                        .get(name.as_str())
                        .ok_or_else(|| internal(format!("`{name}` is not bound")))?;
                    if self.wordless_values.contains(*value) {
                        forced = true;
                    } else if !self.floats.contains_key(value) && !words.contains(value) {
                        words.push(*value);
                    }
                }
                _ => return Err(internal(format!("`{}` on a non-float", op.as_str()))),
            }
        }
        let boxings = usize::from(float_result && !wordless);
        let allocations = usize::from(float_result);
        if !forced && words.len() + boxings > 1 + allocations {
            return Ok(None);
        }
        // Each word operand is unboxed once, even when it is both operands.
        let mut unboxed: Vec<(Value, Value)> = Vec::new();
        let mut operands = Vec::with_capacity(args.len());
        for arg in args {
            let operand = self.float_operand(arg, env, &mut unboxed)?;
            // The measurement's `every` mode (ADR 0114 rule 6.1): no operand counts as
            // canonical by construction, a literal or a value loaded from memory included.
            let operand = if canonical_mode() == Canonical::Every {
                self.canonical_f64(operand)
            } else {
                operand
            };
            operands.push(operand);
        }
        let a = *operands
            .first()
            .ok_or_else(|| internal(format!("`{}` lacks its operand", op.as_str())))?;
        let b = operands.get(1).copied().unwrap_or(a);
        let ins = self.builder.ins();
        let result = match op {
            FloatOp::Add => Some(ins.fadd(a, b)),
            FloatOp::Sub => Some(ins.fsub(a, b)),
            FloatOp::Mul => Some(ins.fmul(a, b)),
            FloatOp::Div => Some(ins.fdiv(a, b)),
            FloatOp::Neg => Some(ins.fneg(a)),
            FloatOp::Abs => Some(ins.fabs(a)),
            FloatOp::Sqrt => Some(ins.sqrt(a)),
            _ => None,
        };
        if let Some(result) = result {
            let raw = self.canonical_f64(result);
            let raw = self.raw_value(raw);
            if wordless {
                return Ok(Some(self.bare(raw, RawTy::F64)));
            }
            return self.boxed_float(raw).map(Some);
        }
        // Every operand is canonical: a literal made so, a stored `F64` (rule 6.1) or a raw
        // result made canonical above. So `==` on the bits is identity (rule 5.1).
        let flag = match op {
            FloatOp::IsNan => self.builder.ins().fcmp(FloatCC::Unordered, a, a),
            FloatOp::Eq | FloatOp::Ne => {
                let (x, y) = (self.float_bits(a), self.float_bits(b));
                let cc = if op == FloatOp::Eq {
                    IntCC::Equal
                } else {
                    IntCC::NotEqual
                };
                self.builder.ins().icmp(cc, x, y)
            }
            FloatOp::Lt | FloatOp::Le | FloatOp::Gt | FloatOp::Ge => {
                let (x, y) = (self.total_order_key(a), self.total_order_key(b));
                let cc = match op {
                    FloatOp::Lt => IntCC::SignedLessThan,
                    FloatOp::Le => IntCC::SignedLessThanOrEqual,
                    FloatOp::Gt => IntCC::SignedGreaterThan,
                    _ => IntCC::SignedGreaterThanOrEqual,
                };
                self.builder.ins().icmp(cc, x, y)
            }
            FloatOp::ToBits => {
                let bits = self.float_bits(a);
                return Ok(Some(self.boxed(bits, una_core::IntType::U64)));
            }
            _ => return Err(internal(format!("`{}` is not raw", op.as_str()))),
        };
        Ok(Some(self.flag(flag)))
    }

    /// The word of `raw`, a canonical raw `F64`: a new boxed `F64`, owned (`una_rt_box_f64`),
    /// which [`Lowerer::floats`] ties to `raw` (#3336). O(1), one allocation.
    fn boxed_float(&mut self, raw: Value) -> Result<Value, CodegenError> {
        // The measurement's `every` mode canonicalizes again at the store.
        let stored = if canonical_mode() == Canonical::Every {
            self.canonical_f64(raw)
        } else {
            raw
        };
        let bits = self.float_bits(stored);
        let word = self.call("una_rt_box_f64", &[bits])?;
        self.floats.insert(word, raw);
        Ok(word)
    }

    /// The raw value of `atom` where a raw value of 64 bits or less goes, of type `raw`: an
    /// integer's ([`Lowerer::raw_operand`]) or an `F64`'s ([`Lowerer::float_operand`], #3336).
    fn raw_atom(&mut self, atom: &Atom, raw: RawTy, env: &Env) -> Result<Value, CodegenError> {
        match raw {
            RawTy::Int(int) => self.raw_operand(atom, int, env),
            RawTy::F64 => self.float_operand(atom, env, &mut Vec::new()),
            RawTy::Bool => Err(internal("a `Bool` is its word, never a raw item")),
        }
    }

    /// The raw `F64` of the operand `atom` of [`Lowerer::float_raw`], or of a position that
    /// takes an `F64` raw: a literal's constant, a wordless binder's value, the raw value beside
    /// a word in [`Lowerer::floats`], or the unboxing of a word by `una_rt_f64_bits`, which
    /// `unboxed` keeps for the operation's other operand. O(1).
    fn float_operand(
        &mut self,
        atom: &Atom,
        env: &Env,
        unboxed: &mut Vec<(Value, Value)>,
    ) -> Result<Value, CodegenError> {
        let name = match atom {
            Atom::F64(bits) => return Ok(self.float_literal(*bits)),
            Atom::Var(name) => name,
            _ => return Err(internal("an `F64` operand that is no float")),
        };
        let (word, _) = env
            .get(name.as_str())
            .ok_or_else(|| internal(format!("`{name}` is not bound")))?;
        let word = *word;
        if self.wordless_values.contains(word) {
            if self.builder.func.dfg.value_type(word) != types::F64 {
                return Err(internal(format!(
                    "the raw value of `{name}` is not an `F64` register"
                )));
            }
            return Ok(word);
        }
        if let Some((_, raw)) = unboxed.iter().find(|(w, _)| *w == word) {
            return Ok(*raw);
        }
        let raw = self.unboxed_float(word)?;
        unboxed.push((word, raw));
        Ok(raw)
    }

    /// The raw `F64` of `word`: the raw value beside it in [`Lowerer::floats`], else the
    /// unboxing of the boxed `F64` by `una_rt_f64_bits`, which leaves its reference where it
    /// is. The word is canonical (ADR 0114 rule 6.1), and so is its raw value. O(1).
    fn unboxed_float(&mut self, word: Value) -> Result<Value, CodegenError> {
        if let Some(raw) = self.floats.get(&word) {
            return Ok(*raw);
        }
        let bits = self.call("una_rt_f64_bits", &[word])?;
        let raw = self
            .builder
            .ins()
            .bitcast(types::F64, MemFlagsData::new(), bits);
        Ok(self.raw_value(raw))
    }

    /// The raw constant of the float literal of `bits`, canonical (ADR 0114 rule 6.1). O(1).
    fn float_literal(&mut self, bits: u64) -> Value {
        let bits = una_core::float::from_bits(bits).to_bits();
        let raw = self.builder.ins().f64const(Ieee64::with_bits(bits));
        self.raw_value(raw)
    }

    /// `x`, a raw `F64`, with a NaN replaced by the canonical NaN, `0x7FF8000000000000` (ADR
    /// 0114 rule 6.1): an unordered compare of `x` with itself and a select. O(1). Only in a
    /// measurement build ([`Canonical`]) may the mode `none` skip it.
    fn canonical_f64(&mut self, x: Value) -> Value {
        if canonical_mode() == Canonical::None {
            return x;
        }
        let nan = self.builder.ins().fcmp(FloatCC::Unordered, x, x);
        let canonical = self
            .builder
            .ins()
            .f64const(Ieee64::with_bits(una_core::float::CANONICAL_NAN));
        self.builder.ins().select(nan, canonical, x)
    }

    /// The 64 bits of the raw `F64` `x`, as an integer. O(1).
    fn float_bits(&mut self, x: Value) -> Value {
        self.builder
            .ins()
            .bitcast(types::I64, MemFlagsData::new(), x)
    }

    /// The totalOrder key of the canonical raw `F64` `x` (ADR 0114 rule 9.4): its bits with
    /// every bit but the sign flipped when the sign is set, which compare as signed integers in
    /// the order of IEEE 754 totalOrder (Rust's `f64::total_cmp`). O(1): four instructions.
    fn total_order_key(&mut self, x: Value) -> Value {
        let bits = self.float_bits(x);
        let sign = self.builder.ins().sshr_imm_s(bits, 63);
        let mask = self.builder.ins().ushr_imm_s(sign, 1);
        self.builder.ins().bxor(bits, mask)
    }

    /// The raw value of type `int` that `atom` names, when the lowering holds one: a
    /// binding of a word in the [`Lowerer::raw`] map, of that type.
    fn raw_of(&self, atom: &Atom, env: &Env, int: una_core::IntType) -> Option<Raw> {
        let Atom::Var(name) = atom else {
            return None;
        };
        let (word, _) = env.get(name.as_str())?;
        self.raw.get(word).copied().filter(|raw| raw.int == int)
    }

    /// The raw type of `atom`'s binding: a fixed-width type, refined or not (`I64` and `U64`
    /// since #3320); `None` for a literal and for every other type.
    fn raw_int_of(&self, atom: &Atom, env: &Env) -> Option<una_core::IntType> {
        let Atom::Var(name) = atom else {
            return None;
        };
        env.get(name.as_str()).and_then(|(_, ty)| raw_int(ty))
    }

    /// `prim` on `args` computed raw, inline, with no runtime call (ADR 0107 rules 1 and 4, P2a
    /// of #3319, #3351), or `None` for the word path. The caller lowers it only in trusted code
    /// ([`Lowerer::trusted`]), so a `checked` predicate or a reflect body, which computes
    /// exactly, never reaches it.
    ///
    /// - `+`, `-` and `*` on a type of 32 bits or fewer, when an operand is raw: each operand's
    ///   raw value ([`Lowerer::raw_operand`]), the operation in 64 bits, where it is exact (a
    ///   product of two `I32` values is at most `2^62` in magnitude, one of two `U32` values is
    ///   below `2^64` read unsigned), then the `overflow` test of `spec/18 §3` against the
    ///   type's range ([`raw_fits`]): outside it, the run aborts at `span` with U8001 and the
    ///   interpreter's message. When both operands are words, the word path stays: an unchecked
    ///   machine operation and its range test, with no unboxing.
    /// - Unary `-` on a type of 32 bits or fewer, raw whatever its operand: the word path is a
    ///   call of `una_rt_int_neg`, which the raw form, an unboxing at most, never costs more
    ///   than. Its `overflow` test is the same, so `-` of an unsigned value holds only for 0.
    /// - `/` and `mod` on a type of 32 bits or fewer, raw whatever their operands (#3352): the
    ///   word path is a call of `una_rt_int_div` or `una_rt_int_mod`, which the raw form, an
    ///   unboxing of each word operand at most, never costs more than. First the zero-divisor
    ///   test, which stays in every build (ADR 0112, #2461) and faults with the interpreter's
    ///   U8001 message, then the Euclidean quotient or remainder of `spec/18 §2` and `spec/11`
    ///   ([`raw_divide`]), then the `overflow` test of `spec/18 §3`, which only the least value
    ///   of a signed type divided by -1 fails (its quotient is `2^(w - 1)`); a remainder lies in
    ///   `[0, |b|)`, inside the type, so its test never fails.
    /// - A comparison, when an operand is raw: a signed comparison of the raw values, which
    ///   hold the integers sign- or zero-extended to 64 bits.
    /// - A conversion of a raw value: the narrowing test of `spec/18 §4` exactly when the
    ///   target's range does not hold the source's, since narrowing is by range, not width
    ///   (`I8` to `U16`, `U8` to `I8` and a signed type to `U64` are narrowing), then, to a type
    ///   of 32 bits or fewer, a raw result, and to `I64`, `U64` or `Int`, the value's canonical
    ///   word, a boxing that its word use tests (ADR 0107 rule 9).
    ///
    /// - `I64` and `U64` (#3320) take each of these paths too, on the whole 64-bit word: `+`,
    ///   `-`, `*` and unary `-` read the overflow of the machine operation ([`wide_overflow`]),
    ///   `/` tests the least `I64` divided by -1 before it divides, a `U64` compares unsigned,
    ///   and a result's word is its canonical boxing ([`Lowerer::boxed`]), or none for a binder
    ///   that no word use reads.
    ///
    /// O(1): a few instructions and one cold branch per test.
    fn raw_prim(
        &mut self,
        prim: Prim,
        args: &[Atom],
        ty: &Type,
        env: &Env,
        span: Span,
    ) -> Result<Option<Value>, CodegenError> {
        match (prim, args) {
            (Prim::Add | Prim::Sub | Prim::Mul, [a, b]) => {
                let Some(int) = raw_int(ty) else {
                    return Ok(None);
                };
                if self.raw_of(a, env, int).is_none() && self.raw_of(b, env, int).is_none() {
                    return Ok(None);
                }
                let a = self.raw_operand(a, int, env)?;
                let b = self.raw_operand(b, int, env)?;
                if wide(int) {
                    let (result, over) = wide_overflow(&mut self.builder, prim, int, a, b);
                    return Ok(Some(self.wide_overflow_test(result, over, prim, int, span)));
                }
                let exact = match prim {
                    Prim::Add => self.builder.ins().iadd(a, b),
                    Prim::Sub => self.builder.ins().isub(a, b),
                    _ => self.builder.ins().imul(a, b),
                };
                Ok(Some(self.raw_overflow_test(exact, prim, int, span)))
            }
            (Prim::Neg, [a]) => {
                let Some(int) = raw_int(ty) else {
                    return Ok(None);
                };
                // A negated literal of the least value, as `-2147483648` in `I32`, reaches
                // here as `-` of a literal one past the greatest: a constant, not a value of
                // the type, so it is taken as it is, and the test below sees its negation.
                if wide(int) {
                    // `-` of a literal whose negation lies in the type, as `-2^63` in `I64`:
                    // the constant itself, with nothing to test. Another literal past the
                    // type keeps the word path, whose test faults.
                    if let Atom::Int(digits) = a {
                        if let Some(negated) = digits
                            .parse::<i128>()
                            .ok()
                            .and_then(|n| raw_literal(&(-n).to_string(), int))
                        {
                            let constant = self.builder.ins().iconst(types::I64, negated);
                            return Ok(Some(self.boxed(constant, int)));
                        }
                        if raw_literal(digits, int).is_none() {
                            return Ok(None);
                        }
                    }
                    let a = self.raw_operand(a, int, env)?;
                    let zero = self.builder.ins().iconst(types::I64, 0);
                    let (result, over) = wide_overflow(&mut self.builder, Prim::Sub, int, zero, a);
                    return Ok(Some(self.wide_overflow_test(result, over, prim, int, span)));
                }
                let a = match a {
                    Atom::Int(digits) if let Ok(literal) = digits.parse::<i64>() => {
                        let constant = self.builder.ins().iconst(types::I64, literal);
                        self.raw_value(constant)
                    }
                    _ => self.raw_operand(a, int, env)?,
                };
                let exact = self.builder.ins().ineg(a);
                Ok(Some(self.raw_overflow_test(exact, prim, int, span)))
            }
            (Prim::Div | Prim::Mod, [a, b]) => {
                let Some(int) = raw_int(ty) else {
                    return Ok(None);
                };
                let a = self.raw_operand(a, int, env)?;
                let b = self.raw_operand(b, int, env)?;
                let fault = if prim == Prim::Div {
                    una_core::Fault::Div
                } else {
                    una_core::Fault::Mod
                };
                let nonzero = self.builder.ins().icmp_imm_s(IntCC::NotEqual, b, 0);
                self.fault_unless(nonzero, fault, None, span);
                if wide(int) {
                    // `I64` (#3320): only the least value divided by -1 passes the type, and
                    // its quotient has no 64-bit value, so it is tested before the division;
                    // a remainder always lies in the type. `U64` passes nothing.
                    if int.signed() && prim == Prim::Div {
                        let least = self.builder.ins().icmp_imm_s(IntCC::Equal, a, i64::MIN);
                        let minus_one = self.builder.ins().icmp_imm_s(IntCC::Equal, b, -1);
                        let over = self.builder.ins().band(least, minus_one);
                        let inside = self.builder.ins().icmp_imm_s(IntCC::Equal, over, 0);
                        let fault = una_core::Fault::Overflow(prim, int);
                        self.fault_unless(inside, fault, None, span);
                    }
                    let exact = raw_divide(&mut self.builder, prim, int, a, b);
                    return Ok(Some(self.boxed(exact, int)));
                }
                let exact = raw_divide(&mut self.builder, prim, int, a, b);
                Ok(Some(self.raw_overflow_test(exact, prim, int, span)))
            }
            (Prim::Eq | Prim::Ne | Prim::Lt | Prim::Le | Prim::Gt | Prim::Ge, [a, b]) => {
                let Some(int) = self.raw_int_of(a, env).or_else(|| self.raw_int_of(b, env)) else {
                    return Ok(None);
                };
                // Both operands are of one type (U2001); a binding of another type, which
                // only a bug could give, keeps the word path.
                let other = |atom: &Atom| match atom {
                    Atom::Var(_) => self.raw_int_of(atom, env) == Some(int),
                    Atom::Int(digits) => raw_literal(digits, int).is_some(),
                    _ => false,
                };
                if !other(a) || !other(b) {
                    return Ok(None);
                }
                if self.raw_of(a, env, int).is_none() && self.raw_of(b, env, int).is_none() {
                    return Ok(None);
                }
                let x = self.raw_operand(a, int, env)?;
                let y = self.raw_operand(b, int, env)?;
                // A `U64` value's bits are read unsigned (#3320); every other raw value is its
                // integer in 64 bits, whose signed order is its order.
                let unsigned = wide(int) && !int.signed();
                let cc = match prim {
                    Prim::Eq => IntCC::Equal,
                    Prim::Ne => IntCC::NotEqual,
                    Prim::Lt if unsigned => IntCC::UnsignedLessThan,
                    Prim::Le if unsigned => IntCC::UnsignedLessThanOrEqual,
                    Prim::Gt if unsigned => IntCC::UnsignedGreaterThan,
                    Prim::Ge if unsigned => IntCC::UnsignedGreaterThanOrEqual,
                    Prim::Lt => IntCC::SignedLessThan,
                    Prim::Le => IntCC::SignedLessThanOrEqual,
                    Prim::Gt => IntCC::SignedGreaterThan,
                    _ => IntCC::SignedGreaterThanOrEqual,
                };
                let flag = self.builder.ins().icmp(cc, x, y);
                Ok(Some(self.flag(flag)))
            }
            (Prim::Convert(target), [a]) => {
                let Some(source) = self.raw_int_of(a, env) else {
                    return Ok(None);
                };
                let Some(raw) = self.raw_of(a, env, source) else {
                    return Ok(None);
                };
                // Narrowing is by range, not width (`spec/18 §4` rule 4): every conversion
                // whose target's range does not hold the source's is tested, before the value
                // takes the target's type. `to_int()` never narrows.
                if let Some(target) = target
                    && (target.least() > source.least() || target.greatest() < source.greatest())
                {
                    let least = target.least().max(source.least());
                    let greatest = target.greatest().min(source.greatest());
                    let inside = raw_in(&mut self.builder, raw.value, least, greatest);
                    let fault = una_core::Fault::Convert(target);
                    self.fault_unless(inside, fault, None, span);
                }
                // Once in the target's range, the integer has the same 64 bits in the target's
                // raw form: signed types hold it sign-extended and unsigned ones zero-extended,
                // and a value in both ranges is non-negative or signed in both.
                match target {
                    Some(target) if raw_type(target) || wide(source) => {
                        Ok(Some(self.boxed(raw.value, target)))
                    }
                    // To `Int` from `I64` or `U64` (#3320): a new canonical word, owned, which
                    // the source's word, borrowed, is not.
                    None if wide(source) => Ok(Some(self.box_wide(raw.value, source))),
                    // From a type of 32 bits or fewer to `I64`, `U64` or `Int`, the value's
                    // canonical word: a boxing, tested at this word use as any other (ADR 0107
                    // rule 9), never a handle, which a later raw use unboxes inline.
                    _ => Ok(Some(self.atom(a, env)?.0)),
                }
            }
            _ => Ok(None),
        }
    }

    /// `result`, the result of `prim` on raw values of `I64` or `U64` reduced modulo `2^64`,
    /// after the `overflow` test of `spec/18 §3` on `over`, the flag of [`wide_overflow`]: when
    /// the exact result passes the type, the run aborts at `span` with U8001 and the
    /// interpreter's message, as on the word path; else the canonical word of `result`
    /// ([`Lowerer::boxed`], #3320).
    fn wide_overflow_test(
        &mut self,
        result: Value,
        over: Value,
        prim: Prim,
        int: una_core::IntType,
        span: Span,
    ) -> Value {
        let inside = self.builder.ins().icmp_imm_s(IntCC::Equal, over, 0);
        self.fault_unless(inside, una_core::Fault::Overflow(prim, int), None, span);
        self.boxed(result, int)
    }

    /// `exact`, the exact result of `prim` on raw values of `int`, after the `overflow` test of
    /// `spec/18 §3` ([`raw_fits`]), as its canonical word ([`Lowerer::boxed`]): outside the
    /// type's range, the run aborts at `span` with U8001 and the interpreter's message, as on
    /// the word path ([`Lowerer::overflow_test`]).
    fn raw_overflow_test(
        &mut self,
        exact: Value,
        prim: Prim,
        int: una_core::IntType,
        span: Span,
    ) -> Value {
        let inside = raw_fits(&mut self.builder, exact, int);
        self.fault_unless(inside, una_core::Fault::Overflow(prim, int), None, span);
        self.boxed(exact, int)
    }

    /// The raw value of `atom`, an operand of type `int` of a method that [`fixed_inline`]
    /// lowers: the raw value a method made, a literal of the range as a constant, or else the
    /// unboxing of its word (ADR 0107 rule 4), which tests that the word is a small integer of
    /// the range (rule 9, ruling D-A1, in every build until #1980) and untags it. A failed test
    /// is the internal fault of generated code: the word is never truncated.
    ///
    /// [`fixed_inline`]: Lowerer::fixed_inline
    fn raw_operand(
        &mut self,
        atom: &Atom,
        int: una_core::IntType,
        env: &Env,
    ) -> Result<Value, CodegenError> {
        if let Some(raw) = self.raw_of(atom, env, int) {
            return Ok(raw.value);
        }
        if let Atom::Int(digits) = atom
            && let Some(literal) = raw_literal(digits, int)
        {
            let constant = self.builder.ins().iconst(types::I64, literal);
            return Ok(self.raw_value(constant));
        }
        let (word, _) = self.atom(atom, env)?;
        if wide(int) {
            return self.unbox_wide(word, int);
        }
        let inside = self.small_in(word, int.least(), int.greatest());
        self.builder.ins().trapz(inside, TRAP);
        let untagged = self.builder.ins().sshr_imm_s(word, 1);
        Ok(self.raw_value(untagged))
    }

    /// The raw value of the word `word` of raw type `raw` (ADR 0107 rule 4, P2b of #3319),
    /// where a word crosses into a raw position: for an integer, the raw value the
    /// [`Lowerer::raw`] map ties to it, else the unboxing of the word with its check, a small
    /// integer of the range (rule 9, ruling D-A1, in every build until #1980), then its untag,
    /// or, for an `I64` or a `U64`, [`Lowerer::unbox_wide`], which reads a promoted `Int` and
    /// leaves its reference where it is (#3320); for an `F64` (#3336), the value itself when its
    /// binder holds it raw, else [`Lowerer::unboxed_float`]; for a `Bool`, the word itself,
    /// tested to be 0 or 1 unless it is known to be ([`Lowerer::bools`], ruling Q8). A failed
    /// test is the internal fault of generated code: the word is never truncated. O(1).
    fn unboxed_word(&mut self, word: Value, raw: RawTy) -> Result<Value, CodegenError> {
        Ok(match raw {
            RawTy::F64 if self.builder.func.dfg.value_type(word) == types::F64 => word,
            RawTy::F64 => self.unboxed_float(word)?,
            RawTy::Int(int) => {
                if let Some(found) = self.raw.get(&word).filter(|found| found.int == int) {
                    return Ok(found.value);
                }
                if wide(int) {
                    return self.unbox_wide(word, int);
                }
                let inside = self.small_in(word, int.least(), int.greatest());
                self.builder.ins().trapz(inside, TRAP);
                let untagged = self.builder.ins().sshr_imm_s(word, 1);
                self.raw_value(untagged)
            }
            RawTy::Bool => {
                if !self.bools.contains(word) {
                    let other = self
                        .builder
                        .ins()
                        .icmp_imm_s(IntCC::UnsignedGreaterThan, word, 1);
                    self.builder.ins().trapnz(other, TRAP);
                }
                word
            }
        })
    }

    /// The argument passed at the raw position `raw` of a call (ADR 0107 rule 7 item 1, P2b of
    /// #3319): the raw value of `atom`, a raw value the lowering holds, a literal of the range,
    /// or the unboxing of its word `word` with its check ([`Lowerer::unboxed_word`]), narrowed
    /// to its machine type. No boxing happens, so no boxing check is due. O(1).
    fn raw_argument(
        &mut self,
        atom: &Atom,
        word: Value,
        raw: RawTy,
        env: &Env,
    ) -> Result<Value, CodegenError> {
        let value = match raw {
            RawTy::Int(int) => match self.raw_of(atom, env, int) {
                Some(found) => found.value,
                None if matches!(atom, Atom::Int(_)) => self.raw_operand(atom, int, env)?,
                None => self.unboxed_word(word, raw)?,
            },
            RawTy::F64 | RawTy::Bool => self.unboxed_word(word, raw)?,
        };
        Ok(self.narrowed(value, raw))
    }

    /// The word of a raw call result `value`, in the machine type of `raw` (ADR 0107 rule 7,
    /// P2b of #3319), read only after the call's tag is checked: an integer is widened to its
    /// 64-bit raw value, whose canonical word the [`Lowerer::raw`] map ties to it, so a later
    /// raw use reads the raw value and a word use tests the boxing; a `Bool` is widened to its
    /// word, 0 or 1. An `I64` or a `U64` (#3320), or an `F64` (#3336), is boxed only for a binder
    /// that a word use reads, and the caller's scope owns that word. So is the word of a raw
    /// parameter made, at the entry of its body. O(1).
    fn raw_result_word(&mut self, value: Value, raw: RawTy) -> Result<Value, CodegenError> {
        Ok(match raw {
            RawTy::F64 => {
                let value = self.raw_value(value);
                if std::mem::take(&mut self.wordless_next) {
                    self.bare(value, raw)
                } else {
                    self.boxed_float(value)?
                }
            }
            RawTy::Int(int) => {
                let value = self.widened(value, int);
                self.boxed(value, int)
            }
            RawTy::Bool => {
                let word = self.builder.ins().uextend(types::I64, value);
                self.bools.insert(word);
                word
            }
        })
    }

    /// Continues when `ok` is not 0; otherwise aborts the run, or stops the task, at `span` with
    /// U8001 and the interpreter's message of `fault` (`una_rt_fault`, #2461), on a cold path.
    /// `amount` is a shift's amount word, for the message. One branch on the path taken.
    fn fault_unless(
        &mut self,
        ok: Value,
        fault: una_core::Fault,
        amount: Option<Value>,
        span: Span,
    ) {
        let failing = self.builder.create_block();
        let next = self.builder.create_block();
        self.builder.ins().brif(ok, next, &[], failing, &[]);
        self.builder.switch_to_block(failing);
        self.builder.set_cold_block(failing);
        let site = self.site(span);
        let (kind, detail) = fault.code();
        let kind = self.builder.ins().iconst(types::I64, kind);
        let detail = self.builder.ins().iconst(types::I64, detail);
        let amount = match amount {
            Some(amount) => amount,
            None => self.builder.ins().iconst(types::I64, 0),
        };
        self.runtime("una_rt_fault", &[site, kind, detail, amount]);
        self.builder.ins().jump(self.stop, &[]);
        self.builder.switch_to_block(next);
    }

    /// Aborts with `fault` at `span` when the integer word `b` is zero, the tagged word 1 (a
    /// zero is always tagged): one comparison and one branch (#2461).
    fn fault_on_zero(&mut self, b: Value, fault: una_core::Fault, span: Span) {
        let nonzero = nonzero_word(&mut self.builder, b);
        self.fault_unless(nonzero, fault, None, span);
    }

    /// Aborts at `span` unless the integer word `a` lies in the range of `int`, the test of a
    /// conversion to it (`spec/18 §4`, #2461): inline for a small integer; a type whose range
    /// passes the tagged range (`I64`, `U64`) asks the runtime about any other word
    /// (`una_rt_int_fits`), since a big integer may lie in it. O(1) on the inline path.
    fn convert_test(
        &mut self,
        a: Value,
        int: una_core::IntType,
        span: Span,
    ) -> Result<(), CodegenError> {
        self.range_test(a, int, una_core::Fault::Convert(int), span)
    }

    /// `result`, the word of `prim` on integer operands, after the test that it lies in the
    /// range of its fixed-width type `width.fixed`, which the operation's `overflow` obligation
    /// proves (`spec/18 §3`): outside it, the run aborts at `span` with U8001 and the
    /// interpreter's message, as a narrowing conversion does (#2482). No test for a result of
    /// `Int`, or in `exact` code, which has no such obligation. O(1) on the inline path.
    fn overflow_test(
        &mut self,
        result: Value,
        prim: Prim,
        width: Width,
        span: Span,
    ) -> Result<Value, CodegenError> {
        if let Some(int) = width.fixed {
            self.range_test(result, int, una_core::Fault::Overflow(prim, int), span)?;
        }
        Ok(result)
    }

    /// Aborts at `span` with `fault` unless the integer word `a` lies in the range of `int`:
    /// inline for a small integer; a type whose range passes the tagged range (`I64`, `U64`)
    /// asks the runtime about any other word (`una_rt_int_fits`), since a big integer may lie
    /// in it. O(1) on the inline path.
    fn range_test(
        &mut self,
        a: Value,
        int: una_core::IntType,
        fault: una_core::Fault,
        span: Span,
    ) -> Result<(), CodegenError> {
        let small = self.small_in(a, int.least(), int.greatest());
        let tagged = TAGGED.0 <= int.least() && int.greatest() <= TAGGED.1;
        if tagged {
            self.fault_unless(small, fault, None, span);
            return Ok(());
        }
        let slow = self.builder.create_block();
        let next = self.builder.create_block();
        self.builder.ins().brif(small, next, &[], slow, &[]);
        self.builder.switch_to_block(slow);
        self.builder.set_cold_block(slow);
        let index = una_core::IntType::ALL
            .iter()
            .position(|x| *x == int)
            .and_then(|i| i64::try_from(i).ok())
            .ok_or_else(|| internal("an unknown fixed-width type"))?;
        let index = self.builder.ins().iconst(types::I64, index);
        let fits = self.call("una_rt_int_fits", &[a, index])?;
        self.fault_unless(fits, fault, None, span);
        self.builder.ins().jump(next, &[]);
        self.builder.switch_to_block(next);
        Ok(())
    }

    /// `a op b` over tagged words whose result is proven to fit one: plain machine arithmetic,
    /// with its tag bit forced ([`unchecked_word`]).
    fn unchecked(&mut self, prim: Prim, a: Value, b: Value) -> Value {
        unchecked_word(&mut self.builder, prim, a, b)
    }

    /// `a op b` over integer words: computed inline when both are tagged and the result fits
    /// 63 bits, else by the runtime, which promotes to arbitrary precision (NB-3).
    fn arithmetic(&mut self, prim: Prim, a: Value, b: Value) -> Result<Value, CodegenError> {
        let fast = self.builder.create_block();
        let slow = self.builder.create_block();
        let done = self.join();
        let both = self.builder.ins().band(a, b);
        let tagged = self.builder.ins().band_imm_s(both, 1);
        self.builder.ins().brif(tagged, fast, &[], slow, &[]);

        self.builder.switch_to_block(fast);
        // With `a = 2x + 1` and `b = 2y + 1`, each result is computed as a tagged word.
        let (result, overflow) = match prim {
            Prim::Add => {
                let untagged = self.builder.ins().iadd_imm_s(a, -1);
                self.builder.ins().sadd_overflow(untagged, b)
            }
            Prim::Sub => {
                let (difference, overflow) = self.builder.ins().ssub_overflow(a, b);
                (self.builder.ins().iadd_imm_s(difference, 1), overflow)
            }
            _ => {
                let x = self.builder.ins().sshr_imm_s(a, 1);
                let twice_y = self.builder.ins().iadd_imm_s(b, -1);
                let (product, overflow) = self.builder.ins().smul_overflow(x, twice_y);
                (self.builder.ins().iadd_imm_s(product, 1), overflow)
            }
        };
        self.builder
            .ins()
            .brif(overflow, slow, &[], done, &[result.into()]);

        self.builder.switch_to_block(slow);
        let name = match prim {
            Prim::Add => "una_rt_int_add",
            Prim::Sub => "una_rt_int_sub",
            _ => "una_rt_int_mul",
        };
        let value = self.call(name, &[a, b])?;
        self.builder.ins().jump(done, &[value.into()]);

        self.builder.switch_to_block(done);
        self.param(done)
    }

    /// The comparison `cc` of two integer words, as a `Bool` word: of the words themselves when
    /// both are tagged, since tagging keeps the order, else of the runtime's order.
    fn compare_ints(&mut self, cc: IntCC, a: Value, b: Value) -> Result<Value, CodegenError> {
        let fast = self.builder.create_block();
        let slow = self.builder.create_block();
        let done = self.join();
        let both = self.builder.ins().band(a, b);
        let tagged = self.builder.ins().band_imm_s(both, 1);
        self.builder.ins().brif(tagged, fast, &[], slow, &[]);

        self.builder.switch_to_block(fast);
        let flag = self.builder.ins().icmp(cc, a, b);
        let value = self.flag(flag);
        self.builder.ins().jump(done, &[value.into()]);

        self.builder.switch_to_block(slow);
        let order = self.call("una_rt_int_compare", &[a, b])?;
        let flag = self.builder.ins().icmp_imm_s(cc, order, 0);
        let value = self.flag(flag);
        self.builder.ins().jump(done, &[value.into()]);

        self.builder.switch_to_block(done);
        self.param(done)
    }
}

/// 0 when `desc` is the descriptor of a fixed-width type and the tagged words `a` and `b` hold
/// integers in its range, else another word. O(1), with no branch.
///
/// The descriptors of the fixed-width types are the odd words from that of `I8`, in the order of
/// [`una_core::IntType::ALL`]. The word of `x` is `2x + 1`, so an unsigned type of n bits holds
/// `x` when its word has no bit above the lowest n + 1, and a signed one when its word, with all
/// its bits flipped if it is negative, has none above the lowest n.
fn outside_fixed(builder: &mut FunctionBuilder<'_>, desc: Value, a: Value, b: Value) -> Value {
    let table = builder.ins().iconst(types::I64, fixed_table());
    let first = Descriptor::Fixed(una_core::IntType::ALL[0]).word();
    let from_first = builder.ins().iadd_imm_s(desc, first.wrapping_neg());
    // Descriptors are 2 apart and the table's entries 8 bits.
    let position = builder.ins().ishl_imm_s(from_first, 2);
    let entry = builder.ins().ushr(table, position);
    // All ones for a signed type, else 0.
    let signed = builder.ins().ishl_imm_s(entry, 56);
    let signed = builder.ins().sshr_imm_s(signed, 63);
    let mut magnitude = |word: Value| {
        let sign = builder.ins().sshr_imm_s(word, 63);
        let flip = builder.ins().band(sign, signed);
        builder.ins().bxor(word, flip)
    };
    let (a, b) = (magnitude(a), magnitude(b));
    let bits = builder.ins().bor(a, b);
    // A shift reads the lowest 6 bits of its amount.
    let above = builder.ins().ushr(bits, entry);
    let other = builder.ins().ushr_imm_s(from_first, 4);
    builder.ins().bor(above, other)
}

/// The table of [`outside_fixed`], a byte for each fixed-width type, the first in the lowest:
/// how many low bits the words of its values take, 63 when they take more, and 128 when it is
/// signed. A tagged word of `I64` flipped, or of `U64`, takes at most 63 bits.
fn fixed_table() -> i64 {
    let bytes = una_core::IntType::ALL.map(|int| {
        let bits = if int.signed() {
            int.bits()
        } else {
            int.bits() + 1
        };
        let signed = if int.signed() { 128 } else { 0 };
        u8::try_from(bits.min(63) | signed).unwrap_or(u8::MAX)
    });
    i64::from_le_bytes(bytes)
}

/// Whether a primitive's operands, and its result, are proven to fit a tagged word, and the
/// fixed-width type of a result whose range is tested.
#[derive(Clone, Copy, Debug)]
struct Width {
    operands: bool,
    result: bool,
    /// The fixed-width result type of an operation outside `exact` code, which carries an
    /// `overflow` obligation (`spec/18 §3`) and whose result is tested against the type's
    /// range all the same, as the interpreter tests it (#2482).
    fixed: Option<una_core::IntType>,
    /// For a `mod` whose operands fit a tagged word and whose dividend is proven
    /// non-negative, the divisor of its unsigned form (RB-7, #1983); `None` elsewhere.
    unsigned_remainder: Option<Divisor>,
}

/// The divisor of a `mod` in its unsigned form ([`unsigned_remainder_word`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Divisor {
    /// A nonzero literal, by its magnitude: a constant that Cranelift's mid-end turns into a
    /// multiplication by its reciprocal.
    Literal(u64),
    /// A word whose value is proven in the tagged range, of either sign.
    Word,
}

/// The divisor of the unsigned form of `dividend mod divisor`, when both operands are proven to
/// fit a tagged word (a literal of the tagged range, or a variable whose type is
/// `machine_width`) and the dividend is proven non-negative: a literal at least 0, or a variable
/// whose type's proven range (`range.rs`, facts F2 to F4 of ADR 0112's amendment of 2026-11-25)
/// starts at 0 or above. The function tests the operands itself, so no caller can take the form
/// for a `U64` or a wider range, whose words may be handles. A zero literal divisor keeps the
/// runtime's path, behind the zero-divisor test that always faults there.
fn unsigned_remainder(dividend: &Atom, divisor: &Atom, env: &Env) -> Option<Divisor> {
    let literal = |digits: &str| digits.parse::<i64>().ok().filter(|n| SMALL.contains(n));
    let tagged = |name: &str| {
        env.get(name)
            .filter(|(_, ty)| range::machine_width(ty))
            .and_then(|(_, ty)| range::proven_range(ty))
    };
    let non_negative = match dividend {
        Atom::Int(digits) => literal(digits).is_some_and(|n| n >= 0),
        Atom::Var(name) => tagged(name).is_some_and(|(least, _)| least >= 0),
        _ => false,
    };
    if !non_negative {
        return None;
    }
    match divisor {
        Atom::Int(digits) => match literal(digits) {
            Some(n) if n != 0 => Some(Divisor::Literal(n.unsigned_abs())),
            _ => None,
        },
        Atom::Var(name) => tagged(name).map(|_| Divisor::Word),
        _ => None,
    }
}

/// The level that redacts a value labeled `label` in a trace, when it is above `public`.
fn redaction(label: &Label) -> Option<&'static str> {
    (!label.is_public()).then(|| describe::level(label.level))
}

/// A binder's source name: Core renames a binder that shares a name with another, and `k%2` is
/// keyed as `k` in traces (`spec/11 §5`).
fn source_name(name: &str) -> String {
    match name.split_once('%') {
        Some((source, _)) if !source.is_empty() => source.to_owned(),
        _ => name.to_owned(),
    }
}

/// The word of `None`, the variant of `Option` at position 1, without fields.
const NONE: i64 = (1 << 1) | 1;

/// Whether the tag and payload of an unboxed option break rule 3a's form, as a flag: the tag
/// is not 0 or 1, or the tag is 1 (`None`) and the payload is not 0 (ADR 0107 amendment of
/// 2026-12-20, rule 9 item 7). No branch.
fn unboxed_fault(builder: &mut FunctionBuilder<'_>, tag: Value, payload: Value) -> Value {
    let wrong_tag = builder.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, tag, 1);
    let none = builder.ins().icmp_imm_s(IntCC::Equal, tag, 1);
    let held = builder.ins().icmp_imm_s(IntCC::NotEqual, payload, 0);
    let wrong_none = builder.ins().band(none, held);
    builder.ins().bor(wrong_tag, wrong_none)
}

/// The kind of the payload of `ty`, when `ty` is an `Option` that step A holds unboxed (ADR
/// 0107 amendment of 2026-12-20, rule 3a, "Which types"): `Option[S]` of the prelude, with `S`
/// an `Int` or a fixed-width integer, refined or not, or a `Bool`. A measured type reaches the
/// lowering as its magnitude. `Decimal`, `F32`, `F64` and every other type are not in the set,
/// and a type parameter is not concrete.
fn unboxed_kind(ty: &Type) -> Option<Kind> {
    let Type::Base {
        base: Base::Named { module, name, args },
        ..
    } = ty
    else {
        return None;
    };
    if module != PRELUDE_MODULE || name != "Option" {
        return None;
    }
    let [Type::Base { base, .. }] = args.as_slice() else {
        return None;
    };
    match base {
        Base::Int | Base::Fixed(_) => Some(Kind::Int),
        Base::Bool => Some(Kind::Bool),
        Base::F64
        | Base::Decimal(_)
        | Base::F32
        | Base::Text
        | Base::Unit
        | Base::Hashed
        | Base::ReplyRight
        | Base::Named { .. }
        | Base::Param(_)
        | Base::Tuple(_)
        | Base::Unknown => None,
    }
}

/// Whether two payloads of `ty`, an unboxed option's type, are equal exactly when their words
/// are (ADR 0107 amendment of 2026-12-20, rule 3a, "Canonical results", #3162): a `Bool`, whose
/// word is 0 or 1 in every body (#3335), or, where `trusted` ([`Lowerer::trusted`]: outside
/// `exact` code and word-only entries), an integer type whose every value fits a tagged word,
/// from `I8` to `I32` and from `U8` to `U32`. Such a value is always tagged, never a handle
/// (`spec/16 §4` rule 2; `int_word` of `una-rt`, EL-2a of ADR 0112). An `Int`, refined or not,
/// an `I64` and a `U64` may hold a promoted handle, which only the runtime's order of integers
/// compares by value, and so may any integer of `exact` code, which computes exactly
/// (`spec/18 §2` rule 4; ADR 0107 amendment of 2026-12-20, "exact code keeps words").
fn payload_words_compare(ty: &Type, trusted: bool) -> bool {
    let Type::Base {
        base: Base::Named { args, .. },
        ..
    } = ty
    else {
        return false;
    };
    match args.as_slice() {
        [
            Type::Base {
                base: Base::Bool, ..
            },
        ] => true,
        [payload] => trusted && range::machine_width(&range::unrefined(payload)),
        _ => false,
    }
}

/// The binders of `body` whose value can stay an unboxed option in step A of ADR 0107 rule 12
/// (amendment of 2026-12-20, rules 3a and 5a): each is bound once in `body`, lambdas included,
/// by a `let` of the prelude's `at` whose type [`unboxed_kind`] takes, and every use of it is
/// unboxed: the option of `or_else` (but as its own default), of `is_some`, or the scrutinee of
/// a `case`, which `is` and `when` elaborate to, or a side of `==` or `!=` whose other side is
/// unboxed too (rule 3a, "Canonical results", #3162). Any other use is a word use, and so is
/// every use inside a lambda, a `checked` predicate or a task, which capture the option whole:
/// the binder then keeps today's heap option.
///
/// The two sides of a comparison are unboxed together or not at all: after the walk, a
/// worklist removes each name compared with a name that is not unboxed (a parameter, a call's
/// result, a constructed option, a name with a word use), and then the names compared with
/// it, so a mixed comparison keeps both sides on the heap. One pass over `body`, then each
/// comparison at most twice: O(size of `body`), with the sets' logarithm.
fn unboxable_at_results(body: &Expr) -> BTreeSet<String> {
    let mut walk = Unboxable::default();
    walk.expr(body, false);
    let Unboxable {
        candidates,
        bound,
        words,
        compared,
    } = walk;
    let mut unboxed: BTreeSet<String> = candidates
        .into_iter()
        .filter(|name| bound.get(name) == Some(&1) && !words.contains(name))
        .collect();
    let mut partners: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (a, b) in &compared {
        partners.entry(a).or_default().push(b);
        partners.entry(b).or_default().push(a);
    }
    // Each name enters the worklist at most once: boxed from the start, or when it is removed.
    let mut boxed: Vec<&str> = partners
        .keys()
        .copied()
        .filter(|name| !unboxed.contains(*name))
        .collect();
    while let Some(name) = boxed.pop() {
        for &partner in partners.get(name).into_iter().flatten() {
            if unboxed.remove(partner) {
                boxed.push(partner);
            }
        }
    }
    unboxed
}

/// The raw positions of a direct call of the package function or predicate `function` from
/// trusted code ([`Lowerer::raw_call`]): `None` for a function of the prelude or of
/// `std.collections`, and for a function with no raw position.
fn direct_sig(emitter: &mut Emitter<'_>, function: &Path) -> Option<RawSig> {
    if function.module == PRELUDE_MODULE || function.module == una_core::COLLECTIONS_MODULE {
        return None;
    }
    emitter.raw_sig(function)
}

/// The binders of `body`, a body of trusted code, whose raw `I64`, `U64` (#3320) or `F64`
/// (#3336) value needs no word (ADR 0107 rule 4, lazy boxing): each is a raw parameter, a `let`
/// of a primitive that the lowering computes raw (a method, `+`, `-`, `*`, unary `-`, `/`, `mod`
/// or a conversion to its own type; for an `F64`, an operation of [`raw_float_result`]; and
/// `to_bits`), of a direct call with a raw result (`sig`, [`direct_sig`]), of an atom or of
/// a nested expression, an item of a loop's state, in its body or after the loop, or a value of
/// a join; and every read of its name, by `reads` (`una_core::read_counts`, which counts the
/// reads in the lambdas, predicates and tasks too), is, in code that runs in place, either
/// - a raw operand: of a method of its type (not a shift's amount), of `+`, `-`, `*`, unary
///   `-`, `/` or `mod` bound to its type, of a comparison with a name of its type or a literal
///   of the type, or of a conversion; an `F64` operand of an operation of [`raw_float_op`],
///   which [`Lowerer::float_raw`] lowers raw when an operand is wordless; an argument at a raw
///   position of a direct call; or the raw result of the body; or
/// - a flow into another binder of this set of its type: an alias, the value of an `if` or a
///   `when`, one of the values of a join, or an item of a loop's state, before the loop, at the
///   end of its body, or at a `skip` or a `stop`.
///
/// Such a value never reaches a uniform position, so it is never boxed, and a value past the
/// tagged range allocates nothing. The set is the greatest one: a flow is a word read only when
/// its target is not in it.
///
/// Conservative by construction: a read the walk does not find, inside a capture or any
/// construct it does not enter, is a word read, so the binder keeps its boxing; a read it finds
/// is lowered raw whichever binding of the name it reads, since the lowering's choice follows
/// the types, which the walk reads from the same bindings. A binder of the set may still hold a
/// word, as when a conversion gives one, and its raw reads then unbox it. The walk takes the
/// tails that [`Lowerer::expr`] takes, through the same lookups ([`tail_state`],
/// [`loop_value`], [`join_value`]); were the two to disagree, [`Lowerer::atom`] refuses the
/// raw value, an internal error and never a wrong word. O(|body| log n): one walk, then a
/// worklist that each name enters at most once.
fn wordless_binders(
    body: &Body<'_>,
    reads: &BTreeMap<String, usize>,
    sig: &mut dyn FnMut(&Path) -> Option<RawSig>,
) -> BTreeSet<String> {
    let mut flows = Flows {
        reads,
        sig,
        types: BTreeMap::new(),
        kept: BTreeSet::new(),
        raw_reads: BTreeMap::new(),
        edges: BTreeMap::new(),
    };
    for (index, (name, ty)) in body.params.iter().enumerate() {
        let raw = body.raw_params.get(index).copied().flatten();
        flows.bind(name, ty, raw.is_some_and(RawTy::is_64_bits));
    }
    let end = match body.raw_result {
        Some(raw) if raw.is_64_bits() => End::Result(raw),
        _ => End::Word,
    };
    flows.walk(body.body, end, &[]);
    flows.wordless()
}

/// Where the value of an expression goes, for [`Flows::walk`].
#[derive(Clone, Copy)]
enum End<'e> {
    /// To a word position, or to a value that is no `I64`, `U64` or `F64`.
    Word,
    /// To the binder of this name, as [`Lowerer::join_raw`] carries it.
    Name(&'e str),
    /// A tuple whose items are the values of a join ([`Tail::Join`]), bound to these names.
    Join(&'e [(Name, Type)]),
    /// A tuple whose items are the next state of a loop ([`Tail::Loop`]), of these items.
    State(&'e [(Name, Type)]),
    /// Out of the function, as its raw result of this type ([`Tail::Raw`]).
    Result(RawTy),
}

/// The raw type of `ty` when it is `I64`, `U64` or `F64` ([`RawTy::is_64_bits`]).
fn raw_64(ty: &Type) -> Option<RawTy> {
    raw_ty(ty).filter(|raw| raw.is_64_bits())
}

/// The walk of [`wordless_binders`]: the `I64`, `U64` and `F64` binders of a body, and their reads
/// that need no word. Binders precede their reads in the walk, so one walk finds both.
struct Flows<'b, 's> {
    /// The reads of each name in the whole body (`una_core::read_counts`).
    reads: &'b BTreeMap<String, usize>,
    /// The raw positions of a direct call ([`direct_sig`]).
    sig: &'s mut dyn FnMut(&Path) -> Option<RawSig>,
    /// The raw type of each name, of 64 bits; `None` for a name bound with two.
    types: BTreeMap<String, Option<RawTy>>,
    /// The names that some binding gives a word, whatever their reads.
    kept: BTreeSet<String>,
    /// The raw reads of each name, its flows included.
    raw_reads: BTreeMap<String, usize>,
    /// For each binder, the names that flow into it, one entry per read.
    edges: BTreeMap<String, Vec<String>>,
}

impl Flows<'_, '_> {
    /// Records the binding of `name` with the type `ty`, when it is `I64`, `U64` or `F64`; with
    /// `raw`, the binding can hold a raw value with no word.
    fn bind(&mut self, name: &str, ty: &Type, raw: bool) {
        let Some(of) = raw_64(ty) else {
            return;
        };
        self.types
            .entry(name.to_owned())
            .and_modify(|known| {
                if *known != Some(of) {
                    *known = None;
                }
            })
            .or_insert(Some(of));
        if !raw {
            self.kept.insert(name.to_owned());
        }
    }

    /// The raw type, of 64 bits, of the binding that `atom` reads.
    fn typed(&self, atom: &Atom) -> Option<RawTy> {
        match atom {
            Atom::Var(name) => self.types.get(name).copied().flatten(),
            _ => None,
        }
    }

    /// Records `atom`, when it reads a binding of type `raw`, as a raw read.
    fn raw_read(&mut self, atom: &Atom, raw: RawTy) {
        if let Atom::Var(name) = atom
            && self.typed(atom) == Some(raw)
        {
            *self.raw_reads.entry(name.clone()).or_default() += 1;
        }
    }

    /// Records the read of `atom` whose value the binder `target`, of raw type `to`, takes.
    fn flow(&mut self, atom: &Atom, target: &str, to: Option<RawTy>) {
        if let Atom::Var(name) = atom
            && let Some(raw) = to
            && self.typed(atom) == Some(raw)
        {
            self.raw_read(atom, raw);
            self.edges
                .entry(target.to_owned())
                .or_default()
                .push(name.clone());
        }
    }

    /// Records the flows of `atoms` into `targets`, in order.
    fn flow_all(&mut self, atoms: &[Atom], targets: &[(Name, Type)]) {
        for (atom, (name, ty)) in atoms.iter().zip(targets) {
            self.flow(atom, name, raw_64(ty));
        }
    }

    /// Walks `expr`, whose value goes to `end`, in code that runs in place: through the
    /// continuations of `let`, the nested expressions of `let`, the branches of `if` and `case`,
    /// a loop's body, `if error use`, `attempt`, `within`, `quiet` and `with`, and a `for
    /// until`'s condition, which [`Lowerer::lower_until_items`] lowers in place too. It enters
    /// no lambda, predicate or task, nor an `on stop`. `state` is the state of the innermost
    /// loop, which a `skip` or a `stop` gives; empty outside a loop, and for a loop with `on
    /// stop`, whose items of 64 bits stay words.
    fn walk<'e>(&mut self, expr: &'e Expr, end: End<'e>, state: &'e [(Name, Type)]) {
        let mut expr = expr;
        let mut end = end;
        loop {
            if let End::Join(names) | End::State(names) = end
                && let Some(items) = tail_state(expr, names.len())
            {
                self.flow_all(items, names);
                return;
            }
            match expr {
                Expr::Atom { atom, .. } => {
                    match end {
                        End::Name(name) => {
                            let to = self.types.get(name).copied().flatten();
                            self.flow(atom, name, to);
                        }
                        End::Result(raw) => self.raw_read(atom, raw),
                        End::Word | End::Join(_) | End::State(_) => {}
                    }
                    return;
                }
                Expr::Let {
                    name,
                    ty,
                    value,
                    body,
                    ..
                } => {
                    match value.as_ref() {
                        Bound::Rhs(rhs) => self.rhs(name, ty, rhs),
                        Bound::Expr(inner) => {
                            if let Some((names, rest)) = loop_value(name, inner, body, self.reads) {
                                self.walk(inner, End::Word, state);
                                for (item, item_ty) in names {
                                    self.bind(item, item_ty, true);
                                }
                                expr = rest;
                                continue;
                            }
                            if let Some((names, rest)) =
                                join_value(name, ty, inner, body, self.reads)
                            {
                                for (item, item_ty) in names {
                                    self.bind(item, item_ty, true);
                                }
                                self.walk(inner, End::Join(names), state);
                                expr = rest;
                                continue;
                            }
                            self.bind(name, ty, true);
                            self.walk(inner, End::Name(name), state);
                        }
                    }
                    expr = body;
                }
                Expr::LetTuple { names, body, .. } => {
                    for (item, item_ty) in names {
                        self.bind(item, item_ty, false);
                    }
                    expr = body;
                }
                Expr::Loop {
                    source,
                    var,
                    state: items,
                    init,
                    body,
                    on_stop,
                    ..
                } => {
                    let raw = on_stop.is_none();
                    for (item, item_ty) in items {
                        self.bind(item, item_ty, raw);
                    }
                    self.bind(&var.0, &var.1, false);
                    let items: &[(Name, Type)] = if raw { items } else { &[] };
                    self.flow_all(init, items);
                    if let LoopSource::Until { cond, .. } = source.as_ref() {
                        self.walk(cond, End::Word, &[]);
                    }
                    self.walk(body, End::State(items), items);
                    return;
                }
                Expr::Exit { state: items, .. } => {
                    self.flow_all(items, state);
                    return;
                }
                Expr::If {
                    then, otherwise, ..
                } => {
                    self.walk(then, end, state);
                    expr = otherwise;
                }
                Expr::Case {
                    arms, otherwise, ..
                } => {
                    for arm in arms {
                        self.walk(&arm.body, end, state);
                    }
                    let Some(otherwise) = otherwise else {
                        return;
                    };
                    expr = otherwise;
                }
                Expr::Handle { body, handler, .. } => {
                    self.walk(body, End::Word, state);
                    end = End::Word;
                    expr = handler;
                }
                Expr::Attempt { body, .. }
                | Expr::Within { body, .. }
                | Expr::Quiet { body, .. } => {
                    end = End::Word;
                    expr = body;
                }
                Expr::With { body, .. } => {
                    // The tail of a loop's body does not go on through `with`.
                    if matches!(end, End::State(_)) {
                        end = End::Word;
                    }
                    expr = body;
                }
                _ => return,
            }
        }
    }

    /// Records the reads of `rhs` that need no word, and its binding to `name`, of type `ty`.
    fn rhs(&mut self, name: &str, ty: &Type, rhs: &Rhs) {
        let to = raw_64(ty);
        let raw = match rhs {
            Rhs::Prim { prim, args, .. } => {
                self.operands(*prim, args, ty);
                match prim {
                    Prim::Fixed(_, of) => Some(RawTy::Int(*of)) == to,
                    Prim::Add | Prim::Sub | Prim::Mul | Prim::Neg | Prim::Div | Prim::Mod => true,
                    Prim::Convert(Some(target)) => Some(RawTy::Int(*target)) == to,
                    Prim::Float(op) => raw_float_result(*op) || *op == una_core::FloatOp::ToBits,
                    _ => false,
                }
            }
            Rhs::Call { function, args, .. } => self.call(function, args, to),
            Rhs::Declassify { via, arg, .. } => self.call(via, std::slice::from_ref(arg), to),
            Rhs::Atom(atom) => {
                self.flow(atom, name, to);
                match (atom, to) {
                    (Atom::Int(digits), Some(RawTy::Int(int))) => {
                        raw_literal(digits, int).is_some()
                    }
                    _ => true,
                }
            }
            _ => false,
        };
        self.bind(name, ty, raw);
    }

    /// Records the raw arguments of a direct call of `function`; whether its result is raw, of
    /// type `to`.
    fn call(&mut self, function: &Path, args: &[Atom], to: Option<RawTy>) -> bool {
        let Some(sig) = (self.sig)(function) else {
            return false;
        };
        for (index, arg) in args.iter().enumerate() {
            if let Some(param) = sig.param(index) {
                self.raw_read(arg, param);
            }
        }
        sig.result.is_some() && sig.result == to
    }

    /// Records the operands of `prim`, whose result has type `ty`, that it reads raw.
    fn operands(&mut self, prim: Prim, args: &[Atom], ty: &Type) {
        match (prim, args) {
            (Prim::Fixed(op, int), [receiver, rest @ ..]) => {
                self.raw_read(receiver, RawTy::Int(int));
                if let Some(second) = rest.first()
                    && !op.shift()
                {
                    self.raw_read(second, RawTy::Int(int));
                }
            }
            (Prim::Add | Prim::Sub | Prim::Mul | Prim::Neg | Prim::Div | Prim::Mod, _) => {
                if let Some(int) = raw_int(ty) {
                    for atom in args {
                        self.raw_read(atom, RawTy::Int(int));
                    }
                }
            }
            (Prim::Float(op), _) if raw_float_op(op) => {
                for atom in args {
                    self.raw_read(atom, RawTy::F64);
                }
            }
            (Prim::Eq | Prim::Ne | Prim::Lt | Prim::Le | Prim::Gt | Prim::Ge, [a, b]) => {
                if let Some(RawTy::Int(int)) = self.typed(a).or_else(|| self.typed(b)) {
                    let fits = |atom: &Atom| match atom {
                        Atom::Int(digits) => raw_literal(digits, int).is_some(),
                        _ => self.typed(atom) == Some(RawTy::Int(int)),
                    };
                    if fits(a) && fits(b) {
                        self.raw_read(a, RawTy::Int(int));
                        self.raw_read(b, RawTy::Int(int));
                    }
                }
            }
            (Prim::Convert(_), [a]) => {
                if let Some(raw @ RawTy::Int(_)) = self.typed(a) {
                    self.raw_read(a, raw);
                }
            }
            _ => {}
        }
    }

    /// The set of [`wordless_binders`]: the binders whose every read is raw, less, until nothing
    /// changes, those that flow into a binder outside it.
    fn wordless(self) -> BTreeSet<String> {
        let Flows {
            reads,
            types,
            kept,
            raw_reads,
            edges,
            ..
        } = self;
        let count = |of: &BTreeMap<String, usize>, name: &str| of.get(name).copied().unwrap_or(0);
        let mut wordless: BTreeSet<String> = types
            .into_iter()
            .filter(|(name, int)| {
                int.is_some()
                    && !kept.contains(name)
                    && count(reads, name) == count(&raw_reads, name)
            })
            .map(|(name, _)| name)
            .collect();
        let mut boxed: Vec<&str> = edges
            .keys()
            .map(String::as_str)
            .filter(|name| !wordless.contains(*name))
            .collect();
        while let Some(name) = boxed.pop() {
            for source in edges.get(name).into_iter().flatten() {
                count_work(1);
                if wordless.remove(source) {
                    boxed.push(source);
                }
            }
        }
        wordless
    }
}

/// Which canonicalizations of ADR 0114 rule 6.1 the raw `F64` lowering inserts (#3336).
/// Shipped builds always use [`Canonical::Elided`]; the other two exist for the measurement
/// that rule 6.1 asks for before merge ("Measured before merge"), in builds with the feature
/// `f64-canonical-modes` only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "f64-canonical-modes"), allow(dead_code))]
enum Canonical {
    /// Every raw operand and every store is canonicalized, none taken as canonical by
    /// construction.
    Every,
    /// Every result of a raw operation is canonicalized; a literal and a value loaded from
    /// memory are canonical by construction (rule 6.1, "Elision"). The default.
    Elided,
    /// No canonicalization: a reference that breaks rule 6.1, for timing only.
    None,
}

/// The mode a measurement build set ([`set_canonical_mode`]), once per process.
#[cfg(feature = "f64-canonical-modes")]
static MODE: std::sync::OnceLock<Canonical> = std::sync::OnceLock::new();

/// Sets the mode of [`Canonical`] of this process from its name, `every`, `elided` or `none`,
/// for a measurement build only (feature `f64-canonical-modes`); `false` for another name, or
/// when a mode is already set. Never called by a shipped `una`.
#[cfg(feature = "f64-canonical-modes")]
pub(crate) fn set_canonical_mode(name: &str) -> bool {
    let mode = match name {
        "every" => Canonical::Every,
        "elided" => Canonical::Elided,
        "none" => Canonical::None,
        _ => return false,
    };
    MODE.set(mode).is_ok()
}

/// The mode of [`Canonical`] of this build: [`Canonical::Elided`], unless a measurement build
/// set another ([`set_canonical_mode`]).
fn canonical_mode() -> Canonical {
    #[cfg(feature = "f64-canonical-modes")]
    {
        MODE.get().copied().unwrap_or(Canonical::Elided)
    }
    #[cfg(not(feature = "f64-canonical-modes"))]
    {
        Canonical::Elided
    }
}

/// Whether the lowering computes the operation `op` of `F64` raw, in trusted code
/// ([`Lowerer::float_raw`], #3336): the ones of [`raw_float_result`], the six comparisons,
/// `is_nan` and `to_bits`. Every other operation stays the runtime's (`una_rt_f64_op`), the
/// routine of `una-core` that the interpreter calls.
fn raw_float_op(op: una_core::FloatOp) -> bool {
    use una_core::FloatOp;
    raw_float_result(op)
        || matches!(
            op,
            FloatOp::Eq
                | FloatOp::Ne
                | FloatOp::Lt
                | FloatOp::Le
                | FloatOp::Gt
                | FloatOp::Ge
                | FloatOp::IsNan
                | FloatOp::ToBits
        )
}

/// Whether `op` is an operation of [`raw_float_op`] whose result is an `F64`: `+`, `-`, `*`,
/// `/`, unary `-`, `abs` and `sqrt`, each one IEEE 754 instruction, correctly rounded in
/// roundTiesToEven on every target (ADR 0114 rules 3 and 6.7).
fn raw_float_result(op: una_core::FloatOp) -> bool {
    use una_core::FloatOp;
    matches!(
        op,
        FloatOp::Add
            | FloatOp::Sub
            | FloatOp::Mul
            | FloatOp::Div
            | FloatOp::Neg
            | FloatOp::Abs
            | FloatOp::Sqrt
    )
}

/// The items of `expr` when it is the tuple that ends a loop's body, `let t = (items) in t`,
/// and it has `arity` items, the loop's (ADR 0107 rule 6, #1497): the tail that
/// [`Lowerer::expr`] lowers as a jump to the next iteration. Any other shape, or another arity,
/// is `None`, and the tuple is built and unpacked as before.
fn tail_state(expr: &Expr, arity: usize) -> Option<&[Atom]> {
    let Expr::Let {
        name, value, body, ..
    } = expr
    else {
        return None;
    };
    let Bound::Rhs(Rhs::Tuple(items)) = value.as_ref() else {
        return None;
    };
    let Expr::Atom {
        atom: Atom::Var(result),
        ..
    } = body.as_ref()
    else {
        return None;
    };
    (result == name && items.len() == arity).then_some(items.as_slice())
}

/// `let tuple = inner in body` where `inner` is a loop without `on stop` and `body` is
/// `let (names) = tuple in rest`, with as many names as the loop has state items and `tuple`
/// read nowhere in `rest` (ADR 0107 rule 6, #1497): the names and `rest`, so the loop's final
/// state binds the names with no tuple between.
fn loop_value<'e>(
    tuple: &str,
    inner: &Expr,
    body: &'e Expr,
    reads: &BTreeMap<String, usize>,
) -> Option<(&'e [(Name, Type)], &'e Expr)> {
    let Expr::Loop {
        state,
        on_stop: None,
        ..
    } = inner
    else {
        return None;
    };
    let Expr::LetTuple {
        names,
        value: Atom::Var(value),
        body: rest,
        ..
    } = body
    else {
        return None;
    };
    if value != tuple || names.len() != state.len() {
        return None;
    }
    count_work(1);
    // Read once, by this `let (...)`: nowhere in `rest` (`Lowerer::reads`).
    (reads.get(tuple) == Some(&1)).then_some((names.as_slice(), rest.as_ref()))
}

/// `let tuple = rhs in body` where `rhs` is a call of a function that `marked_items` gives a
/// positive count k of results for, or a `declassify` through one, and `body` is
/// `let (names) = tuple in rest` with k names and `tuple` read only there (ADR 0107 rule 6,
/// #1497, R6b): the names and `rest`, so the call's results bind the names with no tuple
/// between. O(log n) per site with the body's read counts (`Lowerer::reads`), never a walk of
/// `rest`. A call of the prelude or of `std.collections`, whose bodies may be native, is never
/// taken.
fn call_value<'e>(
    tuple: &str,
    rhs: &Rhs,
    body: &'e Expr,
    reads: &BTreeMap<String, usize>,
    mut marked_items: impl FnMut(&Path) -> usize,
) -> Option<(&'e [(Name, Type)], &'e Expr)> {
    let function = match rhs {
        Rhs::Call { function, .. } => function,
        Rhs::Declassify { via, .. } => via,
        _ => return None,
    };
    if function.module == PRELUDE_MODULE || function.module == una_core::COLLECTIONS_MODULE {
        return None;
    }
    let Expr::LetTuple {
        names,
        value: Atom::Var(value),
        body: rest,
        ..
    } = body
    else {
        return None;
    };
    count_work(1);
    if value != tuple || reads.get(tuple) != Some(&1) {
        return None;
    }
    let items = marked_items(function);
    (items > 0 && names.len() == items).then_some((names.as_slice(), rest.as_ref()))
}

/// `let tuple = set(xs, index, item) in body`, the prelude's `set` of a list, where `body` is
/// `let (list, unit) = tuple in rest` and `tuple` is read only there (ADR 0107 rule 6, #1497,
/// R6c): the two names and `rest`, so the new list and `unit` bind the names with no tuple
/// between. O(log n) per site with the body's read counts (`Lowerer::reads`), as
/// [`call_value`].
fn set_value<'e>(
    tuple: &str,
    rhs: &Rhs,
    body: &'e Expr,
    reads: &BTreeMap<String, usize>,
) -> Option<(&'e [(Name, Type)], &'e Expr)> {
    let Rhs::Call { function, args, .. } = rhs else {
        return None;
    };
    if function.module != PRELUDE_MODULE || function.name != "set" || args.len() != 3 {
        return None;
    }
    let Expr::LetTuple {
        names,
        value: Atom::Var(value),
        body: rest,
        ..
    } = body
    else {
        return None;
    };
    count_work(1);
    (value == tuple && reads.get(tuple) == Some(&1) && names.len() == 2)
        .then_some((names.as_slice(), rest.as_ref()))
}

/// `let tuple: ty = inner in body` where `inner` is an `if` or a `when` and `body` is `let
/// (names) = tuple in rest`, with as many names, one or more, as the tuple type `ty` has
/// components and `tuple` read only there (ADR 0107 rule 6, amendment of 2026-12-20 on joins,
/// #3359): the names and `rest`, so the values each branch carries bind the names with no tuple
/// between. Programs have no `let (...)` of their own: this shape is the join that elaboration
/// makes for an `if` or a `when` that updates bindings of its scope (`spec/17 §4`). O(log n)
/// per site with the body's read counts (`Lowerer::reads`), as [`call_value`], and O(1) for the
/// arity.
fn join_value<'e>(
    tuple: &str,
    ty: &Type,
    inner: &Expr,
    body: &'e Expr,
    reads: &BTreeMap<String, usize>,
) -> Option<(&'e [(Name, Type)], &'e Expr)> {
    if !matches!(inner, Expr::If { .. } | Expr::Case { .. }) {
        return None;
    }
    let Type::Base {
        base: Base::Tuple(components),
        ..
    } = ty
    else {
        return None;
    };
    let Expr::LetTuple {
        names,
        value: Atom::Var(value),
        body: rest,
        ..
    } = body
    else {
        return None;
    };
    count_work(1);
    (value == tuple
        && reads.get(tuple) == Some(&1)
        && !names.is_empty()
        && names.len() == components.len())
    .then_some((names.as_slice(), rest.as_ref()))
}

/// The kinds of the `count` components of the tuple type `ty`.
fn tuple_kinds(ty: &Type, count: usize) -> Result<Vec<Kind>, CodegenError> {
    match ty {
        Type::Base {
            base: Base::Tuple(components),
            ..
        } if components.len() == count => components
            .iter()
            .map(|component| kind(&range::unrefined(component)))
            .collect(),
        _ => Err(internal(format!(
            "the {count} results of a call bound to a binder of another type"
        ))),
    }
}

/// The count k of the results of `fun` when it returns them as multiple results (ADR 0107
/// rule 6, #1497, R6b, the ruling 11.1): it has `edit` parameters, its result is the Core tuple
/// of them and the declared result, and every tail of its body is that tuple
/// ([`returned_items`]). A function returning a tuple without an `edit` parameter keeps its
/// tuple object (rule 6 names the results of a call with `edit` arguments; a tuple the program
/// builds as a value stays an object, adr:128).
pub(crate) fn marked(fun: &una_core::Fun) -> Option<usize> {
    if fun.edits == 0 {
        return None;
    }
    let arity = fun.edits.checked_add(1)?;
    let Type::Base {
        base: Base::Tuple(components),
        ..
    } = &fun.result
    else {
        return None;
    };
    (components.len() == arity && returned_items(&fun.body, arity)).then_some(arity)
}

/// Whether every tail of `body`, followed through the constructs of [`TAIL_CONTINUES`] alone,
/// is the tuple `let t = (items) in t` of `arity` items ([`tail_state`]), a `fail` or an
/// `unreachable` (the ruling 11.6: neither returns a value, and the terminal blocks give them
/// the shape of rule 7 item 4). A whitelist: any other form, a new Core form included, is not
/// a tail. One walk of the tail spine, O(|body|), with an explicit stack.
pub(crate) fn returned_items(body: &Expr, arity: usize) -> bool {
    let mut pending = vec![body];
    while let Some(expr) = pending.pop() {
        if tail_state(expr, arity).is_some() {
            continue;
        }
        match expr {
            Expr::Let { body, .. } | Expr::LetTuple { body, .. } | Expr::With { body, .. } => {
                pending.push(body);
            }
            Expr::If {
                then, otherwise, ..
            } => {
                pending.push(then);
                pending.push(otherwise);
            }
            Expr::Case {
                arms, otherwise, ..
            } => {
                pending.extend(arms.iter().map(|arm| &arm.body));
                if let Some(otherwise) = otherwise {
                    pending.push(otherwise);
                }
            }
            Expr::Fail { .. } | Expr::Unreachable { .. } => {}
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
thread_local! {
    /// The work of the lookups of [`loop_value`] and [`call_value`], for the scaling test of
    /// their compile time (#3377).
    static WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts `units` of compile work in a test build; nothing otherwise.
#[cfg_attr(not(test), allow(unused_variables))]
fn count_work(units: usize) {
    #[cfg(test)]
    WORK.with(|work| work.set(work.get() + units));
}

/// What [`unboxable_at_results`] gathers in its walk.
#[derive(Default)]
struct Unboxable {
    /// The binders of an `at` of a type that step A holds unboxed, outside any capture.
    candidates: BTreeSet<String>,
    /// How many times each name is bound.
    bound: BTreeMap<String, usize>,
    /// The names used as words.
    words: BTreeSet<String>,
    /// The pairs of names that `==` or `!=` compares outside any capture, which stay unboxed
    /// only together (#3162).
    compared: Vec<(String, String)>,
}

impl Unboxable {
    /// A binding of `name`.
    fn bind(&mut self, name: &str) {
        *self.bound.entry(name.to_owned()).or_default() += 1;
    }

    /// A use of `atom` as a word.
    fn word(&mut self, atom: &Atom) {
        if let Atom::Var(name) = atom {
            self.words.insert(name.clone());
        }
    }

    /// Uses of `atoms` as words.
    fn words(&mut self, atoms: &[Atom]) {
        for atom in atoms {
            self.word(atom);
        }
    }

    /// A use of `atom` where an unboxed option may stand: a word use when `captured`.
    fn unboxed_use(&mut self, atom: &Atom, captured: bool) {
        if captured {
            self.word(atom);
        }
    }

    /// The uses and bindings of `expr`; `captured` when a closure or a task holds it. The chain of
    /// expressions that the statements of a block make is walked in a loop, so the stack grows
    /// with the nesting that the source writes, not with the length of a block.
    fn expr(&mut self, mut expr: &Expr, captured: bool) {
        loop {
            match expr {
                Expr::Atom { atom, .. } => self.word(atom),
                Expr::Let {
                    name,
                    ty,
                    value,
                    body,
                    ..
                } => {
                    self.bind(name);
                    match value.as_ref() {
                        Bound::Rhs(rhs) => {
                            let at = matches!(
                                rhs,
                                Rhs::Call { function, .. }
                                    if function.module == PRELUDE_MODULE && function.name == "at"
                            );
                            if at && !captured && unboxed_kind(&range::unrefined(ty)).is_some() {
                                self.candidates.insert(name.clone());
                            }
                            self.rhs(rhs, captured);
                        }
                        Bound::Expr(inner) => self.expr(inner, captured),
                    }
                    expr = body;
                    continue;
                }
                Expr::LetTuple {
                    names, value, body, ..
                } => {
                    for (name, _) in names {
                        self.bind(name);
                    }
                    self.word(value);
                    expr = body;
                    continue;
                }
                Expr::Loop {
                    source,
                    var,
                    state,
                    init,
                    body,
                    on_stop,
                    ..
                } => {
                    self.source(source, captured);
                    self.bind(&var.0);
                    for (name, _) in state {
                        self.bind(name);
                    }
                    self.words(init);
                    self.expr(body, captured);
                    if let Some(on_stop) = on_stop {
                        for (name, _) in &on_stop.state {
                            self.bind(name);
                        }
                        self.expr(&on_stop.body, captured);
                    }
                }
                Expr::Exit { state, .. } => self.words(state),
                Expr::Together { tasks, .. } | Expr::FirstOf { tasks, .. } => {
                    for task in tasks {
                        self.expr(task, true);
                    }
                }
                Expr::TogetherFor {
                    source, var, task, ..
                } => {
                    self.source(source, true);
                    self.bind(&var.0);
                    self.expr(task, true);
                }
                Expr::Tasks { bound, body, .. } => {
                    if let Some((bound, _)) = bound {
                        self.word(bound);
                    }
                    self.expr(body, true);
                }
                Expr::Start { task, rights, .. } => {
                    for name in rights {
                        self.words.insert(name.clone());
                    }
                    self.expr(task, true);
                }
                Expr::Quiet { body, .. } => {
                    expr = body;
                    continue;
                }
                Expr::Attempt { body, .. } => self.expr(body, captured),
                Expr::If {
                    cond,
                    then,
                    otherwise,
                } => {
                    self.word(cond);
                    self.expr(then, captured);
                    self.expr(otherwise, captured);
                }
                Expr::Case {
                    scrutinee,
                    arms,
                    otherwise,
                } => {
                    self.unboxed_use(scrutinee, captured);
                    for arm in arms {
                        for name in arm.binds.iter().flatten() {
                            self.bind(name);
                        }
                        self.expr(&arm.body, captured);
                    }
                    if let Some(otherwise) = otherwise {
                        self.expr(otherwise, captured);
                    }
                }
                Expr::Fail { args, .. } => self.words(args),
                Expr::Handle {
                    body,
                    error,
                    handler,
                } => {
                    self.expr(body, captured);
                    self.bind(error);
                    self.expr(handler, captured);
                }
                Expr::Within { deadline, body, .. } => {
                    self.word(deadline);
                    self.expr(body, captured);
                }
                Expr::With { source, body, .. } => {
                    match source {
                        Source::Rebind(_) => {}
                        Source::Handler { args, .. } => self.words(args),
                    }
                    expr = body;
                    continue;
                }
                Expr::Unreachable { .. } => {}
            }
            return;
        }
    }

    /// The uses and bindings of `rhs`; `captured` as for [`Unboxable::expr`].
    fn rhs(&mut self, rhs: &Rhs, captured: bool) {
        match rhs {
            Rhs::Call { function, args, .. } if function.module == PRELUDE_MODULE => {
                match (function.name.as_str(), args.as_slice()) {
                    // The option of `or_else`, unless it is its own default too.
                    ("or_else", [option, default]) => {
                        if option == default {
                            self.word(option);
                        } else {
                            self.unboxed_use(option, captured);
                        }
                        self.word(default);
                    }
                    ("is_some", [option]) => self.unboxed_use(option, captured),
                    _ => self.words(args),
                }
            }
            // Two names compared by `==` or `!=` outside any capture: a pair, which
            // [`unboxable_at_results`] unboxes together or not at all (#3162). A side that is
            // not a name makes the other a word use.
            Rhs::Prim {
                prim: Prim::Eq | Prim::Ne,
                args,
                ..
            } if !captured => {
                if let [Atom::Var(a), Atom::Var(b)] = args.as_slice() {
                    self.compared.push((a.clone(), b.clone()));
                } else {
                    self.words(args);
                }
            }
            Rhs::Call { args, .. }
            | Rhs::Prim { args, .. }
            | Rhs::Op { args, .. }
            | Rhs::Construct { args, .. }
            | Rhs::Tuple(args)
            | Rhs::List(args) => self.words(args),
            Rhs::Atom(atom)
            | Rhs::Field { value: atom, .. }
            | Rhs::Declassify { arg: atom, .. } => self.word(atom),
            Rhs::Apply { callee, args, .. } => {
                self.word(callee);
                self.words(args);
            }
            Rhs::Lambda { params, body, .. } => {
                for (name, _) in params {
                    self.bind(name);
                }
                self.expr(body, true);
            }
            Rhs::Checked {
                value,
                it,
                predicate,
                args,
                ..
            } => {
                self.word(value);
                self.words(args);
                self.bind(it);
                self.expr(predicate, true);
            }
        }
    }

    /// The uses of what a loop visits; `captured` as for [`Unboxable::expr`].
    fn source(&mut self, source: &LoopSource, captured: bool) {
        match source {
            LoopSource::List(list) => self.word(list),
            LoopSource::Range { low, high, .. } => {
                self.word(low);
                self.word(high);
            }
            LoopSource::Until { cond, .. } => self.expr(cond, captured),
            LoopSource::Ever { within } => {
                if let Some((deadline, _)) = within {
                    self.word(deadline);
                }
            }
        }
    }
}

/// The bindings other words borrow from in `expr`: the scrutinees of `case`, the tuples of
/// `let (...)`, and the lists and states that loops visit, in it and in the lambdas it makes,
/// each with the number of expressions that borrow from it.
fn borrowed_from(expr: &Expr, out: &mut BTreeMap<String, usize>) {
    let add = |atom: &Atom, out: &mut BTreeMap<String, usize>| {
        if let Atom::Var(name) = atom {
            *out.entry(name.clone()).or_default() += 1;
        }
    };
    match expr {
        Expr::Case {
            scrutinee,
            arms,
            otherwise,
        } => {
            add(scrutinee, out);
            for arm in arms {
                borrowed_from(&arm.body, out);
            }
            if let Some(otherwise) = otherwise {
                borrowed_from(otherwise, out);
            }
        }
        Expr::LetTuple { value, body, .. } => {
            add(value, out);
            borrowed_from(body, out);
        }
        Expr::Loop {
            source,
            body,
            on_stop,
            ..
        } => {
            match source.as_ref() {
                LoopSource::List(list) => add(list, out),
                LoopSource::Until { cond, .. } => borrowed_from(cond, out),
                LoopSource::Range { .. } | LoopSource::Ever { .. } => {}
            }
            borrowed_from(body, out);
            if let Some(on_stop) = on_stop {
                borrowed_from(&on_stop.body, out);
            }
        }
        Expr::Let { value, body, .. } => {
            if let Bound::Expr(inner) = value.as_ref() {
                borrowed_from(inner, out);
            }
            borrowed_from(body, out);
        }
        Expr::If {
            then, otherwise, ..
        } => {
            borrowed_from(then, out);
            borrowed_from(otherwise, out);
        }
        Expr::Handle { body, handler, .. } => {
            borrowed_from(body, out);
            borrowed_from(handler, out);
        }
        Expr::Attempt { body, .. }
        | Expr::With { body, .. }
        | Expr::Within { body, .. }
        | Expr::Tasks { body, .. }
        | Expr::Quiet { body, .. } => {
            borrowed_from(body, out);
        }
        Expr::Together { .. }
        | Expr::TogetherFor { .. }
        | Expr::FirstOf { .. }
        | Expr::Start { .. } => {
            // A task's captures are never moved: every name the block reads stays pinned
            // (#162), and counts twice, so no `let (...)` unpacks it.
            let mut read = BTreeSet::new();
            vars(expr, &mut read);
            for name in read {
                *out.entry(name).or_default() += 2;
            }
        }
        Expr::Atom { .. } | Expr::Fail { .. } | Expr::Exit { .. } | Expr::Unreachable { .. } => {}
    }
}

/// The failure word of a stopped task (`spec/19 §6` rule 4): a task that is cancelled, by a
/// failed sibling or a `within` whose deadline passed (`spec/27 §5`), or that aborts, leaves
/// every frame by the path a failure takes, so each frame releases what it owns, and a frame
/// that catches failures passes this word on.
///
/// **Why `-1` is never a real failure.** A failure is a value of the function's error kind,
/// which is always a sum kind (`fails` names one, U2002), and a value of a sum kind is one of
/// two words, by the representation of `una-rt` (`values`):
/// - a variant without fields: the immediate `(index << 1) | 1`, with `index`, its position
///   in its kind, at least 0, so the word is at least 1 ([`Lowerer::construct`]);
/// - a variant with fields: a handle, an even word other than 0 (`values::is_handle`).
///
/// `-1` is odd, so no handle, and below 1, so no variant without fields. The integer `-1`,
/// whose small-integer word is also `-1`, is never a failure: no error kind is `Int`. Debug
/// builds assert it where a failure word is made: [`Lowerer::construct`] for variants, and
/// `una_rt::host::failed` for the failures of host operations.
const STOPPED: i64 = -1;

/// The trap of a branch that verification proves unreachable.
const TRAP: cranelift_codegen::ir::TrapCode = cranelift_codegen::ir::TrapCode::unwrap_user(1);

/// `a op b`, for `+`, `-` or `*`, at a site where the range facts prove both operands and the
/// result in the tagged range (ADR 0055 NB-3, `range.rs`): wrapping 64-bit machine arithmetic on
/// the tagged words, with no tag test, no overflow test and no promotion, and bit 0 of the
/// result forced to 1 (#2245), one `bor_imm` per site.
///
/// **Why forcing the tag changes no correct result.** A tagged `Int` `v` is the word
/// `2v + 1` (`una-rt`, `values.rs`): bit 0 is 1, and a handle is an even word other than 0.
/// When both operands are tagged, `a = 2x + 1` and `b = 2y + 1`, and the word computed is
///
/// - `+`: `(a - 1) + b = 2(x + y) + 1`;
/// - `-`: `(a - b) + 1 = 2(x - y) + 1`;
/// - `*`: `(a >> 1) * (b - 1) + 1 = x * 2y + 1 = 2xy + 1`, where `a >> 1` is arithmetic and
///   gives `x` exactly.
///
/// Each is computed modulo 2^64, and 2^64 is even, so the parity of each is that of the exact
/// value: odd. Bit 0 is already 1, and `r | 1 = r`. This holds for any two tagged operands,
/// whether or not the result fact holds; when it holds the word is also exactly the tagged word
/// of `x op y`, since `2(x op y) + 1` then lies in `[-2^63, 2^63)` and nothing wraps. So the
/// `bor_imm` changes the word only when an operand is not a tagged word, which a correct operand
/// fact excludes: a handle (an `Int` promoted past the tagged range, against its proven range)
/// or 0. Then it turns what could be an even word, a handle naming a live object of the heap,
/// into an odd word, an `Int` immediate: a wrong fact costs a wrong `Int` value at worst, as
/// ADR 0112 EL-2 bounds a wrong proof, never a word that the runtime would read, retain or
/// release as an object.
fn unchecked_word(builder: &mut FunctionBuilder<'_>, prim: Prim, a: Value, b: Value) -> Value {
    let word = match prim {
        Prim::Add => {
            let untagged = builder.ins().iadd_imm_s(a, -1);
            builder.ins().iadd(untagged, b)
        }
        Prim::Sub => {
            let difference = builder.ins().isub(a, b);
            builder.ins().iadd_imm_s(difference, 1)
        }
        _ => {
            let x = builder.ins().sshr_imm_s(a, 1);
            let twice_y = builder.ins().iadd_imm_s(b, -1);
            let product = builder.ins().imul(x, twice_y);
            builder.ins().iadd_imm_s(product, 1)
        }
    };
    builder.ins().bor_imm_s(word, 1)
}

/// `a mod b` over the integer words `a` and `b`, the dividend proven non-negative and both
/// proven tagged, in RB-7's defined form (ADR 0106, ADR 0112 EL-2, #1983): the unsigned
/// remainder of the untagged dividend by the magnitude of the untagged divisor, retagged.
///
/// With `a = 2x + 1`, `x >= 0`, and `b = 2y + 1`, `y != 0`, the Euclidean remainder of `x` by
/// `y` is the remainder of `x` by `|y|` (`spec/11 §4`: it lies in `[0, |y|)`), which for
/// `x >= 0` is the unsigned remainder. So the sign correction of `una_rt_int_mod` and its call
/// go, and nothing else: the zero-divisor test is the caller's, before this.
///
/// Defined at every pair of words, whatever the facts (RP-5): `|y|` is made at least 1, so the
/// division never traps, even on the word 0 or a word the zero test
/// did not see; and the result `r < |y| <= 2^62` is retagged as `2r + 1`, an odd word, an `Int`
/// immediate. A wrong fact (a negative dividend read as unsigned, a handle read as a number)
/// costs a wrong `Int` value, never a trap or a word the runtime would read as an object. O(1).
fn unsigned_remainder_word(
    builder: &mut FunctionBuilder<'_>,
    a: Value,
    b: Value,
    divisor: Divisor,
) -> Value {
    let x = builder.ins().sshr_imm_s(a, 1);
    let magnitude = match divisor {
        Divisor::Literal(k) => builder.ins().iconst(types::I64, k as i64),
        Divisor::Word => {
            // `|y|` as `(y ^ s) - s` with `s` the sign mask, then 1 in place of 0: `|y| | (|y|
            // == 0)`. With `y` in `[-2^62, 2^62)`, `|y|` cannot wrap.
            let y = builder.ins().sshr_imm_s(b, 1);
            let sign = builder.ins().sshr_imm_s(y, 63);
            let flipped = builder.ins().bxor(y, sign);
            let magnitude = builder.ins().isub(flipped, sign);
            let zero = builder.ins().icmp_imm_s(IntCC::Equal, magnitude, 0);
            let zero = builder.ins().uextend(types::I64, zero);
            builder.ins().bor(magnitude, zero)
        }
    };
    let r = builder.ins().urem(x, magnitude);
    let twice = builder.ins().ishl_imm_s(r, 1);
    builder.ins().bor_imm_s(twice, 1)
}

/// Whether `prim`, `+`, `-` or `*`, gives a result in the tagged range for any two operands in
/// the range of `int`, so that the unchecked machine operation computes it exactly ([`unchecked_word`])
/// and the range test of the result sees the exact value (#2482). It holds for `+` and `-` on
/// every type up to 32 bits and for `*` up to 16 bits; `*` on `I32` (`2^62` from two least
/// values) and on `U32` does not, nor does any operation on `I64` or `U64`.
fn exact_in_tagged(prim: Prim, int: una_core::IntType) -> bool {
    let (least, greatest) = (int.least(), int.greatest());
    let corners = match prim {
        Prim::Add => [least + least, greatest + greatest, 0, 0],
        Prim::Sub => [least - greatest, greatest - least, 0, 0],
        Prim::Mul => [
            least.saturating_mul(least),
            least.saturating_mul(greatest),
            greatest.saturating_mul(greatest),
            0,
        ],
        _ => return false,
    };
    corners
        .iter()
        .all(|corner| TAGGED.0 <= *corner && *corner <= TAGGED.1)
}

/// Whether every value of `int` fits a tagged word, so that its boxing never allocates
/// (`spec/18 §7`): a type of 32 bits or fewer, `I8` to `I32` and `U8` to `U32`. These are the
/// types whose word made beside a raw value is never a handle. `I64` and `U64` are raw too
/// (#3320), but their boxing may allocate ([`Lowerer::box_wide`]), so their word is counted.
fn raw_type(int: una_core::IntType) -> bool {
    int.bits() <= 32
}

/// The raw type of `ty` inside a body: a fixed-width type, refined or not, since its Core type
/// is that type (ADR 0107 rule 1: the representation follows the type alone; `I64` and `U64`
/// since #3320). `None` for every other type.
fn raw_int(ty: &Type) -> Option<una_core::IntType> {
    match ty {
        Type::Base {
            base: Base::Fixed(int),
            ..
        } => Some(*int),
        _ => None,
    }
}

/// Whether `int` is `I64` or `U64`, whose raw value is a whole 64-bit word: `I64` in two's
/// complement, `U64` as its bits, read unsigned (#3320).
fn wide(int: una_core::IntType) -> bool {
    int.bits() == 64
}

/// The raw value of the literal `digits` as a value of `int`, the 64 bits of the integer (a
/// `U64` past `2^63` read unsigned), when it lies in the range of `int`; else `None`.
fn raw_literal(digits: &str, int: una_core::IntType) -> Option<i64> {
    let n = digits.parse::<i128>().ok()?;
    if !(int.least()..=int.greatest()).contains(&n) {
        return None;
    }
    // In the range of a type of at most 64 bits: one of `i64` or `u64` holds it.
    i64::try_from(n).ok().or_else(|| {
        u64::try_from(n)
            .ok()
            .map(|bits| i64::from_ne_bytes(bits.to_ne_bytes()))
    })
}

/// `a op b` (`+`, `-` or `*`, `prim`) on the raw values `a` and `b` of `int`, `I64` or `U64`
/// ([`wide`]): the result reduced modulo `2^64`, and an `I8` flag that is 1 exactly when the
/// exact result lies outside the range of `int` (#3320). With no branch and no call:
/// - `I64` `+` and `-`: the sign rule of two's complement, `((a ^ r) & (b ^ r)) < 0` for a sum
///   and `((a ^ b) & (a ^ r)) < 0` for a difference;
/// - `U64` `+` and `-`: a sum below `a`, or `a` below `b`, read unsigned;
/// - `*`: the high 64 bits of the 128-bit product, which are the sign of the low ones for an
///   `I64` product that fits, and 0 for a `U64` one.
///
/// O(1): at most four instructions besides the operation.
fn wide_overflow(
    builder: &mut FunctionBuilder<'_>,
    prim: Prim,
    int: una_core::IntType,
    a: Value,
    b: Value,
) -> (Value, Value) {
    match (prim, int.signed()) {
        (Prim::Add, true) => {
            let r = builder.ins().iadd(a, b);
            let x = builder.ins().bxor(a, r);
            let y = builder.ins().bxor(b, r);
            let both = builder.ins().band(x, y);
            (r, builder.ins().icmp_imm_s(IntCC::SignedLessThan, both, 0))
        }
        (Prim::Sub, true) => {
            let r = builder.ins().isub(a, b);
            let x = builder.ins().bxor(a, b);
            let y = builder.ins().bxor(a, r);
            let both = builder.ins().band(x, y);
            (r, builder.ins().icmp_imm_s(IntCC::SignedLessThan, both, 0))
        }
        (Prim::Add, false) => {
            let r = builder.ins().iadd(a, b);
            (r, builder.ins().icmp(IntCC::UnsignedLessThan, r, a))
        }
        (Prim::Sub, false) => {
            let r = builder.ins().isub(a, b);
            (r, builder.ins().icmp(IntCC::UnsignedLessThan, a, b))
        }
        (_, true) => {
            let r = builder.ins().imul(a, b);
            let high = builder.ins().smulhi(a, b);
            let sign = builder.ins().sshr_imm_s(r, 63);
            (r, builder.ins().icmp(IntCC::NotEqual, high, sign))
        }
        (_, false) => {
            let r = builder.ins().imul(a, b);
            let high = builder.ins().umulhi(a, b);
            (r, builder.ins().icmp_imm_s(IntCC::NotEqual, high, 0))
        }
    }
}

/// The saturating `a op b` (`+`, `-` or `*`, `prim`) on the raw values of `int`, `I64` or
/// `U64` ([`wide`]): the result of [`wide_overflow`] where it is exact, else the bound of `int`
/// that the exact result passes (#3320): for `U64`, 0 below and its greatest value above; for
/// `I64`, the sign of the exact result picks the bound, which is the sign of `a` for `+` and `-`
/// (an `I64` sum passes the range only with operands of one sign, a difference only with
/// operands of two) and the sign of `a ^ b` for `*`. O(1), with no branch.
fn saturating_wide(
    builder: &mut FunctionBuilder<'_>,
    prim: Prim,
    int: una_core::IntType,
    a: Value,
    b: Value,
) -> Value {
    let (wrapped, over) = wide_overflow(builder, prim, int, a, b);
    let bound = match (int.signed(), prim) {
        (false, Prim::Sub) => builder.ins().iconst(types::I64, 0),
        (false, _) => builder.ins().iconst(types::I64, -1),
        (true, _) => {
            let signs = if prim == Prim::Mul {
                builder.ins().bxor(a, b)
            } else {
                a
            };
            // -1 when the exact result is negative, else 0; then `MIN` or `MAX`.
            let negative = builder.ins().sshr_imm_s(signs, 63);
            builder.ins().bxor_imm_s(negative, i64::MAX)
        }
    };
    let over = builder.ins().uextend(types::I64, over);
    let mask = builder.ins().ineg(over);
    let apart = builder.ins().bxor(wrapped, bound);
    let picked = builder.ins().band(apart, mask);
    builder.ins().bxor(wrapped, picked)
}

/// Whether `value`, an exact integer in 64 bits, lies in the range of `int`, a type of 32 bits
/// or fewer, as an `I8` flag: one unsigned comparison of `value` less the least value, which
/// sends every value below the least past the greatest (two instructions, one for an unsigned
/// type). `value` is exact when it is a sum, difference or negation of raw values, a product of
/// two signed raw values (at most `2^62` in magnitude), or a product of two unsigned raw values
/// read as unsigned (below `2^64`), so the test sees the exact result (`spec/18 §3`, §7).
fn raw_fits(builder: &mut FunctionBuilder<'_>, value: Value, int: una_core::IntType) -> Value {
    raw_in(builder, value, int.least(), int.greatest())
}

/// Whether `value`, an exact integer in 64 bits, lies in `[least, greatest]`, a range inside
/// the range of a raw type, as an `I8` flag ([`raw_fits`]). A `U64` value, whose bits are read
/// unsigned, is tested only against ranges with `least >= 0` (#3320): the source's range holds
/// the tested one, so the unsigned comparison of its bits is exact.
fn raw_in(builder: &mut FunctionBuilder<'_>, value: Value, least: i128, greatest: i128) -> Value {
    // The bounds come from raw types, so each fits an `i64` or, for `U64`, a `u64`, and their
    // difference a `u64`, compared as one.
    let extent = u64::try_from(greatest - least).unwrap_or(u64::MAX);
    let extent = i64::from_ne_bytes(extent.to_ne_bytes());
    let least = i64::try_from(least).unwrap_or(i64::MIN);
    let shifted = if least == 0 {
        value
    } else {
        builder.ins().iadd_imm_s(value, least.wrapping_neg())
    };
    builder
        .ins()
        .icmp_imm_s(IntCC::UnsignedLessThanOrEqual, shifted, extent)
}

/// `a / b` or `a mod b` (`prim`) on the raw values `a` and `b` of `int`, any fixed-width type
/// (`I64` and `U64` since #3320), Euclidean as on every integer type (`spec/18 §2`,
/// `spec/11`): the remainder `r` lies in `[0, |b|)` and the quotient `q` satisfies
/// `a = b * q + r`. The exact
/// result in 64 bits, before the `overflow` test of `spec/18 §3` ([`raw_fits`]), with no runtime
/// call and no branch (ADR 0107 rule 1, #3352).
///
/// - An unsigned type: both values are zero-extended, so the unsigned quotient and remainder are
///   the Euclidean ones.
/// - A signed type: the truncating quotient and remainder of the sign-extended values, then,
///   when the remainder is negative, the remainder plus `|b|` and the quotient less the sign of
///   `b` (so `-7 / 2` is -4, `-7 / -2` is 4, and both remainders are 1). For a type of 32 bits
///   or fewer the values lie within `2^31` in magnitude, so the 64-bit `sdiv` never overflows,
///   and the least value of the type divided by -1 gives `2^(w - 1)`, which the `overflow` test
///   then sees. For `I64` (#3320) the caller tests that one quotient before, and the adjustments
///   wrap modulo `2^64` to the exact results, which lie in the type: a quotient adjusted by the
///   sign of `b` has `|b| >= 2`, and a remainder plus `|b|` lies in `[0, |b|)`, even for `b` the
///   least value, whose `|b|` wraps to itself.
/// - `U64` (#3320): its bits read unsigned, as `udiv` and `urem` read them.
///
/// The zero-divisor test is the caller's, before this. Still, the divisor is made 1 where it is
/// 0, so the division never traps whatever reaches it (as [`unsigned_remainder_word`] does).
/// O(1): one division, or two on a signed quotient, and at most eight other instructions.
fn raw_divide(
    builder: &mut FunctionBuilder<'_>,
    prim: Prim,
    int: una_core::IntType,
    a: Value,
    b: Value,
) -> Value {
    let zero = builder.ins().icmp_imm_s(IntCC::Equal, b, 0);
    let zero = builder.ins().uextend(types::I64, zero);
    let mut divisor = builder.ins().bor(b, zero);
    // `I64` (#3320): the least value divided by -1 has no 64-bit quotient, and the machine's
    // `sdiv` traps on it. The caller faults on that quotient first; the divisor is still made
    // 1 there, so neither division traps, and the remainder is 0, its Euclidean value.
    if wide(int) && int.signed() {
        let least = builder.ins().icmp_imm_s(IntCC::Equal, a, i64::MIN);
        let minus_one = builder.ins().icmp_imm_s(IntCC::Equal, divisor, -1);
        let both = builder.ins().band(least, minus_one);
        // -1 on that pair, else 0; then the divisor's bits flipped to 1's under it.
        let both = builder.ins().uextend(types::I64, both);
        let mask = builder.ins().ineg(both);
        let apart = builder.ins().bxor_imm_s(divisor, 1);
        let flip = builder.ins().band(apart, mask);
        divisor = builder.ins().bxor(divisor, flip);
    }
    if !int.signed() {
        return if prim == Prim::Div {
            builder.ins().udiv(a, divisor)
        } else {
            builder.ins().urem(a, divisor)
        };
    }
    let r = builder.ins().srem(a, divisor);
    // -1 when the truncated remainder is negative, else 0.
    let negative = builder.ins().sshr_imm_s(r, 63);
    // -1 when the divisor is negative, else 0.
    let sign_mask = builder.ins().sshr_imm_s(divisor, 63);
    if prim == Prim::Div {
        let q = builder.ins().sdiv(a, divisor);
        // The sign of the divisor, 1 or -1, subtracted only when the remainder is negative.
        let sign = builder.ins().bor_imm_s(sign_mask, 1);
        let step = builder.ins().band(negative, sign);
        builder.ins().isub(q, step)
    } else {
        // `|b|` as `(b ^ s) - s`, added only when the remainder is negative.
        let flipped = builder.ins().bxor(divisor, sign_mask);
        let magnitude = builder.ins().isub(flipped, sign_mask);
        let step = builder.ins().band(negative, magnitude);
        builder.ins().iadd(r, step)
    }
}

/// The method `op` of `spec/18 §5` on the raw values `a` and `b` of `int`, any fixed-width type
/// (`I64` and `U64` since #3320), as a raw value of `int` (ADR 0107 rule 1: one or two
/// instructions, no runtime call, no arbitrary-precision integer). `b` is the second operand, or
/// the shift's amount, already tested to lie in `0` to `w - 1`; `bit_not` ignores it.
///
/// A raw value of `int` is its integer in 64 bits: sign-extended when `int` is signed,
/// zero-extended otherwise. Each operand is below `2^32` in magnitude, so a sum or difference
/// is exact in 64 bits, and so is a product of two signed values (at most `2^62`) or of two
/// unsigned values read as unsigned (below `2^64`). Then:
/// - the wrapping methods, the bit methods and `wrapping_shift_left` keep the low `w` bits of
///   the 64-bit result, which are those of the exact result reduced modulo `2^w`;
/// - the saturating methods clamp the exact result to `[lo, hi]`, as signed integers, but
///   `saturating_mul` on an unsigned type, whose product can pass `2^63`, clamps the unsigned
///   product to `hi` (it is never below 0);
/// - `shift_right` is the arithmetic shift of a signed value, which rounds toward negative
///   infinity, and the logical shift of an unsigned one.
///
/// Every result then ends in a normalize, a reduction to `w` bits and the extension of the
/// type's sign, so it is a raw value of `int` again. On `I64` and `U64` (#3320) a raw value is
/// the whole 64-bit word, so the wrapping, bit and shift methods are the machine's operations
/// themselves, and the saturating ones read the operation's overflow ([`saturating_wide`]).
/// O(1), with no branch.
fn fixed_raw(
    builder: &mut FunctionBuilder<'_>,
    op: una_core::FixedOp,
    int: una_core::IntType,
    a: Value,
    b: Value,
) -> Value {
    use una_core::FixedOp;
    let signed = int.signed();
    let clamp = |builder: &mut FunctionBuilder<'_>, exact: Value| {
        let least = i64::try_from(int.least()).unwrap_or(i64::MIN);
        let greatest = i64::try_from(int.greatest()).unwrap_or(i64::MAX);
        let least = builder.ins().iconst(types::I64, least);
        let greatest = builder.ins().iconst(types::I64, greatest);
        let below = builder.ins().smin(exact, greatest);
        builder.ins().smax(below, least)
    };
    let result = match op {
        // `I64` and `U64` (#3320): the exact result passes 64 bits, so the clamp reads the
        // overflow of the machine operation instead ([`saturating_wide`]).
        FixedOp::SaturatingAdd if wide(int) => saturating_wide(builder, Prim::Add, int, a, b),
        FixedOp::SaturatingSub if wide(int) => saturating_wide(builder, Prim::Sub, int, a, b),
        FixedOp::SaturatingMul if wide(int) => saturating_wide(builder, Prim::Mul, int, a, b),
        FixedOp::WrappingAdd => builder.ins().iadd(a, b),
        FixedOp::WrappingSub => builder.ins().isub(a, b),
        FixedOp::WrappingMul => builder.ins().imul(a, b),
        FixedOp::SaturatingAdd => {
            let exact = builder.ins().iadd(a, b);
            clamp(builder, exact)
        }
        FixedOp::SaturatingSub => {
            let exact = builder.ins().isub(a, b);
            clamp(builder, exact)
        }
        FixedOp::SaturatingMul if signed => {
            let exact = builder.ins().imul(a, b);
            clamp(builder, exact)
        }
        FixedOp::SaturatingMul => {
            let exact = builder.ins().imul(a, b);
            let greatest = i64::try_from(int.greatest()).unwrap_or(i64::MAX);
            let greatest = builder.ins().iconst(types::I64, greatest);
            builder.ins().umin(exact, greatest)
        }
        FixedOp::BitAnd => builder.ins().band(a, b),
        FixedOp::BitOr => builder.ins().bor(a, b),
        FixedOp::BitXor => builder.ins().bxor(a, b),
        FixedOp::BitNot => builder.ins().bnot(a),
        FixedOp::ShiftRight if signed => builder.ins().sshr(a, b),
        FixedOp::ShiftRight => builder.ins().ushr(a, b),
        FixedOp::WrappingShiftLeft => builder.ins().ishl(a, b),
    };
    normalize(builder, int, result)
}

/// The raw value of `int` whose bits are the low `w` bits of `value`: for a type of 32 bits or
/// fewer, reduced to `w` bits, then sign-extended for a signed type and zero-extended for an
/// unsigned one, two instructions; for `I64` and `U64`, `value` itself (#3320).
fn normalize(builder: &mut FunctionBuilder<'_>, int: una_core::IntType, value: Value) -> Value {
    let narrow = match int.bits() {
        8 => types::I8,
        16 => types::I16,
        32 => types::I32,
        // `I64` and `U64` (#3320): every 64-bit value is a raw value of the type already.
        _ => return value,
    };
    let low = builder.ins().ireduce(narrow, value);
    if int.signed() {
        builder.ins().sextend(types::I64, low)
    } else {
        builder.ins().uextend(types::I64, low)
    }
}

/// The least and the greatest integer of a tagged word, `2v + 1` in 64 bits.
const TAGGED: (i128, i128) = (-(1_i128 << 62), (1_i128 << 62) - 1);

/// Whether the word `a` is a small integer, a tagged word, of `[least, greatest]` clamped to
/// the tagged range, as a word, 1 or 0 (#2461): one tag test and one unsigned comparison of `a`
/// less the least word, O(1) with no branch. A handle, an even word other than 0, and the
/// word 0 are never inside: a big integer, outside the tagged range, is not a small one.
fn small_in_word(
    builder: &mut FunctionBuilder<'_>,
    a: Value,
    least: i128,
    greatest: i128,
) -> Value {
    let least = least.max(TAGGED.0);
    let greatest = greatest.min(TAGGED.1);
    // Both words lie in `[-2^63 + 1, 2^63 - 1]`, so each fits an `i64` and their difference a
    // `u64`; an empty range tests nothing in, by a comparison with a word no offset is below.
    let low = 2 * least + 1;
    let high = 2 * greatest + 1;
    if high < low {
        return builder.ins().iconst(types::I64, 0);
    }
    let tag = builder.ins().band_imm_s(a, 1);
    let offset = builder.ins().iadd_imm_s(a, (-low) as i64);
    let width = (high - low) as u64 as i64;
    let within = builder
        .ins()
        .icmp_imm_s(IntCC::UnsignedLessThanOrEqual, offset, width);
    let within = builder.ins().uextend(types::I64, within);
    builder.ins().band(tag, within)
}

/// Whether the integer word `b` is not zero, as a flag: a zero is always the tagged word 1 (the
/// canonical representation), so one comparison (#2461).
fn nonzero_word(builder: &mut FunctionBuilder<'_>, b: Value) -> Value {
    builder.ins().icmp_imm_s(IntCC::NotEqual, b, 1)
}

/// `not` of the `Bool` word `a`, as a flag: 1 for the word 0, and 0 for every other word, as a
/// branch on `a` reads it. The flag is 0 or 1 for any word, so its word is a `Bool` word and
/// never a handle. One comparison, O(1), no branch.
fn not_word(builder: &mut FunctionBuilder<'_>, a: Value) -> Value {
    builder.ins().icmp_imm_s(IntCC::Equal, a, 0)
}

#[cfg(test)]
mod tests {
    use una_core::IntType;

    use super::*;

    fn named(module: &str, name: &str) -> Type {
        base(Base::Named {
            module: module.to_owned(),
            name: name.to_owned(),
            args: Vec::new(),
        })
    }

    /// The operations that `una-check` declares in edition 0.5 for a package that imports the
    /// server and `std.limit`, which has every one: the module, the capability, the operation
    /// and whether it declares `fails`.
    fn declared_operations() -> Vec<(String, String, String, bool)> {
        use una_check::{ModuleInput, PackageInput, check_types};
        let manifest_text = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.5\"\n";
        let mut sources = una_syntax::SourceDb::new();
        let mut interner = una_syntax::Interner::new();
        let manifest = sources.add("una.toml", manifest_text.as_bytes());
        let settings = una_project::parse_manifest(manifest_text).0;
        let text = "module m\n\nimport std.host (HttpServer)\nimport std.limit (Limit)\n";
        let id = sources.add("src/m.una", text.as_bytes());
        let keywords = una_syntax::KeywordSet::V0_5;
        let lexed = una_syntax::lex_in(sources.file(id), id, &mut interner, keywords);
        let parsed = una_syntax::parse(&lexed, id, &interner);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        let checked = check_types(&PackageInput {
            sources: &sources,
            interner: &interner,
            single: false,
            modules: vec![ModuleInput {
                id,
                tree: &parsed.file,
                broken: false,
            }],
            manifest: Some(manifest),
            settings: &settings,
            run: None,
            earlier_errors: false,
            locks: &[],
        });
        let host = checked.program.host.iter().map(|decl| (HOST_MODULE, decl));
        let limit = checked
            .program
            .modules
            .iter()
            .filter(|module| module.path == una_core::LIMIT_MODULE)
            .flat_map(|module| &module.decls)
            .map(|decl| (una_core::LIMIT_MODULE, decl));
        let mut found = Vec::new();
        for (module, decl) in host.chain(limit) {
            if let Decl::Cap { name, ops } = decl {
                for op in ops {
                    // What a failure holds is known wherever one is declared.
                    assert_eq!(op.fails.is_some(), op.error.is_some(), "{name}.{}", op.name);
                    found.push((
                        module.to_owned(),
                        name.clone(),
                        op.name.clone(),
                        op.fails.is_some(),
                    ));
                }
            }
        }
        found.sort();
        found
    }

    /// The runtime performs each operation that Core declares and no other, and the ones that
    /// fail are those of the specification (`spec/14 §3`, `spec/24 §1`, `spec/27 §10`, `spec/31
    /// §1`).
    #[test]
    fn the_runtime_performs_exactly_the_operations_that_core_declares() {
        let declared = declared_operations();
        let mut performed: Vec<(String, String, String)> = HOST_OPERATIONS
            .iter()
            .map(|(module, name, op, _)| {
                ((*module).to_owned(), (*name).to_owned(), (*op).to_owned())
            })
            .collect();
        performed.sort();
        let all: Vec<(String, String, String)> = declared
            .iter()
            .map(|(module, name, op, _)| (module.clone(), name.clone(), op.clone()))
            .collect();
        assert_eq!(performed, all);
        let total: Vec<String> = declared
            .iter()
            .filter(|(_, _, _, fails)| !fails)
            .map(|(_, name, op, _)| format!("{name}.{op}"))
            .collect();
        assert_eq!(
            total,
            ["Clock.now", "Console.print", "Env.get", "HttpServer.close"]
        );
    }

    /// A word is bound only as its own kind. A type parameter stands for any kind but a tuple,
    /// which is no type of the surface language (`spec/17 §4`).
    #[test]
    fn a_word_is_bound_as_its_own_kind() {
        let kinds = [
            Kind::Int,
            Kind::Bool,
            Kind::Text,
            Kind::Unit,
            Kind::Data,
            Kind::List,
            Kind::Map,
            Kind::Fn,
            Kind::Hashed,
            Kind::Right,
            Kind::F64,
            Kind::F32,
            Kind::Tuple,
            Kind::Dense,
            Kind::Coll,
        ];
        for a in kinds {
            for b in kinds {
                assert_eq!(same_word(a, b), a == b, "{a:?} as {b:?}");
            }
            assert_eq!(same_word(a, Kind::Any), a != Kind::Tuple, "{a:?}");
            assert_eq!(same_word(Kind::Any, a), a != Kind::Tuple, "{a:?}");
        }
        assert!(same_word(Kind::Any, Kind::Any));
    }

    /// The function `(a, b) -> a op b` of [`unchecked_word`], or, with `operands`, the same
    /// function of no parameters over those two constant words; with `optimized`, after the
    /// mid-end of the instruction set that `una build` compiles for (opt level `speed`).
    fn unchecked_function(
        prim: Prim,
        operands: Option<(i64, i64)>,
        optimized: bool,
    ) -> cranelift_codegen::ir::Function {
        use cranelift_codegen::Context;
        use cranelift_codegen::control::ControlPlane;
        use cranelift_codegen::ir::{Function, Signature, UserFuncName};
        use cranelift_frontend::FunctionBuilderContext;

        let isa = crate::isa().unwrap();
        let mut signature = Signature::new(isa.default_call_conv());
        if operands.is_none() {
            signature.params.push(AbiParam::new(types::I64));
            signature.params.push(AbiParam::new(types::I64));
        }
        signature.returns.push(AbiParam::new(types::I64));
        let mut func = Function::with_name_signature(UserFuncName::user(0, 0), signature);
        let mut context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut func, &mut context);
            let block = builder.create_block();
            builder.append_block_params_for_function_params(block);
            builder.switch_to_block(block);
            builder.seal_block(block);
            let (a, b) = match operands {
                Some((a, b)) => (
                    builder.ins().iconst(types::I64, a),
                    builder.ins().iconst(types::I64, b),
                ),
                None => {
                    let params = builder.block_params(block);
                    (params[0], params[1])
                }
            };
            let result = unchecked_word(&mut builder, prim, a, b);
            builder.ins().return_(&[result]);
            builder.finalize(isa.frontend_config());
        }
        if !optimized {
            return func;
        }
        let mut context = Context::for_function(func);
        context
            .optimize(isa.as_ref(), &mut ControlPlane::default())
            .unwrap();
        context.func
    }

    /// The word `a op b` of [`unchecked_word`] on two constant words, as Cranelift's own
    /// constant folding computes it in the mid-end of `una build`: the 64-bit semantics of the
    /// instructions it emits, without running them.
    fn unchecked_constant(prim: Prim, a: i64, b: i64) -> i64 {
        use cranelift_codegen::ir::InstructionData;
        let func = unchecked_function(prim, Some((a, b)), true);
        let entry = func.layout.entry_block().unwrap();
        let last = func.layout.last_inst(entry).unwrap();
        let returned = func.dfg.inst_args(last)[0];
        let defined = func.dfg.value_def(returned).unwrap_inst();
        match func.dfg.insts[defined] {
            InstructionData::UnaryImm { imm, .. } => imm.bits(),
            _ => panic!("not folded to a constant:\n{}", func.display()),
        }
    }

    const PRIMS: [Prim; 3] = [Prim::Add, Prim::Sub, Prim::Mul];

    /// The function of no parameter, or with `param` of one word, that returns the word `body`
    /// builds from its argument (a constant word without `param`); with `optimized`, after the
    /// mid-end of `una build` (opt level `speed`), which folds constants.
    fn word_function(
        param: Option<i64>,
        optimized: bool,
        body: impl FnOnce(&mut FunctionBuilder<'_>, Value) -> Value,
    ) -> cranelift_codegen::ir::Function {
        use cranelift_codegen::Context;
        use cranelift_codegen::control::ControlPlane;
        use cranelift_codegen::ir::{Function, Signature, UserFuncName};
        use cranelift_frontend::FunctionBuilderContext;

        let isa = crate::isa().unwrap();
        let mut signature = Signature::new(isa.default_call_conv());
        if param.is_none() {
            signature.params.push(AbiParam::new(types::I64));
        }
        signature.returns.push(AbiParam::new(types::I64));
        let mut func = Function::with_name_signature(UserFuncName::user(0, 0), signature);
        let mut context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut func, &mut context);
            let block = builder.create_block();
            builder.append_block_params_for_function_params(block);
            builder.switch_to_block(block);
            builder.seal_block(block);
            let a = match param {
                Some(word) => builder.ins().iconst(types::I64, word),
                None => builder.block_params(block)[0],
            };
            let result = body(&mut builder, a);
            let result = if builder.func.dfg.value_type(result) == types::I64 {
                result
            } else {
                builder.ins().uextend(types::I64, result)
            };
            builder.ins().return_(&[result]);
            builder.finalize(isa.frontend_config());
        }
        if !optimized {
            return func;
        }
        let mut context = Context::for_function(func);
        context
            .optimize(isa.as_ref(), &mut ControlPlane::default())
            .unwrap();
        context.func
    }

    /// The word `body` gives for the constant word `a`, as the mid-end of `una build` folds it:
    /// the 64-bit semantics of the instructions emitted, without running them.
    fn folded(a: i64, body: impl FnOnce(&mut FunctionBuilder<'_>, Value) -> Value) -> i64 {
        use cranelift_codegen::ir::InstructionData;
        let func = word_function(Some(a), true, body);
        let entry = func.layout.entry_block().unwrap();
        let last = func.layout.last_inst(entry).unwrap();
        let returned = func.dfg.inst_args(last)[0];
        let defined = func.dfg.value_def(returned).unwrap_inst();
        match func.dfg.insts[defined] {
            InstructionData::UnaryImm { imm, .. } => imm.bits(),
            _ => panic!("not folded to a constant:\n{}", func.display()),
        }
    }

    /// Words around each bound of `[least, greatest]` and of the tagged range: the tagged word
    /// of each integer near them and the even words beside it, and the extreme words.
    fn probe_words(least: i128, greatest: i128) -> Vec<i64> {
        let mut words = vec![
            0,
            1,
            -1,
            2,
            -2,
            i64::MIN,
            i64::MAX,
            i64::MIN + 1,
            i64::MAX - 1,
        ];
        for bound in [least, greatest, TAGGED.0, TAGGED.1, 0] {
            for delta in -2..=2 {
                let v = bound + delta;
                let word = 2 * v + 1;
                for w in [word - 1, word, word + 1] {
                    if let Ok(w) = i64::try_from(w) {
                        words.push(w);
                    }
                }
            }
        }
        words
    }

    #[test]
    fn the_unchecked_operation_is_kept_only_where_it_computes_a_fixed_result_exactly_2482() {
        use una_core::IntType;
        for int in IntType::ALL {
            let small = int.bits() <= 32;
            assert_eq!(exact_in_tagged(Prim::Add, int), small, "{int:?}");
            assert_eq!(exact_in_tagged(Prim::Sub, int), small, "{int:?}");
            assert_eq!(exact_in_tagged(Prim::Mul, int), int.bits() <= 16, "{int:?}");
            assert!(!exact_in_tagged(Prim::Div, int), "{int:?}");
        }
    }

    #[test]
    fn the_range_test_takes_exactly_the_small_integers_of_the_range_2461() {
        // A conversion to each fixed-width type and the amount of a shift in each width: the
        // test is 1 exactly for a tagged word whose integer lies in the range and in the tagged
        // range, never for a handle (even), the word 0, or a word just outside.
        let mut ranges: Vec<(i128, i128)> = IntType::ALL
            .into_iter()
            .map(|int| (int.least(), int.greatest()))
            .collect();
        ranges.extend(IntType::ALL.map(|int| (0, i128::from(int.bits()) - 1)));
        for (least, greatest) in ranges {
            for word in probe_words(least, greatest) {
                let value = i128::from(word >> 1);
                let expected = word & 1 == 1
                    && least <= value
                    && value <= greatest
                    && TAGGED.0 <= value
                    && value <= TAGGED.1;
                let got = folded(word, |builder, a| {
                    small_in_word(builder, a, least, greatest)
                });
                assert_eq!(
                    got,
                    i64::from(expected),
                    "[{least}, {greatest}] at word {word}"
                );
            }
        }
    }

    #[test]
    fn the_range_test_is_a_tag_test_and_one_comparison_without_a_branch_2461() {
        // O(1) per conversion or shift: `band` of the tag, the offset, one unsigned comparison,
        // and no branch until the one that `fault_unless` adds.
        let lowered = word_function(None, false, |builder, a| small_in_word(builder, a, 0, 255));
        assert_eq!(
            instructions(&lowered),
            [
                "iconst.i64 1",
                "band v0, v1",
                "iconst.i64 -1",
                "iadd v0, v3",
                "iconst.i64 510",
                "icmp ule v4, v5",
                "uextend.i64 v6",
                "band v2, v7",
                "return v8",
            ],
            "{}",
            lowered.display()
        );
    }

    #[test]
    fn the_zero_test_is_one_comparison_with_the_word_of_zero_2461() {
        for (word, nonzero) in [(1, 0), (3, 1), (-1, 1), (i64::MAX, 1), (i64::MIN + 1, 1)] {
            assert_eq!(folded(word, nonzero_word), nonzero, "word {word}");
        }
        let lowered = word_function(None, false, nonzero_word);
        assert_eq!(
            instructions(&lowered),
            [
                "iconst.i64 1",
                "icmp ne v0, v1",
                "uextend.i64 v2",
                "return v3"
            ],
            "{}",
            lowered.display()
        );
    }

    #[test]
    fn not_gives_a_bool_word_for_every_word_3528() {
        // 1 for the word 0 and 0 for any other: the two `Bool` words, tagged integers, handles
        // and the extreme words. So `not` twice is 0 or 1 too, and agrees with a branch.
        for word in probe_words(-1, 255) {
            let answer = folded(word, not_word);
            assert_eq!(answer, i64::from(word == 0), "word {word}");
            assert_eq!(
                folded(answer, not_word),
                i64::from(word != 0),
                "word {word}"
            );
        }
        let lowered = word_function(None, false, not_word);
        assert_eq!(
            instructions(&lowered),
            [
                "iconst.i64 0",
                "icmp eq v0, v1",
                "uextend.i64 v2",
                "return v3"
            ],
            "{}",
            lowered.display()
        );
    }

    /// The instructions of `func`'s entry block, without comments: the right-hand side of each
    /// definition, then the `return`.
    fn instructions(func: &cranelift_codegen::ir::Function) -> Vec<String> {
        func.display()
            .to_string()
            .lines()
            .map(|line| line.split(" ; ").next().unwrap_or(line).trim())
            .filter_map(|line| {
                line.split_once(" = ")
                    .map(|(_, rhs)| rhs.to_owned())
                    .or_else(|| line.starts_with("return").then(|| line.to_owned()))
            })
            .collect()
    }

    #[test]
    fn an_unchecked_operation_forces_the_tag_bit_of_its_result_2245() {
        // The lowering of `+`, `-` and `*` at a machine-width site ends with `bor` 1 on the
        // arithmetic's word: one instruction per site, which the mid-end of `una build` keeps.
        let expected: [(Prim, &[&str]); 3] = [
            (
                Prim::Add,
                &[
                    "iconst.i64 -1",
                    "iadd v0, v2",
                    "iadd v3, v1",
                    "iconst.i64 1",
                    "bor v4, v5",
                    "return v6",
                ],
            ),
            (
                Prim::Sub,
                &[
                    "isub v0, v1",
                    "iconst.i64 1",
                    "iadd v2, v3",
                    "iconst.i64 1",
                    "bor v4, v5",
                    "return v6",
                ],
            ),
            (
                Prim::Mul,
                &[
                    "iconst.i64 1",
                    "sshr v0, v2",
                    "iconst.i64 -1",
                    "iadd v1, v4",
                    "imul v3, v5",
                    "iconst.i64 1",
                    "iadd v6, v7",
                    "iconst.i64 1",
                    "bor v8, v9",
                    "return v10",
                ],
            ),
        ];
        for (prim, lines) in expected {
            let lowered = unchecked_function(prim, None, false);
            assert_eq!(
                instructions(&lowered),
                lines,
                "{prim:?}:\n{}",
                lowered.display()
            );
            let optimized = unchecked_function(prim, None, true);
            let after = instructions(&optimized);
            let ors = after.iter().filter(|line| line.starts_with("bor ")).count();
            let returned = after[after.len() - 2].clone();
            assert!(
                ors == 1 && returned.starts_with("bor "),
                "{prim:?}: the mid-end dropped the tag:\n{}",
                optimized.display()
            );
        }
    }

    /// The tagged word of `v`, as `una-rt` makes it.
    fn tagged(v: i64) -> i64 {
        (v << 1) | 1
    }

    #[test]
    fn the_forced_tag_changes_no_result_in_the_tagged_range_2245() {
        // Every pair of operands from the edges of the tagged range, and around 0, whose exact
        // result is in range too: the word is the tagged word of the exact result, bit for bit.
        const LOW: i64 = -(1 << 62);
        const HIGH: i64 = (1 << 62) - 1;
        let edges = [
            LOW,
            LOW + 1,
            LOW / 2,
            -(1 << 31),
            -3,
            -2,
            -1,
            0,
            1,
            2,
            3,
            (1 << 31) - 1,
            HIGH / 2,
            HIGH / 2 + 1,
            HIGH - 1,
            HIGH,
        ];
        let mut compared = 0;
        for prim in PRIMS {
            for x in edges {
                for y in edges {
                    let (x, y) = (i128::from(x), i128::from(y));
                    let exact = match prim {
                        Prim::Add => x + y,
                        Prim::Sub => x - y,
                        _ => x * y,
                    };
                    let Ok(exact) = i64::try_from(exact) else {
                        continue;
                    };
                    if !(LOW..=HIGH).contains(&exact) {
                        continue;
                    }
                    let (a, b) = (tagged(x as i64), tagged(y as i64));
                    assert_eq!(
                        unchecked_constant(prim, a, b),
                        tagged(exact),
                        "{prim:?} {x} {y}"
                    );
                    compared += 1;
                }
            }
        }
        // Results at both edges are among them: `LOW + 0`, `HIGH - 0`, `LOW * 1`, `HIGH * 1`.
        assert!(compared > 300, "{compared}");
        // A wrong result fact alone, on tagged operands, still gives an odd word.
        for prim in PRIMS {
            for (x, y) in [(HIGH, HIGH), (LOW, LOW), (HIGH, LOW), (LOW, -1)] {
                let word = unchecked_constant(prim, tagged(x), tagged(y));
                assert_eq!(word & 1, 1, "{prim:?} {x} {y}");
            }
        }
    }

    #[test]
    fn a_wrong_operand_fact_yields_an_odd_word_never_a_handle_2245() {
        // An operand that a wrong fact takes for a tagged word while it is a handle (an even
        // word other than 0, as a promoted `Int` is) or 0. Without the forced tag, `+` and `-`
        // of a handle and a tagged word give an even word: one that could name a live object.
        let handles = [
            2_i64,
            4,
            6,
            0x1000,
            0x7ffe,
            1 << 40,
            i64::MAX - 1,
            i64::MIN,
            0,
        ];
        let tagged_words = [
            tagged(0),
            tagged(1),
            tagged(-1),
            tagged(7),
            tagged((1 << 62) - 1),
        ];
        for prim in PRIMS {
            for h in handles {
                for t in tagged_words {
                    for (a, b) in [(h, t), (t, h), (h, h)] {
                        let word = unchecked_constant(prim, a, b);
                        assert_eq!(word & 1, 1, "{prim:?} {a:#x} {b:#x}: {word:#x}");
                    }
                }
            }
        }
        // The forced tag is what makes it so: `+` of the handle 4 and the tagged 0 is 4 before it.
        assert_eq!(4_i64 - 1 + tagged(0), 4);
        assert_eq!(unchecked_constant(Prim::Add, 4, tagged(0)), 5);
    }

    #[test]
    fn each_type_argument_takes_the_descriptor_of_its_form() {
        // `spec/20 §7`: the descriptor a call passes for each type argument under the
        // constraint of its parameter. A wrong one makes the runtime count a fault (`generic`),
        // which the debug runtime's check reports, so every runnable program of the
        // differential test checks the descriptors its calls pass.
        let cases = [
            (base(Base::Int), Constraint::Integer, Some(Descriptor::Int)),
            (
                base(Base::Fixed(IntType::U64)),
                Constraint::Ord,
                Some(Descriptor::Fixed(IntType::U64)),
            ),
            (
                base(Base::Fixed(IntType::I8)),
                Constraint::Eq,
                Some(Descriptor::Fixed(IntType::I8)),
            ),
            (base(Base::Text), Constraint::Ord, Some(Descriptor::Text)),
            (
                named("app", "Level"),
                Constraint::Ord,
                Some(Descriptor::Sum(5)),
            ),
            (
                named("app", "Box"),
                Constraint::Eq,
                Some(Descriptor::Structural(5)),
            ),
            (
                named(PRELUDE_MODULE, "List"),
                Constraint::Eq,
                Some(Descriptor::Structural(5)),
            ),
            (
                base(Base::Bool),
                Constraint::Eq,
                Some(Descriptor::Structural(5)),
            ),
            (base(Base::Param("T".to_owned())), Constraint::Ord, None),
        ];
        for (ty, constraint, expected) in cases {
            assert_eq!(
                constant_descriptor(&ty, constraint, &mut |_| 5),
                expected,
                "{ty:?}"
            );
        }
        assert_eq!(descriptor_name("T"), "$T");
        assert_eq!(kind(&descriptor_type()), Ok(Kind::Bool));
    }

    /// The word `body` gives for the constant words `a` and `b`, as the mid-end of `una build`
    /// folds it; with `optimized` false, the function as emitted, with the two words as
    /// parameters, for a look at its instructions.
    fn pair_function(
        operands: Option<(i64, i64)>,
        optimized: bool,
        body: impl FnOnce(&mut FunctionBuilder<'_>, Value, Value) -> Value,
    ) -> cranelift_codegen::ir::Function {
        use cranelift_codegen::Context;
        use cranelift_codegen::control::ControlPlane;
        use cranelift_codegen::ir::{Function, Signature, UserFuncName};
        use cranelift_frontend::FunctionBuilderContext;

        let isa = crate::isa().unwrap();
        let mut signature = Signature::new(isa.default_call_conv());
        if operands.is_none() {
            signature.params.push(AbiParam::new(types::I64));
            signature.params.push(AbiParam::new(types::I64));
        }
        signature.returns.push(AbiParam::new(types::I64));
        let mut func = Function::with_name_signature(UserFuncName::user(0, 0), signature);
        let mut context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut func, &mut context);
            let block = builder.create_block();
            builder.append_block_params_for_function_params(block);
            builder.switch_to_block(block);
            builder.seal_block(block);
            let (a, b) = match operands {
                Some((a, b)) => (
                    builder.ins().iconst(types::I64, a),
                    builder.ins().iconst(types::I64, b),
                ),
                None => {
                    let params = builder.block_params(block);
                    (params[0], params[1])
                }
            };
            let result = body(&mut builder, a, b);
            builder.ins().return_(&[result]);
            builder.finalize(isa.frontend_config());
        }
        if !optimized {
            return func;
        }
        let mut context = Context::for_function(func);
        context
            .optimize(isa.as_ref(), &mut ControlPlane::default())
            .unwrap();
        context.func
    }

    /// The word of [`outside_fixed`] on constant words, as the mid-end of `una build` folds it.
    fn outside_constant(desc: i64, a: i64, b: i64) -> i64 {
        use cranelift_codegen::ir::InstructionData;
        let func = pair_function(Some((a, b)), true, |builder, a, b| {
            let desc = builder.ins().iconst(types::I64, desc);
            outside_fixed(builder, desc, a, b)
        });
        let entry = func.layout.entry_block().unwrap();
        let last = func.layout.last_inst(entry).unwrap();
        let returned = func.dfg.inst_args(last)[0];
        let defined = func.dfg.value_def(returned).unwrap_inst();
        match func.dfg.insts[defined] {
            InstructionData::UnaryImm { imm, .. } => imm.bits(),
            _ => panic!("not folded to a constant:\n{}", func.display()),
        }
    }

    #[test]
    fn the_inline_range_test_is_the_range_of_each_fixed_width_type_3313() {
        // Both ends of every width and of the tagged range, and one step outside each, as either
        // operand.
        let mut values = vec![0, TAGGED.0, TAGGED.0 + 1, TAGGED.1 - 1, TAGGED.1];
        for int in IntType::ALL {
            for end in [int.least(), int.greatest()] {
                values.extend([end - 1, end, end + 1]);
            }
        }
        values.retain(|x| (TAGGED.0..=TAGGED.1).contains(x));
        values.sort_unstable();
        values.dedup();
        for int in IntType::ALL {
            let desc = Descriptor::Fixed(int).word();
            for &x in &values {
                let word = (2 * x + 1) as i64;
                let fits = int.least() <= x && x <= int.greatest();
                for (a, b) in [(word, word), (word, 1), (1, word)] {
                    assert_eq!(outside_constant(desc, a, b) == 0, fits, "{x} in {int:?}");
                }
            }
        }
    }

    #[test]
    fn the_inline_range_test_takes_no_other_descriptor_3313() {
        let mut others = vec![
            Descriptor::Int,
            Descriptor::Text,
            Descriptor::F64,
            Descriptor::F32,
        ];
        for index in [0, 1, 2, 7, 8, 15, 16, 1_000_000] {
            others.extend([
                Descriptor::Sum(index),
                Descriptor::Structural(index),
                Descriptor::Decimal(index),
                Descriptor::Composite(index),
            ]);
        }
        for other in others {
            assert_ne!(outside_constant(other.word(), 1, 3), 0, "{other:?}");
        }
    }

    /// The word of [`unsigned_remainder_word`] on the constant words `a` and `b`, as the
    /// mid-end of `una build` folds it.
    fn remainder_constant(a: i64, b: i64, divisor: Divisor) -> i64 {
        use cranelift_codegen::ir::InstructionData;
        let func = pair_function(Some((a, b)), true, |builder, a, b| {
            unsigned_remainder_word(builder, a, b, divisor)
        });
        let entry = func.layout.entry_block().unwrap();
        let last = func.layout.last_inst(entry).unwrap();
        let returned = func.dfg.inst_args(last)[0];
        let defined = func.dfg.value_def(returned).unwrap_inst();
        match func.dfg.insts[defined] {
            InstructionData::UnaryImm { imm, .. } => imm.bits(),
            _ => panic!("not folded to a constant:\n{}", func.display()),
        }
    }

    #[test]
    fn the_unsigned_remainder_is_the_euclidean_one_on_a_non_negative_dividend_1983() {
        // Every non-negative dividend and nonzero divisor near the edges of the tagged range,
        // of both signs: the word is the tagged Euclidean remainder (`spec/11 §4`), as the
        // runtime's `mod` gives it.
        let dividends = [
            0_i128,
            1,
            2,
            6,
            7,
            1_000_000_006,
            1_000_000_007,
            TAGGED.1 - 1,
            TAGGED.1,
        ];
        let divisors = [
            1_i128,
            -1,
            2,
            -2,
            3,
            -7,
            1_000_000_007,
            TAGGED.1,
            TAGGED.1 - 1,
            TAGGED.0,
            TAGGED.0 + 1,
        ];
        for x in dividends {
            for y in divisors {
                let expected = x.rem_euclid(y);
                let (a, b) = ((2 * x + 1) as i64, (2 * y + 1) as i64);
                let word = remainder_constant(a, b, Divisor::Word);
                assert_eq!(i128::from(word), 2 * expected + 1, "{x} mod {y}");
                let literal = remainder_constant(a, b, Divisor::Literal(y.unsigned_abs() as u64));
                assert_eq!(
                    i128::from(literal),
                    2 * expected + 1,
                    "{x} mod {y}, literal"
                );
            }
        }
    }

    #[test]
    fn a_wrong_fact_gives_a_wrong_int_never_a_trap_or_a_handle_1983() {
        // A negative dividend (a wrong sign fact), a handle or the word 0 in either operand (a
        // wrong operand fact): the division is never by zero, so it folds, and the word is
        // always odd, an `Int` immediate whose value lies below the divisor's magnitude.
        let words = probe_words(0, 1_000_000_007);
        for &a in &words {
            for &b in &words {
                if b == 1 {
                    // The tagged zero: the caller's zero-divisor test faults first.
                    continue;
                }
                let word = remainder_constant(a, b, Divisor::Word);
                assert_eq!(word & 1, 1, "{a:#x} mod {b:#x}");
                let magnitude = i128::from(b >> 1).abs().max(1);
                let value = i128::from(word >> 1);
                assert!(
                    0 <= value && value < magnitude,
                    "{a:#x} mod {b:#x}: {value}"
                );
            }
        }
    }

    #[test]
    fn a_literal_divisor_becomes_a_multiplication_with_no_division_1983() {
        // `x mod 1000000007`, the remainder of ADR 0106's K2 kernel: after the mid-end of
        // `una build`, a multiplication by the reciprocal, no `urem` and no runtime call.
        use cranelift_codegen::ir::Opcode;
        let func = pair_function(None, true, |builder, a, b| {
            unsigned_remainder_word(builder, a, b, Divisor::Literal(1_000_000_007))
        });
        let opcodes: Vec<Opcode> = func
            .layout
            .blocks()
            .flat_map(|block| func.layout.block_insts(block))
            .map(|inst| func.dfg.insts[inst].opcode())
            .collect();
        assert!(!opcodes.contains(&Opcode::Urem), "{}", func.display());
        assert!(!opcodes.contains(&Opcode::Call), "{}", func.display());
        assert!(opcodes.contains(&Opcode::Umulhi), "{}", func.display());
    }

    #[test]
    fn only_a_proven_non_negative_dividend_takes_the_unsigned_remainder_1983() {
        let fixed = |int| base(Base::Fixed(int));
        let refined = |low: &str, high: &str| Type::Base {
            base: Base::Int,
            refinements: vec![una_core::Refinement {
                name: String::new(),
                clause: una_core::Clause {
                    term: una_core::Term::In {
                        value: Box::new(una_core::Term::It),
                        low: low.to_owned(),
                        high: high.to_owned(),
                        exclusive: true,
                    },
                    text: String::new(),
                    span: None,
                },
            }],
            label: Label::public(),
        };
        let value = Value::from_u32(0);
        let env: Env = [
            ("u", fixed(IntType::U32)),
            ("i", fixed(IntType::I32)),
            ("n", refined("0", "4611686018427387904")),
            ("m", refined("-1", "100")),
            ("z", base(Base::Int)),
            ("w", fixed(IntType::U64)),
        ]
        .into_iter()
        .map(|(name, ty)| (name.to_owned(), (value, ty)))
        .collect();
        let var = |name: &str| Atom::Var(name.to_owned());
        let int = |digits: &str| Atom::Int(digits.to_owned());
        let take = |a: &Atom, b: &Atom| unsigned_remainder(a, b, &env);
        assert_eq!(take(&var("u"), &var("u")), Some(Divisor::Word));
        assert_eq!(take(&var("n"), &var("i")), Some(Divisor::Word));
        assert_eq!(
            take(&var("n"), &int("-1000000007")),
            Some(Divisor::Literal(1_000_000_007))
        );
        assert_eq!(take(&int("0"), &var("u")), Some(Divisor::Word));
        // A dividend that may be negative, or with no proven range, keeps the signed path;
        // so does a zero literal divisor, which the zero-divisor test faults on.
        assert_eq!(take(&var("i"), &var("u")), None);
        assert_eq!(take(&var("m"), &var("u")), None);
        assert_eq!(take(&var("z"), &var("u")), None);
        // `U64` is non-negative, but its words may be handles: neither operand takes the form,
        // nor does a literal outside the tagged range or an `Int` with no proven range.
        assert_eq!(take(&var("w"), &var("u")), None);
        assert_eq!(take(&var("u"), &var("w")), None);
        assert_eq!(take(&var("u"), &var("z")), None);
        assert_eq!(take(&int("4611686018427387904"), &var("u")), None);
        assert_eq!(take(&var("u"), &int("-4611686018427387905")), None);
        assert_eq!(
            take(&var("u"), &int("-4611686018427387904")),
            Some(Divisor::Literal(1 << 62))
        );
        assert_eq!(take(&int("-7"), &var("u")), None);
        assert_eq!(take(&var("u"), &int("0")), None);
    }

    /// The check of rule 9 item 7 (ADR 0107 amendment of 2026-12-20, D-A1 of #3161): a tag of
    /// 0, or a tag of 1 with a payload of 0, passes; any other tag, or a `None` with a payload,
    /// is a fault.
    #[test]
    fn the_unboxed_check_takes_exactly_the_forms_of_rule_3a_3161() {
        for tag in [0_i64, 1, 2, 3, -1, i64::MIN, i64::MAX] {
            for payload in [0_i64, 1, 2, 21, -1] {
                let wrong = folded(tag, |builder, tag| {
                    let payload = builder.ins().iconst(types::I64, payload);
                    unboxed_fault(builder, tag, payload)
                });
                let expected = !(tag == 0 || (tag == 1 && payload == 0));
                assert_eq!(wrong != 0, expected, "tag {tag}, payload {payload}");
            }
        }
    }

    /// A span for hand-written Core.
    fn span() -> Span {
        let mut db = una_syntax::SourceDb::new();
        Span::new(db.add("walk.una", b""), 0, 0)
    }

    /// `Option[inner]` of the prelude.
    fn option_of(inner: Base) -> Type {
        base(Base::Named {
            module: PRELUDE_MODULE.to_owned(),
            name: "Option".to_owned(),
            args: vec![base(inner)],
        })
    }

    fn var(name: &str) -> Atom {
        Atom::Var(name.to_owned())
    }

    /// A call of the prelude's `name`.
    fn prelude_call(name: &str, args: Vec<Atom>) -> Rhs {
        Rhs::Call {
            function: Path {
                module: PRELUDE_MODULE.to_owned(),
                name: name.to_owned(),
            },
            type_args: Vec::new(),
            args,
            arg_spans: Vec::new(),
            span: span(),
        }
    }

    /// `let name: ty = rhs in body`.
    fn bind(name: &str, ty: Type, rhs: Rhs, body: Expr) -> Expr {
        Expr::Let {
            name: name.to_owned(),
            ty,
            value: Box::new(Bound::Rhs(rhs)),
            body: Box::new(body),
            span: span(),
            written: false,
        }
    }

    fn returned(atom: Atom) -> Expr {
        Expr::Atom { atom, span: span() }
    }

    /// `let o: Option[inner] = at(xs, 0)`, then `uses` of `o`, then `v`.
    fn read_then(inner: Base, uses: Vec<(&str, Type, Rhs)>) -> Expr {
        let mut body = returned(var("v"));
        for (name, ty, rhs) in uses.into_iter().rev() {
            body = bind(name, ty, rhs, body);
        }
        bind(
            "o",
            option_of(inner),
            prelude_call("at", vec![var("xs"), Atom::Int("0".to_owned())]),
            body,
        )
    }

    fn or_else(default: Atom) -> (&'static str, Type, Rhs) {
        (
            "v",
            base(Base::Int),
            prelude_call("or_else", vec![var("o"), default]),
        )
    }

    fn unboxable(expr: &Expr) -> Vec<String> {
        unboxable_at_results(expr).into_iter().collect()
    }

    /// The binders of step A (ADR 0107 amendment of 2026-12-20, rule 12): an `at` of a type in
    /// rule 3a's set whose every use is `or_else`, `is_some` or a `case`; any word use, a
    /// capture, a second binding or a type outside the set keeps the heap option.
    #[test]
    fn only_an_at_of_a_word_sized_type_used_unboxed_alone_is_unboxed_3161() {
        let some = Ctor {
            kind: Path {
                module: PRELUDE_MODULE.to_owned(),
                name: "Option".to_owned(),
            },
            name: "Some".to_owned(),
            index: 0,
        };
        let case = Expr::Case {
            scrutinee: var("o"),
            arms: vec![una_core::Arm {
                ctor: some,
                binds: vec![Some("x".to_owned())],
                body: returned(var("x")),
            }],
            otherwise: Some(Box::new(returned(Atom::Int("0".to_owned())))),
        };
        let unboxed = bind(
            "o",
            option_of(Base::Int),
            prelude_call("at", vec![var("xs"), Atom::Int("0".to_owned())]),
            bind(
                "v",
                base(Base::Int),
                prelude_call("or_else", vec![var("o"), Atom::Int("0".to_owned())]),
                bind(
                    "b",
                    base(Base::Bool),
                    prelude_call("is_some", vec![var("o")]),
                    case,
                ),
            ),
        );
        assert_eq!(unboxable(&unboxed), ["o"]);
        let zero = || Atom::Int("0".to_owned());
        for inner in [
            Base::Int,
            Base::Fixed(IntType::U8),
            Base::Fixed(IntType::U64),
        ] {
            assert_eq!(unboxable(&read_then(inner, vec![or_else(zero())])), ["o"]);
        }
        let flag = read_then(
            Base::Bool,
            vec![(
                "v",
                base(Base::Bool),
                prelude_call("or_else", vec![var("o"), Atom::Bool(false)]),
            )],
        );
        assert_eq!(unboxable(&flag), ["o"]);
        let none: Vec<String> = Vec::new();
        for inner in [
            Base::Decimal(2),
            Base::F32,
            Base::F64,
            Base::Text,
            Base::Param("T".to_owned()),
        ] {
            assert_eq!(unboxable(&read_then(inner, vec![or_else(zero())])), none);
        }
        // Its own default, a generic call, a returned option and a capture are word uses.
        let own = read_then(Base::Int, vec![or_else(var("o"))]);
        assert_eq!(unboxable(&own), none);
        // `==` of the option with itself compares two unboxed sides (#3162).
        let compared = read_then(
            Base::Int,
            vec![("v", base(Base::Bool), compare(Prim::Eq, "o", "o"))],
        );
        assert_eq!(unboxable(&compared), ["o"]);
        let generic = read_then(
            Base::Int,
            vec![(
                "v",
                base(Base::Int),
                Rhs::Call {
                    function: Path {
                        module: "main".to_owned(),
                        name: "value_or".to_owned(),
                    },
                    type_args: vec![base(Base::Int)],
                    args: vec![var("o"), zero()],
                    arg_spans: Vec::new(),
                    span: span(),
                },
            )],
        );
        assert_eq!(unboxable(&generic), none);
        let whole = bind(
            "o",
            option_of(Base::Int),
            prelude_call("at", vec![var("xs"), zero()]),
            returned(var("o")),
        );
        assert_eq!(unboxable(&whole), none);
        let lambda = read_then(
            Base::Int,
            vec![(
                "v",
                base(Base::Int),
                Rhs::Lambda {
                    params: Vec::new(),
                    body: Box::new(bind(
                        "w",
                        base(Base::Int),
                        prelude_call("or_else", vec![var("o"), zero()]),
                        returned(var("w")),
                    )),
                    function: None,
                },
            )],
        );
        assert_eq!(unboxable(&lambda), none);
        // A name bound twice is never unboxed.
        let twice = read_then(
            Base::Int,
            vec![
                or_else(zero()),
                (
                    "o",
                    option_of(Base::Int),
                    prelude_call("at", vec![var("xs"), zero()]),
                ),
            ],
        );
        assert_eq!(unboxable(&twice), none);
    }

    /// `a == b`, or `a != b` for `Prim::Ne`.
    fn compare(prim: Prim, a: &str, b: &str) -> Rhs {
        Rhs::Prim {
            prim,
            args: vec![var(a), var(b)],
            arg_spans: Vec::new(),
            span: span(),
        }
    }

    /// `let name: Option[inner] = at(xs, 0) in body`.
    fn read(name: &str, inner: Base, body: Expr) -> Expr {
        bind(
            name,
            option_of(inner),
            prelude_call("at", vec![var("xs"), Atom::Int("0".to_owned())]),
            body,
        )
    }

    /// `let flag: Bool = compare(prim, a, b) in body`.
    fn compared(flag: &str, prim: Prim, (a, b): (&str, &str), body: Expr) -> Expr {
        bind(flag, base(Base::Bool), compare(prim, a, b), body)
    }

    /// The pairs of #3162 (ADR 0107 amendment of 2026-12-20, rule 3a, "Canonical results"):
    /// two `at` results that `==` or `!=` compares are unboxed together, and a comparison with
    /// anything that is not unboxed (a parameter, a call's result, a constructed option, a
    /// literal, an option with a word use, a type outside rule 3a's set, a capture) keeps both
    /// sides, and every option compared with them in turn, on the heap.
    #[test]
    fn only_options_compared_with_unboxed_options_are_unboxed_3162() {
        let none: Vec<String> = Vec::new();
        let flag = || returned(var("v"));
        // Two reads compared by `==` and `!=`, over each payload type of the set.
        for inner in [
            Base::Int,
            Base::Bool,
            Base::Fixed(IntType::U8),
            Base::Fixed(IntType::I64),
            Base::Fixed(IntType::U64),
        ] {
            let pair = read(
                "o",
                inner.clone(),
                read(
                    "p",
                    inner,
                    compared(
                        "v",
                        Prim::Eq,
                        ("o", "p"),
                        compared("w", Prim::Ne, ("p", "o"), flag()),
                    ),
                ),
            );
            assert_eq!(unboxable(&pair), ["o", "p"]);
        }
        // A parameter, a call's result and a constructed option.
        let parameter = read("o", Base::Int, compared("v", Prim::Eq, ("o", "q"), flag()));
        assert_eq!(unboxable(&parameter), none);
        let called = bind(
            "c",
            option_of(Base::Int),
            Rhs::Call {
                function: Path {
                    module: "main".to_owned(),
                    name: "make".to_owned(),
                },
                type_args: Vec::new(),
                args: Vec::new(),
                arg_spans: Vec::new(),
                span: span(),
            },
            read("o", Base::Int, compared("v", Prim::Eq, ("c", "o"), flag())),
        );
        assert_eq!(unboxable(&called), none);
        let constructed = bind(
            "c",
            option_of(Base::Int),
            Rhs::Construct {
                ctor: Ctor {
                    kind: Path {
                        module: PRELUDE_MODULE.to_owned(),
                        name: "Option".to_owned(),
                    },
                    name: "Some".to_owned(),
                    index: 0,
                },
                args: vec![Atom::Int("3".to_owned())],
                arg_spans: Vec::new(),
            },
            read("o", Base::Int, compared("v", Prim::Ne, ("o", "c"), flag())),
        );
        assert_eq!(unboxable(&constructed), none);
        let literal = read(
            "o",
            Base::Int,
            bind(
                "v",
                base(Base::Bool),
                Rhs::Prim {
                    prim: Prim::Eq,
                    args: vec![var("o"), Atom::Int("3".to_owned())],
                    arg_spans: Vec::new(),
                    span: span(),
                },
                flag(),
            ),
        );
        assert_eq!(unboxable(&literal), none);
        // A word use of one side, after the comparison, boxes both.
        let returned_side = read(
            "o",
            Base::Int,
            read(
                "p",
                Base::Int,
                compared("v", Prim::Eq, ("o", "p"), returned(var("p"))),
            ),
        );
        assert_eq!(unboxable(&returned_side), none);
        // A chain: o == p, p == q. Unboxed whole, or boxed whole when its end is a parameter or
        // has a word use.
        let chain = |last: Expr, end: &str| {
            read(
                "o",
                Base::Int,
                read(
                    "p",
                    Base::Int,
                    read(
                        "q",
                        Base::Int,
                        compared(
                            "v",
                            Prim::Eq,
                            ("o", "p"),
                            compared("w", Prim::Eq, ("p", end), last),
                        ),
                    ),
                ),
            )
        };
        assert_eq!(unboxable(&chain(flag(), "q")), ["o", "p", "q"]);
        assert_eq!(unboxable(&chain(flag(), "param")), ["q"]);
        assert_eq!(unboxable(&chain(returned(var("q")), "q")), none);
        // Two separate pairs: one boxed by a parameter, the other unboxed.
        let separate = read(
            "o",
            Base::Int,
            read(
                "p",
                Base::Int,
                read(
                    "r",
                    Base::Int,
                    compared(
                        "v",
                        Prim::Eq,
                        ("o", "p"),
                        compared("w", Prim::Eq, ("r", "param"), flag()),
                    ),
                ),
            ),
        );
        assert_eq!(unboxable(&separate), ["o", "p"]);
        // Types outside rule 3a's set: `Decimal` and `Option[Option[Int]]`.
        let nested = Base::Named {
            module: PRELUDE_MODULE.to_owned(),
            name: "Option".to_owned(),
            args: vec![base(Base::Int)],
        };
        for inner in [Base::Decimal(2), nested] {
            let outside = read(
                "o",
                inner.clone(),
                read("p", inner, compared("v", Prim::Eq, ("o", "p"), flag())),
            );
            assert_eq!(unboxable(&outside), none);
        }
        // A comparison inside a lambda captures both options.
        let lambda = read(
            "o",
            Base::Int,
            read(
                "p",
                Base::Int,
                bind(
                    "f",
                    base(Base::Int),
                    Rhs::Lambda {
                        params: Vec::new(),
                        body: Box::new(compared("v", Prim::Eq, ("o", "p"), flag())),
                        function: None,
                    },
                    returned(var("f")),
                ),
            ),
        );
        assert_eq!(unboxable(&lambda), none);
    }

    /// The function of no parameter that returns the raw value [`fixed_raw`] computes for `op`
    /// on the constant raw values `a` and `b` of `int`, or the same function of two parameters
    /// without `operands`; with `optimized`, after the mid-end of `una build` (opt level
    /// `speed`), which folds constants.
    fn raw_function(
        op: una_core::FixedOp,
        int: IntType,
        operands: Option<(i64, i64)>,
        optimized: bool,
    ) -> cranelift_codegen::ir::Function {
        use cranelift_codegen::Context;
        use cranelift_codegen::control::ControlPlane;
        use cranelift_codegen::ir::{Function, Signature, UserFuncName};
        use cranelift_frontend::FunctionBuilderContext;

        let isa = crate::isa().unwrap();
        let mut signature = Signature::new(isa.default_call_conv());
        if operands.is_none() {
            signature.params.push(AbiParam::new(types::I64));
            signature.params.push(AbiParam::new(types::I64));
        }
        signature.returns.push(AbiParam::new(types::I64));
        let mut func = Function::with_name_signature(UserFuncName::user(0, 0), signature);
        let mut context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut func, &mut context);
            let block = builder.create_block();
            builder.append_block_params_for_function_params(block);
            builder.switch_to_block(block);
            builder.seal_block(block);
            let (a, b) = match operands {
                Some((a, b)) => (
                    builder.ins().iconst(types::I64, a),
                    builder.ins().iconst(types::I64, b),
                ),
                None => {
                    let params = builder.block_params(block);
                    (params[0], params[1])
                }
            };
            let result = fixed_raw(&mut builder, op, int, a, b);
            builder.ins().return_(&[result]);
            builder.finalize(isa.frontend_config());
        }
        if !optimized {
            return func;
        }
        let mut context = Context::for_function(func);
        context
            .optimize(isa.as_ref(), &mut ControlPlane::default())
            .unwrap();
        context.func
    }

    /// The raw value [`fixed_raw`] gives for `op` on the raw values `a` and `b` of `int`, as
    /// the mid-end of `una build` folds it: the 64-bit semantics of the instructions it emits,
    /// without running them.
    fn raw_folded(op: una_core::FixedOp, int: IntType, a: i64, b: i64) -> i64 {
        use cranelift_codegen::ir::InstructionData;
        let func = raw_function(op, int, Some((a, b)), true);
        let entry = func.layout.entry_block().unwrap();
        let last = func.layout.last_inst(entry).unwrap();
        let returned = func.dfg.inst_args(last)[0];
        let defined = func.dfg.value_def(returned).unwrap_inst();
        match func.dfg.insts[defined] {
            InstructionData::UnaryImm { imm, .. } => imm.bits(),
            _ => panic!(
                "{op:?} on {int:?} at ({a}, {b}) is not folded to a constant:\n{}",
                func.display()
            ),
        }
    }

    /// The contract of `op` on `int` at `a` and `b` (`spec/18 §5`), computed exactly as the
    /// spec states it, on `i128`: the exact result reduced into the range modulo `2^w`, or
    /// clamped to it; the bit methods on the `w` bits of two's complement; `shift_right` as
    /// division by `2^n` rounding toward negative infinity.
    fn contract(op: una_core::FixedOp, int: IntType, a: i128, b: i128) -> i128 {
        use una_core::FixedOp;
        let modulus = 1_i128 << int.bits();
        let wrap = |x: i128| {
            let r = x.rem_euclid(modulus);
            if r > int.greatest() { r - modulus } else { r }
        };
        let clamp = |x: i128| x.clamp(int.least(), int.greatest());
        let bits = |x: i128| x.rem_euclid(modulus);
        match op {
            FixedOp::WrappingAdd => wrap(a + b),
            FixedOp::WrappingSub => wrap(a - b),
            FixedOp::WrappingMul => wrap(a * b),
            FixedOp::SaturatingAdd => clamp(a + b),
            FixedOp::SaturatingSub => clamp(a - b),
            FixedOp::SaturatingMul => clamp(a * b),
            FixedOp::BitAnd => wrap(bits(a) & bits(b)),
            FixedOp::BitOr => wrap(bits(a) | bits(b)),
            FixedOp::BitXor => wrap(bits(a) ^ bits(b)),
            FixedOp::BitNot => wrap(modulus - 1 - bits(a)),
            FixedOp::ShiftRight => a.div_euclid(1_i128 << b),
            FixedOp::WrappingShiftLeft => wrap(a << b),
        }
    }

    /// The values of `int` at its edges and around 0, the halves of its range, and two
    /// alternating bit patterns.
    fn raw_edges(int: IntType) -> Vec<i128> {
        let (least, greatest) = (int.least(), int.greatest());
        let modulus = 1_i128 << int.bits();
        let pattern = |byte: i128| {
            let mut bits = 0;
            for _ in 0..int.bits() / 8 {
                bits = (bits << 8) | byte;
            }
            if bits > greatest {
                bits - modulus
            } else {
                bits
            }
        };
        let mut values: Vec<i128> = [
            least,
            least + 1,
            least / 2,
            -2,
            -1,
            0,
            1,
            2,
            greatest / 2,
            greatest / 2 + 1,
            greatest - 1,
            greatest,
            pattern(0x55),
            pattern(0xaa),
        ]
        .into_iter()
        .filter(|v| least <= *v && *v <= greatest)
        .collect();
        values.sort_unstable();
        values.dedup();
        values
    }

    /// ADR 0107 rules 1 and 4, P1: each inline method of `spec/18 §5` gives the contract's
    /// result, bit for bit, as a raw value of its type, over the edges of the six raw types,
    /// every pair of operands, and every shift amount in `0` to `w - 1`. The edges include
    /// `U32` `saturating_mul` of its greatest value by itself (an unsigned clamp), a signed
    /// `shift_right` of negative values, `wrapping_shift_left` into the sign bit, and `bit_not`
    /// on unsigned types.
    #[test]
    fn each_inline_fixed_method_gives_its_contract_on_every_raw_type_rule_1_4() {
        use una_core::FixedOp;
        let mut checked = 0;
        for int in IntType::ALL.into_iter().filter(|int| raw_type(*int)) {
            let edges = raw_edges(int);
            for op in FixedOp::ALL {
                let seconds: Vec<i128> = if op.shift() {
                    (0..i128::from(int.bits())).collect()
                } else if op == FixedOp::BitNot {
                    vec![0]
                } else {
                    edges.clone()
                };
                for &a in &edges {
                    for &b in &seconds {
                        let expected = contract(op, int, a, b);
                        assert!(
                            int.least() <= expected && expected <= int.greatest(),
                            "{op:?} on {int:?} at ({a}, {b}): the contract left the range"
                        );
                        let got = raw_folded(
                            op,
                            int,
                            i64::try_from(a).unwrap(),
                            i64::try_from(b).unwrap(),
                        );
                        assert_eq!(i128::from(got), expected, "{op:?} on {int:?} at ({a}, {b})");
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 10_000, "{checked} cases");
    }

    #[test]
    fn the_contract_model_agrees_with_the_spec_examples_rule_1_4() {
        // The examples of `tests/conformance/runtime/fixed_width_methods`, which the
        // interpreter prints, hold the model to `spec/18 §5` independently of the grid.
        use una_core::FixedOp;
        assert_eq!(contract(FixedOp::WrappingAdd, IntType::U8, 250, 10), 4);
        assert_eq!(contract(FixedOp::SaturatingAdd, IntType::U8, 250, 10), 255);
        assert_eq!(contract(FixedOp::BitAnd, IntType::U8, 250, 15), 10);
        assert_eq!(contract(FixedOp::WrappingSub, IntType::I8, -128, 1), 127);
        assert_eq!(contract(FixedOp::ShiftRight, IntType::I8, -128, 1), -64);
        assert_eq!(
            contract(FixedOp::WrappingShiftLeft, IntType::I8, -128, 1),
            0
        );
        assert_eq!(contract(FixedOp::BitNot, IntType::I8, -128, 0), 127);
        assert_eq!(contract(FixedOp::WrappingMul, IntType::U8, 250, 2), 244);
        assert_eq!(contract(FixedOp::SaturatingMul, IntType::I8, -128, 2), -128);
        assert_eq!(contract(FixedOp::BitXor, IntType::U8, 250, 255), 5);
        let top = i128::from(u32::MAX);
        assert_eq!(
            contract(FixedOp::SaturatingMul, IntType::U32, top, top),
            top
        );
        assert_eq!(contract(FixedOp::ShiftRight, IntType::I32, -1, 31), -1);
        assert_eq!(contract(FixedOp::BitNot, IntType::U16, 0, 0), 65535);
    }

    #[test]
    fn an_inline_fixed_method_is_a_few_instructions_and_no_call_rule_1_4() {
        // ADR 0107 rule 1: one or two instructions, then the normalize; `U32`
        // `saturating_mul` clamps its product as an unsigned integer.
        use una_core::FixedOp;
        let shapes: [(FixedOp, IntType, &[&str]); 5] = [
            (
                FixedOp::WrappingAdd,
                IntType::U8,
                &[
                    "iadd v0, v1",
                    "ireduce.i8 v2",
                    "uextend.i64 v3",
                    "return v4",
                ],
            ),
            (
                FixedOp::SaturatingMul,
                IntType::U32,
                &[
                    "imul v0, v1",
                    "iconst.i64 0xffff_ffff",
                    "umin v2, v3",
                    "ireduce.i32 v4",
                    "uextend.i64 v5",
                    "return v6",
                ],
            ),
            (
                FixedOp::ShiftRight,
                IntType::I16,
                &[
                    "sshr v0, v1",
                    "ireduce.i16 v2",
                    "sextend.i64 v3",
                    "return v4",
                ],
            ),
            (
                FixedOp::ShiftRight,
                IntType::U16,
                &[
                    "ushr v0, v1",
                    "ireduce.i16 v2",
                    "uextend.i64 v3",
                    "return v4",
                ],
            ),
            (
                FixedOp::BitNot,
                IntType::U32,
                &["bnot v0", "ireduce.i32 v2", "uextend.i64 v3", "return v4"],
            ),
        ];
        for (op, int, expected) in shapes {
            let lowered = raw_function(op, int, None, false);
            assert_eq!(
                instructions(&lowered),
                expected,
                "{op:?} on {int:?}:\n{}",
                lowered.display()
            );
        }
        // Every method of every raw type, before the mid-end: no call, no branch.
        for int in IntType::ALL.into_iter().filter(|int| raw_type(*int)) {
            for op in FixedOp::ALL {
                let lowered = raw_function(op, int, None, false);
                let text = lowered.display().to_string();
                assert!(
                    !text.contains("call") && !text.contains("brif") && !text.contains("jump"),
                    "{op:?} on {int:?}:\n{text}"
                );
            }
        }
    }

    #[test]
    fn only_types_of_32_bits_or_fewer_are_raw_rule_1_4() {
        for int in IntType::ALL {
            assert_eq!(raw_type(int), int.bits() <= 32, "{int:?}");
            // Every value of a raw type fits a tagged word, so its boxing never allocates.
            if raw_type(int) {
                assert!(TAGGED.0 <= int.least() && int.greatest() <= TAGGED.1);
            }
        }
    }

    /// `let t = (items) in t`, the tail that `wrap_state` gives a loop's body.
    fn state_tuple_tail(items: Vec<Atom>) -> Expr {
        bind("t", unknown(), Rhs::Tuple(items), returned(var("t")))
    }

    /// A `for` loop over `0..<n` with `state` and the body `body`, and `on_stop` when given.
    fn range_loop(state: &[&str], body: Expr, on_stop: Option<Expr>) -> Expr {
        let state: Vec<(Name, Type)> = state
            .iter()
            .map(|name| ((*name).to_owned(), base(Base::Int)))
            .collect();
        Expr::Loop {
            source: Box::new(LoopSource::Range {
                low: Atom::Int("0".to_owned()),
                high: var("n"),
                inclusive: false,
            }),
            var: Box::new(("i".to_owned(), base(Base::Int))),
            init: state.iter().map(|(name, _)| var(name)).collect(),
            on_stop: on_stop.map(|body| {
                Box::new(una_core::OnStop {
                    state: state.clone(),
                    body,
                })
            }),
            state,
            body: Box::new(body),
            span: span(),
        }
    }

    /// `let (names) = tuple in rest`.
    fn unpacked(names: &[&str], tuple: &str, rest: Expr) -> Expr {
        Expr::LetTuple {
            names: names
                .iter()
                .map(|name| ((*name).to_owned(), base(Base::Int)))
                .collect(),
            value: var(tuple),
            body: Box::new(rest),
            span: span(),
        }
    }

    /// ADR 0107 rule 6 (#1497): the tail of a loop's body is recognized only as `let t =
    /// (items) in t` with the loop's arity. Another arity, another result, another right-hand
    /// side or another shape is not the tail, so the body's value is built as a tuple and
    /// unpacked as before, and never truncated to the shorter of the two.
    #[test]
    fn only_the_state_tuple_of_the_loops_arity_is_the_tail_1497() {
        let items = vec![var("a"), var("b"), Atom::Int("1".to_owned())];
        let tail = state_tuple_tail(items.clone());
        assert_eq!(tail_state(&tail, 3), Some(items.as_slice()));
        // An arity mismatch falls back to the tuple, both ways.
        assert_eq!(tail_state(&tail, 2), None);
        assert_eq!(tail_state(&tail, 4), None);
        // A zero-state loop's tail is the empty tuple.
        assert_eq!(tail_state(&state_tuple_tail(Vec::new()), 0), Some(&[][..]));
        assert_eq!(tail_state(&state_tuple_tail(Vec::new()), 1), None);
        // The tuple is not what the body returns.
        let other = bind(
            "t",
            unknown(),
            Rhs::Tuple(vec![var("a")]),
            returned(var("a")),
        );
        assert_eq!(tail_state(&other, 1), None);
        // The body returns another binding's tuple, or a call's result: the fallback.
        let call = bind(
            "t",
            unknown(),
            prelude_call("pair", vec![var("a"), var("b")]),
            returned(var("t")),
        );
        assert_eq!(tail_state(&call, 2), None);
        let aliased = bind(
            "t",
            unknown(),
            Rhs::Tuple(vec![var("a")]),
            bind("u", unknown(), Rhs::Atom(var("t")), returned(var("u"))),
        );
        assert_eq!(tail_state(&aliased, 1), None);
        // An atom, an `if` and a nested `let` are not the tail themselves: `expr` reaches the
        // tail through them.
        assert_eq!(tail_state(&returned(var("t")), 1), None);
        let nested = bind(
            "x",
            base(Base::Int),
            Rhs::Atom(var("a")),
            state_tuple_tail(vec![var("x")]),
        );
        assert_eq!(tail_state(&nested, 1), None);
        let branch = Expr::If {
            cond: var("c"),
            then: Box::new(state_tuple_tail(vec![var("a")])),
            otherwise: Box::new(state_tuple_tail(vec![var("b")])),
        };
        assert_eq!(tail_state(&branch, 1), None);
    }

    /// ADR 0107 rule 6 (#1497): a loop's value binds its names directly only as `let t =
    /// <loop> in let (names) = t in rest` with the loop's arity, no `on stop`, and `t` read
    /// nowhere in `rest`; any other shape keeps the tuple.
    #[test]
    fn only_a_loop_value_unpacked_at_once_skips_its_tuple_1497() {
        let body = state_tuple_tail(vec![var("a"), var("b")]);
        let looped = range_loop(&["a", "b"], body.clone(), None);
        let rest = returned(var("a2"));
        let after = unpacked(&["a2", "b2"], "t", rest.clone());
        let (names, found) = loop_value("t", &looped, &after, &reads_of(&after)).unwrap();
        assert_eq!(
            names
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["a2", "b2"]
        );
        assert_eq!(found, &rest);
        // Another tuple, another arity, `t` read again, `on stop`, or no loop: the tuple stays.
        assert!(loop_value("u", &looped, &after, &reads_of(&after)).is_none());
        assert!({
            let one = unpacked(&["a2"], "t", rest.clone());
            loop_value("t", &looped, &one, &reads_of(&one)).is_none()
        });
        let reread = unpacked(&["a2", "b2"], "t", returned(var("t")));
        assert!(loop_value("t", &looped, &reread, &reads_of(&reread)).is_none());
        let stopping = range_loop(&["a", "b"], body.clone(), Some(body));
        assert!(loop_value("t", &stopping, &after, &reads_of(&after)).is_none());
        assert!(loop_value("t", &returned(var("a")), &after, &reads_of(&after)).is_none());
        assert!(loop_value("t", &looped, &rest, &reads_of(&rest)).is_none());
    }

    /// ADR 0107 rule 6, amendment of 2026-12-20 on joins (#3359): the values of an `if` or a
    /// `when` bind their names directly only as `let t = <if or when> in let (names) = t in
    /// rest` with `t` read nowhere in `rest`; a loop, an atom, another tuple, `t` read again or
    /// no `let (...)` keeps the shapes of the other steps or the tuple.
    #[test]
    fn only_an_if_or_when_value_unpacked_at_once_skips_its_join_tuple_3359() {
        let branched = Expr::If {
            cond: var("c"),
            then: Box::new(state_tuple_tail(vec![Atom::Unit, var("a")])),
            otherwise: Box::new(state_tuple_tail(vec![Atom::Unit, var("b")])),
        };
        let matched = Expr::Case {
            scrutinee: var("o"),
            arms: Vec::new(),
            otherwise: Some(Box::new(state_tuple_tail(vec![Atom::Unit, var("a")]))),
        };
        let rest = returned(var("a2"));
        let after = unpacked(&["v", "a2"], "t", rest.clone());
        let pair = base(Base::Tuple(vec![base(Base::Unit), base(Base::Int)]));
        for inner in [&branched, &matched] {
            let (names, found) = join_value("t", &pair, inner, &after, &reads_of(&after)).unwrap();
            assert_eq!(
                names
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>(),
                ["v", "a2"]
            );
            assert_eq!(found, &rest);
            assert!(join_value("u", &pair, inner, &after, &reads_of(&after)).is_none());
            let reread = unpacked(&["v", "a2"], "t", returned(var("t")));
            assert!(join_value("t", &pair, inner, &reread, &reads_of(&reread)).is_none());
            assert!(join_value("t", &pair, inner, &rest, &reads_of(&rest)).is_none());
            // The names are exactly the tuple's components (#3470): a type of another arity,
            // or not a tuple, keeps the tuple.
            for other in [
                base(Base::Tuple(vec![base(Base::Unit)])),
                base(Base::Tuple(vec![
                    base(Base::Unit),
                    base(Base::Int),
                    base(Base::Int),
                ])),
                base(Base::Int),
            ] {
                assert!(join_value("t", &other, inner, &after, &reads_of(&after)).is_none());
            }
        }
        let looped = range_loop(&["a"], state_tuple_tail(vec![var("a")]), None);
        assert!(join_value("t", &pair, &looped, &after, &reads_of(&after)).is_none());
        assert!(join_value("t", &pair, &returned(var("a")), &after, &reads_of(&after)).is_none());
    }

    /// #3470: elaboration ends every branch of a join with the tuple `let t = (items) in t`
    /// of the join's arity, or with a path that ends otherwise (`wrap_tail` of una-check's
    /// `types/elab.rs`), so the lowering takes every tail that reaches the join to it with its
    /// items. A branch that reaches the end of the `if` with a tuple object instead, here the
    /// parameter `p`, which elaboration never makes, is an internal error, never code that
    /// would take the tuple apart; the same join with both tails well formed lowers.
    #[test]
    fn a_join_branch_ending_in_a_tuple_object_is_an_internal_error_3470() {
        let pair = base(Base::Tuple(vec![base(Base::Int), base(Base::Int)]));
        let tail = |name: &str| {
            bind(
                name,
                pair.clone(),
                Rhs::Tuple(vec![var("n"), var("n")]),
                returned(var(name)),
            )
        };
        let joined = |then: Expr| {
            let branched = Expr::If {
                cond: var("c"),
                then: Box::new(then),
                otherwise: Box::new(tail("u")),
            };
            Expr::Let {
                name: "t".to_owned(),
                ty: pair.clone(),
                value: Box::new(Bound::Expr(branched)),
                body: Box::new(unpacked(&["v", "a"], "t", returned(var("a")))),
                span: span(),
                written: false,
            }
        };
        let params = [
            ("c", base(Base::Bool)),
            ("p", pair.clone()),
            ("n", base(Base::Int)),
        ];
        let lowering = |body: Expr| {
            let program = package_of(vec![fun_decl("f", &params, base(Base::Int), body)]);
            lowering_of(&program, "f")
        };
        assert!(lowering(joined(tail("w"))).is_ok());
        match lowering(joined(returned(var("p")))) {
            Err(CodegenError::Internal(message)) => {
                assert!(message.contains("tuple object"), "{message}");
            }
            other => panic!("a branch ending in a tuple object lowered: {other:?}"),
        }
    }

    /// `declassify` binds the declared result of its `via` function, never the Core tuple of
    /// one with an `edit` parameter (`spec/17 §4`), which U2021 keeps out of a policy. Here the
    /// tuple reaches the binder, as the items of a marked function and as the word of one whose
    /// tail is no written tuple: both are internal errors. A `via` without conventions lowers.
    #[test]
    fn a_declassify_binds_no_tuple() {
        let int = || base(Base::Int);
        let pair = || base(Base::Tuple(vec![int(), int()]));
        let path = |name: &str| Path {
            module: "m".to_owned(),
            name: name.to_owned(),
        };
        let released = |via: una_core::Fun| {
            let body = bind(
                "r",
                int(),
                Rhs::Declassify {
                    policy: path("p"),
                    via: path("f"),
                    arg: var("n"),
                    arg_span: span(),
                    span: span(),
                },
                returned(var("r")),
            );
            let program = package_of(vec![
                Decl::Fun(Box::new(via)),
                fun_decl("g", &[("n", int())], int(), body),
                Decl::Policy {
                    name: "p".to_owned(),
                    from: int(),
                    to: int(),
                    via: path("f"),
                },
            ]);
            lowering_of(&program, "g")
        };
        let with_edit = |body: Expr| una_core::Fun {
            params: vec![("a".to_owned(), int())],
            ..edit_function(1, 2, body)
        };
        let items = Rhs::Tuple(vec![var("a"), Atom::Int("7".to_owned())]);
        let as_items = with_edit(bind("t", pair(), items.clone(), returned(var("t"))));
        assert_eq!(marked(&as_items), Some(2));
        let as_word = with_edit(bind(
            "t",
            pair(),
            items,
            bind("u", pair(), Rhs::Atom(var("t")), returned(var("u"))),
        ));
        assert_eq!(marked(&as_word), None);
        for (via, expected) in [
            (
                as_items,
                "2 results of a call bound to a binder of another type",
            ),
            (as_word, "a call returns a word of kind Tuple, bound as Int"),
        ] {
            match released(via) {
                Err(CodegenError::Internal(message)) => {
                    assert!(message.contains(expected), "{message}");
                }
                other => panic!("a tuple was bound as an `Int`: {other:?}"),
            }
        }
        let plain = una_core::Fun {
            result: int(),
            edits: 0,
            ..with_edit(returned(var("a")))
        };
        assert!(released(plain).is_ok());
    }

    /// A binder of a `case` arm whose field has no declared type is an internal error (U8001)
    /// that names the field; the declared fields beside it lower.
    #[test]
    fn a_field_without_a_declared_type_is_an_internal_error() {
        let kind_at = |name: &str| {
            base(Base::Named {
                module: "m".to_owned(),
                name: name.to_owned(),
                args: Vec::new(),
            })
        };
        let lowering = |index: usize, binds: Vec<Option<String>>| {
            let last = binds
                .iter()
                .flatten()
                .next_back()
                .map_or(Atom::Int("0".to_owned()), |name| var(name));
            let body = Expr::Case {
                scrutinee: var("k"),
                arms: vec![una_core::Arm {
                    ctor: Ctor {
                        kind: Path {
                            module: "m".to_owned(),
                            name: "Kind".to_owned(),
                        },
                        name: "Made".to_owned(),
                        index,
                    },
                    binds,
                    body: returned(last),
                }],
                otherwise: Some(Box::new(returned(Atom::Int("0".to_owned())))),
            };
            let data = Decl::Data {
                name: "Kind".to_owned(),
                params: Vec::new(),
                variants: vec![una_core::DataVariant {
                    name: "Made".to_owned(),
                    fields: vec![("size".to_owned(), base(Base::Int))],
                }],
                record: false,
            };
            let program = package_of(vec![
                data,
                fun_decl("f", &[("k", kind_at("Kind"))], base(Base::Int), body),
            ]);
            lowering_of(&program, "f")
        };
        let bound = |name: &str| Some(name.to_owned());
        assert!(lowering(0, vec![bound("a")]).is_ok());
        for (index, binds, position) in [
            (0, vec![bound("a"), bound("b")], 1),
            (1, vec![bound("a")], 0),
        ] {
            match lowering(index, binds) {
                Err(CodegenError::Internal(message)) => assert!(
                    message.contains(&format!(
                        "no type for field {position} of `Made` of the kind `m.Kind`"
                    )),
                    "{message}"
                ),
                other => panic!("a field without a type lowered: {other:?}"),
            }
        }
    }

    /// An argument of an operation without its static label, which the event would show or
    /// redact by it (`spec/11 §5`), is an internal error (U8001).
    #[test]
    fn an_operation_argument_without_its_label_is_an_internal_error() {
        let lowering = |labels: Vec<Label>| {
            let body = bind(
                "r",
                base(Base::Int),
                Rhs::Op {
                    cap: "k".to_owned(),
                    capability: "K".to_owned(),
                    capability_path: Path {
                        module: "m".to_owned(),
                        name: "K".to_owned(),
                    },
                    op: "op".to_owned(),
                    args: vec![var("n"), var("n")],
                    arg_spans: vec![span(); 2],
                    labels,
                    outcome: Label::public(),
                    span: span(),
                },
                returned(var("r")),
            );
            let n = || ("n".to_owned(), base(Base::Int));
            let capability = Decl::Cap {
                name: "K".to_owned(),
                ops: vec![una_core::CapOp {
                    name: "op".to_owned(),
                    params: vec![n(), ("m".to_owned(), base(Base::Int))],
                    result: base(Base::Int),
                    fails: None,
                    error: None,
                    requires: Vec::new(),
                    ensures: Vec::new(),
                    accepts: None,
                }],
            };
            let caller = una_core::Fun {
                params: vec![n()],
                result: base(Base::Int),
                uses: vec![una_core::Use {
                    cap: "k".to_owned(),
                    capability: "K".to_owned(),
                    ops: vec!["op".to_owned()],
                    gives: Vec::new(),
                    conds: Vec::new(),
                }],
                ..edit_function(0, 0, body)
            };
            let program = package_of(vec![capability, Decl::Fun(Box::new(caller))]);
            lowering_of(&program, "f")
        };
        assert!(lowering(vec![Label::public(); 2]).is_ok());
        for count in [0, 1] {
            match lowering(vec![Label::public(); count]) {
                Err(CodegenError::Internal(message)) => {
                    assert!(message.contains("without its label"), "{message}");
                }
                other => panic!("an argument without its label lowered: {other:?}"),
            }
        }
    }

    /// The lowering of the function `name` of module `m` of `program` from its plain entry, as
    /// [`lowered`] runs it, with its result instead of its code.
    fn lowering_of(program: &una_core::Program, name: &str) -> Result<(), CodegenError> {
        use cranelift_codegen::ir::UserFuncName;
        use cranelift_frontend::FunctionBuilderContext;

        let mut emitter = crate::Emitter::new(program, crate::isa().unwrap()).unwrap();
        let path = Path {
            module: "m".to_owned(),
            name: name.to_owned(),
        };
        let callee = emitter.function_entry(&path, false, Abi::Word).unwrap();
        let position = emitter
            .pending
            .iter()
            .position(|(id, _)| *id == callee.entry.defined())
            .unwrap();
        let (id, body) = emitter.pending.remove(position);
        let signature = emitter
            .module
            .declarations()
            .get_function_decl(id)
            .signature
            .clone();
        let mut func = cranelift_codegen::ir::Function::with_name_signature(
            UserFuncName::user(0, id.as_u32()),
            signature,
        );
        let mut context = FunctionBuilderContext::new();
        let config = emitter.module.target_config();
        function(
            &mut emitter,
            FunctionBuilder::new(&mut func, &mut context),
            &body,
            config,
        )
    }

    /// The read counts of `expr`, as [`function`] computes them for a body.
    fn reads_of(expr: &Expr) -> BTreeMap<String, usize> {
        let mut reads = BTreeMap::new();
        una_core::read_counts(expr, &mut reads);
        reads
    }

    /// A call of `grow` of `module` with `args`.
    fn call_of(module: &str, args: Vec<Atom>) -> Rhs {
        Rhs::Call {
            function: Path {
                module: module.to_owned(),
                name: "grow".to_owned(),
            },
            type_args: Vec::new(),
            args,
            arg_spans: Vec::new(),
            span: span(),
        }
    }

    /// A constructor of a kind of the module `main`, for `fail` and `case` arms.
    fn ctor(name: &str, index: usize) -> Ctor {
        Ctor {
            kind: Path {
                module: "main".to_owned(),
                name: "Kind".to_owned(),
            },
            name: name.to_owned(),
            index,
        }
    }

    /// `fail E()`.
    fn failing() -> Expr {
        Expr::Fail {
            ctor: ctor("E", 0),
            args: Vec::new(),
            arg_spans: Vec::new(),
            span: span(),
        }
    }

    /// ADR 0107 rule 6 (#3377, R6b, rulings 11.6 and 11.12, plan L1): a function's tail is
    /// followed through `let`, `let (...)`, `with`, `if` and `case` alone ([`TAIL_CONTINUES`]),
    /// and is the result tuple of the right arity, `fail` or `unreachable`; every other form
    /// leaves it unmarked, whatever is nested in it.
    #[test]
    fn returned_items_follows_exactly_the_tail_continues_constructs_3377() {
        assert_eq!(TAIL_CONTINUES, ["let", "let (...)", "with", "if", "case"]);
        let tuple = || state_tuple_tail(vec![var("a"), var("u")]);
        // The matching shapes.
        assert!(returned_items(&tuple(), 2));
        let branches = Expr::If {
            cond: var("c"),
            then: Box::new(tuple()),
            otherwise: Box::new(failing()),
        };
        assert!(returned_items(&branches, 2));
        let cases = Expr::Case {
            scrutinee: var("s"),
            arms: vec![
                una_core::Arm {
                    ctor: ctor("A", 0),
                    binds: Vec::new(),
                    body: tuple(),
                },
                una_core::Arm {
                    ctor: ctor("B", 1),
                    binds: Vec::new(),
                    body: Expr::Unreachable {
                        span: span(),
                        goal: String::new(),
                    },
                },
            ],
            otherwise: Some(Box::new(branches.clone())),
        };
        assert!(returned_items(&cases, 2));
        let nested = bind(
            "x",
            base(Base::Int),
            Rhs::Atom(var("a")),
            unpacked(&["p", "q"], "pair", cases.clone()),
        );
        assert!(returned_items(&nested, 2));
        let with = Expr::With {
            cap: "log".to_owned(),
            source: Source::Rebind("console".to_owned()),
            body: Box::new(nested.clone()),
        };
        assert!(returned_items(&with, 2));
        assert!(returned_items(&failing(), 2));
        // Another arity is not the tail.
        assert!(!returned_items(&tuple(), 3));
        // The rejected forms, each around a matching tail.
        let handled = Expr::Handle {
            body: Box::new(tuple()),
            error: "e".to_owned(),
            handler: Box::new(tuple()),
        };
        let quiet = Expr::Quiet {
            body: Box::new(tuple()),
            timing: false,
            span: span(),
        };
        let attempt = Expr::Attempt {
            body: Box::new(tuple()),
            span: span(),
        };
        let within = Expr::Within {
            deadline: var("d"),
            deadline_span: span(),
            body: Box::new(tuple()),
            timeout: Box::new(ctor("Timeout", 0)),
            wrap: None,
            span: span(),
        };
        let looped = range_loop(&["a"], state_tuple_tail(vec![var("a")]), None);
        for rejected in [handled, quiet, attempt, within, looped, returned(var("t"))] {
            assert!(!returned_items(&rejected, 2), "{rejected:?}");
            // Under a branch, too: every tail must pass.
            let mixed = Expr::If {
                cond: var("c"),
                then: Box::new(tuple()),
                otherwise: Box::new(rejected),
            };
            assert!(!returned_items(&mixed, 2));
        }
    }

    /// A function with the result tuple `components` and `edits` `edit` parameters, whose body
    /// is `body`.
    fn edit_function(edits: usize, components: usize, body: Expr) -> una_core::Fun {
        una_core::Fun {
            name: "f".to_owned(),
            type_params: Vec::new(),
            constraints: Vec::new(),
            params: Vec::new(),
            result: base(Base::Tuple(vec![base(Base::Int); components])),
            edits,
            uses: Vec::new(),
            uses_of: Vec::new(),
            locks: Vec::new(),
            fails: None,
            error: None,
            requires: Vec::new(),
            ensures: Vec::new(),
            body,
            span: span(),
            public: false,
        }
    }

    /// Ruling 11.1 (#3377): only a function with `edit` parameters whose result is the tuple of
    /// them and its declared result, `edits + 1` items, and whose tails pass, is marked; a
    /// function that returns a tuple without an `edit` parameter keeps its tuple (adr:128).
    #[test]
    fn only_functions_with_edit_parameters_and_their_tuple_are_marked_3377() {
        let tuple = state_tuple_tail(vec![var("a"), var("u")]);
        assert_eq!(marked(&edit_function(1, 2, tuple.clone())), Some(2));
        assert_eq!(marked(&edit_function(0, 2, tuple.clone())), None);
        assert_eq!(marked(&edit_function(2, 2, tuple.clone())), None);
        assert_eq!(marked(&edit_function(1, 3, tuple)), None);
        let unit = edit_function(1, 2, returned(var("t")));
        assert_eq!(marked(&unit), None);
        let four = state_tuple_tail(vec![var("a"), var("b"), var("c"), var("d"), var("u")]);
        assert_eq!(marked(&edit_function(4, 5, four)), Some(5));
    }

    /// ADR 0107 rule 6 (#3377, R6b): a call's results bind their names directly only as `let t
    /// = f(..) in let (names) = t in rest` with `f` marked for as many results, `t` read only
    /// there, and no call of the prelude or `std.collections`; any other shape keeps the tuple.
    #[test]
    fn only_a_marked_call_unpacked_at_once_skips_its_tuple_3377() {
        let call = |module: &str| call_of(module, vec![var("b")]);
        let rest = returned(var("b2"));
        let after = unpacked(&["b2", "u"], "t", rest.clone());
        let two = |_: &Path| 2;
        let (names, found) =
            call_value("t", &call("main"), &after, &reads_of(&after), two).unwrap();
        assert_eq!(names.len(), 2);
        assert_eq!(found, &rest);
        // Unmarked, another arity, `t` read twice, another tuple, the prelude, a non-call.
        assert!(call_value("t", &call("main"), &after, &reads_of(&after), |_| 0).is_none());
        assert!(call_value("t", &call("main"), &after, &reads_of(&after), |_| 3).is_none());
        let reread = unpacked(&["b2", "u"], "t", returned(var("t")));
        assert!(call_value("t", &call("main"), &reread, &reads_of(&reread), two).is_none());
        assert!(call_value("u", &call("main"), &after, &reads_of(&after), two).is_none());
        assert!(call_value("t", &call(PRELUDE_MODULE), &after, &reads_of(&after), two).is_none());
        let collections = call(una_core::COLLECTIONS_MODULE);
        assert!(call_value("t", &collections, &after, &reads_of(&after), two).is_none());
        assert!(call_value("t", &Rhs::Atom(var("b")), &after, &reads_of(&after), two).is_none());
        // A read in a lambda of `rest` counts too.
        let captured = unpacked(
            &["b2", "u"],
            "t",
            bind(
                "k",
                unknown(),
                Rhs::Lambda {
                    params: Vec::new(),
                    body: Box::new(returned(var("t"))),
                    function: None,
                },
                rest,
            ),
        );
        assert!(call_value("t", &call("main"), &captured, &reads_of(&captured), two).is_none());
    }

    /// Plan 5.4 (fidelity M2): the per-site lookups of [`call_value`] and [`loop_value`] read the
    /// body's read counts, computed once, so a function of n edit calls in sequence costs work
    /// linear in n: at 500 and 5,000 calls, the work of the lookups and of the count grows by
    /// at most ten times, plus a constant, where the walk of `rest` at each site it replaced
    /// grew a hundredfold.
    #[test]
    fn edit_call_peephole_compiles_in_linear_work_3377() {
        let work = |n: usize| {
            // `let t_i = grow(b_i) in let (b_{i+1}, u_i) = t_i in ...`, then `b_n`.
            let mut body = returned(var(&format!("b{n}")));
            for i in (0..n).rev() {
                let call = call_of("main", vec![var(&format!("b{i}"))]);
                let tuple = format!("t{i}");
                let next = format!("b{}", i + 1);
                let unit = format!("u{i}");
                body = bind(
                    &tuple,
                    unknown(),
                    call,
                    unpacked(&[next.as_str(), unit.as_str()], &tuple, body),
                );
            }
            WORK.with(|work| work.set(0));
            let mut reads = BTreeMap::new();
            una_core::read_counts(&body, &mut reads);
            count_work(reads.values().sum());
            let mut taken = 0;
            let mut at = &body;
            while let Expr::Let {
                name, value, body, ..
            } = at
            {
                let Bound::Rhs(rhs) = value.as_ref() else {
                    break;
                };
                let (_, rest) = call_value(name, rhs, body, &reads, |_| 2).unwrap();
                taken += 1;
                at = rest;
            }
            assert_eq!(taken, n);
            WORK.with(std::cell::Cell::get)
        };
        let small = work(500);
        let large = work(5_000);
        assert!(large <= 10 * small + 10, "{small} at 500, {large} at 5,000");
    }

    // ADR 0107 rules 1 and 4, P2a (#3351, under #3319): raw `+`, `-`, `*`, unary `-`,
    // comparisons and conversions in a body, the word-only entries, and the raw-value check.

    /// The type `int`.
    fn fixed(int: IntType) -> Type {
        base(Base::Fixed(int))
    }

    /// `prim` on `args`.
    fn prim_rhs(prim: Prim, args: Vec<Atom>) -> Rhs {
        Rhs::Prim {
            prim,
            args,
            arg_spans: Vec::new(),
            span: span(),
        }
    }

    /// A call of the function `name` of module `m`.
    fn call_in_m(name: &str, args: Vec<Atom>) -> Rhs {
        Rhs::Call {
            function: Path {
                module: "m".to_owned(),
                name: name.to_owned(),
            },
            type_args: Vec::new(),
            args,
            arg_spans: Vec::new(),
            span: span(),
        }
    }

    /// The function `name` of module `m`, of `params` to `result`.
    fn fun_decl(name: &str, params: &[(&str, Type)], result: Type, body: Expr) -> Decl {
        Decl::Fun(Box::new(una_core::Fun {
            name: name.to_owned(),
            type_params: Vec::new(),
            constraints: Vec::new(),
            params: params
                .iter()
                .map(|(name, ty)| ((*name).to_owned(), ty.clone()))
                .collect(),
            result,
            uses: Vec::new(),
            uses_of: Vec::new(),
            locks: Vec::new(),
            fails: None,
            error: None,
            requires: Vec::new(),
            ensures: Vec::new(),
            body,
            span: span(),
            public: false,
            edits: 0,
        }))
    }

    /// A package of the one module `m`, holding `decls`.
    fn package_of(decls: Vec<Decl>) -> una_core::Program {
        una_core::Program {
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls,
                ..una_core::Module::default()
            }],
            ..una_core::Program::default()
        }
    }

    /// The code of a function of the package, as [`function`] lowers it.
    struct Lowered {
        /// The code, before or after the mid-end.
        func: cranelift_codegen::ir::Function,
        /// The functions it calls, runtime entry points and entries of the package, by name,
        /// in the order of the code.
        calls: Vec<String>,
        /// The calls of `calls` that stand in a loop's blocks ([`in_loops`]), in the same order.
        loop_calls: Vec<String>,
        /// The keys of the entries of the package declared so far ([`Emitter::functions`]).
        entries: Vec<String>,
        /// For each body still to compile (lambdas, callees), whether it is word-only.
        pending_word_only: Vec<bool>,
    }

    /// The function `name` of module `m` of `program`, lowered from its plain entry or, with
    /// `word_only`, from its word-only entry; with `optimized`, after the mid-end of `una
    /// build` (opt level `speed`).
    fn lowered(
        program: &una_core::Program,
        name: &str,
        word_only: bool,
        optimized: bool,
    ) -> Lowered {
        let abi = if word_only { Abi::WordOnly } else { Abi::Word };
        lowered_entry(program, name, abi, optimized)
    }

    /// [`lowered`] from the entry of convention `abi` (P2b of #3319).
    fn lowered_entry(
        program: &una_core::Program,
        name: &str,
        abi: Abi,
        optimized: bool,
    ) -> Lowered {
        use cranelift_codegen::Context;
        use cranelift_codegen::control::ControlPlane;
        use cranelift_codegen::ir::{ExternalName, InstructionData, UserFuncName};
        use cranelift_frontend::FunctionBuilderContext;

        let isa = crate::isa().unwrap();
        let mut emitter = crate::Emitter::new(program, crate::isa().unwrap()).unwrap();
        let path = Path {
            module: "m".to_owned(),
            name: name.to_owned(),
        };
        let callee = emitter.function_entry(&path, false, abi).unwrap();
        let position = emitter
            .pending
            .iter()
            .position(|(id, _)| *id == callee.entry.defined())
            .unwrap();
        let (id, body) = emitter.pending.remove(position);
        let signature = emitter
            .module
            .declarations()
            .get_function_decl(id)
            .signature
            .clone();
        let mut func = cranelift_codegen::ir::Function::with_name_signature(
            UserFuncName::user(0, id.as_u32()),
            signature,
        );
        let mut context = FunctionBuilderContext::new();
        let config = emitter.module.target_config();
        function(
            &mut emitter,
            FunctionBuilder::new(&mut func, &mut context),
            &body,
            config,
        )
        .unwrap();
        if optimized {
            let mut context = Context::for_function(func);
            context
                .optimize(isa.as_ref(), &mut ControlPlane::default())
                .unwrap();
            func = context.func;
        }
        let mut calls = Vec::new();
        let mut loop_calls = Vec::new();
        let looping = loop_blocks(&func);
        for block in func.layout.blocks() {
            for inst in func.layout.block_insts(block) {
                if let InstructionData::Call { func_ref, .. } = func.dfg.insts[inst]
                    && let ExternalName::User(user) = func.dfg.ext_funcs[func_ref].name
                {
                    let index = func.params.user_named_funcs()[user].index;
                    let declared = emitter
                        .module
                        .declarations()
                        .get_function_decl(cranelift_module::FuncId::from_u32(index));
                    let name = declared.name.clone().unwrap_or_default();
                    if looping.contains(&block) {
                        loop_calls.push(name.clone());
                    }
                    calls.push(name);
                }
            }
        }
        Lowered {
            func,
            calls,
            loop_calls,
            entries: emitter.functions.keys().cloned().collect(),
            pending_word_only: emitter
                .pending
                .iter()
                .map(|(_, body)| body.word_only)
                .collect(),
        }
    }

    /// The number of instructions of `func`, in every block.
    fn size(func: &cranelift_codegen::ir::Function) -> usize {
        func.layout
            .blocks()
            .map(|block| func.layout.block_insts(block).count())
            .sum()
    }

    /// The number of instructions of `func` outside its cold blocks: the path a run takes
    /// when no test fails.
    fn hot_size(func: &cranelift_codegen::ir::Function) -> usize {
        func.layout
            .blocks()
            .filter(|block| !func.layout.is_cold(*block))
            .map(|block| func.layout.block_insts(block).count())
            .sum()
    }

    /// Whether [`raw_fits`] holds of the exact result of `prim` on the constant raw values `a`
    /// and `b` of `int` (`b` unread for `neg`), as the mid-end of `una build` folds it.
    fn fits_folded(prim: Prim, int: IntType, a: i64, b: i64) -> bool {
        use cranelift_codegen::Context;
        use cranelift_codegen::control::ControlPlane;
        use cranelift_codegen::ir::{Function, InstructionData, Signature, UserFuncName};
        use cranelift_frontend::FunctionBuilderContext;

        let isa = crate::isa().unwrap();
        let mut signature = Signature::new(isa.default_call_conv());
        signature.returns.push(AbiParam::new(types::I64));
        let mut func = Function::with_name_signature(UserFuncName::user(0, 0), signature);
        let mut context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut func, &mut context);
            let block = builder.create_block();
            builder.switch_to_block(block);
            builder.seal_block(block);
            let x = builder.ins().iconst(types::I64, a);
            let y = builder.ins().iconst(types::I64, b);
            let exact = match prim {
                Prim::Add => builder.ins().iadd(x, y),
                Prim::Sub => builder.ins().isub(x, y),
                Prim::Mul => builder.ins().imul(x, y),
                _ => builder.ins().ineg(x),
            };
            let flag = raw_fits(&mut builder, exact, int);
            let word = builder.ins().uextend(types::I64, flag);
            builder.ins().return_(&[word]);
            builder.finalize(isa.frontend_config());
        }
        let mut context = Context::for_function(func);
        context
            .optimize(isa.as_ref(), &mut ControlPlane::default())
            .unwrap();
        let func = context.func;
        let entry = func.layout.entry_block().unwrap();
        let last = func.layout.last_inst(entry).unwrap();
        let returned = func.dfg.inst_args(last)[0];
        let defined = func.dfg.value_def(returned).unwrap_inst();
        match func.dfg.insts[defined] {
            InstructionData::UnaryImm { imm, .. } => imm.bits() != 0,
            _ => panic!(
                "{prim:?} on {int:?} at ({a}, {b}) is not folded:\n{}",
                func.display()
            ),
        }
    }

    /// `spec/18 §3`: the `overflow` test of raw `+`, `-`, `*` and unary `-` sees the exact
    /// result, computed in 64 bits, at every pair of edges of the six raw types: `I32` least
    /// times least (2^62) and times -1, `U32` greatest times greatest (past 2^63, read
    /// unsigned), `U16` greatest squared, `0 - 1` and the negation of a nonzero unsigned
    /// value all fail it, and every result inside the type passes. A conversion's test, at
    /// every edge of every source into every raw target, holds exactly when the value lies in
    /// the target's range (`spec/18 §4` rule 4: by range, not width).
    #[test]
    fn the_overflow_test_of_raw_arithmetic_sees_the_exact_result_p2a() {
        let mut checked = 0;
        for int in IntType::ALL.into_iter().filter(|int| raw_type(*int)) {
            let edges = raw_edges(int);
            for &a in &edges {
                for &b in &edges {
                    for prim in [Prim::Add, Prim::Sub, Prim::Mul] {
                        let exact = match prim {
                            Prim::Add => a + b,
                            Prim::Sub => a - b,
                            _ => a * b,
                        };
                        let inside = int.least() <= exact && exact <= int.greatest();
                        let got = fits_folded(
                            prim,
                            int,
                            i64::try_from(a).unwrap(),
                            i64::try_from(b).unwrap(),
                        );
                        assert_eq!(got, inside, "{prim:?} on {int:?} at ({a}, {b})");
                        checked += 1;
                    }
                }
                let inside = int.least() <= -a && -a <= int.greatest();
                let got = fits_folded(Prim::Neg, int, i64::try_from(a).unwrap(), 0);
                assert_eq!(got, inside, "neg on {int:?} at {a}");
                for target in IntType::ALL.into_iter().filter(|int| raw_type(*int)) {
                    // A conversion's test is `raw_fits` of the value (`a + 0`) in the target.
                    let fits = fits_folded(Prim::Add, target, i64::try_from(a).unwrap(), 0);
                    assert_eq!(
                        fits,
                        target.least() <= a && a <= target.greatest(),
                        "{int:?} {a} to {target:?}"
                    );
                }
            }
        }
        assert!(checked > 1_000, "{checked} cases");
        // The named edges, against the spec's examples.
        assert!(!fits_folded(
            Prim::Mul,
            IntType::I32,
            -2_147_483_648,
            -2_147_483_648
        ));
        assert!(!fits_folded(Prim::Mul, IntType::I32, -2_147_483_648, -1));
        assert!(!fits_folded(Prim::Mul, IntType::I16, -32768, -1));
        assert!(!fits_folded(Prim::Mul, IntType::I8, -128, -1));
        assert!(!fits_folded(
            Prim::Mul,
            IntType::U32,
            4_294_967_295,
            4_294_967_295
        ));
        assert!(!fits_folded(Prim::Mul, IntType::U16, 65535, 65535));
        assert!(!fits_folded(Prim::Sub, IntType::U32, 0, 1));
        assert!(!fits_folded(Prim::Neg, IntType::U8, 1, 0));
        assert!(fits_folded(Prim::Neg, IntType::U8, 0, 0));
        assert!(!fits_folded(Prim::Neg, IntType::I32, -2_147_483_648, 0));
        assert!(fits_folded(Prim::Mul, IntType::U32, 65535, 65537));
    }

    /// The value [`raw_divide`] gives for `prim`, `/` or `mod`, on the raw values `a` and `b`
    /// of `int`, and whether the `overflow` test ([`raw_fits`]) passes it, as the mid-end of
    /// `una build` folds them: the 64-bit semantics of the instructions it emits, without
    /// running them.
    fn divide_folded(prim: Prim, int: IntType, a: i64, b: i64) -> (i64, bool) {
        use cranelift_codegen::Context;
        use cranelift_codegen::control::ControlPlane;
        use cranelift_codegen::ir::{Function, InstructionData, Signature, UserFuncName};
        use cranelift_frontend::FunctionBuilderContext;

        let isa = crate::isa().unwrap();
        let mut signature = Signature::new(isa.default_call_conv());
        signature.returns.push(AbiParam::new(types::I64));
        signature.returns.push(AbiParam::new(types::I64));
        let mut func = Function::with_name_signature(UserFuncName::user(0, 0), signature);
        let mut context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut func, &mut context);
            let block = builder.create_block();
            builder.switch_to_block(block);
            builder.seal_block(block);
            let x = builder.ins().iconst(types::I64, a);
            let y = builder.ins().iconst(types::I64, b);
            let exact = raw_divide(&mut builder, prim, int, x, y);
            let flag = raw_fits(&mut builder, exact, int);
            let fits = builder.ins().uextend(types::I64, flag);
            builder.ins().return_(&[exact, fits]);
            builder.finalize(isa.frontend_config());
        }
        let mut context = Context::for_function(func);
        context
            .optimize(isa.as_ref(), &mut ControlPlane::default())
            .unwrap();
        let func = context.func;
        let entry = func.layout.entry_block().unwrap();
        let last = func.layout.last_inst(entry).unwrap();
        let constant = |index: usize| {
            let returned = func.dfg.inst_args(last)[index];
            let defined = func.dfg.value_def(returned).unwrap_inst();
            match func.dfg.insts[defined] {
                InstructionData::UnaryImm { imm, .. } => imm.bits(),
                _ => panic!(
                    "{prim:?} on {int:?} at ({a}, {b}) is not folded:\n{}",
                    func.display()
                ),
            }
        };
        (constant(0), constant(1) != 0)
    }

    /// `spec/18 §2`, `spec/11` and #3352: raw `/` and `mod` are Euclidean on the six raw types,
    /// at every pair of edges with a nonzero divisor, negative operands among them: the
    /// remainder lies in `[0, |b|)` and `a = b * q + r`, as `i128`'s `div_euclid` and
    /// `rem_euclid` give them. The `overflow` test fails exactly where the exact quotient leaves
    /// the type, which is only the least value of a signed type divided by -1; the remainder of
    /// that value by -1 is 0. A zero divisor, which the caller's test stops first, never traps.
    #[test]
    fn raw_division_and_remainder_are_euclidean_on_every_raw_type_3352() {
        let mut checked = 0;
        for int in IntType::ALL.into_iter().filter(|int| raw_type(*int)) {
            let mut edges = raw_edges(int);
            for extra in [-7, -3, 3, 7] {
                if int.least() <= extra && extra <= int.greatest() && !edges.contains(&extra) {
                    edges.push(extra);
                }
            }
            for &a in &edges {
                for &b in &edges {
                    let (x, y) = (i64::try_from(a).unwrap(), i64::try_from(b).unwrap());
                    if b == 0 {
                        // Defined, with no trap, whatever it gives.
                        let _ = divide_folded(Prim::Div, int, x, y);
                        let _ = divide_folded(Prim::Mod, int, x, y);
                        continue;
                    }
                    let (q, r) = (a.div_euclid(b), a.rem_euclid(b));
                    assert!(0 <= r && r < b.abs() && a == b * q + r);
                    let (got, fits) = divide_folded(Prim::Div, int, x, y);
                    let inside = int.least() <= q && q <= int.greatest();
                    assert_eq!(fits, inside, "div on {int:?} at ({a}, {b})");
                    assert_eq!(i128::from(got), q, "div on {int:?} at ({a}, {b})");
                    let (got, fits) = divide_folded(Prim::Mod, int, x, y);
                    assert!(fits, "mod on {int:?} at ({a}, {b})");
                    assert_eq!(i128::from(got), r, "mod on {int:?} at ({a}, {b})");
                    checked += 1;
                }
            }
        }
        assert!(checked > 1_000, "{checked} cases");
        // The named edges.
        assert_eq!(divide_folded(Prim::Div, IntType::I8, -7, 2), (-4, true));
        assert_eq!(divide_folded(Prim::Mod, IntType::I8, -7, 2), (1, true));
        assert_eq!(divide_folded(Prim::Div, IntType::I8, -7, -2), (4, true));
        assert_eq!(divide_folded(Prim::Mod, IntType::I8, -7, -2), (1, true));
        assert_eq!(divide_folded(Prim::Div, IntType::I16, 7, -2), (-3, true));
        for (int, least) in [
            (IntType::I8, -128),
            (IntType::I16, -32768),
            (IntType::I32, -2_147_483_648),
        ] {
            assert_eq!(divide_folded(Prim::Div, int, least, -1), (-least, false));
            assert_eq!(divide_folded(Prim::Mod, int, least, -1), (0, true));
        }
        assert_eq!(
            divide_folded(Prim::Div, IntType::U32, 4_294_967_295, 2),
            (2_147_483_647, true)
        );
        assert_eq!(
            divide_folded(Prim::Mod, IntType::U32, 4_294_967_295, 4_294_967_294),
            (1, true)
        );
    }

    /// The functions of the division shape tests (#3352): `/` and `mod` on `I16` and `U32`,
    /// of a raw value `r` made by a method by a parameter, and of two parameters.
    fn division_shapes() -> una_core::Program {
        let mut decls = Vec::new();
        for (int, tag) in [(IntType::I16, "i16"), (IntType::U32, "u32")] {
            for (prim, op) in [(Prim::Div, "div"), (Prim::Mod, "mod")] {
                decls.push(fun_decl(
                    &format!("{op}_raw_{tag}"),
                    &[("a", fixed(int)), ("b", fixed(int))],
                    fixed(int),
                    bind(
                        "r",
                        fixed(int),
                        raw_of_method(int, "a", "b"),
                        bind(
                            "q",
                            fixed(int),
                            prim_rhs(prim, vec![var("r"), var("b")]),
                            returned(var("q")),
                        ),
                    ),
                ));
                decls.push(fun_decl(
                    &format!("{op}_params_{tag}"),
                    &[("a", fixed(int)), ("b", fixed(int))],
                    fixed(int),
                    bind(
                        "q",
                        fixed(int),
                        prim_rhs(prim, vec![var("a"), var("b")]),
                        returned(var("q")),
                    ),
                ));
            }
        }
        package_of(decls)
    }

    /// ADR 0107 rule 1 ("no runtime call", :56) and #3352: raw `/` and `mod` on a type of 32
    /// bits or fewer are inline, of a raw value and of two parameters alike. The only call left
    /// in their code is the cold U8001 fault of the zero-divisor or `overflow` test, where the
    /// word-only entry of the same function keeps the word path, with `una_rt_int_div` or
    /// `una_rt_int_mod`.
    #[test]
    fn raw_division_calls_no_runtime_function_3352() {
        let program = division_shapes();
        for tag in ["i16", "u32"] {
            for (op, runtime) in [("div", "una_rt_int_div"), ("mod", "una_rt_int_mod")] {
                for shape in ["raw", "params"] {
                    let name = format!("{op}_{shape}_{tag}");
                    let plain = lowered(&program, &name, false, true);
                    let mut calls = plain.calls.clone();
                    calls.sort_unstable();
                    calls.dedup();
                    assert_eq!(calls, ["una_rt_fault"], "{name}");
                    let word = lowered(&program, &name, true, true);
                    assert!(
                        word.calls.iter().any(|call| call == runtime),
                        "{name}: {:?}",
                        word.calls
                    );
                }
            }
        }
    }

    /// `bit_or(a, b)` on `int`, the method that makes a raw value in these tests.
    fn raw_of_method(int: IntType, a: &str, b: &str) -> Rhs {
        prim_rhs(
            Prim::Fixed(una_core::FixedOp::BitOr, int),
            vec![var(a), var(b)],
        )
    }

    /// The functions of the shape tests: each binds a raw value `r`, made by a method, then
    /// applies one operation of P2a to it, except `neg_word`, whose `-` reads a parameter.
    fn shapes() -> una_core::Program {
        let raw =
            |int, name: &str, rest| bind("r", fixed(int), raw_of_method(int, "a", name), rest);
        package_of(vec![
            fun_decl(
                "neg_word",
                &[("a", fixed(IntType::I32))],
                fixed(IntType::I32),
                bind(
                    "y",
                    fixed(IntType::I32),
                    prim_rhs(Prim::Neg, vec![var("a")]),
                    returned(var("y")),
                ),
            ),
            fun_decl(
                "neg_raw",
                &[("a", fixed(IntType::I32))],
                fixed(IntType::I32),
                raw(
                    IntType::I32,
                    "a",
                    bind(
                        "y",
                        fixed(IntType::I32),
                        prim_rhs(Prim::Neg, vec![var("r")]),
                        returned(var("y")),
                    ),
                ),
            ),
            fun_decl(
                "add_raw",
                &[("a", fixed(IntType::U8)), ("b", fixed(IntType::U8))],
                fixed(IntType::U8),
                raw(
                    IntType::U8,
                    "b",
                    bind(
                        "s",
                        fixed(IntType::U8),
                        prim_rhs(Prim::Add, vec![var("r"), var("b")]),
                        returned(var("s")),
                    ),
                ),
            ),
            fun_decl(
                "mul_raw",
                &[("a", fixed(IntType::U32)), ("b", fixed(IntType::U32))],
                fixed(IntType::U32),
                raw(
                    IntType::U32,
                    "b",
                    bind(
                        "s",
                        fixed(IntType::U32),
                        prim_rhs(Prim::Mul, vec![var("r"), var("b")]),
                        returned(var("s")),
                    ),
                ),
            ),
            fun_decl(
                "less_raw",
                &[("a", fixed(IntType::U8)), ("b", fixed(IntType::U8))],
                base(Base::Bool),
                raw(
                    IntType::U8,
                    "b",
                    bind(
                        "c",
                        base(Base::Bool),
                        prim_rhs(Prim::Lt, vec![var("r"), var("b")]),
                        returned(var("c")),
                    ),
                ),
            ),
            fun_decl(
                "to_u64_raw",
                &[("a", fixed(IntType::I8))],
                fixed(IntType::U64),
                raw(
                    IntType::I8,
                    "a",
                    bind(
                        "w",
                        fixed(IntType::U64),
                        prim_rhs(Prim::Convert(Some(IntType::U64)), vec![var("r")]),
                        returned(var("w")),
                    ),
                ),
            ),
            fun_decl(
                "to_u16_raw",
                &[("a", fixed(IntType::I8))],
                fixed(IntType::U16),
                raw(
                    IntType::I8,
                    "a",
                    bind(
                        "w",
                        fixed(IntType::U16),
                        prim_rhs(Prim::Convert(Some(IntType::U16)), vec![var("r")]),
                        returned(var("w")),
                    ),
                ),
            ),
        ])
    }

    /// ADR 0107 rule 1 ("no runtime call") and rule 10's cost table, P2a: each operation on a
    /// raw value is inline. The only call left in its code is the cold U8001 fault of its
    /// `overflow` or conversion test, where the word path calls `una_rt_int_neg` for `-`, and
    /// `una_rt_int_fits` on the slow path of a test against `U64`; a comparison has no call.
    /// The word-only entry of the same function keeps the word path, with `una_rt_fixed` for
    /// the method. The sizes, after the mid-end, are pinned: the counted measure of P2a's
    /// lowering (ruling Q10 of #3319), plain against word-only.
    /// A function of [`shapes`], the calls of its plain entry and of its word-only entry, and
    /// its pinned sizes.
    type Pinned<'a> = (&'a str, &'a [&'a str], &'a [&'a str], [usize; 4]);

    #[test]
    fn a_raw_operation_calls_no_runtime_function_p2a() {
        let program = shapes();
        let fault = "una_rt_fault";
        // The method's word, which the scope of a word-only entry owns, is released there.
        let release = "una_rt_release";
        let retain = "una_rt_retain";
        // Each with its sizes: all instructions and those outside cold blocks, plain, then
        // word-only.
        let cases: [Pinned<'_>; 7] = [
            (
                "neg_word",
                &[fault],
                &["una_rt_int_neg", fault],
                [33, 28, 20, 15],
            ),
            (
                "neg_raw",
                &[fault],
                &["una_rt_fixed", "una_rt_int_neg", release, fault],
                [35, 30, 31, 26],
            ),
            (
                "add_raw",
                &[fault],
                &["una_rt_fixed", "una_rt_int_add", release, fault],
                [42, 37, 39, 34],
            ),
            (
                "mul_raw",
                &[fault],
                &["una_rt_fixed", "una_rt_int_mul", release, fault],
                [42, 37, 42, 37],
            ),
            (
                "less_raw",
                &[],
                &["una_rt_fixed", "una_rt_int_compare", release],
                [24, 24, 25, 25],
            ),
            (
                "to_u64_raw",
                &[fault],
                &["una_rt_fixed", "una_rt_int_fits", release, retain, fault],
                [33, 28, 37, 29],
            ),
            (
                "to_u16_raw",
                &[fault],
                &["una_rt_fixed", release, retain, fault],
                [33, 28, 33, 28],
            ),
        ];
        let mut sizes = Vec::new();
        let mut calls = Vec::new();
        let mut wanted = Vec::new();
        for (name, plain_calls, word_calls, _) in cases {
            let plain = lowered(&program, name, false, true);
            let word = lowered(&program, name, true, true);
            let called = |lowered: &Lowered| {
                let mut names: Vec<String> = lowered.calls.clone();
                names.sort_unstable();
                names.dedup();
                names
            };
            let expected = |names: &[&str]| {
                let mut names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
                names.sort_unstable();
                names
            };
            calls.push((name, called(&plain), called(&word)));
            wanted.push((name, expected(plain_calls), expected(word_calls)));
            sizes.push((
                name,
                [
                    size(&plain.func),
                    hot_size(&plain.func),
                    size(&word.func),
                    hot_size(&word.func),
                ],
            ));
        }
        assert_eq!(calls, wanted, "the calls moved");
        let pinned: Vec<(&str, [usize; 4])> = cases
            .iter()
            .map(|(name, _, _, sizes)| (*name, *sizes))
            .collect();
        assert_eq!(sizes, pinned, "the instruction counts moved");
    }

    /// A body of `n` rounds of `r = bit_or(a, b)`, `s = r + b` and `t = p(s)`, a call of a
    /// predicate that can fail, then `true`; with `words`, the same over `Int` words, `s = a + b`
    /// with `a` and `b` of `Int`, whose words the scope owns.
    fn rounds(n: usize, words: bool) -> Expr {
        let mut body = returned(Atom::Bool(true));
        for i in (0..n).rev() {
            let (r, s, t) = (format!("r{i}"), format!("s{i}"), format!("t{i}"));
            body = bind(&t, base(Base::Bool), call_in_m("p", vec![var(&s)]), body);
            body = if words {
                bind(
                    &s,
                    base(Base::Int),
                    prim_rhs(Prim::Add, vec![var("a"), var("b")]),
                    body,
                )
            } else {
                bind(
                    &s,
                    fixed(IntType::U8),
                    prim_rhs(Prim::Add, vec![var(&r), var("b")]),
                    body,
                )
            };
            if !words {
                body = bind(
                    &r,
                    fixed(IntType::U8),
                    raw_of_method(IntType::U8, "a", "b"),
                    body,
                );
            }
        }
        body
    }

    /// The package of [`rounds`]: `chain` and its predicate `p`.
    fn rounds_package(n: usize, words: bool) -> una_core::Program {
        let ty = if words {
            base(Base::Int)
        } else {
            fixed(IntType::U8)
        };
        package_of(vec![
            fun_decl(
                "chain",
                &[("a", ty.clone()), ("b", ty.clone())],
                base(Base::Bool),
                rounds(n, words),
            ),
            fun_decl(
                "p",
                &[("x", ty)],
                base(Base::Bool),
                returned(Atom::Bool(true)),
            ),
        ])
    }

    /// ADR 0107 rule 1, "never retained, released" (P2a, plan 2.5): a word made from a raw value
    /// is in no scope, so the failure path of each later call releases none of them, and no
    /// retain or release is emitted for them at all. The code of `n` rounds of raw `+` and a
    /// call grows linearly: ten times the rounds, at most twelve times the instructions. The
    /// same rounds over `Int` words, which the scope owns, are released on the failure paths,
    /// so the control sees releases where the raw rounds have none. (Before the shared cleanup
    /// ladders of #3345 that control also grew quadratically; it now grows linearly too, so it
    /// checks the releases, not the growth.)
    #[test]
    fn raw_words_are_never_counted_and_the_code_grows_linearly_p2a() {
        let raw = |n| lowered(&rounds_package(n, false), "chain", false, false);
        let (small, large) = (raw(100), raw(1000));
        for lowered in [&small, &large] {
            assert!(
                !lowered
                    .calls
                    .iter()
                    .any(|name| name == "una_rt_release" || name == "una_rt_retain"),
                "a raw word is counted: {:?}",
                lowered.calls
            );
        }
        let ratio = size(&large.func) as f64 / size(&small.func) as f64;
        assert!(
            ratio < 12.0,
            "100 rounds: {}, 1000 rounds: {} instructions",
            size(&small.func),
            size(&large.func)
        );
        let words = lowered(&rounds_package(30, true), "chain", false, false);
        assert!(
            words.calls.iter().any(|name| name == "una_rt_release"),
            "the control releases no word: {:?}",
            words.calls
        );
    }

    /// Ruling Q2 of #3319: the word-only entry's calls take word-only entries, and so do the
    /// lambdas it makes, so the word convention reaches from `exact` code transitively; the
    /// plain entry's calls and lambdas are plain.
    #[test]
    fn a_word_only_entry_calls_and_makes_only_word_only_code_p2a() {
        let u8_ = || fixed(IntType::U8);
        let program = package_of(vec![
            fun_decl(
                "g",
                &[("x", u8_())],
                u8_(),
                bind(
                    "r",
                    u8_(),
                    raw_of_method(IntType::U8, "x", "x"),
                    returned(var("r")),
                ),
            ),
            fun_decl(
                "f",
                &[("x", u8_())],
                u8_(),
                bind(
                    "y",
                    u8_(),
                    call_in_m("g", vec![var("x")]),
                    returned(var("y")),
                ),
            ),
            fun_decl(
                "h",
                &[("x", u8_())],
                u8_(),
                bind(
                    "k",
                    unknown(),
                    Rhs::Lambda {
                        params: vec![("z".to_owned(), u8_())],
                        body: Box::new(returned(var("z"))),
                        function: None,
                    },
                    returned(var("x")),
                ),
            ),
        ]);
        let word = lowered(&program, "f", true, false);
        assert!(
            word.entries.contains(&"m.g word-only".to_owned()),
            "{:?}",
            word.entries
        );
        assert!(
            !word.entries.contains(&"m.g".to_owned()),
            "{:?}",
            word.entries
        );
        // Elsewhere, the raw entry of `g`, whose parameter and result are raw (P2b of #3319).
        let plain = lowered(&program, "f", false, false);
        assert!(
            plain.entries.contains(&"m.g raw".to_owned()),
            "{:?}",
            plain.entries
        );
        assert!(
            !plain.entries.contains(&"m.g word-only".to_owned()),
            "{:?}",
            plain.entries
        );
        assert_eq!(
            lowered(&program, "h", true, false).pending_word_only,
            [true]
        );
        assert_eq!(
            lowered(&program, "h", false, false).pending_word_only,
            [false]
        );
    }

    /// #3335: `at(xs, 0) == at(xs, 1)` over a `List[Bool]` compares the two unboxed payloads
    /// as whole words in the plain entry and in the word-only entry alike, never through the
    /// comparison of integers, which would take the raw 0 of `false` for a handle. Over a
    /// `List[U16]` the word-only entry keeps the comparison of integers, whose words `exact`
    /// code computes exactly, and the plain entry compares the words.
    #[test]
    fn a_bool_payload_compares_as_a_word_in_every_entry_3335() {
        let list_of = |inner: Base| {
            base(Base::Named {
                module: PRELUDE_MODULE.to_owned(),
                name: "List".to_owned(),
                args: vec![base(inner)],
            })
        };
        let same = |inner: Base| {
            let at = |index: &str| prelude_call("at", vec![var("xs"), Atom::Int(index.to_owned())]);
            fun_decl(
                "same",
                &[("xs", list_of(inner.clone()))],
                base(Base::Bool),
                bind(
                    "a",
                    option_of(inner.clone()),
                    at("0"),
                    bind(
                        "b",
                        option_of(inner.clone()),
                        at("1"),
                        compared("v", Prim::Eq, ("a", "b"), returned(var("v"))),
                    ),
                ),
            )
        };
        let compares = |lowered: &Lowered| {
            assert!(
                lowered.calls.iter().any(|name| name == "una_rt_at_read"),
                "the options are not unboxed: {:?}",
                lowered.calls
            );
            lowered
                .calls
                .iter()
                .any(|name| name == "una_rt_int_compare")
        };
        let flags = package_of(vec![same(Base::Bool)]);
        for word_only in [false, true] {
            let lowered = lowered(&flags, "same", word_only, false);
            assert!(
                !compares(&lowered),
                "word-only {word_only}: {:?}",
                lowered.calls
            );
        }
        let halves = package_of(vec![same(Base::Fixed(IntType::U16))]);
        assert!(!compares(&lowered(&halves, "same", false, false)));
        assert!(compares(&lowered(&halves, "same", true, false)));
    }

    /// P2a's check that a raw value never reaches a word position ([`raw_crossing`]): a raw
    /// value is found as a call's argument, a jump's or a branch's block argument and a
    /// returned value; a raw value that only an arithmetic instruction reads is not. Since
    /// #3353 a block parameter may be raw: a raw value passed to it is not found, and a word
    /// passed to it is, as is the raw parameter passed on to a word position.
    #[test]
    fn a_raw_value_at_a_word_position_is_found_p2a() {
        use cranelift_codegen::ir::{Function, Signature, UserFuncName};
        use cranelift_frontend::FunctionBuilderContext;

        // `site` 0: a call, 1: a jump, 2: a branch, 3: a return, 4: none; with a raw
        // parameter (#3353), 5: a raw value to it, 6: a word to it, 7: a raw value to it and
        // the parameter returned, 8: a raw value to it in one branch and a word in the other.
        let crossing = |site: usize| {
            let isa = crate::isa().unwrap();
            let mut signature = Signature::new(isa.default_call_conv());
            signature.returns.push(AbiParam::new(types::I64));
            let mut func = Function::with_name_signature(UserFuncName::user(0, 0), signature);
            let mut context = FunctionBuilderContext::new();
            let mut raw = EntitySet::new();
            let mut raw_params = EntitySet::new();
            {
                let mut builder = FunctionBuilder::new(&mut func, &mut context);
                let entry = builder.create_block();
                let next = builder.create_block();
                let param = builder.append_block_param(next, types::I64);
                if site >= 5 {
                    raw.insert(param);
                    raw_params.insert(param);
                }
                builder.switch_to_block(entry);
                let value = builder.ins().iconst(types::I64, 5);
                raw.insert(value);
                let word = builder.ins().iadd_imm_s(value, 1);
                match site {
                    0 => {
                        let mut callee = Signature::new(isa.default_call_conv());
                        callee.params.push(AbiParam::new(types::I64));
                        let callee = builder.import_signature(callee);
                        let address = builder.ins().iconst(types::I64, 0);
                        builder.ins().call_indirect(callee, address, &[value]);
                        builder.ins().jump(next, &[word.into()]);
                    }
                    1 => {
                        builder.ins().jump(next, &[value.into()]);
                    }
                    2 => {
                        builder
                            .ins()
                            .brif(word, next, &[word.into()], next, &[value.into()]);
                    }
                    3 => {
                        builder.ins().return_(&[value]);
                    }
                    5 | 7 => {
                        builder.ins().jump(next, &[value.into()]);
                    }
                    6 => {
                        builder.ins().jump(next, &[word.into()]);
                    }
                    8 => {
                        builder
                            .ins()
                            .brif(word, next, &[value.into()], next, &[word.into()]);
                    }
                    _ => {
                        builder.ins().jump(next, &[word.into()]);
                    }
                }
                builder.switch_to_block(next);
                // A raw parameter is boxed before it is returned, except at site 7.
                let returned = if site >= 5 && site != 7 {
                    builder.ins().iadd_imm_s(param, 1)
                } else {
                    param
                };
                builder.ins().return_(&[returned]);
                builder.seal_all_blocks();
                builder.finalize(isa.frontend_config());
            }
            let (boxings, raw_calls) = (BTreeSet::new(), BTreeMap::new());
            raw_crossing(&func, &raw, &raw_params, &boxings, &raw_calls, false)
                .map(|(inst, _)| func.dfg.insts[inst].opcode().to_string())
        };
        assert_eq!(crossing(0).as_deref(), Some("call_indirect"));
        assert_eq!(crossing(1).as_deref(), Some("jump"));
        assert_eq!(crossing(2).as_deref(), Some("brif"));
        assert_eq!(crossing(3).as_deref(), Some("return"));
        assert_eq!(crossing(4), None);
        assert_eq!(crossing(5), None);
        assert_eq!(crossing(6).as_deref(), Some("jump"));
        assert_eq!(crossing(7).as_deref(), Some("return"));
        assert_eq!(crossing(8).as_deref(), Some("brif"));
    }

    // ADR 0107 rules 1, 4 and 7, P2b of #3319: raw parameters and results of direct calls, in
    // their machine types, and the closure capture of #3340.

    /// The program of the raw call tests: `add(a: U8, b: U8) -> U8 = a + b`, its caller
    /// `twice(x: U8) -> U8 = add(x, x)`, `pass(x: U8) -> U8 = add(x, 1)`, `wide(a: I16, b:
    /// I32, f: Bool) -> Bool = f`, `odd(x: U8) -> Bool = x > 1`, and `forged()`, which calls
    /// `add` with the literal 256 and `wide` with a `Bool` bound to the word of 1, both outside
    /// their types.
    fn raw_calls() -> una_core::Program {
        let u8_ = || fixed(IntType::U8);
        let bool_ = || base(Base::Bool);
        package_of(vec![
            fun_decl(
                "add",
                &[("a", u8_()), ("b", u8_())],
                u8_(),
                bind(
                    "r",
                    u8_(),
                    prim_rhs(Prim::Add, vec![var("a"), var("b")]),
                    returned(var("r")),
                ),
            ),
            fun_decl(
                "twice",
                &[("x", u8_())],
                u8_(),
                bind(
                    "y",
                    u8_(),
                    call_in_m("add", vec![var("x"), var("x")]),
                    returned(var("y")),
                ),
            ),
            fun_decl(
                "pass",
                &[("x", u8_())],
                u8_(),
                bind(
                    "y",
                    u8_(),
                    call_in_m("add", vec![var("x"), Atom::Int("1".to_owned())]),
                    returned(var("y")),
                ),
            ),
            fun_decl(
                "wide",
                &[
                    ("a", fixed(IntType::I16)),
                    ("b", fixed(IntType::I32)),
                    ("f", bool_()),
                ],
                bool_(),
                returned(var("f")),
            ),
            fun_decl(
                "odd",
                &[("x", u8_())],
                bool_(),
                bind(
                    "y",
                    bool_(),
                    prim_rhs(Prim::Gt, vec![var("x"), Atom::Int("1".to_owned())]),
                    returned(var("y")),
                ),
            ),
            fun_decl(
                "forged",
                &[],
                u8_(),
                bind(
                    "f",
                    bool_(),
                    Rhs::Atom(Atom::Int("1".to_owned())),
                    bind(
                        "w",
                        bool_(),
                        call_in_m(
                            "wide",
                            vec![
                                Atom::Int("1".to_owned()),
                                Atom::Int("2".to_owned()),
                                var("f"),
                            ],
                        ),
                        bind(
                            "y",
                            u8_(),
                            call_in_m(
                                "add",
                                vec![Atom::Int("256".to_owned()), Atom::Int("1".to_owned())],
                            ),
                            returned(var("y")),
                        ),
                    ),
                ),
            ),
        ])
    }

    /// The count of the instructions of `func` whose opcode is named `name`.
    fn opcodes(func: &cranelift_codegen::ir::Function, name: &str) -> usize {
        func.layout
            .blocks()
            .flat_map(|block| func.layout.block_insts(block))
            .filter(|&inst| func.dfg.insts[inst].opcode().to_string() == name)
            .count()
    }

    /// Rule 7 item 1 and 4 (ruling Q1 of #3319): a raw entry takes each raw parameter in its
    /// machine type, `I8`, `I16` or `I32`, and `Bool` as `I8`, and returns a raw result as
    /// `[tag, result, payload]` on `Tail`, the result in its machine type; the word entry of the
    /// same function, which the runtime's wrappers call, keeps two words on the default
    /// convention, and a function with no raw position has no raw entry.
    #[test]
    fn raw_entries_take_and_return_machine_types_p2b() {
        let program = raw_calls();
        let signature = |name: &str, abi: Abi| {
            let lowered = lowered_entry(&program, name, abi, false);
            let sig = &lowered.func.signature;
            (
                sig.call_conv,
                sig.params.iter().map(|p| p.value_type).collect::<Vec<_>>(),
                sig.returns.iter().map(|p| p.value_type).collect::<Vec<_>>(),
            )
        };
        let default = crate::isa().unwrap().default_call_conv();
        assert_eq!(
            signature("wide", Abi::Raw),
            (
                cranelift_codegen::isa::CallConv::Tail,
                vec![types::I16, types::I32, types::I8],
                vec![types::I64, types::I8, types::I64]
            )
        );
        assert_eq!(
            signature("add", Abi::Raw),
            (
                cranelift_codegen::isa::CallConv::Tail,
                vec![types::I8, types::I8],
                vec![types::I64, types::I8, types::I64]
            )
        );
        assert_eq!(
            signature("add", Abi::Word),
            (
                default,
                vec![types::I64, types::I64],
                vec![types::I64, types::I64]
            )
        );
        assert_eq!(
            signature("add", Abi::WordOnly),
            (
                default,
                vec![types::I64, types::I64],
                vec![types::I64, types::I64]
            )
        );
        // `forged`'s raw result alone makes a raw entry, and its calls take raw entries.
        let lowered = lowered_entry(&program, "forged", Abi::Raw, false);
        assert_eq!(
            lowered.entries,
            ["m.add raw", "m.forged raw", "m.wide raw"],
            "{:?}",
            lowered.entries
        );
        // A function with no raw position has no raw entry: its raw entry is its word entry.
        let plain = package_of(vec![fun_decl(
            "plain",
            &[("x", base(Base::Int))],
            base(Base::Int),
            returned(var("x")),
        )]);
        assert_eq!(
            lowered_entry(&plain, "plain", Abi::Raw, false).entries,
            ["m.plain"]
        );
    }

    /// Rule 4 (P2b of #3319): on the raw call path, after the mid-end, a raw argument is never
    /// boxed nor unboxed: `twice`'s raw entry passes its raw parameter to `add`'s raw entry,
    /// and `add` computes on its raw parameters, with no tag (`ishl`, `bor`), no untag (`sshr`)
    /// and no check of a word (`trapz`, `trapnz`); `add` holds its one `overflow` test. The
    /// instruction counts are pinned (ruling Q10: the counted tests of the raw call path). The
    /// word entries of the same functions, which tag and untag, are the measure before P2b.
    ///
    /// Since #3520 a call is entered and left in place (ADR 0102, amendment of 2026-12-25, items 2
    /// and 3). The record's address is one call and the stack position one read. Entering is 32:
    /// `open` 2, the attention word 5, the depth 4, the stack 3 and 4 (its base is loaded once),
    /// the memory 5, the cancellation 4, and the new depth with the jump 5. Leaving is 8. Those 42
    /// replace the site, the call and the branch of `una_rt_enter` and the call of
    /// `una_rt_leave`: 38 more on the path a run takes. The two calls are now in cold blocks, of 5
    /// instructions, and a third one, of 2, reads the stack position for a test that fails before
    /// the stack's: 45 more in all. A word entry has 2 fewer, since it shares two constants with
    /// its tagging.
    #[test]
    fn the_raw_call_path_boxes_nothing_p2b() {
        let program = raw_calls();
        let mut counts = Vec::new();
        for (name, abi) in [
            ("add", Abi::Raw),
            ("twice", Abi::Raw),
            ("pass", Abi::Raw),
            ("add", Abi::Word),
            ("twice", Abi::Word),
        ] {
            let lowered = lowered_entry(&program, name, abi, true);
            let func = &lowered.func;
            let boxing: usize = ["ishl_imm", "bor_imm", "sshr_imm", "trapz", "trapnz"]
                .iter()
                .map(|op| opcodes(func, op))
                .sum();
            if abi == Abi::Raw {
                assert_eq!(
                    boxing, 0,
                    "{name}: a raw argument is boxed or unboxed:\n{func}"
                );
            }
            counts.push((name, abi, hot_size(func), size(func), boxing));
        }
        // The callee's `overflow` test is its one cold call, the fault.
        let add = lowered_entry(&program, "add", Abi::Raw, true);
        assert_eq!(add.calls, ["una_rt_fault"], "{}", add.func);
        let twice = lowered_entry(&program, "twice", Abi::Raw, true);
        assert!(
            twice.calls.iter().any(|name| name.starts_with("una_fn_"))
                && twice.entries.contains(&"m.add raw".to_owned()),
            "{:?} {:?}",
            twice.calls,
            twice.entries
        );
        assert_eq!(
            counts,
            [
                ("add", Abi::Raw, 13, 18, 0),
                ("twice", Abi::Raw, 56, 63, 0),
                ("pass", Abi::Raw, 57, 64, 0),
                ("add", Abi::Word, 15, 20, 0),
                ("twice", Abi::Word, 73, 80, 2),
            ],
            "(name, entry, hot instructions, instructions, boxing instructions)"
        );
    }

    /// The traps of `func` that fire whenever they are reached: a `trap`, a `trapz` of the
    /// constant 0, and a `trapnz` of a nonzero constant, as the mid-end folds a check of a
    /// constant word that fails.
    fn firing_traps(func: &cranelift_codegen::ir::Function) -> usize {
        func.layout
            .blocks()
            .flat_map(|block| func.layout.block_insts(block))
            .filter(|&inst| {
                let data = &func.dfg.insts[inst];
                let opcode = data.opcode().to_string();
                let Some(&condition) = func.dfg.inst_args(inst).first() else {
                    return false;
                };
                let constant = func.dfg.value_def(condition).inst().and_then(|def| {
                    match func.dfg.insts[def] {
                        cranelift_codegen::ir::InstructionData::UnaryImm { imm, .. } => {
                            Some(imm.bits())
                        }
                        _ => None,
                    }
                });
                match (opcode.as_str(), constant) {
                    ("trapz", Some(0)) => true,
                    ("trapnz", Some(bits)) => bits != 0,
                    ("trap", _) => true,
                    _ => false,
                }
            })
            .count()
    }

    /// Rule 4 and rule 9 (P2b of #3319, review B M1): a forged word that is no literal, a
    /// binding of a fixed-width or `Bool` type to a word outside its type, crosses into a raw
    /// position only through its check, which fails closed: at a raw argument (`U8` 256 and
    /// `Bool` 3, passed to `add` and `wide`), and at a raw return (`U8` 256 and `Bool` 3,
    /// returned by a raw entry). After the mid-end each check is a trap that fires.
    #[test]
    fn a_forged_word_at_a_raw_argument_or_return_fails_closed_p2b() {
        let u8_ = || fixed(IntType::U8);
        let bool_ = || base(Base::Bool);
        let forged = |name: &str, ty: Type, digits: &str, rest: Expr| {
            bind(name, ty, Rhs::Atom(Atom::Int(digits.to_owned())), rest)
        };
        let mut decls = raw_calls().modules.remove(0).decls;
        decls.push(fun_decl(
            "argument_u8",
            &[],
            u8_(),
            forged(
                "w",
                u8_(),
                "256",
                bind(
                    "y",
                    u8_(),
                    call_in_m("add", vec![var("w"), Atom::Int("1".to_owned())]),
                    returned(var("y")),
                ),
            ),
        ));
        decls.push(fun_decl(
            "argument_bool",
            &[],
            bool_(),
            forged(
                "f",
                bool_(),
                "1",
                bind(
                    "y",
                    bool_(),
                    call_in_m(
                        "wide",
                        vec![
                            Atom::Int("1".to_owned()),
                            Atom::Int("2".to_owned()),
                            var("f"),
                        ],
                    ),
                    returned(var("y")),
                ),
            ),
        ));
        decls.push(fun_decl(
            "return_u8",
            &[],
            u8_(),
            forged("w", u8_(), "256", returned(var("w"))),
        ));
        decls.push(fun_decl(
            "return_bool",
            &[],
            bool_(),
            forged("f", bool_(), "1", returned(var("f"))),
        ));
        let program = package_of(decls);
        for name in ["argument_u8", "argument_bool"] {
            let lowered = lowered_entry(&program, name, Abi::Word, true);
            assert_eq!(firing_traps(&lowered.func), 1, "{name}:\n{}", lowered.func);
        }
        for name in ["return_u8", "return_bool"] {
            let lowered = lowered_entry(&program, name, Abi::Raw, true);
            assert_eq!(firing_traps(&lowered.func), 1, "{name}:\n{}", lowered.func);
        }
    }

    /// Rule 4 and rule 9 (P2b of #3319, ruling Q8): a word that crosses into a raw position
    /// is unboxed with its check, so a forged word fails closed. `forged` passes the literal
    /// 256 to `add`'s `U8` parameter and the word of 1 (3, not 0 or 1) to `wide`'s `Bool`
    /// parameter: after the mid-end each check is an unconditional trap, never a truncation.
    #[test]
    fn a_forged_word_at_a_raw_parameter_traps_p2b() {
        let lowered = lowered_entry(&raw_calls(), "forged", Abi::Word, true);
        let func = &lowered.func;
        // Both checks folded to a trap whose condition is a constant that fires: the `Bool`
        // test before `wide`'s call, the `U8` test before `add`'s.
        let firing = firing_traps(func);
        assert_eq!(firing, 2, "{func}");
        // A `Bool` known to be 0 or 1, a comparison's flag, crosses untested.
        let odd = lowered_entry(&raw_calls(), "odd", Abi::Raw, true);
        assert_eq!(
            opcodes(&odd.func, "trapnz") + opcodes(&odd.func, "trapz"),
            0,
            "{}",
            odd.func
        );
    }

    /// #3340, rule 9: a closure that captures the word of a raw value reads it through
    /// `atom`, so its range test runs at the capture, as at every other word use: one `trapz`
    /// before the word is pushed into the closure. A type descriptor or a capability is read
    /// as it is.
    #[test]
    fn a_captured_raw_value_is_tested_3340() {
        let u8_ = || fixed(IntType::U8);
        let program = package_of(vec![fun_decl(
            "h",
            &[("x", u8_())],
            u8_(),
            bind(
                "r",
                u8_(),
                raw_of_method(IntType::U8, "x", "x"),
                bind(
                    "k",
                    unknown(),
                    Rhs::Lambda {
                        params: Vec::new(),
                        body: Box::new(returned(var("r"))),
                        function: None,
                    },
                    returned(var("x")),
                ),
            ),
        )]);
        let with_capture = lowered_entry(&program, "h", Abi::Word, false);
        // The same body, whose lambda captures nothing: the method's two unboxings of `x`
        // remain, and the capture's test goes.
        let Decl::Fun(fun) = &program.modules[0].decls[0] else {
            panic!("`h` is a function")
        };
        let mut uncaptured = fun.as_ref().clone();
        if let Expr::Let { body, .. } = &mut uncaptured.body
            && let Expr::Let { value, .. } = body.as_mut()
            && let Bound::Rhs(Rhs::Lambda { body, .. }) = value.as_mut()
        {
            **body = returned(Atom::Int("1".to_owned()));
        }
        let without = package_of(vec![Decl::Fun(Box::new(uncaptured))]);
        let without_capture = lowered_entry(&without, "h", Abi::Word, false);
        assert_eq!(
            opcodes(&with_capture.func, "trapz"),
            opcodes(&without_capture.func, "trapz") + 1,
            "{}",
            with_capture.func
        );
        assert!(with_capture.calls.iter().any(|name| name == "una_rt_push"));
    }

    /// Rule 7 and A-H1 of the plan of #3319: the raw positions are the declared parameters
    /// only. A constrained type parameter's descriptor, typed `Bool`, and a generic parameter
    /// stay words: `pick[T: Ord](x: U8, y: T)` has the raw entry `(I8, I64, I64)`.
    #[test]
    fn a_type_descriptor_is_never_a_raw_position_p2b() {
        let Decl::Fun(mut fun) = fun_decl(
            "pick",
            &[
                ("x", fixed(IntType::U8)),
                ("y", base(Base::Param("T".to_owned()))),
            ],
            base(Base::Param("T".to_owned())),
            returned(var("y")),
        ) else {
            panic!("`pick` is a function")
        };
        fun.type_params = vec!["T".to_owned()];
        fun.constraints = vec![Constraint::Ord];
        let program = package_of(vec![Decl::Fun(fun)]);
        let lowered = lowered_entry(&program, "pick", Abi::Raw, false);
        assert_eq!(
            lowered
                .func
                .signature
                .params
                .iter()
                .map(|p| p.value_type)
                .collect::<Vec<_>>(),
            [types::I8, types::I64, types::I64]
        );
        assert_eq!(lowered.func.signature.returns.len(), 2);
    }

    /// The scaling test of P2b (una CLAUDE.md, Performance): a body of `n` raw calls, each
    /// passing the previous raw result on, lowers in code linear in `n` (ten times the calls,
    /// at most eleven times the instructions), and no word of a raw result is counted, so no
    /// failure path releases one.
    #[test]
    fn raw_calls_lower_linearly_p2b() {
        let u8_ = || fixed(IntType::U8);
        let chain = |n: usize| {
            let mut body = returned(var(&format!("r{n}")));
            for i in (1..=n).rev() {
                body = bind(
                    &format!("r{i}"),
                    u8_(),
                    call_in_m("id8", vec![var(&format!("r{}", i - 1))]),
                    body,
                );
            }
            package_of(vec![
                fun_decl("id8", &[("x", u8_())], u8_(), returned(var("x"))),
                fun_decl("chain", &[("r0", u8_())], u8_(), body),
            ])
        };
        let lower = |n| lowered_entry(&chain(n), "chain", Abi::Raw, false);
        let (small, large) = (lower(100), lower(1000));
        for lowered in [&small, &large] {
            assert!(
                !lowered
                    .calls
                    .iter()
                    .any(|name| name == "una_rt_release" || name == "una_rt_retain"),
                "a raw word is counted: {:?}",
                lowered.calls
            );
        }
        let ratio = size(&large.func) as f64 / size(&small.func) as f64;
        assert!(
            ratio < 11.0,
            "100 calls: {}, 1000 calls: {} instructions",
            size(&small.func),
            size(&large.func)
        );
    }

    // ADR 0107 rules 1, 4 and 6, #3353: raw loop state and raw join values.

    /// The blocks of `func` that stand in a loop, by Cranelift's loop analysis.
    fn loop_blocks(func: &cranelift_codegen::ir::Function) -> BTreeSet<Block> {
        use cranelift_codegen::dominator_tree::DominatorTree;
        use cranelift_codegen::flowgraph::ControlFlowGraph;
        use cranelift_codegen::loop_analysis::LoopAnalysis;

        let cfg = ControlFlowGraph::with_function(func);
        let domtree = DominatorTree::with_function(func, &cfg);
        let mut loops = LoopAnalysis::new();
        loops.compute(func, &cfg, &domtree);
        func.layout
            .blocks()
            .filter(|&block| loops.innermost_loop(block).is_some())
            .collect()
    }

    /// The instructions named `names` in the blocks of `func` that stand in a loop: the work of
    /// each iteration.
    fn in_loops(func: &cranelift_codegen::ir::Function, names: &[&str]) -> usize {
        let looping = loop_blocks(func);
        looping
            .iter()
            .flat_map(|&block| func.layout.block_insts(block))
            .filter(|&inst| {
                let opcode = func.dfg.insts[inst].opcode().to_string();
                names.contains(&opcode.as_str())
            })
            .count()
    }

    /// The instructions that box, unbox or test a word, or test its tag for a retain or a
    /// release, with an immediate or a constant operand: a tag (`ishl`, `bor`), an untag
    /// (`sshr`), a range test's trap (`trapz`, `trapnz`) and a tag test (`band`).
    const BOXING: &[&str] = &[
        "ishl", "ishl_imm", "bor", "bor_imm", "sshr", "sshr_imm", "band", "band_imm", "trapz",
        "trapnz",
    ];

    /// `for x in xs` over `xs: List[Int]` with the state `state`, initialized by `init`, and
    /// the body `body`, whose final state `let (names) = t` binds before `rest`.
    fn list_loop(state: &[(&str, Type)], init: Vec<Atom>, body: Expr, rest: Expr) -> Expr {
        let state: Vec<(Name, Type)> = state
            .iter()
            .map(|(name, ty)| ((*name).to_owned(), ty.clone()))
            .collect();
        let names = state.clone();
        let looped = Expr::Loop {
            source: Box::new(LoopSource::List(var("xs"))),
            var: Box::new(("x".to_owned(), base(Base::Int))),
            init,
            on_stop: None,
            state,
            body: Box::new(body),
            span: span(),
        };
        Expr::Let {
            name: "t".to_owned(),
            ty: unknown(),
            value: Box::new(Bound::Expr(looped)),
            body: Box::new(Expr::LetTuple {
                names,
                value: var("t"),
                body: Box::new(rest),
                span: span(),
            }),
            span: span(),
            written: false,
        }
    }

    /// `int.wrapping_add(by: k)` on `a`: a method that computes raw.
    fn wrapped(int: IntType, a: &str, k: &str) -> Rhs {
        prim_rhs(
            Prim::Fixed(una_core::FixedOp::WrappingAdd, int),
            vec![var(a), Atom::Int(k.to_owned())],
        )
    }

    /// The program of the loop tests of #3353:
    /// - `sums(xs: List[Int]) -> U8`: a `U8` and an `I32` item, each updated by a raw method
    ///   at each iteration, the result the `U8` item;
    /// - `mixed(xs: List[Int]) -> Int`: a `U16` item beside an `Int` item;
    /// - `joined(c: Bool, xs: List[Int]) -> U8`: a `U8` item whose next value is the value
    ///   of an `if` of `U8`.
    fn raw_loops() -> una_core::Program {
        let u8_ = || fixed(IntType::U8);
        let i32_ = || fixed(IntType::I32);
        let u16_ = || fixed(IntType::U16);
        let list = || {
            base(Base::Named {
                module: PRELUDE_MODULE.to_owned(),
                name: "List".to_owned(),
                args: vec![base(Base::Int)],
            })
        };
        let zero = || Atom::Int("0".to_owned());
        package_of(vec![
            fun_decl(
                "sums",
                &[("xs", list())],
                u8_(),
                list_loop(
                    &[("a", u8_()), ("b", i32_())],
                    vec![zero(), zero()],
                    bind(
                        "a1",
                        u8_(),
                        wrapped(IntType::U8, "a", "3"),
                        bind(
                            "b1",
                            i32_(),
                            wrapped(IntType::I32, "b", "7"),
                            state_tuple_tail(vec![var("a1"), var("b1")]),
                        ),
                    ),
                    returned(var("a")),
                ),
            ),
            fun_decl(
                "mixed",
                &[("xs", list())],
                base(Base::Int),
                list_loop(
                    &[("w", u16_()), ("n", base(Base::Int))],
                    vec![zero(), zero()],
                    bind(
                        "w1",
                        u16_(),
                        wrapped(IntType::U16, "w", "1"),
                        bind(
                            "n1",
                            base(Base::Int),
                            prim_rhs(Prim::Add, vec![var("n"), var("x")]),
                            state_tuple_tail(vec![var("w1"), var("n1")]),
                        ),
                    ),
                    returned(var("n")),
                ),
            ),
            fun_decl(
                "joined",
                &[("c", base(Base::Bool)), ("xs", list())],
                u8_(),
                list_loop(
                    &[("a", u8_())],
                    vec![zero()],
                    bind(
                        "a1",
                        u8_(),
                        wrapped(IntType::U8, "a", "1"),
                        Expr::Let {
                            name: "j".to_owned(),
                            ty: u8_(),
                            value: Box::new(Bound::Expr(Expr::If {
                                cond: var("c"),
                                then: Box::new(returned(var("a1"))),
                                otherwise: Box::new(returned(var("a"))),
                            })),
                            body: Box::new(state_tuple_tail(vec![var("j")])),
                            span: span(),
                            written: false,
                        },
                    ),
                    returned(var("a")),
                ),
            ),
        ])
    }

    /// ADR 0107 rule 6, "in its representation of rule 1", and rule 4 (#3353): after the
    /// mid-end, an iteration of a loop whose state items are of raw types neither boxes,
    /// unboxes nor tests an item, and has no retain or release for one: the items are the loop's block
    /// parameters, raw. An `Int` item beside a raw one keeps its word, its tag tests and its
    /// counting; an `if` of `U8` in the body joins its value raw. The instruction counts of
    /// each loop's blocks are pinned: (function, the boxing instructions of [`BOXING`] in the
    /// loop, retains and releases in the loop). The `Int` item of `mixed` keeps the release of
    /// the value it replaces; its new value moves to the next iteration (#3378). The 4 are two
    /// `band`s of the addition's test that both words are tagged and two of that release's test
    /// for a handle. Before #3378 the counts were 6 and 3: a retain and a release of the new
    /// value, whose one test, two `band`s, the mid-end shared between them.
    /// Before #3353 (origin/main 4bfc6348e) they were `("sums", 17, 2)`, `("mixed", 15, 4)` and
    /// `("joined", 11, 3)`.
    #[test]
    fn raw_loop_state_is_neither_boxed_nor_counted_per_iteration_3353() {
        let program = raw_loops();
        let mut counts = Vec::new();
        for name in ["sums", "mixed", "joined"] {
            let lowered = lowered_entry(&program, name, Abi::Raw, true);
            let counted = lowered
                .loop_calls
                .iter()
                .filter(|call| *call == "una_rt_retain" || *call == "una_rt_release")
                .count();
            counts.push((name, in_loops(&lowered.func, BOXING), counted));
        }
        assert_eq!(
            counts,
            [("sums", 0, 0), ("mixed", 4, 1), ("joined", 0, 0)],
            "(function, boxing instructions in the loop, retains and releases in the loop)"
        );
    }

    /// The retains and the releases in the loop of a function that loops over `xs: List[Int]`
    /// with the state items `state`, `Int` words that start at 0, and the body `body`.
    fn counted_in_loop(state: &[&str], body: Expr) -> (usize, usize) {
        let list = base(Base::Named {
            module: PRELUDE_MODULE.to_owned(),
            name: "List".to_owned(),
            args: vec![base(Base::Int)],
        });
        let items: Vec<(&str, Type)> = state.iter().map(|n| (*n, base(Base::Int))).collect();
        let init = state.iter().map(|_| Atom::Int("0".to_owned())).collect();
        let first = state.first().copied().unwrap();
        let program = package_of(vec![fun_decl(
            "loops",
            &[("xs", list)],
            base(Base::Int),
            list_loop(&items, init, body, returned(var(first))),
        )]);
        let lowered = lowered_entry(&program, "loops", Abi::Word, false);
        let calls = |name: &str| {
            lowered
                .loop_calls
                .iter()
                .filter(|call| *call == name)
                .count()
        };
        (calls("una_rt_retain"), calls("una_rt_release"))
    }

    /// ADR 0107 rule 6 (#3378): at the end of a loop's body, an item takes over the reference
    /// the body holds to its word. Only a word with no reference to take over is retained, and
    /// only a word that no item takes over is released.
    #[test]
    fn the_tail_of_a_loop_moves_the_words_the_body_owns_3378() {
        let int = || base(Base::Int);
        let sum = |name: &str, of: &str, rest: Expr| {
            bind(
                name,
                int(),
                prim_rhs(Prim::Add, vec![var(of), var("x")]),
                rest,
            )
        };
        let cases = [
            // A new value moves, and the value it replaces is released.
            (
                "a new value",
                counted_in_loop(&["a"], sum("a1", "a", state_tuple_tail(vec![var("a1")]))),
                (0, 1),
            ),
            // Values that only change places, or stay, touch no count.
            (
                "a swap",
                counted_in_loop(&["a", "b"], state_tuple_tail(vec![var("b"), var("a")])),
                (0, 0),
            ),
            (
                "the same value",
                counted_in_loop(&["a"], state_tuple_tail(vec![var("a")])),
                (0, 0),
            ),
            // Two items share one reference: the first moves, the second is retained.
            (
                "a word in two items",
                counted_in_loop(&["a", "b"], state_tuple_tail(vec![var("b"), var("b")])),
                (1, 1),
            ),
            // The loop's item is borrowed from the list, so there is nothing to move.
            (
                "a borrowed word",
                counted_in_loop(&["a"], state_tuple_tail(vec![var("x")])),
                (1, 1),
            ),
        ];
        for (case, counts, expected) in cases {
            assert_eq!(counts, expected, "{case}: (retains, releases) in the loop");
        }
    }

    /// The loop's block parameters of a raw item are recorded raw, so [`raw_crossing`] holds
    /// them to raw values (#3353): every jump into the loop passes a raw value for the `U8`
    /// and the `I32` item of `sums`, which the unoptimized code shows as the parameters'
    /// absence from every call and return. In `exact` code and a word-only entry the items
    /// stay words, as before.
    #[test]
    fn raw_items_are_raw_only_in_trusted_code_3353() {
        let program = raw_loops();
        let plain = lowered_entry(&program, "sums", Abi::Raw, false);
        let word_only = lowered_entry(&program, "sums", Abi::WordOnly, false);
        let counted = |calls: &[String]| {
            calls
                .iter()
                .filter(|call| *call == "una_rt_retain" || *call == "una_rt_release")
                .count()
        };
        // Raw: no test, no retain or release in the loop, and no call of the runtime's
        // fixed-width methods.
        assert_eq!(
            in_loops(&plain.func, &["trapz", "trapnz"]),
            0,
            "{}",
            plain.func
        );
        assert_eq!(counted(&plain.loop_calls), 0, "{:?}", plain.loop_calls);
        assert!(!plain.loop_calls.iter().any(|call| call == "una_rt_fixed"));
        // Words: each item's new value moves to the next iteration, the value it replaces is
        // released, and its methods are the runtime's.
        assert_eq!(
            counted(&word_only.loop_calls),
            2,
            "{:?}",
            word_only.loop_calls
        );
        assert!(
            word_only
                .loop_calls
                .iter()
                .any(|call| call == "una_rt_fixed")
        );
    }

    /// The scaling test of #3353 (una CLAUDE.md, Performance): a loop of `k` raw state items
    /// lowers in code linear in `k` (ten times the items, at most eleven times the
    /// instructions), with no boxing instruction in the loop at any size: the lowering is O(k)
    /// per loop, and an iteration does O(1) work per raw item, none of it boxing. Before #3353
    /// the loop of 10 items held 90 boxing instructions, 9 per item.
    #[test]
    fn raw_loop_state_lowers_linearly_3353() {
        let u8_ = || fixed(IntType::U8);
        let program = |k: usize| {
            let names: Vec<String> = (0..k).map(|i| format!("s{i}")).collect();
            let state: Vec<(&str, Type)> = names.iter().map(|n| (n.as_str(), u8_())).collect();
            let mut body = state_tuple_tail(names.iter().map(|n| var(&format!("{n}x"))).collect());
            for name in names.iter().rev() {
                body = bind(
                    &format!("{name}x"),
                    u8_(),
                    wrapped(IntType::U8, name, "1"),
                    body,
                );
            }
            let list = base(Base::Named {
                module: PRELUDE_MODULE.to_owned(),
                name: "List".to_owned(),
                args: vec![base(Base::Int)],
            });
            package_of(vec![fun_decl(
                "many",
                &[("xs", list)],
                u8_(),
                list_loop(
                    &state,
                    (0..k).map(|_| Atom::Int("0".to_owned())).collect(),
                    body,
                    returned(var("s0")),
                ),
            )])
        };
        let lower = |k| lowered_entry(&program(k), "many", Abi::Raw, true);
        let (small, large) = (lower(10), lower(100));
        for lowered in [&small, &large] {
            assert_eq!(in_loops(&lowered.func, BOXING), 0, "{}", lowered.func);
        }
        let ratio = size(&large.func) as f64 / size(&small.func) as f64;
        assert!(
            ratio < 11.0,
            "10 items: {}, 100 items: {} instructions",
            size(&small.func),
            size(&large.func)
        );
    }

    /// ADR 0107 rules 1 and 4 (#3353): the value of an `if` or a `when` of a raw type joins
    /// raw. `pick(c, x)` binds `j: U8 = if c then r else 7`, `r` a raw value, then returns
    /// `j.wrapping_add(by: 1)` from its raw entry: after the mid-end nothing is boxed,
    /// unboxed or tested. A `when` joins through the same block ([`Lowerer::join_of`]); the
    /// conformance case `runtime/raw_loop_join` runs both in both engines.
    /// Before #3353, the join was a word, unboxed with its test before the method: 9 boxing
    /// instructions.
    #[test]
    fn a_raw_join_boxes_nothing_3353() {
        let u8_ = || fixed(IntType::U8);
        let joined = |join: Expr| {
            bind(
                "r",
                u8_(),
                raw_of_method(IntType::U8, "x", "x"),
                Expr::Let {
                    name: "j".to_owned(),
                    ty: u8_(),
                    value: Box::new(Bound::Expr(join)),
                    body: Box::new(bind(
                        "y",
                        u8_(),
                        wrapped(IntType::U8, "j", "1"),
                        returned(var("y")),
                    )),
                    span: span(),
                    written: false,
                },
            )
        };
        let program = package_of(vec![fun_decl(
            "pick",
            &[("c", base(Base::Bool)), ("x", u8_())],
            u8_(),
            joined(Expr::If {
                cond: var("c"),
                then: Box::new(returned(var("r"))),
                otherwise: Box::new(returned(Atom::Int("7".to_owned()))),
            }),
        )]);
        let lowered = lowered_entry(&program, "pick", Abi::Raw, true);
        let boxing: usize = BOXING.iter().map(|op| opcodes(&lowered.func, op)).sum();
        assert_eq!(boxing, 0, "{}", lowered.func);
        assert!(lowered.calls.is_empty(), "{:?}", lowered.calls);
    }

    // #3320: raw `I64` and `U64`, whole 64-bit words, and their boxing.

    /// The values of `int`, `I64` or `U64`, at the 62-bit and 64-bit edges: the type's bounds,
    /// the tagged range's (`-2^62`, `2^62 - 1`) and one past each, `2^61` and around 0.
    fn wide_edges(int: IntType) -> Vec<i128> {
        let mut values: Vec<i128> = [
            int.least(),
            int.least() + 1,
            -(1 << 62) - 1,
            -(1 << 62),
            -(1 << 61),
            -2,
            -1,
            0,
            1,
            2,
            (1 << 61) - 1,
            1 << 61,
            (1 << 62) - 1,
            1 << 62,
            (1 << 63) - 1,
            1 << 63,
            int.greatest() - 1,
            int.greatest(),
            0x5555_5555_5555_5555,
        ]
        .into_iter()
        .filter(|v| int.least() <= *v && *v <= int.greatest())
        .collect();
        values.sort_unstable();
        values.dedup();
        values
    }

    /// The 64 bits of `value`, a value of `I64` or `U64`: its raw value.
    fn bits_of(value: i128) -> i64 {
        i64::from_ne_bytes((value as u64).to_ne_bytes())
    }

    /// The integer of the raw value `bits` of `int`, `I64` or `U64`.
    fn value_of(bits: i64, int: IntType) -> i128 {
        if int.signed() {
            i128::from(bits)
        } else {
            i128::from(u64::from_ne_bytes(bits.to_ne_bytes()))
        }
    }

    /// The constants of the `n` values `body` returns for the constant raw values `a` and `b`,
    /// as the mid-end of `una build` folds them: the 64-bit semantics of the instructions
    /// emitted, without running them. `None` for a value not folded to a constant.
    fn pair_folded(
        n: usize,
        a: i64,
        b: i64,
        body: impl FnOnce(&mut FunctionBuilder<'_>, Value, Value) -> Vec<Value>,
    ) -> Vec<Option<i64>> {
        use cranelift_codegen::Context;
        use cranelift_codegen::control::ControlPlane;
        use cranelift_codegen::ir::{Function, InstructionData, Signature, UserFuncName};
        use cranelift_frontend::FunctionBuilderContext;

        let isa = crate::isa().unwrap();
        let mut signature = Signature::new(isa.default_call_conv());
        for _ in 0..n {
            signature.returns.push(AbiParam::new(types::I64));
        }
        let mut func = Function::with_name_signature(UserFuncName::user(0, 0), signature);
        let mut context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut func, &mut context);
            let block = builder.create_block();
            builder.switch_to_block(block);
            builder.seal_block(block);
            let x = builder.ins().iconst(types::I64, a);
            let y = builder.ins().iconst(types::I64, b);
            let values = body(&mut builder, x, y);
            let words: Vec<Value> = values
                .into_iter()
                .map(|value| {
                    if builder.func.dfg.value_type(value) == types::I64 {
                        value
                    } else {
                        builder.ins().uextend(types::I64, value)
                    }
                })
                .collect();
            builder.ins().return_(&words);
            builder.finalize(isa.frontend_config());
        }
        let mut context = Context::for_function(func);
        context
            .optimize(isa.as_ref(), &mut ControlPlane::default())
            .unwrap();
        let func = context.func;
        let entry = func.layout.entry_block().unwrap();
        let last = func.layout.last_inst(entry).unwrap();
        (0..n)
            .map(|index| {
                let returned = func.dfg.inst_args(last)[index];
                let defined = func.dfg.value_def(returned).inst()?;
                match func.dfg.insts[defined] {
                    InstructionData::UnaryImm { imm, .. } => Some(imm.bits()),
                    _ => None,
                }
            })
            .collect()
    }

    /// [`contract`] for `I64` and `U64`, whose products can pass `i128`: the product is reduced
    /// modulo `2^128` to wrap, which keeps it modulo `2^64`, and clamped by its sign (only a
    /// `U64` product passes, and it is positive).
    fn contract_wide(op: una_core::FixedOp, int: IntType, a: i128, b: i128) -> i128 {
        use una_core::FixedOp;
        let modulus = 1_i128 << 64;
        let wrap = |x: i128| {
            let r = x.rem_euclid(modulus);
            if r > int.greatest() { r - modulus } else { r }
        };
        let clamp = |x: i128| x.clamp(int.least(), int.greatest());
        let bits = |x: i128| x.rem_euclid(modulus);
        match op {
            FixedOp::WrappingAdd => wrap(a + b),
            FixedOp::WrappingSub => wrap(a - b),
            FixedOp::WrappingMul => wrap(a.wrapping_mul(b)),
            FixedOp::SaturatingAdd => clamp(a + b),
            FixedOp::SaturatingSub => clamp(a - b),
            FixedOp::SaturatingMul => a.checked_mul(b).map_or(int.greatest(), clamp),
            FixedOp::BitAnd => wrap(bits(a) & bits(b)),
            FixedOp::BitOr => wrap(bits(a) | bits(b)),
            FixedOp::BitXor => wrap(bits(a) ^ bits(b)),
            FixedOp::BitNot => wrap(modulus - 1 - bits(a)),
            FixedOp::ShiftRight => a.div_euclid(1_i128 << b),
            FixedOp::WrappingShiftLeft => wrap(bits(a) << b),
        }
    }

    /// #3320: each method of `spec/18 §5` on `I64` and `U64`, computed on the raw 64-bit word
    /// by [`fixed_raw`], gives the contract's result, bit for bit, at the 62-bit and 64-bit
    /// edges, every pair of operands, and the shift amounts 0, 1, 61, 62 and 63: the saturating
    /// `+` and `-` clamp where the machine operation overflows, a `U64` past `2^63` is read
    /// unsigned, and `shift_right` is arithmetic on `I64` and logical on `U64`.
    #[test]
    fn each_fixed_method_gives_its_contract_on_i64_and_u64_3320() {
        use una_core::FixedOp;
        let mut checked = 0;
        for int in [IntType::I64, IntType::U64] {
            assert!(wide(int) && !raw_type(int));
            let edges = wide_edges(int);
            // `saturating_mul` reads the high half of the product (`smulhi`, `umulhi`), which
            // the mid-end does not fold: the conformance package `raw_wide` runs it at these
            // edges in both engines instead.
            for op in FixedOp::ALL
                .into_iter()
                .filter(|op| *op != FixedOp::SaturatingMul)
            {
                let seconds: Vec<i128> = if op.shift() {
                    vec![0, 1, 61, 62, 63]
                } else if op == FixedOp::BitNot {
                    vec![0]
                } else {
                    edges.clone()
                };
                for &a in &edges {
                    for &b in &seconds {
                        let expected = contract_wide(op, int, a, b);
                        assert!(int.least() <= expected && expected <= int.greatest());
                        let operand = if op.shift() { b as i64 } else { bits_of(b) };
                        let got = pair_folded(1, bits_of(a), operand, |builder, x, y| {
                            vec![fixed_raw(builder, op, int, x, y)]
                        })[0];
                        let got = got.unwrap_or_else(|| {
                            panic!("{op:?} on {int:?} at ({a}, {b}) is not folded")
                        });
                        assert_eq!(
                            value_of(got, int),
                            expected,
                            "{op:?} on {int:?} at ({a}, {b})"
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 2_000, "{checked} cases");
    }

    /// #3320: [`wide_overflow`] gives the result modulo `2^64` of `+` and `-` on `I64` and
    /// `U64`, and its flag is 1 exactly where the exact result leaves the type, at every pair of
    /// the 62-bit and 64-bit edges; `-` from 0 is the negation, whose flag holds for the least
    /// `I64` and every `U64` but 0.
    #[test]
    fn the_wide_overflow_flag_is_exact_on_i64_and_u64_3320() {
        let mut checked = 0;
        for int in [IntType::I64, IntType::U64] {
            let edges = wide_edges(int);
            // The flag of `*` reads the high half of the product, which the mid-end does not
            // fold: the conformance package `raw_wide` and the canaries of `native_faults` run
            // it at these edges in both engines instead.
            for prim in [Prim::Add, Prim::Sub] {
                for &a in &edges {
                    for &b in &edges {
                        let exact = match prim {
                            Prim::Add => Some(a + b),
                            Prim::Sub => Some(a - b),
                            _ => a.checked_mul(b),
                        };
                        let inside = exact.is_some_and(|e| int.least() <= e && e <= int.greatest());
                        let got = pair_folded(2, bits_of(a), bits_of(b), |builder, x, y| {
                            let (r, over) = wide_overflow(builder, prim, int, x, y);
                            vec![r, over]
                        });
                        let (r, over) = (got[0].unwrap(), got[1].unwrap());
                        assert_eq!(over != 0, !inside, "{prim:?} on {int:?} at ({a}, {b})");
                        if let (true, Some(exact)) = (inside, exact) {
                            assert_eq!(value_of(r, int), exact, "{prim:?} on {int:?}");
                        }
                        checked += 1;
                    }
                }
            }
            for &a in &edges {
                let over = pair_folded(2, 0, bits_of(a), |builder, x, y| {
                    let (r, over) = wide_overflow(builder, Prim::Sub, int, x, y);
                    vec![r, over]
                })[1]
                    .unwrap();
                assert_eq!(over != 0, !(int.least() <= -a && -a <= int.greatest()));
            }
        }
        assert!(checked > 800, "{checked} cases");
    }

    /// #3320, `spec/18 §2`: raw `/` and `mod` on `I64` and `U64` are Euclidean at every pair of
    /// the 62-bit and 64-bit edges with a nonzero divisor, a `U64` past `2^63` read unsigned.
    /// The least `I64` divided by -1, which the caller faults on first, folds with no trap, and
    /// its remainder is 0; a zero divisor never traps.
    #[test]
    fn raw_division_is_euclidean_on_i64_and_u64_3320() {
        let mut checked = 0;
        for int in [IntType::I64, IntType::U64] {
            let mut edges = wide_edges(int);
            for extra in [-7, -3, 3, 7] {
                if int.least() <= extra && !edges.contains(&extra) {
                    edges.push(extra);
                }
            }
            for &a in &edges {
                for &b in &edges {
                    let got: Vec<Option<i64>> = [Prim::Div, Prim::Mod]
                        .into_iter()
                        .map(|prim| {
                            pair_folded(1, bits_of(a), bits_of(b), |builder, x, y| {
                                vec![raw_divide(builder, prim, int, x, y)]
                            })[0]
                        })
                        .collect();
                    if b == 0 {
                        continue;
                    }
                    let (q, r) = (a.div_euclid(b), a.rem_euclid(b));
                    assert_eq!(value_of(got[1].unwrap(), int), r, "mod {int:?} ({a}, {b})");
                    if int.least() <= q && q <= int.greatest() {
                        assert_eq!(value_of(got[0].unwrap(), int), q, "div {int:?} ({a}, {b})");
                    }
                    checked += 1;
                }
            }
        }
        assert!(checked > 500, "{checked} cases");
    }

    #[test]
    fn a_raw_literal_is_its_64_bits_inside_the_type_only_3320() {
        assert_eq!(raw_literal("18446744073709551615", IntType::U64), Some(-1));
        assert_eq!(
            raw_literal("9223372036854775808", IntType::U64),
            Some(i64::MIN)
        );
        assert_eq!(raw_literal("18446744073709551616", IntType::U64), None);
        assert_eq!(raw_literal("-1", IntType::U64), None);
        assert_eq!(
            raw_literal("-9223372036854775808", IntType::I64),
            Some(i64::MIN)
        );
        assert_eq!(raw_literal("9223372036854775808", IntType::I64), None);
        assert_eq!(raw_literal("-129", IntType::I8), None);
        assert_eq!(raw_literal("127", IntType::I8), Some(127));
        // Every fixed-width type is raw in a body and at a direct call, in its own width.
        for int in IntType::ALL {
            assert_eq!(raw_int(&fixed(int)), Some(int));
            let raw = raw_ty(&fixed(int)).unwrap();
            assert_eq!(raw, RawTy::Int(int));
            assert_eq!(raw.machine().bits(), int.bits(), "{int:?}");
            assert_eq!(raw.is_64_bits(), !raw_type(int), "{int:?}");
        }
    }

    /// [`raw_crossing`] at the `I64` and `U64` positions of calls and returns (#3320), which
    /// the verifier of the code cannot tell from words: a raw value stands at the positions
    /// recorded for a call, and at the result of a raw entry, and a word everywhere else.
    #[test]
    fn a_raw_64_bit_argument_or_result_is_checked_by_its_position_3320() {
        use cranelift_codegen::ir::{Function, Signature, UserFuncName};
        use cranelift_frontend::FunctionBuilderContext;

        // A call of `(raw, word)` when `recorded`, whose arguments are raw as `args` says, then
        // a return of `[tag, result, payload]`, whose values are raw as `results` says.
        let crossing = |recorded: bool, args: [bool; 2], raw_result: bool, results: [bool; 3]| {
            let isa = crate::isa().unwrap();
            let mut signature = Signature::new(cranelift_codegen::isa::CallConv::Tail);
            signature.returns = vec![AbiParam::new(types::I64); 3];
            let mut func = Function::with_name_signature(UserFuncName::user(0, 0), signature);
            let mut context = FunctionBuilderContext::new();
            let mut raw = EntitySet::new();
            let mut raw_calls = BTreeMap::new();
            {
                let mut builder = FunctionBuilder::new(&mut func, &mut context);
                let entry = builder.create_block();
                builder.switch_to_block(entry);
                let mut value = |builder: &mut FunctionBuilder<'_>, is_raw: bool| {
                    let value = builder.ins().iconst(types::I64, 3);
                    if is_raw {
                        raw.insert(value);
                    }
                    value
                };
                let mut callee = Signature::new(isa.default_call_conv());
                callee.params = vec![AbiParam::new(types::I64); 2];
                let callee = builder.import_signature(callee);
                let address = builder.ins().iconst(types::I64, 0);
                let passed = args.map(|is_raw| value(&mut builder, is_raw));
                let call = builder.ins().call_indirect(callee, address, &passed);
                if recorded {
                    // The address of an indirect call is its first value.
                    raw_calls.insert(call, BTreeSet::from([1]));
                }
                let returned = results.map(|is_raw| value(&mut builder, is_raw));
                builder.ins().return_(&returned);
                builder.seal_all_blocks();
                builder.finalize(isa.frontend_config());
            }
            let (params, boxings) = (EntitySet::new(), BTreeSet::new());
            raw_crossing(&func, &raw, &params, &boxings, &raw_calls, raw_result)
                .map(|(inst, _)| func.dfg.insts[inst].opcode().to_string())
        };
        let (words, result) = ([false; 3], [false, true, false]);
        let call = Some("call_indirect".to_owned());
        let back = Some("return".to_owned());
        assert_eq!(crossing(true, [true, false], true, result), None);
        assert_eq!(crossing(false, [false, false], false, words), None);
        // A word at a raw position, a raw value at a word position, and at no raw call.
        assert_eq!(crossing(true, [false, false], true, result), call);
        assert_eq!(crossing(true, [true, true], true, result), call);
        assert_eq!(crossing(false, [true, false], true, result), call);
        // A word as a raw result, a raw value as a word result, as a tag and as a payload.
        assert_eq!(crossing(true, [true, false], true, words), back);
        assert_eq!(crossing(true, [true, false], false, result), back);
        assert_eq!(
            crossing(true, [true, false], true, [true, true, false]),
            back
        );
        assert_eq!(
            crossing(true, [true, false], true, [false, true, true]),
            back
        );
    }

    /// [`list_loop`] of one state item, whose final value is bound to `last`: elaboration gives
    /// each binder its own name, and [`wordless_binders`] reads a name as one binder.
    fn final_loop(state: &[(&str, Type)], init: Vec<Atom>, body: Expr, rest: Expr) -> Expr {
        let mut looped = list_loop(state, init, body, rest);
        if let Expr::Let {
            name: tuple, body, ..
        } = &mut looped
            && let Expr::LetTuple { names, value, .. } = body.as_mut()
            && let [(name, _)] = names.as_mut_slice()
        {
            *tuple = "finals".to_owned();
            *value = var("finals");
            *name = "last".to_owned();
        }
        looped
    }

    /// The program of the tests of raw `I64` and `U64` crossings (#3320), on `U64`:
    /// - `mix(h, k)`: a method of its parameters;
    /// - `twice(x)`: two calls of `mix`, one with a literal past the tagged range;
    /// - `hash(xs: List[Int])`: a loop whose state `h` goes through `mix`;
    /// - `choose(c: Bool, xs: List[Int])`: a loop whose next state is the value of an `if`;
    /// - `kept(x) -> List[U64]`: `x` in a list, a word use, and in a method.
    fn wide_calls() -> una_core::Program {
        let u64_ = || fixed(IntType::U64);
        let list = |item: Type| {
            base(Base::Named {
                module: PRELUDE_MODULE.to_owned(),
                name: "List".to_owned(),
                args: vec![item],
            })
        };
        let big = || Atom::Int("14695981039346656037".to_owned());
        package_of(vec![
            fun_decl(
                "mix",
                &[("h", u64_()), ("k", u64_())],
                u64_(),
                bind(
                    "r",
                    u64_(),
                    prim_rhs(
                        Prim::Fixed(una_core::FixedOp::WrappingMul, IntType::U64),
                        vec![var("h"), var("k")],
                    ),
                    returned(var("r")),
                ),
            ),
            fun_decl(
                "twice",
                &[("x", u64_())],
                u64_(),
                bind(
                    "y",
                    u64_(),
                    call_in_m("mix", vec![var("x"), big()]),
                    bind(
                        "z",
                        u64_(),
                        call_in_m("mix", vec![var("y"), var("x")]),
                        returned(var("z")),
                    ),
                ),
            ),
            fun_decl(
                "hash",
                &[("xs", list(base(Base::Int)))],
                u64_(),
                bind(
                    "first",
                    u64_(),
                    Rhs::Atom(big()),
                    final_loop(
                        &[("h", u64_())],
                        vec![var("first")],
                        bind(
                            "h1",
                            u64_(),
                            call_in_m("mix", vec![var("h"), big()]),
                            state_tuple_tail(vec![var("h1")]),
                        ),
                        returned(var("last")),
                    ),
                ),
            ),
            fun_decl(
                "choose",
                &[("c", base(Base::Bool)), ("xs", list(base(Base::Int)))],
                u64_(),
                final_loop(
                    &[("h", u64_())],
                    vec![big()],
                    bind(
                        "h1",
                        u64_(),
                        wrapped(IntType::U64, "h", "1"),
                        Expr::Let {
                            name: "j".to_owned(),
                            ty: u64_(),
                            value: Box::new(Bound::Expr(Expr::If {
                                cond: var("c"),
                                then: Box::new(returned(var("h1"))),
                                otherwise: Box::new(returned(var("h"))),
                            })),
                            body: Box::new(state_tuple_tail(vec![var("j")])),
                            span: span(),
                            written: false,
                        },
                    ),
                    returned(var("last")),
                ),
            ),
            fun_decl(
                "kept",
                &[("x", u64_())],
                list(u64_()),
                bind(
                    "y",
                    u64_(),
                    wrapped(IntType::U64, "x", "1"),
                    bind(
                        "l",
                        list(u64_()),
                        Rhs::List(vec![var("x"), var("y")]),
                        returned(var("l")),
                    ),
                ),
            ),
        ])
    }

    /// ADR 0102, amendment of 2026-12-25, item 3: in the optimized code of a call, every path to
    /// `una_rt_enter` reads the stack pointer once, and passes the value it tested, when it got as
    /// far as the test of the stack.
    #[test]
    fn a_call_passes_the_runtime_the_stack_position_it_tested_3520() {
        use cranelift_codegen::dominator_tree::DominatorTree;
        use cranelift_codegen::flowgraph::ControlFlowGraph;
        use cranelift_codegen::ir::{BlockArg, InstructionData, Opcode};

        let program = raw_calls();
        for abi in [Abi::Raw, Abi::Word] {
            let func = lowered_entry(&program, "twice", abi, true).func;
            let cfg = ControlFlowGraph::with_function(&func);
            let domtree = DominatorTree::with_function(&func, &cfg);
            let insts: Vec<_> = func
                .layout
                .blocks()
                .flat_map(|block| {
                    func.layout
                        .block_insts(block)
                        .map(move |inst| (block, inst))
                })
                .collect();
            let reads: Vec<_> = insts
                .iter()
                .filter(|&&(_, inst)| func.dfg.insts[inst].opcode() == Opcode::GetStackPointer)
                .map(|&(block, inst)| (block, func.dfg.first_result(inst)))
                .collect();
            let (cold, hot): (Vec<_>, Vec<_>) = reads
                .into_iter()
                .partition(|&(block, _)| func.layout.is_cold(block));
            let (&[(unread, late)], &[(testing, tested)]) = (&cold[..], &hot[..]) else {
                panic!("{abi:?}: not one read on each side:\n{func}");
            };
            // No path that has read the position reaches the cold read.
            assert!(
                cfg.pred_iter(unread)
                    .all(|from| !domtree.block_dominates(testing, from.block)),
                "{abi:?}: a path reads twice:\n{func}"
            );
            // The one call with two arguments in a cold block is `una_rt_enter`'s.
            let (ask, passed) = insts
                .iter()
                .find_map(|&(block, inst)| match func.dfg.insts[inst] {
                    InstructionData::Call { .. } if func.layout.is_cold(block) => {
                        let &[_, position] = func.dfg.inst_args(inst) else {
                            return None;
                        };
                        Some((block, func.dfg.resolve_aliases(position)))
                    }
                    _ => None,
                })
                .unwrap();
            assert_eq!(func.dfg.block_params(ask), [passed], "{abi:?}:\n{func}");
            let mut from_tests = 0;
            for &(block, inst) in &insts {
                let calls = func.dfg.insts[inst]
                    .branch_destination(&func.dfg.jump_tables, &func.dfg.exception_tables);
                for call in calls {
                    if call.block(&func.dfg.value_lists) != ask {
                        continue;
                    }
                    let expected = if block == unread { late } else { tested };
                    from_tests += usize::from(block != unread);
                    let given: Vec<_> = call.args(&func.dfg.value_lists).collect();
                    assert_eq!(given, [BlockArg::Value(expected)], "{abi:?}:\n{func}");
                }
            }
            // The position against the base, the stack, the memory and the cancellation.
            assert_eq!(from_tests, 4, "{abi:?}:\n{func}");
        }
    }

    /// ADR 0102, amendment of 2026-12-25, items 6 and 10: in the optimized code of a loop, both
    /// shared words of its check point are loaded atomically inside the loop, once each, and no
    /// load through an address that the record holds runs before the test of `open` has passed.
    /// The record's address is read once, outside the loop.
    #[test]
    fn a_loop_loads_both_shared_words_in_it_only_behind_the_test_of_open_3520() {
        use cranelift_codegen::dominator_tree::DominatorTree;
        use cranelift_codegen::flowgraph::ControlFlowGraph;
        use cranelift_codegen::ir::{Inst, InstructionData, Opcode, Value};
        use una_core::check_point as at;

        let u64_ = || fixed(IntType::U64);
        let ints = base(Base::Named {
            module: PRELUDE_MODULE.to_owned(),
            name: "List".to_owned(),
            args: vec![base(Base::Int)],
        });
        let program = package_of(vec![fun_decl(
            "looped",
            &[("x", u64_()), ("xs", ints)],
            u64_(),
            final_loop(
                &[("h", u64_())],
                vec![var("x")],
                bind(
                    "h1",
                    u64_(),
                    wrapped(IntType::U64, "h", "1"),
                    state_tuple_tail(vec![var("h1")]),
                ),
                returned(var("last")),
            ),
        )]);
        let lowered = lowered(&program, "looped", false, true);
        let named = |calls: &[String], name: &str| calls.iter().filter(|c| *c == name).count();
        assert_eq!(named(&lowered.calls, at::RECORD), 1, "{:?}", lowered.calls);
        assert_eq!(named(&lowered.loop_calls, at::RECORD), 0);

        let func = &lowered.func;
        let cfg = ControlFlowGraph::with_function(func);
        let domtree = DominatorTree::with_function(func, &cfg);
        let loops = loop_blocks(func);
        // The load that makes `value`, if one does: its instruction, its base and its offset.
        let load_of = |value: Value| -> Option<(Inst, Value, i32)> {
            let inst = func.dfg.value_def(func.dfg.resolve_aliases(value)).inst()?;
            match func.dfg.insts[inst] {
                InstructionData::Load {
                    opcode: Opcode::Load,
                    arg,
                    offset,
                    ..
                } => Some((inst, func.dfg.resolve_aliases(arg), offset.into())),
                _ => None,
            }
        };
        let insts: Vec<_> = func
            .layout
            .blocks()
            .flat_map(|block| {
                func.layout
                    .block_insts(block)
                    .map(move |inst| (block, inst))
            })
            .collect();
        // The blocks that a test of `open` leads to when it passes.
        let opened: Vec<_> = insts
            .iter()
            .filter_map(|&(_, inst)| {
                let InstructionData::Brif { arg, blocks, .. } = func.dfg.insts[inst] else {
                    return None;
                };
                let (_, _, offset) = load_of(arg)?;
                (offset == at::OPEN).then(|| blocks[0].block(&func.dfg.value_lists))
            })
            .collect();
        assert_eq!(opened.len(), 1, "{func}");
        let (mut shared, mut addressed) = (Vec::new(), 0);
        for &(block, inst) in &insts {
            let opcode = func.dfg.insts[inst].opcode();
            if !opcode.can_load() || opcode.is_call() {
                continue;
            }
            let Some((_, _, field)) = func.dfg.inst_args(inst).first().and_then(|&a| load_of(a))
            else {
                continue;
            };
            addressed += 1;
            assert!(
                opened
                    .iter()
                    .any(|&open| domtree.block_dominates(open, block)),
                "{inst} is not behind the test of `open`: {func}"
            );
            assert_eq!(opcode, Opcode::AtomicLoad, "{func}");
            assert!(loops.contains(&block), "{inst} left the loop: {func}");
            shared.push(field);
        }
        shared.sort_unstable();
        assert_eq!(addressed, 2, "{func}");
        assert_eq!(shared, [at::ATTENTION, at::CHARGED], "{func}");
    }

    /// Each of the eight built-in loops reads the code of its function once, outside the loop
    /// (#3561), and calls it in the loop: `map`, `filter`, `first_where` and `fold` of a list,
    /// and `map`, `zip_map`, `update` and `fold` of a dense value.
    #[test]
    fn a_built_in_loop_reads_the_code_of_its_function_outside_the_loop_3561() {
        for (name, operands) in [
            ("map", vec!["xs", "f"]),
            ("filter", vec!["xs", "f"]),
            ("first_where", vec!["xs", "f"]),
            ("fold", vec!["xs", "v", "f"]),
            ("dense_array_map", vec!["xs", "f"]),
            ("dense_array_zip_map", vec!["xs", "v", "f"]),
            ("dense_array_update", vec!["xs", "f"]),
            ("dense_array_fold", vec!["xs", "v", "f"]),
        ] {
            let call = Rhs::Call {
                function: Path {
                    module: PRELUDE_MODULE.to_owned(),
                    name: name.to_owned(),
                },
                type_args: Vec::new(),
                args: operands.into_iter().map(var).collect(),
                arg_spans: Vec::new(),
                span: span(),
            };
            let program = package_of(vec![fun_decl(
                "looped",
                &[("xs", unknown()), ("v", unknown()), ("f", unknown())],
                unknown(),
                bind("r", unknown(), call, returned(var("r"))),
            )]);
            let lowered = lowered(&program, "looped", false, false);
            let reads = |calls: &[String]| {
                let code = |call: &&String| *call == "una_rt_closure_code";
                calls.iter().filter(code).count()
            };
            assert_eq!(reads(&lowered.calls), 1, "{name}: {:?}", lowered.calls);
            assert_eq!(
                reads(&lowered.loop_calls),
                0,
                "{name}: {:?}",
                lowered.loop_calls
            );
            assert!(
                lowered.loop_calls.iter().any(|call| call == "una_rt_enter"),
                "{name}: {:?}",
                lowered.loop_calls
            );
        }
    }

    /// ADR 0107 rules 1, 4, 6 and 7 (#3336): an `F64` crosses a direct call, a return, a loop's
    /// state and a join in a float register, with no word between. `damp(x, k) -> F64` is `x *
    /// k`; `settle(c, xs, x0)` takes its state through `damp`, then through an `if` whose other
    /// value is -0.0, and returns it. In the word entry of `settle`, whose caller reads a word,
    /// the one boxing stands after the loop. An `F64` that a word use reads too is boxed once,
    /// at the entry, and released by the body that boxed it.
    #[test]
    fn a_raw_f64_crosses_calls_loops_and_joins_with_no_word_3336() {
        let f64_ = || base(Base::F64);
        let float = |op, args| prim_rhs(Prim::Float(op), args);
        let list = |item: Type| {
            base(Base::Named {
                module: PRELUDE_MODULE.to_owned(),
                name: "List".to_owned(),
                args: vec![item],
            })
        };
        let literal = |x: f64| Atom::F64(x.to_bits());
        let program = package_of(vec![
            fun_decl(
                "damp",
                &[("x", f64_()), ("k", f64_())],
                f64_(),
                bind(
                    "r",
                    f64_(),
                    float(una_core::FloatOp::Mul, vec![var("x"), var("k")]),
                    returned(var("r")),
                ),
            ),
            fun_decl(
                "settle",
                &[
                    ("c", base(Base::Bool)),
                    ("xs", list(base(Base::Int))),
                    ("x0", f64_()),
                ],
                f64_(),
                final_loop(
                    &[("v", f64_())],
                    vec![literal(1.5)],
                    bind(
                        "d",
                        f64_(),
                        call_in_m("damp", vec![var("v"), literal(0.5)]),
                        Expr::Let {
                            name: "j".to_owned(),
                            ty: f64_(),
                            value: Box::new(Bound::Expr(Expr::If {
                                cond: var("c"),
                                then: Box::new(returned(var("d"))),
                                otherwise: Box::new(returned(literal(-0.0))),
                            })),
                            body: Box::new(state_tuple_tail(vec![var("j")])),
                            span: span(),
                            written: false,
                        },
                    ),
                    returned(var("last")),
                ),
            ),
            fun_decl(
                "kept",
                &[("x", f64_())],
                f64_(),
                bind(
                    "l",
                    list(f64_()),
                    Rhs::List(vec![var("x"), var("x")]),
                    bind(
                        "y",
                        f64_(),
                        float(una_core::FloatOp::Mul, vec![var("x"), literal(2.0)]),
                        returned(var("y")),
                    ),
                ),
            ),
        ]);
        let words = [
            "una_rt_box_f64",
            "una_rt_f64_bits",
            "una_rt_f64_literal",
            "una_rt_f64_op",
        ];
        let worked = |calls: &[String]| {
            calls
                .iter()
                .filter(|call| words.contains(&call.as_str()))
                .cloned()
                .collect::<Vec<_>>()
        };
        for (name, floats) in [("damp", 2), ("settle", 1)] {
            let lowered = lowered_entry(&program, name, Abi::Raw, false);
            assert!(worked(&lowered.calls).is_empty(), "{:?}", lowered.calls);
            let sig = &lowered.func.signature;
            let returns: Vec<_> = sig.returns.iter().map(|slot| slot.value_type).collect();
            assert_eq!(returns, [types::I64, types::F64, types::I64], "{name}");
            let params = sig.params.iter();
            let raw = params.filter(|slot| slot.value_type == types::F64).count();
            assert_eq!(raw, floats, "{name}");
        }
        let word = lowered_entry(&program, "settle", Abi::Word, false);
        assert_eq!(worked(&word.calls), ["una_rt_box_f64"]);
        assert!(worked(&word.loop_calls).is_empty(), "{:?}", word.loop_calls);
        let kept = lowered_entry(&program, "kept", Abi::Raw, false);
        let calls = |name: &str| kept.calls.iter().filter(|call| *call == name).count();
        assert_eq!(calls("una_rt_box_f64"), 1, "{:?}", kept.calls);
        assert_eq!(calls("una_rt_f64_bits"), 0, "{:?}", kept.calls);
        assert!(calls("una_rt_release") >= 2, "{:?}", kept.calls);
    }

    /// ADR 0107 rules 1, 4, 6 and 7 (#3320): a `U64` crosses a direct call, a return, a loop's
    /// state and a join in an `I64` register, with no word between: no boxing, no unboxing, no
    /// literal object, no retain and no release. In the word entry of the same loop, whose
    /// caller reads a word, the one boxing stands after the loop.
    #[test]
    fn a_raw_64_bit_value_crosses_calls_loops_and_joins_with_no_word_3320() {
        let program = wide_calls();
        let words = [
            "una_rt_box_u64",
            "una_rt_int_bits",
            "una_rt_int_fits",
            "una_rt_int_literal",
            "una_rt_release",
            "una_rt_retain",
        ];
        for name in ["mix", "twice", "hash", "choose"] {
            let lowered = lowered_entry(&program, name, Abi::Raw, false);
            assert!(
                !lowered
                    .calls
                    .iter()
                    .any(|call| words.contains(&call.as_str())),
                "{name}: {:?}",
                lowered.calls
            );
            let returns: Vec<_> = lowered
                .func
                .signature
                .returns
                .iter()
                .map(|slot| slot.value_type)
                .collect();
            assert_eq!(returns, [types::I64; 3], "{name}: [tag, result, payload]");
        }
        for name in ["hash", "choose"] {
            let lowered = lowered_entry(&program, name, Abi::Word, false);
            let boxes = |calls: &[String]| {
                calls
                    .iter()
                    .filter(|call| words.contains(&call.as_str()))
                    .cloned()
                    .collect::<Vec<_>>()
            };
            assert_eq!(boxes(&lowered.calls), ["una_rt_box_u64"], "{name}");
            assert!(boxes(&lowered.loop_calls).is_empty(), "{name}");
        }
    }

    /// A raw `U64` parameter that a word use reads too (#3320) is boxed once, at the entry, and
    /// the body, which made that word, releases it on its way out; a result is boxed once.
    #[test]
    fn a_raw_64_bit_parameter_with_a_word_use_is_boxed_once_and_owned_3320() {
        let lowered = lowered_entry(&wide_calls(), "kept", Abi::Raw, false);
        let calls = |name: &str| lowered.calls.iter().filter(|call| *call == name).count();
        assert_eq!(calls("una_rt_box_u64"), 2, "{:?}", lowered.calls);
        assert_eq!(calls("una_rt_int_bits"), 0, "{:?}", lowered.calls);
        assert!(calls("una_rt_release") >= 2, "{:?}", lowered.calls);
    }

    /// The scaling test of #3320 (una CLAUDE.md, Performance): a parameter that flows through
    /// `n` aliases into a list, a word use. Each alias leaves the set of [`wordless_binders`]
    /// in turn, once, so the analysis and the code are linear in `n`.
    #[test]
    fn aliases_of_a_raw_64_bit_value_lower_linearly_3320() {
        let u64_ = || fixed(IntType::U64);
        let chain = |n: usize| {
            let mut body = bind(
                "l",
                unknown(),
                Rhs::List(vec![var(&format!("r{n}"))]),
                returned(Atom::Int("1".to_owned())),
            );
            for i in (1..=n).rev() {
                let alias = Rhs::Atom(var(&format!("r{}", i - 1)));
                body = bind(&format!("r{i}"), u64_(), alias, body);
            }
            package_of(vec![fun_decl(
                "chain",
                &[("r0", u64_())],
                base(Base::Int),
                body,
            )])
        };
        let lower = |n| {
            let program = chain(n);
            WORK.with(|work| work.set(0));
            let lowered = lowered_entry(&program, "chain", Abi::Raw, false);
            (WORK.with(std::cell::Cell::get), size(&lowered.func))
        };
        let (small, large) = (lower(100), lower(1000));
        assert!(small.0 >= 100, "{small:?}");
        assert!(large.0 <= 10 * small.0 + 10, "{small:?} {large:?}");
        assert!(large.1 < 11 * small.1, "{small:?} {large:?}");
    }

    /// The functions of the `I64` and `U64` shape tests (#3320): a raw value `r` made by a
    /// method, then `+` with a parameter, a method, `/`, a comparison and a conversion to `Int`.
    fn wide_shapes() -> una_core::Program {
        let mut decls = Vec::new();
        for (int, tag) in [(IntType::I64, "i64"), (IntType::U64, "u64")] {
            let raw = |rest| bind("r", fixed(int), raw_of_method(int, "a", "b"), rest);
            for (op, rhs, ty) in [
                (
                    "add",
                    prim_rhs(Prim::Add, vec![var("r"), var("b")]),
                    fixed(int),
                ),
                (
                    "method",
                    prim_rhs(
                        Prim::Fixed(una_core::FixedOp::WrappingMul, int),
                        vec![var("r"), var("b")],
                    ),
                    fixed(int),
                ),
                (
                    "div",
                    prim_rhs(Prim::Div, vec![var("r"), var("b")]),
                    fixed(int),
                ),
                (
                    "lt",
                    prim_rhs(Prim::Lt, vec![var("r"), var("b")]),
                    base(Base::Bool),
                ),
                (
                    "to_int",
                    prim_rhs(Prim::Convert(None), vec![var("r")]),
                    base(Base::Int),
                ),
            ] {
                decls.push(fun_decl(
                    &format!("{op}_{tag}"),
                    &[("a", fixed(int)), ("b", fixed(int))],
                    ty.clone(),
                    raw(bind("y", ty, rhs, returned(var("y")))),
                ));
            }
        }
        package_of(decls)
    }

    /// ADR 0107 rule 1 ("no runtime call, no arbitrary-precision integer", :56) and #3320:
    /// `+`, a method, `/`, a comparison and a conversion of a raw `I64` or `U64` call no
    /// arithmetic of the runtime. The calls left are on cold paths: the U8001 fault of a test,
    /// the boxing of a result past the tagged range, and the unboxing of a promoted operand. The
    /// word-only entry of the same function keeps the word path, with `una_rt_fixed` for the
    /// method.
    #[test]
    fn raw_wide_operations_call_no_runtime_arithmetic_3320() {
        let program = wide_shapes();
        let cold = [
            "una_rt_box_i64",
            "una_rt_box_u64",
            "una_rt_fault",
            "una_rt_int_bits",
            "una_rt_int_fits",
            "una_rt_release",
        ];
        for tag in ["i64", "u64"] {
            for op in ["add", "method", "div", "lt", "to_int"] {
                let name = format!("{op}_{tag}");
                let plain = lowered(&program, &name, false, true);
                assert!(
                    plain.calls.iter().all(|call| cold.contains(&call.as_str())),
                    "{name}: {:?}",
                    plain.calls
                );
                assert!(
                    plain.calls.iter().any(|call| call == "una_rt_int_bits"),
                    "{name} unboxes its promoted parameters: {:?}",
                    plain.calls
                );
            }
            let word = lowered(&program, &format!("method_{tag}"), true, true);
            assert!(
                word.calls.iter().any(|call| call == "una_rt_fixed"),
                "{:?}",
                word.calls
            );
        }
    }

    /// A function of two `F64` parameters, `a` and `b`, words: `t = a * b`, `u = t + b`,
    /// `n = -u`, `c = n < a`, and `n` or `c` returned (#3336).
    fn float_shapes() -> una_core::Program {
        let f64_ty = || base(Base::F64);
        let float = |op, args| prim_rhs(Prim::Float(op), args);
        let body = |last: &str| {
            bind(
                "t",
                f64_ty(),
                float(una_core::FloatOp::Mul, vec![var("a"), var("b")]),
                bind(
                    "u",
                    f64_ty(),
                    float(una_core::FloatOp::Add, vec![var("t"), var("b")]),
                    bind(
                        "n",
                        f64_ty(),
                        float(una_core::FloatOp::Neg, vec![var("u")]),
                        bind(
                            "c",
                            base(Base::Bool),
                            float(una_core::FloatOp::Lt, vec![var("n"), var("a")]),
                            returned(var(last)),
                        ),
                    ),
                ),
            )
        };
        let params = [("a", f64_ty()), ("b", f64_ty())];
        package_of(vec![
            fun_decl("chain_f64", &params, f64_ty(), body("n")),
            fun_decl("compare_f64", &params, base(Base::Bool), body("c")),
        ])
    }

    /// ADR 0107 rules 1 and 4 and its note of 2026-10-16 (#3336): `*`, `+`, unary `-` and `<`
    /// of `F64` in trusted code call no `una_rt_f64_op`. The two values that only raw
    /// operations read (`t`, `u`) are never boxed, so the one boxing is of `n`, which is
    /// returned, and none when only the comparison's flag is returned; the word operands are
    /// unboxed by `una_rt_f64_bits`. The word-only entry keeps the runtime's path.
    #[test]
    fn raw_f64_operations_call_no_runtime_routine_and_box_only_word_reads_3336() {
        let program = float_shapes();
        for (name, boxings) in [("chain_f64", 1), ("compare_f64", 0)] {
            let plain = lowered(&program, name, false, true);
            assert!(
                plain.calls.iter().all(|call| [
                    "una_rt_f64_bits",
                    "una_rt_box_f64",
                    "una_rt_release"
                ]
                .contains(&call.as_str())),
                "{name}: {:?}",
                plain.calls
            );
            assert_eq!(
                plain
                    .calls
                    .iter()
                    .filter(|call| *call == "una_rt_box_f64")
                    .count(),
                boxings,
                "{name}: {:?}",
                plain.calls
            );
            let word = lowered(&program, name, true, true);
            assert_eq!(
                word.calls
                    .iter()
                    .filter(|call| *call == "una_rt_f64_op")
                    .count(),
                4,
                "{name}: {:?}",
                word.calls
            );
        }
    }
}
