//! Target dispatch and shared diagnostic validation.

use crate::ast::{ContractRegister, Program};
use crate::diagnostic::{Diagnostic, ProgramOrigins};
use crate::lower;
use crate::parser::validate_program_symbols;
use std::collections::HashSet;

pub use crate::backend::{Architecture, BackendError, Target};
#[cfg(test)]
pub use crate::backend::{EntryConvention, Environment, FramePointerPolicy, RuntimeOperation};

pub fn validate_program_with_diagnostics_for_target(
    program: &Program,
    origins: &ProgramOrigins,
    target: Target,
) -> Result<(), Diagnostic> {
    validate_program_symbols(program).map_err(Diagnostic::new)?;
    let stack_frames: Vec<_> = program
        .labels
        .iter()
        .map(|label| {
            crate::analysis::build_stack_frame_from_layout(
                &lower::lower_stack_layout(label),
                target.spec().stack_alignment,
            )
        })
        .collect();
    validate_target_registers(program, target, origins, &stack_frames)?;

    let top_level_labels: HashSet<&str> = program
        .labels
        .iter()
        .map(|label| label.name.as_str())
        .collect();
    for (label, stack) in program.labels.iter().zip(&stack_frames) {
        if label.external && label.instructions.is_empty() {
            continue;
        }

        crate::analysis::validate_label(
            label,
            label.name == program.entry,
            &top_level_labels,
            stack,
            target,
        )
        .map_err(|message| at_instruction(Diagnostic::new(message), origins, &label.name, 0))?;
    }

    Ok(())
}

fn validate_target_registers(
    program: &Program,
    target: Target,
    origins: &ProgramOrigins,
    stack_frames: &[crate::analysis::StackFrame],
) -> Result<(), Diagnostic> {
    let contracts: std::collections::HashMap<&str, &crate::ast::FunctionContract> = program
        .labels
        .iter()
        .filter_map(|label| {
            label
                .contract
                .as_ref()
                .map(|contract| (label.name.as_str(), contract))
        })
        .collect();
    for (label, stack) in program.labels.iter().zip(stack_frames) {
        if let Some(contract) = &label.contract {
            validate_contract_register_list(
                &label.name,
                "input",
                &contract.inputs,
                target,
                origins,
            )?;
            validate_contract_register_list(
                &label.name,
                "output",
                &contract.outputs,
                target,
                origins,
            )?;

            let mut output_families = HashSet::new();
            for output in &contract.outputs {
                if let Some(family) = target.register_family(&output.name) {
                    output_families.insert(family);
                }
            }

            let mut effect_families = HashSet::new();
            for effect in &contract.effects {
                if !target.is_register(effect) {
                    return Err(at_label(
                        Diagnostic::new(format!(
                            "Register {effect:?} is not available on target {}",
                            target.name()
                        )),
                        origins,
                        &label.name,
                    ));
                }

                let Some(family) = target.register_family(effect) else {
                    continue;
                };
                if !effect_families.insert(family.clone()) {
                    return Err(at_label(
                        Diagnostic::new(format!(
                            "Register {effect:?} is duplicated in function effects"
                        )),
                        origins,
                        &label.name,
                    ));
                }
                if output_families.contains(&family) {
                    return Err(at_label(
                        Diagnostic::new(format!(
                            "Output register family {family:?} cannot also be an effect"
                        )),
                        origins,
                        &label.name,
                    ));
                }
                if target.stack_pointer_family().as_ref() == Some(&family) {
                    return Err(at_label(
                        Diagnostic::new(format!(
                            "Function {:?} effect register {effect:?} cannot be the stack pointer",
                            label.name
                        )),
                        origins,
                        &label.name,
                    ));
                }
                if target
                    .callee_saved_register_families()
                    .iter()
                    .any(|callee_saved| callee_saved == &family)
                {
                    return Err(at_label(
                        Diagnostic::new(format!(
                            "Function {:?} effect register {effect:?} cannot be callee-saved on target {}",
                            label.name,
                            target.name()
                        )),
                        origins,
                        &label.name,
                    ));
                }
            }

            if !label.external || !label.instructions.is_empty() {
                crate::analysis::validate_function_contract_body(
                    &label.name,
                    contract,
                    &label.instructions,
                    &contracts,
                    target,
                    stack,
                )
                .map_err(|message| at_label(Diagnostic::new(message), origins, &label.name))?;
            }
        }

        for (index, instruction) in label.instructions.iter().enumerate() {
            let mut invalid = None;
            instruction.visit_registers(|register| {
                if invalid.is_some() {
                    return;
                }
                if !target.is_register(register) {
                    invalid = Some(register.to_owned());
                }
            });

            if let Some(register) = invalid {
                return Err(at_instruction(
                    Diagnostic::new(format!(
                        "Register {register:?} is not available on target {}",
                        target.name()
                    )),
                    origins,
                    &label.name,
                    index,
                ));
            }
        }
    }

    Ok(())
}

fn validate_contract_register_list(
    label: &str,
    role: &str,
    registers: &[ContractRegister],
    target: Target,
    origins: &ProgramOrigins,
) -> Result<(), Diagnostic> {
    let mut families = HashSet::new();
    let callee_saved: HashSet<String> = target
        .callee_saved_register_families()
        .into_iter()
        .collect();
    let stack_pointer = target.stack_pointer_family();
    for register in registers {
        if !target.is_register(&register.name) {
            return Err(at_label(
                Diagnostic::new(format!(
                    "Register {:?} is not available on target {}",
                    register.name,
                    target.name()
                )),
                origins,
                label,
            ));
        }

        if !target.register_accepts_width(&register.name, register.width) {
            return Err(at_label(
                Diagnostic::new(format!(
                    "Function {label:?} {role} register {:?} cannot use width {} on target {}",
                    register.name,
                    register.width.name(),
                    target.name()
                )),
                origins,
                label,
            ));
        }

        let Some(family) = target.register_family(&register.name) else {
            continue;
        };
        if !families.insert(family.clone()) {
            return Err(at_label(
                Diagnostic::new(format!(
                    "Register family {family:?} is duplicated in function {role}s"
                )),
                origins,
                label,
            ));
        }
        if role == "output" && stack_pointer.as_ref() == Some(&family) {
            return Err(at_label(
                Diagnostic::new(format!(
                    "Function {label:?} output register {:?} cannot be the stack pointer",
                    register.name
                )),
                origins,
                label,
            ));
        }
        if role == "output" && callee_saved.contains(&family) {
            return Err(at_label(
                Diagnostic::new(format!(
                    "Function {label:?} output register {:?} cannot be callee-saved on target {}",
                    register.name,
                    target.name()
                )),
                origins,
                label,
            ));
        }
    }

    Ok(())
}

fn at_instruction(
    diagnostic: Diagnostic,
    origins: &ProgramOrigins,
    label: &str,
    index: usize,
) -> Diagnostic {
    origins
        .instruction_span(label, index)
        .map_or(diagnostic.clone(), |span| diagnostic.at(span))
}

fn at_label(diagnostic: Diagnostic, origins: &ProgramOrigins, label: &str) -> Diagnostic {
    origins
        .label_span(label)
        .map_or(diagnostic.clone(), |span| diagnostic.at(span))
}

#[cfg(test)]
pub fn emit_target_asm_with_origins(
    program: &Program,
    target: Target,
    entry_symbol: &str,
    origins: &ProgramOrigins,
) -> Result<String, Diagnostic> {
    emit_target_asm_with_origins_options(program, target, entry_symbol, origins, false)
}

pub fn emit_target_asm_with_origins_options(
    program: &Program,
    target: Target,
    entry_symbol: &str,
    origins: &ProgramOrigins,
    annotate: bool,
) -> Result<String, Diagnostic> {
    validate_program_with_diagnostics_for_target(program, origins, target)?;
    let semantic_ir = lower::lower_program(program).map_err(|error| {
        at_instruction(
            Diagnostic::new(error.message),
            origins,
            &error.label,
            error.instruction,
        )
    })?;

    match target.spec().architecture {
        Architecture::X86_64 => crate::backend::x86_64::codegen::emit_ir_x86_64_asm_with_origins(
            &semantic_ir,
            target,
            entry_symbol,
            origins,
            annotate,
        )
        .map_err(|error| render_backend_diagnostic(&error, origins)),
        Architecture::AArch64 => crate::backend::aarch64::emit_for_target_with_entry_and_origins(
            &semantic_ir,
            target,
            entry_symbol,
            origins,
            annotate,
        )
        .map_err(|error| render_backend_diagnostic(&error, origins)),
    }
}

fn render_backend_diagnostic(error: &BackendError, origins: &ProgramOrigins) -> Diagnostic {
    match (&error.label, error.instruction) {
        (Some(label), Some(index)) => {
            at_instruction(Diagnostic::new(&error.message), origins, label, index)
        }
        _ => Diagnostic::new(&error.message),
    }
}

#[cfg(test)]
pub fn emit_x86_64_asm(program: &Program, target: Target) -> Result<String, String> {
    crate::backend::x86_64::codegen::emit_x86_64_asm(program, target)
}

#[cfg(test)]
pub fn emit_x86_64_asm_with_entry_symbol(
    program: &Program,
    target: Target,
    entry_symbol: &str,
) -> Result<String, String> {
    crate::backend::x86_64::codegen::emit_x86_64_asm_with_entry_symbol(
        program,
        target,
        entry_symbol,
    )
}

#[cfg(test)]
pub fn emit_x86_64_linux_asm(program: &Program) -> Result<String, String> {
    emit_x86_64_asm(program, Target::X86_64)
}
