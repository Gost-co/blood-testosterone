//! Lexer for the Blood language.
//!
//! Blood files have no semicolons, use `//` comments, dot-separated paths,
//! raw strings (`r#"..."#`) and interpolated strings (`"$name"`, `"${expr}"`).

use crate::diagnostics::{Diagnostic, Diagnostics, Span};

#[derive(Clone, Debug, PartialEq)]
pub enum StrPart {
    Text(String),
    Expr { src: String, lo: usize, hi: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Ident(String),
    Int(String),
    Float(String),
    Str(Vec<StrPart>),
    // Keywords
    Namespace,
    Pub,
    Priv,
    Fn,
    Struct,
    Enum,
    Test,
    Let,
    Mut,
    Move,
    If,
    Else,
    Match,
    Loop,
    For,
    In,
    Break,
    Continue,
    Return,
    Needs,
    Fails,
    Requires,
    Ensures,
    Provide,
    Fail,
    Catch,
    Is,
    Assert,
    Defer,
    Type,
    Where,
    From,
    True,
    False,
    Linear,
    View,
    At, // @
    // Punctuation
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Semi,
    Dot,
    DotDot,
    DotDotEq,
    Eq,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    AndAnd,
    OrOr,
    Bang,
    Question,
    QuestionQuestion,
    FatArrow,
    ThinArrow,
    Pipe,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub line: usize,
}

impl Token {
    pub fn is_ident(&self, s: &str) -> bool {
        matches!(&self.kind, TokenKind::Ident(i) if i == s)
    }
}

pub fn lex(file: &str, src: &str) -> Result<Vec<Token>, Diagnostics> {
    let mut lx = Lexer {
        file: file.to_string(),
        src: src.as_bytes(),
        pos: 0,
        line: 1,
        tokens: Vec::new(),
        errors: Vec::new(),
    };
    lx.run();
    if lx.errors.is_empty() {
        Ok(lx.tokens)
    } else {
        Err(Diagnostics(lx.errors))
    }
}

struct Lexer<'a> {
    file: String,
    src: &'a [u8],
    pos: usize,
    line: usize,
    tokens: Vec<Token>,
    errors: Vec<Diagnostic>,
}

impl<'a> Lexer<'a> {
    fn span(&self, lo: usize, hi: usize) -> Span {
        Span { file: self.file.clone(), lo, hi, line: self.line }
    }
    fn emit(&mut self, kind: TokenKind, lo: usize) {
        let hi = self.pos;
        self.tokens.push(Token { kind, span: self.span(lo, hi), line: self.line });
    }
    fn err(&mut self, lo: usize, hi: usize, msg: &str) {
        self.errors.push(Diagnostic::error("E0101", msg, self.span(lo, hi)));
    }
    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }
    fn peek_at(&self, off: usize) -> Option<u8> {
        self.src.get(self.pos + off).copied()
    }
    fn starts_with(&self, s: &str) -> bool {
        self.src[self.pos..].starts_with(s.as_bytes())
    }
    fn bump(&mut self) -> Option<u8> {
        let b = self.peek();
        if b == Some(b'\n') {
            self.line += 1;
        }
        if b.is_some() {
            self.pos += 1;
        }
        b
    }
    fn is_ident_start(b: u8) -> bool {
        b.is_ascii_alphabetic() || b == b'_'
    }
    fn is_ident_cont(b: u8) -> bool {
        b.is_ascii_alphanumeric() || b == b'_'
    }
    fn keyword(s: &str) -> Option<TokenKind> {
        Some(match s {
            "namespace" => TokenKind::Namespace,
            "pub" => TokenKind::Pub,
            "priv" => TokenKind::Priv,
            "fn" => TokenKind::Fn,
            "struct" => TokenKind::Struct,
            "enum" => TokenKind::Enum,
            "test" => TokenKind::Test,
            "let" => TokenKind::Let,
            "mut" => TokenKind::Mut,
            "move" => TokenKind::Move,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "match" => TokenKind::Match,
            "loop" => TokenKind::Loop,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "return" => TokenKind::Return,
            "needs" => TokenKind::Needs,
            "fails" => TokenKind::Fails,
            "requires" => TokenKind::Requires,
            "ensures" => TokenKind::Ensures,
            "provide" => TokenKind::Provide,
            "fail" => TokenKind::Fail,
            "catch" => TokenKind::Catch,
            "is" => TokenKind::Is,
            "assert" => TokenKind::Assert,
            "defer" => TokenKind::Defer,
            "type" => TokenKind::Type,
            "where" => TokenKind::Where,
            "from" => TokenKind::From,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            "linear" => TokenKind::Linear,
            "view" => TokenKind::View,
            _ => return None,
        })
    }

    fn run(&mut self) {
        while let Some(b) = self.peek() {
            let lo = self.pos;
            if b.is_ascii_whitespace() {
                self.bump();
                continue;
            }
            // Comments: // and /// only
            if self.starts_with("//") {
                while let Some(c) = self.peek() {
                    if c == b'\n' {
                        break;
                    }
                    self.bump();
                }
                continue;
            }
            // Raw strings: r#"..."# (any number of #)
            if b == b'r' && self.peek_at(1) == Some(b'"') {
                self.lex_raw_string(lo);
                continue;
            }
            if b == b'"' {
                self.lex_string(lo);
                continue;
            }
            if b.is_ascii_digit() {
                self.lex_number(lo);
                continue;
            }
            if Self::is_ident_start(b) {
                while let Some(c) = self.peek() {
                    if !Self::is_ident_cont(c) {
                        break;
                    }
                    self.bump();
                }
                let text = String::from_utf8_lossy(&self.src[lo..self.pos]).into_owned().to_string();
                let kind = Self::keyword(&text).unwrap_or(TokenKind::Ident(text));
                self.emit(kind, lo);
                continue;
            }
            self.lex_punct(lo);
        }
        self.emit(TokenKind::Eof, self.pos);
    }

    fn lex_raw_string(&mut self, lo: usize) {
        self.bump(); // r
        self.bump(); // "
        let mut hashes = 0;
        while self.peek() == Some(b'#') {
            self.bump();
            hashes += 1;
        }
        let mut text = String::new();
        loop {
            match self.peek() {
                None => {
                    self.err(lo, self.pos, "unterminated raw string");
                    break;
                }
                Some(b'"') => {
                    let after = self.pos + 1;
                    if self.src[after..].starts_with(&vec![b'#'; hashes][..]) {
                        self.bump();
                        for _ in 0..hashes {
                            self.bump();
                        }
                        break;
                    }
                    text.push('"');
                    self.bump();
                }
                Some(_) => {
                    let c = self.bump().unwrap();
                    text.push(c as char);
                }
            }
        }
        self.emit(TokenKind::Str(vec![StrPart::Text(text)]), lo);
    }

    fn lex_string(&mut self, lo: usize) {
        self.bump(); // opening "
        let mut parts: Vec<StrPart> = Vec::new();
        let mut text = String::new();
        loop {
            match self.peek() {
                None | Some(b'\n') => {
                    self.err(lo, self.pos, "unterminated string literal");
                    break;
                }
                Some(b'"') => {
                    self.bump();
                    break;
                }
                Some(b'\\') => {
                    self.bump();
                    let c = match self.bump() {
                        Some(b'n') => '\n',
                        Some(b't') => '\t',
                        Some(b'r') => '\r',
                        Some(b'\\') => '\\',
                        Some(b'"') => '"',
                        Some(b'$') => '$',
                        Some(b'0') => '\0',
                        Some(other) => {
                            self.err(self.pos - 1, self.pos, &format!("unknown escape \\{}", other as char));
                            other as char
                        }
                        None => break,
                    };
                    text.push(c);
                }
                Some(b'$') => {
                    if self.peek_at(1) == Some(b'$') {
                        self.bump();
                        self.bump();
                        text.push('$');
                        continue;
                    }
                    if !text.is_empty() {
                        parts.push(StrPart::Text(std::mem::take(&mut text)));
                    }
                    let expr_lo = self.pos;
                    self.bump(); // $
                    if self.peek() == Some(b'{') {
                        self.bump();
                        let start = self.pos;
                        let mut depth = 1usize;
                        while let Some(c) = self.peek() {
                            if c == b'"' {
                                // nested string inside interpolation
                                self.lex_string(self.pos);
                                self.tokens.pop(); // discard emitted token; keeps pos advancing
                                continue;
                            }
                            if c == b'{' {
                                depth += 1;
                            } else if c == b'}' {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            self.bump();
                        }
                        let end = self.pos;
                        if depth != 0 {
                            self.err(expr_lo, self.pos, "unterminated string interpolation");
                        } else {
                            self.bump(); // closing }
                        }
                        parts.push(StrPart::Expr {
                            src: String::from_utf8_lossy(&self.src[start..end]).into_owned().to_string(),
                            lo: start,
                            hi: end,
                        });
                    } else {
                        // $name: identifier + dot-separated field path
                        let start = self.pos;
                        while let Some(c) = self.peek() {
                            if Self::is_ident_cont(c) || c == b'.' {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                        if start == self.pos {
                            self.err(expr_lo, self.pos, "expected identifier after '$'");
                        }
                        parts.push(StrPart::Expr {
                            src: String::from_utf8_lossy(&self.src[start..self.pos]).into_owned().to_string(),
                            lo: start,
                            hi: self.pos,
                        });
                    }
                }
                Some(_) => {
                    let c = self.bump().unwrap();
                    text.push(c as char);
                }
            }
        }
        if !text.is_empty() {
            parts.push(StrPart::Text(text));
        }
        self.emit(TokenKind::Str(parts), lo);
    }

    fn lex_number(&mut self, lo: usize) {
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == b'_' {
                self.bump();
            } else {
                break;
            }
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') && self.peek_at(1).map_or(false, |c| c.is_ascii_digit()) {
            is_float = true;
            self.bump();
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() || c == b'_' {
                    self.bump();
                } else {
                    break;
                }
            }
        }
        // numeric suffix: u64, i64, u32, f64, ...
        if matches!(self.peek(), Some(b'u') | Some(b'i') | Some(b'f')) {
            let save = self.pos;
            self.bump();
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    self.bump();
                } else {
                    break;
                }
            }
            if self.pos > save + 1 {
                is_float |= self.src[save] == b'f';
            } else {
                self.pos = save;
            }
        }
        let raw = String::from_utf8_lossy(&self.src[lo..self.pos]).into_owned().replace('_', "");
        let kind = if is_float { TokenKind::Float(raw) } else { TokenKind::Int(raw) };
        self.emit(kind, lo);
    }

    fn lex_punct(&mut self, lo: usize) {
        let two = |src: &[u8], pos: usize, s: &str| src[pos..].starts_with(s.as_bytes());
        let src = self.src;
        let pos = self.pos;
        let (kind, len) = if two(src, pos, "..=") { (TokenKind::DotDotEq, 3) }
            else if two(src, pos, "..") { (TokenKind::DotDot, 2) }
            else if two(src, pos, "==") { (TokenKind::EqEq, 2) }
            else if two(src, pos, "!=") { (TokenKind::Ne, 2) }
            else if two(src, pos, "<=") { (TokenKind::Le, 2) }
            else if two(src, pos, ">=") { (TokenKind::Ge, 2) }
            else if two(src, pos, "&&") { (TokenKind::AndAnd, 2) }
            else if two(src, pos, "||") { (TokenKind::OrOr, 2) }
            else if two(src, pos, "??") { (TokenKind::QuestionQuestion, 2) }
            else if two(src, pos, "=>") { (TokenKind::FatArrow, 2) }
            else if two(src, pos, "->") { (TokenKind::ThinArrow, 2) }
            else if two(src, pos, "+=") { (TokenKind::PlusEq, 2) }
            else if two(src, pos, "-=") { (TokenKind::MinusEq, 2) }
            else if two(src, pos, "*=") { (TokenKind::StarEq, 2) }
            else if two(src, pos, "/=") { (TokenKind::SlashEq, 2) }
            else {
                let c = self.bump().unwrap();
                let kind = match c {
                    b'{' => TokenKind::LBrace,
                    b'}' => TokenKind::RBrace,
                    b'(' => TokenKind::LParen,
                    b')' => TokenKind::RParen,
                    b'[' => TokenKind::LBracket,
                    b']' => TokenKind::RBracket,
                    b',' => TokenKind::Comma,
                    b':' => TokenKind::Colon,
                    b';' => TokenKind::Semi,
                    b'.' => TokenKind::Dot,
                    b'=' => TokenKind::Eq,
                    b'<' => TokenKind::Lt,
                    b'>' => TokenKind::Gt,
                    b'+' => TokenKind::Plus,
                    b'-' => TokenKind::Minus,
                    b'*' => TokenKind::Star,
                    b'/' => TokenKind::Slash,
                    b'%' => TokenKind::Percent,
                    b'!' => TokenKind::Bang,
                    b'?' => TokenKind::Question,
                    b'|' => TokenKind::Pipe,
                    b'@' => TokenKind::At,
                    other => {
                        self.err(lo, self.pos, &format!("unexpected character '{}'", other as char));
                        return;
                    }
                };
                self.tokens.push(Token { kind, span: self.span(lo, self.pos), line: self.line });
                return;
            };
        self.pos = pos + len;
        self.tokens.push(Token { kind, span: self.span(lo, self.pos), line: self.line });
    }

}
