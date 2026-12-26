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
    pub type_params: Vec<String>,
    pub params: Vec<Param>,
    pub return_type: Option<Type>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

/// One member of `opciones Figura { Circulo(radio: float), Nada }`.
#[derive(Debug, Clone, PartialEq)]
pub struct VariantDef {
    pub name: String,
    /// Data it carries; empty for a plain option.
    pub fields: Vec<FieldDef>,
    pub span: Span,
}

/// What a `contrato` asks for. With a body, shapes that lack the method use this one.
#[derive(Debug, Clone, PartialEq)]
pub struct ContractMethod {
    pub name: String,
    pub type_params: Vec<String>,
    pub params: Vec<Param>,
    pub return_type: Option<Type>,
    pub body: Option<Vec<Stmt>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub pattern: MatchPattern,
    /// `patron si condicion => ...`
    pub guard: Option<Expr>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

/// An arm of `segun` used as a value.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueArm {
    pub pattern: MatchPattern,
    pub guard: Option<Expr>,
    pub value: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatchPattern {
    Wildcard,
    /// Matches an equal value; a range literal matches the numbers inside it.
    Expr(Expr),
    /// Names the value found at this place. Only inside other patterns.
    Bind { name: String, span: Span },
    /// `Figura.Circulo(r)`
    Variant {
        path: Expr,
        args: Vec<MatchPattern>,
        span: Span,
    },
    /// `[primero, ...resto]`. The rest has a name, or none when it is `...`.
    List {
        items: Vec<MatchPattern>,
        rest: Option<Option<String>>,
        span: Span,
    },
    /// `{ tipo: "a", nombre }`: those keys, whatever the others.
    Map {
        fields: Vec<(String, MatchPattern)>,
        span: Span,
    },
    /// `1 | 2 | 3`
    Any(Vec<MatchPattern>),
}

impl MatchPattern {
    /// Names this pattern gives to the arm, in order.
    pub fn bindings(&self) -> Vec<&str> {
        match self {
            Self::Wildcard | Self::Expr(_) => Vec::new(),
            Self::Bind { name, .. } => vec![name],
            Self::Variant { args, .. } => args.iter().flat_map(Self::bindings).collect(),
            Self::List { items, rest, .. } => items
                .iter()
                .flat_map(Self::bindings)
                .chain(rest.iter().flatten().map(String::as_str))
                .collect(),
            Self::Map { fields, .. } => {
                fields.iter().flat_map(|(_, p)| p.bindings()).collect()
            }
            // Every alternative names the same things; the parser checks it.
            Self::Any(options) => options.first().map(Self::bindings).unwrap_or_default(),
        }
    }

    /// Expressions written inside the pattern.
    pub fn exprs(&self) -> Vec<&Expr> {
        match self {
            Self::Wildcard | Self::Bind { .. } => Vec::new(),
            Self::Expr(e) => vec![e],
            Self::Variant { path, args, .. } => std::iter::once(path)
                .chain(args.iter().flat_map(Self::exprs))
                .collect(),
            Self::List { items, .. } | Self::Any(items) => {
                items.iter().flat_map(Self::exprs).collect()
            }
            Self::Map { fields, .. } => fields.iter().flat_map(|(_, p)| p.exprs()).collect(),
        }
    }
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
        /// `{ a, ...otros }`: the entries not named before.
        rest: Option<String>,
        mutable: bool,
        value: Expr,
    },
    DestructureList {
        names: Vec<String>,
        /// `[a, ...otros]`: the elements that follow.
        rest: Option<String>,
        mutable: bool,
        value: Expr,
    },
    Assign {
        target: AssignTarget,
        value: Expr,
    },
    ActDecl {
        name: String,
        /// `accion primero<T>(...)`
        type_params: Vec<String>,
        params: Vec<Param>,
        return_type: Option<Type>,
        body: Vec<Stmt>,
    },
    ShapeDecl {
        name: String,
        type_params: Vec<String>,
        /// `estructura Circulo: Figura, Dibujable { ... }`
        contracts: Vec<String>,
        fields: Vec<FieldDef>,
        methods: Vec<MethodDef>,
    },
    /// `contrato Figura { accion area(self) -> float }`
    ContractDecl {
        name: String,
        methods: Vec<ContractMethod>,
    },
    /// `opciones Estado { Activo, Inactivo }`
    EnumDecl {
        name: String,
        type_params: Vec<String>,
        variants: Vec<VariantDef>,
    },
    /// `intentar { ... } si_falla error { ... }`
    Try {
        body: Vec<Stmt>,
        error: Option<String>,
        handler: Vec<Stmt>,
    },
    Use {
        path: String,
        /// `usar "std/csv" como csv`: its names are only reached through this one.
        alias: Option<String>,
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

/// `html"<p>{nombre}</p>"`, which the parser writes as a call with two lists.
pub struct TaggedText<'a> {
    pub tag: &'a Expr,
    /// Fixed pieces, always one more than the values.
    pub parts: &'a [Expr],
    pub values: &'a [Expr],
}

impl Expr {
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Self { kind, span }
    }

    /// Tells `html"..."` from the same call written by hand: there, no list can be in the same
    /// place as another.
    pub fn as_tagged_text(&self) -> Option<TaggedText<'_>> {
        let ExprKind::Call { callee, args } = &self.kind else {
            return None;
        };
        let [parts, values] = args.as_slice() else {
            return None;
        };
        match (&parts.kind, &values.kind) {
            (ExprKind::List(fixed), ExprKind::List(given))
                if parts.span == values.span
                    && fixed.len() == given.len() + 1
                    && fixed.iter().all(|p| p.span == parts.span) =>
            {
                Some(TaggedText {
                    tag: callee,
                    parts: fixed,
                    values: given,
                })
            }
            _ => None,
        }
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
    /// `a..b`, without `b`.
    Range,
    /// `a..=b` in a pattern. As a value it is written as `a..b + 1`.
    UpTo,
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
    Null,
    Template(Vec<TemplatePart>),
    Ident(String),
    Placeholder,
    /// Items may be `Spread`.
    List(Vec<Expr>),
    /// An entry whose value is `Spread` has an empty key.
    Map(Vec<(String, Expr)>),
    /// `...valores`, only inside lists, maps and calls.
    Spread(Box<Expr>),
    /// `nombre: valor`, only among the arguments of a call.
    Named {
        name: String,
        value: Box<Expr>,
    },
    /// The body of `\x => expr` is a single `give`.
    Lambda {
        params: Vec<String>,
        body: Vec<Stmt>,
    },
    ShapeInit {
        name: String,
        fields: Vec<(String, Expr)>,
    },
    FieldAccess {
        object: Box<Expr>,
        field: String,
    },
    /// `cliente?.direccion`: nothing when the object or the field are missing.
    OptionalField {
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
        arms: Vec<ValueArm>,
    },
    /// `paralelo { ... dar x }`: a background task whose result is read with `esperar`.
    Spawn {
        body: Vec<Stmt>,
    },
}
