use super::*;

pub(super) fn ir_value_uses_linux_reserve(value: &ir::Value) -> bool {
    matches!(value, ir::Value::PlatformReserve { .. })
}

pub(super) fn emit_ir_jmp_instruction(
    asm: &mut String,
    target: &ir::ControlTarget,
    condition: Option<&ir::Condition>,
    labels: &LabelSymbols,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    index: usize,
) -> Result<(), String> {
    if condition.is_none() {
        match target {
            ir::ControlTarget::Label(target) => {
                asm::jump(asm, asm::Operand::Address(labels.emit_label(target)));
            }
            ir::ControlTarget::Operand(operand) => {
                validate_ir_indirect_control_target("jmp", operand, strings, label_name, stack)?;
                let operand = emit_ir_operand(operand, strings, label_name, stack)?;
                asm::jump(asm, asm::Operand::Address(operand));
            }
        }
        return Ok(());
    }

    match target {
        ir::ControlTarget::Label(target) => emit_ir_condition_jump(
            asm,
            &labels.emit_label(target),
            condition.unwrap(),
            true,
            strings,
            label_name,
            stack,
            index,
        ),
        ir::ControlTarget::Operand(operand) => {
            validate_ir_indirect_control_target("jmp", operand, strings, label_name, stack)?;
            let operand = emit_ir_operand(operand, strings, label_name, stack)?;
            let skip_label = format!(".L.__subsea.{label_name}.indirect_jmp_{index}_skip");
            emit_ir_condition_jump(
                asm,
                &skip_label,
                condition.unwrap(),
                false,
                strings,
                label_name,
                stack,
                index,
            )?;
            asm::jump(asm, asm::Operand::Address(operand));
            asm::label(asm, skip_label);
            Ok(())
        }
    }
}

pub(super) fn is_ir_immediate(operand: &ir::Operand) -> bool {
    matches!(operand, ir::Operand::Immediate(_))
}

pub(super) fn ir_operand_uses_register_family(operand: &ir::Operand, family: &str) -> bool {
    let uses = |register: &str| register_family(register) == register_family(family);
    match operand {
        ir::Operand::TargetRegister(register) => uses(register),
        ir::Operand::Memory { address, .. } | ir::Operand::AddressOf(address) => {
            ir_address_uses_register_family(address, &uses)
        }
        ir::Operand::Converted { operand, .. } | ir::Operand::Cast { operand, .. } => {
            ir_operand_uses_register_family(operand, family)
        }
        _ => false,
    }
}

pub(super) fn ir_address_uses_register_family(
    address: &ir::Address,
    uses: &impl Fn(&str) -> bool,
) -> bool {
    let term_uses = |term: &ir::AddressTerm| match term {
        ir::AddressTerm::TargetRegister(register)
        | ir::AddressTerm::ScaledTargetRegister { register, .. } => uses(register),
        _ => false,
    };
    term_uses(&address.first) || address.rest.iter().any(|(_, term)| term_uses(term))
}

pub(super) fn ir_condition_is_float(
    condition: &ir::Condition,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<bool, String> {
    Ok(matches!(condition, ir::Condition::Compare { .. })
        && resolve_ir_float_compare_width(condition, strings, label_name, stack)?.is_some())
}

pub(super) fn resolve_ir_float_compare_width(
    condition: &ir::Condition,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<Option<MemoryWidth>, String> {
    let ir::Condition::Compare { lhs, op, rhs } = condition else {
        return Ok(None);
    };
    if let Some(width) = float_compare_width(*op) {
        return Ok(Some(width));
    }
    if !matches!(
        op,
        CompareOp::Equal
            | CompareOp::NotEqual
            | CompareOp::Less
            | CompareOp::LessEqual
            | CompareOp::Greater
            | CompareOp::GreaterEqual
    ) {
        return Ok(None);
    }

    let lhs_width = ir_operand_float_width(lhs, strings, label_name, stack);
    let rhs_width = ir_operand_float_width(rhs, strings, label_name, stack);
    match (lhs_width, rhs_width) {
        (Some(left), Some(right)) if left == right => Ok(Some(left)),
        (Some(left), None) if ir_can_use_float_context(rhs) => Ok(Some(left)),
        (None, Some(right)) if ir_can_use_float_context(lhs) => Ok(Some(right)),
        (Some(_), Some(_)) => Err(String::from(
            "Floating-point comparison operands must have matching widths",
        )),
        _ => Ok(None),
    }
}

pub(super) fn ir_operand_float_width(
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Option<MemoryWidth> {
    match operand {
        ir::Operand::Memory { .. } | ir::Operand::Name(_) => {
            ir_operand_memory_width(operand, strings, stack).filter(|width| width.is_float())
        }
        _ => None,
    }
    .or_else(|| match operand {
        ir::Operand::Name(name) => strings
            .float_bindings
            .get(&(label_name.to_owned(), name.clone()))
            .map(|binding| binding.width),
        _ => None,
    })
}

pub(super) fn ir_can_use_float_context(operand: &ir::Operand) -> bool {
    matches!(
        operand,
        ir::Operand::TargetRegister(_)
            | ir::Operand::FloatLiteral(_)
            | ir::Operand::Memory { .. }
            | ir::Operand::Name(_)
    )
}

pub(super) fn validate_ir_float_compare_operand(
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
        ir::Operand::Memory { .. } => match ir_operand_memory_width(operand, strings, stack) {
            Some(resolved_width) if resolved_width == width => Ok(()),
            Some(MemoryWidth::F32 | MemoryWidth::F64) => Err(format!(
                "{name} width must match the floating-point operator width"
            )),
            Some(_) => Err(format!(
                "{name} must be an XMM register or floating-point memory operand"
            )),
            None => Err(format!(
                "{name} memory operand requires an explicit f32 or f64 width"
            )),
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

pub(super) fn try_emit_ir_cmov_assign_if(
    asm: &mut String,
    dst: &ir::Operand,
    value: &ir::Value,
    condition: &ir::Condition,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<bool, String> {
    let (
        ir::Operand::TargetRegister(dst_reg),
        ir::Value::Operand(ir::Operand::TargetRegister(src_reg)),
    ) = (dst, value)
    else {
        return Ok(false);
    };
    if is_xmm_register(dst_reg) || is_xmm_register(src_reg) {
        return Ok(false);
    }
    let Some(dst_width) = register_width(dst_reg) else {
        return Ok(false);
    };
    if !matches!(dst_width, Width::Bits16 | Width::Bits32 | Width::Bits64) {
        return Ok(false);
    }
    if register_width(src_reg) != Some(dst_width) {
        return Ok(false);
    }
    if resolve_ir_float_compare_width(condition, strings, label_name, stack)?.is_some() {
        return Ok(false);
    }

    match condition {
        ir::Condition::Compare { lhs, op, rhs } => {
            let (lhs, rhs, op) = normalize_ir_compare(lhs, rhs, *op, strings, label_name)?;
            validate_resolved_integer_compare_op(op)?;
            validate_ir_condition_operand(lhs, strings, label_name, stack)?;
            validate_ir_condition_operand(rhs, strings, label_name, stack)?;
            let use_test = matches!(op, CompareOp::Equal | CompareOp::NotEqual)
                && matches!(lhs, ir::Operand::TargetRegister(register) if !is_xmm_register(register))
                && matches!(rhs, ir::Operand::Immediate(0));
            let lhs = emit_ir_operand(lhs, strings, label_name, stack)?;
            let rhs = emit_ir_operand(rhs, strings, label_name, stack)?;
            if use_test {
                asm::compare(
                    asm,
                    "test",
                    asm::Operand::Address(lhs.clone()),
                    asm::Operand::Address(lhs),
                );
            } else {
                asm::compare(
                    asm,
                    "cmp",
                    asm::Operand::Address(lhs),
                    asm::Operand::Address(rhs),
                );
            }
            asm::instruction(
                asm,
                format_args!("{} {dst_reg}, {src_reg}", compare_cmov_opcode(op)),
            );
            Ok(true)
        }
        ir::Condition::BitwiseAndZero { lhs, rhs, op } => {
            if !matches!(op, CompareOp::Equal | CompareOp::NotEqual) {
                return Err(String::from(
                    "Bitwise-and conditions only support == 0 or != 0",
                ));
            }
            validate_ir_test_condition_operands(lhs, rhs, *op, strings, label_name, stack)?;
            let lhs = emit_ir_operand(lhs, strings, label_name, stack)?;
            let rhs = emit_ir_operand(rhs, strings, label_name, stack)?;
            asm::compare(
                asm,
                "test",
                asm::Operand::Address(lhs),
                asm::Operand::Address(rhs),
            );
            asm::instruction(
                asm,
                format_args!("{} {dst_reg}, {src_reg}", compare_cmov_opcode(*op)),
            );
            Ok(true)
        }
    }
}

pub(super) fn compare_cmov_opcode(op: CompareOp) -> &'static str {
    match op {
        CompareOp::Equal => "cmove",
        CompareOp::NotEqual => "cmovne",
        CompareOp::SignedLess => "cmovl",
        CompareOp::SignedLessEqual => "cmovle",
        CompareOp::SignedGreater => "cmovg",
        CompareOp::SignedGreaterEqual => "cmovge",
        CompareOp::UnsignedLess => "cmovb",
        CompareOp::UnsignedLessEqual => "cmovbe",
        CompareOp::UnsignedGreater => "cmova",
        CompareOp::UnsignedGreaterEqual => "cmovae",
        _ => unreachable!(),
    }
}

pub(super) fn emit_ir_condition_jump(
    asm: &mut String,
    target: &str,
    condition: &ir::Condition,
    jump_if_true: bool,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    index: usize,
) -> Result<(), String> {
    match condition {
        ir::Condition::Compare { lhs, op, rhs } => {
            if let Some(width) =
                resolve_ir_float_compare_width(condition, strings, label_name, stack)?
            {
                return emit_ir_float_conditional_jump(
                    asm,
                    target,
                    lhs,
                    *op,
                    rhs,
                    width,
                    jump_if_true,
                    strings,
                    label_name,
                    stack,
                    index,
                );
            }
            let (lhs, rhs, op) = normalize_ir_compare(lhs, rhs, *op, strings, label_name)?;
            validate_resolved_integer_compare_op(op)?;
            validate_ir_condition_operand(lhs, strings, label_name, stack)?;
            validate_ir_condition_operand(rhs, strings, label_name, stack)?;
            let use_test = matches!(op, CompareOp::Equal | CompareOp::NotEqual)
                && matches!(lhs, ir::Operand::TargetRegister(register) if !is_xmm_register(register))
                && matches!(rhs, ir::Operand::Immediate(0));
            let lhs = emit_ir_operand(lhs, strings, label_name, stack)?;
            let rhs = emit_ir_operand(rhs, strings, label_name, stack)?;
            let op = if jump_if_true {
                op
            } else {
                invert_compare_op(op)
            };
            if use_test {
                asm::compare(
                    asm,
                    String::from("test"),
                    asm::Operand::Address(lhs.clone()),
                    asm::Operand::Address(lhs),
                );
            } else {
                asm::compare(
                    asm,
                    String::from("cmp"),
                    asm::Operand::Address(lhs),
                    asm::Operand::Address(rhs),
                );
            }
            asm::branch(
                asm,
                compare_jump_opcode(op).to_owned(),
                asm::Operand::Address(target.to_owned()),
            );
            Ok(())
        }
        ir::Condition::BitwiseAndZero { lhs, rhs, op } => {
            if !matches!(op, CompareOp::Equal | CompareOp::NotEqual) {
                return Err(String::from(
                    "Bitwise-and conditions only support == 0 or != 0",
                ));
            }
            validate_ir_condition_operand(lhs, strings, label_name, stack)?;
            validate_ir_condition_operand(rhs, strings, label_name, stack)?;
            let lhs = emit_ir_operand(lhs, strings, label_name, stack)?;
            let rhs = emit_ir_operand(rhs, strings, label_name, stack)?;
            let jump = match (*op, jump_if_true) {
                (CompareOp::Equal, true) | (CompareOp::NotEqual, false) => "je",
                (CompareOp::NotEqual, true) | (CompareOp::Equal, false) => "jne",
                _ => unreachable!(),
            };
            asm::compare(
                asm,
                String::from("test"),
                asm::Operand::Address(lhs),
                asm::Operand::Address(rhs),
            );
            asm::branch(
                asm,
                jump.to_owned(),
                asm::Operand::Address(target.to_owned()),
            );
            Ok(())
        }
    }
}

pub(super) fn emit_ir_float_conditional_jump(
    asm: &mut String,
    target: &str,
    lhs: &ir::Operand,
    op: CompareOp,
    rhs: &ir::Operand,
    width: MemoryWidth,
    jump_if_true: bool,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
    index: usize,
) -> Result<(), String> {
    validate_ir_float_compare_operand(
        "Floating-point comparison left operand",
        lhs,
        width,
        strings,
        label_name,
        stack,
    )?;
    validate_ir_float_compare_operand(
        "Floating-point comparison right operand",
        rhs,
        width,
        strings,
        label_name,
        stack,
    )?;

    if ir_operand_is_memory(lhs, stack) && ir_operand_is_memory(rhs, stack) {
        return Err(String::from(
            "Floating-point comparison cannot use memory for both operands",
        ));
    }

    let lhs = emit_ir_float_operand(lhs, width, strings, label_name, stack)?;
    let rhs = emit_ir_float_operand(rhs, width, strings, label_name, stack)?;
    let ordered_label = format!(".L.__subsea.{label_name}.fcmp_{index}_ordered");

    asm::instruction(
        asm,
        format_args!("{} {lhs}, {rhs}", float_compare_opcode(width)),
    );
    if jump_if_true {
        asm::branch(asm, "jp", asm::Operand::Address(ordered_label.clone()));
    } else {
        asm::branch(asm, "jp", asm::Operand::Address(target.to_owned()));
    }
    let op = if jump_if_true {
        op
    } else {
        invert_compare_op(op)
    };
    asm::branch(
        asm,
        float_compare_jump_opcode(op),
        asm::Operand::Address(target.to_owned()),
    );
    if jump_if_true {
        asm::label(asm, ordered_label);
    }
    Ok(())
}

pub(super) fn normalize_ir_compare<'a>(
    lhs: &'a ir::Operand,
    rhs: &'a ir::Operand,
    op: CompareOp,
    strings: &StringTable,
    label_name: &str,
) -> Result<(&'a ir::Operand, &'a ir::Operand, CompareOp), String> {
    let lhs_immediate = ir_operand_immediate_value(lhs, strings, label_name).is_some();
    let rhs_immediate = ir_operand_immediate_value(rhs, strings, label_name).is_some();
    if lhs_immediate {
        if rhs_immediate {
            return Err(String::from("Comparison cannot use two immediate operands"));
        }
        Ok((rhs, lhs, reverse_compare_op(op)))
    } else {
        Ok((lhs, rhs, op))
    }
}

pub(super) fn emit_ir_call_instruction(
    asm: &mut String,
    target: &ir::ControlTarget,
    labels: &LabelSymbols,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    match target {
        ir::ControlTarget::Label(target) => {
            asm::call(asm, asm::Operand::Address(labels.emit_label(target)));
            Ok(())
        }
        ir::ControlTarget::Operand(operand) => {
            validate_ir_indirect_control_target("call", operand, strings, label_name, stack)?;
            let operand = emit_ir_operand(operand, strings, label_name, stack)?;
            asm::call(asm, asm::Operand::Address(operand));
            Ok(())
        }
    }
}

pub(super) fn validate_ir_indirect_control_target(
    instruction: &str,
    operand: &ir::Operand,
    _strings: &StringTable,
    _label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let width = match operand {
        ir::Operand::TargetRegister(register) => {
            if is_xmm_register(register) {
                return Err(format!(
                    "indirect {instruction} target must be a 64-bit integer register or memory operand"
                ));
            }
            register_width(register)
        }
        ir::Operand::Memory { width, .. } => width.map(memory_width_bits),
        ir::Operand::Name(name) => {
            stack_scalar_slot(stack, name).map(|(_, width)| memory_width_bits(width))
        }
        _ => None,
    };

    match width {
        Some(Width::Bits64) => Ok(()),
        Some(width) => Err(format!(
            "indirect {instruction} target must be 64-bit, found {}-bit operand",
            width.bits()
        )),
        None => Err(format!(
            "indirect {instruction} target must be a 64-bit register or memory operand"
        )),
    }
}

pub(super) fn emit_ir_return_instruction(
    asm: &mut String,
    instruction: &ir::Instruction,
    stack: &StackFrame,
    spec: TargetSpec,
) {
    if !matches!(instruction, ir::Instruction::Ret) {
        return;
    }

    if stack.has_slots() {
        emit_frame_epilogue(asm, spec);
    }
    asm::ret(asm);
}

pub(super) fn reverse_compare_op(op: CompareOp) -> CompareOp {
    match op {
        CompareOp::Equal => CompareOp::Equal,
        CompareOp::NotEqual => CompareOp::NotEqual,
        CompareOp::Less => CompareOp::Greater,
        CompareOp::LessEqual => CompareOp::GreaterEqual,
        CompareOp::Greater => CompareOp::Less,
        CompareOp::GreaterEqual => CompareOp::LessEqual,
        CompareOp::SignedLess => CompareOp::SignedGreater,
        CompareOp::SignedLessEqual => CompareOp::SignedGreaterEqual,
        CompareOp::SignedGreater => CompareOp::SignedLess,
        CompareOp::SignedGreaterEqual => CompareOp::SignedLessEqual,
        CompareOp::UnsignedLess => CompareOp::UnsignedGreater,
        CompareOp::UnsignedLessEqual => CompareOp::UnsignedGreaterEqual,
        CompareOp::UnsignedGreater => CompareOp::UnsignedLess,
        CompareOp::UnsignedGreaterEqual => CompareOp::UnsignedLessEqual,
        CompareOp::FloatEqual(_)
        | CompareOp::FloatNotEqual(_)
        | CompareOp::FloatLess(_)
        | CompareOp::FloatLessEqual(_)
        | CompareOp::FloatGreater(_)
        | CompareOp::FloatGreaterEqual(_) => op,
    }
}

pub(super) fn invert_compare_op(op: CompareOp) -> CompareOp {
    match op {
        CompareOp::Equal => CompareOp::NotEqual,
        CompareOp::NotEqual => CompareOp::Equal,
        CompareOp::Less => CompareOp::GreaterEqual,
        CompareOp::LessEqual => CompareOp::Greater,
        CompareOp::Greater => CompareOp::LessEqual,
        CompareOp::GreaterEqual => CompareOp::Less,
        CompareOp::SignedLess => CompareOp::SignedGreaterEqual,
        CompareOp::SignedLessEqual => CompareOp::SignedGreater,
        CompareOp::SignedGreater => CompareOp::SignedLessEqual,
        CompareOp::SignedGreaterEqual => CompareOp::SignedLess,
        CompareOp::UnsignedLess => CompareOp::UnsignedGreaterEqual,
        CompareOp::UnsignedLessEqual => CompareOp::UnsignedGreater,
        CompareOp::UnsignedGreater => CompareOp::UnsignedLessEqual,
        CompareOp::UnsignedGreaterEqual => CompareOp::UnsignedLess,
        CompareOp::FloatEqual(width) => CompareOp::FloatNotEqual(width),
        CompareOp::FloatNotEqual(width) => CompareOp::FloatEqual(width),
        CompareOp::FloatLess(width) => CompareOp::FloatGreaterEqual(width),
        CompareOp::FloatLessEqual(width) => CompareOp::FloatGreater(width),
        CompareOp::FloatGreater(width) => CompareOp::FloatLessEqual(width),
        CompareOp::FloatGreaterEqual(width) => CompareOp::FloatLess(width),
    }
}

pub(super) fn validate_resolved_integer_compare_op(op: CompareOp) -> Result<(), String> {
    match op {
        CompareOp::Less => Err(String::from(
            "Comparison '<' must specify signedness; use i< or u<",
        )),
        CompareOp::LessEqual => Err(String::from(
            "Comparison '<=' must specify signedness; use i<= or u<=",
        )),
        CompareOp::Greater => Err(String::from(
            "Comparison '>' must specify signedness; use i> or u>",
        )),
        CompareOp::GreaterEqual => Err(String::from(
            "Comparison '>=' must specify signedness; use i>= or u>=",
        )),
        _ => Ok(()),
    }
}

pub(super) fn float_compare_width(op: CompareOp) -> Option<MemoryWidth> {
    match op {
        CompareOp::FloatEqual(width)
        | CompareOp::FloatNotEqual(width)
        | CompareOp::FloatLess(width)
        | CompareOp::FloatLessEqual(width)
        | CompareOp::FloatGreater(width)
        | CompareOp::FloatGreaterEqual(width) => Some(width),
        _ => None,
    }
}

pub(super) fn float_math_op_from_integer_op(op: MathOp) -> FloatMathOp {
    match op {
        MathOp::Add => FloatMathOp::Add,
        MathOp::Multiply => FloatMathOp::Multiply,
        MathOp::Subtract => FloatMathOp::Subtract,
        _ => unreachable!(),
    }
}

pub(super) fn math_op_symbol(op: MathOp) -> &'static str {
    match op {
        MathOp::Add => "+",
        MathOp::BitAnd => "&",
        MathOp::BitOr => "|",
        MathOp::BitXor => "^",
        MathOp::Multiply => "*",
        MathOp::Power => "**",
        MathOp::ShiftLeft => "<<",
        MathOp::ShiftRightArithmetic => "i>>",
        MathOp::ShiftRightLogical => ">>",
        MathOp::Subtract => "-",
    }
}

pub(super) fn integer_op_can_be_float(op: MathOp) -> bool {
    matches!(op, MathOp::Add | MathOp::Multiply | MathOp::Subtract)
}

pub(super) fn is_commutative_math_op(op: MathOp) -> bool {
    matches!(
        op,
        MathOp::Add | MathOp::Multiply | MathOp::BitAnd | MathOp::BitOr | MathOp::BitXor
    )
}

pub(super) fn is_shift_math_op(op: MathOp) -> bool {
    matches!(
        op,
        MathOp::ShiftLeft | MathOp::ShiftRightArithmetic | MathOp::ShiftRightLogical
    )
}

pub(super) fn emit_ir_boolean_condition_assignment(
    asm: &mut String,
    dst: &ir::Operand,
    condition: &ir::Condition,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let set_opcode = match condition {
        ir::Condition::Compare { lhs, op, rhs } => {
            let (lhs, rhs, op) = normalize_ir_compare(lhs, rhs, *op, strings, label_name)?;
            validate_resolved_integer_compare_op(op)?;
            validate_ir_compare_operands(lhs, rhs, strings, label_name, stack)?;
            let use_test = matches!(op, CompareOp::Equal | CompareOp::NotEqual)
                && matches!(lhs, ir::Operand::TargetRegister(register) if !is_xmm_register(register))
                && matches!(rhs, ir::Operand::Immediate(0));
            let lhs = emit_ir_operand(lhs, strings, label_name, stack)?;
            let rhs = emit_ir_operand(rhs, strings, label_name, stack)?;
            if use_test {
                asm::instruction(asm, format_args!("test {lhs}, {lhs}"));
            } else {
                asm::instruction(asm, format_args!("cmp {lhs}, {rhs}"));
            }
            compare_set_opcode(op)
        }
        ir::Condition::BitwiseAndZero { lhs, rhs, op } => {
            validate_ir_test_condition_operands(lhs, rhs, *op, strings, label_name, stack)?;
            let lhs = emit_ir_operand(lhs, strings, label_name, stack)?;
            let rhs = emit_ir_operand(rhs, strings, label_name, stack)?;
            asm::instruction(asm, format_args!("test {lhs}, {rhs}"));
            match op {
                CompareOp::Equal => "sete",
                CompareOp::NotEqual => "setne",
                _ => unreachable!(),
            }
        }
    };

    emit_ir_setcc_result(asm, set_opcode, dst, strings, label_name, stack)
}

pub(super) fn validate_ir_condition_operand(
    operand: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    let _ = ir_machine_operand(operand, strings, label_name, stack)?;
    Ok(())
}

pub(super) fn validate_ir_compare_operands(
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if ir_operand_is_float(lhs, strings, label_name, stack)
        || ir_operand_is_float(rhs, strings, label_name, stack)
    {
        return Err(String::from(
            "Floating-point operands cannot be compared yet",
        ));
    }
    if matches!(lhs, ir::Operand::Pointer(_) | ir::Operand::AddressOf(_))
        || matches!(rhs, ir::Operand::Pointer(_) | ir::Operand::AddressOf(_))
    {
        return Err(String::from("Comparison cannot use an address-of operand"));
    }
    if ir_operand_is_memory(lhs, stack) && ir_operand_is_memory(rhs, stack) {
        return Err(String::from(
            "Comparison cannot use memory for both operands",
        ));
    }
    match (
        ir_operand_width(lhs, strings, label_name, stack),
        ir_operand_width(rhs, strings, label_name, stack),
    ) {
        (Some(lhs_width), Some(rhs_width)) if lhs_width != rhs_width => {
            return Err(format!(
                "Cannot compare {}-bit operand with {}-bit operand",
                lhs_width.bits(),
                rhs_width.bits()
            ));
        }
        _ => {}
    }
    if let (Some(value), Some(width)) = (
        ir_operand_immediate_value(rhs, strings, label_name),
        ir_operand_width(lhs, strings, label_name, stack),
    ) {
        validate_immediate_range(value, ImmediateDestination::Register(width))?;
    }
    if ir_operand_immediate_value(rhs, strings, label_name).is_some()
        && matches!(lhs, ir::Operand::Memory { width: None, .. })
        && ir_operand_memory_width(lhs, strings, stack).is_none()
    {
        return Err(String::from(
            "Cannot compare an immediate value with memory without an explicit width",
        ));
    }
    Ok(())
}

pub(super) fn validate_ir_test_condition_operands(
    lhs: &ir::Operand,
    rhs: &ir::Operand,
    op: CompareOp,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    if !matches!(op, CompareOp::Equal | CompareOp::NotEqual) {
        return Err(String::from(
            "Bitwise-and conditions only support == 0 or != 0",
        ));
    }
    validate_ir_copy_assignment(rhs, lhs, strings, label_name, stack)
}

pub(super) fn validate_ir_boolean_destination(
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
            | ir::Operand::FloatLiteral(_)
    ) || matches!(dst, ir::Operand::Name(name) if stack_scalar_slot(stack, name).is_none())
    {
        return Err(String::from(
            "Boolean assignment destination must be a register or integer memory operand",
        ));
    }
    if matches!(dst, ir::Operand::TargetRegister(name) if is_xmm_register(name))
        || ir_operand_is_float(dst, strings, label_name, stack)
    {
        return Err(String::from(
            "Boolean assignment destination must be an integer register or memory operand",
        ));
    }
    Ok(())
}

pub(super) fn emit_ir_setcc_result(
    asm: &mut String,
    set_opcode: &str,
    dst: &ir::Operand,
    strings: &StringTable,
    label_name: &str,
    stack: &StackFrame,
) -> Result<(), String> {
    validate_ir_boolean_destination(dst, strings, label_name, stack)?;
    let width = ir_operand_width(dst, strings, label_name, stack).ok_or_else(|| {
        String::from("Boolean assignment destination must have a known integer width")
    })?;
    if width == Width::Bits8 {
        if let ir::Operand::TargetRegister(register) = dst {
            asm::instruction(asm, format_args!("{set_opcode} {register}"));
            return Ok(());
        }
    }

    let temp = if !ir_operand_address_uses_register_family(
        dst,
        &ir::Operand::TargetRegister(String::from("r10")),
    ) {
        "r10"
    } else if !ir_operand_address_uses_register_family(
        dst,
        &ir::Operand::TargetRegister(String::from("r11")),
    ) {
        "r11"
    } else {
        return Err(String::from(
            "Boolean assignment destination address cannot use both r10 and r11",
        ));
    };
    asm::instruction(asm, format_args!("{set_opcode} {temp}b"));
    let emitted_dst = emit_ir_operand(dst, strings, label_name, stack)?;
    if ir_operand_is_memory(dst, stack) {
        if width != Width::Bits8 {
            asm::instruction(asm, format_args!("movzx {temp}d, {temp}b"));
        }
        let suffix = match width {
            Width::Bits8 => "b",
            Width::Bits16 => "w",
            Width::Bits32 => "d",
            Width::Bits64 => "",
        };
        asm::instruction(asm, format_args!("mov {emitted_dst}, {temp}{suffix}"));
    } else {
        asm::instruction(asm, format_args!("movzx {emitted_dst}, {temp}b"));
    }
    Ok(())
}
