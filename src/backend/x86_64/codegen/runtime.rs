use super::*;

#[derive(Default)]
pub(super) struct X86PrintHelpers {
    signed_decimal: bool,
    unsigned_decimal: bool,
    hex: bool,
    binary: bool,
}

pub(super) struct X86RuntimeEmitter<'a> {
    pub(super) strings: &'a StringTable,
    pub(super) literal_indexes: &'a mut HashMap<String, usize>,
    pub(super) label_name: &'a str,
    pub(super) stack: &'a StackFrame,
    pub(super) print_helpers: &'a mut X86PrintHelpers,
}

impl RuntimeEmitter for X86RuntimeEmitter<'_> {
    fn emit_runtime(
        &mut self,
        asm: &mut String,
        operation: &ir::RuntimeOperation,
    ) -> Result<(), BackendError> {
        match operation {
            ir::RuntimeOperation::Print { parts } => {
                if parts.is_empty() {
                    return Ok(());
                }
                emit_print_volatile_pushes(asm);
                for (part_index, ir_part) in parts.iter().enumerate() {
                    let volatiles_clobbered = part_index > 0;
                    match ir_part {
                        ir::PrintPart::Binding(name) => {
                            if let Some(slot) = self.stack.slots.get(name) {
                                match slot {
                                    StackSlot::Scalar { width, .. } => {
                                        let format = infer_ir_print_format_for_width(*width);
                                        emit_print_operand_part(
                                            asm,
                                            &ir::Operand::Name(name.clone()),
                                            format,
                                            self.strings,
                                            self.label_name,
                                            self.stack,
                                            self.print_helpers,
                                            volatiles_clobbered,
                                        )?;
                                    }
                                    StackSlot::String { .. } => {
                                        emit_print_stack_string_body(asm, name, self.stack)?;
                                    }
                                    StackSlot::Buffer { .. } => {
                                        return Err(BackendError::new(format!(
                                            "Stack byte buffer {name:?} cannot be printed as a string"
                                        )));
                                    }
                                }
                            } else {
                                let string = resolve_ir_print_part(
                                    self.strings,
                                    self.literal_indexes,
                                    self.label_name,
                                    ir_part,
                                )?;
                                emit_linux_write_label(asm, &string.asm_label, string.value.len());
                            }
                        }
                        ir::PrintPart::Literal(_) => {
                            let string = resolve_ir_print_part(
                                self.strings,
                                self.literal_indexes,
                                self.label_name,
                                ir_part,
                            )?;
                            emit_linux_write_label(asm, &string.asm_label, string.value.len());
                        }
                        ir::PrintPart::Operand(operand) => {
                            emit_print_operand_part(
                                asm,
                                operand,
                                ir::PrintFormat::SignedDecimal(MemoryWidth::I64),
                                self.strings,
                                self.label_name,
                                self.stack,
                                self.print_helpers,
                                volatiles_clobbered,
                            )?;
                        }
                        ir::PrintPart::FormattedOperand { format, operand } => {
                            emit_print_operand_part(
                                asm,
                                operand,
                                *format,
                                self.strings,
                                self.label_name,
                                self.stack,
                                self.print_helpers,
                                volatiles_clobbered,
                            )?;
                        }
                    }
                }
                emit_print_volatile_pops(asm);
                Ok(())
            }
            ir::RuntimeOperation::Read { source, dst, len } => emit_read_instruction(
                asm,
                source,
                dst,
                len,
                self.strings,
                self.label_name,
                self.stack,
            ),
            ir::RuntimeOperation::Release { ptr, len } => {
                emit_release_instruction(asm, ptr, len, self.strings, self.label_name, self.stack)
            }
        }
    }

    fn emit_exit(&mut self, asm: &mut String, code: u8) -> Result<(), BackendError> {
        asm::mov(
            asm,
            asm::Operand::Register(String::from("rdi")),
            asm::Operand::Immediate(code.into()),
        );
        emit_linux_syscall(asm, linux::SYS_EXIT);
        Ok(())
    }

    fn emit_reserve(
        &mut self,
        asm: &mut String,
        dst: &ir::Operand,
        len: &ir::Operand,
    ) -> Result<(), BackendError> {
        emit_ir_linux_memory_size_arg(
            asm,
            "rsi",
            "reserve size",
            len,
            self.strings,
            self.label_name,
            self.stack,
        )
        .map_err(BackendError::new)?;
        asm::mov(
            asm,
            asm::Operand::Register(String::from("rdi")),
            asm::Operand::Immediate(linux::STDIN as i128),
        );
        asm::mov(
            asm,
            asm::Operand::Register(String::from("rdx")),
            asm::Operand::Immediate(3),
        );
        asm::mov(
            asm,
            asm::Operand::Register(String::from("r10")),
            asm::Operand::Immediate(34),
        );
        asm::mov(
            asm,
            asm::Operand::Register(String::from("r8")),
            asm::Operand::Immediate(-1),
        );
        asm::mov(
            asm,
            asm::Operand::Register(String::from("r9")),
            asm::Operand::Immediate(0),
        );
        emit_linux_mmap(asm);
        emit_ir_copy_instruction(
            asm,
            &ir::Operand::TargetRegister(String::from("rax")),
            dst,
            self.strings,
            self.label_name,
            self.stack,
        )
        .map_err(BackendError::new)
    }
}

pub(super) fn resolve_ir_print_part<'a>(
    strings: &'a StringTable,
    literal_indexes: &mut HashMap<String, usize>,
    label_name: &str,
    part: &ir::PrintPart,
) -> Result<&'a StringBinding, String> {
    match part {
        ir::PrintPart::Binding(name) => strings
            .bindings
            .get(&(label_name.to_owned(), name.clone()))
            .ok_or_else(|| {
                format!("Cannot print unknown binding {name:?} in label {label_name:?}")
            }),
        ir::PrintPart::Literal(_) => {
            let index = literal_indexes.entry(label_name.to_owned()).or_insert(0);
            *index += 1;
            strings
                .literals
                .get(&(label_name.to_owned(), *index))
                .ok_or_else(|| String::from("Internal error: missing print literal"))
        }
        ir::PrintPart::Operand(_) | ir::PrintPart::FormattedOperand { .. } => {
            Err(String::from("Internal error: operand print is runtime"))
        }
    }
}

pub(super) fn emit_print_volatile_pushes(asm: &mut String) {
    for register in ["rax", "rcx", "rdi", "rsi", "rdx", "r11"] {
        asm::push(asm, asm::Operand::Register(String::from(register)));
    }
}

pub(super) fn emit_print_volatile_pops(asm: &mut String) {
    for register in ["r11", "rdx", "rsi", "rdi", "rcx", "rax"] {
        asm::pop(asm, asm::Operand::Register(String::from(register)));
    }
}

pub(super) fn saved_volatile_register_slot(register: &str) -> Option<String> {
    let offset = match register_family(register)? {
        "rax" => 40,
        "rcx" => 32,
        "rdi" => 24,
        "rsi" => 16,
        "rdx" => 8,
        "r11" => 0,
        _ => return None,
    };
    let ptr_width = match register_width(register)? {
        Width::Bits8 => "byte ptr",
        Width::Bits16 => "word ptr",
        Width::Bits32 => "dword ptr",
        Width::Bits64 => "qword ptr",
    };
    Some(if offset == 0 {
        format!("{ptr_width} [rsp]")
    } else {
        format!("{ptr_width} [rsp + {offset}]")
    })
}

pub(super) fn address_uses_print_volatile(address: &ir::Address) -> bool {
    ir_address_uses_register_family(address, &|reg| {
        matches!(
            register_family(reg),
            Some("rax" | "rcx" | "rdi" | "rsi" | "rdx" | "r11")
        )
    })
}

pub(super) fn emit_print_operand_part(
    asm: &mut String,
    operand: &ir::Operand,
    format: ir::PrintFormat,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    helpers: &mut X86PrintHelpers,
    volatiles_clobbered: bool,
) -> Result<(), BackendError> {
    let format = resolve_ir_print_format(format, operand, strings, label_name, stack)?;

    if ir_operand_is_float(operand, strings, label_name, stack) {
        return Err(BackendError::new(
            "print operand does not support floating-point values yet",
        ));
    }

    if matches!(operand, ir::Operand::Pointer(_)) {
        return Err(BackendError::new(
            "print operand cannot be an address-of operand",
        ));
    }

    if ir_operand_uses_high_byte(operand) {
        return Err(BackendError::new(
            "print operand cannot use high-byte registers ah, bh, ch, or dh",
        ));
    }

    validate_ir_print_format_operand(format, operand, strings, label_name, stack)?;

    if volatiles_clobbered {
        if let ir::Operand::Memory { address, .. } = operand {
            if address_uses_print_volatile(address) {
                emit_print_volatile_pops(asm);
                emit_print_volatile_pushes(asm);
            }
        }
    }

    load_ir_print_operand(
        asm,
        operand,
        format,
        strings,
        label_name,
        stack,
        volatiles_clobbered,
    )?;

    let helper = match format {
        ir::PrintFormat::Infer => unreachable!(),
        ir::PrintFormat::SignedDecimal(_) => {
            helpers.signed_decimal = true;
            ".L.__subsea.print_i64"
        }
        ir::PrintFormat::UnsignedDecimal(_) => {
            helpers.unsigned_decimal = true;
            ".L.__subsea.print_u64"
        }
        ir::PrintFormat::Hex | ir::PrintFormat::Pointer => {
            helpers.hex = true;
            ".L.__subsea.print_hex"
        }
        ir::PrintFormat::Binary => {
            helpers.binary = true;
            ".L.__subsea.print_bin"
        }
    };
    asm::call(asm, asm::Operand::Address(String::from(helper)));

    Ok(())
}

pub(super) fn emit_print_helpers(asm: &mut String, helpers: &X86PrintHelpers) {
    if helpers.signed_decimal {
        asm::label(asm, ".L.__subsea.print_i64");
        asm::push(asm, asm::Operand::Register(String::from("rbx")));
        asm::stack_adjust(asm, "sub", "rsp", 32);
        asm::lea(
            asm,
            asm::Operand::Register(String::from("rsi")),
            "[rsp + 32]",
        );
        asm::mov(
            asm,
            asm::Operand::Register(String::from("rbx")),
            asm::Operand::Immediate(10),
        );
        asm::instruction(asm, "xor ecx, ecx");
        asm::instruction(asm, "test rax, rax");
        asm::branch(
            asm,
            "jns",
            asm::Operand::Address(String::from(".L.__subsea.print_i64_loop")),
        );
        asm::unary(asm, "neg", asm::Operand::Register(String::from("rax")));
        asm::mov(
            asm,
            asm::Operand::Register(String::from("cl")),
            asm::Operand::Immediate(45),
        );
        asm::label(asm, ".L.__subsea.print_i64_loop");
        asm::instruction(asm, "xor edx, edx");
        asm::wide_math(asm, "div", asm::Operand::Register(String::from("rbx")));
        asm::binary(
            asm,
            "add",
            asm::Operand::Register(String::from("dl")),
            asm::Operand::Immediate(48),
        );
        asm::binary(
            asm,
            "sub",
            asm::Operand::Register(String::from("rsi")),
            asm::Operand::Immediate(1),
        );
        asm::mov(
            asm,
            asm::Operand::Address(String::from("byte ptr [rsi]")),
            asm::Operand::Register(String::from("dl")),
        );
        asm::instruction(asm, "test rax, rax");
        asm::branch(
            asm,
            "jne",
            asm::Operand::Address(String::from(".L.__subsea.print_i64_loop")),
        );
        asm::instruction(asm, "test cl, cl");
        asm::branch(
            asm,
            "je",
            asm::Operand::Address(String::from(".L.__subsea.print_i64_write")),
        );
        asm::binary(
            asm,
            "sub",
            asm::Operand::Register(String::from("rsi")),
            asm::Operand::Immediate(1),
        );
        asm::mov(
            asm,
            asm::Operand::Address(String::from("byte ptr [rsi]")),
            asm::Operand::Register(String::from("cl")),
        );
        asm::label(asm, ".L.__subsea.print_i64_write");
        asm::lea(
            asm,
            asm::Operand::Register(String::from("rdx")),
            "[rsp + 32]",
        );
        asm::binary(
            asm,
            "sub",
            asm::Operand::Register(String::from("rdx")),
            asm::Operand::Register(String::from("rsi")),
        );
        emit_linux_write_registers(asm);
        asm::stack_adjust(asm, "add", "rsp", 32);
        asm::pop(asm, asm::Operand::Register(String::from("rbx")));
        asm::ret(asm);
        asm.push('\n');
    }

    if helpers.unsigned_decimal {
        asm::label(asm, ".L.__subsea.print_u64");
        asm::push(asm, asm::Operand::Register(String::from("rbx")));
        asm::stack_adjust(asm, "sub", "rsp", 32);
        asm::lea(
            asm,
            asm::Operand::Register(String::from("rsi")),
            "[rsp + 32]",
        );
        asm::mov(
            asm,
            asm::Operand::Register(String::from("rbx")),
            asm::Operand::Immediate(10),
        );
        asm::label(asm, ".L.__subsea.print_u64_loop");
        asm::instruction(asm, "xor edx, edx");
        asm::wide_math(asm, "div", asm::Operand::Register(String::from("rbx")));
        asm::binary(
            asm,
            "add",
            asm::Operand::Register(String::from("dl")),
            asm::Operand::Immediate(48),
        );
        asm::binary(
            asm,
            "sub",
            asm::Operand::Register(String::from("rsi")),
            asm::Operand::Immediate(1),
        );
        asm::mov(
            asm,
            asm::Operand::Address(String::from("byte ptr [rsi]")),
            asm::Operand::Register(String::from("dl")),
        );
        asm::instruction(asm, "test rax, rax");
        asm::branch(
            asm,
            "jne",
            asm::Operand::Address(String::from(".L.__subsea.print_u64_loop")),
        );
        asm::lea(
            asm,
            asm::Operand::Register(String::from("rdx")),
            "[rsp + 32]",
        );
        asm::binary(
            asm,
            "sub",
            asm::Operand::Register(String::from("rdx")),
            asm::Operand::Register(String::from("rsi")),
        );
        emit_linux_write_registers(asm);
        asm::stack_adjust(asm, "add", "rsp", 32);
        asm::pop(asm, asm::Operand::Register(String::from("rbx")));
        asm::ret(asm);
        asm.push('\n');
    }

    if helpers.hex {
        asm::label(asm, ".L.__subsea.print_hex");
        asm::stack_adjust(asm, "sub", "rsp", 32);
        asm::lea(
            asm,
            asm::Operand::Register(String::from("rsi")),
            "[rsp + 32]",
        );
        asm::label(asm, ".L.__subsea.print_hex_loop");
        asm::instruction(asm, "mov edx, eax");
        asm::instruction(asm, "and dl, 15");
        asm::instruction(asm, "cmp dl, 9");
        asm::branch(
            asm,
            "jbe",
            asm::Operand::Address(String::from(".L.__subsea.print_hex_dec")),
        );
        asm::instruction(asm, "add dl, 87");
        asm::jump(
            asm,
            asm::Operand::Address(String::from(".L.__subsea.print_hex_store")),
        );
        asm::label(asm, ".L.__subsea.print_hex_dec");
        asm::instruction(asm, "add dl, 48");
        asm::label(asm, ".L.__subsea.print_hex_store");
        asm::binary(
            asm,
            "sub",
            asm::Operand::Register(String::from("rsi")),
            asm::Operand::Immediate(1),
        );
        asm::mov(
            asm,
            asm::Operand::Address(String::from("byte ptr [rsi]")),
            asm::Operand::Register(String::from("dl")),
        );
        asm::instruction(asm, "shr rax, 4");
        asm::branch(
            asm,
            "jne",
            asm::Operand::Address(String::from(".L.__subsea.print_hex_loop")),
        );
        asm::instruction(asm, "sub rsi, 2");
        asm::instruction(asm, "mov byte ptr [rsi], 48");
        asm::instruction(asm, "mov byte ptr [rsi + 1], 120");
        asm::lea(
            asm,
            asm::Operand::Register(String::from("rdx")),
            "[rsp + 32]",
        );
        asm::binary(
            asm,
            "sub",
            asm::Operand::Register(String::from("rdx")),
            asm::Operand::Register(String::from("rsi")),
        );
        emit_linux_write_registers(asm);
        asm::stack_adjust(asm, "add", "rsp", 32);
        asm::ret(asm);
        asm.push('\n');
    }

    if helpers.binary {
        asm::label(asm, ".L.__subsea.print_bin");
        asm::stack_adjust(asm, "sub", "rsp", 80);
        asm::lea(
            asm,
            asm::Operand::Register(String::from("rsi")),
            "[rsp + 80]",
        );
        asm::label(asm, ".L.__subsea.print_bin_loop");
        asm::instruction(asm, "mov edx, eax");
        asm::instruction(asm, "and dl, 1");
        asm::instruction(asm, "add dl, 48");
        asm::binary(
            asm,
            "sub",
            asm::Operand::Register(String::from("rsi")),
            asm::Operand::Immediate(1),
        );
        asm::mov(
            asm,
            asm::Operand::Address(String::from("byte ptr [rsi]")),
            asm::Operand::Register(String::from("dl")),
        );
        asm::instruction(asm, "shr rax, 1");
        asm::branch(
            asm,
            "jne",
            asm::Operand::Address(String::from(".L.__subsea.print_bin_loop")),
        );
        asm::instruction(asm, "sub rsi, 2");
        asm::instruction(asm, "mov byte ptr [rsi], 48");
        asm::instruction(asm, "mov byte ptr [rsi + 1], 98");
        asm::lea(
            asm,
            asm::Operand::Register(String::from("rdx")),
            "[rsp + 80]",
        );
        asm::binary(
            asm,
            "sub",
            asm::Operand::Register(String::from("rdx")),
            asm::Operand::Register(String::from("rsi")),
        );
        emit_linux_write_registers(asm);
        asm::stack_adjust(asm, "add", "rsp", 80);
        asm::ret(asm);
        asm.push('\n');
    }
}

pub(super) fn validate_ir_print_format_operand(
    format: ir::PrintFormat,
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if matches!(operand, ir::Operand::Immediate(_)) {
        return Ok(());
    }

    if let Some(expected) = print_format_operand_width(format) {
        return match ir_operand_width(operand, strings, label_name, stack) {
            Some(width) if width == memory_width_bits(expected) => Ok(()),
            Some(width) => Err(format!(
                "{} print operand must be {}-bit, found {}-bit operand",
                ir_print_format_name(format),
                memory_width_bits(expected).bits(),
                width.bits()
            )),
            None => Err(format!(
                "{} print operand must have a known {}-bit width",
                ir_print_format_name(format),
                memory_width_bits(expected).bits()
            )),
        };
    }

    match ir_operand_width(operand, strings, label_name, stack) {
        Some(Width::Bits64) => Ok(()),
        Some(width) => Err(format!(
            "{} print operand must be 64-bit, found {}-bit operand",
            ir_print_format_name(format),
            width.bits()
        )),
        None => Err(format!(
            "{} print operand must be an integer immediate, const, 64-bit register, or 64-bit memory operand",
            ir_print_format_name(format)
        )),
    }
}

pub(super) fn print_format_operand_width(format: ir::PrintFormat) -> Option<MemoryWidth> {
    match format {
        ir::PrintFormat::SignedDecimal(width) | ir::PrintFormat::UnsignedDecimal(width) => {
            Some(width)
        }
        ir::PrintFormat::Pointer => Some(MemoryWidth::Ptr),
        ir::PrintFormat::Hex | ir::PrintFormat::Binary | ir::PrintFormat::Infer => None,
    }
}

pub(super) fn resolve_ir_print_format(
    format: ir::PrintFormat,
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<ir::PrintFormat, String> {
    if format != ir::PrintFormat::Infer {
        return Ok(format);
    }

    match operand {
        ir::Operand::Immediate(_) => Ok(ir::PrintFormat::SignedDecimal(MemoryWidth::I64)),
        ir::Operand::Name(name) => {
            if let Some((_, width)) = stack_scalar_slot(stack, name) {
                return Ok(infer_ir_print_format_for_width(width));
            }

            if stack_string_slot(stack, name).is_some() {
                return Err(format!(
                    "String stack variable {name:?} uses string formatting; pass it to {{}} by name"
                ));
            }

            if let Some(binding) = strings
                .integers
                .get(&(label_name.to_string(), name.clone()))
            {
                return Ok(binding
                    .width
                    .map(infer_ir_print_format_for_width)
                    .unwrap_or(ir::PrintFormat::SignedDecimal(MemoryWidth::I64)));
            }

            Err(format!(
                "Cannot infer print format for {name:?}; use {{i64}}, {{u64}}, {{x}}, {{b}}, or {{ptr}}"
            ))
        }
        ir::Operand::Memory { .. } => {
            let Some(width) = ir_operand_memory_width(operand, strings, stack) else {
                return Err(String::from(
                    "Cannot infer print format for memory operand without a known width; use {i64}, {u64}, {x}, {b}, or {ptr}",
                ));
            };

            if width.is_float() {
                return Err(String::from(
                    "print operand does not support floating-point values yet",
                ));
            }

            Ok(infer_ir_print_format_for_width(width))
        }
        ir::Operand::StringProperty { property, .. } => match property {
            ir::StringProperty::Len => Ok(ir::PrintFormat::UnsignedDecimal(MemoryWidth::U64)),
            ir::StringProperty::Ptr => Ok(ir::PrintFormat::Pointer),
        },
        ir::Operand::TargetRegister(register) => Err(format!(
            "Cannot infer print format for register {register}; use {{i64}}, {{u64}}, {{x}}, {{b}}, or {{ptr}}"
        )),
        _ => Err(String::from(
            "Cannot infer print format for this operand; use {i64}, {u64}, {x}, {b}, or {ptr}",
        )),
    }
}

pub(super) fn infer_ir_print_format_for_width(width: MemoryWidth) -> ir::PrintFormat {
    match width {
        MemoryWidth::I8 | MemoryWidth::I16 | MemoryWidth::I32 | MemoryWidth::I64 => {
            ir::PrintFormat::SignedDecimal(width)
        }
        MemoryWidth::U8 | MemoryWidth::U16 | MemoryWidth::U32 | MemoryWidth::U64 => {
            ir::PrintFormat::UnsignedDecimal(width)
        }
        MemoryWidth::Ptr => ir::PrintFormat::Pointer,
        MemoryWidth::F32 | MemoryWidth::F64 => ir::PrintFormat::Infer,
    }
}

pub(super) fn ir_print_format_name(format: ir::PrintFormat) -> &'static str {
    match format {
        ir::PrintFormat::Infer => "inferred",
        ir::PrintFormat::SignedDecimal(MemoryWidth::I8) => "i8",
        ir::PrintFormat::SignedDecimal(MemoryWidth::I16) => "i16",
        ir::PrintFormat::SignedDecimal(MemoryWidth::I32) => "i32",
        ir::PrintFormat::SignedDecimal(MemoryWidth::I64) => "i64",
        ir::PrintFormat::UnsignedDecimal(MemoryWidth::U8) => "u8",
        ir::PrintFormat::UnsignedDecimal(MemoryWidth::U16) => "u16",
        ir::PrintFormat::UnsignedDecimal(MemoryWidth::U32) => "u32",
        ir::PrintFormat::UnsignedDecimal(MemoryWidth::U64) => "u64",
        ir::PrintFormat::SignedDecimal(_) | ir::PrintFormat::UnsignedDecimal(_) => "integer",
        ir::PrintFormat::Hex => "hex",
        ir::PrintFormat::Binary => "binary",
        ir::PrintFormat::Pointer => "pointer",
    }
}

pub(super) fn emit_print_stack_string_body(
    asm: &mut String,
    name: &str,
    stack: &StackFrame,
) -> Result<(), BackendError> {
    let (ptr_offset, len_offset) = stack_string_slot(stack, name)
        .ok_or_else(|| format!("Unknown string stack variable {name:?}"))?;

    asm::load(
        asm,
        asm::Operand::Register(String::from("rsi")),
        asm::Operand::Address(format!("qword ptr [rbp - {ptr_offset}]")),
    );
    asm::load(
        asm,
        asm::Operand::Register(String::from("rdx")),
        asm::Operand::Address(format!("qword ptr [rbp - {len_offset}]")),
    );
    emit_linux_write_registers(asm);

    Ok(())
}

pub(super) fn emit_read_instruction(
    asm: &mut String,
    src: &ir::ReadSource,
    dst: &ir::Operand,
    len: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), BackendError> {
    emit_read_len_arg(asm, len, strings, label_name, stack)?;
    emit_read_dst_arg(asm, dst, stack)?;
    emit_read_src_arg(asm, src);
    emit_linux_read(asm);

    Ok(())
}

pub(super) fn emit_release_instruction(
    asm: &mut String,
    ptr: &ir::Operand,
    len: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), BackendError> {
    emit_release_ptr_arg(asm, ptr, strings, label_name, stack)?;
    emit_release_len_arg(asm, len, strings, label_name, stack)?;
    emit_linux_munmap(asm);

    Ok(())
}

pub(super) fn emit_release_ptr_arg(
    asm: &mut String,
    ptr: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    emit_ir_linux_memory_pointer_arg(asm, ptr, strings, label_name, stack)
}

pub(super) fn emit_release_len_arg(
    asm: &mut String,
    len: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if matches!(len, ir::Operand::TargetRegister(register) if register == "rdi") {
        return Err(String::from(
            "release size cannot use rdi because release uses rdi for the pointer",
        ));
    }

    emit_ir_linux_memory_size_arg(asm, "rsi", "release size", len, strings, label_name, stack)
}

pub(super) fn emit_ir_linux_memory_pointer_arg(
    asm: &mut String,
    ptr: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    match ptr {
        ir::Operand::Pointer(name) => {
            if stack_buffer_slot(stack, name).is_some() {
                return Err(String::from(
                    "release pointer cannot refer to a stack byte buffer",
                ));
            }
            asm::lea(
                asm,
                asm::Operand::Register(String::from("rdi")),
                format!("[rip + {name}]"),
            );
            Ok(())
        }
        _ => match ir_operand_width(ptr, strings, label_name, stack) {
            Some(Width::Bits64) => {
                let ptr = emit_ir_operand(ptr, strings, label_name, stack)?;
                asm::mov(
                    asm,
                    asm::Operand::Register(String::from("rdi")),
                    asm::Operand::Address(ptr),
                );
                Ok(())
            }
            Some(width) => Err(format!(
                "release pointer must be 64-bit, found {}-bit operand",
                width.bits()
            )),
            None => Err(String::from(
                "release pointer must be address-of memory, a 64-bit register, pointer memory, or a 64-bit stack variable",
            )),
        },
    }
}

pub(super) fn emit_ir_linux_memory_size_arg(
    asm: &mut String,
    dst_register: &str,
    description: &str,
    len: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if let Some(value) = ir_operand_immediate_value(len, strings, label_name) {
        validate_immediate_range(value, ImmediateDestination::Memory(MemoryWidth::U64))?;
        asm::mov(
            asm,
            asm::Operand::Register(dst_register.to_owned()),
            asm::Operand::Immediate(value),
        );
        return Ok(());
    }

    match ir_operand_width(len, strings, label_name, stack) {
        Some(Width::Bits64) => {
            let len = emit_ir_operand(len, strings, label_name, stack)?;
            asm::mov(
                asm,
                asm::Operand::Register(dst_register.to_owned()),
                asm::Operand::Address(len),
            );
            Ok(())
        }
        Some(width) => Err(format!(
            "{description} must be 64-bit, found {}-bit operand",
            width.bits()
        )),
        None => Err(format!(
            "{description} must be an integer immediate, const, 64-bit register, or 64-bit stack variable"
        )),
    }
}

pub(super) fn emit_read_src_arg(asm: &mut String, src: &ir::ReadSource) {
    match src {
        ir::ReadSource::Stdin => asm::mov(
            asm,
            asm::Operand::Register(String::from("rdi")),
            asm::Operand::Immediate(linux::STDIN as i128),
        ),
    }
}

pub(super) fn emit_read_dst_arg(
    asm: &mut String,
    dst: &ir::Operand,
    stack: &StackFrame,
) -> Result<(), String> {
    match dst {
        ir::Operand::Pointer(name) => {
            if let Some((offset, _)) = stack_buffer_slot(stack, name) {
                asm::lea(
                    asm,
                    asm::Operand::Register(String::from("rsi")),
                    format!("[rbp - {offset}]"),
                );
            } else {
                asm::lea(
                    asm,
                    asm::Operand::Register(String::from("rsi")),
                    format!("[rip + {name}]"),
                );
            }
            Ok(())
        }
        ir::Operand::TargetRegister(name) => {
            if name == "rdx" {
                return Err(String::from(
                    "read destination cannot use rdx because read uses rdx for the buffer size",
                ));
            }

            match register_width(name) {
                Some(Width::Bits64) => {
                    asm::mov(
                        asm,
                        asm::Operand::Register(String::from("rsi")),
                        asm::Operand::Register(name.clone()),
                    );
                    Ok(())
                }
                Some(width) => Err(format!(
                    "read destination must be address-of memory or a 64-bit pointer register, found {}-bit register",
                    width.bits()
                )),
                None => Err(String::from(
                    "read destination must be address-of memory or a 64-bit integer register",
                )),
            }
        }
        _ => Err(String::from(
            "read destination must be address-of memory or a 64-bit pointer register",
        )),
    }
}

pub(super) fn emit_read_len_arg(
    asm: &mut String,
    len: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if let Some(value) = ir_operand_immediate_value(len, strings, label_name) {
        validate_immediate_range(value, ImmediateDestination::Memory(MemoryWidth::U64))?;
        asm::mov(
            asm,
            asm::Operand::Register(String::from("rdx")),
            asm::Operand::Immediate(value),
        );
        return Ok(());
    }

    match ir_operand_width(len, strings, label_name, stack) {
        Some(Width::Bits64) => {
            let len = emit_ir_operand(len, strings, label_name, stack)?;
            asm::mov(
                asm,
                asm::Operand::Register(String::from("rdx")),
                asm::Operand::Address(len),
            );
            Ok(())
        }
        Some(width) => Err(format!(
            "read buffer size must be 64-bit, found {}-bit operand",
            width.bits()
        )),
        None => Err(String::from(
            "read buffer size must be an integer immediate, const, 64-bit register, or 64-bit stack variable",
        )),
    }
}

pub(super) fn load_ir_print_operand(
    asm: &mut String,
    operand: &ir::Operand,
    format: ir::PrintFormat,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    volatiles_clobbered: bool,
) -> Result<(), String> {
    const PRINT_VOLATILE_PUSH_BYTES: i128 = 6 * 8;
    if matches!(operand, ir::Operand::TargetRegister(name) if name == "rsp") {
        asm::lea(
            asm,
            asm::Operand::Register(String::from("rax")),
            format!("[rsp + {PRINT_VOLATILE_PUSH_BYTES}]"),
        );
        return Ok(());
    }
    let operand = if volatiles_clobbered {
        if let ir::Operand::TargetRegister(name) = operand {
            if let Some(saved_slot) = saved_volatile_register_slot(name) {
                saved_slot
            } else {
                emit_ir_operand(operand, strings, label_name, stack)?
            }
        } else {
            let adjusted;
            let operand = match operand {
                ir::Operand::Memory { address, width }
                    if ir_address_uses_register_family(address, &|reg| {
                        same_register_family(reg, "rsp")
                    }) =>
                {
                    let mut next = address.clone();
                    next.rest.push((
                        ir::AddressOperator::Add,
                        ir::AddressTerm::Immediate(PRINT_VOLATILE_PUSH_BYTES),
                    ));
                    adjusted = ir::Operand::Memory {
                        address: next,
                        width: *width,
                    };
                    &adjusted
                }
                other => other,
            };
            emit_ir_operand(operand, strings, label_name, stack)?
        }
    } else {
        let adjusted;
        let operand = match operand {
            ir::Operand::Memory { address, width }
                if ir_address_uses_register_family(address, &|reg| {
                    same_register_family(reg, "rsp")
                }) =>
            {
                let mut next = address.clone();
                next.rest.push((
                    ir::AddressOperator::Add,
                    ir::AddressTerm::Immediate(PRINT_VOLATILE_PUSH_BYTES),
                ));
                adjusted = ir::Operand::Memory {
                    address: next,
                    width: *width,
                };
                &adjusted
            }
            other => other,
        };
        emit_ir_operand(operand, strings, label_name, stack)?
    };
    match format {
        ir::PrintFormat::SignedDecimal(MemoryWidth::I8)
        | ir::PrintFormat::SignedDecimal(MemoryWidth::I16) => {
            asm::instruction(asm, format_args!("movsx rax, {operand}"));
        }
        ir::PrintFormat::SignedDecimal(MemoryWidth::I32) => {
            asm::instruction(asm, format_args!("movsxd rax, {operand}"));
        }
        ir::PrintFormat::SignedDecimal(MemoryWidth::I64) => {
            if operand != "rax" {
                asm::instruction(asm, format_args!("mov rax, {operand}"));
            }
        }
        ir::PrintFormat::UnsignedDecimal(MemoryWidth::U8) => {
            asm::instruction(asm, format_args!("movzx rax, {operand}"));
        }
        ir::PrintFormat::UnsignedDecimal(MemoryWidth::U16) => {
            asm::instruction(asm, format_args!("movzx rax, {operand}"));
        }
        ir::PrintFormat::UnsignedDecimal(MemoryWidth::U32) => {
            asm::instruction(asm, format_args!("mov eax, {operand}"));
        }
        ir::PrintFormat::UnsignedDecimal(MemoryWidth::U64)
        | ir::PrintFormat::Hex
        | ir::PrintFormat::Binary
        | ir::PrintFormat::Pointer => {
            if operand != "rax" {
                asm::instruction(asm, format_args!("mov rax, {operand}"));
            }
        }
        ir::PrintFormat::Infer
        | ir::PrintFormat::SignedDecimal(_)
        | ir::PrintFormat::UnsignedDecimal(_) => unreachable!(),
    }
    Ok(())
}

pub(super) fn emit_ir_platform_reserve_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    len: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if let Some(value) = ir_operand_immediate_value(len, strings, label_name) {
        validate_immediate_range(value, ImmediateDestination::Memory(MemoryWidth::U64))?;
        asm::mov(
            asm,
            asm::Operand::Register(String::from("rsi")),
            asm::Operand::Immediate(value),
        );
    } else {
        match ir_operand_width(len, strings, label_name, stack) {
            Some(Width::Bits64) => {
                let len = emit_ir_operand(len, strings, label_name, stack)?;
                asm::mov(
                    asm,
                    asm::Operand::Register(String::from("rsi")),
                    asm::Operand::Address(len),
                );
            }
            Some(width) => {
                return Err(format!(
                    "reserve size must be 64-bit, found {}-bit operand",
                    width.bits()
                ));
            }
            None => {
                return Err(String::from(
                    "reserve size must be an integer immediate, const, 64-bit register, or 64-bit stack variable",
                ));
            }
        }
    }

    asm::mov(
        asm,
        asm::Operand::Register(String::from("rdi")),
        asm::Operand::Immediate(linux::STDIN as i128),
    );
    asm::mov(
        asm,
        asm::Operand::Register(String::from("rdx")),
        asm::Operand::Immediate(3),
    );
    asm::mov(
        asm,
        asm::Operand::Register(String::from("r10")),
        asm::Operand::Immediate(34),
    );
    asm::mov(
        asm,
        asm::Operand::Register(String::from("r8")),
        asm::Operand::Immediate(-1),
    );
    asm::mov(
        asm,
        asm::Operand::Register(String::from("r9")),
        asm::Operand::Immediate(0),
    );
    emit_linux_mmap(asm);

    if dst != &ir::Operand::TargetRegister(String::from("rax")) {
        emit_ir_copy_instruction(
            asm,
            &ir::Operand::TargetRegister(String::from("rax")),
            dst,
            strings,
            label_name,
            stack,
        )?;
    }

    Ok(())
}
