use crate::span::Span;
use crate::types::Type;

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub stmts: Vec<Stmt>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Option<Type>,
    /// Value used when the call leaves this argument out.
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldDef {
    pub name: String,
    pub ty: Option<Type>,
    /// Value used when the field is not given.
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MethodDef {
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: Option<Type>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub pattern: MatchPattern,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatchPattern {
    Wildcard,
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

impl Stmt {
    pub fn new(kind: StmtKind, span: Span) -> Self {
        Self { kind, span }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AssignTarget {
    Ident { name: String, span: Span },
    Index { object: Expr, index: Expr, span: Span },
    Field { object: Expr, field: String, span: Span },
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    Binding {
        name: String,
        mutable: bool,
        ty: Option<Type>,
        value: Expr,
    },
    DestructureMap {
        names: Vec<String>,
        mutable: bool,
        value: Expr,
    },
    DestructureList {
        names: Vec<String>,
        mutable: bool,
        value: Expr,
    },
    Assign {
        target: AssignTarget,
        value: Expr,
    },
    ActDecl {
        name: String,
        params: Vec<Param>,
        return_type: Option<Type>,
        body: Vec<Stmt>,
    },
    ShapeDecl {
        name: String,
        fields: Vec<FieldDef>,
        methods: Vec<MethodDef>,
    },
    /// `opciones Estado { Activo, Inactivo }`
    EnumDecl {
        name: String,
        variants: Vec<String>,
    },
    Use {
        path: String,
    },
    Spawn {
        body: Vec<Stmt>,
    },
    Give(Option<Expr>),
    Say(Expr),
    When {
        condition: Expr,
        then_branch: Vec<Stmt>,
        else_branch: Option<Vec<Stmt>>,
    },
    Match {
        subject: Expr,
        arms: Vec<MatchArm>,
    },
    LoopTimes {
        count: Expr,
        body: Vec<Stmt>,
    },
    LoopWhile {
        condition: Expr,
        body: Vec<Stmt>,
    },
    /// `loop x in xs` or, with `value_var`, `loop key, value in map`.
    LoopIn {
        var: String,
        value_var: Option<String>,
        iterable: Expr,
        body: Vec<Stmt>,
    },
    Stop,
    Skip,
    ExprStmt(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

impl Expr {
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Self { kind, span }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
    And,
    Or,
    Range,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TemplatePart {
    Literal(String),
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    Template(Vec<TemplatePart>),
    Ident(String),
    Placeholder,
    List(Vec<Expr>),
    Map(Vec<(String, Expr)>),
    Lambda {
        params: Vec<String>,
        body: Box<Expr>,
    },
    ShapeInit {
        name: String,
        fields: Vec<(String, Expr)>,
    },
    FieldAccess {
        object: Box<Expr>,
        field: String,
    },
    Rescue {
        expr: Box<Expr>,
        fallback: Box<Expr>,
    },
    Bridge {
        lang: String,
        code: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    Grouping(Box<Expr>),
    /// `si cond { a } sino { b }` used as a value.
    If {
        condition: Box<Expr>,
        then_value: Box<Expr>,
        else_value: Box<Expr>,
    },
    /// `segun x { 1 => "a", _ => "b" }` used as a value.
    Match {
        subject: Box<Expr>,
        arms: Vec<(MatchPattern, Expr)>,
    },
    /// `paralelo { ... dar x }`: a background task whose result is read with `esperar`.
    Spawn {
        body: Vec<Stmt>,
    },
}
