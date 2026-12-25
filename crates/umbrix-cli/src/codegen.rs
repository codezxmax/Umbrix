use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use umbrix_ast::{
    AssignTarget, BinaryOp, Expr, ExprKind, MatchPattern, Program, Stmt, StmtKind, TemplatePart,
    Type, UnaryOp,
};
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;

/// Expands `use "./file.urx"` statements recursively so `umbrix build` and `umbrix vm`
/// work seamlessly on multi-file Umbrix projects.
pub fn expand_uses(program: &Program, base_dir: &Path) -> Result<Program, String> {
    let mut visited = HashSet::new();
    let mut out = Vec::new();
    expand_stmts(&program.stmts, base_dir, &mut visited, &mut out)?;
    Ok(Program { stmts: out })
}

fn expand_stmts(
    stmts: &[Stmt],
    base_dir: &Path,
    visited: &mut HashSet<PathBuf>,
    out: &mut Vec<Stmt>,
) -> Result<(), String> {
    for stmt in stmts {
        if let StmtKind::Use { path } = &stmt.kind {
            let mut target = if path.starts_with("std/") {
                PathBuf::from(path)
            } else {
                base_dir.join(path)
            };
            if target.extension().is_none() {
                target.set_extension("urx");
            }
            let canonical = target.canonicalize().unwrap_or(target);
            if visited.contains(&canonical) {
                continue;
            }
            visited.insert(canonical.clone());

            let src = fs::read_to_string(&canonical)
                .map_err(|e| format!("No se pudo leer el módulo '{}': {}", path, e))?;
            let tokens = Lexer::tokenize(&src)
                .map_err(|errs| errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n"))?;
            let sub_prog = Parser::parse(tokens)
                .map_err(|errs| errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n"))?;
            let sub_dir = canonical.parent().unwrap_or(base_dir);
            expand_stmts(&sub_prog.stmts, sub_dir, visited, out)?;
        } else {
            out.push(stmt.clone());
        }
    }
    Ok(())
}

/// Compiles an Umbrix AST into a standalone native executable (.exe on Windows)
/// supporting `shape`, maps, lambdas, `spawn`, `use`, pipelines, `match`, and `act`.
pub fn build_native_exe(program: &Program, base_dir: &Path, output_path: &Path) -> Result<(), String> {
    let expanded = expand_uses(program, base_dir)?;
    let rs_code = emit_rust_program(&expanded)?;
    let tmp_rs = std::env::temp_dir().join("umbrix_native_build.rs");
    fs::write(&tmp_rs, &rs_code)
        .map_err(|e| format!("No se pudo escribir el archivo intermedio: {}", e))?;

    let status = Command::new("rustc")
        .arg("-C")
        .arg("opt-level=3")
        .arg("-A")
        .arg("warnings")
        .arg(&tmp_rs)
        .arg("-o")
        .arg(output_path)
        .output()
        .map_err(|e| format!("No se pudo invocar 'rustc' para compilar nativamente: {}", e))?;

    let _ = fs::remove_file(&tmp_rs);

    if !status.status.success() {
        let stderr = String::from_utf8_lossy(&status.stderr);
        return Err(format!("Error al compilar ejecutable nativo:\n{}", stderr));
    }

    Ok(())
}

fn emit_rust_program(program: &Program) -> Result<String, String> {
    let mut defs = String::new();
    let mut main_body = String::new();

    for stmt in &program.stmts {
        match &stmt.kind {
            StmtKind::ActDecl { .. } | StmtKind::ShapeDecl { .. } => {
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
        StmtKind::ShapeDecl { name, fields, .. } => {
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
            let mut out = format!("{}match {} {{\n", ind, emit_expr(subject)?);
            for arm in arms {
                let pat = match &arm.pattern {
                    MatchPattern::Wildcard => "_".to_string(),
                    MatchPattern::Expr(e) => emit_expr(e)?,
                };
                out.push_str(&format!("{}{} => {{\n", indent(level + 1), pat));
                for s in &arm.body {
                    out.push_str(&emit_stmt(s, level + 2)?);
                }
                out.push_str(&format!("{}}}\n", indent(level + 1)));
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
            var,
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
        StmtKind::Use { .. }
        | StmtKind::DestructureMap { .. }
        | StmtKind::DestructureList { .. } => Ok(String::new()),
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
                a_str.push(emit_expr(a)?);
            }
            if let ExprKind::Ident(name) = &callee.kind {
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
        _ => Err(
            "Expresión avanzada aún no soportada en 'umbrix build' v0.2 (usa 'umbrix run')"
                .into(),
        ),
    }
}
