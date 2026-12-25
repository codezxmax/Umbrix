//! Copies an environment into a `Send` form so `spawn` can hand it to another thread.
//!
//! Values are reference counted with `Rc`, which cannot cross threads. The graph is
//! therefore flattened into indexed nodes (sharing and cycles are preserved) and
//! rebuilt on the other side. The background block works on its own copy: it sees
//! every variable, but its changes do not reach the original program.

use crate::value::{Env, ShapeInstance, UserAction, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use umbrix_ast::{Param, Stmt};

enum FlatValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    Builtin(String),
    Void,
    List(usize),
    Map(usize),
    Shape(String, usize),
    Action(usize),
}

enum Node {
    List(Vec<FlatValue>),
    Map(Vec<(String, FlatValue)>),
    Action {
        name: String,
        params: Vec<Param>,
        body: Arc<Vec<Stmt>>,
        closure: usize,
    },
    Env {
        values: Vec<(String, FlatValue, bool)>,
        parent: Option<usize>,
    },
}

pub struct Snapshot {
    nodes: Vec<Node>,
    env: usize,
    globals: usize,
}

type ListRef = Rc<RefCell<Vec<Value>>>;
type MapRef = Rc<RefCell<HashMap<String, Value>>>;
type EnvRef = Rc<RefCell<Env>>;

enum Pending {
    List(ListRef),
    Map(MapRef),
    Action(Rc<UserAction>),
    Env(EnvRef),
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

    fn env(&mut self, env: &EnvRef) -> usize {
        self.id(Rc::as_ptr(env).cast(), || Pending::Env(Rc::clone(env)))
    }

    fn value(&mut self, v: &Value) -> FlatValue {
        match v {
            Value::Int(v) => FlatValue::Int(*v),
            Value::Float(v) => FlatValue::Float(*v),
            Value::Bool(v) => FlatValue::Bool(*v),
            Value::Text(v) => FlatValue::Text(v.clone()),
            Value::Builtin(v) => FlatValue::Builtin(v.clone()),
            Value::Void => FlatValue::Void,
            Value::List(l) => {
                FlatValue::List(self.id(Rc::as_ptr(l).cast(), || Pending::List(Rc::clone(l))))
            }
            Value::Map(m) => {
                FlatValue::Map(self.id(Rc::as_ptr(m).cast(), || Pending::Map(Rc::clone(m))))
            }
            Value::Shape(s) => FlatValue::Shape(
                s.name.clone(),
                self.id(Rc::as_ptr(&s.fields).cast(), || {
                    Pending::Map(Rc::clone(&s.fields))
                }),
            ),
            Value::Action(a) => {
                FlatValue::Action(self.id(Rc::as_ptr(a).cast(), || Pending::Action(Rc::clone(a))))
            }
        }
    }
}

impl Snapshot {
    pub fn capture(env: &EnvRef, globals: &EnvRef) -> Self {
        let mut fz = Freezer::default();
        let globals = fz.env(globals);
        let env = fz.env(env);
        let mut nodes = Vec::new();
        // The queue grows while it is processed; node ids follow queue order.
        while nodes.len() < fz.queue.len() {
            let node = match &fz.queue[nodes.len()] {
                Pending::List(l) => {
                    let l = Rc::clone(l);
                    let items = l.borrow().iter().map(|v| fz.value(v)).collect();
                    Node::List(items)
                }
                Pending::Map(m) => {
                    let m = Rc::clone(m);
                    let items = m
                        .borrow()
                        .iter()
                        .map(|(k, v)| (k.clone(), fz.value(v)))
                        .collect();
                    Node::Map(items)
                }
                Pending::Action(a) => {
                    let a = Rc::clone(a);
                    Node::Action {
                        name: a.name.clone(),
                        params: a.params.clone(),
                        body: Arc::clone(&a.body),
                        closure: fz.env(&a.closure),
                    }
                }
                Pending::Env(e) => {
                    let e = Rc::clone(e);
                    let e = e.borrow();
                    Node::Env {
                        values: e
                            .values
                            .iter()
                            .map(|(k, (v, mutable))| (k.clone(), fz.value(v), *mutable))
                            .collect(),
                        parent: e.parent.as_ref().map(|p| fz.env(p)),
                    }
                }
            };
            nodes.push(node);
        }
        Self {
            nodes,
            env,
            globals,
        }
    }

    /// Rebuilds the graph on the current thread. Returns `(env, globals)`.
    pub fn restore(self) -> (EnvRef, EnvRef) {
        let n = self.nodes.len();
        let mut lists: HashMap<usize, ListRef> = HashMap::new();
        let mut maps: HashMap<usize, MapRef> = HashMap::new();
        let mut envs: HashMap<usize, EnvRef> = HashMap::new();
        let mut actions: HashMap<usize, Rc<UserAction>> = HashMap::with_capacity(n);

        // Empty shells first, so cyclic references have something to point at.
        for (i, node) in self.nodes.iter().enumerate() {
            match node {
                Node::List(_) => {
                    lists.insert(i, Rc::default());
                }
                Node::Map(_) => {
                    maps.insert(i, Rc::default());
                }
                Node::Env { .. } => {
                    envs.insert(i, Env::new());
                }
                Node::Action { .. } => {}
            }
        }
        for (i, node) in self.nodes.iter().enumerate() {
            if let Node::Action {
                name,
                params,
                body,
                closure,
            } = node
            {
                let action = UserAction {
                    name: name.clone(),
                    params: params.clone(),
                    body: Arc::clone(body),
                    closure: Rc::clone(&envs[closure]),
                };
                actions.insert(i, Rc::new(action));
            }
        }

        let thaw = |v: FlatValue| match v {
            FlatValue::Int(v) => Value::Int(v),
            FlatValue::Float(v) => Value::Float(v),
            FlatValue::Bool(v) => Value::Bool(v),
            FlatValue::Text(v) => Value::Text(v),
            FlatValue::Builtin(v) => Value::Builtin(v),
            FlatValue::Void => Value::Void,
            FlatValue::List(i) => Value::List(Rc::clone(&lists[&i])),
            FlatValue::Map(i) => Value::Map(Rc::clone(&maps[&i])),
            FlatValue::Shape(name, i) => Value::Shape(ShapeInstance {
                name,
                fields: Rc::clone(&maps[&i]),
            }),
            FlatValue::Action(i) => Value::Action(Rc::clone(&actions[&i])),
        };
        for (i, node) in self.nodes.into_iter().enumerate() {
            match node {
                Node::List(items) => {
                    *lists[&i].borrow_mut() = items.into_iter().map(thaw).collect();
                }
                Node::Map(items) => {
                    *maps[&i].borrow_mut() = items.into_iter().map(|(k, v)| (k, thaw(v))).collect();
                }
                Node::Env { values, parent } => {
                    let mut e = envs[&i].borrow_mut();
                    e.values = values
                        .into_iter()
                        .map(|(k, v, mutable)| (k, (thaw(v), mutable)))
                        .collect();
                    e.parent = parent.map(|p| Rc::clone(&envs[&p]));
                }
                Node::Action { .. } => {}
            }
        }
        (Rc::clone(&envs[&self.env]), Rc::clone(&envs[&self.globals]))
    }
}
