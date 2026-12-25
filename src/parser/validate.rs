use crate::ast::{
    AddressOperator, AddressTerm, AssignmentTarget, AssignmentValue, BindingValue, CompareOp,
    ControlTarget, DataDeclaration, DataItem, ExprOp, Expression, FloatMathOp, Instruction,
    IntrinsicOp, Label, MathOp, MemoryDeclaration, MemoryValue, MemoryWidth, Operand, PrintFormat,
    PrintPart, Program,
};
use crate::grammar::Token;
use std::collections::{HashMap, HashSet};

pub(super) fn mangle_local_label(parent: &str, name: &str) -> String {
    format!(".L.{parent}.{name}")
}

pub(super) fn compare_op(token: &Token) -> Option<CompareOp> {
    Some(match token {
        Token::EqualsEquals => CompareOp::Equal,
        Token::NotEquals => CompareOp::NotEqual,
        Token::F32EqualsEquals => CompareOp::FloatEqual(MemoryWidth::F32),
        Token::F32NotEquals => CompareOp::FloatNotEqual(MemoryWidth::F32),
        Token::F32Less => CompareOp::FloatLess(MemoryWidth::F32),
        Token::F32LessEquals => CompareOp::FloatLessEqual(MemoryWidth::F32),
        Token::F32Greater => CompareOp::FloatGreater(MemoryWidth::F32),
        Token::F32GreaterEquals => CompareOp::FloatGreaterEqual(MemoryWidth::F32),
        Token::F64EqualsEquals => CompareOp::FloatEqual(MemoryWidth::F64),
        Token::F64NotEquals => CompareOp::FloatNotEqual(MemoryWidth::F64),
        Token::F64Less => CompareOp::FloatLess(MemoryWidth::F64),
        Token::F64LessEquals => CompareOp::FloatLessEqual(MemoryWidth::F64),
        Token::F64Greater => CompareOp::FloatGreater(MemoryWidth::F64),
        Token::F64GreaterEquals => CompareOp::FloatGreaterEqual(MemoryWidth::F64),
        Token::ILess => CompareOp::SignedLess,
        Token::ILessEquals => CompareOp::SignedLessEqual,
        Token::IGreater => CompareOp::SignedGreater,
        Token::IGreaterEquals => CompareOp::SignedGreaterEqual,
        Token::ULess => CompareOp::UnsignedLess,
        Token::ULessEquals => CompareOp::UnsignedLessEqual,
        Token::UGreater => CompareOp::UnsignedGreater,
        Token::UGreaterEquals => CompareOp::UnsignedGreaterEqual,
        Token::Less => CompareOp::Less,
        Token::LessEquals => CompareOp::LessEqual,
        Token::Greater => CompareOp::Greater,
        Token::GreaterEquals => CompareOp::GreaterEqual,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
pub(super) enum AssignmentOp {
    Binary(MathOp),
    FloatBinary(MemoryWidth, FloatMathOp),
    UnsupportedDivision,
    Wide { signed: bool, division: bool },
}

pub(super) fn assignment_op(token: &Token) -> Option<AssignmentOp> {
    Some(match token {
        Token::Plus => AssignmentOp::Binary(MathOp::Add),
        Token::Ampersand => AssignmentOp::Binary(MathOp::BitAnd),
        Token::Pipe => AssignmentOp::Binary(MathOp::BitOr),
        Token::Caret => AssignmentOp::Binary(MathOp::BitXor),
        Token::ShiftLeft => AssignmentOp::Binary(MathOp::ShiftLeft),
        Token::ShiftRight => AssignmentOp::Binary(MathOp::ShiftRightLogical),
        Token::IShiftRight => AssignmentOp::Binary(MathOp::ShiftRightArithmetic),
        Token::Minus => AssignmentOp::Binary(MathOp::Subtract),
        Token::Star => AssignmentOp::Binary(MathOp::Multiply),
        Token::DoubleStar => AssignmentOp::Binary(MathOp::Power),
        Token::Percent => AssignmentOp::UnsupportedDivision,
        Token::Slash => AssignmentOp::UnsupportedDivision,
        Token::F32Plus => AssignmentOp::FloatBinary(MemoryWidth::F32, FloatMathOp::Add),
        Token::F32Minus => AssignmentOp::FloatBinary(MemoryWidth::F32, FloatMathOp::Subtract),
        Token::F32Star => AssignmentOp::FloatBinary(MemoryWidth::F32, FloatMathOp::Multiply),
        Token::F32Slash => AssignmentOp::FloatBinary(MemoryWidth::F32, FloatMathOp::Divide),
        Token::F64Plus => AssignmentOp::FloatBinary(MemoryWidth::F64, FloatMathOp::Add),
        Token::F64Minus => AssignmentOp::FloatBinary(MemoryWidth::F64, FloatMathOp::Subtract),
        Token::F64Star => AssignmentOp::FloatBinary(MemoryWidth::F64, FloatMathOp::Multiply),
        Token::F64Slash => AssignmentOp::FloatBinary(MemoryWidth::F64, FloatMathOp::Divide),
        Token::ISlash => AssignmentOp::Wide {
            signed: true,
            division: true,
        },
        Token::IPercent => AssignmentOp::UnsupportedDivision,
        Token::IStar => AssignmentOp::Wide {
            signed: true,
            division: false,
        },
        Token::USlash => AssignmentOp::Wide {
            signed: false,
            division: true,
        },
        Token::UPercent => AssignmentOp::UnsupportedDivision,
        Token::UStar => AssignmentOp::Wide {
            signed: false,
            division: false,
        },
        _ => return None,
    })
}

pub(super) fn expression_op(token: &Token) -> Option<(ExprOp, u8, bool)> {
    let op = match token {
        Token::Pipe => (ExprOp::Math(MathOp::BitOr), 1, false),
        Token::Caret => (ExprOp::Math(MathOp::BitXor), 2, false),
        Token::Ampersand => (ExprOp::Math(MathOp::BitAnd), 3, false),
        Token::ShiftLeft => (ExprOp::Math(MathOp::ShiftLeft), 4, false),
        Token::ShiftRight => (ExprOp::Math(MathOp::ShiftRightLogical), 4, false),
        Token::IShiftRight => (ExprOp::Math(MathOp::ShiftRightArithmetic), 4, false),
        Token::Plus => (ExprOp::Math(MathOp::Add), 5, false),
        Token::Minus => (ExprOp::Math(MathOp::Subtract), 5, false),
        Token::Star => (ExprOp::Math(MathOp::Multiply), 6, false),
        Token::ISlash => (ExprOp::Divide { signed: true }, 6, false),
        Token::USlash => (ExprOp::Divide { signed: false }, 6, false),
        Token::IPercent => (ExprOp::Modulo { signed: true }, 6, false),
        Token::UPercent => (ExprOp::Modulo { signed: false }, 6, false),
        Token::Slash | Token::Percent => return None,
        Token::DoubleStar => (ExprOp::Power, 7, true),
        _ => return None,
    };

    Some(op)
}

pub(super) fn expression_assignment_value(expression: Expression) -> AssignmentValue {
    match expression {
        Expression::Operand(operand) => AssignmentValue::Operand(operand),
        Expression::Binary { op, lhs, rhs } => match (*lhs, *rhs, op) {
            (Expression::Operand(lhs), Expression::Operand(rhs), ExprOp::Math(op)) => {
                AssignmentValue::Binary { op, lhs, rhs }
            }
            (lhs, rhs, op) => AssignmentValue::Expression(Expression::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            }),
        },
    }
}

pub(super) fn assignment_value(op: AssignmentOp, lhs: Operand, rhs: Operand) -> AssignmentValue {
    match op {
        AssignmentOp::Binary(op) => AssignmentValue::Binary { op, lhs, rhs },
        AssignmentOp::FloatBinary(width, op) => AssignmentValue::FloatBinary {
            width,
            op,
            lhs,
            rhs,
        },
        AssignmentOp::Wide { signed, division } => {
            if division {
                AssignmentValue::WideDivide { signed, lhs, rhs }
            } else {
                AssignmentValue::WideMultiply { signed, lhs, rhs }
            }
        }
        AssignmentOp::UnsupportedDivision => unreachable!(),
    }
}

pub(super) fn parse_intrinsic_op(name: &str) -> Result<IntrinsicOp, String> {
    match name {
        "ceil" => Ok(IntrinsicOp::Ceil),
        "floor" => Ok(IntrinsicOp::Floor),
        "max" => Ok(IntrinsicOp::Max),
        "min" => Ok(IntrinsicOp::Min),
        "round" => Ok(IntrinsicOp::Round),
        "sqrt" => Ok(IntrinsicOp::Sqrt),
        "trunc" => Ok(IntrinsicOp::Trunc),
        _ => Err(format!("Unknown typed intrinsic call {name:?}")),
    }
}

pub(super) fn validate_intrinsic_arity(op: IntrinsicOp, count: usize) -> Result<(), String> {
    let expected = match op {
        IntrinsicOp::Max | IntrinsicOp::Min => 2,
        IntrinsicOp::Ceil
        | IntrinsicOp::Floor
        | IntrinsicOp::Round
        | IntrinsicOp::Sqrt
        | IntrinsicOp::Trunc => 1,
    };

    if count == expected {
        Ok(())
    } else {
        Err(format!(
            "Typed intrinsic call {} expects {expected} argument(s), found {count}",
            intrinsic_op_name(op)
        ))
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

pub(super) fn parse_integer_binding_value(
    value: &str,
    width: Option<MemoryWidth>,
) -> Result<BindingValue, String> {
    if width.is_some_and(MemoryWidth::is_float) {
        return Err(format!(
            "Integer binding value {value:?} cannot use floating-point width"
        ));
    }

    let value = parse_integer_value(value, false)
        .map_err(|_| format!("Invalid integer binding value {value:?}"))?;

    if let Some(width) = width {
        validate_integer_binding_width(value, width)?;
    }

    Ok(BindingValue::Integer { value, width })
}

pub(super) fn parse_float_binding_value(
    value: &str,
    width: Option<MemoryWidth>,
) -> Result<BindingValue, String> {
    let width = width.ok_or_else(|| {
        format!("Float binding value {value:?} requires an explicit f32 or f64 width")
    })?;

    if !width.is_float() {
        return Err(format!(
            "Float binding value {value:?} requires f32 or f64 width"
        ));
    }

    validate_float_literal(value, width, "binding value")?;

    Ok(BindingValue::Float {
        value: value.to_string(),
        width,
    })
}

pub(super) fn validate_float_literal(
    value: &str,
    width: MemoryWidth,
    context: &str,
) -> Result<(), String> {
    let valid = match width {
        MemoryWidth::F32 => value.parse::<f32>().is_ok_and(f32::is_finite),
        MemoryWidth::F64 => value.parse::<f64>().is_ok_and(f64::is_finite),
        _ => return Err(format!("Float {context} requires f32 or f64 width")),
    };

    if valid {
        Ok(())
    } else {
        Err(format!("Invalid float {context} {value:?}"))
    }
}

pub(super) fn parse_signed_integer(value: &str, negative: bool) -> Result<i128, ()> {
    parse_integer_value(value, negative)
}

pub(super) fn parse_integer_value(value: &str, negative: bool) -> Result<i128, ()> {
    let parsed = if value.starts_with("0x")
        || value.starts_with("0X")
        || value.starts_with("0b")
        || value.starts_with("0B")
    {
        i128::try_from(parse_unsigned_integer(value)?).map_err(|_| ())?
    } else {
        value.parse::<i128>().map_err(|_| ())?
    };

    if negative {
        parsed.checked_neg().ok_or(())
    } else {
        Ok(parsed)
    }
}

pub(super) fn parse_unsigned_integer(value: &str) -> Result<u128, ()> {
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u128::from_str_radix(hex, 16).map_err(|_| ())
    } else if let Some(binary) = value
        .strip_prefix("0b")
        .or_else(|| value.strip_prefix("0B"))
    {
        u128::from_str_radix(binary, 2).map_err(|_| ())
    } else {
        value.parse::<u128>().map_err(|_| ())
    }
}

pub(super) fn parse_integer_value_for_width(
    value: &str,
    negative: bool,
    width: MemoryWidth,
) -> Result<i128, ()> {
    if negative || !matches!(width, MemoryWidth::U64) {
        return parse_integer_value(value, negative);
    }

    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        let parsed = u64::from_str_radix(hex, 16).map_err(|_| ())?;
        Ok(parsed as i128)
    } else if let Some(binary) = value
        .strip_prefix("0b")
        .or_else(|| value.strip_prefix("0B"))
    {
        let parsed = u64::from_str_radix(binary, 2).map_err(|_| ())?;
        Ok(parsed as i128)
    } else {
        parse_integer_value(value, false)
    }
}

pub(super) fn suggest_namespaced_instruction(instruction: &str, suggestion: &str) -> String {
    format!("Unknown instruction \"{instruction}\"; did you mean {suggestion}?")
}

pub(super) fn suggest_raw_x86_instruction(instruction: &str) -> String {
    format!("Unknown instruction \"{instruction}\"; use asm `{instruction}` for raw assembly")
}

pub(super) fn normalize_inline_asm(text: String) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = text.lines().collect();

    while lines.first().is_some_and(|line| line.trim().is_empty()) {
        lines.remove(0);
    }

    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }

    let common_indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.chars().take_while(|c| c.is_whitespace()).count())
        .min()
        .unwrap_or(0);

    lines
        .into_iter()
        .map(|line| line.chars().skip(common_indent).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn validate_integer_binding_width(
    value: i128,
    width: MemoryWidth,
) -> Result<(), String> {
    let valid = match width {
        MemoryWidth::F32 | MemoryWidth::F64 => {
            return Err(format!(
                "Integer binding value {value} cannot use {}",
                width.name()
            ));
        }
        MemoryWidth::I8 => i8::MIN as i128 <= value && value <= i8::MAX as i128,
        MemoryWidth::I16 => i16::MIN as i128 <= value && value <= i16::MAX as i128,
        MemoryWidth::I32 => i32::MIN as i128 <= value && value <= i32::MAX as i128,
        MemoryWidth::I64 => i64::MIN as i128 <= value && value <= i64::MAX as i128,
        MemoryWidth::U8 => 0 <= value && value <= u8::MAX as i128,
        MemoryWidth::U16 => 0 <= value && value <= u16::MAX as i128,
        MemoryWidth::U32 => 0 <= value && value <= u32::MAX as i128,
        MemoryWidth::U64 | MemoryWidth::Ptr => 0 <= value && value <= u64::MAX as i128,
    };

    if valid {
        Ok(())
    } else {
        Err(format!(
            "Integer binding value {value} does not fit in {}",
            width.name()
        ))
    }
}

pub(super) fn validate_alignment(align: usize) -> Result<(), String> {
    if align == 0 || !align.is_power_of_two() {
        Err(format!("Alignment {align} must be a non-zero power of two"))
    } else {
        Ok(())
    }
}

pub(super) fn memory_declaration_name(declaration: &MemoryDeclaration) -> &String {
    match declaration {
        MemoryDeclaration::Aligned { declaration, .. } => memory_declaration_name(declaration),
        MemoryDeclaration::Scalar { name, .. }
        | MemoryDeclaration::FloatScalar { name, .. }
        | MemoryDeclaration::Buffer { name, .. }
        | MemoryDeclaration::Array { name, .. }
        | MemoryDeclaration::Repeat { name, .. } => name,
    }
}

pub(super) fn align_up(value: usize, align: usize) -> Result<usize, String> {
    let mask = align - 1;
    value
        .checked_add(mask)
        .map(|value| value & !mask)
        .ok_or_else(|| String::from("Layout size overflow"))
}

pub(super) fn validate_data_names(data: &[DataDeclaration]) -> Result<(), String> {
    let mut names = HashSet::new();

    for declaration in data {
        if !names.insert(declaration.name.as_str()) {
            return Err(format!(
                "Data name {:?} is already defined",
                declaration.name
            ));
        }

        for item in &declaration.items {
            if let DataItem::Label { name } = item {
                if !names.insert(name.as_str()) {
                    return Err(format!("Data label {name:?} is already defined"));
                }
            }
        }
    }

    Ok(())
}

pub(super) fn validate_memory_names(memory: &[MemoryDeclaration]) -> Result<(), String> {
    let mut names = HashSet::new();

    for declaration in memory {
        let name = match declaration {
            MemoryDeclaration::Aligned { declaration, .. } => memory_declaration_name(declaration),
            MemoryDeclaration::Scalar { name, .. }
            | MemoryDeclaration::FloatScalar { name, .. }
            | MemoryDeclaration::Buffer { name, .. }
            | MemoryDeclaration::Array { name, .. }
            | MemoryDeclaration::Repeat { name, .. } => name,
        };

        if !names.insert(name) {
            return Err(format!("Memory name {name:?} is already defined"));
        }
    }

    Ok(())
}

pub(super) fn coalesce_extern_labels(
    labels: &mut Vec<Label>,
    exports: &mut Vec<String>,
) -> Result<(), String> {
    let mut coalesced: Vec<Label> = Vec::with_capacity(labels.len());

    for label in labels.drain(..) {
        let Some(existing) = coalesced
            .iter_mut()
            .find(|existing| existing.external && label.external && existing.name == label.name)
        else {
            coalesced.push(label);
            continue;
        };

        if existing.contract != label.contract {
            return Err(format!(
                "Extern function {:?} has mismatched contracts",
                label.name
            ));
        }

        if !existing.instructions.is_empty() && !label.instructions.is_empty() {
            return Err(format!(
                "Extern function {:?} has more than one body",
                label.name
            ));
        }

        if existing.instructions.is_empty() {
            existing.instructions = label.instructions;
        }
    }

    *labels = coalesced;
    let bodyful_externs: HashSet<&str> = labels
        .iter()
        .filter(|label| label.external && !label.instructions.is_empty())
        .map(|label| label.name.as_str())
        .collect();
    exports.retain(|name| {
        labels
            .iter()
            .any(|label| label.name == *name && !label.instructions.is_empty())
            || !bodyful_externs.contains(name.as_str())
    });

    Ok(())
}

pub(super) fn validate_exports(
    exports: &[String],
    data: &[DataDeclaration],
    memory: &[MemoryDeclaration],
    labels: &[Label],
) -> Result<(), String> {
    let symbols: HashSet<&str> = labels
        .iter()
        .map(|label| label.name.as_str())
        .chain(data.iter().map(|declaration| declaration.name.as_str()))
        .chain(
            memory
                .iter()
                .map(|declaration| memory_declaration_name(declaration).as_str()),
        )
        .collect();
    let mut seen = HashSet::new();

    for name in exports {
        if !seen.insert(name.as_str()) {
            return Err(format!("Symbol {name:?} is exported more than once"));
        }
        if !symbols.contains(name.as_str()) {
            return Err(format!("Cannot export unknown top-level symbol {name:?}"));
        }
    }

    Ok(())
}

pub(super) fn validate_label_storage_names(
    data: &[DataDeclaration],
    memory: &[MemoryDeclaration],
    labels: &[Label],
) -> Result<(), String> {
    let data_names: HashSet<_> = data
        .iter()
        .flat_map(|declaration| {
            std::iter::once(declaration.name.as_str()).chain(declaration.items.iter().filter_map(
                |item| match item {
                    DataItem::Label { name } => Some(name.as_str()),
                    _ => None,
                },
            ))
        })
        .collect();
    let memory_names: HashSet<_> = memory
        .iter()
        .map(|declaration| match declaration {
            MemoryDeclaration::Aligned { declaration, .. } => memory_declaration_name(declaration),
            MemoryDeclaration::Scalar { name, .. }
            | MemoryDeclaration::FloatScalar { name, .. }
            | MemoryDeclaration::Buffer { name, .. }
            | MemoryDeclaration::Array { name, .. }
            | MemoryDeclaration::Repeat { name, .. } => name,
        })
        .collect();

    for label in labels {
        let mut names = HashSet::new();

        for instruction in &label.instructions {
            match instruction {
                Instruction::Const { name, .. }
                | Instruction::Stack { name, .. }
                | Instruction::StackBuffer { name, .. }
                | Instruction::StackString { name, .. } => {
                    if data_names.contains(name.as_str()) {
                        return Err(format!(
                            "Name {name:?} in label {:?} conflicts with top-level data",
                            label.name
                        ));
                    }

                    if memory_names.contains(name) {
                        return Err(format!(
                            "Name {name:?} in label {:?} conflicts with top-level memory",
                            label.name
                        ));
                    }

                    if !names.insert(name) {
                        return Err(format!(
                            "Name {name:?} is already defined in label {:?}",
                            label.name
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    Ok(())
}

pub(super) fn validate_main_label(labels: &[Label]) -> Result<(), String> {
    if labels
        .iter()
        .any(|label| label.name == "main" && (!label.external || !label.instructions.is_empty()))
    {
        Ok(())
    } else {
        Err(String::from("Program must define a top-level main label"))
    }
}

pub(super) fn validate_memory_address_targets(
    declaration: &MemoryDeclaration,
    global_symbols: &HashSet<&str>,
) -> Result<(), String> {
    match declaration {
        MemoryDeclaration::Aligned { declaration, .. } => {
            validate_memory_address_targets(declaration, global_symbols)?;
        }
        MemoryDeclaration::Array { name, values, .. } => {
            for value in values {
                validate_memory_address_target(name, value, global_symbols)?;
            }
        }
        MemoryDeclaration::Repeat { name, value, .. } => {
            validate_memory_address_target(name, value, global_symbols)?;
        }
        _ => {}
    }

    Ok(())
}

pub(super) fn validate_memory_address_target(
    declaration_name: &str,
    value: &MemoryValue,
    global_symbols: &HashSet<&str>,
) -> Result<(), String> {
    if let MemoryValue::Addr { target } = value {
        if !global_symbols.contains(target.as_str()) {
            return Err(format!(
                "Unknown address target {target:?} in memory declaration {declaration_name:?}"
            ));
        }
    }

    Ok(())
}

pub fn validate_program_symbols(program: &Program) -> Result<(), String> {
    let data = &program.data;
    let memory = &program.memory;
    let labels = &program.labels;
    let data_names: HashSet<&str> = data
        .iter()
        .flat_map(|declaration| {
            std::iter::once(declaration.name.as_str()).chain(declaration.items.iter().filter_map(
                |item| match item {
                    DataItem::Label { name } => Some(name.as_str()),
                    _ => None,
                },
            ))
        })
        .collect();
    let memory_names: HashSet<&str> = memory
        .iter()
        .map(|declaration| match declaration {
            MemoryDeclaration::Aligned { declaration, .. } => {
                memory_declaration_name(declaration).as_str()
            }
            MemoryDeclaration::Scalar { name, .. }
            | MemoryDeclaration::FloatScalar { name, .. }
            | MemoryDeclaration::Buffer { name, .. }
            | MemoryDeclaration::Array { name, .. }
            | MemoryDeclaration::Repeat { name, .. } => name.as_str(),
        })
        .collect();
    let mut label_names = HashSet::new();
    let top_level_label_names: HashSet<&str> =
        labels.iter().map(|label| label.name.as_str()).collect();

    for label in labels {
        if data_names.contains(label.name.as_str()) {
            return Err(format!(
                "Label {:?} conflicts with top-level data",
                label.name
            ));
        }

        if memory_names.contains(label.name.as_str()) {
            return Err(format!(
                "Label {:?} conflicts with top-level memory",
                label.name
            ));
        }

        if !label_names.insert(label.name.as_str()) {
            return Err(format!("Label {:?} is already defined", label.name));
        }
        for instruction in &label.instructions {
            if let Instruction::Label { name } = instruction {
                if data_names.contains(name.as_str()) {
                    return Err(format!("Label {:?} conflicts with top-level data", name));
                }

                if memory_names.contains(name.as_str()) {
                    return Err(format!("Label {:?} conflicts with top-level memory", name));
                }

                if !label_names.insert(name.as_str()) {
                    return Err(format!("Label {:?} is already defined", name));
                }
            }
        }
    }

    let global_symbols: HashSet<&str> = data_names
        .iter()
        .copied()
        .chain(memory_names.iter().copied())
        .chain(label_names.iter().copied())
        .collect();

    for declaration in data {
        for item in &declaration.items {
            if let DataItem::Addr { target } = item {
                if !global_symbols.contains(target.as_str()) {
                    return Err(format!(
                        "Unknown address target {target:?} in data block {:?}",
                        declaration.name
                    ));
                }
            }
        }
    }

    for declaration in memory {
        validate_memory_address_targets(declaration, &global_symbols)?;
    }

    for label in labels {
        let mut bindings = HashSet::new();
        let mut operand_bindings = HashSet::new();
        let mut string_bindings = HashSet::new();
        let mut stack_buffers = HashMap::new();
        for instruction in &label.instructions {
            match instruction {
                Instruction::Const { name, value } => {
                    if data_names.contains(name.as_str()) {
                        return Err(format!(
                            "Name {name:?} in label {:?} conflicts with top-level data",
                            label.name
                        ));
                    }

                    if label_names.contains(name.as_str()) {
                        return Err(format!(
                            "Name {name:?} in label {:?} conflicts with top-level label",
                            label.name
                        ));
                    }

                    bindings.insert(name.as_str());
                    if matches!(
                        value,
                        BindingValue::Integer { .. } | BindingValue::Float { .. }
                    ) {
                        operand_bindings.insert(name.as_str());
                    } else {
                        string_bindings.insert(name.as_str());
                    }
                }
                Instruction::Stack { name, .. } => {
                    if data_names.contains(name.as_str()) {
                        return Err(format!(
                            "Name {name:?} in label {:?} conflicts with top-level data",
                            label.name
                        ));
                    }

                    if label_names.contains(name.as_str()) {
                        return Err(format!(
                            "Name {name:?} in label {:?} conflicts with top-level label",
                            label.name
                        ));
                    }

                    bindings.insert(name.as_str());
                    operand_bindings.insert(name.as_str());
                }
                Instruction::StackBuffer { name, count } => {
                    if data_names.contains(name.as_str()) {
                        return Err(format!(
                            "Name {name:?} in label {:?} conflicts with top-level data",
                            label.name
                        ));
                    }

                    if label_names.contains(name.as_str()) {
                        return Err(format!(
                            "Name {name:?} in label {:?} conflicts with top-level label",
                            label.name
                        ));
                    }

                    bindings.insert(name.as_str());
                    stack_buffers.insert(name.as_str(), *count);
                }
                Instruction::StackString { name, .. } => {
                    if data_names.contains(name.as_str()) {
                        return Err(format!(
                            "Name {name:?} in label {:?} conflicts with top-level data",
                            label.name
                        ));
                    }

                    if label_names.contains(name.as_str()) {
                        return Err(format!(
                            "Name {name:?} in label {:?} conflicts with top-level label",
                            label.name
                        ));
                    }

                    bindings.insert(name.as_str());
                    string_bindings.insert(name.as_str());
                }
                _ => {}
            }
        }

        for instruction in &label.instructions {
            validate_instruction_symbols(
                instruction,
                &bindings,
                &operand_bindings,
                &string_bindings,
                &stack_buffers,
                &memory_names,
                &global_symbols,
                &top_level_label_names,
                &label.name,
            )?;
        }
    }

    Ok(())
}

pub(super) fn validate_instruction_symbols(
    instruction: &Instruction,
    bindings: &HashSet<&str>,
    operand_bindings: &HashSet<&str>,
    string_bindings: &HashSet<&str>,
    stack_buffers: &HashMap<&str, usize>,
    memory: &HashSet<&str>,
    labels: &HashSet<&str>,
    top_level_labels: &HashSet<&str>,
    current_label: &str,
) -> Result<(), String> {
    match instruction {
        Instruction::Call {
            target: ControlTarget::Label(target),
        } => {
            if !top_level_labels.contains(target.as_str()) {
                return Err(format!(
                    "call target {target:?} in label {current_label:?} must be a top-level function"
                ));
            }
        }
        Instruction::Jmp {
            target: ControlTarget::Label(target),
            ..
        } => {
            if !labels.contains(target.as_str()) {
                return Err(format!(
                    "Unknown label {target:?} in label {current_label:?}"
                ));
            }

            // keep top_level_labels check for defensive AST invariants
            if !is_local_label_name(target) || top_level_labels.contains(target.as_str()) {
                return Err(format!(
                    "jmp target {target:?} in label {current_label:?} must be a local label"
                ));
            }
        }
        Instruction::Print { parts } => {
            for part in parts {
                if let PrintPart::Binding(name) = part {
                    if !bindings.contains(name.as_str()) {
                        return Err(format!(
                            "Unknown binding {name:?} in label {current_label:?}"
                        ));
                    }
                }
            }
        }
        Instruction::Read {
            dst: Operand::Pointer(name),
            ..
        } if !memory.contains(name.as_str()) && !stack_buffers.contains_key(name.as_str()) => {
            return Err(format!(
                "Read destination {name:?} in label {current_label:?} must be memory or a stack buffer"
            ));
        }
        _ => {}
    }

    let mut result = Ok(());
    instruction.visit_operands(|operand| {
        if result.is_err() {
            return;
        }

        if is_string_binding_memory_assignment_operand(instruction, operand, string_bindings) {
            return;
        }

        result = validate_operand_symbol(
            operand,
            bindings,
            operand_bindings,
            string_bindings,
            stack_buffers,
            memory,
            labels,
            current_label,
        );
    });

    result?;
    validate_stack_buffer_accesses(instruction, stack_buffers)
}

pub(super) fn validate_stack_buffer_accesses(
    instruction: &Instruction,
    stack_buffers: &HashMap<&str, usize>,
) -> Result<(), String> {
    let string_bytes_destination = match instruction {
        Instruction::Assign { dst, value } | Instruction::AssignIf { dst, value, .. } => {
            match (dst, value) {
                (
                    AssignmentTarget::Operand(Operand::Dereference { address, .. }),
                    AssignmentValue::StringBytes { value },
                ) => Some((address, value.len())),
                _ => None,
            }
        }
        _ => None,
    };

    let mut result = Ok(());
    instruction.visit_operands(|operand| {
        if result.is_err() {
            return;
        }

        let (address, width) = match operand {
            Operand::Dereference { address, width } => {
                let width = width.map(MemoryWidth::size).or_else(|| {
                    string_bytes_destination
                        .filter(|(destination, _)| *destination == address)
                        .map(|(_, length)| length)
                });
                let Some(width) = width else {
                    return;
                };
                (address, width)
            }
            Operand::AddressOf(address) => (address, 1),
            _ => return,
        };

        let AddressTerm::Ident(name) = &address.first else {
            return;
        };
        let Some(capacity) = stack_buffers.get(name.as_str()) else {
            return;
        };

        let mut offset = 0i128;
        for (operator, term) in &address.rest {
            let AddressTerm::Immediate(value) = term else {
                return;
            };
            offset += match operator {
                AddressOperator::Add => *value,
                AddressOperator::Subtract => -*value,
            };
        }

        let end = offset + width as i128;
        if offset < 0 || end > *capacity as i128 {
            result = Err(format!(
                "Stack buffer {name:?} access at offset {offset} with width {width} exceeds capacity {capacity}"
            ));
        }
    });

    result
}

pub(super) fn is_string_binding_memory_assignment_operand(
    instruction: &Instruction,
    operand: &Operand,
    string_bindings: &HashSet<&str>,
) -> bool {
    let (dst, value) = match instruction {
        Instruction::Assign { dst, value } | Instruction::AssignIf { dst, value, .. } => {
            (dst, value)
        }
        _ => return false,
    };

    if !matches!(dst, AssignmentTarget::Operand(Operand::Dereference { .. })) {
        return false;
    }

    let AssignmentValue::Operand(Operand::Ident(name)) = value else {
        return false;
    };

    operand == &Operand::Ident(name.clone()) && string_bindings.contains(name.as_str())
}

pub(super) fn is_local_label_name(name: &str) -> bool {
    name.starts_with(".L.")
}

pub(super) fn validate_operand_symbol(
    operand: &Operand,
    bindings: &HashSet<&str>,
    operand_bindings: &HashSet<&str>,
    string_bindings: &HashSet<&str>,
    stack_buffers: &HashMap<&str, usize>,
    memory: &HashSet<&str>,
    labels: &HashSet<&str>,
    current_label: &str,
) -> Result<(), String> {
    match operand {
        Operand::Converted { operand, .. } | Operand::Cast { operand, .. } => {
            validate_operand_symbol(
                operand,
                bindings,
                operand_bindings,
                string_bindings,
                stack_buffers,
                memory,
                labels,
                current_label,
            )
        }
        Operand::Ident(name) if !operand_bindings.contains(name.as_str()) => {
            if bindings.contains(name.as_str()) {
                Err(format!(
                    "String binding {name:?} in label {current_label:?} cannot be used as an operand"
                ))
            } else {
                Err(format!(
                    "Unknown symbol {name:?} in label {current_label:?}"
                ))
            }
        }
        Operand::StringProperty { name, .. } if !bindings.contains(name.as_str()) => Err(format!(
            "Unknown string binding {name:?} in label {current_label:?}"
        )),
        Operand::StringProperty { name, .. } if !string_bindings.contains(name.as_str()) => Err(
            format!("Binding {name:?} in label {current_label:?} is not a string"),
        ),
        Operand::Pointer(name)
            if !memory.contains(name.as_str())
                && !labels.contains(name.as_str())
                && !stack_buffers.contains_key(name.as_str()) =>
        {
            Err(format!(
                "Unknown address target {name:?} in label {current_label:?}"
            ))
        }
        Operand::Dereference { address, .. } | Operand::AddressOf(address) => {
            for term in
                std::iter::once(&address.first).chain(address.rest.iter().map(|(_, term)| term))
            {
                if let AddressTerm::Ident(name) = term {
                    if !memory.contains(name.as_str())
                        && !labels.contains(name.as_str())
                        && !stack_buffers.contains_key(name.as_str())
                    {
                        return Err(format!(
                            "Unknown address symbol {name:?} in label {current_label:?}"
                        ));
                    }
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

pub(super) enum FormatSegment {
    Literal(String),
    Placeholder(Option<PrintFormat>),
}

pub(super) enum PrintArg {
    Ident(String),
    Operand(Operand),
}

pub(super) fn print_part_for_format_arg(format: Option<PrintFormat>, arg: PrintArg) -> PrintPart {
    match (format, arg) {
        (None, PrintArg::Ident(name)) => PrintPart::Binding(name),
        (None, PrintArg::Operand(operand)) => PrintPart::FormattedOperand {
            format: PrintFormat::Infer,
            operand,
        },
        (Some(format), PrintArg::Ident(name)) => PrintPart::FormattedOperand {
            format,
            operand: Operand::Ident(name),
        },
        (Some(format), PrintArg::Operand(operand)) => {
            PrintPart::FormattedOperand { format, operand }
        }
    }
}

pub(super) fn split_format_literal(value: &str) -> Result<Vec<FormatSegment>, String> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut chars = value.chars().peekable();

    while let Some(char) = chars.next() {
        match char {
            '{' => {
                segments.push(FormatSegment::Literal(current));
                current = String::new();

                let mut specifier = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some('{') => {
                            return Err(String::from("Nested '{' in print format placeholder"));
                        }
                        Some(char) => specifier.push(char),
                        None => return Err(String::from("Unclosed '{' in print format string")),
                    }
                }

                let format = match specifier.as_str() {
                    "" => None,
                    "i8" => Some(PrintFormat::SignedDecimal(MemoryWidth::I8)),
                    "i16" => Some(PrintFormat::SignedDecimal(MemoryWidth::I16)),
                    "i32" => Some(PrintFormat::SignedDecimal(MemoryWidth::I32)),
                    "i64" => Some(PrintFormat::SignedDecimal(MemoryWidth::I64)),
                    "u8" => Some(PrintFormat::UnsignedDecimal(MemoryWidth::U8)),
                    "u16" => Some(PrintFormat::UnsignedDecimal(MemoryWidth::U16)),
                    "u32" => Some(PrintFormat::UnsignedDecimal(MemoryWidth::U32)),
                    "u64" => Some(PrintFormat::UnsignedDecimal(MemoryWidth::U64)),
                    "x" => Some(PrintFormat::Hex),
                    "b" => Some(PrintFormat::Binary),
                    "ptr" => Some(PrintFormat::Pointer),
                    _ => {
                        return Err(format!(
                            "Unknown print format {{{specifier}}}; expected {{}}, {{i8}}, {{i16}}, {{i32}}, {{i64}}, {{u8}}, {{u16}}, {{u32}}, {{u64}}, {{x}}, {{b}}, or {{ptr}}"
                        ));
                    }
                };

                segments.push(FormatSegment::Placeholder(format));
            }
            '}' => return Err(String::from("Unmatched '}' in print format string")),
            _ => current.push(char),
        }
    }

    segments.push(FormatSegment::Literal(current));

    Ok(segments)
}

pub(super) fn is_vector_register_name(s: &str) -> bool {
    crate::register::is_lexical_vector_register(s)
}
