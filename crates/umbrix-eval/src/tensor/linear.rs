//! Systems of equations and singular values, always with 64 bits.

use super::data::{filled, Kind, Res, Tensor};
use super::elements::transpose;

fn matrix(x: &Tensor, what: &str) -> Res<(usize, usize, Tensor)> {
    match *x.shape() {
        [rows, columns] => Ok((rows, columns, x.to_kind(Kind::F64)?)),
        _ => Err(format!("{} necesita una matriz", what)),
    }
}

/// The `x` of `a @ x = b`, by elimination with the largest pivot of each column.
pub fn solve(a: &Tensor, b: &Tensor) -> Res<Tensor> {
    let (n, columns, a) = matrix(a, "resolver()")?;
    let is_vector = b.axes() == 1;
    if n != columns || b.axes() > 2 || b.axes() == 0 || b.shape()[0] != n {
        return Err(
            "resolver(a, b) necesita una matriz cuadrada y tantas filas en b como en a".into(),
        );
    }
    let m = if is_vector { 1 } else { b.shape()[1] };
    let b = b.to_kind(Kind::F64)?;
    let mut left = filled(n * n, 0.0)?;
    left.copy_from_slice(a.items::<f64>());
    let mut right = filled(n * m, 0.0)?;
    right.copy_from_slice(b.items::<f64>());
    let largest = left.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    for k in 0..n {
        let pivot = (k..n)
            .max_by(|&i, &j| left[i * n + k].abs().total_cmp(&left[j * n + k].abs()))
            .unwrap_or(k);
        let size = left[pivot * n + k].abs();
        // As small as the rounding errors: there is no single solution.
        if size.is_nan() || size <= largest * n as f64 * f64::EPSILON {
            return Err("El sistema no tiene una solución única: alguna fila es combinación de las demás".into());
        }
        if pivot != k {
            (0..n).for_each(|j| left.swap(pivot * n + j, k * n + j));
            (0..m).for_each(|j| right.swap(pivot * m + j, k * m + j));
        }
        let (above, below) = left.split_at_mut((k + 1) * n);
        let row = &above[k * n..];
        let (above_b, below_b) = right.split_at_mut((k + 1) * m);
        let row_b = &above_b[k * m..];
        for (line, line_b) in below.chunks_exact_mut(n).zip(below_b.chunks_exact_mut(m.max(1))) {
            let factor = line[k] / row[k];
            if factor != 0.0 {
                line[k..].iter_mut().zip(&row[k..]).for_each(|(y, x)| *y -= factor * x);
                line_b.iter_mut().zip(row_b).for_each(|(y, x)| *y -= factor * x);
            }
        }
    }
    for k in (0..n).rev() {
        for j in 0..m {
            let known: f64 = (k + 1..n).map(|i| left[k * n + i] * right[i * m + j]).sum();
            right[k * m + j] = (right[k * m + j] - known) / left[k * n + k];
        }
    }
    let shape = if is_vector { vec![n] } else { vec![n, m] };
    Ok(Tensor::new(shape, right))
}

/// `a = u @ diag(s) @ v^T`, with `s` from largest to smallest and as many columns in `u` and
/// `v` as the short side of `a`. By rotations between pairs of columns (one-sided Jacobi),
/// slow for thousands of columns but very exact.
pub fn singular_values(a: &Tensor) -> Res<(Tensor, Tensor, Tensor)> {
    let (rows, columns, a) = matrix(a, "svd()")?;
    if a.numbers().any(|v| !v.is_finite()) {
        return Err("svd() no puede trabajar con NaN ni infinito: revisa los datos".into());
    }
    if rows < columns {
        let (v, s, u) = singular_values(&transpose(&a, &[1, 0])?)?;
        return Ok((u, s, v));
    }
    let (m, n) = (rows, columns);
    // Each column of `a`, and of `v`, together in memory.
    let turned = transpose(&a, &[1, 0])?;
    let mut u = filled(m * n, 0.0)?;
    u.copy_from_slice(turned.items::<f64>());
    let mut v = filled(n * n, 0.0)?;
    (0..n).for_each(|i| v[i * n + i] = 1.0);
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    for _ in 0..60 {
        let mut changed = false;
        for q in 1..n {
            for p in 0..q {
                let (x, y) = two_rows(&mut u, m, p, q);
                let (a, b, c) = (dot(x, x), dot(y, y), dot(x, y));
                if c == 0.0 || c.abs() <= 1e-15 * (a * b).sqrt() {
                    continue;
                }
                changed = true;
                let z = (b - a) / (2.0 * c);
                let t = z.signum() / (z.abs() + (1.0 + z * z).sqrt());
                let cos = 1.0 / (1.0 + t * t).sqrt();
                let sin = cos * t;
                rotate(x, y, cos, sin);
                let (x, y) = two_rows(&mut v, n, p, q);
                rotate(x, y, cos, sin);
            }
        }
        if !changed {
            break;
        }
    }
    let sizes: Vec<f64> = u.chunks_exact(m.max(1)).map(|c| dot(c, c).sqrt()).collect();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| sizes[j].total_cmp(&sizes[i]));
    let mut left = filled(m * n, 0.0)?;
    let mut right = filled(n * n, 0.0)?;
    for (to, &from) in order.iter().enumerate() {
        for i in 0..m {
            if sizes[from] > 0.0 {
                left[i * n + to] = u[from * m + i] / sizes[from];
            }
        }
        for i in 0..n {
            right[i * n + to] = v[from * n + i];
        }
    }
    let sizes = order.iter().map(|&i| sizes[i]).collect::<Vec<_>>();
    Ok((
        Tensor::new(vec![m, n], left),
        Tensor::new(vec![n], sizes),
        Tensor::new(vec![n, n], right),
    ))
}

/// Two different rows of a matrix, to change both. `p` goes before `q`.
fn two_rows(items: &mut [f64], width: usize, p: usize, q: usize) -> (&mut [f64], &mut [f64]) {
    let (before, after) = items.split_at_mut(q * width);
    (&mut before[p * width..][..width], &mut after[..width])
}

fn rotate(x: &mut [f64], y: &mut [f64], cos: f64, sin: f64) {
    for (x, y) in x.iter_mut().zip(y) {
        (*x, *y) = (cos * *x - sin * *y, sin * *x + cos * *y);
    }
}

#[cfg(test)]
mod tests {
    use super::super::product::product;
    use super::super::random::Random;
    use super::*;

    fn random(shape: &[usize]) -> Tensor {
        let mut r = Random::new(9);
        let count: usize = shape.iter().product();
        Tensor::new(shape.to_vec(), (0..count).map(|_| r.normal()).collect::<Vec<_>>())
    }

    fn close(a: &Tensor, b: &Tensor) {
        assert_eq!(a.shape(), b.shape());
        for (x, y) in a.numbers().zip(b.numbers()) {
            assert!((x - y).abs() < 1e-9, "{x} {y}");
        }
    }

    #[test]
    fn solutions_satisfy_the_system() {
        let a = random(&[12, 12]);
        for shape in [&[12, 3][..], &[12]] {
            let b = random(shape);
            close(&product(&a, &solve(&a, &b).unwrap(), false, false).unwrap(), &b);
        }
        let same = Tensor::new(vec![2, 2], vec![1.0, 2.0, 2.0, 4.0]);
        assert!(solve(&same, &random(&[2])).is_err());
        assert!(solve(&random(&[2, 3]), &random(&[2])).is_err());
        let none = Tensor::new(vec![0, 0], Vec::<f64>::new());
        assert_eq!(solve(&none, &random(&[0])).unwrap().len(), 0);
    }

    #[test]
    fn singular_values_rebuild_the_matrix() {
        for shape in [&[9, 5], &[5, 9], &[6, 6], &[1, 4]] {
            let a = random(shape);
            let (u, s, v) = singular_values(&a).unwrap();
            let r = shape[0].min(shape[1]);
            assert_eq!((u.shape(), v.shape()), (&[shape[0], r][..], &[shape[1], r][..]));
            let scaled: Vec<f64> = u.numbers().enumerate().map(|(i, x)| x * s.number(i % r)).collect();
            let scaled = Tensor::new(u.shape().to_vec(), scaled);
            close(&product(&scaled, &v, false, true).unwrap(), &a);
            assert!((1..r).all(|i| s.number(i - 1) >= s.number(i)));
            let mut one = Tensor::filled(vec![r, r], 0.0, Kind::F64).unwrap();
            let items = one.items_mut::<f64>().unwrap();
            (0..r).for_each(|i| items[i * r + i] = 1.0);
            close(&product(&v, &v, true, false).unwrap(), &one);
        }
        // Repeated columns: one of the values is 0.
        let flat = Tensor::new(vec![3, 2], vec![1.0, 1.0, 2.0, 2.0, 3.0, 3.0]);
        let (_, s, _) = singular_values(&flat).unwrap();
        assert!((s.number(0) - 28f64.sqrt()).abs() < 1e-12 && s.number(1) < 1e-12);
        assert!(singular_values(&Tensor::new(vec![1, 1], vec![f64::NAN])).is_err());
    }
}
