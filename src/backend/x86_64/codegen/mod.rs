use super::asm;
use super::{
    family as register_family, is_extended as is_extended_register,
    is_high_byte as is_high_byte_register, is_xmm as is_xmm_register, width as register_width,
};
#[cfg(test)]
use crate::analysis::validate_label;
use crate::analysis::{
    FloatBinding, ImmediateDestination, StackFrame, StackSlot, StringBinding, StringTable, Width,
    build_stack_frame_from_layout, collect_ir_string_bindings, memory_width_bits,
    stack_buffer_slot, stack_scalar_slot, stack_string_slot, validate_float_literal,
    validate_float_width,
};
#[cfg(test)]
use crate::ast::Program;
use crate::ast::{
    BitwiseUnaryOp, CompareOp, ExprOp, FloatMathOp, IntrinsicOp, MathOp, MemoryWidth, PairBinaryOp,
};
use crate::backend::{
    AnnotationCollector, Architecture, BackendError, RuntimeEmitter, RuntimeOperation, Target,
    TargetSpec,
};
use crate::diagnostic::ProgramOrigins;
use crate::ir;
use crate::lower;
use crate::platform::linux;
use std::cell::Cell;
use std::collections::HashMap;
#[cfg(test)]
use std::collections::HashSet;
use std::fmt::Write as _;

mod control;
mod data;
mod expr;
mod intrinsics;
mod runtime;

use control::*;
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

struct LabelSymbols<'a> {
    source_entry: &'a str,
    entry_symbol: &'a str,
}

impl LabelSymbols<'_> {
    fn emit_label(&self, source_label: &str) -> String {
        if source_label == self.source_entry {
            self.entry_symbol.to_string()
        } else {
            source_label.to_string()
        }
    }
}

#[cfg(test)]
pub(crate) fn emit_x86_64_asm(program: &Program, target: Target) -> Result<String, String> {
    emit_x86_64_asm_with_entry_symbol(program, target, "_start")
}

#[cfg(test)]
pub(crate) fn emit_x86_64_asm_with_entry_symbol(
    program: &Program,
    target: Target,
    entry_symbol: &str,
) -> Result<String, String> {
    emit_x86_64_asm_impl(program, target, entry_symbol, None).map_err(|error| error.message)
}

#[cfg(test)]
pub(crate) fn emit_ir_x86_64_asm(
    program: &ir::Program,
    target: Target,
    entry_symbol: &str,
) -> Result<String, BackendError> {
    emit_ir_x86_64_asm_impl(program, target, entry_symbol, None, false)
}

#[cfg(test)]
fn emit_x86_64_asm_impl(
    program: &Program,
    target: Target,
    entry_symbol: &str,
    origins: Option<&ProgramOrigins>,
) -> Result<String, BackendError> {
    let semantic_ir = lower::lower_program(program)
        .map_err(|error| BackendError::new(error.message).at(error.label, error.instruction))?;
    let assembly = emit_ir_x86_64_asm_impl(&semantic_ir, target, entry_symbol, origins, false)?;
    validate_x86_ast_labels(program, target)?;
    Ok(assembly)
}

#[cfg(test)]
fn validate_x86_ast_labels(program: &Program, target: Target) -> Result<(), BackendError> {
    let top_level_labels: HashSet<&str> = program
        .labels
        .iter()
        .map(|label| label.name.as_str())
        .collect();

    for label in &program.labels {
        let stack = build_stack_frame_from_layout(
            &lower::lower_stack_layout(label),
            target.spec().stack_alignment,
        );
        validate_label(
            label,
            label.name == program.entry,
            &top_level_labels,
            &stack,
            target,
        )
        .map_err(BackendError::new)?;
    }

    Ok(())
}

pub(crate) fn emit_ir_x86_64_asm_with_origins(
    program: &ir::Program,
    target: Target,
    entry_symbol: &str,
    origins: &ProgramOrigins,
    annotate: bool,
) -> Result<String, BackendError> {
    emit_ir_x86_64_asm_impl(program, target, entry_symbol, Some(origins), annotate)
}

fn emit_ir_x86_64_asm_impl(
    program: &ir::Program,
    target: Target,
    entry_symbol: &str,
    origins: Option<&ProgramOrigins>,
    annotate: bool,
) -> Result<String, BackendError> {
    if target.spec().architecture != Architecture::X86_64 {
        return Err(BackendError::new(format!(
            "x86-64 backend cannot compile target {} yet",
            target.name()
        )));
    }

    reset_label_ids();
    let strings = collect_ir_string_bindings(program)?;
    let mut literal_indexes = HashMap::new();
    let mut asm = String::new();
    let mut annotations = AnnotationCollector::new(annotate);
    let mut print_helpers = X86PrintHelpers::default();
    let labels = LabelSymbols {
        source_entry: &program.entry,
        entry_symbol,
    };

    asm::intel_syntax(&mut asm);
    annotations.generated(&asm, "# compiler-generated: static data and text setup");
    emit_static_data(&mut asm, &program.data, &labels, &mut annotations, origins);
    emit_data(
        &mut asm,
        &program.memory,
        &labels,
        &mut annotations,
        origins,
    );
    emit_bss(&mut asm, &program.memory, &mut annotations, origins);
    emit_rodata(&mut asm, &strings.all, &strings.floats);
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

        let stack = build_stack_frame_from_layout(&label.stack, target.spec().stack_alignment);

        if let Some(origins) = origins {
            annotations.source_label(&asm, "#", origins, &label.name);
        }
        asm::label(&mut asm, labels.emit_label(&label.name));

        if stack.has_slots() {
            annotations.generated(&asm, "# compiler-generated: function prologue");
            emit_frame_prologue(&mut asm, &stack, target.spec());
            emit_ir_stack_buffer_initializers(
                &mut asm,
                &label.stack,
                &stack,
                &label.instructions,
                &label.name,
                &mut annotations,
                origins,
            );
            emit_ir_stack_initializers(
                &mut asm,
                &label.instructions,
                &strings,
                &label.name,
                &stack,
                &mut annotations,
                origins,
            )?;
        }

        let mut conditional_jump_index = 0;

        for (instruction_index, instruction) in label.instructions.iter().enumerate() {
            if !matches!(
                instruction,
                ir::Instruction::Stack { .. } | ir::Instruction::StackBuffer { .. }
            ) {
                if let Some(origins) = origins {
                    annotations.source_instruction(
                        &asm,
                        "#",
                        origins,
                        &label.name,
                        instruction_index,
                    );
                }
            }
            let result: Result<(), BackendError> = (|| {
                match instruction {
                    ir::Instruction::Assign { value, .. } => {
                        if ir_value_uses_linux_reserve(value)
                            && !target.supports_runtime(RuntimeOperation::Reserve)
                        {
                            return Err(BackendError::new(
                                "reserve is only supported for target x86_64",
                            ));
                        }

                        emit_ir_assignment(&mut asm, instruction, &strings, &label.name, &stack)?;
                    }
                    ir::Instruction::AssignIf {
                        dst,
                        value,
                        condition,
                    } => {
                        if ir_value_uses_linux_reserve(value)
                            && !target.supports_runtime(RuntimeOperation::Reserve)
                        {
                            return Err(BackendError::new(
                                "reserve is only supported for target x86_64",
                            ));
                        }

                        if !try_emit_ir_cmov_assign_if(
                            &mut asm,
                            dst,
                            value,
                            condition,
                            &strings,
                            &label.name,
                            &stack,
                        )? {
                            conditional_jump_index += 1;
                            let skip_label = format!(
                                ".L.__subsea.{}.assign_if_{}_skip",
                                label.name, conditional_jump_index
                            );
                            emit_ir_condition_jump(
                                &mut asm,
                                &skip_label,
                                condition,
                                false,
                                &strings,
                                &label.name,
                                &stack,
                                conditional_jump_index,
                            )?;
                            emit_ir_assignment(
                                &mut asm,
                                &ir::Instruction::Assign {
                                    dst: dst.clone(),
                                    value: value.clone(),
                                },
                                &strings,
                                &label.name,
                                &stack,
                            )?;
                            asm::label(&mut asm, skip_label);
                        }
                    }
                    ir::Instruction::Call { target } => {
                        emit_ir_call_instruction(
                            &mut asm,
                            target,
                            &labels,
                            &strings,
                            &label.name,
                            &stack,
                        )?;
                    }
                    ir::Instruction::Exit { code } => {
                        if !target.supports_runtime(RuntimeOperation::Exit) {
                            return Err(BackendError::new(
                                "exit is only supported for target x86; use asm `hlt` or an explicit loop for x86-free",
                            ));
                        }

                        let mut emitter = X86RuntimeEmitter {
                            strings: &strings,
                            literal_indexes: &mut literal_indexes,
                            label_name: &label.name,
                            stack: &stack,
                            print_helpers: &mut print_helpers,
                        };
                        emitter.emit_exit(&mut asm, *code)?;
                    }
                    ir::Instruction::InlineAsm { text } => {
                        asm::inline_block(&mut asm, text);
                    }
                    ir::Instruction::Jmp { target, condition } => {
                        conditional_jump_index += usize::from(condition.is_some());
                        emit_ir_jmp_instruction(
                            &mut asm,
                            target,
                            condition.as_ref(),
                            &labels,
                            &strings,
                            &label.name,
                            &stack,
                            conditional_jump_index,
                        )?;
                    }
                    ir::Instruction::Label { name } => {
                        asm::label(&mut asm, name.clone());
                    }
                    ir::Instruction::Nop => {
                        asm::nop(&mut asm);
                    }
                    ir::Instruction::Const { .. }
                    | ir::Instruction::Stack { .. }
                    | ir::Instruction::StackBuffer { .. } => {}
                    ir::Instruction::StackString { name, value } => {
                        emit_ir_stack_string_initializer(
                            &mut asm,
                            name,
                            value,
                            &strings,
                            &label.name,
                            &stack,
                        )?;
                    }
                    ir::Instruction::Runtime(operation) => {
                        if !target.supports_runtime(RuntimeOperation::Write) {
                            return Err(BackendError::new(
                                "print is only supported for target x86_64",
                            ));
                        }

                        let mut emitter = X86RuntimeEmitter {
                            strings: &strings,
                            literal_indexes: &mut literal_indexes,
                            label_name: &label.name,
                            stack: &stack,
                            print_helpers: &mut print_helpers,
                        };
                        emitter.emit_runtime(&mut asm, operation)?;
                    }
                    ir::Instruction::Pop { dst } => {
                        validate_ir_pop_operand(dst, &strings, &stack)?;
                        let dst = emit_ir_operand(dst, &strings, &label.name, &stack)?;
                        asm::pop(&mut asm, asm::Operand::Address(dst));
                    }
                    ir::Instruction::Push { src } => {
                        validate_ir_push_operand(src, &strings, &label.name, &stack)?;
                        let src = emit_ir_operand(src, &strings, &label.name, &stack)?;
                        asm::push(&mut asm, asm::Operand::Address(src));
                    }
                    ir::Instruction::PairAssign { dst, op, lhs, rhs } => {
                        emit_ir_pair_assignment(&mut asm, dst, *op, lhs, rhs)?;
                    }
                    ir::Instruction::WideAssign {
                        dst,
                        signed,
                        division,
                        lhs,
                        rhs,
                    } => {
                        emit_ir_wide_math_assignment(
                            &mut asm,
                            dst,
                            *signed,
                            *division,
                            lhs,
                            rhs,
                            &strings,
                            &label.name,
                            &stack,
                        )?;
                    }
                    ir::Instruction::Ret => {
                        emit_ir_return_instruction(&mut asm, instruction, &stack, target.spec());
                    }
                    ir::Instruction::Syscall => {
                        asm::syscall_trap(&mut asm);
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                return Err(if origins.is_some() && error.instruction.is_none() {
                    error.at(&label.name, instruction_index)
                } else {
                    error
                });
            }
        }

        asm.push('\n');
    }

    emit_print_helpers(&mut asm, &print_helpers);

    annotations.apply(&mut asm);
    Ok(asm)
}

pub(crate) fn integer_math_opcode(op: MathOp) -> &'static str {
    match op {
        MathOp::Add => "add",
        MathOp::BitAnd => "and",
        MathOp::BitOr => "or",
        MathOp::BitXor => "xor",
        MathOp::Multiply => "imul",
        MathOp::Power => unreachable!(),
        MathOp::ShiftLeft => "shl",
        MathOp::ShiftRightArithmetic => "sar",
        MathOp::ShiftRightLogical => "shr",
        MathOp::Subtract => "sub",
    }
}

pub(crate) fn bitwise_unary_opcode(op: BitwiseUnaryOp) -> &'static str {
    match op {
        BitwiseUnaryOp::Not => "not",
    }
}

pub(crate) fn compare_jump_opcode(op: CompareOp) -> &'static str {
    match op {
        CompareOp::Equal => "je",
        CompareOp::NotEqual => "jne",
        CompareOp::SignedLess => "jl",
        CompareOp::SignedLessEqual => "jle",
        CompareOp::SignedGreater => "jg",
        CompareOp::SignedGreaterEqual => "jge",
        CompareOp::UnsignedLess => "jb",
        CompareOp::UnsignedLessEqual => "jbe",
        CompareOp::UnsignedGreater => "ja",
        CompareOp::UnsignedGreaterEqual => "jae",
        CompareOp::Less | CompareOp::LessEqual | CompareOp::Greater | CompareOp::GreaterEqual => {
            unreachable!()
        }
        CompareOp::FloatEqual(_)
        | CompareOp::FloatNotEqual(_)
        | CompareOp::FloatLess(_)
        | CompareOp::FloatLessEqual(_)
        | CompareOp::FloatGreater(_)
        | CompareOp::FloatGreaterEqual(_) => unreachable!(),
    }
}

pub(crate) fn compare_set_opcode(op: CompareOp) -> &'static str {
    match op {
        CompareOp::Equal => "sete",
        CompareOp::NotEqual => "setne",
        CompareOp::SignedLess => "setl",
        CompareOp::SignedLessEqual => "setle",
        CompareOp::SignedGreater => "setg",
        CompareOp::SignedGreaterEqual => "setge",
        CompareOp::UnsignedLess => "setb",
        CompareOp::UnsignedLessEqual => "setbe",
        CompareOp::UnsignedGreater => "seta",
        CompareOp::UnsignedGreaterEqual => "setae",
        CompareOp::Less | CompareOp::LessEqual | CompareOp::Greater | CompareOp::GreaterEqual => {
            unreachable!()
        }
        CompareOp::FloatEqual(_)
        | CompareOp::FloatNotEqual(_)
        | CompareOp::FloatLess(_)
        | CompareOp::FloatLessEqual(_)
        | CompareOp::FloatGreater(_)
        | CompareOp::FloatGreaterEqual(_) => unreachable!(),
    }
}

pub(crate) fn float_sqrt_opcode(width: MemoryWidth) -> &'static str {
    match width {
        MemoryWidth::F32 => "sqrtss",
        MemoryWidth::F64 => "sqrtsd",
        _ => unreachable!(),
    }
}

pub(crate) fn float_rounding_opcode(width: MemoryWidth) -> &'static str {
    match width {
        MemoryWidth::F32 => "roundss",
        MemoryWidth::F64 => "roundsd",
        _ => unreachable!(),
    }
}

pub(crate) fn float_rounding_mode(op: IntrinsicOp) -> u8 {
    match op {
        IntrinsicOp::Round => 0,
        IntrinsicOp::Floor => 1,
        IntrinsicOp::Ceil => 2,
        IntrinsicOp::Trunc => 3,
        _ => unreachable!(),
    }
}

pub(crate) fn float_min_max_opcode(op: IntrinsicOp, width: MemoryWidth) -> &'static str {
    match (op, width) {
        (IntrinsicOp::Min, MemoryWidth::F32) => "minss",
        (IntrinsicOp::Min, MemoryWidth::F64) => "minsd",
        (IntrinsicOp::Max, MemoryWidth::F32) => "maxss",
        (IntrinsicOp::Max, MemoryWidth::F64) => "maxsd",
        _ => unreachable!(),
    }
}

pub(crate) fn float_math_opcode(op: FloatMathOp, width: MemoryWidth) -> &'static str {
    match (op, width) {
        (FloatMathOp::Add, MemoryWidth::F32) => "addss",
        (FloatMathOp::Add, MemoryWidth::F64) => "addsd",
        (FloatMathOp::Divide, MemoryWidth::F32) => "divss",
        (FloatMathOp::Divide, MemoryWidth::F64) => "divsd",
        (FloatMathOp::Multiply, MemoryWidth::F32) => "mulss",
        (FloatMathOp::Multiply, MemoryWidth::F64) => "mulsd",
        (FloatMathOp::Subtract, MemoryWidth::F32) => "subss",
        (FloatMathOp::Subtract, MemoryWidth::F64) => "subsd",
        _ => unreachable!(),
    }
}

pub(crate) fn float_compare_opcode(width: MemoryWidth) -> &'static str {
    match width {
        MemoryWidth::F32 => "ucomiss",
        MemoryWidth::F64 => "ucomisd",
        _ => unreachable!(),
    }
}

pub(crate) fn float_compare_jump_opcode(op: CompareOp) -> &'static str {
    match op {
        CompareOp::Equal | CompareOp::FloatEqual(_) => "je",
        CompareOp::NotEqual | CompareOp::FloatNotEqual(_) => "jne",
        CompareOp::Less | CompareOp::FloatLess(_) => "jb",
        CompareOp::LessEqual | CompareOp::FloatLessEqual(_) => "jbe",
        CompareOp::Greater | CompareOp::FloatGreater(_) => "ja",
        CompareOp::GreaterEqual | CompareOp::FloatGreaterEqual(_) => "jae",
        _ => unreachable!(),
    }
}

pub(crate) fn division_opcode(signed: bool) -> &'static str {
    if signed { "idiv" } else { "div" }
}

pub(crate) fn wide_math_opcode(division: bool, signed: bool) -> &'static str {
    match (division, signed) {
        (false, true) => "imul",
        (false, false) => "mul",
        (true, true) => "idiv",
        (true, false) => "div",
    }
}

pub(crate) fn pair_math_opcodes(op: crate::ast::PairBinaryOp) -> (&'static str, &'static str) {
    match op {
        crate::ast::PairBinaryOp::Add => ("add", "adc"),
        crate::ast::PairBinaryOp::Subtract => ("sub", "sbb"),
    }
}

pub(crate) fn x86_float_move_opcode(width: MemoryWidth) -> Result<&'static str, String> {
    match width {
        MemoryWidth::F32 => Ok("movss"),
        MemoryWidth::F64 => Ok("movsd"),
        _ => Err(String::from(
            "XMM moves require an explicitly f32 or f64 memory operand",
        )),
    }
}

pub(crate) fn emit_frame_prologue(asm: &mut String, stack: &StackFrame, spec: TargetSpec) {
    asm::push(asm, asm::Operand::Register(spec.frame_pointer.to_owned()));
    asm::mov(
        asm,
        asm::Operand::Register(spec.frame_pointer.to_owned()),
        asm::Operand::Register(spec.stack_pointer.to_owned()),
    );
    if stack.size > 0 {
        asm::stack_adjust(asm, "sub", spec.stack_pointer.to_owned(), stack.size);
    }
}

pub(crate) fn emit_frame_epilogue(asm: &mut String, spec: TargetSpec) {
    asm::mov(
        asm,
        asm::Operand::Register(spec.stack_pointer.to_owned()),
        asm::Operand::Register(spec.frame_pointer.to_owned()),
    );
    asm::pop(asm, asm::Operand::Register(spec.frame_pointer.to_owned()));
}

pub(crate) fn emit_linux_syscall(asm: &mut String, number: u64) {
    asm::syscall(asm, number);
}

pub(crate) fn emit_linux_write_label(asm: &mut String, label: &str, len: usize) {
    asm::mov(
        asm,
        asm::Operand::Register(String::from("rax")),
        asm::Operand::Immediate(linux::SYS_WRITE as i128),
    );
    asm::instruction(
        asm,
        format_args!(
            "mov rdi, {}\n  lea rsi, [rip + {label}]\n  mov rdx, {len}",
            linux::STDOUT
        ),
    );
    asm::syscall_trap(asm);
}

pub(crate) fn emit_linux_write_registers(asm: &mut String) {
    asm::mov(
        asm,
        asm::Operand::Register(String::from("rax")),
        asm::Operand::Immediate(linux::SYS_WRITE as i128),
    );
    asm::mov(
        asm,
        asm::Operand::Register(String::from("rdi")),
        asm::Operand::Immediate(linux::STDOUT as i128),
    );
    asm::syscall_trap(asm);
}

pub(crate) fn emit_linux_read(asm: &mut String) {
    emit_linux_syscall(asm, linux::SYS_READ);
}

pub(crate) fn emit_linux_mmap(asm: &mut String) {
    emit_linux_syscall(asm, linux::SYS_MMAP);
}

pub(crate) fn emit_linux_munmap(asm: &mut String) {
    emit_linux_syscall(asm, linux::SYS_MUNMAP);
}

#[cfg(test)]
#[path = "../codegen_tests.rs"]
mod tests;
