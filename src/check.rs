//! Semantic analysis: name resolution, type checking, ownership checking,
//! capability (`needs`/`provide`) checking, failure (`fails`) checking and
//! pattern exhaustiveness.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::diagnostics::{Diagnostic, Diagnostics, Span};

#[derive(Clone, Debug)]
pub struct StructInfo {
    pub def: StructDef,
}

#[derive(Clone, Debug)]
pub struct EnumInfo {
    pub def: EnumDef,
}

#[derive(Clone, Debug)]
pub struct FnInfo {
    pub def: FnDef,
    /// Method receiver type, if the name is `T.method`.
    pub receiver: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CheckResult {
    pub namespace: String,
    pub failures: std::collections::HashSet<String>,
    pub structs: HashMap<String, StructInfo>,
    pub enums: HashMap<String, EnumInfo>,
    pub fns: HashMap<String, FnInfo>,
    pub aliases: HashMap<String, Type>,
    pub tests: Vec<TestDef>,
    pub diagnostics: Diagnostics,
}

impl CheckResult {
    pub fn is_copy(&self, ty: &Type) -> bool {
        match ty {
            Type::Named(n) | Type::Generic(n, _) => {
                if is_primitive(n) || n == "str" || n == "_" || n == "IntLit" || n == "FloatLit" {
                    return true;
                }
                if let Some(s) = self.structs.get(n) {
                    return s.def.derives.iter().any(|d| d == "Copy" || d == "std.Copy");
                }
                if let Some(e) = self.enums.get(n) {
                    return e.def.derives.iter().any(|d| d == "Copy" || d == "std.Copy");
                }
                if let Some(a) = self.aliases.get(n) {
                    return self.is_copy(a);
                }
                false
            }
            Type::Tuple(ts) => ts.iter().all(|t| self.is_copy(t)),
            Type::Array(t, _) | Type::Slice(t) | Type::View(t) => self.is_copy(t),
            Type::Fn(..) => true,
            Type::Infer => true,
        }
    }

    pub fn lookup_field_type(&self, ty: &Type, field: &str) -> Option<Type> {
        match ty {
            Type::Named(n) | Type::Generic(n, _) => {
                if let Some(s) = self.structs.get(n) {
                    return s.def.fields.iter().find(|f| f.name == field).map(|f| f.ty.clone());
                }
                if let Some(a) = self.aliases.get(n) {
                    return self.lookup_field_type(a, field);
                }
                None
            }
            _ => None,
        }
    }

    pub fn enum_variants(&self, ty: &Type) -> Option<&EnumDef> {
        match ty {
            Type::Named(n) | Type::Generic(n, _) => self.enums.get(n).map(|e| &e.def),
            _ => None,
        }
    }
}

pub fn is_primitive(n: &str) -> bool {
    matches!(n, "u8" | "u16" | "u32" | "u64" | "i8" | "i16" | "i32" | "i64"
        | "f32" | "f64" | "bool" | "()" | "IntLit" | "FloatLit" | "Unit")
}

fn is_integer(n: &str) -> bool {
    matches!(n, "u8" | "u16" | "u32" | "u64" | "i8" | "i16" | "i32" | "i64" | "IntLit")
}

fn is_float(n: &str) -> bool {
    matches!(n, "f32" | "f64" | "FloatLit")
}

fn is_numeric(n: &str) -> bool { is_integer(n) || is_float(n) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
enum VarState { Available, Moved, Borrowed }

#[derive(Clone, Debug)]
struct VarInfo {
    ty: Type,
    state: VarState,
    mutable: bool,
}

#[derive(Clone, Debug)]
struct Env {
    vars: HashMap<String, VarInfo>,
    #[allow(dead_code)]
    needs: HashSet<String>,
    provided: HashSet<String>,
    fails: HashSet<String>,
    ret: Type,
    loop_states: Vec<Vec<(String, Type)>>,
    in_test: bool,
    /// Services currently in scope, including `provide` substitutions.
    services: HashSet<String>,
}

impl Env {
    fn new(needs: &[String], fails: &[String], ret: Type, in_test: bool) -> Self {
        let mut services: HashSet<String> = needs.iter().cloned().collect();
        // Tests may use in-memory services directly.
        if in_test {
            services.insert("std.sys.MemFs".into());
            services.insert("std.sys.Fs".into());
            services.insert("std.tasks.Tasks.Deterministic".into());
            services.insert("std.mem.Arena".into());
        }
        Self {
            vars: HashMap::new(),
            needs: needs.iter().cloned().collect(),
            provided: HashSet::new(),
            fails: fails.iter().cloned().collect(),
            ret,
            loop_states: vec![],
            in_test,
            services,
        }
    }
    fn has_service(&self, s: &str) -> bool {
        self.services.contains(s) || self.provided.contains(s) || s == "std.Unsafe"
    }
}

pub fn check(program: &Program) -> CheckResult {
    let mut res = CheckResult { namespace: program.namespace.clone(), ..Default::default() };
    let mut diags = Diagnostics::new();

    // Pass 1: collect declarations.
    for item in &program.items {
        match item {
            Item::Failure(f) => {
                res.failures.insert(f.name.clone());
            }
            Item::Struct(s) => {
                if res.structs.contains_key(&s.name) {
                    diags.push(Diagnostic::error("E0102", format!("duplicate struct '{}'", s.name), s.span.clone()));
                }
                res.structs.insert(s.name.clone(), StructInfo { def: s.clone() });
            }
            Item::Enum(e) => {
                if res.enums.contains_key(&e.name) {
                    diags.push(Diagnostic::error("E0102", format!("duplicate enum '{}'", e.name), e.span.clone()));
                }
                res.enums.insert(e.name.clone(), EnumInfo { def: e.clone() });
            }
            Item::Fn(f) => {
                if res.fns.contains_key(&f.name) {
                    diags.push(Diagnostic::error("E0102", format!("duplicate function '{}'", f.name), f.span.clone()));
                }
                let receiver = f.name.split_once('.').map(|(t, _)| t.to_string());
                res.fns.insert(f.name.clone(), FnInfo { def: f.clone(), receiver });
            }
            Item::Test(t) => res.tests.push(t.clone()),
            Item::TypeAlias(a) => { res.aliases.insert(a.name.clone(), a.ty.clone()); }
        }
    }

    // Pass 2: validate type references.
    for item in &program.items {
        match item {
            Item::Struct(s) => {
                for f in &s.fields {
                    check_type(&f.ty, &res, &mut diags, &f.span);
                    if let Some(d) = &f.default { check_type_default(d, &res, &mut diags); }
                }
            }
            Item::Enum(e) => {
                for v in &e.variants {
                    for f in &v.fields { check_type(&f.ty, &res, &mut diags, &f.span); }
                }
            }
            Item::Fn(f) => {
                for p in &f.params { check_type(&p.ty, &res, &mut diags, &p.span); }
                check_type(&f.ret, &res, &mut diags, &f.span);
                for svc in f.needs.iter().chain(f.fails.iter()) {
                    if !res.enums.contains_key(last_segment(svc)) && !res.structs.contains_key(last_segment(svc))
                        && !res.failures.contains(last_segment(svc))
                        && !is_known_service(svc) && !is_known_error(svc)
                    {
                        diags.push(Diagnostic::error("E0501", format!("unknown service or failure '{}'", svc), f.span.clone()));
                    }
                }
            }
            _ => {}
        }
    }

    // Pass 3: check function bodies.
    for (name, info) in &res.fns {
        let mut env = Env::new(&info.def.needs, &info.def.fails, info.def.ret.clone(), false);
        for p in &info.def.params {
            env.vars.insert(p.name.clone(), VarInfo {
                ty: p.ty.clone(),
                state: VarState::Available,
                mutable: p.mode == BorrowMode::Mut,
            });
        }
        let base = name.split('.').next().unwrap_or("");
        let _ = base;
        check_block(&info.def.body, &res, &mut env, &mut diags, false);
        check_return_type(&info.def.body, &info.def.ret, &res, &mut diags, &info.def.span);
    }

    // Pass 4: check test bodies.
    for t in &res.tests {
        let mut env = Env::new(&[], &[], Type::unit(), true);
        for p in &t.params {
            env.vars.insert(p.name.clone(), VarInfo {
                ty: p.ty.clone(),
                state: VarState::Available,
                mutable: p.mode == BorrowMode::Mut,
            });
        }
        check_block(&t.body, &res, &mut env, &mut diags, false);
    }

    res.diagnostics = diags;
    res
}

fn last_segment(s: &str) -> &str { s.rsplit('.').next().unwrap_or(s) }

fn is_known_service(s: &str) -> bool {
    matches!(s,
        "std.sys.Stdio" | "std.sys.Fs" | "std.sys.MemFs" | "std.sys.Net"
        | "std.time.Clock" | "std.time" | "std.tasks.Tasks" | "std.tasks.Tasks.Deterministic"
        | "std.mem.Arena" | "std.Tape" | "std.sys.Env" | "std.Log" | "std.random.Random"
        | "std.sys.Process" | "std.sys.Fs.Disk" | "tls.Tls" | "tls.Disabled" | "crypto.Crypto"
    )
}

fn is_known_error(s: &str) -> bool {
    matches!(s, "std.sys.IoError" | "std.sys.Error" | "std.ParseError" | "std.Error" | "assertion_failed")
}

fn check_type(ty: &Type, res: &CheckResult, diags: &mut Diagnostics, span: &Span) {
    match ty {
        Type::Named(n) | Type::Generic(n, _) => {
            if !is_primitive(n) && !res.structs.contains_key(n) && !res.enums.contains_key(n)
                && !res.aliases.contains_key(n) && !is_known_builtin_type(n)
            {
                diags.push(Diagnostic::error("E0301", format!("unknown type '{}'", n), span.clone()));
            }
        }
        Type::Slice(t) | Type::Array(t, _) | Type::View(t) => check_type(t, res, diags, span),
        Type::Tuple(ts) => for t in ts { check_type(t, res, diags, span); },
        Type::Fn(args, ret) => {
            for a in args { check_type(a, res, diags, span); }
            check_type(ret, res, diags, span);
        }
        Type::Infer => {}
    }
}

fn is_known_builtin_type(n: &str) -> bool {
    matches!(n, "Vec" | "Option" | "Result" | "Box" | "Map" | "Set" | "str" | "std.Tape"
        | "std.sys.IoError" | "std.sys.Error" | "std.text.Builder" | "std.mem.Arena"
        | "std.Box" | "std.Vec" | "std.Option" | "std.Map" | "std.num.ParseError"
        | "std.Eq" | "std.Ord" | "std.Copy" | "std.Clone" | "Discard" | "std.Show")
        || n.starts_with("std.") || n.contains("Error")
}

fn check_type_default(_e: &Expr, _res: &CheckResult, _diags: &mut Diagnostics) {}

fn type_compatible(expected: &Type, actual: &Type, res: &CheckResult) -> bool {
    if let Type::Named(a) = actual {
        if a == "IntLit" { return matches!(expected, Type::Named(e) if is_numeric(e)) || matches!(expected, Type::Generic(..)); }
        if a == "FloatLit" { return matches!(expected, Type::Named(e) if is_float(e)); }
    }
    if matches!(expected, Type::Infer) || matches!(actual, Type::Infer) { return true; }
    if let Type::Named(a) = actual {
        if a == "IntLit" { return matches!(expected, Type::Named(e) if is_numeric(e)); }
        if a == "FloatLit" { return matches!(expected, Type::Named(e) if is_float(e)); }
    }
    match (expected, actual) {
        (Type::Named(a), Type::Named(b)) | (Type::Generic(a, _), Type::Generic(b, _)) => {
            if a == b { return true; }
            if let Some(alias) = res.aliases.get(a) { return type_compatible(alias, actual, res); }
            if let Some(alias) = res.aliases.get(b) { return type_compatible(expected, alias, res); }
            false
        }
        (Type::Generic(a, _aa), Type::Named(b)) if b == a => true,
        (Type::Named(a), Type::Generic(b, _)) if a == b => true,
        (Type::Tuple(a), Type::Tuple(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| type_compatible(x, y, res)),
        (Type::Slice(a), Type::Slice(b)) | (Type::Array(a, _), Type::Array(b, _)) | (Type::View(a), Type::View(b)) => type_compatible(a, b, res),
        (Type::Fn(a1, r1), Type::Fn(a2, r2)) => {
            a1.len() == a2.len() && a1.iter().zip(a2).all(|(x, y)| type_compatible(x, y, res)) && type_compatible(r1, r2, res)
        }
        _ => false,
    }
}

fn check_return_type(block: &Block, ret: &Type, res: &CheckResult, diags: &mut Diagnostics, span: &Span) {
    if matches!(ret, Type::Named(t) if t == "()") || matches!(ret, Type::Tuple(t) if t.is_empty()) {
        return; // unit return is permissive
    }
    if let Some(tail) = &block.tail {
        // Env-aware checks (effects, fails, ownership) already ran in
        // check_block; this is the type-compat pass only.
        let ty = infer_expr_no_diags(tail, res);
        if !type_compatible(ret, &ty, res) {
            diags.push(Diagnostic::error("E0302", format!("expected return type '{}', found '{}'", ret.display(), ty.display()), tail.span().clone()));
        }
    } else {
        diags.push(Diagnostic::error("E0302", format!("function expects '{}' but block has no tail expression", ret.display()), span.clone()));
    }
}

fn check_block(block: &Block, res: &CheckResult, env: &mut Env, diags: &mut Diagnostics, isolated: bool) {
    let saved = if isolated { Some(env.vars.clone()) } else { None };
    for stmt in &block.stmts {
        match stmt {
            Stmt::Let { name, ty, value, span } => {
                let inferred = check_expr(value, res, env, diags);
                if let Some(decl) = ty {
                    if !type_compatible(decl, &inferred, res) {
                        diags.push(Diagnostic::error("E0302", format!("expected '{}', found '{}'", decl.display(), inferred.display()), span.clone()));
                    }
                }
                let final_ty = ty.clone().unwrap_or(inferred);
                env.vars.insert(name.clone(), VarInfo { ty: final_ty, state: VarState::Available, mutable: true });
            }
            Stmt::Assign { target, op, value, span } => {
                let ty = check_expr(target, res, env, diags);
                let vty = check_expr(value, res, env, diags);
                if *op != AssignOp::Set && !is_numeric(&base_name(&ty)) {
                    diags.push(Diagnostic::error("E0302", format!("cannot apply compound assignment to '{}'", ty.display()), span.clone()));
                }
                if *op == AssignOp::Set && !type_compatible(&ty, &vty, res) && !matches!(ty, Type::Infer) {
                    diags.push(Diagnostic::error("E0302", format!("cannot assign '{}' to '{}'", vty.display(), ty.display()), span.clone()));
                }
                check_assignable(target, env, res, diags);
                // Re-initialize moved bindings on assignment.
                mark_available(target, env);
            }
            Stmt::Expr(e) => { let _ = check_expr(e, res, env, diags); }
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    let ty = check_expr(e, res, env, diags);
                    if !type_compatible(&env.ret, &ty, res) {
                        diags.push(Diagnostic::error("E0302", format!("expected return '{}', found '{}'", env.ret.display(), ty.display()), e.span().clone()));
                    }
                }
            }
            Stmt::Break(e, _) => { if let Some(e) = e { let _ = check_expr(e, res, env, diags); } }
            Stmt::Continue(args, _) => { for a in args { let _ = check_expr(a, res, env, diags); } }
            Stmt::Defer(e, _) => { let _ = check_expr(e, res, env, diags); }
        }
    }
    if let Some(tail) = &block.tail {
        let _ = check_expr(tail, res, env, diags);
    }
    if let Some(vars) = saved { env.vars = vars; }
}

fn check_assignable(target: &Expr, env: &mut Env, res: &CheckResult, diags: &mut Diagnostics) {
    match target {
        Expr::Path(parts, span) if parts.len() == 1 => {
            let name = &parts[0];
            if let Some(v) = env.vars.get(name) {
                if !v.mutable {
                    diags.push(Diagnostic::error("E0402", format!("cannot assign to immutable parameter '{}'", name), span.clone()));
                }
            }
        }
        Expr::Field { base, .. } => check_assignable(base, env, res, diags),
        Expr::Index { base, .. } => check_assignable(base, env, res, diags),
        _ => diags.push(Diagnostic::error("E0402", "invalid assignment target", target.span().clone())),
    }
}

fn mark_available(target: &Expr, env: &mut Env) {
    match target {
        Expr::Path(parts, _) if parts.len() == 1 => {
            if let Some(v) = env.vars.get_mut(&parts[0]) { v.state = VarState::Available; }
        }
        Expr::Field { base, .. } | Expr::Index { base, .. } => mark_available(base, env),
        _ => {}
    }
}

fn base_name(ty: &Type) -> String {
    match ty {
        Type::Named(n) | Type::Generic(n, _) => n.clone(),
        _ => String::new(),
    }
}

/// Read a variable, checking ownership state. Returns its type.
fn read_var(name: &str, span: &Span, env: &mut Env, res: &CheckResult, diags: &mut Diagnostics, consume: bool) -> Type {
    let Some(v) = env.vars.get(name).cloned() else {
        diags.push(Diagnostic::error("E0202", format!("undefined name '{}'", name), span.clone()));
        return Type::Infer;
    };
    if v.state == VarState::Moved {
        diags.push(Diagnostic::error("E0401", format!("use of moved value '{}'", name), span.clone())
            .with_hint("a non-Copy value can only be used once; use '.clone()' or pass a borrow"));
        return v.ty;
    }
    if consume && !res.is_copy(&v.ty) {
        if let Some(v) = env.vars.get_mut(name) { v.state = VarState::Moved; }
    }
    v.ty
}

/// Determine which service a dot-path call requires.
fn required_service(path: &[String]) -> Option<String> {
    let s = path.join(".");
    let prefix = |p: &str| s.starts_with(p);
    if prefix("std.sys.Stdio") { Some("std.sys.Stdio".into()) }
    else if prefix("std.sys.Fs") || prefix("std.sys.write_text") || prefix("std.sys.read_text") { Some("std.sys.Fs".into()) }
    else if prefix("std.sys.Net") { Some("std.sys.Net".into()) }
    else if prefix("std.sys.Env") { Some("std.sys.Env".into()) }
    else if prefix("std.sys.Process") { Some("std.sys.Process".into()) }
    else if prefix("std.time") { Some("std.time.Clock".into()) }
    else if prefix("std.tasks") { Some("std.tasks.Tasks".into()) }
    else if prefix("std.mem.Arena") { Some("std.mem.Arena".into()) }
    else if prefix("std.Tape") || prefix("std.random") { Some("std.Tape".into()) }
    else { None }
}

fn require_service(svc: &str, env: &mut Env, diags: &mut Diagnostics, span: &Span) {
    let effective = match svc {
        "std.time.Clock" => "std.time",
        _ => svc,
    };
    let satisfied = env.has_service(svc) || env.has_service(effective)
        || (svc == "std.sys.Fs" && env.has_service("std.sys.MemFs"))
        || (svc == "std.tasks.Tasks" && env.has_service("std.tasks.Tasks.Deterministic"));
    if !satisfied {
        diags.push(Diagnostic::error("E0502", format!("service '{}' is not available here", svc), span.clone())
            .with_hint(format!("declare `needs {{ {} }}` on the function or use `provide {{ {} }}`", svc, svc)));
    }
}

fn call_signature<'a>(callee: &Expr, res: &'a CheckResult) -> Option<(&'a FnDef, Vec<String>)> {
    match callee {
        Expr::Path(parts, _) => {
            let name = parts.join(".");
            res.fns.get(&name).map(|i| (&i.def, vec![]))
        }
        Expr::Field { base, name, .. } => {
            // `T.method` written as a field chain (rare) or `x.method`
            let t = infer_expr_no_diags(base, res);
            let tname = base_name(&t);
            let key = format!("{}.{}", tname, name);
            res.fns.get(&key).map(|i| (&i.def, vec![tname]))
        }
        _ => None,
    }
}

fn infer_expr_no_diags(e: &Expr, res: &CheckResult) -> Type {
    let mut d = Diagnostics::new();
    infer_expr(e, res, &mut d)
}

fn infer_expr(e: &Expr, res: &CheckResult, diags: &mut Diagnostics) -> Type {
    infer_expr_with_env(e, res, None, diags)
}

fn check_expr(e: &Expr, res: &CheckResult, env: &mut Env, diags: &mut Diagnostics) -> Type {
    infer_expr_with_env(e, res, Some(env), diags)
}

fn infer_expr_with_env(e: &Expr, res: &CheckResult, mut env: Option<&mut Env>, diags: &mut Diagnostics) -> Type {
    // Helper closure-ish pattern: we use a macro to avoid repeated code.
    macro_rules! sub {
        ($expr:expr) => {
            match env.as_deref_mut() {
                Some(en) => check_expr($expr, res, en, diags),
                None => infer_expr($expr, res, diags),
            }
        };
    }
    macro_rules! vars {
        () => { env.as_deref_mut() };
    }
    match e {
        Expr::Int { .. } => Type::Named("IntLit".into()),
        Expr::Float { .. } => Type::Named("FloatLit".into()),
        Expr::Bool(..) => Type::Named("bool".into()),
        Expr::Str { .. } => Type::Named("str".into()),
        Expr::Unit(..) => Type::unit(),
        Expr::Tuple(items, _) => Type::Tuple(items.iter().map(|x| sub!(x)).collect()),
        Expr::Array(items, _) => {
            let t = items.first().map(|x| sub!(x)).unwrap_or(Type::Infer);
            Type::Generic("Vec".into(), vec![t])
        }
        Expr::Range { start, end, .. } => {
            let _ = sub!(start);
            let _ = sub!(end);
            Type::Generic("Range".into(), vec![])
        }
        Expr::Path(parts, span) => {
            let name = parts.join(".");
            if parts.len() == 1 {
                if let Some(en) = vars!() {
                    return read_var(&name, span, en, res, diags, false);
                }
            }
            // `var.field[.field...]` lexed as a dotted path: walk field types.
            if parts.len() >= 2 {
                if let Some(en) = vars!() {
                    if let Some(v) = en.vars.get(&parts[0]).cloned() {
                        let mut cur = v.ty;
                        let mut ok = true;
                        for seg in &parts[1..] {
                            match res.lookup_field_type(&cur, seg) {
                                Some(t) => cur = t,
                                None => { ok = false; break; }
                            }
                        }
                        if ok { return cur; }
                    }
                }
            }
            if res.enums.contains_key(&name) || res.structs.contains_key(&name) {
                return Type::Named(name);
            }
            if let Some(alias) = res.aliases.get(&name) { return alias.clone(); }
            if is_known_error(&name) || is_primitive(&name) { return Type::Named(name); }
            if parts.len() == 1 {
                if env.is_none() { return Type::Infer; }
                diags.push(Diagnostic::error("E0202", format!("undefined name '{}'", name), span.clone()));
                return Type::Infer;
            }
            // `std....` constants / types
            Type::Named(name)
        }
        Expr::Block(b, _) => {
            if let Some(en) = vars!() { check_block(b, res, en, diags, true); }
            b.tail.as_deref().map(|t| sub!(t)).unwrap_or_else(Type::unit)
        }
        Expr::StructLit { path, fields, spread, span, .. } => {
            let name = path.join(".");
            // `Enum.Variant { .. }` written as a brace literal.
            if path.len() >= 2 {
                let ename = path[..path.len() - 1].join(".");
                let variant = path.last().unwrap().as_str();
                if let Some(e) = res.enums.get(&ename) {
                    if e.def.variants.iter().any(|v| v.name == variant) {
                        if let Some(sp) = spread { let _ = sub!(sp); }
                        for (_, fexpr) in fields { let _ = sub!(fexpr); }
                        return Type::Named(ename);
                    }
                }
            }
            if let Some(sp) = spread { let _ = sub!(sp); }
            let Some(s) = res.structs.get(&name) else {
                diags.push(Diagnostic::error("E0203", format!("unknown struct '{}'", name), span.clone()));
                return Type::Infer;
            };
            let mut given: HashSet<&str> = HashSet::new();
            for (fname, fexpr) in fields {
                let fty = s.def.fields.iter().find(|f| f.name == *fname).map(|f| f.ty.clone());
                let ety = sub!(fexpr);
                match fty {
                    Some(fty) => {
                        if !type_compatible(&fty, &ety, res) {
                            diags.push(Diagnostic::error("E0302", format!("field '{}' expects '{}', found '{}'", fname, fty.display(), ety.display()), fexpr.span().clone()));
                        }
                    }
                    None => diags.push(Diagnostic::error("E0303", format!("struct '{}' has no field '{}'", name, fname), fexpr.span().clone())),
                }
                given.insert(fname.as_str());
            }
            if spread.is_none() {
                for f in &s.def.fields {
                    if !given.contains(f.name.as_str()) && f.default.is_none() {
                        diags.push(Diagnostic::error("E0304", format!("missing field '{}' in '{}'", f.name, name), span.clone()));
                    }
                }
            }
            Type::Named(name)
        }
        Expr::EnumCtor { path, variant, fields, positional, span, .. } => {
            let ename = if path.is_empty() { None } else { Some(path.join(".")) };
            let (ty_name, def) = if let Some(n) = &ename {
                match res.enums.get(n) {
                    Some(d) => (n.clone(), &d.def),
                    None => {
                        diags.push(Diagnostic::error("E0203", format!("unknown enum '{}'", n), span.clone()));
                        return Type::Infer;
                    }
                }
            } else {
                match env.as_deref() {
                    Some(en) if !matches!(en.ret, Type::Infer) => {
                        match res.enum_variants(&en.ret) {
                            Some(d) => (base_name(&en.ret), d),
                            None => return Type::Infer,
                        }
                    }
                    _ => return Type::Infer,
                }
            };
            let Some(v) = def.variants.iter().find(|v| v.name == *variant) else {
                diags.push(Diagnostic::error("E0305", format!("enum '{}' has no variant '.{}'", ty_name, variant), span.clone()));
                return Type::Named(ty_name);
            };
            for (fname, fexpr) in fields {
                if let Some(f) = v.fields.iter().find(|f| f.name == *fname) {
                    let ety = sub!(fexpr);
                    if !type_compatible(&f.ty, &ety, res) {
                        diags.push(Diagnostic::error("E0302", format!("variant '.{}' field '{}' expects '{}', found '{}'", variant, fname, f.ty.display(), ety.display()), fexpr.span().clone()));
                    }
                }
            }
            for (i, arg) in positional.iter().enumerate() {
                let ety = sub!(arg);
                if let Some(f) = v.fields.get(i) {
                    if !type_compatible(&f.ty, &ety, res) {
                        diags.push(Diagnostic::error("E0302", format!("variant '.{}' argument {} expects '{}', found '{}'", variant, i + 1, f.ty.display(), ety.display()), arg.span().clone()));
                    }
                }
            }
            Type::Named(ty_name)
        }
        Expr::Call { callee, generics: _, args, span } => {
            // Enum constructor written as `Shape.Pt(3, 4)` or `Option.Some(x)`
            if let Expr::Path(parts, _) = callee.as_ref() {
                if parts.len() >= 2 {
                    let ename = parts[..parts.len() - 1].join(".");
                    let variant = parts.last().unwrap();
                    if let Some(def) = res.enums.get(&ename) {
                        if let Some(v) = def.def.variants.iter().find(|v| v.name == *variant) {
                            for (i, a) in args.iter().enumerate() {
                                let _ = sub!(&a.value);
                                if let Some(f) = v.fields.get(i) {
                                    let ety = infer_expr_no_diags(&a.value, res);
                                    if !type_compatible(&f.ty, &ety, res) {
                                        diags.push(Diagnostic::error("E0302", format!("variant '.{}' expects '{}', found '{}'", variant, f.ty.display(), ety.display()), a.value.span().clone()));
                                    }
                                }
                            }
                            return Type::Named(ename);
                        }
                    }
                }
                // Builtin / service calls
                let path = parts.join(".");
                if let Some(svc) = required_service(parts) {
                    if let Some(en) = vars!() { require_service(&svc, en, diags, span); }
                }
                if args.len() == 1 && path == "dbg" { let _ = sub!(&args[0].value); return infer_expr_no_diags(&args[0].value, res); }
                for a in args { let _ = sub!(&a.value); }
                return builtin_return_type(&path, args, res);
            }
            let (sig, _) = match call_signature(callee, res) {
                Some(x) => x,
                None => {
                    let _ = sub!(callee);
                    for a in args { let _ = sub!(&a.value); }
                    return Type::Infer;
                }
            };
            let required = sig.params.iter().filter(|p| p.default.is_none()).count();
            if args.len() < required || args.len() > sig.params.len() {
                diags.push(Diagnostic::error("E0306", format!("function '{}' expects {} to {} argument(s), got {}", sig.name, required, sig.params.len(), args.len()), span.clone()));
            }
            for (i, a) in args.iter().enumerate() {
                let ety = sub!(&a.value);
                if let Some(p) = sig.params.get(i) {
                    if !type_compatible(&p.ty, &ety, res) && !matches!(p.ty, Type::Infer) {
                        diags.push(Diagnostic::error("E0302", format!("argument {} of '{}' expects '{}', found '{}'", i + 1, sig.name, p.ty.display(), ety.display()), a.value.span().clone()));
                    }
                    if let Some(en) = vars!() {
                        check_call_mode(&a.value, p.mode, en, res, diags);
                    }
                }
            }
            if let Some(en) = vars!() {
                for svc in &sig.needs { require_service(svc, en, diags, span); }
            }
            sig.ret.clone()
        }
        Expr::Method { receiver, name, args, span, .. } => {
            let rty = sub!(receiver);
            let tname = base_name(&rty);
            let key = format!("{}.{}", tname, name);
            for a in args { let _ = sub!(&a.value); }
            if let Some(info) = res.fns.get(&key) {
                let sig = &info.def;
                let total = sig.params.len().saturating_sub(1);
                let required = sig.params.iter().skip(1).filter(|p| p.default.is_none()).count();
                if args.len() < required || args.len() > total {
                    diags.push(Diagnostic::error("E0306", format!("method '{}' expects {} to {} argument(s), got {}", key, required, total, args.len()), span.clone()));
                }
                if let Some(en) = vars!() {
                    for svc in &sig.needs { require_service(svc, en, diags, span); }
                }
                return sig.ret.clone();
            }
            // Builtin methods on Vec, str, Option, numbers
            builtin_method_return(&rty, name, args, res, diags, span)
        }
        Expr::Field { base, name, span } => {
            let bty = sub!(base);
            match res.lookup_field_type(&bty, name) {
                Some(t) => t,
                None => {
                    // tuple `.0` etc.
                    if let Ok(idx) = name.parse::<usize>() {
                        if let Type::Tuple(ts) = &bty {
                            if let Some(t) = ts.get(idx) { return t.clone(); }
                        }
                    }
                    if env.is_some() {
                        diags.push(Diagnostic::error("E0303", format!("type '{}' has no field '{}'", bty.display(), name), span.clone()));
                    }
                    Type::Infer
                }
            }
        }
        Expr::Index { base, index, span } => {
            let bty = sub!(base);
            let _ = sub!(index);
            match bty {
                Type::Generic(n, args) if n == "Vec" || n == "Option" => args.first().cloned().unwrap_or(Type::Infer),
                Type::Slice(t) | Type::Array(t, _) => *t,
                Type::Named(n) if n == "str" => Type::Named("u8".into()),
                _ => {
                    if env.is_some() { diags.push(Diagnostic::error("E0307", format!("type '{}' is not indexable", bty.display()), span.clone())); }
                    Type::Infer
                }
            }
        }
        Expr::Unary { expr, .. } => sub!(expr),
        Expr::Binary { op, lhs, rhs, span } => {
            let lty = sub!(lhs);
            let rty = sub!(rhs);
            match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                    if matches!(op, BinOp::Add) && base_name(&lty) == "str" {
                        return Type::Named("str".into());
                    }
                    if !(is_numeric(&base_name(&lty)) || matches!(lty, Type::Infer)) {
                        if env.is_some() { diags.push(Diagnostic::error("E0308", format!("cannot apply arithmetic to '{}'", lty.display()), span.clone())); }
                    }
                    let lb = base_name(&lty);
                    let rb = base_name(&rty);
                    let lits_ok = (lb == "IntLit" && (is_numeric(&rb) || rb == "IntLit"))
                        || (lb == "FloatLit" && (is_float(&rb) || rb == "FloatLit"));
                    if !type_compatible(&lty, &rty, res) && !type_compatible(&rty, &lty, res) && !lits_ok
                        && !matches!(lty, Type::Infer) && !matches!(rty, Type::Infer) {
                        if env.is_some() { diags.push(Diagnostic::error("E0302", format!("mismatched operand types '{}' and '{}'", lty.display(), rty.display()), span.clone())); }
                    }
                    if is_float(&base_name(&lty)) { Type::Named("f64".into()) } else { Type::Named("IntLit".into()) }
                }
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => Type::Named("bool".into()),
                BinOp::And | BinOp::Or => Type::Named("bool".into()),
            }
        }
        Expr::Is { expr, pat, .. } => {
            let _ = sub!(expr);
            let mut bound = Vec::new();
            pat.bindings(&mut bound);
            if let Some(en) = vars!() {
                for b in bound {
                    en.vars.insert(b, VarInfo { ty: Type::Infer, state: VarState::Available, mutable: true });
                }
            }
            Type::Named("bool".into())
        }
        Expr::Propagate { expr, span } => {
            let ty = sub!(expr);
            if let Some(en) = vars!() {
                if !en.in_test && !en.fails.contains("std.sys.IoError") && !en.fails.contains("std.sys.Error")
                    && !matches!(expr.as_ref(), Expr::Call { .. }) {
                    let _ = span;
                }
            }
            match ty {
                Type::Generic(n, args) if n == "Result" => args.first().cloned().unwrap_or(Type::Infer),
                Type::Generic(n, args) if n == "Option" => args.first().cloned().unwrap_or(Type::Infer),
                _ => ty,
            }
        }
        Expr::Default { expr, fallback, .. } => {
            let t = sub!(expr);
            let f = sub!(fallback);
            if !type_compatible(&t, &f, res) && !matches!(t, Type::Infer) {
                diags.push(Diagnostic::error("E0302", format!("'??' fallback '{}' does not match '{}'", f.display(), t.display()), fallback.span().clone()));
            }
            match t {
                Type::Generic(n, args) if n == "Option" || n == "Result" => args.first().cloned().unwrap_or(f),
                _ => f,
            }
        }
        Expr::Catch { expr, arms, .. } => {
            let _ = sub!(expr);
            for arm in arms {
                let mut names = arm.fields.clone();
                // catch binds fields used as bare identifiers (e.g. `TooBig { n } => n`)
                for f in &arm.fields { names.push(f.clone()); }
                if let Some(en) = vars!() {
                    for n in names {
                        en.vars.insert(n, VarInfo { ty: Type::Infer, state: VarState::Available, mutable: true });
                    }
                }
                let _ = sub!(&arm.body);
            }
            arms.first().map(|a| infer_expr_no_diags(&a.body, res)).unwrap_or(Type::Infer)
        }
        Expr::If { cond, then, else_, .. } => {
            let cty = sub!(cond);
            if !matches!(&cty, Type::Named(n) if n == "bool") && !matches!(cty, Type::Infer) {
                diags.push(Diagnostic::error("E0302", format!("if condition must be bool, found '{}'", cty.display()), cond.span().clone()));
            }
            if let Some(en) = vars!() { check_block(then, res, en, diags, true); }
            else { let mut tmp = Diagnostics::new(); let mut e = Env::new(&[], &[], Type::unit(), false); check_block(then, res, &mut e, &mut tmp, true); }
            let t = then.tail.as_deref().map(|x| sub!(x)).unwrap_or_else(Type::unit);
            if let Some(el) = else_ {
                let e = sub!(el);
                if !type_compatible(&t, &e, res) && !matches!(t, Type::Infer) {
                    diags.push(Diagnostic::error("E0302", format!("if/else branches differ: '{}' vs '{}'", t.display(), e.display()), el.span().clone()));
                }
            }
            t
        }
        Expr::Match { scrutinee, arms, span } => {
            let sty = sub!(scrutinee);
            if let Some(_en) = vars!() {
                check_exhaustiveness(&sty, arms, res, diags, span);
            }
            for arm in arms {
                let mut bound = Vec::new();
                arm.pat.bindings(&mut bound);
                if let Some(en) = vars!() {
                    for b in bound {
                        en.vars.insert(b, VarInfo { ty: Type::Infer, state: VarState::Available, mutable: true });
                    }
                }
                if let Some(g) = &arm.guard { let _ = sub!(g); }
                let _ = sub!(&arm.body);
            }
            arms.first().map(|a| infer_expr_no_diags(&a.body, res)).unwrap_or(Type::Infer)
        }
        Expr::Loop { state, body, .. } => {
            let mut state_tys = Vec::new();
            for s in state {
                let t = sub!(&s.init);
                state_tys.push((s.name.clone(), t.clone()));
                if let Some(en) = vars!() {
                    en.vars.insert(s.name.clone(), VarInfo { ty: t, state: VarState::Available, mutable: true });
                }
            }
            if let Some(en) = vars!() {
                en.loop_states.push(state_tys);
                check_block(body, res, en, diags, true);
                en.loop_states.pop();
            }
            // The loop's value is produced by `break expr`, not the block tail.
            Type::Infer
        }
        Expr::For { iterable, body, binding, .. } => {
            let ity = sub!(iterable);
            let elem = match &ity {
                Type::Generic(n, args) if n == "Vec" => args.first().cloned().unwrap_or(Type::Infer),
                Type::Slice(t) | Type::Array(t, _) => (**t).clone(),
                Type::Named(n) if n == "str" => Type::Named("u8".into()),
                Type::Generic(n, _) if n == "Range" => Type::Named("u64".into()),
                _ => Type::Infer,
            };
            if let Some(en) = vars!() {
                en.vars.insert(binding.clone(), VarInfo { ty: elem, state: VarState::Available, mutable: true });
                check_block(body, res, en, diags, true);
            }
            Type::unit()
        }
        Expr::Closure { params, body, .. } => {
            if let Some(en) = vars!() {
                for p in params {
                    en.vars.insert(p.name.clone(), VarInfo { ty: p.ty.clone(), state: VarState::Available, mutable: p.mode == BorrowMode::Mut });
                }
            }
            sub!(body)
        }
        Expr::Provide { services, body, .. } => {
            if let Some(en) = vars!() {
                let mut added = Vec::new();
                for s in services {
                    let norm = match s.as_str() {
                        "std.tasks.Tasks.Deterministic" => "std.tasks.Tasks",
                        "std.sys.MemFs" => "std.sys.Fs",
                        "std.time.Clock" => "std.time",
                        other => other,
                    };
                    if !en.provided.contains(s) { added.push(s.clone()); }
                    en.provided.insert(s.clone());
                    en.services.insert(s.clone());
                    en.services.insert(norm.to_string());
                }
                check_block(body, res, en, diags, true);
                for s in added { en.provided.remove(&s); }
            }
            body.tail.as_deref().map(|x| sub!(x)).unwrap_or_else(Type::unit)
        }
        Expr::Fail { path, fields, positional, span } => {
            let name = if path.len() == 1 { path[0].clone() } else { path.join(".") };
            let short = last_segment(&name);
            for (_, f) in fields { let _ = sub!(f); }
            for f in positional { let _ = sub!(f); }
            if let Some(en) = vars!() {
                let declared = en.fails.contains(&name) || en.fails.iter().any(|f| last_segment(f) == short);
                if !declared && !en.in_test {
                    diags.push(Diagnostic::error("E0701", format!("failure '.{}' is not declared in `fails`", short), span.clone()));
                }
            }
            Type::unit()
        }
        Expr::Assert { expr, .. } => {
            let t = sub!(expr);
            if !matches!(&t, Type::Named(n) if n == "bool") && !matches!(t, Type::Infer) {
                diags.push(Diagnostic::error("E0302", format!("assert condition must be bool, found '{}'", t.display()), expr.span().clone()));
            }
            Type::unit()
        }
    }
}

fn check_call_mode(arg: &Expr, mode: BorrowMode, env: &mut Env, res: &CheckResult, diags: &mut Diagnostics) {
    match mode {
        BorrowMode::Mut => {
            if let Expr::Path(parts, span) = arg {
                if parts.len() == 1 {
                    if let Some(v) = env.vars.get(&parts[0]) {
                        if !v.mutable {
                            diags.push(Diagnostic::error("E0403", format!("argument '{}' is not mutable", parts[0]), span.clone()));
                        }
                    }
                }
            }
        }
        BorrowMode::Move => {
            if let Expr::Path(parts, span) = arg {
                if parts.len() == 1 {
                    let _ = read_var(&parts[0], span, env, res, diags, true);
                }
            }
        }
        BorrowMode::Read => {}
    }
}

fn check_exhaustiveness(ty: &Type, arms: &[MatchArm], res: &CheckResult, diags: &mut Diagnostics, span: &Span) {
    let Some(def) = res.enum_variants(ty) else { return; };
    let mut covered: HashSet<String> = HashSet::new();
    let mut wildcard = false;
    for arm in arms {
        collect_variants(&arm.pat, &mut covered, &mut wildcard);
    }
    if wildcard { return; }
    let missing: Vec<String> = def.variants.iter()
        .filter(|v| !covered.contains(&v.name))
        .map(|v| format!(".{}", v.name))
        .collect();
    if !missing.is_empty() {
        diags.push(Diagnostic::error("E0601", format!("non-exhaustive match on '{}': missing {}", ty.display(), missing.join(", ")), span.clone()));
    }
}

fn collect_variants(pat: &Pat, covered: &mut HashSet<String>, wildcard: &mut bool) {
    match pat {
        Pat::Wildcard(_) | Pat::Bind(_, _) => *wildcard = true,
        Pat::Variant { variant, .. } => { covered.insert(variant.clone()); }
        Pat::Or(pats, _) => for p in pats { collect_variants(p, covered, wildcard); },
        _ => {}
    }
}

fn builtin_return_type(path: &str, args: &[Arg], res: &CheckResult) -> Type {
    let a0 = args.first().map(|a| infer_expr_no_diags(&a.value, res));
    match path {
        "std.sys.Stdio.write_out" => Type::unit(),
        "std.sys.Fs.read_text" | "std.sys.MemFs.read_text" => Type::Named("str".into()),
        "std.sys.write_text" => Type::unit(),
        "std.num.parse_u64" => Type::Generic("Result".into(), vec![Type::Named("u64".into()), Type::Named("std.num.ParseError".into())]),
        "std.text.join" => Type::Named("str".into()),
        "std.text.show" | "std.text.to_str" => Type::Named("str".into()),
        "std.slice.new" => Type::Generic("Vec".into(), vec![Type::Infer]),
        // std.slice free functions (upstream v0.0.29)
        "std.slice.get" | "std.slice.first" | "std.slice.last" => {
            let elem = match a0 {
                Some(Type::Generic(_, mut ts)) => ts.pop().unwrap_or(Type::Infer),
                Some(Type::Slice(t)) => *t,
                Some(Type::Array(t, _)) => *t,
                _ => Type::Infer,
            };
            Type::Generic("Option".into(), vec![elem])
        }
        "std.slice.map" => Type::Generic("Vec".into(), vec![Type::Infer]),
        "std.slice.filter" => a0.map(|t| Type::Generic("Vec".into(), vec![t])).unwrap_or(Type::Generic("Vec".into(), vec![Type::Infer])),
        "std.slice.fold" => Type::Infer,
        "std.slice.count" => Type::Named("u64".into()),
        "std.time.millis" => Type::Named("u64".into()),
        "std.tasks.sleep" => Type::unit(),
        "std.tasks.race" => a0.unwrap_or(Type::Infer),
        "assert" => Type::unit(),
        "dbg" => a0.unwrap_or(Type::Infer),
        "std.Tape.pick" => Type::Named("IntLit".into()),
        _ if path.ends_with(".new") || path.ends_with(".open") => Type::Named(path.rsplit('.').next().unwrap_or("").to_string()),
        _ => Type::Infer,
    }
}

fn builtin_method_return(rty: &Type, name: &str, args: &[Arg], res: &CheckResult, diags: &mut Diagnostics, span: &Span) -> Type {
    let base = base_name(rty);
    let elem = match rty {
        Type::Generic(_, ts) => ts.first().cloned().unwrap_or(Type::Infer),
        Type::Slice(t) | Type::Array(t, _) => (**t).clone(),
        _ => Type::Infer,
    };
    match (base.as_str(), name) {
        ("Vec" | "str" | "Option", "len") => Type::Named("u64".into()),
        ("Vec", "push") | ("Vec", "sort") | ("Vec", "retain") => Type::unit(),
        // upstream v0.0.29: strings append via s.push(t) (no `+`);
        // C-side strings are immutable, so push yields the new string
        ("str", "push") => Type::Named("str".into()),
        ("Vec", "get_cloned") => Type::Generic("Option".into(), vec![elem]),
        ("Vec", "get") => Type::Generic("Option".into(), vec![elem]),
        ("Vec", "view") | ("Vec", "iter") => Type::Generic("Vec".into(), vec![elem]),
        ("str", "trim") | ("str", "split") | ("str", "is_empty") => {
            if name == "is_empty" { Type::Named("bool".into()) }
            else if name == "trim" { Type::Named("str".into()) }
            else { Type::Generic("Vec".into(), vec![Type::Named("str".into())]) }
        }
        ("str", "chars") => Type::Generic("Vec".into(), vec![Type::Named("str".into())]),
        ("Option", "unwrap") => elem,
        ("Option", "is_some") | ("Option", "is_none") => Type::Named("bool".into()),
        (_, "clone") => rty.clone(),
        (_, "cmp") => Type::Named("Ordering".into()),
        (_, "to_u64") => Type::Named("u64".into()),
        (_, "to_i64") => Type::Named("i64".into()),
        _ => {
            let _ = (args, res, diags, span);
            Type::Infer
        }
    }
}
