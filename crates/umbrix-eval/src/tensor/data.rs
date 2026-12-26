//! What a tensor is: numbers of one precision and the shape they are read with.

use std::cell::RefCell;
use std::fmt;
use std::ops::{Add, AddAssign, Div, Mul, Rem, Sub, SubAssign};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub type Res<T> = Result<T, String>;

/// More axes than this are always a mistake, or an attack.
pub const MAX_AXES: usize = 8;

// ---------- Memory ----------

static USED: AtomicUsize = AtomicUsize::new(0);
/// 0 until somebody asks or sets it.
static LIMIT: AtomicUsize = AtomicUsize::new(0);

/// Bytes that all the tensors of the program take now.
pub fn memory_used() -> usize {
    USED.load(Ordering::Relaxed)
}

pub fn memory_limit() -> usize {
    // With `umbrix run --memoria`, a tensor that does not fit is an error that the program can
    // attend, instead of the end of it.
    let of_program = crate::limits::memory_limit().unwrap_or(usize::MAX);
    of_program.min(match LIMIT.load(Ordering::Relaxed) {
        0 => {
            let limit = default_limit();
            LIMIT.store(limit, Ordering::Relaxed);
            limit
        }
        limit => limit,
    })
}

pub fn set_memory_limit(bytes: usize) {
    LIMIT.store(bytes.max(1), Ordering::Relaxed);
}

/// Three quarters of the machine if the system tells how much it has, or 4 GB.
fn default_limit() -> usize {
    let usual = usize::try_from(4u64 << 30).unwrap_or(1 << 30);
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|info| {
            let line = info.lines().find(|l| l.starts_with("MemTotal:"))?;
            let kb: usize = line.split_whitespace().nth(1)?.parse().ok()?;
            Some((kb / 4 * 3).checked_mul(1024)?.max(1 << 20))
        })
        .unwrap_or(usual)
}

/// Numbers that pay for keeping their memory when they are freed.
const WORTH_KEEPING: usize = 16 * 1024;
const MOST_KEPT: usize = 24;
/// Bytes that each thread may keep of each precision, or less if there is little memory.
const BYTES_KEPT: usize = 64 << 20;

/// Memory of tensors that are gone, for the next ones. Training frees and asks for the same
/// sizes thousands of times, and memory that the system has to give again is slow. Each
/// thread has its own, which is freed with it.
#[derive(Debug, Default)]
pub struct Kept<T> {
    items: Vec<Vec<T>>,
    numbers: usize,
}

impl<T> Kept<T> {
    fn keep(&mut self, mut items: Vec<T>) {
        let size = items.capacity();
        let most = BYTES_KEPT.min(memory_limit() / 16) / std::mem::size_of::<T>();
        if size < WORTH_KEEPING || size > most / 2 {
            return;
        }
        while self.items.len() >= MOST_KEPT || self.numbers + size > most {
            self.numbers -= self.items.remove(0).capacity();
        }
        items.clear();
        self.numbers += size;
        self.items.push(items);
    }

    fn take(&mut self, count: usize) -> Option<Vec<T>> {
        let fits = |v: &Vec<T>| (count..=count + count / 4).contains(&v.capacity());
        let at = self.items.iter().rposition(fits)?;
        let items = self.items.swap_remove(at);
        self.numbers -= items.capacity();
        Some(items)
    }
}

/// Numbers of a tensor. They count against the limit while they exist.
#[derive(Debug)]
pub struct Buffer<T: Real> {
    items: Vec<T>,
    bytes: usize,
}

impl<T: Real> Buffer<T> {
    fn new(items: Vec<T>) -> Self {
        let bytes = items.capacity() * std::mem::size_of::<T>();
        USED.fetch_add(bytes, Ordering::Relaxed);
        Self { items, bytes }
    }
}

impl<T: Real> Drop for Buffer<T> {
    fn drop(&mut self) {
        USED.fetch_sub(self.bytes, Ordering::Relaxed);
        let items = std::mem::take(&mut self.items);
        T::kept(|kept| {
            kept.keep(items);
            None
        });
    }
}

/// An empty list with room for `count` numbers, or an error if they do not fit.
pub fn room<T: Real>(count: usize) -> Res<Vec<T>> {
    let bytes = count.checked_mul(std::mem::size_of::<T>());
    let fits = bytes.is_some_and(|b| {
        memory_used()
            .checked_add(b)
            .is_some_and(|all| all <= memory_limit())
    });
    if fits && count >= WORTH_KEEPING {
        if let Some(items) = T::kept(|kept| kept.take(count)) {
            return Ok(items);
        }
    }
    let mut out = Vec::new();
    if !fits || out.try_reserve_exact(count).is_err() {
        let mega = |b: usize| (b as f64 / 1_048_576.0).ceil();
        return Err(format!(
            "No hay memoria para un tensor de {} números: los tensores ya usan {} MB de {} MB. Usa datos o lotes más pequeños, o sube el límite con tensor.memoria(megas)",
            count,
            mega(memory_used()),
            mega(memory_limit())
        ));
    }
    Ok(out)
}

pub fn filled<T: Real>(count: usize, value: T) -> Res<Vec<T>> {
    let mut out = room(count)?;
    out.resize(count, value);
    Ok(out)
}

// ---------- Numbers ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    F32,
    F64,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::F32 => "f32",
            Kind::F64 => "f64",
        }
    }

    pub fn parse(name: &str) -> Res<Self> {
        match name {
            "f32" => Ok(Kind::F32),
            "f64" => Ok(Kind::F64),
            other => Err(format!(
                "La precisión '{}' no existe: usa \"f32\" (más rápida) o \"f64\" (más exacta)",
                other
            )),
        }
    }
}

/// `f32` or `f64`.
pub trait Real:
    Copy
    + PartialOrd
    + Default
    + Send
    + Sync
    + fmt::Debug
    + Add<Output = Self>
    + AddAssign
    + SubAssign
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Rem<Output = Self>
    + 'static
{
    const ZERO: Self;
    const ONE: Self;
    fn of(v: f64) -> Self;
    fn wide(self) -> f64;
    fn ln(self) -> Self;
    fn sqrt(self) -> Self;
    fn abs(self) -> Self;
    fn sin(self) -> Self;
    fn cos(self) -> Self;
    fn floor(self) -> Self;
    fn round(self) -> Self;
    fn powf(self, n: Self) -> Self;
    fn is_nan(self) -> bool;
    /// `self * a + b`, rounded once. Only fast where the processor has it.
    fn fused(self, a: Self, b: Self) -> Self;
    /// Uses the memory kept by this thread, if the thread is not ending.
    fn kept(f: impl FnOnce(&mut Kept<Self>) -> Option<Vec<Self>>) -> Option<Vec<Self>>;
    fn store(items: Vec<Self>) -> Data;
    /// The numbers of a tensor that is known to have this precision.
    fn view(data: &Data) -> &[Self];
    /// The same, to write on them. Nothing if somebody else also uses them.
    fn view_mut(data: &mut Data) -> Option<&mut [Self]>;
    /// Changes every number by its `e^x`, its hyperbolic tangent or its sigmoid.
    fn curve(which: Curve, items: &mut [Self]);
    /// What one of those takes, compared with a product.
    const CURVE_COST: usize;
    /// Multiplies two packed blocks, see `product`.
    fn multiply_block(block: &super::product::Block<'_, Self>, out: &mut [Self], width: usize);
    /// Rows and columns that the inner loop of the product takes at once.
    fn tile() -> (usize, usize);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    Exp,
    Tanh,
    Sigmoid,
}

/// The loops of `curve`, each one with a single action inside.
macro_rules! curve_loops {
    ($which:expr, $items:expr, $exp:expr, $tanh:expr, $sigmoid:expr) => {
        match $which {
            Curve::Exp => $items.iter_mut().for_each(|v| *v = $exp(*v)),
            Curve::Tanh => $items.iter_mut().for_each(|v| *v = $tanh(*v)),
            Curve::Sigmoid => $items.iter_mut().for_each(|v| *v = $sigmoid(*v)),
        }
    };
}

fn curve_f32(which: Curve, items: &mut [f32]) {
    use super::curves::{exp, sigmoid, tanh};
    #[cfg(target_arch = "x86_64")]
    if has_avx2() {
        #[target_feature(enable = "avx2")]
        unsafe fn wide(which: Curve, items: &mut [f32]) {
            curve_loops!(which, items, exp, tanh, sigmoid)
        }
        // SAFETY: the processor was just asked whether it has these instructions.
        return unsafe { wide(which, items) };
    }
    curve_loops!(which, items, exp, tanh, sigmoid)
}

fn curve_f64(which: Curve, items: &mut [f64]) {
    let sigmoid = |v: f64| {
        let e = (-v.abs()).exp();
        (if v < 0.0 { e } else { 1.0 }) / (1.0 + e)
    };
    curve_loops!(which, items, f64::exp, f64::tanh, sigmoid)
}

macro_rules! real {
    ($t:ident, $kind:ident, $wide:literal, $narrow:literal, $curve:ident, $cost:literal) => {
        impl Real for $t {
            const CURVE_COST: usize = $cost;
            fn curve(which: Curve, items: &mut [Self]) {
                $curve(which, items)
            }
            const ZERO: Self = 0.0;
            const ONE: Self = 1.0;
            #[inline(always)]
            fn of(v: f64) -> Self {
                v as $t
            }
            #[inline(always)]
            fn wide(self) -> f64 {
                self as f64
            }
            #[inline(always)]
            fn ln(self) -> Self {
                self.ln()
            }
            #[inline(always)]
            fn sqrt(self) -> Self {
                self.sqrt()
            }
            #[inline(always)]
            fn abs(self) -> Self {
                self.abs()
            }
            #[inline(always)]
            fn sin(self) -> Self {
                self.sin()
            }
            #[inline(always)]
            fn cos(self) -> Self {
                self.cos()
            }
            #[inline(always)]
            fn floor(self) -> Self {
                self.floor()
            }
            #[inline(always)]
            fn round(self) -> Self {
                self.round_ties_even()
            }
            #[inline(always)]
            fn powf(self, n: Self) -> Self {
                self.powf(n)
            }
            #[inline(always)]
            fn is_nan(self) -> bool {
                self.is_nan()
            }
            #[inline(always)]
            fn fused(self, a: Self, b: Self) -> Self {
                self.mul_add(a, b)
            }
            fn kept(f: impl FnOnce(&mut Kept<Self>) -> Option<Vec<Self>>) -> Option<Vec<Self>> {
                thread_local! {
                    static KEPT: RefCell<Kept<$t>> = RefCell::default();
                }
                KEPT.try_with(|kept| f(&mut kept.borrow_mut())).ok().flatten()
            }
            fn store(items: Vec<Self>) -> Data {
                Data::$kind(Arc::new(Buffer::new(items)))
            }
            fn view(data: &Data) -> &[Self] {
                match data {
                    Data::$kind(b) => &b.items,
                    _ => unreachable!("the precision was checked before"),
                }
            }
            fn view_mut(data: &mut Data) -> Option<&mut [Self]> {
                match data {
                    Data::$kind(b) => Arc::get_mut(b).map(|b| &mut b.items[..]),
                    _ => None,
                }
            }
            fn multiply_block(
                block: &super::product::Block<'_, Self>,
                out: &mut [Self],
                width: usize,
            ) {
                #[cfg(target_arch = "x86_64")]
                if has_avx2() {
                    /// The same loop, compiled for processors with wider registers.
                    #[target_feature(enable = "avx2,fma")]
                    unsafe fn wide(
                        block: &super::product::Block<'_, $t>,
                        out: &mut [$t],
                        width: usize,
                    ) {
                        super::product::run_block::<$t, 6, $wide, true>(block, out, width)
                    }
                    // SAFETY: the processor was just asked whether it has these instructions.
                    return unsafe { wide(block, out, width) };
                }
                if cfg!(target_arch = "aarch64") {
                    super::product::run_block::<$t, 6, $wide, true>(block, out, width)
                } else {
                    super::product::run_block::<$t, 4, $narrow, false>(block, out, width)
                }
            }
            fn tile() -> (usize, usize) {
                if cfg!(target_arch = "aarch64") || has_avx2() {
                    (6, $wide)
                } else {
                    (4, $narrow)
                }
            }
        }
    };
}

real!(f32, F32, 16, 8, curve_f32, 30);
real!(f64, F64, 8, 4, curve_f64, 200);

/// The wide registers, and products that add at once: every processor has both or none.
fn has_avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *FOUND.get_or_init(|| {
            std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
        })
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

#[derive(Debug, Clone)]
pub enum Data {
    F32(Arc<Buffer<f32>>),
    F64(Arc<Buffer<f64>>),
}

/// Runs the same code with `$t` as the type of the numbers.
macro_rules! with_kind {
    ($kind:expr, $t:ident => $code:expr) => {
        match $kind {
            $crate::tensor::data::Kind::F32 => {
                type $t = f32;
                $code
            }
            $crate::tensor::data::Kind::F64 => {
                type $t = f64;
                $code
            }
        }
    };
}
pub(crate) use with_kind;

// ---------- Tensor ----------

/// A tensor never changes, so tasks may share it. Its numbers go row by row.
#[derive(Debug, Clone)]
pub struct Tensor {
    shape: Vec<usize>,
    data: Data,
}

/// Numbers that a shape holds, if it is reasonable.
pub fn count_of(shape: &[usize]) -> Res<usize> {
    if shape.len() > MAX_AXES {
        return Err(format!(
            "Un tensor puede tener hasta {} ejes, y este tendría {}",
            MAX_AXES,
            shape.len()
        ));
    }
    // An axis of size 0 must not hide others that are too big.
    let all = shape
        .iter()
        .try_fold(1usize, |n, &d| n.checked_mul(d.max(1)))
        .filter(|&n| n <= isize::MAX as usize / 8)
        .ok_or_else(|| format!("La forma {} es demasiado grande", shape_text(shape)))?;
    Ok(if shape.contains(&0) { 0 } else { all })
}

/// `[2, 3]`, as a list shows it.
pub fn shape_text(shape: &[usize]) -> String {
    let sizes: Vec<String> = shape.iter().map(usize::to_string).collect();
    format!("[{}]", sizes.join(", "))
}

/// How far apart are two neighbours of each axis.
pub fn strides_of(shape: &[usize]) -> Vec<usize> {
    let mut out = vec![1; shape.len()];
    for i in (1..shape.len()).rev() {
        out[i - 1] = out[i] * shape[i];
    }
    out
}

impl Tensor {
    pub fn new<T: Real>(shape: Vec<usize>, items: Vec<T>) -> Self {
        debug_assert_eq!(shape.iter().product::<usize>(), items.len());
        Self {
            shape,
            data: T::store(items),
        }
    }

    pub fn from_data(shape: Vec<usize>, data: Data) -> Self {
        Self { shape, data }
    }

    pub fn filled(shape: Vec<usize>, value: f64, kind: Kind) -> Res<Self> {
        let count = count_of(&shape)?;
        with_kind!(kind, T => Ok(Self::new(shape, filled(count, T::of(value))?)))
    }

    pub fn shape(&self) -> &[usize] {
        &self.shape
    }

    pub fn axes(&self) -> usize {
        self.shape.len()
    }

    pub fn len(&self) -> usize {
        match &self.data {
            Data::F32(b) => b.items.len(),
            Data::F64(b) => b.items.len(),
        }
    }

    pub fn kind(&self) -> Kind {
        match self.data {
            Data::F32(_) => Kind::F32,
            Data::F64(_) => Kind::F64,
        }
    }

    pub fn items<T: Real>(&self) -> &[T] {
        T::view(&self.data)
    }

    /// The numbers, to write on them, when nobody else can see them.
    pub fn items_mut<T: Real>(&mut self) -> Option<&mut [T]> {
        T::view_mut(&mut self.data)
    }

    /// The same numbers with another shape of the same size.
    pub fn with_shape(&self, shape: Vec<usize>) -> Self {
        debug_assert_eq!(shape.iter().product::<usize>(), self.len());
        Self {
            shape,
            data: self.data.clone(),
        }
    }

    pub fn number(&self, i: usize) -> f64 {
        match &self.data {
            Data::F32(b) => b.items[i] as f64,
            Data::F64(b) => b.items[i],
        }
    }

    pub fn numbers(&self) -> impl Iterator<Item = f64> + '_ {
        (0..self.len()).map(|i| self.number(i))
    }

    pub fn to_kind(&self, kind: Kind) -> Res<Self> {
        let mut out = self.clone();
        out.data = match (&self.data, kind) {
            (Data::F32(b), Kind::F64) => {
                let mut items = room(b.items.len())?;
                items.extend(b.items.iter().map(|&v| v as f64));
                f64::store(items)
            }
            (Data::F64(b), Kind::F32) => {
                let mut items = room(b.items.len())?;
                items.extend(b.items.iter().map(|&v| v as f32));
                f32::store(items)
            }
            _ => return Ok(out),
        };
        Ok(out)
    }

    /// The only number of a tensor of one number.
    pub fn single(&self) -> Option<f64> {
        (self.len() == 1).then(|| self.number(0))
    }

    /// Same shape and same numbers. As with `float`, NaN is not equal to anything.
    pub fn equals(&self, other: &Self) -> bool {
        self.shape == other.shape
            && match (&self.data, &other.data) {
                (Data::F32(a), Data::F32(b)) => a.items == b.items,
                (Data::F64(a), Data::F64(b)) => a.items == b.items,
                _ => self.numbers().zip(other.numbers()).all(|(a, b)| a == b),
            }
    }
}

// ---------- Text ----------

/// Longest tensor that is shown whole.
const SHOWN_WHOLE: usize = 1000;
/// Rows shown at each end of a longer one.
const SHOWN_ENDS: usize = 3;

fn write_number(v: f64, out: &mut String) {
    use fmt::Write;
    let size = v.abs();
    if v.is_nan() {
        out.push_str("NaN");
    } else if v.is_infinite() {
        out.push_str(if v > 0.0 { "inf" } else { "-inf" });
    } else if size != 0.0 && !(1e-4..1e9).contains(&size) {
        let _ = write!(out, "{:.4e}", v);
    } else {
        let text = format!("{:.4}", v);
        let text = text.trim_end_matches('0').trim_end_matches('.');
        out.push_str(if text == "-0" { "0" } else { text });
    }
}

impl fmt::Display for Tensor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let short = self.len() > SHOWN_WHOLE;
        let mut out = String::from("tensor ");
        let margin = out.len();
        self.write_axis(&mut out, 0, 0, short, margin);
        if short || self.len() == 0 {
            let sizes: Vec<String> = self.shape.iter().map(usize::to_string).collect();
            out.push_str(&format!(" de {}", sizes.join("x")));
        }
        f.write_str(&out)
    }
}

impl Tensor {
    fn write_axis(&self, out: &mut String, axis: usize, at: usize, short: bool, margin: usize) {
        if axis == self.shape.len() {
            return write_number(self.number(at), out);
        }
        let size = self.shape[axis];
        let step: usize = self.shape[axis + 1..].iter().product();
        let is_last = axis + 1 == self.shape.len();
        out.push('[');
        let skips = short && size > SHOWN_ENDS * 2;
        // With an empty axis further in, there may be millions of rows with nothing to show.
        let size = if self.len() == 0 { 0 } else { size };
        let mut i = 0;
        while i < size {
            if i > 0 {
                out.push(',');
                if is_last {
                    out.push(' ');
                } else {
                    out.push('\n');
                    out.push_str(&" ".repeat(margin + axis + 1));
                }
            }
            if skips && i == SHOWN_ENDS {
                out.push_str("...");
                i = size - SHOWN_ENDS;
                continue;
            }
            self.write_axis(out, axis + 1, at + i * step, short, margin);
            i += 1;
        }
        out.push(']');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freed_memory_is_used_again_within_reason() {
        let mut kept = Kept::<f32>::default();
        kept.keep(Vec::with_capacity(10));
        assert!(kept.take(10).is_none(), "too small to bother");
        kept.keep(vec![1.0; 20_000]);
        assert!(kept.take(5_000).is_none(), "it would waste most of it");
        let again = kept.take(19_000).unwrap();
        assert!(again.is_empty() && again.capacity() == 20_000 && kept.numbers == 0);
        (0..100).for_each(|_| kept.keep(Vec::with_capacity(4 << 20)));
        assert_eq!((kept.items.len(), kept.numbers), (4, 16 << 20));
    }

    #[test]
    fn shapes_that_overflow_are_errors() {
        assert_eq!(count_of(&[2, 3]), Ok(6));
        assert_eq!(count_of(&[]), Ok(1));
        assert_eq!(count_of(&[0, 5]), Ok(0));
        assert!(count_of(&[usize::MAX, 2]).is_err());
        assert!(count_of(&[0, usize::MAX, usize::MAX]).is_err());
        assert!(count_of(&[1; 9]).is_err());
    }

    #[test]
    fn numbers_are_short_and_readable() {
        let show = |items: Vec<f64>| Tensor::new(vec![items.len()], items).to_string();
        assert_eq!(show(vec![1.0, 0.5, -0.0]), "tensor [1, 0.5, 0]");
        assert_eq!(show(vec![1.0 / 3.0, 1e-9]), "tensor [0.3333, 1.0000e-9]");
        assert_eq!(show(vec![f64::NAN, f64::INFINITY]), "tensor [NaN, inf]");
        let grid = Tensor::new(vec![2, 2], vec![1f32, 2.0, 3.0, 4.0]);
        assert_eq!(grid.to_string(), "tensor [[1, 2],\n        [3, 4]]");
        let long = Tensor::filled(vec![2000], 0.0, Kind::F32).unwrap();
        assert_eq!(long.to_string(), "tensor [0, 0, 0, ..., 0, 0, 0] de 2000");
        let none = Tensor::filled(vec![1_000_000, 0], 0.0, Kind::F32).unwrap();
        assert_eq!(none.to_string(), "tensor [] de 1000000x0");
    }
}
