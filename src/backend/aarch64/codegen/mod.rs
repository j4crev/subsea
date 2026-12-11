use crate::ast::{BitwiseUnaryOp, CompareOp, ExprOp, MathOp};
use crate::backend::{AnnotationCollector, BackendError, RuntimeEmitter};
use crate::diagnostic::ProgramOrigins;
use crate::ir;
use std::cell::Cell;
use std::collections::HashMap;

use super::asm;

mod data;
mod expr;
mod intrinsics;
mod runtime;

use data::*;
use expr::*;
use intrinsics::*;
use runtime::*;

thread_local! {
    static NEXT_LABEL_ID: Cell<usize> = const { Cell::new(0) };
}

fn reset_label_ids() {
    NEXT_LABEL_ID.with(|cell| cell.set(0));
}

fn next_label_id() -> usize {
    NEXT_LABEL_ID.with(|cell| {
        let id = cell.get() + 1;
        cell.set(id);
        id
    })
}

#[derive(Clone, Copy)]
enum FrameKind {
    None,
    CallOnly,
    Full(usize),
}

fn label_frame_kind(label: &ir::Label) -> FrameKind {
    const FRAME_PREFIX: usize = 48;
    if !label.stack.slots.is_empty() {
        return FrameKind::Full(stack_frame_size(&label.stack) + FRAME_PREFIX);
    }
    let uses_callee_saved_scratch = label.instructions.iter().any(|instruction| {
        matches!(
            instruction,
            ir::Instruction::Assign {
                value: ir::Value::IntrinsicCall {
                    op: crate::ast::IntrinsicOp::Sqrt,
                    width,
                    ..
                },
                ..
            } | ir::Instruction::AssignIf {
                value: ir::Value::IntrinsicCall {
                    op: crate::ast::IntrinsicOp::Sqrt,
                    width,
                    ..
                },
                ..
            } if !width.is_float()
        )
    });
    if uses_callee_saved_scratch {
        return FrameKind::Full(FRAME_PREFIX);
    }
    let needs_link_register = label.instructions.iter().any(|instruction| {
        matches!(
            instruction,
            ir::Instruction::Call { .. }
                | ir::Instruction::Runtime(ir::RuntimeOperation::Print { .. })
        )
    });
    if needs_link_register {
        FrameKind::CallOnly
    } else {
        FrameKind::None
    }
}

fn emit_prologue(asm: &mut String, frame: FrameKind) {
    match frame {
        FrameKind::None => {}
        FrameKind::CallOnly => {
            asm::instruction(asm, "sub sp, sp, #16\n  stp x29, x30, [sp]\n  mov x29, sp");
        }
        FrameKind::Full(frame_size) => {
            emit_sp_adjust(asm, "sub", frame_size);
            asm::instruction(
                asm,
                "stp x29, x30, [sp]\n  mov x29, sp\n  stp x19, x20, [sp, #16]\n  str x21, [sp, #32]",
            );
        }
    }
}

fn emit_epilogue(asm: &mut String, frame: FrameKind) {
    match frame {
        FrameKind::None => {}
        FrameKind::CallOnly => {
            asm::instruction(asm, "ldp x29, x30, [sp]\n  add sp, sp, #16");
        }
        FrameKind::Full(frame_size) => {
            asm::instruction(
                asm,
                "ldp x19, x20, [sp, #16]\n  ldr x21, [sp, #32]\n  ldp x29, x30, [sp]",
            );
            emit_sp_adjust(asm, "add", frame_size);
        }
    }
}

#[derive(Clone, Copy)]
enum StackSlotKind {
    Scalar(crate::ast::MemoryWidth),
    Buffer,
    String,
}

struct LabelSymbols<'a> {
    source_entry: &'a str,
    entry_symbol: &'a str,
}

impl LabelSymbols<'_> {
    fn emit_label(&self, source_label: &str) -> String {
        if source_label == self.source_entry {
            self.entry_symbol.to_owned()
        } else {
            source_label.to_owned()
        }
    }
}

#[cfg(test)]
pub(crate) fn emit_for_target_with_entry(
    program: &ir::Program,
    target: crate::backend::Target,
    entry_symbol: &str,
) -> Result<String, BackendError> {
    emit_for_target_with_entry_and_origins(
        program,
        target,
        entry_symbol,
        &ProgramOrigins::default(),
        false,
    )
}

pub(crate) fn emit_for_target_with_entry_and_origins(
    program: &ir::Program,
    target: crate::backend::Target,
    entry_symbol: &str,
    origins: &ProgramOrigins,
    annotate: bool,
) -> Result<String, BackendError> {
    const FRAME_PREFIX: usize = 48;
    reset_label_ids();
    let mut asm = String::new();
    let mut annotations = AnnotationCollector::new(annotate);
    let mut print_helpers = AArch64PrintHelpers::default();
    let labels = LabelSymbols {
        source_entry: &program.entry,
        entry_symbol,
    };
    annotations.generated(&asm, "// compiler-generated: static data and text setup");
    emit_data(&mut asm, program, entry_symbol, &mut annotations, origins)?;
    asm::text(&mut asm);
    asm::global(&mut asm, entry_symbol);
    for label in &program.labels {
        if label.external && !label.instructions.is_empty() {
            asm::global(&mut asm, &labels.emit_label(&label.name));
        }
    }
    asm.push('\n');

    for label in &program.labels {
        if label.external && label.instructions.is_empty() {
            continue;
        }

        let slots = stack_slots(&label.stack, FRAME_PREFIX);
        let slot_kinds = stack_slot_kinds(&label.stack);
        let frame = label_frame_kind(label);
        let constants = label.collect_constants();
        annotations.source_label(&asm, "//", origins, &label.name);
        asm::label(&mut asm, &labels.emit_label(&label.name));
        if !matches!(frame, FrameKind::None) {
            annotations.generated(&asm, "// compiler-generated: function prologue");
            emit_prologue(&mut asm, frame);
        }
        emit_stack_buffer_initializers(
            &mut asm,
            &label.stack,
            &slots,
            &label.name,
            &label.instructions,
            &mut annotations,
            origins,
        );
        for (index, instruction) in label.instructions.iter().enumerate() {
            if !matches!(instruction, ir::Instruction::StackBuffer { .. }) {
                annotations.source_instruction(&asm, "//", origins, &label.name, index);
            }
            let instruction = remap_instruction_symbols(instruction, &labels);
            emit_instruction(
                &mut asm,
                &instruction,
                &slots,
                &slot_kinds,
                &constants,
                frame,
                target,
                &mut print_helpers,
            )
            .map_err(|message| BackendError::new(message).at(&label.name, index))?;
        }
    }

    emit_aarch64_print_helpers(&mut asm, &print_helpers);

    annotations.apply(&mut asm);
    Ok(asm)
}

fn remap_entry(target: &str, program: &ir::Program, entry_symbol: &str) -> String {
    LabelSymbols {
        source_entry: &program.entry,
        entry_symbol,
    }
    .emit_label(target)
}

fn remap_instruction_symbols(
    instruction: &ir::Instruction,
    labels: &LabelSymbols,
) -> ir::Instruction {
    let mut instruction = instruction.clone();
    match &mut instruction {
        ir::Instruction::Assign { dst, value } => {
            remap_operand_symbols(dst, labels);
            remap_value_symbols(value, labels);
        }
        ir::Instruction::AssignIf {
            dst,
            value,
            condition,
        } => {
            remap_operand_symbols(dst, labels);
            remap_value_symbols(value, labels);
            remap_condition_symbols(condition, labels);
        }
        ir::Instruction::WideAssign { lhs, rhs, .. } => {
            remap_operand_symbols(lhs, labels);
            remap_operand_symbols(rhs, labels);
        }
        ir::Instruction::Call { target } | ir::Instruction::Jmp { target, .. } => {
            remap_control_target_symbols(target, labels);
            if let ir::Instruction::Jmp {
                condition: Some(condition),
                ..
            } = &mut instruction
            {
                remap_condition_symbols(condition, labels);
            }
        }
        ir::Instruction::Stack { value, .. } => remap_operand_symbols(value, labels),
        ir::Instruction::StackString { value, .. } => {
            if let ir::StringInitializer::Slice { ptr, len } = value {
                remap_operand_symbols(ptr, labels);
                remap_operand_symbols(len, labels);
            }
        }
        ir::Instruction::Push { src } => remap_operand_symbols(src, labels),
        ir::Instruction::Pop { dst } => remap_operand_symbols(dst, labels),
        ir::Instruction::Runtime(operation) => remap_runtime_symbols(operation, labels),
        ir::Instruction::PairAssign { .. }
        | ir::Instruction::Const { .. }
        | ir::Instruction::Exit { .. }
        | ir::Instruction::Label { .. }
        | ir::Instruction::Nop
        | ir::Instruction::Ret
        | ir::Instruction::StackBuffer { .. }
        | ir::Instruction::Syscall
        | ir::Instruction::InlineAsm { .. } => {}
    }
    instruction
}

fn remap_control_target_symbols(target: &mut ir::ControlTarget, labels: &LabelSymbols) {
    match target {
        ir::ControlTarget::Label(target) => *target = labels.emit_label(target),
        ir::ControlTarget::Operand(operand) => remap_operand_symbols(operand, labels),
    }
}

fn remap_runtime_symbols(operation: &mut ir::RuntimeOperation, labels: &LabelSymbols) {
    match operation {
        ir::RuntimeOperation::Print { parts } => {
            for part in parts {
                match part {
                    ir::PrintPart::FormattedOperand { operand, .. }
                    | ir::PrintPart::Operand(operand) => remap_operand_symbols(operand, labels),
                    ir::PrintPart::Binding(_) | ir::PrintPart::Literal(_) => {}
                }
            }
        }
        ir::RuntimeOperation::Read { dst, len, .. } => {
            remap_operand_symbols(dst, labels);
            remap_operand_symbols(len, labels);
        }
        ir::RuntimeOperation::Release { ptr, len } => {
            remap_operand_symbols(ptr, labels);
            remap_operand_symbols(len, labels);
        }
    }
}

fn remap_value_symbols(value: &mut ir::Value, labels: &LabelSymbols) {
    match value {
        ir::Value::Operand(operand) | ir::Value::BitwiseUnary { operand, .. } => {
            remap_operand_symbols(operand, labels);
        }
        ir::Value::Binary { lhs, rhs, .. } | ir::Value::FloatBinary { lhs, rhs, .. } => {
            remap_operand_symbols(lhs, labels);
            remap_operand_symbols(rhs, labels);
        }
        ir::Value::Expression { lhs, rhs, .. } => {
            remap_value_symbols(lhs, labels);
            remap_value_symbols(rhs, labels);
        }
        ir::Value::Condition(condition) => remap_condition_symbols(condition, labels),
        ir::Value::IntrinsicCall { args, .. } => {
            for operand in args {
                remap_operand_symbols(operand, labels);
            }
        }
        ir::Value::PlatformReserve { len } => remap_operand_symbols(len, labels),
        ir::Value::StringBytes { .. } => {}
    }
}

fn remap_condition_symbols(condition: &mut ir::Condition, labels: &LabelSymbols) {
    let (lhs, rhs) = match condition {
        ir::Condition::Compare { lhs, rhs, .. }
        | ir::Condition::BitwiseAndZero { lhs, rhs, .. } => (lhs, rhs),
    };
    remap_operand_symbols(lhs, labels);
    remap_operand_symbols(rhs, labels);
}

fn remap_operand_symbols(operand: &mut ir::Operand, labels: &LabelSymbols) {
    match operand {
        ir::Operand::Pointer(name) => *name = labels.emit_label(name),
        ir::Operand::Memory { address, .. } | ir::Operand::AddressOf(address) => {
            remap_address_symbols(address, labels);
        }
        ir::Operand::Converted { operand, .. } | ir::Operand::Cast { operand, .. } => {
            remap_operand_symbols(operand, labels);
        }
        ir::Operand::Immediate(_)
        | ir::Operand::FloatLiteral(_)
        | ir::Operand::Name(_)
        | ir::Operand::StringProperty { .. }
        | ir::Operand::TargetRegister(_) => {}
    }
}

fn remap_address_symbols(address: &mut ir::Address, labels: &LabelSymbols) {
    let remap = |term: &mut ir::AddressTerm| {
        if let ir::AddressTerm::Name(name) = term {
            *name = labels.emit_label(name);
        }
    };
    remap(&mut address.first);
    for (_, term) in &mut address.rest {
        remap(term);
    }
}

fn emit_instruction(
    asm: &mut String,
    instruction: &ir::Instruction,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
    constants: &HashMap<String, ir::ConstValue>,
    frame: FrameKind,
    target: crate::backend::Target,
    print_helpers: &mut AArch64PrintHelpers,
) -> Result<(), String> {
    match instruction {
        ir::Instruction::Assign { dst, value } => {
            emit_assignment(asm, dst, value, slots, slot_kinds, constants, target)
        }
        ir::Instruction::PairAssign { dst, op, lhs, rhs } => {
            validate_aarch64_pair_register("Pair arithmetic destination high register", &dst.high)?;
            validate_aarch64_pair_register("Pair arithmetic destination low register", &dst.low)?;
            validate_aarch64_pair_register("Pair arithmetic right high register", &rhs.high)?;
            validate_aarch64_pair_register("Pair arithmetic right low register", &rhs.low)?;
            if dst != lhs {
                return Err(String::from(
                    "AArch64 pair arithmetic destination must match the left operand pair",
                ));
            }
            if dst.high == dst.low {
                return Err(String::from(
                    "AArch64 pair arithmetic destination registers must differ",
                ));
            }
            if rhs.high == dst.low {
                return Err(String::from(
                    "AArch64 pair arithmetic right high register cannot overlap destination low register",
                ));
            }
            let (first, second) = match op {
                crate::ast::PairBinaryOp::Add => ("adds", "adc"),
                crate::ast::PairBinaryOp::Subtract => ("subs", "sbc"),
            };
            asm::instruction(
                asm,
                format_args!(
                    "{first} {}, {}, {}\n  {second} {}, {}, {}",
                    dst.low, lhs.low, rhs.low, dst.high, lhs.high, rhs.high
                ),
            );
            Ok(())
        }
        ir::Instruction::WideAssign {
            dst,
            signed,
            division,
            lhs,
            rhs,
        } => {
            if dst.high != "x1" || dst.low != "x0" {
                return Err(format!(
                    "AArch64 widened math destination must be x1:x0, found {}:{}",
                    dst.high, dst.low
                ));
            }
            if operand_uses_register(lhs, "x16")
                || operand_uses_register(lhs, "x17")
                || operand_uses_register(rhs, "x16")
                || operand_uses_register(rhs, "x17")
            {
                return Err(String::from(
                    "AArch64 widened math operands cannot use x16 or x17 scratch registers",
                ));
            }
            emit_value(asm, "x16", lhs, slots)?;
            emit_value(asm, "x17", rhs, slots)?;
            if *division {
                asm::instruction(
                    asm,
                    format_args!(
                        "{} x0, x16, x17\n  msub x1, x0, x17, x16",
                        if *signed { "sdiv" } else { "udiv" }
                    ),
                );
            } else {
                asm::instruction(
                    asm,
                    format_args!(
                        "mul x0, x16, x17\n  {} x1, x16, x17",
                        if *signed { "smulh" } else { "umulh" }
                    ),
                );
            }
            Ok(())
        }
        ir::Instruction::AssignIf {
            dst,
            value,
            condition,
        } => {
            let skip = format!(".L.__subsea.aarch64.assign_if_skip_{}", next_label_id());
            emit_condition_branch(asm, condition, &skip, false, slots)?;
            emit_assignment(asm, dst, value, slots, slot_kinds, constants, target)?;
            asm::label(asm, &skip);
            Ok(())
        }
        ir::Instruction::Call { target } => {
            match target {
                ir::ControlTarget::Label(target) => asm::call(asm, target),
                ir::ControlTarget::Operand(target) => {
                    validate_control_target(target, slot_kinds, "call")?;
                    emit_value(asm, "x16", target, slots)?;
                    asm::call_register(asm, "x16");
                }
            }
            Ok(())
        }
        ir::Instruction::Exit { code } => {
            if !target.supports_runtime(crate::backend::RuntimeOperation::Exit) {
                return unsupported("linux.exit on freestanding target");
            }
            AArch64RuntimeEmitter {
                slots,
                slot_kinds,
                constants,
                print_helpers: None,
            }
            .emit_exit(asm, *code)
            .map_err(|error| error.message)
        }
        ir::Instruction::Jmp { target, condition } => {
            if let Some(condition) = condition {
                let skip = format!(".L.__subsea.aarch64.jmp_skip_{}", next_label_id());
                emit_condition_branch(asm, condition, &skip, false, slots)?;
                emit_control_target(asm, target, slots, slot_kinds)?;
                asm::label(asm, &skip);
                Ok(())
            } else {
                emit_control_target(asm, target, slots, slot_kinds)
            }
        }
        ir::Instruction::Label { name } => {
            asm::label(asm, name);
            Ok(())
        }
        ir::Instruction::Nop => {
            asm::instruction(asm, "nop");
            Ok(())
        }
        ir::Instruction::Runtime(operation) => {
            let runtime = match operation {
                ir::RuntimeOperation::Print { .. } => crate::backend::RuntimeOperation::Write,
                ir::RuntimeOperation::Read { .. } => crate::backend::RuntimeOperation::Read,
                ir::RuntimeOperation::Release { .. } => crate::backend::RuntimeOperation::Release,
            };
            if !target.supports_runtime(runtime) {
                return unsupported("Linux runtime operation on freestanding target");
            }
            AArch64RuntimeEmitter {
                slots,
                slot_kinds,
                constants,
                print_helpers: Some(print_helpers),
            }
            .emit_runtime(asm, operation)
            .map_err(|error| error.message)
        }
        ir::Instruction::Ret => {
            emit_epilogue(asm, frame);
            asm::ret(asm);
            Ok(())
        }
        ir::Instruction::Stack { name, width, value } => {
            let dst = stack_operand(name, Some(*width), slots)?;
            emit_assignment(
                asm,
                &dst,
                &ir::Value::Operand(value.clone()),
                slots,
                slot_kinds,
                constants,
                target,
            )
        }
        ir::Instruction::Const { .. } => Ok(()),
        ir::Instruction::StackBuffer { .. } => Ok(()),
        ir::Instruction::StackString { name, value } => emit_stack_string(asm, name, value, slots),
        ir::Instruction::Push { src } => {
            validate_stack_value(src, slots, slot_kinds, "push")?;
            emit_value(asm, "x16", src, slots)?;
            asm::instruction(asm, "str x16, [sp, #-16]!");
            Ok(())
        }
        ir::Instruction::Pop { dst } => match dst {
            ir::Operand::TargetRegister(dst) if is_aarch64_x_register(dst) => {
                asm::load(asm, "ldr", dst, "[sp], #16");
                Ok(())
            }
            ir::Operand::Memory {
                address,
                width:
                    Some(
                        crate::ast::MemoryWidth::I64
                        | crate::ast::MemoryWidth::U64
                        | crate::ast::MemoryWidth::Ptr,
                    ),
            } => {
                asm::load(asm, "ldr", "x16", "[sp], #16");
                let address = memory_address_or_materialize(asm, address, slots)?;
                asm::store(asm, "str", "x16", address);
                Ok(())
            }
            _ => unsupported(
                "pop destination must be a 64-bit register or explicitly 64-bit memory operand",
            ),
        },
        ir::Instruction::Syscall => {
            asm::svc(asm);
            Ok(())
        }
        ir::Instruction::InlineAsm { text } => {
            asm::inline_block(asm, text);
            Ok(())
        }
    }
}

fn validate_stack_value(
    operand: &ir::Operand,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
    instruction: &str,
) -> Result<(), String> {
    let valid = match operand {
        ir::Operand::Immediate(_) => true,
        ir::Operand::TargetRegister(register) => is_aarch64_x_register(register),
        ir::Operand::Memory { width, .. } => width.is_some_and(|width| {
            matches!(
                width,
                crate::ast::MemoryWidth::I64
                    | crate::ast::MemoryWidth::U64
                    | crate::ast::MemoryWidth::Ptr
            )
        }),
        ir::Operand::Name(name) => {
            matches!(
                slot_kinds.get(name),
                Some(StackSlotKind::Scalar(
                    crate::ast::MemoryWidth::I64
                        | crate::ast::MemoryWidth::U64
                        | crate::ast::MemoryWidth::Ptr,
                ))
            ) && slots.contains_key(name)
        }
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "AArch64 {instruction} operand must be a 64-bit integer value"
        ))
    }
}

fn emit_sp_adjust(asm: &mut String, opcode: &str, frame_size: usize) {
    if frame_size <= 4095 {
        asm::instruction(asm, format_args!("{opcode} sp, sp, #{frame_size}"));
    } else {
        asm::instruction(asm, format_args!("mov x16, #{frame_size}"));
        asm::instruction(asm, format_args!("{opcode} sp, sp, x16"));
    }
}

fn stack_slots(layout: &ir::StackLayout, base: usize) -> HashMap<String, usize> {
    let mut offset = base;
    let mut slots = HashMap::new();
    for slot in &layout.slots {
        let name = match slot {
            ir::StackSlot::Scalar { name, .. } => {
                offset = offset.div_ceil(8) * 8;
                name
            }
            ir::StackSlot::Buffer { name, .. } => name,
            ir::StackSlot::String { name } => {
                offset = offset.div_ceil(8) * 8;
                name
            }
        };
        slots.insert(name.clone(), offset);
        offset += stack_slot_size(slot);
    }
    slots
}

fn stack_slot_kinds(layout: &ir::StackLayout) -> HashMap<String, StackSlotKind> {
    layout
        .slots
        .iter()
        .map(|slot| match slot {
            ir::StackSlot::Scalar { name, width } => (name.clone(), StackSlotKind::Scalar(*width)),
            ir::StackSlot::Buffer { name, .. } => (name.clone(), StackSlotKind::Buffer),
            ir::StackSlot::String { name } => (name.clone(), StackSlotKind::String),
        })
        .collect()
}

fn stack_frame_size(layout: &ir::StackLayout) -> usize {
    let mut size = 0usize;
    for slot in &layout.slots {
        if matches!(
            slot,
            ir::StackSlot::Scalar { .. } | ir::StackSlot::String { .. }
        ) {
            size = size.div_ceil(8) * 8;
        }
        size += stack_slot_size(slot);
    }
    size.div_ceil(16) * 16
}

fn stack_slot_size(slot: &ir::StackSlot) -> usize {
    match slot {
        ir::StackSlot::Scalar { .. } => 8,
        ir::StackSlot::Buffer { count, .. } => *count,
        ir::StackSlot::String { .. } => 16,
    }
}

fn stack_operand(
    name: &str,
    width: Option<crate::ast::MemoryWidth>,
    slots: &HashMap<String, usize>,
) -> Result<ir::Operand, String> {
    let offset = *slots
        .get(name)
        .ok_or_else(|| format!("Unknown stack slot {name:?}"))?;
    Ok(ir::Operand::Memory {
        address: ir::Address {
            first: ir::AddressTerm::TargetRegister(String::from("x29")),
            rest: if offset == 0 {
                Vec::new()
            } else {
                vec![(
                    ir::AddressOperator::Add,
                    ir::AddressTerm::Immediate(offset as i128),
                )]
            },
        },
        width,
    })
}

fn narrow_register(register: &str, width: Option<crate::ast::MemoryWidth>) -> String {
    let narrow = width.is_some_and(|width| {
        matches!(
            width,
            crate::ast::MemoryWidth::I8
                | crate::ast::MemoryWidth::I16
                | crate::ast::MemoryWidth::I32
                | crate::ast::MemoryWidth::U8
                | crate::ast::MemoryWidth::U16
                | crate::ast::MemoryWidth::U32
        )
    });
    if narrow && register.starts_with('x') {
        format!("w{}", &register[1..])
    } else {
        register.to_owned()
    }
}

fn integer_store_opcode(width: Option<crate::ast::MemoryWidth>) -> Result<&'static str, String> {
    match width {
        Some(crate::ast::MemoryWidth::I8 | crate::ast::MemoryWidth::U8) => Ok("strb"),
        Some(crate::ast::MemoryWidth::I16 | crate::ast::MemoryWidth::U16) => Ok("strh"),
        Some(crate::ast::MemoryWidth::I32 | crate::ast::MemoryWidth::U32) => Ok("str"),
        Some(
            crate::ast::MemoryWidth::I64
            | crate::ast::MemoryWidth::U64
            | crate::ast::MemoryWidth::Ptr,
        ) => Ok("str"),
        _ => unsupported("integer memory store width"),
    }
}

fn integer_load_opcode(width: Option<crate::ast::MemoryWidth>) -> Result<&'static str, String> {
    match width {
        Some(crate::ast::MemoryWidth::I8) => Ok("ldrsb"),
        Some(crate::ast::MemoryWidth::U8) => Ok("ldrb"),
        Some(crate::ast::MemoryWidth::I16) => Ok("ldrsh"),
        Some(crate::ast::MemoryWidth::U16) => Ok("ldrh"),
        Some(crate::ast::MemoryWidth::I32) => Ok("ldrsw"),
        Some(crate::ast::MemoryWidth::U32) => Ok("ldr"),
        Some(
            crate::ast::MemoryWidth::I64
            | crate::ast::MemoryWidth::U64
            | crate::ast::MemoryWidth::Ptr,
        ) => Ok("ldr"),
        _ => unsupported("integer memory load width"),
    }
}

fn memory_register(register: &str, width: Option<crate::ast::MemoryWidth>) -> String {
    if width.is_some_and(|width| {
        matches!(
            width,
            crate::ast::MemoryWidth::I8
                | crate::ast::MemoryWidth::I16
                | crate::ast::MemoryWidth::I32
        )
    }) && register.starts_with('x')
    {
        register.to_owned()
    } else {
        narrow_register(register, width)
    }
}

fn integer_opcode(op: MathOp) -> Result<&'static str, String> {
    match op {
        MathOp::Add => Ok("add"),
        MathOp::BitAnd => Ok("and"),
        MathOp::BitOr => Ok("orr"),
        MathOp::BitXor => Ok("eor"),
        MathOp::Subtract => Ok("sub"),
        MathOp::Multiply => Ok("mul"),
        MathOp::ShiftLeft => Ok("lsl"),
        MathOp::ShiftRightArithmetic => Ok("asr"),
        MathOp::ShiftRightLogical => Ok("lsr"),
        _ => unsupported("integer operation"),
    }
}

fn bitwise_unary_opcode(op: BitwiseUnaryOp) -> &'static str {
    match op {
        BitwiseUnaryOp::Not => "mvn",
    }
}

fn compare_opcode(op: CompareOp, branch_when_true: bool) -> Result<&'static str, String> {
    let opcode = match op {
        CompareOp::Equal => "eq",
        CompareOp::NotEqual => "ne",
        CompareOp::SignedLess => "lt",
        CompareOp::SignedLessEqual => "le",
        CompareOp::SignedGreater => "gt",
        CompareOp::SignedGreaterEqual => "ge",
        CompareOp::UnsignedLess => "lo",
        CompareOp::UnsignedLessEqual => "ls",
        CompareOp::UnsignedGreater => "hi",
        CompareOp::UnsignedGreaterEqual => "hs",
        _ => return unsupported("comparison"),
    };
    if branch_when_true {
        Ok(opcode)
    } else {
        Ok(match opcode {
            "eq" => "ne",
            "ne" => "eq",
            "lt" => "ge",
            "le" => "gt",
            "gt" => "le",
            "ge" => "lt",
            "lo" => "hs",
            "ls" => "hi",
            "hi" => "ls",
            "hs" => "lo",
            _ => unreachable!(),
        })
    }
}

fn unsupported<T>(feature: &str) -> Result<T, String> {
    Err(format!("AArch64 backend does not support {feature} yet"))
}

#[cfg(test)]
#[path = "../codegen_tests.rs"]
mod tests;
