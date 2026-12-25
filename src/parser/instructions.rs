use super::*;

impl Parser {
    pub(super) fn parse_namespaced_instruction(
        &mut self,
        namespace: String,
    ) -> Result<Instruction, String> {
        let operation = match self.advance() {
            Some(Token::LocalIdent(operation)) => operation,
            Some(token) => {
                return Err(format!(
                    "Expected namespaced instruction after {namespace}, found {token:?}"
                ));
            }
            None => {
                return Err(format!(
                    "Expected namespaced instruction after {namespace}, found end of input"
                ));
            }
        };

        match (namespace.as_str(), operation.as_str()) {
            ("linux", "exit") => {
                let code = self.parse_exit_code()?;
                Ok(Instruction::Exit { code })
            }
            ("linux", "print") => self.parse_print_instruction(),
            ("linux", "read") => self.parse_read_instruction(),
            ("linux", "release") => self.parse_release_instruction(),
            ("linux", "reserve") => Err(String::from(
                "linux.reserve(size) returns a pointer; assign it to a destination",
            )),
            ("linux", "syscall") => Ok(Instruction::Syscall),
            _ => Err(format!("Unknown instruction \"{namespace}.{operation}\"")),
        }
    }

    pub(super) fn parse_inline_asm(&mut self) -> Result<Instruction, String> {
        match self.advance() {
            Some(Token::RawText(text)) => {
                let text = normalize_inline_asm(text);
                if text.trim().is_empty() {
                    Err(String::from("Inline assembly cannot be empty"))
                } else {
                    Ok(Instruction::InlineAsm { text })
                }
            }
            Some(token) => Err(format!(
                "Expected raw text block after asm, found {token:?}"
            )),
            None => Err(String::from(
                "Expected raw text block after asm, found end of input",
            )),
        }
    }

    pub(super) fn parse_print_instruction(&mut self) -> Result<Instruction, String> {
        match self.advance() {
            Some(Token::Ident(name)) => {
                if matches!(self.peek(), Some(Token::LocalIdent(_))) {
                    return self
                        .parse_ident_operand(name)
                        .map(|operand| Instruction::Print {
                            parts: vec![PrintPart::Operand(operand)],
                        });
                }

                Ok(Instruction::Print {
                    parts: vec![PrintPart::Binding(name)],
                })
            }
            Some(Token::Register(name)) => Ok(Instruction::Print {
                parts: vec![PrintPart::FormattedOperand {
                    format: PrintFormat::SignedDecimal(MemoryWidth::I64),
                    operand: Operand::Register(name),
                }],
            }),
            Some(Token::NumberLiteral(value)) => parse_integer_value(&value, false)
                .map(|value| Instruction::Print {
                    parts: vec![PrintPart::FormattedOperand {
                        format: PrintFormat::SignedDecimal(MemoryWidth::I64),
                        operand: Operand::Immediate(value),
                    }],
                })
                .map_err(|_| format!("Invalid integer literal {value:?}")),
            Some(Token::FloatLiteral(value)) => Err(format!(
                "Float literal {value} cannot be printed directly yet; bind it with const name:f32 or const name:f64 first"
            )),
            Some(Token::Minus) => match self.advance() {
                Some(Token::NumberLiteral(value)) => parse_signed_integer(&value, true)
                    .map_err(|_| format!("Invalid integer literal -{value}"))
                    .map(|value| Instruction::Print {
                        parts: vec![PrintPart::FormattedOperand {
                            format: PrintFormat::SignedDecimal(MemoryWidth::I64),
                            operand: Operand::Immediate(value),
                        }],
                    }),
                Some(Token::FloatLiteral(value)) => Err(format!(
                    "Float literal -{value} cannot be printed directly yet; bind it with const name:f32 or const name:f64 first"
                )),
                Some(token) => Err(format!(
                    "Expected number after '-' in print operand, found {token:?}"
                )),
                None => Err(String::from(
                    "Expected number after '-' in print operand, found end of input",
                )),
            },
            Some(Token::Text(value)) => self.parse_print_literal(value),
            Some(token) => Err(format!(
                "Expected binding name, register, integer, or string literal after linux.print, found {token:?}"
            )),
            None => Err(String::from(
                "Expected binding name, register, integer, or string literal after linux.print, found end of input",
            )),
        }
    }

    pub(super) fn parse_instruction(&mut self, current_label: &str) -> Result<Instruction, String> {
        match self.advance() {
            Some(Token::Call) => {
                let target = self.parse_control_target("call", current_label)?;
                Ok(Instruction::Call { target })
            }
            Some(Token::Jmp) => {
                let target = self.parse_control_target("jump", current_label)?;
                let condition = self.parse_optional_jump_condition()?;
                Ok(Instruction::Jmp { target, condition })
            }
            Some(Token::Exit) => Err(suggest_namespaced_instruction("exit", "linux.exit")),
            Some(Token::Asm) => self.parse_inline_asm(),
            Some(Token::In) => Err(suggest_raw_x86_instruction("in")),
            Some(Token::Const) => self.parse_const_declaration(),
            Some(Token::Print) => Err(suggest_namespaced_instruction("print", "linux.print")),
            Some(Token::Nop) => Ok(Instruction::Nop),
            Some(Token::Pop) => {
                let dst = self.parse_operand()?;
                Ok(Instruction::Pop { dst })
            }
            Some(Token::Out) => Err(suggest_raw_x86_instruction("out")),
            Some(Token::Push) => {
                let src = self.parse_operand()?;
                Ok(Instruction::Push { src })
            }
            Some(Token::Read) => Err(suggest_namespaced_instruction("read", "linux.read")),
            Some(Token::Ret) => Ok(Instruction::Ret),
            Some(Token::Stack) => self.parse_stack_declaration(),
            Some(Token::Syscall) => Err(suggest_namespaced_instruction("syscall", "linux.syscall")),
            Some(Token::Ampersand) => Err(String::from(
                "Address-of syntax is only supported on the right side of assignment",
            )),
            Some(Token::LocalIdent(name)) if matches!(self.peek(), Some(Token::Colon)) => {
                self.advance();
                Ok(Instruction::Label {
                    name: mangle_local_label(current_label, &name),
                })
            }
            Some(Token::Ident(name)) if matches!(self.peek(), Some(Token::LocalIdent(_))) => {
                self.parse_namespaced_instruction(name)
            }
            Some(Token::Ident(name)) if matches!(self.peek(), Some(Token::Colon)) => Err(format!(
                "Nested label {name}: must be local; write .{name}: instead"
            )),
            Some(Token::Ident(name)) if matches!(self.peek(), Some(Token::LBracket)) => {
                let address = self.parse_indexed_address(name)?;
                let width = self.parse_optional_memory_width()?;

                self.parse_assignment(AssignmentTarget::Operand(Operand::Dereference {
                    address,
                    width,
                }))
            }
            Some(Token::Ident(name)) => {
                self.parse_assignment(AssignmentTarget::Operand(Operand::Ident(name)))
            }
            Some(Token::LBracket) => {
                let address = self.parse_address()?;
                self.expect(Token::RBracket, "Expected ']' after memory operand")?;
                let width = self.parse_optional_memory_width()?;

                self.parse_assignment(AssignmentTarget::Operand(Operand::Dereference {
                    address,
                    width,
                }))
            }
            Some(Token::Register(name)) => self.parse_register_assignment(name),
            Some(token) => Err(format!("Expected instruction, found {token:?}")),
            None => Err(String::from("Expected instruction, found end of input")),
        }
    }

    pub(super) fn parse_const_declaration(&mut self) -> Result<Instruction, String> {
        let name = self.expect_ident("binding name after const")?;

        let width = self.parse_optional_binding_width()?;
        self.expect(Token::Equals, "Expected '=' after binding name")?;

        let value = self.parse_binding_value(width)?;

        Ok(Instruction::Const { name, value })
    }

    pub(super) fn parse_stack_declaration(&mut self) -> Result<Instruction, String> {
        let name = self.expect_ident("stack variable name after stack")?;

        self.expect(Token::Colon, "Expected ':' after stack variable name")?;
        let width_name = self.expect_ident("stack variable type after ':'")?;

        if width_name == "str" {
            self.expect(Token::Equals, "Expected '=' after stack string type")?;
            let value = self.parse_string_initializer()?;

            return Ok(Instruction::StackString { name, value });
        }

        let width = MemoryWidth::parse(&width_name)?;

        if matches!(self.peek(), Some(Token::LParen)) {
            if width != MemoryWidth::U8 {
                return Err(String::from(
                    "Stack buffer declarations require u8 element width",
                ));
            }

            self.advance();
            let count = self.parse_buffer_count()?;
            self.expect(Token::RParen, "Expected ')' after stack buffer count")?;
            return Ok(Instruction::StackBuffer { name, count });
        }

        self.expect(Token::Equals, "Expected '=' after stack variable width")?;
        let value = self.parse_operand()?;

        Ok(Instruction::Stack { name, width, value })
    }

    pub(super) fn parse_read_instruction(&mut self) -> Result<Instruction, String> {
        self.expect(Token::LParen, "Expected '(' after linux.read")?;
        let src = match self.advance() {
            Some(Token::Stdin) => ReadSource::Stdin,
            Some(token) => {
                return Err(format!("Expected read source stdin, found {token:?}"));
            }
            None => {
                return Err(String::from(
                    "Expected read source stdin, found end of input",
                ));
            }
        };

        self.expect(Token::Comma, "Expected ',' after read source")?;
        let dst = self.parse_operand()?;
        self.expect(Token::Comma, "Expected ',' after read destination")?;
        let len = self.parse_operand()?;
        self.expect(Token::RParen, "Expected ')' after read buffer size")?;

        Ok(Instruction::Read { src, dst, len })
    }

    pub(super) fn parse_release_instruction(&mut self) -> Result<Instruction, String> {
        self.expect(Token::LParen, "Expected '(' after linux.release")?;
        let ptr = self.parse_operand()?;
        self.expect(Token::Comma, "Expected ',' after release pointer")?;
        let len = self.parse_operand()?;
        self.expect(Token::RParen, "Expected ')' after release size")?;

        Ok(Instruction::Release { ptr, len })
    }

    pub(super) fn parse_string_initializer(&mut self) -> Result<StringInitializer, String> {
        match self.advance() {
            Some(Token::Text(value)) => Ok(StringInitializer::Literal(value)),
            Some(Token::Slice) => {
                self.expect(Token::LParen, "Expected '(' after slice")?;
                let ptr = self.parse_operand()?;
                self.expect(Token::Comma, "Expected ',' after slice pointer")?;
                let len = self.parse_operand()?;
                self.expect(Token::RParen, "Expected ')' after slice length")?;

                Ok(StringInitializer::Slice { ptr, len })
            }
            Some(Token::Ident(name)) => Err(format!(
                "Expected string literal or slice initializer after '=', found {name:?}"
            )),
            Some(token) => Err(format!(
                "Expected string literal or slice initializer after '=', found {token:?}"
            )),
            None => Err(String::from(
                "Expected string literal or slice initializer after '=', found end of input",
            )),
        }
    }

    pub(super) fn parse_control_target(
        &mut self,
        instruction: &str,
        current_label: &str,
    ) -> Result<ControlTarget, String> {
        match self.advance() {
            Some(Token::Ident(target)) if matches!(self.peek(), Some(Token::LBracket)) => {
                let address = self.parse_indexed_address(target)?;
                let width = self.parse_optional_memory_width()?;
                Ok(ControlTarget::Operand(Operand::Dereference {
                    address,
                    width,
                }))
            }
            Some(Token::Ident(target)) => Ok(ControlTarget::Label(target)),
            Some(Token::LocalIdent(target)) => Ok(ControlTarget::Label(mangle_local_label(
                current_label,
                &target,
            ))),
            Some(Token::LBracket) => {
                let address = self.parse_address()?;
                self.expect(Token::RBracket, "Expected ']' after memory operand")?;
                let width = self.parse_optional_memory_width()?;
                Ok(ControlTarget::Operand(Operand::Dereference {
                    address,
                    width,
                }))
            }
            Some(Token::Register(target)) => Ok(ControlTarget::Operand(Operand::Register(target))),
            Some(token) => Err(format!(
                "Expected {instruction} target label, register, or memory operand, found {token:?}"
            )),
            None => Err(format!(
                "Expected {instruction} target label, register, or memory operand, found end of input"
            )),
        }
    }

    pub(super) fn parse_optional_jump_condition(
        &mut self,
    ) -> Result<Option<ConditionExpr>, String> {
        if !matches!(self.peek(), Some(Token::If)) {
            return Ok(None);
        }

        self.advance();
        self.parse_condition_expr().map(Some)
    }

    pub(super) fn parse_optional_assignment_condition(
        &mut self,
    ) -> Result<Option<ConditionExpr>, String> {
        if !matches!(self.peek(), Some(Token::If)) {
            return Ok(None);
        }

        self.advance();
        self.parse_condition_expr().map(Some)
    }

    pub(super) fn parse_condition_expr(&mut self) -> Result<ConditionExpr, String> {
        let lhs = self.parse_operand()?;
        self.parse_condition_expr_after_lhs(lhs)
    }

    pub(super) fn parse_condition_expr_after_lhs(
        &mut self,
        lhs: Operand,
    ) -> Result<ConditionExpr, String> {
        if matches!(self.peek(), Some(Token::Ampersand)) {
            self.advance();
            let rhs = self.parse_operand()?;
            let op = self.parse_compare_op()?;
            let zero = self.parse_operand()?;

            if !matches!(op, CompareOp::Equal | CompareOp::NotEqual) {
                return Err(String::from(
                    "Bitwise-and conditions only support == 0 or != 0",
                ));
            }

            if zero != Operand::Immediate(0) {
                return Err(String::from(
                    "Bitwise-and conditions must compare against 0",
                ));
            }

            return Ok(ConditionExpr::BitwiseAndZero { lhs, rhs, op });
        }

        let op = self.parse_compare_op()?;
        let rhs = self.parse_operand()?;

        Ok(ConditionExpr::Compare(Condition { lhs, op, rhs }))
    }

    pub(super) fn parse_compare_op(&mut self) -> Result<CompareOp, String> {
        match self.advance() {
            Some(token) if compare_op(&token).is_some() => Ok(compare_op(&token).unwrap()),
            Some(token) => Err(format!("Expected comparison operator, found {token:?}")),
            None => Err(String::from(
                "Expected comparison operator, found end of input",
            )),
        }
    }

    pub(super) fn parse_register_assignment(
        &mut self,
        high_or_dst: String,
    ) -> Result<Instruction, String> {
        if !matches!(self.peek(), Some(Token::Colon)) {
            return self
                .parse_assignment(AssignmentTarget::Operand(Operand::Register(high_or_dst)));
        }

        self.advance();
        let low = self.expect_register("low register after register-pair ':'")?;

        self.parse_assignment(AssignmentTarget::RegisterPair(RegisterPair {
            high: high_or_dst,
            low,
        }))
    }

    pub(super) fn parse_assignment(
        &mut self,
        dst: AssignmentTarget,
    ) -> Result<Instruction, String> {
        self.expect(Token::Equals, "Expected '=' after assignment destination")?;

        if matches!(dst, AssignmentTarget::RegisterPair(_)) {
            return self.parse_wide_assignment(dst);
        }

        let value = if matches!(self.peek(), Some(Token::Tilde)) {
            self.advance();
            let operand = self.parse_operand()?;
            AssignmentValue::BitwiseUnary {
                op: crate::ast::BitwiseUnaryOp::Not,
                operand,
            }
        } else if self.next_tokens_are_intrinsic_call() {
            self.parse_intrinsic_call_assignment_value()?
        } else if self.next_tokens_are_linux_reserve_call() {
            self.parse_linux_reserve_assignment_value()?
        } else if matches!(self.peek(), Some(Token::Text(_))) {
            self.parse_string_bytes_assignment_value()?
        } else {
            let expression = self.parse_expression(0)?;
            match self.peek() {
                Some(Token::Slash) => {
                    return Err(String::from(
                        "Division must specify signedness; use i/ or u/",
                    ));
                }
                Some(Token::Percent) => {
                    return Err(String::from("Modulo must specify signedness; use i% or u%"));
                }
                _ => {}
            }

            if let (
                Expression::Operand(lhs),
                Some(op @ (AssignmentOp::FloatBinary(_, _) | AssignmentOp::UnsupportedDivision)),
            ) = (&expression, self.peek().and_then(assignment_op))
            {
                if matches!(op, AssignmentOp::UnsupportedDivision) {
                    self.advance();
                    return Err(String::from(
                        "Widened division requires a register-pair destination; use `high:low = lhs u/ rhs` or `high:low = lhs i/ rhs`",
                    ));
                }
                self.advance();
                let rhs = self.parse_operand()?;
                assignment_value(op, lhs.clone(), rhs)
            } else if self.peek().and_then(compare_op).is_some() {
                self.assignment_condition_value(expression)?
            } else {
                expression_assignment_value(expression)
            }
        };

        if let Some(condition) = self.parse_optional_assignment_condition()? {
            Ok(Instruction::AssignIf {
                dst,
                value,
                condition,
            })
        } else {
            Ok(Instruction::Assign { dst, value })
        }
    }

    pub(super) fn next_tokens_are_intrinsic_call(&self) -> bool {
        matches!(self.peek(), Some(Token::Ident(_)))
            && matches!(self.tokens.get(self.position + 1), Some(Token::LParen))
    }

    pub(super) fn next_tokens_are_linux_reserve_call(&self) -> bool {
        matches!(self.peek(), Some(Token::Ident(namespace)) if namespace == "linux")
            && matches!(self.tokens.get(self.position + 1), Some(Token::LocalIdent(operation)) if operation == "reserve")
    }

    pub(super) fn parse_linux_reserve_assignment_value(
        &mut self,
    ) -> Result<AssignmentValue, String> {
        self.advance();
        self.advance();
        self.expect(Token::LParen, "Expected '(' after linux.reserve")?;
        let len = self.parse_operand()?;
        self.expect(Token::RParen, "Expected ')' after reserve size")?;

        Ok(AssignmentValue::LinuxReserve { len })
    }

    pub(super) fn parse_string_bytes_assignment_value(
        &mut self,
    ) -> Result<AssignmentValue, String> {
        let Some(Token::Text(value)) = self.advance() else {
            unreachable!()
        };

        if value.is_empty() {
            return Err(String::from("String byte assignment cannot be empty"));
        }

        Ok(AssignmentValue::StringBytes { value })
    }

    pub(super) fn parse_intrinsic_call_assignment_value(
        &mut self,
    ) -> Result<AssignmentValue, String> {
        let name = match self.advance() {
            Some(Token::Ident(name)) => name,
            _ => unreachable!(),
        };
        let op = parse_intrinsic_op(&name)?;

        self.expect(Token::LParen, "Expected '(' after intrinsic name")?;
        let args = self.parse_intrinsic_args(&name)?;
        self.expect(Token::Colon, "Expected ':' after typed intrinsic call")?;
        let width_name = self.expect_ident("typed intrinsic width after ':'")?;
        let width = MemoryWidth::parse(&width_name)?;

        validate_intrinsic_arity(op, args.len())?;

        Ok(AssignmentValue::IntrinsicCall { op, width, args })
    }

    pub(super) fn parse_intrinsic_args(&mut self, name: &str) -> Result<Vec<Operand>, String> {
        let mut args = Vec::new();

        if matches!(self.peek(), Some(Token::RParen)) {
            self.advance();
            return Ok(args);
        }

        loop {
            args.push(self.parse_operand()?);

            match self.peek() {
                Some(Token::Comma) => {
                    self.advance();
                    if matches!(self.peek(), Some(Token::RParen)) {
                        return Err(format!("Typed intrinsic call {name} cannot end with ','"));
                    }
                }
                Some(Token::RParen) => {
                    self.advance();
                    return Ok(args);
                }
                Some(token) => {
                    return Err(format!(
                        "Expected ',' or ')' after typed intrinsic argument, found {token:?}"
                    ));
                }
                None => {
                    return Err(String::from(
                        "Expected ',' or ')' after typed intrinsic argument, found end of input",
                    ));
                }
            }
        }
    }

    pub(super) fn parse_wide_assignment(
        &mut self,
        dst: AssignmentTarget,
    ) -> Result<Instruction, String> {
        if matches!(self.peek(), Some(Token::Register(_)))
            && matches!(self.tokens.get(self.position + 1), Some(Token::Colon))
        {
            let lhs = self.parse_register_pair_operand()?;
            let op = match self.advance() {
                Some(Token::Plus) => PairBinaryOp::Add,
                Some(Token::Minus) => PairBinaryOp::Subtract,
                Some(token) => {
                    return Err(format!(
                        "Register-pair assignment expected '+' or '-' after register-pair left operand, found {token:?}"
                    ));
                }
                None => {
                    return Err(String::from(
                        "Register-pair assignment expected '+' or '-' after register-pair left operand, found end of input",
                    ));
                }
            };
            let rhs = self.parse_register_pair_operand()?;
            let value = AssignmentValue::PairBinary { op, lhs, rhs };

            if let Some(condition) = self.parse_optional_assignment_condition()? {
                return Ok(Instruction::AssignIf {
                    dst,
                    value,
                    condition,
                });
            }

            return Ok(Instruction::Assign { dst, value });
        }

        let lhs = self.parse_operand()?;
        let Some(op) = self.peek().and_then(assignment_op) else {
            return Err(String::from(
                "Register-pair assignment needs a widened operator after the left operand; e.g. `high:low = lhs u* rhs`",
            ));
        };

        if !matches!(op, AssignmentOp::Wide { .. }) {
            return Err(String::from(
                "Register-pair assignment only supports widened `u*`, `i*`, `u/`, or `i/`.",
            ));
        }

        self.advance();
        let rhs = self.parse_operand()?;
        let value = assignment_value(op, lhs, rhs);

        if let Some(condition) = self.parse_optional_assignment_condition()? {
            Ok(Instruction::AssignIf {
                dst,
                value,
                condition,
            })
        } else {
            Ok(Instruction::Assign { dst, value })
        }
    }

    pub(super) fn parse_register_pair_operand(&mut self) -> Result<RegisterPair, String> {
        let high = self.expect_register("high register in register-pair operand")?;
        self.expect(Token::Colon, "Expected ':' in register-pair operand")?;
        let low = self.expect_register("low register in register-pair operand")?;

        Ok(RegisterPair { high, low })
    }

    pub(super) fn parse_expression(&mut self, min_precedence: u8) -> Result<Expression, String> {
        let mut lhs = self.parse_expression_primary()?;

        while let Some((op, precedence, right_associative)) = self.peek().and_then(expression_op) {
            if precedence < min_precedence {
                break;
            }

            self.advance();
            let next_min_precedence = if right_associative {
                precedence
            } else {
                precedence + 1
            };
            let rhs = self.parse_expression(next_min_precedence)?;
            lhs = Expression::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }

        Ok(lhs)
    }

    pub(super) fn parse_expression_primary(&mut self) -> Result<Expression, String> {
        if matches!(self.peek(), Some(Token::LParen)) {
            self.advance();
            let expression = self.parse_expression(0)?;
            self.expect(Token::RParen, "Expected ')' after expression")?;
            Ok(expression)
        } else {
            self.parse_operand().map(Expression::Operand)
        }
    }

    pub(super) fn assignment_condition_value(
        &mut self,
        expression: Expression,
    ) -> Result<AssignmentValue, String> {
        match expression {
            Expression::Operand(lhs) => Ok(AssignmentValue::Condition(
                self.parse_condition_expr_after_lhs(lhs)?,
            )),
            Expression::Binary {
                op: ExprOp::Math(MathOp::BitAnd),
                lhs,
                rhs,
            } => {
                let op = self.parse_compare_op()?;
                let zero = self.parse_operand()?;

                if !matches!(op, CompareOp::Equal | CompareOp::NotEqual) {
                    return Err(String::from(
                        "Bitwise-and conditions only support == 0 or != 0",
                    ));
                }

                if zero != Operand::Immediate(0) {
                    return Err(String::from(
                        "Bitwise-and conditions must compare against 0",
                    ));
                }

                let (Expression::Operand(lhs), Expression::Operand(rhs)) = (*lhs, *rhs) else {
                    return Err(String::from(
                        "Bitwise-and conditions only support simple operands",
                    ));
                };

                Ok(AssignmentValue::Condition(ConditionExpr::BitwiseAndZero {
                    lhs,
                    rhs,
                    op,
                }))
            }
            _ => Err(String::from(
                "Comparison assignments require a simple operand on the left side",
            )),
        }
    }

    pub(super) fn parse_print_literal(&mut self, value: String) -> Result<Instruction, String> {
        if !matches!(self.peek(), Some(Token::Comma)) {
            return Ok(Instruction::Print {
                parts: vec![PrintPart::Literal(value)],
            });
        }

        let mut args = Vec::new();
        while matches!(self.peek(), Some(Token::Comma)) {
            self.advance();

            args.push(self.parse_print_arg()?);
        }

        let segments = split_format_literal(&value)?;
        let placeholder_count = segments
            .iter()
            .filter(|segment| matches!(segment, FormatSegment::Placeholder(_)))
            .count();
        if placeholder_count != args.len() {
            return Err(format!(
                "Print format expected {} argument(s), found {}",
                placeholder_count,
                args.len()
            ));
        }

        let mut parts = Vec::new();
        let mut args = args.into_iter();
        for segment in segments {
            match segment {
                FormatSegment::Literal(literal) => {
                    if !literal.is_empty() {
                        parts.push(PrintPart::Literal(literal));
                    }
                }
                FormatSegment::Placeholder(format) => {
                    let arg = args
                        .next()
                        .ok_or_else(|| String::from("Internal error: missing print argument"))?;
                    parts.push(print_part_for_format_arg(format, arg));
                }
            }
        }

        Ok(Instruction::Print { parts })
    }

    pub(super) fn parse_print_arg(&mut self) -> Result<PrintArg, String> {
        if let Some(Token::Ident(name)) = self.peek().cloned() {
            if !matches!(
                self.tokens.get(self.position + 1),
                Some(Token::LBracket | Token::LocalIdent(_))
            ) {
                self.advance();
                return Ok(PrintArg::Ident(name));
            }
        }

        self.parse_operand().map(PrintArg::Operand)
    }

    pub(super) fn parse_optional_binding_width(&mut self) -> Result<Option<MemoryWidth>, String> {
        self.parse_optional_width("binding width")
    }

    pub(super) fn parse_binding_value(
        &mut self,
        width: Option<MemoryWidth>,
    ) -> Result<BindingValue, String> {
        match self.advance() {
            Some(Token::Text(value)) => {
                if width.is_some() {
                    return Err(String::from("String bindings cannot have an integer width"));
                }

                Ok(BindingValue::String(value))
            }
            Some(Token::NumberLiteral(value)) if width.is_some_and(MemoryWidth::is_float) => {
                parse_float_binding_value(&value, width)
            }
            Some(Token::NumberLiteral(value)) => parse_integer_binding_value(&value, width),
            Some(Token::FloatLiteral(value)) => parse_float_binding_value(&value, width),
            Some(Token::Minus) => match self.advance() {
                Some(Token::NumberLiteral(value)) if width.is_some_and(MemoryWidth::is_float) => {
                    parse_float_binding_value(&format!("-{value}"), width)
                }
                Some(Token::NumberLiteral(value)) => {
                    let value = parse_signed_integer(&value, true)
                        .map_err(|_| format!("Invalid integer binding value -{value}"))?;
                    parse_integer_binding_value(&value.to_string(), width)
                }
                Some(Token::FloatLiteral(value)) => {
                    parse_float_binding_value(&format!("-{value}"), width)
                }
                Some(token) => Err(format!(
                    "Expected number after '-' in binding value, found {token:?}"
                )),
                None => Err(String::from(
                    "Expected number after '-' in binding value, found end of input",
                )),
            },
            Some(token) => Err(format!(
                "Expected string or integer literal after '=', found {token:?}"
            )),
            None => Err(String::from(
                "Expected string or integer literal after '=', found end of input",
            )),
        }
    }

    pub(super) fn parse_integer_literal(&mut self, context: &str) -> Result<i128, String> {
        match self.advance() {
            Some(Token::NumberLiteral(value)) => parse_integer_value(&value, false)
                .map_err(|_| format!("Invalid integer {context} {value:?}")),
            Some(Token::Minus) => match self.advance() {
                Some(Token::NumberLiteral(value)) => parse_signed_integer(&value, true)
                    .map_err(|_| format!("Invalid integer {context} -{value}")),
                Some(token) => Err(format!(
                    "Expected number after '-' in {context}, found {token:?}"
                )),
                None => Err(format!(
                    "Expected number after '-' in {context}, found end of input"
                )),
            },
            Some(token) => Err(format!("Expected integer {context}, found {token:?}")),
            None => Err(format!("Expected integer {context}, found end of input")),
        }
    }

    pub(super) fn parse_integer_literal_for_width(
        &mut self,
        context: &str,
        width: MemoryWidth,
    ) -> Result<i128, String> {
        match self.advance() {
            Some(Token::NumberLiteral(value)) => {
                parse_integer_value_for_width(&value, false, width)
                    .map_err(|_| format!("Invalid integer {context} {value:?}"))
            }
            Some(Token::Minus) => match self.advance() {
                Some(Token::NumberLiteral(value)) => {
                    parse_integer_value_for_width(&value, true, width)
                        .map_err(|_| format!("Invalid integer {context} -{value}"))
                }
                Some(token) => Err(format!(
                    "Expected number after '-' in {context}, found {token:?}"
                )),
                None => Err(format!(
                    "Expected number after '-' in {context}, found end of input"
                )),
            },
            Some(token) => Err(format!("Expected integer {context}, found {token:?}")),
            None => Err(format!("Expected integer {context}, found end of input")),
        }
    }

    pub(super) fn parse_float_literal(
        &mut self,
        context: &str,
        width: MemoryWidth,
    ) -> Result<String, String> {
        match self.advance() {
            Some(Token::NumberLiteral(value) | Token::FloatLiteral(value)) => {
                validate_float_literal(&value, width, context)?;
                Ok(value)
            }
            Some(Token::Minus) => match self.advance() {
                Some(Token::NumberLiteral(value) | Token::FloatLiteral(value)) => {
                    let value = format!("-{value}");
                    validate_float_literal(&value, width, context)?;
                    Ok(value)
                }
                Some(token) => Err(format!(
                    "Expected number after '-' in {context}, found {token:?}"
                )),
                None => Err(format!(
                    "Expected number after '-' in {context}, found end of input"
                )),
            },
            Some(token) => Err(format!("Expected float {context}, found {token:?}")),
            None => Err(format!("Expected float {context}, found end of input")),
        }
    }

    pub(super) fn parse_usize_literal(&mut self, context: &str) -> Result<usize, String> {
        match self.advance() {
            Some(Token::NumberLiteral(value)) => parse_unsigned_integer(&value)
                .and_then(|value| usize::try_from(value).map_err(|_| ()))
                .map_err(|_| format!("Invalid {context} {value:?}")),
            Some(Token::Ident(name)) => self.parse_layout_member_value(&name, context),
            Some(Token::Minus) => Err(format!("{context} cannot be negative")),
            Some(token) => Err(format!("Expected {context}, found {token:?}")),
            None => Err(format!("Expected {context}, found end of input")),
        }
    }

    pub(super) fn parse_buffer_count(&mut self) -> Result<usize, String> {
        let value = match self.advance() {
            Some(Token::NumberLiteral(value)) => parse_unsigned_integer(&value)
                .and_then(|value| usize::try_from(value).map_err(|_| ()))
                .map_err(|_| format!("Invalid buffer count {value:?}"))?,
            Some(Token::Ident(name)) => self.parse_layout_member_value(&name, "buffer count")?,
            Some(Token::Minus) => return Err(String::from("Buffer count must be greater than 0")),
            Some(token) => return Err(format!("Expected buffer count, found {token:?}")),
            None => return Err(String::from("Expected buffer count, found end of input")),
        };

        if value == 0 {
            Err(String::from("Buffer count must be greater than 0"))
        } else {
            Ok(value)
        }
    }

    pub(super) fn parse_memory_buffer_count(
        &mut self,
        inferred_align: &mut Option<usize>,
    ) -> Result<usize, String> {
        if let Some(Token::Ident(name)) = self.peek().cloned() {
            self.advance();
            if matches!(self.peek(), Some(Token::LocalIdent(_))) {
                return self.parse_layout_member_value(&name, "buffer count");
            }
            let layout = self
                .layouts
                .get(&name)
                .ok_or_else(|| format!("Unknown layout {name:?}"))?;
            *inferred_align = Some(layout.align);
            return Ok(layout.size);
        }
        self.parse_buffer_count()
    }

    pub(super) fn parse_layout_member_value(
        &mut self,
        name: &str,
        context: &str,
    ) -> Result<usize, String> {
        let Some(Token::LocalIdent(member)) = self.peek().cloned() else {
            return Err(format!(
                "Expected layout member after {name:?} in {context}"
            ));
        };
        self.advance();
        let Some(layout) = self.layouts.get(name) else {
            return Err(format!("Unknown layout {name:?}"));
        };
        match member.as_str() {
            "size" => Ok(layout.size),
            "align" => Ok(layout.align),
            field => layout
                .fields
                .get(field)
                .copied()
                .ok_or_else(|| format!("Layout {name:?} has no field {field:?}")),
        }
    }

    pub(super) fn parse_exit_code(&mut self) -> Result<u8, String> {
        let code = match self.advance() {
            Some(Token::NumberLiteral(value)) => parse_unsigned_integer(&value)
                .and_then(|value| u16::try_from(value).map_err(|_| ()))
                .map_err(|_| format!("Invalid exit code {value:?}"))?,
            Some(Token::Minus) => return Err(String::from("Exit code must be between 0 and 255")),
            Some(token) => return Err(format!("Expected exit code, found {token:?}")),
            None => return Err(String::from("Expected exit code, found end of input")),
        };

        if code <= 255 {
            Ok(code as u8)
        } else {
            Err(String::from("Exit code must be between 0 and 255"))
        }
    }

    pub(super) fn parse_operand(&mut self) -> Result<Operand, String> {
        let operand = match self.advance() {
            Some(Token::Ampersand) => match self.advance() {
                Some(Token::Ident(name)) if matches!(self.peek(), Some(Token::LBracket)) => {
                    self.parse_indexed_address(name).map(Operand::AddressOf)
                }
                Some(Token::Ident(name)) => Ok(Operand::Pointer(name)),
                Some(Token::Register(name)) => Err(format!(
                    "Cannot take the address of register {name}; expected a label after '&'"
                )),
                Some(Token::NumberLiteral(value)) => Err(format!(
                    "Cannot take the address of immediate value {value}; expected a label after '&'"
                )),
                Some(Token::FloatLiteral(value)) => Err(format!(
                    "Cannot take the address of float literal {value}; expected a label after '&'"
                )),
                Some(Token::LBracket) => {
                    let address = self.parse_address()?;
                    self.expect(Token::RBracket, "Expected ']' after address-of expression")?;
                    Ok(Operand::AddressOf(address))
                }
                Some(token) => Err(format!("Expected label after '&', found {token:?}")),
                None => Err(String::from("Expected label after '&', found end of input")),
            },
            Some(Token::LBracket) => {
                let address = self.parse_address()?;
                self.expect(Token::RBracket, "Expected ']' after memory operand")?;
                let width = self.parse_optional_memory_width()?;

                Ok(Operand::Dereference { address, width })
            }
            Some(Token::Minus) => match self.advance() {
                Some(Token::NumberLiteral(value)) => parse_signed_integer(&value, true)
                    .map(Operand::Immediate)
                    .map_err(|_| format!("Invalid integer literal -{value}")),
                Some(Token::FloatLiteral(value)) => Ok(Operand::FloatLiteral(format!("-{value}"))),
                Some(token) => Err(format!("Expected number after '-', found {token:?}")),
                None => Err(String::from(
                    "Expected number after '-', found end of input",
                )),
            },
            Some(Token::NumberLiteral(value)) => parse_integer_value(&value, false)
                .map(Operand::Immediate)
                .map_err(|_| format!("Invalid integer literal {value:?}")),
            Some(Token::FloatLiteral(value)) => Ok(Operand::FloatLiteral(value)),
            Some(Token::Register(name)) => Ok(Operand::Register(name)),
            Some(Token::Ident(name)) if matches!(self.peek(), Some(Token::LBracket)) => {
                let address = self.parse_indexed_address(name)?;
                let width = self.parse_optional_memory_width()?;
                Ok(Operand::Dereference { address, width })
            }
            Some(Token::Ident(name)) => self.parse_ident_operand(name),
            Some(token) => Err(format!("Expected operand, found {token:?}")),
            None => Err(String::from("Expected operand, found end of input")),
        }?;

        self.parse_optional_operand_suffix(operand)
    }

    pub(super) fn parse_optional_operand_suffix(
        &mut self,
        operand: Operand,
    ) -> Result<Operand, String> {
        let mut operand = operand;

        loop {
            if matches!(self.peek(), Some(Token::DoubleColon)) {
                operand = self.parse_converted_operand(operand)?;
            } else {
                return Ok(operand);
            }
        }
    }

    pub(super) fn parse_converted_operand(&mut self, operand: Operand) -> Result<Operand, String> {
        self.advance();
        match self.advance() {
            Some(Token::Ident(name)) if name == "zx" => Ok(Operand::Converted {
                operand: Box::new(operand),
                conversion: WidthConversion::ZeroExtend,
            }),
            Some(Token::Ident(name)) if name == "sx" => Ok(Operand::Converted {
                operand: Box::new(operand),
                conversion: WidthConversion::SignExtend,
            }),
            Some(Token::Ident(name)) => {
                let width = MemoryWidth::parse(&name).map_err(|_| {
                    format!("Unknown conversion ::{name}; expected ::zx, ::sx, or a memory width")
                })?;
                Ok(Operand::Cast {
                    operand: Box::new(operand),
                    width,
                })
            }
            Some(token) => Err(format!(
                "Expected width conversion after '::', found {token:?}"
            )),
            None => Err(String::from(
                "Expected width conversion after '::', found end of input",
            )),
        }
    }

    pub(super) fn parse_indexed_address(&mut self, base: String) -> Result<Address, String> {
        self.expect(Token::LBracket, "Expected '[' after indexed memory base")?;

        let mut rest = Vec::new();
        if !matches!(self.peek(), Some(Token::RBracket)) {
            rest.push((AddressOperator::Add, self.parse_address_term()?));

            while matches!(self.peek(), Some(Token::Plus | Token::Minus)) {
                let operator = match self.advance() {
                    Some(Token::Plus) => AddressOperator::Add,
                    Some(Token::Minus) => AddressOperator::Subtract,
                    _ => unreachable!(),
                };

                rest.push((operator, self.parse_address_term()?));
            }
        }

        self.expect(Token::RBracket, "Expected ']' after indexed memory offset")?;

        Ok(Address {
            first: AddressTerm::Ident(base),
            rest,
        })
    }

    pub(super) fn parse_optional_memory_width(&mut self) -> Result<Option<MemoryWidth>, String> {
        self.parse_optional_width("memory width")
    }

    pub(super) fn parse_optional_width(
        &mut self,
        expected: &str,
    ) -> Result<Option<MemoryWidth>, String> {
        if !matches!(self.peek(), Some(Token::Colon)) {
            return Ok(None);
        }

        self.advance();

        match self.advance() {
            Some(Token::Ident(name)) => MemoryWidth::parse(&name).map(Some),
            Some(token) => Err(format!("Expected {expected} after ':', found {token:?}")),
            None => Err(format!("Expected {expected} after ':', found end of input")),
        }
    }

    pub(super) fn parse_ident_operand(&mut self, name: String) -> Result<Operand, String> {
        let Some(Token::LocalIdent(property)) = self.peek().cloned() else {
            return Ok(Operand::Ident(name));
        };

        self.advance();

        if let Some(layout) = self.layouts.get(&name) {
            let value = match property.as_str() {
                "size" => layout.size,
                "align" => layout.align,
                field => layout
                    .fields
                    .get(field)
                    .copied()
                    .ok_or_else(|| format!("Layout {name:?} has no field {field:?}"))?,
            };
            return Ok(Operand::Immediate(value as i128));
        }

        let property = match property.as_str() {
            "len" => StringProperty::Len,
            "ptr" => StringProperty::Ptr,
            _ => {
                return Err(format!(
                    "Unknown property .{property}; expected .ptr or .len"
                ));
            }
        };

        Ok(Operand::StringProperty { name, property })
    }

    pub(super) fn parse_address(&mut self) -> Result<Address, String> {
        let first = self.parse_address_term()?;
        let mut rest = Vec::new();

        while matches!(self.peek(), Some(Token::Plus | Token::Minus)) {
            let operator = match self.advance() {
                Some(Token::Plus) => AddressOperator::Add,
                Some(Token::Minus) => AddressOperator::Subtract,
                _ => unreachable!(),
            };

            rest.push((operator, self.parse_address_term()?));
        }

        Ok(Address { first, rest })
    }

    pub(super) fn parse_address_term(&mut self) -> Result<AddressTerm, String> {
        match self.advance() {
            Some(Token::NumberLiteral(value)) => {
                if matches!(self.peek(), Some(Token::Star)) {
                    return Err(String::from(
                        "Only registers can be scaled in memory operands",
                    ));
                }

                parse_integer_value(&value, false)
                    .map(AddressTerm::Immediate)
                    .map_err(|_| format!("Invalid integer literal {value:?}"))
            }
            Some(Token::FloatLiteral(value)) => Err(format!(
                "Float literal {value} is not valid inside a memory operand"
            )),
            Some(Token::Register(name)) => {
                if is_vector_register_name(&name) {
                    return Err(format!(
                        "Vector register {name} cannot be used as a memory address"
                    ));
                }

                if matches!(self.peek(), Some(Token::Star)) {
                    self.advance();

                    let scale = self.parse_address_scale()?;
                    Ok(AddressTerm::ScaledRegister {
                        register: name,
                        scale,
                    })
                } else {
                    Ok(AddressTerm::Register(name))
                }
            }
            Some(Token::Ident(name)) => {
                if matches!(self.peek(), Some(Token::Star)) {
                    return Err(String::from(
                        "Only registers can be scaled in memory operands",
                    ));
                }

                if let Some(Token::LocalIdent(property)) = self.peek().cloned() {
                    self.advance();
                    let layout = self
                        .layouts
                        .get(&name)
                        .ok_or_else(|| format!("Unknown layout {name:?}"))?;
                    let value = match property.as_str() {
                        "size" => layout.size,
                        "align" => layout.align,
                        field => layout
                            .fields
                            .get(field)
                            .copied()
                            .ok_or_else(|| format!("Layout {name:?} has no field {field:?}"))?,
                    };
                    Ok(AddressTerm::Immediate(value as i128))
                } else {
                    Ok(AddressTerm::Ident(name))
                }
            }
            Some(Token::LBracket) => Err(String::from("Nested dereference is not supported yet")),
            Some(Token::Ampersand) => Err(String::from(
                "Address-of syntax is not valid inside a memory operand",
            )),
            Some(token) => Err(format!("Expected address term, found {token:?}")),
            None => Err(String::from("Expected address term, found end of input")),
        }
    }

    pub(super) fn parse_address_scale(&mut self) -> Result<i64, String> {
        let scale = match self.advance() {
            Some(Token::NumberLiteral(value)) => parse_unsigned_integer(&value)
                .and_then(|value| i64::try_from(value).map_err(|_| ()))
                .map_err(|_| format!("Invalid address scale {value:?}"))?,
            Some(token) => {
                return Err(format!("Expected address scale after '*', found {token:?}"));
            }
            None => {
                return Err(String::from(
                    "Expected address scale after '*', found end of input",
                ));
            }
        };

        if matches!(scale, 1 | 2 | 4 | 8) {
            Ok(scale)
        } else {
            Err(format!(
                "Invalid address scale {scale}; expected one of 1, 2, 4, or 8"
            ))
        }
    }

    pub(super) fn expect(&mut self, expected: Token, message: &str) -> Result<(), String> {
        match self.advance() {
            Some(token) if token == expected => Ok(()),
            Some(token) => Err(format!("{message}, found {token:?}")),
            None => Err(format!("{message}, found end of input")),
        }
    }

    pub(super) fn expect_ident(&mut self, expected: &str) -> Result<String, String> {
        match self.advance() {
            Some(Token::Ident(name)) => Ok(name),
            Some(token) => Err(format!("Expected {expected}, found {token:?}")),
            None => Err(format!("Expected {expected}, found end of input")),
        }
    }

    pub(super) fn expect_register(&mut self, expected: &str) -> Result<String, String> {
        match self.advance() {
            Some(Token::Register(name)) => Ok(name),
            Some(token) => Err(format!("Expected {expected}, found {token:?}")),
            None => Err(format!("Expected {expected}, found end of input")),
        }
    }

    pub(super) fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.position)
    }

    pub(super) fn advance(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.position).cloned();
        self.position += usize::from(token.is_some());
        token
    }

    pub(super) fn is_at_end(&self) -> bool {
        self.position >= self.tokens.len()
    }
}
