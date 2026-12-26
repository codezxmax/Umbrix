//! Tensors: grids of numbers of the same kind, for calculations over many of them at once.
//!
//! `data` is the value itself, `elements` works number by number and along the axes, `product`
//! multiplies matrices, `linear` solves equations and `files` saves them. Here are the
//! functions of the module `tensor` and the operators, that turn the values of a program into
//! tensors and back.

mod curves;
pub(crate) mod data;
mod elements;
mod files;
mod linear;
mod product;
mod random;
mod threads;

use crate::value::Value;
use crate::value_map::ValueMap;
use data::{count_of, filled, room, shape_text, with_kind, Kind, Real, Res};
use elements::{Pairwise, Side, Total};
use random::Random;
use std::sync::Arc;
use umbrix_ast::BinaryOp;

pub use data::Tensor;

fn made(t: Res<Tensor>) -> Res<Value> {
    t.map(|t| Value::Tensor(Arc::new(t)))
}

// ---------- From values to tensors ----------

/// A tensor, a number or a list of them as a tensor.
fn to_tensor(v: &Value, kind: Kind) -> Res<Arc<Tensor>> {
    if let Value::Tensor(t) = v {
        return Ok(Arc::clone(t));
    }
    let mut shape = Vec::new();
    measure(v, &mut shape)?;
    let count = count_of(&shape)?;
    with_kind!(kind, T => {
        let mut out = room(count)?;
        collect::<T>(v, &shape, &mut out)?;
        Ok(Arc::new(Tensor::new(shape, out)))
    })
}

/// The shape that the first elements of a list tell. The others are checked when copied.
fn measure(v: &Value, shape: &mut Vec<usize>) -> Res<()> {
    if let Value::List(l) = v {
        let l = l.borrow();
        shape.push(l.len());
        // A list may contain itself.
        if shape.len() > data::MAX_AXES {
            return Err(format!(
                "La lista tiene más de {} niveles: un tensor no admite tantos ejes",
                data::MAX_AXES
            ));
        }
        if let Some(first) = l.first() {
            measure(first, shape)?;
        }
    }
    Ok(())
}

fn collect<T: Real>(v: &Value, shape: &[usize], out: &mut Vec<T>) -> Res<()> {
    let number = |v: &Value| match v {
        Value::Int(n) => Some(T::of(*n as f64)),
        Value::Float(n) => Some(T::of(*n)),
        Value::Bool(b) => Some(if *b { T::ONE } else { T::ZERO }),
        _ => None,
    };
    let odd = |v: &Value| match v {
        Value::List(_) => "Las filas de un tensor deben tener el mismo largo".to_string(),
        Value::Tensor(_) => "Para juntar tensores usa tensor.apilar(lista) o tensor.unir(lista)".into(),
        other => format!("Un tensor solo contiene números, no '{}'", other.type_name()),
    };
    match (shape, v) {
        ([], v) => out.push(number(v).ok_or_else(|| odd(v))?),
        ([size, rest @ ..], Value::List(l)) => {
            let l = l.borrow();
            if l.len() != *size {
                return Err(format!(
                    "Las filas de un tensor deben tener el mismo largo: una tiene {} elementos y otra {}",
                    size,
                    l.len()
                ));
            }
            for v in l.iter() {
                match (rest, number(v)) {
                    ([], Some(n)) => out.push(n),
                    _ => collect(v, rest, out)?,
                }
            }
        }
        (_, Value::Int(_) | Value::Float(_) | Value::Bool(_)) => {
            return Err("En un tensor no se pueden mezclar números sueltos y filas".into())
        }
        (_, other) => return Err(odd(other)),
    }
    Ok(())
}

/// The numbers as nested lists.
pub fn to_list(t: &Tensor) -> Value {
    nested(t, 0, 0, &|v| Ok(Value::Float(v))).unwrap_or(Value::Void)
}

fn nested(t: &Tensor, axis: usize, at: usize, one: &dyn Fn(f64) -> Res<Value>) -> Res<Value> {
    let Some(&size) = t.shape().get(axis) else {
        return one(t.number(at));
    };
    let step: usize = t.shape()[axis + 1..].iter().product();
    (0..size)
        .map(|i| nested(t, axis + 1, at + i * step, one))
        .collect::<Res<Vec<_>>>()
        .map(Value::list)
}

/// What `x[i]` gives: a number, or what is left without the first axis.
pub fn at(t: &Tensor, i: usize) -> Res<Value> {
    if t.axes() == 1 {
        return Ok(Value::Float(t.number(i)));
    }
    let row = elements::cut(t, 0, i, i + 1, 1)?;
    let shape = t.shape()[1..].to_vec();
    made(Ok(row.with_shape(shape)))
}

/// Rows from `start` to before `end`, for `cortar`.
pub fn rows(t: &Tensor, start: i64, end: Option<i64>) -> Res<Value> {
    let Some(&size) = t.shape().first() else {
        return Err("Un tensor de un solo número no se puede cortar".into());
    };
    let (start, end) = limits(start, end, size);
    made(elements::cut(t, 0, start, end, 1))
}

/// As with lists: the negative ones count from the end and the rest is adjusted.
fn limits(start: i64, end: Option<i64>, size: usize) -> (usize, usize) {
    let place = |i: i64| {
        let i = if i < 0 { i.saturating_add(size as i64) } else { i };
        usize::try_from(i).unwrap_or(0).min(size)
    };
    let start = place(start);
    (start, end.map_or(size, place).max(start))
}

// ---------- Operators ----------

/// `a + b` and the others, when one of them is a tensor and the other a tensor or a number.
pub fn operate(op: BinaryOp, a: Value, b: Value) -> Option<Res<Value>> {
    let op = match op {
        BinaryOp::Add => Pairwise::Add,
        BinaryOp::Sub => Pairwise::Sub,
        BinaryOp::Mul => Pairwise::Mul,
        BinaryOp::Div if matches!(b, Value::Int(0)) || matches!(b, Value::Float(0.0)) => {
            return Some(Err("División por cero".into()))
        }
        BinaryOp::Div => Pairwise::Div,
        BinaryOp::Mod => Pairwise::Mod,
        _ => return None,
    };
    Some(elements::pairwise(op, side(a)?, side(b)?).map(Value::Tensor))
}

fn side(v: Value) -> Option<Side> {
    Some(match v {
        Value::Tensor(t) => Side::Tensor(t),
        Value::Int(n) => Side::Number(n as f64),
        Value::Float(n) => Side::Number(n),
        _ => return None,
    })
}

/// Adds without making another tensor, if nobody else is using it.
pub fn add_in_place(old: &mut Arc<Tensor>, more: &Tensor) -> bool {
    if old.shape() != more.shape() || old.kind() != more.kind() {
        return false;
    }
    with_kind!(more.kind(), T => {
        match Arc::get_mut(old).and_then(Tensor::items_mut::<T>) {
            Some(items) => {
                items.iter_mut().zip(more.items::<T>()).for_each(|(x, y)| *x += *y);
                true
            }
            None => false,
        }
    })
}

// ---------- Functions of the module ----------

/// The values given to a function, that knows how to read them.
struct Args<'a> {
    name: &'a str,
    items: &'a [Value],
}

impl Args<'_> {
    /// An argument that was given and is not `nulo`.
    fn given(&self, i: usize) -> Option<&Value> {
        self.items.get(i).filter(|v| !matches!(v, Value::Void))
    }

    fn wrong(&self, i: usize, wanted: &str) -> String {
        match self.items.get(i) {
            Some(v) => format!(
                "tensor.{}() esperaba {} en el argumento {}, no '{}'",
                self.name,
                wanted,
                i + 1,
                v.type_name()
            ),
            None => format!("A tensor.{}() le falta el argumento {}: {}", self.name, i + 1, wanted),
        }
    }

    fn tensor(&self, i: usize) -> Res<Arc<Tensor>> {
        match self.given(i) {
            Some(
                v @ (Value::Tensor(_)
                | Value::List(_)
                | Value::Int(_)
                | Value::Float(_)
                | Value::Bool(_)),
            ) => to_tensor(v, Kind::F64),
            _ => Err(self.wrong(i, "un tensor, una lista de números o un número")),
        }
    }

    /// A tensor that takes the precision of `like` if the program gave numbers or lists.
    fn tensor_like(&self, i: usize, like: &Tensor) -> Res<Arc<Tensor>> {
        match self.given(i) {
            Some(v @ (Value::List(_) | Value::Int(_) | Value::Float(_) | Value::Bool(_))) => {
                to_tensor(v, like.kind())
            }
            _ => self.tensor(i),
        }
    }

    fn side(&self, i: usize) -> Res<Side> {
        match self.given(i) {
            Some(Value::Int(n)) => Ok(Side::Number(*n as f64)),
            Some(Value::Float(n)) => Ok(Side::Number(*n)),
            _ => self.tensor(i).map(Side::Tensor),
        }
    }

    fn number(&self, i: usize) -> Res<f64> {
        match self.given(i) {
            Some(Value::Int(n)) => Ok(*n as f64),
            Some(Value::Float(n)) => Ok(*n),
            Some(Value::Tensor(t)) if t.len() == 1 => Ok(t.number(0)),
            _ => Err(self.wrong(i, "un número")),
        }
    }

    fn int(&self, i: usize) -> Res<i64> {
        match self.given(i) {
            Some(Value::Int(n)) => Ok(*n),
            _ => Err(self.wrong(i, "un número entero")),
        }
    }

    fn int_or(&self, i: usize, usual: i64) -> Res<i64> {
        self.given(i).map_or(Ok(usual), |_| self.int(i))
    }

    fn size(&self, i: usize) -> Res<usize> {
        let n = self.int(i)?;
        usize::try_from(n).map_err(|_| {
            format!("tensor.{}() no puede usar {} en el argumento {}: debe ser 0 o más", self.name, n, i + 1)
        })
    }

    fn size_or(&self, i: usize, usual: usize) -> Res<usize> {
        self.given(i).map_or(Ok(usual), |_| self.size(i))
    }

    fn flag(&self, i: usize) -> Res<bool> {
        match self.given(i) {
            None => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(self.wrong(i, "verdadero o falso")),
        }
    }

    fn text(&self, i: usize) -> Res<&str> {
        match self.given(i) {
            Some(Value::Text(t)) => Ok(t),
            _ => Err(self.wrong(i, "un texto")),
        }
    }

    fn kind(&self, i: usize) -> Res<Kind> {
        self.given(i).map_or(Ok(Kind::F64), |_| Kind::parse(self.text(i)?))
    }

    fn ints(&self, i: usize) -> Res<Vec<i64>> {
        match self.given(i) {
            Some(Value::Int(n)) => Ok(vec![*n]),
            Some(Value::List(l)) => l
                .borrow()
                .iter()
                .map(|v| match v {
                    Value::Int(n) => Ok(*n),
                    _ => Err(self.wrong(i, "una lista de enteros")),
                })
                .collect(),
            _ => Err(self.wrong(i, "una lista de enteros")),
        }
    }

    fn shape(&self, i: usize) -> Res<Vec<usize>> {
        self.ints(i)?
            .into_iter()
            .map(|n| usize::try_from(n).map_err(|_| format!("Un eje no puede medir {}", n)))
            .collect()
    }

    fn axis(&self, i: usize, t: &Tensor, usual: i64) -> Res<usize> {
        elements::check_axis(self.int_or(i, usual)?, t.axes())
    }

    /// Whole numbers from 0, as a list or a tensor, with their shape.
    fn places(&self, i: usize) -> Res<(Vec<usize>, Vec<usize>)> {
        let t = self.tensor(i)?;
        let mut out = Vec::with_capacity(t.len());
        for v in t.numbers() {
            if v < 0.0 || v.fract() != 0.0 || v > usize::MAX as f64 / 2.0 || v.is_nan() {
                return Err(format!(
                    "tensor.{}() necesita índices enteros desde 0, no {}",
                    self.name, v
                ));
            }
            out.push(v as usize);
        }
        Ok((out, t.shape().to_vec()))
    }

    fn random(&self, i: usize) -> Res<Random> {
        Ok(Random::new(match self.given(i) {
            Some(_) => self.int(i)? as u64,
            None => Random::any_seed(),
        }))
    }

    fn tensors(&self, i: usize) -> Res<Vec<Arc<Tensor>>> {
        let Some(Value::List(l)) = self.given(i) else {
            return Err(self.wrong(i, "una lista de tensores"));
        };
        let l = l.borrow();
        if l.is_empty() {
            return Err(format!("tensor.{}() necesita al menos un tensor", self.name));
        }
        // Numbers and lists take the precision of the first tensor among them.
        let kind = l.iter().find_map(|v| match v {
            Value::Tensor(t) => Some(t.kind()),
            _ => None,
        });
        l.iter().map(|v| to_tensor(v, kind.unwrap_or(Kind::F64))).collect()
    }
}

/// Runs a function of the module `tensor`.
pub fn call(name: &str, items: &[Value]) -> Res<Value> {
    let args = Args { name, items };
    let most = most_args(name);
    if items.len() > most {
        return Err(format!(
            "tensor.{}() recibe hasta {} argumento(s), y se le dieron {}",
            name,
            most,
            items.len()
        ));
    }
    if let Some(op) = pairwise_named(name) {
        return elements::pairwise(op, args.side(0)?, args.side(1)?).map(Value::Tensor);
    }
    if let Some(what) = total_named(name) {
        return total(what, &args);
    }
    Ok(match name {
        "crear" => {
            let kind = args.kind(1)?;
            let t = match args.given(0) {
                Some(Value::Tensor(t)) if args.given(1).is_none() => Arc::clone(t),
                Some(Value::Tensor(t)) => Arc::new(t.to_kind(kind)?),
                Some(Value::List(_) | Value::Int(_) | Value::Float(_) | Value::Bool(_)) => {
                    to_tensor(&items[0], kind)?
                }
                _ => return Err(args.wrong(0, "una lista de números")),
            };
            Value::Tensor(t)
        }
        "ceros" => made(Tensor::filled(args.shape(0)?, 0.0, args.kind(1)?))?,
        "unos" => made(Tensor::filled(args.shape(0)?, 1.0, args.kind(1)?))?,
        "lleno" => made(Tensor::filled(args.shape(0)?, args.number(1)?, args.kind(2)?))?,
        "rango" => made(range(&args))?,
        "identidad" => {
            let n = args.size(0)?;
            let count = count_of(&[n, n])?;
            made(with_kind!(args.kind(1)?, T => {
                let mut out = filled(count, T::ZERO)?;
                (0..n).for_each(|i| out[i * n + i] = T::ONE);
                Ok(Tensor::new(vec![n, n], out))
            }))?
        }
        "azar" | "normal" => {
            let shape = args.shape(0)?;
            let count = count_of(&shape)?;
            let mut random = args.random(1)?;
            made(with_kind!(args.kind(2)?, T => {
                let mut out = room(count)?;
                out.extend((0..count).map(|_| T::of(match name {
                    "azar" => random.uniform(),
                    _ => random.normal(),
                })));
                // Rounding to 32 bits may give 1, which is outside.
                if name == "azar" {
                    out.iter_mut().filter(|v| **v >= T::ONE).for_each(|v| *v = T::ZERO);
                }
                Ok(Tensor::new(shape, out))
            }))?
        }
        "permutacion" => {
            let n = count_of(&[args.size(0)?])?;
            let mut out: Vec<f64> = room(n)?;
            out.extend((0..n).map(|i| i as f64));
            args.random(1)?.shuffle(&mut out);
            made(Ok(Tensor::new(vec![n], out)))?
        }
        "uno_de" => {
            let (places, shape) = args.places(0)?;
            made(elements::one_hot(&places, &shape, args.size(1)?, args.kind(2)?))?
        }

        "forma" => {
            let shape = args.tensor(0)?.shape().to_vec();
            Value::list(shape.into_iter().map(|d| Value::Int(d as i64)).collect())
        }
        "tamano" => Value::Int(args.tensor(0)?.len() as i64),
        "precision" => Value::text(args.tensor(0)?.kind().name()),
        "como" => made(args.tensor(0)?.to_kind(Kind::parse(args.text(1)?)?))?,
        "lista" => to_list(&*args.tensor(0)?),
        "enteros" => nested(&*args.tensor(0)?, 0, 0, &|v| {
            if v.fract() != 0.0 || v.abs() >= 9.2e18 || v.is_nan() {
                return Err(format!(
                    "{} no es un número entero: redondea antes con tensor.redondear()",
                    v
                ));
            }
            Ok(Value::Int(v as i64))
        })?,
        "valor" => Value::Float(value_at(&args)?),

        "recortar" => {
            let (low, high) = (args.number(1)?, args.number(2)?);
            made(elements::clamp(&*args.tensor(0)?, low, high))?
        }
        "elegir" => {
            let (test, mut yes) = (args.tensor(0)?, args.tensor(1)?);
            let mut no = args.tensor_like(2, &yes)?;
            if matches!(args.given(2), Some(Value::Tensor(_))) {
                yes = args.tensor_like(1, &no)?;
            } else if !matches!(args.given(1), Some(Value::Tensor(_))) {
                // Two plain numbers follow the precision of the condition.
                yes = args.tensor_like(1, &test)?;
                no = args.tensor_like(2, &test)?;
            }
            made(elements::choose(&test, &yes, &no))?
        }

        "posicion_max" | "posicion_min" => {
            let largest = name == "posicion_max";
            let t = args.tensor(0)?;
            match args.given(1) {
                Some(_) => made(elements::best_place(&t, args.axis(1, &t, 0)?, largest))?,
                None => {
                    let flat = t.with_shape(vec![t.len()]);
                    Value::Int(elements::best_place(&flat, 0, largest)?.number(0) as i64)
                }
            }
        }
        "acumulada" => {
            let t = args.tensor(0)?;
            made(elements::running_sum(&t, args.axis(1, &t, -1)?))?
        }
        "orden" => {
            let t = args.tensor(0)?;
            made(elements::sorted_places(&t, args.axis(1, &t, -1)?))?
        }
        "donde" => made(elements::places_of(&*args.tensor(0)?))?,
        "softmax" | "log_softmax" => {
            let t = args.tensor(0)?;
            made(elements::softmax(&t, args.axis(1, &t, -1)?, name == "log_softmax"))?
        }

        "reformar" => made(elements::reshape(&*args.tensor(0)?, &args.ints(1)?))?,
        "transponer" => {
            let t = args.tensor(0)?;
            let order = match args.given(1) {
                None => (0..t.axes()).rev().collect(),
                Some(_) => args
                    .ints(1)?
                    .into_iter()
                    .map(|a| elements::check_axis(a, t.axes()))
                    .collect::<Res<Vec<_>>>()?,
            };
            made(elements::transpose(&t, &order))?
        }
        "unir" => {
            let parts = args.tensors(0)?;
            let axis = args.axis(1, &parts[0], 0)?;
            made(elements::join(&parts, axis))?
        }
        "apilar" => {
            let parts = args.tensors(0)?;
            let axis = elements::check_axis(args.int_or(1, 0)?, parts[0].axes() + 1)?;
            let parts = parts
                .iter()
                .map(|p| {
                    if p.shape() != parts[0].shape() {
                        return Err(format!(
                            "apilar() necesita tensores de la misma forma, y hay de {} y {}",
                            shape_text(parts[0].shape()),
                            shape_text(p.shape())
                        ));
                    }
                    let mut shape = p.shape().to_vec();
                    shape.insert(axis, 1);
                    count_of(&shape)?;
                    Ok(Arc::new(p.with_shape(shape)))
                })
                .collect::<Res<Vec<_>>>()?;
            made(elements::join(&parts, axis))?
        }
        "cortar" => {
            let t = args.tensor(0)?;
            let axis = elements::check_axis(args.int(1)?, t.axes())?;
            let end = args.given(3).map(|_| args.int(3)).transpose()?;
            let (start, end) = limits(args.int(2)?, end, t.shape()[axis]);
            made(elements::cut(&t, axis, start, end, args.size_or(4, 1)?))?
        }
        "tomar" => {
            let t = args.tensor(0)?;
            let (places, shape) = args.places(1)?;
            made(elements::take(&t, &places, &shape, args.axis(2, &t, 0)?))?
        }
        "juntar" => {
            let t = args.tensor(0)?;
            let (places, shape) = args.places(1)?;
            made(elements::pick(&t, &places, &shape, args.axis(2, &t, -1)?))?
        }
        "sumar_en" => {
            let shape = args.shape(0)?;
            let axis = elements::check_axis(args.int_or(3, 0)?, shape.len())?;
            let (places, _) = args.places(1)?;
            made(elements::add_at(&*args.tensor(2)?, &places, &shape, axis))?
        }
        "expandir" => made(elements::expand(&*args.tensor(0)?, &args.shape(1)?))?,
        "sumar_a" => made(elements::sum_to(&*args.tensor(0)?, &args.shape(1)?))?,
        "triangular" => made(elements::lower_triangle(&*args.tensor(0)?, args.int_or(1, 0)?))?,
        "rellenar" => made(pad(&args))?,

        "producto" => {
            let (a, b) = match args.given(0) {
                Some(Value::Tensor(a)) => (Arc::clone(a), args.tensor_like(1, a)?),
                _ => {
                    let b = args.tensor(1)?;
                    (args.tensor_like(0, &b)?, b)
                }
            };
            made(product::product(&a, &b, args.flag(2)?, args.flag(3)?))?
        }
        "resolver" => made(linear::solve(&*args.tensor(0)?, &*args.tensor(1)?))?,
        "svd" => {
            let (u, s, v) = linear::singular_values(&*args.tensor(0)?)?;
            Value::map(ValueMap::from([
                ("u", made(Ok(u))?),
                ("s", made(Ok(s))?),
                ("v", made(Ok(v))?),
            ]))
        }
        "convolucion" => {
            let x = args.tensor(0)?;
            let filters = args.tensor_like(1, &x)?;
            let (step, margin) = (args.size_or(2, 1)?, args.size_or(3, 0)?);
            made(product::convolve(&x, &filters, step, margin))?
        }
        "agrupar" => {
            let size = args.size(1)?;
            let largest = match args.given(3).map(|_| args.text(3)).transpose()? {
                None | Some("max") => true,
                Some("media") => false,
                Some(other) => {
                    return Err(format!("agrupar() junta con \"max\" o \"media\", no con '{}'", other))
                }
            };
            let step = args.size_or(2, size)?;
            made(product::pool(&*args.tensor(0)?, size, step, largest))?
        }
        "ventanas" => made(windows(&args, 1)?.open(&*args.tensor(0)?))?,
        "desde_ventanas" => made(windows(&args, 2)?.close(&*args.tensor(0)?, &args.shape(1)?))?,

        "guardar" => {
            save(&args)?;
            Value::Void
        }
        "cargar" => {
            let (tensors, notes) = files::load(args.text(0)?)?;
            let tensors: ValueMap = tensors
                .into_iter()
                .map(|(name, t)| (name.as_str().into(), Value::Tensor(t)))
                .collect::<Vec<(crate::text::Text, Value)>>()
                .into_iter()
                .collect();
            let notes: ValueMap = notes
                .iter()
                .map(|(name, text)| (name.as_str(), Value::text(text.as_str())))
                .collect();
            Value::map(ValueMap::from([
                ("tensores", Value::map(tensors)),
                ("datos", Value::map(notes)),
            ]))
        }
        "memoria" => {
            if args.given(0).is_some() {
                let megas = args.size(0)?.max(1);
                data::set_memory_limit(megas.saturating_mul(1 << 20));
            }
            let mega = |b: usize| Value::Float(b as f64 / 1_048_576.0);
            Value::map(ValueMap::from([
                ("usada", mega(data::memory_used())),
                ("limite", mega(data::memory_limit())),
            ]))
        }
        "hilos" => {
            if args.given(0).is_some() {
                threads::set_threads(args.size(0)?);
            }
            Value::Int(threads::threads() as i64)
        }
        _ => {
            return match elements::unary(name, &*args.tensor(0)?) {
                Some(t) => made(t),
                None => Err(format!("El módulo 'tensor' no tiene la función '{}'", name)),
            }
        }
    })
}

/// How many arguments the catalogue says that a function has.
fn most_args(name: &str) -> usize {
    use umbrix_ast::natives::NATIVES;
    let native = NATIVES.iter().find(|n| n.module == "tensor" && n.name == name);
    let args = native.and_then(|n| n.signature().split("->").next());
    args.map_or(0, |a| a.split(',').filter(|a| !a.trim().is_empty()).count())
}

fn pairwise_named(name: &str) -> Option<Pairwise> {
    Some(match name {
        "potencia" => Pairwise::Pow,
        "mayor" => Pairwise::Greater,
        "mayor_igual" => Pairwise::GreaterEqual,
        "menor" => Pairwise::Less,
        "menor_igual" => Pairwise::LessEqual,
        "igual" => Pairwise::Equal,
        "distinto" => Pairwise::Different,
        _ => return None,
    })
}

fn total_named(name: &str) -> Option<Total> {
    Some(match name {
        "suma" => Total::Sum,
        "media" => Total::Mean,
        "varianza" => Total::Variance,
        "max" => Total::Max,
        "min" => Total::Min,
        _ => return None,
    })
}

/// Without axes, a number of the language; with them, a tensor.
fn total(what: Total, args: &Args) -> Res<Value> {
    let t = args.tensor(0)?;
    let keep = args.flag(2)?;
    if args.given(1).is_none() && !keep {
        let all: Vec<usize> = (0..t.axes()).collect();
        // Not through a tensor of 32 bits, which would lose digits.
        if matches!(what, Total::Sum | Total::Mean) && t.kind() == Kind::F32 {
            let sum: f64 = t.items::<f32>().iter().map(|v| *v as f64).sum();
            if what == Total::Sum {
                return Ok(Value::Float(sum));
            }
            if t.len() > 0 {
                return Ok(Value::Float(sum / t.len() as f64));
            }
        }
        return Ok(Value::Float(elements::total(what, &t, &all, false)?.number(0)));
    }
    let axes = match args.given(1) {
        None => (0..t.axes()).collect(),
        Some(_) => {
            let mut axes = Vec::new();
            for axis in args.ints(1)? {
                let axis = elements::check_axis(axis, t.axes())?;
                if axes.contains(&axis) {
                    return Err(format!("El eje {} está repetido", axis));
                }
                axes.push(axis);
            }
            axes
        }
    };
    made(elements::total(what, &t, &axes, keep))
}

fn range(args: &Args) -> Res<Tensor> {
    let (start, end) = (args.number(0)?, args.number(1)?);
    let step = args.given(2).map_or(Ok(1.0), |_| args.number(2))?;
    if step == 0.0 {
        return Err("El paso de un rango no puede ser 0".into());
    }
    let count = ((end - start) / step).ceil().max(0.0);
    if !count.is_finite() || count > 1e15 {
        return Err(format!("El rango de {} a {} es demasiado grande", start, end));
    }
    let count = count as usize;
    with_kind!(args.kind(3)?, T => {
        let mut out = room(count)?;
        out.extend((0..count).map(|i| T::of(start + step * i as f64)));
        Ok(Tensor::new(vec![count], out))
    })
}

/// `valor(x)` of a single number, or `valor(x, [fila, columna])`.
fn value_at(args: &Args) -> Res<f64> {
    let t = args.tensor(0)?;
    if args.given(1).is_none() {
        return t.single().ok_or_else(|| {
            format!(
                "Este tensor tiene {} números: di cuál quieres con tensor.valor(x, [fila, columna])",
                t.len()
            )
        });
    }
    let index = args.ints(1)?;
    if index.len() != t.axes() {
        return Err(format!(
            "Para leer un número de un tensor de {} hacen falta {} índices, no {}",
            shape_text(t.shape()),
            t.axes(),
            index.len()
        ));
    }
    let mut at = 0;
    for (&i, &size) in index.iter().zip(t.shape()) {
        let place = usize::try_from(i).ok().filter(|p| *p < size);
        let place = place.ok_or_else(|| format!("Índice {} fuera de rango (longitud {})", i, size))?;
        at = at * size + place;
    }
    Ok(t.number(at))
}

fn pad(args: &Args) -> Res<Tensor> {
    let t = args.tensor(0)?;
    let wanted = || {
        format!(
            "rellenar() necesita una lista con [antes, después] para cada uno de los {} ejes",
            t.axes()
        )
    };
    let Some(Value::List(l)) = args.given(1) else {
        return Err(wanted());
    };
    let margins = l
        .borrow()
        .iter()
        .map(|v| match v {
            Value::List(pair) => match pair.borrow()[..] {
                [Value::Int(a), Value::Int(b)] if a >= 0 && b >= 0 => {
                    Ok((a as usize, b as usize))
                }
                _ => Err(wanted()),
            },
            _ => Err(wanted()),
        })
        .collect::<Res<Vec<_>>>()?;
    if margins.len() != t.axes() {
        return Err(wanted());
    }
    let value = args.given(2).map_or(Ok(0.0), |_| args.number(2))?;
    elements::pad(&t, &margins, value)
}

/// `alto, ancho, paso?, relleno?`, from the argument `i`.
fn windows(args: &Args, i: usize) -> Res<product::Windows> {
    Ok(product::Windows {
        size: [args.size(i)?, args.size(i + 1)?],
        step: args.size_or(i + 2, 1)?,
        margin: args.size_or(i + 3, 0)?,
    })
}

fn save(args: &Args) -> Res<()> {
    let path = args.text(0)?;
    let Some(Value::Map(map)) = args.given(1) else {
        return Err(args.wrong(1, "un mapa de tensores por su nombre"));
    };
    let tensors = map
        .borrow()
        .iter()
        .map(|(name, v)| match v {
            Value::Tensor(t) => Ok((name.to_string(), Arc::clone(t))),
            other => Err(format!(
                "'{}' es '{}', y solo se pueden guardar tensores",
                name,
                other.type_name()
            )),
        })
        .collect::<Res<files::Named>>()?;
    let notes = match args.given(2) {
        None => Vec::new(),
        Some(Value::Map(notes)) => notes
            .borrow()
            .iter()
            .map(|(name, v)| match v {
                Value::Text(t) => Ok((name.to_string(), t.to_string())),
                other => Err(format!(
                    "Los datos que acompañan a los tensores son textos, y '{}' es '{}'",
                    name,
                    other.type_name()
                )),
            })
            .collect::<Res<Vec<_>>>()?,
        Some(_) => return Err(args.wrong(2, "un mapa de textos")),
    };
    files::save(path, &tensors, &notes)
}
