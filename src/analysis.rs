use crate::ast::{
    AssignmentTarget, AssignmentValue, CompareOp, ControlTarget, FunctionContract, Instruction,
    Label, MemoryWidth, Operand,
};
use crate::backend::{Architecture, Target};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone)]
pub(crate) struct StringBinding {
    pub(crate) asm_label: String,
    pub(crate) value: String,
}

#[derive(Clone, Copy)]
pub(crate) struct IntegerBinding {
    pub(crate) value: i128,
    pub(crate) width: Option<MemoryWidth>,
}

#[derive(Clone)]
pub(crate) struct FloatBinding {
    pub(crate) asm_label: String,
    pub(crate) value: String,
    pub(crate) width: MemoryWidth,
}

pub(crate) struct StringTable {
    pub(crate) all: Vec<StringBinding>,
    pub(crate) bindings: HashMap<(String, String), StringBinding>,
    pub(crate) float_bindings: HashMap<(String, String), FloatBinding>,
    pub(crate) float_literals: HashMap<(String, MemoryWidth, String), FloatBinding>,
    pub(crate) floats: Vec<FloatBinding>,
    pub(crate) literals: HashMap<(String, usize), StringBinding>,
    pub(crate) memory_widths: HashMap<String, MemoryWidth>,
    pub(crate) integers: HashMap<(String, String), IntegerBinding>,
    pub(crate) stack_strings: HashMap<(String, String), StringBinding>,
}

pub(crate) fn collect_ir_string_bindings(
    program: &crate::ir::Program,
) -> Result<StringTable, String> {
    let mut all = Vec::new();
    let mut bindings = HashMap::new();
    let mut float_bindings = HashMap::new();
    let mut float_literals = HashMap::new();
    let mut floats = Vec::new();
    let mut integers = HashMap::new();
    let mut literals = HashMap::new();
    let mut interned_literals: HashMap<String, StringBinding> = HashMap::new();
    let mut stack_strings = HashMap::new();
    let mut literal_indexes = HashMap::new();
    let mut used_rodata_bindings: HashSet<(String, String)> = HashSet::new();

    for label in &program.labels {
        let stack_names: HashSet<&str> = label
            .stack
            .slots
            .iter()
            .map(|slot| match slot {
                crate::ir::StackSlot::Scalar { name, .. }
                | crate::ir::StackSlot::Buffer { name, .. }
                | crate::ir::StackSlot::String { name } => name.as_str(),
            })
            .collect();
        for instruction in &label.instructions {
            collect_used_rodata_bindings(
                &label.name,
                &stack_names,
                instruction,
                &mut used_rodata_bindings,
            );
        }
    }
    let memory_widths = program
        .memory
        .iter()
        .map(|declaration| (declaration.name().to_owned(), declaration.width()))
        .collect();

    for label in &program.labels {
        for instruction in &label.instructions {
            match instruction {
                crate::ir::Instruction::Const { name, value } => {
                    let key = (label.name.clone(), name.clone());
                    let (asm_label, printable_value) = match value {
                        crate::ir::ConstValue::String(value) => {
                            (format!(".Lstr_{}_{}", label.name, name), value.clone())
                        }
                        crate::ir::ConstValue::Integer { value, width } => {
                            integers.insert(
                                key.clone(),
                                IntegerBinding {
                                    value: *value,
                                    width: *width,
                                },
                            );
                            (format!(".Lint_{}_{}", label.name, name), value.to_string())
                        }
                        crate::ir::ConstValue::Float { value, width } => {
                            validate_float_width(*width)?;
                            let float = FloatBinding {
                                asm_label: format!(".Lfloatval_{}_{}", label.name, name),
                                value: value.clone(),
                                width: *width,
                            };
                            floats.push(float.clone());
                            float_bindings.insert(key.clone(), float);
                            (format!(".Lfloat_{}_{}", label.name, name), value.clone())
                        }
                    };
                    if bindings.contains_key(&key) {
                        return Err(format!(
                            "Binding {name:?} is already defined in label {:?}",
                            label.name
                        ));
                    }
                    let binding = StringBinding {
                        asm_label,
                        value: printable_value,
                    };
                    if used_rodata_bindings.contains(&key) {
                        all.push(binding.clone());
                    }
                    bindings.insert(key, binding);
                }
                crate::ir::Instruction::Runtime(crate::ir::RuntimeOperation::Print { parts }) => {
                    for part in parts {
                        if let crate::ir::PrintPart::Literal(value) = part {
                            let index = literal_indexes.entry(label.name.clone()).or_insert(0);
                            *index += 1;
                            let binding = interned_literals
                                .entry(value.clone())
                                .or_insert_with(|| {
                                    let binding = StringBinding {
                                        asm_label: format!(
                                            ".Lstr_{}_literal_{}",
                                            label.name, index
                                        ),
                                        value: value.clone(),
                                    };
                                    all.push(binding.clone());
                                    binding
                                })
                                .clone();
                            literals.insert((label.name.clone(), *index), binding);
                        }
                    }
                }
                crate::ir::Instruction::StackString {
                    name,
                    value: crate::ir::StringInitializer::Literal(value),
                } => {
                    let binding = StringBinding {
                        asm_label: format!(".Lstr_{}_{}", label.name, name),
                        value: value.clone(),
                    };
                    all.push(binding.clone());
                    stack_strings.insert((label.name.clone(), name.clone()), binding);
                }
                _ => {}
            }
            collect_ir_instruction_float_literals(
                &mut floats,
                &mut float_literals,
                &label.name,
                instruction,
            )?;
        }
    }

    Ok(StringTable {
        all,
        bindings,
        float_bindings,
        float_literals,
        floats,
        literals,
        memory_widths,
        integers,
        stack_strings,
    })
}

fn collect_used_rodata_bindings(
    label_name: &str,
    stack_names: &HashSet<&str>,
    instruction: &crate::ir::Instruction,
    used: &mut HashSet<(String, String)>,
) {
    match instruction {
        crate::ir::Instruction::Runtime(crate::ir::RuntimeOperation::Print { parts }) => {
            for part in parts {
                if let crate::ir::PrintPart::Binding(name) = part {
                    if !stack_names.contains(name.as_str()) {
                        used.insert((label_name.to_owned(), name.clone()));
                    }
                } else if let crate::ir::PrintPart::Operand(op)
                | crate::ir::PrintPart::FormattedOperand { operand: op, .. } = part
                {
                    collect_used_rodata_in_operand(label_name, stack_names, op, used);
                }
            }
        }
        crate::ir::Instruction::Runtime(crate::ir::RuntimeOperation::Read { dst, len, .. }) => {
            collect_used_rodata_in_operand(label_name, stack_names, dst, used);
            collect_used_rodata_in_operand(label_name, stack_names, len, used);
        }
        crate::ir::Instruction::Runtime(crate::ir::RuntimeOperation::Release { ptr, len }) => {
            collect_used_rodata_in_operand(label_name, stack_names, ptr, used);
            collect_used_rodata_in_operand(label_name, stack_names, len, used);
        }
        crate::ir::Instruction::Assign { dst, value } => {
            collect_used_rodata_in_operand(label_name, stack_names, dst, used);
            collect_used_rodata_in_value(label_name, stack_names, value, used);
        }
        crate::ir::Instruction::AssignIf {
            dst,
            value,
            condition,
        } => {
            collect_used_rodata_in_operand(label_name, stack_names, dst, used);
            collect_used_rodata_in_value(label_name, stack_names, value, used);
            collect_used_rodata_in_condition(label_name, stack_names, condition, used);
        }
        crate::ir::Instruction::WideAssign { lhs, rhs, .. } => {
            collect_used_rodata_in_operand(label_name, stack_names, lhs, used);
            collect_used_rodata_in_operand(label_name, stack_names, rhs, used);
        }
        crate::ir::Instruction::Call {
            target: crate::ir::ControlTarget::Operand(op),
        } => collect_used_rodata_in_operand(label_name, stack_names, op, used),
        crate::ir::Instruction::Jmp { target, condition } => {
            if let crate::ir::ControlTarget::Operand(op) = target {
                collect_used_rodata_in_operand(label_name, stack_names, op, used);
            }
            if let Some(cond) = condition {
                collect_used_rodata_in_condition(label_name, stack_names, cond, used);
            }
        }
        crate::ir::Instruction::Push { src } => {
            collect_used_rodata_in_operand(label_name, stack_names, src, used);
        }
        crate::ir::Instruction::Pop { dst } => {
            collect_used_rodata_in_operand(label_name, stack_names, dst, used);
        }
        crate::ir::Instruction::Stack { value, .. } => {
            collect_used_rodata_in_operand(label_name, stack_names, value, used);
        }
        crate::ir::Instruction::StackString {
            value: crate::ir::StringInitializer::Slice { ptr, len },
            ..
        } => {
            collect_used_rodata_in_operand(label_name, stack_names, ptr, used);
            collect_used_rodata_in_operand(label_name, stack_names, len, used);
        }
        _ => {}
    }
}

fn collect_used_rodata_in_value(
    label_name: &str,
    stack_names: &HashSet<&str>,
    value: &crate::ir::Value,
    used: &mut HashSet<(String, String)>,
) {
    match value {
        crate::ir::Value::Operand(op) | crate::ir::Value::BitwiseUnary { operand: op, .. } => {
            collect_used_rodata_in_operand(label_name, stack_names, op, used);
        }
        crate::ir::Value::Binary { lhs, rhs, .. }
        | crate::ir::Value::FloatBinary { lhs, rhs, .. } => {
            collect_used_rodata_in_operand(label_name, stack_names, lhs, used);
            collect_used_rodata_in_operand(label_name, stack_names, rhs, used);
        }
        crate::ir::Value::Expression { lhs, rhs, .. } => {
            collect_used_rodata_in_value(label_name, stack_names, lhs, used);
            collect_used_rodata_in_value(label_name, stack_names, rhs, used);
        }
        crate::ir::Value::Condition(cond) => {
            collect_used_rodata_in_condition(label_name, stack_names, cond, used);
        }
        crate::ir::Value::IntrinsicCall { args, .. } => {
            for arg in args {
                collect_used_rodata_in_operand(label_name, stack_names, arg, used);
            }
        }
        crate::ir::Value::PlatformReserve { len } => {
            collect_used_rodata_in_operand(label_name, stack_names, len, used);
        }
        crate::ir::Value::StringBytes { .. } => {}
    }
}

fn collect_used_rodata_in_condition(
    label_name: &str,
    stack_names: &HashSet<&str>,
    condition: &crate::ir::Condition,
    used: &mut HashSet<(String, String)>,
) {
    match condition {
        crate::ir::Condition::Compare { lhs, rhs, .. }
        | crate::ir::Condition::BitwiseAndZero { lhs, rhs, .. } => {
            collect_used_rodata_in_operand(label_name, stack_names, lhs, used);
            collect_used_rodata_in_operand(label_name, stack_names, rhs, used);
        }
    }
}

fn collect_used_rodata_in_operand(
    label_name: &str,
    stack_names: &HashSet<&str>,
    operand: &crate::ir::Operand,
    used: &mut HashSet<(String, String)>,
) {
    match operand {
        crate::ir::Operand::StringProperty {
            name,
            property: crate::ir::StringProperty::Ptr,
        } => {
            if !stack_names.contains(name.as_str()) {
                used.insert((label_name.to_owned(), name.clone()));
            }
        }
        crate::ir::Operand::Converted { operand, .. }
        | crate::ir::Operand::Cast { operand, .. } => {
            collect_used_rodata_in_operand(label_name, stack_names, operand, used);
        }
        _ => {}
    }
}

fn collect_ir_instruction_float_literals(
    floats: &mut Vec<FloatBinding>,
    float_literals: &mut HashMap<(String, MemoryWidth, String), FloatBinding>,
    label_name: &str,
    instruction: &crate::ir::Instruction,
) -> Result<(), String> {
    let mut operands = Vec::new();
    let mut width = None;
    match instruction {
        crate::ir::Instruction::Assign { value, .. }
        | crate::ir::Instruction::AssignIf { value, .. } => match value {
            crate::ir::Value::FloatBinary {
                width: value_width,
                lhs,
                rhs,
                ..
            } => {
                width = Some(*value_width);
                operands.extend([lhs, rhs]);
            }
            crate::ir::Value::IntrinsicCall {
                width: value_width,
                args,
                ..
            } => {
                width = Some(*value_width);
                operands.extend(args.iter());
            }
            crate::ir::Value::Binary { lhs, rhs, .. } => operands.extend([lhs, rhs]),
            _ => {}
        },
        crate::ir::Instruction::Stack {
            width: value_width,
            value,
            ..
        } => {
            width = value_width.is_float().then_some(*value_width);
            operands.push(value);
        }
        crate::ir::Instruction::Jmp {
            condition: Some(condition),
            ..
        } => {
            collect_ir_condition_float_operands(condition, &mut operands, &mut width);
        }
        _ => {}
    }
    for operand in operands {
        if let (crate::ir::Operand::FloatLiteral(value), Some(width)) = (operand, width) {
            collect_float_literal_value(floats, float_literals, label_name, width, value)?;
        }
    }
    Ok(())
}

fn collect_ir_condition_float_operands<'a>(
    condition: &'a crate::ir::Condition,
    operands: &mut Vec<&'a crate::ir::Operand>,
    width: &mut Option<MemoryWidth>,
) {
    if let crate::ir::Condition::Compare { lhs, op, rhs } = condition {
        *width = float_compare_width(*op);
        operands.extend([lhs, rhs]);
    }
}

fn collect_float_literal_value(
    floats: &mut Vec<FloatBinding>,
    float_literals: &mut HashMap<(String, MemoryWidth, String), FloatBinding>,
    label_name: &str,
    width: MemoryWidth,
    value: &str,
) -> Result<(), String> {
    validate_float_literal(value, width)?;
    let key = (label_name.to_owned(), width, value.to_owned());
    if float_literals.contains_key(&key) {
        return Ok(());
    }
    let binding = FloatBinding {
        asm_label: format!(".Lfloatlit_{}_{}", label_name, floats.len() + 1),
        value: value.to_owned(),
        width,
    };
    floats.push(binding.clone());
    float_literals.insert(key, binding);
    Ok(())
}

fn float_compare_width(op: CompareOp) -> Option<MemoryWidth> {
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

pub(crate) fn validate_float_width(width: MemoryWidth) -> Result<(), String> {
    if width.is_float() {
        Ok(())
    } else {
        Err(String::from("Float bindings require f32 or f64 width"))
    }
}

pub(crate) fn validate_float_literal(value: &str, width: MemoryWidth) -> Result<(), String> {
    let valid = match width {
        MemoryWidth::F32 => value.parse::<f32>().is_ok_and(f32::is_finite),
        MemoryWidth::F64 => value.parse::<f64>().is_ok_and(f64::is_finite),
        _ => return Err(String::from("Float literal requires f32 or f64 width")),
    };
    if valid {
        Ok(())
    } else {
        Err(format!("Invalid float literal {value:?}"))
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Width {
    Bits8,
    Bits16,
    Bits32,
    Bits64,
}

impl Width {
    pub(crate) fn bits(self) -> u8 {
        match self {
            Width::Bits8 => 8,
            Width::Bits16 => 16,
            Width::Bits32 => 32,
            Width::Bits64 => 64,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ImmediateDestination {
    Register(Width),
    Memory(MemoryWidth),
}

impl ImmediateDestination {
    pub(crate) fn bits(self) -> u8 {
        match self {
            ImmediateDestination::Register(width) => width.bits(),
            ImmediateDestination::Memory(width) => memory_width_bits(width).bits(),
        }
    }
}

pub(crate) fn memory_width_bits(width: MemoryWidth) -> Width {
    match width {
        MemoryWidth::F32 => Width::Bits32,
        MemoryWidth::F64 => Width::Bits64,
        MemoryWidth::I8 | MemoryWidth::U8 => Width::Bits8,
        MemoryWidth::I16 | MemoryWidth::U16 => Width::Bits16,
        MemoryWidth::I32 | MemoryWidth::U32 => Width::Bits32,
        MemoryWidth::I64 | MemoryWidth::U64 | MemoryWidth::Ptr => Width::Bits64,
    }
}

#[derive(Clone, Copy)]
pub(crate) enum StackSlot {
    Scalar {
        offset: usize,
        width: MemoryWidth,
    },
    Buffer {
        offset: usize,
        count: usize,
    },
    String {
        ptr_offset: usize,
        len_offset: usize,
    },
}

pub(crate) struct StackFrame {
    pub(crate) slots: HashMap<String, StackSlot>,
    pub(crate) size: usize,
}

impl StackFrame {
    pub(crate) fn has_slots(&self) -> bool {
        !self.slots.is_empty()
    }
}

impl StackSlot {
    pub(crate) fn scalar(self) -> Option<(usize, MemoryWidth)> {
        match self {
            StackSlot::Scalar { offset, width } => Some((offset, width)),
            StackSlot::Buffer { .. } | StackSlot::String { .. } => None,
        }
    }

    pub(crate) fn string(self) -> Option<(usize, usize)> {
        match self {
            StackSlot::String {
                ptr_offset,
                len_offset,
            } => Some((ptr_offset, len_offset)),
            StackSlot::Scalar { .. } | StackSlot::Buffer { .. } => None,
        }
    }
}

pub(crate) fn stack_scalar_slot(stack: &StackFrame, name: &str) -> Option<(usize, MemoryWidth)> {
    stack.slots.get(name).and_then(|slot| slot.scalar())
}

pub(crate) fn stack_string_slot(stack: &StackFrame, name: &str) -> Option<(usize, usize)> {
    stack.slots.get(name).and_then(|slot| slot.string())
}

pub(crate) fn stack_buffer_slot(stack: &StackFrame, name: &str) -> Option<(usize, usize)> {
    stack.slots.get(name).and_then(|slot| match slot {
        StackSlot::Buffer { offset, count } => Some((*offset, *count)),
        StackSlot::Scalar { .. } | StackSlot::String { .. } => None,
    })
}

pub(crate) fn build_stack_frame_from_layout(
    layout: &crate::ir::StackLayout,
    alignment: usize,
) -> StackFrame {
    let mut slots = HashMap::new();
    let mut offset = 0;

    for slot in &layout.slots {
        if let crate::ir::StackSlot::Scalar { name, width } = slot {
            offset = align_to(offset, 8);
            offset += width.size().max(8);
            slots.insert(
                name.clone(),
                StackSlot::Scalar {
                    offset,
                    width: *width,
                },
            );
        } else if let crate::ir::StackSlot::Buffer { name, count } = slot {
            offset += *count;
            slots.insert(
                name.clone(),
                StackSlot::Buffer {
                    offset,
                    count: *count,
                },
            );
        } else if let crate::ir::StackSlot::String { name } = slot {
            offset = align_to(offset, 8);
            offset += 8;
            let ptr_offset = offset;
            offset += 8;
            let len_offset = offset;
            slots.insert(
                name.clone(),
                StackSlot::String {
                    ptr_offset,
                    len_offset,
                },
            );
        }
    }

    StackFrame {
        slots,
        size: align_to(offset, alignment),
    }
}

pub(crate) fn validate_label(
    label: &Label,
    is_entry: bool,
    top_level_labels: &HashSet<&str>,
    stack: &StackFrame,
    target: Target,
) -> Result<(), String> {
    let spec = target.spec();
    validate_stack_register_use(label, stack, target)?;
    validate_label_control_flow(label, is_entry, top_level_labels, target, spec.exit_syscall)
}

pub(crate) fn validate_function_contract_body(
    function: &str,
    contract: &FunctionContract,
    instructions: &[Instruction],
    contracts: &HashMap<&str, &FunctionContract>,
    target: Target,
    stack: &StackFrame,
) -> Result<(), String> {
    let mut allowed: HashSet<String> = contract
        .inputs
        .iter()
        .filter_map(|value| target.register_family(&value.name))
        .collect();
    allowed.extend(
        contract
            .outputs
            .iter()
            .filter_map(|value| target.register_family(&value.name)),
    );
    allowed.extend(
        contract
            .effects
            .iter()
            .filter_map(|value| target.register_family(value)),
    );
    let callee_saved: HashSet<String> = target
        .callee_saved_register_families()
        .into_iter()
        .collect();

    for (index, instruction) in instructions.iter().enumerate() {
        if is_contract_opaque_instruction(instruction) {
            return Err(format!(
                "Function {function:?} contract cannot verify opaque instruction effects"
            ));
        }
        let mut invalid = None;
        instruction.visit_registers(|name| {
            if invalid.is_none() {
                if let Some(family) = target.register_family(name) {
                    if !allowed.contains(&family) {
                        invalid = Some(name.to_owned());
                    }
                }
            }
        });
        if let Some(name) = invalid {
            return Err(format!(
                "Function {function:?} contract does not declare register {name:?}"
            ));
        }

        for implicit_reg in instruction_implicit_clobbers(instruction, target) {
            if let Some(family) = target.register_family(implicit_reg) {
                if !allowed.contains(&family) {
                    return Err(format!(
                        "Function {function:?} contract does not declare implicit scratch register {implicit_reg:?}"
                    ));
                }
            }
        }

        match instruction {
            Instruction::Call {
                target: ControlTarget::Label(callee),
            } => {
                let callee_contract = contracts.get(callee.as_str()).ok_or_else(|| {
                    format!(
                        "Function {function:?} contract cannot verify opaque instruction effects"
                    )
                })?;
                for register in callee_contract
                    .inputs
                    .iter()
                    .map(|value| value.name.as_str())
                    .chain(
                        callee_contract
                            .outputs
                            .iter()
                            .map(|value| value.name.as_str()),
                    )
                    .chain(callee_contract.effects.iter().map(String::as_str))
                {
                    let Some(family) = target.register_family(register) else {
                        continue;
                    };
                    if !allowed.contains(&family) {
                        return Err(format!(
                            "Function {function:?} contract does not cover call to {callee:?} register {register:?}"
                        ));
                    }
                }
                validate_contract_call_alignment(function, index, target, stack, instructions)?;
            }
            Instruction::Call { .. } => {
                return Err(format!(
                    "Function {function:?} contract cannot verify opaque instruction effects"
                ));
            }
            _ => {}
        }

        for register in instruction_written_registers(instruction) {
            let Some(family) = target.register_family(register) else {
                continue;
            };
            if callee_saved.contains(&family) {
                return Err(format!(
                    "Function {function:?} contract cannot write callee-saved register {register:?}"
                ));
            }
        }
    }

    validate_contract_outputs_on_returning_paths(
        function,
        contract,
        instructions,
        contracts,
        target,
    )?;
    Ok(())
}

fn is_contract_opaque_instruction(instruction: &Instruction) -> bool {
    match instruction {
        Instruction::InlineAsm { .. }
        | Instruction::Syscall
        | Instruction::Read { .. }
        | Instruction::Print { .. }
        | Instruction::Exit { .. }
        | Instruction::Release { .. }
        | Instruction::Jmp {
            target: ControlTarget::Operand(_),
            ..
        } => true,
        Instruction::Assign { value, .. } | Instruction::AssignIf { value, .. } => {
            matches!(value, AssignmentValue::LinuxReserve { .. })
        }
        _ => false,
    }
}

fn instruction_implicit_clobbers(instruction: &Instruction, target: Target) -> Vec<&'static str> {
    let mut clobbers = Vec::new();
    let value = match instruction {
        Instruction::Assign { value, .. } | Instruction::AssignIf { value, .. } => value,
        _ => return clobbers,
    };

    let arch = target.spec().architecture;
    match value {
        AssignmentValue::Binary {
            op: crate::ast::MathOp::Power,
            ..
        } => match arch {
            Architecture::X86_64 => clobbers.extend(["r10", "r11"]),
            Architecture::AArch64 => clobbers.extend(["x16", "x17", "x18"]),
        },
        AssignmentValue::Expression(expr) => {
            collect_expression_implicit_clobbers(expr, arch, &mut clobbers);
        }
        _ => {}
    }
    clobbers
}

fn collect_expression_implicit_clobbers(
    expr: &crate::ast::Expression,
    arch: Architecture,
    clobbers: &mut Vec<&'static str>,
) {
    if let crate::ast::Expression::Binary { op, lhs, rhs } = expr {
        match op {
            crate::ast::ExprOp::Power | crate::ast::ExprOp::Math(crate::ast::MathOp::Power) => {
                match arch {
                    Architecture::X86_64 => clobbers.extend(["r10", "r11"]),
                    Architecture::AArch64 => clobbers.extend(["x16", "x17", "x18"]),
                }
            }
            crate::ast::ExprOp::Divide { .. } | crate::ast::ExprOp::Modulo { .. } => match arch {
                Architecture::X86_64 => clobbers.extend(["rax", "rdx"]),
                Architecture::AArch64 => clobbers.extend(["x16", "x17", "x18"]),
            },
            _ => {}
        }
        collect_expression_implicit_clobbers(lhs, arch, clobbers);
        collect_expression_implicit_clobbers(rhs, arch, clobbers);
    }
}

fn validate_contract_outputs_on_returning_paths(
    function: &str,
    contract: &FunctionContract,
    instructions: &[Instruction],
    contracts: &HashMap<&str, &FunctionContract>,
    target: Target,
) -> Result<(), String> {
    if contract.outputs.is_empty() || instructions.is_empty() {
        return Ok(());
    }

    let label_positions: HashMap<&str, usize> = instructions
        .iter()
        .enumerate()
        .filter_map(|(index, instruction)| match instruction {
            Instruction::Label { name } => Some((name.as_str(), index)),
            _ => None,
        })
        .collect();

    let mut family_to_bit: HashMap<String, usize> = HashMap::new();
    let mut output_bits: Vec<(usize, &str)> = Vec::with_capacity(contract.outputs.len());
    for output in &contract.outputs {
        if let Some(family) = target.register_family(&output.name) {
            let bit = family_to_bit.len();
            family_to_bit.insert(family, bit);
            output_bits.push((bit, output.name.as_str()));
        }
    }

    let mut in_mask: Vec<Option<u128>> = vec![None; instructions.len()];
    let mut worklist = VecDeque::from([(0usize, 0u128)]);

    while let Some((index, incoming)) = worklist.pop_front() {
        let Some(instruction) = instructions.get(index) else {
            continue;
        };

        let merged = match in_mask[index] {
            None => incoming,
            Some(prev) => {
                let next = prev & incoming;
                if next == prev {
                    continue;
                }
                next
            }
        };
        in_mask[index] = Some(merged);

        match instruction {
            Instruction::Ret | Instruction::Exit { .. } => {}
            Instruction::Jmp {
                target: control,
                condition,
            } => {
                if let ControlTarget::Label(label) = control {
                    if let Some(&target_index) = label_positions.get(label.as_str()) {
                        worklist.push_back((target_index, merged));
                    }
                }
                if condition.is_some() {
                    worklist.push_back((index + 1, merged));
                }
            }
            Instruction::Assign { dst, .. } => {
                let next_mask = merged | output_write_mask(dst, &family_to_bit, target);
                worklist.push_back((index + 1, next_mask));
            }
            Instruction::Pop {
                dst: Operand::Register(register),
            } => {
                let mut next_mask = merged;
                if let Some(family) = target.register_family(register) {
                    if let Some(&bit) = family_to_bit.get(&family) {
                        next_mask |= 1u128 << bit;
                    }
                }
                worklist.push_back((index + 1, next_mask));
            }
            Instruction::Call {
                target: ControlTarget::Label(callee),
            } => {
                let mut next_mask = merged;
                if let Some(callee_contract) = contracts.get(callee.as_str()) {
                    for effect in &callee_contract.effects {
                        if let Some(family) = target.register_family(effect) {
                            if let Some(&bit) = family_to_bit.get(&family) {
                                next_mask &= !(1u128 << bit);
                            }
                        }
                    }
                    for output in &callee_contract.outputs {
                        if let Some(family) = target.register_family(&output.name) {
                            if let Some(&bit) = family_to_bit.get(&family) {
                                next_mask |= 1u128 << bit;
                            }
                        }
                    }
                }
                worklist.push_back((index + 1, next_mask));
            }
            _ => worklist.push_back((index + 1, merged)),
        }
    }

    for (index, instruction) in instructions.iter().enumerate() {
        if matches!(instruction, Instruction::Ret) {
            if let Some(mask) = in_mask[index] {
                for &(bit, name) in &output_bits {
                    if (mask & (1u128 << bit)) == 0 {
                        return Err(format!(
                            "Function {function:?} can ret without assigning declared output register {name:?}"
                        ));
                    }
                }
            }
        }
    }

    Ok(())
}

fn output_write_mask(
    dst: &AssignmentTarget,
    family_to_bit: &HashMap<String, usize>,
    target: Target,
) -> u128 {
    let mut mask = 0u128;
    match dst {
        AssignmentTarget::Operand(Operand::Register(register)) => {
            if let Some(family) = target.register_family(register) {
                if let Some(&bit) = family_to_bit.get(&family) {
                    mask |= 1u128 << bit;
                }
            }
        }
        AssignmentTarget::RegisterPair(pair) => {
            for register in [&pair.high, &pair.low] {
                if let Some(family) = target.register_family(register) {
                    if let Some(&bit) = family_to_bit.get(&family) {
                        mask |= 1u128 << bit;
                    }
                }
            }
        }
        _ => {}
    }
    mask
}

fn instruction_written_registers(instruction: &Instruction) -> Vec<&str> {
    match instruction {
        Instruction::Assign { dst, .. } | Instruction::AssignIf { dst, .. } => match dst {
            AssignmentTarget::Operand(Operand::Register(register)) => vec![register.as_str()],
            AssignmentTarget::RegisterPair(pair) => vec![pair.high.as_str(), pair.low.as_str()],
            _ => Vec::new(),
        },
        Instruction::Pop {
            dst: Operand::Register(register),
        } => vec![register.as_str()],
        _ => Vec::new(),
    }
}

fn validate_contract_call_alignment(
    function: &str,
    call_index: usize,
    target: Target,
    stack: &StackFrame,
    instructions: &[Instruction],
) -> Result<(), String> {
    let spec = target.spec();
    if spec.architecture != Architecture::X86_64 {
        return Ok(());
    }

    let initial_mod = if stack.size > 0 { 0 } else { 8 };
    for depth in reachable_depths_at_instruction(function, instructions, call_index)? {
        let stack_mod = (initial_mod + depth * 8).rem_euclid(spec.stack_alignment as isize);
        if stack_mod != 0 {
            return Err(format!(
                "Function {function:?} reaches call at instruction {call_index} with stack misaligned for target {}",
                target.name()
            ));
        }
    }

    Ok(())
}

fn reachable_depths_at_instruction(
    function: &str,
    instructions: &[Instruction],
    target_index: usize,
) -> Result<Vec<isize>, String> {
    let label_positions: HashMap<&str, usize> = instructions
        .iter()
        .enumerate()
        .filter_map(|(index, instruction)| match instruction {
            Instruction::Label { name } => Some((name.as_str(), index)),
            _ => None,
        })
        .collect();
    let mut pending = VecDeque::from([(0usize, 0isize)]);
    let mut instruction_depths: HashMap<usize, isize> = HashMap::new();
    let mut depths = Vec::new();

    while let Some((index, depth)) = pending.pop_front() {
        if depth < 0 {
            return Err(format!(
                "Function {function:?} pops more values than it pushes"
            ));
        }
        match instruction_depths.insert(index, depth) {
            Some(previous_depth) if previous_depth != depth => {
                return Err(format!(
                    "Function {function:?} reaches instruction {index} with conflicting stack depths {previous_depth} and {depth}"
                ));
            }
            Some(_) => continue,
            None => {}
        }
        if index == target_index {
            depths.push(depth);
            continue;
        }
        let Some(instruction) = instructions.get(index) else {
            continue;
        };
        match instruction {
            Instruction::Ret | Instruction::Exit { .. } => {}
            Instruction::Jmp { target, condition } => {
                if let ControlTarget::Label(label) = target {
                    if let Some(target_index) = label_positions.get(label.as_str()) {
                        pending.push_back((*target_index, depth));
                    }
                }
                if condition.is_some() {
                    pending.push_back((index + 1, depth));
                }
            }
            Instruction::Pop { .. } => pending.push_back((index + 1, depth - 1)),
            Instruction::Push { .. } => pending.push_back((index + 1, depth + 1)),
            _ => pending.push_back((index + 1, depth)),
        }
    }

    Ok(depths)
}

fn validate_label_control_flow(
    label: &Label,
    is_entry: bool,
    top_level_labels: &HashSet<&str>,
    target: Target,
    exit_syscall: Option<(u64, &str, &str)>,
) -> Result<(), String> {
    let label_positions: HashMap<&str, usize> = label
        .instructions
        .iter()
        .enumerate()
        .filter_map(|(index, instruction)| match instruction {
            Instruction::Label { name } => Some((name.as_str(), index)),
            _ => None,
        })
        .collect();
    let exit_families = exit_syscall.map(|(num, num_reg, status_reg)| {
        (
            num,
            target
                .register_family(num_reg)
                .unwrap_or_else(|| num_reg.to_owned()),
            target
                .register_family(status_reg)
                .unwrap_or_else(|| status_reg.to_owned()),
        )
    });
    let mut pending = VecDeque::from([(0usize, 0isize, 0u8)]);
    let mut instruction_depths: HashMap<usize, isize> = HashMap::new();
    let mut exit_state: Vec<Option<u8>> = vec![None; label.instructions.len() + 1];

    while let Some((index, depth, incoming_exit)) = pending.pop_front() {
        if depth < 0 {
            return Err(format!(
                "Function {:?} pops more values than it pushes",
                label.name
            ));
        }

        match instruction_depths.insert(index, depth) {
            Some(previous_depth) if previous_depth != depth => {
                return Err(format!(
                    "Function {:?} reaches instruction {index} with conflicting stack depths {previous_depth} and {depth}",
                    label.name
                ));
            }
            _ => {}
        }

        let merged_exit = match exit_state[index] {
            None => incoming_exit,
            Some(prev) => {
                let next = prev & incoming_exit;
                if next == prev {
                    continue;
                }
                next
            }
        };
        exit_state[index] = Some(merged_exit);

        let Some(instruction) = label.instructions.get(index) else {
            if depth != 0 {
                return Err(if is_entry {
                    format!(
                        "Process entry {:?} can fall through with unbalanced manual stack depth {depth}. Pop pushed values before the entry ends, or use `exit` if this path terminates the process.",
                        label.name
                    )
                } else {
                    format!(
                        "Function {:?} can fall through with unbalanced manual stack depth {depth}. Pop pushed values before the function ends, or use `exit` if this path terminates the process.",
                        label.name
                    )
                });
            }

            return Err(if is_entry {
                format!(
                    "Process entry {:?} can fall through. End this path with `exit` or an unconditional local `jmp` to code that does.",
                    label.name
                )
            } else {
                format!(
                    "Function {:?} can fall through. End this path with `ret`, `exit`, or an unconditional local `jmp` to code that does.",
                    label.name
                )
            });
        };

        let next_exit =
            update_exit_syscall_state(instruction, merged_exit, exit_families.as_ref(), target);

        match instruction {
            Instruction::Call {
                target: call_target,
            } => {
                if let ControlTarget::Label(target) = call_target {
                    if top_level_labels.contains(target.as_str()) {
                        pending.push_back((index + 1, depth, next_exit));
                        continue;
                    }
                    return Err(format!(
                        "call target {target:?} in function {:?} must be a top-level function",
                        label.name
                    ));
                }
                pending.push_back((index + 1, depth, next_exit));
            }
            Instruction::Ret => {
                if is_entry {
                    return Err(format!(
                        "Process entry {:?} cannot return. End this path with `exit` or an unconditional local `jmp` to code that does.",
                        label.name
                    ));
                }
                if depth != 0 {
                    return Err(format!(
                        "Function {:?} cannot ret with unbalanced manual stack depth {depth}. Pop pushed values before the function ends, or use `exit` if this path terminates the process.",
                        label.name
                    ));
                }
            }
            Instruction::Exit { .. } => {}
            Instruction::Syscall if exit_families.is_some() && merged_exit == 0b11 => {}
            Instruction::Jmp {
                target: jmp_target,
                condition,
            } => {
                match jmp_target {
                    ControlTarget::Label(target) => {
                        if !is_local_label_target(target)
                            || top_level_labels.contains(target.as_str())
                        {
                            return Err(format!(
                                "jmp target {target:?} in function {:?} must be a local label",
                                label.name
                            ));
                        }

                        let target_index =
                            *label_positions.get(target.as_str()).ok_or_else(|| {
                                format!(
                                    "Unknown local jump target {target:?} in label {:?}",
                                    label.name
                                )
                            })?;
                        pending.push_back((target_index, depth, merged_exit));
                    }
                    ControlTarget::Operand(_) => {
                        if depth != 0 {
                            return Err(format!(
                                "Function {:?} cannot indirect jmp with unbalanced manual stack depth {depth}. Pop pushed values before the jump.",
                                label.name
                            ));
                        }
                    }
                }
                if condition.is_some() {
                    pending.push_back((index + 1, depth, merged_exit));
                }
            }
            Instruction::Pop { .. } => pending.push_back((index + 1, depth - 1, next_exit)),
            Instruction::Push { .. } => pending.push_back((index + 1, depth + 1, next_exit)),
            _ => pending.push_back((index + 1, depth, next_exit)),
        }
    }

    Ok(())
}

fn update_exit_syscall_state(
    instruction: &Instruction,
    state: u8,
    exit_families: Option<&(u64, String, String)>,
    target: Target,
) -> u8 {
    let Some((exit_number, num_family, status_family)) = exit_families else {
        return 0;
    };
    match instruction {
        Instruction::Assign { dst, value } => {
            if matches!(value, AssignmentValue::LinuxReserve { .. }) {
                return 0;
            }
            let mut next = state;
            match dst {
                AssignmentTarget::Operand(Operand::Register(register)) => {
                    if let Some(family) = target.register_family(register) {
                        if family == *num_family {
                            if matches!(
                                value,
                                AssignmentValue::Operand(Operand::Immediate(value))
                                    if *value == i128::from(*exit_number)
                            ) {
                                next |= 0b01;
                            } else {
                                next &= !0b01;
                            }
                        } else if family == *status_family {
                            next |= 0b10;
                        }
                    }
                }
                AssignmentTarget::RegisterPair(pair) => {
                    for reg in [&pair.high, &pair.low] {
                        if let Some(family) = target.register_family(reg) {
                            if family == *num_family {
                                next &= !0b01;
                            } else if family == *status_family {
                                next |= 0b10;
                            }
                        }
                    }
                }
                _ => {}
            }
            next
        }
        Instruction::AssignIf { dst, .. } => {
            let mut next = state;
            for reg in match dst {
                AssignmentTarget::Operand(Operand::Register(r)) => vec![r.as_str()],
                AssignmentTarget::RegisterPair(p) => vec![p.high.as_str(), p.low.as_str()],
                _ => Vec::new(),
            } {
                if let Some(family) = target.register_family(reg) {
                    if family == *num_family {
                        next &= !0b01;
                    }
                }
            }
            next
        }
        Instruction::Pop {
            dst: Operand::Register(register),
        } => {
            let mut next = state;
            if let Some(family) = target.register_family(register) {
                if family == *num_family {
                    next &= !0b01;
                } else if family == *status_family {
                    next |= 0b10;
                }
            }
            next
        }
        Instruction::Call { .. }
        | Instruction::Syscall
        | Instruction::InlineAsm { .. }
        | Instruction::Read { .. }
        | Instruction::Release { .. } => 0,
        _ => state,
    }
}

fn validate_stack_register_use(
    label: &Label,
    stack: &StackFrame,
    target: Target,
) -> Result<(), String> {
    if !stack.has_slots() {
        return Ok(());
    }

    let frame_pointer = target.spec().frame_pointer;
    let fp_family = target
        .register_family(frame_pointer)
        .unwrap_or_else(|| frame_pointer.to_owned());

    for instruction in &label.instructions {
        let mut uses_fp = false;
        instruction.visit_registers(|name| {
            if !uses_fp {
                if let Some(family) = target.register_family(name) {
                    if family == fp_family {
                        uses_fp = true;
                    }
                }
            }
        });
        if uses_fp {
            return Err(format!(
                "Label {:?} declares stack variables, so {frame_pointer} is reserved",
                label.name
            ));
        }
    }

    Ok(())
}

fn is_local_label_target(target: &str) -> bool {
    target.starts_with(".L.")
}

fn align_to(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}
