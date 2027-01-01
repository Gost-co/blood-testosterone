//! Native code generator: translates checked Blood AST into C using the
//! embedded Blood runtime, then the driver compiles it with `cc`.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::check::CheckResult;
use crate::diagnostics::Span;

const RUNTIME: &str = include_str!("../runtime/blood_rt.h");

pub fn generate(program: &Program, res: &CheckResult, test_mode: bool, src_text: &str) -> String {
    let mut cg = Codegen {
        res,
        program,
        header: String::new(),
        closures: Vec::new(),
        var_decls: Vec::new(),
        scopes: Vec::new(),
        tmp: 0,
        decl_counter: 0,
        closure_id: 0,
        loop_state: Vec::new(),
        loop_results: Vec::new(),
        test_mode,
        ret: Type::unit(),
        file: program.span.file.clone(),
        src_text: src_text.to_string(),
    };
    cg.emit()
}

struct Codegen<'a> {
    res: &'a CheckResult,
    #[allow(dead_code)]
    program: &'a Program,
    #[allow(dead_code)]
    header: String,
    closures: Vec<String>,
    var_decls: Vec<String>,
    scopes: Vec<HashMap<String, String>>,
    tmp: usize,
    decl_counter: usize,
    closure_id: usize,
    loop_state: Vec<Vec<(String, String)>>,
    loop_results: Vec<String>,
    test_mode: bool,
    ret: Type,
    file: String,
    src_text: String,
}

fn mangle(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '_' { out.push(c); }
        else { out.push('_'); }
    }
    out
}

fn cquote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 32 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl<'a> Codegen<'a> {
    fn emit(&mut self) -> String {
        let mut out = String::new();
        out.push_str("#pragma GCC diagnostic ignored \"-Wunused-function\"\n");
        out.push_str("#pragma GCC diagnostic ignored \"-Wunused-variable\"\n");
        out.push_str("#pragma GCC diagnostic ignored \"-Wunused-but-set-variable\"\n");
        out.push_str(RUNTIME);
        out.push('\n');

        // Forward declarations of user functions.
        for name in self.res.fns.keys() {
            out.push_str(&format!("static BVal blood_fn_{}(BVal *args, size_t nargs);\n", mangle(name)));
        }
        if self.test_mode {
            for i in 0..self.res.tests.len() {
                out.push_str(&format!("static BVal blood_test_{}(BVal *args, size_t nargs);\n", i));
            }
        }

        // Register enum variants (builtins + user enums).
        out.push_str("static void b_register_all(void) {\n");
        out.push_str("    b_register_variant(\"None\", 0, 0);\n");
        out.push_str("    b_register_variant(\"Some\", 1, 1);\n");
        out.push_str("    b_register_variant(\"Ok\", 0, 1);\n");
        out.push_str("    b_register_variant(\"Err\", 1, 1);\n");
        let mut enums_list: Vec<&String> = self.res.enums.keys().collect();
        enums_list.sort();
        for ename in enums_list {
            let einfo = &self.res.enums[ename];
            for (i, v) in einfo.def.variants.iter().enumerate() {
                let named: Vec<&str> = v.fields.iter().map(|f| f.name.as_str()).collect();
                let all_named = !named.is_empty() && named.iter().all(|n| !n.chars().all(|c| c.is_ascii_digit()));
                if all_named {
                    let names_c = named.iter().map(|n| cquote(n)).collect::<Vec<_>>().join(", ");
                    out.push_str(&format!("    {{ static const char *const _vf[] = {{{}}}; b_register_variant_fields({}, {}, {}, _vf); }}\n",
                        names_c, cquote(&v.name), i, v.fields.len()));
                } else {
                    out.push_str(&format!("    b_register_variant({}, {}, {});\n", cquote(&v.name), i, v.fields.len()));
                }
            }
        }
        out.push_str("}\n\n");

        // Generate function/test bodies first (this also collects closures).
        let mut fn_bodies = String::new();
        let fn_names: Vec<String> = self.res.fns.keys().cloned().collect();
        for name in fn_names {
            let info = &self.res.fns[&name];
            let body = self.gen_function(&info.def, &format!("blood_fn_{}", mangle(&name)));
            fn_bodies.push_str(&body);
        }
        if self.test_mode {
            for (i, t) in self.res.tests.iter().enumerate() {
                let body = self.gen_test(i, t);
                fn_bodies.push_str(&body);
            }
        }
        // Forward declarations of closures (they may be referenced by functions).
        for c in &self.closures {
            if let Some(sig) = c.split("{").next() {
                let sig = sig.trim_end();
                out.push_str(&format!("{};\n", sig));
            }
        }
        out.push_str(&self.closures.join("\n"));
        out.push_str(&fn_bodies);
        out.push_str(&self.gen_main());
        out
    }

    fn gen_main(&self) -> String {
        let mut out = String::new();
        if self.test_mode {
            out.push_str("int main(int argc, char **argv) {\n");
            out.push_str("    b_init();\n    b_register_all();\n");
            out.push_str("    if (argc >= 3 && strcmp(argv[1], \"--seed\") == 0) b_rng_state = strtoull(argv[2], NULL, 10);\n");
            out.push_str("    int passed = 0, failed = 0;\n");
            for (i, t) in self.res.tests.iter().enumerate() {
                let prop = t.params.iter().any(|p| p.ty.base_name() == Some("std.Tape"));
                out.push_str("    {\n");
                out.push_str("        b_has_error = false;\n");
                if prop {
                    out.push_str("        BVal _args[2] = { b_int((int64_t)b_rng_state), b_unit() };\n");
                    out.push_str(&format!("        blood_test_{}(_args, 2);\n", i));
                } else {
                    out.push_str(&format!("        blood_test_{}(NULL, 0);\n", i));
                }
                // Names are passed as printf arguments, never as format strings,
                // so a test named "%s%s%n" cannot corrupt the process.
                out.push_str(&format!("        if (b_has_error) {{ printf(\"FAIL %s\\n\", \"{}\"); b_show(b_error_val); fprintf(stderr, \"  error: %s\\n\", b_show(b_error_tag()).as.s->ptr); failed++; }} else {{ printf(\"ok %s\\n\", \"{}\"); passed++; }}\n",
                    escape_c(&t.name), escape_c(&t.name)));
                out.push_str("        b_has_error = false;\n");
                out.push_str("    }\n");
            }
            out.push_str("    printf(\"\\n%d passed, %d failed\\n\", passed, failed);\n");
            out.push_str("    return failed ? 1 : 0;\n}\n");
        } else {
            let main_fn = self.res.fns.keys().find(|n| *n == "main" || n.ends_with(".main")).cloned();
            out.push_str("int main(int argc, char **argv) {\n");
            out.push_str("    b_init();\n    b_register_all();\n");
            out.push_str("    (void)argc; (void)argv;\n");
            if let Some(m) = main_fn {
                out.push_str(&format!("    blood_fn_{}(NULL, 0);\n", mangle(&m)));
            } else {
                out.push_str("    fprintf(stderr, \"blood: no `main` function found\\n\");\n    return 1;\n");
            }
            out.push_str("    if (b_has_error) {\n");
            out.push_str("        fprintf(stderr, \"error: %s\\n\", b_show(b_error_tag()).as.s->ptr);\n");
            out.push_str("        return 1;\n    }\n");
            out.push_str("    return 0;\n}\n");
        }
        out
    }

    fn gen_function(&mut self, f: &FnDef, cname: &str) -> String {
        self.var_decls.clear();
        self.scopes.clear();
        self.scopes.push(HashMap::new());
        self.tmp = 0;
        self.ret = f.ret.clone();
        self.loop_state.clear();
        for p in f.params.iter() {
            let cv = format!("v_{}_{}", mangle(&p.name), self.decl_counter);
            self.decl_counter += 1;
            self.bind(&p.name, cv);
        }
        let mut body = String::new();
        body.push_str(&format!("static BVal {}(BVal *args, size_t nargs) {{\n", cname));
        body.push_str("    (void)args; (void)nargs;\n");
        for (i, p) in f.params.iter().enumerate() {
            let cv = self.lookup(&p.name).unwrap();
            body.push_str(&format!("    BVal {} = nargs > {} ? args[{}] : b_unit();\n", cv, i, i));
        }
        // Declarations collected while generating the body are emitted
        // before the statements that use them.
        body.push_str("    BVal _res = b_unit();\n");
        let stmts = self.gen_block_stmts(&f.body);
        let decls = std::mem::take(&mut self.var_decls);
        for d in &decls { body.push_str(&format!("    {}\n", d)); }
        body.push_str(&indent(&stmts, 4));
        body.push_str("    B_CHECK_ERR\n");
        body.push_str("    return _res;\n}\n\n");
        body
    }

    fn gen_test(&mut self, idx: usize, t: &TestDef) -> String {
        // Temporarily register test params as locals.
        let mut body = String::new();
        body.push_str(&format!("static BVal blood_test_{}(BVal *args, size_t nargs) {{\n", idx));
        body.push_str("    (void)args; (void)nargs;\n");
        self.var_decls.clear();
        self.scopes.clear();
        self.scopes.push(HashMap::new());
        self.tmp = 0;
        self.ret = Type::unit();
        self.loop_state.clear();
        for (i, p) in t.params.iter().enumerate() {
            let cv = format!("v_{}_{}", mangle(&p.name), self.decl_counter);
            self.decl_counter += 1;
            self.bind(&p.name, cv.clone());
            if p.ty.base_name() == Some("std.Tape") {
                body.push_str(&format!("    BVal {} = b_unit();\n", cv));
            } else {
                body.push_str(&format!("    BVal {} = nargs > {} ? args[{}] : b_int((int64_t)b_rng_state);\n", cv, i, i));
            }
        }
        body.push_str("    BVal _res = b_unit();\n");
        let stmts = self.gen_block_stmts(&t.body);
        let decls = std::mem::take(&mut self.var_decls);
        for d in &decls { body.push_str(&format!("    {}\n", d)); }
        self.var_decls = decls;
        body.push_str(&indent(&stmts, 4));
        body.push_str("    B_CHECK_ERR\n");
        body.push_str("    return _res;\n}\n\n");
        body
    }

    fn declare(&mut self, hint: &str) -> String {
        let cv = format!("v_{}_{}", mangle(hint), self.decl_counter);
        self.decl_counter += 1;
        self.var_decls.push(format!("BVal {};", cv));
        cv
    }
    fn bind(&mut self, name: &str, cv: String) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), cv);
        }
    }
    fn lookup(&self, name: &str) -> Option<String> {
        for s in self.scopes.iter().rev() {
            if let Some(cv) = s.get(name) { return Some(cv.clone()); }
        }
        None
    }
    fn fresh(&mut self) -> String {
        let t = format!("t_{}", self.tmp);
        self.tmp += 1;
        t
    }
    fn push_scope(&mut self) { self.scopes.push(HashMap::new()); }
    fn pop_scope(&mut self) { self.scopes.pop(); }

    fn gen_block_stmts(&mut self, b: &Block) -> String {
        self.gen_block_into(b, "_res")
    }

    fn gen_block_into(&mut self, b: &Block, result_var: &str) -> String {
        let mut out = String::new();
        for s in &b.stmts {
            out.push_str(&self.gen_stmt(s));
            out.push('\n');
        }
        if let Some(tail) = &b.tail {
            let ret = self.ret.clone();
            let e = self.gen_expr(tail, Some(&ret));
            out.push_str(&format!("{} = {};\n", result_var, e));
            out.push_str("B_CHECK_ERR\n");
        }
        out
    }

    fn gen_block(&mut self, b: &Block) -> String {
        let stmts = self.gen_block_into(b, "_r");
        format!("({{ BVal _r = b_unit();\n{}\n_r; }})", indent(&stmts, 2))
    }

    fn gen_stmt(&mut self, s: &Stmt) -> String {
        match s {
            Stmt::Let { name, ty, value, .. } => {
                let cv = self.declare(name);
                let e = self.gen_expr(value, ty.as_ref());
                self.bind(name, cv.clone());
                format!("{} = {}; B_CHECK_ERR", cv, e)
            }
            Stmt::Assign { target, op, value, span } => {
                let rhs = self.gen_expr(value, None);
                let val = match op {
                    AssignOp::Set => rhs,
                    AssignOp::Add => format!("b_add({}, {})", self.gen_expr(target, None), rhs),
                    AssignOp::Sub => format!("b_sub({}, {})", self.gen_expr(target, None), rhs),
                    AssignOp::Mul => format!("b_mul({}, {})", self.gen_expr(target, None), rhs),
                    AssignOp::Div => format!("b_div({}, {})", self.gen_expr(target, None), rhs),
                };
                let _ = span;
                match target {
                    Expr::Path(parts, _) if parts.len() == 1 => {
                        match self.lookup(&parts[0]) {
                            Some(cv) => format!("{} = {}; B_CHECK_ERR", cv, val),
                            None => format!("(void)({});", val),
                        }
                    }
                    Expr::Field { base, name, .. } => {
                        let b = self.gen_expr(base, None);
                        format!("b_set_field_by_name({}, {}, {}); B_CHECK_ERR", b, cquote(name), val)
                    }
                    Expr::Index { base, index, .. } => {
                        let b = self.gen_expr(base, None);
                        let i = self.gen_expr(index, None);
                        format!("b_set_index({}, {}, {}); B_CHECK_ERR", b, i, val)
                    }
                    _ => format!("(void)({});", val),
                }
            }
            Stmt::Expr(e) => format!("(void)({}); B_CHECK_ERR", self.gen_expr(e, None)),
            Stmt::Return(e, _) => {
                let ret = self.ret.clone();
                let v = e.as_ref().map(|x| self.gen_expr(x, Some(&ret))).unwrap_or_else(|| "b_unit()".into());
                format!("return {};", v)
            }
            Stmt::Break(e, _) => {
                let v = e.as_ref().map(|x| self.gen_expr(x, None)).unwrap_or_else(|| "b_unit()".into());
                if let Some(lr) = self.loop_results.last().cloned() {
                    format!("{} = {}; break;", lr, v)
                } else {
                    format!("_res = {}; break;", v)
                }
            }
            Stmt::Continue(args, _) => {
                // All `continue(a, b)` argument expressions observe the OLD state:
                // evaluate them into temps first, then assign.
                let st = self.loop_state.last().cloned();
                let mut evals = Vec::new();
                let mut assigns = Vec::new();
                if let Some(st) = st {
                    for (i, (_, cv)) in st.iter().enumerate() {
                        if let Some(a) = args.get(i) {
                            let t = self.fresh();
                            evals.push(format!("BVal {} = {}; B_CHECK_ERR", t, self.gen_expr(a, None)));
                            assigns.push(format!("{} = {};", cv, t));
                        }
                    }
                }
                let mut out = String::new();
                for e in &evals { out.push_str(e); out.push('\n'); }
                for a in &assigns { out.push_str(a); out.push(' '); }
                out.push_str("continue;");
                out
            }
            Stmt::Defer(_, _) => "/* defer */".into(),
        }
    }

    fn gen_expr(&mut self, e: &Expr, expected: Option<&Type>) -> String {
        match e {
            Expr::Int { value, .. } => format!("b_int({}LL)", *value as i64),
            Expr::Float { value, .. } => format!("b_float({})", value),
            Expr::Bool(b, _) => format!("b_bool({})", if *b { "true" } else { "false" }),
            Expr::Unit(_) => "b_unit()".into(),
            Expr::Str { segs, .. } => {
                if segs.is_empty() { return "b_str(\"\")".into(); }
                let mut parts: Vec<String> = Vec::new();
                for seg in segs {
                    match seg {
                        StrSeg::Text(t) => parts.push(format!("b_str({})", cquote(t))),
                        StrSeg::Expr(x) => parts.push(format!("b_show({})", self.gen_expr(x, None))),
                    }
                }
                let mut acc = parts.remove(0);
                for p in parts { acc = format!("b_str_cat({}, {})", acc, p); }
                acc
            }
            Expr::Path(parts, _) => {
                if parts.len() == 1 {
                    if let Some(cv) = self.lookup(&parts[0]) { return cv; }
                }
                if parts.len() >= 2 {
                    // `var.field[.field...]` lexed as a dotted path.
                    if let Some(cv) = self.lookup(&parts[0]) {
                        let mut code = cv;
                        for seg in &parts[1..] {
                            code = format!("b_field_by_name({}, {})", code, cquote(seg));
                        }
                        return code;
                    }
                    // `Enum.Variant` used as a value (zero-field variant).
                    if parts.len() == 2 && self.res.enums.contains_key(&parts[0]) {
                        if let Some((tag, n)) = self.variant_info(Some(&parts[0]), &parts[1]) {
                            if n == 0 {
                                return format!("b_enum_named({}, {}, 0)", cquote(&parts[1]), tag);
                            }
                        }
                    }
                }
                "b_unit()".into()
            }
            Expr::Tuple(items, _) => {
                let names: Vec<String> = (0..items.len()).map(|i| format!(".{}", i)).collect();
                let args: Vec<String> = items.iter().map(|x| self.gen_expr(x, None)).collect();
                self.record_expr("Tuple", &names, &args)
            }
            Expr::Array(items, _) => {
                if items.is_empty() { return "b_vec_empty()".into(); }
                let t = self.fresh();
                let mut body = format!("BVal {} = b_vec_empty();\n", t);
                for it in items {
                    body.push_str(&format!("b_vec_push({}, {}); B_CHECK_ERR\n", t, self.gen_expr(it, None)));
                }
                format!("({{ {} {}; }})", body, t)
            }
            Expr::Range { start, end, inclusive, .. } => {
                format!("b_range({}, {}, {})", self.gen_expr(start, None), self.gen_expr(end, None),
                    if *inclusive { "true" } else { "false" })
            }
            Expr::Unary { op, expr, .. } => {
                let x = self.gen_expr(expr, None);
                match op {
                    UnOp::Neg => format!("b_neg({})", x),
                    UnOp::Not => format!("b_not({})", x),
                }
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let l = self.gen_expr(lhs, None);
                let r = self.gen_expr(rhs, None);
                let fn_name = match op {
                    BinOp::Add => "b_add", BinOp::Sub => "b_sub", BinOp::Mul => "b_mul",
                    BinOp::Div => "b_div", BinOp::Mod => "b_mod",
                    BinOp::Eq => "b_eq_val", BinOp::Ne => "b_ne",
                    BinOp::Lt => "b_lt", BinOp::Le => "b_le", BinOp::Gt => "b_gt", BinOp::Ge => "b_ge",
                    BinOp::And => "b_and", BinOp::Or => "b_or",
                };
                if matches!(op, BinOp::And | BinOp::Or) {
                    // Short-circuit evaluation.
                    let t = self.fresh();
                    let opstr = if *op == BinOp::And { "&&" } else { "||" };
                    format!("({{ BVal {} = {}; if (b_truthy({}) {} b_truthy({})) {} = b_bool(true); else {} = b_bool(false); {}; }})",
                        t, l, t, opstr, r, t, t, t)
                } else {
                    format!("{}({}, {})", fn_name, l, r)
                }
            }
                        Expr::StructLit { path, fields, spread, .. } => {
                // `Enum.Variant { .. }` written as a brace literal.
                if !path.is_empty() && self.res.structs.get(&path.join(".")).is_none() {
                    if path.len() >= 2 {
                        let ename = path[..path.len() - 1].join(".");
                        let variant = path.last().unwrap().clone();
                        if self.res.enums.contains_key(&ename) {
                            let fs: Vec<(String, Expr)> = fields.iter().map(|(n, e)| (n.clone(), e.clone())).collect();
                            let args = self.enum_ctor_args(Some(&ename), &variant, &fs, &[]);
                            return format!("b_enum_named({}, {}, {}{})", cquote(&variant),
                                self.variant_info(Some(&ename), &variant).map(|(t, _)| t).unwrap_or(0), args.len(), enum_args(&args));
                        }
                    }
                }
                let name = path.join(".");
                let names: Vec<String> = self.struct_field_names(&name, fields);
                // Fields omitted and not covered by a spread take their declared defaults (v0.0.29).
                let defaults: Vec<(String, crate::ast::Expr)> = self.res.structs.get(&name).map(|s| {
                    s.def.fields.iter().filter_map(|f| f.default.clone().map(|e| (f.name.clone(), e))).collect()
                }).unwrap_or_default();
                let args: Vec<String> = names.iter().map(|fname| {
                    if let Some((_, expr)) = fields.iter().find(|(n, _)| n == fname) {
                        self.gen_expr(expr, None)
                    } else if let Some(sp) = spread {
                        format!("b_field_by_name({}, {})", self.gen_expr(sp, None), cquote(fname))
                    } else if let Some((_, de)) = defaults.iter().find(|(n, _)| n == fname) {
                        self.gen_expr(de, None)
                    } else {
                        "b_unit()".into()
                    }
                }).collect();
                self.record_expr(&name, &names, &args)
            }
            Expr::EnumCtor { path, variant, fields, positional, .. } => {
                let joined = path.join(".");
                let ename = if path.is_empty() { expected.and_then(Type::base_name) } else { Some(joined.as_str()) };
                let args = self.enum_ctor_args(ename, variant, fields, positional);
                if let Some((tag, _)) = self.variant_info(ename, variant) {
                    format!("b_enum_named({}, {}, {}{})", cquote(variant), tag, args.len(), enum_args(&args))
                } else {
                    format!("b_enum_by_name({}, {}{})", cquote(variant), args.len(), enum_args(&args))
                }
            }
            Expr::Field { base, name, .. } => {
                let b = self.gen_expr(base, None);
                format!("b_field_by_name({}, {})", b, cquote(name))
            }
            Expr::Index { base, index, .. } => {
                format!("b_index({}, {})", self.gen_expr(base, None), self.gen_expr(index, None))
            }
            Expr::Call { callee, args, .. } => self.gen_call(callee, args, expected),
            Expr::Method { receiver, name, args, .. } => self.gen_method(receiver, name, args),
            Expr::Propagate { expr, .. } => format!("b_propagate({})", self.gen_expr(expr, None)),
            Expr::Default { expr, fallback, .. } => {
                format!("b_default({}, {})", self.gen_expr(expr, None), self.gen_expr(fallback, None))
            }
            Expr::Catch { expr, arms, .. } => self.gen_catch(expr, arms),
            Expr::Is { expr, pat, .. } => {
                let t = self.fresh();
                let r = self.fresh();
                let scrut = self.gen_expr(expr, None);
                let (cond, binds) = self.gen_pattern(&t, pat);
                let mut lines = format!("BVal {} = {};\nBVal {} = b_bool(false);\n", t, scrut, r);
                for b in binds { lines.push_str(&format!("{}\n", b)); }
                lines.push_str(&format!("if ({}) {{ {} = b_bool(true); }}\n{};", cond, r, r));
                format!("({{ {} }})", indent(&lines, 2))
            }
            Expr::If { cond, then, else_, .. } => {
                let c = format!("b_truthy({})", self.gen_expr(cond, None));
                let t = self.gen_block_into(then, "_r");
                let e = else_.as_deref().map(|x| self.gen_expr(x, expected)).unwrap_or_else(|| "b_unit()".into());
                format!("({{ BVal _r = b_unit(); if ({}) {{\n{}\n}} else {{ _r = {}; }} _r; }})",
                    c, indent(&t, 2), e)
            }
            Expr::Match { scrutinee, arms, .. } => self.gen_match(scrutinee, arms, expected),
            Expr::Loop { state, body, .. } => self.gen_loop(state, body),
            Expr::For { binding, iterable, body, .. } => self.gen_for(binding, iterable, body),
            Expr::Closure { params, body, .. } => self.gen_closure(params, body),
            Expr::Provide { services, body, .. } => self.gen_provide(services, body),
            Expr::Fail { path, fields, positional, .. } => {
                let tag = path.last().cloned().unwrap_or_else(|| "error".into());
                let (names, args) = self.fail_payload(fields, positional);
                let payload = if args.is_empty() { "b_unit()".into() } else { self.record_expr("Error", &names, &args) };
                format!("b_error_set({}, {})", cquote(&tag), payload)
            }
            Expr::Assert { expr, span, .. } => {
                let e = self.gen_expr(expr, None);
                let src = self.src_text.get(span.lo..span.hi.min(self.src_text.len())).unwrap_or("");
                format!("b_assert({}, {}, {}, {})", e, cquote(&self.file), span_line(span), cquote(&src))
            }
            Expr::Block(b, _) => self.gen_block(b),
        }
    }

    fn record_expr(&self, sname: &str, names: &[String], args: &[String]) -> String {
        let names_c = names.iter().map(|n| cquote(n)).collect::<Vec<_>>().join(", ");
        if args.is_empty() {
            format!("b_record_named({}, 0, (const char *){{}})", cquote(sname))
        } else {
            format!("b_record_named({}, {}, (const char *[]){{{}}}, {})",
                cquote(sname), names.len(), names_c, args.join(", "))
        }
    }

    fn struct_field_names(&self, name: &str, fields: &[(String, Expr)]) -> Vec<String> {
        if let Some(s) = self.res.structs.get(name) {
            return s.def.fields.iter().map(|f| f.name.clone()).collect();
        }
        fields.iter().map(|(n, _)| n.clone()).collect()
    }

    fn variant_info(&self, enum_name: Option<&str>, variant: &str) -> Option<(i64, usize)> {
        let defs: Vec<&EnumDef> = match enum_name {
            Some(n) => self.res.enums.get(n).map(|e| &e.def).into_iter().collect(),
            None => self.res.enums.values().map(|e| &e.def).collect(),
        };
        for def in defs {
            if let Some((i, v)) = def.variants.iter().enumerate().find(|(_, v)| v.name == variant) {
                return Some((i as i64, v.fields.len()));
            }
        }
        None
    }

    fn enum_ctor_args(&mut self, enum_name: Option<&str>, variant: &str, fields: &[(String, Expr)], positional: &[Expr]) -> Vec<String> {
        let vdef = enum_name.and_then(|n| self.res.enums.get(n))
            .and_then(|e| e.def.variants.iter().find(|v| v.name == variant));
        if let Some(v) = vdef {
            return v.fields.iter().enumerate().map(|(i, f)| {
                if let Some((_, ex)) = fields.iter().find(|(n, _)| *n == f.name) {
                    self.gen_expr(ex, None)
                } else if let Some(ex) = positional.get(i) {
                    self.gen_expr(ex, None)
                } else {
                    "b_unit()".into()
                }
            }).collect();
        }
        let mut args: Vec<String> = positional.iter().map(|x| self.gen_expr(x, None)).collect();
        for (_, x) in fields { args.push(self.gen_expr(x, None)); }
        args
    }

    fn fail_payload(&mut self, fields: &[(String, Expr)], positional: &[Expr]) -> (Vec<String>, Vec<String>) {
        let names: Vec<String> = fields.iter().map(|(n, _)| n.clone())
            .chain(positional.iter().enumerate().map(|(i, _)| format!("{}", i))).collect();
        let mut args: Vec<String> = Vec::new();
        for (_, x) in fields { args.push(self.gen_expr(x, None)); }
        for x in positional { args.push(self.gen_expr(x, None)); }
        (names, args)
    }

    fn gen_call(&mut self, callee: &Expr, args: &[Arg], expected: Option<&Type>) -> String {
        let arg_exprs: Vec<String> = args.iter().map(|a| self.gen_expr(&a.value, None)).collect();
        if let Expr::Path(parts, cspan) = callee {
            // `var.method(args)` lexed as a dotted path: dispatch as a method
            // when the head names an in-scope variable.
            if parts.len() >= 2 && self.lookup(&parts[0]).is_some() {
                let recv = Expr::Path(vec![parts[0].clone()], cspan.clone());
                let name = parts.last().unwrap().clone();
                return self.gen_method(&recv, &name, args);
            }
            let path = parts.join(".");
            // Enum constructor: `Option.Some(x)`, `Shape.Rect { .. }`
            if parts.len() >= 2 {
                let ename = parts[..parts.len() - 1].join(".");
                let variant = parts.last().unwrap();
                if self.res.enums.contains_key(&ename) {
                    let a = self.enum_ctor_args(Some(&ename), variant, &[], &args.iter().map(|a| a.value.clone()).collect::<Vec<_>>());
                    if let Some((tag, _)) = self.variant_info(Some(&ename), variant) {
                        return format!("b_enum_named({}, {}, {}{})", cquote(variant), tag, a.len(), enum_args(&a));
                    }
                }
            }
            let builtin = match path.as_str() {
                "dbg" => Some(format!("b_dbg({})", arg_exprs.first().cloned().unwrap_or_else(|| "b_unit()".into()))),
                "std.sys.Stdio.write_out" => Some(format!("b_stdio_write_out({})", arg_exprs.first().cloned().unwrap_or_else(|| "b_unit()".into()))),
                "std.sys.Stdio.write_line" => Some(format!("b_stdio_write_line({})", arg_exprs.first().cloned().unwrap_or_else(|| "b_unit()".into()))),
                "std.sys.Fs.read_text" | "std.sys.MemFs.read_text" => Some(format!("b_fs_read_text({})", arg_exprs.first().cloned().unwrap_or_else(|| "b_str(\"\")".into()))),
                "std.sys.Fs.write_text" | "std.sys.write_text" | "std.sys.MemFs.write_text" => Some(format!("b_fs_write_text({}, {})",
                    arg_exprs.first().cloned().unwrap_or_else(|| "b_unit()".into()),
                    arg_exprs.get(1).cloned().unwrap_or_else(|| "b_unit()".into()))),
                "std.num.parse_u64" => Some(format!("b_parse_u64({})", arg_exprs.first().cloned().unwrap_or_else(|| "b_unit()".into()))),
                "std.text.join" => Some(format!("b_text_join({}, {})",
                    arg_exprs.first().cloned().unwrap_or_else(|| "b_vec_empty()".into()),
                    arg_exprs.get(1).cloned().unwrap_or_else(|| "b_str(\"\")".into()))),
                "std.text.show" | "std.text.to_str" => Some(format!("b_text_show({})", arg_exprs.first().cloned().unwrap_or_else(|| "b_unit()".into()))),
                "std.slice.new" => Some(format!("b_vec_filled({}, {})",
                    arg_exprs.first().cloned().unwrap_or_else(|| "b_int(0)".into()),
                    arg_exprs.get(1).cloned().unwrap_or_else(|| "b_unit()".into()))),
                // std.slice free functions (upstream v0.0.29)
                "std.slice.get" => Some(format!("b_vec_get_cloned({}, {})",
                    arg_exprs.first().cloned().unwrap_or_else(|| "b_vec_empty()".into()),
                    arg_exprs.get(1).cloned().unwrap_or_else(|| "b_int(0)".into()))),
                "std.slice.first" => Some(format!("b_vec_first({})", arg_exprs.first().cloned().unwrap_or_else(|| "b_vec_empty()".into()))),
                "std.slice.last" => Some(format!("b_vec_last({})", arg_exprs.first().cloned().unwrap_or_else(|| "b_vec_empty()".into()))),
                "std.slice.count" => Some(format!("b_len(b_vec_filter({}, {}))",
                    arg_exprs.first().cloned().unwrap_or_else(|| "b_vec_empty()".into()),
                    arg_exprs.get(1).cloned().unwrap_or_else(|| "b_unit()".into()))),
                "std.slice.map" => Some(format!("b_vec_map({}, {})",
                    arg_exprs.first().cloned().unwrap_or_else(|| "b_vec_empty()".into()),
                    arg_exprs.get(1).cloned().unwrap_or_else(|| "b_unit()".into()))),
                "std.slice.filter" => Some(format!("b_vec_filter({}, {})",
                    arg_exprs.first().cloned().unwrap_or_else(|| "b_vec_empty()".into()),
                    arg_exprs.get(1).cloned().unwrap_or_else(|| "b_unit()".into()))),
                "std.slice.fold" => Some(format!("b_vec_fold({}, {}, {})",
                    arg_exprs.first().cloned().unwrap_or_else(|| "b_vec_empty()".into()),
                    arg_exprs.get(1).cloned().unwrap_or_else(|| "b_unit()".into()),
                    arg_exprs.get(2).cloned().unwrap_or_else(|| "b_unit()".into()))),
                "std.time.millis" => Some("b_time_millis()".into()),
                "std.tasks.sleep" => Some(format!("b_sleep({})", arg_exprs.first().cloned().unwrap_or_else(|| "b_int(0)".into()))),
                "std.Tape.pick" => Some(format!("b_tape_pick({})", arg_exprs.first().cloned().unwrap_or_else(|| "b_int(1000)".into()))),
                "std.tasks.race" => Some(format!("b_race({}, {})",
                    arg_exprs.first().cloned().unwrap_or_else(|| "b_unit()".into()),
                    arg_exprs.get(1).cloned().unwrap_or_else(|| "b_unit()".into()))),
                _ => None,
            };
            if let Some(b) = builtin { return b; }
            if self.res.fns.contains_key(&path) {
                // Fill omitted trailing arguments from parameter defaults (v0.0.29).
                let defs: Vec<crate::ast::Expr> = self.res.fns.get(&path).map(|info| {
                    info.def.params.iter().skip(arg_exprs.len()).filter_map(|p| p.default.clone()).collect()
                }).unwrap_or_default();
                let mut all = arg_exprs;
                for d in &defs { all.push(self.gen_expr(d, None)); }
                return format!("blood_fn_{}((BVal[]){{{}}}, {})", mangle(&path), all.join(", "), all.len());
            }
            // Unknown service or generic function call: no-op.
            let _ = expected;
            return "b_unit()".into();
        }
        let fnexpr = self.gen_expr(callee, None);
        format!("b_closure_call({}, (BVal[]){{{}}}, {})", fnexpr, arg_exprs.join(", "), arg_exprs.len())
    }

    fn gen_method(&mut self, receiver: &Expr, name: &str, args: &[Arg]) -> String {
        let r = self.gen_expr(receiver, None);
        let arg_exprs: Vec<String> = args.iter().map(|a| self.gen_expr(&a.value, None)).collect();
        let a0 = || arg_exprs.first().cloned().unwrap_or_else(|| "b_unit()".into());
        // User-defined method on a type.
        let rty = self.expr_type(receiver);
        if let Some(tname) = rty.base_name().map(str::to_string) {
            let key = format!("{}.{}", tname, name);
            if self.res.fns.contains_key(&key) {
                let mut all = vec![r];
                all.extend(arg_exprs);
                // Fill omitted trailing arguments from parameter defaults (v0.0.29).
                let defs: Vec<crate::ast::Expr> = self.res.fns.get(&key).map(|info| {
                    info.def.params.iter().skip(all.len()).filter_map(|p| p.default.clone()).collect()
                }).unwrap_or_default();
                for d in &defs { all.push(self.gen_expr(d, None)); }
                return format!("blood_fn_{}((BVal[]){{{}}}, {})", mangle(&key), all.join(", "), all.len());
            }
        }
        match name {
            "len" => format!("b_len({})", r),
            "push" => format!("b_push({}, {})", r, a0()),
            "sort" => format!("b_vec_sort({})", r),
            "retain" => format!("b_vec_retain({}, {})", r, a0()),
            "filter" => format!("b_vec_filter({}, {})", r, a0()),
            "get_cloned" | "get" => format!("b_vec_get_cloned({}, {})", r, a0()),
            "trim" => format!("b_str_trim({})", r),
            "split" => format!("b_str_split({}, {})", r, a0()),
            "is_empty" => format!("b_str_is_empty({})", r),
            "chars" => format!("b_str_chars({})", r),
            "clone" => r,
            "to_u64" | "to_i64" | "to_u" | "to_i" => format!("b_as_int({})", r),
            "to_f64" => format!("b_as_float({})", r),
            "cmp" => format!("b_int(b_cmp({}, {}))", r, a0()),
            "view" | "iter" | "keys_view" | "items_view" | "entries" => format!("b_vec_view({})", r),
            "is_some" => format!("b_option_is_some({})", r),
            "is_none" => format!("b_option_is_none({})", r),
            "unwrap" => format!("b_unwrap({})", r),
            "push_str" => format!("b_str_cat({}, {})", r, a0()),
            "write_out" => format!("b_stdio_write_out({})", r),
            "pick" => format!("b_tape_pick({})", a0()),
            _ => "b_unit()".into(),
        }
    }

    /// Best-effort static type of an expression for method dispatch.
    fn expr_type(&self, e: &Expr) -> Type {
        match e {
            Expr::Path(parts, _) if parts.len() == 1 => {
                for s in self.scopes.iter().rev() {
                    if let Some(_) = s.get(&parts[0]) { return Type::Infer; }
                }
                Type::Named(parts[0].clone())
            }
            Expr::StructLit { path, .. } => Type::Named(path.join(".")),
            Expr::EnumCtor { path, .. } => Type::Named(path.join(".")),
            Expr::Array(_, _) => Type::Generic("Vec".into(), vec![]),
            Expr::Str { .. } => Type::Named("str".into()),
            Expr::Int { .. } => Type::Named("u64".into()),
            Expr::Float { .. } => Type::Named("f64".into()),
            Expr::Bool(..) => Type::Named("bool".into()),
            Expr::Call { callee, .. } => {
                if let Expr::Path(parts, _) = callee.as_ref() {
                    let n = parts.join(".");
                    if let Some(f) = self.res.fns.get(&n) { return f.def.ret.clone(); }
                }
                Type::Infer
            }
            Expr::Method { receiver, name, .. } => {
                if let Some(tname) = self.expr_type(receiver).base_name().map(str::to_string) {
                    let key = format!("{}.{}", tname, name);
                    if let Some(f) = self.res.fns.get(&key) { return f.def.ret.clone(); }
                }
                Type::Infer
            }
            Expr::Field { base, name, .. } => {
                let bt = self.expr_type(base);
                self.res.lookup_field_type(&bt, name).unwrap_or(Type::Infer)
            }
            _ => Type::Infer,
        }
    }

    fn gen_pattern(&mut self, scrut: &str, pat: &Pat) -> (String, Vec<String>) {
        match pat {
            Pat::Wildcard(_) => ("true".into(), vec![]),
            Pat::Bind(name, _) => {
                let cv = self.declare(name);
                self.bind(name, cv.clone());
                ("true".into(), vec![format!("{} = {};", cv, scrut)])
            }
            Pat::Int(n, _) => (format!("b_eq({}, b_int({}LL))", scrut, *n as i64), vec![]),
            Pat::Bool(b, _) => (format!("b_eq({}, b_bool({}))", scrut, if *b { "true" } else { "false" }), vec![]),
            Pat::Str(s, _) => (format!("b_eq({}, b_str({}))", scrut, cquote(s)), vec![]),
            Pat::Variant { variant, fields, positional, .. } => {
                let mut cond = format!("strcmp(b_variant_name({}), {}) == 0", scrut, cquote(variant));
                let mut binds = Vec::new();
                for (i, p) in positional.iter().enumerate() {
                    let t = self.fresh();
                    binds.push(format!("BVal {} = b_field({}, {});", t, scrut, i));
                    let (c, b) = self.gen_pattern(&t, p);
                    cond = format!("({}) && ({})", cond, c);
                    binds.extend(b);
                }
                for (fname, p) in fields {
                    let t = self.fresh();
                    binds.push(format!("BVal {} = b_enum_field({}, {});", t, scrut, cquote(fname)));
                    let (c, b) = self.gen_pattern(&t, p);
                    cond = format!("({}) && ({})", cond, c);
                    binds.extend(b);
                }
                (cond, binds)
            }
            Pat::Struct { fields, .. } => {
                let mut cond = "true".to_string();
                let mut binds = Vec::new();
                for (fname, p) in fields {
                    let t = self.fresh();
                    binds.push(format!("BVal {} = b_field_by_name({}, {});", t, scrut, cquote(fname)));
                    let (c, b) = self.gen_pattern(&t, p);
                    cond = format!("({}) && ({})", cond, c);
                    binds.extend(b);
                }
                (cond, binds)
            }
            Pat::Tuple(pats, _) => {
                let mut cond = "true".to_string();
                let mut binds = Vec::new();
                for (i, p) in pats.iter().enumerate() {
                    let t = self.fresh();
                    binds.push(format!("BVal {} = b_field({}, {});", t, scrut, i));
                    let (c, b) = self.gen_pattern(&t, p);
                    cond = format!("({}) && ({})", cond, c);
                    binds.extend(b);
                }
                (cond, binds)
            }
            Pat::Or(pats, _) => {
                let mut conds = Vec::new();
                let mut binds = Vec::new();
                for p in pats {
                    let (c, b) = self.gen_pattern(scrut, p);
                    conds.push(c);
                    if binds.is_empty() { binds = b; }
                }
                (format!("({})", conds.join(" || ")), binds)
            }
        }
    }

    fn gen_match(&mut self, scrutinee: &Expr, arms: &[MatchArm], expected: Option<&Type>) -> String {
        let t = self.fresh();
        let scrut = self.gen_expr(scrutinee, None);
        let mut code = format!("BVal {} = {};\nBVal _m = b_unit();\n", t, scrut);
        for arm in arms {
            self.push_scope();
            let (mut cond, binds) = self.gen_pattern(&t, &arm.pat);
            if let Some(g) = &arm.guard {
                cond = format!("({}) && b_truthy({})", cond, self.gen_expr(g, None));
            }
            let body = self.gen_expr(&arm.body, expected);
            self.pop_scope();
            code.push_str(&format!("if ({}) {{\n{}\n_m = {};\n}} ", cond, indent(&binds.join("\n"), 2), body));
            code.push_str("else ");
        }
        code.push_str("{ b_error_set(\"match_failed\", b_str(\"no matching arm\")); }\n_m;");
        format!("({{ {} }})", indent(&code, 2))
    }

    fn gen_catch(&mut self, expr: &Expr, arms: &[CatchArm]) -> String {
        let t = self.fresh();
        let e = self.gen_expr(expr, None);
        let mut code = format!("BVal {} = {};\nBVal _c = {};\n", t, e, t);
        code.push_str("if (b_has_error) {\n  BVal _tag = b_error_tag();\n  BVal _pay = b_error_payload();\n  b_has_error = false;\n");
        for arm in arms {
            self.push_scope();
            let cond = if arm.variant == ["_"] {
                "true".to_string()
            } else {
                let tag = arm.variant.last().cloned().unwrap_or_default();
                format!("b_eq(_tag, b_str({}))", cquote(&tag))
            };
            let mut binds = Vec::new();
            for f in &arm.fields {
                let cv = self.declare(f);
                self.bind(f, cv.clone());
                binds.push(format!("{} = b_field_by_name(_pay, {});", cv, cquote(f)));
            }
            let guard = arm.guard.as_ref().map(|g| format!(" && b_truthy({})", self.gen_expr(g, None))).unwrap_or_default();
            let body = self.gen_expr(&arm.body, None);
            self.pop_scope();
            code.push_str(&format!("if ({}{}) {{\n{}\n_c = {};\n}} else ", cond, guard, indent(&binds.join("\n"), 2), body));
        }
        code.push_str("{ b_has_error = true; }\n}\n_c;");
        format!("({{ {} }})", indent(&code, 2))
    }

    fn gen_loop(&mut self, state: &[LoopState], body: &Block) -> String {
        let mut st = Vec::new();
        let mut init = Vec::new();
        for s in state {
            let cv = self.declare(&s.name);
            let e = self.gen_expr(&s.init, None);
            init.push(format!("{} = {}; B_CHECK_ERR", cv, e));
            self.bind(&s.name, cv.clone());
            st.push((s.name.clone(), cv));
        }
        self.push_scope();
        self.loop_state.push(st);
        let lr = format!("_lr{}", self.tmp);
        self.tmp += 1;
        self.loop_results.push(lr.clone());
        let body_code = self.gen_block_into(body, &lr);
        self.loop_state.pop();
        self.loop_results.pop();
        self.pop_scope();
        format!("({{ BVal _r = b_unit(); BVal {} = b_unit();\n{}\nfor (;;) {{\n{}\nB_CHECK_ERR\n}}\n_r = {};\n_r; }})",
            lr, indent(&init.join("\n"), 2), indent(&body_code, 4), lr)
    }

    fn gen_for(&mut self, binding: &str, iterable: &Expr, body: &Block) -> String {
        self.push_scope();
        let cv = self.declare(binding);
        self.bind(binding, cv.clone());
        let body_code = self.gen_block_into(body, "_r");
        self.pop_scope();
        let it_t = self.fresh();
        let iter = self.gen_expr(iterable, None);
        let code = match iterable {
            Expr::Range { start, end, inclusive, .. } => {
                let s = self.fresh();
                let e = self.fresh();
                let cnt = self.fresh();
                let start_c = self.gen_expr(start.as_ref(), None);
                let end_c = self.gen_expr(end.as_ref(), None);
                if *inclusive {
                    // Inclusive `..=` rewritten as a guarded exclusive loop so `cnt++`
                    // can never overflow at INT64_MAX (UB) and `continue` stays safe.
                    format!("BVal {s} = {start_c};\nBVal {e} = {end_c};\nBVal {it_t} = b_unit();\nfor (int64_t {cnt} = ({s}.kind == BV_INT ? {s}.as.i : 0); {cnt} < ({e}.kind == BV_INT ? ({e}.as.i == INT64_MAX ? INT64_MAX : {e}.as.i + 1) : 0); {cnt}++) {{\n{cv} = b_int({cnt});\n{body}\n}}",
                        it_t = it_t, cnt = cnt, cv = cv, body = indent(&body_code, 2))
                } else {
                    format!("BVal {s} = {start_c};\nBVal {e} = {end_c};\nBVal {it_t} = b_unit();\nfor (int64_t {cnt} = ({s}.kind == BV_INT ? {s}.as.i : 0); {cnt} < ({e}.kind == BV_INT ? {e}.as.i : 0); {cnt}++) {{\n{cv} = b_int({cnt});\n{body}\n}}",
                        it_t = it_t, cnt = cnt, cv = cv, body = indent(&body_code, 2))
                }
            }
            _ => {
                let idx = self.fresh();
                let iter_v = self.fresh();
                format!("BVal {iter_v} = {iter}; B_CHECK_ERR\nBVal {it_t} = b_unit();\nif ({iter_v}.kind == BV_VEC) {{ for (size_t {idx} = 0; {idx} < {iter_v}.as.v->len; {idx}++) {{\n{cv} = {iter_v}.as.v->items[{idx}];\n{body}\n}} }} else if ({iter_v}.kind == BV_STR) {{ for (size_t {idx} = 0; {idx} < {iter_v}.as.s->len; {idx}++) {{\n{cv} = b_str_n({iter_v}.as.s->ptr + {idx}, 1);\n{body}\n}} }}",
                    iter_v = iter_v, iter = iter, it_t = it_t, idx = idx, cv = cv, body = indent(&body_code, 6))
            }
        };
        format!("({{ {} {}; }})", indent(&code, 2), it_t)
    }

    fn gen_closure(&mut self, params: &[Param], body: &Expr) -> String {
        // Find free variables captured from enclosing scopes.
        let mut names = HashSet::new();
        collect_idents(body, &mut names);
        let param_names: HashSet<String> = params.iter().map(|p| p.name.clone()).collect();
        let captures: Vec<(String, String)> = names.into_iter()
            .filter(|n| !param_names.contains(n))
            .filter_map(|n| self.lookup(&n).map(|cv| (n, cv)))
            .collect();

        let id = self.closure_id;
        self.closure_id += 1;
        let fname = format!("blood_closure_{}", id);

        // Save enclosing codegen state and generate the closure body with fresh scopes.
        let saved_decls = std::mem::take(&mut self.var_decls);
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_tmp = self.tmp;
        let saved_loop = std::mem::take(&mut self.loop_state);
        let saved_lres = std::mem::take(&mut self.loop_results);
        self.scopes.push(HashMap::new());
        self.tmp = 0;
        // Bind captures first (params may shadow them), then params.
        for (n, cv) in &captures {
            self.bind(n, cv.clone());
        }
        for p in params.iter() {
            let cv = format!("v_{}_{}", mangle(&p.name), self.decl_counter);
            self.decl_counter += 1;
            self.bind(&p.name, cv);
        }
        let body_code = self.gen_expr(body, None);
        let decls = std::mem::take(&mut self.var_decls);
        let mut fn_code = format!("static BVal {}(BVal *args, size_t nargs, BVal *env) {{\n", fname);
        fn_code.push_str("    (void)args; (void)nargs; (void)env;\n");
        for d in &decls { fn_code.push_str(&format!("    {}\n", d)); }
        for (i, p) in params.iter().enumerate() {
            let cv = self.lookup(&p.name).unwrap();
            fn_code.push_str(&format!("    BVal {} = nargs > {} ? args[{}] : b_unit();\n", cv, i, i));
        }
        for (i, (n, cv)) in captures.iter().enumerate() {
            fn_code.push_str(&format!("    BVal {} = env[{}]; /* capture {} */\n", cv, i, n));
        }
        fn_code.push_str(&format!("    return {};\n}}\n", body_code));
        self.closures.push(fn_code);

        self.var_decls = saved_decls;
        self.scopes = saved_scopes;
        self.tmp = saved_tmp;
        self.loop_state = saved_loop;
        self.loop_results = saved_lres;

        if captures.is_empty() {
            format!("b_closure({}, NULL, 0)", fname)
        } else {
            let cap_cvs: Vec<String> = captures.iter().map(|(_, cv)| cv.clone()).collect();
            format!("b_closure({}, (BVal[]){{{}}}, {})", fname, cap_cvs.join(", "), captures.len())
        }
    }

    fn gen_provide(&mut self, services: &[String], body: &Block) -> String {
        let body_code = self.gen_block_into(body, "_r");
        let mut saved = Vec::new();
        let mut setup = Vec::new();
        let mut restore = Vec::new();
        for s in services {
            match s.as_str() {
                "std.sys.MemFs" => {
                    saved.push("int _save_memfs = b_memfs_active;");
                    setup.push("b_memfs_active = true;");
                    restore.push("b_memfs_active = _save_memfs;");
                }
                "std.tasks.Tasks.Deterministic" => {
                    saved.push("int _save_det = b_deterministic;");
                    setup.push("b_deterministic = true;");
                    restore.push("b_deterministic = _save_det;");
                }
                _ => {}
            }
        }
        format!("({{ {} {} BVal _r = b_unit();\n{}\n{} _r; }})",
            saved.join(" "), setup.join(" "), indent(&body_code, 2), restore.join(" "))
    }
}

fn indent(s: &str, n: usize) -> String {
    let pad = " ".repeat(n);
    s.lines().map(|l| format!("{}{}", pad, l)).collect::<Vec<_>>().join("\n")
}

fn span_line(span: &Span) -> u32 { span.line as u32 }

fn enum_args(args: &[String]) -> String {
    if args.is_empty() { String::new() } else { format!(", {}", args.join(", ")) }
}

fn escape_c(s: &str) -> String { cquote(s).trim_matches('"').to_string() }

fn collect_idents(e: &Expr, out: &mut HashSet<String>) {
    match e {
        Expr::Path(parts, _) if parts.len() == 1 => { out.insert(parts[0].clone()); }
        Expr::Int { .. } | Expr::Float { .. } | Expr::Bool(..) | Expr::Str { .. } | Expr::Unit(..)
        | Expr::Path(..) => {}
        Expr::Call { callee, args, .. } => { collect_idents(callee, out); for a in args { collect_idents(&a.value, out); } }
        Expr::Method { receiver, args, .. } => { collect_idents(receiver, out); for a in args { collect_idents(&a.value, out); } }
        Expr::Field { base, .. } => collect_idents(base, out),
        Expr::Index { base, index, .. } => { collect_idents(base, out); collect_idents(index, out); }
        Expr::StructLit { fields, spread, .. } => {
            for (_, x) in fields { collect_idents(x, out); }
            if let Some(s) = spread { collect_idents(s, out); }
        }
        Expr::EnumCtor { fields, positional, .. } => {
            for (_, x) in fields { collect_idents(x, out); }
            for x in positional { collect_idents(x, out); }
        }
        Expr::Unary { expr, .. } | Expr::Propagate { expr, .. } => collect_idents(expr, out),
        Expr::Binary { lhs, rhs, .. } | Expr::Default { expr: lhs, fallback: rhs, .. } => {
            collect_idents(lhs, out); collect_idents(rhs, out);
        }
        Expr::Range { start, end, .. } => { collect_idents(start, out); collect_idents(end, out); }
        Expr::Is { expr, .. } => collect_idents(expr, out),
        Expr::Catch { expr, arms, .. } => {
            collect_idents(expr, out);
            for a in arms { collect_idents(&a.body, out); }
        }
        Expr::If { cond, then, else_, .. } => {
            collect_idents(cond, out);
            collect_stmts(&then.stmts, out);
            if let Some(t) = &then.tail { collect_idents(t, out); }
            if let Some(e) = else_ { collect_idents(e, out); }
        }
        Expr::Match { scrutinee, arms, .. } => {
            collect_idents(scrutinee, out);
            for a in arms { collect_idents(&a.body, out); }
        }
        Expr::Loop { state, body, .. } => {
            for s in state { collect_idents(&s.init, out); }
            collect_stmts(&body.stmts, out);
            if let Some(t) = &body.tail { collect_idents(t, out); }
        }
        Expr::For { iterable, body, .. } => {
            collect_idents(iterable, out);
            collect_stmts(&body.stmts, out);
            if let Some(t) = &body.tail { collect_idents(t, out); }
        }
        Expr::Closure { body, .. } => collect_idents(body, out),
        Expr::Provide { body, .. } => {
            collect_stmts(&body.stmts, out);
            if let Some(t) = &body.tail { collect_idents(t, out); }
        }
        Expr::Fail { fields, positional, .. } => {
            for (_, x) in fields { collect_idents(x, out); }
            for x in positional { collect_idents(x, out); }
        }
        Expr::Assert { expr, .. } => collect_idents(expr, out),
        Expr::Tuple(items, _) | Expr::Array(items, _) => for x in items { collect_idents(x, out); },
        Expr::Block(b, _) => {
            collect_stmts(&b.stmts, out);
            if let Some(t) = &b.tail { collect_idents(t, out); }
        }
    }
}

fn collect_stmts(stmts: &[Stmt], out: &mut HashSet<String>) {
    for s in stmts {
        match s {
            Stmt::Let { value, .. } => collect_idents(value, out),
            Stmt::Assign { target, value, .. } => { collect_idents(target, out); collect_idents(value, out); }
            Stmt::Expr(e) | Stmt::Defer(e, _) => collect_idents(e, out),
            Stmt::Return(Some(e), _) | Stmt::Break(Some(e), _) => collect_idents(e, out),
            Stmt::Continue(args, _) => for a in args { collect_idents(a, out); }
            _ => {}
        }
    }
}
