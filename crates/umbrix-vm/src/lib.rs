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

/// Native functions available in the VM.
const BUILTINS: [&str; 17] = [
    "say",
    "len",
    "text",
    "int",
    "float",
    "sum",
    "upper",
    "lower",
    "trim",
    "reverse",
    "split",
    "join",
    "replace",
    "contains",
    "starts_with",
    "ends_with",
    "type_of",
];

const MAX_FRAMES: usize = 100_000;
/// Longest range that may become a list.
const MAX_RANGE_LIST: i64 = 50_000_000;

pub struct Vm {
    stack: Vec<VmValue>,
    globals: HashMap<String, VmValue>,
    frames: Vec<Frame>,
    captured_output: Option<Vec<String>>,
}

impl Vm {
    pub fn new() -> Self {
        let mut globals = HashMap::new();
        for name in BUILTINS {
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

        match self.execute() {
            Ok(()) => Ok(self.stack.pop().unwrap_or(VmValue::Void)),
            Err(mut err) => {
                if let Some(f) = self.frames.last() {
                    let at = f.ip.saturating_sub(1);
                    err.span = f.chunk.spans.get(at).copied().unwrap_or_default();
                }
                // Leave the VM usable after an error.
                self.frames.clear();
                self.stack.clear();
                Err(err)
            }
        }
    }

    fn execute(&mut self) -> Result<(), Diagnostic> {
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
                OpCode::Div | OpCode::Mod => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let is_div = matches!(op, OpCode::Div);
                    if matches!(b, VmValue::Int(0)) || (is_div && matches!(b, VmValue::Float(0.0)))
                    {
                        return Err(vm_err(if is_div {
                            "División por cero"
                        } else {
                            "Módulo por cero"
                        }));
                    }
                    let res = match (a, b, is_div) {
                        (VmValue::Int(x), VmValue::Int(y), true) => VmValue::Int(x.wrapping_div(y)),
                        (VmValue::Float(x), VmValue::Float(y), true) => VmValue::Float(x / y),
                        (VmValue::Int(x), VmValue::Float(y), true) => VmValue::Float(x as f64 / y),
                        (VmValue::Float(x), VmValue::Int(y), true) => VmValue::Float(x / y as f64),
                        (VmValue::Int(x), VmValue::Int(y), false) => {
                            VmValue::Int(x.wrapping_rem(y))
                        }
                        (VmValue::Float(x), VmValue::Float(y), false) => VmValue::Float(x % y),
                        _ => return Err(vm_err("Operación '/' o '%' inválida en VM")),
                    };
                    self.stack.push(res);
                }
                OpCode::Neg => match self.pop()? {
                    VmValue::Int(x) => self.stack.push(VmValue::Int(x.wrapping_neg())),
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
                        (VmValue::Int(x), VmValue::Float(y)) => (*x as f64)
                            .partial_cmp(y)
                            .unwrap_or(std::cmp::Ordering::Equal),
                        (VmValue::Float(x), VmValue::Int(y)) => x
                            .partial_cmp(&(*y as f64))
                            .unwrap_or(std::cmp::Ordering::Equal),
                        (VmValue::Text(x), VmValue::Text(y)) => x.cmp(y),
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
                        if e.saturating_sub(s) > MAX_RANGE_LIST {
                            return Err(vm_err("Rango demasiado grande para una lista"));
                        }
                        let list: Vec<VmValue> = (s..e).map(VmValue::Int).collect();
                        self.stack.push(VmValue::List(Rc::new(list)));
                    } else {
                        return Err(vm_err("Rango '..' requiere enteros"));
                    }
                }
                OpCode::BuildList(n) => {
                    let start = self.stack.len().saturating_sub(n);
                    let items = self.stack.split_off(start);
                    self.stack.push(VmValue::List(Rc::new(items)));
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
                    let VmValue::Int(i) = idx else {
                        return Err(vm_err("El índice debe ser 'int' en VM"));
                    };
                    let val = match (obj, usize::try_from(i)) {
                        (VmValue::List(items), Ok(i)) => items.get(i).cloned(),
                        (VmValue::Text(s), Ok(i)) => {
                            s.chars().nth(i).map(|c| VmValue::Text(c.to_string()))
                        }
                        (VmValue::List(_) | VmValue::Text(_), Err(_)) => None,
                        _ => return Err(vm_err("Indexación inválida en VM")),
                    };
                    self.stack
                        .push(val.ok_or_else(|| vm_err("Índice fuera de rango en VM"))?);
                }
                OpCode::IterItems => {
                    let items = match self.pop()? {
                        list @ VmValue::List(_) => list,
                        VmValue::Text(s) => VmValue::List(Rc::new(
                            s.chars().map(|c| VmValue::Text(c.to_string())).collect(),
                        )),
                        _ => return Err(vm_err("Solo se puede iterar sobre listas, textos y rangos")),
                    };
                    self.stack.push(items);
                }
                OpCode::AssertBool => {
                    if !matches!(self.stack.last(), Some(VmValue::Bool(_))) {
                        return Err(vm_err("Los operadores '&&' y '||' requieren booleanos"));
                    }
                }
                OpCode::Dup => {
                    let top = self.stack.last().cloned();
                    self.stack.push(top.ok_or_else(|| vm_err("Pila vacía en VM"))?);
                }
                OpCode::NoCase => {
                    let value = self.pop()?;
                    return Err(vm_err(&format!(
                        "Ningún caso de 'match' coincide con '{}'",
                        value
                    )));
                }
                OpCode::PopN(n) => {
                    let keep = self.stack.len().saturating_sub(n);
                    self.stack.truncate(keep);
                }
                OpCode::Jump(target) => {
                    frame.ip = target;
                }
                OpCode::JumpIfGiven(slot, target) => {
                    if !matches!(self.stack[frame.base + slot], VmValue::Missing) {
                        frame.ip = target;
                    }
                }
                OpCode::JumpIfFalse(target) => {
                    match self.pop()? {
                        VmValue::Bool(true) => {}
                        VmValue::Bool(false) => self.frames.last_mut().unwrap().ip = target,
                        _ => return Err(vm_err("La condición debe ser 'bool'")),
                    }
                }
                OpCode::Call(arity) => {
                    let callee_pos = self.stack.len() - arity - 1;
                    let callee = self.stack[callee_pos].clone();
                    match callee {
                        VmValue::Function(func) => {
                            if !(func.required..=func.arity).contains(&arity) {
                                return Err(vm_err("Número incorrecto de argumentos en VM"));
                            }
                            for _ in arity..func.arity {
                                self.stack.push(VmValue::Missing);
                            }
                            if self.frames.len() >= MAX_FRAMES {
                                return Err(vm_err("Recursión demasiado profunda"));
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
                OpCode::Halt => {
                    self.frames.pop();
                    break;
                }
            }
        }
        Ok(())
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
            _ => call_pure(name, &args),
        }
    }
}

/// Builtins without side effects. They match the interpreter's results.
fn call_pure(name: &str, args: &[VmValue]) -> Result<VmValue, Diagnostic> {
    use VmValue::{Bool, Float, Int, List, Text};
    let texts = |items: Vec<String>| List(Rc::new(items.into_iter().map(Text).collect()));
    Ok(match (name, args) {
        ("len", [List(l)]) => Int(l.len() as i64),
        ("len", [Text(s)]) => Int(s.chars().count() as i64),
        ("int", [Int(v)]) => Int(*v),
        ("int", [Float(v)]) => Int(*v as i64),
        ("int", [Bool(b)]) => Int(i64::from(*b)),
        ("int", [Text(s)]) => Int(s
            .trim()
            .parse()
            .map_err(|_| vm_err(&format!("No se puede convertir '{}' a int", s)))?),
        ("float", [Int(v)]) => Float(*v as f64),
        ("float", [Float(v)]) => Float(*v),
        ("float", [Text(s)]) => Float(
            s.trim()
                .parse()
                .map_err(|_| vm_err(&format!("No se puede convertir '{}' a float", s)))?,
        ),
        ("sum", [List(items)]) => {
            let (mut ints, mut floats, mut any_float) = (0i64, 0f64, false);
            for item in items.iter() {
                match item {
                    Int(v) => {
                        ints = ints.wrapping_add(*v);
                        floats += *v as f64;
                    }
                    Float(v) => {
                        any_float = true;
                        floats += v;
                    }
                    _ => return Err(vm_err("sum() requiere una lista de números")),
                }
            }
            if any_float {
                Float(floats)
            } else {
                Int(ints)
            }
        }
        ("upper", [Text(s)]) => Text(s.to_uppercase()),
        ("lower", [Text(s)]) => Text(s.to_lowercase()),
        ("trim", [Text(s)]) => Text(s.trim().to_string()),
        ("reverse", [Text(s)]) => Text(s.chars().rev().collect()),
        ("reverse", [List(l)]) => List(Rc::new(l.iter().rev().cloned().collect())),
        ("split", [Text(s), Text(sep)]) => {
            texts(s.split(sep.as_str()).map(str::to_string).collect())
        }
        ("join", [List(l), Text(sep)]) => {
            Text(l.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(sep))
        }
        ("replace", [Text(s), Text(from), Text(to)]) => Text(s.replace(from.as_str(), to)),
        ("contains", [Text(s), Text(sub)]) => Bool(s.contains(sub.as_str())),
        ("contains", [List(l), v]) => Bool(l.iter().any(|x| x.equals(v))),
        ("starts_with", [Text(s), Text(p)]) => Bool(s.starts_with(p.as_str())),
        ("ends_with", [Text(s), Text(p)]) => Bool(s.ends_with(p.as_str())),
        ("type_of", [v]) => Text(
            match v {
                Int(_) => "int",
                Float(_) => "float",
                Bool(_) => "bool",
                Text(_) => "text",
                List(_) => "list",
                VmValue::Function(_) | VmValue::Builtin(_) => "act",
                VmValue::Void | VmValue::Missing => "void",
            }
            .to_string(),
        ),
        _ => return Err(vm_err(&format!("Argumentos inválidos para {}() en VM", name))),
    })
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

fn vm_err(msg: &str) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::RuntimeError, msg, Span::default())
}
