//! The record of a check point (ADR 0102, amendment of 2026-12-25, item 5): what the native runtime
//! and the code it runs agree on. `una-rt` lays its record out by these offsets, which it asserts
//! when it is built, and `una-codegen` reads the record by them.
//!
//! [`RECORD`] names the entry point that gives the record's address. Its name ends in a version of
//! this layout and of the arguments of `una_rt_enter`, `una_rt_enter_raised`, `una_rt_leave` and
//! `una_rt_budget`. A change of either changes the version, here and in the runtime's function of
//! that name, so that a program and a runtime of two versions do not link.

/// The entry point that returns the address of the calling thread's record. The address holds
/// until the thread ends.
pub const RECORD: &str = "una_rt_hot_v1";

/// Not 0 when compiled code may decide a check point itself. It is tested before any other field
/// is read through an address of the record.
pub const OPEN: i32 = 0;
/// The address of the thread's attention word, never null.
pub const ATTENTION: i32 = 8;
/// The attention word's value at the last check point of the runtime.
pub const SEEN: i32 = 16;
/// The call depth: the one field that compiled code writes.
pub const DEPTH: i32 = 24;
/// The greatest call depth.
pub const MAX_DEPTH: i32 = 32;
/// The stack position where the task's code began.
pub const STACK_BASE: i32 = 40;
/// The bytes of stack below the base that the memory budget was charged for.
pub const STACK_CHARGED: i32 = 48;
/// The address of the count of the memory in use, never null.
pub const CHARGED: i32 = 56;
/// The most memory that the run may use.
pub const MEM_CEILING: i32 = 64;
/// How many of the task's cancellation flags the operation in progress shields.
pub const SHIELDED: i32 = 72;
/// How many cancellation flags the task has.
pub const FLAGS: i32 = 80;
/// Where the fields that only the runtime reads start.
pub const RUNTIME_ONLY: i32 = 88;
/// The record's size: 17 words of 64 bits.
pub const SIZE: usize = 136;
