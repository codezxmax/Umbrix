//! PNG (ISO/IEC 15948): reads every kind, writes grey, RGB and RGBA of 8 bits.

use super::{damaged, Picture};
use crate::compress::{self, Wrapper};

pub const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

struct Header {
    width: usize,
    height: usize,
    depth: usize,
    kind: u8,
    interlaced: bool,
}

impl Header {
    fn channels(&self) -> usize {
        match self.kind {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        }
    }

    fn line(&self, width: usize) -> usize {
        (width * self.channels() * self.depth).div_ceil(8)
    }
}

fn header(data: &[u8]) -> Result<Header, String> {
    let h = data
        .get(8..33)
        .filter(|h| h[..8] == *b"\0\0\0\x0dIHDR")
        .ok_or_else(|| damaged("no dice su tamaño"))?;
    let long = |at: usize| u32::from_be_bytes(h[at..at + 4].try_into().expect("four bytes")) as usize;
    let header = Header {
        width: long(8),
        height: long(12),
        depth: h[16] as usize,
        kind: h[17],
        interlaced: h[20] == 1,
    };
    let known = match header.kind {
        0 => matches!(header.depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(header.depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(header.depth, 8 | 16),
        _ => false,
    };
    if !known || h[18] != 0 || h[19] != 0 || h[20] > 1 {
        return Err(damaged("una clase de PNG que no existe"));
    }
    Ok(header)
}

/// Width, height and channels.
pub fn info(data: &[u8]) -> Result<(usize, usize, usize), String> {
    let h = header(data)?;
    Ok((h.width, h.height, if h.kind == 3 { 3 } else { h.channels() }))
}

/// The seven passes of an interlaced file: first column and row, and the steps.
const PASSES: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

pub fn decode(data: &[u8], limit: usize) -> Result<Picture, String> {
    let h = header(data)?;
    super::check_size(h.width, h.height, limit)?;
    let mut packed = Vec::new();
    let mut palette: Vec<[u8; 4]> = Vec::new();
    let mut clear: Option<Vec<u8>> = None;
    let mut at = 33;
    while let Some(head) = data.get(at..at + 8) {
        let size = u32::from_be_bytes(head[..4].try_into().expect("four bytes")) as usize;
        let Some(body) = data.get(at + 8..(at + 8).saturating_add(size)) else {
            return Err(damaged("termina antes de tiempo"));
        };
        match &head[4..] {
            b"IDAT" => {
                let crc = data.get(at + 8 + size..at + 12 + size);
                if crc != Some(&compress::crc32(&data[at + 4..at + 8 + size], 0).to_be_bytes()) {
                    return Err(damaged("una suma de control no coincide"));
                }
                packed.extend_from_slice(body);
            }
            b"PLTE" => palette = body.as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2], 255]).collect(),
            b"tRNS" => clear = Some(body.to_vec()),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + size;
    }
    let passes: Vec<(usize, usize, usize, usize)> = if h.interlaced {
        PASSES.to_vec()
    } else {
        vec![(0, 0, 1, 1)]
    };
    let sizes: Vec<(usize, usize)> = passes
        .iter()
        .map(|(x, y, dx, dy)| {
            let wide = h.width.saturating_sub(*x).div_ceil(*dx);
            let tall = h.height.saturating_sub(*y).div_ceil(*dy);
            if wide == 0 { (0, 0) } else { (wide, tall) }
        })
        .collect();
    let total: usize = sizes.iter().map(|(w, t)| (h.line(*w) + 1) * t).sum();
    let mut raw = compress::decompress(&packed, Wrapper::Zlib, total)
        .map_err(|_| damaged("sus datos no se pueden descomprimir"))?;
    if raw.len() != total {
        return Err(damaged("le faltan datos"));
    }
    // One colour of a file without transparency of its own may be marked as clear.
    let clear_colour: Option<Vec<u16>> = clear
        .as_ref()
        .filter(|_| matches!(h.kind, 0 | 2))
        .map(|c| c.as_chunks::<2>().0.iter().map(|p| u16::from(p[0]) << 8 | u16::from(p[1])).collect());
    if let (3, Some(alpha)) = (h.kind, &clear) {
        for (p, a) in palette.iter_mut().zip(alpha) {
            p[3] = *a;
        }
    }
    let mut pixels = vec![0u8; h.width * h.height * 4];
    let step = (h.channels() * h.depth).div_ceil(8);
    let mut rest = &mut raw[..];
    for ((x0, y0, dx, dy), (wide, tall)) in passes.into_iter().zip(sizes) {
        let line = h.line(wide);
        let mut above = vec![0u8; line];
        for y in 0..tall {
            let (row, after) = rest.split_at_mut(line + 1);
            rest = after;
            let (filter, row) = row.split_first_mut().expect("it has the filter");
            unfilter(*filter, row, &above, step)?;
            above.copy_from_slice(row);
            let start = (y0 + y * dy) * h.width;
            for x in 0..wide {
                let colour = colour_at(&h, row, x, &palette, clear_colour.as_deref())?;
                let at = (start + x0 + x * dx) * 4;
                pixels[at..at + 4].copy_from_slice(&colour);
            }
        }
    }
    Ok(Picture {
        width: h.width,
        height: h.height,
        pixels,
        orientation: 1,
    })
}

#[inline]
fn colour_at(
    h: &Header,
    row: &[u8],
    x: usize,
    palette: &[[u8; 4]],
    clear: Option<&[u16]>,
) -> Result<[u8; 4], String> {
    let n = h.channels();
    // The value as written, which is what `clear` compares, and as a byte.
    let sample = |c: usize| -> (u16, u8) {
        let i = x * n + c;
        match h.depth {
            8 => (u16::from(row[i]), row[i]),
            16 => (u16::from(row[i * 2]) << 8 | u16::from(row[i * 2 + 1]), row[i * 2]),
            bits => {
                let per_byte = 8 / bits;
                let shift = 8 - bits - i % per_byte * bits;
                let max = (1u8 << bits) - 1;
                let v = row[i / per_byte] >> shift & max;
                (u16::from(v), if h.kind == 3 { v } else { v * (255 / max) })
            }
        }
    };
    Ok(match h.kind {
        3 => *palette
            .get(usize::from(sample(0).1))
            .ok_or_else(|| damaged("un color que no está en su paleta"))?,
        0 => {
            let (raw, v) = sample(0);
            let hidden = clear.is_some_and(|c| c.first() == Some(&raw));
            [v, v, v, if hidden { 0 } else { 255 }]
        }
        4 => {
            let v = sample(0).1;
            [v, v, v, sample(1).1]
        }
        2 => {
            let [r, g, b] = [sample(0), sample(1), sample(2)];
            let hidden = clear.is_some_and(|c| c == [r.0, g.0, b.0]);
            [r.1, g.1, b.1, if hidden { 0 } else { 255 }]
        }
        _ => [sample(0).1, sample(1).1, sample(2).1, sample(3).1],
    })
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (x, y, z) = (i16::from(a), i16::from(b), i16::from(c));
    let p = x + y - z;
    let (pa, pb, pc) = ((p - x).abs(), (p - y).abs(), (p - z).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// What the filter expects at a place, from the left, the one above and the one between.
#[inline]
fn expected(filter: u8, left: u8, up: u8, corner: u8) -> u8 {
    match filter {
        0 => 0,
        1 => left,
        2 => up,
        3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
        _ => paeth(left, up, corner),
    }
}

fn unfilter(filter: u8, row: &mut [u8], above: &[u8], step: usize) -> Result<(), String> {
    if filter > 4 {
        return Err(damaged("un filtro que no existe"));
    }
    for i in 0..row.len() {
        let (left, corner) = if i >= step { (row[i - step], above[i - step]) } else { (0, 0) };
        row[i] = row[i].wrapping_add(expected(filter, left, above[i], corner));
    }
    Ok(())
}

pub fn encode(pixels: &[u8], width: usize, height: usize, level: usize) -> Vec<u8> {
    let opaque = pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let grey = pixels.as_chunks::<4>().0.iter().all(|p| p[0] == p[1] && p[1] == p[2]);
    let (kind, picked): (u8, &[usize]) = match (grey, opaque) {
        (true, true) => (0, &[0]),
        (true, false) => (4, &[0, 3]),
        (false, true) => (2, &[0, 1, 2]),
        (false, false) => (6, &[0, 1, 2, 3]),
    };
    let step = picked.len();
    let line = width * step;
    let mut raw = Vec::with_capacity((line + 1) * height);
    let (mut above, mut row) = (vec![0u8; line], vec![0u8; line]);
    let mut tries: [Vec<u8>; 5] = Default::default();
    for source in pixels.chunks_exact(width * 4) {
        for (out, p) in row.chunks_exact_mut(step).zip(source.as_chunks::<4>().0.iter()) {
            for (o, c) in out.iter_mut().zip(picked) {
                *o = p[*c];
            }
        }
        // The usual guess of the best filter: the one that leaves the smallest numbers.
        let mut best = (u64::MAX, 0);
        for (filter, out) in tries.iter_mut().enumerate() {
            out.clear();
            out.extend((0..line).map(|i| {
                let (left, corner) = if i >= step { (row[i - step], above[i - step]) } else { (0, 0) };
                row[i].wrapping_sub(expected(filter as u8, left, above[i], corner))
            }));
            let cost = out.iter().map(|b| u64::from((*b as i8).unsigned_abs())).sum();
            if cost < best.0 {
                best = (cost, filter);
            }
        }
        raw.push(best.1 as u8);
        raw.extend_from_slice(&tries[best.1]);
        std::mem::swap(&mut above, &mut row);
    }
    let mut out = SIGNATURE.to_vec();
    let mut chunk = |name: &[u8; 4], body: &[u8]| {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        let crc = compress::crc32(&out[start..], 0);
        out.extend_from_slice(&crc.to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend_from_slice(&(width as u32).to_be_bytes());
    head.extend_from_slice(&(height as u32).to_be_bytes());
    head.extend_from_slice(&[8, kind, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &compress::compress(&raw, Wrapper::Zlib, level));
    chunk(b"IEND", &[]);
    out
}
