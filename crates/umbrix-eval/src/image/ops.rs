//! What goes over every point of a picture.

/// Weights of the source for each place of the result, with the Lanczos filter.
fn weights(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = from as f64 / to as f64;
    // When it shrinks, the filter covers everything that ends in the same point.
    let wide = scale.max(1.0);
    let reach = 3.0 * wide;
    let sinc = |x: f64| {
        let x = x * std::f64::consts::PI;
        if x.abs() < 1e-9 { 1.0 } else { x.sin() / x }
    };
    (0..to)
        .map(|i| {
            let centre = (i as f64 + 0.5) * scale;
            let start = (centre - reach).floor().max(0.0) as usize;
            let end = ((centre + reach).ceil() as usize).min(from);
            let raw: Vec<f64> = (start..end)
                .map(|j| {
                    let x = (j as f64 + 0.5 - centre) / wide;
                    if x.abs() < 3.0 { sinc(x) * sinc(x / 3.0) } else { 0.0 }
                })
                .collect();
            let sum: f64 = raw.iter().sum();
            (start, raw.iter().map(|w| (w / sum) as f32).collect())
        })
        .collect()
}

pub fn resize(data: &[u8], w: usize, h: usize, w2: usize, h2: usize) -> Vec<u8> {
    if (w, h) == (w2, h2) {
        return data.to_vec();
    }
    // The colour of a clear point must not stain its neighbours: it counts by its opacity.
    let (columns, rows) = (weights(w, w2), weights(h, h2));
    let mut middle = vec![0f32; w2 * h * 4];
    let mut line = vec![0f32; w * 4];
    for (source, out) in data.chunks_exact(w * 4).zip(middle.chunks_exact_mut(w2 * 4)) {
        for (l, p) in line.as_chunks_mut::<4>().0.iter_mut().zip(source.as_chunks::<4>().0.iter()) {
            let a = f32::from(p[3]) / 255.0;
            l[0] = f32::from(p[0]) * a;
            l[1] = f32::from(p[1]) * a;
            l[2] = f32::from(p[2]) * a;
            l[3] = f32::from(p[3]);
        }
        for (o, (start, ws)) in out.as_chunks_mut::<4>().0.iter_mut().zip(&columns) {
            let mut sum = [0f32; 4];
            for (p, w) in line[start * 4..].as_chunks::<4>().0.iter().zip(ws) {
                for (s, v) in sum.iter_mut().zip(p) {
                    *s += v * w;
                }
            }
            o.copy_from_slice(&sum);
        }
    }
    let mut out = vec![0u8; w2 * h2 * 4];
    let mut sum = vec![0f32; w2 * 4];
    for (target, (start, ws)) in out.chunks_exact_mut(w2 * 4).zip(&rows) {
        sum.fill(0.0);
        for (row, w) in middle[start * w2 * 4..].chunks_exact(w2 * 4).zip(ws) {
            for (s, v) in sum.iter_mut().zip(row) {
                *s += v * w;
            }
        }
        for (t, s) in target.as_chunks_mut::<4>().0.iter_mut().zip(sum.as_chunks::<4>().0.iter()) {
            let a = s[3].clamp(0.0, 255.0);
            if a > 0.0 {
                for c in 0..3 {
                    t[c] = (s[c] * 255.0 / a + 0.5) as u8;
                }
            }
            t[3] = (a + 0.5) as u8;
        }
    }
    out
}

/// Without blending: for drawings of big points.
pub fn nearest(data: &[u8], w: usize, h: usize, w2: usize, h2: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(w2 * h2 * 4);
    for y in 0..h2 {
        let row = &data[(y * 2 + 1) * h / (h2 * 2) * w * 4..];
        for x in 0..w2 {
            let at = (x * 2 + 1) * w / (w2 * 2) * 4;
            out.extend_from_slice(&row[at..at + 4]);
        }
    }
    out
}

/// A part of the picture. What is outside of it is clear.
pub fn crop(data: &[u8], w: usize, h: usize, x: i64, y: i64, w2: usize, h2: usize) -> Vec<u8> {
    let mut out = vec![0u8; w2 * h2 * 4];
    let (w, h) = (w as i64, h as i64);
    let from = x.clamp(0, w);
    let to = x.saturating_add(w2 as i64).clamp(from, w);
    for (i, target) in out.chunks_exact_mut(w2 * 4).enumerate() {
        let row = y.saturating_add(i as i64);
        if (0..h).contains(&row) && to > from {
            let source = &data[((row * w + from) * 4) as usize..((row * w + to) * 4) as usize];
            let at = ((from - x) * 4) as usize;
            target[at..at + source.len()].copy_from_slice(source);
        }
    }
    out
}

/// Turns and mirrors with the numbers of EXIF: 3 is half a turn, 6 a quarter to the right, 8 a
/// quarter to the left, 2 a mirror and 4 upside down.
pub fn orient(data: &[u8], w: usize, h: usize, how: u8) -> Vec<u8> {
    let (w2, h2) = if how >= 5 { (h, w) } else { (w, h) };
    let mut out = Vec::with_capacity(data.len());
    for y in 0..h2 {
        for x in 0..w2 {
            let (sx, sy) = match how {
                1 => (x, y),
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            let at = (sy * w + sx) * 4;
            out.extend_from_slice(&data[at..at + 4]);
        }
    }
    out
}

/// Turns any number of degrees to the right, around the centre, on a canvas of another size.
pub fn rotate(data: &[u8], w: usize, h: usize, degrees: f64, w2: usize, h2: usize) -> Vec<u8> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let mut out = Vec::with_capacity(w2 * h2 * 4);
    let point = |x: i64, y: i64| -> [f64; 4] {
        if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
            return [0.0; 4];
        }
        let p = &data[(y as usize * w + x as usize) * 4..][..4];
        let a = f64::from(p[3]) / 255.0;
        [f64::from(p[0]) * a, f64::from(p[1]) * a, f64::from(p[2]) * a, f64::from(p[3])]
    };
    for y in 0..h2 {
        for x in 0..w2 {
            let (dx, dy) = (x as f64 + 0.5 - w2 as f64 / 2.0, y as f64 + 0.5 - h2 as f64 / 2.0);
            let sx = dx * cos + dy * sin + w as f64 / 2.0 - 0.5;
            let sy = -dx * sin + dy * cos + h as f64 / 2.0 - 0.5;
            let (x0, y0) = (sx.floor(), sy.floor());
            let (fx, fy) = (sx - x0, sy - y0);
            let (x0, y0) = (x0 as i64, y0 as i64);
            let mut sum = [0f64; 4];
            for (px, py, weight) in [
                (x0, y0, (1.0 - fx) * (1.0 - fy)),
                (x0 + 1, y0, fx * (1.0 - fy)),
                (x0, y0 + 1, (1.0 - fx) * fy),
                (x0 + 1, y0 + 1, fx * fy),
            ] {
                for (s, v) in sum.iter_mut().zip(point(px, py)) {
                    *s += v * weight;
                }
            }
            let a = sum[3];
            let c = |v: f64| if a > 0.0 { (v * 255.0 / a + 0.5) as u8 } else { 0 };
            out.extend_from_slice(&[c(sum[0]), c(sum[1]), c(sum[2]), (a + 0.5) as u8]);
        }
    }
    out
}

/// Each new colour is a sum of the old ones: four rows of red, green, blue, opacity and a
/// constant.
pub fn colours(data: &[u8], m: &[f64]) -> Vec<u8> {
    let m: Vec<f32> = m.iter().map(|v| *v as f32).collect();
    let mut out = Vec::with_capacity(data.len());
    for p in data.as_chunks::<4>().0.iter() {
        let [r, g, b, a] = [p[0], p[1], p[2], p[3]].map(f32::from);
        for row in m.as_chunks::<5>().0.iter() {
            out.push((row[0] * r + row[1] * g + row[2] * b + row[3] * a + row[4] + 0.5) as u8);
        }
    }
    out
}

/// Every point becomes a mix of its neighbours. Opacity stays as it is.
pub fn convolve(data: &[u8], w: usize, h: usize, kernel: &[f64], side: usize) -> Vec<u8> {
    let reach = (side / 2) as i64;
    let mut out = Vec::with_capacity(data.len());
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let mut sum = [0f64; 3];
            for (i, k) in kernel.iter().enumerate() {
                let px = (x + (i % side) as i64 - reach).clamp(0, w as i64 - 1);
                let py = (y + (i / side) as i64 - reach).clamp(0, h as i64 - 1);
                let at = (py as usize * w + px as usize) * 4;
                for (s, v) in sum.iter_mut().zip(&data[at..at + 3]) {
                    *s += k * f64::from(*v);
                }
            }
            out.extend(sum.map(|v| (v + 0.5) as u8));
            out.push(data[(y as usize * w + x as usize) * 4 + 3]);
        }
    }
    out
}

/// Three averages in each direction, which look like a Gaussian blur of that radius.
pub fn blur(data: &[u8], w: usize, h: usize, radius: f64) -> Vec<u8> {
    let reach = (radius * 0.94).round() as usize;
    if reach == 0 {
        return data.to_vec();
    }
    let mut now: Vec<f32> = data
        .as_chunks::<4>().0.iter()
        .flat_map(|p| {
            let a = f32::from(p[3]) / 255.0;
            [f32::from(p[0]) * a, f32::from(p[1]) * a, f32::from(p[2]) * a, f32::from(p[3])]
        })
        .collect();
    let mut next = now.clone();
    // `lines` lines of `size` points, `step` apart from each other.
    let mut average = |lines: usize, line_step: usize, size: usize, step: usize| {
        for _ in 0..3 {
            for line in 0..lines {
                for c in 0..4 {
                    let at = |i: usize| (line * line_step + i * step) * 4 + c;
                    let mut sum = 0f64;
                    let get = |i: i64| i.clamp(0, size as i64 - 1) as usize;
                    let reach = reach as i64;
                    for i in -reach..=reach {
                        sum += f64::from(now[at(get(i))]);
                    }
                    for i in 0..size {
                        next[at(i)] = (sum / (2 * reach + 1) as f64) as f32;
                        sum += f64::from(now[at(get(i as i64 + reach + 1))])
                            - f64::from(now[at(get(i as i64 - reach))]);
                    }
                }
            }
            std::mem::swap(&mut now, &mut next);
        }
    };
    average(h, w, w, 1);
    average(w, 1, h, w);
    now.as_chunks::<4>().0.iter()
        .flat_map(|p| {
            let a = p[3];
            let c = |v: f32| if a > 0.0 { (v * 255.0 / a + 0.5) as u8 } else { 0 };
            [c(p[0]), c(p[1]), c(p[2]), (a + 0.5) as u8]
        })
        .collect()
}

/// Puts a colour over a point, by its opacity from 0 to 1.
#[inline]
fn blend(p: &mut [u8], colour: &[u8], opacity: f32) {
    let a = f32::from(colour[3]) / 255.0 * opacity;
    if a >= 0.999 {
        p.copy_from_slice(&[colour[0], colour[1], colour[2], 255]);
        return;
    }
    let below = f32::from(p[3]) / 255.0 * (1.0 - a);
    let total = a + below;
    if total <= 0.0 {
        return;
    }
    for c in 0..3 {
        p[c] = ((f32::from(colour[c]) * a + f32::from(p[c]) * below) / total + 0.5) as u8;
    }
    p[3] = (total * 255.0 + 0.5) as u8;
}

pub fn over_white(data: &[u8]) -> Vec<u8> {
    let mut out = vec![255u8; data.len()];
    for (o, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(data.as_chunks::<4>().0.iter()) {
        blend(o, p, 1.0);
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn paste(
    data: &mut [u8],
    w: usize,
    h: usize,
    other: &[u8],
    w2: usize,
    h2: usize,
    (x, y): (i64, i64),
    opacity: f64,
) {
    for row in 0..h2 as i64 {
        let ty = y.saturating_add(row);
        if !(0..h as i64).contains(&ty) {
            continue;
        }
        for column in 0..w2 as i64 {
            let tx = x.saturating_add(column);
            if (0..w as i64).contains(&tx) {
                let from = ((row * w2 as i64 + column) * 4) as usize;
                let at = ((ty * w as i64 + tx) * 4) as usize;
                blend(&mut data[at..at + 4], &other[from..from + 4], opacity as f32);
            }
        }
    }
}

/// Parts in which each row is cut to smooth the edges.
const SLICES: usize = 8;

/// Fills outlines, `[x, y, x, y, ...]` each. A place is inside if the outlines go around it,
/// so one that turns the other way makes a hole.
pub fn fill(data: &mut [u8], w: usize, h: usize, shapes: &[Vec<f64>], colour: [u8; 4]) {
    // Edges from top to bottom, with their direction.
    let mut edges: Vec<(f64, f64, f64, f64, i32)> = Vec::new();
    for shape in shapes {
        let points: Vec<(f64, f64)> = shape.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect();
        for (i, a) in points.iter().enumerate() {
            let b = points[(i + 1) % points.len()];
            if a.1 < b.1 {
                edges.push((a.1, b.1, a.0, (b.0 - a.0) / (b.1 - a.1), 1));
            } else if a.1 > b.1 {
                edges.push((b.1, a.1, b.0, (a.0 - b.0) / (a.1 - b.1), -1));
            }
        }
    }
    edges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(first) = edges.first() else { return };
    let last = edges.iter().fold(f64::MIN, |m, e| m.max(e.1));
    let (top, bottom) = (first.0.clamp(0.0, h as f64) as usize, last.ceil().clamp(0.0, h as f64) as usize);
    let mut next = 0;
    let mut active: Vec<(f64, f64, f64, f64, i32)> = Vec::new();
    let (mut part, mut whole) = (vec![0f32; w + 1], vec![0f32; w + 2]);
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for y in top..bottom {
        while next < edges.len() && edges[next].0 < (y + 1) as f64 {
            active.push(edges[next]);
            next += 1;
        }
        active.retain(|e| e.1 > y as f64);
        part.fill(0.0);
        whole.fill(0.0);
        for slice in 0..SLICES {
            let at = y as f64 + (slice as f64 + 0.5) / SLICES as f64;
            crossings.clear();
            crossings.extend(
                active
                    .iter()
                    .filter(|e| e.0 <= at && at < e.1)
                    .map(|e| (e.2 + (at - e.0) * e.3, e.4)),
            );
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut around, mut start) = (0, 0.0);
            for (x, direction) in &crossings {
                let before = around;
                around += direction;
                if before == 0 {
                    start = *x;
                } else if around == 0 {
                    let (a, b) = (start.clamp(0.0, w as f64), x.clamp(0.0, w as f64));
                    let (i, j) = (a as usize, b as usize);
                    if i == j {
                        part[i] += (b - a) as f32;
                    } else {
                        part[i] += (i + 1) as f32 - a as f32;
                        part[j] += (b - j as f64) as f32;
                        whole[i + 1] += 1.0;
                        whole[j] -= 1.0;
                    }
                }
            }
        }
        let mut inside = 0f32;
        for (x, p) in data[y * w * 4..(y + 1) * w * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
            inside += whole[x];
            let cover = (inside + part[x]) / SLICES as f32;
            if cover > 0.002 {
                blend(p, &colour, cover.min(1.0));
            }
        }
    }
}
