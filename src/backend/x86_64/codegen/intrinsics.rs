use super::*;

pub(super) fn emit_ir_intrinsic_call_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    op: IntrinsicOp,
    width: MemoryWidth,
    args: &[ir::Operand],
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    match op {
        IntrinsicOp::Ceil | IntrinsicOp::Floor | IntrinsicOp::Round | IntrinsicOp::Trunc => {
            if !matches!(width, MemoryWidth::F32 | MemoryWidth::F64) {
                return Err(format!(
                    "{} only supports f32 or f64; integer rounding is not implemented",
                    intrinsic_op_name(op)
                ));
            }
            let src = args.first().ok_or_else(|| {
                format!("{} intrinsic requires an operand", intrinsic_op_name(op))
            })?;
            emit_ir_float_rounding_intrinsic(asm, dst, op, width, src, strings, label_name, stack)
        }
        IntrinsicOp::Sqrt => {
            let src = args
                .first()
                .ok_or_else(|| String::from("sqrt requires an operand"))?;
            match width {
                MemoryWidth::F32 | MemoryWidth::F64 => {
                    emit_ir_float_sqrt_intrinsic(asm, dst, width, src, strings, label_name, stack)
                }
                MemoryWidth::I8
                | MemoryWidth::I16
                | MemoryWidth::I32
                | MemoryWidth::I64
                | MemoryWidth::U8
                | MemoryWidth::U16
                | MemoryWidth::U32
                | MemoryWidth::U64 => {
                    emit_ir_integer_sqrt_intrinsic(asm, dst, width, src, strings, label_name, stack)
                }
                _ => Err(String::from(
                    "sqrt integer operands must use a signed or unsigned integer width",
                )),
            }
        }
        IntrinsicOp::Min | IntrinsicOp::Max => {
            let lhs = args.first().ok_or_else(|| {
                format!("{} intrinsic requires two operands", intrinsic_op_name(op))
            })?;
            let rhs = args.get(1).ok_or_else(|| {
                format!("{} intrinsic requires two operands", intrinsic_op_name(op))
            })?;
            match width {
                MemoryWidth::F32 | MemoryWidth::F64 => emit_ir_float_min_max_intrinsic(
                    asm, dst, op, width, lhs, rhs, strings, label_name, stack,
                ),
                MemoryWidth::Ptr => Err(String::from(
                    "min and max do not support ptr width; use an integer width",
                )),
                _ => emit_ir_integer_min_max_intrinsic(
                    asm, dst, op, width, lhs, rhs, strings, label_name, stack,
                ),
            }
        }
    }
}

pub(super) fn emit_ir_integer_sqrt_intrinsic(
    asm: &mut String,
    dst: &ir::Operand,
    width: MemoryWidth,
    src: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let expected = memory_width_bits(width);
    let (dst_register, memory_destination) = match dst {
        ir::Operand::TargetRegister(dst_register) if !is_xmm_register(dst_register) => {
            let dst_width = register_width(dst_register).ok_or_else(|| {
                String::from("Integer sqrt intrinsic destination must be an integer register")
            })?;
            if dst_width != expected {
                return Err(format!(
                    "Integer sqrt intrinsic destination must be {}-bit, found {}-bit register",
                    expected.bits(),
                    dst_width.bits()
                ));
            }
            if is_high_byte_register(dst_register) {
                return Err(String::from(
                    "Integer sqrt intrinsic destination cannot use a high-byte register",
                ));
            }
            (Some(dst_register.as_str()), false)
        }
        ir::Operand::TargetRegister(_) => {
            return Err(String::from(
                "Integer sqrt intrinsic destination must be an integer register or memory operand",
            ));
        }
        dst if ir_operand_is_memory(dst, stack)
            && !matches!(dst, ir::Operand::StringProperty { .. }) =>
        {
            if ir_operand_is_float(dst, strings, label_name, stack) {
                return Err(String::from(
                    "Integer sqrt intrinsic destination must be an integer memory operand",
                ));
            }
            let Some(dst_width) = ir_operand_width(dst, strings, label_name, stack) else {
                return Err(String::from(
                    "Integer sqrt intrinsic memory destination must have a known width",
                ));
            };
            if dst_width != expected {
                return Err(format!(
                    "Integer sqrt intrinsic destination must be {}-bit, found {}-bit memory operand",
                    expected.bits(),
                    dst_width.bits()
                ));
            }
            (None, true)
        }
        _ => {
            return Err(String::from(
                "Integer sqrt intrinsic destination must be an integer register or memory operand",
            ));
        }
    };

    if ir_operand_is_float(src, strings, label_name, stack)
        || matches!(
            src,
            ir::Operand::Pointer(_)
                | ir::Operand::AddressOf(_)
                | ir::Operand::StringProperty { .. }
                | ir::Operand::Converted { .. }
                | ir::Operand::Cast { .. }
                | ir::Operand::FloatLiteral(_)
        )
    {
        return Err(String::from(
            "Integer sqrt intrinsic operand must be an integer operand",
        ));
    }
    match ir_operand_width(src, strings, label_name, stack) {
        Some(src_width) if src_width != expected => {
            return Err(format!(
                "Integer sqrt intrinsic operand must be {}-bit, found {}-bit operand",
                expected.bits(),
                src_width.bits()
            ));
        }
        _ => {}
    }

    if let Some(value) = ir_operand_immediate_value(src, strings, label_name) {
        let maximum = if is_signed_integer_width(width) {
            signed_width_max(expected)
        } else {
            unsigned_width_max(expected)
        };
        if value < 0 || value > maximum {
            return Err(if is_signed_integer_width(width) {
                String::from("Integer sqrt intrinsic signed operand must be non-negative")
            } else {
                String::from("Integer sqrt intrinsic operand must fit the unsigned width")
            });
        }
        if let Some(folded) = lower::fold_integer_sqrt(value) {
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

    let mut scratch =
        ["r10", "r11", "r8", "r9"]
            .into_iter()
            .filter(|register| match dst_register {
                Some(dst_register) => !same_register_family(register, dst_register),
                None => !ir_operand_address_uses_register_family(
                    dst,
                    &ir::Operand::TargetRegister((*register).to_owned()),
                ),
            });
    let narrow_destination =
        dst_register.is_some() && matches!(expected, Width::Bits8 | Width::Bits16);
    let accumulator = if memory_destination || narrow_destination {
        scratch.next().ok_or_else(|| {
            String::from("Integer sqrt intrinsic has no accumulator scratch register")
        })?
    } else {
        dst_register.expect("register destination")
    };
    let base = scratch
        .next()
        .ok_or_else(|| String::from("Integer sqrt intrinsic has no base scratch register"))?;
    let bit = scratch
        .next()
        .ok_or_else(|| String::from("Integer sqrt intrinsic has no bit scratch register"))?;
    let sum = scratch
        .next()
        .ok_or_else(|| String::from("Integer sqrt intrinsic has no temporary scratch register"))?;

    emit_ir_integer_sqrt_source_load(asm, base, src, expected, strings, label_name, stack)?;

    let dst_accumulator = register_alias(accumulator, Width::Bits64)?;
    let bit_value = 1u64 << (expected.bits() - 2);
    let id = next_label_id();
    let loop_label = format!(".L.__subsea.{label_name}.sqrt_{id}_loop");
    let find_bit_label = format!(".L.__subsea.{label_name}.sqrt_{id}_find_bit");
    let no_subtract_label = format!(".L.__subsea.{label_name}.sqrt_{id}_no_subtract");
    let negative_label = format!(".L.__subsea.{label_name}.sqrt_{id}_negative");
    let after_negative_label = format!(".L.__subsea.{label_name}.sqrt_{id}_after_negative");
    let done_label = format!(".L.__subsea.{label_name}.sqrt_{id}_done");

    if is_signed_integer_width(width) {
        asm::instruction(asm, format_args!("bt {base}, {}", expected.bits() - 1));
        asm::branch(asm, "jc", asm::Operand::Address(negative_label.clone()));
    }
    let dst_acc32 = register_alias(&dst_accumulator, Width::Bits32)?;
    asm::instruction(asm, format_args!("xor {dst_acc32}, {dst_acc32}"));
    asm::instruction(asm, format_args!("test {base}, {base}"));
    asm::branch(asm, "je", asm::Operand::Address(done_label.clone()));
    asm::instruction(asm, format_args!("mov {bit}, {bit_value}"));
    asm::label(asm, &find_bit_label);
    asm::instruction(asm, format_args!("cmp {base}, {bit}"));
    asm::branch(asm, "jae", asm::Operand::Address(loop_label.clone()));
    asm::instruction(asm, format_args!("shr {bit}, 2"));
    asm::branch(asm, "jne", asm::Operand::Address(find_bit_label.clone()));
    asm::jump(asm, asm::Operand::Address(done_label.clone()));
    asm::label(asm, &loop_label);
    asm::lea(
        asm,
        asm::Operand::Register(sum.to_owned()),
        format!("[{dst_accumulator} + {bit}]"),
    );
    asm::instruction(asm, format_args!("cmp {base}, {sum}"));
    asm::branch(asm, "jb", asm::Operand::Address(no_subtract_label.clone()));
    asm::instruction(asm, format_args!("sub {base}, {sum}"));
    asm::instruction(asm, format_args!("shr {dst_accumulator}, 1"));
    asm::instruction(asm, format_args!("add {dst_accumulator}, {bit}"));
    asm::instruction(asm, format_args!("shr {bit}, 2"));
    asm::branch(asm, "jne", asm::Operand::Address(loop_label.clone()));
    asm::jump(asm, asm::Operand::Address(done_label.clone()));
    asm::label(asm, &no_subtract_label);
    asm::instruction(asm, format_args!("shr {dst_accumulator}, 1"));
    asm::instruction(asm, format_args!("shr {bit}, 2"));
    asm::branch(asm, "jne", asm::Operand::Address(loop_label.clone()));
    asm::label(asm, &done_label);

    if narrow_destination {
        let result = register_alias(&dst_accumulator, expected)?;
        asm::instruction(asm, format_args!("mov {}, {result}", dst_register.unwrap()));
    } else if memory_destination {
        let result = ir::Operand::TargetRegister(register_alias(&dst_accumulator, expected)?);
        emit_ir_copy_instruction(asm, &result, dst, strings, label_name, stack)?;
    }
    if is_signed_integer_width(width) {
        asm::jump(asm, asm::Operand::Address(after_negative_label.clone()));
        asm::label(asm, &negative_label);
        asm::instruction(asm, "ud2");
        asm::label(asm, &after_negative_label);
    }
    Ok(())
}

pub(super) fn emit_ir_integer_sqrt_source_load(
    asm: &mut String,
    base: &str,
    src: &ir::Operand,
    width: Width,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if ir_operand_uses_high_byte(src) {
        return Err(String::from(
            "Integer sqrt intrinsic cannot combine high-byte registers with extended scratch registers",
        ));
    }

    let emitted = emit_ir_operand(src, strings, label_name, stack)?;
    match width {
        Width::Bits64 => asm::instruction(asm, format_args!("mov {base}, {emitted}")),
        Width::Bits32 => {
            let source = match src {
                ir::Operand::TargetRegister(register) => register_alias(register, Width::Bits32)?,
                _ => emitted,
            };
            asm::instruction(asm, format_args!("mov {base}d, {source}"));
        }
        Width::Bits16 | Width::Bits8 => {
            if ir_operand_immediate_value(src, strings, label_name).is_some() {
                asm::instruction(asm, format_args!("mov {base}, {emitted}"));
            } else {
                asm::instruction(asm, format_args!("movzx {base}, {emitted}"));
            }
        }
    }
    Ok(())
}

pub(super) fn emit_ir_float_rounding_intrinsic(
    asm: &mut String,
    dst: &ir::Operand,
    op: IntrinsicOp,
    width: MemoryWidth,
    src: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let memory_destination = validate_ir_float_intrinsic_destination(
        intrinsic_op_name(op),
        dst,
        width,
        strings,
        label_name,
        stack,
    )?;
    validate_ir_float_math_operand(
        &format!("{} operand", intrinsic_op_name(op)),
        src,
        width,
        strings,
        label_name,
        stack,
    )?;

    let dst_register = if memory_destination {
        "xmm15"
    } else {
        let ir::Operand::TargetRegister(register) = dst else {
            unreachable!()
        };
        register.as_str()
    };
    let src = emit_ir_float_operand(src, width, strings, label_name, stack)?;
    asm::instruction(
        asm,
        format_args!(
            "{} {dst_register}, {src}, {}",
            float_rounding_opcode(width),
            float_rounding_mode(op)
        ),
    );

    if memory_destination {
        emit_ir_float_copy_instruction(
            asm,
            &ir::Operand::TargetRegister(String::from("xmm15")),
            dst,
            width,
            strings,
            label_name,
            stack,
        )?;
    }
    Ok(())
}

pub(super) fn emit_ir_float_sqrt_intrinsic(
    asm: &mut String,
    dst: &ir::Operand,
    width: MemoryWidth,
    src: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let memory_destination =
        validate_ir_float_intrinsic_destination("sqrt", dst, width, strings, label_name, stack)?;
    validate_ir_float_math_operand("sqrt operand", src, width, strings, label_name, stack)?;

    let dst_register = if memory_destination {
        "xmm15"
    } else {
        let ir::Operand::TargetRegister(register) = dst else {
            unreachable!()
        };
        register.as_str()
    };
    let src = emit_ir_float_operand(src, width, strings, label_name, stack)?;
    asm::instruction(
        asm,
        format_args!("{} {dst_register}, {src}", float_sqrt_opcode(width)),
    );

    if memory_destination {
        emit_ir_float_copy_instruction(
            asm,
            &ir::Operand::TargetRegister(String::from("xmm15")),
            dst,
            width,
            strings,
            label_name,
            stack,
        )?;
    }
    Ok(())
}

pub(super) fn emit_ir_float_min_max_intrinsic(
    asm: &mut String,
    dst: &ir::Operand,
    op: IntrinsicOp,
    width: MemoryWidth,
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let memory_destination = validate_ir_float_intrinsic_destination(
        intrinsic_op_name(op),
        dst,
        width,
        strings,
        label_name,
        stack,
    )?;
    validate_ir_float_math_operand(
        "Floating-point intrinsic left operand",
        lhs,
        width,
        strings,
        label_name,
        stack,
    )?;
    validate_ir_float_math_operand(
        "Floating-point intrinsic right operand",
        rhs,
        width,
        strings,
        label_name,
        stack,
    )?;

    let target = if memory_destination {
        ir::Operand::TargetRegister(String::from("xmm15"))
    } else {
        dst.clone()
    };
    if lhs != &target {
        emit_ir_float_copy_instruction(asm, lhs, &target, width, strings, label_name, stack)?;
    }
    let ir::Operand::TargetRegister(register) = &target else {
        unreachable!()
    };
    let rhs = emit_ir_float_operand(rhs, width, strings, label_name, stack)?;
    asm::instruction(
        asm,
        format_args!("{} {register}, {rhs}", float_min_max_opcode(op, width)),
    );
    if memory_destination {
        emit_ir_float_copy_instruction(asm, &target, dst, width, strings, label_name, stack)?;
    }
    Ok(())
}

pub(super) fn emit_ir_integer_min_max_intrinsic(
    asm: &mut String,
    dst: &ir::Operand,
    op: IntrinsicOp,
    width: MemoryWidth,
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    validate_ir_integer_min_max_intrinsic(dst, width, lhs, rhs, strings, label_name, stack)?;

    let intrinsic_width = memory_width_bits(width);
    let memory_destination = !matches!(dst, ir::Operand::TargetRegister(_));
    let result_register = if memory_destination {
        ir_integer_memory_result_register(dst, rhs)?
    } else {
        let ir::Operand::TargetRegister(register) = dst else {
            unreachable!()
        };
        register.clone()
    };
    let result_register = register_alias(&result_register, intrinsic_width)?;
    let result = ir::Operand::TargetRegister(result_register.clone());
    emit_ir_copy_instruction(asm, lhs, &result, strings, label_name, stack)?;

    let rhs = match rhs {
        ir::Operand::TargetRegister(register)
            if register_width(register).is_some_and(|rhs_width| rhs_width != intrinsic_width) =>
        {
            ir::Operand::TargetRegister(register_alias(register, intrinsic_width)?)
        }
        _ => rhs.clone(),
    };
    let dst_operand = emit_ir_operand(&result, strings, label_name, stack)?;
    let rhs_operand = emit_ir_operand(&rhs, strings, label_name, stack)?;
    let keep_label = format!(
        ".L.__subsea.{label_name}.{}_{}_keep",
        intrinsic_op_name(op),
        next_label_id()
    );
    asm::instruction(asm, format_args!("cmp {dst_operand}, {rhs_operand}"));
    asm::branch(
        asm,
        integer_min_max_keep_jump(op, width),
        asm::Operand::Address(keep_label.clone()),
    );
    asm::instruction(asm, format_args!("mov {dst_operand}, {rhs_operand}"));
    asm::label(asm, &keep_label);

    if memory_destination {
        emit_ir_copy_instruction(asm, &result, dst, strings, label_name, stack)?;
    }
    Ok(())
}

pub(super) fn validate_ir_integer_min_max_intrinsic(
    dst: &ir::Operand,
    width: MemoryWidth,
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let expected = memory_width_bits(width);
    let dst_width = match dst {
        ir::Operand::TargetRegister(register) if !is_xmm_register(register) => {
            register_width(register).ok_or_else(|| {
                String::from("Integer min/max intrinsic destination must be a register")
            })?
        }
        ir::Operand::TargetRegister(_) => {
            return Err(String::from(
                "Integer min/max intrinsic destination must be an integer register",
            ));
        }
        dst if ir_operand_is_memory(dst, stack)
            && !matches!(dst, ir::Operand::StringProperty { .. }) =>
        {
            if ir_operand_is_float(dst, strings, label_name, stack) {
                return Err(String::from(
                    "Integer min/max intrinsic destination must be integer memory",
                ));
            }
            ir_operand_width(dst, strings, label_name, stack).ok_or_else(|| {
                String::from("Integer min/max intrinsic memory destination must have a known width")
            })?
        }
        _ => {
            return Err(String::from(
                "Integer min/max intrinsic destination must be an integer register or memory operand",
            ));
        }
    };
    if dst_width != expected {
        return Err(format!(
            "Integer min/max intrinsic destination must be {}-bit, found {}-bit operand",
            expected.bits(),
            dst_width.bits()
        ));
    }
    validate_ir_integer_min_max_operand(
        "Integer min/max intrinsic left operand",
        lhs,
        expected,
        strings,
        label_name,
        stack,
    )?;
    validate_ir_integer_min_max_operand(
        "Integer min/max intrinsic right operand",
        rhs,
        expected,
        strings,
        label_name,
        stack,
    )?;
    if ir_operand_uses_high_byte(lhs) && ir_operand_uses_extended(dst)
        || ir_operand_uses_high_byte(rhs) && ir_operand_uses_extended(dst)
    {
        return Err(String::from(
            "Integer min/max intrinsic cannot combine high-byte registers ah, bh, ch, or dh with extended registers",
        ));
    }
    Ok(())
}

pub(super) fn validate_ir_integer_min_max_operand(
    name: &str,
    operand: &ir::Operand,
    expected: Width,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if ir_operand_is_float(operand, strings, label_name, stack)
        || matches!(
            operand,
            ir::Operand::Pointer(_)
                | ir::Operand::AddressOf(_)
                | ir::Operand::StringProperty { .. }
                | ir::Operand::Converted { .. }
                | ir::Operand::Cast { .. }
                | ir::Operand::FloatLiteral(_)
        )
    {
        return Err(format!("{name} must be an integer operand"));
    }
    match ir_operand_width(operand, strings, label_name, stack) {
        Some(width) if width != expected => {
            return Err(format!(
                "{name} must be {}-bit, found {}-bit operand",
                expected.bits(),
                width.bits()
            ));
        }
        _ => {}
    }
    Ok(())
}

