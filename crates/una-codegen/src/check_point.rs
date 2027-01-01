//! The inline tests of a check point (ADR 0102, amendment of 2026-12-25, items 1, 2, 6 and 7):
//! the one place that emits them, for a call, the return from one and an iteration of a loop.
//!
//! The tests can only say "go on". When one of them fails, the code goes to a block that calls the
//! runtime, having changed nothing, and the runtime evaluates every condition from the start. What
//! the tests read is the thread's record, laid out by [`una_core::check_point`].

use cranelift_codegen::cursor::{Cursor, FuncCursor};
use cranelift_codegen::dominator_tree::DominatorTree;
use cranelift_codegen::flowgraph::ControlFlowGraph;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{Block, Function, InstBuilder, MemFlagsData, Value, types};
use cranelift_codegen::loop_analysis::LoopAnalysis;
use cranelift_frontend::FunctionBuilder;
use una_core::check_point as at;

#[cfg(feature = "check-point-probe")]
pub mod probe;

/// A check point.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Check {
    /// A call, from the stack position that the code tests, and passes to `una_rt_enter` when a
    /// test fails (item 3).
    Enter(Value),
    /// The return from a call (`una_rt_leave`).
    Leave,
    /// An iteration of a loop (`una_rt_budget`).
    Iteration,
}

/// One condition of a check point, which must hold for the code to go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    /// The record is open. Always the first: no address of the record is used before it holds.
    Open,
    /// The thread's attention word is the value last seen.
    Attention,
    /// The call depth is below its limit.
    Depth,
    /// The stack position is not above the task's base, so that the next condition cannot wrap.
    BelowBase,
    /// The stack in use is within what the memory budget was charged for.
    Stack,
    /// The memory in use is within the run's ceiling.
    Memory,
    /// Every cancellation flag is shielded.
    Cancellation,
    /// At least one call is entered.
    Entered,
}

impl Check {
    /// The conditions of the check point, in the order they are tested.
    const fn conditions(self) -> &'static [Condition] {
        use Condition::{Attention, BelowBase, Cancellation, Depth, Entered, Memory, Open, Stack};
        match self {
            Check::Enter(_) => &[
                Open,
                Attention,
                Depth,
                BelowBase,
                Stack,
                Memory,
                Cancellation,
            ],
            Check::Leave => &[Open, Entered],
            Check::Iteration => &[Open, Attention, Memory, Cancellation],
        }
    }
}

/// Ends the current block with the tests of `check` on the record at `hot`: the code goes to
/// `go_on` when every condition holds, with the call depth moved for a call or its return, and to
/// `ask`, where nothing has changed, when one does not. Neither block takes a parameter, but for
/// the `ask` of a call, which this gives one: the stack position to pass to the runtime.
///
/// A path reads the stack pointer once (item 3). When a test fails that comes after the stack's,
/// or is one of them, the parameter is the value tested; when an earlier one fails, nothing has
/// read it yet, and the path reads it then, in a cold block. The two reads are two values that
/// meet in the parameter, so no optimization makes the later path read again, and the path that
/// goes on has no instruction more. O(1) instructions.
pub(crate) fn emit(
    builder: &mut FunctionBuilder<'_>,
    hot: Value,
    check: Check,
    go_on: Block,
    ask: Block,
) {
    emit_conditions(builder, hot, check, check.conditions(), go_on, ask);
}

/// Moves the call that gives the record's address, `hot`, from the function's entry to the last
/// block outside every loop that comes before all of `points`, the blocks where [`emit`] began: an
/// activation that reaches no check point there, as the last call of a recursion, makes no call
/// for it, and no activation makes two. The call takes no argument and reads nothing else, so it
/// gives the same address in either place. O(n log n) in the function's blocks.
pub(crate) fn sink(func: &mut Function, hot: Value, points: &[Block]) {
    let Some(call) = func.dfg.value_def(hot).inst() else {
        return;
    };
    let cfg = ControlFlowGraph::with_function(func);
    let tree = DominatorTree::with_function(func, &cfg);
    let mut loops = LoopAnalysis::new();
    loops.compute(func, &cfg, &tree);
    let mut reached = points.iter().copied().filter(|&at| tree.is_reachable(at));
    let Some(mut block) = reached.next() else {
        return;
    };
    for point in reached {
        while !tree.block_dominates(block, point) {
            let Some(above) = tree.idom(block) else {
                return;
            };
            block = above;
        }
    }
    while loops.innermost_loop(block).is_some() {
        let Some(above) = tree.idom(block) else {
            return;
        };
        block = above;
    }
    // At the start of the block, before any check point in it.
    let mut cursor = FuncCursor::new(func).at_inst(call);
    cursor.remove_inst();
    cursor.goto_first_insertion_point(block);
    cursor.insert_inst(call);
}

/// [`emit`] with the conditions given, so that a test can build the code without one of them.
fn emit_conditions(
    builder: &mut FunctionBuilder<'_>,
    hot: Value,
    check: Check,
    conditions: &[Condition],
    go_on: Block,
    ask: Block,
) {
    builder.set_cold_block(ask);
    // For a call: the position, and the block of the paths that have not read it.
    let unread = match check {
        Check::Enter(position) => {
            builder.append_block_param(ask, types::I64);
            let unread = builder.create_block();
            builder.set_cold_block(unread);
            Some((position, unread))
        }
        Check::Leave | Check::Iteration => None,
    };
    let mut read = false;
    for &condition in conditions {
        read |= matches!(condition, Condition::BelowBase | Condition::Stack);
        let holds = holds(builder, hot, check, condition);
        let next = builder.create_block();
        match unread {
            Some((position, _)) if read => {
                builder
                    .ins()
                    .brif(holds, next, &[], ask, &[position.into()]);
            }
            Some((_, unread)) => {
                builder.ins().brif(holds, next, &[], unread, &[]);
            }
            None => {
                builder.ins().brif(holds, next, &[], ask, &[]);
            }
        }
        builder.switch_to_block(next);
    }
    let step = match check {
        Check::Enter(_) => 1,
        Check::Leave => -1,
        Check::Iteration => 0,
    };
    if step != 0 {
        let depth = field(builder, hot, at::DEPTH);
        let depth = builder.ins().iadd_imm_s(depth, step);
        builder.ins().store(flags(), depth, hot, at::DEPTH);
    }
    builder.ins().jump(go_on, &[]);
    if let Some((_, unread)) = unread {
        builder.switch_to_block(unread);
        let position = builder.ins().get_stack_pointer(types::I64);
        builder.ins().jump(ask, &[position.into()]);
    }
}

/// A value that is not 0 when `condition` holds. Every comparison is unsigned, on 64 bits.
fn holds(
    builder: &mut FunctionBuilder<'_>,
    hot: Value,
    check: Check,
    condition: Condition,
) -> Value {
    match condition {
        Condition::Open => field(builder, hot, at::OPEN),
        Condition::Attention => {
            let word = shared(builder, hot, at::ATTENTION);
            let seen = field(builder, hot, at::SEEN);
            builder.ins().icmp(IntCC::Equal, word, seen)
        }
        Condition::Depth => {
            let depth = field(builder, hot, at::DEPTH);
            let most = field(builder, hot, at::MAX_DEPTH);
            builder.ins().icmp(IntCC::UnsignedLessThan, depth, most)
        }
        Condition::BelowBase | Condition::Stack => {
            let base = field(builder, hot, at::STACK_BASE);
            // Only a call has a stack position; without one the condition never holds.
            let Check::Enter(position) = check else {
                return builder.ins().iconst(types::I64, 0);
            };
            let (used, most) = if condition == Condition::BelowBase {
                (position, base)
            } else {
                let used = builder.ins().isub(base, position);
                (used, field(builder, hot, at::STACK_CHARGED))
            };
            builder
                .ins()
                .icmp(IntCC::UnsignedLessThanOrEqual, used, most)
        }
        Condition::Memory => {
            let charged = shared(builder, hot, at::CHARGED);
            let most = field(builder, hot, at::MEM_CEILING);
            builder
                .ins()
                .icmp(IntCC::UnsignedLessThanOrEqual, charged, most)
        }
        Condition::Cancellation => {
            let shielded = field(builder, hot, at::SHIELDED);
            let all = field(builder, hot, at::FLAGS);
            builder
                .ins()
                .icmp(IntCC::UnsignedGreaterThanOrEqual, shielded, all)
        }
        Condition::Entered => field(builder, hot, at::DEPTH),
    }
}

/// The flags of an access to the record: it is mapped and aligned, and nothing more is said, so no
/// load is moved before the test that guards it or kept across a call (item 6).
fn flags() -> MemFlagsData {
    MemFlagsData::trusted()
}

/// The field at `offset` of the record.
fn field(builder: &mut FunctionBuilder<'_>, hot: Value, offset: i32) -> Value {
    builder.ins().load(types::I64, flags(), hot, offset)
}

/// The shared word whose address the record holds at `offset`, by an atomic load, which is never
/// merged with another nor moved (item 6).
fn shared(builder: &mut FunctionBuilder<'_>, hot: Value, offset: i32) -> Value {
    let address = field(builder, hot, offset);
    builder.ins().atomic_load(types::I64, flags(), address)
}
