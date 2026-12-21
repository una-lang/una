//! The shapes of the entries of package functions, and the only ways to declare, call and take
//! the address of one (ADR 0107 rules 6 and 7, #1497 step R6b, the Q1 ruling).
//!
//! A function whose results are the results of a call with `edit` arguments returns them as
//! multiple results, in the slot order of rule 7 item 4 (`docs/adr/0107-data-layout.md`:141):
//! `[tag, r1, ..., rk, payload]`. Cranelift returns at most two integers in registers with the
//! default convention on x86-64, so the mechanism depends on the count of slots:
//!
//! | Shape | Slots | Convention | Results |
//! |---|---|---|---|
//! | [`Shape::Pair`] | 2 | the target's default | `(value-or-payload, status)` in registers |
//! | [`Shape::Regs`] | 3 to [`CAPACITY`] | `CallConv::Tail` | one register per slot; a raw result (P2b of #3319) is `[tag, result, payload]` with the result in its machine type |
//! | [`Shape::Sret`] | more than [`CAPACITY`] | the target's default, with an explicit `StructReturn` | a stack slot of the caller |
//!
//! The implicit-sret flags of Cranelift (`enable_multi_ret_implicit_sret`,
//! `enable_llvm_abi_extensions`) stay unset (a test pins it). A function that Rust or the runtime
//! calls, or whose address is taken, keeps the default convention: [`address_of`] refuses any
//! other declaration, and an entry of another shape is a [`Entry`], whose code is reached only
//! through [`Entry::call`]. The register-or-stack split is a choice of the Cranelift path, not a
//! reading of rule 7; it stays independent of the release backend only while no executable
//! links objects from both backends (Q1 ruling, condition L9).

use cranelift_codegen::ir::{
    self, AbiParam, ArgumentPurpose, InstBuilder, MemFlagsData, StackSlotData, StackSlotKind, types,
};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::FunctionBuilder;
use cranelift_module::{FuncId, Linkage, Module};
use cranelift_object::ObjectModule;

use crate::{CodegenError, internal};

/// The most slots an entry returns in registers, on every target: aarch64's `Tail` returns in
/// x2 to x7, the smaller of the two limits (x86-64's `Tail` has eight). A uniform limit gives a
/// program the same [`Shape`] on every target.
pub(crate) const CAPACITY: usize = 6;

/// The shape of an entry's results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Two words, the value or the failure and the status, on the default convention: every
    /// entry but those of marked functions.
    Pair,
    /// `[tag, r1..rk, payload]` in registers, on `CallConv::Tail`.
    Regs,
    /// `[tag, r1..rk, payload]` at 8-byte offsets of a stack slot the caller passes as an
    /// explicit `StructReturn` parameter, first, on the default convention.
    Sret,
}

/// The shape of an entry whose results are `slots`, counted as expanded words: two slots are a
/// [`Shape::Pair`], 3 to [`CAPACITY`] a [`Shape::Regs`], more a [`Shape::Sret`]. Every slot of
/// a marked function is an `I64` word (R6b); a raw result (P2b of #3319) is the one slot of
/// `[tag, result, payload]` in its machine type, always a `Regs`, and an unboxed option counts
/// as its three values (ADR 0107 rule 3a item 6), so the count is of expanded slots.
pub(crate) fn entry_shape(slots: &[ir::Type]) -> Shape {
    match slots.len() {
        0..=2 => Shape::Pair,
        n if n <= CAPACITY => Shape::Regs,
        _ => Shape::Sret,
    }
}

/// The signature of an entry of `shape` with `params` word parameters and `slots` result
/// slots, for a target whose default convention is `default`. A `Pair` returns two words; a
/// `Regs` returns its slots on `Tail`; a `Sret` takes the slot's address first and returns
/// nothing, Cranelift returning the address itself where the target's convention does.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn signature(
    default: CallConv,
    shape: Shape,
    params: usize,
    slots: usize,
) -> ir::Signature {
    typed_signature(
        default,
        shape,
        &vec![types::I64; params],
        &vec![types::I64; slots],
    )
}

/// [`signature`] with the type of each parameter and of each result slot: a word is an
/// `I64`, and a raw value of ADR 0107 rule 1 its machine type (rule 7 item 1, ruling Q1 of
/// #3319). A `Pair` returns two words whatever `slots` says, and a `Sret` returns nothing.
pub(crate) fn typed_signature(
    default: CallConv,
    shape: Shape,
    params: &[ir::Type],
    slots: &[ir::Type],
) -> ir::Signature {
    let call_conv = match shape {
        Shape::Regs => CallConv::Tail,
        Shape::Pair | Shape::Sret => default,
    };
    let mut signature = ir::Signature::new(call_conv);
    if shape == Shape::Sret {
        signature
            .params
            .push(AbiParam::special(types::I64, ArgumentPurpose::StructReturn));
    }
    for &param in params {
        signature.params.push(AbiParam::new(param));
    }
    match shape {
        Shape::Pair => {
            for _ in 0..2 {
                signature.returns.push(AbiParam::new(types::I64));
            }
        }
        Shape::Regs => {
            for &slot in slots {
                signature.returns.push(AbiParam::new(slot));
            }
        }
        Shape::Sret => {}
    }
    signature
}

/// The shape `signature` has: `Tail` is a `Regs`, a `StructReturn` parameter a `Sret`, any
/// other a `Pair`. A signature that mixes them is none.
pub(crate) fn shape_of(signature: &ir::Signature, default: CallConv) -> Option<Shape> {
    let sret = signature.uses_struct_return_param();
    match (signature.call_conv, sret) {
        (CallConv::Tail, false) => Some(Shape::Regs),
        (conv, true) if conv == default && signature.returns.is_empty() => Some(Shape::Sret),
        (conv, false) if conv == default && signature.returns.len() == 2 => Some(Shape::Pair),
        _ => None,
    }
}

/// The byte offset of slot `index` in the stack slot of a [`Shape::Sret`].
pub(crate) fn offset(index: usize) -> Result<i32, CodegenError> {
    index
        .checked_mul(8)
        .and_then(|bytes| i32::try_from(bytes).ok())
        .ok_or_else(|| internal("a result slot lies beyond the stack slot's range"))
}

/// An entry of a package function: its code and its shape. Its fields are private to this
/// module, so its code is called only through [`Entry::call`], with the signature it was
/// declared with; its address is never taken (a function used as a value is a lambda that calls
/// it, and [`address_of`] refuses any shape but [`Shape::Pair`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    id: FuncId,
    shape: Shape,
    /// The count of slots: 2 for a `Pair`, k + 2 for k results otherwise.
    slots: usize,
}

/// The results of a call of an [`Entry`], each an owned word on success.
pub(crate) enum Called {
    /// A `Pair`: the value, or the failure when `status` is not 0.
    Word {
        /// The value or the failure.
        value: ir::Value,
        /// 0, 1 for a failure, 2 for a stop.
        status: ir::Value,
    },
    /// A `Regs` or a `Sret`: the tag, the k results, read only when the tag is 0, and the
    /// payload, read only when it is not.
    Items {
        /// 0, 1 for a failure, 2 for a stop.
        tag: ir::Value,
        /// The results in order: the `edit` parameters, then the declared result.
        items: Vec<ir::Value>,
        /// The failure, or the stop's word.
        payload: ir::Value,
    },
}

impl Entry {
    /// Declares the local function `name` with `params` word parameters and `slots` results,
    /// with the [`Shape`] [`entry_shape`] gives them. With two slots or fewer it is a `Pair`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn declare(
        module: &mut ObjectModule,
        name: &str,
        params: usize,
        slots: &[ir::Type],
    ) -> Result<Entry, CodegenError> {
        Entry::declare_typed(module, name, &vec![types::I64; params], slots)
    }

    /// [`Entry::declare`] with the type of each parameter: a word is an `I64`, a raw value of
    /// ADR 0107 rule 1 its machine type (rule 7 item 1, ruling Q1 of #3319). A raw result
    /// slot, of a type other than `I64`, is returned only in registers: a [`Shape::Sret`],
    /// whose slots are loaded as words, refuses one, as a [`Shape::Pair`] does.
    pub(crate) fn declare_typed(
        module: &mut ObjectModule,
        name: &str,
        params: &[ir::Type],
        slots: &[ir::Type],
    ) -> Result<Entry, CodegenError> {
        let shape = entry_shape(slots);
        if shape != Shape::Regs && slots.iter().any(|&slot| slot != types::I64) {
            return Err(internal(format!(
                "a raw result slot in an entry of shape {shape:?}"
            )));
        }
        let count = match shape {
            Shape::Pair => 2,
            Shape::Regs | Shape::Sret => slots.len(),
        };
        let default = module.target_config().default_call_conv;
        let signature = typed_signature(default, shape, params, slots);
        let id = module
            .declare_function(name, Linkage::Local, &signature)
            .map_err(internal)?;
        Ok(Entry {
            id,
            shape,
            slots: count,
        })
    }

    /// The entry's shape.
    pub(crate) fn shape(&self) -> Shape {
        self.shape
    }

    /// The count of its results besides the tag and the payload: 0 for a `Pair`.
    pub(crate) fn items(&self) -> usize {
        match self.shape {
            Shape::Pair => 0,
            Shape::Regs | Shape::Sret => self.slots.saturating_sub(2),
        }
    }

    /// The function the entry declares, for its definition only ([`crate::Emitter::drain`]).
    pub(crate) fn defined(&self) -> FuncId {
        self.id
    }

    /// Calls the entry with `args` in `builder`'s function: its results, by shape. A `Sret`
    /// passes the address of `slot`, the function's one stack slot for overflow results, made
    /// or grown here to hold this entry's slots; every slot is loaded at once, before any other
    /// call can write the stack slot again. A count of results other than the declared one is
    /// an internal error, never truncated.
    pub(crate) fn call(
        &self,
        module: &mut ObjectModule,
        builder: &mut FunctionBuilder<'_>,
        args: &[ir::Value],
        slot: &mut Option<ir::StackSlot>,
    ) -> Result<Called, CodegenError> {
        let callee = module.declare_func_in_func(self.id, builder.func);
        match self.shape {
            Shape::Pair => {
                let call = builder.ins().call(callee, args);
                let results = builder.inst_results(call);
                let (Some(&value), Some(&status), 2) =
                    (results.first(), results.get(1), results.len())
                else {
                    return Err(internal("a call lost its result"));
                };
                Ok(Called::Word { value, status })
            }
            Shape::Regs => {
                let call = builder.ins().call(callee, args);
                let results = builder.inst_results(call).to_vec();
                if results.len() != self.slots {
                    return Err(internal(format!(
                        "a call of {} result slots gave {}",
                        self.slots,
                        results.len()
                    )));
                }
                split(results)
            }
            Shape::Sret => {
                let bytes = u32::try_from(self.slots.saturating_mul(8)).map_err(internal)?;
                let stack = match *slot {
                    Some(stack) => {
                        let data = builder
                            .func
                            .sized_stack_slots
                            .get_mut(stack)
                            .ok_or_else(|| internal("a result slot of no stack slot"))?;
                        data.size = data.size.max(bytes);
                        stack
                    }
                    None => {
                        let stack = builder.create_sized_stack_slot(StackSlotData::new(
                            StackSlotKind::ExplicitSlot,
                            bytes,
                            3,
                        ));
                        *slot = Some(stack);
                        stack
                    }
                };
                let address = builder.ins().stack_addr(types::I64, stack, 0);
                let mut passed = vec![address];
                passed.extend_from_slice(args);
                builder.ins().call(callee, &passed);
                let mut results = Vec::with_capacity(self.slots);
                for index in 0..self.slots {
                    let at = offset(index)?;
                    results.push(builder.ins().load(
                        types::I64,
                        MemFlagsData::trusted(),
                        address,
                        at,
                    ));
                }
                split(results)
            }
        }
    }
}

/// `[tag, r1..rk, payload]` as a [`Called::Items`].
fn split(mut results: Vec<ir::Value>) -> Result<Called, CodegenError> {
    if results.len() < 3 {
        return Err(internal("a multiple-result call lost its slots"));
    }
    let payload = results
        .pop()
        .ok_or_else(|| internal("a multiple-result call lost its payload"))?;
    let tag = results.remove(0);
    Ok(Called::Items {
        tag,
        items: results,
        payload,
    })
}

/// Whether the code of `id` may be reached through its address: its declaration uses the
/// target's default convention and takes no `StructReturn` parameter, the only signature that
/// a Rust caller (`una_rt_start`, a closure's `invoke`) or an indirect call assumes. Every
/// address of a function's code, in code or in data, is checked here first; the check is in
/// release builds too.
pub(crate) fn addressable(module: &ObjectModule, id: FuncId) -> Result<(), CodegenError> {
    let signature = &module.declarations().get_function_decl(id).signature;
    let default = module.target_config().default_call_conv;
    if signature.call_conv != default || signature.uses_struct_return_param() {
        return Err(internal(format!(
            "the address of a function of convention {} with{} a struct return was taken",
            signature.call_conv,
            if signature.uses_struct_return_param() {
                ""
            } else {
                "out"
            }
        )));
    }
    Ok(())
}

/// The address of the code of `id` in `builder`'s function, once [`addressable`] allows it.
pub(crate) fn address_of(
    module: &mut ObjectModule,
    builder: &mut FunctionBuilder<'_>,
    id: FuncId,
) -> Result<ir::Value, CodegenError> {
    addressable(module, id)?;
    let pointer = module.target_config().pointer_type();
    let code = module.declare_func_in_func(id, builder.func);
    Ok(builder.ins().func_addr(pointer, code))
}

/// A reference to the code of `id` for a data object, once [`addressable`] allows it.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn address_in_data(
    module: &mut ObjectModule,
    id: FuncId,
    data: &mut cranelift_module::DataDescription,
) -> Result<ir::FuncRef, CodegenError> {
    addressable(module, id)?;
    Ok(module.declare_func_in_data(id, data))
}
