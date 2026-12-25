use super::*;

pub(super) fn emit_ir_pair_assignment(
    asm: &mut String,
    dst: &ir::RegisterPair,
    op: PairBinaryOp,
    lhs: &ir::RegisterPair,
    rhs: &ir::RegisterPair,
) -> Result<(), String> {
    validate_pair_binary_assignment_ir(dst, lhs, rhs)?;
    let (low, high) = pair_math_opcodes(op);
    asm::instruction(asm, format_args!("{low} {}, {}", dst.low, rhs.low));
    asm::instruction(asm, format_args!("{high} {}, {}", dst.high, rhs.high));
    Ok(())
}

pub(super) fn validate_pair_binary_assignment_ir(
    dst: &ir::RegisterPair,
    lhs: &ir::RegisterPair,
    rhs: &ir::RegisterPair,
) -> Result<(), String> {
    if dst != lhs {
        return Err(format!(
            "Pair arithmetic left operand must match destination; found {}:{} = {}:{} ...",
            dst.high, dst.low, lhs.high, lhs.low
        ));
    }
    if same_register_family(&dst.high, &dst.low) {
        return Err(format!(
            "Pair arithmetic destination registers must be different, found {}:{}",
            dst.high, dst.low
        ));
    }
    if same_register_family(&rhs.high, &dst.low) {
        return Err(format!(
            "Pair arithmetic right high register {} cannot overlap destination low register {}",
            rhs.high, dst.low
        ));
    }
    for (name, register) in [
        ("Pair arithmetic destination high register", &dst.high),
        ("Pair arithmetic destination low register", &dst.low),
        ("Pair arithmetic right high register", &rhs.high),
        ("Pair arithmetic right low register", &rhs.low),
    ] {
        validate_pair_binary_register(name, register)?;
    }
    Ok(())
}

pub(super) fn emit_ir_wide_math_assignment(
    asm: &mut String,
    dst: &ir::RegisterPair,
    signed: bool,
    division: bool,
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let prefix = if division {
        "Widened division"
    } else {
        "Widened multiply"
    };
    if dst.high != "rdx" || dst.low != "rax" {
        return Err(format!(
            "{prefix} destination must be rdx:rax, found {}:{}",
            dst.high, dst.low
        ));
    }

    // Keep operand validation aligned with the established x86 diagnostics
    // while the machine emission itself consumes IR directly.
    validate_ir_wide_math_operand(
        &format!("{prefix} left operand"),
        lhs,
        strings,
        label_name,
        stack,
    )?;
    validate_ir_wide_math_operand(
        &format!("{prefix} right operand"),
        rhs,
        strings,
        label_name,
        stack,
    )?;

    let rhs = if is_ir_immediate(rhs)
        || ir_operand_uses_register_family(rhs, "rax")
        || ir_operand_uses_register_family(rhs, "rdx")
    {
        let temp = if !ir_operand_uses_register_family(lhs, "r10")
            && !ir_operand_uses_register_family(rhs, "r10")
        {
            "r10"
        } else if !ir_operand_uses_register_family(lhs, "r11")
            && !ir_operand_uses_register_family(rhs, "r11")
        {
            "r11"
        } else {
            return Err(format!(
                "{prefix} operands require an available scratch register"
            ));
        };
        let temp = ir::Operand::TargetRegister(temp.to_owned());
        emit_ir_copy_instruction(asm, rhs, &temp, strings, label_name, stack)?;
        temp
    } else {
        rhs.clone()
    };

    let rax = ir::Operand::TargetRegister(String::from("rax"));
    if lhs != &rax {
        emit_ir_copy_instruction(asm, lhs, &rax, strings, label_name, stack)?;
    }
    if division {
        asm::prepare_division(asm, signed);
    }
    let rhs = ir_machine_operand(&rhs, strings, label_name, stack)?;
    asm::wide_math(asm, wide_math_opcode(division, signed).to_owned(), rhs);
    Ok(())
}

pub(super) fn emit_ir_assignment(
    asm: &mut String,
    instruction: &ir::Instruction,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let ir::Instruction::Assign { dst, value } = instruction else {
        return Err(String::from("Expected an IR assignment"));
    };

    match value {
        ir::Value::Operand(src) => {
            emit_ir_operand_assignment(asm, dst, src, strings, label_name, stack)
        }
        ir::Value::Binary { op, lhs, rhs } => {
            emit_ir_binary_value_assignment(asm, dst, *op, lhs, rhs, strings, label_name, stack)
        }
        ir::Value::Expression { op, lhs, rhs } => {
            emit_ir_expression_assignment(asm, dst, *op, lhs, rhs, strings, label_name, stack)
        }
        ir::Value::BitwiseUnary { op, operand } => {
            emit_ir_bitwise_assignment(asm, dst, *op, operand, strings, label_name, stack)
        }
        ir::Value::FloatBinary {
            width,
            op,
            lhs,
            rhs,
        } => emit_ir_float_binary_assignment(
            asm, dst, *width, *op, lhs, rhs, strings, label_name, stack,
        ),
        ir::Value::Condition(condition) => {
            if ir_condition_is_float(condition, strings, label_name, stack)? {
                return Err(String::from(
                    "Boolean assignment does not support floating-point comparisons yet",
                ));
            }
            emit_ir_boolean_condition_assignment(asm, dst, condition, strings, label_name, stack)
        }
        ir::Value::IntrinsicCall { op, width, args } => emit_ir_intrinsic_call_assignment(
            asm, dst, *op, *width, args, strings, label_name, stack,
        ),
        ir::Value::StringBytes { value } => emit_ir_string_bytes_assignment(asm, dst, value, stack),
        ir::Value::PlatformReserve { len } => {
            emit_ir_platform_reserve_assignment(asm, dst, len, strings, label_name, stack)
        }
    }
}

pub(super) fn emit_ir_operand_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    src: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if let ir::Operand::Name(name) = src {
        let key = (label_name.to_owned(), name.clone());
        if !strings.integers.contains_key(&key) && !strings.float_bindings.contains_key(&key) {
            if let Some(binding) = strings.bindings.get(&key) {
                if !matches!(dst, ir::Operand::Memory { .. }) {
                    return Err(format!(
                        "String binding {name:?} in label {label_name:?} cannot be used as an operand"
                    ));
                }
                if binding.value.is_empty() {
                    return Err(String::from("String byte assignment cannot be empty"));
                }
                return emit_ir_string_bytes_assignment(asm, dst, &binding.value, stack);
            }
        }
    }
    if matches!(
        src,
        ir::Operand::Pointer(_)
            | ir::Operand::AddressOf(_)
            | ir::Operand::Converted { .. }
            | ir::Operand::Cast { .. }
    ) {
        return emit_ir_special_copy(asm, src, dst, strings, label_name, stack);
    }
    if ir_operand_is_float(src, strings, label_name, stack)
        || ir_operand_is_float(dst, strings, label_name, stack)
    {
        if matches!(src, ir::Operand::TargetRegister(name) if is_xmm_register(name))
            && matches!(dst, ir::Operand::TargetRegister(name) if is_xmm_register(name))
        {
            let (ir::Operand::TargetRegister(src), ir::Operand::TargetRegister(dst)) = (src, dst)
            else {
                unreachable!()
            };
            asm::instruction(asm, format_args!("movaps {dst}, {src}"));
            return Ok(());
        }
        validate_ir_copy_assignment(src, dst, strings, label_name, stack)?;
        return emit_ir_float_copy_instruction(
            asm,
            src,
            dst,
            ir_float_width(src, dst, strings, label_name, stack)?,
            strings,
            label_name,
            stack,
        );
    }
    if matches!(src, ir::Operand::TargetRegister(_))
        || matches!(dst, ir::Operand::TargetRegister(_))
        || matches!(src, ir::Operand::Memory { .. })
        || matches!(dst, ir::Operand::Memory { .. })
    {
        validate_ir_copy_assignment(src, dst, strings, label_name, stack)?;
        return emit_ir_copy_instruction(asm, src, dst, strings, label_name, stack);
    }
    validate_ir_copy_assignment(src, dst, strings, label_name, stack)?;
    emit_ir_copy_instruction(asm, src, dst, strings, label_name, stack)
}

pub(super) fn emit_ir_special_copy(
    asm: &mut String,
    src: &ir::Operand,
    dst: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    match src {
        ir::Operand::Pointer(name) => {
            validate_ir_address_copy_dst(dst)?;
            let dst = emit_ir_operand(dst, strings, label_name, stack)?;
            if let Some((offset, _)) = stack_buffer_slot(stack, name) {
                asm::instruction(asm, format_args!("lea {dst}, [rbp - {offset}]"));
            } else {
                asm::instruction(asm, format_args!("lea {dst}, [rip + {name}]"));
            }
        }
        ir::Operand::AddressOf(address) => {
            validate_ir_address_copy_dst(dst)?;
            let dst = emit_ir_operand(dst, strings, label_name, stack)?;
            let address = emit_ir_address(address, stack);
            asm::instruction(asm, format_args!("lea {dst}, [{address}]"));
        }
        ir::Operand::Converted {
            operand,
            conversion,
        } => {
            let ir::Operand::TargetRegister(dst_register) = dst else {
                return Err(String::from(
                    "Width conversion destination must be an integer register",
                ));
            };
            if is_xmm_register(dst_register) {
                return Err(String::from(
                    "Width conversion destination must be an integer register",
                ));
            }
            let dst_width = register_width(dst_register).ok_or_else(|| {
                String::from("Width conversion destination must be an integer register")
            })?;
            let src_width =
                ir_operand_width(operand, strings, label_name, stack).ok_or_else(|| {
                    String::from("Width conversion source must have a known integer width")
                })?;
            if src_width.bits() >= dst_width.bits() {
                return Err(format!(
                    "Width conversion source must be narrower than destination, found {}-bit source and {}-bit destination",
                    src_width.bits(),
                    dst_width.bits()
                ));
            }
            if ir_operand_uses_high_byte(operand) && is_extended_register(dst_register) {
                return Err(String::from(
                    "Width conversion cannot combine high-byte registers ah, bh, ch, or dh with extended registers",
                ));
            }
            let src = emit_ir_operand(operand, strings, label_name, stack)?;
            let dst = emit_ir_operand(dst, strings, label_name, stack)?;
            let opcode = match (conversion, src_width, dst_width) {
                (ir::WidthConversion::ZeroExtend, Width::Bits32, Width::Bits64) => {
                    let dst32 = register_alias(dst_register, Width::Bits32)?;
                    asm::instruction(asm, format_args!("mov {dst32}, {src}"));
                    return Ok(());
                }
                (ir::WidthConversion::ZeroExtend, _, _) => "movzx",
                (ir::WidthConversion::SignExtend, Width::Bits32, Width::Bits64) => "movsxd",
                (ir::WidthConversion::SignExtend, _, _) => "movsx",
            };
            asm::instruction(asm, format_args!("{opcode} {dst}, {src}"));
        }
        ir::Operand::Cast { operand, width } => {
            if width.is_float() {
                let ir::Operand::TargetRegister(dst_register) = dst else {
                    return Err(String::from(
                        "Integer-to-float cast destination must be an XMM register",
                    ));
                };
                if !is_xmm_register(dst_register) {
                    return Err(String::from(
                        "Integer-to-float cast destination must be an XMM register",
                    ));
                }
                let src_width =
                    ir_operand_width(operand, strings, label_name, stack).ok_or_else(|| {
                        String::from("Integer-to-float cast source must have a known width")
                    })?;
                let source_memory_width = match &**operand {
                    ir::Operand::Name(name) => stack_scalar_slot(stack, name)
                        .map(|(_, width)| width)
                        .or_else(|| {
                            strings
                                .integers
                                .get(&(label_name.to_owned(), name.clone()))
                                .and_then(|binding| binding.width)
                        }),
                    _ => ir_operand_memory_width(operand, strings, stack),
                };
                if matches!(
                    source_memory_width,
                    Some(MemoryWidth::U64 | MemoryWidth::Ptr)
                ) {
                    let src = emit_ir_operand(operand, strings, label_name, stack)?;
                    emit_unsigned_u64_to_float_cast(asm, dst_register, &src, *width, operand)?;
                    return Ok(());
                }
                let opcode = match width {
                    MemoryWidth::F32 => "cvtsi2ss",
                    MemoryWidth::F64 => "cvtsi2sd",
                    _ => unreachable!(),
                };
                let unsigned = matches!(src_width, Width::Bits8 | Width::Bits16 | Width::Bits32)
                    && source_memory_width.is_some_and(|width| {
                        matches!(width, MemoryWidth::U8 | MemoryWidth::U16 | MemoryWidth::U32)
                    });
                let src = emit_ir_operand(operand, strings, label_name, stack)?;
                if unsigned {
                    let scratch = if !ir_operand_uses_register_family(operand, "r11") {
                        "r11"
                    } else if !ir_operand_uses_register_family(operand, "r10") {
                        "r10"
                    } else {
                        return Err(String::from(
                            "Unsigned integer-to-float cast source cannot use both r10 and r11",
                        ));
                    };
                    match src_width {
                        Width::Bits8 | Width::Bits16 => {
                            asm::instruction(asm, format_args!("movzx {scratch}, {src}"));
                        }
                        Width::Bits32 => {
                            asm::instruction(asm, format_args!("mov {scratch}d, {src}"));
                        }
                        Width::Bits64 => unreachable!(),
                    }
                    asm::instruction(asm, format_args!("{opcode} {dst_register}, {scratch}"));
                } else {
                    asm::instruction(asm, format_args!("{opcode} {dst_register}, {src}"));
                }
            } else {
                let ir::Operand::TargetRegister(dst_register) = dst else {
                    return Err(String::from(
                        "Float-to-integer cast destination must be an integer register",
                    ));
                };
                if is_xmm_register(dst_register) {
                    return Err(String::from(
                        "Float-to-integer cast destination must be an integer register",
                    ));
                }
                let src_width = ir_operand_memory_width(operand, strings, stack)
                    .or(match &**operand {
                        ir::Operand::TargetRegister(_) => Some(MemoryWidth::F64),
                        _ => None,
                    })
                    .ok_or_else(|| {
                        String::from("Float-to-integer cast source must have a known width")
                    })?;
                let src = emit_ir_operand(operand, strings, label_name, stack)?;
                emit_float_to_integer_validation_x86(asm, &src, src_width, *width)?;
                let opcode = match src_width {
                    MemoryWidth::F32 => "cvttss2si",
                    MemoryWidth::F64 => "cvttsd2si",
                    _ => {
                        return Err(String::from(
                            "Float-to-integer cast source must be floating-point",
                        ));
                    }
                };
                let dst_width = register_width(dst_register).ok_or_else(|| {
                    String::from("Float-to-integer cast destination must be an integer register")
                })?;
                let unsigned =
                    matches!(width, MemoryWidth::U8 | MemoryWidth::U16 | MemoryWidth::U32);
                if matches!(width, MemoryWidth::U64 | MemoryWidth::Ptr) {
                    emit_float_to_unsigned_u64_cast(asm, dst_register, &src, src_width)?;
                    return Ok(());
                }
                if matches!(dst_width, Width::Bits8 | Width::Bits16) {
                    let scratch = if same_register_family(dst_register, "r11") {
                        "r10"
                    } else {
                        "r11"
                    };
                    let conversion_register = if unsigned {
                        scratch
                    } else {
                        &format!("{scratch}d")
                    };
                    asm::instruction(asm, format_args!("{opcode} {conversion_register}, {src}"));
                    let scratch = register_alias(scratch, dst_width)?;
                    asm::instruction(asm, format_args!("mov {dst_register}, {scratch}"));
                } else if unsigned && matches!(dst_width, Width::Bits32) {
                    let scratch = if same_register_family(dst_register, "r11") {
                        "r10"
                    } else {
                        "r11"
                    };
                    asm::instruction(asm, format_args!("{opcode} {scratch}, {src}"));
                    asm::instruction(asm, format_args!("mov {dst_register}, {scratch}d"));
                } else {
                    asm::instruction(asm, format_args!("{opcode} {dst_register}, {src}"));
                }
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

pub(super) fn emit_float_to_integer_validation_x86(
    asm: &mut String,
    src: &str,
    source_width: MemoryWidth,
    destination_width: MemoryWidth,
) -> Result<(), String> {
    let suffix = match source_width {
        MemoryWidth::F32 => "ss",
        MemoryWidth::F64 => "sd",
        _ => {
            return Err(String::from(
                "Float-to-integer cast source must be floating-point",
            ));
        }
    };
    let source_xmm = if src.starts_with("xmm15") {
        "xmm14"
    } else {
        "xmm15"
    };
    let threshold_xmm = if source_xmm == "xmm15" {
        "xmm14"
    } else {
        "xmm15"
    };
    let id = next_label_id();
    let invalid = format!(".L.__subsea.x86.invalid_cast_{id}");
    let done = format!(".L.__subsea.x86.valid_cast_{id}");
    let bits = destination_width.size() * 8;
    let unsigned = matches!(
        destination_width,
        MemoryWidth::U8 | MemoryWidth::U16 | MemoryWidth::U32 | MemoryWidth::U64 | MemoryWidth::Ptr
    );
    asm::push(asm, asm::Operand::Register(String::from("r10")));
    asm::instruction(asm, format_args!("mov{suffix} {source_xmm}, {src}"));
    if unsigned {
        asm::instruction(asm, format_args!("pxor {threshold_xmm}, {threshold_xmm}"));
        asm::instruction(
            asm,
            format_args!("ucomi{suffix} {source_xmm}, {threshold_xmm}"),
        );
        asm::branch(asm, "jp", asm::Operand::Address(invalid.clone()));
        asm::branch(asm, "jb", asm::Operand::Address(invalid.clone()));
    } else {
        let lower = x86_integer_cast_bound(bits, false, false)?;
        load_x86_float_constant(asm, threshold_xmm, source_width, lower);
        asm::instruction(
            asm,
            format_args!("ucomi{suffix} {source_xmm}, {threshold_xmm}"),
        );
        asm::branch(asm, "jp", asm::Operand::Address(invalid.clone()));
        asm::branch(asm, "jb", asm::Operand::Address(invalid.clone()));
    }
    let upper = x86_integer_cast_bound(bits, unsigned, true)?;
    load_x86_float_constant(asm, threshold_xmm, source_width, upper);
    asm::instruction(
        asm,
        format_args!("ucomi{suffix} {source_xmm}, {threshold_xmm}"),
    );
    asm::branch(asm, "jp", asm::Operand::Address(invalid.clone()));
    asm::branch(asm, "jae", asm::Operand::Address(invalid.clone()));
    asm::pop(asm, asm::Operand::Register(String::from("r10")));
    asm::branch(asm, "jmp", asm::Operand::Address(done.clone()));
    asm::label(asm, &invalid);
    asm::pop(asm, asm::Operand::Register(String::from("r10")));
    asm::instruction(asm, "ud2");
    asm::label(asm, &done);
    Ok(())
}

pub(super) fn x86_integer_cast_bound(
    bits: usize,
    unsigned: bool,
    upper: bool,
) -> Result<&'static str, String> {
    match (bits, unsigned, upper) {
        (8, false, false) => Ok("-128.0"),
        (8, false, true) => Ok("128.0"),
        (16, false, false) => Ok("-32768.0"),
        (16, false, true) => Ok("32768.0"),
        (32, false, false) => Ok("-2147483648.0"),
        (32, false, true) => Ok("2147483648.0"),
        (64, false, false) => Ok("-9223372036854775808.0"),
        (64, false, true) => Ok("9223372036854775808.0"),
        (8, true, true) => Ok("256.0"),
        (16, true, true) => Ok("65536.0"),
        (32, true, true) => Ok("4294967296.0"),
        (64, true, true) => Ok("18446744073709551616.0"),
        _ => Err(String::from("unsupported integer cast bound")),
    }
}

pub(super) fn load_x86_float_constant(
    asm: &mut String,
    register: &str,
    width: MemoryWidth,
    value: &str,
) {
    let immediate = match (width, value) {
        (MemoryWidth::F32, "-128.0") => "0xc3000000",
        (MemoryWidth::F32, "128.0") => "0x43000000",
        (MemoryWidth::F32, "-32768.0") => "0xc7000000",
        (MemoryWidth::F32, "32768.0") => "0x47000000",
        (MemoryWidth::F32, "-2147483648.0") => "0xcf000000",
        (MemoryWidth::F32, "2147483648.0") => "0x4f000000",
        (MemoryWidth::F32, "256.0") => "0x43800000",
        (MemoryWidth::F32, "65536.0") => "0x47800000",
        (MemoryWidth::F32, "4294967296.0") => "0x4f800000",
        (MemoryWidth::F64, "-128.0") => "0xc060000000000000",
        (MemoryWidth::F64, "128.0") => "0x4060000000000000",
        (MemoryWidth::F64, "-32768.0") => "0xc0e0000000000000",
        (MemoryWidth::F64, "32768.0") => "0x40e0000000000000",
        (MemoryWidth::F64, "-2147483648.0") => "0xc1e0000000000000",
        (MemoryWidth::F64, "2147483648.0") => "0x41e0000000000000",
        (MemoryWidth::F64, "256.0") => "0x4070000000000000",
        (MemoryWidth::F64, "65536.0") => "0x40f0000000000000",
        (MemoryWidth::F64, "4294967296.0") => "0x41f0000000000000",
        (MemoryWidth::F64, "-9223372036854775808.0") => "0xc3e0000000000000",
        (MemoryWidth::F64, "9223372036854775808.0") => "0x43e0000000000000",
        (MemoryWidth::F64, "18446744073709551616.0") => "0x43f0000000000000",
        (MemoryWidth::F32, "-9223372036854775808.0") => "0xdf000000",
        (MemoryWidth::F32, "9223372036854775808.0") => "0x5f000000",
        (MemoryWidth::F32, "18446744073709551616.0") => "0x5f800000",
        _ => "0",
    };
    asm::instruction(asm, format_args!("mov r10, {immediate}"));
    if width == MemoryWidth::F32 {
        asm::instruction(asm, format_args!("movd {register}, r10d"));
    } else {
        asm::instruction(asm, format_args!("movq {register}, r10"));
    }
}

pub(super) fn emit_unsigned_u64_to_float_cast(
    asm: &mut String,
    dst: &str,
    src: &str,
    width: MemoryWidth,
    operand: &ir::Operand,
) -> Result<(), String> {
    let value = match operand {
        ir::Operand::TargetRegister(register) => register.as_str(),
        _ => "r11",
    };
    let work = if same_register_family(value, "r10") {
        "r11"
    } else {
        "r10"
    };
    if !matches!(operand, ir::Operand::TargetRegister(_)) {
        asm::instruction(asm, format_args!("mov {value}, {src}"));
    }
    let constant_xmm = if dst == "xmm15" { "xmm14" } else { "xmm15" };
    let id = next_label_id();
    let signed_label = format!(".L.__subsea.x86.cast_signed_{id}");
    let done_label = format!(".L.__subsea.x86.cast_done_{id}");
    let convert = match width {
        MemoryWidth::F32 => "cvtsi2ss",
        MemoryWidth::F64 => "cvtsi2sd",
        _ => {
            return Err(String::from(
                "Integer-to-float cast destination must be floating-point",
            ));
        }
    };
    let (add, move_constant, constant) = match width {
        MemoryWidth::F32 => ("addss", "movd", "0x3f800000"),
        MemoryWidth::F64 => ("addsd", "movq", "0x3ff0000000000000"),
        _ => unreachable!(),
    };
    asm::instruction(asm, format_args!("test {value}, {value}"));
    asm::branch(asm, "jns", asm::Operand::Address(signed_label.clone()));
    asm::instruction(asm, format_args!("mov {work}, {value}"));
    asm::instruction(asm, format_args!("shr {work}, 1"));
    asm::instruction(asm, format_args!("{convert} {dst}, {work}"));
    asm::instruction(asm, format_args!("{add} {dst}, {dst}"));
    asm::instruction(asm, format_args!("test {value}, 1"));
    asm::branch(asm, "jz", asm::Operand::Address(done_label.clone()));
    asm::instruction(asm, format_args!("mov {work}, {constant}"));
    asm::instruction(asm, format_args!("{move_constant} {constant_xmm}, {work}"));
    asm::instruction(asm, format_args!("{add} {dst}, {constant_xmm}"));
    asm::branch(asm, "jmp", asm::Operand::Address(done_label.clone()));
    asm::label(asm, &signed_label);
    asm::instruction(asm, format_args!("{convert} {dst}, {value}"));
    asm::label(asm, &done_label);
    Ok(())
}

pub(super) fn emit_float_to_unsigned_u64_cast(
    asm: &mut String,
    dst: &str,
    src: &str,
    width: MemoryWidth,
) -> Result<(), String> {
    let source_xmm = if src.starts_with("xmm15") {
        "xmm14"
    } else {
        "xmm15"
    };
    let threshold_xmm = if source_xmm == "xmm15" {
        "xmm14"
    } else {
        "xmm15"
    };
    let scratch = if same_register_family(dst, "r10") {
        "r11"
    } else {
        "r10"
    };
    let (move_source, move_constant, compare, subtract, convert, threshold, high_bit) = match width
    {
        MemoryWidth::F32 => (
            "movss",
            "movd",
            "ucomiss",
            "subss",
            "cvttss2si",
            "0x5f000000",
            "0x8000000000000000",
        ),
        MemoryWidth::F64 => (
            "movsd",
            "movq",
            "ucomisd",
            "subsd",
            "cvttsd2si",
            "0x43e0000000000000",
            "0x8000000000000000",
        ),
        _ => {
            return Err(String::from(
                "Float-to-integer cast source must be floating-point",
            ));
        }
    };
    let id = next_label_id();
    let signed_label = format!(".L.__subsea.x86.cast_signed_{id}");
    let done_label = format!(".L.__subsea.x86.cast_done_{id}");
    asm::instruction(asm, format_args!("{move_source} {source_xmm}, {src}"));
    asm::instruction(asm, format_args!("mov {scratch}, {threshold}"));
    asm::instruction(
        asm,
        format_args!("{move_constant} {threshold_xmm}, {scratch}"),
    );
    asm::instruction(asm, format_args!("{compare} {source_xmm}, {threshold_xmm}"));
    asm::branch(asm, "jb", asm::Operand::Address(signed_label.clone()));
    asm::instruction(
        asm,
        format_args!("{subtract} {source_xmm}, {threshold_xmm}"),
    );
    asm::instruction(asm, format_args!("{convert} {dst}, {source_xmm}"));
    asm::instruction(asm, format_args!("mov {scratch}, {high_bit}"));
    asm::instruction(asm, format_args!("or {dst}, {scratch}"));
    asm::branch(asm, "jmp", asm::Operand::Address(done_label.clone()));
    asm::label(asm, &signed_label);
    asm::instruction(asm, format_args!("{convert} {dst}, {source_xmm}"));
    asm::label(asm, &done_label);
    Ok(())
}

pub(super) fn validate_ir_address_copy_dst(dst: &ir::Operand) -> Result<(), String> {
    let ir::Operand::TargetRegister(register) = dst else {
        return Err(String::from(
            "Address-of labels can only be copied into registers for now",
        ));
    };
    if is_xmm_register(register) {
        return Err(String::from(
            "Address-of labels can only be copied into 64-bit integer registers",
        ));
    }
    match register_width(register) {
        Some(Width::Bits64) => Ok(()),
        Some(width) => Err(format!(
            "Address-of labels can only be copied into 64-bit registers, found {}-bit register",
            width.bits()
        )),
        None => Err(String::from(
            "Address-of labels can only be copied into 64-bit registers",
        )),
    }
}

pub(super) fn emit_ir_binary_value_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    op: MathOp,
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if op == MathOp::Power {
        return emit_ir_power_assignment(asm, dst, lhs, rhs, strings, label_name, stack);
    }
    if integer_op_can_be_float(op)
        && (ir_binary_may_be_float(lhs, rhs)
            || ir_operand_is_float(lhs, strings, label_name, stack)
            || ir_operand_is_float(rhs, strings, label_name, stack))
    {
        let width = match resolve_ir_float_binary_width(lhs, rhs, strings, label_name, stack) {
            Ok(Some(width)) => width,
            Ok(None) => unreachable!(),
            Err(_) => {
                return Err(format!(
                    "Floating-point arithmetic width is ambiguous; use f32{} or f64{}",
                    math_op_symbol(op),
                    math_op_symbol(op)
                ));
            }
        };
        return emit_ir_float_binary_assignment(
            asm,
            dst,
            width,
            float_math_op_from_integer_op(op),
            lhs,
            rhs,
            strings,
            label_name,
            stack,
        )
        .map_err(|error| {
            if error == "Floating-point arithmetic width is ambiguous; use f32 or f64" {
                format!(
                    "Floating-point arithmetic width is ambiguous; use f32{} or f64{}",
                    math_op_symbol(op),
                    math_op_symbol(op)
                )
            } else {
                error
            }
        });
    }
    validate_ir_integer_binary_assignment(dst, op, lhs, rhs, strings, label_name, stack)?;
    emit_ir_integer_binary_assignment(asm, dst, op, lhs, rhs, strings, label_name, stack)
}

pub(super) fn emit_ir_bitwise_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    op: BitwiseUnaryOp,
    src: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if ir_operand_is_float(dst, strings, label_name, stack)
        || ir_operand_is_float(src, strings, label_name, stack)
    {
        return Err(format!(
            "{} does not support floating-point operands yet",
            bitwise_unary_opcode(op)
        ));
    }
    validate_ir_copy_assignment(src, dst, strings, label_name, stack)?;
    emit_ir_copy_instruction(asm, src, dst, strings, label_name, stack)?;
    let dst = emit_ir_operand(dst, strings, label_name, stack)?;
    asm::instruction(asm, format_args!("{} {}", bitwise_unary_opcode(op), dst));
    Ok(())
}

pub(super) fn ir_float_width(
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<MemoryWidth, String> {
    let width =
        [lhs, rhs].into_iter().find_map(|operand| match operand {
            ir::Operand::FloatLiteral(value) => strings
                .float_literals
                .iter()
                .find(|((label, _, literal), _)| label == label_name && literal == value)
                .map(|((_, width, _), _)| *width),
            ir::Operand::Name(name) => stack_scalar_slot(stack, name)
                .map(|(_, width)| width)
                .filter(|width| width.is_float())
                .or_else(|| {
                    strings
                        .float_bindings
                        .get(&(label_name.to_owned(), name.clone()))
                        .map(|binding| binding.width)
                }),
            ir::Operand::Memory { address, width } => width
                .filter(|width| width.is_float())
                .or_else(|| match &address.first {
                    ir::AddressTerm::Name(name) => strings
                        .memory_widths
                        .get(name)
                        .copied()
                        .filter(|width| width.is_float()),
                    _ => None,
                }),
            _ => None,
        });
    width.ok_or_else(|| {
        let _ = stack;
        String::from("Floating-point arithmetic width is ambiguous; use f32 or f64")
    })
}

pub(super) fn resolve_ir_float_binary_width(
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<Option<MemoryWidth>, String> {
    if !ir_binary_may_be_float(lhs, rhs)
        && !ir_operand_is_float(lhs, strings, label_name, stack)
        && !ir_operand_is_float(rhs, strings, label_name, stack)
    {
        return Ok(None);
    }
    Ok(Some(ir_float_width(lhs, rhs, strings, label_name, stack)?))
}

pub(super) fn emit_ir_expression_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    op: ExprOp,
    lhs: &ir::Value,
    rhs: &ir::Value,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    validate_ir_expression(lhs, strings, label_name, stack)?;
    validate_ir_expression(rhs, strings, label_name, stack)?;
    let target = match dst {
        ir::Operand::TargetRegister(name) if !is_xmm_register(name) => dst.clone(),
        _ => ir::Operand::TargetRegister(ir_expression_temp_register(dst, lhs, rhs, 0)?),
    };
    emit_ir_expression_to_register(asm, &target, op, lhs, rhs, strings, label_name, stack, 0)?;
    if target != *dst {
        emit_ir_copy_instruction(asm, &target, dst, strings, label_name, stack)?;
    }
    Ok(())
}

pub(super) fn scratch_reg_bit(name: &str) -> u8 {
    match register_family(name) {
        Some("r10") => 1 << 0,
        Some("r11") => 1 << 1,
        Some("r8") => 1 << 2,
        Some("r9") => 1 << 3,
        _ => 0,
    }
}

pub(super) fn fold_ir_expression_const(
    op: ExprOp,
    lhs: &ir::Value,
    rhs: &ir::Value,
    strings: &StringTable,
    label_name: &str,
) -> Option<i128> {
    lower::fold_integer_expression(op, lhs, rhs, &|operand| {
        ir_operand_immediate_value(operand, strings, label_name)
    })
}

pub(super) fn emit_ir_expression_to_register(
    asm: &mut String,
    dst: &ir::Operand,
    op: ExprOp,
    lhs: &ir::Value,
    rhs: &ir::Value,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    reserved: u8,
) -> Result<(), String> {
    let ir::Operand::TargetRegister(register) = dst else {
        return Err(String::from(
            "Expression destination must be an integer register",
        ));
    };
    if is_xmm_register(register) {
        return Err(String::from(
            "Expression destination must be an integer register",
        ));
    }

    if register_width(register) == Some(Width::Bits64) {
        if let Some(folded) = fold_ir_expression_const(op, lhs, rhs, strings, label_name) {
            let imm = ir::Operand::Immediate(folded);
            validate_ir_copy_assignment(&imm, dst, strings, label_name, stack)?;
            return emit_ir_copy_instruction(asm, &imm, dst, strings, label_name, stack);
        }
    }

    if matches!(op, ExprOp::Power | ExprOp::Math(MathOp::Power)) {
        let ir::Value::Operand(base) = lhs else {
            return Err(String::from("Power base must be an operand"));
        };
        let ir::Value::Operand(exponent) = rhs else {
            return Err(String::from("Power exponent must be an operand"));
        };
        return emit_ir_power_operation(asm, dst, base, exponent, strings, label_name, stack);
    }

    if matches!(op, ExprOp::Divide { .. } | ExprOp::Modulo { .. }) {
        let rhs_operand = if let ir::Value::Operand(operand) = rhs {
            operand.clone()
        } else {
            let temp_name = ir_expression_temp_register(dst, lhs, rhs, reserved)?;
            let temp = ir::Operand::TargetRegister(temp_name);
            emit_ir_expression_value(asm, &temp, rhs, strings, label_name, stack, reserved)?;
            temp
        };
        return match op {
            ExprOp::Divide { signed } => emit_ir_division_from_accumulator(
                asm,
                signed,
                false,
                lhs,
                &rhs_operand,
                dst,
                strings,
                label_name,
                stack,
                reserved,
            ),
            ExprOp::Modulo { signed } => emit_ir_division_from_accumulator(
                asm,
                signed,
                true,
                lhs,
                &rhs_operand,
                dst,
                strings,
                label_name,
                stack,
                reserved,
            ),
            _ => unreachable!(),
        };
    }

    let (rhs_temp, lhs_reserved) = if ir_value_uses_register_family(rhs, register) {
        let temp_name = ir_expression_temp_register(dst, lhs, rhs, reserved)?;
        let temp_bit = scratch_reg_bit(&temp_name);
        let temp = ir::Operand::TargetRegister(temp_name);
        emit_ir_expression_value(asm, &temp, rhs, strings, label_name, stack, reserved)?;
        (Some(temp), reserved | temp_bit)
    } else {
        (None, reserved)
    };
    emit_ir_expression_value(asm, dst, lhs, strings, label_name, stack, lhs_reserved)?;
    let rhs_operand = if let Some(temp) = rhs_temp {
        temp
    } else if let ir::Value::Operand(operand) = rhs {
        operand.clone()
    } else {
        let rhs_reserved = reserved | scratch_reg_bit(register);
        let temp_name = ir_expression_temp_register(dst, lhs, rhs, rhs_reserved)?;
        let temp = ir::Operand::TargetRegister(temp_name);
        emit_ir_expression_value(asm, &temp, rhs, strings, label_name, stack, rhs_reserved)?;
        temp
    };

    match op {
        ExprOp::Math(op) => {
            emit_ir_integer_math_instruction(asm, op, &rhs_operand, dst, strings, label_name, stack)
        }
        ExprOp::Divide { signed } => emit_ir_division_from_accumulator(
            asm,
            signed,
            false,
            lhs,
            &rhs_operand,
            dst,
            strings,
            label_name,
            stack,
            reserved,
        ),
        ExprOp::Modulo { signed } => emit_ir_division_from_accumulator(
            asm,
            signed,
            true,
            lhs,
            &rhs_operand,
            dst,
            strings,
            label_name,
            stack,
            reserved,
        ),
        ExprOp::Power => unreachable!(),
    }
}

pub(super) fn emit_ir_expression_value(
    asm: &mut String,
    dst: &ir::Operand,
    value: &ir::Value,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    reserved: u8,
) -> Result<(), String> {
    match value {
        ir::Value::Operand(operand) => {
            validate_ir_copy_assignment(operand, dst, strings, label_name, stack)?;
            emit_ir_copy_instruction(asm, operand, dst, strings, label_name, stack)
        }
        ir::Value::Expression { op, lhs, rhs } => emit_ir_expression_to_register(
            asm, dst, *op, lhs, rhs, strings, label_name, stack, reserved,
        ),
        _ => Err(String::from("Arithmetic expressions must contain operands")),
    }
}

pub(super) fn validate_ir_expression(
    value: &ir::Value,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    match value {
        ir::Value::Operand(operand) => {
            if ir_operand_is_float(operand, strings, label_name, stack) {
                return Err(String::from(
                    "Arithmetic expressions do not support floating-point operands yet",
                ));
            }
            if matches!(operand, ir::Operand::FloatLiteral(_)) {
                return Err(String::from(
                    "Arithmetic expressions do not support floating-point operands yet",
                ));
            }
            if matches!(operand, ir::Operand::Pointer(_) | ir::Operand::AddressOf(_)) {
                return Err(String::from(
                    "Arithmetic expressions cannot use address-of operands",
                ));
            }
            Ok(())
        }
        ir::Value::Expression { lhs, rhs, .. } => {
            validate_ir_expression(lhs, strings, label_name, stack)?;
            validate_ir_expression(rhs, strings, label_name, stack)
        }
        _ => Err(String::from("Arithmetic expressions must contain operands")),
    }
}

pub(super) fn ir_value_uses_register_family(value: &ir::Value, register: &str) -> bool {
    match value {
        ir::Value::Operand(operand) => ir_operand_uses_register_family(operand, register),
        ir::Value::Expression { lhs, rhs, .. } => {
            ir_value_uses_register_family(lhs, register)
                || ir_value_uses_register_family(rhs, register)
        }
        _ => false,
    }
}

pub(super) fn ir_expression_temp_register(
    dst: &ir::Operand,
    lhs: &ir::Value,
    rhs: &ir::Value,
    reserved: u8,
) -> Result<String, String> {
    for (idx, register) in ["r10", "r11", "r8", "r9"].into_iter().enumerate() {
        if (reserved & (1 << idx)) == 0
            && !ir_operand_uses_register_family(dst, register)
            && !ir_value_uses_register_family(lhs, register)
            && !ir_value_uses_register_family(rhs, register)
        {
            return Ok(register.to_owned());
        }
    }
    Err(String::from(
        "Arithmetic expression has no available temporary register",
    ))
}

pub(super) fn emit_ir_division_from_accumulator(
    asm: &mut String,
    signed: bool,
    remainder: bool,
    lhs: &ir::Value,
    rhs: &ir::Operand,
    dst: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    reserved: u8,
) -> Result<(), String> {
    let ir::Value::Operand(lhs) = lhs else {
        return Err(String::from("Division left operand must be an operand"));
    };
    validate_ir_copy_assignment(
        lhs,
        &ir::Operand::TargetRegister(String::from("rax")),
        strings,
        label_name,
        stack,
    )?;
    let divisor = if matches!(rhs, ir::Operand::Immediate(_))
        || ir_operand_uses_register_family(rhs, "rax")
        || ir_operand_uses_register_family(rhs, "rdx")
    {
        let temp = ir_expression_temp_register(
            &ir::Operand::TargetRegister(String::from("rax")),
            &ir::Value::Operand(lhs.clone()),
            &ir::Value::Operand(rhs.clone()),
            reserved,
        )?;
        let temp = ir::Operand::TargetRegister(temp);
        emit_ir_copy_instruction(asm, rhs, &temp, strings, label_name, stack)?;
        temp
    } else {
        rhs.clone()
    };
    emit_ir_copy_instruction(
        asm,
        lhs,
        &ir::Operand::TargetRegister(String::from("rax")),
        strings,
        label_name,
        stack,
    )?;
    asm::prepare_division(asm, signed);
    let divisor = emit_ir_operand(&divisor, strings, label_name, stack)?;
    asm::divide(
        asm,
        division_opcode(signed).to_owned(),
        asm::Operand::Address(divisor),
    );
    let result = ir::Operand::TargetRegister(if remainder { "rdx" } else { "rax" }.to_owned());
    if result != *dst {
        emit_ir_copy_instruction(asm, &result, dst, strings, label_name, stack)?;
    }
    Ok(())
}

pub(super) fn emit_ir_power_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    base: &ir::Operand,
    exponent: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    emit_ir_power_operation(asm, dst, base, exponent, strings, label_name, stack)
}

pub(super) fn emit_ir_power_operation(
    asm: &mut String,
    dst: &ir::Operand,
    base: &ir::Operand,
    exponent: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let ir::Operand::TargetRegister(register) = dst else {
        return Err(String::from("Power destination must be a register for now"));
    };
    if is_xmm_register(register) {
        return Err(String::from(
            "Power destination must be an integer register",
        ));
    }
    if register_width(register) != Some(Width::Bits64) {
        return Err(String::from(
            "Power destination must be a 64-bit integer register",
        ));
    }
    if ir_operand_is_float(base, strings, label_name, stack)
        || ir_operand_is_float(exponent, strings, label_name, stack)
    {
        return Err(String::from("Power exponent must be an integer operand"));
    }
    if matches!(base, ir::Operand::Pointer(_) | ir::Operand::AddressOf(_)) {
        return Err(String::from("Power base cannot be an address-of operand"));
    }
    if matches!(
        exponent,
        ir::Operand::Pointer(_) | ir::Operand::AddressOf(_)
    ) {
        return Err(String::from(
            "Power exponent cannot be an address-of operand",
        ));
    }
    if let Some(exp) = ir_operand_immediate_value(exponent, strings, label_name) {
        if exp < 0 {
            return Err(String::from("Power exponent must be non-negative"));
        }
        if let Some(base_val) = ir_operand_immediate_value(base, strings, label_name) {
            if let Some(folded) = lower::fold_integer_power(base_val, exp) {
                return emit_ir_copy_instruction(
                    asm,
                    &ir::Operand::Immediate(folded),
                    dst,
                    strings,
                    label_name,
                    stack,
                );
            }
        }
        match exp {
            0 => {
                asm::instruction(asm, format_args!("mov {register}, 1"));
                return Ok(());
            }
            1 => {
                validate_ir_copy_assignment(base, dst, strings, label_name, stack)?;
                return emit_ir_copy_instruction(asm, base, dst, strings, label_name, stack);
            }
            2 => {
                validate_ir_copy_assignment(base, dst, strings, label_name, stack)?;
                emit_ir_copy_instruction(asm, base, dst, strings, label_name, stack)?;
                asm::instruction(asm, format_args!("imul {register}, {register}"));
                return Ok(());
            }
            3 => {
                if let ir::Operand::TargetRegister(base_reg) = base {
                    if register_width(base_reg) == Some(Width::Bits64)
                        && !same_register_family(base_reg, register)
                    {
                        asm::instruction(asm, format_args!("mov {register}, {base_reg}"));
                        asm::instruction(asm, format_args!("imul {register}, {register}"));
                        asm::instruction(asm, format_args!("imul {register}, {base_reg}"));
                        return Ok(());
                    }
                }
            }
            _ => {}
        }
    }
    if ir_operand_uses_register_family(dst, "r10") || ir_operand_uses_register_family(dst, "r11") {
        return Err(String::from(
            "Power destination cannot use r10 or r11 because they are scratch registers",
        ));
    }
    let exponent_r10 = ir_operand_uses_register_family(exponent, "r10");
    let base_r11 = matches!(base, ir::Operand::Memory { address, .. } if ir_address_uses_register_family(address, &|name| same_register_family(name, "r11")));
    if exponent_r10 && base_r11 {
        return Err(String::from(
            "Power cannot use r10 in the exponent and r11 in the base address because both are scratch registers",
        ));
    }
    if exponent_r10 {
        emit_ir_power_exponent_load(asm, exponent, strings, label_name, stack)?;
        emit_ir_copy_instruction(
            asm,
            base,
            &ir::Operand::TargetRegister("r10".to_owned()),
            strings,
            label_name,
            stack,
        )?;
    } else {
        emit_ir_copy_instruction(
            asm,
            base,
            &ir::Operand::TargetRegister("r10".to_owned()),
            strings,
            label_name,
            stack,
        )?;
        emit_ir_power_exponent_load(asm, exponent, strings, label_name, stack)?;
    }
    let id = next_label_id();
    let loop_label = format!(".L.__subsea.{label_name}.pow_{id}_loop");
    let skip_label = format!(".L.__subsea.{label_name}.pow_{id}_skip_mul");
    let done_label = format!(".L.__subsea.{label_name}.pow_{id}_done");
    asm::instruction(asm, format_args!("mov {register}, 1"));
    asm::label(asm, &loop_label);
    asm::instruction(asm, "test r11, r11");
    asm::branch(asm, "je", asm::Operand::Address(done_label.clone()));
    asm::instruction(asm, "test r11, 1");
    asm::branch(asm, "je", asm::Operand::Address(skip_label.clone()));
    asm::instruction(asm, format_args!("imul {register}, r10"));
    asm::label(asm, &skip_label);
    asm::instruction(asm, "imul r10, r10");
    asm::instruction(asm, "shr r11, 1");
    asm::jump(asm, asm::Operand::Address(loop_label));
    asm::label(asm, &done_label);
    Ok(())
}

pub(super) fn emit_ir_power_exponent_load(
    asm: &mut String,
    exponent: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if let Some(value) = ir_operand_immediate_value(exponent, strings, label_name) {
        validate_immediate_range(value, ImmediateDestination::Register(Width::Bits64))?;
        asm::instruction(asm, format_args!("mov r11, {value}"));
        return Ok(());
    }
    if ir_operand_uses_high_byte(exponent) {
        return Err(String::from(
            "Power exponent cannot use high-byte registers ah, bh, ch, or dh",
        ));
    }
    let width = ir_operand_width(exponent, strings, label_name, stack)
        .ok_or_else(|| String::from("Power exponent must be an integer operand"))?;
    let exponent = emit_ir_operand(exponent, strings, label_name, stack)?;
    match width {
        Width::Bits64 => asm::instruction(asm, format_args!("mov r11, {exponent}")),
        Width::Bits32 => asm::instruction(asm, format_args!("mov r11d, {exponent}")),
        Width::Bits16 | Width::Bits8 => {
            asm::instruction(asm, format_args!("movzx r11, {exponent}"))
        }
    }
    Ok(())
}

pub(super) fn emit_ir_string_bytes_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    value: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let ir::Operand::Memory { address, width } = dst else {
        return Err(String::from(
            "String byte assignment destination must be a memory operand",
        ));
    };

    if width.is_some() {
        return Err(String::from(
            "String byte assignment destination cannot specify a memory width",
        ));
    }

    let base = emit_ir_address(address, stack);
    let bytes = value.as_bytes();
    let mut index = 0;
    while index + 4 <= bytes.len() {
        let word = u32::from_le_bytes([
            bytes[index],
            bytes[index + 1],
            bytes[index + 2],
            bytes[index + 3],
        ]);
        let address = if index == 0 {
            base.clone()
        } else {
            format!("{base} + {index}")
        };
        asm::instruction(asm, format_args!("mov dword ptr [{address}], {word}"));
        index += 4;
    }
    while index < bytes.len() {
        let byte = bytes[index];
        let address = if index == 0 {
            base.clone()
        } else {
            format!("{base} + {index}")
        };
        asm::instruction(asm, format_args!("mov byte ptr [{address}], {byte}"));
        index += 1;
    }

    Ok(())
}

pub(super) fn validate_ir_copy_assignment(
    src: &ir::Operand,
    dst: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if matches!(
        dst,
        ir::Operand::Immediate(_)
            | ir::Operand::Pointer(_)
            | ir::Operand::AddressOf(_)
            | ir::Operand::StringProperty { .. }
            | ir::Operand::Converted { .. }
            | ir::Operand::Cast { .. }
    ) || matches!(dst, ir::Operand::Name(name) if stack_scalar_slot(stack, name).is_none())
    {
        return Err(String::from(
            "mov destination must be a register or memory operand",
        ));
    }

    if matches!(src, ir::Operand::Pointer(_) | ir::Operand::AddressOf(_)) {
        return Err(String::from("mov source cannot be an address-of operand"));
    }
    if matches!(
        src,
        ir::Operand::Converted { .. } | ir::Operand::Cast { .. }
    ) {
        return Err(String::from("mov source cannot use conversion here"));
    }
    if matches!(src, ir::Operand::FloatLiteral(_)) || matches!(dst, ir::Operand::FloatLiteral(_)) {
        return Err(String::from(
            "mov cannot use floating-point literal operands",
        ));
    }
    if ir_operand_is_memory(src, stack) && ir_operand_is_memory(dst, stack) {
        return Err(String::from(
            "mov cannot use memory for both source and destination",
        ));
    }
    if ir_operand_is_float(src, strings, label_name, stack)
        != ir_operand_is_float(dst, strings, label_name, stack)
    {
        return Err(if ir_operand_is_float(src, strings, label_name, stack) {
            String::from(
                "Floating-point memory operands require an XMM register source or destination",
            )
        } else {
            String::from(
                "XMM moves require one XMM register and one explicitly f32 or f64 memory operand",
            )
        });
    }
    if ir_operand_uses_high_byte(src) && ir_operand_uses_extended(dst) {
        return Err(String::from(
            "mov cannot combine high-byte registers ah, bh, ch, or dh with extended registers",
        ));
    }
    if ir_operand_uses_high_byte(dst) && ir_operand_uses_extended(src) {
        return Err(String::from(
            "mov cannot combine high-byte registers ah, bh, ch, or dh with extended registers",
        ));
    }

    match (
        ir_operand_width(src, strings, label_name, stack),
        ir_operand_width(dst, strings, label_name, stack),
    ) {
        (Some(src_width), Some(dst_width)) if src_width != dst_width => {
            if src_width.bits() < dst_width.bits() {
                return Err(format!(
                    "Cannot use {}-bit source with {}-bit destination. Use ::zx or ::sx to explicitly extend the source width.",
                    src_width.bits(),
                    dst_width.bits()
                ));
            } else if src_width.bits() > dst_width.bits()
                && matches!(src, ir::Operand::TargetRegister(_))
            {
                // Register and explicit-memory destinations use the source's
                // narrow alias for the same truncating move as the AST backend.
            } else {
                return Err(format!(
                    "Cannot use {}-bit source with {}-bit destination",
                    src_width.bits(),
                    dst_width.bits()
                ));
            }
        }
        _ => {}
    }
    if let Some(value) = ir_operand_immediate_value(src, strings, label_name) {
        if matches!(dst, ir::Operand::Memory { width: None, .. })
            && ir_operand_memory_width(dst, strings, stack).is_none()
        {
            return Err(String::from(
                "Cannot assign an immediate value directly into memory without an explicit width",
            ));
        }
        if let Some(width) = ir_operand_memory_width(dst, strings, stack) {
            validate_immediate_range(value, ImmediateDestination::Memory(width))?;
        } else if let Some(width) = ir_operand_width(dst, strings, label_name, stack) {
            validate_immediate_range(value, ImmediateDestination::Register(width))?;
        }
    }

    // Force the same binding/address diagnostics as the IR emitter before it
    // produces assembly, without rebuilding an AST operand.
    let _ = ir_machine_operand(src, strings, label_name, stack)?;
    let _ = ir_machine_operand(dst, strings, label_name, stack)?;
    Ok(())
}

pub(super) fn validate_ir_integer_binary_assignment(
    dst: &ir::Operand,
    op: MathOp,
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if is_shift_math_op(op)
        && !matches!(rhs, ir::Operand::Immediate(_))
        && !matches!(rhs, ir::Operand::TargetRegister(name) if name == "cl")
    {
        return Err(format!(
            "{} count must be an immediate value or cl, found {}",
            integer_math_opcode(op),
            match rhs {
                ir::Operand::TargetRegister(name) => format!("register {name}"),
                _ => String::from("operand"),
            }
        ));
    }
    if lhs == dst {
        return if is_shift_math_op(op) {
            let _ = ir_machine_operand(rhs, strings, label_name, stack)?;
            Ok(())
        } else {
            validate_ir_copy_assignment(rhs, dst, strings, label_name, stack)
        };
    }
    if rhs == dst {
        if is_commutative_math_op(op) {
            return validate_ir_copy_assignment(lhs, dst, strings, label_name, stack);
        }
        if op == MathOp::Subtract {
            return validate_ir_copy_assignment(lhs, dst, strings, label_name, stack);
        }
        return Err(format!(
            "Binary assignment destination cannot also be the right operand for {}",
            math_op_symbol(op)
        ));
    }

    if dst != lhs && dst != rhs && ir_operand_address_uses_register_family(rhs, dst) {
        let name = match dst {
            ir::Operand::TargetRegister(name) => name,
            _ => "destination",
        };
        return Err(format!(
            "Binary assignment destination {name} cannot be used in the right operand address"
        ));
    }

    validate_ir_copy_assignment(lhs, dst, strings, label_name, stack)?;
    if is_shift_math_op(op) {
        let _ = ir_machine_operand(rhs, strings, label_name, stack)?;
        Ok(())
    } else {
        validate_ir_copy_assignment(rhs, dst, strings, label_name, stack)
    }
}

pub(super) fn ir_operand_is_memory(operand: &ir::Operand, stack: &StackFrame) -> bool {
    matches!(operand, ir::Operand::Memory { .. })
        || matches!(operand, ir::Operand::Name(name) if stack_scalar_slot(stack, name).is_some())
}

pub(super) fn ir_operand_width(
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Option<Width> {
    match operand {
        ir::Operand::TargetRegister(name) => register_width(name),
        ir::Operand::Name(name) => stack_scalar_slot(stack, name)
            .map(|(_, width)| memory_width_bits(width))
            .or_else(|| {
                strings
                    .integers
                    .get(&(label_name.to_owned(), name.clone()))
                    .and_then(|binding| binding.width.map(memory_width_bits))
            }),
        ir::Operand::Memory { address, width } => {
            width
                .map(memory_width_bits)
                .or_else(|| match &address.first {
                    ir::AddressTerm::Name(name) => strings
                        .memory_widths
                        .get(name)
                        .map(|width| memory_width_bits(*width)),
                    _ => None,
                })
        }
        ir::Operand::StringProperty { .. } => Some(Width::Bits64),
        _ => None,
    }
}

pub(super) fn ir_operand_address_uses_register_family(
    operand: &ir::Operand,
    dst: &ir::Operand,
) -> bool {
    let ir::Operand::TargetRegister(dst) = dst else {
        return false;
    };
    match operand {
        ir::Operand::Memory { address, .. } | ir::Operand::AddressOf(address) => {
            ir_address_uses_register_family(address, &|register| {
                same_register_family(register, dst)
            })
        }
        _ => false,
    }
}

pub(super) fn ir_operand_memory_width(
    operand: &ir::Operand,
    strings: &StringTable,
    stack: &StackFrame,
) -> Option<MemoryWidth> {
    match operand {
        ir::Operand::Memory {
            width: Some(width), ..
        } => Some(*width),
        ir::Operand::Memory {
            address,
            width: None,
        } => match &address.first {
            ir::AddressTerm::Name(name) => strings.memory_widths.get(name).copied(),
            _ => None,
        },
        ir::Operand::Name(name) => stack_scalar_slot(stack, name).map(|(_, width)| width),
        _ => None,
    }
}

pub(super) fn ir_operand_immediate_value(
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
) -> Option<i128> {
    match operand {
        ir::Operand::Immediate(value) => Some(*value),
        ir::Operand::Name(name) => strings
            .integers
            .get(&(label_name.to_owned(), name.clone()))
            .map(|binding| binding.value),
        _ => None,
    }
}

pub(super) fn ir_operand_is_float(
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> bool {
    match operand {
        ir::Operand::TargetRegister(name) => is_xmm_register(name),
        ir::Operand::FloatLiteral(_) => true,
        ir::Operand::Memory { address, width } => {
            width.is_some_and(MemoryWidth::is_float)
                || matches!(&address.first, ir::AddressTerm::Name(name)
                if strings
                    .memory_widths
                    .get(name)
                    .is_some_and(|width| width.is_float()))
        }
        ir::Operand::Name(name) => {
            stack_scalar_slot(stack, name).is_some_and(|(_, width)| width.is_float())
                || strings
                    .float_bindings
                    .contains_key(&(label_name.to_owned(), name.clone()))
        }
        _ => false,
    }
}

pub(super) fn ir_operand_uses_high_byte(operand: &ir::Operand) -> bool {
    matches!(operand, ir::Operand::TargetRegister(name) if is_high_byte_register(name))
        || matches!(operand, ir::Operand::Memory { address, .. } if ir_address_uses_register(address, is_high_byte_register))
}

pub(super) fn ir_operand_uses_extended(operand: &ir::Operand) -> bool {
    matches!(operand, ir::Operand::TargetRegister(name) if is_extended_register(name))
        || matches!(operand, ir::Operand::Memory { address, .. } if ir_address_uses_register(address, is_extended_register))
}

pub(super) fn ir_address_uses_register(address: &ir::Address, predicate: fn(&str) -> bool) -> bool {
    let uses_register = |term: &ir::AddressTerm| match term {
        ir::AddressTerm::TargetRegister(name)
        | ir::AddressTerm::ScaledTargetRegister { register: name, .. } => predicate(name),
        _ => false,
    };
    uses_register(&address.first) || address.rest.iter().any(|(_, term)| uses_register(term))
}

pub(super) fn emit_ir_float_binary_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    width: MemoryWidth,
    op: FloatMathOp,
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    validate_float_width(width)?;

    let ir::Operand::TargetRegister(dst_register) = dst else {
        return Err(String::from(
            "Floating-point arithmetic destination must be an XMM register",
        ));
    };
    if !is_xmm_register(dst_register) {
        return Err(String::from(
            "Floating-point arithmetic destination must be an XMM register",
        ));
    }

    validate_ir_float_math_operand(
        "Floating-point arithmetic left operand",
        lhs,
        width,
        strings,
        label_name,
        stack,
    )?;
    validate_ir_float_math_operand(
        "Floating-point arithmetic right operand",
        rhs,
        width,
        strings,
        label_name,
        stack,
    )?;

    if lhs != dst {
        let lhs = emit_ir_float_operand(lhs, width, strings, label_name, stack)?;
        asm::float_move(
            asm,
            x86_float_move_opcode(width)?.to_owned(),
            asm::Operand::Register(dst_register.clone()),
            asm::Operand::Address(lhs),
        );
    }

    if rhs == dst && !matches!(op, FloatMathOp::Add | FloatMathOp::Multiply) {
        return Err(String::from(
            "Non-commutative floating-point assignment destination cannot also be the right operand",
        ));
    }

    let rhs = if rhs == dst {
        emit_ir_float_operand(lhs, width, strings, label_name, stack)?
    } else {
        emit_ir_float_operand(rhs, width, strings, label_name, stack)?
    };
    asm::float_binary(
        asm,
        float_math_opcode(op, width).to_owned(),
        asm::Operand::Register(dst_register.clone()),
        asm::Operand::Address(rhs),
    );
    Ok(())
}

pub(super) fn validate_ir_float_math_operand(
    name: &str,
    operand: &ir::Operand,
    width: MemoryWidth,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    match operand {
        ir::Operand::Converted { .. } | ir::Operand::Cast { .. } => Err(format!(
            "{name} cannot use integer width conversion in floating-point math"
        )),
        ir::Operand::AddressOf(_) => Err(format!("{name} cannot be an address-of operand")),
        ir::Operand::TargetRegister(register) if is_xmm_register(register) => Ok(()),
        ir::Operand::FloatLiteral(value) => validate_float_literal(value, width),
        ir::Operand::Name(binding) if stack_scalar_slot(stack, binding).is_some() => {
            match stack_scalar_slot(stack, binding) {
                Some((_, stack_width)) if stack_width == width && stack_width.is_float() => Ok(()),
                Some((_, MemoryWidth::F32 | MemoryWidth::F64)) => Err(format!(
                    "{name} width must match the floating-point operator width"
                )),
                Some(_) => Err(format!(
                    "{name} must be an XMM register or floating-point memory operand"
                )),
                None => unreachable!(),
            }
        }
        ir::Operand::Name(binding) => match strings
            .float_bindings
            .get(&(label_name.to_owned(), binding.clone()))
        {
            Some(float) if float.width == width => Ok(()),
            Some(_) => Err(format!(
                "{name} width must match the floating-point operator width"
            )),
            None => Err(format!("{name} cannot be a const or stack binding for now")),
        },
        ir::Operand::Memory {
            address,
            width: memory_width,
        } => match ir_operand_memory_width(operand, strings, stack) {
            Some(resolved_width) if resolved_width == width => Ok(()),
            Some(MemoryWidth::F32 | MemoryWidth::F64) => Err(format!(
                "{name} width must match the floating-point operator width"
            )),
            Some(_) => Err(format!(
                "{name} must be an XMM register or floating-point memory operand"
            )),
            None => {
                let _ = address;
                let _ = memory_width;
                Err(format!(
                    "{name} memory operand requires an explicit f32 or f64 width"
                ))
            }
        },
        ir::Operand::Immediate(_) => Err(format!(
            "{name} cannot be an immediate value; use a floating-point memory operand for now"
        )),
        ir::Operand::StringProperty { .. } => Err(format!("{name} cannot be a string property")),
        ir::Operand::Pointer(_) => Err(format!("{name} cannot be an address-of operand")),
        ir::Operand::TargetRegister(register) => Err(format!(
            "{name} must be an XMM register, found integer register {register}"
        )),
    }
}

pub(super) fn validate_ir_float_intrinsic_destination(
    name: &str,
    dst: &ir::Operand,
    width: MemoryWidth,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<bool, String> {
    match dst {
        ir::Operand::TargetRegister(register) if is_xmm_register(register) => Ok(false),
        dst if ir_operand_is_memory(dst, stack)
            && !matches!(dst, ir::Operand::StringProperty { .. })
            && ir_operand_is_float(dst, strings, label_name, stack) =>
        {
            if ir_operand_memory_width(dst, strings, stack) != Some(width) {
                return Err(format!(
                    "{name} floating-point intrinsic destination width must match {width:?}"
                ));
            }
            Ok(true)
        }
        _ => Err(format!(
            "{name} floating-point intrinsic destination must be an XMM register or floating-point memory operand"
        )),
    }
}

pub(super) fn emit_ir_float_operand(
    operand: &ir::Operand,
    width: MemoryWidth,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<String, String> {
    match operand {
        ir::Operand::FloatLiteral(value) => {
            let binding = strings
                .float_literals
                .get(&(label_name.to_owned(), width, value.clone()))
                .ok_or_else(|| String::from("Internal error: missing float literal"))?;
            Ok(format!(
                "{} ptr [rip + {}]",
                binding.width.ptr(),
                binding.asm_label
            ))
        }
        ir::Operand::Name(name) if stack_scalar_slot(stack, name).is_none() => {
            let binding = strings
                .float_bindings
                .get(&(label_name.to_owned(), name.clone()))
                .ok_or_else(|| format!("Unknown float binding {name:?} in label {label_name:?}"))?;
            Ok(format!(
                "{} ptr [rip + {}]",
                binding.width.ptr(),
                binding.asm_label
            ))
        }
        _ => emit_ir_operand(operand, strings, label_name, stack),
    }
}

pub(super) fn emit_ir_float_copy_instruction(
    asm: &mut String,
    src: &ir::Operand,
    dst: &ir::Operand,
    width: MemoryWidth,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let src = emit_ir_float_operand(src, width, strings, label_name, stack)?;
    let dst = emit_ir_operand(dst, strings, label_name, stack)?;
    asm::float_move(
        asm,
        x86_float_move_opcode(width)?.to_owned(),
        asm::Operand::Address(dst),
        asm::Operand::Address(src),
    );
    Ok(())
}

pub(super) fn ir_binary_may_be_float(lhs: &ir::Operand, rhs: &ir::Operand) -> bool {
    [lhs, rhs].into_iter().any(|operand| {
        matches!(operand, ir::Operand::FloatLiteral(_))
            || matches!(operand, ir::Operand::TargetRegister(name) if is_xmm_register(name))
    })
}

pub(super) fn emit_ir_integer_binary_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    op: MathOp,
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if lhs == dst {
        return emit_ir_integer_math_instruction(asm, op, rhs, dst, strings, label_name, stack);
    }

    if rhs == dst {
        if is_commutative_math_op(op) {
            return emit_ir_integer_math_instruction(asm, op, lhs, dst, strings, label_name, stack);
        }
        if op == MathOp::Subtract {
            let dst_text = emit_ir_operand(dst, strings, label_name, stack)?;
            asm::instruction(asm, format_args!("neg {dst_text}"));
            return emit_ir_binary_instruction(asm, "add", lhs, dst, strings, label_name, stack);
        }
        return Err(format!(
            "Binary assignment destination cannot also be the right operand for {}",
            math_op_symbol(op)
        ));
    }

    if let (ir::Operand::TargetRegister(dst_reg), ir::Operand::TargetRegister(lhs_reg)) = (dst, lhs)
    {
        if op == MathOp::Add
            && register_width(dst_reg) == Some(Width::Bits64)
            && register_width(lhs_reg) == Some(Width::Bits64)
        {
            if let ir::Operand::TargetRegister(rhs_reg) = rhs {
                if register_width(rhs_reg) == Some(Width::Bits64) && rhs_reg != "rsp" {
                    asm::lea(
                        asm,
                        asm::Operand::Register(dst_reg.clone()),
                        format!("[{lhs_reg} + {rhs_reg}]"),
                    );
                    return Ok(());
                }
            } else if let Some(imm) = ir_operand_immediate_value(rhs, strings, label_name) {
                if i32::try_from(imm).is_ok() {
                    if imm == 0 {
                        return emit_ir_copy_instruction(asm, lhs, dst, strings, label_name, stack);
                    }
                    let addr = if imm > 0 {
                        format!("[{lhs_reg} + {imm}]")
                    } else {
                        format!("[{lhs_reg} - {}]", -imm)
                    };
                    asm::lea(asm, asm::Operand::Register(dst_reg.clone()), addr);
                    return Ok(());
                }
            }
        }
        if op == MathOp::Multiply
            && matches!(
                register_width(dst_reg),
                Some(Width::Bits16 | Width::Bits32 | Width::Bits64)
            )
            && register_width(lhs_reg) == register_width(dst_reg)
        {
            if let Some(imm) = ir_operand_immediate_value(rhs, strings, label_name) {
                if i32::try_from(imm).is_ok() {
                    asm::instruction(asm, format_args!("imul {dst_reg}, {lhs_reg}, {imm}"));
                    return Ok(());
                }
            }
        }
    }

    emit_ir_binary_instruction(asm, "mov", lhs, dst, strings, label_name, stack)?;
    emit_ir_integer_math_instruction(asm, op, rhs, dst, strings, label_name, stack)
}

pub(super) fn emit_ir_integer_math_instruction(
    asm: &mut String,
    op: MathOp,
    src: &ir::Operand,
    dst: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    emit_ir_binary_instruction(
        asm,
        integer_math_opcode(op),
        src,
        dst,
        strings,
        label_name,
        stack,
    )
}

pub(super) fn emit_ir_binary_instruction(
    asm: &mut String,
    opcode: &str,
    src: &ir::Operand,
    dst: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    asm::binary(
        asm,
        opcode,
        ir_machine_operand(dst, strings, label_name, stack)?,
        ir_machine_operand(src, strings, label_name, stack)?,
    );
    Ok(())
}

pub(super) fn emit_ir_copy_instruction(
    asm: &mut String,
    src: &ir::Operand,
    dst: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if src == dst {
        return Ok(());
    }

    let dst_machine = ir_machine_operand(dst, strings, label_name, stack)?;
    let narrowed_src = match (
        src,
        dst,
        ir_operand_width(src, strings, label_name, stack),
        ir_operand_width(dst, strings, label_name, stack),
    ) {
        (ir::Operand::TargetRegister(register), _, Some(src_width), Some(dst_width))
            if src_width.bits() > dst_width.bits() =>
        {
            ir::Operand::TargetRegister(register_alias(register, dst_width)?.to_owned())
        }
        _ => src.clone(),
    };
    let src_machine = ir_machine_operand(&narrowed_src, strings, label_name, stack)?;
    if let (asm::Operand::Register(dst_reg), asm::Operand::Immediate(0)) =
        (&dst_machine, &src_machine)
    {
        if matches!(register_width(dst_reg), Some(Width::Bits32 | Width::Bits64)) {
            let reg32 = register_alias(dst_reg, Width::Bits32)?;
            asm::instruction(asm, format_args!("xor {reg32}, {reg32}"));
            return Ok(());
        }
    }
    match (&dst_machine, &src_machine) {
        (asm::Operand::Address(_) | asm::Operand::Memory(_), _) => {
            asm::store(asm, dst_machine, src_machine)
        }
        (_, asm::Operand::Address(_) | asm::Operand::Memory(_)) => {
            asm::load(asm, dst_machine, src_machine)
        }
        _ => asm::mov(asm, dst_machine, src_machine),
    }
    Ok(())
}

pub(super) fn ir_machine_operand(
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<asm::Operand, String> {
    match operand {
        ir::Operand::Immediate(value) => Ok(asm::Operand::Immediate(*value)),
        ir::Operand::TargetRegister(name) => Ok(asm::Operand::Register(name.clone())),
        ir::Operand::Memory {
            address,
            width: Some(width),
        } => Ok(asm::Operand::Memory(ir_machine_memory_address(
            address,
            Some(*width),
            stack,
        ))),
        _ => Ok(asm::Operand::Address(emit_ir_operand(
            operand, strings, label_name, stack,
        )?)),
    }
}

pub(super) fn ir_machine_memory_address(
    address: &ir::Address,
    width: Option<MemoryWidth>,
    stack: &StackFrame,
) -> asm::MemoryAddress {
    asm::MemoryAddress {
        width: width.map(|width| width.ptr().to_owned()),
        terms: std::iter::once((
            asm::AddressOperator::Add,
            ir_machine_address_term(&address.first, stack),
        ))
        .chain(address.rest.iter().map(|(operator, term)| {
            (
                match operator {
                    ir::AddressOperator::Add => asm::AddressOperator::Add,
                    ir::AddressOperator::Subtract => asm::AddressOperator::Subtract,
                },
                ir_machine_address_term(term, stack),
            )
        }))
        .collect(),
    }
}

pub(super) fn ir_machine_address_term(
    term: &ir::AddressTerm,
    stack: &StackFrame,
) -> asm::AddressTerm {
    match term {
        ir::AddressTerm::Immediate(value) => asm::AddressTerm::Immediate(*value),
        ir::AddressTerm::Name(name) => stack_buffer_slot(stack, name)
            .map(|(offset, _)| asm::AddressTerm::Register(format!("rbp - {offset}")))
            .unwrap_or_else(|| asm::AddressTerm::Symbol(name.clone())),
        ir::AddressTerm::TargetRegister(register) => asm::AddressTerm::Register(register.clone()),
        ir::AddressTerm::ScaledTargetRegister { register, scale } => {
            asm::AddressTerm::ScaledRegister {
                register: register.clone(),
                scale: *scale,
            }
        }
    }
}

pub(super) fn validate_pair_binary_register(name: &str, register: &str) -> Result<(), String> {
    if is_xmm_register(register) {
        return Err(format!("{name} must be a 64-bit integer register"));
    }

    match register_width(register) {
        Some(Width::Bits64) => Ok(()),
        Some(width) => Err(format!(
            "{name} must be 64-bit, found {}-bit register {register}",
            width.bits()
        )),
        None => Err(format!("{name} must be a register, found {register}")),
    }
}

pub(super) fn validate_ir_wide_math_operand(
    name: &str,
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if matches!(operand, ir::Operand::Pointer(_)) {
        return Err(format!("{name} cannot be an address-of operand"));
    }
    match ir_operand_width(operand, strings, label_name, stack) {
        Some(width) if width != Width::Bits64 => {
            return Err(format!(
                "{name} must be 64-bit, found {}-bit operand",
                width.bits()
            ));
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn validate_ir_push_operand(
    src: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if matches!(src, ir::Operand::Pointer(_) | ir::Operand::AddressOf(_)) {
        return Err(String::from("push source cannot be an address-of operand"));
    }
    if ir_operand_immediate_value(src, strings, label_name).is_some() {
        return Ok(());
    }
    validate_ir_stack_width("push source", src, strings, label_name, stack)
}

pub(super) fn validate_ir_pop_operand(
    dst: &ir::Operand,
    strings: &StringTable,
    stack: &StackFrame,
) -> Result<(), String> {
    if matches!(
        dst,
        ir::Operand::Immediate(_)
            | ir::Operand::Pointer(_)
            | ir::Operand::AddressOf(_)
            | ir::Operand::StringProperty { .. }
    ) {
        return Err(String::from(
            "pop destination must be a 64-bit register or explicitly 64-bit memory operand",
        ));
    }
    validate_ir_stack_width("pop destination", dst, strings, "", stack)
}

pub(super) fn validate_ir_stack_width(
    name: &str,
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    match operand {
        ir::Operand::TargetRegister(register) if is_xmm_register(register) => Err(format!(
            "{name} must be a 64-bit integer register, found XMM register {register}"
        )),
        ir::Operand::TargetRegister(register) => match register_width(register) {
            Some(Width::Bits64) => Ok(()),
            Some(width) => Err(format!(
                "{name} must be 64-bit, found {}-bit register",
                width.bits()
            )),
            None => Ok(()),
        },
        ir::Operand::Memory { .. } => match ir_operand_memory_width(operand, strings, stack) {
            Some(width) if memory_width_bits(width) == Width::Bits64 => Ok(()),
            Some(width) => Err(format!(
                "{name} must be 64-bit, found {}-bit memory operand",
                memory_width_bits(width).bits()
            )),
            None => Err(format!(
                "{name} memory operand requires an explicit 64-bit width"
            )),
        },
        ir::Operand::Name(binding) if stack_scalar_slot(stack, binding).is_some() => {
            match ir_operand_width(operand, strings, label_name, stack) {
                Some(Width::Bits64) | None => Ok(()),
                Some(width) => Err(format!(
                    "{name} must be 64-bit, found {}-bit stack variable",
                    width.bits()
                )),
            }
        }
        _ => Ok(()),
    }
}

pub(super) fn ir_integer_memory_result_register(
    dst: &ir::Operand,
    rhs: &ir::Operand,
) -> Result<String, String> {
    ["r10", "r11", "r8", "r9"]
        .into_iter()
        .find(|register| {
            !ir_operand_address_uses_register_family(
                dst,
                &ir::Operand::TargetRegister((*register).to_owned()),
            ) && !ir_operand_uses_register_family(rhs, register)
        })
        .map(String::from)
        .ok_or_else(|| {
            String::from("Integer min/max intrinsic has no available result scratch register")
        })
}

pub(super) fn unsigned_width_max(width: Width) -> i128 {
    match width {
        Width::Bits8 => u8::MAX as i128,
        Width::Bits16 => u16::MAX as i128,
        Width::Bits32 => u32::MAX as i128,
        Width::Bits64 => u64::MAX as i128,
    }
}

pub(super) fn signed_width_max(width: Width) -> i128 {
    match width {
        Width::Bits8 => i8::MAX as i128,
        Width::Bits16 => i16::MAX as i128,
        Width::Bits32 => i32::MAX as i128,
        Width::Bits64 => i64::MAX as i128,
    }
}

pub(super) fn is_signed_integer_width(width: MemoryWidth) -> bool {
    width.is_signed_integer()
}

pub(super) fn integer_min_max_keep_jump(op: IntrinsicOp, width: MemoryWidth) -> &'static str {
    match (op, width) {
        (
            IntrinsicOp::Min,
            MemoryWidth::I8 | MemoryWidth::I16 | MemoryWidth::I32 | MemoryWidth::I64,
        ) => "jle",
        (
            IntrinsicOp::Min,
            MemoryWidth::U8 | MemoryWidth::U16 | MemoryWidth::U32 | MemoryWidth::U64,
        ) => "jbe",
        (
            IntrinsicOp::Max,
            MemoryWidth::I8 | MemoryWidth::I16 | MemoryWidth::I32 | MemoryWidth::I64,
        ) => "jge",
        (
            IntrinsicOp::Max,
            MemoryWidth::U8 | MemoryWidth::U16 | MemoryWidth::U32 | MemoryWidth::U64,
        ) => "jae",
        _ => unreachable!(),
    }
}

pub(super) fn intrinsic_op_name(op: IntrinsicOp) -> &'static str {
    match op {
        IntrinsicOp::Ceil => "ceil",
        IntrinsicOp::Floor => "floor",
        IntrinsicOp::Max => "max",
        IntrinsicOp::Min => "min",
        IntrinsicOp::Round => "round",
        IntrinsicOp::Sqrt => "sqrt",
        IntrinsicOp::Trunc => "trunc",
    }
}

pub(super) fn validate_immediate_range(
    value: i128,
    destination: ImmediateDestination,
) -> Result<(), String> {
    let valid = match destination {
        ImmediateDestination::Register(Width::Bits8) => {
            i8::MIN as i128 <= value && value <= u8::MAX as i128
        }
        ImmediateDestination::Register(Width::Bits16) => {
            i16::MIN as i128 <= value && value <= u16::MAX as i128
        }
        ImmediateDestination::Register(Width::Bits32) => {
            i32::MIN as i128 <= value && value <= u32::MAX as i128
        }
        ImmediateDestination::Register(Width::Bits64) => {
            i64::MIN as i128 <= value && value <= u64::MAX as i128
        }
        ImmediateDestination::Memory(MemoryWidth::I8) => {
            i8::MIN as i128 <= value && value <= i8::MAX as i128
        }
        ImmediateDestination::Memory(MemoryWidth::F32 | MemoryWidth::F64) => {
            return Err(String::from(
                "Integer immediate values cannot be assigned to floating-point memory destinations yet",
            ));
        }
        ImmediateDestination::Memory(MemoryWidth::I16) => {
            i16::MIN as i128 <= value && value <= i16::MAX as i128
        }
        ImmediateDestination::Memory(MemoryWidth::I32) => {
            i32::MIN as i128 <= value && value <= i32::MAX as i128
        }
        ImmediateDestination::Memory(MemoryWidth::I64 | MemoryWidth::U64 | MemoryWidth::Ptr) => {
            if i32::MIN as i128 <= value && value <= i32::MAX as i128 {
                true
            } else {
                return Err(format!(
                    "Immediate value {value} cannot be encoded directly into a 64-bit memory destination; move it through a 64-bit register first"
                ));
            }
        }
        ImmediateDestination::Memory(MemoryWidth::U8) => 0 <= value && value <= u8::MAX as i128,
        ImmediateDestination::Memory(MemoryWidth::U16) => 0 <= value && value <= u16::MAX as i128,
        ImmediateDestination::Memory(MemoryWidth::U32) => 0 <= value && value <= u32::MAX as i128,
    };

    if valid {
        Ok(())
    } else {
        Err(format!(
            "Immediate value {value} does not fit in {}-bit destination",
            destination.bits()
        ))
    }
}

pub(super) fn register_alias(name: &str, width: Width) -> Result<String, String> {
    let family =
        register_family(name).ok_or_else(|| format!("Expected integer register, found {name}"))?;

    let alias = match (family, width) {
        ("rax", Width::Bits64) => "rax",
        ("rax", Width::Bits32) => "eax",
        ("rax", Width::Bits16) => "ax",
        ("rax", Width::Bits8) => "al",
        ("rbx", Width::Bits64) => "rbx",
        ("rbx", Width::Bits32) => "ebx",
        ("rbx", Width::Bits16) => "bx",
        ("rbx", Width::Bits8) => "bl",
        ("rcx", Width::Bits64) => "rcx",
        ("rcx", Width::Bits32) => "ecx",
        ("rcx", Width::Bits16) => "cx",
        ("rcx", Width::Bits8) => "cl",
        ("rdx", Width::Bits64) => "rdx",
        ("rdx", Width::Bits32) => "edx",
        ("rdx", Width::Bits16) => "dx",
        ("rdx", Width::Bits8) => "dl",
        ("rdi", Width::Bits64) => "rdi",
        ("rdi", Width::Bits32) => "edi",
        ("rdi", Width::Bits16) => "di",
        ("rdi", Width::Bits8) => "dil",
        ("rsi", Width::Bits64) => "rsi",
        ("rsi", Width::Bits32) => "esi",
        ("rsi", Width::Bits16) => "si",
        ("rsi", Width::Bits8) => "sil",
        ("rbp", Width::Bits64) => "rbp",
        ("rbp", Width::Bits32) => "ebp",
        ("rbp", Width::Bits16) => "bp",
        ("rbp", Width::Bits8) => "bpl",
        ("rsp", Width::Bits64) => "rsp",
        ("rsp", Width::Bits32) => "esp",
        ("rsp", Width::Bits16) => "sp",
        ("rsp", Width::Bits8) => "spl",
        ("r8", Width::Bits64) => "r8",
        ("r8", Width::Bits32) => "r8d",
        ("r8", Width::Bits16) => "r8w",
        ("r8", Width::Bits8) => "r8b",
        ("r9", Width::Bits64) => "r9",
        ("r9", Width::Bits32) => "r9d",
        ("r9", Width::Bits16) => "r9w",
        ("r9", Width::Bits8) => "r9b",
        ("r10", Width::Bits64) => "r10",
        ("r10", Width::Bits32) => "r10d",
        ("r10", Width::Bits16) => "r10w",
        ("r10", Width::Bits8) => "r10b",
        ("r11", Width::Bits64) => "r11",
        ("r11", Width::Bits32) => "r11d",
        ("r11", Width::Bits16) => "r11w",
        ("r11", Width::Bits8) => "r11b",
        ("r12", Width::Bits64) => "r12",
        ("r12", Width::Bits32) => "r12d",
        ("r12", Width::Bits16) => "r12w",
        ("r12", Width::Bits8) => "r12b",
        ("r13", Width::Bits64) => "r13",
        ("r13", Width::Bits32) => "r13d",
        ("r13", Width::Bits16) => "r13w",
        ("r13", Width::Bits8) => "r13b",
        ("r14", Width::Bits64) => "r14",
        ("r14", Width::Bits32) => "r14d",
        ("r14", Width::Bits16) => "r14w",
        ("r14", Width::Bits8) => "r14b",
        ("r15", Width::Bits64) => "r15",
        ("r15", Width::Bits32) => "r15d",
        ("r15", Width::Bits16) => "r15w",
        ("r15", Width::Bits8) => "r15b",
        _ => return Err(format!("Expected integer register, found {name}")),
    };

    Ok(alias.to_string())
}

pub(super) fn same_register_family(left: &str, right: &str) -> bool {
    register_family(left).is_some_and(|family| register_family(right) == Some(family))
}

pub(crate) fn emit_ir_operand(
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<String, String> {
    match operand {
        ir::Operand::Immediate(value) => Ok(value.to_string()),
        ir::Operand::Name(name) => match stack_scalar_slot(stack, name) {
            Some((offset, width)) => Ok(format!("{} ptr [rbp - {}]", width.ptr(), offset)),
            None if stack_string_slot(stack, name).is_some() => Err(format!(
                "String stack variable {name:?} in label {label_name:?} cannot be used as an operand"
            )),
            None => match strings
                .integers
                .get(&(label_name.to_string(), name.clone()))
            {
                Some(binding) => Ok(binding.value.to_string()),
                None if strings
                    .float_bindings
                    .contains_key(&(label_name.to_string(), name.clone())) =>
                {
                    Err(format!(
                        "Float binding {name:?} in label {label_name:?} requires a floating-point operator width"
                    ))
                }
                None if strings
                    .bindings
                    .contains_key(&(label_name.to_string(), name.clone())) =>
                {
                    Err(format!(
                        "String binding {name:?} in label {label_name:?} cannot be used as an operand"
                    ))
                }
                None => Err(format!("Unknown binding {name:?} in label {label_name:?}")),
            },
        },
        ir::Operand::Memory { address, .. } => {
            let emitted_address = emit_ir_address(address, stack);
            Ok(match ir_operand_memory_width(operand, strings, stack) {
                Some(width) => format!("{} ptr [{}]", width.ptr(), emitted_address),
                None => format!("[{emitted_address}]"),
            })
        }
        ir::Operand::StringProperty { name, property } => {
            let offset = match (stack_string_slot(stack, name), property) {
                (Some((_, len_offset)), ir::StringProperty::Len) => Some(len_offset),
                (Some((ptr_offset, _)), ir::StringProperty::Ptr) => Some(ptr_offset),
                _ => None,
            };
            if let Some(offset) = offset {
                return Ok(format!("qword ptr [rbp - {offset}]"));
            }

            let binding = strings
                .bindings
                .get(&(label_name.to_string(), name.clone()))
                .ok_or_else(|| {
                    format!("Unknown string binding {name:?} in label {label_name:?}")
                })?;

            Ok(match property {
                ir::StringProperty::Len => binding.value.len().to_string(),
                ir::StringProperty::Ptr => format!("offset {}", binding.asm_label),
            })
        }
        ir::Operand::TargetRegister(name) => Ok(name.clone()),
        ir::Operand::FloatLiteral(value) => Err(format!(
            "Float literal {value} requires an explicit floating-point operator width"
        )),
        ir::Operand::Pointer(name) => Err(format!(
            "Pointer operand &{name} is only supported as the right side of assignment"
        )),
        ir::Operand::AddressOf(_) => Err(String::from(
            "Address-of operands are only supported as assignment sources",
        )),
        ir::Operand::Converted { .. } | ir::Operand::Cast { .. } => Err(String::from(
            "Conversion operands are only supported as assignment sources",
        )),
    }
}

pub(super) fn emit_ir_address(address: &ir::Address, stack: &StackFrame) -> String {
    let mut value = emit_ir_address_term(&address.first, stack);

    for (operator, term) in &address.rest {
        value.push_str(match operator {
            ir::AddressOperator::Add => " + ",
            ir::AddressOperator::Subtract => " - ",
        });
        value.push_str(&emit_ir_address_term(term, stack));
    }

    value
}

pub(super) fn emit_ir_address_term(term: &ir::AddressTerm, stack: &StackFrame) -> String {
    match term {
        ir::AddressTerm::Immediate(value) => value.to_string(),
        ir::AddressTerm::Name(name) => stack_buffer_slot(stack, name)
            .map(|(offset, _)| format!("rbp - {offset}"))
            .unwrap_or_else(|| name.clone()),
        ir::AddressTerm::TargetRegister(name) => name.clone(),
        ir::AddressTerm::ScaledTargetRegister { register, scale } => {
            format!("{register} * {scale}")
        }
    }
}
