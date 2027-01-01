//! Recursive-descent + precedence-climbing parser for Blood.

use crate::ast::*;
use crate::diagnostics::{Diagnostic, Diagnostics, Span};
use crate::lexer::{lex, StrPart, Token, TokenKind};

pub fn parse(file: &str, src: &str) -> Result<Program, Diagnostics> {
    let tokens = lex(file, src)?;
    let mut p = Parser { file: file.to_string(), tokens, pos: 0, errors: Diagnostics::new(), no_struct: 0 };
    let program = p.parse_program()?;
    // Item-level parse failures were recovered internally; surface them.
    if !p.errors.is_empty() {
        return Err(p.errors);
    }
    Ok(program)
}

struct Parser {
    file: String,
    tokens: Vec<Token>,
    pos: usize,
    errors: Diagnostics,
    /// > 0 while parsing a control-flow head (match scrutinee, if condition,
    /// for iterable): a trailing `{` belongs to the block, not a struct literal.
    no_struct: usize,
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }
    fn peek_n(&self, n: usize) -> &Token {
        &self.tokens[(self.pos + n).min(self.tokens.len() - 1)]
    }
    fn kind(&self) -> &TokenKind { &self.peek().kind }
    fn at(&self, k: &TokenKind) -> bool { self.kind() == k }
    fn line(&self) -> usize { self.peek().line }
    fn prev_line(&self) -> usize {
        if self.pos == 0 { 0 } else { self.tokens[self.pos - 1].line }
    }
    fn span(&self) -> Span { self.peek().span.clone() }
    fn prev_span(&self) -> Span {
        if self.pos == 0 { self.span() } else { self.tokens[self.pos - 1].span.clone() }
    }
    fn bump(&mut self) -> Token {
        let t = self.peek().clone();
        if !self.at(&TokenKind::Eof) { self.pos += 1; }
        t
    }
    fn eat(&mut self, k: &TokenKind) -> bool {
        if self.at(k) { self.bump(); true } else { false }
    }
    fn expect(&mut self, k: &TokenKind, what: &str) -> Result<Token, Diagnostic> {
        if self.at(k) { Ok(self.bump()) }
        else {
            Err(Diagnostic::error("E0201", format!("expected {}, found {:?}", what, self.kind()), self.span()))
        }
    }
    fn err(&mut self, code: &'static str, msg: impl Into<String>, span: Span) {
        self.errors.push(Diagnostic::error(code, msg, span));
    }
    fn ident(&mut self) -> Result<String, Diagnostic> {
        match self.kind().clone() {
            TokenKind::Ident(s) => { self.bump(); Ok(s) }
            _ => Err(Diagnostic::error("E0201", format!("expected identifier, found {:?}", self.kind()), self.span())),
        }
    }
    /// Parse a dot-separated path of identifiers.
    fn path(&mut self) -> Result<(Vec<String>, Span), Diagnostic> {
        let lo = self.span();
        let mut parts = vec![self.ident()?];
        while self.at(&TokenKind::Dot) && matches!(self.peek_n(1).kind, TokenKind::Ident(_)) {
            self.bump();
            parts.push(self.ident()?);
        }
        Ok((parts, lo.merge(&self.prev_span())))
    }
    /// Top-level failure declaration: `fail TooBig` / `fail Missing { key: str }`.
    fn parse_failure(&mut self, lo: Span) -> Result<FailureDef, Diagnostic> {
        self.expect(&TokenKind::Fail, "'fail'")?;
        let (parts, _) = self.path()?;
        let name = parts.last().cloned().unwrap_or_default();
        let mut fields = Vec::new();
        if self.at(&TokenKind::LBrace) {
            self.bump();
            let mut i = 0;
            while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                let flo = self.span();
                let fname = if matches!(self.kind(), TokenKind::Ident(_)) && self.peek_n(1).kind == TokenKind::Colon {
                    let n = self.ident()?;
                    self.bump(); // :
                    n
                } else {
                    i += 1;
                    format!("{}", i - 1)
                };
                let ty = self.parse_type()?;
                fields.push(Field { name: fname, ty, default: None, span: flo.merge(&self.prev_span()) });
                if !self.eat(&TokenKind::Comma) { break; }
            }
            self.expect(&TokenKind::RBrace, "'}'")?;
        }
        Ok(FailureDef { name, fields, span: lo.merge(&self.prev_span()) })
    }

    /// Recover from a failed item parse by skipping to the next top-level keyword.
    fn recover_item(&mut self) {
        while !self.at(&TokenKind::Eof) {
            if matches!(self.kind(),
                TokenKind::Pub | TokenKind::Priv | TokenKind::Fn | TokenKind::Struct
                | TokenKind::Enum | TokenKind::Test | TokenKind::Type | TokenKind::At)
                && self.prev_line() < self.line()
            {
                break;
            }
            self.bump();
        }
    }

    fn parse_program(&mut self) -> Result<Program, Diagnostics> {
        let mut namespace = String::new();
        let start = self.span();
        if self.eat(&TokenKind::Namespace) {
            match self.path() {
                Ok((parts, _)) => namespace = parts.join("."),
                Err(d) => self.errors.push(d),
            }
        }
        let mut items = Vec::new();
        while !self.at(&TokenKind::Eof) {
            let mut derives = Vec::new();
            while self.at(&TokenKind::At) {
                match self.parse_attribute() {
                    Ok(ds) => derives.extend(ds),
                    Err(d) => { self.errors.push(d); self.recover_item(); break; }
                }
            }
            if !derives.is_empty() && matches!(self.kind(), TokenKind::Eof) { break; }
            let vis = if self.eat(&TokenKind::Pub) { Visibility::Pub }
                else if self.eat(&TokenKind::Priv) { Visibility::Priv }
                else { Visibility::Default };
            let item_start = self.span();
            let result = match self.kind() {
                TokenKind::Struct => self.parse_struct(derives, vis, item_start).map(Item::Struct),
                TokenKind::Enum => self.parse_enum(derives, vis, item_start).map(Item::Enum),
                TokenKind::Fn => self.parse_fn(item_start).map(Item::Fn),
                TokenKind::Test => self.parse_test(item_start).map(Item::Test),
                TokenKind::Type => self.parse_type_alias(item_start).map(Item::TypeAlias),
                TokenKind::Fail => self.parse_failure(item_start).map(Item::Failure),
                TokenKind::Eof => break,
                _ => Err(Diagnostic::error("E0201", format!("unexpected top-level token {:?}", self.kind()), self.span())),
            };
            match result {
                Ok(item) => items.push(item),
                Err(d) => { self.errors.push(d); self.recover_item(); }
            }
        }
        Ok(Program { namespace, items, span: start.merge(&self.prev_span()) })
    }

    fn parse_attribute(&mut self) -> Result<Vec<String>, Diagnostic> {
        let lo = self.span();
        self.expect(&TokenKind::At, "'@'")?;
        let (name, _) = self.path()?;
        let name = name.join(".");
        if name != "derive" {
            self.err("E0201", format!("unknown attribute @{}", name), lo);
            if self.at(&TokenKind::LParen) { self.skip_balanced(TokenKind::LParen, TokenKind::RParen); }
            return Ok(vec![]);
        }
        let mut derives = Vec::new();
        if self.eat(&TokenKind::LParen) {
            while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                let (d, _) = self.path()?;
                derives.push(d.join("."));
                if !self.eat(&TokenKind::Comma) { break; }
            }
            self.expect(&TokenKind::RParen, "')'")?;
        }
        Ok(derives)
    }

    fn skip_balanced(&mut self, open: TokenKind, close: TokenKind) {
        let mut depth = 0;
        while !self.at(&TokenKind::Eof) {
            if self.at(&open) { depth += 1; }
            else if self.at(&close) {
                depth -= 1;
                if depth == 0 { self.bump(); return; }
            }
            self.bump();
        }
    }

    fn parse_generics(&mut self) -> Result<Vec<String>, Diagnostic> {
        if !self.eat(&TokenKind::Lt) { return Ok(vec![]); }
        let mut names = Vec::new();
        while !self.at(&TokenKind::Gt) && !self.at(&TokenKind::Eof) {
            // Bounds like `T: std.Ord + std.Copy` or `T: ?Discard`
            let name = self.ident()?;
            names.push(name);
            if self.eat(&TokenKind::Colon) {
                while !self.at(&TokenKind::Gt) && !self.at(&TokenKind::Comma) && !self.at(&TokenKind::Eof) {
                    self.bump();
                }
            }
            if !self.eat(&TokenKind::Comma) { break; }
        }
        self.expect(&TokenKind::Gt, "'>'")?;
        Ok(names)
    }

    fn parse_fields(&mut self) -> Result<Vec<Field>, Diagnostic> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut fields = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let lo = self.span();
            let name = self.ident()?;
            self.expect(&TokenKind::Colon, "':'")?;
            let ty = self.parse_type()?;
            let default = if self.eat(&TokenKind::Eq) { Some(self.parse_expr(0)?) } else { None };
            fields.push(Field { name, ty, default, span: lo.merge(&self.prev_span()) });
            if !self.eat(&TokenKind::Comma) { break; }
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(fields)
    }

    fn parse_struct(&mut self, derives: Vec<String>, vis: Visibility, lo: Span) -> Result<StructDef, Diagnostic> {
        self.expect(&TokenKind::Struct, "'struct'")?;
        let name = self.ident()?;
        let generics = self.parse_generics()?;
        let fields = self.parse_fields()?;
        Ok(StructDef { name, generics, fields, derives, vis, span: lo.merge(&self.prev_span()) })
    }

    fn parse_enum(&mut self, derives: Vec<String>, vis: Visibility, lo: Span) -> Result<EnumDef, Diagnostic> {
        self.expect(&TokenKind::Enum, "'enum'")?;
        let name = self.ident()?;
        let generics = self.parse_generics()?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut variants = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let vlo = self.span();
            self.eat(&TokenKind::Dot); // canonical variant syntax `.Rect { .. }`
            let vname = self.ident()?;
            let fields = if self.at(&TokenKind::LParen) {
                self.bump();
                let mut fs = Vec::new();
                let mut i = 0;
                while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                    let (name, span) = if matches!(self.kind(), TokenKind::Ident(_)) && self.peek_n(1).kind == TokenKind::Colon {
                        let n = self.ident()?;
                        self.bump(); // :
                        (n, span_of(self.prev_span()))
                    } else {
                        (format!("{}", i), span_of(self.span()))
                    };
                    let ty = self.parse_type()?;
                    fs.push(Field { name, ty, default: None, span: span.merge(&self.prev_span()) });
                    i += 1;
                    if !self.eat(&TokenKind::Comma) { break; }
                }
                self.expect(&TokenKind::RParen, "')'")?;
                fs
            } else if self.at(&TokenKind::LBrace) {
                self.parse_fields()?
            } else {
                vec![]
            };
            variants.push(Variant { name: vname, fields, span: vlo.merge(&self.prev_span()) });
            if !self.eat(&TokenKind::Comma) { break; }
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(EnumDef { name, generics, variants, derives, vis, span: lo.merge(&self.prev_span()) })
    }

    fn parse_params(&mut self) -> Result<Vec<Param>, Diagnostic> {
        self.expect(&TokenKind::LParen, "'('")?;
        let mut params = Vec::new();
        while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
            let lo = self.span();
            let mode = if self.eat(&TokenKind::Mut) { BorrowMode::Mut }
                else if self.eat(&TokenKind::Move) { BorrowMode::Move }
                else { BorrowMode::Read };
            let name = self.ident()?;
            self.expect(&TokenKind::Colon, "':'")?;
            let ty = self.parse_type()?;
            // Default parameter values (upstream v0.0.29): `poll: Duration = std.time.millis(1)`.
            let default = if self.eat(&TokenKind::Eq) { Some(self.parse_expr(0)?) } else { None };
            params.push(Param { name, ty, mode, default, span: lo.merge(&self.prev_span()) });
            if !self.eat(&TokenKind::Comma) { break; }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Ok(params)
    }

    fn parse_service_list(&mut self) -> Result<Vec<String>, Diagnostic> {
        if !self.at(&TokenKind::LBrace) {
            let (parts, _) = self.path()?;
            return Ok(vec![parts.join(".")]);
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut services = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let (p, _) = self.path()?;
            services.push(p.join("."));
            if !self.eat(&TokenKind::Comma) { break; }
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(services)
    }

    fn parse_fn(&mut self, lo: Span) -> Result<FnDef, Diagnostic> {
        self.expect(&TokenKind::Fn, "'fn'")?;
        let (name_parts, _) = self.path()?;
        let name = name_parts.join(".");
        let generics = self.parse_generics()?;
        let params = self.parse_params()?;
        let ret = if self.eat(&TokenKind::ThinArrow) { self.parse_type()? } else { Type::unit() };
        let mut needs = Vec::new();
        if self.eat(&TokenKind::Needs) { needs = self.parse_service_list()?; }
        let mut fails = Vec::new();
        if self.eat(&TokenKind::Fails) { fails = self.parse_service_list()?; }
        let requires = if self.eat(&TokenKind::Requires) { Some(self.parse_expr(0)?) } else { None };
        let ensures = if self.eat(&TokenKind::Ensures) {
            self.expect(&TokenKind::LBrace, "'{'")?;
            let r = self.ident()?;
            self.expect(&TokenKind::FatArrow, "'=>'")?;
            let e = self.parse_expr(0)?;
            self.expect(&TokenKind::RBrace, "'}'")?;
            Some((r, e))
        } else { None };
        let body = self.parse_block()?;
        Ok(FnDef { name, generics, params, ret, needs, fails, requires, ensures, body, span: lo.merge(&self.prev_span()) })
    }

    fn parse_test(&mut self, lo: Span) -> Result<TestDef, Diagnostic> {
        self.expect(&TokenKind::Test, "'test'")?;
        let name = match self.bump().kind {
            TokenKind::Str(parts) => parts.into_iter().map(|p| match p {
                StrPart::Text(t) => t,
                StrPart::Expr { src, .. } => src,
            }).collect::<String>(),
            other => return Err(Diagnostic::error("E0201", format!("expected test name string, found {:?}", other), self.prev_span())),
        };
        let params = if self.at(&TokenKind::LParen) { self.parse_params()? } else { vec![] };
        let body = self.parse_block()?;
        Ok(TestDef { name, params, body, span: lo.merge(&self.prev_span()) })
    }

    fn parse_type_alias(&mut self, lo: Span) -> Result<TypeAlias, Diagnostic> {
        self.expect(&TokenKind::Type, "'type'")?;
        let name = self.ident()?;
        self.expect(&TokenKind::Eq, "'='")?;
        let ty = self.parse_type()?;
        let constraint = if self.eat(&TokenKind::Where) {
            self.expect(&TokenKind::Ident("self".into()), "'self'")?;
            self.parse_expr(0).ok()
        } else { None };
        Ok(TypeAlias { name, ty, constraint, span: lo.merge(&self.prev_span()) })
    }

    fn parse_type(&mut self) -> Result<Type, Diagnostic> {
        let lo = self.span();
        if self.eat(&TokenKind::View) {
            return Ok(Type::View(Box::new(self.parse_type()?)));
        }
        if self.eat(&TokenKind::LBracket) {
            let inner = self.parse_type()?;
            if self.eat(&TokenKind::Semi) {
                let n = match self.bump().kind {
                    TokenKind::Int(s) => s.parse::<usize>().unwrap_or(0),
                    _ => return Err(Diagnostic::error("E0201", "expected array length", self.prev_span())),
                };
                self.expect(&TokenKind::RBracket, "']'")?;
                return Ok(Type::Array(Box::new(inner), n));
            }
            self.expect(&TokenKind::RBracket, "']'")?;
            return Ok(Type::Slice(Box::new(inner)));
        }
        if self.eat(&TokenKind::LParen) {
            let mut args = Vec::new();
            while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                args.push(self.parse_type()?);
                if !self.eat(&TokenKind::Comma) { break; }
            }
            self.expect(&TokenKind::RParen, "')'")?;
            if self.eat(&TokenKind::ThinArrow) {
                return Ok(Type::Fn(args, Box::new(self.parse_type()?)));
            }
            return Ok(Type::Tuple(args));
        }
        if matches!(self.kind(), TokenKind::Ident(_)) {
            let (parts, _) = self.path()?;
            let name = parts.join(".");
            let generics = self.parse_type_args()?;
            let t = if generics.is_empty() { Type::Named(name) } else { Type::Generic(name, generics) };
            if self.eat(&TokenKind::ThinArrow) {
                return Ok(Type::Fn(vec![t], Box::new(self.parse_type()?)));
            }
            return Ok(t);
        }
        if self.eat(&TokenKind::Star) {
            // raw pointer type (FFI only; treated as opaque)
            return Ok(Type::Named("*".into()));
        }
        Err(Diagnostic::error("E0201", format!("expected type, found {:?}", self.kind()), lo))
    }

    /// Parse `<T, U>` after a type or callable path, if present.
    fn parse_type_args(&mut self) -> Result<Vec<Type>, Diagnostic> {
        if !self.at(&TokenKind::Lt) { return Ok(vec![]); }
        // Lookahead: skip to matching '>' and ensure next token is '(' or '{' or end of path
        let mut depth = 0usize;
        let mut i = self.pos;
        while i < self.tokens.len() {
            match self.tokens[i].kind {
                TokenKind::Lt => depth += 1,
                TokenKind::Gt => {
                    depth -= 1;
                    if depth == 0 {
                        let next = &self.tokens.get(i + 1).map(|t| &t.kind);
                        let call_like = matches!(next, Some(TokenKind::LParen | TokenKind::LBrace))
                            || next.map_or(false, |k| matches!(k, TokenKind::Comma | TokenKind::RBrace
                                | TokenKind::RParen | TokenKind::Eq | TokenKind::Gt | TokenKind::ThinArrow
                                | TokenKind::Colon | TokenKind::RBracket | TokenKind::Semi | TokenKind::Eof));
                        if !call_like { return Ok(vec![]); }
                        break;
                    }
                }
                TokenKind::Eof => return Ok(vec![]),
                _ => {}
            }
            i += 1;
        }
        if depth != 0 { return Ok(vec![]); }
        self.bump(); // <
        let mut args = Vec::new();
        while !self.at(&TokenKind::Gt) && !self.at(&TokenKind::Eof) {
            args.push(self.parse_type()?);
            if !self.eat(&TokenKind::Comma) { break; }
        }
        self.expect(&TokenKind::Gt, "'>'")?;
        Ok(args)
    }

    fn parse_block(&mut self) -> Result<Block, Diagnostic> {
        let lo = self.span();
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut stmts = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let slo = self.span();
            let stmt = match self.kind() {
                TokenKind::Let => {
                    self.bump();
                    let _mut = self.eat(&TokenKind::Mut);
                    let name = self.ident()?;
                    let ty = if self.eat(&TokenKind::Colon) { Some(self.parse_type()?) } else { None };
                    self.expect(&TokenKind::Eq, "'='")?;
                    let value = self.parse_expr(0)?;
                    Stmt::Let { name, ty, value, span: slo.merge(&self.prev_span()) }
                }
                TokenKind::Return => {
                    self.bump();
                    let value = if self.is_expr_start() { Some(self.parse_expr(0)?) } else { None };
                    Stmt::Return(value, slo.merge(&self.prev_span()))
                }
                TokenKind::Break => {
                    self.bump();
                    let value = if self.is_expr_start() && self.line() == self.prev_line() { Some(self.parse_expr(0)?) } else { None };
                    Stmt::Break(value, slo.merge(&self.prev_span()))
                }
                TokenKind::Continue => {
                    self.bump();
                    let mut args = Vec::new();
                    if self.at(&TokenKind::LParen) && self.line() == self.prev_line() {
                        self.bump();
                        while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                            args.push(self.parse_expr(0)?);
                            if !self.eat(&TokenKind::Comma) { break; }
                        }
                        self.expect(&TokenKind::RParen, "')'")?;
                    }
                    Stmt::Continue(args, slo.merge(&self.prev_span()))
                }
                TokenKind::Defer => {
                    self.bump();
                    Stmt::Defer(self.parse_expr(0)?, slo.merge(&self.prev_span()))
                }
                _ => {
                    let e = self.parse_expr(0)?;
                    let op = match self.kind() {
                        TokenKind::Eq => Some(AssignOp::Set),
                        TokenKind::PlusEq => Some(AssignOp::Add),
                        TokenKind::MinusEq => Some(AssignOp::Sub),
                        TokenKind::StarEq => Some(AssignOp::Mul),
                        TokenKind::SlashEq => Some(AssignOp::Div),
                        _ => None,
                    };
                    if let Some(op) = op {
                        self.bump();
                        let value = self.parse_expr(0)?;
                        Stmt::Assign { target: e, op, value, span: slo.merge(&self.prev_span()) }
                    } else {
                        Stmt::Expr(e)
                    }
                }
            };
            stmts.push(stmt);
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        let hi = self.prev_span();
        let tail = if matches!(stmts.last(), Some(Stmt::Expr(_))) {
            match stmts.pop().unwrap() { Stmt::Expr(e) => Some(Box::new(e)), _ => None }
        } else { None };
        Ok(Block { stmts, tail, span: lo.merge(&hi) })
    }

    fn is_expr_start(&self) -> bool {
        !matches!(self.kind(),
            TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket
            | TokenKind::Comma | TokenKind::Colon | TokenKind::Semi
            | TokenKind::Eof | TokenKind::Else | TokenKind::FatArrow)
    }

    /// Precedence-climbing expression parser.
    fn parse_expr(&mut self, min_prec: u8) -> Result<Expr, Diagnostic> {
        let mut lhs = self.parse_prefix()?;
        loop {
            // Postfix `?` / `catch` have their own handling
            if self.at(&TokenKind::Question) && self.line() == self.prev_line() {
                let lo = self.span();
                self.bump();
                lhs = Expr::Propagate { expr: Box::new(lhs), span: lo.merge(&self.prev_span()) };
                continue;
            }
            if self.at(&TokenKind::Catch) {
                let lo = self.span();
                self.bump();
                let arms = self.parse_catch_arms()?;
                lhs = Expr::Catch { expr: Box::new(lhs), arms, span: lo.merge(&self.prev_span()) };
                continue;
            }
            if self.line() != self.prev_line() { break; }
            let prec = match self.kind() {
                TokenKind::QuestionQuestion => 2,
                TokenKind::DotDot | TokenKind::DotDotEq => 3,
                TokenKind::OrOr => 4,
                TokenKind::AndAnd => 5,
                TokenKind::EqEq | TokenKind::Ne | TokenKind::Lt | TokenKind::Le | TokenKind::Gt | TokenKind::Ge => 6,
                TokenKind::Is => 7,
                TokenKind::Plus | TokenKind::Minus => 8,
                TokenKind::Star | TokenKind::Slash | TokenKind::Percent => 9,
                _ => break,
            };
            if prec < min_prec { break; }
            let lo = self.span();
            let op_tok = self.bump();
            if op_tok.kind == TokenKind::Is {
                let pat = self.parse_pat()?;
                lhs = Expr::Is { expr: Box::new(lhs), pat, span: lo.merge(&self.prev_span()) };
                continue;
            }
            let rhs = self.parse_expr(prec + 1)?;
            let span = lo.merge(&self.prev_span());
            lhs = match op_tok.kind {
                TokenKind::QuestionQuestion => Expr::Default { expr: Box::new(lhs), fallback: Box::new(rhs), span },
                TokenKind::DotDot => Expr::Range { start: Box::new(lhs), end: Box::new(rhs), inclusive: false, span },
                TokenKind::DotDotEq => Expr::Range { start: Box::new(lhs), end: Box::new(rhs), inclusive: true, span },
                TokenKind::OrOr => Expr::Binary { op: BinOp::Or, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::AndAnd => Expr::Binary { op: BinOp::And, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::EqEq => Expr::Binary { op: BinOp::Eq, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::Ne => Expr::Binary { op: BinOp::Ne, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::Lt => Expr::Binary { op: BinOp::Lt, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::Le => Expr::Binary { op: BinOp::Le, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::Gt => Expr::Binary { op: BinOp::Gt, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::Ge => Expr::Binary { op: BinOp::Ge, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::Plus => Expr::Binary { op: BinOp::Add, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::Minus => Expr::Binary { op: BinOp::Sub, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::Star => Expr::Binary { op: BinOp::Mul, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::Slash => Expr::Binary { op: BinOp::Div, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                TokenKind::Percent => Expr::Binary { op: BinOp::Mod, lhs: Box::new(lhs), rhs: Box::new(rhs), span },
                _ => unreachable!(),
            };
        }
        Ok(lhs)
    }

    fn parse_prefix(&mut self) -> Result<Expr, Diagnostic> {
        let lo = self.span();
        match self.kind().clone() {
            TokenKind::Minus => {
                self.bump();
                let e = self.parse_expr(10)?;
                Ok(Expr::Unary { op: UnOp::Neg, expr: Box::new(e), span: lo.merge(&self.prev_span()) })
            }
            TokenKind::Bang => {
                self.bump();
                let e = self.parse_expr(10)?;
                Ok(Expr::Unary { op: UnOp::Not, expr: Box::new(e), span: lo.merge(&self.prev_span()) })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, Diagnostic> {
        let mut e = self.parse_primary()?;
        loop {
            let lo = self.span();
            match self.kind() {
                TokenKind::Dot => {
                    // `.Variant` as a primary-like enum constructor only when at start;
                    // here we are after an expression so `.name` is field/method access.
                    self.bump();
                    let name = self.ident()?;
                    let generics = self.parse_type_args()?;
                    if self.at(&TokenKind::LParen) && self.line() == self.prev_line() {
                        let args = self.parse_args()?;
                        e = Expr::Method { receiver: Box::new(e), name, generics, args, span: lo.merge(&self.prev_span()) };
                    } else if self.at(&TokenKind::LBrace) && self.line() == self.prev_line() {
                        if let Some((params, cret, body)) = self.try_parse_closure()? {
                            let closure = Expr::Closure { params, ret: cret, body: Box::new(body), span: lo.merge(&self.prev_span()) };
                            e = Expr::Method {
                                receiver: Box::new(e), name, generics,
                                args: vec![Arg { value: closure, label: None }],
                                span: lo.merge(&self.prev_span()),
                            };
                        } else {
                            e = Expr::Field { base: Box::new(e), name, span: lo.merge(&self.prev_span()) };
                        }
                    } else {
                        e = Expr::Field { base: Box::new(e), name, span: lo.merge(&self.prev_span()) };
                    }
                }
                TokenKind::LParen => {
                    let generics = vec![];
                    let args = self.parse_args()?;
                    e = Expr::Call { callee: Box::new(e), generics, args, span: lo.merge(&self.prev_span()) };
                }
                TokenKind::LBracket => {
                    self.bump();
                    let idx = self.parse_expr(0)?;
                    self.expect(&TokenKind::RBracket, "']'")?;
                    e = Expr::Index { base: Box::new(e), index: Box::new(idx), span: lo.merge(&self.prev_span()) };
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn parse_args(&mut self) -> Result<Vec<Arg>, Diagnostic> {
        self.expect(&TokenKind::LParen, "'('")?;
        let mut args = Vec::new();
        while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
            let label = if matches!(self.kind(), TokenKind::Ident(_)) && self.peek_n(1).kind == TokenKind::Colon {
                let n = self.ident()?;
                self.bump(); // :
                Some(n)
            } else { None };
            let value = self.parse_expr(0)?;
            args.push(Arg { value, label });
            if !self.eat(&TokenKind::Comma) { break; }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Ok(args)
    }

    fn parse_primary(&mut self) -> Result<Expr, Diagnostic> {
        let lo = self.span();
        match self.kind().clone() {
            TokenKind::Int(s) => {
                self.bump();
                let value = parse_int(&s).unwrap_or(0);
                Ok(Expr::Int { value, raw: s, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::Float(s) => {
                self.bump();
                let value = s.parse::<f64>().unwrap_or(0.0);
                Ok(Expr::Float { value, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::True => { self.bump(); Ok(Expr::Bool(true, lo)) }
            TokenKind::False => { self.bump(); Ok(Expr::Bool(false, lo)) }
            TokenKind::Str(parts) => {
                self.bump();
                let mut segs = Vec::new();
                for part in parts {
                    match part {
                        StrPart::Text(t) => segs.push(StrSeg::Text(t)),
                        StrPart::Expr { src, lo: elo, .. } => {
                            let toks = match lex(&self.file, &src) {
                                Ok(ts) => ts.into_iter().map(|mut t| {
                                    t.span.lo += elo;
                                    t.span.hi += elo;
                                    t
                                }).collect(),
                                Err(ds) => {
                                    if let Some(d) = ds.0.into_iter().next() { self.errors.push(d); }
                                    continue;
                                }
                            };
                            let mut sub = Parser {
                                file: self.file.clone(),
                                tokens: toks,
                                pos: 0,
                                errors: Diagnostics::new(),
                                no_struct: 0,
                            };
                            match sub.parse_expr(0) {
                                Ok(e) => {
                                    if !sub.at(&TokenKind::Eof) {
                                        let sp = sub.span();
                                        self.errors.extend(sub.errors);
                                        self.err("E0201", "unexpected token in string interpolation", sp);
                                    } else {
                                        segs.push(StrSeg::Expr(Box::new(e)));
                                    }
                                }
                                Err(d) => self.errors.push(d),
                            }
                        }
                    }
                }
                Ok(Expr::Str { segs, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::Dot => {
                // Enum constructor `.Some(x)`, `.Rect { w: 2, h: 3 }`, `.None`
                self.bump();
                let variant = self.ident()?;
                let generics = self.parse_type_args()?;
                let (fields, positional) = if self.at(&TokenKind::LBrace) {
                    (self.parse_expr_fields()?.0, vec![])
                } else if self.at(&TokenKind::LParen) && self.line() == self.prev_line() {
                    let args = self.parse_args()?;
                    (vec![], args.into_iter().map(|a| a.value).collect())
                } else { (vec![], vec![]) };
                Ok(Expr::EnumCtor { path: vec![], variant, generics, fields, positional, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::If => {
                self.bump();
                self.no_struct += 1;
                let c = self.parse_expr(0);
                self.no_struct -= 1;
                let cond = c?;
                let then = self.parse_block()?;
                let else_ = if self.eat(&TokenKind::Else) {
                    if self.at(&TokenKind::If) || self.at(&TokenKind::LBrace) {
                        Some(Box::new(self.parse_primary()?))
                    } else { None }
                } else { None };
                Ok(Expr::If { cond: Box::new(cond), then, else_, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::Match => {
                self.bump();
                self.no_struct += 1;
                let scr = self.parse_expr(0);
                self.no_struct -= 1;
                let scrutinee = scr?;
                self.expect(&TokenKind::LBrace, "'{'")?;
                let mut arms = Vec::new();
                while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                    let alo = self.span();
                    let pat = self.parse_pat()?;
                    let guard = if self.eat(&TokenKind::If) { Some(self.parse_expr(0)?) } else { None };
                    self.expect(&TokenKind::FatArrow, "'=>'")?;
                    let body = self.parse_expr(0)?;
                    arms.push(MatchArm { pat, guard, body, span: alo.merge(&self.prev_span()) });
                    if !self.eat(&TokenKind::Comma) { break; }
                }
                self.expect(&TokenKind::RBrace, "'}'")?;
                Ok(Expr::Match { scrutinee: Box::new(scrutinee), arms, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::Loop => {
                self.bump();
                let mut state = Vec::new();
                if self.at(&TokenKind::LParen) {
                    self.bump();
                    while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                        let slo = self.span();
                        let name = self.ident()?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        let _ty = self.parse_type()?;
                        self.expect(&TokenKind::Eq, "'='")?;
                        let init = self.parse_expr(0)?;
                        state.push(LoopState { name, init, span: slo.merge(&self.prev_span()) });
                        if !self.eat(&TokenKind::Comma) { break; }
                    }
                    self.expect(&TokenKind::RParen, "')'")?;
                }
                let body = self.parse_block()?;
                Ok(Expr::Loop { state, body, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::For => {
                self.bump();
                let mode = if self.eat(&TokenKind::Mut) { BorrowMode::Mut }
                    else if self.eat(&TokenKind::Move) { BorrowMode::Move }
                    else { BorrowMode::Read };
                let binding = self.ident()?;
                self.expect(&TokenKind::In, "'in'")?;
                self.no_struct += 1;
                let it = self.parse_expr(0);
                self.no_struct -= 1;
                let iterable = it?;
                let body = self.parse_block()?;
                let else_ = if self.eat(&TokenKind::Else) { Some(Box::new(self.parse_primary()?)) } else { None };
                Ok(Expr::For { binding, mode, iterable: Box::new(iterable), body, else_, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::Provide => {
                self.bump();
                let services = self.parse_service_list()?;
                let body = self.parse_block()?;
                Ok(Expr::Provide { services, body, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::Fail => {
                self.bump();
                let path = if self.eat(&TokenKind::Dot) {
                    vec![self.ident()?]
                } else {
                    self.path()?.0
                };
                let (fields, positional) = if self.at(&TokenKind::LBrace) {
                    (self.parse_expr_fields()?.0, vec![])
                } else if self.at(&TokenKind::LParen) && self.line() == self.prev_line() {
                    (vec![], self.parse_args()?.into_iter().map(|a| a.value).collect())
                } else { (vec![], vec![]) };
                Ok(Expr::Fail { path, fields, positional, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::Assert => {
                self.bump();
                let expr = self.parse_expr(0)?;
                Ok(Expr::Assert { expr: Box::new(expr), span: lo.merge(&self.prev_span()) })
            }
            TokenKind::LBracket => {
                self.bump();
                let mut items = Vec::new();
                while !self.at(&TokenKind::RBracket) && !self.at(&TokenKind::Eof) {
                    items.push(self.parse_expr(0)?);
                    if !self.eat(&TokenKind::Comma) { break; }
                }
                self.expect(&TokenKind::RBracket, "']'")?;
                Ok(Expr::Array(items, lo.merge(&self.prev_span())))
            }
            TokenKind::LParen => {
                self.bump();
                if self.eat(&TokenKind::RParen) { return Ok(Expr::Unit(lo.merge(&self.prev_span()))); }
                let first = self.parse_expr(0)?;
                if self.eat(&TokenKind::Comma) {
                    let mut items = vec![first];
                    while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                        items.push(self.parse_expr(0)?);
                        if !self.eat(&TokenKind::Comma) { break; }
                    }
                    self.expect(&TokenKind::RParen, "')'")?;
                    Ok(Expr::Tuple(items, lo.merge(&self.prev_span())))
                } else {
                    self.expect(&TokenKind::RParen, "')'")?;
                    Ok(first)
                }
            }
            TokenKind::LBrace => {
                if let Some((params, ret, body)) = self.try_parse_closure()? {
                    Ok(Expr::Closure { params, ret, body: Box::new(body), span: lo.merge(&self.prev_span()) })
                } else {
                    let b = self.parse_block()?;
                    let hi = self.prev_span();
                    Ok(Expr::Block(b, lo.merge(&hi)))
                }
            }
            TokenKind::Ident(_) => {
                let (parts, path_span) = self.path()?;
                // Named enum constructor: `Shape.Pt(3, 4)` or `Option.Some(x)`
                // Struct literal: `Point { x: 1, y: 2 }`
                let generics = self.parse_type_args()?;
                if self.at(&TokenKind::LBrace) && self.no_struct == 0 {
                    // `xs.filter { x => ... }` — trailing-closure method call, not a
                    // struct literal (struct literals always have 1-part paths).
                    if parts.len() >= 2 {
                        if let Some((params, cret, body)) = self.try_parse_closure()? {
                            let recv_span = path_span.clone();
                            let recv = Expr::Path(parts[..parts.len() - 1].to_vec(), recv_span);
                            let closure = Expr::Closure { params, ret: cret, body: Box::new(body), span: lo.merge(&self.prev_span()) };
                            return Ok(Expr::Method {
                                receiver: Box::new(recv),
                                name: parts.last().unwrap().clone(),
                                generics,
                                args: vec![Arg { value: closure, label: None }],
                                span: lo.merge(&self.prev_span()),
                            });
                        }
                    }
                    let (fields, spread) = self.parse_expr_fields()?;
                    return Ok(Expr::StructLit { path: parts, generics, fields, spread, span: lo.merge(&self.prev_span()) });
                }
                let mut e = Expr::Path(parts, path_span);
                if self.at(&TokenKind::LParen) && self.line() == self.prev_line() {
                    let args = self.parse_args()?;
                    e = Expr::Call { callee: Box::new(e), generics, args, span: lo.merge(&self.prev_span()) };
                }
                Ok(e)
            }
            _ => Err(Diagnostic::error("E0201", format!("unexpected token {:?} in expression", self.kind()), lo)),
        }
    }

    fn parse_expr_fields(&mut self) -> Result<(Vec<(String, Expr)>, Option<Box<Expr>>), Diagnostic> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut fields = Vec::new();
        let mut spread = None;
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            if self.at(&TokenKind::DotDot) {
                self.bump();
                spread = Some(Box::new(self.parse_expr(0)?));
                break;
            }
            let name = self.ident()?;
            let value = if self.eat(&TokenKind::Colon) {
                self.parse_expr(0)?
            } else {
                Expr::Path(vec![name.clone()], self.prev_span())
            };
            fields.push((name, value));
            if self.eat(&TokenKind::DotDot) {
                spread = Some(Box::new(self.parse_expr(0)?));
                if !self.eat(&TokenKind::Comma) { break; }
                continue;
            }
            if !self.eat(&TokenKind::Comma) { break; }
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok((fields, spread))
    }

    /// Detect `{ params -> Ret => body }` or `{ params => body }` at current `{`.
    fn try_parse_closure(&mut self) -> Result<Option<(Vec<Param>, Option<Type>, Expr)>, Diagnostic> {
        let save = self.pos;
        let mut depth = 0usize;
        let mut arrow = None;
        let mut i = self.pos;
        while i < self.tokens.len() {
            match self.tokens[i].kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => {
                    depth -= 1;
                    if depth == 0 { break; }
                }
                TokenKind::FatArrow if depth == 1 => { arrow = Some(i); break; }
                _ => {}
            }
            i += 1;
        }
        let Some(arrow_pos) = arrow else { return Ok(None); };
        self.bump(); // {
        let mut params = Vec::new();
        let mut ret = None;
        if !self.at(&TokenKind::FatArrow) {
            if self.at(&TokenKind::LParen) {
                // Closure params: `(a, b)` untyped (types inferred) or `(a: T, b: U)` typed.
                self.bump();
                while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                    let lo = self.span();
                    let mode = if self.eat(&TokenKind::Mut) { BorrowMode::Mut }
                        else if self.eat(&TokenKind::Move) { BorrowMode::Move }
                        else { BorrowMode::Read };
                    let name = self.ident()?;
                    let ty = if self.eat(&TokenKind::Colon) { self.parse_type()? } else { Type::Infer };
                    params.push(Param { name, ty, mode, default: None, span: lo.merge(&self.prev_span()) });
                    if !self.eat(&TokenKind::Comma) { break; }
                }
                self.expect(&TokenKind::RParen, "')'")?;
            } else {
                let lo = self.span();
                let mode = if self.eat(&TokenKind::Mut) { BorrowMode::Mut }
                    else if self.eat(&TokenKind::Move) { BorrowMode::Move }
                    else { BorrowMode::Read };
                let name = self.ident()?;
                params.push(Param { name, ty: Type::Infer, mode, default: None, span: lo.merge(&self.prev_span()) });
            }
            if self.eat(&TokenKind::ThinArrow) {
                ret = Some(self.parse_type()?);
            }
        }
        self.expect(&TokenKind::FatArrow, "'=>'")?;
        let body = self.parse_expr(0)?;
        self.expect(&TokenKind::RBrace, "'}'")?;
        if self.pos <= arrow_pos {
            self.pos = save;
            return Ok(None);
        }
        Ok(Some((params, ret, body)))
    }

    fn parse_pat(&mut self) -> Result<Pat, Diagnostic> {
        let lo = self.span();
        let first = self.parse_pat_atom()?;
        if self.eat(&TokenKind::Pipe) {
            let mut pats = vec![first];
            pats.push(self.parse_pat_atom()?);
            while self.eat(&TokenKind::Pipe) { pats.push(self.parse_pat_atom()?); }
            return Ok(Pat::Or(pats, lo.merge(&self.prev_span())));
        }
        Ok(first)
    }

    fn parse_pat_atom(&mut self) -> Result<Pat, Diagnostic> {
        let lo = self.span();
        match self.kind().clone() {
            TokenKind::Ident(s) if s == "_" => {
                self.bump();
                Ok(Pat::Wildcard(lo))
            }
            TokenKind::Int(s) => {
                self.bump();
                Ok(Pat::Int(parse_int(&s).unwrap_or(0), lo))
            }
            TokenKind::True => { self.bump(); Ok(Pat::Bool(true, lo)) }
            TokenKind::False => { self.bump(); Ok(Pat::Bool(false, lo)) }
            TokenKind::Str(parts) => {
                self.bump();
                let s = parts.into_iter().map(|p| match p {
                    StrPart::Text(t) => t,
                    StrPart::Expr { src, .. } => src,
                }).collect::<String>();
                Ok(Pat::Str(s, lo))
            }
            TokenKind::Dot => {
                self.bump();
                let variant = self.ident()?;
                let (fields, positional) = self.parse_pat_fields()?;
                Ok(Pat::Variant { path: vec![], variant, fields, positional, span: lo.merge(&self.prev_span()) })
            }
            TokenKind::LParen => {
                self.bump();
                let mut pats = Vec::new();
                while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                    pats.push(self.parse_pat()?);
                    if !self.eat(&TokenKind::Comma) { break; }
                }
                self.expect(&TokenKind::RParen, "')'")?;
                Ok(Pat::Tuple(pats, lo.merge(&self.prev_span())))
            }
            TokenKind::Ident(_) => {
                let (parts, _) = self.path()?;
                if parts.len() >= 2 {
                    let variant = parts.last().unwrap().clone();
                    let path = parts[..parts.len() - 1].to_vec();
                    let (fields, positional) = self.parse_pat_fields()?;
                    Ok(Pat::Variant { path, variant, fields, positional, span: lo.merge(&self.prev_span()) })
                } else {
                    let name = parts[0].clone();
                    if self.at(&TokenKind::LBrace) {
                        let (fields, _) = self.parse_pat_fields()?;
                        Ok(Pat::Struct { name, fields, span: lo.merge(&self.prev_span()) })
                    } else {
                        Ok(Pat::Bind(name, lo))
                    }
                }
            }
            _ => Err(Diagnostic::error("E0201", format!("expected pattern, found {:?}", self.kind()), lo)),
        }
    }

    fn parse_pat_fields(&mut self) -> Result<(Vec<(String, Pat)>, Vec<Pat>), Diagnostic> {
        if self.at(&TokenKind::LParen) {
            self.bump();
            let mut pats = Vec::new();
            while !self.at(&TokenKind::RParen) && !self.at(&TokenKind::Eof) {
                pats.push(self.parse_pat()?);
                if !self.eat(&TokenKind::Comma) { break; }
            }
            self.expect(&TokenKind::RParen, "')'")?;
            return Ok((vec![], pats));
        }
        if self.at(&TokenKind::LBrace) {
            self.bump();
            let mut fields = Vec::new();
            while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                if self.eat(&TokenKind::DotDot) { break; }
                let name = self.ident()?;
                let pat = if self.eat(&TokenKind::Colon) {
                    self.parse_pat()?
                } else if matches!(self.kind(), TokenKind::Ident(s) if s == "_") {
                    self.bump();
                    Pat::Wildcard(self.prev_span())
                } else {
                    Pat::Bind(name.clone(), self.prev_span())
                };
                fields.push((name, pat));
                if !self.eat(&TokenKind::Comma) { break; }
            }
            self.expect(&TokenKind::RBrace, "'}'")?;
            return Ok((fields, vec![]));
        }
        Ok((vec![], vec![]))
    }

    fn parse_catch_arms(&mut self) -> Result<Vec<CatchArm>, Diagnostic> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut arms = Vec::new();
        while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
            let alo = self.span();
            let variant = if matches!(self.kind(), TokenKind::Ident(s) if s == "_") {
                self.bump();
                vec!["_".into()]
            } else {
                let (p, _) = self.path()?;
                if self.at(&TokenKind::Dot) {
                    self.bump();
                    let mut p = p;
                    p.push(self.ident()?);
                    p
                } else { p }
            };
            let mut fields = Vec::new();
            if self.at(&TokenKind::LBrace) {
                self.bump();
                while !self.at(&TokenKind::RBrace) && !self.at(&TokenKind::Eof) {
                    if self.eat(&TokenKind::DotDot) { break; }
                    let name = self.ident()?;
                    if self.eat(&TokenKind::Colon) {
                        if matches!(self.kind(), TokenKind::Ident(s) if s == "_") { self.bump(); }
                        else { let _ = self.ident(); }
                    }
                    fields.push(name);
                    if !self.eat(&TokenKind::Comma) { break; }
                }
                self.expect(&TokenKind::RBrace, "'}'")?;
            }
            let guard = if self.eat(&TokenKind::If) { Some(self.parse_expr(0)?) } else { None };
            self.expect(&TokenKind::FatArrow, "'=>'")?;
            let body = self.parse_expr(0)?;
            arms.push(CatchArm { variant, fields, guard, body, span: alo.merge(&self.prev_span()) });
            if !self.eat(&TokenKind::Comma) { break; }
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(arms)
    }
}

fn span_of(s: Span) -> Span { s }

fn parse_int(s: &str) -> Option<u64> {
    let digits = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    // Check signed suffix: `-` handled by unary minus; strip u/i/f suffixes.
    let base = if let Some(rest) = digits.strip_prefix("0x") { u64::from_str_radix(rest, 16).ok() }
        else if let Some(rest) = digits.strip_prefix("0b") { u64::from_str_radix(rest, 2).ok() }
        else { digits.parse::<u64>().ok() };
    base
}
