use super::*;

pub(super) fn emit_intrinsic(
    asm: &mut String,
    destination: &str,
    op: crate::ast::IntrinsicOp,
    width: crate::ast::MemoryWidth,
    args: &[ir::Operand],
    slots: &HashMap<String, usize>,
) -> Result<(), String> {
    if matches!(op, crate::ast::IntrinsicOp::Sqrt)
        && !matches!(
            width,
            crate::ast::MemoryWidth::F32 | crate::ast::MemoryWidth::F64
        )
    {
        let source = args.first().ok_or("sqrt requires an operand")?;
        if let ir::Operand::Immediate(value) = source {
            if let Some(folded) = crate::lower::fold_integer_sqrt(*value) {
                let result = integer_register_for_width(destination, width);
                return emit_value(asm, &result, &ir::Operand::Immediate(folded), slots);
            }
        }
        emit_value(asm, "x16", source, slots)?;
        emit_aarch64_narrow_extend(asm, "w16", width);
        let bits = integer_width_bits(width)?;
        let register = integer_register_for_width("x16", width);
        let result = integer_register_for_width(destination, width);
        let id = next_label_id();
        let negative = format!(".L.__subsea.aarch64.sqrt_negative_{id}");
        let after_negative = format!(".L.__subsea.aarch64.sqrt_after_negative_{id}");
        if is_signed_integer_width(width) {
            asm::instruction(
                asm,
                format_args!("tbnz {register}, #{}, {negative}", bits - 1),
            );
        }
        let loop_label = format!(".L.__subsea.aarch64.sqrt_loop_{id}");
        let skip = format!(".L.__subsea.aarch64.sqrt_skip_{id}");
        let done = format!(".L.__subsea.aarch64.sqrt_done_{id}");
        let reg_bits_minus_1 = if bits == 64 { 63 } else { 31 };
        asm::instruction(
            asm,
            format_args!(
                "mov {r2}, #0\n  cbz {r}, {done}\n  clz {r4}, {r}\n  mov {r3}, #{reg_bits_minus_1}\n  sub {r4}, {r3}, {r4}\n  bic {r4}, {r4}, #1\n  mov {r3}, #1\n  lsl {r3}, {r3}, {r4}\n{loop_label}:\n  cbz {r3}, {done}\n  add {r4}, {r2}, {r3}\n  cmp {r}, {r4}\n  blo {skip}\n  sub {r}, {r}, {r4}\n  lsr {r2}, {r2}, #1\n  add {r2}, {r2}, {r3}\n  lsr {r3}, {r3}, #2\n  b {loop_label}\n{skip}:\n  lsr {r2}, {r2}, #1\n  lsr {r3}, {r3}, #2\n  b {loop_label}\n{done}:\n  mov {result}, {r2}",
                r = register,
                r2 = integer_register_for_width("x17", width),
                r3 = integer_register_for_width("x18", width),
                r4 = integer_register_for_width("x19", width),
                result = result,
            ),
        );
        if is_signed_integer_width(width) {
            asm::branch(asm, "b", &after_negative);
            asm::label(asm, &negative);
            asm::instruction(asm, "brk #0");
            asm::label(asm, &after_negative);
        }
        return Ok(());
    }
    if matches!(
        op,
        crate::ast::IntrinsicOp::Min | crate::ast::IntrinsicOp::Max
    ) && !matches!(
        width,
        crate::ast::MemoryWidth::F32 | crate::ast::MemoryWidth::F64
    ) {
        let lhs = args.first().ok_or("min/max requires two operands")?;
        let rhs = args.get(1).ok_or("min/max requires two operands")?;
        emit_value(asm, "x16", lhs, slots)?;
        emit_value(asm, "x17", rhs, slots)?;
        emit_aarch64_narrow_extend(asm, "w16", width);
        emit_aarch64_narrow_extend(asm, "w17", width);
        let lhs_register = integer_register_for_width("x16", width);
        let rhs_register = integer_register_for_width("x17", width);
        asm::instruction(asm, format_args!("cmp {lhs_register}, {rhs_register}"));
        let condition = if matches!(op, crate::ast::IntrinsicOp::Min) {
            if is_signed_integer_width(width) {
                "lt"
            } else {
                "lo"
            }
        } else if is_signed_integer_width(width) {
            "gt"
        } else {
            "hi"
        };
        let lhs = lhs_register;
        let rhs = rhs_register;
        let destination = integer_register_for_width(destination, width);
        asm::instruction(
            asm,
            format_args!("csel {destination}, {lhs}, {rhs}, {condition}"),
        );
        return Ok(());
    }
    let suffix = match width {
        crate::ast::MemoryWidth::F32 => "s",
        crate::ast::MemoryWidth::F64 => "d",
        _ => return unsupported("non-floating intrinsic"),
    };
    let destination = float_register(destination, suffix)?;
    let first = args.first().ok_or("intrinsic requires an operand")?;
    emit_float_operand(asm, "v16", suffix, first, slots)?;
    if matches!(
        op,
        crate::ast::IntrinsicOp::Min | crate::ast::IntrinsicOp::Max
    ) {
        let second = args.get(1).ok_or("min/max requires two operands")?;
        emit_float_operand(asm, "v17", suffix, second, slots)?;
    }
    let opcode = match op {
        crate::ast::IntrinsicOp::Ceil => "frintp",
        crate::ast::IntrinsicOp::Floor => "frintm",
        crate::ast::IntrinsicOp::Max => "fmax",
        crate::ast::IntrinsicOp::Min => "fmin",
        crate::ast::IntrinsicOp::Round => "frintn",
        crate::ast::IntrinsicOp::Sqrt => "fsqrt",
        crate::ast::IntrinsicOp::Trunc => "frintz",
    };
    if matches!(
        op,
        crate::ast::IntrinsicOp::Min | crate::ast::IntrinsicOp::Max
    ) {
        asm::instruction(
            asm,
            format_args!("{opcode} {destination}, {suffix}16, {suffix}17"),
        );
    } else {
        asm::instruction(asm, format_args!("{opcode} {destination}, {suffix}16"));
    }
    Ok(())
}

