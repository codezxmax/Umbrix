use crate::bytecode::{Chunk, OpCode, VmFunction, VmValue};
use std::rc::Rc;
use umbrix_ast::{
    AssignTarget, BinaryOp, Diagnostic, DiagnosticKind, Expr, ExprKind, Program, Span, Stmt,
    StmtKind, TemplatePart, UnaryOp,
};

pub struct BytecodeCompiler {
    chunk: Chunk,
    locals: Vec<String>,
    is_function: bool,
    break_jumps: Vec<Vec<usize>>,
    continue_targets: Vec<usize>,
}

impl BytecodeCompiler {
    pub fn compile_program(program: &Program) -> Result<Chunk, Diagnostic> {
        let mut compiler = Self {
            chunk: Chunk::new(),
            locals: Vec::new(),
            is_function: false,
            break_jumps: Vec::new(),
            continue_targets: Vec::new(),
        };
        for stmt in &program.stmts {
            compiler.compile_stmt(stmt)?;
        }
        compiler.chunk.emit(OpCode::Halt);
        Ok(compiler.chunk)
    }

    fn resolve_local(&self, name: &str) -> Option<usize> {
        self.locals.iter().rposition(|n| n == name)
    }

    fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), Diagnostic> {
        match &stmt.kind {
            StmtKind::Binding { name, value, .. } => {
                self.compile_expr(value)?;
                if self.is_function {
                    self.locals.push(name.clone());
                } else {
                    let idx = self.chunk.add_name(name);
                    self.chunk.emit(OpCode::StoreGlobal(idx));
                }
                Ok(())
            }
            StmtKind::Assign { target, value } => {
                self.compile_expr(value)?;
                match target {
                    AssignTarget::Ident { name, .. } => {
                        if let Some(slot) = self.resolve_local(name) {
                            self.chunk.emit(OpCode::StoreLocal(slot));
                        } else {
                            let idx = self.chunk.add_name(name);
                            self.chunk.emit(OpCode::StoreGlobal(idx));
                        }
                        Ok(())
                    }
                    _ => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "La VM de bytecode v0.1 solo soporta asignación a variables (usa 'umbrix run' para mapas/shapes)",
                        stmt.span,
                    )),
                }
            }
            StmtKind::ActDecl {
                name, params, body, ..
            } => {
                let mut fn_comp = BytecodeCompiler {
                    chunk: Chunk::new(),
                    locals: params.iter().map(|p| p.name.clone()).collect(),
                    is_function: true,
                    break_jumps: Vec::new(),
                    continue_targets: Vec::new(),
                };
                for s in body {
                    fn_comp.compile_stmt(s)?;
                }
                let void_idx = fn_comp.chunk.add_const(VmValue::Void);
                fn_comp.chunk.emit(OpCode::LoadConst(void_idx));
                fn_comp.chunk.emit(OpCode::Return);

                let func = Rc::new(VmFunction {
                    name: name.clone(),
                    arity: params.len(),
                    chunk: Rc::new(fn_comp.chunk),
                });
                let cidx = self.chunk.add_const(VmValue::Function(func));
                self.chunk.emit(OpCode::LoadConst(cidx));
                let gidx = self.chunk.add_name(name);
                self.chunk.emit(OpCode::StoreGlobal(gidx));
                Ok(())
            }
            StmtKind::Give(expr) => {
                if let Some(e) = expr {
                    self.compile_expr(e)?;
                } else {
                    let idx = self.chunk.add_const(VmValue::Void);
                    self.chunk.emit(OpCode::LoadConst(idx));
                }
                self.chunk.emit(OpCode::Return);
                Ok(())
            }
            StmtKind::Say(expr) => {
                self.compile_expr(expr)?;
                self.chunk.emit(OpCode::Say);
                Ok(())
            }
            StmtKind::When {
                condition,
                then_branch,
                else_branch,
            } => {
                self.compile_expr(condition)?;
                let jmp_else = self.chunk.emit(OpCode::JumpIfFalse(0));
                for s in then_branch {
                    self.compile_stmt(s)?;
                }
                if let Some(else_stmts) = else_branch {
                    let jmp_end = self.chunk.emit(OpCode::Jump(0));
                    let else_start = self.chunk.code.len();
                    self.chunk.code[jmp_else] = OpCode::JumpIfFalse(else_start);
                    for s in else_stmts {
                        self.compile_stmt(s)?;
                    }
                    let end = self.chunk.code.len();
                    self.chunk.code[jmp_end] = OpCode::Jump(end);
                } else {
                    let end = self.chunk.code.len();
                    self.chunk.code[jmp_else] = OpCode::JumpIfFalse(end);
                }
                Ok(())
            }
            StmtKind::LoopWhile { condition, body } => {
                let loop_start = self.chunk.code.len();
                self.continue_targets.push(loop_start);
                self.break_jumps.push(Vec::new());

                self.compile_expr(condition)?;
                let exit_jmp = self.chunk.emit(OpCode::JumpIfFalse(0));
                for s in body {
                    self.compile_stmt(s)?;
                }
                self.chunk.emit(OpCode::Jump(loop_start));
                let end = self.chunk.code.len();
                self.chunk.code[exit_jmp] = OpCode::JumpIfFalse(end);

                if let Some(breaks) = self.break_jumps.pop() {
                    for b in breaks {
                        self.chunk.code[b] = OpCode::Jump(end);
                    }
                }
                self.continue_targets.pop();
                Ok(())
            }
            StmtKind::LoopTimes { count, body } => {
                // Desugar into counter loop using synthetic variable
                let counter_name = format!("__loop_i_{}", self.chunk.code.len());
                let limit_name = format!("__loop_n_{}", self.chunk.code.len());
                let zero_c = self.chunk.add_const(VmValue::Int(0));
                self.chunk.emit(OpCode::LoadConst(zero_c));
                let c_idx = self.chunk.add_name(&counter_name);
                self.chunk.emit(OpCode::StoreGlobal(c_idx));

                self.compile_expr(count)?;
                let l_idx = self.chunk.add_name(&limit_name);
                self.chunk.emit(OpCode::StoreGlobal(l_idx));

                let loop_start = self.chunk.code.len();
                self.continue_targets.push(loop_start);
                self.break_jumps.push(Vec::new());

                self.chunk.emit(OpCode::LoadGlobal(c_idx));
                self.chunk.emit(OpCode::LoadGlobal(l_idx));
                self.chunk.emit(OpCode::Lt);
                let exit_jmp = self.chunk.emit(OpCode::JumpIfFalse(0));

                for s in body {
                    self.compile_stmt(s)?;
                }

                // increment counter
                self.chunk.emit(OpCode::LoadGlobal(c_idx));
                let one_c = self.chunk.add_const(VmValue::Int(1));
                self.chunk.emit(OpCode::LoadConst(one_c));
                self.chunk.emit(OpCode::Add);
                self.chunk.emit(OpCode::StoreGlobal(c_idx));
                self.chunk.emit(OpCode::Jump(loop_start));

                let end = self.chunk.code.len();
                self.chunk.code[exit_jmp] = OpCode::JumpIfFalse(end);
                if let Some(breaks) = self.break_jumps.pop() {
                    for b in breaks {
                        self.chunk.code[b] = OpCode::Jump(end);
                    }
                }
                self.continue_targets.pop();
                Ok(())
            }
            StmtKind::Stop => {
                let jmp = self.chunk.emit(OpCode::Jump(0));
                if let Some(top) = self.break_jumps.last_mut() {
                    top.push(jmp);
                }
                Ok(())
            }
            StmtKind::Skip => {
                if let Some(&target) = self.continue_targets.last() {
                    self.chunk.emit(OpCode::Jump(target));
                }
                Ok(())
            }
            StmtKind::ExprStmt(expr) => {
                self.compile_expr(expr)?;
                self.chunk.emit(OpCode::Pop);
                Ok(())
            }
            _ => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "Construcción aún no soportada por la VM de bytecode v0.1 (usa 'umbrix run' para el intérprete completo)",
                stmt.span,
            )),
        }
    }

    fn compile_expr(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        match &expr.kind {
            ExprKind::Int(v) => {
                let idx = self.chunk.add_const(VmValue::Int(*v));
                self.chunk.emit(OpCode::LoadConst(idx));
                Ok(())
            }
            ExprKind::Float(v) => {
                let idx = self.chunk.add_const(VmValue::Float(*v));
                self.chunk.emit(OpCode::LoadConst(idx));
                Ok(())
            }
            ExprKind::Bool(b) => {
                let idx = self.chunk.add_const(VmValue::Bool(*b));
                self.chunk.emit(OpCode::LoadConst(idx));
                Ok(())
            }
            ExprKind::Text(s) => {
                let idx = self.chunk.add_const(VmValue::Text(s.clone()));
                self.chunk.emit(OpCode::LoadConst(idx));
                Ok(())
            }
            ExprKind::Template(parts) => {
                for p in parts {
                    match p {
                        TemplatePart::Literal(s) => {
                            let idx = self.chunk.add_const(VmValue::Text(s.clone()));
                            self.chunk.emit(OpCode::LoadConst(idx));
                        }
                        TemplatePart::Expr(e) => self.compile_expr(e)?,
                    }
                }
                self.chunk.emit(OpCode::ConcatText(parts.len()));
                Ok(())
            }
            ExprKind::Ident(name) => {
                if let Some(slot) = self.resolve_local(name) {
                    self.chunk.emit(OpCode::LoadLocal(slot));
                } else {
                    let idx = self.chunk.add_name(name);
                    self.chunk.emit(OpCode::LoadGlobal(idx));
                }
                Ok(())
            }
            ExprKind::List(items) => {
                for item in items {
                    self.compile_expr(item)?;
                }
                self.chunk.emit(OpCode::BuildList(items.len()));
                Ok(())
            }
            ExprKind::Grouping(inner) => self.compile_expr(inner),
            ExprKind::Unary { op, operand } => {
                self.compile_expr(operand)?;
                match op {
                    UnaryOp::Neg => self.chunk.emit(OpCode::Neg),
                    UnaryOp::Not => self.chunk.emit(OpCode::Not),
                };
                Ok(())
            }
            ExprKind::Binary { left, op, right } => {
                self.compile_expr(left)?;
                self.compile_expr(right)?;
                let code = match op {
                    BinaryOp::Add => OpCode::Add,
                    BinaryOp::Sub => OpCode::Sub,
                    BinaryOp::Mul => OpCode::Mul,
                    BinaryOp::Div => OpCode::Div,
                    BinaryOp::Mod => OpCode::Mod,
                    BinaryOp::Eq => OpCode::Eq,
                    BinaryOp::Neq => OpCode::Neq,
                    BinaryOp::Lt => OpCode::Lt,
                    BinaryOp::Lte => OpCode::Lte,
                    BinaryOp::Gt => OpCode::Gt,
                    BinaryOp::Gte => OpCode::Gte,
                    BinaryOp::Range => OpCode::Range,
                    BinaryOp::And | BinaryOp::Or => {
                        return Err(Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            "Operador lógico aún no soportado en VM v0.1",
                            Span::default(),
                        ));
                    }
                };
                self.chunk.emit(code);
                Ok(())
            }
            ExprKind::Call { callee, args } => {
                self.compile_expr(callee)?;
                for arg in args {
                    self.compile_expr(arg)?;
                }
                self.chunk.emit(OpCode::Call(args.len()));
                Ok(())
            }
            ExprKind::Index { object, index } => {
                self.compile_expr(object)?;
                self.compile_expr(index)?;
                self.chunk.emit(OpCode::IndexGet);
                Ok(())
            }
            _ => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "Expresión aún no soportada en la VM de bytecode v0.1 (usa 'umbrix run')",
                expr.span,
            )),
        }
    }
}
