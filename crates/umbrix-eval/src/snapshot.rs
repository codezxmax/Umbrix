//! Copies values into a `Send` form so a background task can use them on another thread.
//!
//! Values are reference counted with `Rc`, which cannot cross threads. The graph is
//! therefore flattened into indexed nodes (sharing and cycles are preserved) and
//! rebuilt on the other side. The background block works on its own copy: it sees
//! every variable, but its changes do not reach the original program.

use crate::channel::Channel;
use crate::ir::{Proto, VariantInfo};
use crate::native::Native;
use crate::remote::Remote;
use crate::task::Task;
use crate::tensor::Tensor;
use crate::text::Text;
use crate::value::{CellRef, Closure, ShapeDef, ShapeInstance, Value, VariantValue};
use crate::value_map::ValueMap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
enum Flat {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(Text),
    Builtin(Native),
    Constructor(Arc<VariantInfo>),
    Task(Arc<Task>),
    Channel(Arc<Channel>),
    Remote(Arc<Remote>),
    Tensor(Arc<Tensor>),
    Void,
    /// Any value that others may share, by node number.
    Node(usize),
}

enum Node {
    Bytes(Vec<u8>),
    List(Vec<Flat>),
    Map(Vec<(Text, Flat)>),
    Shape(Arc<ShapeDef>, Vec<(Text, Flat)>),
    Variant(Arc<VariantInfo>, Vec<Flat>),
    Action {
        proto: Arc<Proto>,
        upvalues: Vec<usize>,
        this: Option<Flat>,
    },
    Cell(Option<Flat>),
}

/// Copy of one or more values that may share parts.
pub struct Snapshot {
    nodes: Vec<Node>,
    roots: Vec<Option<Flat>>,
}

enum Pending {
    Value(Value),
    Cell(CellRef),
}

#[derive(Default)]
struct Freezer {
    ids: HashMap<*const (), usize>,
    queue: Vec<Pending>,
}

impl Freezer {
    fn id(&mut self, ptr: *const (), item: impl FnOnce() -> Pending) -> usize {
        *self.ids.entry(ptr).or_insert_with(|| {
            self.queue.push(item());
            self.queue.len() - 1
        })
    }

    fn cell(&mut self, cell: &CellRef) -> usize {
        self.id(Rc::as_ptr(cell).cast(), || Pending::Cell(Rc::clone(cell)))
    }

    fn value(&mut self, v: &Value) -> Flat {
        let ptr: *const () = match v {
            Value::Int(v) => return Flat::Int(*v),
            Value::Float(v) => return Flat::Float(*v),
            Value::Bool(v) => return Flat::Bool(*v),
            Value::Text(v) => return Flat::Text(v.clone()),
            Value::Builtin(v) => return Flat::Builtin(*v),
            Value::Constructor(v) => return Flat::Constructor(Arc::clone(v)),
            Value::Task(t) => return Flat::Task(Arc::clone(t)),
            Value::Channel(c) => return Flat::Channel(Arc::clone(c)),
            Value::Remote(r) => return Flat::Remote(Arc::clone(r)),
            Value::Tensor(t) => return Flat::Tensor(Arc::clone(t)),
            Value::Void => return Flat::Void,
            Value::Bytes(b) => Rc::as_ptr(b).cast(),
            Value::List(l) => Rc::as_ptr(l).cast(),
            Value::Map(m) => Rc::as_ptr(m).cast(),
            Value::Shape(s) => Rc::as_ptr(s).cast(),
            Value::Variant(x) => Rc::as_ptr(x).cast(),
            Value::Action(a) => Rc::as_ptr(a).cast(),
        };
        Flat::Node(self.id(ptr, || Pending::Value(v.clone())))
    }

    fn fields<'v>(
        &mut self,
        fields: impl Iterator<Item = (&'v Text, &'v Value)>,
    ) -> Vec<(Text, Flat)> {
        fields.map(|(k, v)| (k.clone(), self.value(v))).collect()
    }

    fn node(&mut self, at: usize) -> Node {
        let value = match &self.queue[at] {
            Pending::Cell(c) => {
                let c = Rc::clone(c);
                let inside = c.borrow();
                return Node::Cell(inside.as_ref().map(|v| self.value(v)));
            }
            Pending::Value(v) => v.clone(),
        };
        match &value {
            Value::Bytes(b) => Node::Bytes(b.borrow().clone()),
            Value::List(l) => Node::List(l.borrow().iter().map(|v| self.value(v)).collect()),
            Value::Map(m) => Node::Map(self.fields(m.borrow().iter())),
            Value::Shape(s) => Node::Shape(Arc::clone(&s.def), self.fields(s.view().iter())),
            Value::Variant(x) => Node::Variant(
                Arc::clone(&x.info),
                x.values.iter().map(|v| self.value(v)).collect(),
            ),
            Value::Action(a) => Node::Action {
                proto: Arc::clone(&a.proto),
                upvalues: a.upvalues.iter().map(|c| self.cell(c)).collect(),
                this: a.this.as_ref().map(|v| self.value(v)),
            },
            _ => unreachable!("simple values are not queued"),
        }
    }
}

/// Rebuilds values. Lists, maps, shapes and cells may be part of a cycle, so they are made
/// empty first; actions and variants cannot change, so they are made when needed.
struct Thawer<'s> {
    nodes: &'s [Node],
    lists: HashMap<usize, Rc<RefCell<Vec<Value>>>>,
    maps: HashMap<usize, Rc<RefCell<ValueMap>>>,
    shapes: HashMap<usize, Rc<ShapeInstance>>,
    cells: HashMap<usize, CellRef>,
    fixed: HashMap<usize, Value>,
}

impl Thawer<'_> {
    fn value(&mut self, v: &Flat) -> Value {
        let i = match v {
            Flat::Int(v) => return Value::Int(*v),
            Flat::Float(v) => return Value::Float(*v),
            Flat::Bool(v) => return Value::Bool(*v),
            Flat::Text(v) => return Value::Text(v.clone()),
            Flat::Builtin(v) => return Value::Builtin(*v),
            Flat::Constructor(v) => return Value::Constructor(Arc::clone(v)),
            Flat::Task(t) => return Value::Task(Arc::clone(t)),
            Flat::Channel(c) => return Value::Channel(Arc::clone(c)),
            Flat::Remote(r) => return Value::Remote(Arc::clone(r)),
            Flat::Tensor(t) => return Value::Tensor(Arc::clone(t)),
            Flat::Void => return Value::Void,
            Flat::Node(i) => *i,
        };
        match &self.nodes[i] {
            Node::List(_) => Value::List(Rc::clone(&self.lists[&i])),
            Node::Map(_) => Value::Map(Rc::clone(&self.maps[&i])),
            Node::Shape(..) => Value::Shape(Rc::clone(&self.shapes[&i])),
            Node::Cell(_) => unreachable!("cells are not values"),
            Node::Bytes(data) => {
                let made = || crate::bytes::new(data.clone());
                self.fixed.entry(i).or_insert_with(made).clone()
            }
            Node::Variant(info, values) => {
                if let Some(done) = self.fixed.get(&i) {
                    return done.clone();
                }
                let values = values.iter().map(|v| self.value(v)).collect();
                let made = Value::Variant(Rc::new(VariantValue {
                    info: Arc::clone(info),
                    values,
                }));
                self.fixed.insert(i, made.clone());
                made
            }
            Node::Action {
                proto,
                upvalues,
                this,
            } => {
                if let Some(done) = self.fixed.get(&i) {
                    return done.clone();
                }
                let this = this.as_ref().map(|v| self.value(v));
                let made = Value::Action(Rc::new(Closure {
                    proto: Arc::clone(proto),
                    upvalues: upvalues.iter().map(|c| Rc::clone(&self.cells[c])).collect(),
                    this,
                }));
                self.fixed.insert(i, made.clone());
                made
            }
        }
    }

    fn fields(&mut self, fields: &[(Text, Flat)]) -> Vec<(Text, Value)> {
        fields
            .iter()
            .map(|(k, v)| (k.clone(), self.value(v)))
            .collect()
    }
}

impl Snapshot {
    /// Copies several values at once, keeping what they share.
    pub fn capture<'v>(values: impl IntoIterator<Item = Option<&'v Value>>) -> Self {
        let mut fz = Freezer::default();
        let roots = values
            .into_iter()
            .map(|v| v.map(|v| fz.value(v)))
            .collect();
        let mut nodes = Vec::new();
        // The queue grows while it is processed; node ids follow queue order.
        while nodes.len() < fz.queue.len() {
            nodes.push(fz.node(nodes.len()));
        }
        Self { nodes, roots }
    }

    pub fn of(value: &Value) -> Self {
        Self::capture([Some(value)])
    }

    /// The only value of a snapshot made with `of`. Each call makes a new copy.
    pub fn value(&self) -> Value {
        self.restore().pop().flatten().unwrap_or(Value::Void)
    }

    /// Rebuilds every value on the current thread.
    pub fn restore(&self) -> Vec<Option<Value>> {
        let mut th = Thawer {
            nodes: &self.nodes,
            lists: HashMap::new(),
            maps: HashMap::new(),
            shapes: HashMap::new(),
            cells: HashMap::new(),
            fixed: HashMap::new(),
        };
        for (i, node) in self.nodes.iter().enumerate() {
            match node {
                Node::List(_) => {
                    th.lists.insert(i, Rc::default());
                }
                Node::Map(_) => {
                    th.maps.insert(i, Rc::default());
                }
                Node::Shape(def, _) => {
                    let shape = ShapeInstance::with_fields(Arc::clone(def), Vec::new());
                    th.shapes.insert(i, Rc::new(shape));
                }
                Node::Cell(_) => {
                    th.cells.insert(i, Rc::default());
                }
                Node::Bytes(_) | Node::Variant(..) | Node::Action { .. } => {}
            }
        }
        for (i, node) in self.nodes.iter().enumerate() {
            match node {
                Node::List(items) => {
                    let items = items.iter().map(|v| th.value(v)).collect();
                    *th.lists[&i].borrow_mut() = items;
                }
                Node::Map(items) => {
                    let items = th.fields(items);
                    *th.maps[&i].borrow_mut() = items.into_iter().collect();
                }
                Node::Shape(_, items) => {
                    let items = th.fields(items);
                    th.shapes[&i].replace(items);
                }
                Node::Cell(inside) => {
                    let inside = inside.as_ref().map(|v| th.value(v));
                    *th.cells[&i].borrow_mut() = inside;
                }
                Node::Bytes(_) | Node::Variant(..) | Node::Action { .. } => {}
            }
        }
        self.roots
            .iter()
            .map(|r| r.as_ref().map(|v| th.value(v)))
            .collect()
    }
}
