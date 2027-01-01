//! A program that runs the emitted tests of a check point, and nothing else, over given records
//! (ADR 0102, amendment of 2026-12-25, item 7): each check point as it ships, and once more
//! without each of its conditions. `una-rt` compares what it prints with the runtime's own fast
//! path. Only tests build it: the feature `check-point-probe`.

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    AbiParam, InstBuilder, MemFlagsData, Signature, UserFuncName, Value, types,
};
use cranelift_codegen::{Context, ir};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module, default_libcall_names};
use cranelift_object::{ObjectBuilder, ObjectModule};
use una_core::check_point as at;

pub use super::Condition;
use super::{Check, emit, emit_conditions};
use crate::{CodegenError, internal, isa_for};

/// The words of a record.
pub const WORDS: usize = at::SIZE / 8;

/// A record, and what its code reads beside it.
#[derive(Clone, Debug)]
pub struct Case {
    /// The record's words, in their order. Those at [`at::ATTENTION`] and [`at::CHARGED`] hold the
    /// values of the two shared words: the program puts the words' addresses in the record.
    pub record: [u64; WORDS],
    /// The stack position.
    pub position: u64,
}

/// The check point that a variant of the program runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    /// A call.
    Enter,
    /// The return from a call.
    Leave,
    /// An iteration of a loop.
    Iteration,
}

/// The variants, in the order the program runs them: each check point as it ships, `None`, then
/// without each of its conditions.
pub fn variants() -> Vec<(Point, Option<Condition>)> {
    [Point::Enter, Point::Leave, Point::Iteration]
        .into_iter()
        .flat_map(|point| {
            let conditions = check(point, Value::from_u32(0)).conditions();
            std::iter::once(None)
                .chain(conditions.iter().copied().map(Some))
                .map(move |omitted| (point, omitted))
        })
        .collect()
}

/// The check point `point`, at the stack position `position`.
fn check(point: Point, position: Value) -> Check {
    match point {
        Point::Enter => Check::Enter(position),
        Point::Leave => Check::Leave,
        Point::Iteration => Check::Iteration,
    }
}

/// The offset of `word`, in bytes.
fn bytes(word: usize) -> Result<i32, CodegenError> {
    i32::try_from(word * 8).map_err(internal)
}

/// An object file for `triple` whose `main` runs each of [`variants`] over each of `cases` and
/// writes to the standard output, for each variant and then each case, 1 when the tests said "go
/// on" and else 0, then the record's words after them, all in the target's byte order. The two
/// addresses are written as their distance from what the record held, so 0 when unchanged.
pub fn object(triple: &str, cases: &[Case]) -> Result<Vec<u8>, CodegenError> {
    let isa = isa_for(triple.parse().map_err(internal)?)?;
    let builder = ObjectBuilder::new(isa, "probe", default_libcall_names()).map_err(internal)?;
    let mut module = ObjectModule::new(builder);
    let variants = variants();
    let row = WORDS + 1;
    let out_len = variants.len() * cases.len() * row * 8;

    let words: Vec<u8> = cases
        .iter()
        .flat_map(|case| case.record.iter().chain([&case.position]))
        .flat_map(|word| word.to_le_bytes())
        .collect();
    let input = data(&mut module, "probe_cases", |description| {
        description.define(words.into_boxed_slice());
    })?;
    // The record, then the two shared words.
    let record = data(&mut module, "probe_record", |description| {
        description.define_zeroinit(at::SIZE + 16);
    })?;
    let output = data(&mut module, "probe_output", |description| {
        description.define_zeroinit(out_len);
    })?;

    let mut tested = Vec::new();
    for (index, &(point, omitted)) in variants.iter().enumerate() {
        tested.push(variant(&mut module, index, point, omitted)?);
    }
    main(&mut module, &tested, cases.len(), [input, record, output])?;
    module.finish().emit().map_err(internal)
}

/// A writable data object of 8-byte alignment that `define` fills.
fn data(
    module: &mut ObjectModule,
    name: &str,
    define: impl FnOnce(&mut DataDescription),
) -> Result<DataId, CodegenError> {
    let id = module
        .declare_data(name, Linkage::Local, true, false)
        .map_err(internal)?;
    let mut description = DataDescription::new();
    description.set_align(8);
    define(&mut description);
    module.define_data(id, &description).map_err(internal)?;
    Ok(id)
}

/// A signature of `params` and `returns`.
fn signature(module: &ObjectModule, params: &[ir::Type], returns: &[ir::Type]) -> Signature {
    let mut signature = module.make_signature();
    signature.params = params.iter().copied().map(AbiParam::new).collect();
    signature.returns = returns.iter().copied().map(AbiParam::new).collect();
    signature
}

/// Defines the function `id` with the body that `body` builds, every block sealed after it.
fn define(
    module: &mut ObjectModule,
    id: FuncId,
    signature: Signature,
    body: impl FnOnce(&mut ObjectModule, &mut FunctionBuilder<'_>, &[Value]) -> Result<(), CodegenError>,
) -> Result<(), CodegenError> {
    let mut context = Context::new();
    context.func.signature = signature;
    context.func.name = UserFuncName::user(0, id.as_u32());
    let mut functions = FunctionBuilderContext::new();
    let mut builder = FunctionBuilder::new(&mut context.func, &mut functions);
    let block = builder.create_block();
    builder.append_block_params_for_function_params(block);
    builder.switch_to_block(block);
    let params = builder.block_params(block).to_vec();
    body(module, &mut builder, &params)?;
    builder.seal_all_blocks();
    builder.finalize(module.target_config());
    module.define_function(id, &mut context).map_err(internal)
}

/// The function of a variant: from a record's address and a stack position, 1 when the emitted
/// tests go on and 0 when they ask the runtime.
fn variant(
    module: &mut ObjectModule,
    index: usize,
    point: Point,
    omitted: Option<Condition>,
) -> Result<FuncId, CodegenError> {
    let signature = signature(module, &[types::I64, types::I64], &[types::I64]);
    let id = module
        .declare_function(&format!("probe_{index}"), Linkage::Local, &signature)
        .map_err(internal)?;
    define(module, id, signature, |_, builder, params| {
        let &[hot, position] = params else {
            return Err(internal("a variant takes a record and a position"));
        };
        let check = check(point, position);
        let go_on = builder.create_block();
        let ask = builder.create_block();
        match omitted {
            None => emit(builder, hot, check, go_on, ask),
            Some(omitted) => {
                let kept: Vec<Condition> = check
                    .conditions()
                    .iter()
                    .copied()
                    .filter(|&condition| condition != omitted)
                    .collect();
                emit_conditions(builder, hot, check, &kept, go_on, ask);
            }
        }
        for (block, answer) in [(go_on, 1), (ask, 0)] {
            builder.switch_to_block(block);
            let answer = builder.ins().iconst(types::I64, answer);
            builder.ins().return_(&[answer]);
        }
        Ok(())
    })?;
    Ok(id)
}

/// Defines `main`: for each function of `tested`, a loop over `cases` cases that makes the record
/// anew, calls the function and keeps its answer and the record, then one `write` of it all.
fn main(
    module: &mut ObjectModule,
    tested: &[FuncId],
    cases: usize,
    [input, record, output]: [DataId; 3],
) -> Result<(), CodegenError> {
    let flags = MemFlagsData::trusted();
    let size = i64::try_from(cases).map_err(internal)?;
    let row = bytes(WORDS + 1)?;
    let write = signature(module, &[types::I32, types::I64, types::I64], &[types::I64]);
    let write = module
        .declare_function("write", Linkage::Import, &write)
        .map_err(internal)?;
    let signature = signature(module, &[types::I32, types::I64], &[types::I32]);
    let id = module
        .declare_function("main", Linkage::Export, &signature)
        .map_err(internal)?;
    define(module, id, signature, |module, builder, _| {
        let [input, record, output] = [input, record, output].map(|data| {
            let data = module.declare_data_in_func(data, builder.func);
            builder.ins().symbol_value(types::I64, data)
        });
        let word = builder.ins().iadd_imm_s(record, i64::from(bytes(WORDS)?));
        let charged = builder
            .ins()
            .iadd_imm_s(record, i64::from(bytes(WORDS + 1)?));
        let shared = [(at::ATTENTION, word), (at::CHARGED, charged)];
        let mut to = output;
        for &function in tested {
            let function = module.declare_func_in_func(function, builder.func);
            let (head, done) = (builder.create_block(), builder.create_block());
            for _ in 0..3 {
                builder.append_block_param(head, types::I64);
            }
            builder.append_block_param(done, types::I64);
            let left = builder.ins().iconst(types::I64, size);
            builder
                .ins()
                .jump(head, &[input.into(), to.into(), left.into()]);
            builder.switch_to_block(head);
            let &[from, into, left] = builder.block_params(head) else {
                return Err(internal("the loop lost its state"));
            };
            for index in 0..WORDS {
                let at = bytes(index)?;
                let value = builder.ins().load(types::I64, flags, from, at);
                match shared.iter().find(|(field, _)| *field == at) {
                    Some(&(_, address)) => {
                        builder.ins().store(flags, value, address, 0);
                        builder.ins().store(flags, address, record, at);
                    }
                    None => {
                        builder.ins().store(flags, value, record, at);
                    }
                }
            }
            let position = builder.ins().load(types::I64, flags, from, bytes(WORDS)?);
            let call = builder.ins().call(function, &[record, position]);
            let answer = builder
                .inst_results(call)
                .first()
                .copied()
                .ok_or_else(|| internal("a variant lost its answer"))?;
            builder.ins().store(flags, answer, into, 0);
            for index in 0..WORDS {
                let at = bytes(index)?;
                let mut value = builder.ins().load(types::I64, flags, record, at);
                if let Some(&(_, address)) = shared.iter().find(|(field, _)| *field == at) {
                    value = builder.ins().isub(value, address);
                }
                builder.ins().store(flags, value, into, bytes(index + 1)?);
            }
            let from = builder.ins().iadd_imm_s(from, i64::from(row));
            let into = builder.ins().iadd_imm_s(into, i64::from(row));
            let left = builder.ins().iadd_imm_s(left, -1);
            let more = builder.ins().icmp_imm_s(IntCC::NotEqual, left, 0);
            builder.ins().brif(
                more,
                head,
                &[from.into(), into.into(), left.into()],
                done,
                &[into.into()],
            );
            builder.switch_to_block(done);
            to = builder
                .block_params(done)
                .first()
                .copied()
                .ok_or_else(|| internal("the loop lost its end"))?;
        }
        let out = builder.ins().iconst(types::I32, 1);
        let len = builder.ins().isub(to, output);
        let write = module.declare_func_in_func(write, builder.func);
        builder.ins().call(write, &[out, output, len]);
        let zero = builder.ins().iconst(types::I32, 0);
        builder.ins().return_(&[zero]);
        Ok(())
    })
}
