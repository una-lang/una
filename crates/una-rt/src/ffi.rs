//! The C ABI boundary between compiled Una code and the runtime (ADR 0058). This is the only
//! module of the repository that may use `unsafe`: it exports the functions the generated code
//! calls, which edition 2024 marks `#[unsafe(no_mangle)]`, and it reads what the generated code
//! passes by pointer. Every `unsafe` block states why it holds; everything else is in
//! [`crate::runtime`] and [`crate::values`], in safe Rust.
//!
//! Values cross the boundary as words (`i64`), as [`crate::values`] describes them.

use std::ffi::{CStr, c_char, c_int};

use crate::{decimal, driver, generic, host, json, runtime, serve, tasks, values};

/// Counts a call of the entry point `$name` in a debug build, in a counter of its own
/// (`values::counters`, #1982): one increment, O(1). A release build has no counter and no code.
macro_rules! counted {
    ($name:ident) => {
        #[cfg(debug_assertions)]
        {
            static CALLS: values::counters::Calls = values::counters::Calls::new(stringify!($name));
            CALLS.count();
        }
    };
}

/// The executable's allocator: [`cap::Cap`], which counts the bytes held and enforces the hard
/// ceiling, wrapped to keep the word that compiled code compares with the run's ceiling (ADR 0102,
/// amendment of 2026-12-25, item 4). In a debug build it also keeps the most bytes the process
/// ever held, its high-water mark, and the bytes each thread allocated (ADR 0113, I3), so that the
/// tests check the bound of the copies by counters rather than by sampling.
pub(crate) struct Counted {
    inner: cap::Cap<std::alloc::System>,
    count: &'static crate::charge::Count,
    #[cfg(debug_assertions)]
    peak: std::sync::atomic::AtomicUsize,
}

#[cfg(debug_assertions)]
thread_local! {
    /// The bytes this thread allocated, never decreased by a deallocation. A constant
    /// initializer and no destructor, so reading it in the allocator allocates nothing and is
    /// valid at any point of the thread's life.
    static THREAD_ALLOCATED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Counted {
    /// The wrapper of `inner` that keeps `count`, with no peak yet.
    pub(crate) const fn new(
        inner: cap::Cap<std::alloc::System>,
        count: &'static crate::charge::Count,
    ) -> Counted {
        Counted {
            inner,
            count,
            #[cfg(debug_assertions)]
            peak: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// The allocator it wraps, which counts the bytes held and enforces the ceiling.
    pub(crate) fn inner(&self) -> &cap::Cap<std::alloc::System> {
        &self.inner
    }

    /// The most bytes the process held at any point so far, in a debug build.
    #[cfg(debug_assertions)]
    pub(crate) fn peak(&self) -> usize {
        // A monotone maximum: `Relaxed` suffices, since no other memory is published through it.
        self.peak.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The end of a call that asked the inner allocator for `size` bytes, counted before it: when
    /// it was refused, they are taken back; else the cross-check counts them. O(1), and the exact
    /// reading of the cross-check at most once per SHARE bytes.
    fn asked(&self, size: usize, refused: bool) {
        if refused {
            self.count.sub(crate::charge::allocated(size));
        } else {
            self.count.moved(size, runtime::in_use_now);
            #[cfg(debug_assertions)]
            self.note(size);
        }
    }

    /// The end of a call that gave `size` bytes back to the inner allocator. O(1), as
    /// [`Counted::asked`].
    fn gave_back(&self, size: usize) {
        self.count.sub(crate::charge::released(size));
        self.count.moved(size, runtime::in_use_now);
    }

    /// Records an allocation of `size` bytes that the inner allocator made: the bytes held now,
    /// read after it, raise the peak, and the thread's own count grows. A deallocation on
    /// another thread between the two may hide a peak, so with several threads allocating the
    /// mark is a lower bound; in a quiet phase (ADR 0113, I3) it is exact. While another thread
    /// changes the limit the bytes held are not read, since a read then can be torn (#2151),
    /// and the allocator never waits: the mark stays a lower bound.
    #[cfg(debug_assertions)]
    fn note(&self, size: usize) {
        if let Some(held) = crate::held_now() {
            // A monotone maximum: `Relaxed` suffices, since no other memory is published
            // through it.
            self.peak
                .fetch_max(held, std::sync::atomic::Ordering::Relaxed);
        }
        THREAD_ALLOCATED.with(|bytes| bytes.set(bytes.get().saturating_add(size)));
    }
}

/// The bytes the calling thread allocated so far, in a debug build.
#[cfg(debug_assertions)]
pub(crate) fn thread_allocated() -> usize {
    THREAD_ALLOCATED.with(std::cell::Cell::get)
}

#[cfg(test)]
std::thread_local! {
    /// What a test lambda holds on its task until the task ends: a stand-in for memory the task
    /// keeps, which `sched` swaps and drops with the task's other thread-locals.
    pub(crate) static FILLER: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Exchanges the thread's [`FILLER`] with a parked task's, in tests.
#[cfg(test)]
pub(crate) fn swap_filler(filler: &mut Vec<u8>) {
    FILLER.with(|cell| std::mem::swap(&mut *cell.borrow_mut(), filler));
}

/// Exchanges the thread's count of allocated bytes with a parked task's (`sched`), so that each
/// task's count is its own, as on a thread of its own.
#[cfg(debug_assertions)]
pub(crate) fn swap_thread_allocated(allocated: &mut usize) {
    *allocated = THREAD_ALLOCATED.with(|cell| cell.replace(*allocated));
}

// SAFETY: every method forwards to the same method of `Cap<System>`, a `GlobalAlloc`, with the
// caller's arguments unchanged, so each keeps the contract the caller met for it; around the inner
// call the wrapper only moves counters, with wrapping arithmetic, and allocates nothing itself.
unsafe impl std::alloc::GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        self.count.add(crate::charge::allocated(layout.size()));
        // SAFETY: the caller's `layout` meets `alloc`'s contract, which `Cap::alloc` has too.
        let ptr = unsafe { self.inner.alloc(layout) };
        self.asked(layout.size(), ptr.is_null());
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        self.count.add(crate::charge::allocated(layout.size()));
        // SAFETY: the caller's `layout` meets `alloc_zeroed`'s contract, which `Cap`'s has too.
        let ptr = unsafe { self.inner.alloc_zeroed(layout) };
        self.asked(layout.size(), ptr.is_null());
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        // SAFETY: the caller passes a block this allocator returned with `layout`, and every
        // block this allocator returns is the inner allocator's, so `Cap::dealloc`'s contract
        // holds.
        unsafe { self.inner.dealloc(ptr, layout) }
        self.gave_back(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        // The difference alone is counted: what a growth adds before the inner call, what a
        // shrink gives back after it, and only when it succeeded.
        let growth = new_size.checked_sub(layout.size());
        if let Some(more) = growth {
            self.count.add(crate::charge::allocated(more));
        }
        // SAFETY: the caller passes a block this allocator returned with `layout`, which is the
        // inner allocator's, and a `new_size` that meets `realloc`'s contract, so
        // `Cap::realloc`'s contract holds.
        let moved = unsafe { self.inner.realloc(ptr, layout, new_size) };
        match growth {
            Some(more) => self.asked(more, moved.is_null()),
            None if moved.is_null() => {}
            None => self.gave_back(layout.size().wrapping_sub(new_size)),
        }
        moved
    }
}

/// The address of a compiled lambda, as a closure holds it. Its field is private to this
/// module, so only this module makes one: [`una_rt_closure`], from what the generated code
/// passes, and [`Code::NONE`]. A task's thread receives a copy of it. So no other code of the
/// runtime can put an address into a closure that [`invoke`] would call (ADR 0058, #424).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Code(i64);

impl Code {
    /// No code: [`invoke`] refuses it.
    pub(crate) const NONE: Code = Code(0);

    /// The address as a word, for the generated code that calls a function value itself
    /// (`una_rt_closure_code`).
    pub(crate) fn word(self) -> i64 {
        self.0
    }
}

/// Starts the executable: the generated `main` calls it with the process arguments, the
/// embedded description of the program (`meta`, `meta_len` bytes of UTF-8 JSON) and the
/// compiled `main` of Una (`entry`), and returns its result as the exit code.
///
/// # Safety
///
/// `argv` holds `argc` pointers to NUL-terminated strings, as the C runtime passes them to
/// `main`, and `meta` points to `meta_len` bytes that live for the whole process. `entry` is
/// the compiled `main` that `una build` generated with `meta` (#185): the runtime calls it once,
/// on a thread of its own with the stack `--max-depth` needs, after the grants are checked, and
/// it may call every exported function of this module with the words they expect, which is
/// the contract of the generated code (ADR 0058).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn una_rt_start(
    argc: c_int,
    argv: *const *const c_char,
    meta: *const u8,
    meta_len: usize,
    entry: extern "C" fn() -> i64,
) -> c_int {
    counted!(una_rt_start);
    let count = usize::try_from(argc).unwrap_or(0);
    let mut args = Vec::with_capacity(count);
    // The program name, `argv[0]`, is not an option.
    for index in 1..count {
        // SAFETY: the C runtime passes `argc` valid pointers in `argv`; `index < argc`.
        let pointer = unsafe { *argv.add(index) };
        if pointer.is_null() {
            break;
        }
        // SAFETY: each `argv[i]` is a NUL-terminated string that lives for the whole process.
        let arg = unsafe { CStr::from_ptr(pointer) };
        args.push(arg.to_string_lossy().into_owned());
    }
    // SAFETY: the caller passes `meta_len` bytes at `meta` (this function's contract).
    let meta = unsafe { text(meta, meta_len) }.unwrap_or_default();
    ignore_sigpipe();
    // The kernel variants are chosen once, at start, by the processor (ADR 0120 rule 56).
    dispatched();
    runtime::start(&args, &meta, move || entry())
}

/// `SIGPIPE` and `SIG_IGN`, which are 13 and 1 on the three targets (`aarch64-apple-darwin`,
/// `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`, whose Linux numbers are the
/// generic ones).
const SIGPIPE: c_int = 13;
const SIG_IGN: usize = 1;

unsafe extern "C" {
    /// `signal(2)` of the C library, which every executable links.
    fn signal(signum: c_int, handler: usize) -> usize;
}

/// Ignores `SIGPIPE`, as a Rust program's start does and as `una` does for `una run`: a write
/// to a closed pipe then fails with `EPIPE`, which the runtime reports at the end (exit code 2),
/// after writing the trace, instead of the signal ending the process (#184). The executable's
/// `main` is the generated C `main`, so Rust's start never runs.
fn ignore_sigpipe() {
    // SAFETY: `signal` with a valid signal number and `SIG_IGN` only changes the disposition
    // of `SIGPIPE` for the process; it runs before any thread of the runtime starts.
    unsafe {
        signal(SIGPIPE, SIG_IGN);
    }
}

/// The word of the integer literal of `len` decimal digits at `digits`, with an optional `-`,
/// borrowed: the runtime keeps it for the whole run.
///
/// # Safety
///
/// `digits` points to `len` bytes of the generated code's read-only data, which live for the
/// whole process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn una_rt_int_literal(digits: *const u8, len: usize) -> i64 {
    counted!(una_rt_int_literal);
    // SAFETY: the caller passes `len` bytes at `digits` (this function's contract).
    let text = unsafe { text(digits, len) }.unwrap_or_default();
    values::int_literal(&text)
}

/// The handle of the text literal of `len` UTF-8 bytes at `bytes`, borrowed: the runtime keeps
/// it for the whole run.
///
/// # Safety
///
/// `bytes` points to `len` bytes of the generated code's read-only data, which live for the
/// whole process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn una_rt_text_literal(bytes: *const u8, len: usize) -> i64 {
    counted!(una_rt_text_literal);
    // SAFETY: the caller passes `len` bytes at `bytes` (this function's contract).
    let text = unsafe { text(bytes, len) }.unwrap_or_default();
    values::text_literal(&text)
}

/// Writes the default floating-point environment of the calling thread (ADR 0114 rule 6.4):
/// round to nearest, ties to even, every exception masked, no flush-to-zero and no
/// denormals-are-zero, and on AArch64 no default-NaN mode. One instruction.
pub(crate) fn write_float_environment() {
    #[cfg(target_arch = "x86_64")]
    {
        let mxcsr: u32 = 0x1F80;
        // SAFETY: `ldmxcsr` reads 4 bytes from the address of `mxcsr`, a live local of that
        // size; it writes no memory and touches no stack, and 0x1F80 is the default MXCSR, so
        // no reserved bit is set and no exception can be raised by the load.
        unsafe {
            core::arch::asm!(
                "ldmxcsr [{}]",
                in(reg) &mxcsr,
                options(nostack, readonly, preserves_flags)
            );
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: `msr fpcr` writes the floating-point control register with 0: RMode round to
        // nearest, FZ, DN and AHP off, every trap enable off. It touches no memory.
        unsafe {
            core::arch::asm!("msr fpcr, {}", in(reg) 0_u64, options(nomem, nostack, preserves_flags));
        }
    }
}

/// The operations of `crate::values` that return a word, by word.
macro_rules! exported {
    ($($name:ident => $function:path, ($($arg:ident),*);)*) => {
        $(
            #[doc = concat!("`", stringify!($function), "`, for the generated code.")]
            // A tensor's functions of rank 8 take its site, the tensor and 8 indices and an item.
            #[allow(clippy::too_many_arguments)]
            #[unsafe(no_mangle)]
            pub extern "C" fn $name($($arg: i64),*) -> i64 {
                counted!($name);
                $function($($arg),*)
            }
        )*

        /// Each entry point of the table: its name, its function, its arity, and the function
        /// called on words taken in order from a slice, missing ones 0 (#766: every entry point
        /// is called with words the generated code never passes). Also built with
        /// `--cfg una_fuzz`, for the `words` fuzz target (`fuzz/`), and never otherwise.
        #[cfg(any(test, una_fuzz))]
        #[doc(hidden)]
        pub fn exported_table() -> Vec<(&'static str, &'static str, usize, fn(&[i64]) -> i64)> {
            vec![$(
                (
                    stringify!($name),
                    stringify!($function),
                    0 $(+ { let _ = stringify!($arg); 1 })*,
                    |words: &[i64]| {
                        let next = std::cell::Cell::new(0_usize);
                        let _ = (words, &next);
                        $function($({
                            let _ = stringify!($arg);
                            let at = next.get();
                            next.set(at + 1);
                            words.get(at).copied().unwrap_or(0)
                        }),*)
                    },
                ),
            )*]
        }
    };
}

exported! {
    una_rt_int_add => values::add, (a, b);
    una_rt_int_sub => values::sub, (a, b);
    una_rt_int_mul => values::mul, (a, b);
    una_rt_int_div => values::div, (a, b);
    una_rt_int_mod => values::rem, (a, b);
    una_rt_fault => values::fault_word, (site, kind, detail, amount);
    una_rt_int_fits => values::int_fits, (a, int);
    una_rt_box_i64 => values::box_i64, (value);
    una_rt_box_u64 => values::box_u64, (bits);
    una_rt_int_bits => values::int_bits, (a);
    una_rt_int_neg => values::neg, (a);
    una_rt_int_compare => values::compare, (a, b);
    una_rt_int_text => runtime::int_text, (site, a);
    una_rt_bool_text => values::bool_text, (a);
    una_rt_text_concat => values::concat, (site, a, b);
    una_rt_text_append_owned => values::text_append_owned, (site, t, part);
    una_rt_text_concat_all => values::concat_all, (site, parts);
    una_rt_text_equal => values::text_equal, (a, b);
    una_rt_text_compare => values::text_compare, (a, b);
    una_rt_text_len => values::text_len, (a);
    una_rt_data => values::data, (tag);
    una_rt_list => values::list, ();
    una_rt_map_empty => values::map_empty, ();
    una_rt_field => values::field, (object, index);
    una_rt_take_field => values::take_field, (object, index);
    una_rt_tag => values::tag, (value);
    una_rt_closure_code => closure_code, (value, arity, site);
    una_rt_count => values::count, (list);
    una_rt_list_len => values::list_len, (list);
    una_rt_equal_at => values::equal, (site, a, b);
    una_rt_abs => values::abs, (x);
    una_rt_min => values::min, (a, b);
    una_rt_max => values::max, (a, b);
    una_rt_is_digits => values::is_digits, (t);
    una_rt_starts_with => values::starts_with, (t, prefix);
    una_rt_trim => values::trim, (site, t);
    una_rt_split => values::split, (site, t, on);
    una_rt_join => values::join, (site, parts, separator);
    una_rt_ends_with => values::ends_with, (t, suffix);
    una_rt_contains_text => values::contains_text, (t, part);
    una_rt_find => values::find, (t, text);
    una_rt_replace => values::replace, (site, t, pattern, by);
    una_rt_slice => values::slice, (site, t, start, end);
    una_rt_to_upper => values::to_upper, (site, t);
    una_rt_to_lower => values::to_lower, (site, t);
    una_rt_chars => values::chars, (site, t);
    una_rt_trim_start => values::trim_start, (site, t);
    una_rt_trim_end => values::trim_end, (site, t);
    una_rt_bytes => values::bytes_of, (t);
    una_rt_parse_failure => values::parse_failure, (t);
    una_rt_parse_int => values::parse_int, (t);
    una_rt_f64_literal => values::f64_literal, (bits);
    una_rt_f64_op => values::f64_op, (op, a, b, c);
    una_rt_f64_from_bits => values::f64_from_bits, (bits);
    una_rt_box_f64 => values::box_f64, (bits);
    una_rt_f64_bits => values::f64_bits, (word);
    una_rt_f32_op => values::f32_op, (op, a, b, c);
    una_rt_f32_from_bits => values::f32_from_bits, (bits);
    una_rt_parse_f32 => values::parse_f32, (t);
    una_rt_parse_f64_failure => values::parse_f64_failure, (t);
    una_rt_parse_f64 => values::parse_f64, (t);
    una_rt_as_f64 => values::as_f64, (j);
    una_rt_json_number => values::json_number, (x);
    una_rt_to_int => values::to_int, (t);
    una_rt_is_empty => values::is_empty, (xs);
    una_rt_first => values::first, (xs);
    una_rt_at => values::at, (xs, index);
    una_rt_append => values::append, (site, xs, item);
    una_rt_contains_at => values::contains, (site, xs, item);
    una_rt_set => values::set, (site, xs, index, item);
    una_rt_append_owned => values::append_owned, (site, xs, item);
    una_rt_set_owned => values::set_owned, (site, xs, index, item);
    una_rt_set_list => values::set_list, (site, xs, index, item);
    una_rt_set_owned_list => values::set_owned_list, (site, xs, index, item);
    una_rt_map_len => values::map_len, (map);
    una_rt_map_has => values::map_has, (map, key);
    una_rt_map_get => values::map_get, (map, key);
    una_rt_map_with => values::map_with, (map, key, value);
    una_rt_map_with_owned => values::map_with_owned, (map, key, value);
    una_rt_map_without => values::map_without, (map, key);
    una_rt_map_without_owned => values::map_without_owned, (map, key);
    una_rt_map_list => values::map_list, (map, part);
    una_rt_collection_len => values::collection_len, (c);
    una_rt_seq_empty => values::seq_empty, ();
    una_rt_seq_of => values::seq_of, (xs, stack);
    una_rt_seq_op => values::seq_op, (op, s, item);
    una_rt_seq_op_owned => values::seq_op_owned, (op, s, item);
    una_rt_set_empty => values::set_empty, ();
    una_rt_set_of => values::set_of, (xs);
    una_rt_set_op => values::set_op, (op, s, a, b);
    una_rt_set_op_owned => values::set_op_owned, (op, s, a, b);
    una_rt_priority_empty => values::priority_empty, (highest);
    una_rt_priority_op => values::priority_op, (op, q, item, priority);
    una_rt_priority_op_owned => values::priority_op_owned, (op, q, item, priority);
    una_rt_bit_set_empty => values::bit_set_empty, (site, size);
    una_rt_bit_set_op => values::bit_set_op, (site, op, b, x);
    una_rt_bit_set_op_owned => values::bit_set_op_owned, (site, op, b, x);
    una_rt_hash_empty => values::hash_empty, (site, set);
    una_rt_hash_of_list => values::hash_of_list, (site, set, desc, xs);
    una_rt_hash_map_op => values::hash_map_op, (site, op, desc, m, a, b);
    una_rt_hash_map_op_owned => values::hash_map_op_owned, (site, op, desc, m, a, b);
    una_rt_hash_set_op => values::hash_set_op, (site, op, desc, s, a);
    una_rt_hash_set_op_owned => values::hash_set_op_owned, (site, op, desc, s, a);
    una_rt_reuse => values::reuse, (old, tag);
    una_rt_sum => values::sum, (xs);
    una_rt_generic_compare => generic::compare, (desc, a, b);
    una_rt_generic_equal_at => generic::equal, (site, desc, a, b);
    una_rt_generic_to_int => generic::to_int, (desc, x);
    una_rt_generic_min => generic::min, (desc, a, b);
    una_rt_generic_max => generic::max, (desc, a, b);
    una_rt_generic_contains_at => generic::contains, (site, desc, xs, item);
    una_rt_generic_sum => generic::sum, (desc, xs);
    una_rt_generic_sort => generic::sort, (desc, xs);
    una_rt_generic_write => generic::write, (site, desc, x);
    una_rt_write => runtime::write, (site, ty, word);
    una_rt_descriptor_composite => generic::composite, (ty, params);
    una_rt_or_else => values::or_else, (o, default);
    una_rt_op_code => values::op_code, (instance, index);
    una_rt_fixed => values::fixed, (op, int, a, b);
    una_rt_decimal => decimal::decimal, (op, scales, a, b, r);
    una_rt_parse_decimal_failure => decimal::parse_decimal_failure, (t, scale);
    una_rt_parse_decimal => decimal::parse_decimal, (t, scale);
    una_rt_as_decimal => decimal::as_decimal, (j, scale);
    una_rt_range => values::range, (site, low, high, inclusive);
    una_rt_console_print => host::console_print, (line);
    una_rt_clock_now => host::clock_now, ();
    una_rt_env_get => host::env_get, (site, name);
    una_rt_files_read => host::files_read, (site, path);
    una_rt_files_write => host::files_write, (path, content);
    una_rt_keys_hmac => host::keys_hmac, (key_name, data);
    una_rt_http_get => host::http_get, (site, url, headers, key_name);
    una_rt_http_post => host::http_post, (site, url, headers, body, key_name);
    una_rt_http_put => host::http_put, (site, url, headers, body, key_name);
    una_rt_http_delete => host::http_delete, (site, url, headers, key_name);
    una_rt_host_failed => host::host_failed, ();
    una_rt_parse_json => json::parse_json, (t, site);
    una_rt_to_json => json::to_json, (j, site);
    una_rt_json_stopped => json::json_stopped, ();
    una_rt_quote_json => json::quote_json, (t);
    una_rt_is_json_number => json::is_json_number, (t);
    una_rt_host_instance => host::host_instance, (capability);
    una_rt_handler_instance => host::handler_instance, (name);
    una_rt_limiter_instance => host::limiter_instance, (at_most, per, waiting);
    una_rt_limit_acquire => host::limit_acquire, (site, instance);
    una_rt_serve_next => serve::next, (site);
    una_rt_serve_reply => serve::reply, (site, to, reply);
    una_rt_serve_close => serve::close, (site);
    una_rt_event => host::event, (site, instance);
    // Dense values (`spec/29 §17`, ADR 0120, design note D5): the site first, and a tensor's
    // functions per rank.
    una_rt_array => values::dense::array, (site, xs);
    una_rt_array_filled => values::dense::array_filled, (site, length, value);
    una_rt_matrix => values::dense::matrix, (site, rows, columns, elements);
    una_rt_matrix_filled => values::dense::matrix_filled, (site, rows, columns, value);
    una_rt_matrix_diagonal => values::dense::matrix_diagonal, (site, values);
    una_rt_tensor => values::dense::tensor, (site, shape, elements);
    una_rt_tensor_filled => values::dense::tensor_filled, (site, shape, value);
    una_rt_dense_array_get => values::dense::array_get, (site, a, index);
    una_rt_dense_array_at => values::dense::array_at, (site, a, index);
    una_rt_dense_array_set => values::dense::array_set, (site, a, index, item);
    una_rt_dense_array_set_owned => values::dense::array_set_owned, (site, a, index, item);
    una_rt_dense_array_slice => values::dense::array_slice, (site, a, from, until);
    una_rt_dense_array_compact => values::dense::array_compact, (site, a);
    una_rt_dense_array_to_list => values::dense::array_to_list, (site, a);
    una_rt_dense_array_multiply_elements => values::dense::array_multiply_elements, (site, a, by);
    una_rt_dense_array_divide_elements => values::dense::array_divide_elements, (site, a, by);
    una_rt_dense_array_sum => values::dense::array_sum, (site, a);
    una_rt_dense_array_dot => values::dense::array_dot, (site, a, with);
    una_rt_dense_array_norm2 => values::dense::array_norm2, (site, a);
    una_rt_dense_array_all_finite => values::dense::array_all_finite, (site, a);
    una_rt_dense_array_to_finite => values::dense::array_to_finite, (site, a);
    una_rt_dense_array_sum_exact => values::dense::array_sum_exact, (site, a);
    una_rt_dense_array_dot_exact => values::dense::array_dot_exact, (site, a, with);
    una_rt_dense_array_add_scaled => values::dense::array_add_scaled, (site, a, x, by);
    una_rt_dense_array_add_scaled_owned => values::dense::array_add_scaled_owned, (site, a, x, by);
    una_rt_dense_array_scale => values::dense::array_scale, (site, a, by);
    una_rt_dense_array_scale_owned => values::dense::array_scale_owned, (site, a, by);
    una_rt_dense_array_to_tensor => values::dense::array_to_tensor, (site, a);
    una_rt_dense_matrix_get => values::dense::matrix_get, (site, m, row, column);
    una_rt_dense_matrix_at => values::dense::matrix_at, (site, m, row, column);
    una_rt_dense_matrix_set => values::dense::matrix_set, (site, m, row, column, item);
    una_rt_dense_matrix_set_owned => values::dense::matrix_set_owned, (site, m, row, column, item);
    una_rt_dense_matrix_row => values::dense::matrix_row, (site, m, index);
    una_rt_dense_matrix_column => values::dense::matrix_column, (site, m, index);
    una_rt_dense_matrix_block => values::dense::matrix_block, (site, m, row_from, row_until, column_from, column_until);
    una_rt_dense_matrix_transpose => values::dense::matrix_transpose, (site, m);
    una_rt_dense_matrix_compact => values::dense::matrix_compact, (site, m);
    una_rt_dense_matrix_multiply_elements => values::dense::matrix_multiply_elements, (site, m, by);
    una_rt_dense_matrix_divide_elements => values::dense::matrix_divide_elements, (site, m, by);
    una_rt_dense_matrix_sum => values::dense::matrix_sum, (site, m);
    una_rt_dense_matrix_row_sums => values::dense::matrix_row_sums, (site, m);
    una_rt_dense_matrix_column_sums => values::dense::matrix_column_sums, (site, m);
    una_rt_dense_matrix_all_finite => values::dense::matrix_all_finite, (site, m);
    una_rt_dense_matrix_to_finite => values::dense::matrix_to_finite, (site, m);
    una_rt_dense_matrix_sum_exact => values::dense::matrix_sum_exact, (site, m);
    una_rt_dense_matrix_multiply => values::dense::matrix_multiply, (site, m, by);
    una_rt_dense_matrix_multiply_array => values::dense::matrix_multiply_array, (site, m, by);
    una_rt_dense_matrix_add_product => values::dense::matrix_add_product, (site, m, of, and);
    una_rt_dense_matrix_add_product_owned => values::dense::matrix_add_product_owned, (site, m, of, and);
    una_rt_dense_matrix_scale => values::dense::matrix_scale, (site, m, by);
    una_rt_dense_matrix_scale_owned => values::dense::matrix_scale_owned, (site, m, by);
    una_rt_dense_matrix_to_tensor => values::dense::matrix_to_tensor, (site, m);
    una_rt_dense_matrix_lu => values::dense::matrix_lu, (site, m);
    una_rt_dense_matrix_solve => values::dense::matrix_solve, (site, m, rhs);
    una_rt_dense_matrix_solve_array => values::dense::matrix_solve_array, (site, m, rhs);
    una_rt_dense_matrix_cholesky => values::dense::matrix_cholesky, (site, m);
    una_rt_dense_matrix_solve_lower => values::dense::matrix_solve_lower, (site, m, rhs, unit);
    una_rt_dense_matrix_solve_upper => values::dense::matrix_solve_upper, (site, m, rhs, unit);
    una_rt_dense_lu_solve => values::dense::lu_solve, (site, f, rhs);
    una_rt_dense_lu_factors => values::dense::lu_factors, (site, f);
    una_rt_dense_lu_pivots => values::dense::lu_pivots, (site, f);
    una_rt_dense_tensor_make_1 => values::dense::tensor_make_1, (site, a0, elements);
    una_rt_dense_tensor_filled_1 => values::dense::tensor_filled_1, (site, a0, value);
    una_rt_dense_tensor_get_1 => values::dense::tensor_get_1, (site, t, a0);
    una_rt_dense_tensor_at_1 => values::dense::tensor_at_1, (site, t, a0);
    una_rt_dense_tensor_set_1 => values::dense::tensor_set_1, (site, t, a0, item);
    una_rt_dense_tensor_set_1_owned => values::dense::tensor_set_1_owned, (site, t, a0, item);
    una_rt_dense_tensor_permute_1 => values::dense::tensor_permute_1, (site, t, a0);
    una_rt_dense_tensor_reshape_1 => values::dense::tensor_reshape_1, (site, t, a0);
    una_rt_dense_tensor_make_2 => values::dense::tensor_make_2, (site, a0, a1, elements);
    una_rt_dense_tensor_filled_2 => values::dense::tensor_filled_2, (site, a0, a1, value);
    una_rt_dense_tensor_get_2 => values::dense::tensor_get_2, (site, t, a0, a1);
    una_rt_dense_tensor_at_2 => values::dense::tensor_at_2, (site, t, a0, a1);
    una_rt_dense_tensor_set_2 => values::dense::tensor_set_2, (site, t, a0, a1, item);
    una_rt_dense_tensor_set_2_owned => values::dense::tensor_set_2_owned, (site, t, a0, a1, item);
    una_rt_dense_tensor_permute_2 => values::dense::tensor_permute_2, (site, t, a0, a1);
    una_rt_dense_tensor_reshape_2 => values::dense::tensor_reshape_2, (site, t, a0, a1);
    una_rt_dense_tensor_make_3 => values::dense::tensor_make_3, (site, a0, a1, a2, elements);
    una_rt_dense_tensor_filled_3 => values::dense::tensor_filled_3, (site, a0, a1, a2, value);
    una_rt_dense_tensor_get_3 => values::dense::tensor_get_3, (site, t, a0, a1, a2);
    una_rt_dense_tensor_at_3 => values::dense::tensor_at_3, (site, t, a0, a1, a2);
    una_rt_dense_tensor_set_3 => values::dense::tensor_set_3, (site, t, a0, a1, a2, item);
    una_rt_dense_tensor_set_3_owned => values::dense::tensor_set_3_owned, (site, t, a0, a1, a2, item);
    una_rt_dense_tensor_permute_3 => values::dense::tensor_permute_3, (site, t, a0, a1, a2);
    una_rt_dense_tensor_reshape_3 => values::dense::tensor_reshape_3, (site, t, a0, a1, a2);
    una_rt_dense_tensor_make_4 => values::dense::tensor_make_4, (site, a0, a1, a2, a3, elements);
    una_rt_dense_tensor_filled_4 => values::dense::tensor_filled_4, (site, a0, a1, a2, a3, value);
    una_rt_dense_tensor_get_4 => values::dense::tensor_get_4, (site, t, a0, a1, a2, a3);
    una_rt_dense_tensor_at_4 => values::dense::tensor_at_4, (site, t, a0, a1, a2, a3);
    una_rt_dense_tensor_set_4 => values::dense::tensor_set_4, (site, t, a0, a1, a2, a3, item);
    una_rt_dense_tensor_set_4_owned => values::dense::tensor_set_4_owned, (site, t, a0, a1, a2, a3, item);
    una_rt_dense_tensor_permute_4 => values::dense::tensor_permute_4, (site, t, a0, a1, a2, a3);
    una_rt_dense_tensor_reshape_4 => values::dense::tensor_reshape_4, (site, t, a0, a1, a2, a3);
    una_rt_dense_tensor_make_5 => values::dense::tensor_make_5, (site, a0, a1, a2, a3, a4, elements);
    una_rt_dense_tensor_filled_5 => values::dense::tensor_filled_5, (site, a0, a1, a2, a3, a4, value);
    una_rt_dense_tensor_get_5 => values::dense::tensor_get_5, (site, t, a0, a1, a2, a3, a4);
    una_rt_dense_tensor_at_5 => values::dense::tensor_at_5, (site, t, a0, a1, a2, a3, a4);
    una_rt_dense_tensor_set_5 => values::dense::tensor_set_5, (site, t, a0, a1, a2, a3, a4, item);
    una_rt_dense_tensor_set_5_owned => values::dense::tensor_set_5_owned, (site, t, a0, a1, a2, a3, a4, item);
    una_rt_dense_tensor_permute_5 => values::dense::tensor_permute_5, (site, t, a0, a1, a2, a3, a4);
    una_rt_dense_tensor_reshape_5 => values::dense::tensor_reshape_5, (site, t, a0, a1, a2, a3, a4);
    una_rt_dense_tensor_make_6 => values::dense::tensor_make_6, (site, a0, a1, a2, a3, a4, a5, elements);
    una_rt_dense_tensor_filled_6 => values::dense::tensor_filled_6, (site, a0, a1, a2, a3, a4, a5, value);
    una_rt_dense_tensor_get_6 => values::dense::tensor_get_6, (site, t, a0, a1, a2, a3, a4, a5);
    una_rt_dense_tensor_at_6 => values::dense::tensor_at_6, (site, t, a0, a1, a2, a3, a4, a5);
    una_rt_dense_tensor_set_6 => values::dense::tensor_set_6, (site, t, a0, a1, a2, a3, a4, a5, item);
    una_rt_dense_tensor_set_6_owned => values::dense::tensor_set_6_owned, (site, t, a0, a1, a2, a3, a4, a5, item);
    una_rt_dense_tensor_permute_6 => values::dense::tensor_permute_6, (site, t, a0, a1, a2, a3, a4, a5);
    una_rt_dense_tensor_reshape_6 => values::dense::tensor_reshape_6, (site, t, a0, a1, a2, a3, a4, a5);
    una_rt_dense_tensor_make_7 => values::dense::tensor_make_7, (site, a0, a1, a2, a3, a4, a5, a6, elements);
    una_rt_dense_tensor_filled_7 => values::dense::tensor_filled_7, (site, a0, a1, a2, a3, a4, a5, a6, value);
    una_rt_dense_tensor_get_7 => values::dense::tensor_get_7, (site, t, a0, a1, a2, a3, a4, a5, a6);
    una_rt_dense_tensor_at_7 => values::dense::tensor_at_7, (site, t, a0, a1, a2, a3, a4, a5, a6);
    una_rt_dense_tensor_set_7 => values::dense::tensor_set_7, (site, t, a0, a1, a2, a3, a4, a5, a6, item);
    una_rt_dense_tensor_set_7_owned => values::dense::tensor_set_7_owned, (site, t, a0, a1, a2, a3, a4, a5, a6, item);
    una_rt_dense_tensor_permute_7 => values::dense::tensor_permute_7, (site, t, a0, a1, a2, a3, a4, a5, a6);
    una_rt_dense_tensor_reshape_7 => values::dense::tensor_reshape_7, (site, t, a0, a1, a2, a3, a4, a5, a6);
    una_rt_dense_tensor_make_8 => values::dense::tensor_make_8, (site, a0, a1, a2, a3, a4, a5, a6, a7, elements);
    una_rt_dense_tensor_filled_8 => values::dense::tensor_filled_8, (site, a0, a1, a2, a3, a4, a5, a6, a7, value);
    una_rt_dense_tensor_get_8 => values::dense::tensor_get_8, (site, t, a0, a1, a2, a3, a4, a5, a6, a7);
    una_rt_dense_tensor_at_8 => values::dense::tensor_at_8, (site, t, a0, a1, a2, a3, a4, a5, a6, a7);
    una_rt_dense_tensor_set_8 => values::dense::tensor_set_8, (site, t, a0, a1, a2, a3, a4, a5, a6, a7, item);
    una_rt_dense_tensor_set_8_owned => values::dense::tensor_set_8_owned, (site, t, a0, a1, a2, a3, a4, a5, a6, a7, item);
    una_rt_dense_tensor_permute_8 => values::dense::tensor_permute_8, (site, t, a0, a1, a2, a3, a4, a5, a6, a7);
    una_rt_dense_tensor_reshape_8 => values::dense::tensor_reshape_8, (site, t, a0, a1, a2, a3, a4, a5, a6, a7);
    una_rt_dense_tensor_dim => values::dense::tensor_dim, (site, t, axis);
    una_rt_dense_tensor_compact => values::dense::tensor_compact, (site, t);
    una_rt_dense_tensor_to_array => values::dense::tensor_to_array, (site, t);
    una_rt_dense_tensor_to_matrix => values::dense::tensor_to_matrix, (site, t);
    una_rt_dense_tensor_multiply_elements => values::dense::tensor_multiply_elements, (site, t, by);
    una_rt_dense_tensor_divide_elements => values::dense::tensor_divide_elements, (site, t, by);
    una_rt_dense_tensor_sum => values::dense::tensor_sum, (site, t);
    una_rt_dense_tensor_sum_axis => values::dense::tensor_sum_axis, (site, t, axis);
    una_rt_dense_tensor_all_finite => values::dense::tensor_all_finite, (site, t);
    una_rt_dense_tensor_to_finite => values::dense::tensor_to_finite, (site, t);
    una_rt_dense_tensor_sum_exact => values::dense::tensor_sum_exact, (site, t);
    una_rt_dense_tensor_contract => values::dense::tensor_contract, (site, t, with, axis, other);
    una_rt_dense_count => values::dense::dense_count, (d);
    una_rt_dense_item => values::dense::dense_item, (d, k);
    una_rt_dense_builder => values::dense::dense_builder, (site, like);
    una_rt_dense_zip_builder => values::dense::dense_zip_builder, (site, like, other);
    una_rt_dense_push => values::dense::dense_push, (site, builder, item);
    una_rt_dense_unique => values::dense::dense_unique, (site, d);
    una_rt_dense_write => values::dense::dense_write, (d, k, item);
    una_rt_dense_shape => values::dense::dense_shape, (d, axis);
}

/// A new closure of the compiled lambda at `code`, which takes the closure and `arity`
/// parameters (`values::closure`).
///
/// # Safety
///
/// `code` is the address of a lambda that `una build` compiled into this executable, with the
/// default calling convention, taking the closure and `arity` words and returning two words
/// (`Lowerer::closure`, `Emitter::lambda`): `invoke` calls it with those arguments when the
/// arity matches its call. Only the generated code calls this function; no code of the runtime
/// does, so a closure's code is always one the compiler made.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn una_rt_closure(code: i64, arity: i64) -> i64 {
    counted!(una_rt_closure);
    values::closure(Code(code), arity)
}

/// Adds the code of an operation to an instance being built ([`values::push_op`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_push_op(instance: i64, code: i64) {
    counted!(una_rt_push_op);
    values::push_op(instance, code);
}

/// Records an argument of an operation's event ([`host::event_arg`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_event_arg(site: i64, slot: i64, index: i64, value: i64) {
    counted!(una_rt_event_arg);
    host::event_arg(site, slot, index, value);
}

/// Ends an operation's event ([`host::event_end`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_event_end(site: i64, slot: i64, value: i64, failed: i64) {
    counted!(una_rt_event_end);
    host::event_end(site, slot, value, failed);
}

/// Adds a reference to a value ([`values::retain`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_retain(value: i64) {
    counted!(una_rt_retain);
    values::retain(value);
}

/// Releases a reference to a value ([`values::release`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_release(value: i64) {
    counted!(una_rt_release);
    values::release(value);
}

/// Adds a field, item or captured value to an object being built ([`values::push`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_push(object: i64, value: i64) {
    counted!(una_rt_push);
    values::push(object, value);
}

/// Enters the call at `site` (U6003 past the maximum depth), made at the stack position
/// `position`, the caller's stack pointer: 1 when the task must stop instead
/// ([`runtime::enter`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_enter(site: i64, position: i64) -> i64 {
    counted!(una_rt_enter);
    runtime::enter(
        usize::try_from(site).unwrap_or(usize::MAX),
        stack_position(position),
    )
}

/// The stack position that compiled code passed, as the unsigned number it is.
fn stack_position(word: i64) -> usize {
    word.cast_unsigned() as usize
}

/// Reports that `main` failed with `failure` (U6001), and releases it.
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_main_failed(failure: i64) {
    counted!(una_rt_main_failed);
    runtime::main_failed(failure);
}

/// Called by the C `main` of a program that performs an operation of `Http`, before
/// `una_rt_start`: lets the run build the client's TLS settings before `main` when its grants
/// include `Http` (`runtime::enable_http`). A program without `Http` never calls it, so the
/// linker drops the TLS stack from its executable (ADR 0074 H7).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_http_enable() {
    counted!(una_rt_http_enable);
    runtime::enable_http();
}

/// Called by the C `main` of a program that performs an operation of `HttpServer`, before
/// `una_rt_start`: lets the run start its serve threads before `main` when its grants include
/// `serve:` (`runtime::enable_serve`). A program without one never calls it, so the linker
/// drops the serve threads from its executable (ADR 0074 H7).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_serve_enable() {
    counted!(una_rt_serve_enable);
    runtime::enable_serve();
}

/// Checks the memory budget at an iteration of the loop at `site` (U6003 over it): 1 when
/// the task must stop instead ([`runtime::budget`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_budget(site: i64) -> i64 {
    counted!(una_rt_budget);
    runtime::budget(usize::try_from(site).unwrap_or(usize::MAX))
}

/// Enters a `for ever within` loop whose deadline is the borrowed integer `ms`
/// ([`crate::deadline::enter`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_deadline_enter(ms: i64) {
    counted!(una_rt_deadline_enter);
    crate::deadline::enter(ms);
}

/// Starts an iteration of a `for ever within` loop ([`crate::deadline::iteration`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_deadline_iteration() {
    counted!(una_rt_deadline_iteration);
    crate::deadline::iteration();
}

/// Leaves a `for ever within` loop ([`crate::deadline::leave`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_deadline_leave() {
    counted!(una_rt_deadline_leave);
    crate::deadline::leave();
}

/// Enters `e within d`, whose deadline is the borrowed integer `ms`, and returns the frame's id
/// ([`crate::deadline::within_enter`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_within_enter(ms: i64) -> i64 {
    counted!(una_rt_within_enter);
    crate::deadline::within_enter(ms)
}

/// Ends the `within` of the frame `id`, after `e` returned or failed (`stopped` 0) or after its
/// task stopped inside it (`stopped` 1): 0 when `e`'s outcome stands, 1 when it timed out, 2 when
/// the task stops on ([`crate::deadline::within_end`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_within_end(id: i64, stopped: i64) -> i64 {
    counted!(una_rt_within_end);
    crate::deadline::within_end(id, stopped)
}

/// The next tick of a driven program's loop, or 0 when it stops ([`runtime::drive_tick`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_drive_tick() -> i64 {
    counted!(una_rt_drive_tick);
    runtime::drive_tick()
}

/// 1 when a `for ever` stops at the iteration that starts now, its instance having started
/// `started` iterations ([`runtime::ever_start`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_ever_start(started: i64) -> i64 {
    counted!(una_rt_ever_start);
    runtime::ever_start(started)
}

/// Leaves the body of a `for ever` ([`runtime::ever_end`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_ever_end() {
    counted!(una_rt_ever_end);
    runtime::ever_end();
}

/// Enters a `quiet` expression ([`runtime::quiet_enter`]); `hush` is 1 unless a timing floor
/// alone marked it.
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_quiet_enter(hush: i64) {
    counted!(una_rt_quiet_enter);
    runtime::quiet_enter(hush != 0);
}

/// Leaves a `quiet` expression ([`runtime::quiet_leave`]), with the `hush` it entered with.
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_quiet_leave(hush: i64) {
    counted!(una_rt_quiet_leave);
    runtime::quiet_leave(hush != 0);
}

/// Enters the call of a policy, after its check point ([`runtime::policy_enter`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_policy_enter() {
    counted!(una_rt_policy_enter);
    runtime::policy_enter();
}

/// Leaves the call of a policy, once its `via` returned ([`runtime::policy_leave`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_policy_leave() {
    counted!(una_rt_policy_leave);
    runtime::policy_leave();
}

/// 1 when the task must stop before an operation ([`runtime::poll`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_poll() -> i64 {
    counted!(una_rt_poll);
    runtime::poll()
}

/// 1 when the task the thread runs stopped in an operation ([`runtime::stopped`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_stopped() -> i64 {
    counted!(una_rt_stopped);
    runtime::stopped()
}

/// Begins an operation in progress, which a cancellation does not stop
/// ([`runtime::operation_begin`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_operation_begin() {
    counted!(una_rt_operation_begin);
    runtime::operation_begin();
}

/// Ends the operation in progress ([`runtime::operation_end`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_operation_end() {
    counted!(una_rt_operation_end);
    runtime::operation_end();
}

/// Runs the tasks of `together` at `site` ([`tasks::together`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_together(closures: i64, site: i64) -> i64 {
    counted!(una_rt_together);
    tasks::together(closures, usize::try_from(site).unwrap_or(usize::MAX))
}

/// Runs the tasks of `together for` at `site` ([`tasks::together_for`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_together_for(closure: i64, items: i64, site: i64) -> i64 {
    counted!(una_rt_together_for);
    tasks::together_for(closure, items, usize::try_from(site).unwrap_or(usize::MAX))
}

/// Runs the branches of `first of` at `site` ([`tasks::first_of`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_first_of(closures: i64, site: i64) -> i64 {
    counted!(una_rt_first_of);
    tasks::first_of(closures, usize::try_from(site).unwrap_or(usize::MAX))
}

/// Opens the `tasks` statement at `site`, bounded by the integer of the borrowed word `bound`
/// when `bounded` is 1: 0, or 2 when the task stops instead (`crate::started::tasks_begin`).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_tasks_begin(bound: i64, bounded: i64, site: i64) -> i64 {
    counted!(una_rt_tasks_begin);
    crate::started::tasks_begin(bound, bounded, usize::try_from(site).unwrap_or(usize::MAX))
}

/// Starts a task for the closure `closure`, which the caller keeps, at the `start` at `site`,
/// moving to it the reply rights that its first `captures` values reach; with `silent` 1, a task
/// that writes no events: 0, or 2 when the task stops instead (`crate::started::start`).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_start_task(closure: i64, site: i64, captures: i64, silent: i64) -> i64 {
    counted!(una_rt_start_task);
    crate::started::start(
        closure,
        usize::try_from(site).unwrap_or(usize::MAX),
        usize::try_from(captures).unwrap_or(0),
        silent != 0,
        invoke,
    )
}

/// Runs the driver of a `serve` section on the run's main task, starting a copy of the borrowed
/// closure `answer` for each request, with `next` the event of `next` and `site` the driver's
/// site; with `silent` 1, a request's task writes no events: 0 after a host stop drained it, or 2 when the task stops (`driver::drive`).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_serve_drive(answer: i64, next: i64, site: i64, silent: i64) -> i64 {
    counted!(una_rt_serve_drive);
    driver::drive(answer, next, site, silent != 0)
}

/// Answers the borrowed `exchange` of a task of the driver of a `serve` section with what
/// `handle` returned, `value` and `status`, with `reply` the event of `reply`: 0, or 2 when the
/// task stops (`driver::answer`).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_serve_answer(
    reply: i64,
    site: i64,
    exchange: i64,
    value: i64,
    status: i64,
) -> i64 {
    counted!(una_rt_serve_answer);
    driver::answer(reply, site, exchange, value, status)
}

/// Ends the innermost `tasks` statement once its block has ended, cancelling its tasks first
/// when `cancel` is 1, and waits for them (`crate::started::tasks_end`).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_tasks_end(cancel: i64) {
    counted!(una_rt_tasks_end);
    crate::started::tasks_end(cancel);
}

/// How the last block of tasks ended ([`tasks::status`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_together_status() -> i64 {
    counted!(una_rt_together_status);
    tasks::status()
}

/// What compiled code returns: its value, and 0, 1 when the value is a failure, or 2 when the
/// task stopped (`spec/16 §4` rule 3). Two words, which the C calling conventions of the three
/// targets return in two registers, `rax` and `rdx` on x86-64 System V and `x0` and `x1` on
/// AArch64, Apple's and the standard one alike, as Cranelift returns a body's two results with
/// the target's default convention (`Emitter::declare`). `together_two_words` checks it on
/// each target, through the native gate.
#[repr(C)]
struct Returned {
    value: i64,
    status: i64,
}

/// What [`una_rt_at_read`] returns: an `Option` that compiled code holds unboxed, as its tag and
/// its payload (ADR 0107 amendment of 2026-12-20, rule 5a, step A). Two words, which the C
/// calling conventions of the targets return in two registers, `rax` and `rdx` on x86-64 System
/// V and `x0` and `x1` on AArch64, Apple's and the standard one alike, as `Returned` crosses
/// the other way: the generated code declares the call with two `i64` results
/// (`RUNTIME_PAIRS` of `una-codegen`), which Cranelift reads from those registers. The
/// equivalence suite checks it on each target (`tests/conformance/runtime/option_at_inline`).
#[repr(C)]
pub struct AtRead {
    /// 0 for `Some`, 1 for `None`.
    pub tag: i64,
    /// The item, with one reference that the caller owns, under `Some`; 0 under `None`.
    pub value: i64,
}

/// `at(xs, index)` of the prelude, unboxed, for the generated code ([`values::at_read`]): its
/// tag and payload, with no object.
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_at_read(xs: i64, index: i64) -> AtRead {
    counted!(una_rt_at_read);
    let (tag, value) = values::at_read(xs, index);
    AtRead { tag, value }
}

/// The code of the closure `value` when its lambda takes `given` arguments; `None` for a word
/// that is no closure, a closure without code, or one of another arity. One lookup, O(1).
fn compiled_lambda(value: i64, given: usize) -> Option<Code> {
    values::closure_target(value)
        .filter(|&(code, arity)| arity == given && code != Code::NONE)
        .map(|(code, _)| code)
}

/// The address the generated code calls for the function value `value` with `arity` arguments
/// at the call `site`: its compiled lambda's when it is a closure of that arity. Any other word
/// aborts with U8001 as in [`invoke`], with the interpreter's message, which ends the run with
/// exit code 3 (`spec/13 §5`); where only the task stops, the address is [`refused`]'s, so the
/// generated code calls no address the word gave and passes the stop on, with no test of its
/// own. Only a compiler defect gets there.
///
/// This checks the kind and the arity only. A closure holds no type, so a word that names a
/// closure of the same arity and of another function type is called: the types of its
/// parameters and of its result rest on the checker alone.
///
/// A built-in loop calls this once, before its first element, and calls the address for each
/// (#3561): a closure keeps its code and its arity as long as it lives. [`values::closure`]
/// gives them, a copy for another task's heap carries both unchanged, and nothing writes either
/// after.
///
/// O(1): the lookup of the closure, with its kind, arity and code compared in place.
pub(crate) fn closure_code(value: i64, arity: i64, site: i64) -> i64 {
    match usize::try_from(arity)
        .ok()
        .and_then(|given| compiled_lambda(value, given))
    {
        Some(code) => code.word(),
        None => refuse_call(value, site),
    }
}

/// The abort of [`closure_code`], and the address of [`refused`].
#[cold]
#[inline(never)]
fn refuse_call(value: i64, site: i64) -> i64 {
    values::fault();
    let message = if values::closure_target(value).is_some() {
        "evaluation stopped: a call of a function value that takes another number of arguments"
    } else {
        "evaluation stopped: a call of a value that is not a function"
    };
    runtime::abort_at(
        usize::try_from(site).unwrap_or(usize::MAX),
        una_diag::Code::U8001,
        message.to_owned(),
    );
    i64::try_from(refused as extern "C" fn() -> Returned as usize).unwrap_or(0)
}

/// What the generated code calls in place of a word that is no function of its arity: it reads
/// none of the arguments, which the caller's frame holds under the calling convention of every
/// target, and returns what a lambda that stopped does, [`STOPPED`] with status 2, which no
/// `if error` takes for a failure. The task's heap ends with it, so the arguments need no
/// release.
#[inline(never)]
extern "C" fn refused() -> Returned {
    Returned {
        value: STOPPED,
        status: 2,
    }
}

/// The word of a stop on the failure path of the generated code (`lower::STOPPED`), which is no
/// failure's word.
const STOPPED: i64 = -1;

/// Calls the closure `closure` with `arg` when its lambda takes one, on the thread of a task of
/// the block at `site` ([`tasks::Invoke`]). The code and its arity are read here, from the
/// closure, so the call's soundness rests on this module alone (ADR 0058, #424). A word that is
/// no closure, a closure without code, or one whose lambda takes another number of parameters
/// than the call gives is an internal error: nothing is called, and the task aborts with U8001,
/// which ends the run with exit code 3 (`spec/13 §5`).
pub(crate) fn invoke(closure: i64, arg: Option<i64>, site: usize) -> (i64, i64) {
    let Some(code) = compiled_lambda(closure, usize::from(arg.is_some())) else {
        values::fault();
        let value = runtime::abort_at(
            site,
            una_diag::Code::U8001,
            "internal error: a task of `together` holds no compiled lambda that takes its arguments".to_owned(),
        );
        return (value, 2);
    };
    let address = code.word() as usize as *const ();
    let returned = match arg {
        None => {
            // SAFETY: `code` is a `Code`, which only this module makes: `una_rt_closure`, whose
            // contract is that the generated code passes the address of a compiled lambda with
            // the default calling convention, taking the closure and `arity` words and returning
            // two words (`Lowerer::closure`, `Emitter::lambda`, `Emitter::declare`); a task's
            // thread receives it unchanged (`values::export`, `values::import`). It is not
            // `Code::NONE`, and its arity is 0, both checked above.
            let function: extern "C" fn(i64) -> Returned = unsafe { std::mem::transmute(address) };
            function(closure)
        }
        Some(arg) => {
            // SAFETY: as above, for a lambda whose arity is 1, checked above (`together for`).
            let function: extern "C" fn(i64, i64) -> Returned =
                unsafe { std::mem::transmute(address) };
            function(closure, arg)
        }
    };
    (returned.value, returned.status)
}

/// The address of the calling thread's record of a check point, which compiled code reads by the
/// offsets of [`una_core::check_point`]. The name's version is that module's: it changes with the
/// record's layout or the arguments of the functions that enter, leave and check (ADR 0102,
/// amendment of 2026-12-25, item 5).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_hot_v1() -> i64 {
    counted!(una_rt_hot_v1);
    runtime::hot_address().cast_signed() as i64
}

/// Leaves a call.
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_leave() {
    counted!(una_rt_leave);
    runtime::leave();
}

/// Enters the call at `site`, which stands under a raised program counter, as
/// [`una_rt_enter`] does, counting its frame ([`runtime::enter_raised`], ADR 0117 amendment of
/// 2026-12-11, D).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_enter_raised(site: i64, position: i64) -> i64 {
    counted!(una_rt_enter_raised);
    runtime::enter_raised(
        usize::try_from(site).unwrap_or(usize::MAX),
        stack_position(position),
    )
}

/// Leaves a call that [`una_rt_enter_raised`] entered ([`runtime::leave_raised`]).
#[unsafe(no_mangle)]
pub extern "C" fn una_rt_leave_raised() {
    counted!(una_rt_leave_raised);
    runtime::leave_raised();
}

/// The text of `len` bytes at `pointer`; `None` for a null pointer or bytes that are not
/// UTF-8.
///
/// # Safety
///
/// `pointer`, when not null, points to `len` initialized bytes that stay valid during the call.
unsafe fn text(pointer: *const u8, len: usize) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    // SAFETY: `pointer` is not null, and points to `len` initialized bytes (this function's
    // contract).
    let bytes = unsafe { std::slice::from_raw_parts(pointer, len) };
    String::from_utf8(bytes.to_vec()).ok()
}

/// The words of [`una_rt_int_literal`] and [`una_rt_text_literal`] for `bytes`, for the
/// `literal` fuzz target (`fuzz/`, #766): the generated code passes its read-only data, the
/// target any bytes. Built only with `--cfg una_fuzz`.
#[cfg(una_fuzz)]
#[doc(hidden)]
pub fn fuzz_literals(bytes: &[u8]) -> (i64, i64) {
    // SAFETY: `bytes` is a slice, so its `len` bytes are initialized and stay valid during the
    // call; both functions copy them (`text`) before returning, so the lifetime their contract
    // asks for, the whole process, is not needed here.
    unsafe {
        (
            una_rt_int_literal(bytes.as_ptr(), bytes.len()),
            una_rt_text_literal(bytes.as_ptr(), bytes.len()),
        )
    }
}

// ===== The dispatch of the dense kernels' target variants (ADR 0120 rule 56, #989) =====
//
// A self-contained block: the table of the variant this processor runs, chosen once, and
// `variant_call!`, the one `unsafe` site of the dispatch.

/// The table of dense kernels this process runs, chosen once by [`select`] at its first use,
/// which [`una_rt_start`] makes the start of the process (ADR 0120 rule 56).
static DISPATCHED: std::sync::OnceLock<una_core::dense::variants::Kernels> =
    std::sync::OnceLock::new();

/// The dense kernels of the variant this processor runs: x86-64-v4's when it has every feature
/// of `X86_64_V4_FEATURES`, else x86-64-v3's when it has every feature of
/// `X86_64_V3_FEATURES`, else the baseline; on AArch64 the baseline, whose `fma` is the
/// `fmadd` instruction already. Chosen once, by the processor alone (rule 56); every variant
/// gives the same bits (rule 53). O(1) after the first call.
pub fn dispatched() -> &'static una_core::dense::variants::Kernels {
    DISPATCHED.get_or_init(select)
}

/// The tables of every variant this processor can run, the baseline first: each x86-64
/// variant's only when the detection of exactly its features succeeds. For the tests that run
/// every variant against the reference's bits (rule 53). O(1).
#[cfg_attr(not(target_arch = "x86_64"), allow(unused_mut))]
pub fn runnable() -> Vec<una_core::dense::variants::Kernels> {
    let mut tables = vec![una_core::dense::variants::Kernels::BASELINE];
    #[cfg(target_arch = "x86_64")]
    {
        if una_core::dense::variants::x86_64_v3::detected() {
            tables.push(x86_64_v3::KERNELS);
        }
        if una_core::dense::variants::x86_64_v4::detected() {
            tables.push(x86_64_v4::KERNELS);
        }
    }
    tables
}

/// The table [`dispatched`] holds: the most capable variant whose features the standard
/// library's safe detection finds, in order x86-64-v4, x86-64-v3, baseline.
fn select() -> una_core::dense::variants::Kernels {
    #[cfg(target_arch = "x86_64")]
    {
        if una_core::dense::variants::x86_64_v4::detected() {
            return x86_64_v4::KERNELS;
        }
        if una_core::dense::variants::x86_64_v3::detected() {
            return x86_64_v3::KERNELS;
        }
    }
    una_core::dense::variants::Kernels::BASELINE
}

/// The calls of the target variants of `una_core::dense::variants`. `variant_call!(name)`
/// makes the private module `name`: a safe wrapper for each kernel of the variant `name`, which
/// calls it, and `name::KERNELS`, the table of those wrappers, which only [`select`] and
/// [`runnable`] read, each after `una_core::dense::variants::name::detected()` returned true.
/// The `@wrap` arm makes one wrapper and holds the one `unsafe` block of the dispatch.
#[cfg(target_arch = "x86_64")]
macro_rules! variant_call {
    (@wrap $variant:ident, $kernel:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?) => {
        fn $kernel($($arg: $ty),*) $(-> $ret)? {
            // SAFETY: a wrapper is reached only through `KERNELS`, which `select` and `runnable`
            // return only after `una_core::dense::variants::<variant>::detected()` found, by the
            // standard library's detection, every feature of the variant's `FEATURES`; the
            // variant's `#[target_feature]` attributes are generated from the same tokens, so
            // the processor has every feature the called code may use, and the test of rule 56
            // shows that the toolchain implies no other. Neither the inputs nor the environment
            // select the variant, only the processor does, and every variant gives the
            // reference's bits (ADR 0120 rules 53 and 56, ADR 0058).
            unsafe { una_core::dense::variants::$variant::$kernel($($arg),*) }
        }
    };
    ($variant:ident) => {
        /// The safe wrappers of one target variant and their table.
        mod $variant {
            use una_core::dense::Triangle;
            use una_core::dense::variants::Kernels;

            variant_call!(@wrap $variant, sum(items: &[f64]) -> f64);
            variant_call!(@wrap $variant, dot_from(start: f64, x: &[f64], y: &[f64]) -> f64);
            variant_call!(@wrap $variant, dot_pairs(
                start: f64,
                pairs: &mut dyn Iterator<Item = (f64, f64)>
            ) -> f64);
            variant_call!(@wrap $variant, norm2(
                scan: &mut dyn Iterator<Item = f64>,
                items: &mut dyn Iterator<Item = f64>
            ) -> f64);
            variant_call!(@wrap $variant, add_product(
                c: &mut [f64],
                a: &[f64],
                b: &[f64],
                m: usize,
                k: usize,
                n: usize
            ));
            variant_call!(@wrap $variant, multiply_array(
                a: &[f64],
                m: usize,
                k: usize,
                v: &[f64],
                out: &mut [f64]
            ));
            variant_call!(@wrap $variant, lu(a: &mut [f64], n: usize, pivots: &mut [usize]) -> bool);
            variant_call!(@wrap $variant, cholesky(a: &mut [f64], n: usize) -> bool);
            variant_call!(@wrap $variant, solve_triangular(
                t: &[f64],
                n: usize,
                b: &mut [f64],
                r: usize,
                triangle: Triangle,
                unit_diagonal: bool
            ));
            variant_call!(@wrap $variant, lu_solve(
                factors: &[f64],
                pivots: &[usize],
                n: usize,
                b: &mut [f64],
                r: usize
            ));

            /// The table of this variant's wrappers, read only after its detection.
            pub(super) const KERNELS: Kernels = Kernels {
                name: una_core::dense::variants::$variant::NAME,
                sum,
                dot_from,
                dot_pairs,
                norm2,
                add_product,
                multiply_array,
                lu,
                cholesky,
                solve_triangular,
                lu_solve,
            };
        }
    };
}

#[cfg(target_arch = "x86_64")]
variant_call!(x86_64_v3);
#[cfg(target_arch = "x86_64")]
variant_call!(x86_64_v4);

// ===== End of the dispatch of the dense kernels' target variants =====

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::process::Command;

    use super::{Code, Counted, Returned, invoke};
    use crate::{host, runtime, tasks, values};

    thread_local! {
        /// How many times the test lambdas below ran on this thread.
        static CALLS: Cell<usize> = const { Cell::new(0) };
    }

    #[test]
    fn each_method_of_the_wrapper_counts_what_the_inner_allocator_holds_refused_and_granted() {
        // ADR 0102, amendment of 2026-12-25, items 4 and 10: an allocator of this test, with room
        // for 1,000 bytes, and a count of its own.
        use std::alloc::{GlobalAlloc, Layout, System};
        static COUNT: crate::charge::Count = crate::charge::Count::new();
        let allocator = Counted::new(cap::Cap::new(System, 1000), &COUNT);
        let counted = || {
            let word = COUNT.word().load(std::sync::atomic::Ordering::Relaxed);
            assert_eq!(word, allocator.inner().allocated());
            word
        };
        let layout = |size| Layout::from_size_align(size, 8).unwrap();
        // SAFETY: every layout has a size above 0, every block given back or grown is one that
        // this allocator returned, with the layout it has then, and no block is used after.
        unsafe {
            let first = allocator.alloc(layout(100));
            assert_eq!((first.is_null(), counted()), (false, 100));
            assert_eq!(
                (allocator.alloc(layout(2000)).is_null(), counted()),
                (true, 100)
            );
            let second = allocator.alloc_zeroed(layout(200));
            assert_eq!((second.is_null(), counted()), (false, 300));
            assert!(allocator.alloc_zeroed(layout(2000)).is_null());
            assert_eq!(counted(), 300);
            let first = allocator.realloc(first, layout(100), 400);
            assert_eq!((first.is_null(), counted()), (false, 600));
            assert!(allocator.realloc(first, layout(400), 2000).is_null());
            assert_eq!(counted(), 600);
            let first = allocator.realloc(first, layout(400), 50);
            assert_eq!((first.is_null(), counted()), (false, 250));
            allocator.dealloc(second, layout(200));
            assert_eq!(counted(), 50);
            allocator.dealloc(first, layout(50));
            assert_eq!(counted(), 0);
        }
    }

    #[test]
    fn el2a_a_small_int_arrives_tagged_through_every_integer_entry_point() {
        // ADR 0112 §2, EL-2a (#2462): a small value fed through each entry point of the
        // generated code that makes an `Int` comes back tagged, and 2^62 as a handle. The
        // boundary values of each one are in `values::tests::el2a_*`.
        let tagged = |word: i64, at: &str| assert_eq!(word & 1, 1, "{at}: {word:#x}");
        let handle = |word: i64, at: &str| assert_eq!(word & 1, 0, "{at}: {word:#x}");
        let literal = |digits: &str| {
            // SAFETY: `digits` is a live slice of `len` bytes for the call; the literal is
            // copied before the call returns, so the whole-process lifetime is not needed.
            unsafe { super::una_rt_int_literal(digits.as_ptr(), digits.len()) }
        };
        for digits in [
            "5",
            "-0",
            "0005",
            "-4611686018427387904",
            "4611686018427387903",
        ] {
            tagged(literal(digits), digits);
        }
        let big = literal("4611686018427387904");
        handle(big, "literal 2^62");
        let five = (5 << 1) | 1;
        let one = (1 << 1) | 1;
        tagged(super::una_rt_int_add(five, five), "add");
        tagged(super::una_rt_int_sub(big, big), "sub of 2^62");
        tagged(super::una_rt_int_sub(big, one), "2^62 - 1");
        tagged(super::una_rt_int_mul(five, five), "mul");
        tagged(super::una_rt_int_div(big, big), "div of 2^62");
        tagged(super::una_rt_int_mod(big, five), "mod of 2^62");
        tagged(super::una_rt_int_neg(big), "neg of 2^62");
        handle(
            super::una_rt_int_neg(literal("-4611686018427387904")),
            "neg of -2^62",
        );
        tagged(super::una_rt_abs(five), "abs");
        tagged(super::una_rt_list_len(values::list()), "list_len");
        let text = values::text_word("-0005".to_owned());
        tagged(super::una_rt_parse_int(text), "parse_int");
        tagged(values::field(super::una_rt_to_int(text), 0), "to_int");
        let int = una_core::Descriptor::Int.word();
        tagged(super::una_rt_generic_to_int(int, five), "generic_to_int");
        let i64_type = una_core::IntType::ALL
            .iter()
            .position(|x| *x == una_core::IntType::I64)
            .and_then(|i| i64::try_from(i).ok())
            .unwrap();
        tagged(super::una_rt_fixed(0, i64_type, five, five), "fixed");
        let (neg, packed) = una_core::DecimalOp::Neg.code();
        tagged(super::una_rt_decimal(neg, packed, five, 0, 1), "decimal");
        // The clock reads the wall clock (`SystemTime::now`), an operation Miri's isolation
        // refuses; its tag is checked in the ordinary tests only (#2575).
        if !cfg!(miri) {
            tagged(super::una_rt_clock_now(), "clock_now");
        }
    }

    #[test]
    fn a_wide_raw_value_boxes_canonically_and_unboxes_whole_3320() {
        // ADR 0107 rule 4 (#3320): the boxing of a raw `I64` or `U64` is the tagged word when
        // the value fits the tagged range and a promoted `Int` otherwise, the same word an
        // `Int` of that value is (`una_rt_int_literal`); unboxing gives the 64 bits back, a
        // `U64` past 2^63 as its bits; `una_rt_int_fits` bounds the unboxing of each type.
        let literal = |digits: &str| {
            // SAFETY: `digits` is a live slice of `len` bytes for the call; the literal is
            // copied before the call returns, so the whole-process lifetime is not needed.
            unsafe { super::una_rt_int_literal(digits.as_ptr(), digits.len()) }
        };
        let index = |int: una_core::IntType| {
            una_core::IntType::ALL
                .iter()
                .position(|x| *x == int)
                .and_then(|i| i64::try_from(i).ok())
                .unwrap()
        };
        let (i64_type, u64_type) = (index(una_core::IntType::I64), index(una_core::IntType::U64));
        let live = values::live();
        for value in [
            i64::MIN,
            i64::MIN + 1,
            -(1_i64 << 62) - 1,
            -(1_i64 << 62),
            -1,
            0,
            1,
            (1_i64 << 62) - 1,
            1_i64 << 62,
            i64::MAX,
        ] {
            let word = super::una_rt_box_i64(value);
            let digits = value.to_string();
            let tagged = (-(1_i64 << 62)..(1_i64 << 62)).contains(&value);
            assert_eq!(word & 1 == 1, tagged, "{value}");
            assert_eq!(values::compare(word, literal(&digits)), 0, "{value}");
            assert_eq!(super::una_rt_int_bits(word), value, "{value}");
            assert_eq!(super::una_rt_int_fits(word, i64_type), 1);
            assert_eq!(
                super::una_rt_int_fits(word, u64_type),
                i64::from(value >= 0),
                "{value}"
            );
            values::release(word);
        }
        for value in [
            0_u64,
            1,
            (1 << 62) - 1,
            1 << 62,
            1 << 63,
            u64::MAX - 1,
            u64::MAX,
        ] {
            let bits = i64::from_ne_bytes(value.to_ne_bytes());
            let word = super::una_rt_box_u64(bits);
            assert_eq!(word & 1 == 1, value < (1 << 62), "{value}");
            assert_eq!(
                values::compare(word, literal(&value.to_string())),
                0,
                "{value}"
            );
            assert_eq!(super::una_rt_int_bits(word), bits, "{value}");
            assert_eq!(super::una_rt_int_fits(word, u64_type), 1);
            values::release(word);
        }
        // Every promoted word made here was released.
        assert_eq!(values::live(), live);
        // A word that is no integer of 64 bits unboxes to 0, never a truncation of it; the
        // generated code never passes one, since `una_rt_int_fits` refused it first.
        let past = literal("18446744073709551616");
        assert_eq!(super::una_rt_int_fits(past, u64_type), 0);
        assert_eq!(super::una_rt_int_bits(past), 0);
        assert_eq!(super::una_rt_int_bits(values::text_word("7".to_owned())), 0);
    }

    #[test]
    fn a_raw_f64_boxes_canonically_and_unboxes_its_bits_3336() {
        // ADR 0107 rule 4 and its note of 2026-10-16, ADR 0114 rules 6.1 and 9.4 (#3336): the
        // boxing of a raw `F64` stores it canonical, whatever NaN it is given, and unboxing gives
        // the stored bits back; a word that holds no `F64` counts a fault and gives the
        // canonical NaN, as every operation of `F64` on it did.
        let canonical = i64::from_ne_bytes(una_core::float::CANONICAL_NAN.to_ne_bytes());
        let live = values::live();
        for bits in [
            0_u64,
            1 << 63,
            0x3FF0_0000_0000_0000,
            0x7FF0_0000_0000_0000,
            0xFFF0_0000_0000_0000,
            1,
            0x7FEF_FFFF_FFFF_FFFF,
            0x7FF8_0000_0000_0000,
            0xFFF8_0000_0000_0000,
            0x7FF0_0000_0000_0001,
            0xFFFF_FFFF_FFFF_FFFF,
        ] {
            let raw = i64::from_ne_bytes(bits.to_ne_bytes());
            let word = super::una_rt_box_f64(raw);
            let nan = f64::from_bits(bits).is_nan();
            let expected = if nan { canonical } else { raw };
            assert_eq!(super::una_rt_f64_bits(word), expected, "{bits:#x}");
            assert_eq!(
                values::f64_value(word).to_bits(),
                u64::from_ne_bytes(expected.to_ne_bytes()),
                "{bits:#x}"
            );
            values::release(word);
        }
        assert_eq!(values::live(), live);
        let faults = values::faults();
        let text = values::text_word("7".to_owned());
        assert_eq!(super::una_rt_f64_bits(text), canonical);
        assert_eq!(values::faults(), faults + 1);
        values::release(text);
    }

    /// A lambda with no parameter, as `together` makes, returning a value that no other
    /// word has and the status of a failure, so that two words crossed in order show.
    extern "C" fn no_parameter(_closure: i64) -> Returned {
        CALLS.with(|calls| calls.set(calls.get() + 1));
        Returned {
            value: 0x0123_4567_89ab_cdef,
            status: 1,
        }
    }

    /// A lambda with one parameter, as `together for` makes.
    extern "C" fn one_parameter(_closure: i64, arg: i64) -> Returned {
        CALLS.with(|calls| calls.set(calls.get() + 1));
        Returned {
            value: arg.wrapping_mul(3),
            status: 0,
        }
    }

    /// A lambda with one parameter that says on stderr that it ran, for the scenario that runs
    /// in a process of its own, where no other trace of a call survives the abort.
    extern "C" fn marked(_closure: i64, _arg: i64) -> Returned {
        eprintln!("{MARK}");
        Returned {
            value: 0,
            status: 0,
        }
    }

    /// What [`marked`] says.
    const MARK: &str = "una-rt test: the refused lambda ran";

    fn none() -> Code {
        Code(i64::try_from(no_parameter as extern "C" fn(i64) -> Returned as usize).unwrap())
    }

    fn one() -> Code {
        Code(i64::try_from(one_parameter as extern "C" fn(i64, i64) -> Returned as usize).unwrap())
    }

    #[test]
    #[cfg(debug_assertions)]
    fn i3_the_debug_high_water_mark_rises_with_an_allocation_and_never_falls() {
        // ADR 0113, I3: the debug allocator keeps the most the process held, and each thread's
        // own allocations. A block of 1 MiB adds at least that to this thread's count, the mark
        // never falls, freeing the block included, and it is at least the block. (What other
        // tests allocate at once only raises the mark.)
        let (before, mine) = (crate::peak(), super::thread_allocated());
        let block: Vec<u8> = Vec::with_capacity(1 << 20);
        assert!(super::thread_allocated() - mine >= 1 << 20);
        let during = crate::peak();
        assert!(
            during >= before && during >= 1 << 20,
            "{during} after {before}"
        );
        drop(block);
        assert!(crate::peak() >= during);
    }

    #[test]
    fn a_closure_is_called_with_the_arguments_its_arity_takes_and_returns_two_words_in_order() {
        // #424 (F3): the value and the status come back as the two words the code returned.
        assert_eq!(
            invoke(values::closure(none(), 0), None, 0),
            (0x0123_4567_89ab_cdef, 1)
        );
        assert_eq!(invoke(values::closure(one(), 1), Some(14), 0), (42, 0));
        assert_eq!(CALLS.with(Cell::get), 2);
    }

    #[test]
    fn a_closure_of_another_arity_or_a_word_that_is_no_closure_is_refused_without_a_call() {
        // #424 (F1): `invoke` checks what it calls before the transmute; each refusal is a
        // fault and stops the task, and no code runs. Here, outside a run, the abort it asks
        // for has no state to record it in.
        let faults = values::faults();
        let refused = [
            invoke(values::closure(none(), 0), Some(5), 0),
            invoke(values::closure(one(), 1), None, 0),
            // A list is no closure, and neither is a word that names no object.
            invoke(values::list(), None, 0),
            invoke(7, None, 0),
            // A closure without code, and one whose arity no lambda has.
            invoke(values::closure(Code::NONE, 0), None, 0),
            invoke(values::closure(none(), -1), None, 0),
        ];
        assert_eq!(refused, [(0, 2); 6]);
        assert_eq!(CALLS.with(Cell::get), 0);
        assert!(
            values::faults() >= faults + 6,
            "every refused call is a fault"
        );
    }

    #[test]
    fn a_call_of_a_word_that_is_no_function_of_its_arity_gets_the_refusal() {
        // The generated code calls the address it is given: a closure's own code only for a
        // closure of the call's arity, and the refusal, never 0 or another lambda, otherwise.
        for (code, arity) in [(none(), 0), (one(), 1)] {
            let closure = values::closure(code, arity);
            assert_eq!(super::closure_code(closure, arity, 0), code.word());
        }
        let refusal =
            i64::try_from(super::refused as extern "C" fn() -> Returned as usize).unwrap();
        let before = values::faults();
        let words = [
            // The word of `None`, the integer 2, no object and objects of other kinds.
            (1, 1),
            (values::int_word(&2.into()), 1),
            (0, 1),
            (i64::MAX - 1, 1),
            (values::list(), 1),
            (values::text_word("f".to_owned()), 0),
            // A closure of another arity, no arity a lambda has, and one without code.
            (values::closure(none(), 0), 1),
            (values::closure(one(), 1), 0),
            (values::closure(one(), 1), 2),
            (values::closure(one(), 1), -1),
            (values::closure(Code::NONE, 1), 1),
        ];
        for (word, arity) in words {
            assert_eq!(
                super::closure_code(word, arity, 0),
                refusal,
                "{word} {arity}"
            );
        }
        assert!(values::faults() >= before + 11, "every refusal is a fault");
        assert_eq!(CALLS.with(Cell::get), 0);
        let returned = super::refused();
        assert_eq!((returned.value, returned.status), (-1, 2));
    }

    /// The name of [`a_refused_task_aborts_the_run`]'s scenario, run in a process of its own
    /// since an abort ends the process.
    const SCENARIO: &str = "ffi::tests::a_refused_task_aborts_the_run_scenario";

    #[test]
    #[ignore = "run by `a_refused_task_aborts_the_run`, in a process of its own"]
    fn a_refused_task_aborts_the_run_scenario() {
        // A block of one task whose closure takes a parameter, which `together` does not give.
        let meta = r#"{"grants":[],"uses":[],"sites":[{"file":"src/t.una","start":{"line":3,"col":3},"end":{"line":4,"col":10}}]}"#;
        let marked =
            Code(i64::try_from(marked as extern "C" fn(i64, i64) -> Returned as usize).unwrap());
        runtime::start(&[], meta, move || {
            let closures = values::list();
            let closure = values::closure(marked, 1);
            values::push(closures, closure);
            values::release(closure);
            let value = tasks::together(closures, 0);
            values::release(closures);
            value
        });
    }

    /// The scenarios of [`a_text_call_outside_its_precondition_aborts_the_run`], each run in a
    /// process of its own since an abort ends the process, with the message each aborts with.
    const TEXT_SCENARIOS: [(&str, &str); 9] = [
        (
            "ffi::tests::a_call_of_no_function_scenario",
            "a call of a value that is not a function",
        ),
        (
            "ffi::tests::a_call_of_another_arity_scenario",
            "a call of a function value that takes another number of arguments",
        ),
        (
            "ffi::tests::a_call_of_no_function_in_a_task_scenario",
            "a call of a value that is not a function",
        ),
        // A task keeps the first reason it stopped for, whichever of the two comes first.
        (
            "ffi::tests::a_call_of_no_function_in_a_stopped_task_scenario",
            values::SLICE_OUTSIDE,
        ),
        (
            "ffi::tests::a_stop_after_a_call_of_no_function_scenario",
            "a call of a value that is not a function",
        ),
        (
            "ffi::tests::a_slice_before_the_text_scenario",
            values::SLICE_OUTSIDE,
        ),
        (
            "ffi::tests::a_slice_past_the_text_scenario",
            values::SLICE_OUTSIDE,
        ),
        (
            "ffi::tests::a_slice_ending_before_it_starts_scenario",
            values::SLICE_OUTSIDE,
        ),
        (
            "ffi::tests::a_replace_of_an_empty_pattern_scenario",
            values::REPLACE_EMPTY,
        ),
    ];

    /// The address of a call of the word `value` makes with one argument, in `main`: the call
    /// aborts, so the mark never prints.
    fn call_scenario(value: impl FnOnce() -> i64 + Send + 'static) {
        runtime::start(&[], SET_META, move || {
            let code = super::closure_code(value(), 1, 0);
            eprintln!("{MARK}: the call got {code}");
            0
        });
    }

    #[test]
    #[ignore = "run by `a_text_call_outside_its_precondition_aborts_the_run`, in a process of its own"]
    fn a_call_of_no_function_scenario() {
        call_scenario(|| 1);
    }

    #[test]
    #[ignore = "run by `a_text_call_outside_its_precondition_aborts_the_run`, in a process of its own"]
    fn a_call_of_another_arity_scenario() {
        call_scenario(|| values::closure(none(), 0));
    }

    /// A lambda with no parameter that calls a word that is no function: it returns what the
    /// call gives, as the generated code does.
    extern "C" fn calls_no_function(_closure: i64) -> Returned {
        super::closure_code(1, 1, 0);
        super::refused()
    }

    /// As [`calls_no_function`], in a task that an operation stopped before.
    extern "C" fn calls_after_a_stop(_closure: i64) -> Returned {
        let one = values::int_word(&1.into());
        let word = values::slice(0, values::text_word(String::new()), one, one);
        super::closure_code(word, 1, 0);
        super::refused()
    }

    /// As [`calls_no_function`], then stopped again by the limit of depth, as the entry of the
    /// call that follows the check may be.
    extern "C" fn stops_after_a_call(_closure: i64) -> Returned {
        super::closure_code(1, 1, 0);
        runtime::abort_at(0, una_diag::Code::U6003, "too deep".to_owned());
        super::refused()
    }

    #[test]
    #[ignore = "run by `a_text_call_outside_its_precondition_aborts_the_run`, in a process of its own"]
    fn a_call_of_no_function_in_a_task_scenario() {
        called_in_a_task(calls_no_function);
    }

    #[test]
    #[ignore = "run by `a_text_call_outside_its_precondition_aborts_the_run`, in a process of its own"]
    fn a_call_of_no_function_in_a_stopped_task_scenario() {
        called_in_a_task(calls_after_a_stop);
    }

    #[test]
    #[ignore = "run by `a_text_call_outside_its_precondition_aborts_the_run`, in a process of its own"]
    fn a_stop_after_a_call_of_no_function_scenario() {
        called_in_a_task(stops_after_a_call);
    }

    /// A block of one task that runs `lambda`, which stops: the block aborts the run, so the
    /// mark never prints.
    fn called_in_a_task(lambda: extern "C" fn(i64) -> Returned) {
        let code = Code(i64::try_from(lambda as usize).unwrap());
        runtime::start(&[], SET_META, move || {
            let closures = values::list();
            let closure = values::closure(code, 0);
            values::push(closures, closure);
            values::release(closure);
            let value = tasks::together(closures, 0);
            values::release(closures);
            eprintln!("{MARK}: the block gave {value}");
            value
        });
    }

    /// `slice(t, start, end)` of "abc" in a scenario: it aborts, so the mark never prints.
    fn slice_scenario(start: i64, end: i64) {
        runtime::start(&[], SET_META, move || {
            let t = values::text_word("abc".to_owned());
            let taken = values::slice(
                0,
                t,
                values::int_word(&start.into()),
                values::int_word(&end.into()),
            );
            eprintln!("{MARK}: slice returned {taken}");
            0
        });
    }

    #[test]
    #[ignore = "run by `a_text_call_outside_its_precondition_aborts_the_run`, in a process of its own"]
    fn a_slice_before_the_text_scenario() {
        slice_scenario(-1, 1);
    }

    #[test]
    #[ignore = "run by `a_text_call_outside_its_precondition_aborts_the_run`, in a process of its own"]
    fn a_slice_past_the_text_scenario() {
        slice_scenario(0, 4);
    }

    #[test]
    #[ignore = "run by `a_text_call_outside_its_precondition_aborts_the_run`, in a process of its own"]
    fn a_slice_ending_before_it_starts_scenario() {
        slice_scenario(2, 1);
    }

    #[test]
    #[ignore = "run by `a_text_call_outside_its_precondition_aborts_the_run`, in a process of its own"]
    fn a_replace_of_an_empty_pattern_scenario() {
        runtime::start(&[], SET_META, || {
            let t = values::text_word("abc".to_owned());
            let pattern = values::text_word(String::new());
            let by = values::text_word("x".to_owned());
            let replaced = values::replace(0, t, pattern, by);
            eprintln!("{MARK}: replace returned {replaced}");
            0
        });
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn a_text_call_outside_its_precondition_aborts_the_run() {
        // #693: `slice` outside `0 <= start <= end <= t.len` and `replace` with an empty pattern
        // abort at the call with U8001, the interpreter's message and exit code 3, as `set` does
        // (#480); native code used to clamp the positions and replace the empty pattern.
        for (scenario, message) in TEXT_SCENARIOS {
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    scenario,
                    "--nocapture",
                    "--test-threads",
                    "1",
                ])
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(3), "{scenario}: {stderr}");
            assert!(stderr.contains("U8001"), "{scenario}: {stderr}");
            assert!(stderr.contains("src/s.una"), "{scenario}: {stderr}");
            assert!(stderr.contains(message), "{scenario}: {stderr}");
            assert!(!stderr.contains(MARK), "{scenario}: it returned: {stderr}");
        }
    }

    #[test]
    fn an_operand_an_obligation_excludes_is_a_fault_never_a_value_2461() {
        // Outside a run an abort returns 0 and counts a fault (`runtime::abort_at`); in a run,
        // the same calls end it with U8001 (`native_faults.rs` builds the programs that reach
        // them). Each used to return a value with no fault.
        let w = |n: i64| values::int_word(&n.into());
        let index = |op: una_core::FixedOp| {
            una_core::FixedOp::ALL
                .iter()
                .position(|x| *x == op)
                .unwrap() as i64
        };
        let u8_index = una_core::IntType::ALL
            .iter()
            .position(|x| *x == una_core::IntType::U8)
            .unwrap() as i64;
        let (rescale, rescale_scales) = una_core::DecimalOp::RescaleExact(2, 1).code();
        let (remainder, remainder_scales) = una_core::DecimalOp::Remainder(2, 2, 0).code();
        let before = values::faults();
        assert_eq!(values::div(w(7), w(0)), 0);
        assert_eq!(values::rem(w(7), w(0)), 0);
        let shift = index(una_core::FixedOp::ShiftRight);
        assert_eq!(values::fixed(shift, u8_index, w(200), w(8)), 0);
        assert_eq!(
            crate::decimal::decimal(rescale, rescale_scales, w(125), 0, 1),
            0
        );
        assert_eq!(
            crate::decimal::decimal(remainder, remainder_scales, w(1999), w(0), 1),
            0
        );
        assert_eq!(values::fault_word(0, 0, 0, 0), 0);
        // Words that name no fault are an internal error, a fault too.
        assert_eq!(values::fault_word(0, 99, 0, 0), 0);
        assert_eq!(values::faults(), before + 7);
        // Inside their ranges they compute, with no fault.
        assert_eq!(values::int_value(values::div(w(-7), w(2))), (-4).into());
        assert_eq!(
            values::int_value(values::fixed(shift, u8_index, w(200), w(7))),
            1.into()
        );
        assert_eq!(
            values::int_value(crate::decimal::decimal(
                rescale,
                rescale_scales,
                w(120),
                0,
                1
            )),
            12.into()
        );
        assert_eq!(values::int_fits(w(255), u8_index), 1);
        assert_eq!(values::int_fits(w(256), u8_index), 0);
        assert_eq!(values::int_fits(w(-1), u8_index), 0);
        assert_eq!(values::int_fits(w(0), 99), 0);
        assert_eq!(values::faults(), before + 7);
    }

    #[test]
    fn slice_and_replace_inside_their_preconditions_compute() {
        let t = values::text_word("abc".to_owned());
        let at = |n: i64| values::int_word(&n.into());
        assert_eq!(values::text_value(values::slice(0, t, at(1), at(3))), "bc");
        assert_eq!(values::text_value(values::slice(0, t, at(3), at(3))), "");
        assert_eq!(values::text_value(values::slice(0, t, at(0), at(0))), "");
        // Positions count scalars: the end of "a\u{e9}" is 2, inside a text of three bytes.
        let accented = values::text_word("a\u{e9}".to_owned());
        assert_eq!(
            values::text_value(values::slice(0, accented, at(1), at(2))),
            "\u{e9}"
        );
        let pattern = values::text_word("b".to_owned());
        let by = values::text_word("x".to_owned());
        assert_eq!(
            values::text_value(values::replace(0, t, pattern, by)),
            "axc"
        );
    }

    /// The names of [`a_set_outside_the_list_aborts_the_run`]'s scenarios, each run in a process
    /// of its own since an abort ends the process.
    const SET_COPIED: &str = "ffi::tests::a_set_outside_the_list_copied_scenario";
    const SET_OWNED: &str = "ffi::tests::a_set_outside_the_list_owned_scenario";
    const SET_LIST: &str = "ffi::tests::a_set_outside_the_list_list_scenario";
    const SET_OWNED_LIST: &str = "ffi::tests::a_set_outside_the_list_owned_list_scenario";

    /// The site of the `set` call in the scenarios.
    const SET_META: &str = r#"{"grants":[],"uses":[],"sites":[{"file":"src/s.una","start":{"line":7,"col":3},"end":{"line":7,"col":33}}]}"#;

    #[test]
    #[ignore = "run by `a_set_outside_the_list_aborts_the_run`, in a process of its own"]
    fn a_set_outside_the_list_copied_scenario() {
        runtime::start(&[], SET_META, || {
            let xs = values::list();
            values::push(xs, values::int_word(&1.into()));
            // A second holder makes `set` copy.
            values::retain(xs);
            let tuple = values::set(0, xs, values::int_word(&1.into()), 0);
            eprintln!("{MARK}: set returned {tuple}");
            0
        });
    }

    #[test]
    #[ignore = "run by `a_set_outside_the_list_aborts_the_run`, in a process of its own"]
    fn a_set_outside_the_list_owned_scenario() {
        runtime::start(&[], SET_META, || {
            let xs = values::list();
            values::push(xs, values::int_word(&1.into()));
            let tuple = values::set_owned(0, xs, values::int_word(&(-1).into()), 0);
            eprintln!("{MARK}: set returned {tuple}");
            0
        });
    }

    #[test]
    #[ignore = "run by `a_set_outside_the_list_aborts_the_run`, in a process of its own"]
    fn a_set_outside_the_list_list_scenario() {
        runtime::start(&[], SET_META, || {
            let xs = values::list();
            values::push(xs, values::int_word(&1.into()));
            let list = values::set_list(0, xs, values::int_word(&1.into()), 0);
            eprintln!("{MARK}: set returned {list}");
            0
        });
    }

    #[test]
    #[ignore = "run by `a_set_outside_the_list_aborts_the_run`, in a process of its own"]
    fn a_set_outside_the_list_owned_list_scenario() {
        runtime::start(&[], SET_META, || {
            let xs = values::list();
            values::push(xs, values::int_word(&1.into()));
            let list = values::set_owned_list(0, xs, values::int_word(&(-1).into()), 0);
            eprintln!("{MARK}: set returned {list}");
            0
        });
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn a_set_outside_the_list_aborts_the_run() {
        // #480, `spec/17 §7.3`: `set`'s `requires` keeps its index in range, and outside it the
        // interpreter aborts with a fault. Native code used to leave the list unchanged and go
        // on; now both the copying and the in-place update abort at the call with U8001, the
        // interpreter's message, and exit code 3, and nothing after them runs. So do the entries
        // that return the list alone, with no tuple (ADR 0107 rule 6, #1497).
        for scenario in [SET_COPIED, SET_OWNED, SET_LIST, SET_OWNED_LIST] {
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    scenario,
                    "--nocapture",
                    "--test-threads",
                    "1",
                ])
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(3), "{scenario}: {stderr}");
            assert!(stderr.contains("U8001"), "{scenario}: {stderr}");
            assert!(stderr.contains("src/s.una"), "{scenario}: {stderr}");
            assert!(
                stderr.contains(
                    "evaluation stopped: `set` at an index outside the list, which its precondition excludes"
                ),
                "{scenario}: {stderr}"
            );
            assert!(!stderr.contains(MARK), "{scenario}: set returned: {stderr}");
        }
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn a_refused_task_aborts_the_run() {
        // #424 (from its review): a refused call is an internal error, not a quiet cancellation:
        // the run ends with U8001 at the block and exit code 3, and the lambda never ran.
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                SCENARIO,
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(3), "{stderr}");
        assert!(stderr.contains("U8001"), "{stderr}");
        assert!(stderr.contains("src/t.una"), "{stderr}");
        assert!(!stderr.contains(MARK), "the lambda ran: {stderr}");
        assert!(
            stderr
                .contains("a task of `together` holds no compiled lambda that takes its arguments"),
            "{stderr}"
        );
    }

    /// A xorshift generator, so that the words are the same on every run (#766).
    fn xorshift(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    /// The number of words of [`word_pool`]: 28 chosen, then 16 drawn.
    const WORD_POOL_LEN: usize = 44;

    /// One call of the word tests: the entry point's name, its function on words, the words.
    type WordCase = (&'static str, fn(&[i64]) -> i64, Vec<i64>);

    /// The calls of the word tests (#766), in a fixed order: every entry point of the table but
    /// the host operations, whose effects (output, files, network) need a run's grants and are
    /// tested with them. All tuples of `pool` for an arity of two or less, and `drawn` tuples
    /// drawn with a fixed seed above. `range` and the dense values filled from one element take
    /// their words from `bounds` when given. The entry points of dense values draw `dense_drawn`
    /// tuples rather than `drawn`.
    fn word_cases(
        pool: &[i64],
        bounds: Option<&[i64]>,
        drawn: usize,
        dense_drawn: usize,
    ) -> Vec<WordCase> {
        let mut state: u64 = 0x766;
        let mut cases = Vec::new();
        for (name, function, arity, call) in super::exported_table() {
            if function.starts_with("host") {
                continue;
            }
            // Outside a run no memory budget bounds a range's list, a dense value filled from
            // one element (#989), or an empty bit set's words (#1700): they take small bounds
            // there. A bit set's size the allocator cannot give is refused at the call, its
            // own test in `values::collections`; inside a run the budget refuses it first.
            let words = match bounds {
                Some(bounds)
                    if name == "una_rt_range"
                        || name.contains("_filled")
                        || name == "una_rt_bit_set_empty" =>
                {
                    bounds
                }
                _ => pool,
            };
            let mut tuples: Vec<Vec<i64>> = Vec::new();
            match arity {
                0 => tuples.push(Vec::new()),
                1 => tuples.extend(words.iter().map(|&a| vec![a])),
                2 => {
                    for &a in words {
                        tuples.extend(words.iter().map(|&b| vec![a, b]));
                    }
                }
                _ => {
                    let dense = [
                        "una_rt_dense_",
                        "una_rt_array",
                        "una_rt_matrix",
                        "una_rt_tensor",
                    ]
                    .iter()
                    .any(|prefix| name.starts_with(prefix));
                    for _ in 0..if dense { dense_drawn } else { drawn } {
                        tuples.push(
                            (0..arity)
                                .map(|_| {
                                    let pick = xorshift(&mut state) % words.len() as u64;
                                    words[usize::try_from(pick).unwrap_or(0)]
                                })
                                .collect(),
                        );
                    }
                }
            }
            cases.extend(tuples.into_iter().map(|tuple| (name, call, tuple)));
        }
        cases
    }

    /// The words of the word tests: boundary words, live handles of each kind, a freed handle,
    /// handles one slot off a live one, and 16 words of a fixed seed. Made in the same order
    /// on every call, so a run made again holds the same words. The test under Miri picks words
    /// by their position here: a word added or moved changes [`WORD_POOL_LEN`] and those
    /// positions with it.
    fn word_pool() -> Vec<i64> {
        use una_core::bigint::BigInt;

        let int = |value: i64| values::int_word(&BigInt::from(value));
        let freed = values::text_word("freed".to_owned());
        values::release(freed);
        let text = values::text_literal("abc");
        let some_list = values::append(0, values::list(), text);
        let mut pool = vec![
            0,
            1,
            2,
            3,
            -1,
            -2,
            i64::MIN,
            i64::MAX,
            i64::MIN + 1,
            i64::MAX - 1,
            1 << 32,
            1 << 62,
            -(1 << 62),
            // A handle beyond the table, one of a freed slot, and those one slot off a live one.
            1 << 40,
            freed,
            some_list.wrapping_add(2),
            some_list.wrapping_sub(2),
            int(7),
            int(-7),
            values::int_word(&(BigInt::from(i64::MAX) * 4)),
            text,
            values::text_word(String::new()),
            values::list(),
            some_list,
            values::data(3),
            values::map_empty(),
            // Dense values (#989): an array of raw `F64` elements, and a matrix of words.
            values::dense::array_filled(0, int(3), values::f64_word(0.5)),
            values::dense::matrix_filled(0, int(2), int(2), int(7)),
        ];
        let mut state: u64 = 0x0766_0766;
        for _ in 0..16 {
            pool.push(xorshift(&mut state).cast_signed());
        }
        pool
    }

    #[test]
    fn every_entry_point_takes_any_word_without_a_panic() {
        // #766, step 1: a lowering bug passes the runtime a word it never should. Each entry
        // point of the table must then return a word or count a fault, never panic, and the
        // runtime must stay usable. Outside a run, an abort returns 0 rather than ending the
        // process (`runtime::abort_at`), so every call returns here; `range` gets small bounds,
        // since outside a run no memory budget bounds its list. The same calls inside a run
        // are `every_entry_point_takes_any_word_in_a_run`.
        std::thread::spawn(|| {
            use una_core::bigint::BigInt;

            let int = |value: i64| values::int_word(&BigInt::from(value));
            // Under Miri (#778), where each allocation is slow, a pool of one word of each kind
            // (zero, a tagged integer, the extremes, a handle beyond the table, a freed one and
            // the two a slot off a live one, a big integer, a text, a list, a variant and a map)
            // and 20 drawn tuples, about 10,000 calls rather than more than 100,000. The
            // indices are positions in `word_pool`, whose length is checked so that they move
            // with it.
            // The pool's length is checked on every run, under Miri or not.
            assert_eq!(word_pool().len(), WORD_POOL_LEN);
            let (pool, drawn, least) = if cfg!(miri) {
                let all = word_pool();
                let kinds = [0, 3, 6, 7, 13, 14, 15, 16, 19, 20, 23, 24, 25];
                (kinds.iter().map(|&k| all[k]).collect(), 20, 5_000)
            } else {
                (word_pool(), 600, 10_000)
            };
            let small: Vec<i64> = (-3..=3).map(int).collect();
            let cases = word_cases(&pool, Some(&small), drawn, drawn);
            assert!(cases.len() > least, "{}", cases.len());
            let mut failures = Vec::new();
            for (name, call, tuple) in &cases {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(tuple)));
                if result.is_err() {
                    failures.push(format!("{name}({tuple:?})"));
                }
            }
            assert!(
                failures.is_empty(),
                "{} panics:\n{}",
                failures.len(),
                failures.join("\n")
            );
            // The runtime still works.
            let text = values::text_literal("still");
            assert_eq!(values::text_len(text), int(5));
        })
        .join()
        .unwrap();
    }

    /// The scenario of [`every_entry_point_takes_any_word_in_a_run`], run in a process of its own
    /// since an abort ends the process.
    const WORDS_IN_A_RUN: &str = "ffi::tests::words_in_a_run_scenario";

    /// Where the parent test writes the first call the scenario makes, by the parent's process.
    fn words_from(parent: u32) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("una-rt-words-{parent}"))
    }

    /// What the scenario prints before each call, and once all are made.
    const WORDS_CALL: &str = "una-rt words: call";
    const WORDS_DONE: &str = "una-rt words: done";

    #[test]
    #[ignore = "run by `every_entry_point_takes_any_word_in_a_run`, in a process of its own"]
    fn words_in_a_run_scenario() {
        let from: usize = std::fs::read_to_string(words_from(std::os::unix::process::parent_id()))
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0);
        // The budget counts every byte the process holds, this scenario's own list of cases
        // included, about 14 MiB with the dense entry points (#989): 24 MiB leaves the calls
        // about the 8 MiB they had before that list grew.
        let args = ["--max-memory".to_owned(), "24".to_owned()];
        runtime::start(&args, SET_META, move || {
            let pool = word_pool();
            // Fewer drawn tuples than outside a run: each call that ends the run costs a process.
            // Almost every drawn tuple of a dense value's entry point ends the run, on a
            // precondition (U8001) or a refusal of the memory budget (U6003), as design note
            // D4 and D2 of #989 ask, and each ended run costs a process: they draw 20 tuples
            // here, and all their tuples outside a run.
            let cases = word_cases(&pool, None, 100, 20);
            for (index, (name, call, tuple)) in cases.iter().enumerate().skip(from) {
                eprintln!("{WORDS_CALL} {index} {name}{tuple:?}");
                call(tuple);
            }
            // The run still works.
            let text = values::text_literal("still");
            assert_eq!(values::text_len(text), values::int_word(&5.into()));
            eprintln!("{WORDS_DONE} {}", cases.len());
            0
        });
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn every_entry_point_takes_any_word_in_a_run() {
        // #766, step 1, inside a started run, with its heap, its sites and a memory budget of
        // 24 MiB, about 8 MiB beyond the scenario's own list of cases: the same calls, `range` with every word. A call either returns, or ends the
        // run as the model says (exit code 1 or 3 with its diagnostic: U6003 over the budget,
        // U8001 for a `set` outside its list), and the next run resumes after it. A panic, a
        // signal, another exit, or a run that does not end within `DEADLINE` (a call that hangs,
        // itself a defect) is a failure that names the call, its entry point and its words.
        // The slowest run takes about 0.7 s on a recent machine, so a minute leaves room for
        // slower machines and for Linux under emulation.
        const DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);
        let from = words_from(std::process::id());
        let log = std::env::temp_dir().join(format!("una-rt-words-{}.log", std::process::id()));
        let mut next = 0_usize;
        let mut ended = 0_usize;
        let mut failures = Vec::new();
        let mut slowest = std::time::Duration::ZERO;
        loop {
            std::fs::write(&from, next.to_string()).unwrap();
            // The child's stderr goes to a file, which never blocks it as a full pipe would.
            let file = std::fs::File::create(&log).unwrap();
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    WORDS_IN_A_RUN,
                    "--nocapture",
                    "--test-threads",
                    "1",
                ])
                .stdout(std::process::Stdio::null())
                .stderr(file)
                .spawn()
                .unwrap();
            let started = std::time::Instant::now();
            let status = loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break Some(status);
                }
                if started.elapsed() > DEADLINE {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            };
            slowest = slowest.max(started.elapsed());
            let stderr = std::fs::read_to_string(&log).unwrap_or_default();
            if stderr.contains(WORDS_DONE) {
                break;
            }
            let last = stderr
                .lines()
                .filter_map(|line| line.strip_prefix(WORDS_CALL))
                .filter_map(|rest| {
                    let mut parts = rest.trim().splitn(2, ' ');
                    let index: usize = parts.next()?.parse().ok()?;
                    Some((index, parts.next().unwrap_or("").to_owned()))
                })
                .next_back();
            let Some((last, call)) = last else {
                failures.push(format!("no call made from {next}: {stderr}"));
                break;
            };
            match status {
                None => failures.push(format!("call {last}: {call}: hung for {DEADLINE:?}")),
                Some(status) => {
                    let in_model = matches!(status.code(), Some(1 | 3))
                        && (stderr.contains("U6003") || stderr.contains("U8001"))
                        && !stderr.contains("panicked");
                    if !in_model {
                        failures.push(format!("call {last}: {call}: {status:?}: {stderr}"));
                    }
                }
            }
            ended += 1;
            next = last + 1;
        }
        let _ = std::fs::remove_file(&from);
        let _ = std::fs::remove_file(&log);
        eprintln!("{ended} runs ended in the model; the slowest took {slowest:?}");
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        // #2461: `una_rt_int_div` and `una_rt_int_mod` by a word whose integer is 0 (a word
        // that is no integer reads as 0) and every `una_rt_fault` end the run with U8001, as
        // the interpreter's fault does, where they once returned 0: about 2,000 more runs
        // end than the 5,000 this bound allowed before.
        assert!(ended < 8_000, "{ended} runs ended");
    }

    /// The meta of the count-limit scenarios: one site, which no report of them names.
    const LIMIT_META: &str = r#"{"grants":[],"uses":[],"sites":[{"file":"src/c.una","start":{"line":2,"col":3},"end":{"line":2,"col":9}}]}"#;

    /// The trace a count-limit scenario asks for, which its stop must not write: next to the
    /// test executable, so that the test and the scenario it runs name the same file, and runs
    /// from two checkouts never share one.
    fn limit_trace(scenario: &str) -> std::path::PathBuf {
        let name = scenario.rsplit("::").next().unwrap_or(scenario);
        std::env::current_exe()
            .unwrap()
            .with_file_name(format!("una-rt-{name}.json"))
    }

    /// Runs `main` with a trace at `trace` and the count limit lowered to `limit`.
    fn limit_scenario(trace: &str, limit: u32, entry: impl FnOnce() -> i64 + Send + 'static) {
        values::TEST_COUNT_LIMIT.store(limit, std::sync::atomic::Ordering::SeqCst);
        runtime::start(&["--trace".to_owned(), trace.to_owned()], LIMIT_META, entry);
    }

    /// A lambda with no parameter that takes a fresh text to its count's limit of 2.
    extern "C" fn to_the_limit(_closure: i64) -> Returned {
        let x = values::text_word("x".to_owned());
        values::retain(x);
        values::retain(x);
        eprintln!("{MARK}");
        Returned {
            value: 0,
            status: 0,
        }
    }

    /// Two tasks that reach the limit together, after both arrive here.
    static TOGETHER: std::sync::LazyLock<std::sync::Barrier> =
        std::sync::LazyLock::new(|| std::sync::Barrier::new(2));

    /// Says on stdout, flushed, that the task is about to reach the limit, then waits for the
    /// other task and reaches it.
    extern "C" fn to_the_limit_together(closure: i64) -> Returned {
        {
            use std::io::Write;
            println!("{BEFORE_LIMIT}");
            let _ = std::io::stdout().flush();
        }
        TOGETHER.wait();
        to_the_limit(closure)
    }

    /// What each of the two tasks says before it reaches the limit.
    const BEFORE_LIMIT: &str = "una-rt test: a task reaches the limit";

    /// What `main` says once a count reached the shipped limit without passing it.
    const AT_LIMIT: &str = "una-rt test: the count reached 4294967295";

    /// Runs `scenario` in a process of its own with a trace path, and returns its exit code,
    /// its stderr, whether the trace was written, and its stdout.
    fn run_limit_scenario(scenario: &str) -> (Option<i32>, String, bool, String) {
        let trace = limit_trace(scenario);
        let _ = std::fs::remove_file(&trace);
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                scenario,
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .output()
            .unwrap();
        let written = trace.exists();
        let _ = std::fs::remove_file(&trace);
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            written,
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    }

    const INTERNAL: &str = "[U8001] Error: internal error: a reference count of the native runtime reached its limit (4294967295) with less memory held than that many references take";
    const OVER: &str = "[U6003] Error: the native runtime's reference count of a value reached its limit (4294967295)";

    #[test]
    #[ignore = "run by `i2_a_count_at_its_limit_ends_the_process_and_never_returns`"]
    fn i2_count_limit_in_main_scenario() {
        limit_scenario(
            &limit_trace("i2_count_limit_in_main_scenario").to_string_lossy(),
            2,
            || {
                let x = values::text_word("x".to_owned());
                values::retain(x);
                values::retain(x);
                eprintln!("{MARK}");
                0
            },
        );
    }

    #[test]
    #[ignore = "run by `i2_a_count_at_its_limit_ends_the_process_and_never_returns`"]
    fn i2_count_limit_shipped_scenario() {
        // The limit the runtime ships, 4294967295: a count one below it takes one more
        // reference without overflow, and the next retain is the stop.
        limit_scenario(
            &limit_trace("i2_count_limit_shipped_scenario").to_string_lossy(),
            values::COUNT_LIMIT,
            || {
                let x = values::text_word("x".to_owned());
                values::set_count_for_test(x, values::COUNT_LIMIT - 1);
                values::retain(x);
                {
                    use std::io::Write;
                    println!("{AT_LIMIT}");
                    let _ = std::io::stdout().flush();
                }
                values::retain(x);
                eprintln!("{MARK}");
                0
            },
        );
    }

    #[test]
    #[ignore = "run by `i2_a_count_at_its_limit_ends_the_process_and_never_returns`"]
    fn i2_count_limit_with_the_memory_it_needs_scenario() {
        runtime::TEST_COUNT_LIMIT_BYTES.store(0, std::sync::atomic::Ordering::SeqCst);
        limit_scenario(
            &limit_trace("i2_count_limit_with_the_memory_it_needs_scenario").to_string_lossy(),
            2,
            || {
                let x = values::text_word("x".to_owned());
                values::retain(x);
                values::retain(x);
                eprintln!("{MARK}");
                0
            },
        );
    }

    #[test]
    #[ignore = "run by `i2_a_count_at_its_limit_ends_the_process_and_never_returns`"]
    fn i2_count_limit_in_a_push_scenario() {
        limit_scenario(
            &limit_trace("i2_count_limit_in_a_push_scenario").to_string_lossy(),
            2,
            || {
                let xs = values::list();
                let x = values::text_word("x".to_owned());
                values::retain(x);
                values::push(xs, x);
                eprintln!("{MARK}");
                0
            },
        );
    }

    #[test]
    #[ignore = "run by `i2_a_count_at_its_limit_ends_the_process_and_never_returns`"]
    fn i2_count_limit_in_a_set_scenario() {
        limit_scenario(
            &limit_trace("i2_count_limit_in_a_set_scenario").to_string_lossy(),
            2,
            || {
                let xs = values::list();
                values::push(xs, values::int_word(&1.into()));
                let x = values::text_word("x".to_owned());
                values::retain(x);
                values::set_owned_list(0, xs, values::int_word(&0.into()), x);
                eprintln!("{MARK}");
                0
            },
        );
    }

    #[test]
    #[ignore = "run by `i2_a_count_at_its_limit_ends_the_process_and_never_returns`"]
    fn i2_count_limit_in_a_task_scenario() {
        let lambda =
            Code(i64::try_from(to_the_limit as extern "C" fn(i64) -> Returned as usize).unwrap());
        limit_scenario(
            &limit_trace("i2_count_limit_in_a_task_scenario").to_string_lossy(),
            2,
            move || {
                let closures = values::list();
                let closure = values::closure(lambda, 0);
                values::push(closures, closure);
                values::release(closure);
                let value = tasks::together(closures, 0);
                eprintln!("{MARK}: the block returned");
                value
            },
        );
    }

    #[test]
    #[ignore = "run by `i2_a_count_at_its_limit_ends_the_process_and_never_returns`"]
    fn i2_count_limit_during_an_import_scenario() {
        let marked =
            Code(i64::try_from(marked as extern "C" fn(i64, i64) -> Returned as usize).unwrap());
        limit_scenario(
            &limit_trace("i2_count_limit_during_an_import_scenario").to_string_lossy(),
            values::COUNT_LIMIT,
            move || {
                // A list holding one text three times: its import into the task's heap retains the
                // text once per element, and the third finds the lowered limit of 3.
                let x = values::text_word("x".to_owned());
                let inner = values::list();
                for _ in 0..3 {
                    values::push(inner, x);
                }
                values::release(x);
                let items = values::list();
                values::push(items, inner);
                values::release(inner);
                let closure = values::closure(marked, 1);
                values::TEST_COUNT_LIMIT.store(3, std::sync::atomic::Ordering::SeqCst);
                let value = tasks::together_for(closure, items, 0);
                eprintln!("{MARK}: the block returned");
                value
            },
        );
    }

    #[test]
    #[ignore = "run by `i2_a_count_at_its_limit_ends_the_process_and_never_returns`"]
    fn i2_count_limit_in_two_tasks_at_once_scenario() {
        let lambda = Code(
            i64::try_from(to_the_limit_together as extern "C" fn(i64) -> Returned as usize)
                .unwrap(),
        );
        runtime::TEST_EXPECT_PARKED.store(1, std::sync::atomic::Ordering::SeqCst);
        limit_scenario(
            &limit_trace("i2_count_limit_in_two_tasks_at_once_scenario").to_string_lossy(),
            2,
            move || {
                let closures = values::list();
                for _ in 0..2 {
                    let closure = values::closure(lambda, 0);
                    values::push(closures, closure);
                    values::release(closure);
                }
                let value = tasks::together(closures, 0);
                eprintln!("{MARK}: the block returned");
                value
            },
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i2_a_count_at_its_limit_ends_the_process_and_never_returns() {
        // ADR 0113 rule 5: a retain that finds a count at its limit ends the process, on any
        // thread, inside a copy or not, with one line on stderr and no trace: U8001 when the
        // heap and the stacks hold less than such a count needs, U6003 when they hold it. A
        // retain that returned without counting would leave the count one short.
        let cases = [
            ("ffi::tests::i2_count_limit_shipped_scenario", 3, INTERNAL),
            ("ffi::tests::i2_count_limit_in_main_scenario", 3, INTERNAL),
            ("ffi::tests::i2_count_limit_in_a_push_scenario", 3, INTERNAL),
            ("ffi::tests::i2_count_limit_in_a_set_scenario", 3, INTERNAL),
            (
                "ffi::tests::i2_count_limit_with_the_memory_it_needs_scenario",
                1,
                OVER,
            ),
            ("ffi::tests::i2_count_limit_in_a_task_scenario", 3, INTERNAL),
            (
                "ffi::tests::i2_count_limit_during_an_import_scenario",
                3,
                INTERNAL,
            ),
            (
                "ffi::tests::i2_count_limit_in_two_tasks_at_once_scenario",
                3,
                INTERNAL,
            ),
        ];
        for (scenario, code, line) in cases {
            let (status, stderr, traced, stdout) = run_limit_scenario(scenario);
            assert_eq!(status, Some(code), "{scenario}: {stderr}");
            assert_eq!(stderr, format!("{line}\n"), "{scenario}: one line only");
            assert!(!traced, "{scenario}: the stop wrote a trace");
            if scenario.ends_with("shipped_scenario") {
                // The count reached the shipped limit without passing it; the next retain stopped.
                assert!(stdout.contains(AT_LIMIT), "{scenario}: {stdout}");
            }
            if scenario.ends_with("two_tasks_at_once_scenario") {
                // Both tasks reached the limit, and the one that did not end the process parked:
                // one line on stderr, and one stop parked behind it.
                assert_eq!(
                    stdout.matches(BEFORE_LIMIT).count(),
                    2,
                    "{scenario}: {stdout}"
                );
                assert!(
                    stdout.contains("una-rt test: parked stops: 1"),
                    "{scenario}: {stdout}"
                );
            }
        }
    }

    /// A block of one `together for` task over a list of three texts, whose lambda says it ran:
    /// the fork's scenarios, each with a hook set before `main`.
    fn fork_scenario(before: impl FnOnce()) {
        before();
        let marked =
            Code(i64::try_from(marked as extern "C" fn(i64, i64) -> Returned as usize).unwrap());
        runtime::start(&[], LIMIT_META, move || {
            let items = values::list();
            let element = values::list();
            for text in ["a", "b", "c"] {
                let word = values::text_word(text.to_owned());
                values::push(element, word);
                values::release(word);
            }
            values::push(items, element);
            values::release(element);
            let closure = values::closure(marked, 1);
            let value = tasks::together_for(closure, items, 0);
            eprintln!("{MARK}: the block returned");
            value
        });
    }

    #[test]
    #[ignore = "run by `i6_i11_a_failed_fork_ends_the_block_and_runs_no_task`"]
    fn i6_fork_spawn_failure_scenario() {
        fork_scenario(|| tasks::TEST_FAIL_SPAWN.store(true, std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    #[ignore = "run by `i6_i11_a_failed_fork_ends_the_block_and_runs_no_task`"]
    fn i6_fork_import_refused_scenario() {
        fork_scenario(|| {
            values::TEST_REFUSE_IMPORT.store(true, std::sync::atomic::Ordering::SeqCst);
        });
    }

    #[test]
    #[ignore = "run by `i6_i11_a_failed_fork_ends_the_block_and_runs_no_task`"]
    fn i11_fork_import_panic_scenario() {
        fork_scenario(|| {
            values::TEST_PANIC_IN_IMPORT.store(true, std::sync::atomic::Ordering::SeqCst);
        });
    }

    #[test]
    #[ignore = "run by `i6_i11_a_failed_fork_ends_the_block_and_runs_no_task`"]
    fn i6_fork_export_limit_scenario() {
        // The element holds four objects, past a limit of 2.
        fork_scenario(|| values::TEST_EXPORT_LIMIT.store(2, std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    #[ignore = "run by `i11_a_panic_in_the_join_s_import_is_u8001_at_the_block`"]
    fn i11_join_import_panic_scenario() {
        fork_scenario(|| {
            tasks::TEST_PANIC_IN_JOIN.store(true, std::sync::atomic::Ordering::SeqCst)
        });
    }

    /// The meta of the scenario of a refused export in a later batch: the block's site, and one
    /// operation that each task records in the trace.
    const BATCH_META: &str = r#"{"grants":[],"uses":[],"sites":[{"file":"src/c.una","start":{"line":2,"col":3},"end":{"line":2,"col":9}}],"ops":[{"capability":"Console","op":"print","params":[],"args":[],"result":{"type":0},"outcome":null}]}"#;

    /// A lambda that records one event of the operation of [`BATCH_META`].
    extern "C" fn evented(_closure: i64, _arg: i64) -> Returned {
        let instance = values::instance("console".to_owned());
        host::event(0, instance);
        values::release(instance);
        Returned {
            value: 0,
            status: 0,
        }
    }

    #[test]
    #[ignore = "run by `i6_a_refused_export_of_a_later_batch_keeps_the_events_of_the_tasks_that_ran`"]
    fn i6_later_batch_export_refused_scenario() {
        // 65 tasks: 64 over integers, which the first batch forks and runs, and a last one over a
        // list of two texts, three objects, past an export limit of 2.
        values::TEST_EXPORT_LIMIT.store(2, std::sync::atomic::Ordering::SeqCst);
        let trace = limit_trace("ffi::tests::i6_later_batch_export_refused_scenario");
        let evented =
            Code(i64::try_from(evented as extern "C" fn(i64, i64) -> Returned as usize).unwrap());
        runtime::start(
            &["--trace".to_owned(), trace.to_string_lossy().into_owned()],
            BATCH_META,
            move || {
                let items = values::list();
                for number in 0..64 {
                    values::push(items, (number << 1) | 1);
                }
                let element = values::list();
                for text in ["a", "b"] {
                    let word = values::text_word(text.to_owned());
                    values::push(element, word);
                    values::release(word);
                }
                values::push(items, element);
                values::release(element);
                let closure = values::closure(evented, 1);
                tasks::together_for(closure, items, 0)
            },
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i6_a_refused_export_of_a_later_batch_keeps_the_events_of_the_tasks_that_ran() {
        // ADR 0113 rule 2: a refused export does not end `main` inside the copy. The block's
        // fork turns it into the outcome of the task it was for, and the join adopts the events
        // of the tasks of earlier batches, which ran, before the stop ends the run at the block.
        let scenario = "ffi::tests::i6_later_batch_export_refused_scenario";
        let trace = limit_trace(scenario);
        let _ = std::fs::remove_file(&trace);
        let (status, stderr) = run_scenario(scenario);
        let written = std::fs::read_to_string(&trace).unwrap_or_default();
        let _ = std::fs::remove_file(&trace);
        assert_eq!(status, Some(1), "{stderr}");
        assert!(
            stderr.starts_with("[U6003] Error: this copy holds more objects"),
            "{stderr}"
        );
        assert!(stderr.contains("src/c.una:2:3"), "at the block: {stderr}");
        let events: serde_json::Value = serde_json::from_str(&written).unwrap();
        let tasks: std::collections::BTreeSet<String> = events
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|event| event["task"].as_str().map(str::to_owned))
            .collect();
        assert_eq!(tasks.len(), 64, "the first batch's events: {written}");
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i11_a_panic_in_the_join_s_import_is_u8001_at_the_block() {
        // ADR 0113 rule 2 and I11: the join's copies run inside `guarded` too, so a panic there
        // ends the run with U8001 at the block, exit code 3, never an abort through the
        // generated code's `extern "C"` frames.
        let (status, stderr) = run_scenario("ffi::tests::i11_join_import_panic_scenario");
        assert_eq!(status, Some(3), "{stderr}");
        // The task ran, and said so, before its value reached the join.
        assert!(stderr.starts_with(MARK), "{stderr}");
        assert!(
            stderr.contains("\n[U8001] Error: internal error: the runtime panicked while it copied a value: a test made the join's import panic\n"),
            "{stderr}"
        );
        assert!(stderr.contains("src/c.una:2:3"), "at the block: {stderr}");
        assert!(!stderr.contains("panicked at"), "{stderr}");
    }

    /// A lambda with no parameter that returns a list of three texts: four objects, past an
    /// export limit of 2, so that a transfer of its value is refused.
    extern "C" fn returns_big(_closure: i64) -> Returned {
        let value = values::list();
        for text in ["a", "b", "c"] {
            let word = values::text_word(text.to_owned());
            values::push(value, word);
            values::release(word);
        }
        Returned { value, status: 0 }
    }

    /// A lambda with no parameter that records one event of [`BATCH_META`]'s operation, then
    /// fails with a small text.
    extern "C" fn fails_small(_closure: i64) -> Returned {
        let instance = values::instance("console".to_owned());
        host::event(0, instance);
        values::release(instance);
        Returned {
            value: values::text_word("small".to_owned()),
            status: 1,
        }
    }

    /// A lambda with no parameter that aborts its task with U6004 at the block's site.
    extern "C" fn aborts(_closure: i64) -> Returned {
        runtime::abort_at(
            0,
            una_diag::Code::U6004,
            "una-rt test: the task aborted".to_owned(),
        );
        Returned {
            value: 0,
            status: 2,
        }
    }

    /// Whether [`waits_for_cancel`] recorded its event, in the process of a scenario.
    static RECORDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// A lambda with no parameter that waits until [`waits_for_cancel`] has started and
    /// recorded its event, then fails as [`fails_small`] does: so the task after it is started
    /// when the failure cancels it, whatever the scheduling.
    extern "C" fn fails_after_recorded(closure: i64) -> Returned {
        while !RECORDED.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        fails_small(closure)
    }

    /// A lambda with no parameter that records one event, then waits until its task is
    /// cancelled, and stops.
    extern "C" fn waits_for_cancel(_closure: i64) -> Returned {
        let instance = values::instance("console".to_owned());
        host::event(0, instance);
        values::release(instance);
        RECORDED.store(true, std::sync::atomic::Ordering::SeqCst);
        while runtime::poll() == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Returned {
            value: 0,
            status: 2,
        }
    }

    /// A lambda with no parameter that records one event and returns.
    extern "C" fn records(_closure: i64) -> Returned {
        let instance = values::instance("console".to_owned());
        host::event(0, instance);
        values::release(instance);
        Returned {
            value: values::text_word("r".to_owned()),
            status: 0,
        }
    }

    /// A lambda with no parameter that waits until [`waits_for_cancel`] has started and recorded
    /// its event, then runs [`inner_import_panics`]: so the lower task is started when the
    /// defect cancels it, whatever the scheduling.
    extern "C" fn inner_import_panics_after_recorded(closure: i64) -> Returned {
        while !RECORDED.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        inner_import_panics(closure)
    }

    /// Whether [`inner_import_panics`]'s block ended, in the process of a scenario.
    static INNER_ENDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// Whether [`fails_after_inner`] started, in the process of a scenario.
    static FIRST_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// A lambda with no parameter that waits until [`fails_after_inner`] has started, then runs
    /// [`inner_import_panics`]: so its defect never cancels that task before it starts.
    extern "C" fn inner_import_panics_after_first(closure: i64) -> Returned {
        while !FIRST_STARTED.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        inner_import_panics(closure)
    }

    /// A lambda with no parameter that waits until [`inner_import_panics`]'s block ended, then
    /// fails: so the task after it is not cancelled before its defect, whatever the scheduling.
    extern "C" fn fails_after_inner(closure: i64) -> Returned {
        FIRST_STARTED.store(true, std::sync::atomic::Ordering::SeqCst);
        while !INNER_ENDED.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        fails_small(closure)
    }

    /// A lambda with no parameter that runs a block of its own whose fork import panics.
    extern "C" fn inner_import_panics(_closure: i64) -> Returned {
        values::TEST_PANIC_IN_IMPORT.store(true, std::sync::atomic::Ordering::SeqCst);
        let items = values::list();
        values::push(items, 1);
        let marked =
            Code(i64::try_from(marked as extern "C" fn(i64, i64) -> Returned as usize).unwrap());
        let closure = values::closure(marked, 1);
        let value = tasks::together_for(closure, items, 0);
        let status = tasks::status();
        // Cleared at once, so that no later copy panics: the defect is this block's alone, and
        // only its precedence can decide the outer block.
        values::TEST_PANIC_IN_IMPORT.store(false, std::sync::atomic::Ordering::SeqCst);
        values::release(closure);
        values::release(items);
        INNER_ENDED.store(true, std::sync::atomic::Ordering::SeqCst);
        Returned { value, status }
    }

    /// The code of a lambda with no parameter.
    fn code0(lambda: extern "C" fn(i64) -> Returned) -> Code {
        Code(i64::try_from(lambda as usize).unwrap())
    }

    /// Runs `main` with a trace for `scenario`: a `together` of the closures of `lambdas`, then
    /// says on stderr how the block ended.
    fn block_scenario(scenario: &str, lambdas: Vec<extern "C" fn(i64) -> Returned>) {
        block_scenario_under(scenario, &[], lambdas);
    }

    /// [`block_scenario`], with the further command-line arguments `args`.
    fn block_scenario_under(
        scenario: &str,
        args: &[&str],
        lambdas: Vec<extern "C" fn(i64) -> Returned>,
    ) {
        let trace = limit_trace(scenario);
        let mut arguments = vec![
            "--trace".to_owned(),
            trace.to_string_lossy().into_owned(),
            "--workers".to_owned(),
            SCENARIO_WORKERS.to_string(),
        ];
        arguments.extend(args.iter().map(|&arg| arg.to_owned()));
        runtime::start(&arguments, BATCH_META, move || {
            let closures = values::list();
            for lambda in lambdas {
                let closure = values::closure(code0(lambda), 0);
                values::push(closures, closure);
                values::release(closure);
            }
            let value = tasks::together(closures, 0);
            let status = tasks::status();
            if status == 1 {
                eprintln!("{MARK_END}: failed with {}", values::text_value(value));
            } else {
                eprintln!("{MARK_END}: status {status}");
            }
            values::release(value);
            values::release(closures);
            0
        });
    }

    /// The workers of a block scenario, whatever the machine's cores (#2704). Most of the
    /// scenarios' lambdas wait for one another in host loops with no check point, which
    /// compiled code always has, so they hold their worker's thread: the tasks that wait at
    /// once must run on distinct workers. Placement
    /// is structural (`spec/27 §1` rule 2), so with the default of a worker per core a 3-core
    /// machine placed the inner block's second task of [`i7_cancelled_block_scenario`] on the
    /// worker that [`fails_after_inner_started`] held, and the run never ended. As
    /// `runtime::install_test_state_as` does, four, which
    /// `block_scenario_tasks_that_wait_at_once_run_on_distinct_workers` checks.
    const SCENARIO_WORKERS: usize = 4;

    #[test]
    fn block_scenario_tasks_that_wait_at_once_run_on_distinct_workers() {
        // #2704: the root counts as worker 0; a block's part `i` runs on `(w + i) mod N`.
        let n = SCENARIO_WORKERS;
        let worker = |parent: usize, part: usize| crate::sched::placement(parent, part, n);
        let distinct = |workers: &[usize]| {
            let mut sorted = workers.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            sorted.len() == workers.len()
        };
        // `i7_cancelled_block_scenario`: outer task 1 waits for both inner tasks, which run
        // in outer task 2's block, at once.
        let (first, second) = (worker(0, 1), worker(0, 2));
        let inner = [worker(second, 1), worker(second, 2)];
        assert!(distinct(&[first, inner[0], inner[1]]), "{first} {inner:?}");
        // `i10_cancelled_block_near_budget_scenario` and `i11_outranked_panic_scenario`: outer
        // task 1 waits on the first task of outer task 2's block.
        assert_ne!(first, worker(second, 1));
        // `i10_cancelled_task_scenario`: tasks 2 and 3 wait at once.
        assert_ne!(worker(0, 2), worker(0, 3));
    }

    /// What a block scenario's `main` says once its block ended.
    const MARK_END: &str = "una-rt test: the block ended";

    /// Runs a block scenario in a process of its own: its exit code, its stderr, and the tasks
    /// of its trace's events, in order, with `cancelled` after a cancelled task's.
    fn run_block_scenario(scenario: &str) -> (Option<i32>, String, Vec<String>) {
        let trace = limit_trace(scenario);
        let _ = std::fs::remove_file(&trace);
        let (status, stderr) = run_scenario(scenario);
        let written = std::fs::read_to_string(&trace).unwrap_or_default();
        let _ = std::fs::remove_file(&trace);
        let events: serde_json::Value = serde_json::from_str(&written).unwrap_or_default();
        let tasks = events
            .as_array()
            .map(|events| {
                events
                    .iter()
                    .map(|event| {
                        let task = event["task"].as_str().unwrap_or("").to_owned();
                        if event["outcome"]["kind"] == "cancelled" {
                            format!("{task} cancelled")
                        } else {
                            task
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        (status, stderr, tasks)
    }

    #[test]
    #[ignore = "run by `i7_a_deciding_abort_or_failure_copies_no_other_task_s_value`"]
    fn i7_abort_scenario() {
        values::TEST_EXPORT_LIMIT.store(2, std::sync::atomic::Ordering::SeqCst);
        block_scenario("ffi::tests::i7_abort_scenario", vec![returns_big, aborts]);
    }

    #[test]
    #[ignore = "run by `i7_a_deciding_abort_or_failure_copies_no_other_task_s_value`"]
    fn i7_failure_scenario() {
        values::TEST_EXPORT_LIMIT.store(2, std::sync::atomic::Ordering::SeqCst);
        block_scenario(
            "ffi::tests::i7_failure_scenario",
            vec![returns_big, fails_small],
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i7_a_deciding_abort_or_failure_copies_no_other_task_s_value() {
        // ADR 0113 rule 3, I7: a block that aborts copies nothing at its join, and a failing
        // block copies only the deciding failure value. The first task's value is past the
        // export limit, so a copy of it would stop the run with that limit's U6003 instead.
        let (status, stderr, _) = run_block_scenario("ffi::tests::i7_abort_scenario");
        assert_eq!(status, Some(1), "{stderr}");
        assert!(
            stderr.starts_with("[U6004] Error: una-rt test: the task aborted"),
            "{stderr}"
        );
        let (status, stderr, _) = run_block_scenario("ffi::tests::i7_failure_scenario");
        assert_eq!(status, Some(0), "{stderr}");
        assert!(
            stderr.contains(&format!("{MARK_END}: failed with small")),
            "{stderr}"
        );
    }

    #[test]
    #[ignore = "run by `i10_a_refused_transfer_stops_at_the_block_with_every_task_s_events`"]
    fn i10_refused_transfer_scenario() {
        values::TEST_EXPORT_LIMIT.store(2, std::sync::atomic::Ordering::SeqCst);
        block_scenario(
            "ffi::tests::i10_refused_transfer_scenario",
            vec![records, returns_big, records],
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i10_a_refused_transfer_stops_at_the_block_with_every_task_s_events() {
        // ADR 0113 rule 3: every task returned, the batch's events are adopted first, then the
        // second task's transfer is refused: U6003 at the block, with the events of all three.
        let (status, stderr, tasks) =
            run_block_scenario("ffi::tests::i10_refused_transfer_scenario");
        assert_eq!(status, Some(1), "{stderr}");
        assert!(
            stderr.starts_with("[U6003] Error: this copy holds more objects"),
            "{stderr}"
        );
        assert!(stderr.contains("src/c.una:2:3"), "at the block: {stderr}");
        assert_eq!(
            tasks,
            ["1", "3"],
            "the events of the tasks that recorded one"
        );
    }

    #[test]
    #[ignore = "run by `i10_the_trace_holds_a_cancelled_task_s_events_then_its_cancelled_event`"]
    fn i10_cancelled_task_scenario() {
        block_scenario(
            "ffi::tests::i10_cancelled_task_scenario",
            vec![records, fails_after_recorded, waits_for_cancel],
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i10_the_trace_holds_a_cancelled_task_s_events_then_its_cancelled_event() {
        // ADR 0113 I10, `spec/19 §6` rules 3 to 5: task 2 fails, task 3, already started, is
        // cancelled. The trace holds the events of tasks 1, 2 and 3 in task order, then task 3's
        // `cancelled` event, and the block fails with task 2's value.
        let (status, stderr, tasks) = run_block_scenario("ffi::tests::i10_cancelled_task_scenario");
        assert_eq!(status, Some(0), "{stderr}");
        assert!(
            stderr.contains(&format!("{MARK_END}: failed with small")),
            "{stderr}"
        );
        assert_eq!(tasks, ["1", "2", "3", "3 cancelled"]);
    }

    #[test]
    #[ignore = "run by `i11_a_copy_s_panic_decides_its_block_before_a_lower_indexed_failure`"]
    fn i11_outranked_panic_scenario() {
        block_scenario(
            "ffi::tests::i11_outranked_panic_scenario",
            vec![fails_after_inner, inner_import_panics_after_first],
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i11_a_copy_s_panic_decides_its_block_before_a_lower_indexed_failure() {
        // ADR 0113 I11: a panic during a copy ends the run with U8001, exit code 3, even when a
        // lower-indexed task of an enclosing block failed: the defect decides the block first.
        let (status, stderr, _) = run_block_scenario("ffi::tests::i11_outranked_panic_scenario");
        assert_eq!(status, Some(3), "{stderr}");
        assert!(
            stderr.starts_with("[U8001] Error: internal error: the runtime panicked while it copied a value: a test made the import panic"),
            "{stderr}"
        );
        assert!(!stderr.contains(MARK_END), "{stderr}");
    }

    /// How many tasks of [`inner_big_after_cancel`]'s block started, in the process of a
    /// scenario.
    static INNER_STARTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// A lambda with one parameter that says it started, waits until its task is cancelled, then
    /// returns a value past an export limit of 2, as a task that ignored the cancellation would.
    extern "C" fn big_after_cancel(closure: i64, _arg: i64) -> Returned {
        INNER_STARTED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        while runtime::poll() == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        returns_big(closure)
    }

    /// A lambda with no parameter that runs a block of two [`big_after_cancel`] tasks.
    extern "C" fn inner_big_after_cancel(_closure: i64) -> Returned {
        let items = values::list();
        values::push(items, 1);
        values::push(items, 3);
        let code = Code(
            i64::try_from(big_after_cancel as extern "C" fn(i64, i64) -> Returned as usize)
                .unwrap(),
        );
        let closure = values::closure(code, 1);
        let value = tasks::together_for(closure, items, 0);
        let status = tasks::status();
        values::release(closure);
        values::release(items);
        Returned { value, status }
    }

    /// A lambda with no parameter that fails once both of [`inner_big_after_cancel`]'s tasks
    /// started, so that both return their values after the cancellation, whatever the
    /// scheduling.
    extern "C" fn fails_after_inner_started(closure: i64) -> Returned {
        while INNER_STARTED.load(std::sync::atomic::Ordering::SeqCst) < 2 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        fails_small(closure)
    }

    #[test]
    #[ignore = "run by `i7_i10_a_block_whose_own_task_was_cancelled_copies_nothing_and_ends_as_cancelled`"]
    fn i7_cancelled_block_scenario() {
        values::TEST_EXPORT_LIMIT.store(2, std::sync::atomic::Ordering::SeqCst);
        block_scenario(
            "ffi::tests::i7_cancelled_block_scenario",
            vec![fails_after_inner_started, inner_big_after_cancel],
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i7_i10_a_block_whose_own_task_was_cancelled_copies_nothing_and_ends_as_cancelled() {
        // ADR 0113 rule 3, I7 and I10: task 1 fails while task 2's inner block runs, which
        // cancels task 2. The inner tasks return values past the export limit, but the inner
        // join sees its block's task cancelled and copies nothing, so no U6003; task 2 ends as
        // cancelled, with its `cancelled` event, and the outer block fails with task 1's value.
        let (status, stderr, tasks) = run_block_scenario("ffi::tests::i7_cancelled_block_scenario");
        assert_eq!(status, Some(0), "{stderr}");
        assert!(!stderr.contains("U6003"), "{stderr}");
        assert!(
            stderr.contains(&format!("{MARK_END}: failed with small")),
            "{stderr}"
        );
        assert_eq!(tasks, ["1", "2 cancelled"]);
    }

    use super::FILLER;

    /// A lambda with one parameter that records one event, says it started, waits until its
    /// task is cancelled, then holds all but 4 bytes of what the budget leaves until its thread
    /// ends, and returns a small text.
    extern "C" fn fills_after_cancel(_closure: i64, _arg: i64) -> Returned {
        let instance = values::instance("console".to_owned());
        host::event(0, instance);
        values::release(instance);
        INNER_STARTED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        while runtime::poll() == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let room = runtime::test_room().saturating_sub(4);
        FILLER.with(|filler| *filler.borrow_mut() = Vec::with_capacity(room));
        Returned {
            value: values::text_word("full".to_owned()),
            status: 0,
        }
    }

    /// A lambda with no parameter that runs a block of one [`fills_after_cancel`] task.
    extern "C" fn inner_fills_after_cancel(_closure: i64) -> Returned {
        let items = values::list();
        values::push(items, 1);
        let code = Code(
            i64::try_from(fills_after_cancel as extern "C" fn(i64, i64) -> Returned as usize)
                .unwrap(),
        );
        let closure = values::closure(code, 1);
        let value = tasks::together_for(closure, items, 0);
        let status = tasks::status();
        values::release(closure);
        values::release(items);
        Returned { value, status }
    }

    /// A lambda with no parameter that fails, with its event, once the task of
    /// [`inner_fills_after_cancel`]'s block started.
    extern "C" fn fails_after_one_inner_started(closure: i64) -> Returned {
        while INNER_STARTED.load(std::sync::atomic::Ordering::SeqCst) < 1 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        fails_small(closure)
    }

    #[test]
    #[ignore = "run by `i10_a_block_cancelled_near_the_budget_keeps_its_batch_s_events_and_its_cancelled_event`"]
    fn i10_cancelled_block_near_budget_scenario() {
        block_scenario_under(
            "ffi::tests::i10_cancelled_block_near_budget_scenario",
            &["--max-memory", "8"],
            vec![fails_after_one_inner_started, inner_fills_after_cancel],
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i10_a_block_cancelled_near_the_budget_keeps_its_batch_s_events_and_its_cancelled_event() {
        // ADR 0113 rule 3 and its Amendment of 2026-10-16, I10: task 1 fails while task 2's
        // inner block runs, which cancels task 2. The inner task then holds all but 4 bytes of
        // the budget's rest in its heap and returns. Its block's own task was cancelled, so its
        // thread exits, its heap freed, before the adoption reserves: the adoption fits, the
        // inner task's event is kept, task 2 ends as cancelled with its `cancelled` event, and
        // the outer block fails with task 1's value.
        let (status, stderr, tasks) =
            run_block_scenario("ffi::tests::i10_cancelled_block_near_budget_scenario");
        assert_eq!(status, Some(0), "{stderr}");
        assert!(!stderr.contains("U6003"), "{stderr}");
        assert!(
            stderr.contains(&format!("{MARK_END}: failed with small")),
            "{stderr}"
        );
        assert_eq!(tasks, ["1", "2.1", "2 cancelled"]);
    }

    #[test]
    #[ignore = "run by `i11_a_defect_ends_the_run_while_a_lower_task_would_run_on`"]
    fn i11_defect_cancels_lower_scenario() {
        block_scenario(
            "ffi::tests::i11_defect_cancels_lower_scenario",
            vec![waits_for_cancel, inner_import_panics_after_recorded],
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i11_a_defect_ends_the_run_while_a_lower_task_would_run_on() {
        // ADR 0113 I11: task 1 would run until cancelled; task 2's inner block panics in a copy.
        // The defect cancels task 1, a lower one, so the run ends with U8001, exit code 3, and the
        // trace holds task 1's event and its `cancelled` event.
        let (status, stderr, tasks) =
            run_block_scenario("ffi::tests::i11_defect_cancels_lower_scenario");
        assert_eq!(status, Some(3), "{stderr}");
        assert!(
            stderr.starts_with("[U8001] Error: internal error: the runtime panicked while it copied a value: a test made the import panic"),
            "{stderr}"
        );
        assert_eq!(tasks, ["1", "1 cancelled"]);
    }

    /// How many times [`counted`] ran, in the process of a scenario.
    static COUNTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// A lambda with one parameter that counts its runs and fails on the first element.
    extern "C" fn counted(_closure: i64, arg: i64) -> Returned {
        COUNTED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if arg == 1 {
            Returned {
                value: values::text_word("first".to_owned()),
                status: 1,
            }
        } else {
            Returned {
                value: 0,
                status: 0,
            }
        }
    }

    #[test]
    #[ignore = "run by `i8_a_failure_in_the_first_batch_leaves_the_later_batches_unforked`"]
    fn i8_first_batch_failure_scenario() {
        let counted =
            Code(i64::try_from(counted as extern "C" fn(i64, i64) -> Returned as usize).unwrap());
        runtime::start(&[], LIMIT_META, move || {
            let items = values::list();
            for number in 0..200 {
                values::push(items, (number << 1) | 1);
            }
            let closure = values::closure(counted, 1);
            let value = tasks::together_for(closure, items, 0);
            eprintln!(
                "{MARK_END}: status {} after {} runs",
                tasks::status(),
                COUNTED.load(std::sync::atomic::Ordering::SeqCst)
            );
            values::release(value);
            values::release(closure);
            values::release(items);
            0
        });
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i8_a_failure_in_the_first_batch_leaves_the_later_batches_unforked() {
        // ADR 0113 rules 1 and 3, I8: the first element's task fails, so the block fails with
        // its value and no task of a later batch is forked: at most the first batch's 64 tasks
        // ran, of 200.
        let (status, stderr) = run_scenario("ffi::tests::i8_first_batch_failure_scenario");
        assert_eq!(status, Some(0), "{stderr}");
        let runs: usize = stderr
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{MARK_END}: status 1 after ")))
            .and_then(|rest| rest.strip_suffix(" runs"))
            .and_then(|runs| runs.parse().ok())
            .unwrap_or_else(|| panic!("{stderr}"));
        assert!((1..=64).contains(&runs), "{runs} runs");
    }

    /// The meta of the budget scenarios: the block's site.
    const BUDGET_META: &str = LIMIT_META;

    #[test]
    #[ignore = "run by `i1_i3_a_fork_past_its_budget_stops_with_u6003_and_held_never_passes_the_ceiling`"]
    fn i3_fork_past_budget_scenario() {
        // A closure that holds a list of 400000 integers, forked under `--max-memory 8`: its
        // portable form alone takes 6.4 MB, past what the budget leaves.
        runtime::TEST_PRINT_PEAK.store(true, std::sync::atomic::Ordering::SeqCst);
        let marked =
            Code(i64::try_from(marked as extern "C" fn(i64, i64) -> Returned as usize).unwrap());
        runtime::start(
            &["--max-memory".to_owned(), "8".to_owned()],
            BUDGET_META,
            move || {
                let list = values::list();
                for number in 0..400_000 {
                    values::push(list, (number << 1) | 1);
                }
                let closure = values::closure(marked, 1);
                values::push(closure, list);
                values::release(list);
                let items = values::list();
                values::push(items, 1);
                let value = tasks::together_for(closure, items, 0);
                values::release(items);
                values::release(closure);
                value
            },
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i1_i3_a_fork_past_its_budget_stops_with_u6003_and_held_never_passes_the_ceiling() {
        // ADR 0113, I1 and I3: every step of the fork is reserved and checked before it
        // allocates, so the copy that would pass the budget stops with U6003 at the block, before
        // any task runs, and the debug high-water mark of the heap never passed the ceiling.
        let (status, stderr) = run_scenario("ffi::tests::i3_fork_past_budget_scenario");
        assert_eq!(status, Some(1), "{stderr}");
        assert!(
            stderr.starts_with("[U6003] Error: this call exceeds the memory limit of 8 MiB"),
            "{stderr}"
        );
        assert!(!stderr.contains(MARK), "a task ran: {stderr}");
        let (peak, ceiling) = stderr
            .lines()
            .find_map(|line| line.strip_prefix("una-rt test: peak "))
            .and_then(|rest| rest.split_once(" ceiling "))
            .map(|(peak, ceiling)| {
                (
                    peak.parse::<usize>().unwrap(),
                    ceiling.parse::<usize>().unwrap(),
                )
            })
            .unwrap_or_else(|| panic!("{stderr}"));
        assert!(
            peak <= ceiling,
            "the peak {peak} passed the ceiling {ceiling}"
        );
    }

    #[test]
    #[ignore = "run by `i1_a_block_whose_starts_pass_the_budget_stops_with_u6003_before_any_task_runs`"]
    fn i1_starts_past_budget_scenario() {
        // A `together for` of 64 tasks under `--max-memory 1`, with all but 40 KiB of the budget
        // held: each start, and what its thread keeps while the batch forks, eats into the rest.
        let marked =
            Code(i64::try_from(marked as extern "C" fn(i64, i64) -> Returned as usize).unwrap());
        runtime::start(
            &["--max-memory".to_owned(), "1".to_owned()],
            BUDGET_META,
            move || {
                let room = runtime::test_room();
                let filler: Vec<u8> = Vec::with_capacity(room.saturating_sub(40 * 1024));
                let items = values::list();
                for number in 0..64 {
                    values::push(items, (number << 1) | 1);
                }
                let closure = values::closure(marked, 1);
                let value = tasks::together_for(closure, items, 0);
                drop(filler);
                values::release(items);
                values::release(closure);
                value
            },
        );
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i1_a_block_whose_starts_pass_the_budget_stops_with_u6003_before_any_task_runs() {
        // ADR 0113 rules 2 and 5, with a real budget: the block's bookkeeping and its tasks'
        // starts, which the threads keep while the batch forks, pass what the budget leaves; a
        // step is refused, U6003 at the block, and no task runs. (Whether the step refused is a
        // start or the next fork's export depends on how much each start's thread keeps.)
        let (status, stderr) = run_scenario("ffi::tests::i1_starts_past_budget_scenario");
        assert_eq!(status, Some(1), "{stderr}");
        assert!(
            stderr.starts_with("[U6003] Error: this call exceeds the memory limit of 1 MiB"),
            "{stderr}"
        );
        assert!(stderr.contains("src/c.una:2:3"), "at the block: {stderr}");
        assert!(!stderr.contains(MARK), "a task ran: {stderr}");
    }

    #[test]
    #[ignore = "run by `i11_a_panic_outside_a_copy_prints_as_before`"]
    fn i11_panic_outside_a_copy_scenario() {
        runtime::start(&[], LIMIT_META, || {
            let _ = std::thread::spawn(|| {
                #[allow(clippy::panic)]
                {
                    panic!("una-rt test: a panic outside a copy");
                }
            })
            .join();
            0
        });
    }

    /// Runs `scenario` in a process of its own. A scenario that runs past a minute is killed
    /// and fails the test, so a hang never holds the run. Its stderr goes to a file, which a
    /// full pipe cannot block.
    fn run_scenario(scenario: &str) -> (Option<i32>, String) {
        let exe = std::env::current_exe().unwrap();
        let path = exe.with_file_name(format!("{scenario}.stderr"));
        let mut child = Command::new(&exe)
            .args([
                "--ignored",
                "--exact",
                scenario,
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::fs::File::create(&path).unwrap())
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if std::time::Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{scenario} ran past a minute");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let stderr = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        (status.code(), stderr)
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i6_i11_a_failed_fork_ends_the_block_and_runs_no_task() {
        // ADR 0113 rule 2: a thread that cannot start, a refused step of an import or of an
        // export, and a panic during a copy each end the block before any task runs, with no
        // thread left waiting: U6003 at the block for the first three, with the message that
        // names the cause, and U8001 for the panic, whose message the panic hook keeps.
        let cases = [
            (
                "ffi::tests::i6_fork_spawn_failure_scenario",
                1,
                "[U6003] Error: a task of `together` could not run",
            ),
            (
                "ffi::tests::i6_fork_import_refused_scenario",
                1,
                "[U6003] Error: this call exceeds the memory limit of 4096 MiB",
            ),
            (
                "ffi::tests::i6_fork_export_limit_scenario",
                1,
                "[U6003] Error: this copy holds more objects than the native runtime copies at once (4294967295)",
            ),
            (
                "ffi::tests::i11_fork_import_panic_scenario",
                3,
                "[U8001] Error: internal error: the runtime panicked while it copied a value: a test made the import panic",
            ),
        ];
        for (scenario, code, first) in cases {
            let (status, stderr) = run_scenario(scenario);
            assert_eq!(status, Some(code), "{scenario}: {stderr}");
            assert!(stderr.starts_with(first), "{scenario}: {stderr}");
            assert!(
                stderr.contains("src/c.una:2:3"),
                "{scenario}: at the block: {stderr}"
            );
            assert!(!stderr.contains(MARK), "{scenario}: a task ran: {stderr}");
            assert!(!stderr.contains("panicked at"), "{scenario}: {stderr}");
        }
    }

    #[test]
    #[cfg_attr(miri, ignore = "runs a process of its own, which Miri cannot")]
    fn i11_a_panic_outside_a_copy_prints_as_before() {
        // ADR 0113 rule 5: the runtime's panic hook keeps a panic's message only inside a copy,
        // and passes every other panic to the hook before it, which prints it.
        let (_, stderr) = run_scenario("ffi::tests::i11_panic_outside_a_copy_scenario");
        assert!(
            stderr.contains("una-rt test: a panic outside a copy"),
            "{stderr}"
        );
    }
}
