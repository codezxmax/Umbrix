//! JPEG (ITU-T T.81): reads baseline and progressive files, writes baseline ones.

use super::{damaged, Picture};

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

struct Huffman {
    /// Value and length for the codes of up to 9 bits.
    fast: [(u8, u8); 512],
    /// Largest code of each length, and where its values start.
    max_code: [i32; 17],
    offset: [i32; 17],
    values: Vec<u8>,
}

impl Huffman {
    fn new(counts: &[u8], values: Vec<u8>) -> Result<Self, String> {
        let mut table = Self {
            fast: [(0, 0); 512],
            max_code: [-1; 17],
            offset: [0; 17],
            values,
        };
        let (mut code, mut index) = (0i32, 0i32);
        for length in 1..=16usize {
            let n = i32::from(counts[length - 1]);
            table.offset[length] = index - code;
            if code + n > 1 << length {
                return Err(damaged("una tabla de códigos imposible"));
            }
            for _ in 0..n {
                if length <= 9 {
                    let start = (code as usize) << (9 - length);
                    let entry = (table.values[index as usize], length as u8);
                    table.fast[start..start + (1 << (9 - length))].fill(entry);
                }
                code += 1;
                index += 1;
            }
            if n > 0 {
                table.max_code[length] = code - 1;
            }
            code <<= 1;
        }
        Ok(table)
    }
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    buffer: u32,
    have: u32,
    /// Zeros made up after the end of the data, or before a mark.
    invented: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.have <= 24 {
            let byte = match self.data.get(self.at) {
                Some(0xff) if self.data.get(self.at + 1) == Some(&0) => {
                    self.at += 2;
                    0xff
                }
                Some(0xff) | None => {
                    self.invented += 1;
                    0
                }
                Some(b) => {
                    self.at += 1;
                    *b
                }
            };
            self.buffer |= u32::from(byte) << (24 - self.have);
            self.have += 8;
        }
    }

    fn take(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        if self.have < n {
            self.fill();
        }
        let v = self.buffer >> (32 - n);
        self.buffer <<= n;
        self.have -= n;
        v as i32
    }

    /// A number of `n` bits whose first half is negative.
    fn signed(&mut self, n: u32) -> i32 {
        let v = self.take(n);
        if n > 0 && v < 1 << (n - 1) {
            v - (1 << n) + 1
        } else {
            v
        }
    }

    fn symbol(&mut self, table: &Huffman) -> Result<u8, String> {
        if self.have < 16 {
            self.fill();
        }
        let (value, length) = table.fast[(self.buffer >> 23) as usize];
        if length > 0 {
            self.buffer <<= length;
            self.have -= u32::from(length);
            return Ok(value);
        }
        for length in 10..=16u32 {
            let code = (self.buffer >> (32 - length)) as i32;
            if code <= table.max_code[length as usize] {
                self.buffer <<= length;
                self.have -= length;
                let at = code + table.offset[length as usize];
                return table
                    .values
                    .get(at as usize)
                    .copied()
                    .ok_or_else(|| damaged("un código desconocido"));
            }
        }
        Err(damaged("un código desconocido"))
    }
}

struct Component {
    id: u8,
    h: usize,
    v: usize,
    quant: usize,
    /// Blocks per row and rows, up to complete groups.
    wide: usize,
    tall: usize,
    /// The ones the image really uses.
    used_wide: usize,
    used_tall: usize,
    blocks: Vec<i16>,
    dc: usize,
    ac: usize,
    previous: i32,
}

#[derive(Clone, Copy)]
struct Scan {
    from: usize,
    to: usize,
    high: u32,
    low: u32,
}

/// Everything the marks have said so far.
#[derive(Default)]
struct Tables {
    dc: [Option<Huffman>; 4],
    ac: [Option<Huffman>; 4],
    progressive: bool,
    restart: usize,
}

/// Position of the next mark at or after `at`, and its code.
fn next_mark(data: &[u8], mut at: usize) -> Option<(usize, u8)> {
    while at + 1 < data.len() {
        if data[at] == 0xff && !matches!(data[at + 1], 0 | 0xff) {
            return Some((at, data[at + 1]));
        }
        at += 1;
    }
    None
}

/// Width, height, number of components and EXIF orientation, from the marks alone.
pub fn info(data: &[u8]) -> Result<(usize, usize, usize, u8), String> {
    let mut at = 2;
    let mut orientation = 1;
    while let Some((mark_at, mark)) = next_mark(data, at) {
        if matches!(mark, 0x01 | 0xd0..=0xd9) {
            at = mark_at + 2;
            continue;
        }
        let part = segment(data, mark_at)?;
        match mark {
            0xe1 => orientation = exif_orientation(part).unwrap_or(orientation),
            0xc0..=0xcf if !matches!(mark, 0xc4 | 0xc8 | 0xcc) && part.len() >= 6 => {
                let read = |i: usize| usize::from(part[i]) << 8 | usize::from(part[i + 1]);
                return Ok((read(3), read(1), part[5] as usize, orientation));
            }
            _ => {}
        }
        at = mark_at + 4 + part.len();
    }
    Err(damaged("no dice su tamaño"))
}

fn segment(data: &[u8], mark_at: usize) -> Result<&[u8], String> {
    data.get(mark_at + 2..mark_at + 4)
        .map(|s| usize::from(s[0]) << 8 | usize::from(s[1]))
        .filter(|size| *size >= 2)
        .and_then(|size| data.get(mark_at + 4..mark_at + 2 + size))
        .ok_or_else(|| damaged("termina antes de tiempo"))
}

fn exif_orientation(part: &[u8]) -> Option<u8> {
    let tiff = part.strip_prefix(b"Exif\0\0")?;
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let short = |at: usize| {
        let b: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) })
    };
    let long = |at: usize| {
        let b: [u8; 4] = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) } as usize)
    };
    let folder = long(4)?;
    (0..usize::from(short(folder)?))
        .map(|i| folder + 2 + i * 12)
        .find(|at| short(*at) == Some(0x0112))
        .and_then(|at| short(at + 8))
        .and_then(|v| u8::try_from(v).ok())
        .filter(|v| (1..=8).contains(v))
}

pub fn decode(data: &[u8], limit: usize) -> Result<Picture, String> {
    let (width, height, count, orientation) = info(data)?;
    super::check_size(width, height, limit)?;
    if !matches!(count, 1 | 3 | 4) {
        return Err(damaged("una cantidad de colores desconocida"));
    }
    let mut quant = [[1u16; 64]; 4];
    let mut tables = Tables::default();
    let mut parts: Vec<Component> = Vec::new();
    let mut transform: Option<u8> = None;
    let mut scans = 0;
    let mut at = 2;
    while let Some((mark_at, mark)) = next_mark(data, at) {
        if matches!(mark, 0x01 | 0xd0..=0xd8) {
            at = mark_at + 2;
            continue;
        }
        if mark == 0xd9 {
            break;
        }
        // What follows a cut file is not an error if there already is something to show.
        let part = match segment(data, mark_at) {
            Ok(p) => p,
            Err(e) if scans == 0 => return Err(e),
            Err(_) => break,
        };
        at = mark_at + 4 + part.len();
        match mark {
            0xdb => read_quant(part, &mut quant)?,
            0xc4 => read_huffman(part, &mut tables)?,
            0xdd if part.len() >= 2 => {
                tables.restart = usize::from(part[0]) << 8 | usize::from(part[1]);
            }
            0xee if part.starts_with(b"Adobe") && part.len() >= 12 => transform = Some(part[11]),
            0xc0..=0xc2 if parts.is_empty() => {
                if part.first() != Some(&8) {
                    return Err("Este JPEG usa más de 8 bits por color, que Umbrix no lee".into());
                }
                tables.progressive = mark == 0xc2;
                parts = read_frame(part, width, height)?;
            }
            0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                return Err("Este JPEG usa una compresión poco común que Umbrix no lee. Guárdalo de nuevo como JPEG normal o PNG".into())
            }
            0xda => {
                scans += 1;
                // A hostile file may repeat passes to keep the machine busy.
                if scans > 200 {
                    return Err(damaged("demasiadas pasadas"));
                }
                at = read_scan(data, at, part, &mut parts, &tables)?;
            }
            _ => {}
        }
    }
    if parts.is_empty() || scans == 0 {
        return Err(damaged("no trae la imagen"));
    }
    let planes: Vec<Plane> = parts.iter().map(|c| c.plane(&quant[c.quant])).collect();
    let ycc = match (count, transform) {
        (3, Some(0)) => false,
        // Without the mark of Adobe, the names tell the files that are already RGB.
        (3, None) => !parts.iter().map(|c| c.id).eq(*b"RGB"),
        (4, Some(2)) => true,
        (4, _) => false,
        _ => true,
    };
    Ok(Picture {
        width,
        height,
        pixels: to_rgba(&parts, &planes, width, height, ycc),
        orientation,
    })
}

fn read_quant(mut part: &[u8], quant: &mut [[u16; 64]; 4]) -> Result<(), String> {
    while let Some((head, rest)) = part.split_first() {
        let wide = head >> 4 != 0;
        let size = if wide { 128 } else { 64 };
        let (slot, values) = quant
            .get_mut(usize::from(head & 15))
            .zip(rest.get(..size))
            .ok_or_else(|| damaged("una tabla mal escrita"))?;
        for (i, z) in ZIGZAG.iter().enumerate() {
            slot[*z] = if wide {
                u16::from(values[i * 2]) << 8 | u16::from(values[i * 2 + 1])
            } else {
                u16::from(values[i])
            };
        }
        part = &rest[size..];
    }
    Ok(())
}

fn read_huffman(mut part: &[u8], tables: &mut Tables) -> Result<(), String> {
    let bad = || damaged("una tabla mal escrita");
    while let Some((head, rest)) = part.split_first() {
        let counts = rest.get(..16).ok_or_else(bad)?;
        let total: usize = counts.iter().map(|c| *c as usize).sum();
        let values = rest.get(16..16 + total).ok_or_else(bad)?;
        let kind = if head >> 4 == 0 { &mut tables.dc } else { &mut tables.ac };
        let slot = kind.get_mut(usize::from(head & 15)).ok_or_else(bad)?;
        *slot = Some(Huffman::new(counts, values.to_vec())?);
        part = &rest[16 + total..];
    }
    Ok(())
}

fn read_frame(part: &[u8], width: usize, height: usize) -> Result<Vec<Component>, String> {
    let count = part[5] as usize;
    let list = part.get(6..6 + count * 3).ok_or_else(|| damaged("termina antes de tiempo"))?;
    let sizes: Vec<(usize, usize)> = list
        .as_chunks::<3>().0.iter()
        .map(|c| (usize::from(c[1] >> 4), usize::from(c[1] & 15)))
        .collect();
    if sizes.iter().any(|(h, v)| !(1..=4).contains(h) || !(1..=4).contains(v)) {
        return Err(damaged("una división de colores imposible"));
    }
    let h_max = sizes.iter().map(|s| s.0).max().unwrap_or(1);
    let v_max = sizes.iter().map(|s| s.1).max().unwrap_or(1);
    let groups_wide = width.div_ceil(8 * h_max);
    let groups_tall = height.div_ceil(8 * v_max);
    list.as_chunks::<3>().0.iter()
        .zip(sizes)
        .map(|(c, (h, v))| {
            let (wide, tall) = (groups_wide * h, groups_tall * v);
            if c[2] > 3 {
                return Err(damaged("una tabla que no existe"));
            }
            Ok(Component {
                id: c[0],
                h,
                v,
                quant: c[2] as usize,
                wide,
                tall,
                used_wide: (width * h).div_ceil(8 * h_max),
                used_tall: (height * v).div_ceil(8 * v_max),
                blocks: vec![0; wide * tall * 64],
                dc: 0,
                ac: 0,
                previous: 0,
            })
        })
        .collect()
}

/// Reads one pass over the image and gives where it ends.
fn read_scan(
    data: &[u8],
    start: usize,
    head: &[u8],
    parts: &mut [Component],
    tables: &Tables,
) -> Result<usize, String> {
    let bad = || damaged("una pasada mal escrita");
    let count = *head.first().ok_or_else(bad)? as usize;
    if !(1..=4).contains(&count) {
        return Err(bad());
    }
    let list = head.get(1..1 + count * 2 + 3).ok_or_else(bad)?;
    let mut chosen = Vec::new();
    for c in list[..count * 2].as_chunks::<2>().0.iter() {
        let i = parts.iter().position(|p| p.id == c[0]).ok_or_else(bad)?;
        if chosen.contains(&i) {
            return Err(bad());
        }
        parts[i].dc = usize::from(c[1] >> 4);
        parts[i].ac = usize::from(c[1] & 15);
        parts[i].previous = 0;
        chosen.push(i);
    }
    let tail = &list[count * 2..];
    let scan = if tables.progressive {
        Scan {
            from: tail[0] as usize,
            to: tail[1] as usize,
            high: u32::from(tail[2] >> 4),
            low: u32::from(tail[2] & 15),
        }
    } else {
        Scan {
            from: 0,
            to: 63,
            high: 0,
            low: 0,
        }
    };
    let split = tables.progressive && scan.from > 0 && count > 1;
    if scan.from > scan.to || scan.to > 63 || scan.low > 13 || split {
        return Err(bad());
    }
    let mut bits = Bits {
        data,
        at: start,
        buffer: 0,
        have: 0,
        invented: 0,
    };
    let mut run = 0u32;
    // With a single component, its blocks go one by one; if not, by groups.
    let alone = count == 1;
    let first = &parts[chosen[0]];
    let (wide, tall) = if alone {
        (first.used_wide, first.used_tall)
    } else {
        (first.wide / first.h, first.tall / first.v)
    };
    let mut done = 0usize;
    for y in 0..tall {
        for x in 0..wide {
            if tables.restart > 0 && done > 0 && done.is_multiple_of(tables.restart) {
                bits.have = 0;
                bits.buffer = 0;
                bits.invented = 0;
                run = 0;
                for i in &chosen {
                    parts[*i].previous = 0;
                }
                match next_mark(data, bits.at) {
                    Some((mark_at, 0xd0..=0xd7)) => bits.at = mark_at + 2,
                    // The rest is missing.
                    _ => return Ok(bits.at),
                }
            }
            done += 1;
            for i in &chosen {
                let part = &mut parts[*i];
                let (columns, rows) = if alone { (1, 1) } else { (part.h, part.v) };
                for row in 0..rows {
                    for column in 0..columns {
                        let block = (y * rows + row) * part.wide + x * columns + column;
                        read_block(&mut bits, part, block, tables, scan, &mut run)?;
                    }
                }
            }
            // A cut file: stop instead of making up the rest. Long runs of empty blocks do
            // not read anything, so they are not a sign of it.
            if bits.invented > 64 && run == 0 {
                return Ok(bits.at);
            }
        }
    }
    Ok(bits.at)
}

fn read_block(
    bits: &mut Bits,
    part: &mut Component,
    block: usize,
    tables: &Tables,
    scan: Scan,
    run: &mut u32,
) -> Result<(), String> {
    let missing = || damaged("usa una tabla que no trae");
    let out = &mut part.blocks[block * 64..block * 64 + 64];
    let mut k = scan.from;
    if k == 0 {
        if scan.high == 0 {
            let table = tables.dc.get(part.dc).and_then(Option::as_ref).ok_or_else(missing)?;
            let size = u32::from(bits.symbol(table)?);
            if size > 15 {
                return Err(damaged("un color imposible"));
            }
            part.previous = part.previous.wrapping_add(bits.signed(size));
            out[0] = (part.previous << scan.low) as i16;
        } else if bits.take(1) == 1 {
            out[0] |= 1 << scan.low;
        }
        if tables.progressive {
            return Ok(());
        }
        k = 1;
    }
    let table = tables.ac.get(part.ac).and_then(Option::as_ref).ok_or_else(missing)?;
    if scan.high > 0 {
        return refine(bits, out, table, scan, run);
    }
    if *run > 0 {
        *run -= 1;
        return Ok(());
    }
    while k <= scan.to {
        let symbol = bits.symbol(table)?;
        let (zeros, size) = (usize::from(symbol >> 4), u32::from(symbol & 15));
        if size == 0 {
            if zeros < 15 {
                if tables.progressive {
                    *run = (1 << zeros) - 1 + bits.take(zeros as u32) as u32;
                }
                break;
            }
            k += 16;
            continue;
        }
        k += zeros;
        if k > 63 {
            return Err(damaged("un bloque demasiado largo"));
        }
        out[ZIGZAG[k]] = (bits.signed(size) << scan.low) as i16;
        k += 1;
    }
    Ok(())
}

/// Adds one more bit of precision to the values of a progressive file.
fn refine(
    bits: &mut Bits,
    out: &mut [i16],
    table: &Huffman,
    scan: Scan,
    run: &mut u32,
) -> Result<(), String> {
    let step = 1i16 << scan.low;
    let improve = |bits: &mut Bits, v: &mut i16| {
        if bits.take(1) == 1 && *v & step == 0 {
            *v = v.wrapping_add(if *v >= 0 { step } else { -step });
        }
    };
    let mut k = scan.from;
    if *run == 0 {
        while k <= scan.to {
            let symbol = bits.symbol(table)?;
            let (mut zeros, size) = (i32::from(symbol >> 4), symbol & 15);
            let mut fresh = 0;
            if size > 0 {
                fresh = if bits.take(1) == 1 { step } else { -step };
            } else if zeros < 15 {
                *run = (1 << zeros) + bits.take(zeros as u32) as u32;
                break;
            }
            while k <= scan.to {
                let v = &mut out[ZIGZAG[k]];
                k += 1;
                if *v != 0 {
                    improve(bits, v);
                } else if zeros == 0 {
                    *v = fresh;
                    break;
                } else {
                    zeros -= 1;
                }
            }
        }
    }
    if *run > 0 {
        while k <= scan.to {
            let v = &mut out[ZIGZAG[k]];
            if *v != 0 {
                improve(bits, v);
            }
            k += 1;
        }
        *run -= 1;
    }
    Ok(())
}

/// `cos((2x + 1) u pi / 16)`, scaled, for each `u` and `x`.
fn cosines() -> [[f32; 8]; 8] {
    let mut t = [[0f32; 8]; 8];
    for (u, row) in t.iter_mut().enumerate() {
        for (x, v) in row.iter_mut().enumerate() {
            let scale = if u == 0 { (1.0f64 / 8.0).sqrt() } else { 0.5 };
            let angle = (2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0;
            *v = (scale * angle.cos()) as f32;
        }
    }
    t
}

struct Plane {
    data: Vec<u8>,
    stride: usize,
}

impl Component {
    /// The samples of a component, back from its frequencies.
    fn plane(&self, quant: &[u16; 64]) -> Plane {
        let cos = cosines();
        let stride = self.wide * 8;
        let mut data = vec![0u8; stride * self.tall * 8];
        for (i, block) in self.blocks.as_chunks::<64>().0.iter().enumerate() {
            let start = i / self.wide * 8 * stride + i % self.wide * 8;
            // Turning a decimal into a byte also keeps it between 0 and 255.
            if block[1..].iter().all(|v| *v == 0) {
                let v = (f32::from(block[0]) * f32::from(quant[0]) / 8.0 + 128.5) as u8;
                for y in 0..8 {
                    data[start + y * stride..][..8].fill(v);
                }
                continue;
            }
            let mut middle = [[0f32; 8]; 8];
            for ((row, scale), out) in block.as_chunks::<8>().0.iter().zip(quant.as_chunks::<8>().0.iter()).zip(&mut middle) {
                for ((c, q), wave) in row.iter().zip(scale).zip(&cos) {
                    if *c != 0 {
                        let c = f32::from(*c) * f32::from(*q);
                        out.iter_mut().zip(wave).for_each(|(o, w)| *o += c * w);
                    }
                }
            }
            for y in 0..8 {
                let mut line = [128.5f32; 8];
                for (row, wave) in middle.iter().zip(&cos) {
                    line.iter_mut().zip(row).for_each(|(l, m)| *l += m * wave[y]);
                }
                let out = &mut data[start + y * stride..][..8];
                out.iter_mut().zip(line).for_each(|(o, v)| *o = v as u8);
            }
        }
        Plane { data, stride }
    }
}

/// Two samples and how much of the second one, for a place of the full image.
fn between(i: usize, part: usize, full: usize, last: usize) -> (usize, usize, f32) {
    if part == full {
        return (i.min(last), i.min(last), 0.0);
    }
    let at = ((i as f32 + 0.5) * part as f32 / full as f32 - 0.5).max(0.0);
    let low = (at as usize).min(last);
    (low, (low + 1).min(last), at - low as f32)
}

/// One line of a component at full size, blending neighbours if it has fewer samples.
fn full_line(top: &[u8], bottom: &[u8], fy: f32, columns: &[(usize, usize, f32)], out: &mut [f32]) {
    for ((x0, x1, fx), o) in columns.iter().zip(out) {
        let mix = |line: &[u8]| f32::from(line[*x0]) * (1.0 - fx) + f32::from(line[*x1]) * fx;
        *o = if fy == 0.0 { mix(top) } else { mix(top) * (1.0 - fy) + mix(bottom) * fy };
    }
}

fn to_rgba(parts: &[Component], planes: &[Plane], width: usize, height: usize, ycc: bool) -> Vec<u8> {
    let h_max = parts.iter().map(|c| c.h).max().unwrap_or(1);
    let v_max = parts.iter().map(|c| c.v).max().unwrap_or(1);
    let columns: Vec<Vec<(usize, usize, f32)>> = parts
        .iter()
        .map(|c| {
            let last = (width * c.h).div_ceil(h_max) - 1;
            (0..width).map(|x| between(x, c.h, h_max, last)).collect()
        })
        .collect();
    let mut out = vec![255u8; width * height * 4];
    let mut lines = vec![vec![0f32; width]; parts.len()];
    for (y, row) in out.chunks_exact_mut(width * 4).enumerate() {
        for (i, line) in lines.iter_mut().enumerate() {
            let (c, plane) = (&parts[i], &planes[i]);
            let last = (height * c.v).div_ceil(v_max) - 1;
            let (y0, y1, fy) = between(y, c.v, v_max, last);
            let at = |y: usize| &plane.data[y * plane.stride..];
            full_line(at(y0), at(y1), fy, &columns[i], line);
        }
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let a = lines[0][x];
            if parts.len() == 1 {
                pixel[..3].fill((a + 0.5) as u8);
                continue;
            }
            let (b, c) = (lines[1][x], lines[2][x]);
            let mut rgb = if ycc {
                [
                    a + 1.402 * (c - 128.0),
                    a - 0.344_136 * (b - 128.0) - 0.714_136 * (c - 128.0),
                    a + 1.772 * (b - 128.0),
                ]
            } else {
                [a, b, c]
            };
            if let Some(black) = lines.get(3) {
                // Files with four inks are written upside down: 255 is no ink.
                for v in &mut rgb {
                    *v = v.clamp(0.0, 255.0) * black[x] / 255.0;
                }
            }
            for (p, v) in pixel.iter_mut().zip(rgb) {
                *p = (v + 0.5) as u8;
            }
        }
    }
    out
}

// ---------- Writing ----------

/// Tables of the annex K of the standard, in natural order.
const LUMA: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const CHROMA: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// How often each symbol is used, and the code made from it.
struct Codes {
    freq: [u64; 257],
    codes: [(u16, u8); 256],
}

impl Codes {
    fn new() -> Self {
        Self {
            freq: [0; 257],
            codes: [(0, 0); 256],
        }
    }

    /// Makes the best codes of up to 16 bits. Gives the counts and the symbols, as the file
    /// writes them.
    fn build(&mut self) -> ([u8; 16], Vec<u8>) {
        // One value is kept unused: no code may be all ones.
        self.freq[256] = 1;
        let mut lengths = [0usize; 257];
        let mut others: [Option<usize>; 257] = [None; 257];
        let mut freq = self.freq;
        let least = |freq: &[u64; 257], skip: Option<usize>| {
            (0..257)
                .filter(|i| freq[*i] > 0 && Some(*i) != skip)
                .min_by_key(|i| (freq[*i], std::cmp::Reverse(*i)))
        };
        while let Some(a) = least(&freq, None) {
            let Some(b) = least(&freq, Some(a)) else { break };
            freq[a] += freq[b];
            freq[b] = 0;
            let mut last = a;
            lengths[last] += 1;
            while let Some(next) = others[last] {
                last = next;
                lengths[last] += 1;
            }
            others[last] = Some(b);
            let mut next = Some(b);
            while let Some(i) = next {
                lengths[i] += 1;
                next = others[i];
            }
        }
        let mut counts = [0usize; 258];
        for l in lengths.iter().filter(|l| **l > 0) {
            counts[*l] += 1;
        }
        // Codes longer than 16 are moved up in pairs, as the standard explains.
        for l in (17..258).rev() {
            while counts[l] > 0 {
                let j = (1..l - 1).rev().find(|j| counts[*j] > 0).unwrap_or(1);
                counts[l] -= 2;
                counts[l - 1] += 1;
                counts[j + 1] += 2;
                counts[j] -= 1;
            }
        }
        let longest = (1..=16).rev().find(|l| counts[*l] > 0).unwrap_or(1);
        counts[longest] -= 1;
        let mut symbols: Vec<usize> = (0..256).filter(|i| lengths[*i] > 0).collect();
        symbols.sort_by_key(|i| (lengths[*i], *i));
        let (mut code, mut at) = (0u32, 0);
        for (l, count) in counts.iter().enumerate().take(17).skip(1) {
            for _ in 0..*count {
                self.codes[symbols[at]] = (code as u16, l as u8);
                code += 1;
                at += 1;
            }
            code <<= 1;
        }
        let mut out = [0u8; 16];
        for (o, c) in out.iter_mut().zip(&counts[1..17]) {
            *o = *c as u8;
        }
        (out, symbols.into_iter().map(|s| s as u8).collect())
    }
}

struct Out {
    data: Vec<u8>,
    buffer: u32,
    have: u32,
}

impl Out {
    fn put(&mut self, value: u32, n: u32) {
        self.buffer = self.buffer << n | value;
        self.have += n;
        while self.have >= 8 {
            self.have -= 8;
            let byte = (self.buffer >> self.have) as u8;
            self.data.push(byte);
            if byte == 0xff {
                self.data.push(0);
            }
        }
        self.buffer &= (1 << self.have) - 1;
    }

    fn mark(&mut self, code: u8, body: &[u8]) {
        self.data.extend_from_slice(&[0xff, code]);
        self.data.extend_from_slice(&(body.len() as u16 + 2).to_be_bytes());
        self.data.extend_from_slice(body);
    }
}

/// Calls `emit(is_dc, symbol, extra value, extra bits)` for everything a block writes.
fn symbols_of(block: &[i16; 64], previous: &mut i32, emit: &mut dyn FnMut(bool, u8, u32, u32)) {
    let bits_of = |v: i32| 32 - v.unsigned_abs().leading_zeros();
    let extra = |v: i32, n: u32| (if v < 0 { v - 1 } else { v }) as u32 & ((1u32 << n) - 1);
    let change = i32::from(block[0]) - *previous;
    *previous = i32::from(block[0]);
    let n = bits_of(change);
    emit(true, n as u8, extra(change, n), n);
    let mut zeros = 0u8;
    for v in &block[1..] {
        if *v == 0 {
            zeros += 1;
            continue;
        }
        while zeros > 15 {
            emit(false, 0xf0, 0, 0);
            zeros -= 16;
        }
        let v = i32::from(*v);
        let n = bits_of(v);
        emit(false, zeros << 4 | n as u8, extra(v, n), n);
        zeros = 0;
    }
    if zeros > 0 {
        emit(false, 0, 0, 0);
    }
}

/// Writes a picture that has no transparency. `quality` goes from 1 to 100.
pub fn encode(pixels: &[u8], width: usize, height: usize, quality: usize) -> Result<Vec<u8>, String> {
    if width > 65535 || height > 65535 {
        return Err("Un JPEG mide hasta 65535 puntos por lado".into());
    }
    let quality = quality.clamp(1, 100);
    let scale = if quality < 50 { 5000 / quality } else { 200 - quality * 2 };
    let table = |base: &[u16; 64]| base.map(|v| ((usize::from(v) * scale + 50) / 100).clamp(1, 255) as f32);
    let quant = [table(&LUMA), table(&CHROMA)];
    let grey = pixels.as_chunks::<4>().0.iter().all(|p| p[0] == p[1] && p[1] == p[2]);
    // High quality keeps all the colour; the usual one, a quarter, which nobody notices.
    let step = if quality >= 90 || grey { 1 } else { 2 };
    let count = if grey { 1 } else { 3 };
    let sample = |x: usize, y: usize, which: usize| -> f32 {
        let at = (y.min(height - 1) * width + x.min(width - 1)) * 4;
        let [r, g, b] = [pixels[at], pixels[at + 1], pixels[at + 2]].map(f32::from);
        match which {
            0 => 0.299 * r + 0.587 * g + 0.114 * b,
            1 => -0.168_736 * r - 0.331_264 * g + 0.5 * b + 128.0,
            _ => 0.5 * r - 0.418_688 * g - 0.081_312 * b + 128.0,
        }
    };
    let cos = cosines();
    let side = 8 * step;
    // Every block in the order of the file, with its component.
    let mut blocks: Vec<(usize, [i16; 64])> = Vec::new();
    for top in (0..height).step_by(side) {
        for left in (0..width).step_by(side) {
            for which in 0..count {
                let (parts, jump) = if which == 0 { (step, 1) } else { (1, step) };
                for part in 0..parts * parts {
                    let (x0, y0) = (left + part % parts * 8, top + part / parts * 8);
                    let mut block = [[0f32; 8]; 8];
                    for (y, row) in block.iter_mut().enumerate() {
                        for (x, v) in row.iter_mut().enumerate() {
                            let mut sum = 0.0;
                            for i in 0..jump * jump {
                                let (dx, dy) = (i % jump, i / jump);
                                sum += sample(x0 + x * jump + dx, y0 + y * jump + dy, which);
                            }
                            *v = sum / (jump * jump) as f32 - 128.0;
                        }
                    }
                    blocks.push((which, forward(&block, &cos, &quant[which.min(1)])));
                }
            }
        }
    }
    // First pass: which symbols are used. Second pass: write them.
    let mut tables = [Codes::new(), Codes::new(), Codes::new(), Codes::new()];
    let slot = |which: usize, dc: bool| which.min(1) * 2 + usize::from(!dc);
    let mut previous = [0i32; 3];
    for (which, block) in &blocks {
        symbols_of(block, &mut previous[*which], &mut |dc, s, _, _| {
            tables[slot(*which, dc)].freq[s as usize] += 1;
        });
    }

    let mut out = Out {
        data: vec![0xff, 0xd8],
        buffer: 0,
        have: 0,
    };
    out.mark(0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    let used = count.min(2);
    for (i, q) in quant[..used].iter().enumerate() {
        let mut body = vec![i as u8];
        body.extend(ZIGZAG.iter().map(|z| q[*z] as u8));
        out.mark(0xdb, &body);
    }
    let mut frame = vec![8];
    frame.extend_from_slice(&(height as u16).to_be_bytes());
    frame.extend_from_slice(&(width as u16).to_be_bytes());
    frame.push(count as u8);
    for which in 0..count {
        let size = if which == 0 { (step << 4 | step) as u8 } else { 0x11 };
        frame.extend_from_slice(&[which as u8 + 1, size, which.min(1) as u8]);
    }
    out.mark(0xc0, &frame);
    for (i, t) in tables[..used * 2].iter_mut().enumerate() {
        let (counts, symbols) = t.build();
        let mut body = vec![(((i % 2) << 4) | (i / 2)) as u8];
        body.extend_from_slice(&counts);
        body.extend(symbols);
        out.mark(0xc4, &body);
    }
    let mut scan = vec![count as u8];
    for which in 0..count {
        scan.extend_from_slice(&[which as u8 + 1, which.min(1) as u8 * 0x11]);
    }
    scan.extend_from_slice(&[0, 63, 0]);
    out.mark(0xda, &scan);
    previous = [0; 3];
    for (which, block) in &blocks {
        symbols_of(block, &mut previous[*which], &mut |dc, s, extra, n| {
            let (code, length) = tables[slot(*which, dc)].codes[s as usize];
            out.put(u32::from(code), u32::from(length));
            out.put(extra, n);
        });
    }
    if out.have > 0 {
        let n = 8 - out.have;
        out.put((1 << n) - 1, n);
    }
    out.data.extend_from_slice(&[0xff, 0xd9]);
    Ok(out.data)
}

/// Frequencies of a block, rounded by the quality and in zigzag order.
fn forward(block: &[[f32; 8]; 8], cos: &[[f32; 8]; 8], quant: &[f32; 64]) -> [i16; 64] {
    let mut middle = [[0f32; 8]; 8];
    for (row, out) in block.iter().zip(&mut middle) {
        for (o, wave) in out.iter_mut().zip(cos) {
            *o = row.iter().zip(wave).map(|(a, b)| a * b).sum();
        }
    }
    let mut result = [0i16; 64];
    for (r, z) in result.iter_mut().zip(ZIGZAG) {
        let sum: f32 = middle.iter().zip(&cos[z / 8]).map(|(row, w)| row[z % 8] * w).sum();
        // An 8-bit image never needs more than ten bits.
        *r = (sum / quant[z]).round().clamp(-1023.0, 1023.0) as i16;
    }
    result
}
