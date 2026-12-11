use crate::ast::{
    Address, AddressOperator, AddressTerm, AssignmentTarget, AssignmentValue, BindingValue,
    CompareOp, Condition, ConditionExpr, ContractRegister, ControlTarget, DataDeclaration,
    DataItem, ExprOp, Expression, FunctionContract, ImportDeclaration, Instruction, Label, MathOp,
    MemoryDeclaration, MemoryValue, MemoryWidth, Operand, PairBinaryOp, PrintFormat, PrintPart,
    Program, ReadSource, RegisterPair, StringInitializer, StringProperty, WidthConversion,
};
use crate::diagnostic::{Diagnostic, ProgramOrigins, Span};
use crate::grammar::Token;
use crate::lexer::SpannedToken;
use std::collections::{HashMap, HashSet};

mod instructions;
mod validate;

pub use validate::validate_program_symbols;
use validate::*;

pub struct Parser {
    tokens: Vec<Token>,
    spans: Option<Vec<Span>>,
    position: usize,
    origins: ProgramOrigins,
    layouts: HashMap<String, LayoutInfo>,
}

#[derive(Clone, Debug)]
struct LayoutInfo {
    fields: HashMap<String, usize>,
    size: usize,
    align: usize,
}

impl Parser {
    #[cfg(test)]
    pub fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            spans: None,
            position: 0,
            origins: ProgramOrigins::default(),
            layouts: HashMap::new(),
        }
    }

    pub fn new_spanned(tokens: Vec<SpannedToken>) -> Self {
        let (tokens, spans): (Vec<_>, Vec<_>) = tokens
            .into_iter()
            .map(|token| (token.token, token.span))
            .unzip();
        Self {
            tokens,
            spans: Some(spans),
            position: 0,
            origins: ProgramOrigins::default(),
            layouts: HashMap::new(),
        }
    }

    pub fn parse_program(&mut self) -> Result<Program, String> {
        self.parse_program_with_options(true)
    }

    pub fn parse_library(&mut self) -> Result<Program, String> {
        self.parse_program_with_options(false)
    }

    pub fn parse_program_with_diagnostics(&mut self) -> Result<Program, Diagnostic> {
        self.parse_program()
            .map_err(|message| self.diagnostic(message))
    }

    pub fn parse_library_with_diagnostics(&mut self) -> Result<Program, Diagnostic> {
        self.parse_library()
            .map_err(|message| self.diagnostic(message))
    }

    pub fn take_origins(&mut self) -> ProgramOrigins {
        std::mem::take(&mut self.origins)
    }

    fn diagnostic(&self, message: String) -> Diagnostic {
        let Some(spans) = &self.spans else {
            return Diagnostic::new(message);
        };
        if spans.is_empty() {
            return Diagnostic::new(message);
        }
        let index = self
            .position
            .saturating_sub(1)
            .min(spans.len().saturating_sub(1));
        Diagnostic::new(message).at(spans[index])
    }

    fn parse_program_with_options(&mut self, require_main: bool) -> Result<Program, String> {
        let mut imports = Vec::new();
        let mut exports = Vec::new();
        let mut data = Vec::new();
        let mut memory = Vec::new();
        let mut labels = Vec::new();

        while !self.is_at_end() {
            let declaration_start = self.position;
            if matches!(self.peek(), Some(Token::Import)) {
                imports.push(self.parse_import_declaration()?);
            } else if matches!(self.peek(), Some(Token::Data)) {
                let declaration = self.parse_data_declaration()?;
                self.record_named_span(&declaration.name, declaration_start);
                data.push(declaration);
            } else if matches!(self.peek(), Some(Token::Buf)) {
                let declaration = self.parse_memory_declaration()?;
                self.record_named_span(memory_declaration_name(&declaration), declaration_start);
                memory.push(declaration);
            } else if matches!(self.peek(), Some(Token::Layout)) {
                self.parse_layout_declaration()?;
            } else if matches!(self.peek(), Some(Token::Extern)) {
                let label = self.parse_extern_top_level_label()?;
                if !label.instructions.is_empty() {
                    exports.push(label.name.clone());
                }
                labels.push(label);
            } else if matches!(self.peek(), Some(Token::Export)) {
                match self.tokens.get(self.position + 1) {
                    Some(Token::Buf) => {
                        self.advance();
                        let declaration = self.parse_memory_declaration()?;
                        self.record_named_span(
                            memory_declaration_name(&declaration),
                            declaration_start,
                        );
                        exports.push(memory_declaration_name(&declaration).clone());
                        memory.push(declaration);
                    }
                    Some(Token::Data) => {
                        self.advance();
                        let declaration = self.parse_data_declaration()?;
                        self.record_named_span(&declaration.name, declaration_start);
                        exports.push(declaration.name.clone());
                        data.push(declaration);
                    }
                    _ if matches!(self.tokens.get(self.position + 2), Some(Token::Colon)) => {
                        let label = self.parse_exported_top_level_label()?;
                        exports.push(label.name.clone());
                        labels.push(label);
                    }
                    _ => {
                        self.expect(Token::Export, "Expected export")?;
                        exports.push(self.expect_ident("exported symbol name")?);
                    }
                }
            } else {
                labels.push(self.parse_top_level_label()?);
            }
        }

        coalesce_extern_labels(&mut labels, &mut exports)?;
        validate_data_names(&data)?;
        validate_memory_names(&memory)?;
        validate_label_storage_names(&data, &memory, &labels)?;
        validate_exports(&exports, &data, &memory, &labels)?;
        if require_main {
            validate_main_label(&labels)?;
        }

        Ok(Program {
            entry: String::from("main"),
            imports,
            exports,
            data,
            memory,
            labels,
        })
    }

    fn parse_layout_declaration(&mut self) -> Result<(), String> {
        self.expect(Token::Layout, "Expected layout declaration")?;
        let name = self.expect_ident("layout name")?;
        let requested_align = if matches!(self.peek(), Some(Token::Align)) {
            self.advance();
            let align = self.parse_usize_literal("layout alignment")?;
            validate_alignment(align)?;
            Some(align)
        } else {
            None
        };
        self.expect(Token::LBrace, "Expected '{' after layout declaration")?;
        let mut fields = HashMap::new();
        let mut offset = 0usize;
        let mut natural_align = 1usize;
        while !matches!(self.peek(), Some(Token::RBrace)) {
            let field = self.expect_ident("layout field name")?;
            if !fields.is_empty() && fields.contains_key(&field) {
                return Err(format!("Layout field {field:?} is already defined"));
            }
            self.expect(Token::Colon, "Expected ':' after layout field name")?;
            let width_name = match self.advance() {
                Some(Token::Ident(value)) => value,
                Some(token) => return Err(format!("Expected layout field width, found {token:?}")),
                None => return Err(String::from("Expected layout field width")),
            };
            let width = MemoryWidth::parse(&width_name)?;
            let field_align = width.size();
            offset = align_up(offset, field_align)?;
            fields.insert(field, offset);
            offset = offset
                .checked_add(field_align)
                .ok_or_else(|| String::from("Layout size overflow"))?;
            natural_align = natural_align.max(field_align);
            if matches!(self.peek(), Some(Token::Comma)) {
                self.advance();
            }
        }
        self.expect(Token::RBrace, "Expected '}' after layout declaration")?;
        let align = requested_align.unwrap_or(natural_align).max(natural_align);
        let size = align_up(offset, align)?;
        if self
            .layouts
            .insert(
                name.clone(),
                LayoutInfo {
                    fields,
                    size,
                    align,
                },
            )
            .is_some()
        {
            return Err(format!("Layout name {name:?} is already defined"));
        }
        Ok(())
    }

    fn parse_import_declaration(&mut self) -> Result<ImportDeclaration, String> {
        self.expect(Token::Import, "Expected import declaration")?;

        let mut names = Vec::new();
        loop {
            names.push(self.expect_ident("imported symbol name")?);

            match self.peek() {
                Some(Token::Comma) => {
                    self.advance();
                }
                Some(Token::From) => break,
                Some(token) => {
                    return Err(format!(
                        "Expected ',' or from after imported symbol name, found {token:?}"
                    ));
                }
                None => {
                    return Err(String::from(
                        "Expected ',' or from after imported symbol name, found end of input",
                    ));
                }
            }
        }

        self.expect(Token::From, "Expected from after imported function names")?;
        let path = match self.advance() {
            Some(Token::Text(path)) => path,
            Some(token) => return Err(format!("Expected import path string, found {token:?}")),
            None => {
                return Err(String::from(
                    "Expected import path string, found end of input",
                ));
            }
        };

        Ok(ImportDeclaration { names, path })
    }

    fn parse_data_declaration(&mut self) -> Result<DataDeclaration, String> {
        self.expect(Token::Data, "Expected data declaration")?;

        let name = self.expect_ident("data name after data")?;
        let mut section = None;
        let mut align = None;
        let mut export = false;
        let mut keep = false;

        while !matches!(self.peek(), Some(Token::LBrace)) {
            match self.advance() {
                Some(Token::Section) => {
                    if section.is_some() {
                        return Err(format!("Data block {name:?} already has a section"));
                    }

                    section = match self.advance() {
                        Some(Token::Text(value)) => Some(value),
                        Some(token) => {
                            return Err(format!(
                                "Expected section name string after section, found {token:?}"
                            ));
                        }
                        None => {
                            return Err(String::from(
                                "Expected section name string after section, found end of input",
                            ));
                        }
                    };
                }
                Some(Token::Align) => {
                    if align.is_some() {
                        return Err(format!("Data block {name:?} already has an alignment"));
                    }

                    let value = self.parse_usize_literal("data alignment")?;
                    if value == 0 || !value.is_power_of_two() {
                        return Err(format!(
                            "Data block {name:?} alignment must be a non-zero power of two"
                        ));
                    }

                    align = Some(value);
                }
                Some(Token::Export) => {
                    if export {
                        return Err(format!("Data block {name:?} already has export"));
                    }

                    export = true;
                }
                Some(Token::Keep) => {
                    if keep {
                        return Err(format!("Data block {name:?} already has keep"));
                    }

                    keep = true;
                }
                Some(token) => {
                    return Err(format!(
                        "Expected data option section, align, export, keep, or '{{', found {token:?}"
                    ));
                }
                None => return Err(format!("Expected '{{' to start data block {name:?}")),
            }
        }

        let section = section.ok_or_else(|| format!("Data block {name:?} must specify section"))?;
        self.expect(Token::LBrace, "Expected '{' to start data block")?;

        let mut items = Vec::new();
        while !matches!(self.peek(), Some(Token::RBrace)) {
            if self.is_at_end() {
                return Err(format!("Expected '}}' to close data block {name:?}"));
            }

            items.push(self.parse_data_item(&name)?);
        }

        self.expect(Token::RBrace, "Expected '}' after data block")?;

        Ok(DataDeclaration {
            name,
            section,
            align,
            export,
            keep,
            items,
        })
    }

    fn parse_data_item(&mut self, data_name: &str) -> Result<DataItem, String> {
        match self.advance() {
            Some(Token::Ident(name)) => {
                if matches!(self.peek(), Some(Token::Colon)) {
                    self.advance();
                    return Ok(DataItem::Label { name });
                }

                let width = MemoryWidth::parse(&name)?;
                if width.is_float() {
                    return Err(format!(
                        "Data block {data_name:?} does not support floating-point scalar {}",
                        width.name()
                    ));
                }

                let value = self.parse_integer_literal_for_width("data scalar", width)?;
                validate_integer_binding_width(value, width)?;
                Ok(DataItem::Scalar { width, value })
            }
            Some(Token::Addr) => {
                let target = self.expect_ident("address target after addr")?;
                Ok(DataItem::Addr { target })
            }
            Some(Token::Zero) => {
                let count = self.parse_usize_literal("zero byte count")?;
                Ok(DataItem::Zero { count })
            }
            Some(token) => Err(format!(
                "Expected data item width, addr, zero, or label in data block {data_name:?}, found {token:?}"
            )),
            None => Err(format!(
                "Expected data item in data block {data_name:?}, found end of input"
            )),
        }
    }

    fn parse_top_level_label(&mut self) -> Result<Label, String> {
        let name_position = self.position;
        let name = match self.advance() {
            Some(Token::Ident(name)) => name,
            Some(Token::LocalIdent(name)) => {
                return Err(format!(
                    "Local label .{name} cannot be declared at the top level"
                ));
            }
            Some(token) => return Err(format!("Expected label name, found {token:?}")),
            None => return Err(String::from("Expected label name, found end of input")),
        };

        self.expect(Token::Colon, "Expected ':' after label name")?;

        let contract = self.parse_optional_function_contract()?;
        self.record_label_span(&name, name_position);

        if !matches!(self.peek(), Some(Token::LBrace)) {
            return Ok(Label {
                name,
                external: false,
                contract,
                instructions: Vec::new(),
            });
        }

        self.expect(Token::LBrace, "Expected '{' to start label block")?;

        let mut instructions = Vec::new();
        while !matches!(self.peek(), Some(Token::RBrace)) {
            if self.is_at_end() {
                return Err(format!("Expected '}}' to close label '{name}'"));
            }

            let start = self.position;
            instructions.push(self.parse_instruction(&name)?);
            self.record_instruction_span(&name, start);
        }

        self.expect(Token::RBrace, "Expected '}' after label block")?;

        Ok(Label {
            name,
            external: false,
            contract,
            instructions,
        })
    }

    fn parse_exported_top_level_label(&mut self) -> Result<Label, String> {
        self.expect(Token::Export, "Expected export")?;

        let name_position = self.position;
        let name = match self.advance() {
            Some(Token::Ident(name)) => name,
            Some(Token::LocalIdent(name)) => {
                return Err(format!(
                    "Local label .{name} cannot be exported at the top level"
                ));
            }
            Some(token) => return Err(format!("Expected exported function name, found {token:?}")),
            None => {
                return Err(String::from(
                    "Expected exported function name, found end of input",
                ));
            }
        };

        self.expect(Token::Colon, "Expected ':' after exported function name")?;
        let contract = self.parse_optional_function_contract()?;
        self.record_label_span(&name, name_position);
        if !matches!(self.peek(), Some(Token::LBrace)) {
            return Err(format!("Exported function {name:?} must have a block"));
        }

        self.expect(
            Token::LBrace,
            "Expected '{' to start exported function block",
        )?;

        let mut instructions = Vec::new();
        while !matches!(self.peek(), Some(Token::RBrace)) {
            if self.is_at_end() {
                return Err(format!("Expected '}}' to close exported function '{name}'"));
            }

            let start = self.position;
            instructions.push(self.parse_instruction(&name)?);
            self.record_instruction_span(&name, start);
        }

        self.expect(Token::RBrace, "Expected '}' after exported function block")?;

        Ok(Label {
            name,
            external: false,
            contract,
            instructions,
        })
    }

    fn parse_extern_top_level_label(&mut self) -> Result<Label, String> {
        self.expect(Token::Extern, "Expected extern")?;

        let name_position = self.position;
        let name = match self.advance() {
            Some(Token::Ident(name)) => name,
            Some(Token::LocalIdent(name)) => {
                return Err(format!(
                    "Local label .{name} cannot be extern at the top level"
                ));
            }
            Some(token) => return Err(format!("Expected extern function name, found {token:?}")),
            None => {
                return Err(String::from(
                    "Expected extern function name, found end of input",
                ));
            }
        };

        self.expect(Token::Colon, "Expected ':' after extern function name")?;
        let contract = self.parse_optional_function_contract()?;
        self.record_label_span(&name, name_position);

        if !matches!(self.peek(), Some(Token::LBrace)) {
            return Ok(Label {
                name,
                external: true,
                contract,
                instructions: Vec::new(),
            });
        }

        self.expect(Token::LBrace, "Expected '{' to start extern function block")?;
        let mut instructions = Vec::new();
        while !matches!(self.peek(), Some(Token::RBrace)) {
            if self.is_at_end() {
                return Err(format!("Expected '}}' to close extern function '{name}'"));
            }

            let start = self.position;
            instructions.push(self.parse_instruction(&name)?);
            self.record_instruction_span(&name, start);
        }
        self.expect(Token::RBrace, "Expected '}' after extern function block")?;

        Ok(Label {
            name,
            external: true,
            contract,
            instructions,
        })
    }

    fn parse_optional_function_contract(&mut self) -> Result<Option<FunctionContract>, String> {
        if !matches!(self.peek(), Some(Token::LParen)) {
            return Ok(None);
        }
        self.advance();
        let inputs = self.parse_contract_registers(Token::RParen)?;
        self.expect(Token::RParen, "Expected ')' after function inputs")?;
        self.expect(Token::Minus, "Expected '->' in function contract")?;
        self.expect(Token::Greater, "Expected '->' in function contract")?;
        let outputs = if matches!(self.peek(), Some(Token::LParen)) {
            self.advance();
            let values = self.parse_contract_registers(Token::RParen)?;
            self.expect(Token::RParen, "Expected ')' after function outputs")?;
            values
        } else {
            vec![self.parse_contract_register()?]
        };
        let mut effects = Vec::new();
        if matches!(self.peek(), Some(Token::LBracket)) {
            self.advance();
            while !matches!(self.peek(), Some(Token::RBracket)) {
                effects.push(self.expect_register("effect register")?);
                if !matches!(self.peek(), Some(Token::Comma)) {
                    break;
                }
                self.advance();
            }
            self.expect(Token::RBracket, "Expected ']' after contract effects")?;
        }
        let mut inputs_seen = HashSet::new();
        for register in &inputs {
            if !inputs_seen.insert(register.name.as_str()) {
                return Err(format!(
                    "Register {:?} is duplicated in function inputs",
                    register.name
                ));
            }
        }
        let mut outputs_seen = HashSet::new();
        for register in &outputs {
            if !outputs_seen.insert(register.name.as_str()) {
                return Err(format!(
                    "Register {:?} is duplicated in function outputs",
                    register.name
                ));
            }
        }
        let mut effects_seen = HashSet::new();
        for register in &effects {
            if !effects_seen.insert(register.as_str()) {
                return Err(format!(
                    "Register {:?} is duplicated in function effects",
                    register
                ));
            }
            if outputs_seen.contains(register.as_str()) {
                return Err(format!(
                    "Output register {:?} cannot also be an effect",
                    register
                ));
            }
        }
        Ok(Some(FunctionContract {
            inputs,
            outputs,
            effects,
        }))
    }

    fn parse_contract_registers(&mut self, end: Token) -> Result<Vec<ContractRegister>, String> {
        let mut registers = Vec::new();
        if matches!(self.peek(), Some(token) if *token == end) {
            return Ok(registers);
        }
        loop {
            registers.push(self.parse_contract_register()?);
            if !matches!(self.peek(), Some(Token::Comma)) {
                break;
            }
            self.advance();
            if matches!(self.peek(), Some(token) if *token == end) {
                break;
            }
        }
        Ok(registers)
    }

    fn parse_contract_register(&mut self) -> Result<ContractRegister, String> {
        let name = self.expect_register("contract register")?;
        self.expect(Token::Colon, "Expected ':' after contract register")?;
        let width = match self.advance() {
            Some(Token::Ident(width)) => MemoryWidth::parse(&width)?,
            Some(token) => {
                return Err(format!(
                    "Expected width in function contract, found {token:?}"
                ));
            }
            None => return Err(String::from("Expected width in function contract")),
        };
        Ok(ContractRegister { name, width })
    }

    fn record_instruction_span(&mut self, label: &str, start: usize) {
        let Some(spans) = &self.spans else {
            return;
        };
        let Some(first) = spans.get(start) else {
            return;
        };
        let end = self
            .position
            .saturating_sub(1)
            .min(spans.len().saturating_sub(1));
        self.origins
            .record_instruction(label, Span::new(first.source, first.start, spans[end].end));
    }

    fn record_named_span(&mut self, name: &str, start: usize) {
        let Some(spans) = &self.spans else {
            return;
        };
        let Some(first) = spans.get(start) else {
            return;
        };
        let end = self
            .position
            .saturating_sub(1)
            .min(spans.len().saturating_sub(1));
        self.origins
            .record_declaration(name, Span::new(first.source, first.start, spans[end].end));
    }

    fn record_label_span(&mut self, name: &str, start: usize) {
        let Some(spans) = &self.spans else {
            return;
        };
        let Some(first) = spans.get(start) else {
            return;
        };
        let end = self
            .position
            .saturating_sub(1)
            .min(spans.len().saturating_sub(1));
        self.origins
            .record_label(name, Span::new(first.source, first.start, spans[end].end));
    }

    fn parse_memory_declaration(&mut self) -> Result<MemoryDeclaration, String> {
        self.expect(Token::Buf, "Expected buf declaration")?;

        let name = self.expect_ident("buffer name after buf")?;

        self.expect(Token::Colon, "Expected ':' after buffer name")?;

        let width = match self.advance() {
            Some(Token::Ident(name)) => MemoryWidth::parse(&name)?,
            Some(token) => return Err(format!("Expected memory width after ':', found {token:?}")),
            None => {
                return Err(String::from(
                    "Expected memory width after ':', found end of input",
                ));
            }
        };

        let mut inferred_align = None;
        let declaration = match self.peek() {
            Some(Token::Equals) => {
                self.advance();
                if width.is_float() {
                    let value = self.parse_float_literal("memory initializer", width)?;

                    MemoryDeclaration::FloatScalar { name, width, value }
                } else if matches!(self.peek(), Some(Token::Text(_))) {
                    if width != MemoryWidth::U8 {
                        return Err(String::from(
                            "String memory initializers require u8 memory width",
                        ));
                    }

                    let Some(Token::Text(value)) = self.advance() else {
                        unreachable!()
                    };
                    MemoryDeclaration::Array {
                        name,
                        width,
                        values: value
                            .bytes()
                            .map(|value| MemoryValue::Integer(value as i128))
                            .collect(),
                    }
                } else if matches!(self.peek(), Some(Token::LBracket)) {
                    let values = self.parse_memory_array_values(width)?;
                    MemoryDeclaration::Array {
                        name,
                        width,
                        values,
                    }
                } else if matches!(self.peek(), Some(Token::Repeat)) {
                    self.advance();
                    self.expect(Token::LParen, "Expected '(' after repeat")?;
                    let count = self.parse_usize_literal("repeat count")?;
                    self.expect(Token::Comma, "Expected ',' after repeat count")?;
                    let value = self.parse_memory_value(width)?;
                    self.expect(Token::RParen, "Expected ')' after repeat value")?;
                    MemoryDeclaration::Repeat {
                        name,
                        width,
                        count,
                        value,
                    }
                } else if matches!(self.peek(), Some(Token::Addr)) {
                    let value = self.parse_memory_value(width)?;
                    MemoryDeclaration::Array {
                        name,
                        width,
                        values: vec![value],
                    }
                } else if width == MemoryWidth::Ptr {
                    return Err(String::from(
                        "ptr memory initializers require addr <symbol>",
                    ));
                } else {
                    let value = self.parse_integer_literal("memory initializer")?;
                    validate_integer_binding_width(value, width)?;
                    MemoryDeclaration::Scalar { name, width, value }
                }
            }
            Some(Token::LParen) => {
                self.advance();
                let count = self.parse_memory_buffer_count(&mut inferred_align)?;
                self.expect(Token::RParen, "Expected ')' after buffer count")?;

                MemoryDeclaration::Buffer { name, width, count }
            }
            Some(token) => {
                return Err(format!(
                    "Expected '=' for scalar memory or '(' for buffer memory, found {token:?}"
                ));
            }
            None => {
                return Err(String::from(
                    "Expected '=' for scalar memory or '(' for buffer memory, found end of input",
                ));
            }
        };

        if matches!(self.peek(), Some(Token::Align)) {
            self.advance();
            let align = self.parse_usize_literal("memory alignment")?;
            validate_alignment(align)?;
            if let Some(required) = inferred_align {
                if align < required {
                    return Err(format!(
                        "Memory alignment {align} is less than layout alignment {required}"
                    ));
                }
            }
            Ok(MemoryDeclaration::Aligned {
                declaration: Box::new(declaration),
                align,
            })
        } else if let Some(align) = inferred_align {
            Ok(MemoryDeclaration::Aligned {
                declaration: Box::new(declaration),
                align,
            })
        } else {
            Ok(declaration)
        }
    }

    fn parse_memory_array_values(
        &mut self,
        width: MemoryWidth,
    ) -> Result<Vec<MemoryValue>, String> {
        self.expect(
            Token::LBracket,
            "Expected '[' to start memory array initializer",
        )?;
        let mut values = Vec::new();

        if matches!(self.peek(), Some(Token::RBracket)) {
            return Err(String::from("Memory array initializer cannot be empty"));
        }

        loop {
            values.push(self.parse_memory_value(width)?);

            match self.peek() {
                Some(Token::Comma) => {
                    self.advance();
                    if matches!(self.peek(), Some(Token::RBracket)) {
                        return Err(String::from("Memory array initializer cannot end with ','"));
                    }
                }
                Some(Token::RBracket) => {
                    self.advance();
                    break;
                }
                Some(token) => {
                    return Err(format!(
                        "Expected ',' or ']' after memory array value, found {token:?}"
                    ));
                }
                None => {
                    return Err(String::from(
                        "Expected ',' or ']' after memory array value, found end of input",
                    ));
                }
            }
        }

        Ok(values)
    }

    fn parse_memory_value(&mut self, width: MemoryWidth) -> Result<MemoryValue, String> {
        match self.peek() {
            Some(Token::Addr) => {
                if width != MemoryWidth::Ptr {
                    return Err(String::from(
                        "Address memory initializers require ptr memory width",
                    ));
                }

                self.advance();
                let target = self.expect_ident("address target after addr")?;
                Ok(MemoryValue::Addr { target })
            }
            _ => {
                if width == MemoryWidth::Ptr {
                    return Err(String::from(
                        "ptr memory initializers require addr <symbol>",
                    ));
                }

                let value = self.parse_integer_literal("memory initializer")?;
                validate_integer_binding_width(value, width)?;
                Ok(MemoryValue::Integer(value))
            }
        }
    }
}
