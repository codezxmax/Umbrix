pub mod bytecode;
pub mod compiler;

pub use bytecode::{Chunk, OpCode, VmFunction, VmValue};
pub use compiler::BytecodeCompiler;
use std::collections::HashMap;
use std::rc::Rc;
use umbrix_ast::{Diagnostic, DiagnosticKind, Program, Span};

struct Frame {
    chunk: Rc<Chunk>,
    ip: usize,
    base: usize,
}

pub struct Vm {
    stack: Vec<VmValue>,
    globals: HashMap<String, VmValue>,
    frames: Vec<Frame>,
    captured_output: Option<Vec<String>>,
}

impl Vm {
    pub fn new() -> Self {
        let mut globals = HashMap::new();
        for name in ["say", "len", "text", "int", "float", "sum", "upper", "lower"] {
            globals.insert(name.to_string(), VmValue::Builtin(name.to_string()));
        }
        Self {
            stack: Vec::with_capacity(256),
            globals,
            frames: Vec::with_capacity(64),
            captured_output: None,
        }
    }

    pub fn with_captured_output() -> Self {
        let mut vm = Self::new();
        vm.captured_output = Some(Vec::new());
        vm
    }

    pub fn take_output(&mut self) -> Vec<String> {
        self.captured_output
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub fn run_program(&mut self, program: &Program) -> Result<VmValue, Diagnostic> {
        let chunk = BytecodeCompiler::compile_program(program)?;
        self.run_chunk(Rc::new(chunk))
    }

    pub fn run_chunk(&mut self, chunk: Rc<Chunk>) -> Result<VmValue, Diagnostic> {
        self.frames.push(Frame {
            chunk,
            ip: 0,
            base: 0,
        });

        while let Some(frame) = self.frames.last_mut() {
            if frame.ip >= frame.chunk.code.len() {
                self.frames.pop();
                continue;
            }
            let op = frame.chunk.code[frame.ip].clone();
            frame.ip += 1;

            match op {
                OpCode::LoadConst(idx) => {
                    let val = frame.chunk.constants[idx].clone();
                    self.stack.push(val);
                }
                OpCode::LoadGlobal(idx) => {
                    let name = &frame.chunk.names[idx];
                    let val = self.globals.get(name).cloned().ok_or_else(|| {
                        Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            format!("Variable global no definida '{}' en VM", name),
                            Span::default(),
                        )
                    })?;
                    self.stack.push(val);
                }
                OpCode::StoreGlobal(idx) => {
                    let name = frame.chunk.names[idx].clone();
                    let val = self.pop()?;
                    self.globals.insert(name, val);
                }
                OpCode::LoadLocal(slot) => {
                    let idx = frame.base + slot;
                    let val = self.stack[idx].clone();
                    self.stack.push(val);
                }
                OpCode::StoreLocal(slot) => {
                    let idx = frame.base + slot;
                    let val = self.pop()?;
                    self.stack[idx] = val;
                }
                OpCode::Pop => {
                    self.pop()?;
                }
                OpCode::Add => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (VmValue::Int(x), VmValue::Int(y)) => VmValue::Int(x.wrapping_add(y)),
                        (VmValue::Float(x), VmValue::Float(y)) => VmValue::Float(x + y),
                        (VmValue::Int(x), VmValue::Float(y)) => VmValue::Float(x as f64 + y),
                        (VmValue::Float(x), VmValue::Int(y)) => VmValue::Float(x + y as f64),
                        (VmValue::Text(x), VmValue::Text(y)) => VmValue::Text(format!("{}{}", x, y)),
                        _ => return Err(vm_err("Operación '+' inválida en VM")),
                    };
                    self.stack.push(res);
                }
                OpCode::Sub => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (VmValue::Int(x), VmValue::Int(y)) => VmValue::Int(x.wrapping_sub(y)),
                        (VmValue::Float(x), VmValue::Float(y)) => VmValue::Float(x - y),
                        (VmValue::Int(x), VmValue::Float(y)) => VmValue::Float(x as f64 - y),
                        (VmValue::Float(x), VmValue::Int(y)) => VmValue::Float(x - y as f64),
                        _ => return Err(vm_err("Operación '-' inválida en VM")),
                    };
                    self.stack.push(res);
                }
                OpCode::Mul => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (VmValue::Int(x), VmValue::Int(y)) => VmValue::Int(x.wrapping_mul(y)),
                        (VmValue::Float(x), VmValue::Float(y)) => VmValue::Float(x * y),
                        (VmValue::Int(x), VmValue::Float(y)) => VmValue::Float(x as f64 * y),
                        (VmValue::Float(x), VmValue::Int(y)) => VmValue::Float(x * y as f64),
                        _ => return Err(vm_err("Operación '*' inválida en VM")),
                    };
                    self.stack.push(res);
                }
                OpCode::Div => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (VmValue::Int(_), VmValue::Int(0)) => return Err(vm_err("División por cero")),
                        (VmValue::Int(x), VmValue::Int(y)) => VmValue::Int(x / y),
                        (VmValue::Float(x), VmValue::Float(y)) => VmValue::Float(x / y),
                        _ => return Err(vm_err("Operación '/' inválida en VM")),
                    };
                    self.stack.push(res);
                }
                OpCode::Mod => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    match (a, b) {
                        (VmValue::Int(x), VmValue::Int(y)) if y != 0 => {
                            self.stack.push(VmValue::Int(x % y));
                        }
                        _ => return Err(vm_err("Operación '%' inválida en VM")),
                    }
                }
                OpCode::Neg => match self.pop()? {
                    VmValue::Int(x) => self.stack.push(VmValue::Int(-x)),
                    VmValue::Float(x) => self.stack.push(VmValue::Float(-x)),
                    _ => return Err(vm_err("Negación inválida en VM")),
                },
                OpCode::Not => match self.pop()? {
                    VmValue::Bool(b) => self.stack.push(VmValue::Bool(!b)),
                    _ => return Err(vm_err("'!' requiere bool en VM")),
                },
                OpCode::Eq => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    self.stack.push(VmValue::Bool(a.equals(&b)));
                }
                OpCode::Neq => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    self.stack.push(VmValue::Bool(!a.equals(&b)));
                }
                OpCode::Lt | OpCode::Lte | OpCode::Gt | OpCode::Gte => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let ord = match (&a, &b) {
                        (VmValue::Int(x), VmValue::Int(y)) => x.cmp(y),
                        (VmValue::Float(x), VmValue::Float(y)) => {
                            x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal)
                        }
                        _ => return Err(vm_err("Comparación inválida en VM")),
                    };
                    let res = match op {
                        OpCode::Lt => ord.is_lt(),
                        OpCode::Lte => ord.is_le(),
                        OpCode::Gt => ord.is_gt(),
                        OpCode::Gte => ord.is_ge(),
                        _ => unreachable!(),
                    };
                    self.stack.push(VmValue::Bool(res));
                }
                OpCode::Range => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    if let (VmValue::Int(s), VmValue::Int(e)) = (a, b) {
                        let list: Vec<VmValue> = (s..e).map(VmValue::Int).collect();
                        self.stack.push(VmValue::List(list));
                    } else {
                        return Err(vm_err("Rango '..' requiere enteros"));
                    }
                }
                OpCode::BuildList(n) => {
                    let start = self.stack.len().saturating_sub(n);
                    let items = self.stack.split_off(start);
                    self.stack.push(VmValue::List(items));
                }
                OpCode::ConcatText(n) => {
                    let start = self.stack.len().saturating_sub(n);
                    let parts = self.stack.split_off(start);
                    let mut out = String::new();
                    for p in parts {
                        out.push_str(&p.to_string());
                    }
                    self.stack.push(VmValue::Text(out));
                }
                OpCode::IndexGet => {
                    let idx = self.pop()?;
                    let obj = self.pop()?;
                    if let (VmValue::List(items), VmValue::Int(i)) = (obj, idx) {
                        let val = items.get(i as usize).cloned().ok_or_else(|| {
                            vm_err("Índice fuera de rango en VM")
                        })?;
                        self.stack.push(val);
                    } else {
                        return Err(vm_err("Indexación inválida en VM"));
                    }
                }
                OpCode::Jump(target) => {
                    frame.ip = target;
                }
                OpCode::JumpIfFalse(target) => {
                    let cond = self.pop()?;
                    if matches!(cond, VmValue::Bool(false)) {
                        self.frames.last_mut().unwrap().ip = target;
                    }
                }
                OpCode::Call(arity) => {
                    let callee_pos = self.stack.len() - arity - 1;
                    let callee = self.stack[callee_pos].clone();
                    match callee {
                        VmValue::Function(func) => {
                            if func.arity != arity {
                                return Err(vm_err("Número incorrecto de argumentos en VM"));
                            }
                            self.frames.push(Frame {
                                chunk: Rc::clone(&func.chunk),
                                ip: 0,
                                base: callee_pos + 1,
                            });
                        }
                        VmValue::Builtin(name) => {
                            let args = self.stack.split_off(callee_pos + 1);
                            self.stack.pop(); // pop callee
                            let res = self.call_builtin(&name, args)?;
                            self.stack.push(res);
                        }
                        _ => return Err(vm_err("Valor no invocable en VM")),
                    }
                }
                OpCode::Return => {
                    let ret = self.pop()?;
                    let finished = self.frames.pop().unwrap();
                    // Pop locals and callee slot
                    let truncate_to = finished.base.saturating_sub(1);
                    self.stack.truncate(truncate_to);
                    self.stack.push(ret);
                }
                OpCode::Say => {
                    let val = self.pop()?;
                    let line = val.to_string();
                    if let Some(buf) = &mut self.captured_output {
                        buf.push(line);
                    } else {
                        println!("{}", line);
                    }
                }
                OpCode::Halt => break,
            }
        }

        Ok(self.stack.pop().unwrap_or(VmValue::Void))
    }

    fn pop(&mut self) -> Result<VmValue, Diagnostic> {
        self.stack.pop().ok_or_else(|| vm_err("Pila vacía en VM"))
    }

    fn call_builtin(&mut self, name: &str, args: Vec<VmValue>) -> Result<VmValue, Diagnostic> {
        match name {
            "say" => {
                let s = args.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" ");
                if let Some(buf) = &mut self.captured_output {
                    buf.push(s);
                } else {
                    println!("{}", s);
                }
                Ok(VmValue::Void)
            }
            "text" => Ok(VmValue::Text(
                args.first().map(|v| v.to_string()).unwrap_or_default(),
            )),
            "len" => match args.first() {
                Some(VmValue::List(l)) => Ok(VmValue::Int(l.len() as i64)),
                Some(VmValue::Text(s)) => Ok(VmValue::Int(s.chars().count() as i64)),
                _ => Err(vm_err("len() inválido en VM")),
            },
            "upper" => match args.first() {
                Some(VmValue::Text(s)) => Ok(VmValue::Text(s.to_uppercase())),
                _ => Err(vm_err("upper() requiere text")),
            },
            "lower" => match args.first() {
                Some(VmValue::Text(s)) => Ok(VmValue::Text(s.to_lowercase())),
                _ => Err(vm_err("lower() requiere text")),
            },
            _ => Err(vm_err("Builtin no soportado en VM")),
        }
    }
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

fn vm_err(msg: &str) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::RuntimeError, msg, Span::default())
}
