//! Native code generation (`spec/16`, ADR 0055): Core IR of a checked and verified package to an
//! object file for the host target, through Cranelift. `una build` links the object with the
//! runtime library `una-rt` through the system `cc`.
//!
//! The backend is delivered in slices (#26). It compiles `main` of the entry module and every
//! function it reaches, when they use what the backend compiles so far:
//! - integers (tagged words, promoted to arbitrary precision by the runtime, NB-3), `Bool`,
//!   `Unit`, and `Text` literals, interpolation and comparison;
//! - fixed-width integers of edition 0.2, as integer words whose overflow is proven absent, and
//!   their wrapping, saturating and bit methods (`spec/18`);
//! - machine widths (NB-3, FW-1): where the operands and the result of `+`, `-`, `*` or a
//!   comparison are proven to fit a tagged word, the code is a plain machine instruction with no
//!   check (`range`);
//! - arithmetic with Euclidean division, comparisons, `not`, `if`, and the `when` over
//!   literals and ranges that Core writes as `if`;
//! - calls of the package's functions and predicates, recursion included, with the call depth
//!   of `spec/11 §7`;
//! - records and variants, `when` over them, `List`, `Option` and `Result`, and the functions of
//!   the prelude;
//! - generic functions, compiled once, since every value is a word;
//! - lambdas and closures, and declared functions used as values;
//! - failures, handling clauses, `attempt`, `checked` and policies: every compiled body returns
//!   its value and whether it failed, and nothing unwinds (`spec/16 §4` rule 3); a failure of
//!   `main` is U6001, which the runtime shows from the types `una build` describes;
//! - capabilities, passed to each function after its parameters (`spec/16 §4` rule 4): host
//!   instances, which the runtime serves with the interpreter's grants and path rules, and
//!   handler instances, which `with` installs and whose operations are compiled code;
//! - traces: every operation records its event through the runtime, with its arguments, result
//!   and failure rendered and redacted as the interpreter does;
//! - edition 0.2's memory model: tuples, `let (x, ...)`, and `for` loops, whose iterations
//!   check the memory budget (ADR 0061); and effectful and failing functions in the prelude's
//!   higher-order functions, whose failure stops the loop (ADR 0062);
//! - dense values of edition 0.4 (`spec/29 §17`, ADR 0120): counted handles to the runtime's
//!   headers, every function of the prelude through its entry point with the call's site, the
//!   `edit` methods in place at their receiver's last use, and `map`, `zip_map`, `update` and
//!   `fold` as loops through the uniform word.
//!
//! Examples run in the interpreter only, as `una test` does (#115).
//!
//! Heap values are reference counted (NB-2): `lower` describes which words the code owns and
//! when it releases them. A debug build of the runtime reports a value the code leaks or uses
//! after releasing it, which the differential test turns into a failure.
//!
//! Anything else is [`CodegenError::Unsupported`], with the construct named, so that `una build`
//! reports what the native backend cannot compile yet instead of building something else.
//!
//! Values are machine words, as the runtime describes them (`una-rt`, `values`). The object's
//! C `main` calls `una_rt_start` of the runtime with the process arguments, the program's
//! description (`spec/16 §2`) and `una_main`, which runs `main` of Una. This crate emits
//! machine code but never runs it: there is no JIT, and no `unsafe`.
#![deny(missing_docs)]

mod abi;
#[cfg(not(feature = "check-point-probe"))]
mod check_point;
/// The inline tests of a check point, which a test of `una-rt` compiles and runs.
#[cfg(feature = "check-point-probe")]
pub mod check_point;
mod describe;
mod lower;
mod owned;
mod range;
mod serve;

pub use range::{machine_width, proven_range};
pub use serve::compile_serve;

/// Chooses the canonicalizations of ADR 0114 rule 6.1 that the raw `F64` lowering inserts in
/// this process, `every`, `elided` (the default) or `none`, for the measurement that rule 6.1
/// asks for before merge (#3336). Only in builds with the feature `f64-canonical-modes`, which
/// no shipped `una` enables. `false` for an unknown name or a second call.
#[cfg(feature = "f64-canonical-modes")]
pub fn measure_f64_canonical(mode: &str) -> bool {
    lower::set_canonical_mode(mode)
}

use lower::Body;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use cranelift_codegen::ir::{AbiParam, InstBuilder, UserFuncName, types};
use cranelift_codegen::isa::{self, OwnedTargetIsa};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::{Context, ir};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module, default_libcall_names};
use cranelift_object::{ObjectBuilder, ObjectModule};
use target_lexicon::Triple;
use una_core::{CapOp, Constraint, Decl, Expr, Fun, Name, Path, Program, Type};
use una_syntax::Span;

/// Why the backend cannot compile a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodegenError {
    /// The program uses a construct that the backend does not compile yet (#26).
    Unsupported(String),
    /// The entry module has no `main`.
    NoMain,
    /// Cranelift rejected what the backend produced: a bug of the backend (U8001).
    Internal(String),
}

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodegenError::Unsupported(what) => {
                write!(f, "the native backend does not compile {what} yet")
            }
            CodegenError::NoMain => write!(f, "the entry module has no `main`"),
            CodegenError::Internal(message) => {
                write!(f, "native code generation failed: {message}")
            }
        }
    }
}

/// The host target, as `rustc` names it: `aarch64-apple-darwin` or
/// `x86_64-unknown-linux-gnu` (`spec/16 §1`).
pub fn host_target() -> String {
    Triple::host().to_string()
}

/// What the generated code refers to by index, which the runtime reads at start: `una build`
/// embeds it in the program's description (`spec/16 §2`).
#[derive(Clone, Copy, Debug)]
pub struct Described<'a> {
    /// The spans of the program's calls, by the index passed to `una_rt_enter`.
    pub sites: &'a [Span],
    /// The types that the runtime renders, by index, as `una-rt`'s `render` reads them.
    pub types: &'a [serde_json::Value],
    /// The operations of the program, by the index passed to `una_rt_event`: the capability,
    /// the operation, its parameters' names, and the type and redaction of its arguments,
    /// result and failure.
    pub ops: &'a [serde_json::Value],
    /// The type of `main`'s failures, when it can fail.
    pub failure: Option<usize>,
    /// Whether the compiled code makes a hash table, so that the run reads the process key of
    /// keyed hashing before `main` (ADR 0119 rule 9). The code compiled is the code `main`
    /// reaches, the standard library's included.
    pub hashing: bool,
    /// Whether the compiled code holds a task construct or a `for ever`, so the runtime starts
    /// its workers and helper pools before `main` (ADR 0116 amendment, P8; #1145).
    pub threads: bool,
    /// The program's frame bound in bytes (`spec/27 §4` rule 1, #1152): the most stack one
    /// level of call depth can take, `FrameBound::bytes`. `None` when some function's frame
    /// is unknown or exceeds [`MAX_FRAME_BOUND`], so the runtime keeps the size `--max-depth`
    /// alone gives.
    pub frame_bound: Option<u32>,
}

/// The largest frame bound an executable states (`spec/27 §4` rule 1): the 64 KiB guard
/// region below each task stack (`una-sys`), so that no single frame can step over it.
pub const MAX_FRAME_BOUND: u32 = 64 * 1024;

/// The bytes of a call's linkage that a callee's frame layout leaves out: the return address
/// and the saved frame pointer, the setup area of both targets' prologues.
const CALL_LINKAGE: u32 = 16;

/// The bytes added to each level for alignment (`spec/27 §4` rule 1).
const FRAME_ALIGNMENT: u32 = 16;

/// The largest frame of the functions compiled so far, or unknown (`spec/27 §4` rule 1,
/// #1152). Every function the emitter defines counts: the program's functions, lambdas,
/// handler operations and entry wrappers, a superset of the functions a task can run, so the
/// bound needs no call graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameBound {
    /// The largest distance from the frame pointer to the stack pointer of an active frame
    /// (`frame_to_fp_offset` of Cranelift's frame layout), or `None` once one is unknown.
    largest: Option<u32>,
}

impl FrameBound {
    /// No function compiled yet.
    fn new() -> FrameBound {
        FrameBound { largest: Some(0) }
    }

    /// Counts a function whose frame layout gives `below_fp` bytes from its frame pointer to
    /// its stack pointer, or `None` when the compiler states none: the bound is then unknown
    /// for good.
    fn count(&mut self, below_fp: Option<u32>) {
        self.largest = match (self.largest, below_fp) {
            (Some(largest), Some(frame)) => Some(largest.max(frame)),
            _ => None,
        };
    }

    /// The most stack one level of call depth takes, rounded up to 16 bytes: the largest
    /// frame, its call's linkage and the alignment. `None` when a frame is unknown or the bound
    /// exceeds [`MAX_FRAME_BOUND`].
    pub(crate) fn bytes(self) -> Option<u32> {
        let bound = self
            .largest?
            .checked_add(CALL_LINKAGE + FRAME_ALIGNMENT)?
            .checked_next_multiple_of(16)?;
        (bound <= MAX_FRAME_BOUND).then_some(bound)
    }
}

/// The object file of the program: `main` of module `entry` and the functions it reaches,
/// compiled for the host target. `meta` gives the description of the program that the runtime
/// reads at start (`spec/16 §2`), from what the generated code refers to by index.
pub fn compile(
    program: &Program,
    entry: &str,
    meta: &dyn Fn(&Described<'_>) -> String,
) -> Result<Vec<u8>, CodegenError> {
    compile_for(program, entry, Start::Main, meta, code_triple())
}

/// The object file of a driven program (ADR 0116 rule 3): `init`, `step` and `on_stop` of
/// module `module`, the functions they reach, and the host's loop, which asks the runtime for
/// each tick. `una build` checked the functions' shapes. A failure of `init` is U6001, as one
/// of `main` is, and `meta`'s `failure` describes it.
pub fn compile_drive(
    program: &Program,
    module: &str,
    meta: &dyn Fn(&Described<'_>) -> String,
) -> Result<Vec<u8>, CodegenError> {
    compile_for(program, module, Start::Drive, meta, code_triple())
}

/// How the object of [`compile_for_target`] starts: at `main`, at the driven module's `init`
/// (ADR 0116 rule 3), or at the driver of a `serve` section (ADR 0123 rule 16).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// [`compile`].
    Main,
    /// [`compile_drive`].
    Drive,
    /// [`compile_serve`].
    Serve,
}

/// The object of [`compile`], [`compile_drive`] or [`compile_serve`], by `start`, compiled for
/// `triple` instead of the host's: the one path of the three, which they take with the host's
/// triple. Hidden: for the tests that compile whole programs for the targets the host does not
/// run (ADR 0107 rule 6, #3377); the CLI has no flag for it.
#[doc(hidden)]
pub fn compile_for_target(
    program: &Program,
    entry: &str,
    start: Start,
    meta: &dyn Fn(&Described<'_>) -> String,
    triple: &str,
) -> Result<Vec<u8>, CodegenError> {
    let triple: Triple = triple.parse().map_err(internal)?;
    compile_for(program, entry, start, meta, triple)
}

/// [`compile_for_target`] for `triple`.
fn compile_for(
    program: &Program,
    entry: &str,
    start: Start,
    meta: &dyn Fn(&Described<'_>) -> String,
    triple: Triple,
) -> Result<Vec<u8>, CodegenError> {
    let isa = isa_for(triple)?;
    match start {
        Start::Main => compile_start(program, entry, false, meta, isa),
        Start::Drive => compile_start(program, entry, true, meta, isa),
        Start::Serve => serve::compile_serve_for(program, entry, meta, isa),
    }
}

/// The object file that starts at `main` of `entry`, or with `driven` at its `init`.
fn compile_start(
    program: &Program,
    entry: &str,
    driven: bool,
    meta: &dyn Fn(&Described<'_>) -> String,
    isa: OwnedTargetIsa,
) -> Result<Vec<u8>, CodegenError> {
    let first = if driven { "init" } else { "main" };
    let main = function(program, entry, first).ok_or(CodegenError::NoMain)?;
    let mut emitter = Emitter::new(program, isa)?;
    // U6001 shows `main`'s failure by the kind the checker resolved: without it, or with a kind
    // it cannot describe, a guess could show a labeled field.
    let failure = match (&main.fails, &main.error) {
        (None, _) => None,
        (Some(_), Some(kind)) => {
            let root = emitter.types.of(&una_core::Type::Base {
                base: una_core::Base::Named {
                    module: kind.module.clone(),
                    name: kind.name.clone(),
                    args: Vec::new(),
                },
                refinements: Vec::new(),
                label: una_core::Label::public(),
            });
            if emitter.types.unknown() {
                return Err(CodegenError::Internal(
                    "the error kind of `main` holds a kind that has no declaration".to_owned(),
                ));
            }
            Some(root)
        }
        (Some(_), None) => {
            return Err(CodegenError::Internal(
                "the error kind of `main` is not resolved".to_owned(),
            ));
        }
    };
    let at = |name: &str| Path {
        module: entry.to_owned(),
        name: name.to_owned(),
    };
    let main_id = emitter.function(&at(first))?;
    let loop_functions = if driven {
        let step = function(program, entry, "step").ok_or(CodegenError::NoMain)?;
        let step_id = emitter.function(&at("step"))?.entry;
        let on_stop = match function(program, entry, "on_stop") {
            Some(on_stop) => Some((on_stop, emitter.function(&at("on_stop"))?.entry)),
            None => None,
        };
        Some(((step, step_id), on_stop))
    } else {
        None
    };
    emitter.drain()?;
    // #407: a type described for printing or comparison names a kind that nothing declares,
    // a bug of elaboration; it would print as `?` rather than as its declaration says.
    if emitter.types.unknown() {
        return Err(CodegenError::Internal(
            "a type of the program holds a kind that has no declaration".to_owned(),
        ));
    }
    let meta = meta(&Described {
        sites: &emitter.sites,
        types: emitter.types.shapes(),
        ops: &emitter.ops,
        failure,
        hashing: emitter.hashing,
        threads: emitter.threads,
        frame_bound: emitter.frames.bytes(),
    });
    match loop_functions {
        None => emitter.entry(main_id.entry, main, &meta)?,
        Some((step, on_stop)) => {
            let owned = Owned {
                step: emitter.owned(&at("step")),
                on_stop: emitter.owned(&at("on_stop")),
            };
            emitter.drive_entry((main_id.entry, main), step, on_stop, &owned, &meta)?;
        }
    }
    emitter
        .module
        .finish()
        .emit()
        .map_err(|error| CodegenError::Internal(error.to_string()))
}

/// The function `name` of module `module`.
fn function<'p>(program: &'p Program, module: &str, name: &str) -> Option<&'p Fun> {
    program
        .modules
        .iter()
        .filter(|m| m.path == module)
        .flat_map(|m| &m.decls)
        .find_map(|decl| match decl {
            Decl::Fun(fun) if fun.name == name => Some(fun.as_ref()),
            _ => None,
        })
}

/// The body of the function or predicate `name` of module `module`: `None` when there is none,
/// and an error when the backend does not compile it yet.
fn callee<'p>(
    program: &'p Program,
    module: &str,
    name: &str,
) -> Option<Result<Body<'p>, CodegenError>> {
    program
        .modules
        .iter()
        .filter(|m| m.path == module)
        .flat_map(|m| &m.decls)
        .find_map(|decl| match decl {
            Decl::Fun(fun) if fun.name == name => Some(Ok(Body {
                this: None,
                // After the parameters, the type descriptor of each constrained type parameter
                // (`spec/20 §7`), bound to `$T` for the parameter `T`.
                params: fun
                    .params
                    .iter()
                    .cloned()
                    .chain(
                        fun.type_params
                            .iter()
                            .zip(&fun.constraints)
                            .filter(|(_, constraint)| **constraint != Constraint::None)
                            .map(|(param, _)| {
                                (lower::descriptor_name(param), lower::descriptor_type())
                            }),
                    )
                    .collect(),
                constraints: fun.constraints.clone(),
                // Set by `Emitter::function` from the package's borrow inference.
                owned: Vec::new(),
                uses: fun.uses.iter().map(|u| u.cap.clone()).collect(),
                result: Some(fun.result.clone()),
                exact: false,
                // Set by `Emitter::function_entry` from the mark (ADR 0107 rule 6, #1497).
                shape: abi::Shape::Pair,
                items: 0,
                // Set by `Emitter::function_entry` for the entry that exact code calls.
                word_only: false,
                raw_params: Vec::new(),
                raw_result: None,
                body: &fun.body,
            })),
            Decl::Pred {
                name: pred,
                params,
                body,
                reflect,
                ..
            } if pred == name => Some(Ok(Body {
                this: None,
                constraints: Vec::new(),
                owned: Vec::new(),
                params: params
                    .iter()
                    .map(|(name, ty)| (name.clone(), range::unrefined(ty)))
                    .collect(),
                uses: Vec::new(),
                result: None,
                // The verifier defines a reflect predicate by its body as a term, exact, and
                // makes no overflow obligation in it (#180).
                exact: *reflect,
                shape: abi::Shape::Pair,
                items: 0,
                word_only: false,
                raw_params: Vec::new(),
                raw_result: None,
                body,
            })),
            _ => None,
        })
}

/// The capabilities each function and handler of `program` takes, by module and name, for those
/// that take one. O(d log d) in its declarations and their capabilities.
fn capabilities(program: &Program) -> BTreeMap<(&str, &str), BTreeSet<&str>> {
    let mut taken: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    for module in &program.modules {
        for decl in &module.decls {
            let (name, uses) = match decl {
                Decl::Fun(fun) => (&fun.name, &fun.uses),
                Decl::Handler { name, uses, .. } => (name, uses),
                _ => continue,
            };
            if !uses.is_empty() {
                taken
                    .entry((module.path.as_str(), name.as_str()))
                    .or_default()
                    .extend(uses.iter().map(|need| need.cap.as_str()));
            }
        }
    }
    taken
}

fn internal(error: impl fmt::Display) -> CodegenError {
    CodegenError::Internal(error.to_string())
}

/// The host's instruction set, position independent, as executables on both targets need.
#[cfg(test)]
fn isa() -> Result<OwnedTargetIsa, CodegenError> {
    isa_for(code_triple())
}

/// The instruction set of `triple`, position independent and optimized for speed.
fn isa_for(triple: Triple) -> Result<OwnedTargetIsa, CodegenError> {
    let mut flags = settings::builder();
    flags.set("is_pic", "true").map_err(internal)?;
    flags.set("opt_level", "speed").map_err(internal)?;
    isa::lookup(triple)
        .map_err(internal)?
        .finish(settings::Flags::new(flags))
        .map_err(internal)
}

/// The triple Cranelift compiles for (ADR 0124 rule 16): the host's, with the musl environment
/// on Linux, the runtime's target from step 4 on. On macOS it is the host's, unchanged. The
/// environment changes no byte of the object Cranelift writes (a test pins it), so the
/// executables that the system `cc` links on Linux until the internal linker does are the
/// same; `host_target` and `una.build/1`'s `target` keep naming the host until then.
fn code_triple() -> Triple {
    let host = Triple::host();
    if cfg!(target_os = "linux") {
        musl(host)
    } else {
        host
    }
}

/// `triple` with the musl environment when it is a Linux triple, else `triple` itself.
fn musl(mut triple: Triple) -> Triple {
    if triple.operating_system == target_lexicon::OperatingSystem::Linux {
        triple.environment = target_lexicon::Environment::Musl;
    }
    triple
}

/// The runtime functions the generated code calls that return two words, with their arities:
/// every parameter is a word (`i64`), and the result is a `#[repr(C)]` pair of words, which
/// the C calling conventions of the targets return in two registers, as Cranelift reads a call's
/// two `i64` results (`ffi::AtRead` in `una-rt`).
const RUNTIME_PAIRS: &[(&str, usize)] = &[
    // ADR 0107 amendment of 2026-12-20, rule 5a, step A: the tag and payload of `at`.
    ("una_rt_at_read", 2),
];

/// The runtime functions the generated code calls, with their arities: every parameter and
/// result is a word (`i64`), and `false` is no result.
const RUNTIME: &[(&str, usize, bool)] = &[
    ("una_rt_int_literal", 2, true),
    ("una_rt_text_literal", 2, true),
    ("una_rt_int_add", 2, true),
    ("una_rt_int_sub", 2, true),
    ("una_rt_int_mul", 2, true),
    ("una_rt_int_div", 2, true),
    ("una_rt_int_mod", 2, true),
    ("una_rt_fault", 4, true),
    ("una_rt_int_fits", 2, true),
    ("una_rt_box_i64", 1, true),
    ("una_rt_box_u64", 1, true),
    ("una_rt_int_bits", 1, true),
    ("una_rt_box_f64", 1, true),
    ("una_rt_f64_bits", 1, true),
    ("una_rt_int_neg", 1, true),
    ("una_rt_int_compare", 2, true),
    ("una_rt_int_text", 2, true),
    ("una_rt_bool_text", 1, true),
    ("una_rt_text_concat", 3, true),
    ("una_rt_text_append_owned", 3, true),
    ("una_rt_text_concat_all", 2, true),
    ("una_rt_text_equal", 2, true),
    ("una_rt_text_compare", 2, true),
    ("una_rt_text_len", 1, true),
    ("una_rt_enter", 2, true),
    ("una_rt_leave", 0, false),
    (una_core::check_point::RECORD, 0, true),
    ("una_rt_enter_raised", 2, true),
    ("una_rt_leave_raised", 0, false),
    ("una_rt_console_print", 1, true),
    ("una_rt_retain", 1, false),
    ("una_rt_release", 1, false),
    ("una_rt_push", 2, false),
    ("una_rt_data", 1, true),
    ("una_rt_list", 0, true),
    ("una_rt_closure", 2, true),
    ("una_rt_field", 2, true),
    ("una_rt_take_field", 2, true),
    ("una_rt_tag", 1, true),
    ("una_rt_closure_code", 3, true),
    ("una_rt_count", 1, true),
    ("una_rt_list_len", 1, true),
    ("una_rt_equal_at", 3, true),
    ("una_rt_abs", 1, true),
    ("una_rt_min", 2, true),
    ("una_rt_max", 2, true),
    ("una_rt_is_digits", 1, true),
    ("una_rt_starts_with", 2, true),
    ("una_rt_trim", 2, true),
    ("una_rt_to_int", 1, true),
    ("una_rt_is_empty", 1, true),
    ("una_rt_first", 1, true),
    ("una_rt_at", 2, true),
    ("una_rt_append", 3, true),
    ("una_rt_contains_at", 3, true),
    ("una_rt_set", 4, true),
    ("una_rt_append_owned", 3, true),
    ("una_rt_set_owned", 4, true),
    ("una_rt_set_list", 4, true),
    ("una_rt_set_owned_list", 4, true),
    ("una_rt_map_empty", 0, true),
    ("una_rt_map_len", 1, true),
    ("una_rt_map_has", 2, true),
    ("una_rt_map_get", 2, true),
    ("una_rt_map_with", 3, true),
    ("una_rt_map_with_owned", 3, true),
    ("una_rt_map_without", 2, true),
    ("una_rt_map_without_owned", 2, true),
    ("una_rt_map_list", 2, true),
    ("una_rt_collection_len", 1, true),
    ("una_rt_seq_empty", 0, true),
    ("una_rt_seq_of", 2, true),
    ("una_rt_seq_op", 3, true),
    ("una_rt_seq_op_owned", 3, true),
    ("una_rt_set_empty", 0, true),
    ("una_rt_set_of", 1, true),
    ("una_rt_set_op", 4, true),
    ("una_rt_set_op_owned", 4, true),
    ("una_rt_priority_empty", 1, true),
    ("una_rt_priority_op", 4, true),
    ("una_rt_priority_op_owned", 4, true),
    ("una_rt_bit_set_empty", 2, true),
    ("una_rt_bit_set_op", 4, true),
    ("una_rt_bit_set_op_owned", 4, true),
    ("una_rt_hash_empty", 2, true),
    ("una_rt_hash_of_list", 4, true),
    ("una_rt_hash_map_op", 6, true),
    ("una_rt_hash_map_op_owned", 6, true),
    ("una_rt_hash_set_op", 5, true),
    ("una_rt_hash_set_op_owned", 5, true),
    ("una_rt_split", 3, true),
    ("una_rt_join", 3, true),
    ("una_rt_ends_with", 2, true),
    ("una_rt_contains_text", 2, true),
    ("una_rt_find", 2, true),
    ("una_rt_replace", 4, true),
    ("una_rt_slice", 4, true),
    ("una_rt_to_upper", 2, true),
    ("una_rt_to_lower", 2, true),
    ("una_rt_chars", 2, true),
    ("una_rt_trim_start", 2, true),
    ("una_rt_trim_end", 2, true),
    ("una_rt_bytes", 1, true),
    ("una_rt_parse_failure", 1, true),
    ("una_rt_parse_int", 1, true),
    ("una_rt_f64_literal", 1, true),
    ("una_rt_f64_op", 4, true),
    ("una_rt_f64_from_bits", 1, true),
    ("una_rt_f32_op", 4, true),
    ("una_rt_f32_from_bits", 1, true),
    ("una_rt_parse_f32", 1, true),
    ("una_rt_parse_f64_failure", 1, true),
    ("una_rt_parse_f64", 1, true),
    ("una_rt_as_f64", 1, true),
    ("una_rt_json_number", 1, true),
    ("una_rt_reuse", 2, true),
    ("una_rt_sum", 1, true),
    ("una_rt_or_else", 2, true),
    ("una_rt_main_failed", 1, false),
    ("una_rt_drive_tick", 0, true),
    ("una_rt_ever_start", 1, true),
    ("una_rt_ever_end", 0, false),
    ("una_rt_quiet_enter", 1, false),
    ("una_rt_quiet_leave", 1, false),
    ("una_rt_policy_enter", 0, false),
    ("una_rt_policy_leave", 0, false),
    ("una_rt_op_code", 2, true),
    ("una_rt_fixed", 4, true),
    ("una_rt_decimal", 5, true),
    ("una_rt_parse_decimal_failure", 2, true),
    ("una_rt_parse_decimal", 2, true),
    ("una_rt_as_decimal", 2, true),
    ("una_rt_budget", 1, true),
    ("una_rt_deadline_enter", 1, false),
    ("una_rt_deadline_iteration", 0, false),
    ("una_rt_deadline_leave", 0, false),
    ("una_rt_within_enter", 1, true),
    ("una_rt_within_end", 2, true),
    ("una_rt_poll", 0, true),
    ("una_rt_stopped", 0, true),
    ("una_rt_generic_compare", 3, true),
    ("una_rt_generic_equal_at", 4, true),
    ("una_rt_generic_to_int", 2, true),
    ("una_rt_generic_min", 3, true),
    ("una_rt_generic_max", 3, true),
    ("una_rt_generic_contains_at", 4, true),
    ("una_rt_generic_sum", 2, true),
    ("una_rt_generic_sort", 2, true),
    ("una_rt_generic_write", 3, true),
    ("una_rt_write", 3, true),
    ("una_rt_descriptor_composite", 2, true),
    ("una_rt_operation_begin", 0, false),
    ("una_rt_operation_end", 0, false),
    ("una_rt_together", 2, true),
    ("una_rt_together_for", 3, true),
    ("una_rt_first_of", 2, true),
    ("una_rt_together_status", 0, true),
    ("una_rt_tasks_begin", 3, true),
    ("una_rt_start_task", 4, true),
    ("una_rt_tasks_end", 1, false),
    ("una_rt_range", 4, true),
    ("una_rt_clock_now", 0, true),
    ("una_rt_env_get", 2, true),
    ("una_rt_files_read", 2, true),
    ("una_rt_files_write", 2, true),
    ("una_rt_keys_hmac", 2, true),
    ("una_rt_http_enable", 0, false),
    ("una_rt_serve_enable", 0, false),
    ("una_rt_http_get", 4, true),
    ("una_rt_http_post", 5, true),
    ("una_rt_http_put", 5, true),
    ("una_rt_http_delete", 4, true),
    ("una_rt_host_failed", 0, true),
    ("una_rt_parse_json", 2, true),
    ("una_rt_to_json", 2, true),
    ("una_rt_json_stopped", 0, true),
    ("una_rt_quote_json", 1, true),
    ("una_rt_is_json_number", 1, true),
    ("una_rt_host_instance", 1, true),
    ("una_rt_handler_instance", 1, true),
    ("una_rt_limiter_instance", 3, true),
    ("una_rt_limit_acquire", 2, true),
    ("una_rt_serve_next", 1, true),
    ("una_rt_serve_reply", 3, true),
    ("una_rt_serve_close", 1, true),
    ("una_rt_serve_drive", 4, true),
    ("una_rt_serve_answer", 5, true),
    ("una_rt_event", 2, true),
    ("una_rt_push_op", 2, false),
    ("una_rt_event_arg", 4, false),
    ("una_rt_event_end", 4, false),
    // Dense values (`spec/29 §17`, ADR 0120): `una_rt_` and the prelude function's name, the
    // site first, `_owned` for an `edit` receiver given up (design note D3 and D5).
    ("una_rt_array", 2, true),
    ("una_rt_array_filled", 3, true),
    ("una_rt_matrix", 4, true),
    ("una_rt_matrix_filled", 4, true),
    ("una_rt_matrix_diagonal", 2, true),
    ("una_rt_tensor", 3, true),
    ("una_rt_tensor_filled", 3, true),
    ("una_rt_dense_array_get", 3, true),
    ("una_rt_dense_array_at", 3, true),
    ("una_rt_dense_array_set", 4, true),
    ("una_rt_dense_array_set_owned", 4, true),
    ("una_rt_dense_array_slice", 4, true),
    ("una_rt_dense_array_compact", 2, true),
    ("una_rt_dense_array_to_list", 2, true),
    ("una_rt_dense_array_multiply_elements", 3, true),
    ("una_rt_dense_array_divide_elements", 3, true),
    ("una_rt_dense_array_sum", 2, true),
    ("una_rt_dense_array_dot", 3, true),
    ("una_rt_dense_array_norm2", 2, true),
    ("una_rt_dense_array_all_finite", 2, true),
    ("una_rt_dense_array_to_finite", 2, true),
    ("una_rt_dense_array_sum_exact", 2, true),
    ("una_rt_dense_array_dot_exact", 3, true),
    ("una_rt_dense_array_add_scaled", 4, true),
    ("una_rt_dense_array_add_scaled_owned", 4, true),
    ("una_rt_dense_array_scale", 3, true),
    ("una_rt_dense_array_scale_owned", 3, true),
    ("una_rt_dense_array_to_tensor", 2, true),
    ("una_rt_dense_matrix_get", 4, true),
    ("una_rt_dense_matrix_at", 4, true),
    ("una_rt_dense_matrix_set", 5, true),
    ("una_rt_dense_matrix_set_owned", 5, true),
    ("una_rt_dense_matrix_row", 3, true),
    ("una_rt_dense_matrix_column", 3, true),
    ("una_rt_dense_matrix_block", 6, true),
    ("una_rt_dense_matrix_transpose", 2, true),
    ("una_rt_dense_matrix_compact", 2, true),
    ("una_rt_dense_matrix_multiply_elements", 3, true),
    ("una_rt_dense_matrix_divide_elements", 3, true),
    ("una_rt_dense_matrix_sum", 2, true),
    ("una_rt_dense_matrix_row_sums", 2, true),
    ("una_rt_dense_matrix_column_sums", 2, true),
    ("una_rt_dense_matrix_all_finite", 2, true),
    ("una_rt_dense_matrix_to_finite", 2, true),
    ("una_rt_dense_matrix_sum_exact", 2, true),
    ("una_rt_dense_matrix_multiply", 3, true),
    ("una_rt_dense_matrix_multiply_array", 3, true),
    ("una_rt_dense_matrix_add_product", 4, true),
    ("una_rt_dense_matrix_add_product_owned", 4, true),
    ("una_rt_dense_matrix_scale", 3, true),
    ("una_rt_dense_matrix_scale_owned", 3, true),
    ("una_rt_dense_matrix_to_tensor", 2, true),
    ("una_rt_dense_matrix_lu", 2, true),
    ("una_rt_dense_matrix_solve", 3, true),
    ("una_rt_dense_matrix_solve_array", 3, true),
    ("una_rt_dense_matrix_cholesky", 2, true),
    ("una_rt_dense_matrix_solve_lower", 4, true),
    ("una_rt_dense_matrix_solve_upper", 4, true),
    ("una_rt_dense_lu_solve", 3, true),
    ("una_rt_dense_lu_factors", 2, true),
    ("una_rt_dense_lu_pivots", 2, true),
    ("una_rt_dense_tensor_make_1", 3, true),
    ("una_rt_dense_tensor_filled_1", 3, true),
    ("una_rt_dense_tensor_get_1", 3, true),
    ("una_rt_dense_tensor_at_1", 3, true),
    ("una_rt_dense_tensor_set_1", 4, true),
    ("una_rt_dense_tensor_set_1_owned", 4, true),
    ("una_rt_dense_tensor_permute_1", 3, true),
    ("una_rt_dense_tensor_reshape_1", 3, true),
    ("una_rt_dense_tensor_make_2", 4, true),
    ("una_rt_dense_tensor_filled_2", 4, true),
    ("una_rt_dense_tensor_get_2", 4, true),
    ("una_rt_dense_tensor_at_2", 4, true),
    ("una_rt_dense_tensor_set_2", 5, true),
    ("una_rt_dense_tensor_set_2_owned", 5, true),
    ("una_rt_dense_tensor_permute_2", 4, true),
    ("una_rt_dense_tensor_reshape_2", 4, true),
    ("una_rt_dense_tensor_make_3", 5, true),
    ("una_rt_dense_tensor_filled_3", 5, true),
    ("una_rt_dense_tensor_get_3", 5, true),
    ("una_rt_dense_tensor_at_3", 5, true),
    ("una_rt_dense_tensor_set_3", 6, true),
    ("una_rt_dense_tensor_set_3_owned", 6, true),
    ("una_rt_dense_tensor_permute_3", 5, true),
    ("una_rt_dense_tensor_reshape_3", 5, true),
    ("una_rt_dense_tensor_make_4", 6, true),
    ("una_rt_dense_tensor_filled_4", 6, true),
    ("una_rt_dense_tensor_get_4", 6, true),
    ("una_rt_dense_tensor_at_4", 6, true),
    ("una_rt_dense_tensor_set_4", 7, true),
    ("una_rt_dense_tensor_set_4_owned", 7, true),
    ("una_rt_dense_tensor_permute_4", 6, true),
    ("una_rt_dense_tensor_reshape_4", 6, true),
    ("una_rt_dense_tensor_make_5", 7, true),
    ("una_rt_dense_tensor_filled_5", 7, true),
    ("una_rt_dense_tensor_get_5", 7, true),
    ("una_rt_dense_tensor_at_5", 7, true),
    ("una_rt_dense_tensor_set_5", 8, true),
    ("una_rt_dense_tensor_set_5_owned", 8, true),
    ("una_rt_dense_tensor_permute_5", 7, true),
    ("una_rt_dense_tensor_reshape_5", 7, true),
    ("una_rt_dense_tensor_make_6", 8, true),
    ("una_rt_dense_tensor_filled_6", 8, true),
    ("una_rt_dense_tensor_get_6", 8, true),
    ("una_rt_dense_tensor_at_6", 8, true),
    ("una_rt_dense_tensor_set_6", 9, true),
    ("una_rt_dense_tensor_set_6_owned", 9, true),
    ("una_rt_dense_tensor_permute_6", 8, true),
    ("una_rt_dense_tensor_reshape_6", 8, true),
    ("una_rt_dense_tensor_make_7", 9, true),
    ("una_rt_dense_tensor_filled_7", 9, true),
    ("una_rt_dense_tensor_get_7", 9, true),
    ("una_rt_dense_tensor_at_7", 9, true),
    ("una_rt_dense_tensor_set_7", 10, true),
    ("una_rt_dense_tensor_set_7_owned", 10, true),
    ("una_rt_dense_tensor_permute_7", 9, true),
    ("una_rt_dense_tensor_reshape_7", 9, true),
    ("una_rt_dense_tensor_make_8", 10, true),
    ("una_rt_dense_tensor_filled_8", 10, true),
    ("una_rt_dense_tensor_get_8", 10, true),
    ("una_rt_dense_tensor_at_8", 10, true),
    ("una_rt_dense_tensor_set_8", 11, true),
    ("una_rt_dense_tensor_set_8_owned", 11, true),
    ("una_rt_dense_tensor_permute_8", 10, true),
    ("una_rt_dense_tensor_reshape_8", 10, true),
    ("una_rt_dense_tensor_dim", 3, true),
    ("una_rt_dense_tensor_compact", 2, true),
    ("una_rt_dense_tensor_to_array", 2, true),
    ("una_rt_dense_tensor_to_matrix", 2, true),
    ("una_rt_dense_tensor_multiply_elements", 3, true),
    ("una_rt_dense_tensor_divide_elements", 3, true),
    ("una_rt_dense_tensor_sum", 2, true),
    ("una_rt_dense_tensor_sum_axis", 3, true),
    ("una_rt_dense_tensor_all_finite", 2, true),
    ("una_rt_dense_tensor_to_finite", 2, true),
    ("una_rt_dense_tensor_sum_exact", 2, true),
    ("una_rt_dense_tensor_contract", 5, true),
    ("una_rt_dense_count", 1, true),
    ("una_rt_dense_item", 2, true),
    ("una_rt_dense_builder", 2, true),
    ("una_rt_dense_zip_builder", 3, true),
    ("una_rt_dense_push", 3, true),
    ("una_rt_dense_unique", 2, true),
    ("una_rt_dense_write", 3, true),
    ("una_rt_dense_shape", 2, true),
];

/// A compiled function: its code, whether it can fail, and the capabilities it takes after its
/// parameters, by name.
#[derive(Clone, Debug)]
struct Callee {
    /// The entry: its code, reached only through [`abi::Entry::call`], and its shape.
    entry: abi::Entry,
    /// For a raw entry, its raw positions ([`Emitter::raw_sig`]); `None` for every other.
    raw: Option<lower::RawSig>,
    uses: Vec<Name>,
    /// The constraint of each type parameter: each one but `None` takes a type descriptor
    /// after the parameters (`spec/20 §7`).
    constraints: Vec<Constraint>,
    /// What the word of its result holds, from its Core result type: a tuple when it has `edit`
    /// parameters (`spec/17 §4`). Each caller compares it with its binder's type
    /// ([`lower::same_word`]).
    result: lower::Kind,
}

/// The convention of an entry of a package function (ADR 0107 rules 1, 4 and 7, #3319).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Abi {
    /// Every parameter and the result a word, owned as ADR 0072 D2 says: the entry that the
    /// runtime's wrappers call (`main`, `init`, `step`, `on_stop`, serve's `handle` and
    /// `on_stop`), and every direct call of a function with no raw position.
    Word,
    /// [`Abi::Word`]'s shape, with a body that holds no raw value: the entry that `exact` code
    /// calls, and every call from inside such an entry (ruling Q2 of #3319).
    WordOnly,
    /// The entry of a direct call from other code, for a function with a raw position
    /// ([`Emitter::raw_sig`]): each raw parameter and a raw result in its machine type, the
    /// result as `[tag, result, payload]` (rule 7 items 1 and 4, ruling Q1 of #3319), and no
    /// raw parameter owned.
    Raw,
}

/// Which parameters of `step` and `on_stop` of a driven module are owned (ADR 0072 D2).
struct Owned {
    step: Vec<bool>,
    on_stop: Vec<bool>,
}

/// A handler of the package.
#[derive(Clone, Copy)]
struct Handler<'p> {
    params: &'p [(Name, Type)],
    capability: &'p Path,
    uses: &'p [una_core::Use],
    ops: &'p [una_core::HandlerOp],
}

/// The object being built.
struct Emitter<'p> {
    program: &'p Program,
    module: ObjectModule,
    /// The runtime functions, by name.
    runtime: BTreeMap<&'static str, FuncId>,
    /// The compiled functions, by qualified name, with whether they can fail and the
    /// capabilities they take, and the bodies still to compile.
    functions: BTreeMap<String, Callee>,
    /// The compiled operations of handlers, by qualified name: their code is reached through
    /// its address (`call_indirect`), so they keep the two-word shape.
    handler_ops: BTreeMap<String, FuncId>,
    /// The functions' marks, by qualified name ([`Emitter::marked_items`]).
    marks: BTreeMap<String, usize>,
    /// The raw positions of each function or predicate asked about, by qualified name
    /// ([`Emitter::raw_sig`]).
    raw_sigs: BTreeMap<String, Option<lower::RawSig>>,
    /// The owned parameters of each function of the package (ADR 0072 D2).
    owned: BTreeMap<String, Vec<bool>>,
    /// The capabilities each function and handler of the package takes, by module and name, for
    /// those that take one ([`una_core::capabilities_read`]).
    capabilities: BTreeMap<(&'p str, &'p str), BTreeSet<&'p str>>,
    pending: Vec<(FuncId, Body<'p>)>,
    /// The number of lambdas declared so far.
    lambdas: usize,
    /// Read-only data: text literals and integer literals beyond the tagged range.
    data: BTreeMap<String, DataId>,
    /// The spans of the calls, by the index passed to `una_rt_enter`.
    sites: Vec<Span>,
    /// The types the runtime renders.
    types: describe::Types<'p>,
    /// The operations, by the index passed to `una_rt_event`.
    ops: Vec<serde_json::Value>,
    /// Whether a compiled function makes a hash table (ADR 0119 rule 9).
    hashing: bool,
    /// Whether a task construct or a `for ever` was compiled ([`Described::threads`]).
    threads: bool,
    /// Whether the program can run started tasks, by a `tasks` statement or the driver of a
    /// `serve` section: only then does a policy call tell the runtime where it begins and
    /// ends, since it is one step for other tasks (`spec/27 §8` rule 2).
    started_tasks: bool,
    /// The largest frame of the functions defined so far (`spec/27 §4` rule 1, #1152).
    frames: FrameBound,
    /// Whether an operation of `Http` was compiled: the C `main` then calls
    /// `una_rt_http_enable`, the only path to the TLS stack (ADR 0074 H7, #1148).
    http: bool,
    /// Whether an operation of `HttpServer` was compiled: the C `main` then calls
    /// `una_rt_serve_enable`, the only path to the serve threads from the runtime's start, so an
    /// executable that serves nothing carries none of them (ADR 0074 H7).
    serve: bool,
}

impl<'p> Emitter<'p> {
    fn new(program: &'p Program, isa: OwnedTargetIsa) -> Result<Emitter<'p>, CodegenError> {
        let builder = ObjectBuilder::new(isa, "una", default_libcall_names()).map_err(internal)?;
        let mut module = ObjectModule::new(builder);
        let mut runtime = BTreeMap::new();
        for &(name, params, returns) in RUNTIME {
            let mut signature = module.make_signature();
            for _ in 0..params {
                signature.params.push(AbiParam::new(types::I64));
            }
            if returns {
                signature.returns.push(AbiParam::new(types::I64));
            }
            let id = module
                .declare_function(name, Linkage::Import, &signature)
                .map_err(internal)?;
            runtime.insert(name, id);
        }
        for &(name, params) in RUNTIME_PAIRS {
            let mut signature = module.make_signature();
            for _ in 0..params {
                signature.params.push(AbiParam::new(types::I64));
            }
            signature.returns.push(AbiParam::new(types::I64));
            signature.returns.push(AbiParam::new(types::I64));
            let id = module
                .declare_function(name, Linkage::Import, &signature)
                .map_err(internal)?;
            runtime.insert(name, id);
        }
        Ok(Emitter {
            program,
            module,
            runtime,
            functions: BTreeMap::new(),
            handler_ops: BTreeMap::new(),
            marks: BTreeMap::new(),
            raw_sigs: BTreeMap::new(),
            owned: owned::owned_params(program),
            capabilities: capabilities(program),
            pending: Vec::new(),
            lambdas: 0,
            data: BTreeMap::new(),
            sites: Vec::new(),
            types: describe::Types::new(program),
            ops: Vec::new(),
            hashing: false,
            threads: false,
            started_tasks: una_core::has_tasks(program),
            frames: FrameBound::new(),
            http: false,
            serve: false,
        })
    }

    /// The function or predicate `path` of the package, declared now and compiled by
    /// [`Emitter::drain`].
    fn function(&mut self, path: &Path) -> Result<Callee, CodegenError> {
        self.function_entry(path, false, Abi::Word)
    }

    /// The raw positions of the function or predicate `path` of the package at a direct call
    /// (ADR 0107 rules 1, 4 and 7, P2b of #3319): the raw type of each declared parameter and
    /// of the result, from the declared types alone (rule 1), never from a type descriptor, a
    /// capability or a caller's type arguments. `None` when it has no raw position, or is no
    /// function of the package. Computed once per function, O(parameters), and the one record
    /// both the caller and the callee's raw entry read.
    fn raw_sig(&mut self, path: &Path) -> Option<lower::RawSig> {
        let qualified = format!("{}.{}", path.module, path.name);
        if let Some(found) = self.raw_sigs.get(&qualified) {
            return found.clone();
        }
        let sig = self
            .program
            .modules
            .iter()
            .filter(|m| m.path == path.module)
            .flat_map(|m| &m.decls)
            .find_map(|decl| match decl {
                Decl::Fun(fun) if fun.name == path.name => Some(lower::RawSig {
                    params: fun.params.iter().map(|(_, ty)| lower::raw_ty(ty)).collect(),
                    result: lower::raw_ty(&fun.result),
                }),
                Decl::Pred { name, params, .. } if *name == path.name => Some(lower::RawSig {
                    params: params.iter().map(|(_, ty)| lower::raw_ty(ty)).collect(),
                    result: Some(lower::RawTy::Bool),
                }),
                _ => None,
            })
            .filter(|sig| sig.result.is_some() || sig.params.iter().any(Option::is_some));
        self.raw_sigs.insert(qualified, sig.clone());
        sig
    }

    /// The count of the results of the function `path` when [`lower::marked`] marks it (ADR
    /// 0107 rule 6, #1497, R6b), else 0: computed once per function, before any of its bodies
    /// is lowered, and the one source of its entries' shape and of its callers' bindings.
    fn marked_items(&mut self, path: &Path) -> usize {
        let qualified = format!("{}.{}", path.module, path.name);
        if let Some(&items) = self.marks.get(&qualified) {
            return items;
        }
        let items = function(self.program, &path.module, &path.name)
            .and_then(lower::marked)
            .unwrap_or(0);
        self.marks.insert(qualified, items);
        items
    }

    /// Which parameters of the function `path` are owned (ADR 0072 D2), without declaring it:
    /// empty when every parameter is borrowed, or `path` is no function of the package.
    fn owned(&self, path: &Path) -> Vec<bool> {
        self.owned
            .get(&format!("{}.{}", path.module, path.name))
            .cloned()
            .unwrap_or_default()
    }

    /// An entry of the function or predicate `path`, declared now and compiled by
    /// [`Emitter::drain`]. With `borrowed`, the entry that borrows every parameter (#284): the
    /// same body, compiled as if no parameter were owned, for the calls that would retain
    /// every argument of an owned parameter. With [`Abi::WordOnly`], the entry that `exact` code
    /// calls, and every call from inside such an entry (ADR 0107 rules 1 and 4, ruling Q2 of
    /// #3319): the same body, compiled with no raw fixed-width value ([`lower::Body::word_only`]),
    /// since a value from `exact` code may lie outside its fixed-width type (`spec/18 §2.4`).
    /// With [`Abi::Raw`], the entry of a direct call from other code (rule 7, ruling Q1 of
    /// #3319): each raw position of [`Emitter::raw_sig`] in its machine type, never owned, and
    /// a raw result returned as `[tag, result, payload]`; a function with no raw position
    /// takes its [`Abi::Word`] entry instead. Each entry is compiled only when a call uses it,
    /// so a function has at most six.
    fn function_entry(
        &mut self,
        path: &Path,
        borrowed: bool,
        abi: Abi,
    ) -> Result<Callee, CodegenError> {
        let raw = match abi {
            Abi::Raw => self.raw_sig(path),
            Abi::Word | Abi::WordOnly => None,
        };
        let qualified = format!("{}.{}", path.module, path.name);
        // A space never occurs in a qualified name, so the keys of the other entries are apart.
        let mut key = qualified.clone();
        if borrowed {
            key.push_str(" borrowed");
        }
        match abi {
            Abi::WordOnly => key.push_str(" word-only"),
            Abi::Raw if raw.is_some() => key.push_str(" raw"),
            Abi::Word | Abi::Raw => {}
        }
        if let Some(found) = self.functions.get(&key) {
            return Ok(found.clone());
        }
        let body = callee(self.program, &path.module, &path.name).ok_or_else(|| {
            CodegenError::Unsupported(format!(
                "calls of `{qualified}`, which is not a function of the package"
            ))
        })??;
        let mut body = body;
        body.owned = if borrowed {
            Vec::new()
        } else {
            self.owned.get(&qualified).cloned().unwrap_or_default()
        };
        // ADR 0107 rule 6 (#1497, R6b): a function with `edit` parameters whose every tail is
        // its Core result tuple returns the tuple's items as multiple results, `[tag, r1..rk,
        // payload]` (rule 7 item 4). The mark is decided here, once, before any body is
        // lowered, so a recursive call sees the same shape; the lowering checks the body's
        // signature against it.
        let items = self.marked_items(path);
        let mut params = vec![ir::types::I64; body.params.len() + body.uses.len()];
        let mut slots = if items > 0 {
            vec![ir::types::I64; items + 2]
        } else {
            Vec::new()
        };
        if let Some(raw) = &raw {
            // The raw positions are the declared parameters only: after them come the type
            // descriptors of the constrained type parameters (`spec/20 §7`), always words.
            let descriptors = body
                .constraints
                .iter()
                .filter(|constraint| **constraint != Constraint::None)
                .count();
            if raw.params.len() + descriptors != body.params.len() {
                return Err(internal(format!(
                    "`{qualified}` has {} raw positions for {} parameters and {descriptors} \
                     descriptors",
                    raw.params.len(),
                    body.params.len()
                )));
            }
            for (index, ty) in raw.params.iter().enumerate() {
                if let (Some(ty), Some(param)) = (ty, params.get_mut(index)) {
                    *param = ty.machine();
                    // An integer or a `Bool` is never a handle: no side counts it.
                    if let Some(owned) = body.owned.get_mut(index) {
                        *owned = false;
                    }
                }
            }
            if let Some(result) = raw.result {
                if items > 0 {
                    return Err(internal(format!(
                        "`{qualified}` is marked for {items} results and has a raw result"
                    )));
                }
                slots = vec![ir::types::I64, result.machine(), ir::types::I64];
            }
            body.raw_params = raw.params.clone();
            body.raw_result = raw.result;
        }
        body.word_only = abi == Abi::WordOnly;
        let name = format!("una_fn_{}", self.functions.len());
        let entry = abi::Entry::declare_typed(&mut self.module, &name, &params, &slots)?;
        body.shape = entry.shape();
        body.items = if items > 0 { entry.items() } else { 0 };
        let callee = Callee {
            entry,
            raw,
            result: lower::result_kind(&body)?,
            uses: body.uses.clone(),
            constraints: body.constraints.clone(),
        };
        self.functions.insert(key, callee.clone());
        self.pending.push((entry.defined(), body));
        Ok(callee)
    }

    /// The code of a closure of the lambda `params` to `body`, which captures the values
    /// `captures` and the capabilities `caps`: declared now, and compiled by
    /// [`Emitter::drain`]. `exact` and `word_only` are those of the code that makes it.
    fn lambda(
        &mut self,
        params: &'p [(Name, Type)],
        body: &'p Expr,
        captures: Vec<(Name, Type)>,
        caps: Vec<Name>,
        (exact, word_only): (bool, bool),
    ) -> Result<FuncId, CodegenError> {
        let name = format!("una_lambda_{}", self.lambdas);
        self.lambdas += 1;
        // The closure itself comes first.
        let id = self.declare(&name, params.len() + 1)?;
        self.pending.push((
            id,
            Body {
                this: Some((captures, caps)),
                constraints: Vec::new(),
                // A lambda owns its parameters, as every call through a function value gives
                // them: its body moves them at their last use, or releases them.
                owned: vec![true; params.len()],
                // A lambda's refinements are not proven of its arguments (`range`).
                params: params
                    .iter()
                    .map(|(name, ty)| (name.clone(), range::unrefined(ty)))
                    .collect(),
                uses: Vec::new(),
                result: None,
                exact,
                shape: abi::Shape::Pair,
                items: 0,
                word_only,
                raw_params: Vec::new(),
                raw_result: None,
                body,
            },
        ));
        Ok(id)
    }

    /// The capability declared at `path`, by its operations: a host capability of
    /// [`una_core::HOST_MODULE`], or one of the package.
    fn capability(&self, path: &Path) -> Option<&'p [CapOp]> {
        let program = self.program;
        let decls: Vec<&'p Decl> = if path.module == una_core::HOST_MODULE {
            program.host.iter().collect()
        } else {
            program
                .modules
                .iter()
                .filter(|m| m.path == path.module)
                .flat_map(|m| &m.decls)
                .collect()
        };
        decls.into_iter().find_map(|decl| match decl {
            Decl::Cap { name, ops } if *name == path.name => Some(ops.as_slice()),
            _ => None,
        })
    }

    /// The handler declared at `path`.
    fn handler(&self, path: &Path) -> Option<Handler<'p>> {
        self.program
            .modules
            .iter()
            .filter(|m| m.path == path.module)
            .flat_map(|m| &m.decls)
            .find_map(|decl| match decl {
                Decl::Handler {
                    name,
                    params,
                    capability_path,
                    uses,
                    ops,
                    ..
                } if *name == path.name => Some(Handler {
                    params,
                    capability: capability_path,
                    uses,
                    ops,
                }),
                _ => None,
            })
    }

    /// The code of operation `op` of the handler at `path`, whose first parameter is the
    /// instance: declared now, and compiled by [`Emitter::drain`]. With `word_only`, for an
    /// instance made in `exact` code or in a word-only entry, its word-only code
    /// ([`lower::Body::word_only`]), apart from the other.
    fn handler_op(
        &mut self,
        path: &Path,
        op: &CapOp,
        word_only: bool,
    ) -> Result<FuncId, CodegenError> {
        let mut qualified = format!("{}.{}.{}", path.module, path.name, op.name);
        if word_only {
            qualified.push_str(" word-only");
        }
        if let Some(&found) = self.handler_ops.get(&qualified) {
            return Ok(found);
        }
        let handler = self
            .handler(path)
            .ok_or_else(|| internal(format!("no handler `{}`", path.qualified())))?;
        let implementation = handler
            .ops
            .iter()
            .find(|o| o.name == op.name)
            .ok_or_else(|| internal(format!("`{}` lacks `{}`", path.qualified(), op.name)))?;
        let params: Vec<(Name, Type)> = implementation
            .params
            .iter()
            .zip(&op.params)
            .map(|(name, (_, ty))| (name.clone(), range::unrefined(ty)))
            .collect();
        let name = format!("una_op_{}", self.handler_ops.len());
        let id = self.declare(&name, params.len() + 1)?;
        self.handler_ops.insert(qualified, id);
        self.pending.push((
            id,
            Body {
                constraints: Vec::new(),
                owned: Vec::new(),
                this: Some((
                    handler
                        .params
                        .iter()
                        .map(|(name, ty)| (name.clone(), range::unrefined(ty)))
                        .collect(),
                    handler.uses.iter().map(|u| u.cap.clone()).collect(),
                )),
                params,
                uses: Vec::new(),
                result: Some(op.result.clone()),
                exact: false,
                shape: abi::Shape::Pair,
                items: 0,
                word_only,
                raw_params: Vec::new(),
                raw_result: None,
                body: &implementation.body,
            },
        ));
        Ok(id)
    }

    /// A local function of `params` words that returns a word and whether it failed.
    fn declare(&mut self, name: &str, params: usize) -> Result<FuncId, CodegenError> {
        let mut signature = self.module.make_signature();
        for _ in 0..params {
            signature.params.push(AbiParam::new(types::I64));
        }
        signature.returns.push(AbiParam::new(types::I64));
        signature.returns.push(AbiParam::new(types::I64));
        self.module
            .declare_function(name, Linkage::Local, &signature)
            .map_err(internal)
    }

    /// Compiles every declared function, and those they call in turn.
    fn drain(&mut self) -> Result<(), CodegenError> {
        while let Some((id, body)) = self.pending.pop() {
            let mut context = self.module.make_context();
            context.func.signature = self
                .module
                .declarations()
                .get_function_decl(id)
                .signature
                .clone();
            context.func.name = UserFuncName::user(0, id.as_u32());
            let mut builder_context = FunctionBuilderContext::new();
            let config = self.module.target_config();
            {
                let builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
                lower::function(self, builder, &body, config)?;
            }
            self.define(id, &mut context)?;
        }
        Ok(())
    }

    /// The read-only data of `bytes`, emitted once per distinct content.
    fn bytes(&mut self, bytes: &str) -> Result<DataId, CodegenError> {
        if let Some(id) = self.data.get(bytes) {
            return Ok(*id);
        }
        let name = format!("una_data_{}", self.data.len());
        let id = self
            .module
            .declare_data(&name, Linkage::Local, false, false)
            .map_err(internal)?;
        let mut data = DataDescription::new();
        data.define(bytes.as_bytes().to_vec().into_boxed_slice());
        self.module.define_data(id, &data).map_err(internal)?;
        self.data.insert(bytes.to_owned(), id);
        Ok(id)
    }

    /// The C `main`, which hands the process to the runtime with `una_main`, the compiled `main`
    /// of Una wrapped to return 0.
    fn entry(&mut self, main_id: abi::Entry, main: &Fun, meta: &str) -> Result<(), CodegenError> {
        let config = self.module.target_config();
        let (una_main_id, mut context) = self.una_main()?;
        {
            let mut builder_context = FunctionBuilderContext::new();
            let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
            let block = builder.create_block();
            builder.switch_to_block(block);
            builder.seal_block(block);
            debug_assert!(main.params.is_empty());
            // `una_main`: calls `main` of Una, whose result is `unit`, and returns 0, or reports
            // its failure (U6001) and returns 1.
            let instances = self.instances(&mut builder, main)?;
            let (value, failed) = self.call_word(&mut builder, main_id, &instances, "main")?;
            self.release_all(&mut builder, &instances)?;
            let returned = builder.create_block();
            let failing = Self::failing(&mut builder);
            builder
                .ins()
                .brif(failed, failing, &[value.into()], returned, &[]);
            builder.switch_to_block(returned);
            builder.seal_block(returned);
            let zero = builder.ins().iconst(types::I64, 0);
            builder.ins().return_(&[zero]);
            self.report_failure(&mut builder, failing)?;
            builder.finalize(config);
        }
        self.define(una_main_id, &mut context)?;
        self.c_main(una_main_id, meta)
    }

    /// The C `main` of a driven program (ADR 0116 rule 3), whose `una_main` runs the host's
    /// loop: `init`, whose failure is U6001; then, for each tick the runtime gives,
    /// `step(edit state, input: tick)`, whose Core result is `(state, unit)`; then, when the
    /// runtime gives no more ticks, `on_stop(state)` when the module declares it. The state
    /// stays one owned word from one step to the next, and each call gives its owned
    /// parameters away (ADR 0072 D2), the caller releasing the borrowed ones.
    fn drive_entry(
        &mut self,
        (init_id, init): (abi::Entry, &Fun),
        (step, step_id): (&Fun, abi::Entry),
        on_stop: Option<(&Fun, abi::Entry)>,
        owned: &Owned,
        meta: &str,
    ) -> Result<(), CodegenError> {
        let config = self.module.target_config();
        let (una_main_id, mut context) = self.una_main()?;
        {
            let mut builder_context = FunctionBuilderContext::new();
            let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
            let block = builder.create_block();
            builder.switch_to_block(block);
            builder.seal_block(block);
            let failing = Self::failing(&mut builder);

            // `init()`, with its instances.
            let instances = self.instances(&mut builder, init)?;
            let (state, failed) = self.call_word(&mut builder, init_id, &instances, "init")?;
            self.release_all(&mut builder, &instances)?;
            let started = builder.create_block();
            builder
                .ins()
                .brif(failed, failing, &[state.into()], started, &[]);
            builder.switch_to_block(started);
            builder.seal_block(started);
            let step_instances = self.instances(&mut builder, step)?;
            let head = builder.create_block();
            builder.append_block_param(head, types::I64);
            builder.ins().jump(head, &[state.into()]);

            // The head of the loop: the next tick, or 0 when the loop stops.
            builder.switch_to_block(head);
            let state = *builder
                .block_params(head)
                .first()
                .ok_or_else(|| internal("the loop lost its state"))?;
            let tick = self.runtime_call(&mut builder, "una_rt_drive_tick", &[])?;
            let stepping = builder.create_block();
            let done = builder.create_block();
            builder.ins().brif(tick, stepping, &[], done, &[]);

            // `step(edit state, input: tick)`.
            builder.switch_to_block(stepping);
            builder.seal_block(stepping);
            let mut args = vec![state, tick];
            args.extend(&step_instances);
            let mut slot = None;
            let called = step_id.call(&mut self.module, &mut builder, &args, &mut slot)?;
            for (position, &arg) in [state, tick].iter().enumerate() {
                if !owned.step.get(position).copied().unwrap_or(false) {
                    self.runtime_call(&mut builder, "una_rt_release", &[arg])?;
                }
            }
            // `step` declares no `fails` (U3029), so it never fails; if it did, the run would
            // end as a failure of `init` does.
            let next = builder.create_block();
            match called {
                abi::Called::Word {
                    value: stepped,
                    status: failed,
                } => {
                    builder
                        .ins()
                        .brif(failed, failing, &[stepped.into()], next, &[]);
                    builder.switch_to_block(next);
                    builder.seal_block(next);
                    // The new state, the first component of the result, borrowed from it:
                    // retained, then the result released.
                    let zero = builder.ins().iconst(types::I64, 0);
                    let updated =
                        self.runtime_call(&mut builder, "una_rt_field", &[stepped, zero])?;
                    self.runtime_call(&mut builder, "una_rt_retain", &[updated])?;
                    self.runtime_call(&mut builder, "una_rt_release", &[stepped])?;
                    builder.ins().jump(head, &[updated.into()]);
                }
                // ADR 0107 rule 6 (#1497, R6b): a marked `step` returns `[tag, state, unit,
                // payload]`; the new state, owned, goes to the next tick with no tuple, and
                // the unit holds no reference.
                abi::Called::Items {
                    tag,
                    items,
                    payload,
                } => {
                    let [updated, _unit] = items.as_slice() else {
                        return Err(internal(format!(
                            "`step` returned {} results, not its state and unit",
                            items.len()
                        )));
                    };
                    let updated = *updated;
                    builder
                        .ins()
                        .brif(tag, failing, &[payload.into()], next, &[]);
                    builder.switch_to_block(next);
                    builder.seal_block(next);
                    builder.ins().jump(head, &[updated.into()]);
                }
            }
            builder.seal_block(head);

            // The end of the loop: `on_stop(state)`, then 0.
            builder.switch_to_block(done);
            builder.seal_block(done);
            self.release_all(&mut builder, &step_instances)?;
            match on_stop {
                Some((on_stop, on_stop_id)) => {
                    let instances = self.instances(&mut builder, on_stop)?;
                    let mut args = vec![state];
                    args.extend(&instances);
                    let (value, failed) =
                        self.call_word(&mut builder, on_stop_id, &args, "on_stop")?;
                    if !owned.on_stop.first().copied().unwrap_or(false) {
                        self.runtime_call(&mut builder, "una_rt_release", &[state])?;
                    }
                    self.release_all(&mut builder, &instances)?;
                    // `on_stop` declares no `fails` either (U3029).
                    let ended = builder.create_block();
                    builder
                        .ins()
                        .brif(failed, failing, &[value.into()], ended, &[]);
                    builder.switch_to_block(ended);
                    builder.seal_block(ended);
                }
                None => {
                    self.runtime_call(&mut builder, "una_rt_release", &[state])?;
                }
            }
            let zero = builder.ins().iconst(types::I64, 0);
            builder.ins().return_(&[zero]);
            self.report_failure(&mut builder, failing)?;
            builder.finalize(config);
        }
        self.define(una_main_id, &mut context)?;
        self.c_main(una_main_id, meta)
    }

    /// The value and the status of a call of `entry` with `args` from a host wrapper that
    /// takes one word: `main`, `init`, `on_stop` or `handle`. Their shapes (`spec/26 §2` rule
    /// 2, `spec/31 §7` rule 2) take no `edit` parameter, so none is marked (ADR 0107 rule 6,
    /// #1497): an entry of another shape here is an internal error, never read as a pair.
    fn call_word(
        &mut self,
        builder: &mut FunctionBuilder<'_>,
        entry: abi::Entry,
        args: &[ir::Value],
        what: &str,
    ) -> Result<(ir::Value, ir::Value), CodegenError> {
        let mut slot = None;
        match entry.call(&mut self.module, builder, args, &mut slot)? {
            abi::Called::Word { value, status } => Ok((value, status)),
            abi::Called::Items { .. } => Err(internal(format!(
                "`{what}` returns multiple results, which its host wrapper never reads"
            ))),
        }
    }

    /// `una_main`, declared, with a context whose signature returns the exit status.
    fn una_main(&mut self) -> Result<(FuncId, Context), CodegenError> {
        let mut una_main = self.module.make_signature();
        una_main.returns.push(AbiParam::new(types::I64));
        let una_main_id = self
            .module
            .declare_function("una_main", Linkage::Local, &una_main)
            .map_err(internal)?;
        let mut context = self.module.make_context();
        context.func.signature = una_main;
        context.func.name = UserFuncName::user(0, una_main_id.as_u32());
        Ok((una_main_id, context))
    }

    /// A host instance for each capability `function` uses (`spec/11 §2`), which it takes after
    /// its parameters.
    fn instances(
        &mut self,
        builder: &mut FunctionBuilder<'_>,
        function: &Fun,
    ) -> Result<Vec<ir::Value>, CodegenError> {
        let mut instances = Vec::new();
        for need in &function.uses {
            let name = self.bytes(&need.capability)?;
            let name = self.module.declare_data_in_func(name, builder.func);
            let address = builder.ins().symbol_value(types::I64, name);
            let len = i64::try_from(need.capability.len()).map_err(internal)?;
            let len = builder.ins().iconst(types::I64, len);
            let text = self.runtime_call(builder, "una_rt_text_literal", &[address, len])?;
            let instance = self.runtime_call(builder, "una_rt_host_instance", &[text])?;
            instances.push(instance);
        }
        Ok(instances)
    }

    /// Releases each of `values`.
    fn release_all(
        &mut self,
        builder: &mut FunctionBuilder<'_>,
        values: &[ir::Value],
    ) -> Result<(), CodegenError> {
        for &value in values {
            self.runtime_call(builder, "una_rt_release", &[value])?;
        }
        Ok(())
    }

    /// A block of `una_main` that takes a failure, which [`Emitter::report_failure`] fills
    /// once every branch to it is emitted.
    fn failing(builder: &mut FunctionBuilder<'_>) -> ir::Block {
        let failing = builder.create_block();
        builder.append_block_param(failing, types::I64);
        failing
    }

    /// Fills and seals `failing`: it reports the failure it is given (U6001) and returns 1.
    fn report_failure(
        &mut self,
        builder: &mut FunctionBuilder<'_>,
        failing: ir::Block,
    ) -> Result<(), CodegenError> {
        builder.switch_to_block(failing);
        builder.seal_block(failing);
        let value = *builder
            .block_params(failing)
            .first()
            .ok_or_else(|| internal("the failure lost its value"))?;
        let report = *self
            .runtime
            .get("una_rt_main_failed")
            .ok_or_else(|| internal("the runtime lacks `una_rt_main_failed`"))?;
        let report = self.module.declare_func_in_func(report, builder.func);
        builder.ins().call(report, &[value]);
        let one = builder.ins().iconst(types::I64, 1);
        builder.ins().return_(&[one]);
        Ok(())
    }

    /// The C `main`, which calls `una_rt_start` of the runtime with the process arguments, the
    /// program's description and `una_main`.
    fn c_main(&mut self, una_main_id: FuncId, meta: &str) -> Result<(), CodegenError> {
        let pointer = self.module.target_config().pointer_type();
        let call_conv = self.module.target_config().default_call_conv;
        let config = self.module.target_config();
        let meta_id = self.bytes(meta)?;
        let mut start = self.module.make_signature();
        start.params.push(AbiParam::new(types::I32));
        for _ in 0..4 {
            start.params.push(AbiParam::new(pointer));
        }
        start.returns.push(AbiParam::new(types::I32));
        let start = self
            .module
            .declare_function("una_rt_start", Linkage::Import, &start)
            .map_err(internal)?;
        let mut c_main = ir::Signature::new(call_conv);
        c_main.params.push(AbiParam::new(types::I32));
        c_main.params.push(AbiParam::new(pointer));
        c_main.returns.push(AbiParam::new(types::I32));
        let c_main_id = self
            .module
            .declare_function("main", Linkage::Export, &c_main)
            .map_err(internal)?;
        let mut context = self.module.make_context();
        context.func.signature = c_main;
        context.func.name = UserFuncName::user(0, c_main_id.as_u32());
        {
            let mut builder_context = FunctionBuilderContext::new();
            let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
            let block = builder.create_block();
            builder.append_block_params_for_function_params(block);
            builder.switch_to_block(block);
            builder.seal_block(block);
            let params = builder.block_params(block).to_vec();
            let (Some(&argc), Some(&argv)) = (params.first(), params.get(1)) else {
                return Err(internal("`main` lost its parameters"));
            };
            let meta_value = self.module.declare_data_in_func(meta_id, builder.func);
            let meta_address = builder.ins().symbol_value(pointer, meta_value);
            let meta_len = builder
                .ins()
                .iconst(pointer, i64::try_from(meta.len()).map_err(internal)?);
            let una_main_address = abi::address_of(&mut self.module, &mut builder, una_main_id)?;
            if self.http {
                self.runtime_call(&mut builder, "una_rt_http_enable", &[])?;
            }
            if self.serve {
                self.runtime_call(&mut builder, "una_rt_serve_enable", &[])?;
            }
            let start_ref = self.module.declare_func_in_func(start, builder.func);
            let call = builder.ins().call(
                start_ref,
                &[argc, argv, meta_address, meta_len, una_main_address],
            );
            let status = builder.inst_results(call).to_vec();
            builder.ins().return_(&status);
            builder.finalize(config);
        }
        self.define(c_main_id, &mut context)
    }

    /// Calls the runtime function `name` in `builder`'s function; its result, or 0 when it has
    /// none.
    fn runtime_call(
        &mut self,
        builder: &mut FunctionBuilder<'_>,
        name: &str,
        args: &[ir::Value],
    ) -> Result<ir::Value, CodegenError> {
        let id = *self
            .runtime
            .get(name)
            .ok_or_else(|| internal(format!("the runtime lacks `{name}`")))?;
        let callee = self.module.declare_func_in_func(id, builder.func);
        let call = builder.ins().call(callee, args);
        Ok(match builder.inst_results(call).first() {
            Some(&value) => value,
            None => builder.ins().iconst(types::I64, 0),
        })
    }

    fn define(&mut self, id: FuncId, context: &mut Context) -> Result<(), CodegenError> {
        self.module
            .define_function(id, context)
            .map_err(|error| internal(format!("{error:?}")))?;
        // `spec/27 §4` rule 1 (#1152): the frame the compiler laid out, read before the context
        // is cleared; a function whose layout is not stated makes the bound unknown.
        let below_fp = context
            .compiled_code()
            .and_then(|code| code.buffer.frame_layout())
            .map(|layout| layout.frame_to_fp_offset);
        self.frames.count(below_fp);
        self.module.clear_context(context);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{RUNTIME, RUNTIME_PAIRS};
    use super::{isa_for, musl};
    use cranelift_codegen::Context;
    use cranelift_codegen::ir::{AbiParam, InstBuilder, UserFuncName, types};
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
    use cranelift_module::{DataDescription, Linkage, Module, default_libcall_names};
    use cranelift_object::{ObjectBuilder, ObjectModule};
    use target_lexicon::Triple;

    /// An object with each form the generated code takes (`Emitter`): an exported `main` that
    /// calls an imported runtime function, takes a local function's address and a local data
    /// object's address, and a data object holding a function pointer, compiled for `triple`
    /// with the flags of `isa`.
    fn object_for(triple: &str) -> Vec<u8> {
        let triple: Triple = triple.parse().unwrap();
        let builder =
            ObjectBuilder::new(isa_for(triple).unwrap(), "una", default_libcall_names()).unwrap();
        let mut module = ObjectModule::new(builder);
        let mut word = module.make_signature();
        word.params.push(AbiParam::new(types::I64));
        word.returns.push(AbiParam::new(types::I64));
        let import = module
            .declare_function("una_rt_retain", Linkage::Import, &word)
            .unwrap();
        let local = module
            .declare_function("una_local", Linkage::Local, &word)
            .unwrap();
        let main = module
            .declare_function("main", Linkage::Export, &word)
            .unwrap();
        let data = module
            .declare_data("una_meta", Linkage::Local, false, false)
            .unwrap();
        let mut description = DataDescription::new();
        description.define_zeroinit(16);
        // Through the guard of every function address (ADR 0107 rule 6, #3377, L7).
        let reference = super::abi::address_in_data(&mut module, local, &mut description).unwrap();
        description.write_function_addr(8, reference);
        module.define_data(data, &description).unwrap();
        let mut context = Context::new();
        let mut functions = FunctionBuilderContext::new();
        for (id, calls) in [(local, false), (main, true)] {
            context.func.signature = word.clone();
            context.func.name = UserFuncName::user(0, id.as_u32());
            {
                let mut builder = FunctionBuilder::new(&mut context.func, &mut functions);
                let block = builder.create_block();
                builder.append_block_params_for_function_params(block);
                builder.switch_to_block(block);
                builder.seal_block(block);
                let argument = builder.block_params(block)[0];
                let result = if calls {
                    let callee = module.declare_func_in_func(import, builder.func);
                    let call = builder.ins().call(callee, &[argument]);
                    let value = builder.inst_results(call)[0];
                    let global = module.declare_data_in_func(data, builder.func);
                    let address = builder.ins().symbol_value(types::I64, global);
                    let code = module.declare_func_in_func(local, builder.func);
                    let function = builder.ins().func_addr(types::I64, code);
                    let sum = builder.ins().iadd(value, address);
                    builder.ins().iadd(sum, function)
                } else {
                    builder.ins().iadd_imm_s(argument, 1)
                };
                builder.ins().return_(&[result]);
                builder.finalize(module.target_config());
            }
            module.define_function(id, &mut context).unwrap();
            module.clear_context(&mut context);
        }
        module.finish().emit().unwrap()
    }

    /// ADR 0124 rule 16: on Linux Cranelift compiles for the musl triple, and that changes no
    /// byte of the object it writes, so the executables the system `cc` links until the
    /// internal linker does stay the same; on macOS the triple stays the host's. Code
    /// generation compiles for the host only; the pair compared is the host's. (The test build
    /// has the x86-64 and aarch64 backends too, for the tests of ADR 0107 rule 6 below.)
    #[test]
    fn the_musl_triple_changes_no_byte_of_the_object() {
        {
            let arch = Triple::host().architecture;
            let gnu = object_for(&format!("{arch}-unknown-linux-gnu"));
            let musl_object = object_for(&format!("{arch}-unknown-linux-musl"));
            assert!(gnu.starts_with(b"\x7fELF"), "{arch}");
            assert_eq!(gnu, musl_object, "{arch}");
        }
        let linux: Triple = "x86_64-unknown-linux-gnu".parse().unwrap();
        assert_eq!(musl(linux).to_string(), "x86_64-unknown-linux-musl");
        let linux: Triple = "aarch64-unknown-linux-gnu".parse().unwrap();
        assert_eq!(musl(linux).to_string(), "aarch64-unknown-linux-musl");
        let mac: Triple = "aarch64-apple-darwin".parse().unwrap();
        assert_eq!(musl(mac).to_string(), "aarch64-apple-darwin");
        if cfg!(not(target_os = "linux")) {
            assert_eq!(super::code_triple(), Triple::host());
        }
    }

    /// The frame layout of a function of the host's instruction set that holds a stack slot of
    /// `slot` bytes and calls an import with `args` words: Cranelift's distance from the frame
    /// pointer to the stack pointer, which [`super::FrameBound`] reads (#1152).
    fn frame_below_fp(slot: u32, args: usize) -> Option<u32> {
        use cranelift_codegen::ir::{StackSlotData, StackSlotKind};
        let builder =
            ObjectBuilder::new(super::isa().unwrap(), "una", default_libcall_names()).unwrap();
        let mut module = ObjectModule::new(builder);
        let mut callee = module.make_signature();
        for _ in 0..args {
            callee.params.push(AbiParam::new(types::I64));
        }
        callee.returns.push(AbiParam::new(types::I64));
        let import = module
            .declare_function("una_rt_retain", Linkage::Import, &callee)
            .unwrap();
        let mut word = module.make_signature();
        word.params.push(AbiParam::new(types::I64));
        word.returns.push(AbiParam::new(types::I64));
        let local = module
            .declare_function("una_local", Linkage::Local, &word)
            .unwrap();
        let mut context = Context::new();
        context.func.signature = word;
        context.func.name = UserFuncName::user(0, local.as_u32());
        let mut functions = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut context.func, &mut functions);
            let block = builder.create_block();
            builder.append_block_params_for_function_params(block);
            builder.switch_to_block(block);
            builder.seal_block(block);
            let mut argument = builder.block_params(block)[0];
            // The slot's address escapes to the call, so the slot stays in the frame.
            if slot > 0 {
                let slot = builder.create_sized_stack_slot(StackSlotData::new(
                    StackSlotKind::ExplicitSlot,
                    slot,
                    3,
                ));
                argument = builder.ins().stack_addr(types::I64, slot, 0);
            }
            let callee = module.declare_func_in_func(import, builder.func);
            let call = builder.ins().call(callee, &vec![argument; args]);
            let value = builder.inst_results(call)[0];
            builder.ins().return_(&[value]);
            builder.finalize(module.target_config());
        }
        module.define_function(local, &mut context).unwrap();
        context
            .compiled_code()
            .and_then(|code| code.buffer.frame_layout())
            .map(|layout| layout.frame_to_fp_offset)
    }

    /// The frame bound reads a layout for every function, and the layout grows with the
    /// function's stack slots and with the words its calls pass on the stack, so a bound over
    /// every compiled function covers them (`spec/27 §4` rule 1, #1152).
    #[test]
    fn the_frame_layout_covers_stack_slots_and_outgoing_arguments() {
        let plain = frame_below_fp(0, 1).unwrap();
        let slotted = frame_below_fp(4096, 1).unwrap();
        assert!(slotted >= plain + 4096, "{plain} {slotted}");
        // Twenty words: more than either target passes in registers.
        let spilled = frame_below_fp(0, 20).unwrap();
        assert!(spilled >= plain + 8 * 8, "{plain} {spilled}");
    }

    /// The bound is the largest frame plus linkage and alignment, rounded up to 16 bytes; it is
    /// unknown for good once one frame is, and over [`super::MAX_FRAME_BOUND`] it is none.
    #[test]
    fn the_frame_bound_is_the_largest_frame_or_none() {
        let mut bound = super::FrameBound::new();
        assert_eq!(bound.bytes(), Some(32));
        bound.count(Some(100));
        bound.count(Some(40));
        assert_eq!(bound.bytes(), Some(144));
        bound.count(Some(super::MAX_FRAME_BOUND - 32));
        assert_eq!(bound.bytes(), Some(super::MAX_FRAME_BOUND));
        bound.count(Some(super::MAX_FRAME_BOUND - 31));
        assert_eq!(bound.bytes(), None);
        let mut unknown = super::FrameBound::new();
        unknown.count(Some(100));
        unknown.count(None);
        unknown.count(Some(10));
        assert_eq!(unknown.bytes(), None);
        let mut huge = super::FrameBound::new();
        huge.count(Some(u32::MAX));
        assert_eq!(huge.bytes(), None);
    }

    /// Each runtime function that the generated code imports is defined in the runtime's FFI
    /// module (`crates/una-rt/src/ffi.rs`), in its table of entry points (`exported!`) or as a
    /// function of its own, and takes as many words as it gives it: a word more or less would
    /// link and then read the wrong words (#815). A function of `RUNTIME_PAIRS` returns the
    /// runtime's pair of words.
    #[test]
    fn the_imported_runtime_functions_take_the_words_the_runtime_exports() {
        let ffi = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../una-rt/src/ffi.rs"),
        )
        .unwrap_or_default();
        // The parameters after `start`, up to the closing parenthesis: their count.
        let arity = |start: usize| {
            let rest = ffi.get(start..).unwrap_or_default();
            let params = rest.split(')').next().unwrap_or_default();
            params
                .split(',')
                .filter(|param| !param.trim().is_empty())
                .count()
        };
        let pairs = RUNTIME_PAIRS
            .iter()
            .map(|&(name, params)| (name, params, true));
        for (name, params, _) in RUNTIME.iter().copied().chain(pairs) {
            let entry = format!("\n    {name} => ");
            let function = format!("fn {name}(");
            let found = if let Some(at) = ffi.find(&entry) {
                let line = ffi.get(at..).unwrap_or_default();
                line.find(", (").map(|open| arity(at + open + 3))
            } else {
                ffi.find(&function).map(|at| arity(at + function.len()))
            };
            assert_eq!(found, Some(params), "{name}");
        }
        // A function of two words returns the runtime's `#[repr(C)]` pair, never one word.
        for &(name, _) in RUNTIME_PAIRS {
            let function = format!("fn {name}(");
            let header = ffi
                .find(&function)
                .and_then(|at| ffi.get(at..))
                .and_then(|rest| rest.split('{').next())
                .unwrap_or_default();
            assert!(header.contains(") -> AtRead"), "{name}: {header}");
        }
    }

    /// The triples the entries of ADR 0107 rule 6 are compiled for (#3377): x86-64 and aarch64,
    /// Linux with glibc and musl (`code_triple`), macOS and Windows.
    const TRIPLES: &[&str] = &[
        "x86_64-unknown-linux-gnu",
        "x86_64-unknown-linux-musl",
        "x86_64-apple-darwin",
        "x86_64-pc-windows-msvc",
        "aarch64-apple-darwin",
        "aarch64-unknown-linux-musl",
    ];

    /// A module for `triple`, with the flags of `isa_for`.
    fn module_for(triple: &str) -> ObjectModule {
        let builder = ObjectBuilder::new(
            isa_for(triple.parse().unwrap()).unwrap(),
            "una",
            default_libcall_names(),
        )
        .unwrap();
        ObjectModule::new(builder)
    }

    /// Defines `entry` of `params` parameters as a function that returns its parameters as its
    /// results, through the production shape: `[0, p.., 0]` in registers, or stored through
    /// the slot. With `disasm`, the vcode of the definition.
    fn define_entry(
        module: &mut ObjectModule,
        entry: super::abi::Entry,
        params: usize,
        disasm: bool,
    ) -> Result<String, String> {
        use cranelift_codegen::ir::MemFlagsData;
        let id = entry.defined();
        let mut context = Context::new();
        context.set_disasm(disasm);
        context.func.signature = module
            .declarations()
            .get_function_decl(id)
            .signature
            .clone();
        context.func.name = UserFuncName::user(0, id.as_u32());
        let mut functions = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut context.func, &mut functions);
            let block = builder.create_block();
            builder.append_block_params_for_function_params(block);
            builder.switch_to_block(block);
            builder.seal_block(block);
            let mut values = builder.block_params(block).to_vec();
            let zero = builder.ins().iconst(types::I64, 0);
            match entry.shape() {
                super::abi::Shape::Sret => {
                    let slot = values.remove(0);
                    assert_eq!(values.len(), params);
                    builder.ins().store(MemFlagsData::trusted(), zero, slot, 0);
                    for index in 0..entry.items() {
                        let value = values[index % params];
                        let at = super::abi::offset(index + 1).unwrap();
                        builder
                            .ins()
                            .store(MemFlagsData::trusted(), value, slot, at);
                    }
                    builder.ins().return_(&[]);
                }
                _ => {
                    let mut slots = vec![zero];
                    slots.extend((0..entry.items()).map(|index| values[index % params]));
                    slots.push(zero);
                    builder.ins().return_(&slots);
                }
            }
            builder.finalize(module.target_config());
        }
        module
            .define_function(id, &mut context)
            .map_err(|error| format!("{error:?}"))?;
        let vcode = context
            .compiled_code()
            .and_then(|code| code.vcode.clone())
            .unwrap_or_default();
        module.clear_context(&mut context);
        Ok(vcode)
    }

    /// Defines a default-convention `caller(x) -> i64` that calls `entry` with `params` copies
    /// of `x` through `abi::Entry::call`, and returns the first result on success, the payload
    /// on failure.
    fn define_caller(module: &mut ObjectModule, entry: super::abi::Entry, params: usize) {
        let mut word = module.make_signature();
        word.params.push(AbiParam::new(types::I64));
        word.returns.push(AbiParam::new(types::I64));
        let caller = module
            .declare_function("caller", Linkage::Export, &word)
            .unwrap();
        let mut context = Context::new();
        context.func.signature = word;
        context.func.name = UserFuncName::user(0, caller.as_u32());
        let mut functions = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut context.func, &mut functions);
            let block = builder.create_block();
            builder.append_block_params_for_function_params(block);
            builder.switch_to_block(block);
            builder.seal_block(block);
            let x = builder.block_params(block)[0];
            let mut slot = None;
            let called = entry
                .call(module, &mut builder, &vec![x; params], &mut slot)
                .unwrap();
            let super::abi::Called::Items {
                tag,
                items,
                payload,
            } = called
            else {
                panic!("a multiple-result entry gave one word");
            };
            assert_eq!(items.len(), entry.items());
            let ok = builder.create_block();
            let failed = builder.create_block();
            builder.ins().brif(tag, failed, &[], ok, &[]);
            builder.switch_to_block(ok);
            builder.seal_block(ok);
            builder.ins().return_(&[items[0]]);
            builder.switch_to_block(failed);
            builder.seal_block(failed);
            builder.ins().return_(&[payload]);
            builder.finalize(module.target_config());
        }
        module.define_function(caller, &mut context).unwrap();
        module.clear_context(&mut context);
    }

    /// Plan 2.6 test 1 (#3377, Q1): entries of 3, 4 and 6 slots take `CallConv::Tail` and
    /// compile, with a default-convention caller that branches on the tag, for x86-64 and
    /// aarch64, Linux (glibc and musl), macOS and Windows.
    #[test]
    fn multi_results_compile_for_every_target() {
        for triple in TRIPLES {
            for slots in [3_usize, 4, 6] {
                let mut module = module_for(triple);
                let entry =
                    super::abi::Entry::declare(&mut module, "callee", 2, &vec![types::I64; slots])
                        .unwrap();
                assert_eq!(entry.shape(), super::abi::Shape::Regs, "{triple} {slots}");
                assert_eq!(entry.items(), slots - 2);
                define_entry(&mut module, entry, 2, false)
                    .unwrap_or_else(|error| panic!("{triple} {slots}: {error}"));
                define_caller(&mut module, entry, 2);
                assert!(!module.finish().emit().unwrap().is_empty());
            }
        }
    }

    /// Plan 2.6 test 2 (#3377, Q1): 7 and 9 slots take an explicit `StructReturn` on the default
    /// convention, which compiles on every target, the slot's address arriving in the register
    /// of the target's convention.
    #[test]
    fn overflow_takes_struct_return() {
        for triple in TRIPLES {
            for slots in [7_usize, 9] {
                let mut module = module_for(triple);
                let entry =
                    super::abi::Entry::declare(&mut module, "callee", 4, &vec![types::I64; slots])
                        .unwrap();
                assert_eq!(entry.shape(), super::abi::Shape::Sret, "{triple} {slots}");
                let vcode = define_entry(&mut module, entry, 4, true)
                    .unwrap_or_else(|error| panic!("{triple} {slots}: {error}"));
                let register = if triple.starts_with("aarch64") {
                    "x8"
                } else if triple.contains("windows") {
                    "%rcx"
                } else {
                    "%rdi"
                };
                assert!(vcode.contains(register), "{triple} {slots}:\n{vcode}");
                define_caller(&mut module, entry, 4);
                assert!(!module.finish().emit().unwrap().is_empty());
            }
        }
    }

    /// Plan 2.6 test 3 (#3377): three results on the default convention are refused on x86-64,
    /// which returns two integers in registers, as long as the implicit-sret flag stays unset:
    /// the hazard that `CallConv::Tail` and the explicit `StructReturn` avoid. The one
    /// signature built by hand, on purpose.
    #[test]
    fn three_results_on_the_default_convention_are_refused_on_x86_64() {
        for triple in TRIPLES.iter().filter(|triple| triple.starts_with("x86_64")) {
            let mut module = module_for(triple);
            let mut signature = module.make_signature();
            for _ in 0..3 {
                signature.returns.push(AbiParam::new(types::I64));
            }
            let id = module
                .declare_function("three", Linkage::Local, &signature)
                .unwrap();
            let mut context = Context::new();
            context.func.signature = signature;
            context.func.name = UserFuncName::user(0, id.as_u32());
            let mut functions = FunctionBuilderContext::new();
            {
                let mut builder = FunctionBuilder::new(&mut context.func, &mut functions);
                let block = builder.create_block();
                builder.switch_to_block(block);
                builder.seal_block(block);
                let zero = builder.ins().iconst(types::I64, 0);
                builder.ins().return_(&[zero, zero, zero]);
                builder.finalize(module.target_config());
            }
            let refused = module.define_function(id, &mut context).unwrap_err();
            assert!(
                format!("{refused:?}").contains("Too many return values"),
                "{triple}: {refused:?}"
            );
        }
    }

    /// Plan 2.6 test 4 (#3377, Q1): `enable_multi_ret_implicit_sret` and
    /// `enable_llvm_abi_extensions` stay unset on every instruction set `isa_for` makes, so no
    /// signature Rust calls ever changes shape behind the backend.
    #[test]
    fn isa_flags_stay_unset() {
        for triple in TRIPLES {
            let isa = isa_for(triple.parse().unwrap()).unwrap();
            assert!(!isa.flags().enable_multi_ret_implicit_sret(), "{triple}");
            assert!(!isa.flags().enable_llvm_abi_extensions(), "{triple}");
        }
    }

    /// Plan 2.6 test 5 (#3377): the capacity `entry_shape` assumes holds in this Cranelift: six
    /// slots compile in registers on aarch64, where a `Tail` signature of seven is refused, and
    /// eight compile on x86-64. A Cranelift update that changes either fails here.
    #[test]
    fn tail_capacity_is_what_entry_shape_assumes() {
        use cranelift_codegen::isa::CallConv;
        assert_eq!(super::abi::CAPACITY, 6);
        let tail = |triple: &str, returns: usize| {
            let mut module = module_for(triple);
            let mut signature = cranelift_codegen::ir::Signature::new(CallConv::Tail);
            for _ in 0..returns {
                signature.returns.push(AbiParam::new(types::I64));
            }
            let id = module
                .declare_function("tail", Linkage::Local, &signature)
                .unwrap();
            let mut context = Context::new();
            context.func.signature = signature;
            context.func.name = UserFuncName::user(0, id.as_u32());
            let mut functions = FunctionBuilderContext::new();
            {
                let mut builder = FunctionBuilder::new(&mut context.func, &mut functions);
                let block = builder.create_block();
                builder.switch_to_block(block);
                builder.seal_block(block);
                let zero = builder.ins().iconst(types::I64, 0);
                builder.ins().return_(&vec![zero; returns]);
                builder.finalize(module.target_config());
            }
            module.define_function(id, &mut context).is_ok()
        };
        for triple in ["aarch64-apple-darwin", "aarch64-unknown-linux-musl"] {
            let mut module = module_for(triple);
            let entry =
                super::abi::Entry::declare(&mut module, "six", 2, &[types::I64; 6]).unwrap();
            assert_eq!(entry.shape(), super::abi::Shape::Regs);
            define_entry(&mut module, entry, 2, false).unwrap();
            assert!(!tail(triple, 7), "{triple}: a Tail of 7 results compiled");
        }
        for triple in TRIPLES.iter().filter(|triple| triple.starts_with("x86_64")) {
            assert!(tail(triple, 8), "{triple}: a Tail of 8 results was refused");
        }
    }

    /// Plan 2.6 test 7 (#3377, ABI M3): for 1 to 32 slots, `entry_shape` never builds a
    /// signature Cranelift panics on, `Tail` with a `StructReturn` or a `StructReturn` with
    /// results, and the shape read back from the signature is the one it was built for.
    #[test]
    fn entry_shape_never_builds_a_panicking_signature() {
        use super::abi::{Shape, entry_shape, shape_of, signature};
        use cranelift_codegen::isa::CallConv;
        for default in [
            CallConv::SystemV,
            CallConv::WindowsFastcall,
            CallConv::AppleAarch64,
        ] {
            for slots in 1..=32_usize {
                let shape = entry_shape(&vec![types::I64; slots]);
                let expected = match slots {
                    0..=2 => Shape::Pair,
                    3..=6 => Shape::Regs,
                    _ => Shape::Sret,
                };
                assert_eq!(shape, expected, "{slots}");
                let count = if shape == Shape::Pair { 2 } else { slots };
                let built = signature(default, shape, 3, count);
                let sret = built.uses_struct_return_param();
                assert!(!(sret && built.call_conv == CallConv::Tail), "{slots}");
                assert!(!(sret && !built.returns.is_empty()), "{slots}");
                assert!(built.returns.len() <= super::abi::CAPACITY, "{slots}");
                assert_eq!(shape_of(&built, default), Some(shape), "{slots}");
            }
        }
    }

    /// Plan 2.3 guard 2 (#3377, ABI M3, L7): the address of a function's code is taken only of
    /// a default-convention declaration without a `StructReturn`, in code and in data alike; an
    /// entry of another shape is an internal error, in release builds too.
    #[test]
    fn only_default_convention_code_has_its_address_taken() {
        let mut module = module_for("aarch64-apple-darwin");
        let regs = super::abi::Entry::declare(&mut module, "regs", 1, &[types::I64; 4]).unwrap();
        let sret = super::abi::Entry::declare(&mut module, "sret", 1, &[types::I64; 8]).unwrap();
        let pair = super::abi::Entry::declare(&mut module, "pair", 1, &[]).unwrap();
        assert!(super::abi::addressable(&module, pair.defined()).is_ok());
        for refused in [regs, sret] {
            let error = super::abi::addressable(&module, refused.defined()).unwrap_err();
            assert!(
                matches!(error, super::CodegenError::Internal(_)),
                "{error:?}"
            );
            let mut description = DataDescription::new();
            description.define_zeroinit(8);
            assert!(
                super::abi::address_in_data(&mut module, refused.defined(), &mut description)
                    .is_err()
            );
        }
    }

    /// The body of `function` returning the tuple `(p0, .., p{k-2}, k)` of its `edits`
    /// parameters, then an integer, compiled with `shape` and `items` as a marked function's.
    fn compile_marked(edits: usize, shape: super::abi::Shape) -> Result<(), super::CodegenError> {
        use una_core::{Atom, Base, Bound, Expr, Label, Rhs};
        let mut sources = una_syntax::SourceDb::new();
        let span = una_syntax::Span::new(sources.add("marked.una", b""), 0, 0);
        let int = una_core::Type::Base {
            base: Base::Int,
            refinements: Vec::new(),
            label: Label::public(),
        };
        let params: Vec<(String, una_core::Type)> =
            (0..edits).map(|i| (format!("p{i}"), int.clone())).collect();
        let mut items: Vec<Atom> = params
            .iter()
            .map(|(name, _)| Atom::Var(name.clone()))
            .collect();
        items.push(Atom::Int("7".to_owned()));
        let result = una_core::Type::Base {
            base: Base::Tuple(vec![int.clone(); edits + 1]),
            refinements: Vec::new(),
            label: Label::public(),
        };
        let body = Expr::Let {
            name: "t".to_owned(),
            ty: result.clone(),
            value: Box::new(Bound::Rhs(Rhs::Tuple(items))),
            body: Box::new(Expr::Atom {
                atom: Atom::Var("t".to_owned()),
                span,
            }),
            span,
            written: false,
        };
        let program = una_core::Program::default();
        let mut emitter = super::Emitter::new(&program, isa_for(super::code_triple())?)?;
        let entry = super::abi::Entry::declare(
            &mut emitter.module,
            "marked",
            edits,
            &vec![types::I64; edits + 3],
        )?;
        emitter.pending.push((
            entry.defined(),
            super::Body {
                this: None,
                constraints: Vec::new(),
                owned: Vec::new(),
                params,
                uses: Vec::new(),
                result: Some(result),
                exact: false,
                shape,
                items: edits + 1,
                word_only: false,
                raw_params: Vec::new(),
                raw_result: None,
                body: &body,
            },
        ));
        emitter.drain()
    }

    /// Plan 5.1 (#3377, ABI M1, M2): a marked body compiles in registers and through the slot,
    /// its slot's address taken before its parameters; a body whose shape disagrees with its
    /// declaration's signature is an internal error, never compiled in another shape.
    #[test]
    fn a_marked_body_compiles_only_in_the_shape_it_was_declared_with() {
        use super::abi::Shape;
        assert_eq!(compile_marked(1, Shape::Regs), Ok(()));
        assert_eq!(compile_marked(3, Shape::Regs), Ok(()));
        assert_eq!(compile_marked(4, Shape::Sret), Ok(()));
        for (edits, wrong) in [(1, Shape::Pair), (1, Shape::Sret), (4, Shape::Regs)] {
            assert!(
                matches!(
                    compile_marked(edits, wrong),
                    Err(super::CodegenError::Internal(_))
                ),
                "{edits} {wrong:?}"
            );
        }
    }

    /// The body of one `Int` parameter `x` that returns `x`, compiled through an entry of
    /// `params` and `slots`, with the raw positions `raw_params` and `raw_result` (P2b of
    /// #3319).
    fn compile_raw(
        params: &[types::Type],
        slots: &[types::Type],
        raw_params: Vec<Option<crate::lower::RawTy>>,
        raw_result: Option<crate::lower::RawTy>,
    ) -> Result<(), super::CodegenError> {
        use una_core::{Atom, Base, Expr, Label};
        let mut sources = una_syntax::SourceDb::new();
        let span = una_syntax::Span::new(sources.add("raw.una", b""), 0, 0);
        let int = una_core::Type::Base {
            base: Base::Int,
            refinements: Vec::new(),
            label: Label::public(),
        };
        let body = Expr::Atom {
            atom: Atom::Var("x".to_owned()),
            span,
        };
        let program = una_core::Program::default();
        let mut emitter = super::Emitter::new(&program, isa_for(super::code_triple())?)?;
        let entry = super::abi::Entry::declare_typed(&mut emitter.module, "raw", params, slots)?;
        emitter.pending.push((
            entry.defined(),
            super::Body {
                this: None,
                constraints: Vec::new(),
                owned: Vec::new(),
                params: vec![("x".to_owned(), int.clone())],
                uses: Vec::new(),
                result: Some(int),
                exact: false,
                shape: entry.shape(),
                items: 0,
                word_only: false,
                raw_params,
                raw_result,
                body: &body,
            },
        ));
        emitter.drain()
    }

    /// Plan 2.1 and A-H1 of #3319 (P2b): a raw entry's positions must match its declared
    /// parameters, and a raw result its `[tag, result, payload]` shape in registers; a
    /// mismatch is an internal error, never compiled in another shape. A raw result slot is
    /// refused outside registers, where the slots are loaded as words.
    #[test]
    fn a_raw_entry_whose_positions_disagree_is_refused_p2b() {
        use crate::lower::RawTy;
        use una_core::IntType;
        let u8_ = RawTy::Int(IntType::U8);
        let word = types::I64;
        // One more raw position than parameters.
        assert!(matches!(
            compile_raw(&[types::I8], &[], vec![Some(u8_), None], None),
            Err(super::CodegenError::Internal(_))
        ));
        // A raw result on the two-word shape.
        assert!(matches!(
            compile_raw(&[word], &[], Vec::new(), Some(u8_)),
            Err(super::CodegenError::Internal(_))
        ));
        // A `[tag, result, payload]` entry with no raw result.
        assert!(matches!(
            compile_raw(&[word], &[word, types::I8, word], Vec::new(), None),
            Err(super::CodegenError::Internal(_))
        ));
        // A raw result slot past the registers.
        let mut module = module_for("aarch64-unknown-linux-gnu");
        let mut slots = vec![word; 8];
        slots[1] = types::I8;
        assert!(matches!(
            super::abi::Entry::declare_typed(&mut module, "sret", &[word], &slots),
            Err(super::CodegenError::Internal(_))
        ));
    }
}
