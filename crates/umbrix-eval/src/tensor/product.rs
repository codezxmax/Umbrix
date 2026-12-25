//! Product of matrices. The numbers are copied into small blocks that fit in the memory of
//! the processor, and the inner loop is plain Rust that the compiler can vectorize.

use super::data::{count_of, filled, room, shape_text, with_kind, Real, Res, Tensor};
use super::threads::{split, threads};

/// Columns of the first matrix (rows of the second) in each block.
const DEPTH: usize = 256;
/// Rows of the first matrix in each block. A multiple of the rows of every tile.
const ROWS: usize = 96;

/// Numbers of a matrix, and how far apart are two rows and two columns.
#[derive(Clone, Copy)]
struct Grid<'a, T> {
    items: &'a [T],
    row: usize,
    column: usize,
}

/// Part of a product whose matrices are already packed.
pub struct Block<'a, T> {
    /// Rows of the first matrix, in groups that go column by column.
    left: &'a [T],
    /// Columns of the second one, in groups that go row by row.
    right: &'a [T],
    rows: usize,
    depth: usize,
    columns: usize,
}

/// Adds the product of a block to `out`, whose rows are `width` numbers apart. `FUSED` tells
/// whether the processor can multiply and add at once.
#[inline(always)]
pub fn run_block<T: Real, const H: usize, const W: usize, const FUSED: bool>(
    block: &Block<'_, T>,
    out: &mut [T],
    width: usize,
) {
    let Block {
        rows,
        depth,
        columns,
        ..
    } = *block;
    for (c, right) in block.right.chunks_exact(W * depth).enumerate() {
        let across = W.min(columns - c * W);
        for (r, left) in block.left.chunks_exact(H * depth).enumerate() {
            let down = H.min(rows - r * H);
            let mut sums = [[T::ZERO; W]; H];
            for (l, x) in left.chunks_exact(H).zip(right.chunks_exact(W)) {
                let l: &[T; H] = l.try_into().expect("chunks of H");
                let x: &[T; W] = x.try_into().expect("chunks of W");
                for i in 0..H {
                    for j in 0..W {
                        sums[i][j] = match FUSED {
                            true => l[i].fused(x[j], sums[i][j]),
                            false => sums[i][j] + l[i] * x[j],
                        };
                    }
                }
            }
            for (i, sums) in sums.iter().enumerate().take(down) {
                let at = (r * H + i) * width + c * W;
                for (y, s) in out[at..at + across].iter_mut().zip(sums) {
                    *y += *s;
                }
            }
        }
    }
}

/// Copies `rows` x `columns` numbers in groups of `size` rows, each one column by column.
/// The last group is filled up with zeros.
fn pack<T: Real>(from: Grid<T>, rows: usize, columns: usize, size: usize, out: &mut [T]) {
    for (group, out) in out.chunks_exact_mut(size * columns).enumerate() {
        let first = group * size;
        let present = size.min(rows - first);
        for (c, out) in out.chunks_exact_mut(size).enumerate() {
            let at = first * from.row + c * from.column;
            for (i, y) in out.iter_mut().enumerate() {
                *y = if i < present {
                    from.items[at + i * from.row]
                } else {
                    T::ZERO
                };
            }
        }
    }
}

/// Adds `a * b` to `out`, that has `m` rows of `n` numbers.
fn multiply<T: Real>(
    a: Grid<T>,
    b: Grid<T>,
    (m, k, n): (usize, usize, usize),
    out: &mut [T],
) -> Res<()> {
    if m == 0 || k == 0 || n == 0 {
        return Ok(());
    }
    // Packing does not pay for a few numbers.
    if m * k * n <= 1000 || k == 1 {
        for (i, out) in out.chunks_exact_mut(n).enumerate() {
            for p in 0..k {
                let x = a.items[i * a.row + p * a.column];
                for (j, y) in out.iter_mut().enumerate() {
                    *y += x * b.items[p * b.row + j * b.column];
                }
            }
        }
        return Ok(());
    }
    let (high, wide) = T::tile();
    let packed_width = n.div_ceil(wide) * wide;
    let mut right = filled(packed_width * k.min(DEPTH), T::ZERO)?;
    for start in (0..k).step_by(DEPTH) {
        let depth = DEPTH.min(k - start);
        let from = Grid {
            items: &b.items[start * b.row..],
            row: b.column,
            column: b.row,
        };
        let right = &mut right[..packed_width * depth];
        split(right, wide * depth, n * depth * 10, |first, part| {
            let from = Grid {
                items: &from.items[(first * wide * from.row).min(from.items.len())..],
                ..from
            };
            pack(from, n - first * wide, depth, wide, part);
        });
        let right = &*right;
        // Whole tiles for each thread, so that rows are always grouped alike.
        let step = ROWS.min(m.div_ceil(threads()).div_ceil(high) * high);
        let work = m * n * depth;
        split(out, n, work, |first, part| {
            // `first` may fall inside a tile; it does not change any result, because each
            // number is the sum of the same products in the same order.
            let mut left = vec![T::ZERO; step * depth];
            for (i, part) in part.chunks_mut(step * n).enumerate() {
                let top = first + i * step;
                let rows = part.len() / n;
                let left = &mut left[..rows.div_ceil(high) * high * depth];
                let from = Grid {
                    items: &a.items[top * a.row + start * a.column..],
                    ..a
                };
                pack(from, rows, depth, high, left);
                T::multiply_block(
                    &Block {
                        left,
                        right,
                        rows,
                        depth,
                        columns: n,
                    },
                    part,
                    n,
                );
            }
        });
    }
    Ok(())
}

/// Rows and columns of the matrices in the last two axes, and the other axes.
fn as_matrices(shape: &[usize], turned: bool) -> (&[usize], usize, usize) {
    let (others, matrix) = shape.split_at(shape.len() - 2);
    match turned {
        false => (others, matrix[0], matrix[1]),
        true => (others, matrix[1], matrix[0]),
    }
}

/// `a @ b`, over the last two axes and with the others broadcast. A vector is taken as a row
/// on the left and as a column on the right. `turn_a` and `turn_b` transpose them first.
pub fn product(a: &Tensor, b: &Tensor, turn_a: bool, turn_b: bool) -> Res<Tensor> {
    if a.kind() != b.kind() {
        let kind = super::data::Kind::F64;
        return product(&a.to_kind(kind)?, &b.to_kind(kind)?, turn_a, turn_b);
    }
    if a.axes() == 0 || b.axes() == 0 {
        return Err("producto() multiplica matrices; para multiplicar por un número usa '*'".into());
    }
    let (row, column) = (a.axes() == 1, b.axes() == 1);
    let sa = if row { vec![1, a.len()] } else { a.shape().to_vec() };
    let sb = if column { vec![b.len(), 1] } else { b.shape().to_vec() };
    let (turn_a, turn_b) = (turn_a && !row, turn_b && !column);
    let (others_a, m, k) = as_matrices(&sa, turn_a);
    let (others_b, k2, n) = as_matrices(&sb, turn_b);
    if k != k2 {
        return Err(format!(
            "No se pueden multiplicar matrices de {} y {}: las columnas de la primera ({}) deben ser tantas como las filas de la segunda ({})",
            shape_text(a.shape()), shape_text(b.shape()), k, k2
        ));
    }
    let others = super::elements::broadcast(others_a, others_b)?;
    let mut shape = others.clone();
    if !row {
        shape.push(m);
    }
    if !column {
        shape.push(n);
    }
    let count = count_of(&shape)?;
    with_kind!(a.kind(), T => {
        let mut out = filled::<T>(count, T::ZERO)?;
        let (xs, ys) = (a.items::<T>(), b.items::<T>());
        let grid = |items, columns: usize, turned: bool| match turned {
            false => Grid { items, row: columns, column: 1 },
            true => Grid { items, row: 1, column: columns },
        };
        let (ca, cb) = (sa[sa.len() - 1], sb[sb.len() - 1]);
        let pairs: usize = others.iter().product();
        if pairs == 1 || (others_b.iter().all(|&d| d == 1) && !turn_a) {
            // Many matrices by the same one are a single, longer matrix.
            multiply(grid(xs, ca, turn_a), grid(ys, cb, turn_b), (pairs * m, k, n), &mut out)?;
        } else if count > 0 && k > 0 {
            let places = |of: &[usize], size: usize| -> Vec<usize> {
                let mut steps = super::elements::broadcast_strides(of, &others);
                steps.iter_mut().for_each(|s| *s *= size);
                let mut at = Vec::with_capacity(pairs);
                super::elements::each_place(&others, &steps, |p| at.push(p));
                at
            };
            let at_a = places(others_a, m * k);
            let at_b = places(others_b, k * n);
            let failed = std::sync::Mutex::new(None);
            split(&mut out, m * n, pairs * m * n * k, |first, part| {
                for (i, part) in part.chunks_exact_mut(m * n).enumerate() {
                    let (x, y) = (at_a[first + i], at_b[first + i]);
                    let x = grid(&xs[x..x + m * k], ca, turn_a);
                    let y = grid(&ys[y..y + k * n], cb, turn_b);
                    if let Err(e) = multiply(x, y, (m, k, n), part) {
                        *failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                    }
                }
            });
            if let Some(e) = failed.into_inner().unwrap_or_else(|e| e.into_inner()) {
                return Err(e);
            }
        }
        Ok(Tensor::new(shape, out))
    })
}

/// Turns the squares of an image into columns: `[lote, canales, alto, ancho]` becomes
/// `[lote, canales * alto_v * ancho_v, posiciones]`. With them a convolution is a product.
pub struct Windows {
    pub size: [usize; 2],
    pub step: usize,
    pub margin: usize,
}

impl Windows {
    /// How many windows fit in each direction.
    pub fn fit(&self, height: usize, width: usize) -> Res<[usize; 2]> {
        if self.size.contains(&0) || self.step == 0 {
            return Err("La ventana y el paso deben ser al menos 1".into());
        }
        let along = |side: usize, window: usize| {
            let side = self.margin.checked_mul(2)?.checked_add(side)?;
            Some(side.checked_sub(window)? / self.step + 1)
        };
        match (along(height, self.size[0]), along(width, self.size[1])) {
            (Some(h), Some(w)) => Ok([h, w]),
            _ => Err(format!(
                "Una ventana de {}x{} no cabe en una imagen de {}x{} con relleno {}",
                self.size[0], self.size[1], height, width, self.margin
            )),
        }
    }

    /// Calls `f` with the runs of numbers that go from the image to its columns: where one
    /// starts in the image, where in the columns, and how many there are. In the image they
    /// are `step` apart, and in the columns together.
    fn each_run(&self, height: usize, width: usize, mut f: impl FnMut(usize, usize, usize)) {
        let Ok([down, across]) = self.fit(height, width) else {
            return;
        };
        let [wh, ww] = self.size;
        for y in 0..wh {
            for x in 0..ww {
                let line = y * ww + x;
                // Positions whose place (y, x) falls inside the image.
                let first = self.margin.saturating_sub(x).div_ceil(self.step);
                let end = match (width + self.margin).checked_sub(x + 1) {
                    Some(room) => (room / self.step + 1).min(across),
                    None => 0,
                };
                if first >= end {
                    continue;
                }
                for r in 0..down {
                    let Some(top) = (r * self.step + y).checked_sub(self.margin) else {
                        continue;
                    };
                    if top >= height {
                        break;
                    }
                    let left = first * self.step + x - self.margin;
                    f(
                        top * width + left,
                        line * down * across + r * across + first,
                        end - first,
                    );
                }
            }
        }
    }

    pub fn open(&self, x: &Tensor) -> Res<Tensor> {
        let &[batch, channels, height, width] = x.shape() else {
            return Err(four_axes(x));
        };
        let [down, across] = self.fit(height, width)?;
        let inside = count_of(&[self.size[0], self.size[1], down, across])?;
        let shape = vec![
            batch,
            count_of(&[channels, self.size[0], self.size[1]])?,
            count_of(&[down, across])?,
        ];
        let count = count_of(&shape)?;
        with_kind!(x.kind(), T => {
            let mut out = filled::<T>(count, T::ZERO)?;
            let from = x.items::<T>();
            split(&mut out, inside, count.saturating_mul(10), |first, part| {
                for (i, part) in part.chunks_exact_mut(inside).enumerate() {
                    let image = &from[(first + i) * height * width..][..height * width];
                    self.each_run(height, width, |at, to, count| {
                        let to = &mut part[to..to + count];
                        for (y, x) in to.iter_mut().zip(image[at..].iter().step_by(self.step)) {
                            *y = *x;
                        }
                    });
                }
            });
            Ok(Tensor::new(shape, out))
        })
    }

    /// The opposite way, adding the numbers that come from the same place of the image.
    pub fn close(&self, columns: &Tensor, shape: &[usize]) -> Res<Tensor> {
        let &[batch, channels, height, width] = shape else {
            return Err("La forma de la imagen es [lote, canales, alto, ancho]".into());
        };
        let count = count_of(shape)?;
        let [down, across] = self.fit(height, width)?;
        let inside = count_of(&[self.size[0], self.size[1], down, across])?;
        let expected = [
            batch,
            count_of(&[channels, self.size[0], self.size[1]])?,
            count_of(&[down, across])?,
        ];
        if columns.shape() != expected {
            return Err(format!(
                "Las ventanas de esa imagen tienen forma {}, no {}",
                shape_text(&expected),
                shape_text(columns.shape())
            ));
        }
        with_kind!(columns.kind(), T => {
            let mut out = filled::<T>(count, T::ZERO)?;
            let from = columns.items::<T>();
            let image = height * width;
            split(&mut out, image, columns.len().saturating_mul(10), |first, part| {
                for (i, part) in part.chunks_exact_mut(image).enumerate() {
                    let columns = &from[(first + i) * inside..][..inside];
                    self.each_run(height, width, |at, to, count| {
                        let places = part[at..].iter_mut().step_by(self.step);
                        for (y, x) in places.zip(&columns[to..to + count]) {
                            *y += *x;
                        }
                    });
                }
            });
            Ok(Tensor::new(shape.to_vec(), out))
        })
    }
}

fn four_axes(x: &Tensor) -> String {
    format!(
        "Las imágenes van en un tensor de forma [lote, canales, alto, ancho], y este es de {}",
        shape_text(x.shape())
    )
}

/// `filters` is `[salidas, canales, alto, ancho]`. As in every library of neural networks,
/// the filters are not flipped.
pub fn convolve(x: &Tensor, filters: &Tensor, step: usize, margin: usize) -> Res<Tensor> {
    let &[outputs, channels, height, width] = filters.shape() else {
        return Err(format!(
            "Los filtros van en un tensor de forma [salidas, canales, alto, ancho], y este es de {}",
            shape_text(filters.shape())
        ));
    };
    if x.axes() != 4 {
        return Err(four_axes(x));
    }
    if x.shape()[1] != channels {
        return Err(format!(
            "La imagen tiene {} canales y los filtros esperan {}",
            x.shape()[1],
            channels
        ));
    }
    let windows = Windows {
        size: [height, width],
        step,
        margin,
    };
    let [down, across] = windows.fit(x.shape()[2], x.shape()[3])?;
    let flat = filters.with_shape(vec![outputs, channels * height * width]);
    let out = product(&flat, &windows.open(x)?, false, false)?;
    Ok(out.with_shape(vec![x.shape()[0], outputs, down, across]))
}

/// Shrinks an image: the largest number of each window, or their mean.
pub fn pool(x: &Tensor, size: usize, step: usize, largest: bool) -> Res<Tensor> {
    let &[batch, channels, height, width] = x.shape() else {
        return Err(four_axes(x));
    };
    let windows = Windows {
        size: [size, size],
        step,
        margin: 0,
    };
    let [down, across] = windows.fit(height, width)?;
    let shape = vec![batch, channels, down, across];
    let count = count_of(&shape)?;
    with_kind!(x.kind(), T => {
        let mut out: Vec<T> = room(count)?;
        for image in x.items::<T>().chunks_exact((height * width).max(1)) {
            for r in 0..down {
                for c in 0..across {
                    let rows = (0..size).map(|i| &image[(r * step + i) * width + c * step..][..size]);
                    let items = rows.flatten().copied();
                    out.push(if largest {
                        items.reduce(super::elements::larger).unwrap_or_default()
                    } else {
                        T::of(items.map(T::wide).sum::<f64>() / (size * size) as f64)
                    });
                }
            }
        }
        Ok(Tensor::new(shape, out))
    })
}

#[cfg(test)]
mod tests {
    use super::super::random::Random;
    use super::*;

    fn random<T: Real>(shape: &[usize], seed: u64) -> Tensor {
        let mut r = Random::new(seed);
        let count = shape.iter().product();
        Tensor::new(shape.to_vec(), (0..count).map(|_| T::of(r.uniform() - 0.5)).collect::<Vec<T>>())
    }

    /// The definition, without any trick.
    fn slowly(a: &Tensor, b: &Tensor) -> Vec<f64> {
        let (m, k, n) = (a.shape()[0], a.shape()[1], b.shape()[1]);
        let mut out = Vec::new();
        for i in 0..m {
            for j in 0..n {
                out.push((0..k).map(|p| a.number(i * k + p) * b.number(p * n + j)).sum());
            }
        }
        out
    }

    fn close(a: &Tensor, b: &[f64], tolerance: f64) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.numbers().zip(b) {
            assert!((x - y).abs() < tolerance, "{x} {y}");
        }
    }

    #[test]
    fn products_follow_the_definition_at_every_size() {
        for (m, k, n) in [
            (1, 1, 1), (3, 2, 4), (1, 50, 70), (70, 50, 1), (6, 256, 16), (7, 257, 17),
            (97, 300, 33), (100, 11, 100), (13, 600, 5),
        ] {
            let (a, b) = (random::<f64>(&[m, k], 1), random::<f64>(&[k, n], 2));
            let expected = slowly(&a, &b);
            close(&product(&a, &b, false, false).unwrap(), &expected, 1e-11);
            let (a, b) = (random::<f32>(&[m, k], 1), random::<f32>(&[k, n], 2));
            close(&product(&a, &b, false, false).unwrap(), &expected, 1e-4);
            // Transposing both ways changes nothing.
            let turn = |x: &Tensor| super::super::elements::transpose(x, &[1, 0]).unwrap();
            let same = product(&turn(&a), &turn(&b), true, true).unwrap();
            assert!(same.equals(&product(&a, &b, false, false).unwrap()));
        }
    }

    #[test]
    fn many_matrices_at_once() {
        let a = random::<f64>(&[3, 1, 5, 7], 3);
        let b = random::<f64>(&[2, 7, 4], 4);
        let all = product(&a, &b, false, false).unwrap();
        assert_eq!(all.shape(), [3, 2, 5, 4]);
        for i in 0..3 {
            for j in 0..2 {
                let x: Vec<f64> = a.items::<f64>()[i * 35..][..35].to_vec();
                let y: Vec<f64> = b.items::<f64>()[j * 28..][..28].to_vec();
                let expected = slowly(&Tensor::new(vec![5, 7], x), &Tensor::new(vec![7, 4], y));
                let part = all.items::<f64>()[(i * 2 + j) * 20..][..20].to_vec();
                close(&Tensor::new(vec![20], part), &expected, 1e-12);
            }
        }
        let empty = Tensor::new::<f32>(vec![2, 0], vec![]);
        let none = Tensor::new::<f32>(vec![0, 3], vec![]);
        let zeros = product(&empty, &none, false, false).unwrap();
        assert_eq!((zeros.shape(), zeros.number(5)), (&[2, 3][..], 0.0));
        assert!(product(&a, &b, true, false).is_err());
    }

    #[test]
    fn windows_go_and_come_back() {
        // <open(x), y> = <x, close(y)>: one is the transpose of the other.
        for (size, step, margin) in [([3, 3], 1, 1), ([2, 3], 2, 0), ([1, 4], 3, 2), ([5, 5], 2, 4)] {
            let w = Windows { size, step, margin };
            let x = random::<f64>(&[2, 3, 7, 6], 5);
            let open = w.open(&x).unwrap();
            let y = random::<f64>(open.shape(), 6);
            let dot = |a: &Tensor, b: &Tensor| a.numbers().zip(b.numbers()).map(|(a, b)| a * b).sum::<f64>();
            let back = w.close(&y, x.shape()).unwrap();
            assert!((dot(&open, &y) - dot(&x, &back)).abs() < 1e-10);
        }
        let w = Windows { size: [9, 9], step: 1, margin: 0 };
        assert!(w.open(&random::<f32>(&[1, 1, 7, 6], 5)).is_err());
    }
}
