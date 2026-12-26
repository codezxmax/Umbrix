//! What each variable, field and list of a program can hold.
//!
//! The types written in a program are not a promise: `fijo n: int = json.parse(t)` may leave
//! a text in `n`, and the interpreter goes on with it. So nothing here comes from them. The
//! whole program is walked again and again, adding to each variable what may reach it, until
//! nothing changes. What is left out cannot happen, and only then can a variable be a plain
//! number.
//!
//! Lists that may meet in one variable share what is known of their elements (a "class");
//! that keeps the analysis small and accounts for two names of the same list. What goes to a
//! place that is not followed (JSON, a channel, a native that is not listed in `native`)
//! joins the class `ANYWHERE`, which holds everything that comes from outside as well.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use umbrix_ast::natives::NATIVES;
use umbrix_ast::BinaryOp;
use umbrix_eval::ir::*;
use umbrix_eval::compiled::NativeGlobal;
use umbrix_eval::native::Native;

/// Kinds of values, as bits.
pub mod kind {
    pub const INT: u16 = 1;
    pub const FLOAT: u16 = 2;
    pub const BOOL: u16 = 4;
    pub const TEXT: u16 = 8;
    pub const VOID: u16 = 16;
    pub const LIST: u16 = 32;
    pub const MAP: u16 = 64;
    pub const SHAPE: u16 = 128;
    pub const OPTION: u16 = 256;
    /// Actions, natives and options that wait for their data.
    pub const ACTION: u16 = 512;
    /// Tensors, tasks and channels.
    pub const OTHER: u16 = 1024;
    pub const ALL: u16 = 2047;
    pub const NUMBER: u16 = INT | FLOAT;
}
use kind::*;

/// A set of small numbers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Set(Vec<u64>);

impl Set {
    pub fn one(i: u32) -> Self {
        let mut out = Self::default();
        out.insert(i);
        out
    }

    pub fn insert(&mut self, i: u32) -> bool {
        let (word, bit) = (i as usize / 64, 1 << (i % 64));
        if self.0.len() <= word {
            self.0.resize(word + 1, 0);
        }
        let is_new = self.0[word] & bit == 0;
        self.0[word] |= bit;
        is_new
    }

    fn join(&mut self, other: &Self) -> bool {
        let mut changed = false;
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            changed |= *b & !*a != 0;
            *a |= b;
        }
        changed
    }

    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().enumerate().flat_map(|(w, bits)| {
            (0..64).filter(move |b| bits & (1 << b) != 0).map(move |b| w as u32 * 64 + b)
        })
    }

    pub fn contains(&self, i: u32) -> bool {
        self.0.get(i as usize / 64).is_some_and(|w| w & (1 << (i % 64)) != 0)
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|w| *w == 0)
    }

    /// Its only number, if it has just one.
    pub fn only(&self) -> Option<u32> {
        let mut all = self.iter();
        all.next().filter(|_| all.next().is_none())
    }
}

type Class = u32;
/// Class of the values that go to, or come from, places that are not followed.
const ANYWHERE: Class = 0;

/// The values that may be somewhere.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ty {
    pub kinds: u16,
    /// Declarations of the shapes, by their number for the interpreter.
    pub shapes: Set,
    /// Options, by their place in `Parts::variants`.
    pub options: Set,
    /// What an action may be. See `Callable`.
    pub actions: Set,
    /// What the elements of the list are.
    items: Option<Class>,
    /// And the values of the map.
    values: Option<Class>,
}

impl Ty {
    fn plain(kinds: u16) -> Self {
        Self {
            kinds,
            ..Self::default()
        }
    }

    /// For the translator, where a value could be anything.
    pub fn unknown() -> Self {
        Self::plain(ALL)
    }

    pub fn is(&self, kinds: u16) -> bool {
        self.kinds != 0 && self.kinds & !kinds == 0
    }

    pub fn may(&self, kinds: u16) -> bool {
        self.kinds & kinds != 0
    }

    fn without(mut self, kinds: u16) -> Self {
        self.kinds &= !kinds;
        self
    }
}

/// Places that hold values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Spot {
    Slot(u32, u32),
    Cell(u32, u32),
    Global(u32),
    /// What an action gives.
    Result(u32),
    /// A field of a shape, by the address of its shared name.
    Field(u32, u32),
    /// A piece of the data of an option.
    Data(u32, u32),
    /// The elements of a list, or the values of a map, made at some point of the program.
    Made(usize),
}

/// What a global always is, because only its declaration gives it a value and it runs
/// before anything else.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fixed {
    Action(u32),
    /// The options from the first to before the second.
    Options(u32, u32),
}

/// A shape whose objects always have their declared fields, in order.
#[derive(Debug, Default)]
pub struct ShapeFacts {
    pub fields: Vec<String>,
    pub is_regular: bool,
    /// All its actions, also the ones from contracts.
    pub methods: Vec<(String, u32)>,
}

pub struct Facts<'p> {
    pub parts: &'p Parts,
    classes: Vec<Ty>,
    parents: Vec<Class>,
    spots: HashMap<Spot, Class>,
    /// Class of each outer variable of each action.
    outer: Vec<Vec<Class>>,
    fields: HashMap<String, u32>,
    pub shapes: HashMap<u32, ShapeFacts>,
    pub fixed: HashMap<u32, Fixed>,
    /// Whether each action may end without `dar`.
    pub falls: Vec<bool>,
    types: HashMap<*const Node, Ty>,
    current: u32,
    changed: bool,
    variant_ids: HashMap<*const VariantInfo, u32>,
    /// First and last option of the declaration of each one.
    pub siblings: Vec<(u32, u32)>,
    /// What the runtime gives, by the number of its global.
    pub natives: Vec<NativeGlobal>,
}

/// Follows the program until nothing new is learnt.
pub fn infer<'p>(
    parts: &'p Parts,
    main: &'p Proto,
    natives: Vec<NativeGlobal>,
) -> Facts<'p> {
    // Among the actions from outside there is always one that nobody knows.
    let unknown = parts.protos.len() + parts.variants.len() + NATIVES.len();
    let anywhere = Ty {
        kinds: ALL,
        items: Some(ANYWHERE),
        values: Some(ANYWHERE),
        actions: Set::one(unknown as u32),
        ..Ty::default()
    };
    let mut facts = Facts {
        parts,
        classes: vec![anywhere],
        parents: vec![ANYWHERE],
        spots: HashMap::new(),
        outer: vec![Vec::new(); parts.protos.len()],
        fields: HashMap::new(),
        shapes: HashMap::new(),
        fixed: HashMap::new(),
        falls: vec![true; parts.protos.len()],
        types: HashMap::new(),
        current: 0,
        changed: true,
        variant_ids: HashMap::new(),
        siblings: Vec::new(),
        natives,
    };
    for (i, v) in parts.variants.iter().enumerate() {
        facts.variant_ids.insert(Arc::as_ptr(v), i as u32);
    }
    facts.declare(main);
    let mut rounds = 0;
    while std::mem::take(&mut facts.changed) {
        rounds += 1;
        assert!(rounds < 10_000, "el análisis no termina");
        for proto in parts.protos.iter().flatten() {
            facts.action(proto);
        }
        facts.outsiders();
    }
    facts
}

impl<'p> Facts<'p> {
    // ---------- What the program declares ----------

    fn declare(&mut self, main: &'p Proto) {
        let mut times: HashMap<u32, usize> = HashMap::new();
        let mut steps = Vec::new();
        for proto in self.parts.protos.iter().flatten() {
            all_steps(&proto.body, &mut steps);
        }
        self.siblings = vec![(0, 0); self.parts.variants.len()];
        for step in &steps {
            match &step.kind {
                StepKind::Set {
                    place: Place::Global(g),
                    ..
                } => *times.entry(*g).or_default() += 1,
                StepKind::Enum { place, variants } => {
                    if let Place::Global(g) = place {
                        *times.entry(*g).or_default() += 1;
                    }
                    let ids: Vec<u32> = variants.iter().map(|v| self.variant_id(v)).collect();
                    if let (Some(first), Some(last)) = (ids.first(), ids.last()) {
                        for id in &ids {
                            self.siblings[*id as usize] = (*first, *last);
                        }
                    }
                }
                _ => {}
            }
        }
        for step in &main.body.steps {
            match &step.kind {
                StepKind::Set {
                    place: Place::Global(g),
                    value,
                    ..
                } if times[g] == 1 => match &value.op {
                    Op::Lambda(proto) if proto.name.as_str() != "<lambda>" => {
                        self.fixed.insert(*g, Fixed::Action(proto.id));
                    }
                    _ => break,
                },
                StepKind::Enum {
                    place: Place::Global(g),
                    variants,
                } if times[g] == 1 && !variants.is_empty() => {
                    let first = self.variant_id(&variants[0]);
                    let end = first + variants.len() as u32;
                    self.fixed.insert(*g, Fixed::Options(first, end));
                }
                StepKind::Set {
                    place: Place::Global(_),
                    ..
                }
                | StepKind::Enum { .. }
                | StepKind::Shape(_)
                | StepKind::Contract { .. } => {}
                _ => break,
            }
        }
        for code in &self.parts.shapes {
            let mut methods: Vec<(String, u32)> =
                code.methods.iter().map(|(n, p)| (n.to_string(), p.id)).collect();
            for (id, _) in &code.contracts {
                for (_, given) in self.parts.contracts.iter().filter(|(c, _)| c == id) {
                    for (name, proto) in given {
                        if !methods.iter().any(|(n, _)| name.as_str() == n) {
                            methods.push((name.to_string(), proto.id));
                        }
                    }
                }
            }
            let fields: Vec<String> = code.fields.iter().map(|f| f.name.to_string()).collect();
            // A field hides an action with its name, which the usual checks forbid.
            let clash = methods.iter().any(|(n, _)| fields.contains(n));
            match self.shapes.get_mut(&code.id) {
                // Two declarations with one number: nothing is certain about them.
                Some(old) => {
                    old.is_regular = false;
                    old.methods.extend(methods);
                }
                None => {
                    let facts = ShapeFacts {
                        fields,
                        is_regular: !clash,
                        methods,
                    };
                    self.shapes.insert(code.id, facts);
                }
            }
        }
    }

    pub fn variant_id(&self, info: &Arc<VariantInfo>) -> u32 {
        self.variant_ids[&Arc::as_ptr(info)]
    }

    // ---------- Classes ----------

    fn find(&self, mut c: Class) -> Class {
        while self.parents[c as usize] != c {
            c = self.parents[c as usize];
        }
        c
    }

    fn class(&mut self, spot: Spot) -> Class {
        if let Some(&c) = self.spots.get(&spot) {
            return self.find(c);
        }
        let c = self.classes.len() as Class;
        self.classes.push(Ty::default());
        self.parents.push(c);
        self.spots.insert(spot, c);
        c
    }

    fn known(&self, c: Class) -> Ty {
        self.classes[self.find(c) as usize].clone()
    }

    /// A value may be in a class.
    fn flow(&mut self, ty: &Ty, into: Class) {
        if ty.kinds == 0 {
            return;
        }
        let c = self.find(into) as usize;
        let old = &mut self.classes[c];
        let mut changed = ty.kinds & !old.kinds != 0;
        old.kinds |= ty.kinds;
        changed |= old.shapes.join(&ty.shapes);
        changed |= old.options.join(&ty.options);
        changed |= old.actions.join(&ty.actions);
        let (items, values) = (old.items, old.values);
        if items.is_none() && ty.items.is_some() {
            old.items = ty.items;
            changed = true;
        }
        if values.is_none() && ty.values.is_some() {
            old.values = ty.values;
            changed = true;
        }
        self.changed |= changed;
        for (a, b) in [(items, ty.items), (values, ty.values)] {
            if let (Some(a), Some(b)) = (a, b) {
                self.unify(a, b);
            }
        }
    }

    fn unify(&mut self, a: Class, b: Class) {
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return;
        }
        // The class of everything keeps its number.
        let (keep, gone) = if b == ANYWHERE { (b, a) } else { (a, b) };
        self.parents[gone as usize] = keep;
        self.changed = true;
        let ty = std::mem::take(&mut self.classes[gone as usize]);
        self.flow(&ty, keep);
    }

    fn join(&mut self, a: Ty, b: &Ty) -> Ty {
        for (x, y) in [(a.items, b.items), (a.values, b.values)] {
            if let (Some(x), Some(y)) = (x, y) {
                self.unify(x, y);
            }
        }
        let mut out = a;
        out.kinds |= b.kinds;
        out.shapes.join(&b.shapes);
        out.options.join(&b.options);
        out.actions.join(&b.actions);
        out.items = out.items.or(b.items);
        out.values = out.values.or(b.values);
        out
    }

    fn items(&self, ty: &Ty) -> Ty {
        ty.items.map_or_else(Ty::default, |c| self.known(c))
    }

    fn values(&self, ty: &Ty) -> Ty {
        ty.values.map_or_else(Ty::default, |c| self.known(c))
    }

    /// A new list made at a point of the program.
    fn list_of(&mut self, made: usize, items: &Ty) -> Ty {
        let c = self.class(Spot::Made(made));
        self.flow(items, c);
        Ty {
            items: Some(c),
            ..Ty::plain(LIST)
        }
    }

    fn map_of(&mut self, made: usize, values: &Ty) -> Ty {
        let c = self.class(Spot::Made(made));
        self.flow(values, c);
        Ty {
            values: Some(c),
            ..Ty::plain(MAP)
        }
    }

    // ---------- Results, for the translator ----------

    pub fn of_node(&self, node: &Node) -> Ty {
        self.types.get(&(node as *const Node)).cloned().unwrap_or_default()
    }

    pub fn of_place(&self, proto: u32, place: Place) -> Ty {
        let spot = match place {
            Place::Slot(i) => Spot::Slot(proto, i),
            Place::Cell(i) => Spot::Cell(proto, i),
            Place::Global(i) => Spot::Global(i),
            Place::Upvalue(i) => {
                let outer = self.outer[proto as usize].get(i as usize);
                return outer.map_or_else(Ty::default, |&c| self.known(c));
            }
        };
        self.spots.get(&spot).map_or_else(Ty::default, |&c| self.known(c))
    }

    pub fn of_result(&self, proto: u32) -> Ty {
        let spot = self.spots.get(&Spot::Result(proto));
        spot.map_or_else(Ty::default, |&c| self.known(c))
    }

    pub fn of_items(&self, ty: &Ty) -> Ty {
        self.items(ty)
    }

    pub fn of_data(&self, variant: u32, i: u32) -> Ty {
        let spot = self.spots.get(&Spot::Data(variant, i));
        spot.map_or_else(Ty::default, |&c| self.known(c))
    }

    /// The action that a value always is, when it can be called directly.
    pub fn only_action(&self, ty: &Ty) -> Option<u32> {
        let only = ty.actions.only().filter(|_| ty.kinds == ACTION)?;
        let proto = self.parts.protos.get(only as usize)?.as_ref()?;
        // A method taken as a value also carries its `self`.
        (!proto.is_method).then_some(only)
    }

    /// The shapes that an object can be, when all of them always have their fields.
    pub fn regular_shapes(&self, ty: &Ty) -> Option<Vec<(u32, &ShapeFacts)>> {
        if ty.kinds != SHAPE || ty.shapes.is_empty() {
            return None;
        }
        ty.shapes
            .iter()
            .map(|id| self.shapes.get(&id).filter(|s| s.is_regular).map(|s| (id, s)))
            .collect()
    }

    // ---------- Actions ----------

    fn action(&mut self, proto: &'p Arc<Proto>) {
        self.current = proto.id;
        for (i, param) in proto.params.iter().enumerate() {
            let c = self.param(proto, i);
            if let Some(default) = &param.default {
                let ty = self.eval(default);
                self.flow(&ty, c);
            }
        }
        let falls = self.steps(&proto.body.steps);
        if falls && proto.id > 0 {
            let c = self.class(Spot::Result(proto.id));
            self.flow(&Ty::plain(VOID), c);
        }
        if self.falls[proto.id as usize] != falls {
            self.falls[proto.id as usize] = falls;
            self.changed = true;
        }
    }

    fn param(&mut self, proto: &Proto, i: usize) -> Class {
        self.spot(proto.id, proto.params[i].place)
    }

    fn spot(&mut self, proto: u32, place: Place) -> Class {
        match place {
            Place::Slot(i) => self.class(Spot::Slot(proto, i)),
            Place::Cell(i) => self.class(Spot::Cell(proto, i)),
            Place::Global(i) => self.class(Spot::Global(i)),
            Place::Upvalue(i) => match self.outer[proto as usize].get(i as usize) {
                Some(&c) => self.find(c),
                // Its outer action has not been walked: this one cannot be running yet.
                None => self.class(Spot::Made(usize::MAX)),
            },
        }
    }

    /// The actions that reached code that is not followed: it may call them with anything.
    fn outsiders(&mut self) {
        let any = self.known(ANYWHERE);
        for a in any.actions.clone().iter() {
            let args = vec![any.clone(); self.arity(a)];
            let given = self.call_one(a, &args);
            self.flow(&given, ANYWHERE);
        }
        // Each shape is the `self` of its own actions.
        let shapes: Vec<(u32, Vec<u32>)> = self
            .shapes
            .iter()
            .map(|(id, s)| (*id, s.methods.iter().map(|(_, p)| *p).collect()))
            .collect();
        for (id, methods) in shapes {
            for p in methods {
                let Some(proto) = &self.parts.protos[p as usize] else {
                    continue;
                };
                let c = self.param(proto, 0);
                let this = Ty {
                    shapes: Set::one(id),
                    ..Ty::plain(SHAPE)
                };
                self.flow(&this, c);
            }
            // `"{x:.2}"` hands the format over.
            for name in ["con_formato", "to_format"] {
                for p in self.method(id, name) {
                    self.call_proto(p, &[Ty::plain(TEXT)]);
                }
            }
        }
    }

    fn arity(&self, action: u32) -> usize {
        let protos = self.parts.protos.len();
        let a = action as usize;
        if a < protos {
            let proto = self.parts.protos[a].as_ref();
            return proto.map_or(0, |p| p.params.len() - p.is_method as usize);
        }
        match self.parts.variants.get(a - protos) {
            Some(v) => v.fields.len(),
            None => 4,
        }
    }

    fn option_action(&self, variant: u32) -> u32 {
        self.parts.protos.len() as u32 + variant
    }

    fn native_action(&self, native: Native) -> u32 {
        (self.parts.protos.len() + self.parts.variants.len()) as u32 + native.index() as u32
    }

    /// Calls one of the actions that a value can be.
    fn call_one(&mut self, action: u32, args: &[Ty]) -> Ty {
        let protos = self.parts.protos.len() as u32;
        if action < protos {
            return self.call_proto(action, args);
        }
        let variant = action - protos;
        if (variant as usize) < self.parts.variants.len() {
            return self.construct(variant, args);
        }
        let index = variant as usize - self.parts.variants.len();
        if index >= NATIVES.len() {
            return self.unknown(args);
        }
        // Two uses of a native through a value share what they make.
        self.native(Native::at(index), args, usize::MAX - index - 1)
    }

    fn call_proto(&mut self, id: u32, args: &[Ty]) -> Ty {
        let parts = self.parts;
        let Some(proto) = &parts.protos[id as usize] else {
            return Ty::default();
        };
        let hidden = proto.is_method as usize;
        for (i, arg) in args.iter().enumerate() {
            if i + hidden < proto.params.len() {
                let c = self.param(proto, i + hidden);
                self.flow(arg, c);
            }
        }
        let c = self.class(Spot::Result(id));
        self.known(c)
    }

    fn construct(&mut self, variant: u32, args: &[Ty]) -> Ty {
        let parts = self.parts;
        let info = &parts.variants[variant as usize];
        for (i, field) in info.fields.iter().enumerate() {
            let c = self.class(Spot::Data(variant, i as u32));
            if let Some(arg) = args.get(i) {
                self.flow(arg, c);
            }
            if let Some(default) = &field.default {
                let ty = self.call_proto(default.id, &[]);
                self.flow(&ty, c);
            }
        }
        Ty {
            options: Set::one(variant),
            ..Ty::plain(OPTION)
        }
    }

    /// Something that is not followed takes the arguments, and may give anything.
    fn unknown(&mut self, args: &[Ty]) -> Ty {
        for a in args {
            self.flow(a, ANYWHERE);
        }
        self.known(ANYWHERE)
    }

    fn call(&mut self, callee: &Ty, args: &[Ty]) -> Ty {
        let mut out = Ty::default();
        for a in callee.actions.clone().iter() {
            let given = self.call_one(a, args);
            out = self.join(out, &given);
        }
        out
    }

    /// A call whose arguments do not have a known order.
    fn call_mixed(&mut self, callee: &Ty, args: &[Ty]) -> Ty {
        let mut all = Ty::default();
        for a in args {
            all = self.join(all, a);
        }
        let mut out = Ty::default();
        for a in callee.actions.clone().iter() {
            let args = vec![all.clone(); self.arity(a)];
            let given = self.call_one(a, &args);
            out = self.join(out, &given);
        }
        out
    }

    // ---------- Shapes ----------

    fn field_class(&mut self, shape: u32, name: &str) -> Class {
        let next = self.fields.len() as u32;
        let name = *self.fields.entry(name.to_string()).or_insert(next);
        self.class(Spot::Field(shape, name))
    }

    /// An object may get fields that its declaration does not have.
    fn grows(&mut self, shape: u32) {
        if let Some(s) = self.shapes.get_mut(&shape) {
            if std::mem::take(&mut s.is_regular) {
                self.changed = true;
            }
        }
    }

    fn has_field(&self, shape: u32, name: &str) -> bool {
        self.shapes.get(&shape).is_some_and(|s| s.fields.iter().any(|f| f == name))
    }

    /// Every field that the objects of a type may have.
    fn all_fields(&mut self, ty: &Ty) -> Ty {
        let names: Vec<String> = self.fields.keys().cloned().collect();
        let mut out = Ty::default();
        for id in ty.shapes.iter() {
            for name in &names {
                let c = self.field_class(id, name);
                let inside = self.known(c);
                out = self.join(out, &inside);
            }
        }
        out
    }

    fn set_field(&mut self, object: &Ty, name: &str, value: &Ty) {
        if let Some(c) = object.values.filter(|_| object.may(MAP)) {
            self.flow(value, c);
        }
        for id in object.shapes.iter() {
            if !self.has_field(id, name) {
                // Of the objects that get here, the ones of this shape would grow.
                self.grows(id);
            }
            let c = self.field_class(id, name);
            self.flow(value, c);
        }
    }

    /// The method of a shape with a name.
    pub fn method(&self, shape: u32, name: &str) -> Vec<u32> {
        let Some(s) = self.shapes.get(&shape) else {
            return Vec::new();
        };
        s.methods.iter().filter(|(n, _)| n == name).map(|(_, p)| *p).collect()
    }

    fn special(&self, ty: &Ty, names: [&str; 2]) -> Vec<u32> {
        let shapes = ty.shapes.iter();
        shapes.flat_map(|s| names.into_iter().flat_map(move |n| self.method(s, n))).collect()
    }

    fn field(&mut self, object: &Ty, name: &str) -> Ty {
        let mut out = Ty::default();
        if object.may(MAP) {
            out = self.values(object);
        }
        for id in object.shapes.iter() {
            let c = self.field_class(id, name);
            let inside = self.known(c);
            out = self.join(out, &inside);
            for p in self.method(id, name) {
                out.kinds |= ACTION;
                out.actions.insert(p);
            }
        }
        for v in object.options.iter() {
            let parts = self.parts;
            let fields = &parts.variants[v as usize].fields;
            if let Some(i) = fields.iter().position(|f| f.name.as_str() == name) {
                let c = self.class(Spot::Data(v, i as u32));
                let inside = self.known(c);
                out = self.join(out, &inside);
            }
        }
        out
    }

    /// Everything that can be reached from a value.
    fn reach(&mut self, ty: &Ty) -> Ty {
        let mut out = Ty::default();
        let mut seen: HashSet<Class> = HashSet::new();
        let mut pending = vec![ty.clone()];
        let mut done = Ty::default();
        while let Some(ty) = pending.pop() {
            out = self.join(out, &ty);
            for c in [ty.items, ty.values].into_iter().flatten() {
                if seen.insert(self.find(c)) {
                    pending.push(self.known(c));
                }
            }
            for s in ty.shapes.iter() {
                if done.shapes.insert(s) {
                    let one = Ty {
                        shapes: Set::one(s),
                        ..Ty::plain(SHAPE)
                    };
                    let inside = self.all_fields(&one);
                    pending.push(inside);
                }
            }
            for v in ty.options.iter() {
                if done.options.insert(v) {
                    for i in 0..self.parts.variants[v as usize].fields.len() {
                        let c = self.class(Spot::Data(v, i as u32));
                        pending.push(self.known(c));
                    }
                }
            }
        }
        out
    }

    /// Two values are compared: a shape inside them may do it with an action of its own.
    fn compared(&mut self, a: &Ty, b: &Ty, names: [&str; 2]) {
        let is_special =
            |s: &ShapeFacts| s.methods.iter().any(|(n, _)| names.contains(&n.as_str()));
        if !self.shapes.values().any(is_special) {
            return;
        }
        let a = self.reach(a);
        let b = self.reach(b);
        let all = self.join(a, &b);
        for p in self.special(&all, names) {
            self.call_proto(p, std::slice::from_ref(&all));
        }
    }

    fn equality(&mut self, a: &Ty, b: &Ty) {
        self.compared(a, b, ["igual", "equals"]);
    }

    fn ordering(&mut self, a: &Ty, b: &Ty) {
        self.compared(a, b, ["comparar", "compare"]);
    }

    // ---------- Operations ----------

    fn binary(&mut self, op: BinaryOp, a: &Ty, b: &Ty, made: usize) -> Ty {
        let names = match op {
            BinaryOp::Add => ["mas", "plus"],
            BinaryOp::Sub => ["menos", "minus"],
            BinaryOp::Mul => ["por", "times"],
            BinaryOp::Div => ["entre", "over"],
            BinaryOp::Mod => ["resto", "rem"],
            BinaryOp::Eq | BinaryOp::Neq => {
                self.equality(a, b);
                return Ty::plain(BOOL);
            }
            BinaryOp::Lt | BinaryOp::Lte | BinaryOp::Gt | BinaryOp::Gte => {
                self.ordering(a, b);
                return Ty::plain(BOOL);
            }
            BinaryOp::And | BinaryOp::Or => return Ty::plain(BOOL),
            BinaryOp::Range | BinaryOp::UpTo => return self.list_of(made, &Ty::plain(INT)),
        };
        let mut out = Ty::default();
        if a.may(INT) && b.may(INT) {
            out.kinds |= INT;
        }
        if (a.may(FLOAT) && b.may(NUMBER)) || (a.may(NUMBER) && b.may(FLOAT)) {
            out.kinds |= FLOAT;
        }
        if op == BinaryOp::Add && a.may(TEXT) && b.may(TEXT) {
            out.kinds |= TEXT;
        }
        // With a tensor on either side the result is another one.
        out.kinds |= (a.kinds | b.kinds) & OTHER;
        for p in self.special(a, names) {
            let given = self.call_proto(p, std::slice::from_ref(b));
            out = self.join(out, &given);
        }
        if matches!(op, BinaryOp::Add | BinaryOp::Mul) {
            for p in self.special(b, names) {
                let given = self.call_proto(p, std::slice::from_ref(a));
                out = self.join(out, &given);
            }
        }
        out
    }

    /// What a native gives, and what it does with its arguments.
    fn native(&mut self, native: Native, args: &[Ty], made: usize) -> Ty {
        let none = Ty::default();
        let arg = |i: usize| args.get(i).unwrap_or(&none);
        let plain = Ty::plain;
        match native.full_name() {
            "say" | "print" => plain(VOID),
            "len" | "int" | "index_of" | "char_code" | "math.floor" | "math.ceil"
            | "math.trunc" | "time.now" | "math.random_int" => {
                if native.full_name() == "index_of" {
                    self.equality(arg(0), arg(1));
                }
                plain(INT)
            }
            name if name.starts_with("bits.") => plain(INT),
            "float" | "math.sqrt" | "math.pow" | "math.sin" | "math.cos" | "math.tan"
            | "math.asin" | "math.acos" | "math.atan" | "math.atan2" | "math.sinh" | "math.cosh"
            | "math.tanh" | "math.log" | "math.log10" | "math.exp" | "math.random" => plain(FLOAT),
            "text" | "type_of" | "upper" | "lower" | "trim" | "join" | "replace"
            | "from_code" | "format" | "json.stringify" => plain(TEXT),
            "contains" => {
                self.equality(arg(0), arg(1));
                plain(BOOL)
            }
            "starts_with" | "ends_with" => plain(BOOL),
            "math.min" | "math.max" => {
                let both = arg(0).may(INT) && arg(1).may(INT);
                let float = arg(0).may(FLOAT) || arg(1).may(FLOAT);
                plain(if both { INT } else { 0 } | if float { FLOAT } else { 0 })
            }
            "math.abs" => plain(arg(0).kinds & NUMBER),
            "math.round" => plain(match args.len() {
                1 => INT,
                2 => FLOAT,
                _ => NUMBER,
            }),
            "push" => {
                if let Some(c) = arg(0).items {
                    self.flow(arg(1), c);
                }
                plain(VOID)
            }
            "pop" => self.items(arg(0)),
            "remove" => {
                let (a, b) = (self.items(arg(0)), self.values(arg(0)));
                self.join(a, &b)
            }
            "split" => self.list_of(made, &plain(TEXT)),
            "keys" => self.list_of(made, &plain(TEXT)),
            "range" => self.list_of(made, &plain(INT)),
            "values" => {
                let (a, b) = (self.values(arg(0)), self.all_fields(arg(0)));
                let inside = self.join(a, &b);
                self.list_of(made, &inside)
            }
            "reverse" | "slice" => {
                let mut out = plain(arg(0).kinds & (TEXT | OTHER));
                if arg(0).may(LIST) {
                    let inside = self.items(arg(0));
                    let list = self.list_of(made, &inside);
                    out = self.join(out, &list);
                }
                out
            }
            "sort" => {
                let inside = self.items(arg(0));
                self.ordering(&inside, &inside);
                self.list_of(made, &inside)
            }
            "sort_by" => {
                let inside = self.items(arg(0));
                let key = self.call(arg(1), std::slice::from_ref(&inside));
                self.ordering(&key, &key);
                self.list_of(made, &inside)
            }
            "map" => {
                let inside = self.items(arg(0));
                let given = self.call(arg(1), &[inside]);
                self.list_of(made, &given)
            }
            "filter" => {
                let inside = self.items(arg(0));
                self.call(arg(1), std::slice::from_ref(&inside));
                self.list_of(made, &inside)
            }
            "reduce" => {
                let inside = self.items(arg(0));
                let c = self.class(Spot::Made(made));
                self.flow(arg(1), c);
                let so_far = self.known(c);
                let given = self.call(arg(2), &[so_far, inside]);
                self.flow(&given, c);
                self.known(c)
            }
            "sum" => {
                let inside = self.items(arg(0));
                let c = self.class(Spot::Made(made));
                self.flow(&plain(INT), c);
                self.flow(&inside.clone().without(!(SHAPE)), c);
                let so_far = self.known(c);
                let total = self.binary(BinaryOp::Add, &so_far, &inside, made);
                self.flow(&total, c);
                self.known(c)
            }
            "attempt" => {
                let given = self.call(arg(0), &[]);
                let inside = self.join(plain(BOOL | TEXT | VOID), &given);
                self.map_of(made, &inside)
            }
            "fail" => Ty::default(),
            // Everything else: its arguments may end anywhere, and give anything.
            _ => self.unknown(args),
        }
    }

    // ---------- Statements ----------

    /// Walks some statements and tells whether whatever follows them can run.
    fn steps(&mut self, steps: &'p [Step]) -> bool {
        let mut goes_on = true;
        // The steps after one that stops are translated too.
        for step in steps {
            goes_on &= self.step(step);
        }
        goes_on
    }

    fn set(&mut self, place: Place, ty: &Ty) {
        let c = self.spot(self.current, place);
        self.flow(ty, c);
    }

    fn step(&mut self, step: &'p Step) -> bool {
        match &step.kind {
            StepKind::Eval(node) => {
                self.eval(node);
                !always_fails(node)
            }
            StepKind::Set { place, value, .. } => {
                let ty = self.eval(value);
                self.set(*place, &ty);
                true
            }
            StepKind::AssignGlobal { global, value } => {
                let ty = self.eval(value);
                self.set(Place::Global(*global), &ty);
                true
            }
            StepKind::AddToSlot { slot, value } => {
                self.add_to(Place::Slot(*slot), value, step);
                true
            }
            StepKind::AddToGlobal { global, value } => {
                self.add_to(Place::Global(*global), value, step);
                true
            }
            StepKind::SetIndex {
                object,
                index,
                value,
            } => {
                let v = self.eval(value);
                let object = self.eval(object);
                let index = self.eval(index);
                if let Some(c) = object.items.filter(|_| object.may(LIST)) {
                    self.flow(&v, c);
                }
                if let Some(c) = object.values.filter(|_| object.may(MAP)) {
                    self.flow(&v, c);
                }
                // `objeto["campo"] = v`, with any name.
                if index.may(TEXT) {
                    for id in object.shapes.iter() {
                        self.grows(id);
                        let names: Vec<String> = self.fields.keys().cloned().collect();
                        for name in names {
                            let c = self.field_class(id, &name);
                            self.flow(&v, c);
                        }
                    }
                }
                true
            }
            StepKind::SetField {
                object,
                field,
                value,
            } => {
                let v = self.eval(value);
                let object = self.eval(object);
                self.set_field(&object, field, &v);
                true
            }
            StepKind::OpenMap {
                names,
                rest,
                value,
                ..
            } => {
                let source = self.eval(value);
                let (a, b) = (self.values(&source), self.all_fields(&source));
                let any = self.join(a, &b);
                for (name, place) in names {
                    let inside = match source.is(SHAPE) {
                        true => self.field(&source, name),
                        false => any.clone(),
                    };
                    let inside = self.join(Ty::plain(VOID), &inside);
                    self.set(*place, &inside);
                }
                if let Some(rest) = rest {
                    let map = self.map_of(step as *const Step as usize, &any);
                    self.set(*rest, &map);
                }
                true
            }
            StepKind::OpenList {
                names,
                rest,
                value,
                ..
            } => {
                let source = self.eval(value);
                let inside = self.items(&source);
                for place in names {
                    self.set(*place, &inside);
                }
                if let Some(rest) = rest {
                    let list = self.list_of(step as *const Step as usize, &inside);
                    self.set(*rest, &list);
                }
                true
            }
            StepKind::Shape(code) => {
                for field in &code.fields {
                    self.field_class(code.id, &field.name);
                }
                true
            }
            StepKind::Contract { .. } => true,
            StepKind::Enum { place, variants } => {
                let mut inside = Ty::default();
                for v in variants {
                    let id = self.variant_id(v);
                    if v.fields.is_empty() {
                        inside.kinds |= OPTION;
                        inside.options.insert(id);
                    } else {
                        inside.kinds |= ACTION;
                        inside.actions.insert(self.option_action(id));
                        self.construct(id, &[]);
                    }
                }
                let map = self.map_of(step as *const Step as usize, &inside);
                self.set(*place, &map);
                true
            }
            StepKind::Use { .. } => true,
            StepKind::Spawn(proto) => {
                self.task(proto);
                true
            }
            StepKind::Give(value) => {
                let ty = match value {
                    Some(node) => self.eval(node),
                    None => Ty::plain(VOID),
                };
                let c = self.class(Spot::Result(self.current));
                self.flow(&ty, c);
                false
            }
            StepKind::Say(node) => {
                self.eval(node);
                true
            }
            StepKind::When {
                condition,
                then,
                other,
            } => {
                self.eval(condition);
                let then = self.steps(&then.steps);
                let other = other.as_ref().is_none_or(|b| self.steps(&b.steps));
                then || other
            }
            StepKind::Match { subject, arms } => {
                let v = self.eval(subject);
                let mut goes_on = !self.covers(&v, arms);
                for arm in arms {
                    self.arm(arm, &v);
                    goes_on |= self.steps(&arm.body.steps);
                }
                goes_on
            }
            StepKind::Times { count, body } => {
                self.eval(count);
                self.steps(&body.steps);
                true
            }
            StepKind::While { condition, body } => {
                self.eval(condition);
                self.steps(&body.steps);
                !matches!(condition.op, Op::Bool(true)) || leaves(&body.steps)
            }
            StepKind::Each {
                var,
                iterable,
                body,
            } => {
                let source = self.eval(iterable);
                let inside = self.walked(&source);
                self.set(*var, &inside);
                self.steps(&body.steps);
                true
            }
            StepKind::Pairs {
                key,
                value,
                iterable,
                body,
            } => {
                let source = self.eval(iterable);
                let mut keys = Ty::default();
                let mut values = Ty::plain(source.kinds & TEXT);
                if source.may(LIST | TEXT) {
                    keys.kinds |= INT;
                    let inside = self.items(&source);
                    values = self.join(values, &inside);
                }
                if source.may(MAP | SHAPE) {
                    keys.kinds |= TEXT;
                    let (a, b) = (self.values(&source), self.all_fields(&source));
                    values = self.join(values, &a);
                    values = self.join(values, &b);
                }
                if source.may(OTHER) {
                    keys.kinds |= INT;
                    values.kinds |= OTHER | NUMBER | BOOL;
                }
                self.set(*key, &keys);
                self.set(*value, &values);
                self.steps(&body.steps);
                true
            }
            StepKind::Try {
                body,
                error,
                handler,
            } => {
                let body = self.steps(&body.steps);
                if let Some(place) = error {
                    self.set(*place, &Ty::plain(TEXT));
                }
                let handler = self.steps(&handler.steps);
                body || handler
            }
            StepKind::Stop | StepKind::Skip | StepKind::Fail(_) => false,
        }
    }

    fn add_to(&mut self, place: Place, more: &'p Node, step: &'p Step) {
        let more = self.eval(more);
        let c = self.spot(self.current, place);
        let old = self.known(c);
        let sum = self.binary(BinaryOp::Add, &old, &more, step as *const Step as usize);
        self.flow(&sum, c);
    }

    /// What `bucle x en` gives.
    fn walked(&mut self, source: &Ty) -> Ty {
        let mut out = self.items(source);
        if source.may(TEXT | MAP) {
            out.kinds |= TEXT;
        }
        // The values of a channel are copies that may come from anywhere.
        if source.may(OTHER) {
            let any = self.known(ANYWHERE);
            out = self.join(out, &any);
        }
        for p in self.special(source, ["proximo", "try_next"]) {
            let given = self.call_proto(p, &[]);
            let items = self.items(&given);
            out = self.join(out, &items);
        }
        for p in self.special(source, ["siguiente", "next"]) {
            let given = self.call_proto(p, &[]);
            out = self.join(out, &given.without(VOID));
        }
        out
    }

    /// Another thread runs `proto`, and what it gives comes back as a copy.
    fn task(&mut self, proto: &'p Arc<Proto>) {
        self.lambda(proto);
        let given = self.call_proto(proto.id, &[]);
        self.flow(&given, ANYWHERE);
    }

    fn lambda(&mut self, proto: &'p Arc<Proto>) -> Ty {
        let outer: Vec<Class> = proto
            .captures
            .iter()
            .map(|c| {
                let place = match c {
                    Capture::Cell(i) => Place::Cell(*i),
                    Capture::Upvalue(i) => Place::Upvalue(*i),
                };
                self.spot(self.current, place)
            })
            .collect();
        self.outer[proto.id as usize] = outer;
        Ty {
            actions: Set::one(proto.id),
            ..Ty::plain(ACTION)
        }
    }

    // ---------- Patterns ----------

    fn arm<T>(&mut self, arm: &'p Arm<T>, value: &Ty) {
        self.pattern(&arm.pattern, value);
        if let Some(guard) = &arm.guard {
            self.eval(guard);
        }
    }

    fn pattern(&mut self, pattern: &'p Pattern, value: &Ty) {
        match pattern {
            Pattern::Anything => {}
            Pattern::Equal(node) => {
                let expected = self.eval(node);
                self.equality(value, &expected);
            }
            Pattern::Within(from, to, _) => {
                self.eval(from);
                self.eval(to);
            }
            Pattern::Bind(place) => self.set(*place, value),
            Pattern::Variant { path, args, .. } => {
                self.eval(path);
                let named = self.variant_named(path);
                for v in value.options.clone().iter() {
                    if named.is_some_and(|n| n != v) {
                        continue;
                    }
                    for (i, p) in args.iter().enumerate() {
                        let c = self.class(Spot::Data(v, i as u32));
                        let inside = self.known(c);
                        self.pattern(p, &inside);
                    }
                }
                // Also walked when no value gets here yet, to know the types inside.
                if value.options.is_empty() {
                    args.iter().for_each(|p| self.pattern(p, &Ty::default()));
                }
            }
            Pattern::List { items, rest } => {
                let inside = self.items(value);
                items.iter().for_each(|p| self.pattern(p, &inside));
                if let Some(Some(place)) = rest {
                    let list = self.list_of(pattern as *const Pattern as usize, &inside);
                    self.set(*place, &list);
                }
            }
            Pattern::Map(fields) => {
                for (key, p) in fields {
                    let mut inside = self.values(value);
                    for id in value.shapes.iter() {
                        let c = self.field_class(id, key);
                        let field = self.known(c);
                        inside = self.join(inside, &field);
                    }
                    self.pattern(p, &inside);
                }
            }
            Pattern::Any(options) => options.iter().for_each(|p| self.pattern(p, value)),
        }
    }

    /// The option that `Figura.Circulo` always is.
    pub fn variant_named(&self, path: &Node) -> Option<u32> {
        let Op::Field { object, name } = &path.op else {
            return None;
        };
        let Op::Read(Place::Global(g)) = &object.op else {
            return None;
        };
        let Some(Fixed::Options(first, end)) = self.fixed.get(g) else {
            return None;
        };
        (*first..*end).find(|i| self.parts.variants[*i as usize].name.as_str() == name.as_str())
    }

    /// Whether some case always takes the value.
    pub fn covers<T>(&self, value: &Ty, arms: &[Arm<T>]) -> bool {
        let sure = || arms.iter().filter(|a| a.guard.is_none()).map(|a| &a.pattern);
        if sure().any(is_open) {
            return true;
        }
        let mut taken = Set::default();
        for p in sure() {
            self.taken(p, &mut taken);
        }
        // Nothing gets here at all, as far as is known.
        value.kinds == 0
            || (value.is(OPTION) && value.options.iter().all(|v| taken.contains(v)))
    }

    /// The options that a pattern takes with any data.
    fn taken(&self, pattern: &Pattern, out: &mut Set) {
        match pattern {
            Pattern::Equal(node) => {
                if let Some(v) = self.variant_named(node) {
                    out.insert(v);
                }
            }
            Pattern::Variant { path, args, .. } if args.iter().all(is_open) => {
                if let Some(v) = self.variant_named(path) {
                    out.insert(v);
                }
            }
            Pattern::Any(options) => options.iter().for_each(|p| self.taken(p, out)),
            _ => {}
        }
    }

    // ---------- Expressions ----------

    fn eval(&mut self, node: &'p Node) -> Ty {
        let ty = self.op(node);
        self.types.insert(node, ty.clone());
        ty
    }

    fn all(&mut self, nodes: &'p [Node]) -> Vec<Ty> {
        nodes.iter().map(|n| self.eval(n)).collect()
    }

    /// The elements of a list literal or a call, some with `...`.
    fn mixed(&mut self, items: &'p [Item]) -> Ty {
        let mut out = Ty::default();
        for item in items {
            let ty = self.eval(&item.node);
            let ty = match item.spread {
                false => ty,
                true => {
                    let inside = self.items(&ty);
                    self.join(Ty::plain(ty.kinds & TEXT), &inside)
                }
            };
            out = self.join(out, &ty);
        }
        out
    }

    fn global(&mut self, g: u32) -> Ty {
        let c = self.class(Spot::Global(g));
        let ty = self.known(c);
        if self.fixed.contains_key(&g) {
            return ty;
        }
        // Until the program gives it another value, it has the one of the runtime.
        match self.natives.get(g as usize) {
            Some(NativeGlobal::Function(native)) => {
                let native = Ty {
                    actions: Set::one(self.native_action(*native)),
                    ..Ty::plain(ACTION)
                };
                self.join(ty, &native)
            }
            Some(NativeGlobal::Module(_)) => {
                let any = self.known(ANYWHERE);
                self.join(ty, &any)
            }
            None => ty,
        }
    }

    /// `math.pi`, when nobody has declared another `math`.
    pub fn native_constant(&self, node: &Node) -> Option<f64> {
        let Op::Field { object, name } = &node.op else {
            return None;
        };
        let Op::Read(Place::Global(g)) = &object.op else {
            return None;
        };
        match self.natives.get(*g as usize) {
            Some(NativeGlobal::Module(module)) if !self.spots.contains_key(&Spot::Global(*g)) => {
                match (module.as_str(), name.as_str()) {
                    ("math", "pi") => Some(std::f64::consts::PI),
                    ("math", "e") => Some(std::f64::consts::E),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn op(&mut self, node: &'p Node) -> Ty {
        let made = node as *const Node as usize;
        match &node.op {
            Op::Int(_) => Ty::plain(INT),
            Op::Float(_) => Ty::plain(FLOAT),
            Op::Bool(_) => Ty::plain(BOOL),
            Op::Text(_) => Ty::plain(TEXT),
            Op::Void => Ty::plain(VOID),
            Op::Read(Place::Global(g)) => self.global(*g),
            Op::Read(place) => {
                let c = self.spot(self.current, *place);
                self.known(c)
            }
            Op::ReadLate(late, earlier) => {
                let c = self.spot(self.current, *late);
                let late = self.known(c);
                let earlier = match earlier {
                    Place::Global(g) => self.global(*g),
                    place => {
                        let c = self.spot(self.current, *place);
                        self.known(c)
                    }
                };
                self.join(late, &earlier)
            }
            Op::Template(pieces) => {
                for piece in pieces {
                    if let Piece::Value(e) = piece {
                        self.eval(e);
                    }
                }
                Ty::plain(TEXT)
            }
            Op::List(items) => {
                let inside = self.mixed(items);
                self.list_of(made, &inside)
            }
            Op::Map(entries) => {
                let mut inside = Ty::default();
                for (_, item) in entries {
                    let mut ty = self.eval(&item.node);
                    if item.spread {
                        let (a, b) = (self.values(&ty), self.all_fields(&ty));
                        ty = self.join(a, &b);
                    }
                    inside = self.join(inside, &ty);
                }
                self.map_of(made, &inside)
            }
            Op::Lambda(proto) => self.lambda(proto),
            Op::Shape { id, fields } => {
                let mut is_whole = self.shapes.contains_key(id);
                for (name, value) in fields {
                    let ty = self.eval(value);
                    is_whole &= self.has_field(*id, name);
                    let c = self.field_class(*id, name);
                    self.flow(&ty, c);
                }
                let parts = self.parts;
                for code in parts.shapes.iter().filter(|c| c.id == *id) {
                    for field in &code.fields {
                        if fields.iter().any(|(n, _)| *n == field.name) {
                            continue;
                        }
                        match &field.default {
                            Some(default) => {
                                let ty = self.call_proto(default.id, &[]);
                                let c = self.field_class(*id, &field.name);
                                self.flow(&ty, c);
                            }
                            None => is_whole = false,
                        }
                    }
                }
                if !is_whole {
                    self.grows(*id);
                }
                Ty {
                    shapes: Set::one(*id),
                    ..Ty::plain(SHAPE)
                }
            }
            Op::Field { .. } if self.native_constant(node).is_some() => Ty::plain(FLOAT),
            Op::Field { object, name } => {
                if let Some(v) = self.variant_named(node) {
                    self.eval(object);
                    let info = &self.parts.variants[v as usize];
                    if info.fields.is_empty() {
                        return Ty {
                            options: Set::one(v),
                            ..Ty::plain(OPTION)
                        };
                    }
                    self.construct(v, &[]);
                    return Ty {
                        actions: Set::one(self.option_action(v)),
                        ..Ty::plain(ACTION)
                    };
                }
                let object = self.eval(object);
                self.field(&object, name)
            }
            Op::OptionalField { object, name } => {
                let object = self.eval(object);
                let inside = self.field(&object, name);
                self.join(Ty::plain(VOID), &inside)
            }
            Op::Index { object, index } => {
                let object = self.eval(object);
                self.eval(index);
                let mut out = self.items(&object);
                out.kinds |= object.kinds & TEXT;
                if object.may(OTHER) {
                    // A tensor with fewer axes, or one of its numbers.
                    out.kinds |= OTHER | NUMBER | BOOL;
                }
                let (a, b) = (self.values(&object), self.all_fields(&object));
                out = self.join(out, &a);
                self.join(out, &b)
            }
            Op::Rescue { value, fallback } => {
                let value = self.eval(value).without(VOID);
                let fallback = self.eval(fallback);
                self.join(value, &fallback)
            }
            Op::Bridge { code, .. } => {
                self.eval(code);
                Ty::plain(TEXT)
            }
            Op::If(parts) => {
                let [condition, then, other] = &**parts;
                self.eval(condition);
                let then = self.eval(then);
                let other = self.eval(other);
                self.join(then, &other)
            }
            Op::Match { subject, arms } => {
                let v = self.eval(subject);
                let mut out = Ty::default();
                for arm in arms {
                    self.arm(arm, &v);
                    let ty = self.eval(&arm.body);
                    out = self.join(out, &ty);
                }
                out
            }
            Op::Spawn(proto) => {
                self.task(proto);
                Ty::plain(OTHER)
            }
            Op::Neg(inner) => {
                let ty = self.eval(inner);
                let mut out = Ty::plain(ty.kinds & (NUMBER | OTHER));
                for p in self.special(&ty, ["negar", "negate"]) {
                    let given = self.call_proto(p, &[]);
                    out = self.join(out, &given);
                }
                out
            }
            Op::Not(inner) => {
                self.eval(inner);
                Ty::plain(BOOL)
            }
            Op::And(sides) | Op::Or(sides) => {
                self.eval(&sides[0]);
                self.eval(&sides[1]);
                Ty::plain(BOOL)
            }
            Op::Binary { op, sides } => {
                let a = self.eval(&sides[0]);
                let b = self.eval(&sides[1]);
                self.binary(*op, &a, &b, made)
            }
            Op::Call { callee, args } => {
                let callee = self.eval(callee);
                let args = self.all(args);
                self.call(&callee, &args)
            }
            Op::CallGlobal { global, args } => {
                let callee = self.global(*global);
                let args = self.all(args);
                self.call(&callee, &args)
            }
            Op::CallNative { native, args } => {
                let args = self.all(args);
                self.native(*native, &args, made)
            }
            Op::CallField { object, name, args } => {
                if let Some(v) = self.fixed_option(object, name) {
                    self.eval(object);
                    let args = self.all(args);
                    return self.construct(v, &args);
                }
                let object = self.eval(object);
                let args = self.all(args);
                let callee = self.field(&object, name);
                let given = self.call(&callee, &args);
                if !object.may(OTHER) {
                    return given;
                }
                // `x.suma()` on a tensor, which gives numbers, lists or other tensors.
                let any = self.unknown(&args);
                self.join(given, &any)
            }
            Op::CallMixed {
                callee,
                args,
                named,
            } => {
                let callee = self.eval(callee);
                let mut all = vec![self.mixed(args)];
                for (_, node) in named {
                    all.push(self.eval(node));
                }
                self.call_mixed(&callee, &all)
            }
            Op::Fail(_) => Ty::default(),
        }
    }

    /// `Figura.Circulo(2.0)`
    pub fn fixed_option(&self, object: &Node, name: &str) -> Option<u32> {
        let Op::Read(Place::Global(g)) = &object.op else {
            return None;
        };
        let Some(Fixed::Options(first, end)) = self.fixed.get(g) else {
            return None;
        };
        let found = |i: &u32| self.parts.variants[*i as usize].name.as_str() == name;
        (*first..*end)
            .find(found)
            .filter(|v| !self.parts.variants[*v as usize].fields.is_empty())
    }
}

/// Every statement of an action, also the ones in blocks inside it.
pub fn all_steps<'p>(block: &'p Block, out: &mut Vec<&'p Step>) {
    for step in &block.steps {
        out.push(step);
        match &step.kind {
            StepKind::When { then, other, .. } => {
                all_steps(then, out);
                other.iter().for_each(|b| all_steps(b, out));
            }
            StepKind::Match { arms, .. } => arms.iter().for_each(|a| all_steps(&a.body, out)),
            StepKind::Times { body, .. }
            | StepKind::While { body, .. }
            | StepKind::Each { body, .. }
            | StepKind::Pairs { body, .. } => all_steps(body, out),
            StepKind::Try { body, handler, .. } => {
                all_steps(body, out);
                all_steps(handler, out);
            }
            _ => {}
        }
    }
}

/// Whether a pattern takes any value.
pub fn is_open(pattern: &Pattern) -> bool {
    match pattern {
        Pattern::Anything | Pattern::Bind(_) => true,
        Pattern::Any(options) => options.iter().any(is_open),
        _ => false,
    }
}

/// Whether some `parar` ends the loop with this body.
pub fn leaves(steps: &[Step]) -> bool {
    steps.iter().any(|s| match &s.kind {
        StepKind::Stop => true,
        StepKind::When { then, other, .. } => {
            leaves(&then.steps) || other.as_ref().is_some_and(|b| leaves(&b.steps))
        }
        StepKind::Match { arms, .. } => arms.iter().any(|a| leaves(&a.body.steps)),
        StepKind::Try { body, handler, .. } => leaves(&body.steps) || leaves(&handler.steps),
        _ => false,
    })
}

/// `fallar(...)` never gives a value.
fn always_fails(node: &Node) -> bool {
    match &node.op {
        Op::CallNative { native, .. } => {
            NATIVES[native.index()].module.is_empty() && native.name() == "fail"
        }
        Op::Fail(_) => true,
        _ => false,
    }
}
