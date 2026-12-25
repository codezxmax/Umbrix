//! The program as the interpreter runs it: every name already points at a slot, a shared
//! cell or a global, so running it never looks anything up by name.
//!
//! It holds no `Rc`, so background tasks on other threads use the same code.

use crate::exec::Res;
use crate::native::Native;
use crate::text::Text;
use crate::value::Value;
use crate::Interpreter;
use std::sync::Arc;
use umbrix_ast::{BinaryOp, Diagnostic, Span};

/// Where a variable lives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// Position in the frame of the running action.
    Slot(u32),
    /// Variable that some inner action also uses, so it outlives the frame.
    Cell(u32),
    /// Variable of an outer action.
    Upvalue(u32),
    Global(u32),
}

#[derive(Debug, Clone, Copy)]
pub enum Capture {
    Cell(u32),
    Upvalue(u32),
}

/// An action translated by `umbrix build`, called at the place of the span. Its arguments
/// are the last ones of the stack, as many as the number says. With named arguments all of
/// them are there, and the list tells which ones were given.
pub type Compiled = fn(&mut Interpreter, usize, Option<&[bool]>, &Span) -> Res<Value>;

/// Code of an action, a lambda, a background block or a whole file.
#[derive(Debug)]
pub struct Proto {
    /// Its place in `Parts::protos`.
    pub id: u32,
    pub compiled: Option<Compiled>,
    pub name: Text,
    pub params: Vec<Param>,
    /// Parameters that must be given; `self` does not count.
    pub required: usize,
    /// Its first parameter is `self`.
    pub is_method: bool,
    /// It is interpreted, and none of its variables is in a cell.
    pub is_simple: bool,
    pub slots: usize,
    pub cells: usize,
    pub captures: Vec<Capture>,
    /// The statement that declares it.
    pub at: Span,
    pub body: Block,
}

#[derive(Debug)]
pub struct Param {
    pub name: Text,
    pub place: Place,
    pub default: Option<Node>,
    /// As it was written, for `umbrix.firma`.
    pub ty: Option<umbrix_ast::Type>,
}

#[derive(Debug, Default)]
pub struct Block {
    /// Cells that start anew each time the block runs.
    pub fresh: std::ops::Range<u32>,
    pub steps: Vec<Step>,
}

#[derive(Debug)]
pub struct Step {
    pub kind: StepKind,
    pub span: Span,
}

#[derive(Debug)]
pub enum StepKind {
    Eval(Node),
    /// Gives a variable its value, new or not. Globals remember if they can change.
    Set {
        place: Place,
        value: Node,
        mutable: bool,
    },
    /// Changes a global declared somewhere else, if it exists and allows it.
    AssignGlobal { global: u32, value: Node },
    /// `x += e` on a variable of this frame, without copying its text.
    AddToSlot { slot: u32, value: Node },
    AddToGlobal { global: u32, value: Node },
    SetIndex { object: Node, index: Node, value: Node },
    SetField { object: Node, field: Text, value: Node },
    OpenMap {
        names: Vec<(Text, Place)>,
        rest: Option<Place>,
        mutable: bool,
        value: Node,
    },
    OpenList {
        names: Vec<Place>,
        rest: Option<Place>,
        mutable: bool,
        value: Node,
    },
    Shape(Arc<ShapeCode>),
    Contract { id: u32, methods: Vec<(Text, Arc<Proto>)> },
    Enum { place: Place, variants: Vec<Arc<VariantInfo>> },
    Use { path: String, alias: Option<Place> },
    Spawn(Arc<Proto>),
    Give(Option<Node>),
    Say(Node),
    When { condition: Node, then: Block, other: Option<Block> },
    Match { subject: Node, arms: Vec<Arm<Block>> },
    Times { count: Node, body: Block },
    While { condition: Node, body: Block },
    Each { var: Place, iterable: Node, body: Block },
    Pairs { key: Place, value: Place, iterable: Node, body: Block },
    Try { body: Block, error: Option<Place>, handler: Block },
    Stop,
    Skip,
    Fail(Box<Diagnostic>),
}

#[derive(Debug)]
pub struct Arm<T> {
    pub fresh: std::ops::Range<u32>,
    pub pattern: Pattern,
    pub guard: Option<Node>,
    pub body: T,
}

#[derive(Debug)]
pub enum Pattern {
    Anything,
    Equal(Node),
    /// The numbers from the first up to, but not including, the second.
    /// From, to, and whether the end is part of it.
    Within(Node, Node, bool),
    Bind(Place),
    Variant { path: Node, args: Vec<Pattern>, span: Span },
    List { items: Vec<Pattern>, rest: Option<Option<Place>> },
    Map(Vec<(Text, Pattern)>),
    Any(Vec<Pattern>),
}

#[derive(Debug)]
pub struct Node {
    pub op: Op,
    pub span: Span,
}

#[derive(Debug)]
pub enum Op {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(Text),
    Void,
    Read(Place),
    /// The first one if it already has a value, or else the second: an inner action names a
    /// variable that will hide another one.
    ReadLate(Place, Place),
    Template(Vec<Piece>),
    List(Vec<Item>),
    Map(Vec<(Text, Item)>),
    Lambda(Arc<Proto>),
    Shape { id: u32, fields: Vec<(Text, Node)> },
    Field { object: Box<Node>, name: Text },
    OptionalField { object: Box<Node>, name: Text },
    Index { object: Box<Node>, index: Box<Node> },
    Rescue { value: Box<Node>, fallback: Box<Node> },
    Bridge { lang: String, code: Box<Node> },
    If(Box<[Node; 3]>),
    Match { subject: Box<Node>, arms: Vec<Arm<Node>> },
    Spawn(Arc<Proto>),
    Neg(Box<Node>),
    Not(Box<Node>),
    And(Box<[Node; 2]>),
    Or(Box<[Node; 2]>),
    Binary { op: BinaryOp, sides: Box<[Node; 2]> },
    Call { callee: Box<Node>, args: Vec<Node> },
    CallGlobal { global: u32, args: Vec<Node> },
    /// `len(x)` or `math.sqrt(x)`: names of the runtime that nobody has redeclared.
    CallNative { native: Native, args: Vec<Node> },
    /// `objeto.nombre(...)`: runs a method without building an action for it.
    CallField { object: Box<Node>, name: Text, args: Vec<Node> },
    /// A call with `...lista` or `nombre: valor` among its arguments.
    CallMixed { callee: Box<Node>, args: Vec<Item>, named: Vec<(Text, Node)> },
    Fail(Box<Diagnostic>),
}

#[derive(Debug)]
pub enum Piece {
    Literal(Text),
    Value(Node),
}

#[derive(Debug)]
pub struct Item {
    pub node: Node,
    /// `...node`
    pub spread: bool,
}

#[derive(Debug)]
pub struct FieldInfo {
    pub name: Text,
    /// Evaluated with the globals only.
    pub default: Option<Arc<Proto>>,
}

/// A shape as written; `ShapeDef` adds what its contracts provide.
#[derive(Debug)]
pub struct ShapeCode {
    pub id: u32,
    pub name: Text,
    pub contracts: Vec<(u32, Text)>,
    pub fields: Vec<FieldInfo>,
    pub methods: Vec<(Text, Arc<Proto>)>,
}

#[derive(Debug)]
pub struct VariantInfo {
    pub set: Text,
    pub name: Text,
    pub fields: Vec<FieldInfo>,
}

/// What compiled code refers to by its number, in the order of the program.
#[derive(Debug, Clone, Default)]
pub struct Parts {
    /// The one of the file is first. An action comes before the ones inside it.
    pub protos: Vec<Option<Arc<Proto>>>,
    pub shapes: Vec<Arc<ShapeCode>>,
    pub contracts: Vec<Contract>,
    pub variants: Vec<Arc<VariantInfo>>,
}

/// The number of a contract and the actions it provides.
pub type Contract = (u32, Vec<(Text, Arc<Proto>)>);
