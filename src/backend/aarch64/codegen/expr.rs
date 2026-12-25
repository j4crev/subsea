use super::*;

pub(super) fn emit_control_target(
    asm: &mut String,
    target: &ir::ControlTarget,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
) -> Result<(), String> {
    match target {
        ir::ControlTarget::Label(target) => asm::branch(asm, "b", target),
        ir::ControlTarget::Operand(target) => {
            validate_control_target(target, slot_kinds, "jump")?;
            emit_value(asm, "x16", target, slots)?;
            asm::branch(asm, "br", "x16");
        }
    }
    Ok(())
}

pub(super) fn validate_control_target(
    operand: &ir::Operand,
    slot_kinds: &HashMap<String, StackSlotKind>,
    instruction: &str,
) -> Result<(), String> {
    let valid = match operand {
        ir::Operand::TargetRegister(register) => is_aarch64_x_register(register),
        ir::Operand::Memory { width, .. } => width.is_some_and(|width| {
            matches!(
                width,
                crate::ast::MemoryWidth::I64
                    | crate::ast::MemoryWidth::U64
                    | crate::ast::MemoryWidth::Ptr
            )
        }),
        ir::Operand::Name(name) => matches!(
            slot_kinds.get(name),
            Some(StackSlotKind::Scalar(
                crate::ast::MemoryWidth::I64
                    | crate::ast::MemoryWidth::U64
                    | crate::ast::MemoryWidth::Ptr,
            ))
        ),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "AArch64 indirect {instruction} target must be a 64-bit integer operand"
        ))
    }
}

pub(super) fn emit_value(
    asm: &mut String,
    destination: &str,
    source: &ir::Operand,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    match source {
        ir::Operand::Immediate(value) => {
            asm::mov(asm, destination, format_args!("#{value}"));
        }
        ir::Operand::TargetRegister(register) => {
            if register != destination {
                asm::mov(asm, destination, register);
            }
        }
        ir::Operand::Memory { address, width } => {
            if matches!(
                width,
                Some(crate::ast::MemoryWidth::F32 | crate::ast::MemoryWidth::F64)
            ) {
                emit_float_memory_load(asm, destination, address, width.unwrap(), slots)?;
            } else if width.is_some() {
                let address = memory_address_or_materialize(asm, address, slots)?;
                asm::load(
                    asm,
                    integer_load_opcode(*width)?,
                    memory_register(destination, *width),
                    address,
                );
            } else {
                let address = memory_address_or_materialize(asm, address, slots)?;
                asm::load(asm, "ldr", destination, address);
            }
        }
        ir::Operand::Name(name) => {
            let slot = stack_operand(name, None, slots)?;
            emit_value(asm, destination, &slot, slots)?;
        }
        ir::Operand::StringProperty { name, property } => {
            let offset = *slots
                .get(name)
                .ok_or_else(|| format!("Unknown string stack slot {name:?}"))?
                + if matches!(property, ir::StringProperty::Len) {
                    8
                } else {
                    0
                };
            asm::load(asm, "ldr", destination, format_args!("[x29, #{offset}]"));
        }
        ir::Operand::Pointer(name) => {
            if let Some(offset) = slots.get(name) {
                asm::mov(asm, destination, format_args!("#{offset}"));
                asm::instruction(asm, format_args!("add {destination}, x29, {destination}"));
            } else {
                asm::instruction(
                    asm,
                    format_args!(
                        "adrp {destination}, {name}\n  add {destination}, {destination}, :lo12:{name}"
                    ),
                );
            }
        }
        ir::Operand::AddressOf(address) => emit_address(asm, destination, address, slots)?,
        _ => return unsupported("runtime operand"),
    }
    Ok(())
}

pub(super) fn emit_address_or_value(
    asm: &mut String,
    destination: &str,
    source: &ir::Operand,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    match source {
        ir::Operand::Memory { address, .. } => emit_address(asm, destination, address, slots),
        ir::Operand::Name(name) => {
            let slot = stack_operand(name, None, slots)?;
            let ir::Operand::Memory { address, .. } = slot else {
                unreachable!()
            };
            emit_address(asm, destination, &address, slots)
        }
        _ => emit_value(asm, destination, source, slots),
    }
}

pub(super) fn emit_address(
    asm: &mut String,
    destination: &str,
    address: &ir::Address,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    validate_address_registers(address)?;
    match &address.first {
        ir::AddressTerm::TargetRegister(register) => {
            if register != destination {
                asm::mov(asm, destination, register);
            }
        }
        ir::AddressTerm::Name(name) => {
            if let Some(offset) = slots.get(name) {
                asm::mov(asm, destination, format_args!("#{offset}"));
                asm::instruction(asm, format_args!("add {destination}, x29, {destination}"));
            } else {
                asm::instruction(
                    asm,
                    format_args!(
                        "adrp {destination}, {name}\n  add {destination}, {destination}, :lo12:{name}"
                    ),
                );
            }
        }
        ir::AddressTerm::Immediate(value) => {
            asm::mov(asm, destination, format_args!("#{value}"));
        }
        ir::AddressTerm::ScaledTargetRegister { register, scale } => {
            let shift = address_scale_shift(*scale)?;
            asm::mov(asm, destination, "#0");
            asm::instruction(
                asm,
                format_args!("add {destination}, {destination}, {register}, lsl #{shift}"),
            );
        }
    }
    for (operator, term) in &address.rest {
        match term {
            ir::AddressTerm::Immediate(value) => {
                let opcode = match operator {
                    ir::AddressOperator::Add => "add",
                    ir::AddressOperator::Subtract => "sub",
                };
                asm::instruction(
                    asm,
                    format_args!("{opcode} {destination}, {destination}, #{value}"),
                );
            }
            ir::AddressTerm::TargetRegister(register) => {
                let opcode = match operator {
                    ir::AddressOperator::Add => "add",
                    ir::AddressOperator::Subtract => "sub",
                };
                asm::instruction(
                    asm,
                    format_args!("{opcode} {destination}, {destination}, {register}"),
                );
            }
            ir::AddressTerm::ScaledTargetRegister { register, scale } => {
                let shift = address_scale_shift(*scale)?;
                let opcode = match operator {
                    ir::AddressOperator::Add => "add",
                    ir::AddressOperator::Subtract => "sub",
                };
                asm::instruction(
                    asm,
                    format_args!("{opcode} {destination}, {destination}, {register}, lsl #{shift}"),
                );
            }
            ir::AddressTerm::Name(name) => {
                if address_uses_register(address, "x14") {
                    return unsupported("address uses the symbol scratch register");
                }
                asm::instruction(
                    asm,
                    format_args!(
                        "adrp x14, {name}\n  add x14, x14, :lo12:{name}\n  add {destination}, {destination}, x14"
                    ),
                );
            }
        }
    }
    Ok(())
}

pub(super) fn emit_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    value: &ir::Value,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
    constants: &HashMap<String, ir::ConstValue>,
    target: crate::backend::Target,
) -> Result<(), String> {
    if let ir::Operand::Memory { address, width } = dst {
        if let ir::Value::FloatBinary {
            width: value_width,
            op,
            lhs,
            rhs,
        } = value
        {
            if width != &Some(*value_width) {
                return unsupported("floating-point memory width mismatch");
            }
            let suffix = match value_width {
                crate::ast::MemoryWidth::F32 => "s",
                crate::ast::MemoryWidth::F64 => "d",
                _ => return unsupported("floating-point memory width"),
            };
            emit_float_binary(asm, "v16", *value_width, *op, lhs, rhs, slots)?;
            asm::store(
                asm,
                "str",
                format_args!("{suffix}16"),
                memory_address(address)?,
            );
            return Ok(());
        }
        if let ir::Value::IntrinsicCall {
            op,
            width: value_width,
            args,
        } = value
        {
            if width != &Some(*value_width) {
                return unsupported("intrinsic memory width mismatch");
            }
            let is_float = matches!(
                value_width,
                crate::ast::MemoryWidth::F32 | crate::ast::MemoryWidth::F64
            );
            let temp = if is_float { "v16" } else { "x16" };
            emit_intrinsic(asm, temp, *op, *value_width, args, slots)?;
            let register = if is_float {
                if matches!(value_width, crate::ast::MemoryWidth::F32) {
                    "s16".to_owned()
                } else {
                    "d16".to_owned()
                }
            } else {
                integer_register_for_width("x16", *value_width)
            };
            let opcode = if is_float {
                "str"
            } else {
                integer_store_opcode(Some(*value_width))?
            };
            let address = memory_address_or_materialize(asm, address, slots)?;
            asm::store(asm, opcode, register, address);
            return Ok(());
        }
        if let ir::Value::StringBytes { value } = value {
            if value.is_empty() {
                return Ok(());
            }
            emit_address(asm, "x16", address, slots)?;
            for (index, byte) in value.as_bytes().iter().enumerate() {
                asm::mov(asm, "w17", format_args!("#{byte}"));
                if index == 0 {
                    asm::store(asm, "strb", "w17", "[x16]");
                } else {
                    asm::store(asm, "strb", "w17", format_args!("[x16, #{index}]"));
                }
            }
            return Ok(());
        }
        let ir::Value::Operand(src) = value else {
            return unsupported("memory assignment value");
        };
        if !width.is_some_and(crate::ast::MemoryWidth::is_float) && is_float_operand(src, slots) {
            return Err(String::from(
                "AArch64 integer memory destination cannot use a floating-point source",
            ));
        }
        if matches!(
            width,
            Some(crate::ast::MemoryWidth::F32 | crate::ast::MemoryWidth::F64)
        ) {
            let suffix = if matches!(width, Some(crate::ast::MemoryWidth::F32)) {
                "s"
            } else {
                "d"
            };
            emit_float_operand(asm, "v16", suffix, src, slots)?;
            let address = memory_address_or_materialize(asm, address, slots)?;
            asm::store(asm, "str", format_args!("{suffix}16"), address);
        } else {
            let destination_width = width
                .ok_or_else(|| String::from("AArch64 integer memory destination needs a width"))?;
            validate_integer_memory_move_source(src, destination_width, slots, slot_kinds)?;
            let source = if let ir::Operand::TargetRegister(register) = src {
                narrow_register(register, *width)
            } else {
                emit_value(asm, "x16", src, slots)?;
                narrow_register("x16", *width)
            };
            let address = memory_address_or_materialize(asm, address, slots)?;
            asm::store(asm, integer_store_opcode(*width)?, source, address);
        }
        return Ok(());
    }

    let ir::Operand::TargetRegister(dst) = dst else {
        return unsupported("assignment destination");
    };

    match value {
        ir::Value::Operand(ir::Operand::Name(name)) => match constants.get(name) {
            Some(ir::ConstValue::Integer { value, .. }) => {
                if dst.starts_with('v') || dst.starts_with('s') || dst.starts_with('d') {
                    return Err(String::from(
                        "AArch64 integer constant cannot be assigned to a floating-point register",
                    ));
                }
                asm::mov(asm, dst, format_args!("#{value}"));
            }
            Some(ir::ConstValue::Float { value, width }) => {
                let suffix = match width {
                    crate::ast::MemoryWidth::F32 => "s",
                    crate::ast::MemoryWidth::F64 => "d",
                    _ => return unsupported("constant floating-point width"),
                };
                emit_float_operand(
                    asm,
                    dst,
                    suffix,
                    &ir::Operand::FloatLiteral(value.clone()),
                    slots,
                )?;
            }
            Some(ir::ConstValue::String(_)) => {
                return unsupported("string constant assignment");
            }
            None => return Err(format!("Unknown constant binding {name:?}")),
        },
        ir::Value::Operand(ir::Operand::Immediate(value)) => {
            asm::mov(asm, dst, format_args!("#{value}"));
        }
        ir::Value::Operand(ir::Operand::TargetRegister(src)) => {
            validate_register_move(dst, src)?;
            asm::mov(asm, dst, src);
        }
        ir::Value::Operand(ir::Operand::Memory { address, width }) => {
            if matches!(
                width,
                Some(crate::ast::MemoryWidth::F32 | crate::ast::MemoryWidth::F64)
            ) {
                emit_float_memory_load(asm, dst, address, width.unwrap(), slots)?;
            } else {
                let address = memory_address_or_materialize(asm, address, slots)?;
                asm::load(
                    asm,
                    integer_load_opcode(*width)?,
                    memory_register(dst, *width),
                    address,
                );
            }
        }
        ir::Value::Binary { op, lhs, rhs } => {
            validate_integer_binary_scratch_conflicts(lhs, rhs)?;
            let lhs = integer_source(asm, lhs, "x16", slots)?;
            let rhs = integer_source(asm, rhs, "x17", slots)?;
            let opcode = integer_opcode(*op)?;
            asm::instruction(asm, format_args!("{opcode} {dst}, {lhs}, {rhs}"));
        }
        ir::Value::BitwiseUnary {
            op,
            operand: source,
        } => {
            let operand = integer_source(asm, source, "x16", slots)?;
            let opcode = bitwise_unary_opcode(*op);
            asm::instruction(asm, format_args!("{opcode} {dst}, {operand}"));
        }
        ir::Value::Expression { op, lhs, rhs } => {
            emit_expression(asm, dst, op, lhs, rhs, slots)?;
        }
        ir::Value::FloatBinary {
            width,
            op,
            lhs,
            rhs,
        } => emit_float_binary(asm, dst, *width, *op, lhs, rhs, slots)?,
        ir::Value::IntrinsicCall { op, width, args } => {
            emit_intrinsic(asm, dst, *op, *width, args, slots)?;
        }
        ir::Value::Operand(ir::Operand::Cast { operand, width }) => {
            emit_cast(asm, dst, operand, *width, slots, slot_kinds)?;
        }
        ir::Value::Operand(ir::Operand::Converted {
            operand,
            conversion,
        }) => {
            if !is_aarch64_x_register(dst) {
                return Err(String::from(
                    "AArch64 width conversion destination must be a 64-bit x register",
                ));
            }
            let source_width = aarch64_integer_operand_width(operand, slot_kinds, constants)?;
            let (opcode, source_register) = match (conversion, source_width) {
                (ir::WidthConversion::SignExtend, crate::ast::MemoryWidth::I8) => ("sxtb", "w16"),
                (ir::WidthConversion::SignExtend, crate::ast::MemoryWidth::I16) => ("sxth", "w16"),
                (ir::WidthConversion::SignExtend, crate::ast::MemoryWidth::I32) => ("sxtw", "w16"),
                (ir::WidthConversion::ZeroExtend, crate::ast::MemoryWidth::U8) => ("uxtb", "w16"),
                (ir::WidthConversion::ZeroExtend, crate::ast::MemoryWidth::U16) => ("uxth", "w16"),
                (ir::WidthConversion::ZeroExtend, crate::ast::MemoryWidth::U32) => ("uxtw", "w16"),
                (_, width) => {
                    return Err(format!(
                        "AArch64 width conversion source must be a narrower matching integer operand, found {}",
                        width.name()
                    ));
                }
            };
            if let ir::Operand::TargetRegister(register) = &**operand {
                asm::mov(asm, source_register, register);
            } else if let ir::Operand::Name(name) = &**operand {
                if let Some(ir::ConstValue::Integer { value, .. }) = constants.get(name) {
                    asm::mov(asm, "x16", format_args!("#{value}"));
                } else {
                    emit_value(asm, "x16", operand, slots)?;
                }
            } else {
                emit_value(asm, "x16", operand, slots)?;
            }
            asm::instruction(asm, format_args!("{opcode} {dst}, {source_register}"));
        }
        ir::Value::Condition(condition) => {
            let true_label = format!(".L.__subsea.aarch64.condition_true_{}", next_label_id());
            let done_label = format!(".L.__subsea.aarch64.condition_done_{}", next_label_id());
            emit_condition_branch(asm, condition, &true_label, true, slots)?;
            asm::mov(asm, dst, "#0");
            asm::branch(asm, "b", &done_label);
            asm::label(asm, &true_label);
            asm::mov(asm, dst, "#1");
            asm::label(asm, &done_label);
        }
        ir::Value::PlatformReserve { len } => {
            if !target.supports_runtime(crate::backend::RuntimeOperation::Reserve) {
                return unsupported("linux.reserve on freestanding target");
            }
            AArch64RuntimeEmitter {
                slots,
                slot_kinds,
                constants,
                print_helpers: None,
            }
            .emit_reserve(asm, &ir::Operand::TargetRegister(dst.clone()), len)
            .map_err(|error| error.message)?
        }
        ir::Value::Operand(source) => emit_value(asm, dst, source, slots)?,
        _ => return unsupported("assignment value"),
    }
    Ok(())
}

pub(super) fn emit_expression(
    asm: &mut String,
    destination: &str,
    op: &ExprOp,
    lhs: &ir::Value,
    rhs: &ir::Value,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    if matches!(op, ExprOp::Power) {
        validate_power_expression_operand(lhs, "base")?;
        validate_power_expression_operand(rhs, "exponent")?;
        if let ir::Value::Operand(ir::Operand::Immediate(exp)) = rhs {
            if *exp < 0 {
                return Err(String::from("Power exponent must be non-negative"));
            }
            if let ir::Value::Operand(ir::Operand::Immediate(base)) = lhs {
                if let Some(folded) = crate::lower::fold_integer_power(*base, *exp) {
                    return emit_value(asm, destination, &ir::Operand::Immediate(folded), slots);
                }
            }
            match *exp {
                0 => {
                    asm::mov(asm, destination, "#1");
                    return Ok(());
                }
                1 => return emit_value_into_register(asm, destination, lhs, slots),
                2 => {
                    emit_value_into_register(asm, "x16", lhs, slots)?;
                    asm::instruction(asm, format_args!("mul {destination}, x16, x16"));
                    return Ok(());
                }
                3 => {
                    emit_value_into_register(asm, "x16", lhs, slots)?;
                    asm::instruction(asm, "mul x17, x16, x16");
                    asm::instruction(asm, format_args!("mul {destination}, x17, x16"));
                    return Ok(());
                }
                _ => {}
            }
        }
    }
    emit_value_into_register(asm, "x16", lhs, slots)?;
    if matches!(rhs, ir::Value::Expression { .. }) {
        asm::instruction(asm, "str x16, [sp, #-16]!");
        emit_value_into_register(asm, "x17", rhs, slots)?;
        asm::instruction(asm, "ldr x16, [sp], #16");
    } else {
        emit_value_into_register(asm, "x17", rhs, slots)?;
    }
    match op {
        ExprOp::Math(op) => {
            let opcode = integer_opcode(*op)?;
            asm::instruction(asm, format_args!("{opcode} x16, x16, x17"));
        }
        ExprOp::Divide { signed } => {
            emit_division_validation(asm, *signed)?;
            asm::instruction(
                asm,
                format_args!("{} x16, x16, x17", if *signed { "sdiv" } else { "udiv" }),
            );
        }
        ExprOp::Modulo { signed } => {
            emit_division_validation(asm, *signed)?;
            asm::instruction(
                asm,
                format_args!(
                    "{} x18, x16, x17\n  msub x16, x18, x17, x16",
                    if *signed { "sdiv" } else { "udiv" }
                ),
            );
        }
        ExprOp::Power => {
            let id = next_label_id();
            let loop_label = format!(".L.__subsea.aarch64.power_loop_{id}");
            let skip_label = format!(".L.__subsea.aarch64.power_skip_{id}");
            let done_label = format!(".L.__subsea.aarch64.power_done_{id}");
            asm::mov(asm, "x18", "#1");
            asm::label(asm, &loop_label);
            asm::instruction(
                asm,
                format_args!(
                    "cbz x17, {done_label}\n  tbz x17, #0, {skip_label}\n  mul x18, x18, x16\n{skip_label}:\n  mul x16, x16, x16\n  lsr x17, x17, #1\n  b {loop_label}"
                ),
            );
            asm::label(asm, &done_label);
            asm::mov(asm, "x16", "x18");
        }
    }
    if destination != "x16" {
        asm::mov(asm, destination, "x16");
    }
    Ok(())
}

pub(super) fn emit_division_validation(asm: &mut String, signed: bool) -> Result<(), String> {
    let id = next_label_id();
    let invalid = format!(".L.__subsea.aarch64.invalid_division_{id}");
    let done = format!(".L.__subsea.aarch64.valid_division_{id}");
    asm::instruction(asm, "cbz x17, ".to_owned() + &invalid);
    if signed {
        asm::mov(asm, "x18", "#1");
        asm::instruction(asm, "lsl x18, x18, #63");
        asm::instruction(asm, "cmp x16, x18");
        asm::branch(asm, "b.ne", &done);
        asm::instruction(asm, "cmn x17, #1");
        asm::branch(asm, "b.eq", &invalid);
    }
    asm::branch(asm, "b", &done);
    asm::label(asm, &invalid);
    asm::instruction(asm, "brk #0");
    asm::label(asm, &done);
    Ok(())
}

pub(super) fn validate_power_expression_operand(
    value: &ir::Value,
    role: &str,
) -> Result<(), String> {
    let ir::Value::Operand(operand) = value else {
        return Ok(());
    };
    match operand {
        ir::Operand::FloatLiteral(_) => Err(format!("Power {role} must be an integer operand")),
        ir::Operand::Pointer(_) | ir::Operand::AddressOf(_) => {
            Err(format!("Power {role} cannot be an address-of operand"))
        }
        _ => Ok(()),
    }
}

pub(super) fn emit_value_into_register(
    asm: &mut String,
    destination: &str,
    value: &ir::Value,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    match value {
        ir::Value::Operand(source) => emit_value(asm, destination, source, slots),
        ir::Value::Expression { op, lhs, rhs } => {
            emit_expression(asm, destination, op, lhs, rhs, slots)
        }
        _ => unsupported("arithmetic expression value"),
    }
}

pub(super) fn integer_source(
    asm: &mut String,
    source: &ir::Operand,
    scratch: &str,
    slots: &HashMap<String, usize>,
) -> Result<String, String> {
    match source {
        ir::Operand::Immediate(_) | ir::Operand::TargetRegister(_) => operand(source, slots),
        _ => {
            emit_value(asm, scratch, source, slots)?;
            Ok(scratch.to_owned())
        }
    }
}

pub(super) fn validate_integer_binary_scratch_conflicts(
    lhs: &ir::Operand,
    rhs: &ir::Operand,
) -> Result<(), String> {
    let lhs_needs_load = !matches!(
        lhs,
        ir::Operand::Immediate(_) | ir::Operand::TargetRegister(_)
    );
    let rhs_needs_load = !matches!(
        rhs,
        ir::Operand::Immediate(_) | ir::Operand::TargetRegister(_)
    );
    if lhs_needs_load && matches!(rhs, ir::Operand::TargetRegister(register) if register == "x16") {
        return Err(String::from(
            "AArch64 integer arithmetic cannot use x16 as the right register when the left operand needs scratch x16",
        ));
    }
    if rhs_needs_load && matches!(lhs, ir::Operand::TargetRegister(register) if register == "x17") {
        return Err(String::from(
            "AArch64 integer arithmetic cannot use x17 as the left register when the right operand needs scratch x17",
        ));
    }
    Ok(())
}

pub(super) fn emit_float_binary(
    asm: &mut String,
    destination: &str,
    width: crate::ast::MemoryWidth,
    op: crate::ast::FloatMathOp,
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    let suffix = match width {
        crate::ast::MemoryWidth::F32 => "s",
        crate::ast::MemoryWidth::F64 => "d",
        _ => return unsupported("floating-point width"),
    };
    let destination = float_register(destination, suffix)?;
    validate_float_binary_scratch_conflicts(lhs, rhs, suffix)?;
    emit_float_operand(asm, "v16", suffix, lhs, slots)?;
    emit_float_operand(asm, "v17", suffix, rhs, slots)?;
    let opcode = match op {
        crate::ast::FloatMathOp::Add => "fadd",
        crate::ast::FloatMathOp::Divide => "fdiv",
        crate::ast::FloatMathOp::Multiply => "fmul",
        crate::ast::FloatMathOp::Subtract => "fsub",
    };
    asm::instruction(
        asm,
        format_args!("{opcode} {destination}, {suffix}16, {suffix}17"),
    );
    Ok(())
}

pub(super) fn validate_float_binary_scratch_conflicts(
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    suffix: &str,
) -> Result<(), String> {
    let lhs_needs_load = !matches!(lhs, ir::Operand::TargetRegister(_));
    let rhs_needs_load = !matches!(rhs, ir::Operand::TargetRegister(_));
    let is_scratch = |operand: &ir::Operand, register: &str| {
        matches!(operand, ir::Operand::TargetRegister(name)
            if float_register(name, suffix).ok().as_deref() == Some(register))
    };
    if lhs_needs_load && is_scratch(rhs, &format!("{suffix}16")) {
        return Err(String::from(
            "AArch64 floating-point arithmetic right operand conflicts with v16 scratch register",
        ));
    }
    if rhs_needs_load && is_scratch(lhs, &format!("{suffix}17")) {
        return Err(String::from(
            "AArch64 floating-point arithmetic left operand conflicts with v17 scratch register",
        ));
    }
    Ok(())
}

pub(super) fn float_register(register: &str, suffix: &str) -> Result<String, String> {
    if let Some(index) = register.strip_prefix('v') {
        if index.parse::<u8>().is_ok_and(|index| index <= 31) {
            return Ok(format!("{suffix}{index}"));
        }
    }
    if (register.starts_with('s') && suffix == "s") || (register.starts_with('d') && suffix == "d")
    {
        return Ok(register.to_owned());
    }
    unsupported("floating-point destination register")
}

pub(super) fn emit_float_memory_load(
    asm: &mut String,
    destination: &str,
    address: &ir::Address,
    width: crate::ast::MemoryWidth,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    let suffix = match width {
        crate::ast::MemoryWidth::F32 => "s",
        crate::ast::MemoryWidth::F64 => "d",
        _ => return unsupported("floating-point memory width"),
    };
    let destination = float_register(destination, suffix)?;
    let address = memory_address_or_materialize(asm, address, slots)?;
    asm::load(asm, "ldr", destination, address);
    Ok(())
}

pub(super) fn emit_float_operand(
    asm: &mut String,
    register: &str,
    suffix: &str,
    source: &ir::Operand,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    validate_float_operand_width(source, suffix, slots)?;
    let register = format!("{suffix}{}", register.trim_start_matches('v'));
    match source {
        ir::Operand::TargetRegister(source) => {
            let source = float_register(source, suffix)?;
            asm::instruction(asm, format_args!("fmov {register}, {source}"));
        }
        ir::Operand::Memory { address, .. } => {
            let address = memory_address_or_materialize(asm, address, slots)?;
            asm::load(asm, "ldr", register, address);
        }
        ir::Operand::FloatLiteral(value) => {
            let label = format!(".L.__subsea.aarch64.float_{}", next_label_id());
            let directive = if suffix == "s" { ".float" } else { ".double" };
            asm::section(asm, "rodata");
            asm::label(asm, &label);
            asm::directive(asm, format_args!("{directive} {value}"));
            asm::text(asm);
            asm::instruction(
                asm,
                format_args!(
                    "adrp x16, {label}\n  add x16, x16, :lo12:{label}\n  ldr {register}, [x16]"
                ),
            );
        }
        ir::Operand::Name(name) => {
            let slot = stack_operand(name, None, slots)?;
            emit_float_operand(asm, &register[..3], suffix, &slot, slots)?;
        }
        _ => return unsupported("floating-point operand"),
    }
    Ok(())
}

pub(super) fn validate_float_operand_width(
    source: &ir::Operand,
    suffix: &str,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    let expected = if suffix == "s" {
        crate::ast::MemoryWidth::F32
    } else {
        crate::ast::MemoryWidth::F64
    };
    let declared = match source {
        ir::Operand::Memory { width, .. } => *width,
        ir::Operand::Name(name) => match stack_operand(name, None, slots)? {
            ir::Operand::Memory { width, .. } => width,
            _ => None,
        },
        _ => None,
    };
    if let Some(width) = declared {
        if width != expected {
            return Err(format!(
                "AArch64 floating-point operand width must be {}, found {}",
                expected.name(),
                width.name()
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_register_move(destination: &str, source: &str) -> Result<(), String> {
    let destination_float = destination.starts_with('v')
        || destination.starts_with('s')
        || destination.starts_with('d');
    let source_float =
        source.starts_with('v') || source.starts_with('s') || source.starts_with('d');
    if destination_float != source_float {
        return Err(String::from(
            "AArch64 register move cannot mix integer and floating-point registers",
        ));
    }
    if !destination_float && destination.starts_with('x') != source.starts_with('x') {
        return Err(String::from(
            "AArch64 register move cannot mix 32-bit and 64-bit integer registers",
        ));
    }
    Ok(())
}

pub(super) fn validate_integer_memory_move_source(
    source: &ir::Operand,
    destination_width: crate::ast::MemoryWidth,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
) -> Result<(), String> {
    if let ir::Operand::TargetRegister(register) = source {
        if destination_width.size() == 8 && !is_aarch64_x_register(register) {
            return Err(String::from(
                "AArch64 64-bit memory moves require an x-register source",
            ));
        }
        return Ok(());
    }
    let source_width = match source {
        ir::Operand::Memory { width, .. } => *width,
        ir::Operand::Name(name) => match slot_kinds.get(name) {
            Some(StackSlotKind::Scalar(width)) => Some(*width),
            _ => None,
        },
        _ => None,
    };
    if let Some(source_width) = source_width {
        if source_width != destination_width {
            return Err(format!(
                "AArch64 integer memory move cannot use {}-bit source with {}-bit destination",
                source_width.size() * 8,
                destination_width.size() * 8
            ));
        }
    }
    let _ = slots;
    Ok(())
}

pub(super) fn is_signed_integer_width(width: crate::ast::MemoryWidth) -> bool {
    width.is_signed_integer()
}

pub(super) fn is_unsigned_integer_width(width: crate::ast::MemoryWidth) -> bool {
    width.is_unsigned_integer()
}

pub(super) fn is_aarch64_x_register(register: &str) -> bool {
    register
        .strip_prefix('x')
        .is_some_and(|index| index.parse::<u8>().is_ok_and(|index| index <= 30))
}

pub(super) fn validate_aarch64_pair_register(name: &str, register: &str) -> Result<(), String> {
    if is_aarch64_x_register(register) {
        Ok(())
    } else if register.strip_prefix('w').is_some() {
        Err(format!(
            "{name} must be 64-bit, found 32-bit register {register}"
        ))
    } else {
        Err(format!("{name} must be a 64-bit integer register"))
    }
}

pub(super) fn aarch64_integer_operand_width(
    operand: &ir::Operand,
    slot_kinds: &HashMap<String, StackSlotKind>,
    constants: &HashMap<String, ir::ConstValue>,
) -> Result<crate::ast::MemoryWidth, String> {
    match operand {
        ir::Operand::TargetRegister(register)
            if register
                .strip_prefix('w')
                .is_some_and(|index| index.parse::<u8>().is_ok_and(|index| index <= 30)) =>
        {
            Ok(crate::ast::MemoryWidth::I32)
        }
        ir::Operand::Memory {
            width: Some(width), ..
        } if integer_width_bits(*width).is_ok() => Ok(*width),
        ir::Operand::Name(name) => match slot_kinds.get(name) {
            Some(StackSlotKind::Scalar(width)) if integer_width_bits(*width).is_ok() => Ok(*width),
            _ => match constants.get(name) {
                Some(ir::ConstValue::Integer {
                    width: Some(width), ..
                }) => Ok(*width),
                _ => Err(String::from(
                    "AArch64 width conversion source must be a known integer operand",
                )),
            },
        },
        _ => Err(String::from(
            "AArch64 width conversion source must be a known integer operand",
        )),
    }
}

pub(super) fn integer_width_bits(width: crate::ast::MemoryWidth) -> Result<u32, String> {
    match width {
        crate::ast::MemoryWidth::I8 | crate::ast::MemoryWidth::U8 => Ok(8),
        crate::ast::MemoryWidth::I16 | crate::ast::MemoryWidth::U16 => Ok(16),
        crate::ast::MemoryWidth::I32 | crate::ast::MemoryWidth::U32 => Ok(32),
        crate::ast::MemoryWidth::I64
        | crate::ast::MemoryWidth::U64
        | crate::ast::MemoryWidth::Ptr => Ok(64),
        _ => unsupported("integer width"),
    }
}

pub(super) fn integer_register_for_width(register: &str, width: crate::ast::MemoryWidth) -> String {
    if matches!(
        width,
        crate::ast::MemoryWidth::I8
            | crate::ast::MemoryWidth::U8
            | crate::ast::MemoryWidth::I16
            | crate::ast::MemoryWidth::U16
            | crate::ast::MemoryWidth::I32
            | crate::ast::MemoryWidth::U32
    ) {
        if let Some(index) = register.strip_prefix('x') {
            return format!("w{index}");
        }
    }
    register.to_owned()
}

pub(super) fn emit_cast(
    asm: &mut String,
    destination: &str,
    source: &ir::Operand,
    width: crate::ast::MemoryWidth,
    slots: &HashMap<String, usize>,
    slot_kinds: &HashMap<String, StackSlotKind>,
) -> Result<(), String> {
    let floating_destination = matches!(
        width,
        crate::ast::MemoryWidth::F32 | crate::ast::MemoryWidth::F64
    );
    if floating_destination {
        let suffix = if matches!(width, crate::ast::MemoryWidth::F32) {
            "s"
        } else {
            "d"
        };
        let destination = float_register(destination, suffix)?;
        let source_unsigned = match source {
            ir::Operand::Memory {
                width: Some(width), ..
            } => is_unsigned_integer_width(*width),
            ir::Operand::Name(name) => match slot_kinds.get(name) {
                Some(StackSlotKind::Scalar(width)) => is_unsigned_integer_width(*width),
                _ => false,
            },
            _ => false,
        };
        let source_register = match source {
            ir::Operand::TargetRegister(register) if register.starts_with('w') => "w16",
            ir::Operand::Memory {
                width:
                    Some(
                        crate::ast::MemoryWidth::I8
                        | crate::ast::MemoryWidth::U8
                        | crate::ast::MemoryWidth::I16
                        | crate::ast::MemoryWidth::U16
                        | crate::ast::MemoryWidth::I32
                        | crate::ast::MemoryWidth::U32,
                    ),
                ..
            } => "w16",
            _ => "x16",
        };
        emit_value(asm, source_register, source, slots)?;
        let opcode = if source_unsigned { "ucvtf" } else { "scvtf" };
        asm::instruction(
            asm,
            format_args!("{opcode} {destination}, {source_register}"),
        );
    } else {
        let suffix = match source {
            ir::Operand::TargetRegister(register) if register.starts_with('s') => "s",
            ir::Operand::TargetRegister(register) if register.starts_with('d') => "d",
            ir::Operand::Memory {
                width: Some(crate::ast::MemoryWidth::F32),
                ..
            } => "s",
            ir::Operand::Memory {
                width: Some(crate::ast::MemoryWidth::F64),
                ..
            } => "d",
            ir::Operand::Name(name) => match slot_kinds.get(name) {
                Some(StackSlotKind::Scalar(crate::ast::MemoryWidth::F32)) => "s",
                Some(StackSlotKind::Scalar(crate::ast::MemoryWidth::F64)) => "d",
                _ => return unsupported("floating-point cast source width"),
            },
            _ => return unsupported("floating-point cast source width"),
        };
        emit_float_operand(asm, "v16", suffix, source, slots)?;
        emit_float_to_integer_validation(asm, suffix, width)?;
        let destination = integer_register_for_width(destination, width);
        let opcode = if is_signed_integer_width(width) {
            "fcvtzs"
        } else {
            "fcvtzu"
        };
        asm::instruction(asm, format_args!("{opcode} {destination}, {suffix}16"));
    }
    Ok(())
}

pub(super) fn emit_float_to_integer_validation(
    asm: &mut String,
    suffix: &str,
    width: crate::ast::MemoryWidth,
) -> Result<(), String> {
    let bits = integer_width_bits(width)?;
    let unsigned = is_unsigned_integer_width(width);
    let id = next_label_id();
    let invalid = format!(".L.__subsea.aarch64.invalid_cast_{id}");
    let done = format!(".L.__subsea.aarch64.valid_cast_{id}");
    if unsigned {
        asm::instruction(asm, format_args!("fcmp {suffix}16, #0.0"));
        asm::branch(asm, "b.vs", &invalid);
        asm::branch(asm, "b.lt", &invalid);
    } else {
        emit_aarch64_float_constant(asm, suffix, integer_cast_bound(bits, false, false)?);
        asm::instruction(asm, format_args!("fcmp {suffix}16, {suffix}17"));
        asm::branch(asm, "b.vs", &invalid);
        asm::branch(asm, "b.lt", &invalid);
    }
    emit_aarch64_float_constant(asm, suffix, integer_cast_bound(bits, unsigned, true)?);
    asm::instruction(asm, format_args!("fcmp {suffix}16, {suffix}17"));
    asm::branch(asm, "b.vs", &invalid);
    asm::branch(asm, "b.ge", &invalid);
    asm::branch(asm, "b", &done);
    asm::label(asm, &invalid);
    asm::instruction(asm, "brk #0");
    asm::label(asm, &done);
    Ok(())
}

pub(super) fn integer_cast_bound(
    bits: u32,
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

pub(super) fn emit_aarch64_float_constant(asm: &mut String, suffix: &str, value: &str) {
    let label = format!(".L.__subsea.aarch64.cast_constant_{}", next_label_id());
    asm::section(asm, "rodata");
    asm::label(asm, &label);
    asm::directive(
        asm,
        format_args!(
            "{} {value}",
            if suffix == "s" { ".float" } else { ".double" }
        ),
    );
    asm::text(asm);
    asm::instruction(
        asm,
        format_args!("adrp x15, {label}\n  add x15, x15, :lo12:{label}\n  ldr {suffix}17, [x15]"),
    );
}

pub(super) fn emit_condition_branch(
    asm: &mut String,
    condition: &ir::Condition,
    target: &str,
    branch_when_true: bool,
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    if let ir::Condition::BitwiseAndZero { lhs, rhs, op } = condition {
        emit_value(asm, "x16", lhs, slots)?;
        emit_value(asm, "x17", rhs, slots)?;
        asm::instruction(asm, "and x16, x16, x17");
        let zero = matches!(op, crate::ast::CompareOp::Equal) == branch_when_true;
        asm::branch(asm, if zero { "cbz" } else { "cbnz" }, target);
        return Ok(());
    }
    let ir::Condition::Compare { lhs, op, rhs } = condition else {
        return unsupported("condition");
    };
    if is_float_operand(lhs, slots) || is_float_operand(rhs, slots) {
        let suffix = float_compare_suffix(*op)
            .or_else(|| float_operand_suffix(lhs, slots))
            .or_else(|| float_operand_suffix(rhs, slots))
            .unwrap_or("d");
        emit_float_operand(asm, "v16", suffix, lhs, slots)?;
        emit_float_operand(asm, "v17", suffix, rhs, slots)?;
        asm::instruction(asm, format_args!("fcmp {suffix}16, {suffix}17"));
        emit_float_compare_branch(asm, *op, branch_when_true, target)?;
        return Ok(());
    }
    let lhs = integer_source(asm, lhs, "x16", slots)?;
    let rhs = integer_source(asm, rhs, "x17", slots)?;
    asm::instruction(asm, format_args!("cmp {lhs}, {rhs}"));
    let opcode = compare_opcode(*op, branch_when_true)?;
    asm::branch(asm, opcode, target);
    Ok(())
}

pub(super) fn is_float_operand(operand: &ir::Operand, slots: &HashMap<String, usize>) -> bool {
    matches!(operand, ir::Operand::FloatLiteral(_))
        || matches!(
            operand,
            ir::Operand::TargetRegister(name)
                if name.starts_with('v') || name.starts_with('s') || name.starts_with('d')
        )
        || matches!(
            operand,
            ir::Operand::Memory {
                width: Some(crate::ast::MemoryWidth::F32 | crate::ast::MemoryWidth::F64),
                ..
            }
        )
        || matches!(
            operand,
            ir::Operand::Name(name)
                if matches!(
                    stack_operand(name, None, slots),
                    Ok(ir::Operand::Memory {
                        width: Some(crate::ast::MemoryWidth::F32 | crate::ast::MemoryWidth::F64),
                        ..
                    })
                )
        )
}

pub(super) fn float_operand_suffix(
    operand: &ir::Operand,
    slots: &HashMap<String, usize>,
) -> Option<&'static str> {
    match operand {
        ir::Operand::TargetRegister(name) if name.starts_with('s') => Some("s"),
        ir::Operand::TargetRegister(name) if name.starts_with('d') => Some("d"),
        ir::Operand::Memory {
            width: Some(crate::ast::MemoryWidth::F32),
            ..
        } => Some("s"),
        ir::Operand::Memory {
            width: Some(crate::ast::MemoryWidth::F64),
            ..
        } => Some("d"),
        ir::Operand::Name(name) => match stack_operand(name, None, slots).ok() {
            Some(ir::Operand::Memory {
                width: Some(crate::ast::MemoryWidth::F32),
                ..
            }) => Some("s"),
            Some(ir::Operand::Memory {
                width: Some(crate::ast::MemoryWidth::F64),
                ..
            }) => Some("d"),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn float_compare_suffix(op: crate::ast::CompareOp) -> Option<&'static str> {
    match op {
        crate::ast::CompareOp::FloatEqual(crate::ast::MemoryWidth::F32)
        | crate::ast::CompareOp::FloatNotEqual(crate::ast::MemoryWidth::F32)
        | crate::ast::CompareOp::FloatLess(crate::ast::MemoryWidth::F32)
        | crate::ast::CompareOp::FloatLessEqual(crate::ast::MemoryWidth::F32)
        | crate::ast::CompareOp::FloatGreater(crate::ast::MemoryWidth::F32)
        | crate::ast::CompareOp::FloatGreaterEqual(crate::ast::MemoryWidth::F32) => Some("s"),
        crate::ast::CompareOp::FloatEqual(crate::ast::MemoryWidth::F64)
        | crate::ast::CompareOp::FloatNotEqual(crate::ast::MemoryWidth::F64)
        | crate::ast::CompareOp::FloatLess(crate::ast::MemoryWidth::F64)
        | crate::ast::CompareOp::FloatLessEqual(crate::ast::MemoryWidth::F64)
        | crate::ast::CompareOp::FloatGreater(crate::ast::MemoryWidth::F64)
        | crate::ast::CompareOp::FloatGreaterEqual(crate::ast::MemoryWidth::F64) => Some("d"),
        _ => None,
    }
}

pub(super) fn emit_float_compare_branch(
    asm: &mut String,
    op: crate::ast::CompareOp,
    branch_when_true: bool,
    target: &str,
) -> Result<(), String> {
    let opcode = match (op, branch_when_true) {
        (crate::ast::CompareOp::FloatEqual(_), true) => "eq",
        (crate::ast::CompareOp::FloatEqual(_), false) => "ne",
        (crate::ast::CompareOp::FloatNotEqual(_), true) => "ne",
        (crate::ast::CompareOp::FloatNotEqual(_), false) => "eq",
        (crate::ast::CompareOp::FloatLess(_), true) => "lt",
        (crate::ast::CompareOp::FloatLess(_), false) => "ge",
        (crate::ast::CompareOp::FloatLessEqual(_), true) => "le",
        (crate::ast::CompareOp::FloatLessEqual(_), false) => "gt",
        (crate::ast::CompareOp::FloatGreater(_), true) => "gt",
        (crate::ast::CompareOp::FloatGreater(_), false) => "le",
        (crate::ast::CompareOp::FloatGreaterEqual(_), true) => "ge",
        (crate::ast::CompareOp::FloatGreaterEqual(_), false) => "lt",
        _ => return Err(String::from("unsupported floating-point comparison")),
    };
    asm::branch(asm, &format!("b.{opcode}"), target);
    let unordered_is_true = match op {
        crate::ast::CompareOp::FloatNotEqual(_) => branch_when_true,
        crate::ast::CompareOp::FloatEqual(_)
        | crate::ast::CompareOp::FloatLess(_)
        | crate::ast::CompareOp::FloatLessEqual(_)
        | crate::ast::CompareOp::FloatGreater(_)
        | crate::ast::CompareOp::FloatGreaterEqual(_) => !branch_when_true,
        _ => false,
    };
    if unordered_is_true {
        asm::branch(asm, "b.vs", target);
    }
    Ok(())
}

pub(super) fn operand(
    operand: &ir::Operand,
    slots: &HashMap<String, usize>,
) -> Result<String, String> {
    match operand {
        ir::Operand::Immediate(value) => Ok(format!("#{value}")),
        ir::Operand::TargetRegister(register) => Ok(register.clone()),
        ir::Operand::Memory { address, .. } => memory_address(address),
        ir::Operand::Name(name) => {
            let ir::Operand::Memory { address, .. } = stack_operand(name, None, slots)? else {
                unreachable!()
            };
            memory_address(&address)
        }
        ir::Operand::StringProperty { name, property } => {
            let offset = *slots
                .get(name)
                .ok_or_else(|| format!("Unknown string stack slot {name:?}"))?
                + if matches!(property, ir::StringProperty::Len) {
                    8
                } else {
                    0
                };
            Ok(format!("[x29, #{offset}]"))
        }
        ir::Operand::Pointer(name) => Ok(name.clone()),
        _ => unsupported("operand"),
    }
}

pub(super) fn emit_aarch64_narrow_extend(
    asm: &mut String,
    register: &str,
    width: crate::ast::MemoryWidth,
) {
    let opcode = match width {
        crate::ast::MemoryWidth::I8 => Some("sxtb"),
        crate::ast::MemoryWidth::U8 => Some("uxtb"),
        crate::ast::MemoryWidth::I16 => Some("sxth"),
        crate::ast::MemoryWidth::U16 => Some("uxth"),
        _ => None,
    };
    if let Some(opcode) = opcode {
        asm::instruction(asm, format_args!("{opcode} {register}, {register}"));
    }
}

pub(super) fn memory_address(address: &ir::Address) -> Result<String, String> {
    validate_address_registers(address)?;
    let base = address_term(&address.first)?;
    let Some((operator, term)) = address.rest.first() else {
        return Ok(format!("[{base}]"));
    };
    if address.rest.len() > 1 {
        return unsupported("multiple address terms");
    }
    match term {
        ir::AddressTerm::Immediate(value) => {
            let value = match operator {
                ir::AddressOperator::Add => *value,
                ir::AddressOperator::Subtract => -*value,
            };
            Ok(format!("[{base}, #{value}]"))
        }
        ir::AddressTerm::TargetRegister(register) => {
            if *operator == ir::AddressOperator::Subtract {
                return unsupported("negative register address terms");
            }
            Ok(format!("[{base}, {register}]"))
        }
        ir::AddressTerm::ScaledTargetRegister { register, scale } => {
            if *operator == ir::AddressOperator::Subtract {
                return unsupported("negative scaled address terms");
            }
            let shift = address_scale_shift(*scale)?;
            Ok(format!("[{base}, {register}, lsl #{shift}]"))
        }
        ir::AddressTerm::Name(_) => unsupported("symbol address term"),
    }
}

pub(super) fn memory_address_or_materialize(
    asm: &mut String,
    address: &ir::Address,
    slots: &HashMap<String, usize>,
) -> Result<String, String> {
    if matches!(address.first, ir::AddressTerm::TargetRegister(_)) {
        if let Ok(address) = memory_address(address) {
            return Ok(address);
        }
    }

    const SCRATCH: &str = "x15";
    if address_uses_register(address, SCRATCH) {
        return unsupported("address uses the address scratch register");
    }
    emit_address(asm, SCRATCH, address, slots)?;
    Ok(format!("[{SCRATCH}]"))
}

pub(super) fn address_uses_register(address: &ir::Address, register: &str) -> bool {
    let uses = |term: &ir::AddressTerm| {
        matches!(
            term,
            ir::AddressTerm::TargetRegister(name)
                | ir::AddressTerm::ScaledTargetRegister { register: name, .. }
                if name == register
        )
    };
    uses(&address.first) || address.rest.iter().any(|(_, term)| uses(term))
}

pub(super) fn validate_address_registers(address: &ir::Address) -> Result<(), String> {
    let validate = |term: &ir::AddressTerm| match term {
        ir::AddressTerm::TargetRegister(register)
        | ir::AddressTerm::ScaledTargetRegister { register, .. }
            if is_aarch64_x_register(register) =>
        {
            Ok(())
        }
        ir::AddressTerm::TargetRegister(register)
        | ir::AddressTerm::ScaledTargetRegister { register, .. } => Err(format!(
            "AArch64 address register must be a 64-bit x register, found {register}"
        )),
        _ => Ok(()),
    };
    validate(&address.first)?;
    for (_, term) in &address.rest {
        validate(term)?;
    }
    Ok(())
}

pub(super) fn operand_uses_register(operand: &ir::Operand, register: &str) -> bool {
    match operand {
        ir::Operand::TargetRegister(name) => name == register,
        ir::Operand::Memory { address, .. } | ir::Operand::AddressOf(address) => {
            address_uses_register(address, register)
        }
        ir::Operand::Converted { operand, .. } | ir::Operand::Cast { operand, .. } => {
            operand_uses_register(operand, register)
        }
        _ => false,
    }
}

pub(super) fn address_scale_shift(scale: i64) -> Result<i64, String> {
    match scale {
        1 => Ok(0),
        2 => Ok(1),
        4 => Ok(2),
        8 => Ok(3),
        _ => unsupported("unsupported address scale"),
    }
}

pub(super) fn address_term(term: &ir::AddressTerm) -> Result<String, String> {
    match term {
        ir::AddressTerm::TargetRegister(register) => Ok(register.clone()),
        ir::AddressTerm::Immediate(value) => Ok(format!("#{value}")),
        ir::AddressTerm::ScaledTargetRegister { register, scale } => {
            let shift = address_scale_shift(*scale)?;
            Ok(format!("{register}, lsl #{shift}"))
        }
        ir::AddressTerm::Name(name) => Ok(name.clone()),
    }
}
