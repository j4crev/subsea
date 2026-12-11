use super::*;

pub(super) fn emit_stack_buffer_initializers(
    asm: &mut String,
    layout: &ir::StackLayout,
    slots: &HashMap<String, usize>,
    label_name: &str,
    instructions: &[ir::Instruction],
    annotations: &mut AnnotationCollector,
    origins: &ProgramOrigins,
) {
    for slot in &layout.slots {
        let ir::StackSlot::Buffer { name, count } = slot else {
            continue;
        };
        let offset = slots[name];
        if let Some(index) = instructions.iter().position(|instruction| {
            matches!(instruction, ir::Instruction::StackBuffer { name: instruction_name, .. } if instruction_name == name)
        }) {
            annotations.source_instruction(asm, "//", origins, label_name, index);
        }
        annotations.generated(asm, "// compiler-generated: stack buffer initialization");
        if *count <= 64 && count % 16 == 0 {
            for chunk in (0..*count).step_by(16) {
                let slot_offset = offset + chunk;
                asm::instruction(asm, format_args!("stp xzr, xzr, [x29, #{slot_offset}]"));
            }
        } else {
            let loop_label = format!(".L.__subsea.stack_buffer_zero_{}", next_label_id());
            asm::mov(asm, "x16", format_args!("#{offset}"));
            asm::instruction(asm, "add x16, x29, x16");
            asm::mov(asm, "x17", format_args!("#{count}"));
            asm::label(asm, &loop_label);
            asm::store(asm, "strb", "wzr", "[x16]");
            asm::instruction(asm, "add x16, x16, #1\n  subs x17, x17, #1");
            asm::branch(asm, "b.ne", &loop_label);
        }
    }
}

pub(super) fn emit_data(
    asm: &mut String,
    program: &ir::Program,
    entry_symbol: &str,
    annotations: &mut AnnotationCollector,
    origins: &ProgramOrigins,
) -> Result<(), String> {
    if !program.data.is_empty() {
        for declaration in &program.data {
            annotations.source_declaration(asm, "//", origins, &declaration.name);
            if declaration.keep {
                asm::top_level_directive(
                    asm,
                    format_args!(".section .{}, \"aR\", @progbits", declaration.section),
                );
            } else {
                asm::section(asm, &declaration.section);
            }
            if let Some(align) = declaration.align {
                asm::top_level_directive(asm, format_args!(".balign {align}"));
            }
            if declaration.export {
                asm::global(asm, &declaration.name);
            }
            asm::label(asm, &declaration.name);
            for item in &declaration.items {
                match item {
                    ir::DataItem::Scalar { width, value } => {
                        asm::directive(asm, format_args!("{} {value}", data_directive(*width)?));
                    }
                    ir::DataItem::Address { target } => asm::directive(
                        asm,
                        format_args!(".quad {}", remap_entry(target, program, entry_symbol)),
                    ),
                    ir::DataItem::Zero { count } => {
                        asm::directive(asm, format_args!(".zero {count}"))
                    }
                    ir::DataItem::Label { name } => asm::label(asm, name),
                }
            }
        }
    }

    for memory in &program.memory {
        annotations.source_declaration(asm, "//", origins, memory_name(memory));
        if let ir::MemoryDeclaration::Aligned { align, .. } = memory {
            asm::top_level_directive(asm, format_args!(".balign {align}"));
        }
        match memory {
            ir::MemoryDeclaration::Aligned { declaration, .. } => {
                let mut nested = program.clone();
                nested.memory = vec![declaration.as_ref().clone()];
                emit_data(asm, &nested, entry_symbol, annotations, origins)?;
            }
            ir::MemoryDeclaration::Buffer { name, width, count } => {
                asm::section(asm, "bss");
                asm::label(asm, name);
                asm::directive(asm, format_args!(".zero {}", width_size(*width) * count));
            }
            ir::MemoryDeclaration::Scalar { name, width, value } => {
                asm::section(asm, "data");
                asm::label(asm, name);
                asm::directive(asm, format_args!("{} {value}", data_directive(*width)?));
            }
            ir::MemoryDeclaration::FloatScalar { name, width, value } => {
                asm::section(asm, "data");
                asm::label(asm, name);
                asm::directive(asm, format_args!("{} {value}", data_directive(*width)?));
            }
            ir::MemoryDeclaration::Array {
                name,
                width,
                values,
            } => {
                asm::section(asm, "data");
                asm::label(asm, name);
                for value in values {
                    emit_memory_value(asm, *width, value, program, entry_symbol)?;
                }
            }
            ir::MemoryDeclaration::Repeat {
                name,
                width,
                count,
                value,
            } => {
                asm::section(asm, "data");
                asm::label(asm, name);
                for _ in 0..*count {
                    emit_memory_value(asm, *width, value, program, entry_symbol)?;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn emit_memory_value(
    asm: &mut String,
    width: crate::ast::MemoryWidth,
    value: &ir::MemoryValue,
    program: &ir::Program,
    entry_symbol: &str,
) -> Result<(), String> {
    match value {
        ir::MemoryValue::Integer(value) => {
            asm::directive(asm, format_args!("{} {value}", data_directive(width)?))
        }
        ir::MemoryValue::Address { target } => asm::directive(
            asm,
            format_args!(".quad {}", remap_entry(target, program, entry_symbol)),
        ),
    }
    Ok(())
}

pub(super) fn memory_name(declaration: &ir::MemoryDeclaration) -> &str {
    declaration.name()
}

pub(super) fn data_directive(width: crate::ast::MemoryWidth) -> Result<&'static str, String> {
    match width {
        crate::ast::MemoryWidth::I8 | crate::ast::MemoryWidth::U8 => Ok(".byte"),
        crate::ast::MemoryWidth::I16 | crate::ast::MemoryWidth::U16 => Ok(".hword"),
        crate::ast::MemoryWidth::I32 | crate::ast::MemoryWidth::U32 => Ok(".word"),
        crate::ast::MemoryWidth::I64
        | crate::ast::MemoryWidth::U64
        | crate::ast::MemoryWidth::Ptr => Ok(".quad"),
        crate::ast::MemoryWidth::F32 => Ok(".float"),
        crate::ast::MemoryWidth::F64 => Ok(".double"),
    }
}

pub(super) fn width_size(width: crate::ast::MemoryWidth) -> usize {
    match width {
        crate::ast::MemoryWidth::I8 | crate::ast::MemoryWidth::U8 => 1,
        crate::ast::MemoryWidth::I16 | crate::ast::MemoryWidth::U16 => 2,
        crate::ast::MemoryWidth::I32
        | crate::ast::MemoryWidth::U32
        | crate::ast::MemoryWidth::F32 => 4,
        _ => 8,
    }
}

pub(super) fn emit_stack_string(
    asm: &mut String,
    name: &str,
    value: &ir::StringInitializer,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    let offset = *slots
        .get(name)
        .ok_or_else(|| format!("Unknown string stack slot {name:?}"))?;
    match value {
        ir::StringInitializer::Literal(value) => {
            let label = format!(".L.__subsea.aarch64.stack_string_{}", next_label_id());
            asm::section(asm, "rodata");
            asm::label(asm, &label);
            if value.is_empty() {
                asm::directive(asm, ".byte 0");
            } else {
                let bytes = value
                    .as_bytes()
                    .iter()
                    .map(|byte| byte.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                asm::directive(asm, format_args!(".byte {bytes}"));
            }
            asm::top_level_directive(asm, ".text");
            asm::instruction(
                asm,
                format_args!(
                    "adrp x16, {label}\n  add x16, x16, :lo12:{label}\n  str x16, [x29, #{offset}]\n  mov x16, #{}\n  str x16, [x29, #{}]",
                    value.len(),
                    offset + 8
                ),
            );
        }
        ir::StringInitializer::Slice { ptr, len } => {
            emit_address_or_value(asm, "x16", ptr, slots)?;
            asm::store(asm, "str", "x16", format_args!("[x29, #{offset}]"));
            emit_value(asm, "x16", len, slots)?;
            asm::store(asm, "str", "x16", format_args!("[x29, #{}]", offset + 8));
        }
    }
    Ok(())
}

