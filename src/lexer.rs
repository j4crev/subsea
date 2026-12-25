use crate::diagnostic::{Diagnostic, SourceId, Span};
use crate::grammar::Token;
#[cfg(test)]
use std::iter::Peekable;
use std::str::Chars;

trait CharStream {
    fn peek(&mut self) -> Option<char>;
    fn peek_second(&mut self) -> Option<char>;
    fn next_char(&mut self) -> Option<char>;
}

#[cfg(test)]
impl CharStream for Peekable<Chars<'_>> {
    fn peek(&mut self) -> Option<char> {
        Peekable::peek(self).copied()
    }

    fn peek_second(&mut self) -> Option<char> {
        let mut clone = self.clone();
        clone.next();
        clone.next()
    }

    fn next_char(&mut self) -> Option<char> {
        self.next()
    }
}

impl CharStream for Chars<'_> {
    fn peek(&mut self) -> Option<char> {
        self.clone().next()
    }

    fn peek_second(&mut self) -> Option<char> {
        let mut clone = self.clone();
        clone.next();
        clone.next()
    }

    fn next_char(&mut self) -> Option<char> {
        self.next()
    }
}

#[cfg(test)]
pub fn get_next_token(chars: &mut Peekable<Chars>) -> Result<Option<Token>, String> {
    skip_ignored(chars)?;
    lex_token(chars)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpannedToken {
    pub token: Token,
    pub span: Span,
}

pub fn lex_with_spans(source: &str, source_id: SourceId) -> Result<Vec<SpannedToken>, Diagnostic> {
    let mut tokens = Vec::new();
    let total_len = source.len();
    let mut chars = source.chars();

    loop {
        skip_whitespace(&mut chars);
        let skip_start = total_len - chars.as_str().len();
        if let Err(error) = skip_ignored(&mut chars) {
            return Err(Diagnostic::new(error).at(Span::new(
                source_id,
                skip_start,
                (skip_start + 2).min(total_len),
            )));
        }

        let token_start = total_len - chars.as_str().len();
        if chars.as_str().is_empty() {
            break;
        }

        let token = lex_token(&mut chars).map_err(|error| {
            let token_end =
                (total_len - chars.as_str().len()).max((token_start + 1).min(total_len));
            Diagnostic::new(error).at(Span::new(source_id, token_start, token_end))
        })?;
        let token_end = total_len - chars.as_str().len();

        if let Some(token) = token {
            tokens.push(SpannedToken {
                token,
                span: Span::new(source_id, token_start, token_end),
            });
        }
    }

    Ok(tokens)
}

fn skip_whitespace(chars: &mut impl CharStream) {
    while let Some(c) = chars.peek() {
        if c.is_whitespace() {
            chars.next_char();
        } else {
            break;
        }
    }
}

fn skip_ignored(chars: &mut impl CharStream) -> Result<(), String> {
    loop {
        match chars.peek() {
            Some(c) if c.is_whitespace() => {
                chars.next_char();
            }
            Some('/') => match chars.peek_second() {
                Some('/') => {
                    chars.next_char();
                    chars.next_char();

                    while let Some(next_char) = chars.peek() {
                        if next_char == '\n' {
                            break;
                        }
                        chars.next_char();
                    }
                }
                Some('*') => {
                    chars.next_char();
                    chars.next_char();

                    let mut prev_was_star = false;
                    let mut closed = false;

                    while let Some(next_char) = chars.next_char() {
                        if prev_was_star && next_char == '/' {
                            closed = true;
                            break;
                        }

                        prev_was_star = next_char == '*';
                    }

                    if !closed {
                        return Err(String::from("Unterminated multiline comment"));
                    }
                }
                _ => break,
            },
            _ => break,
        }
    }

    Ok(())
}

fn lex_token(chars: &mut impl CharStream) -> Result<Option<Token>, String> {
    let char = chars.next_char();
    let token = match char {
        Some('.') => match chars.peek() {
            Some(c) if is_ident_start(c) => Some(Token::LocalIdent(lex_ident(chars))),
            _ => return Err(String::from("Expected local identifier after '.'")),
        },
        Some('&') => Some(Token::Ampersand),
        Some('|') => Some(Token::Pipe),
        Some('^') => Some(Token::Caret),
        Some('%') => Some(Token::Percent),
        Some('~') => Some(Token::Tilde),
        Some('+') => Some(Token::Plus),
        Some('-') => Some(Token::Minus),
        Some('*') => {
            if chars.peek() == Some('*') {
                chars.next_char();
                Some(Token::DoubleStar)
            } else {
                Some(Token::Star)
            }
        }
        Some('/') => Some(Token::Slash),
        Some('=') => {
            if chars.peek() == Some('=') {
                chars.next_char();
                Some(Token::EqualsEquals)
            } else {
                Some(Token::Equals)
            }
        }
        Some('!') => {
            if chars.peek() == Some('=') {
                chars.next_char();
                Some(Token::NotEquals)
            } else {
                return Err(String::from("Expected '=' after '!'"));
            }
        }
        Some('<') => {
            if chars.peek() == Some('<') {
                chars.next_char();
                Some(Token::ShiftLeft)
            } else if chars.peek() == Some('=') {
                chars.next_char();
                Some(Token::LessEquals)
            } else {
                Some(Token::Less)
            }
        }
        Some('>') => {
            if chars.peek() == Some('>') {
                chars.next_char();
                Some(Token::ShiftRight)
            } else if chars.peek() == Some('=') {
                chars.next_char();
                Some(Token::GreaterEquals)
            } else {
                Some(Token::Greater)
            }
        }
        Some('(') => Some(Token::LParen),
        Some(')') => Some(Token::RParen),
        Some('{') => Some(Token::LBrace),
        Some('}') => Some(Token::RBrace),
        Some('[') => Some(Token::LBracket),
        Some(']') => Some(Token::RBracket),
        Some(':') => {
            if chars.peek() == Some(':') {
                chars.next_char();
                Some(Token::DoubleColon)
            } else {
                Some(Token::Colon)
            }
        }
        Some(',') => Some(Token::Comma),
        Some('`') => {
            let mut value = String::new();
            while let Some(next_char) = chars.next_char() {
                if next_char == '`' {
                    return Ok(Some(Token::RawText(value)));
                }

                value.push(next_char);
            }

            return Err(String::from("Unterminated raw text block"));
        }
        Some('"') => {
            let mut value = String::new();
            while let Some(next_char) = chars.next_char() {
                match next_char {
                    '"' => return Ok(Some(Token::Text(value))),
                    '\\' => match chars.next_char() {
                        Some('n') => value.push('\n'),
                        Some('t') => value.push('\t'),
                        Some('"') => value.push('"'),
                        Some('\\') => value.push('\\'),
                        Some(escaped) => return Err(format!("Unknown string escape \\{escaped}")),
                        None => return Err(String::from("Unterminated string escape")),
                    },
                    _ => value.push(next_char),
                }
            }

            return Err(String::from("Unterminated string literal"));
        }
        Some(c) if c.is_ascii_digit() => Some(lex_number(c, chars)?),
        Some(c) if is_ident_start(c) => {
            let s = lex_ident_after(c, chars);

            match s.as_str() {
                "asm" => Some(Token::Asm),
                "if" => Some(Token::If),
                "i" => prefixed_integer_operator(
                    chars,
                    Token::ILess,
                    Token::ILessEquals,
                    Token::IGreater,
                    Token::IGreaterEquals,
                    Token::IStar,
                    Token::ISlash,
                    Token::IPercent,
                )
                .or(Some(Token::Ident(s))),
                "call" => Some(Token::Call),
                "const" => Some(Token::Const),
                "addr" => Some(Token::Addr),
                "align" => Some(Token::Align),
                "data" => Some(Token::Data),
                "exit" => Some(Token::Exit),
                "extern" => Some(Token::Extern),
                "export" => Some(Token::Export),
                "f32" => {
                    prefixed_float_operator(chars, MemoryWidthTokens::F32).or(Some(Token::Ident(s)))
                }
                "f64" => {
                    prefixed_float_operator(chars, MemoryWidthTokens::F64).or(Some(Token::Ident(s)))
                }
                "from" => Some(Token::From),
                "in" => Some(Token::In),
                "import" => Some(Token::Import),
                "jmp" => Some(Token::Jmp),
                "keep" => Some(Token::Keep),
                "layout" => Some(Token::Layout),
                "buf" => Some(Token::Buf),
                "nop" => Some(Token::Nop),
                "out" => Some(Token::Out),
                "pop" => Some(Token::Pop),
                "print" => Some(Token::Print),
                "push" => Some(Token::Push),
                "read" => Some(Token::Read),
                "ret" => Some(Token::Ret),
                "repeat" => Some(Token::Repeat),
                "section" => Some(Token::Section),
                "slice" => Some(Token::Slice),
                "stack" => Some(Token::Stack),
                "stdin" => Some(Token::Stdin),
                "syscall" => Some(Token::Syscall),
                "zero" => Some(Token::Zero),
                "u" => prefixed_integer_operator(
                    chars,
                    Token::ULess,
                    Token::ULessEquals,
                    Token::UGreater,
                    Token::UGreaterEquals,
                    Token::UStar,
                    Token::USlash,
                    Token::UPercent,
                )
                .or(Some(Token::Ident(s))),
                register if is_lexical_register(register) => Some(Token::Register(s)),
                _ => Some(Token::Ident(s)),
            }
        }
        None => None,
        Some(char) => return Err(format!("Unknown character {char:?}")),
    };

    Ok(token)
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic()
}

fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

fn lex_ident(chars: &mut impl CharStream) -> String {
    let first = chars.next_char().unwrap();
    lex_ident_after(first, chars)
}

fn lex_ident_after(first: char, chars: &mut impl CharStream) -> String {
    let mut value = String::from(first);

    while let Some(next_char) = chars.peek() {
        if is_ident_continue(next_char) {
            value.push(chars.next_char().unwrap());
        } else {
            break;
        }
    }

    value
}

fn prefixed_integer_operator(
    chars: &mut impl CharStream,
    less: Token,
    less_equals: Token,
    greater: Token,
    greater_equals: Token,
    star: Token,
    slash: Token,
    percent: Token,
) -> Option<Token> {
    match chars.peek() {
        Some('>') if matches!(greater, Token::IGreater) => {
            if chars.peek_second() == Some('>') {
                chars.next_char();
                chars.next_char();
                Some(Token::IShiftRight)
            } else {
                Some(prefixed_comparison(chars, greater, greater_equals))
            }
        }
        Some('<') => Some(prefixed_comparison(chars, less, less_equals)),
        Some('>') => Some(prefixed_comparison(chars, greater, greater_equals)),
        Some('*') => {
            chars.next_char();
            Some(star)
        }
        Some('/') => {
            chars.next_char();
            Some(slash)
        }
        Some('%') => {
            chars.next_char();
            Some(percent)
        }
        _ => None,
    }
}

fn prefixed_comparison(chars: &mut impl CharStream, plain: Token, equals: Token) -> Token {
    chars.next_char();
    if chars.peek() == Some('=') {
        chars.next_char();
        equals
    } else {
        plain
    }
}

#[derive(Clone, Copy)]
enum MemoryWidthTokens {
    F32,
    F64,
}

fn prefixed_float_operator(chars: &mut impl CharStream, width: MemoryWidthTokens) -> Option<Token> {
    let token = match (width, chars.peek()) {
        (MemoryWidthTokens::F32, Some('+')) => Token::F32Plus,
        (MemoryWidthTokens::F32, Some('-')) => Token::F32Minus,
        (MemoryWidthTokens::F32, Some('*')) => Token::F32Star,
        (MemoryWidthTokens::F32, Some('/')) => Token::F32Slash,
        (MemoryWidthTokens::F32, Some('<')) => {
            return Some(prefixed_comparison(
                chars,
                Token::F32Less,
                Token::F32LessEquals,
            ));
        }
        (MemoryWidthTokens::F32, Some('>')) => {
            return Some(prefixed_comparison(
                chars,
                Token::F32Greater,
                Token::F32GreaterEquals,
            ));
        }
        (MemoryWidthTokens::F64, Some('+')) => Token::F64Plus,
        (MemoryWidthTokens::F64, Some('-')) => Token::F64Minus,
        (MemoryWidthTokens::F64, Some('*')) => Token::F64Star,
        (MemoryWidthTokens::F64, Some('/')) => Token::F64Slash,
        (MemoryWidthTokens::F64, Some('<')) => {
            return Some(prefixed_comparison(
                chars,
                Token::F64Less,
                Token::F64LessEquals,
            ));
        }
        (MemoryWidthTokens::F64, Some('>')) => {
            return Some(prefixed_comparison(
                chars,
                Token::F64Greater,
                Token::F64GreaterEquals,
            ));
        }
        (MemoryWidthTokens::F32, Some('=')) => {
            return prefixed_equals(chars, Token::F32EqualsEquals);
        }
        (MemoryWidthTokens::F32, Some('!')) => return prefixed_equals(chars, Token::F32NotEquals),
        (MemoryWidthTokens::F64, Some('=')) => {
            return prefixed_equals(chars, Token::F64EqualsEquals);
        }
        (MemoryWidthTokens::F64, Some('!')) => return prefixed_equals(chars, Token::F64NotEquals),
        _ => return None,
    };

    chars.next_char();
    Some(token)
}

fn prefixed_equals(chars: &mut impl CharStream, token: Token) -> Option<Token> {
    if chars.peek_second() == Some('=') {
        chars.next_char();
        chars.next_char();
        Some(token)
    } else {
        None
    }
}

fn lex_number(first: char, chars: &mut impl CharStream) -> Result<Token, String> {
    let mut num_str = String::from(first);

    if first == '0' && matches!(chars.peek(), Some('x' | 'X' | 'b' | 'B')) {
        let prefix = chars.next_char().unwrap();
        num_str.push(prefix);
        let radix_name = match prefix {
            'x' | 'X' => "hexadecimal",
            'b' | 'B' => "binary",
            _ => unreachable!(),
        };

        let mut has_digits = false;
        while let Some(c) = chars.peek() {
            if match prefix {
                'x' | 'X' => c.is_ascii_hexdigit(),
                'b' | 'B' => matches!(c, '0' | '1'),
                _ => unreachable!(),
            } {
                has_digits = true;
                num_str.push(chars.next_char().unwrap());
            } else {
                break;
            }
        }

        if !has_digits {
            return Err(format!("Expected {radix_name} digits after 0{prefix}"));
        }

        return Ok(Token::NumberLiteral(num_str));
    }

    while let Some(c) = chars.peek() {
        if c.is_ascii_digit() {
            num_str.push(chars.next_char().unwrap());
        } else {
            break;
        }
    }

    if chars.peek() == Some('.')
        && chars
            .peek_second()
            .is_some_and(|next| next.is_ascii_digit())
    {
        num_str.push(chars.next_char().unwrap());

        while let Some(c) = chars.peek() {
            if c.is_ascii_digit() {
                num_str.push(chars.next_char().unwrap());
            } else {
                break;
            }
        }

        return Ok(Token::FloatLiteral(num_str));
    }

    Ok(Token::NumberLiteral(num_str))
}

fn is_lexical_register(s: &str) -> bool {
    crate::register::is_lexical_register(s)
}
