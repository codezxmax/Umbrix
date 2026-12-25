//! BMP: reads the ones without compression, from 1 to 32 bits, and writes them of 24 or 32.

use super::{damaged, Picture};

struct Header {
    width: usize,
    height: usize,
    /// The first row is the top one.
    from_top: bool,
    bits: usize,
    start: usize,
    /// Bits of red, green, blue and alpha.
    masks: [u32; 4],
    colours: usize,
    colour_size: usize,
}

fn header(data: &[u8]) -> Result<Header, String> {
    let short = || damaged("termina antes de tiempo");
    let long = |at: usize| -> Result<u32, String> {
        data.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")))
            .ok_or_else(short)
    };
    let word = |at: usize| -> Result<usize, String> {
        data.get(at..at + 2)
            .map(|b| usize::from(b[0]) | usize::from(b[1]) << 8)
            .ok_or_else(short)
    };
    let size = long(14)? as usize;
    let (width, height, bits, packing, used) = if size == 12 {
        (word(18)? as i32, word(20)? as i32, word(24)?, 0, 0)
    } else if (40..=1024).contains(&size) {
        (long(18)? as i32, long(22)? as i32, word(28)?, long(30)?, long(46)? as usize)
    } else {
        return Err(damaged("una clase de BMP que no existe"));
    };
    if !matches!(packing, 0 | 3 | 6) {
        return Err("Este BMP está comprimido, y Umbrix no lo lee: guárdalo como PNG".into());
    }
    if width <= 0 || height == 0 || height == i32::MIN {
        return Err(damaged("un tamaño imposible"));
    }
    if !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32) {
        return Err(damaged("una cantidad de colores imposible"));
    }
    let masks = match (bits, packing) {
        (16 | 32, 3 | 6) => [
            long(54)?,
            long(58)?,
            long(62)?,
            if size >= 56 || packing == 6 { long(66)? } else { 0 },
        ],
        (16, _) => [0x7c00, 0x03e0, 0x001f, 0],
        _ => [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0],
    };
    let colours = match bits {
        1 | 4 | 8 if used == 0 => 1 << bits,
        1 | 4 | 8 => used.min(1 << bits),
        _ => 0,
    };
    Ok(Header {
        width: width as usize,
        height: height.unsigned_abs() as usize,
        from_top: height < 0,
        bits,
        start: long(10)? as usize,
        masks,
        colours,
        colour_size: size,
    })
}

pub fn info(data: &[u8]) -> Result<(usize, usize, usize), String> {
    let h = header(data)?;
    Ok((h.width, h.height, if h.masks[3] != 0 { 4 } else { 3 }))
}

pub fn decode(data: &[u8], limit: usize) -> Result<Picture, String> {
    let h = header(data)?;
    super::check_size(h.width, h.height, limit)?;
    let entry = if h.colour_size == 12 { 3 } else { 4 };
    let palette: Vec<[u8; 4]> = data
        .get(14 + h.colour_size..)
        .unwrap_or(&[])
        .chunks_exact(entry)
        .take(h.colours)
        .map(|c| [c[2], c[1], c[0], 255])
        .collect();
    let line = (h.width * h.bits).div_ceil(32) * 4;
    let body = data
        .get(h.start..)
        .filter(|b| b.len() >= line * h.height)
        .ok_or_else(|| damaged("le faltan datos"))?;
    let part = |v: u32, mask: u32| -> u8 {
        if mask == 0 {
            return 255;
        }
        let max = mask >> mask.trailing_zeros();
        (u64::from((v & mask) >> mask.trailing_zeros()) * 255 / u64::from(max)) as u8
    };
    let mut pixels = Vec::with_capacity(h.width * h.height * 4);
    for y in 0..h.height {
        let at = if h.from_top { y } else { h.height - 1 - y } * line;
        let row = &body[at..at + line];
        for x in 0..h.width {
            pixels.extend_from_slice(&match h.bits {
                24 => [row[x * 3 + 2], row[x * 3 + 1], row[x * 3], 255],
                16 | 32 => {
                    let size = h.bits / 8;
                    let v = row[x * size..][..size].iter().rev().fold(0, |v, b| v << 8 | u32::from(*b));
                    [
                        part(v, h.masks[0]),
                        part(v, h.masks[1]),
                        part(v, h.masks[2]),
                        part(v, h.masks[3]),
                    ]
                }
                bits => {
                    let per_byte = 8 / bits;
                    let shift = 8 - bits - x % per_byte * bits;
                    let v = usize::from(row[x / per_byte] >> shift) & ((1 << bits) - 1);
                    *palette.get(v).ok_or_else(|| damaged("un color que no está en su paleta"))?
                }
            });
        }
    }
    Ok(Picture {
        width: h.width,
        height: h.height,
        pixels,
        orientation: 1,
    })
}

pub fn encode(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    let clear = pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
    let (size, head) = if clear { (4, 108u32) } else { (3, 40) };
    let line = (width * size).div_ceil(4) * 4;
    let start = 14 + head;
    let total = start + (line * height) as u32;
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(b"BM");
    for v in [total, 0, start, head, width as u32, height as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&[1, 0, size as u8 * 8, 0]);
    let packing = if clear { 3u32 } else { 0 };
    for v in [packing, (line * height) as u32, 2835, 2835, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    if clear {
        for mask in [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff, 0xff00_0000] {
            out.extend_from_slice(&mask.to_le_bytes());
        }
        out.extend_from_slice(b"BGRs");
        out.resize(start as usize, 0);
    }
    for row in pixels.chunks_exact(width * 4).rev() {
        let from = out.len();
        for p in row.as_chunks::<4>().0.iter() {
            out.extend_from_slice(&[p[2], p[1], p[0], p[3]][..size]);
        }
        out.resize(from + line, 0);
    }
    out
}
