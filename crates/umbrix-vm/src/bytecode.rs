use std::fmt;
use std::rc::Rc;
use umbrix_ast::Span;

#[derive(Debug, Clone)]
pub enum OpCode {
    LoadConst(usize),
    LoadGlobal(usize),
    StoreGlobal(usize),
    LoadLocal(usize),
    StoreLocal(usize),
    Pop,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Neg,
    Not,
    Eq,
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
    Range,
    BuildList(usize),
    ConcatText(usize),
    IndexGet,
    /// Replaces a text on top of the stack with the list of its characters.
    IterItems,
    /// Fails unless the top of the stack is a bool.
    AssertBool,
    /// Repeats the value on top of the stack.
    Dup,
    /// Fails because no case of a `match` used as a value fits.
    NoCase,
    /// Drops the top `n` values.
    PopN(usize),
    Jump(usize),
    JumpIfFalse(usize),
    /// Continues at `target` when the caller gave a value for this parameter.
    JumpIfGiven(usize, usize),
    Call(usize),
    Return,
    Say,
    Halt,
}

#[derive(Debug, Clone)]
pub struct VmFunction {
    pub name: String,
    pub arity: usize,
    /// Arguments without a default value.
    pub required: usize,
    pub chunk: Rc<Chunk>,
}

#[derive(Debug, Clone)]
pub enum VmValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    /// Lists never change inside the VM, so copies share the same storage.
    List(Rc<Vec<VmValue>>),
    Function(Rc<VmFunction>),
    Builtin(String),
    Void,
    /// Placeholder of an argument that the call left out, replaced by its default value
    /// before the body of the function runs.
    Missing,
}

impl VmValue {
    pub fn equals(&self, other: &VmValue) -> bool {
        match (self, other) {
            (VmValue::Int(a), VmValue::Int(b)) => a == b,
            (VmValue::Float(a), VmValue::Float(b)) => a == b,
            (VmValue::Int(a), VmValue::Float(b)) => (*a as f64) == *b,
            (VmValue::Float(a), VmValue::Int(b)) => *a == (*b as f64),
            (VmValue::Bool(a), VmValue::Bool(b)) => a == b,
            (VmValue::Text(a), VmValue::Text(b)) => a == b,
            (VmValue::Void, VmValue::Void) => true,
            (VmValue::List(a), VmValue::List(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.equals(y))
            }
            _ => false,
        }
    }
}

impl fmt::Display for VmValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VmValue::Int(v) => write!(f, "{}", v),
            VmValue::Float(v) => write!(f, "{}", v),
            VmValue::Bool(b) => write!(f, "{}", b),
            VmValue::Text(s) => write!(f, "{}", s),
            VmValue::List(items) => {
                let s: Vec<String> = items.iter().map(|v| v.to_string()).collect();
                write!(f, "[{}]", s.join(", "))
            }
            VmValue::Function(func) => write!(f, "<vm-act {}>", func.name),
            VmValue::Builtin(name) => write!(f, "<builtin {}>", name),
            VmValue::Void | VmValue::Missing => write!(f, "void"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Chunk {
    pub code: Vec<OpCode>,
    pub constants: Vec<VmValue>,
    pub names: Vec<String>,
    /// Source position of each instruction, for error messages.
    pub spans: Vec<Span>,
    pub span: Span,
}

impl Chunk {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_const(&mut self, val: VmValue) -> usize {
        self.constants.push(val);
        self.constants.len() - 1
    }

    pub fn add_name(&mut self, name: &str) -> usize {
        if let Some(pos) = self.names.iter().position(|n| n == name) {
            pos
        } else {
            self.names.push(name.to_string());
            self.names.len() - 1
        }
    }

    pub fn emit(&mut self, op: OpCode) -> usize {
        self.code.push(op);
        self.spans.push(self.span);
        self.code.len() - 1
    }

    pub fn disassemble(&self, label: &str) -> String {
        let mut out = format!("== Umbrix Bytecode: {} ==\n", label);
        for (ip, op) in self.code.iter().enumerate() {
            let line = match op {
                OpCode::LoadConst(idx) => {
                    format!("{:04}  LOAD_CONST  {}  ; {}", ip, idx, self.constants[*idx])
                }
                OpCode::LoadGlobal(idx) => {
                    format!("{:04}  LOAD_GLOBAL {}  ; {}", ip, idx, self.names[*idx])
                }
                OpCode::StoreGlobal(idx) => {
                    format!("{:04}  STORE_GLOBAL {} ; {}", ip, idx, self.names[*idx])
                }
                OpCode::LoadLocal(slot) => format!("{:04}  LOAD_LOCAL  {}", ip, slot),
                OpCode::StoreLocal(slot) => format!("{:04}  STORE_LOCAL {}", ip, slot),
                OpCode::Jump(target) => format!("{:04}  JUMP        -> {:04}", ip, target),
                OpCode::JumpIfFalse(target) => {
                    format!("{:04}  JMP_FALSE   -> {:04}", ip, target)
                }
                OpCode::Call(arity) => format!("{:04}  CALL        ({})", ip, arity),
                OpCode::BuildList(n) => format!("{:04}  BUILD_LIST  ({})", ip, n),
                OpCode::ConcatText(n) => format!("{:04}  CONCAT_TEXT ({})", ip, n),
                other => format!("{:04}  {:?}", ip, other),
            };
            out.push_str(&line);
            out.push('\n');
        }
        for c in &self.constants {
            if let VmValue::Function(func) = c {
                out.push('\n');
                out.push_str(&func.chunk.disassemble(&func.name));
            }
        }
        out
    }
}
