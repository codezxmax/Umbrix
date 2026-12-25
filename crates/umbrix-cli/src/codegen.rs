use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;
use umbrix_ast::visit::prune_unused_acts;
use umbrix_ast::{
    AssignTarget, BinaryOp, Expr, ExprKind, MatchPattern, Program, Stmt, StmtKind, TemplatePart,
    Type, UnaryOp,
};

const HINT: &str = "Usa 'umbrix run' para ejecutarlo o 'umbrix bundle' para distribuirlo.";

fn unsupported(what: &str) -> String {
    format!("'umbrix build' aún no admite {}. {}", what, HINT)
}

/// Compiles a flattened program (see `Project::flatten`) with rustc.
pub fn build_native_exe(program: &Program, output_path: &Path) -> Result<(), String> {
    let rs_code = emit_rust_program(&prune_unused_acts(program))?;
    // Unique name: two builds at the same time must not overwrite each other.
    let id = umbrix_eval::native_crypto::uuid_v4()?;
    let tmp_dir = std::env::temp_dir().join(format!("umbrix_build_{}", id));
    fs::create_dir(&tmp_dir)
        .map_err(|e| format!("No se pudo crear la carpeta temporal: {}", e))?;
    let tmp_rs = tmp_dir.join("main.rs");
    let result = compile_with_rustc(&tmp_rs, &rs_code, output_path);
    let _ = fs::remove_dir_all(&tmp_dir);
    result
}

fn compile_with_rustc(tmp_rs: &Path, rs_code: &str, output_path: &Path) -> Result<(), String> {
    fs::write(tmp_rs, rs_code)
        .map_err(|e| format!("No se pudo escribir el archivo intermedio: {}", e))?;

    let status = Command::new("rustc")
        .arg("-C")
        .arg("opt-level=3")
        .arg("-A")
        .arg("warnings")
        .arg("--edition=2021")
        .arg(tmp_rs)
        .arg("-o")
        .arg(output_path)
        .output()
        .map_err(|e| format!("No se pudo invocar 'rustc' para compilar nativamente: {}", e))?;

    if !status.status.success() {
        let stderr = String::from_utf8_lossy(&status.stderr);
        return Err(format!(
            "Este programa usa algo que 'umbrix build' todavía no sabe compilar. {}\n\nDetalle de rustc:\n{}",
            HINT, stderr
        ));
    }

    Ok(())
}

thread_local! {
    /// Default values of each act, by position, already translated.
    static DEFAULTS: RefCell<HashMap<String, Vec<Option<String>>>> = RefCell::default();
    static ENUMS: RefCell<HashSet<String>> = RefCell::default();
}

/// Collects what calls and field accesses need to know about the declarations.
fn collect_declarations(program: &Program) -> Result<(), String> {
    ENUMS.with_borrow_mut(|enums| {
        enums.clear();
        enums.extend(program.stmts.iter().filter_map(|s| match &s.kind {
            StmtKind::EnumDecl { name, .. } => Some(name.clone()),
            _ => None,
        }));
    });
    DEFAULTS.with_borrow_mut(HashMap::clear);
    for stmt in &program.stmts {
        if let StmtKind::ActDecl { name, params, .. } = &stmt.kind {
            let values: Result<Vec<Option<String>>, String> = params
                .iter()
                .map(|p| p.default.as_ref().map(emit_expr).transpose())
                .collect();
            let values = values?;
            DEFAULTS.with_borrow_mut(|d| d.insert(name.clone(), values));
        }
    }
    Ok(())
}

fn emit_rust_program(program: &Program) -> Result<String, String> {
    collect_declarations(program)?;
    let mut defs = String::new();
    let mut main_body = String::new();

    for stmt in &program.stmts {
        match &stmt.kind {
            StmtKind::ActDecl { .. } | StmtKind::ShapeDecl { .. } | StmtKind::EnumDecl { .. } => {
                defs.push_str(&emit_stmt(stmt, 0)?);
                defs.push('\n');
            }
            _ => {
                main_body.push_str(&emit_stmt(stmt, 1)?);
            }
        }
    }

    Ok(format!(
        r#"// Generado automáticamente por Umbrix Native Compiler v0.2 (umbrix build)
use std::collections::HashMap;
use std::thread;

fn __umbrix_text<T: std::fmt::Display>(v: T) -> String {{ format!("{{}}", v) }}
fn __umbrix_say<T: std::fmt::Display>(v: T) {{ println!("{{}}", v); }}
fn __umbrix_map<T, U, F: Fn(T) -> U>(v: Vec<T>, f: F) -> Vec<U> {{ v.into_iter().map(f).collect() }}
fn __umbrix_filter<T, F: Fn(&T) -> bool>(v: Vec<T>, f: F) -> Vec<T> {{ v.into_iter().filter(f).collect() }}
fn __umbrix_sum(v: Vec<i64>) -> i64 {{ v.into_iter().sum() }}

{defs}
fn main() {{
    let mut __umbrix_threads: Vec<thread::JoinHandle<()>> = Vec::new();
{main_body}    for h in __umbrix_threads {{ let _ = h.join(); }}
}}
"#,
        defs = defs,
        main_body = main_body
    ))
}

fn indent(level: usize) -> String {
    "    ".repeat(level)
}

fn rust_type(ty: &Option<Type>) -> String {
    match ty {
        Some(Type::Int) => "i64".into(),
        Some(Type::Float) => "f64".into(),
        Some(Type::Bool) => "bool".into(),
        Some(Type::Text) => "String".into(),
        Some(Type::Void) => "()".into(),
        Some(Type::List(inner)) => format!("Vec<{}>", rust_type(&Some((**inner).clone()))),
        Some(Type::Shape(name)) => name.clone(),
        _ => "i64".into(),
    }
}

fn emit_stmt(stmt: &Stmt, level: usize) -> Result<String, String> {
    let ind = indent(level);
    match &stmt.kind {
        StmtKind::Binding {
            name,
            mutable,
            ty,
            value,
        } => {
            let mut_kw = if *mutable { "mut " } else { "" };
            let ty_ann = ty
                .as_ref()
                .map(|t| format!(": {}", rust_type(&Some(t.clone()))))
                .unwrap_or_default();
            Ok(format!(
                "{}let {}{}{} = {};\n",
                ind,
                mut_kw,
                name,
                ty_ann,
                emit_expr(value)?
            ))
        }
        StmtKind::Assign { target, value } => match target {
            AssignTarget::Ident { name, .. } => {
                Ok(format!("{}{} = {};\n", ind, name, emit_expr(value)?))
            }
            AssignTarget::Index { object, index, .. } => Ok(format!(
                "{}{}[({}) as usize] = {};\n",
                ind,
                emit_expr(object)?,
                emit_expr(index)?,
                emit_expr(value)?
            )),
            AssignTarget::Field { object, field, .. } => Ok(format!(
                "{}{}.{} = {};\n",
                ind,
                emit_expr(object)?,
                field,
                emit_expr(value)?
            )),
        },
        StmtKind::ShapeDecl {
            name,
            fields,
            methods,
        } => {
            if !methods.is_empty() {
                return Err(unsupported("estructuras con métodos"));
            }
            let mut out = format!("#[derive(Debug, Clone)]\nstruct {} {{\n", name);
            for f in fields {
                out.push_str(&format!("    {}: {},\n", f.name, rust_type(&f.ty)));
            }
            out.push_str("}\n");
            Ok(out)
        }
        StmtKind::ActDecl {
            name,
            params,
            return_type,
            body,
        } => {
            let p_str: Vec<String> = params
                .iter()
                .map(|p| format!("{}: {}", p.name, rust_type(&p.ty)))
                .collect();
            let ret_str = return_type
                .as_ref()
                .map(|t| format!(" -> {}", rust_type(&Some(t.clone()))))
                .unwrap_or_default();
            let mut body_str = String::new();
            for s in body {
                body_str.push_str(&emit_stmt(s, level + 1)?);
            }
            Ok(format!(
                "{}fn {}({}){} {{\n{}{}}}\n",
                ind,
                name,
                p_str.join(", "),
                ret_str,
                body_str,
                ind
            ))
        }
        StmtKind::Spawn { body } => {
            let mut out = format!("{}__umbrix_threads.push(thread::spawn(move || {{\n", ind);
            for s in body {
                out.push_str(&emit_stmt(s, level + 1)?);
            }
            out.push_str(&format!("{}}}));\n", ind));
            Ok(out)
        }
        StmtKind::Give(expr) => match expr {
            Some(e) => Ok(format!("{}return {};\n", ind, emit_expr(e)?)),
            None => Ok(format!("{}return;\n", ind)),
        },
        StmtKind::Say(expr) => Ok(format!("{}println!(\"{{}}\", {});\n", ind, emit_expr(expr)?)),
        StmtKind::When {
            condition,
            then_branch,
            else_branch,
        } => {
            let mut out = format!("{}if {} {{\n", ind, emit_expr(condition)?);
            for s in then_branch {
                out.push_str(&emit_stmt(s, level + 1)?);
            }
            if let Some(else_stmts) = else_branch {
                out.push_str(&format!("{}}} else {{\n", ind));
                for s in else_stmts {
                    out.push_str(&emit_stmt(s, level + 1)?);
                }
            }
            out.push_str(&format!("{}}}\n", ind));
            Ok(out)
        }
        StmtKind::Match { subject, arms } => {
            // An if/else chain: Rust patterns cannot hold texts or computed values.
            let mut out = format!("{}{{ let __umbrix_m = {};\n", ind, emit_expr(subject)?);
            let mut keyword = "if";
            for arm in arms {
                match &arm.pattern {
                    MatchPattern::Expr(e) => out.push_str(&format!(
                        "{}{} __umbrix_m == {} {{\n",
                        ind,
                        keyword,
                        emit_expr(e)?
                    )),
                    MatchPattern::Wildcard if keyword == "if" => {
                        out.push_str(&format!("{}{{\n", ind))
                    }
                    MatchPattern::Wildcard => out.push_str(&format!("{}else {{\n", ind)),
                }
                for s in &arm.body {
                    out.push_str(&emit_stmt(s, level + 1)?);
                }
                out.push_str(&format!("{}}}\n", ind));
                keyword = "else if";
                if matches!(arm.pattern, MatchPattern::Wildcard) {
                    break;
                }
            }
            out.push_str(&format!("{}}}\n", ind));
            Ok(out)
        }
        StmtKind::LoopTimes { count, body } => {
            let mut out = format!("{}for _ in 0..({}) {{\n", ind, emit_expr(count)?);
            for s in body {
                out.push_str(&emit_stmt(s, level + 1)?);
            }
            out.push_str(&format!("{}}}\n", ind));
            Ok(out)
        }
        StmtKind::LoopWhile { condition, body } => {
            let mut out = format!("{}while {} {{\n", ind, emit_expr(condition)?);
            for s in body {
                out.push_str(&emit_stmt(s, level + 1)?);
            }
            out.push_str(&format!("{}}}\n", ind));
            Ok(out)
        }
        StmtKind::LoopIn {
            value_var: Some(_), ..
        } => Err(unsupported("'bucle clave, valor en'")),
        StmtKind::LoopIn {
            var,
            value_var: None,
            iterable,
            body,
        } => {
            let mut out = format!("{}for {} in {} {{\n", ind, var, emit_expr(iterable)?);
            for s in body {
                out.push_str(&emit_stmt(s, level + 1)?);
            }
            out.push_str(&format!("{}}}\n", ind));
            Ok(out)
        }
        StmtKind::Stop => Ok(format!("{}break;\n", ind)),
        StmtKind::Skip => Ok(format!("{}continue;\n", ind)),
        StmtKind::ExprStmt(expr) => Ok(format!("{}{};\n", ind, emit_expr(expr)?)),
        StmtKind::EnumDecl { name, variants } => {
            let arms: String = variants
                .iter()
                .map(|v| format!("Self::{} => {:?}, ", v, v))
                .collect();
            Ok(format!(
                "#[derive(Debug, Clone, Copy, PartialEq)]\nenum {name} {{ {} }}\nimpl std::fmt::Display for {name} {{\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {{ f.write_str(match self {{ {arms}}}) }}\n}}\n",
                variants.join(", ")
            ))
        }
        StmtKind::Use { .. } => Err(unsupported("'use' dentro de un bloque")),
        StmtKind::DestructureMap { .. } | StmtKind::DestructureList { .. } => {
            Err(unsupported("la desestructuración"))
        }
    }
}

fn emit_expr(expr: &Expr) -> Result<String, String> {
    match &expr.kind {
        ExprKind::Int(v) => Ok(format!("{}i64", v)),
        ExprKind::Float(v) => Ok(format!("{:?}f64", v)),
        ExprKind::Bool(b) => Ok(b.to_string()),
        ExprKind::Text(s) => Ok(format!("{:?}.to_string()", s)),
        ExprKind::Template(parts) => {
            let mut fmt_str = String::new();
            let mut args = Vec::new();
            for p in parts {
                match p {
                    TemplatePart::Literal(s) => {
                        fmt_str.push_str(&s.replace('{', "{{").replace('}', "}}"));
                    }
                    TemplatePart::Expr(e) => {
                        fmt_str.push_str("{}");
                        args.push(emit_expr(e)?);
                    }
                }
            }
            if args.is_empty() {
                Ok(format!("{:?}.to_string()", fmt_str))
            } else {
                Ok(format!("format!({:?}, {})", fmt_str, args.join(", ")))
            }
        }
        ExprKind::Ident(name) => Ok(name.clone()),
        ExprKind::List(items) => {
            let mut out = Vec::new();
            for it in items {
                out.push(emit_expr(it)?);
            }
            Ok(format!("vec![{}]", out.join(", ")))
        }
        ExprKind::Map(entries) => {
            let mut parts = Vec::new();
            for (k, v) in entries {
                parts.push(format!("({:?}.to_string(), {})", k, emit_expr(v)?));
            }
            Ok(format!("HashMap::from([{}])", parts.join(", ")))
        }
        ExprKind::Lambda { params, body } => {
            Ok(format!("|{}| {}", params.join(", "), emit_expr(body)?))
        }
        ExprKind::ShapeInit { name, fields } => {
            let mut parts = Vec::new();
            for (fname, fval) in fields {
                parts.push(format!("{}: {}", fname, emit_expr(fval)?));
            }
            Ok(format!("{} {{ {} }}", name, parts.join(", ")))
        }
        ExprKind::FieldAccess { object, field } => {
            if let ExprKind::Ident(set) = &object.kind {
                if ENUMS.with_borrow(|e| e.contains(set)) {
                    return Ok(format!("{}::{}", set, field));
                }
            }
            Ok(format!("{}.{}", emit_expr(object)?, field))
        }
        ExprKind::Grouping(inner) => Ok(format!("({})", emit_expr(inner)?)),
        ExprKind::Unary { op, operand } => match op {
            UnaryOp::Neg => Ok(format!("(-({}))", emit_expr(operand)?)),
            UnaryOp::Not => Ok(format!("(!({}))", emit_expr(operand)?)),
        },
        ExprKind::Binary { left, op, right } => {
            let l = emit_expr(left)?;
            let r = emit_expr(right)?;
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
                BinaryOp::Eq => "==",
                BinaryOp::Neq => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::Lte => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Gte => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
                BinaryOp::Range => return Ok(format!("(({})..({}))", l, r)),
            };
            Ok(format!("({} {} {})", l, op_str, r))
        }
        ExprKind::Call { callee, args } => {
            let mut a_str = Vec::new();
            for a in args {
                let mut arg = emit_expr(a)?;
                // Passing a variable must not consume it, as Rust would by default.
                if matches!(a.kind, ExprKind::Ident(_)) {
                    arg.push_str(".clone()");
                }
                a_str.push(arg);
            }
            if let ExprKind::Ident(name) = &callee.kind {
                // Rust has no default values: complete the call with them.
                DEFAULTS.with_borrow(|defaults| {
                    if let Some(params) = defaults.get(name) {
                        a_str.extend(params.iter().skip(a_str.len()).flatten().cloned());
                    }
                });
                match name.as_str() {
                    "say" => return Ok(format!("__umbrix_say({})", a_str.join(", "))),
                    "text" => return Ok(format!("__umbrix_text({})", a_str.join(", "))),
                    "map" => return Ok(format!("__umbrix_map({})", a_str.join(", "))),
                    "filter" => return Ok(format!("__umbrix_filter({})", a_str.join(", "))),
                    "sum" => return Ok(format!("__umbrix_sum({})", a_str.join(", "))),
                    _ => {}
                }
            }
            Ok(format!("{}({})", emit_expr(callee)?, a_str.join(", ")))
        }
        ExprKind::Index { object, index } => {
            Ok(format!("{}[({}) as usize]", emit_expr(object)?, emit_expr(index)?))
        }
        ExprKind::If {
            condition,
            then_value,
            else_value,
        } => Ok(format!(
            "(if {} {{ {} }} else {{ {} }})",
            emit_expr(condition)?,
            emit_expr(then_value)?,
            emit_expr(else_value)?
        )),
        ExprKind::Match { subject, arms } => {
            let mut out = format!("{{ let __umbrix_m = {}; ", emit_expr(subject)?);
            let mut open = true;
            for (pattern, value) in arms {
                let value = emit_expr(value)?;
                match pattern {
                    MatchPattern::Expr(p) => out.push_str(&format!(
                        "if __umbrix_m == {} {{ {} }} else ",
                        emit_expr(p)?,
                        value
                    )),
                    MatchPattern::Wildcard => {
                        out.push_str(&format!("{{ {} }}", value));
                        open = false;
                        break;
                    }
                }
            }
            if open {
                out.push_str("{ panic!(\"Ningún caso de 'match' coincide\") }");
            }
            out.push_str(" }");
            Ok(out)
        }
        ExprKind::Spawn { .. } => Err(unsupported("'paralelo' usado como valor")),
        ExprKind::Rescue { .. } => Err(unsupported("el rescate de errores ('or', 'si_falla', '??')")),
        ExprKind::Bridge { .. } => Err(unsupported("los puentes ('bridge')")),
        ExprKind::Placeholder => Err(unsupported("el comodín '_' fuera de un pipeline")),
    }
}
