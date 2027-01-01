//! Abstract syntax tree for Blood.

use crate::diagnostics::Span;
use crate::lexer::StrPart;

#[derive(Clone, Debug)]
pub struct Program {
    pub namespace: String,
    pub items: Vec<Item>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Visibility {
    Pub,
    Priv,
    Default,
}

#[derive(Clone, Debug)]
pub enum Item {
    Struct(StructDef),
    Enum(EnumDef),
    Fn(FnDef),
    Test(TestDef),
    TypeAlias(TypeAlias),
    Failure(FailureDef),
}

/// A declared failure type: `fail TooBig` or `fail Missing { key: str }`.
#[derive(Debug, Clone)]
pub struct FailureDef {
    pub name: String,
    pub fields: Vec<Field>,
    pub span: Span,
}

impl Item {
    pub fn span(&self) -> &Span {
        match self {
            Item::Struct(s) => &s.span,
            Item::Enum(e) => &e.span,
            Item::Failure(f) => &f.span,
            Item::Fn(f) => &f.span,
            Item::Test(t) => &t.span,
            Item::TypeAlias(a) => &a.span,
        }
    }
}

#[derive(Clone, Debug)]
pub struct StructDef {
    pub name: String,
    pub generics: Vec<String>,
    pub fields: Vec<Field>,
    pub derives: Vec<String>,
    pub vis: Visibility,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumDef {
    pub name: String,
    pub generics: Vec<String>,
    pub variants: Vec<Variant>,
    pub derives: Vec<String>,
    pub vis: Visibility,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<Field>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct FnDef {
    pub name: String, // "T.method" for methods, or bare name
    pub generics: Vec<String>,
    pub params: Vec<Param>,
    pub ret: Type,
    pub needs: Vec<String>,
    pub fails: Vec<String>,
    pub requires: Option<Expr>,
    pub ensures: Option<(String, Expr)>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TestDef {
    pub name: String,
    pub params: Vec<Param>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TypeAlias {
    pub name: String,
    pub ty: Type,
    pub constraint: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorrowMode {
    Read,
    Mut,
    Move,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub mode: BorrowMode,
    /// Default value for trailing parameters: `fn f(x: u64 = 3)`.
    /// Matches upstream v0.0.29 ("options: X = X {}" style defaults).
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Named(String),
    Generic(String, Vec<Type>),
    Slice(Box<Type>),
    Array(Box<Type>, usize),
    Tuple(Vec<Type>),
    Fn(Vec<Type>, Box<Type>),
    View(Box<Type>),
    Infer,
}

impl Type {
    pub fn unit() -> Type { Type::Tuple(vec![]) }
    pub fn display(&self) -> String {
        match self {
            Type::Named(n) => n.clone(),
            Type::Generic(n, args) => format!("{}<{}>", n, args.iter().map(Type::display).collect::<Vec<_>>().join(", ")),
            Type::Slice(t) => format!("[{}]", t.display()),
            Type::Array(t, n) => format!("[{}; {}]", t.display(), n),
            Type::Tuple(ts) if ts.is_empty() => "()".into(),
            Type::Tuple(ts) => format!("({})", ts.iter().map(Type::display).collect::<Vec<_>>().join(", ")),
            Type::Fn(args, ret) => format!("({}) -> {}", args.iter().map(Type::display).collect::<Vec<_>>().join(", "), ret.display()),
            Type::View(t) => format!("view {}", t.display()),
            Type::Infer => "_".into(),
        }
    }
    /// Base name, for named/generic types.
    pub fn base_name(&self) -> Option<&str> {
        match self {
            Type::Named(n) | Type::Generic(n, _) => Some(n),
            _ => None,
        }
    }
    pub fn contains(&self, name: &str) -> bool {
        match self {
            Type::Named(n) | Type::Generic(n, _) if n == name => true,
            Type::Generic(_, args) | Type::Tuple(args) => args.iter().any(|t| t.contains(name)),
            Type::Slice(t) | Type::Array(t, _) | Type::View(t) => t.contains(name),
            Type::Fn(args, ret) => args.iter().any(|t| t.contains(name)) || ret.contains(name),
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let { name: String, ty: Option<Type>, value: Expr, span: Span },
    Assign { target: Expr, op: AssignOp, value: Expr, span: Span },
    Expr(Expr),
    Return(Option<Expr>, Span),
    Break(Option<Expr>, Span),
    Continue(Vec<Expr>, Span),
    Defer(Expr, Span),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Clone, Debug)]
pub enum StrSeg {
    Text(String),
    Expr(Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub value: Expr,
    pub label: Option<String>,
}

#[derive(Clone, Debug, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Debug, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add, Sub, Mul, Div, Mod,
    Eq, Ne, Lt, Le, Gt, Ge,
    And, Or,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Int { value: u64, raw: String, span: Span },
    Float { value: f64, span: Span },
    Bool(bool, Span),
    Str { segs: Vec<StrSeg>, span: Span },
    Path(Vec<String>, Span),
    Call { callee: Box<Expr>, generics: Vec<Type>, args: Vec<Arg>, span: Span },
    Method { receiver: Box<Expr>, name: String, generics: Vec<Type>, args: Vec<Arg>, span: Span },
    Field { base: Box<Expr>, name: String, span: Span },
    Index { base: Box<Expr>, index: Box<Expr>, span: Span },
    StructLit {
        path: Vec<String>,
        generics: Vec<Type>,
        fields: Vec<(String, Expr)>,
        spread: Option<Box<Expr>>,
        span: Span,
    },
    EnumCtor {
        path: Vec<String>, // empty for `.Some`
        variant: String,
        generics: Vec<Type>,
        fields: Vec<(String, Expr)>,
        positional: Vec<Expr>,
        span: Span,
    },
    Unary { op: UnOp, expr: Box<Expr>, span: Span },
    Binary { op: BinOp, lhs: Box<Expr>, rhs: Box<Expr>, span: Span },
    Is { expr: Box<Expr>, pat: Pat, span: Span },
    Propagate { expr: Box<Expr>, span: Span },
    Default { expr: Box<Expr>, fallback: Box<Expr>, span: Span },
    Catch { expr: Box<Expr>, arms: Vec<CatchArm>, span: Span },
    If { cond: Box<Expr>, then: Block, else_: Option<Box<Expr>>, span: Span },
    Match { scrutinee: Box<Expr>, arms: Vec<MatchArm>, span: Span },
    Loop { state: Vec<LoopState>, body: Block, span: Span },
    For { binding: String, mode: BorrowMode, iterable: Box<Expr>, body: Block, else_: Option<Box<Expr>>, span: Span },
    Closure { params: Vec<Param>, ret: Option<Type>, body: Box<Expr>, span: Span },
    Provide { services: Vec<String>, body: Block, span: Span },
    Fail { path: Vec<String>, fields: Vec<(String, Expr)>, positional: Vec<Expr>, span: Span },
    Assert { expr: Box<Expr>, span: Span },
    Range { start: Box<Expr>, end: Box<Expr>, inclusive: bool, span: Span },
    Tuple(Vec<Expr>, Span),
    Array(Vec<Expr>, Span),
    Unit(Span),
    Block(Block, Span),
}

impl Expr {
    pub fn span(&self) -> &Span {
        match self {
            Expr::Int { span, .. } | Expr::Float { span, .. } | Expr::Bool(_, span)
            | Expr::Str { span, .. } | Expr::Path(_, span) | Expr::Call { span, .. }
            | Expr::Method { span, .. } | Expr::Field { span, .. } | Expr::Index { span, .. }
            | Expr::StructLit { span, .. } | Expr::EnumCtor { span, .. }
            | Expr::Unary { span, .. } | Expr::Binary { span, .. } | Expr::Is { span, .. }
            | Expr::Propagate { span, .. } | Expr::Default { span, .. } | Expr::Catch { span, .. }
            | Expr::If { span, .. } | Expr::Match { span, .. } | Expr::Loop { span, .. }
            | Expr::For { span, .. } | Expr::Closure { span, .. } | Expr::Provide { span, .. }
            | Expr::Fail { span, .. } | Expr::Assert { span, .. } | Expr::Range { span, .. }
            | Expr::Tuple(_, span) | Expr::Array(_, span) | Expr::Unit(span)
            | Expr::Block(_, span) => span,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CatchArm {
    pub variant: Vec<String>, // ["TooBig"] or ["std","sys","IoError","NotFound"] or ["_"]
    pub fields: Vec<String>,
    pub guard: Option<Expr>,
    pub body: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct LoopState {
    pub name: String,
    pub init: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Pat {
    Wildcard(Span),
    Bind(String, Span),
    Int(u64, Span),
    Bool(bool, Span),
    Str(String, Span),
    Variant {
        path: Vec<String>, // empty for `.Some`
        variant: String,
        fields: Vec<(String, Pat)>,
        positional: Vec<Pat>,
        span: Span,
    },
    Struct { name: String, fields: Vec<(String, Pat)>, span: Span },
    Or(Vec<Pat>, Span),
    Tuple(Vec<Pat>, Span),
}

impl Pat {
    pub fn span(&self) -> &Span {
        match self {
            Pat::Wildcard(s) | Pat::Bind(_, s) | Pat::Int(_, s) | Pat::Bool(_, s)
            | Pat::Str(_, s) | Pat::Variant { span: s, .. } | Pat::Struct { span: s, .. }
            | Pat::Or(_, s) | Pat::Tuple(_, s) => s,
        }
    }
    pub fn bindings(&self, out: &mut Vec<String>) {
        match self {
            Pat::Bind(n, _) => out.push(n.clone()),
            Pat::Variant { fields, positional, .. } => {
                for (_, p) in fields { p.bindings(out); }
                for p in positional { p.bindings(out); }
            }
            Pat::Struct { fields, .. } => {
                for (_, p) in fields { p.bindings(out); }
            }
            Pat::Or(pats, _) | Pat::Tuple(pats, _) => {
                for p in pats { p.bindings(out); }
            }
            _ => {}
        }
    }
}

/// Helper for string interpolation parts from the lexer.
pub fn str_part_to_expr(part: &StrPart) -> Option<String> {
    match part {
        StrPart::Expr { src, .. } => Some(src.clone()),
        StrPart::Text(_) => None,
    }
}
