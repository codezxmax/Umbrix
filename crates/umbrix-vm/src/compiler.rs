use crate::bytecode::{Chunk, OpCode, VmFunction, VmValue};
use std::rc::Rc;
use umbrix_ast::{
    AssignTarget, BinaryOp, Diagnostic, DiagnosticKind, Expr, ExprKind, MatchPattern, Program,
    Stmt, StmtKind, TemplatePart, UnaryOp,
};

/// Loop being compiled: where `stop` and `skip` have to land.
struct Loop {
    /// Locals alive outside the body; jumps out of it must discard the rest.
    locals: usize,
    stops: Vec<usize>,
    skips: Vec<usize>,
}

/// Compiles the subset of Umbrix that the VM runs. Variables of the main program are
/// globals; everything declared inside an act or a block lives in a stack slot.
pub struct BytecodeCompiler {
    chunk: Chunk,
    locals: Vec<String>,
    /// Locals of the code around this act, which it cannot reach.
    outer_locals: Vec<String>,
    is_function: bool,
    block_depth: usize,
    loops: Vec<Loop>,
}

impl BytecodeCompiler {
    pub fn compile_program(program: &Program) -> Result<Chunk, Diagnostic> {
        let mut compiler = Self {
            chunk: Chunk::new(),
            locals: Vec::new(),
            outer_locals: Vec::new(),
            is_function: false,
            block_depth: 0,
            loops: Vec::new(),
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

    fn uses_slots(&self) -> bool {
        self.is_function || self.block_depth > 0
    }

    /// Declares a local whose value is already on top of the stack. Names starting with
    /// '%' cannot be written in Umbrix, so they never clash with the program's own.
    fn push_local(&mut self, name: &str) -> usize {
        self.locals.push(name.to_string());
        self.locals.len() - 1
    }

    /// Compiles a block and discards the variables it declared.
    fn compile_block(&mut self, stmts: &[Stmt]) -> Result<(), Diagnostic> {
        let before = self.locals.len();
        self.block_depth += 1;
        for s in stmts {
            self.compile_stmt(s)?;
        }
        self.block_depth -= 1;
        self.drop_locals(before);
        Ok(())
    }

    fn drop_locals(&mut self, keep: usize) {
        if self.locals.len() > keep {
            self.chunk.emit(OpCode::PopN(self.locals.len() - keep));
            self.locals.truncate(keep);
        }
    }

    fn emit_const(&mut self, val: VmValue) {
        let idx = self.chunk.add_const(val);
        self.chunk.emit(OpCode::LoadConst(idx));
    }

    /// Points the jump emitted at `at` to the next instruction.
    fn patch(&mut self, at: usize) {
        let here = self.chunk.code.len();
        match &mut self.chunk.code[at] {
            OpCode::Jump(t) | OpCode::JumpIfFalse(t) | OpCode::JumpIfGiven(_, t) => *t = here,
            other => unreachable!("not a jump: {:?}", other),
        }
    }

    /// Counting loop `for slot in from..limit`, with both already stored in locals.
    fn compile_counted(
        &mut self,
        counter: usize,
        limit: usize,
        body: impl FnOnce(&mut Self) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        let start = self.chunk.code.len();
        self.chunk.emit(OpCode::LoadLocal(counter));
        self.chunk.emit(OpCode::LoadLocal(limit));
        self.chunk.emit(OpCode::Lt);
        let exit = self.chunk.emit(OpCode::JumpIfFalse(0));
        self.loops.push(Loop {
            locals: self.locals.len(),
            stops: Vec::new(),
            skips: Vec::new(),
        });
        body(self)?;
        let ctx = self.loops.pop().expect("loop pushed above");
        // `skip` lands on the increment, not on the condition.
        for j in ctx.skips {
            self.patch(j);
        }
        self.chunk.emit(OpCode::LoadLocal(counter));
        self.emit_const(VmValue::Int(1));
        self.chunk.emit(OpCode::Add);
        self.chunk.emit(OpCode::StoreLocal(counter));
        self.chunk.emit(OpCode::Jump(start));
        self.patch(exit);
        for j in ctx.stops {
            self.patch(j);
        }
        Ok(())
    }

    fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), Diagnostic> {
        self.chunk.span = stmt.span;
        match &stmt.kind {
            StmtKind::Binding { name, value, .. } => {
                self.compile_expr(value)?;
                if self.uses_slots() {
                    self.push_local(name);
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
                        "La VM de bytecode solo admite asignar a variables (usa 'umbrix run' para mapas, listas y shapes)",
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
                    outer_locals: [self.outer_locals.as_slice(), self.locals.as_slice()].concat(),
                    is_function: true,
                    block_depth: 0,
                    loops: Vec::new(),
                };
                for (slot, p) in params.iter().enumerate() {
                    if let Some(default) = &p.default {
                        let given = fn_comp.chunk.emit(OpCode::JumpIfGiven(slot, 0));
                        fn_comp.compile_expr(default)?;
                        fn_comp.chunk.emit(OpCode::StoreLocal(slot));
                        fn_comp.patch(given);
                    }
                }
                for s in body {
                    fn_comp.compile_stmt(s)?;
                }
                let void_idx = fn_comp.chunk.add_const(VmValue::Void);
                fn_comp.chunk.emit(OpCode::LoadConst(void_idx));
                fn_comp.chunk.emit(OpCode::Return);

                let func = Rc::new(VmFunction {
                    name: name.clone(),
                    arity: params.len(),
                    required: params.iter().filter(|p| p.default.is_none()).count(),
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
                self.compile_block(then_branch)?;
                if let Some(else_stmts) = else_branch {
                    let jmp_end = self.chunk.emit(OpCode::Jump(0));
                    self.patch(jmp_else);
                    self.compile_block(else_stmts)?;
                    self.patch(jmp_end);
                } else {
                    self.patch(jmp_else);
                }
                Ok(())
            }
            StmtKind::Match { subject, arms } => {
                let before = self.locals.len();
                self.compile_expr(subject)?;
                let slot = self.push_local("%match");
                let mut ends = Vec::new();
                for arm in arms {
                    let next = match &arm.pattern {
                        MatchPattern::Wildcard => None,
                        MatchPattern::Expr(e) => {
                            self.chunk.emit(OpCode::LoadLocal(slot));
                            self.compile_expr(e)?;
                            self.chunk.emit(OpCode::Eq);
                            Some(self.chunk.emit(OpCode::JumpIfFalse(0)))
                        }
                    };
                    self.compile_block(&arm.body)?;
                    ends.push(self.chunk.emit(OpCode::Jump(0)));
                    if let Some(j) = next {
                        self.patch(j);
                    }
                }
                for j in ends {
                    self.patch(j);
                }
                self.drop_locals(before);
                Ok(())
            }
            StmtKind::LoopWhile { condition, body } => {
                let start = self.chunk.code.len();
                self.compile_expr(condition)?;
                let exit = self.chunk.emit(OpCode::JumpIfFalse(0));
                self.loops.push(Loop {
                    locals: self.locals.len(),
                    stops: Vec::new(),
                    skips: Vec::new(),
                });
                self.compile_block(body)?;
                let ctx = self.loops.pop().expect("loop pushed above");
                for j in ctx.skips {
                    self.patch(j);
                }
                self.chunk.emit(OpCode::Jump(start));
                self.patch(exit);
                for j in ctx.stops {
                    self.patch(j);
                }
                Ok(())
            }
            StmtKind::LoopTimes { count, body } => {
                let before = self.locals.len();
                self.compile_expr(count)?;
                let limit = self.push_local("%limit");
                self.emit_const(VmValue::Int(0));
                let counter = self.push_local("%counter");
                self.compile_counted(counter, limit, |c| c.compile_block(body))?;
                self.drop_locals(before);
                Ok(())
            }
            StmtKind::LoopIn {
                var,
                value_var: None,
                iterable,
                body,
            } => {
                let before = self.locals.len();
                let mut source = iterable;
                while let ExprKind::Grouping(inner) = &source.kind {
                    source = inner;
                }
                // A range only needs its bounds; anything else is walked by position.
                let items = if let ExprKind::Binary {
                    left,
                    op: BinaryOp::Range,
                    right,
                } = &source.kind
                {
                    self.compile_expr(left)?;
                    self.push_local("%counter");
                    self.compile_expr(right)?;
                    self.push_local("%limit");
                    None
                } else {
                    self.compile_expr(source)?;
                    self.chunk.emit(OpCode::IterItems);
                    let items = self.push_local("%items");
                    self.emit_const(VmValue::Int(0));
                    self.push_local("%counter");
                    let len = self.chunk.add_const(VmValue::Builtin("len".into()));
                    self.chunk.emit(OpCode::LoadConst(len));
                    self.chunk.emit(OpCode::LoadLocal(items));
                    self.chunk.emit(OpCode::Call(1));
                    self.push_local("%limit");
                    Some(items)
                };
                let limit = self.locals.len() - 1;
                let counter = limit - 1;
                self.compile_counted(counter, limit, |c| {
                    let inside = c.locals.len();
                    if let Some(items) = items {
                        c.chunk.emit(OpCode::LoadLocal(items));
                        c.chunk.emit(OpCode::LoadLocal(counter));
                        c.chunk.emit(OpCode::IndexGet);
                    } else {
                        c.chunk.emit(OpCode::LoadLocal(counter));
                    }
                    c.push_local(var);
                    c.compile_block(body)?;
                    c.drop_locals(inside);
                    Ok(())
                })?;
                self.drop_locals(before);
                Ok(())
            }
            StmtKind::Stop | StmtKind::Skip => {
                let Some(ctx) = self.loops.last() else {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "'stop'/'skip' fuera de un 'loop'",
                        stmt.span,
                    ));
                };
                // Code after the jump still sees these locals, so they are discarded at
                // run time only.
                let extra = self.locals.len() - ctx.locals;
                if extra > 0 {
                    self.chunk.emit(OpCode::PopN(extra));
                }
                let jump = self.chunk.emit(OpCode::Jump(0));
                let ctx = self.loops.last_mut().expect("checked above");
                if matches!(stmt.kind, StmtKind::Stop) {
                    ctx.stops.push(jump);
                } else {
                    ctx.skips.push(jump);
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
                "La VM de bytecode aún no admite esta construcción (usa 'umbrix run')",
                stmt.span,
            )),
        }
    }

    fn compile_expr(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        let outer_span = std::mem::replace(&mut self.chunk.span, expr.span);
        let res = self.compile_expr_inner(expr);
        self.chunk.span = outer_span;
        res
    }

    fn compile_expr_inner(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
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
                } else if self.outer_locals.contains(name) {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!(
                            "La VM de bytecode no admite usar '{}' desde una acción interna (usa 'umbrix run')",
                            name
                        ),
                        expr.span,
                    ));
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
            ExprKind::If {
                condition,
                then_value,
                else_value,
            } => {
                self.compile_expr(condition)?;
                let otherwise = self.chunk.emit(OpCode::JumpIfFalse(0));
                self.compile_expr(then_value)?;
                let end = self.chunk.emit(OpCode::Jump(0));
                self.patch(otherwise);
                self.compile_expr(else_value)?;
                self.patch(end);
                Ok(())
            }
            ExprKind::Match { subject, arms } => {
                // The subject stays on the stack until a case takes its place.
                self.compile_expr(subject)?;
                let mut ends = Vec::new();
                let mut open = true;
                for (pattern, value) in arms {
                    let next = match pattern {
                        MatchPattern::Wildcard => None,
                        MatchPattern::Expr(p) => {
                            self.chunk.emit(OpCode::Dup);
                            self.compile_expr(p)?;
                            self.chunk.emit(OpCode::Eq);
                            Some(self.chunk.emit(OpCode::JumpIfFalse(0)))
                        }
                    };
                    self.chunk.emit(OpCode::Pop);
                    self.compile_expr(value)?;
                    ends.push(self.chunk.emit(OpCode::Jump(0)));
                    match next {
                        Some(j) => self.patch(j),
                        None => {
                            open = false;
                            break;
                        }
                    }
                }
                if open {
                    self.chunk.emit(OpCode::NoCase);
                }
                for j in ends {
                    self.patch(j);
                }
                Ok(())
            }
            ExprKind::Unary { op, operand } => {
                self.compile_expr(operand)?;
                match op {
                    UnaryOp::Neg => self.chunk.emit(OpCode::Neg),
                    UnaryOp::Not => self.chunk.emit(OpCode::Not),
                };
                Ok(())
            }
            ExprKind::Binary {
                left,
                op: op @ (BinaryOp::And | BinaryOp::Or),
                right,
            } => {
                // The right side only runs when the left one does not decide the result.
                self.compile_expr(left)?;
                let left_false = self.chunk.emit(OpCode::JumpIfFalse(0));
                let end = if *op == BinaryOp::And {
                    self.compile_expr(right)?;
                    self.chunk.emit(OpCode::AssertBool);
                    let end = self.chunk.emit(OpCode::Jump(0));
                    self.patch(left_false);
                    self.emit_const(VmValue::Bool(false));
                    end
                } else {
                    self.emit_const(VmValue::Bool(true));
                    let end = self.chunk.emit(OpCode::Jump(0));
                    self.patch(left_false);
                    self.compile_expr(right)?;
                    self.chunk.emit(OpCode::AssertBool);
                    end
                };
                self.patch(end);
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
                    BinaryOp::And | BinaryOp::Or => unreachable!("handled above"),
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
                "La VM de bytecode aún no admite esta expresión (usa 'umbrix run')",
                expr.span,
            )),
        }
    }
}
