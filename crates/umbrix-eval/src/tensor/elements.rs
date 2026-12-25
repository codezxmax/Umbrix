//! Calculations number by number, sums along the axes and changes of shape.

use super::data::{
    count_of, filled, room, shape_text, strides_of, with_kind, Curve, Kind, Real, Res, Tensor,
};
use super::threads::split;
use std::sync::Arc;

// ---------- Broadcasting ----------

/// Shape of an operation between two tensors: an axis of size 1, or that is missing on the
/// left, is repeated.
pub fn broadcast(a: &[usize], b: &[usize]) -> Res<Vec<usize>> {
    let axes = a.len().max(b.len());
    let size = |s: &[usize], i: usize| match (i + s.len()).checked_sub(axes) {
        Some(at) => s[at],
        None => 1,
    };
    (0..axes)
        .map(|i| match (size(a, i), size(b, i)) {
            (x, y) if x == y || y == 1 => Ok(x),
            (1, y) => Ok(y),
            _ => Err(format!(
                "Las formas {} y {} no calzan: cada eje, contando desde el último, debe medir lo mismo o 1",
                shape_text(a),
                shape_text(b)
            )),
        })
        .collect()
}

/// Steps to walk a tensor as if it had the shape `whole`: 0 where it is repeated.
pub fn broadcast_strides(shape: &[usize], whole: &[usize]) -> Vec<usize> {
    let own = strides_of(shape);
    let missing = whole.len() - shape.len();
    let mut out = vec![0; whole.len()];
    for (i, (&size, &step)) in shape.iter().zip(&own).enumerate() {
        if size != 1 {
            out[missing + i] = step;
        }
    }
    out
}

/// Calls `f` with the place of every element of `shape`, in order.
pub fn each_place(shape: &[usize], strides: &[usize], mut f: impl FnMut(usize)) {
    each_places(shape, [strides], |[p]| f(p));
}

/// The same for several tensors at once, each one with its own steps.
fn each_places<const N: usize>(
    shape: &[usize],
    strides: [&[usize]; N],
    mut f: impl FnMut([usize; N]),
) {
    if shape.contains(&0) {
        return;
    }
    let mut index = vec![0; shape.len()];
    let mut at = [0; N];
    loop {
        f(at);
        let mut axis = shape.len();
        loop {
            if axis == 0 {
                return;
            }
            axis -= 1;
            index[axis] += 1;
            for (at, steps) in at.iter_mut().zip(strides) {
                *at += steps[axis];
            }
            if index[axis] < shape[axis] {
                break;
            }
            for (at, steps) in at.iter_mut().zip(strides) {
                *at -= steps[axis] * shape[axis];
            }
            index[axis] = 0;
        }
    }
}

/// Two tensors walked together, without the axes that can be joined with their neighbour.
struct Pair {
    shape: Vec<usize>,
    a: Vec<usize>,
    b: Vec<usize>,
}

impl Pair {
    fn new(a: &[usize], b: &[usize], whole: &[usize]) -> Self {
        let (sa, sb) = (broadcast_strides(a, whole), broadcast_strides(b, whole));
        let mut out = Pair {
            shape: Vec::new(),
            a: Vec::new(),
            b: Vec::new(),
        };
        for i in 0..whole.len() {
            if whole[i] == 1 {
                continue;
            }
            if let (Some(size), Some(pa), Some(pb)) =
                (out.shape.last_mut(), out.a.last_mut(), out.b.last_mut())
            {
                if *pa == sa[i] * whole[i] && *pb == sb[i] * whole[i] {
                    *size *= whole[i];
                    (*pa, *pb) = (sa[i], sb[i]);
                    continue;
                }
            }
            out.shape.push(whole[i]);
            out.a.push(sa[i]);
            out.b.push(sb[i]);
        }
        out
    }
}

fn zip<T: Real>(a: &Tensor, b: &Tensor, f: impl Fn(T, T) -> T + Sync) -> Res<Tensor> {
    let whole = broadcast(a.shape(), b.shape())?;
    let count = count_of(&whole)?;
    let (x, y) = (a.items::<T>(), b.items::<T>());
    if a.shape() == b.shape() {
        let mut out = room(count)?;
        out.extend(x.iter().zip(y).map(|(x, y)| f(*x, *y)));
        return Ok(Tensor::new(whole, out));
    }
    let mut out = room(count)?;
    let mut pair = Pair::new(a.shape(), b.shape(), &whole);
    let inner = pair.shape.pop().unwrap_or(1);
    let steps = (pair.a.pop().unwrap_or(0), pair.b.pop().unwrap_or(0));
    if inner == 0 {
        return Ok(Tensor::new(whole, out));
    }
    each_places(&pair.shape, [&pair.a, &pair.b], |[p, q]| {
        match steps {
            (1, 1) => {
                let (x, y) = (&x[p..p + inner], &y[q..q + inner]);
                out.extend(x.iter().zip(y).map(|(x, y)| f(*x, *y)));
            }
            (1, 0) => {
                let y = y[q];
                out.extend(x[p..p + inner].iter().map(|x| f(*x, y)));
            }
            (0, 1) => {
                let x = x[p];
                out.extend(y[q..q + inner].iter().map(|y| f(x, *y)));
            }
            (s, t) => out.extend((0..inner).map(|i| f(x[p + i * s], y[q + i * t]))),
        }
    });
    Ok(Tensor::new(whole, out))
}

// ---------- Number by number ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pairwise {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
    Equal,
    Different,
}

/// Runs `$run` with the operation as an action between two numbers of type `$t`. Each one is
/// compiled apart, so the loops have no decisions inside.
macro_rules! with_pairwise {
    ($op:expr, $t:ident, $f:ident => $run:expr) => {{
        let truth = |b: bool| if b { $t::ONE } else { $t::ZERO };
        match $op {
            Pairwise::Add => { let $f = |x: $t, y: $t| x + y; $run }
            Pairwise::Sub => { let $f = |x: $t, y: $t| x - y; $run }
            Pairwise::Mul => { let $f = |x: $t, y: $t| x * y; $run }
            Pairwise::Div => { let $f = |x: $t, y: $t| x / y; $run }
            Pairwise::Mod => { let $f = |x: $t, y: $t| x % y; $run }
            Pairwise::Pow => { let $f = |x: $t, y: $t| Real::powf(x, y); $run }
            Pairwise::Greater => { let $f = |x: $t, y: $t| truth(x > y); $run }
            Pairwise::GreaterEqual => { let $f = |x: $t, y: $t| truth(x >= y); $run }
            Pairwise::Less => { let $f = |x: $t, y: $t| truth(x < y); $run }
            Pairwise::LessEqual => { let $f = |x: $t, y: $t| truth(x <= y); $run }
            Pairwise::Equal => { let $f = |x: $t, y: $t| truth(x == y); $run }
            Pairwise::Different => { let $f = |x: $t, y: $t| truth(x != y); $run }
        }
    }};
}

/// One side of an operation.
pub enum Side {
    Tensor(Arc<Tensor>),
    Number(f64),
}

/// The numbers of a tensor to write the result on them, if nobody else has the tensor.
fn take_over(x: &mut Arc<Tensor>, shape: &[usize]) -> bool {
    x.shape() == shape && Arc::get_mut(x).is_some_and(|x| match x.kind() {
        Kind::F32 => x.items_mut::<f32>().is_some(),
        Kind::F64 => x.items_mut::<f64>().is_some(),
    })
}

pub fn pairwise(op: Pairwise, a: Side, b: Side) -> Res<Arc<Tensor>> {
    let (mut a, mut b) = match (a, b) {
        (Side::Tensor(a), Side::Tensor(b)) => (a, b),
        (Side::Tensor(mut x), Side::Number(n)) => {
            // `x * x` and `raíz` are many times faster than a power.
            if op == Pairwise::Pow && n == 2.0 {
                return pairwise(Pairwise::Mul, Side::Tensor(Arc::clone(&x)), Side::Tensor(x));
            }
            return with_kind!(x.kind(), T => {
                let n = T::of(n);
                with_pairwise!(op, T, f => change_all::<T>(&mut x, |v| f(v, n)))
            })
            .map(|made| made.unwrap_or(x));
        }
        (Side::Number(n), Side::Tensor(mut x)) => {
            return with_kind!(x.kind(), T => {
                let n = T::of(n);
                with_pairwise!(op, T, f => change_all::<T>(&mut x, |v| f(n, v)))
            })
            .map(|made| made.unwrap_or(x));
        }
        (Side::Number(a), Side::Number(b)) => {
            let one = |v| Tensor::filled(vec![], v, Kind::F64).map(Arc::new);
            return pairwise(op, Side::Tensor(one(a)?), Side::Number(b));
        }
    };
    if a.kind() != b.kind() {
        a = Arc::new(a.to_kind(Kind::F64)?);
        b = Arc::new(b.to_kind(Kind::F64)?);
    }
    if a.shape() == b.shape() {
        let shape = a.shape().to_vec();
        let (on_a, on_b) = (take_over(&mut a, &shape), take_over(&mut b, &shape));
        if on_a || on_b {
            with_kind!(a.kind(), T => {
                if on_a {
                    let out = Arc::get_mut(&mut a).and_then(Tensor::items_mut::<T>);
                    let out = out.unwrap_or_default().iter_mut().zip(b.items::<T>());
                    with_pairwise!(op, T, f => out.for_each(|(x, y)| *x = f(*x, *y)));
                } else {
                    let out = Arc::get_mut(&mut b).and_then(Tensor::items_mut::<T>);
                    let out = out.unwrap_or_default().iter_mut().zip(a.items::<T>());
                    with_pairwise!(op, T, f => out.for_each(|(y, x)| *y = f(*x, *y)));
                }
            });
            return Ok(if on_a { a } else { b });
        }
    }
    with_kind!(a.kind(), T => with_pairwise!(op, T, f => zip::<T>(&a, &b, f))).map(Arc::new)
}

/// Applies `f` to every number: on the tensor itself if it can, or giving a new one.
fn change_all<T: Real>(
    x: &mut Arc<Tensor>,
    f: impl Fn(T) -> T + Sync,
) -> Res<Option<Arc<Tensor>>> {
    if let Some(items) = Arc::get_mut(x).and_then(Tensor::items_mut::<T>) {
        items.iter_mut().for_each(|v| *v = f(*v));
        return Ok(None);
    }
    let mut out = room(x.len())?;
    out.extend(x.items::<T>().iter().map(|v| f(*v)));
    Ok(Some(Arc::new(Tensor::new(x.shape().to_vec(), out))))
}

/// `f` applied to every number. `cost` is what it takes compared with a product.
pub fn each<T: Real>(x: &Tensor, cost: usize, f: impl Fn(T) -> T + Sync) -> Res<Tensor> {
    let mut out = filled(x.len(), T::ZERO)?;
    let items = x.items::<T>();
    split(&mut out, 1, x.len().saturating_mul(cost), |first, part| {
        let end = first + part.len();
        for (y, x) in part.iter_mut().zip(&items[first..end]) {
            *y = f(*x);
        }
    });
    Ok(Tensor::new(x.shape().to_vec(), out))
}

fn curve<T: Real>(x: &Tensor, which: Curve) -> Res<Tensor> {
    let mut out = room(x.len())?;
    out.extend_from_slice(x.items::<T>());
    split(&mut out, 1, x.len().saturating_mul(T::CURVE_COST), |_, part| {
        T::curve(which, part);
    });
    Ok(Tensor::new(x.shape().to_vec(), out))
}

pub fn unary(name: &str, x: &Tensor) -> Option<Res<Tensor>> {
    Some(with_kind!(x.kind(), T => match name {
        "exp" => curve::<T>(x, Curve::Exp),
        "tanh" => curve::<T>(x, Curve::Tanh),
        "sigmoide" => curve::<T>(x, Curve::Sigmoid),
        "log" => each::<T>(x, 200, Real::ln),
        "raiz" => each::<T>(x, 30, Real::sqrt),
        "abs" => each::<T>(x, 10, Real::abs),
        "seno" => each::<T>(x, 300, Real::sin),
        "coseno" => each::<T>(x, 300, Real::cos),
        "relu" => each::<T>(x, 10, |v| if v < T::ZERO { T::ZERO } else { v }),
        "piso" => each::<T>(x, 10, Real::floor),
        "redondear" => each::<T>(x, 10, Real::round),
        "signo" => each::<T>(x, 10, |v| {
            if v > T::ZERO {
                T::ONE
            } else if v < T::ZERO {
                T::ZERO - T::ONE
            } else {
                v
            }
        }),
        _ => return None,
    }))
}

pub fn clamp(x: &Tensor, low: f64, high: f64) -> Res<Tensor> {
    with_kind!(x.kind(), T => {
        let (low, high) = (T::of(low), T::of(high));
        each::<T>(x, 10, |v| if v < low { low } else if v > high { high } else { v })
    })
}

/// `yes` where `test` is not zero, and `no` elsewhere.
pub fn choose(test: &Tensor, yes: &Tensor, no: &Tensor) -> Res<Tensor> {
    let kind = if yes.kind() == no.kind() { yes.kind() } else { Kind::F64 };
    let shape = broadcast(&broadcast(test.shape(), yes.shape())?, no.shape())?;
    let (test, yes) = (test.to_kind(kind)?, yes.to_kind(kind)?);
    let (test, yes) = (expand(&test, &shape)?, expand(&yes, &shape)?);
    let no = expand(&no.to_kind(kind)?, &shape)?;
    with_kind!(kind, T => {
        let mut out = room(test.len())?;
        let sides = yes.items::<T>().iter().zip(no.items::<T>());
        out.extend(test.items::<T>().iter().zip(sides).map(|(t, (y, n))| {
            if *t != T::ZERO { *y } else { *n }
        }));
        Ok(Tensor::new(shape, out))
    })
}

// ---------- Along the axes ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Total {
    Sum,
    Mean,
    Variance,
    Max,
    Min,
}

pub fn larger<T: Real>(a: T, b: T) -> T {
    if b > a || b.is_nan() { b } else { a }
}

pub fn smaller<T: Real>(a: T, b: T) -> T {
    if b < a || b.is_nan() { b } else { a }
}

/// Sum of a run of numbers, always with 64 bits and in several parts, that lose less
/// precision than a single one and that the processor can add at once.
fn sum_run<T: Real>(items: &[T], f: impl Fn(f64) -> f64) -> f64 {
    let mut parts = [0.0; 8];
    let chunks = items.chunks_exact(8);
    let rest: f64 = chunks.remainder().iter().map(|v| f(v.wide())).sum();
    for chunk in chunks {
        for (p, v) in parts.iter_mut().zip(chunk) {
            *p += f(v.wide());
        }
    }
    parts.iter().sum::<f64>() + rest
}

/// The largest number, or 0 if none is finite. NaN does not count: whoever asks finds it later.
fn largest_of<T: Real>(items: &[T]) -> T {
    let least = T::of(f64::NEG_INFINITY);
    let mut lanes = [least; 16];
    let chunks = items.chunks_exact(16);
    let rest = chunks.remainder();
    let max = |a: T, b: T| if b > a { b } else { a };
    for chunk in chunks {
        lanes.iter_mut().zip(chunk).for_each(|(m, v)| *m = max(*m, *v));
    }
    let top = lanes.iter().chain(rest).fold(least, |m, v| max(m, *v));
    if top == least { T::ZERO } else { top }
}

/// Turns the axes asked for by a program, that may count from the end, into places.
pub fn check_axis(axis: i64, axes: usize) -> Res<usize> {
    let from_start = if axis < 0 { axis + axes as i64 } else { axis };
    usize::try_from(from_start)
        .ok()
        .filter(|a| *a < axes)
        .ok_or_else(|| {
            format!(
                "El eje {} no existe: el tensor tiene {} (del 0 al {}, o -1 para el último)",
                axis,
                axes,
                axes.saturating_sub(1)
            )
        })
}

pub fn total(what: Total, x: &Tensor, axes: &[usize], keep: bool) -> Res<Tensor> {
    let reduced = |i: &usize| axes.contains(i);
    let kept: Vec<usize> = x
        .shape()
        .iter()
        .enumerate()
        .map(|(i, &d)| if reduced(&i) { 1 } else { d })
        .collect();
    let count = count_of(&kept)?;
    let group: usize = axes.iter().map(|&a| x.shape()[a]).product();
    if group == 0 && what != Total::Sum {
        return Err(format!(
            "No hay números con que calcular en un tensor de forma {}",
            shape_text(x.shape())
        ));
    }
    let sums = |f: &(dyn Fn(f64, usize) -> f64 + Sync)| -> Res<Vec<f64>> {
        let mut out = filled(count, 0.0)?;
        with_kind!(x.kind(), T => {
            let items = x.items::<T>();
            each_run(x.shape(), &kept, |from, to, len, together| {
                let run = &items[from..from + len];
                if together {
                    out[to] += sum_run(run, |v| f(v, to));
                } else {
                    for (i, (y, v)) in out[to..to + len].iter_mut().zip(run).enumerate() {
                        *y += f(v.wide(), to + i);
                    }
                }
            });
        });
        Ok(out)
    };
    let shape = match keep {
        true => kept.clone(),
        false => {
            let left = x.shape().iter().enumerate().filter(|(i, _)| !reduced(i));
            left.map(|(_, &d)| d).collect()
        }
    };
    let made = match what {
        Total::Sum => sums(&|v, _| v)?,
        Total::Mean => {
            let mut out = sums(&|v, _| v)?;
            out.iter_mut().for_each(|v| *v /= group as f64);
            out
        }
        Total::Variance => {
            let mut means = sums(&|v, _| v)?;
            means.iter_mut().for_each(|v| *v /= group as f64);
            let mut out = sums(&|v, to| (v - means[to]) * (v - means[to]))?;
            out.iter_mut().for_each(|v| *v /= group as f64);
            out
        }
        Total::Max | Total::Min => {
            return with_kind!(x.kind(), T => {
                let start = if what == Total::Max { f64::NEG_INFINITY } else { f64::INFINITY };
                let best = if what == Total::Max { larger::<T> } else { smaller::<T> };
                let mut out = filled(count, T::of(start))?;
                let items = x.items::<T>();
                each_run(x.shape(), &kept, |from, to, len, together| {
                    let run = &items[from..from + len];
                    if together {
                        out[to] = run.iter().fold(out[to], |a, v| best(a, *v));
                    } else {
                        for (y, v) in out[to..to + len].iter_mut().zip(run) {
                            *y = best(*y, *v);
                        }
                    }
                });
                Ok(Tensor::new(shape, out))
            })
        }
    };
    with_kind!(x.kind(), T => {
        let mut out = room(count)?;
        out.extend(made.into_iter().map(T::of));
        Ok(Tensor::new(shape, out))
    })
}

/// Walks `shape` by runs of numbers that are together, with their place in `kept`, that has
/// size 1 in some axes. The flag tells whether the whole run goes to the same place.
fn each_run(shape: &[usize], kept: &[usize], mut f: impl FnMut(usize, usize, usize, bool)) {
    let mut pair = Pair::new(shape, kept, shape);
    let len = pair.shape.pop().unwrap_or(1);
    pair.a.pop();
    let together = pair.b.pop().unwrap_or(0) == 0;
    if len == 0 {
        return;
    }
    each_places(&pair.shape, [&pair.a, &pair.b], |[from, to]| f(from, to, len, together));
}

/// Adds the numbers that a broadcast repeated: from a big shape back to `shape`.
pub fn sum_to(x: &Tensor, shape: &[usize]) -> Res<Tensor> {
    if x.shape() == shape {
        return Ok(x.clone());
    }
    if broadcast(x.shape(), shape)? != x.shape() {
        return Err(format!(
            "No se puede sumar un tensor de {} hasta dejarlo de {}",
            shape_text(x.shape()),
            shape_text(shape)
        ));
    }
    let missing = x.axes() - shape.len();
    let repeated = |i: &usize| *i < missing || (shape[i - missing] == 1 && x.shape()[*i] != 1);
    let axes: Vec<usize> = (0..x.axes()).filter(repeated).collect();
    Ok(total(Total::Sum, x, &axes, true)?.with_shape(shape.to_vec()))
}

/// Size of the axis, how many groups go before it and how many numbers after it.
fn around(shape: &[usize], axis: usize) -> (usize, usize, usize) {
    let before = shape[..axis].iter().product();
    let after = shape[axis + 1..].iter().product();
    (shape[axis], before, after)
}

fn without(shape: &[usize], axis: usize) -> Vec<usize> {
    let mut out = shape.to_vec();
    out.remove(axis);
    out
}

/// Place of the largest (or smallest) number along an axis; the first one if there are many.
pub fn best_place(x: &Tensor, axis: usize, largest: bool) -> Res<Tensor> {
    let (size, before, after) = around(x.shape(), axis);
    if size == 0 {
        return Err("No hay números entre los que elegir en un eje vacío".into());
    }
    with_kind!(x.kind(), T => {
        let items = x.items::<T>();
        let mut out = room::<T>(before * after)?;
        if largest && after == 1 {
            // The rows of a table, the usual case: finding the number first is much faster.
            for row in items.chunks_exact(size) {
                let top = largest_of(row);
                let place = row
                    .iter()
                    .position(|v| v.is_nan())
                    .or_else(|| row.iter().position(|v| *v == top));
                out.push(T::of(place.unwrap_or(0) as f64));
            }
            return Ok(Tensor::new(without(x.shape(), axis), out));
        }
        for b in 0..before {
            for a in 0..after {
                let at = |i: usize| items[(b * size + i) * after + a];
                let mut best = 0;
                for i in 1..size {
                    let (v, old) = (at(i), at(best));
                    let better = if largest { v > old } else { v < old };
                    if !old.is_nan() && (better || v.is_nan()) {
                        best = i;
                    }
                }
                out.push(T::of(best as f64));
            }
        }
        Ok(Tensor::new(without(x.shape(), axis), out))
    })
}

/// Sums up to each place of an axis, itself included.
pub fn running_sum(x: &Tensor, axis: usize) -> Res<Tensor> {
    let (size, before, after) = around(x.shape(), axis);
    with_kind!(x.kind(), T => {
        let items = x.items::<T>();
        let mut out = room::<T>(x.len())?;
        let mut sums = filled(after, 0.0)?;
        for b in 0..before {
            sums.fill(0.0);
            for i in 0..size {
                let row = &items[(b * size + i) * after..][..after];
                out.extend(sums.iter_mut().zip(row).map(|(s, v)| {
                    *s += v.wide();
                    T::of(*s)
                }));
            }
        }
        Ok(Tensor::new(x.shape().to_vec(), out))
    })
}

/// Places that would sort an axis from smallest to largest. Equal numbers keep their order,
/// and NaN goes last.
pub fn sorted_places(x: &Tensor, axis: usize) -> Res<Tensor> {
    let (size, before, after) = around(x.shape(), axis);
    with_kind!(x.kind(), T => {
        let items = x.items::<T>();
        let mut out = filled(x.len(), T::ZERO)?;
        let mut order: Vec<usize> = Vec::with_capacity(size);
        for b in 0..before {
            for a in 0..after {
                let at = |i: usize| items[(b * size + i) * after + a];
                order.clear();
                order.extend(0..size);
                order.sort_by(|&i, &j| {
                    let (x, y) = (at(i), at(j));
                    x.partial_cmp(&y).unwrap_or_else(|| x.is_nan().cmp(&y.is_nan()))
                });
                for (i, &from) in order.iter().enumerate() {
                    out[(b * size + i) * after + a] = T::of(from as f64);
                }
            }
        }
        Ok(Tensor::new(x.shape().to_vec(), out))
    })
}

/// Where the numbers that are not zero are. With one axis, their places; with more, a row
/// with the place in each axis for every one.
pub fn places_of(x: &Tensor) -> Res<Tensor> {
    let axes = x.axes().max(1);
    let found = (0..x.len()).filter(|&i| x.number(i) != 0.0);
    let count = count_of(&[found.clone().count(), axes])?;
    let mut out: Vec<f64> = room(count)?;
    let strides = strides_of(x.shape());
    for i in found {
        if x.axes() <= 1 {
            out.push(i as f64);
            continue;
        }
        for (step, size) in strides.iter().zip(x.shape()) {
            out.push((i / step % size) as f64);
        }
    }
    let shape = match x.axes() {
        0 | 1 => vec![count],
        _ => vec![count / axes, axes],
    };
    Ok(Tensor::new(shape, out))
}

/// `e^x` divided by its sum along an axis, or its logarithm.
pub fn softmax(x: &Tensor, axis: usize, logarithm: bool) -> Res<Tensor> {
    let (size, before, after) = around(x.shape(), axis);
    with_kind!(x.kind(), T => {
        let items = x.items::<T>();
        let mut out = filled(x.len(), T::ZERO)?;
        let work = x.len().saturating_mul(T::CURVE_COST + 20);
        split(&mut out, (size * after).max(1), work, |first, part| {
            // One run of the axis, together: it may be spread over the tensor.
            let mut run = vec![T::ZERO; size];
            let mut powers = run.clone();
            for (i, part) in part.chunks_exact_mut((size * after).max(1)).enumerate() {
                let items = &items[(first + i) * size * after..][..size * after];
                for a in 0..after {
                    if after == 1 {
                        run.copy_from_slice(items);
                    } else {
                        let from = items[a..].iter().step_by(after);
                        run.iter_mut().zip(from).for_each(|(y, v)| *y = *v);
                    }
                    // Subtracting the largest one keeps the exponentials from overflowing.
                    let top = largest_of(&run);
                    run.iter_mut().for_each(|v| *v -= top);
                    powers.copy_from_slice(&run);
                    T::curve(Curve::Exp, &mut powers);
                    let sum = sum_run(&powers, |v| v);
                    if logarithm {
                        let low = T::of(sum.ln());
                        run.iter_mut().for_each(|v| *v -= low);
                    } else {
                        let sum = T::of(sum);
                        run.iter_mut().zip(&powers).for_each(|(y, e)| *y = *e / sum);
                    }
                    if after == 1 {
                        part.copy_from_slice(&run);
                    } else {
                        let to = part[a..].iter_mut().step_by(after);
                        to.zip(&run).for_each(|(y, v)| *y = *v);
                    }
                }
            }
        });
        Ok(Tensor::new(x.shape().to_vec(), out))
    })
    .map(|t: Tensor| {
        debug_assert_eq!(before * size * after, t.len());
        t
    })
}

// ---------- Shape ----------

/// `-1` takes the size that is left, as in `reformar(x, [-1, 4])`.
pub fn reshape(x: &Tensor, sizes: &[i64]) -> Res<Tensor> {
    let unknown = sizes.iter().filter(|s| **s == -1).count();
    if unknown > 1 {
        return Err("Solo un eje puede ser -1 al cambiar la forma".into());
    }
    let known: Vec<usize> = sizes
        .iter()
        .filter(|s| **s != -1)
        .map(|s| {
            usize::try_from(*s).map_err(|_| format!("Un eje no puede medir {}", s))
        })
        .collect::<Res<_>>()?;
    let of_known = count_of(&known)?;
    let fail = || {
        let sizes: Vec<String> = sizes.iter().map(i64::to_string).collect();
        format!(
            "Un tensor de {} tiene {} números y no puede tomar la forma [{}]",
            shape_text(x.shape()),
            x.len(),
            sizes.join(", ")
        )
    };
    let missing = match unknown {
        0 if of_known == x.len() => 0,
        1 if of_known > 0 && x.len().is_multiple_of(of_known) => x.len() / of_known,
        _ => return Err(fail()),
    };
    let shape: Vec<usize> = sizes
        .iter()
        .map(|s| if *s == -1 { missing } else { *s as usize })
        .collect();
    count_of(&shape)?;
    Ok(x.with_shape(shape))
}

/// Repeats the numbers until the tensor has that shape.
pub fn expand(x: &Tensor, shape: &[usize]) -> Res<Tensor> {
    if x.shape() == shape {
        return Ok(x.clone());
    }
    let count = count_of(shape)?;
    if x.axes() > shape.len() || broadcast(x.shape(), shape)? != shape {
        return Err(format!(
            "Un tensor de {} no se puede repetir hasta la forma {}",
            shape_text(x.shape()),
            shape_text(shape)
        ));
    }
    let strides = broadcast_strides(x.shape(), shape);
    with_kind!(x.kind(), T => {
        let items = x.items::<T>();
        let mut out = room(count)?;
        each_place(shape, &strides, |p| out.push(items[p]));
        Ok(Tensor::new(shape.to_vec(), out))
    })
}

/// Reorders the axes: the first one of the result is `order[0]` of the original.
pub fn transpose(x: &Tensor, order: &[usize]) -> Res<Tensor> {
    let mut seen = vec![false; x.axes()];
    let valid = order.len() == x.axes()
        && order.iter().all(|&a| a < seen.len() && !std::mem::replace(&mut seen[a], true));
    if !valid {
        return Err(format!(
            "Para reordenar un tensor de {} ejes hay que nombrar cada uno una vez",
            x.axes()
        ));
    }
    let shape: Vec<usize> = order.iter().map(|&a| x.shape()[a]).collect();
    let own = strides_of(x.shape());
    let mut strides: Vec<usize> = order.iter().map(|&a| own[a]).collect();
    with_kind!(x.kind(), T => {
        let items = x.items::<T>();
        let mut out = room(x.len())?;
        let mut outer = shape.clone();
        let inner = outer.pop().unwrap_or(1);
        let step = strides.pop().unwrap_or(1);
        if inner > 0 {
            each_place(&outer, &strides, |p| {
                if step == 1 {
                    out.extend_from_slice(&items[p..p + inner]);
                } else {
                    out.extend(items[p..].iter().step_by(step).take(inner));
                }
            });
        }
        Ok(Tensor::new(shape, out))
    })
}

/// The numbers from `start` to before `end` of an axis, one of every `step`.
pub fn cut(x: &Tensor, axis: usize, start: usize, end: usize, step: usize) -> Res<Tensor> {
    let (size, before, after) = around(x.shape(), axis);
    if start > end || end > size || step == 0 {
        return Err(format!(
            "No se puede cortar de {} a {}: el eje {} mide {}",
            start, end, axis, size
        ));
    }
    let mut shape = x.shape().to_vec();
    shape[axis] = (end - start).div_ceil(step);
    with_kind!(x.kind(), T => {
        let items = x.items::<T>();
        let mut out = room(before * shape[axis] * after)?;
        for b in 0..before {
            let group = &items[b * size * after..][..size * after];
            if step == 1 {
                out.extend_from_slice(&group[start * after..end * after]);
            } else {
                for i in (start..end).step_by(step) {
                    out.extend_from_slice(&group[i * after..][..after]);
                }
            }
        }
        Ok(Tensor::new(shape, out))
    })
}

/// Puts tensors one after another along an axis.
pub fn join(parts: &[Arc<Tensor>], axis: usize) -> Res<Tensor> {
    let first = &parts[0];
    let mut shape = first.shape().to_vec();
    shape[axis] = 0;
    for p in parts {
        let alike = p.axes() == first.axes()
            && (0..p.axes()).all(|i| i == axis || p.shape()[i] == first.shape()[i]);
        if !alike {
            return Err(format!(
                "No se pueden unir tensores de {} y {} por el eje {}: los demás ejes deben medir lo mismo",
                shape_text(first.shape()),
                shape_text(p.shape()),
                axis
            ));
        }
        shape[axis] = shape[axis].saturating_add(p.shape()[axis]);
    }
    let same = parts.iter().all(|p| p.kind() == first.kind());
    let kind = if same { first.kind() } else { Kind::F64 };
    let parts: Vec<Tensor> = parts.iter().map(|p| p.to_kind(kind)).collect::<Res<_>>()?;
    let count = count_of(&shape)?;
    let (_, before, after) = around(&shape, axis);
    with_kind!(kind, T => {
        let mut out = room(count)?;
        for b in 0..before {
            for p in &parts {
                let run = p.shape()[axis] * after;
                out.extend_from_slice(&p.items::<T>()[b * run..][..run]);
            }
        }
        Ok(Tensor::new(shape, out))
    })
}

/// Rows of an axis by their number, in the order and as many times as asked. The axis is
/// replaced by the axes of `places`.
pub fn take(x: &Tensor, places: &[usize], places_shape: &[usize], axis: usize) -> Res<Tensor> {
    let (size, before, after) = around(x.shape(), axis);
    check_places(places, size)?;
    let mut shape = x.shape()[..axis].to_vec();
    shape.extend_from_slice(places_shape);
    shape.extend_from_slice(&x.shape()[axis + 1..]);
    let count = count_of(&shape)?;
    with_kind!(x.kind(), T => {
        let items = x.items::<T>();
        let mut out = room(count)?;
        for b in 0..before {
            let group = &items[b * size * after..][..size * after];
            for &i in places {
                if after == 1 {
                    out.push(group[i]);
                } else {
                    out.extend_from_slice(&group[i * after..][..after]);
                }
            }
        }
        Ok(Tensor::new(shape, out))
    })
}

/// Zeros of `shape` where each row of `rows` is added to the one that `places` tells: the
/// opposite of `take`.
pub fn add_at(rows: &Tensor, places: &[usize], shape: &[usize], axis: usize) -> Res<Tensor> {
    let count = count_of(shape)?;
    let (size, before, after) = around(shape, axis);
    check_places(places, size)?;
    if rows.len() != before * places.len() * after {
        return Err(format!(
            "Hay {} números para {} lugares de {}",
            rows.len(),
            places.len(),
            shape_text(shape)
        ));
    }
    with_kind!(rows.kind(), T => {
        let mut out = filled(count, T::ZERO)?;
        let mut from = rows.items::<T>().chunks_exact(after.max(1));
        for b in 0..before {
            for &i in places {
                let to = &mut out[(b * size + i) * after..][..after];
                for (y, v) in to.iter_mut().zip(from.next().unwrap_or(&[])) {
                    *y += *v;
                }
            }
        }
        Ok(Tensor::new(shape.to_vec(), out))
    })
}

fn check_places(places: &[usize], size: usize) -> Res<()> {
    match places.iter().find(|p| **p >= size) {
        Some(p) => Err(format!("Índice {} fuera de rango (longitud {})", p, size)),
        None => Ok(()),
    }
}

/// Along `axis`, the number that `places` tells for each spot. `places` has the shape of `x`,
/// except for that axis.
pub fn pick(x: &Tensor, places: &[usize], places_shape: &[usize], axis: usize) -> Res<Tensor> {
    let (size, _, after) = around(x.shape(), axis);
    check_places(places, size)?;
    let mut expected = x.shape().to_vec();
    let along = match places_shape.get(axis) {
        Some(n) if places_shape.len() == expected.len() => *n,
        _ => 0,
    };
    expected[axis] = along;
    if places_shape != expected {
        return Err(format!(
            "Los índices de forma {} no calzan con un tensor de {}: solo puede cambiar el eje {}",
            shape_text(places_shape),
            shape_text(x.shape()),
            axis
        ));
    }
    with_kind!(x.kind(), T => {
        let items = x.items::<T>();
        let mut out = room(places.len())?;
        let group = (along * after).max(1);
        out.extend(places.iter().enumerate().map(|(i, &p)| {
            items[(i / group * size + p) * after + i % after]
        }));
        Ok(Tensor::new(expected, out))
    })
}

/// Zeros, with a 1 in the column that each number tells.
pub fn one_hot(places: &[usize], shape: &[usize], classes: usize, kind: Kind) -> Res<Tensor> {
    check_places(places, classes)?;
    let mut whole = shape.to_vec();
    whole.push(classes);
    let count = count_of(&whole)?;
    with_kind!(kind, T => {
        let mut out = filled(count, T::ZERO)?;
        for (i, p) in places.iter().enumerate() {
            out[i * classes + p] = T::ONE;
        }
        Ok(Tensor::new(whole, out))
    })
}

/// Zeros above the diagonal of each matrix, or above the one that is `above` to the right.
pub fn lower_triangle(x: &Tensor, above: i64) -> Res<Tensor> {
    if x.axes() < 2 {
        return Err("triangular() necesita una matriz".into());
    }
    let columns = x.shape()[x.axes() - 1];
    let rows = x.shape()[x.axes() - 2];
    with_kind!(x.kind(), T => {
        let mut out = room(x.len())?;
        out.extend(x.items::<T>().iter().enumerate().map(|(i, v)| {
            let (row, column) = (i / columns % rows, i % columns);
            if column as i64 - row as i64 > above { T::ZERO } else { *v }
        }));
        Ok(Tensor::new(x.shape().to_vec(), out))
    })
}

/// Surrounds each axis with `margins` (before, after) copies of a number.
pub fn pad(x: &Tensor, margins: &[(usize, usize)], value: f64) -> Res<Tensor> {
    let shape: Vec<usize> = x
        .shape()
        .iter()
        .zip(margins)
        .map(|(&d, &(a, b))| d.saturating_add(a).saturating_add(b))
        .collect();
    let count = count_of(&shape)?;
    let strides = strides_of(&shape);
    let start: usize = strides.iter().zip(margins).map(|(s, m)| s * m.0).sum();
    with_kind!(x.kind(), T => {
        let mut out = filled(count, T::of(value))?;
        let mut items = x.items::<T>().iter();
        if x.len() > 0 {
            each_place(x.shape(), &strides, |p| {
                if let Some(v) = items.next() {
                    out[start + p] = *v;
                }
            });
        }
        Ok(Tensor::new(shape, out))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(shape: &[usize], items: &[f64]) -> Tensor {
        Tensor::new(shape.to_vec(), items.to_vec())
    }

    fn items(t: &Tensor) -> Vec<f64> {
        t.numbers().collect()
    }

    #[test]
    fn shapes_are_broadcast_from_the_end() {
        assert_eq!(broadcast(&[2, 3], &[3]), Ok(vec![2, 3]));
        assert_eq!(broadcast(&[2, 1], &[1, 4]), Ok(vec![2, 4]));
        assert_eq!(broadcast(&[0, 1], &[1, 4]), Ok(vec![0, 4]));
        assert_eq!(broadcast(&[], &[4]), Ok(vec![4]));
        assert!(broadcast(&[2, 3], &[2]).is_err());
        let a = made(&[2, 1], &[10.0, 20.0]);
        let b = made(&[1, 3], &[1.0, 2.0, 3.0]);
        let sum = zip::<f64>(&a, &b, |x, y| x + y).unwrap();
        assert_eq!(items(&sum), [11.0, 12.0, 13.0, 21.0, 22.0, 23.0]);
        // 4 axes, so that no two of them can be joined.
        let a = made(&[2, 1, 2, 1], &[1.0, 2.0, 3.0, 4.0]);
        let b = made(&[1, 2, 1, 2], &[10.0, 20.0, 30.0, 40.0]);
        let out = zip::<f64>(&a, &b, |x, y| x + y).unwrap();
        assert_eq!(out.shape(), [2, 2, 2, 2]);
        assert_eq!(items(&out)[..6], [11.0, 21.0, 12.0, 22.0, 31.0, 41.0]);
        assert_eq!(items(&sum_to(&out, &[2, 1]).unwrap()), [216.0, 224.0]);
    }

    #[test]
    fn totals_along_every_axis() {
        let x = made(&[2, 3], &[1.0, 5.0, 3.0, 4.0, 2.0, 6.0]);
        let sum = |axes: &[usize]| items(&total(Total::Sum, &x, axes, false).unwrap());
        assert_eq!(sum(&[0]), [5.0, 7.0, 9.0]);
        assert_eq!(sum(&[1]), [9.0, 12.0]);
        assert_eq!(sum(&[0, 1]), [21.0]);
        assert_eq!(sum(&[]), items(&x));
        let max = total(Total::Max, &x, &[1], true).unwrap();
        assert_eq!((max.shape(), items(&max)), (&[2, 1][..], vec![5.0, 6.0]));
        let var = total(Total::Variance, &x, &[0], false).unwrap();
        assert_eq!(items(&var), [2.25, 2.25, 2.25]);
        assert_eq!(items(&best_place(&x, 0, true).unwrap()), [1.0, 0.0, 1.0]);
        assert_eq!(items(&running_sum(&x, 1).unwrap()), [1.0, 6.0, 9.0, 4.0, 6.0, 12.0]);
        assert_eq!(items(&sorted_places(&x, 1).unwrap()), [0.0, 2.0, 1.0, 1.0, 0.0, 2.0]);
        let none = made(&[0, 3], &[]);
        assert_eq!(items(&total(Total::Sum, &none, &[0], false).unwrap()), [0.0; 3]);
        assert!(total(Total::Mean, &none, &[0], false).is_err());
        assert!(best_place(&none, 0, true).is_err());
        let odd = made(&[3], &[1.0, f64::NAN, 2.0]);
        assert!(total(Total::Max, &odd, &[0], false).unwrap().number(0).is_nan());
        assert_eq!(items(&best_place(&odd, 0, true).unwrap()), [1.0]);
    }

    #[test]
    fn softmax_survives_extreme_numbers() {
        let x = made(&[2, 2], &[1000.0, 1000.0, -1000.0, 0.0]);
        assert_eq!(items(&softmax(&x, 1, false).unwrap()), [0.5, 0.5, 0.0, 1.0]);
        let log = softmax(&x, 1, true).unwrap();
        assert!((log.number(0) + 2f64.ln()).abs() < 1e-12);
        assert_eq!(log.number(2), -1000.0);
        let along = softmax(&x, 0, false).unwrap();
        assert_eq!(items(&along), [1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn rows_are_taken_and_put_back() {
        let x = made(&[3, 2], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let rows = take(&x, &[2, 0, 2], &[3], 0).unwrap();
        assert_eq!(items(&rows), [5.0, 6.0, 1.0, 2.0, 5.0, 6.0]);
        let back = add_at(&rows, &[2, 0, 2], &[3, 2], 0).unwrap();
        assert_eq!(items(&back), [1.0, 2.0, 0.0, 0.0, 10.0, 12.0]);
        assert!(take(&x, &[3], &[1], 0).is_err());
        let one = pick(&x, &[1, 0, 1], &[3, 1], 1).unwrap();
        assert_eq!(items(&one), [2.0, 3.0, 6.0]);
        let one = pick(&x, &[2, 0], &[1, 2], 0).unwrap();
        assert_eq!(items(&one), [5.0, 2.0]);
        assert!(pick(&x, &[0], &[1, 1], 1).is_err());
        let marks = made(&[2, 2], &[0.0, 5.0, 1.0, 0.0]);
        assert_eq!(items(&places_of(&marks).unwrap()), [0.0, 1.0, 1.0, 0.0]);
        assert_eq!(places_of(&made(&[2], &[0.0, 0.0])).unwrap().shape(), [0]);
    }

    #[test]
    fn shapes_change() {
        let x = made(&[2, 3], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(items(&transpose(&x, &[1, 0]).unwrap()), [1.0, 4.0, 2.0, 5.0, 3.0, 6.0]);
        assert!(transpose(&x, &[0, 0]).is_err());
        assert_eq!(reshape(&x, &[-1, 2]).unwrap().shape(), [3, 2]);
        assert!(reshape(&x, &[-1, 4]).is_err());
        assert!(reshape(&x, &[-1, 0]).is_err());
        assert!(reshape(&x, &[i64::MAX, i64::MAX]).is_err());
        assert_eq!(items(&cut(&x, 1, 0, 3, 2).unwrap()), [1.0, 3.0, 4.0, 6.0]);
        assert!(cut(&x, 0, 1, 3, 1).is_err());
        let around = pad(&x, &[(1, 0), (0, 1)], 9.0).unwrap();
        assert_eq!(around.shape(), [3, 4]);
        assert_eq!(items(&around)[4..8], [1.0, 2.0, 3.0, 9.0]);
        assert_eq!(items(&lower_triangle(&x, 0).unwrap()), [1.0, 0.0, 0.0, 4.0, 5.0, 0.0]);
    }
}
