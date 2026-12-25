use super::*;

#[derive(Default)]
pub(super) struct AArch64PrintHelpers {
    pub(super) signed_decimal: bool,
    pub(super) unsigned_decimal: bool,
    pub(super) hex: bool,
    pub(super) binary: bool,
}

pub(super) struct AArch64RuntimeEmitter<'a> {
    pub(super) slots: &'a HashMap<String, usize>,
    pub(super) slot_kinds: &'a HashMap<String, StackSlotKind>,
    pub(super) constants: &'a HashMap<String, ir::ConstValue>,
    pub(super) print_helpers: Option<&'a mut AArch64PrintHelpers>,
}

impl RuntimeEmitter for AArch64RuntimeEmitter<'_> {
    fn emit_runtime(
        &mut self,
        asm: &mut String,
        operation: &ir::RuntimeOperation,
    ) -> Result<(), BackendError> {
        let mut fallback_helpers = AArch64PrintHelpers::default();
        let helpers = self
            .print_helpers
            .as_deref_mut()
            .unwrap_or(&mut fallback_helpers);
        emit_runtime_operation(
            asm,
            operation,
            self.slots,
            self.slot_kinds,
            self.constants,
            helpers,
        )
        .map_err(BackendError::from)
    }

    fn emit_exit(&mut self, asm: &mut String, code: u8) -> Result<(), BackendError> {
        asm::instruction(asm, format_args!("mov x0, #{code}\n  mov x8, #93"));
        asm::svc(asm);
        Ok(())
    }

    fn emit_reserve(
        &mut self,
        asm: &mut String,
        dst: &ir::Operand,
        len: &ir::Operand,
    ) -> Result<(), BackendError> {
        emit_linux_reserve(asm, dst, len, self.slots, self.slot_kinds).map_err(BackendError::from)
    }
}

pub(super) fn emit_runtime_operation(
    asm: &mut String,
    operation: &ir::RuntimeOperation,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
    constants: &HashMap<String, ir::ConstValue>,
    print_helpers: &mut AArch64PrintHelpers,
) -> Result<(), String> {
    match operation {
        ir::RuntimeOperation::Print { parts } => {
            for part in parts {
                match part {
                    ir::PrintPart::Literal(value) => emit_literal_write(asm, value),
                    ir::PrintPart::Binding(name) => {
                        if let Some(offset) = slots.get(name) {
                            match slot_kinds.get(name) {
                                Some(StackSlotKind::String) => {
                                    asm::mov(asm, "x0", "#1");
                                    asm::load(asm, "ldr", "x1", format_args!("[x29, #{offset}]"));
                                    asm::load(
                                        asm,
                                        "ldr",
                                        "x2",
                                        format_args!("[x29, #{}]", offset + 8),
                                    );
                                    asm::mov(asm, "x8", "#64");
                                    asm::svc(asm);
                                }
                                Some(StackSlotKind::Scalar(width)) => emit_integer_print(
                                    asm,
                                    &ir::Operand::Name(name.clone()),
                                    print_format_for_width(*width),
                                    slots,
                                    slot_kinds,
                                    print_helpers,
                                )?,
                                Some(StackSlotKind::Buffer) => {
                                    return Err(format!(
                                        "Stack byte buffer {name:?} cannot be printed as a string"
                                    ));
                                }
                                None => return Err(format!("Unknown print binding {name:?}")),
                            }
                        } else {
                            match constants.get(name) {
                                Some(ir::ConstValue::String(value)) => {
                                    emit_literal_write(asm, value)
                                }
                                Some(ir::ConstValue::Integer { value, width }) => {
                                    emit_integer_print(
                                        asm,
                                        &ir::Operand::Immediate(*value),
                                        print_format_for_width(
                                            width.unwrap_or(crate::ast::MemoryWidth::I64),
                                        ),
                                        slots,
                                        slot_kinds,
                                        print_helpers,
                                    )?;
                                }
                                Some(ir::ConstValue::Float { value, .. }) => {
                                    emit_literal_write(asm, value);
                                }
                                None => return Err(format!("Unknown print binding {name:?}")),
                            }
                        }
                    }
                    ir::PrintPart::Operand(operand) => {
                        if let Some(format) = const_string_property_format(operand, constants) {
                            emit_const_string_property(
                                asm,
                                operand,
                                format,
                                constants,
                                print_helpers,
                            )?;
                            continue;
                        }
                        emit_integer_print(
                            asm,
                            operand,
                            ir::PrintFormat::SignedDecimal(crate::ast::MemoryWidth::I64),
                            slots,
                            slot_kinds,
                            print_helpers,
                        )?;
                    }
                    ir::PrintPart::FormattedOperand { format, operand } => {
                        if matches!(format, ir::PrintFormat::Infer)
                            && const_string_property_format(operand, constants).is_some()
                        {
                            emit_const_string_property(
                                asm,
                                operand,
                                const_string_property_format(operand, constants).unwrap(),
                                constants,
                                print_helpers,
                            )?;
                            continue;
                        }
                        emit_integer_print(
                            asm,
                            operand,
                            *format,
                            slots,
                            slot_kinds,
                            print_helpers,
                        )?;
                    }
                }
            }
            Ok(())
        }
        ir::RuntimeOperation::Read {
            source: ir::ReadSource::Stdin,
            dst,
            len,
        } => {
            validate_read_destination(dst, slots, slot_kinds)?;
            validate_linux_size_operand(len, slots, slot_kinds, "read length")?;
            asm::mov(asm, "x0", "#0");
            emit_address_or_value(asm, "x1", dst, slots)?;
            emit_value(asm, "x2", len, slots)?;
            asm::mov(asm, "x8", "#63");
            asm::svc(asm);
            Ok(())
        }
        ir::RuntimeOperation::Release { ptr, len } => {
            validate_linux_pointer_operand(ptr, slots, slot_kinds, "release pointer")?;
            validate_linux_size_operand(len, slots, slot_kinds, "release size")?;
            emit_value(asm, "x0", ptr, slots)?;
            emit_value(asm, "x1", len, slots)?;
            asm::mov(asm, "x8", "#215");
            asm::svc(asm);
            Ok(())
        }
    }
}

pub(super) fn const_string_property_format(
    operand: &ir::Operand,
    constants: &HashMap<String, ir::ConstValue>,
) -> Option<ir::PrintFormat> {
    let ir::Operand::StringProperty { name, property } = operand else {
        return None;
    };
    if !matches!(constants.get(name), Some(ir::ConstValue::String(_))) {
        return None;
    }
    Some(match property {
        ir::StringProperty::Len => ir::PrintFormat::UnsignedDecimal(crate::ast::MemoryWidth::U64),
        ir::StringProperty::Ptr => ir::PrintFormat::Pointer,
    })
}

pub(super) fn emit_const_string_property(
    asm: &mut String,
    operand: &ir::Operand,
    format: ir::PrintFormat,
    constants: &HashMap<String, ir::ConstValue>,
    print_helpers: &mut AArch64PrintHelpers,
) -> Result<(), String> {
    let ir::Operand::StringProperty { name, property } = operand else {
        return Err(String::from("expected string property"));
    };
    if matches!(property, ir::StringProperty::Len) {
        let Some(ir::ConstValue::String(value)) = constants.get(name) else {
            return Err(format!("Unknown string constant {name:?}"));
        };
        return emit_integer_print(
            asm,
            &ir::Operand::Immediate(value.len() as i128),
            format,
            &HashMap::new(),
            &HashMap::new(),
            print_helpers,
        );
    }
    let label = format!(".L.__subsea.aarch64.const_string_{}", next_label_id());
    let Some(ir::ConstValue::String(value)) = constants.get(name) else {
        return Err(format!("Unknown string constant {name:?}"));
    };
    asm::section(asm, "rodata");
    asm::label(asm, &label);
    let bytes = if value.is_empty() {
        String::from("0")
    } else {
        value
            .as_bytes()
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    asm::directive(asm, format_args!(".byte {bytes}"));
    asm::text(asm);
    emit_integer_print(
        asm,
        &ir::Operand::Pointer(label),
        format,
        &HashMap::new(),
        &HashMap::new(),
        print_helpers,
    )
}

pub(super) fn emit_literal_write(asm: &mut String, value: &str) {
    let label = format!(".L.__subsea.aarch64.string_{}", next_label_id());
    asm::section(asm, "rodata");
    asm::label(asm, &label);
    if value.is_empty() {
        asm::instruction(asm, ".byte 0");
    } else {
        let bytes = value
            .as_bytes()
            .iter()
            .map(|byte| byte.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        asm::instruction(asm, format_args!(".byte {bytes}"));
    }
    asm::text(asm);
    asm::instruction(
        asm,
        format_args!(
            "mov x0, #1\n  adrp x1, {label}\n  add x1, x1, :lo12:{label}\n  mov x2, #{}\n  mov x8, #64",
            value.len()
        ),
    );
    asm::svc(asm);
}

pub(super) fn emit_integer_print(
    asm: &mut String,
    source: &ir::Operand,
    format: ir::PrintFormat,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
    print_helpers: &mut AArch64PrintHelpers,
) -> Result<(), String> {
    let format = if matches!(format, ir::PrintFormat::Infer) {
        infer_print_format(source, slot_kinds)?
    } else {
        format
    };
    if let ir::Operand::TargetRegister(register) = source {
        if register.starts_with('w') {
            asm::mov(asm, "w16", register);
        } else {
            emit_value(asm, "x16", source, slots)?;
        }
    } else {
        emit_value(asm, "x16", source, slots)?;
    }
    normalize_print_width(asm, format)?;
    let helper = match format {
        ir::PrintFormat::SignedDecimal(_) => {
            print_helpers.signed_decimal = true;
            ".L.__subsea.aarch64.print_i64"
        }
        ir::PrintFormat::UnsignedDecimal(_) => {
            print_helpers.unsigned_decimal = true;
            ".L.__subsea.aarch64.print_u64"
        }
        ir::PrintFormat::Hex | ir::PrintFormat::Pointer => {
            print_helpers.hex = true;
            ".L.__subsea.aarch64.print_hex"
        }
        ir::PrintFormat::Binary => {
            print_helpers.binary = true;
            ".L.__subsea.aarch64.print_bin"
        }
        ir::PrintFormat::Infer => return unsupported("inferred runtime printing"),
    };
    asm::call(asm, helper);
    Ok(())
}

pub(super) fn emit_aarch64_print_helpers(asm: &mut String, helpers: &AArch64PrintHelpers) {
    if helpers.signed_decimal {
        asm::label(asm, ".L.__subsea.aarch64.print_i64");
        asm::instruction(
            asm,
            "sub sp, sp, #128\n  stp x19, x20, [sp]\n  str x21, [sp, #16]\n  add x17, sp, #128\n  mov x18, #10\n  mov x21, #0\n  cbz x16, .L.__subsea.aarch64.print_i64_zero\n  tbnz x16, #63, .L.__subsea.aarch64.print_i64_sign",
        );
        asm::label(asm, ".L.__subsea.aarch64.print_i64_loop");
        asm::instruction(
            asm,
            "udiv x19, x16, x18\n  msub x20, x19, x18, x16\n  add x20, x20, #48\n  strb w20, [x17, #-1]!\n  mov x16, x19\n  cbnz x16, .L.__subsea.aarch64.print_i64_loop\n  b .L.__subsea.aarch64.print_i64_done",
        );
        asm::label(asm, ".L.__subsea.aarch64.print_i64_sign");
        asm::instruction(
            asm,
            "neg x16, x16\n  mov x21, #1\n  b .L.__subsea.aarch64.print_i64_loop",
        );
        asm::label(asm, ".L.__subsea.aarch64.print_i64_zero");
        asm::instruction(asm, "mov w20, #48\n  strb w20, [x17, #-1]!");
        asm::label(asm, ".L.__subsea.aarch64.print_i64_done");
        asm::instruction(asm, "cbz x21, .L.__subsea.aarch64.print_i64_sign_done");
        asm::instruction(asm, "mov w20, #45\n  strb w20, [x17, #-1]!");
        asm::label(asm, ".L.__subsea.aarch64.print_i64_sign_done");
        asm::instruction(
            asm,
            "mov x0, #1\n  mov x1, x17\n  add x21, sp, #128\n  sub x2, x21, x1\n  mov x8, #64",
        );
        asm::svc(asm);
        asm::instruction(
            asm,
            "ldp x19, x20, [sp]\n  ldr x21, [sp, #16]\n  add sp, sp, #128",
        );
        asm::ret(asm);
    }

    if helpers.unsigned_decimal {
        asm::label(asm, ".L.__subsea.aarch64.print_u64");
        asm::instruction(
            asm,
            "sub sp, sp, #128\n  stp x19, x20, [sp]\n  str x21, [sp, #16]\n  add x17, sp, #128\n  mov x18, #10\n  cbz x16, .L.__subsea.aarch64.print_u64_zero",
        );
        asm::label(asm, ".L.__subsea.aarch64.print_u64_loop");
        asm::instruction(
            asm,
            "udiv x19, x16, x18\n  msub x20, x19, x18, x16\n  add x20, x20, #48\n  strb w20, [x17, #-1]!\n  mov x16, x19\n  cbnz x16, .L.__subsea.aarch64.print_u64_loop\n  b .L.__subsea.aarch64.print_u64_done",
        );
        asm::label(asm, ".L.__subsea.aarch64.print_u64_zero");
        asm::instruction(asm, "mov w20, #48\n  strb w20, [x17, #-1]!");
        asm::label(asm, ".L.__subsea.aarch64.print_u64_done");
        asm::instruction(
            asm,
            "mov x0, #1\n  mov x1, x17\n  add x21, sp, #128\n  sub x2, x21, x1\n  mov x8, #64",
        );
        asm::svc(asm);
        asm::instruction(
            asm,
            "ldp x19, x20, [sp]\n  ldr x21, [sp, #16]\n  add sp, sp, #128",
        );
        asm::ret(asm);
    }

    if helpers.hex {
        asm::label(asm, ".L.__subsea.aarch64.print_hex");
        asm::instruction(
            asm,
            "sub sp, sp, #128\n  stp x19, x20, [sp]\n  str x21, [sp, #16]\n  add x17, sp, #128\n  cbz x16, .L.__subsea.aarch64.print_hex_zero",
        );
        asm::label(asm, ".L.__subsea.aarch64.print_hex_loop");
        asm::instruction(
            asm,
            "and x20, x16, #15\n  cmp x20, #10\n  add x19, x20, #87\n  add x20, x20, #48\n  csel x20, x19, x20, ge\n  strb w20, [x17, #-1]!\n  lsr x16, x16, #4\n  cbnz x16, .L.__subsea.aarch64.print_hex_loop\n  b .L.__subsea.aarch64.print_hex_done",
        );
        asm::label(asm, ".L.__subsea.aarch64.print_hex_zero");
        asm::instruction(asm, "mov w20, #48\n  strb w20, [x17, #-1]!");
        asm::label(asm, ".L.__subsea.aarch64.print_hex_done");
        asm::instruction(
            asm,
            "mov w20, #120\n  strb w20, [x17, #-1]!\n  mov w20, #48\n  strb w20, [x17, #-1]!\n  mov x0, #1\n  mov x1, x17\n  add x21, sp, #128\n  sub x2, x21, x1\n  mov x8, #64",
        );
        asm::svc(asm);
        asm::instruction(
            asm,
            "ldp x19, x20, [sp]\n  ldr x21, [sp, #16]\n  add sp, sp, #128",
        );
        asm::ret(asm);
    }

    if helpers.binary {
        asm::label(asm, ".L.__subsea.aarch64.print_bin");
        asm::instruction(
            asm,
            "sub sp, sp, #128\n  stp x19, x20, [sp]\n  str x21, [sp, #16]\n  add x17, sp, #128\n  cbz x16, .L.__subsea.aarch64.print_bin_zero",
        );
        asm::label(asm, ".L.__subsea.aarch64.print_bin_loop");
        asm::instruction(
            asm,
            "and x20, x16, #1\n  add x20, x20, #48\n  strb w20, [x17, #-1]!\n  lsr x16, x16, #1\n  cbnz x16, .L.__subsea.aarch64.print_bin_loop\n  b .L.__subsea.aarch64.print_bin_done",
        );
        asm::label(asm, ".L.__subsea.aarch64.print_bin_zero");
        asm::instruction(asm, "mov w20, #48\n  strb w20, [x17, #-1]!");
        asm::label(asm, ".L.__subsea.aarch64.print_bin_done");
        asm::instruction(
            asm,
            "mov w20, #98\n  strb w20, [x17, #-1]!\n  mov w20, #48\n  strb w20, [x17, #-1]!\n  mov x0, #1\n  mov x1, x17\n  add x21, sp, #128\n  sub x2, x21, x1\n  mov x8, #64",
        );
        asm::svc(asm);
        asm::instruction(
            asm,
            "ldp x19, x20, [sp]\n  ldr x21, [sp, #16]\n  add sp, sp, #128",
        );
        asm::ret(asm);
    }
}

pub(super) fn normalize_print_width(
    asm: &mut String,
    format: ir::PrintFormat,
) -> Result<(), String> {
    let opcode = match format {
        ir::PrintFormat::SignedDecimal(crate::ast::MemoryWidth::I8) => Some("sxtb"),
        ir::PrintFormat::SignedDecimal(crate::ast::MemoryWidth::I16) => Some("sxth"),
        ir::PrintFormat::SignedDecimal(crate::ast::MemoryWidth::I32) => Some("sxtw"),
        ir::PrintFormat::UnsignedDecimal(crate::ast::MemoryWidth::U8) => Some("uxtb"),
        ir::PrintFormat::UnsignedDecimal(crate::ast::MemoryWidth::U16) => Some("uxth"),
        ir::PrintFormat::UnsignedDecimal(crate::ast::MemoryWidth::U32) => Some("uxtw"),
        _ => None,
    };
    if let Some(opcode) = opcode {
        asm::instruction(asm, format_args!("{opcode} x16, w16"));
    }
    Ok(())
}

pub(super) fn infer_print_format(
    source: &ir::Operand,
    slot_kinds: &HashMap<String, StackSlotKind>,
) -> Result<ir::PrintFormat, String> {
    match source {
        ir::Operand::Immediate(_) => {
            Ok(ir::PrintFormat::SignedDecimal(crate::ast::MemoryWidth::I64))
        }
        ir::Operand::Memory { width, .. } => match width {
            Some(width) if is_signed_integer_width(*width) => {
                Ok(ir::PrintFormat::SignedDecimal(*width))
            }
            Some(crate::ast::MemoryWidth::U8)
            | Some(crate::ast::MemoryWidth::U16)
            | Some(crate::ast::MemoryWidth::U32)
            | Some(crate::ast::MemoryWidth::U64) => {
                Ok(ir::PrintFormat::UnsignedDecimal(width.unwrap()))
            }
            Some(crate::ast::MemoryWidth::Ptr) => Ok(ir::PrintFormat::Pointer),
            _ => unsupported("inferred runtime printing"),
        },
        ir::Operand::Name(name) => match slot_kinds.get(name) {
            Some(StackSlotKind::Scalar(width)) => Ok(print_format_for_width(*width)),
            _ => unsupported("inferred runtime printing for string or unknown binding"),
        },
        ir::Operand::StringProperty { property, .. } => Ok(match property {
            ir::StringProperty::Len => {
                ir::PrintFormat::UnsignedDecimal(crate::ast::MemoryWidth::U64)
            }
            ir::StringProperty::Ptr => ir::PrintFormat::Pointer,
        }),
        _ => unsupported("inferred runtime printing for register or binding"),
    }
}

pub(super) fn print_format_for_width(width: crate::ast::MemoryWidth) -> ir::PrintFormat {
    match width {
        crate::ast::MemoryWidth::I8
        | crate::ast::MemoryWidth::I16
        | crate::ast::MemoryWidth::I32
        | crate::ast::MemoryWidth::I64 => ir::PrintFormat::SignedDecimal(width),
        crate::ast::MemoryWidth::U8
        | crate::ast::MemoryWidth::U16
        | crate::ast::MemoryWidth::U32
        | crate::ast::MemoryWidth::U64 => ir::PrintFormat::UnsignedDecimal(width),
        crate::ast::MemoryWidth::Ptr => ir::PrintFormat::Pointer,
        _ => ir::PrintFormat::Infer,
    }
}

pub(super) fn emit_linux_reserve(
    asm: &mut String,
    dst: &ir::Operand,
    len: &ir::Operand,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
) -> Result<(), String> {
    validate_linux_size_operand(len, slots, slot_kinds, "reserve size")?;
    let ir::Operand::TargetRegister(register) = dst else {
        return unsupported("memory reserve destination");
    };
    if !is_aarch64_x_register(register) {
        return Err(String::from(
            "AArch64 reserve destination must be a 64-bit x register",
        ));
    }
    emit_value(asm, "x0", len, slots)?;
    asm::instruction(
        asm,
        "mov x1, #0\n  mov x2, #3\n  mov x3, #34\n  mov x4, #-1\n  mov x5, #0\n  mov x8, #222",
    );
    asm::svc(asm);
    if register != "x0" {
        asm::mov(asm, register, "x0");
    }
    Ok(())
}

pub(super) fn validate_linux_size_operand(
    operand: &ir::Operand,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
    description: &str,
) -> Result<(), String> {
    let valid = match operand {
        ir::Operand::Immediate(value) => *value >= 0,
        ir::Operand::TargetRegister(register) => is_aarch64_x_register(register),
        ir::Operand::Memory { width, .. } => width.is_some_and(|width| width.size() == 8),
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
            "AArch64 {description} must be a non-negative immediate or 64-bit integer operand"
        ))
    }
}

pub(super) fn validate_linux_pointer_operand(
    operand: &ir::Operand,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
    description: &str,
) -> Result<(), String> {
    let valid = match operand {
        ir::Operand::Pointer(_) | ir::Operand::AddressOf(_) => true,
        ir::Operand::TargetRegister(register) => is_aarch64_x_register(register),
        ir::Operand::Memory { width, .. } => width.is_some_and(|width| width.size() == 8),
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
            "AArch64 {description} must be an address or 64-bit integer operand"
        ))
    }
}

pub(super) fn validate_read_destination(
    operand: &ir::Operand,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
) -> Result<(), String> {
    let valid = matches!(operand, ir::Operand::Pointer(_) | ir::Operand::AddressOf(_))
        || matches!(operand, ir::Operand::TargetRegister(register) if is_aarch64_x_register(register))
        || matches!(operand, ir::Operand::Name(name) if matches!(
            slot_kinds.get(name),
            Some(StackSlotKind::Scalar(
                crate::ast::MemoryWidth::I64
                    | crate::ast::MemoryWidth::U64
                    | crate::ast::MemoryWidth::Ptr,
            ))
        ) && slots.contains_key(name));
    if valid {
        Ok(())
    } else {
        Err(String::from(
            "AArch64 read destination must be an address or 64-bit x register",
        ))
    }
}
