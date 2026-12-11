use super::*;

pub(super) fn emit_ir_stack_buffer_initializers(
    asm: &mut String,
    layout: &ir::StackLayout,
    stack: &StackFrame,
    instructions: &[ir::Instruction],
    label_name: &str,
    annotations: &mut AnnotationCollector,
    origins: Option<&ProgramOrigins>,
) {
    for layout_slot in &layout.slots {
        let ir::StackSlot::Buffer { name, .. } = layout_slot else {
            continue;
        };
        let Some(StackSlot::Buffer { offset, count }) = stack.slots.get(name) else {
            continue;
        };
        if let Some(index) = instructions.iter().position(|instruction| {
            matches!(instruction, ir::Instruction::StackBuffer { name: instruction_name, .. } if instruction_name == name)
        }) {
            if let Some(origins) = origins {
                annotations.source_instruction(asm, "#", origins, label_name, index);
            }
        }
        annotations.generated(asm, "# compiler-generated: stack buffer initialization");
        if *count <= 64 && count % 8 == 0 {
            for chunk in (0..*count).step_by(8) {
                let slot_offset = offset - chunk;
                asm::instruction(asm, format_args!("mov qword ptr [rbp - {slot_offset}], 0"));
            }
        } else {
            asm::push(asm, asm::Operand::Register(String::from("rax")));
            asm::push(asm, asm::Operand::Register(String::from("rdi")));
            asm::push(asm, asm::Operand::Register(String::from("rcx")));
            asm::instruction(asm, "xor eax, eax");
            asm::lea(
                asm,
                asm::Operand::Register(String::from("rdi")),
                format!("[rbp - {offset}]"),
            );
            asm::mov(
                asm,
                asm::Operand::Register(String::from("rcx")),
                asm::Operand::Immediate(*count as i128),
            );
            asm::instruction(asm, "rep stosb");
            asm::pop(asm, asm::Operand::Register(String::from("rcx")));
            asm::pop(asm, asm::Operand::Register(String::from("rdi")));
            asm::pop(asm, asm::Operand::Register(String::from("rax")));
        }
    }
}

pub(super) fn emit_ir_stack_initializers(
    asm: &mut String,
    instructions: &[ir::Instruction],
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    annotations: &mut AnnotationCollector,
    origins: Option<&ProgramOrigins>,
) -> Result<(), String> {
    for (index, instruction) in instructions.iter().enumerate() {
        if let ir::Instruction::Stack { name, width, value } = instruction {
            if let Some(origins) = origins {
                annotations.source_instruction(asm, "#", origins, label_name, index);
            }
            if width.is_float() {
                emit_ir_stack_float_initializer(
                    asm, name, *width, value, strings, label_name, stack,
                )?;
            } else {
                emit_ir_copy_instruction(
                    asm,
                    value,
                    &ir::Operand::Name(name.clone()),
                    strings,
                    label_name,
                    stack,
                )?;
            }
        }
    }
    Ok(())
}

pub(super) fn emit_ir_stack_string_initializer(
    asm: &mut String,
    name: &str,
    value: &ir::StringInitializer,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let (ptr_offset, len_offset) = stack_string_slot(stack, name)
        .ok_or_else(|| format!("Unknown string stack variable {name:?}"))?;

    match value {
        ir::StringInitializer::Literal(_) => {
            let string = strings
                .stack_strings
                .get(&(label_name.to_string(), name.to_string()))
                .ok_or_else(|| format!("Unknown string literal for stack variable {name:?}"))?;
            emit_stack_string_address(asm, &string.asm_label, ptr_offset);
            asm::mov(
                asm,
                asm::Operand::Address(format!("qword ptr [rbp - {len_offset}]")),
                asm::Operand::Immediate(string.value.len() as i128),
            );
        }
        ir::StringInitializer::Slice { ptr, len } => {
            emit_ir_stack_string_slice_pointer(asm, ptr, strings, label_name, stack, ptr_offset)?;
            emit_ir_stack_string_slice_len(asm, len, strings, label_name, stack, len_offset)?;
        }
    }
    Ok(())
}

pub(super) fn emit_ir_stack_float_initializer(
    asm: &mut String,
    name: &str,
    width: MemoryWidth,
    value: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let (offset, _) =
        stack_scalar_slot(stack, name).ok_or_else(|| format!("Unknown stack variable {name:?}"))?;
    validate_ir_float_initializer(value, width, strings, label_name, stack)?;
    let src = emit_ir_float_operand(value, width, strings, label_name, stack)?;

    asm::push(asm, asm::Operand::Register(String::from("rax")));
    match width {
        MemoryWidth::F32 => {
            asm::instruction(asm, format_args!("mov eax, {src}"));
            asm::instruction(asm, format_args!("mov dword ptr [rbp - {offset}], eax"));
        }
        MemoryWidth::F64 => {
            asm::instruction(asm, format_args!("mov rax, {src}"));
            asm::instruction(asm, format_args!("mov qword ptr [rbp - {offset}], rax"));
        }
        _ => unreachable!(),
    }
    asm::pop(asm, asm::Operand::Register(String::from("rax")));
    Ok(())
}

pub(super) fn validate_ir_float_initializer(
    value: &ir::Operand,
    width: MemoryWidth,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    match value {
        ir::Operand::TargetRegister(register) if is_xmm_register(register) => Ok(()),
        ir::Operand::FloatLiteral(value) => validate_float_literal(value, width),
        ir::Operand::Name(binding) => {
            if let Some((_, stack_width)) = stack_scalar_slot(stack, binding) {
                if stack_width == width && stack_width.is_float() {
                    return Ok(());
                }
                return Err(String::from(
                    "Floating-point stack initializer width must match the floating-point value",
                ));
            }
            match strings
                .float_bindings
                .get(&(label_name.to_string(), binding.clone()))
            {
                Some(float) if float.width == width => Ok(()),
                Some(_) => Err(String::from(
                    "Floating-point stack initializer width must match the floating-point value",
                )),
                None => Err(String::from(
                    "Floating-point stack initializer must use a float binding, literal, or XMM register",
                )),
            }
        }
        ir::Operand::Memory {
            address,
            width: value_width,
        } => {
            let value_width = value_width.or_else(|| match &address.first {
                ir::AddressTerm::Name(name) => strings.memory_widths.get(name).copied(),
                _ => None,
            });
            if value_width == Some(width) {
                Ok(())
            } else {
                Err(String::from(
                    "Floating-point stack initializer width must match the floating-point value",
                ))
            }
        }
        _ => Err(String::from(
            "Floating-point stack initializer must use a float binding, literal, or XMM register",
        )),
    }
}

pub(super) fn emit_data(
    asm: &mut String,
    memory: &[ir::MemoryDeclaration],
    labels: &LabelSymbols,
    annotations: &mut AnnotationCollector,
    origins: Option<&ProgramOrigins>,
) {
    if memory.iter().all(|declaration| {
        matches!(
            unwrap_aligned(declaration),
            ir::MemoryDeclaration::Buffer { .. }
        )
    }) {
        return;
    }

    asm::section(asm, "data");

    for declaration in memory {
        if let Some(origins) = origins {
            annotations.source_declaration(asm, "#", origins, memory_name(declaration));
        }
        if let ir::MemoryDeclaration::Aligned { align, .. } = declaration {
            asm::top_level_directive(asm, format_args!(".balign {align}"));
        }
        match declaration {
            ir::MemoryDeclaration::Aligned { declaration, .. } => {
                let inner = declaration.as_ref();
                emit_data(
                    asm,
                    std::slice::from_ref(inner),
                    labels,
                    annotations,
                    origins,
                )
            }
            ir::MemoryDeclaration::Scalar { name, width, value } => {
                asm::label(asm, name);
                asm::scalar(asm, width.directive(), format_data_scalar(*width, *value));
            }
            ir::MemoryDeclaration::FloatScalar { name, width, value } => {
                asm::label(asm, name);
                asm::scalar(asm, width.directive(), value);
            }
            ir::MemoryDeclaration::Array {
                name,
                width,
                values,
            } => {
                asm::label(asm, name);
                emit_memory_values(asm, *width, values, labels);
            }
            ir::MemoryDeclaration::Repeat {
                name,
                width,
                count,
                value,
            } => {
                asm::label(asm, name);
                for _ in 0..*count {
                    emit_memory_value(asm, *width, value, labels);
                }
            }
            ir::MemoryDeclaration::Buffer { .. } => {}
        }
    }

    asm.push('\n');
}

pub(super) fn emit_memory_values(
    asm: &mut String,
    width: MemoryWidth,
    values: &[ir::MemoryValue],
    labels: &LabelSymbols,
) {
    for value in values {
        emit_memory_value(asm, width, value, labels);
    }
}

pub(super) fn emit_memory_value(
    asm: &mut String,
    width: MemoryWidth,
    value: &ir::MemoryValue,
    labels: &LabelSymbols,
) {
    match value {
        ir::MemoryValue::Integer(value) => {
            asm::scalar(asm, width.directive(), format_data_scalar(width, *value));
        }
        ir::MemoryValue::Address { target } => {
            asm::quad(asm, labels.emit_label(target));
        }
    }
}

pub(super) fn emit_static_data(
    asm: &mut String,
    data: &[ir::DataDeclaration],
    labels: &LabelSymbols,
    annotations: &mut AnnotationCollector,
    origins: Option<&ProgramOrigins>,
) {
    for declaration in data {
        if let Some(origins) = origins {
            annotations.source_declaration(asm, "#", origins, &declaration.name);
        }
        let flags = if declaration.keep { "aR" } else { "a" };
        asm::top_level_directive(
            asm,
            format_args!(".section {}, \"{}\", @progbits", declaration.section, flags),
        );

        if declaration.export {
            asm::global(asm, &declaration.name);
        }

        if let Some(align) = declaration.align {
            asm::top_level_directive(asm, format_args!(".balign {align}"));
        }

        asm::label(asm, &declaration.name);

        for item in &declaration.items {
            match item {
                ir::DataItem::Scalar { width, value } => {
                    asm::scalar(asm, width.directive(), format_data_scalar(*width, *value));
                }
                ir::DataItem::Address { target } => {
                    asm::quad(asm, labels.emit_label(target));
                }
                ir::DataItem::Zero { count } => {
                    asm::zero(asm, count);
                }
                ir::DataItem::Label { name } => {
                    asm::label(asm, name);
                }
            }
        }

        asm.push('\n');
    }
}

pub(super) fn format_data_scalar(width: MemoryWidth, value: i128) -> String {
    if matches!(width, MemoryWidth::U64 | MemoryWidth::Ptr) {
        (value as u64).to_string()
    } else {
        value.to_string()
    }
}

pub(super) fn emit_bss(
    asm: &mut String,
    memory: &[ir::MemoryDeclaration],
    annotations: &mut AnnotationCollector,
    origins: Option<&ProgramOrigins>,
) {
    if !memory.iter().any(|declaration| {
        matches!(
            unwrap_aligned(declaration),
            ir::MemoryDeclaration::Buffer { .. }
        )
    }) {
        return;
    }

    asm::section(asm, "bss");

    for declaration in memory {
        if let Some(origins) = origins {
            annotations.source_declaration(asm, "#", origins, memory_name(declaration));
        }
        let (align, declaration) = match declaration {
            ir::MemoryDeclaration::Aligned { declaration, align } => {
                (Some(*align), declaration.as_ref())
            }
            other => (None, other),
        };
        if let ir::MemoryDeclaration::Buffer { name, width, count } = declaration {
            if let Some(align) = align {
                asm::top_level_directive(asm, format_args!(".balign {align}"));
            }
            asm::label(asm, name);
            asm::zero(asm, width.size() * count);
        }
    }

    asm.push('\n');
}

pub(super) fn unwrap_aligned(declaration: &ir::MemoryDeclaration) -> &ir::MemoryDeclaration {
    match declaration {
        ir::MemoryDeclaration::Aligned { declaration, .. } => unwrap_aligned(declaration),
        other => other,
    }
}

pub(super) fn memory_name(declaration: &ir::MemoryDeclaration) -> &str {
    match unwrap_aligned(declaration) {
        ir::MemoryDeclaration::Scalar { name, .. }
        | ir::MemoryDeclaration::FloatScalar { name, .. }
        | ir::MemoryDeclaration::Buffer { name, .. }
        | ir::MemoryDeclaration::Array { name, .. }
        | ir::MemoryDeclaration::Repeat { name, .. } => name,
        ir::MemoryDeclaration::Aligned { .. } => unreachable!(),
    }
}

pub(super) fn emit_rodata(asm: &mut String, strings: &[StringBinding], floats: &[FloatBinding]) {
    if strings.is_empty() && floats.is_empty() {
        return;
    }

    let mut bindings: Vec<_> = strings.iter().collect();
    bindings.sort_by(|left, right| left.asm_label.cmp(&right.asm_label));

    asm::section(asm, "rodata");

    for string in bindings {
        asm::label(asm, &string.asm_label);

        if string.value.is_empty() {
            asm::byte(asm, 0);
        } else {
            asm.push_str("  .byte ");
            for (index, byte) in string.value.as_bytes().iter().enumerate() {
                if index > 0 {
                    asm.push_str(", ");
                }
                let _ = write!(asm, "{byte}");
            }
            asm.push('\n');
        }
    }

    let mut float_bindings: Vec<_> = floats.iter().collect();
    float_bindings.sort_by(|left, right| left.asm_label.cmp(&right.asm_label));

    for float in float_bindings {
        asm::directive(asm, format_args!(".balign {}", float.width.size()));
        asm::label(asm, &float.asm_label);
        asm::scalar(asm, float.width.directive(), &float.value);
    }

    asm.push('\n');
}

pub(super) fn emit_stack_string_address(asm: &mut String, label: &str, ptr_offset: usize) {
    asm::push(asm, asm::Operand::Register(String::from("r10")));
    asm::lea(
        asm,
        asm::Operand::Register(String::from("r10")),
        format!("[rip + {label}]"),
    );
    asm::mov(
        asm,
        asm::Operand::Address(format!("qword ptr [rbp - {ptr_offset}]")),
        asm::Operand::Register(String::from("r10")),
    );
    asm::pop(asm, asm::Operand::Register(String::from("r10")));
}

pub(super) fn emit_ir_stack_string_slice_pointer(
    asm: &mut String,
    ptr: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    ptr_offset: usize,
) -> Result<(), String> {
    match ptr {
        ir::Operand::Pointer(name) => {
            if let Some((buffer_offset, _)) = stack_buffer_slot(stack, name) {
                asm::push(asm, asm::Operand::Register(String::from("r10")));
                asm::lea(
                    asm,
                    asm::Operand::Register(String::from("r10")),
                    format!("[rbp - {buffer_offset}]"),
                );
                asm::mov(
                    asm,
                    asm::Operand::Address(format!("qword ptr [rbp - {ptr_offset}]")),
                    asm::Operand::Register(String::from("r10")),
                );
                asm::pop(asm, asm::Operand::Register(String::from("r10")));
            } else {
                emit_stack_string_address(asm, name, ptr_offset);
            }
            Ok(())
        }
        ir::Operand::AddressOf(address) => {
            asm::push(asm, asm::Operand::Register(String::from("r10")));
            asm::lea(
                asm,
                asm::Operand::Register(String::from("r10")),
                format!("[{}]", emit_ir_address(address, stack)),
            );
            asm::mov(
                asm,
                asm::Operand::Address(format!("qword ptr [rbp - {ptr_offset}]")),
                asm::Operand::Register(String::from("r10")),
            );
            asm::pop(asm, asm::Operand::Register(String::from("r10")));
            Ok(())
        }
        ir::Operand::TargetRegister(name) => match register_width(name) {
            Some(Width::Bits64) => {
                asm::mov(
                    asm,
                    asm::Operand::Address(format!("qword ptr [rbp - {ptr_offset}]")),
                    asm::Operand::Register(name.clone()),
                );
                Ok(())
            }
            Some(width) => Err(format!(
                "slice pointer must be a 64-bit register or address-of operand, found {}-bit register",
                width.bits()
            )),
            None => Err(String::from(
                "slice pointer must be a 64-bit integer register or address-of operand",
            )),
        },
        operand => {
            let operand = emit_ir_operand(operand, strings, label_name, stack)?;
            Err(format!(
                "slice pointer must be a 64-bit register or address-of operand, found {operand}"
            ))
        }
    }
}

pub(super) fn emit_ir_stack_string_slice_len(
    asm: &mut String,
    len: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    len_offset: usize,
) -> Result<(), String> {
    if let Some(value) = ir_operand_immediate_value(len, strings, label_name) {
        validate_immediate_range(value, ImmediateDestination::Memory(MemoryWidth::U64))?;
        asm::mov(
            asm,
            asm::Operand::Address(format!("qword ptr [rbp - {len_offset}]")),
            asm::Operand::Immediate(value),
        );
        return Ok(());
    }

    match ir_operand_width(len, strings, label_name, stack) {
        Some(Width::Bits64) => {
            let emitted_len = emit_ir_operand(len, strings, label_name, stack)?;
            if ir_operand_is_memory(len, stack) {
                asm::push(asm, asm::Operand::Register(String::from("r10")));
                asm::mov(
                    asm,
                    asm::Operand::Register(String::from("r10")),
                    asm::Operand::Address(emitted_len),
                );
                asm::mov(
                    asm,
                    asm::Operand::Address(format!("qword ptr [rbp - {len_offset}]")),
                    asm::Operand::Register(String::from("r10")),
                );
                asm::pop(asm, asm::Operand::Register(String::from("r10")));
            } else {
                asm::mov(
                    asm,
                    asm::Operand::Address(format!("qword ptr [rbp - {len_offset}]")),
                    asm::Operand::Address(emitted_len),
                );
            }
            Ok(())
        }
        Some(width) => Err(format!(
            "slice length must be 64-bit, found {}-bit operand",
            width.bits()
        )),
        None => Err(String::from(
            "slice length must be an integer immediate, const, 64-bit register, or 64-bit stack variable",
        )),
    }
}

