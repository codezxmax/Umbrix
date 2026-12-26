//! DEFLATE (RFC 1951) with its zlib (RFC 1950) and gzip (RFC 1952) wrappers, and the two
//! checksums they use.
//!
//! Reading never trusts the data: every length is checked and the size of the result has a
//! limit, because a few bytes may claim to expand to gigabytes.

use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrapper {
    Raw,
    Zlib,
    Gzip,
}

pub fn crc32(data: &[u8], previous: u32) -> u32 {
    static TABLES: OnceLock<Vec<[u32; 256]>> = OnceLock::new();
    let t = TABLES.get_or_init(|| {
        let mut tables = vec![[0u32; 256]; 8];
        for (i, entry) in (0u32..).zip(tables[0].iter_mut()) {
            *entry = i;
            for _ in 0..8 {
                *entry = if *entry & 1 == 1 { 0xedb8_8320 ^ (*entry >> 1) } else { *entry >> 1 };
            }
        }
        for i in 0..256 {
            for k in 1..8 {
                let c = tables[k - 1][i];
                tables[k][i] = tables[0][(c & 0xff) as usize] ^ (c >> 8);
            }
        }
        tables
    });
    let mut crc = !previous;
    let (chunks, rest) = data.as_chunks::<8>();
    for c in chunks {
        let low = crc ^ u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        crc = t[7][(low & 0xff) as usize]
            ^ t[6][(low >> 8 & 0xff) as usize]
            ^ t[5][(low >> 16 & 0xff) as usize]
            ^ t[4][(low >> 24) as usize]
            ^ t[3][c[4] as usize]
            ^ t[2][c[5] as usize]
            ^ t[1][c[6] as usize]
            ^ t[0][c[7] as usize];
    }
    for b in rest {
        crc = t[0][((crc ^ u32::from(*b)) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

pub fn adler32(data: &[u8], previous: u32) -> u32 {
    let (mut a, mut b) = (previous & 0xffff, previous >> 16);
    // The largest run whose sums still fit in 32 bits.
    for chunk in data.chunks(5552) {
        for x in chunk {
            a += u32::from(*x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
/// Order in which the lengths of the code of lengths are written.
const CODE_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

// ---------- Reading ----------

const FAST_BITS: u32 = 10;

/// Huffman code ready to read: a table for the short codes, and the canonical counts for the
/// long ones.
struct Decoder {
    /// Symbol in the high bits and length in the low four; 0 for the long codes.
    fast: Vec<u16>,
    count: [u16; 16],
    symbols: Vec<u16>,
}

impl Decoder {
    fn new(lengths: &[u8]) -> Result<Self, String> {
        let mut count = [0u16; 16];
        for l in lengths {
            count[*l as usize] += 1;
        }
        count[0] = 0;
        let mut left = 1i32;
        for n in &count[1..] {
            left = (left << 1) - i32::from(*n);
            if left < 0 {
                return Err(damaged("un código repetido"));
            }
        }
        let used: u16 = count.iter().sum();
        // Only a code with a single symbol may leave unused values.
        if left > 0 && used > 1 {
            return Err(damaged("un código incompleto"));
        }
        let mut start = [0u16; 16];
        for i in 1..16 {
            start[i] = start[i - 1] + count[i - 1];
        }
        let mut symbols = vec![0u16; used as usize];
        let mut next = [0u32; 16];
        let mut code = 0u32;
        for i in 1..16 {
            code = (code + u32::from(count[i - 1])) << 1;
            next[i] = code;
        }
        let mut fast = vec![0u16; 1 << FAST_BITS];
        for (symbol, length) in lengths.iter().enumerate() {
            let l = *length as usize;
            if l == 0 {
                continue;
            }
            symbols[start[l] as usize] = symbol as u16;
            start[l] += 1;
            let code = next[l];
            next[l] += 1;
            if l as u32 <= FAST_BITS {
                let mut at = (code.reverse_bits() >> (32 - l)) as usize;
                while at < fast.len() {
                    fast[at] = (symbol as u16) << 4 | l as u16;
                    at += 1 << l;
                }
            }
        }
        Ok(Self { fast, count, symbols })
    }
}

fn damaged(what: &str) -> String {
    format!("Los datos comprimidos están dañados: {}", what)
}

struct BitReader<'a> {
    data: &'a [u8],
    at: usize,
    bits: u64,
    have: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            at: 0,
            bits: 0,
            have: 0,
        }
    }

    #[inline]
    fn fill(&mut self) {
        if let Some(next) = self.data.get(self.at..self.at + 8) {
            let word = u64::from_le_bytes(next.try_into().expect("eight bytes"));
            self.bits |= word << self.have;
            let taken = (63 - self.have) >> 3;
            self.at += taken as usize;
            self.have += taken * 8;
            return;
        }
        while self.have <= 56 {
            let Some(b) = self.data.get(self.at) else { break };
            self.bits |= u64::from(*b) << self.have;
            self.at += 1;
            self.have += 8;
        }
    }

    #[inline]
    fn take(&mut self, n: u32) -> Result<u32, String> {
        if self.have < n {
            self.fill();
            if self.have < n {
                return Err(damaged("terminan antes de tiempo"));
            }
        }
        let v = (self.bits & ((1u64 << n) - 1)) as u32;
        self.bits >>= n;
        self.have -= n;
        Ok(v)
    }

    #[inline]
    fn symbol(&mut self, code: &Decoder) -> Result<u16, String> {
        if self.have < 15 {
            self.fill();
        }
        let hit = code.fast[(self.bits & ((1 << FAST_BITS) - 1)) as usize];
        if hit != 0 {
            let l = u32::from(hit & 15);
            if l <= self.have {
                self.bits >>= l;
                self.have -= l;
                return Ok(hit >> 4);
            }
            return Err(damaged("terminan antes de tiempo"));
        }
        // Canonical decoding, one bit at a time.
        let (mut value, mut first, mut index) = (0i32, 0i32, 0i32);
        for l in 1..16u32 {
            if l > self.have {
                return Err(damaged("terminan antes de tiempo"));
            }
            value |= (self.bits >> (l - 1) & 1) as i32;
            let count = i32::from(code.count[l as usize]);
            if value - count < first {
                self.bits >>= l;
                self.have -= l;
                return Ok(code.symbols[(index + value - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            value <<= 1;
        }
        Err(damaged("un código desconocido"))
    }

    /// Leaves the rest of the current byte and gives the position of the next one.
    fn align(&mut self) -> usize {
        self.at -= (self.have / 8) as usize;
        self.bits = 0;
        self.have = 0;
        self.at
    }
}

fn fixed_codes() -> &'static (Decoder, Decoder) {
    static CODES: OnceLock<(Decoder, Decoder)> = OnceLock::new();
    CODES.get_or_init(|| {
        let mut lengths = [8u8; 288];
        lengths[144..256].fill(9);
        lengths[256..280].fill(7);
        (
            Decoder::new(&lengths).expect("fixed code"),
            Decoder::new(&[5; 32]).expect("fixed code"),
        )
    })
}

/// Reads raw DEFLATE data. Gives how many bytes of `data` it used.
fn inflate(data: &[u8], limit: usize, out: &mut Vec<u8>) -> Result<usize, String> {
    let start = out.len();
    let mut r = BitReader::new(data);
    let too_big = || {
        format!(
            "Al descomprimir pasa de {} bytes, el máximo permitido. Si confías en los datos, pide un máximo mayor",
            limit
        )
    };
    loop {
        let last = r.take(1)? == 1;
        match r.take(2)? {
            0 => {
                let at = r.align();
                let head = data.get(at..at + 4).ok_or_else(|| damaged("terminan antes de tiempo"))?;
                let size = u16::from_le_bytes([head[0], head[1]]);
                if size != !u16::from_le_bytes([head[2], head[3]]) {
                    return Err(damaged("un bloque sin comprimir con largo equivocado"));
                }
                let from = at + 4;
                let block = data
                    .get(from..from + size as usize)
                    .ok_or_else(|| damaged("terminan antes de tiempo"))?;
                if out.len() - start + block.len() > limit {
                    return Err(too_big());
                }
                out.extend_from_slice(block);
                r.at = from + size as usize;
            }
            kind @ (1 | 2) => {
                let own;
                let (letters, distances) = if kind == 1 {
                    let (a, b) = fixed_codes();
                    (a, b)
                } else {
                    own = read_codes(&mut r)?;
                    (&own.0, &own.1)
                };
                loop {
                    let symbol = r.symbol(letters)?;
                    if symbol < 256 {
                        if out.len() - start >= limit {
                            return Err(too_big());
                        }
                        out.push(symbol as u8);
                        continue;
                    }
                    if symbol == 256 {
                        break;
                    }
                    let i = symbol as usize - 257;
                    if i >= LENGTH_BASE.len() {
                        return Err(damaged("un largo desconocido"));
                    }
                    let length =
                        LENGTH_BASE[i] as usize + r.take(u32::from(LENGTH_EXTRA[i]))? as usize;
                    let d = r.symbol(distances)? as usize;
                    if d >= DISTANCE_BASE.len() {
                        return Err(damaged("una distancia desconocida"));
                    }
                    let distance =
                        DISTANCE_BASE[d] as usize + r.take(u32::from(DISTANCE_EXTRA[d]))? as usize;
                    if distance > out.len() - start {
                        return Err(damaged("una distancia mayor que lo leído"));
                    }
                    if out.len() - start + length > limit {
                        return Err(too_big());
                    }
                    let from = out.len() - distance;
                    if distance >= length {
                        out.extend_from_within(from..from + length);
                    } else {
                        for k in 0..length {
                            let b = out[from + k];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err(damaged("un tipo de bloque desconocido")),
        }
        if last {
            return Ok(r.align());
        }
    }
}

fn read_codes(r: &mut BitReader) -> Result<(Decoder, Decoder), String> {
    let letters = r.take(5)? as usize + 257;
    let distances = r.take(5)? as usize + 1;
    let codes = r.take(4)? as usize + 4;
    if letters > 286 || distances > 30 {
        return Err(damaged("demasiados códigos"));
    }
    let mut lengths = [0u8; 19];
    for at in &CODE_ORDER[..codes] {
        lengths[*at] = r.take(3)? as u8;
    }
    let code = Decoder::new(&lengths)?;
    let mut all = Vec::with_capacity(letters + distances);
    while all.len() < letters + distances {
        let (value, times) = match r.symbol(&code)? {
            16 => {
                let Some(before) = all.last().copied() else {
                    return Err(damaged("repite un largo que no existe"));
                };
                (before, 3 + r.take(2)?)
            }
            17 => (0, 3 + r.take(3)?),
            18 => (0, 11 + r.take(7)?),
            l => (l as u8, 1),
        };
        all.extend(std::iter::repeat_n(value, times as usize));
    }
    if all.len() > letters + distances || all[256] == 0 {
        return Err(damaged("códigos mal escritos"));
    }
    Ok((
        Decoder::new(&all[..letters])?,
        Decoder::new(&all[letters..])?,
    ))
}

/// Guesses the wrapper from the first bytes.
pub fn detect(data: &[u8]) -> Wrapper {
    match data {
        [0x1f, 0x8b, ..] => Wrapper::Gzip,
        [a, b, ..] if a & 15 == 8 && a >> 4 <= 7 && (u32::from(*a) * 256 + u32::from(*b)) % 31 == 0 => {
            Wrapper::Zlib
        }
        _ => Wrapper::Raw,
    }
}

pub fn decompress(data: &[u8], wrapper: Wrapper, limit: usize) -> Result<Vec<u8>, String> {
    // A small guess: the real size is only known at the end, and what the data says about
    // itself may be a lie.
    let mut out = Vec::with_capacity(data.len().saturating_mul(3).min(limit).min(1 << 24));
    match wrapper {
        Wrapper::Raw => {
            inflate(data, limit, &mut out)?;
        }
        Wrapper::Zlib => {
            if data.len() < 6 || detect(data) != Wrapper::Zlib {
                return Err(damaged("no tienen el comienzo de zlib"));
            }
            if data[1] & 32 != 0 {
                return Err("Estos datos usan un diccionario propio, que Umbrix no admite".into());
            }
            let used = 2 + inflate(&data[2..], limit, &mut out)?;
            let sum = data.get(used..used + 4).ok_or_else(|| damaged("falta la suma de control"))?;
            if u32::from_be_bytes(sum.try_into().expect("four bytes")) != adler32(&out, 1) {
                return Err(damaged("la suma de control no coincide"));
            }
        }
        Wrapper::Gzip => {
            let mut rest = data;
            // A gzip file may be several, one after another.
            loop {
                let start = out.len();
                let head = gzip_header(rest)?;
                let used = head + inflate(&rest[head..], limit - start, &mut out)?;
                let tail = rest.get(used..used + 8).ok_or_else(|| damaged("falta la suma de control"))?;
                let crc = u32::from_le_bytes(tail[..4].try_into().expect("four bytes"));
                let size = u32::from_le_bytes(tail[4..].try_into().expect("four bytes"));
                if crc != crc32(&out[start..], 0) || size != (out.len() - start) as u32 {
                    return Err(damaged("la suma de control no coincide"));
                }
                rest = &rest[used + 8..];
                // Some programs fill the end of the file with zeros.
                if rest.iter().all(|b| *b == 0) {
                    break;
                }
            }
        }
    }
    Ok(out)
}

fn gzip_header(data: &[u8]) -> Result<usize, String> {
    let short = || damaged("terminan antes de tiempo");
    if data.len() < 18 || data[..2] != [0x1f, 0x8b] {
        return Err(damaged("no tienen el comienzo de gzip"));
    }
    if data[2] != 8 {
        return Err("Este gzip usa una compresión desconocida".into());
    }
    let flags = data[3];
    let mut at = 10;
    if flags & 4 != 0 {
        let size = data.get(at..at + 2).ok_or_else(short)?;
        at += 2 + u16::from_le_bytes([size[0], size[1]]) as usize;
    }
    // The original name and a comment, each ended by a zero.
    for flag in [8, 16] {
        if flags & flag != 0 {
            let text = data.get(at..).ok_or_else(short)?;
            at += text.iter().position(|b| *b == 0).ok_or_else(short)? + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    if at > data.len() {
        return Err(short());
    }
    Ok(at)
}

// ---------- Writing ----------

struct BitWriter {
    out: Vec<u8>,
    bits: u64,
    have: u32,
}

impl BitWriter {
    #[inline]
    fn put(&mut self, value: u32, n: u32) {
        self.bits |= u64::from(value) << self.have;
        self.have += n;
        while self.have >= 8 {
            self.out.push(self.bits as u8);
            self.bits >>= 8;
            self.have -= 8;
        }
    }

    fn align(&mut self) {
        if self.have > 0 {
            self.out.push(self.bits as u8);
            self.bits = 0;
            self.have = 0;
        }
    }
}

/// Lengths of a Huffman code for these frequencies, none longer than `limit`.
fn code_lengths(freq: &[u32], limit: usize) -> Vec<u8> {
    let mut lengths = vec![0u8; freq.len()];
    let mut used: Vec<(u32, usize)> = freq
        .iter()
        .enumerate()
        .filter(|(_, f)| **f > 0)
        .map(|(i, f)| (*f, i))
        .collect();
    used.sort_unstable();
    match used.as_slice() {
        [] => return lengths,
        [(_, only)] => {
            lengths[*only] = 1;
            return lengths;
        }
        _ => {}
    }
    // Two queues: the leaves, already in order, and the nodes, which are made in order.
    let n = used.len();
    let mut weight: Vec<u64> = used.iter().map(|(f, _)| u64::from(*f)).collect();
    let mut parent = vec![0usize; 2 * n - 1];
    let (mut leaf, mut node) = (0, n);
    while weight.len() < 2 * n - 1 {
        let mut smallest = || {
            if leaf < n && (node >= weight.len() || weight[leaf] <= weight[node]) {
                leaf += 1;
                leaf - 1
            } else {
                node += 1;
                node - 1
            }
        };
        let (a, b) = (smallest(), smallest());
        let made = weight.len();
        weight.push(weight[a] + weight[b]);
        parent[a] = made;
        parent[b] = made;
    }
    let mut depth = vec![0usize; 2 * n - 1];
    for i in (0..2 * n - 2).rev() {
        depth[i] = depth[parent[i]] + 1;
    }
    let mut count = vec![0u32; limit + 1];
    for d in &depth[..n] {
        count[(*d).min(limit)] += 1;
    }
    // Shortening the deepest ones breaks the code; make room by lengthening others.
    let full = 1u64 << limit;
    let mut total: u64 = (1..=limit).map(|l| u64::from(count[l]) << (limit - l)).sum();
    while total > full {
        let l = (1..limit).rev().find(|l| count[*l] > 0).expect("there is room");
        count[l] -= 1;
        count[l + 1] += 2;
        count[limit] -= 1;
        total -= 1;
    }
    // The least frequent take the longest codes.
    let mut at = 0;
    for l in (1..=limit).rev() {
        for _ in 0..count[l] {
            lengths[used[at].1] = l as u8;
            at += 1;
        }
    }
    lengths
}

/// Codes in the order they are written: the bits already reversed.
fn codes_of(lengths: &[u8]) -> Vec<u16> {
    let mut count = [0u32; 16];
    for l in lengths {
        count[*l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u32; 16];
    for i in 1..16 {
        next[i] = (next[i - 1] + count[i - 1]) << 1;
    }
    lengths
        .iter()
        .map(|l| {
            if *l == 0 {
                return 0;
            }
            let code = next[*l as usize];
            next[*l as usize] += 1;
            (code.reverse_bits() >> (32 - u32::from(*l))) as u16
        })
        .collect()
}

const WINDOW: usize = 32 * 1024;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const HASH_SIZE: usize = 1 << 15;
/// Letters and matches in a block.
const BLOCK: usize = 32 * 1024;

fn length_symbol(length: usize) -> usize {
    static TABLE: OnceLock<[u8; 259]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u8; 259];
        for (i, base) in LENGTH_BASE.iter().enumerate() {
            for slot in &mut t[*base as usize..] {
                *slot = i as u8;
            }
        }
        t
    })[length] as usize
}

fn distance_symbol(distance: usize) -> usize {
    if distance <= 4 {
        return distance - 1;
    }
    let d = distance - 1;
    let top = usize::BITS as usize - 1 - d.leading_zeros() as usize;
    top * 2 + (d >> (top - 1) & 1)
}

struct Encoder {
    w: BitWriter,
    /// A letter, or a length and a distance: `length << 16 | distance`.
    tokens: Vec<u32>,
    letters: [u32; 286],
    distances: [u32; 30],
}

impl Encoder {
    #[inline]
    fn letter(&mut self, b: u8) {
        self.tokens.push(u32::from(b) << 16);
        self.letters[b as usize] += 1;
    }

    #[inline]
    fn copy(&mut self, length: usize, distance: usize) {
        self.tokens.push((length as u32) << 16 | distance as u32);
        self.letters[257 + length_symbol(length)] += 1;
        self.distances[distance_symbol(distance)] += 1;
    }

    /// Writes the pending tokens as the cheapest kind of block. `raw` is what they stand for.
    fn block(&mut self, raw: &[u8], last: bool) {
        self.letters[256] = 1;
        let mut letters = code_lengths(&self.letters, 15);
        let mut distances = code_lengths(&self.distances, 15);
        while letters.len() > 257 && letters.last() == Some(&0) {
            letters.pop();
        }
        while distances.len() > 1 && distances.last() == Some(&0) {
            distances.pop();
        }
        let (runs, run_freq) = pack_lengths(&letters, &distances);
        let run_lengths = code_lengths(&run_freq, 7);
        let mut codes = 19;
        while codes > 4 && run_lengths[CODE_ORDER[codes - 1]] == 0 {
            codes -= 1;
        }
        let body = |letters: &dyn Fn(usize) -> u64, distances: &dyn Fn(usize) -> u64| -> u64 {
            let mut bits = 0;
            for (i, f) in self.letters.iter().enumerate() {
                let extra = if i > 256 { u64::from(LENGTH_EXTRA[i - 257]) } else { 0 };
                if *f > 0 {
                    bits += u64::from(*f) * (letters(i) + extra);
                }
            }
            for (i, f) in self.distances.iter().enumerate() {
                if *f > 0 {
                    bits += u64::from(*f) * (distances(i) + u64::from(DISTANCE_EXTRA[i]));
                }
            }
            bits
        };
        let fixed_length = |i: usize| match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
        let header: u64 = 14
            + codes as u64 * 3
            + runs
                .iter()
                .map(|(s, _, extra)| u64::from(run_lengths[*s as usize]) + u64::from(*extra))
                .sum::<u64>();
        let dynamic = header + body(&|i| u64::from(letters[i]), &|i| u64::from(distances[i]));
        let fixed = body(&fixed_length, &|_| 5);
        let stored = (raw.len() as u64 + 5 * (raw.len() as u64 / 65535 + 1)) * 8;
        if stored < dynamic.min(fixed) {
            self.stored(raw, last);
        } else {
            self.w.put(u32::from(last), 1);
            let (letters, distances) = if fixed <= dynamic {
                self.w.put(1, 2);
                (
                    (0..288).map(|i| fixed_length(i) as u8).collect(),
                    vec![5u8; 30],
                )
            } else {
                self.w.put(2, 2);
                self.w.put(letters.len() as u32 - 257, 5);
                self.w.put(distances.len() as u32 - 1, 5);
                self.w.put(codes as u32 - 4, 4);
                for at in &CODE_ORDER[..codes] {
                    self.w.put(u32::from(run_lengths[*at]), 3);
                }
                let run_codes = codes_of(&run_lengths);
                for (s, value, extra) in &runs {
                    let s = *s as usize;
                    self.w.put(u32::from(run_codes[s]), u32::from(run_lengths[s]));
                    self.w.put(u32::from(*value), u32::from(*extra));
                }
                (letters, distances)
            };
            self.body(&letters, &distances);
        }
        self.tokens.clear();
        self.letters.fill(0);
        self.distances.fill(0);
    }

    fn body(&mut self, letters: &[u8], distances: &[u8]) {
        let (letter_codes, distance_codes) = (codes_of(letters), codes_of(distances));
        for token in &self.tokens {
            let (a, distance) = ((token >> 16) as usize, (token & 0xffff) as usize);
            if distance == 0 {
                self.w.put(u32::from(letter_codes[a]), u32::from(letters[a]));
                continue;
            }
            let s = length_symbol(a);
            self.w
                .put(u32::from(letter_codes[257 + s]), u32::from(letters[257 + s]));
            self.w
                .put((a - LENGTH_BASE[s] as usize) as u32, u32::from(LENGTH_EXTRA[s]));
            let s = distance_symbol(distance);
            self.w
                .put(u32::from(distance_codes[s]), u32::from(distances[s]));
            self.w.put(
                (distance - DISTANCE_BASE[s] as usize) as u32,
                u32::from(DISTANCE_EXTRA[s]),
            );
        }
        self.w
            .put(u32::from(letter_codes[256]), u32::from(letters[256]));
    }

    fn stored(&mut self, raw: &[u8], last: bool) {
        let mut parts = raw.chunks(65535).peekable();
        if raw.is_empty() {
            self.w.put(u32::from(last), 3);
            self.w.align();
            self.w.out.extend_from_slice(&[0, 0, 0xff, 0xff]);
        }
        while let Some(part) = parts.next() {
            self.w.put(u32::from(last && parts.peek().is_none()), 3);
            self.w.align();
            let size = part.len() as u16;
            self.w.out.extend_from_slice(&size.to_le_bytes());
            self.w.out.extend_from_slice(&(!size).to_le_bytes());
            self.w.out.extend_from_slice(part);
        }
    }
}

type Run = (u8, u8, u8);

/// Lengths of both codes with their repetitions packed: symbol, extra value and its bits.
fn pack_lengths(letters: &[u8], distances: &[u8]) -> (Vec<Run>, [u32; 19]) {
    let all: Vec<u8> = letters.iter().chain(distances).copied().collect();
    let mut runs: Vec<Run> = Vec::new();
    let mut i = 0;
    while i < all.len() {
        let v = all[i];
        let mut same = 1;
        while i + same < all.len() && all[i + same] == v {
            same += 1;
        }
        i += same;
        if v == 0 {
            while same >= 11 {
                let n = same.min(138);
                runs.push((18, (n - 11) as u8, 7));
                same -= n;
            }
            if same >= 3 {
                runs.push((17, (same - 3) as u8, 3));
                same = 0;
            }
        } else {
            runs.push((v, 0, 0));
            same -= 1;
            while same >= 3 {
                let n = same.min(6);
                runs.push((16, (n - 3) as u8, 2));
                same -= n;
            }
        }
        runs.extend(std::iter::repeat_n((v, 0, 0), same));
    }
    let mut freq = [0u32; 19];
    for (s, _, _) in &runs {
        freq[*s as usize] += 1;
    }
    (runs, freq)
}

/// How much to look for repetitions at each level: candidates, good enough length, and whether
/// to check if starting one letter later is better.
const LEVELS: [(usize, usize, bool); 10] = [
    (0, 0, false),
    (4, 16, false),
    (8, 32, false),
    (16, 64, false),
    (16, 32, true),
    (32, 64, true),
    (96, 128, true),
    (256, 258, true),
    (1024, 258, true),
    (4096, 258, true),
];

/// Packs into raw DEFLATE after what `out` already has.
fn deflate(data: &[u8], level: usize, out: Vec<u8>) -> Vec<u8> {
    let mut e = Encoder {
        w: BitWriter {
            out,
            bits: 0,
            have: 0,
        },
        tokens: Vec::new(),
        letters: [0; 286],
        distances: [0; 30],
    };
    let (tries, enough, lazy) = LEVELS[level.min(9)];
    if tries == 0 || data.is_empty() {
        e.stored(data, true);
        return e.w.out;
    }
    const NONE: u32 = u32::MAX;
    let mut head = vec![NONE; HASH_SIZE];
    let mut previous = vec![NONE; WINDOW];
    let hash = |i: usize| -> usize {
        let v = u32::from(data[i]) | u32::from(data[i + 1]) << 8 | u32::from(data[i + 2]) << 16;
        (v.wrapping_mul(0x9e37_79b1) >> 17) as usize
    };
    let hashable = data.len().saturating_sub(MIN_MATCH - 1);
    let remember = |i: usize, head: &mut [u32], previous: &mut [u32]| {
        if i < hashable {
            let h = hash(i);
            previous[i % WINDOW] = head[h];
            head[h] = i as u32;
        }
    };
    let longest = |i: usize, head: &[u32], previous: &[u32], at_least: usize| -> (usize, usize) {
        if i >= hashable {
            return (0, 0);
        }
        let limit = MAX_MATCH.min(data.len() - i);
        let (mut best, mut distance) = (at_least.max(MIN_MATCH - 1), 0);
        if best >= limit {
            return (0, 0);
        }
        let mut at = head[hash(i)];
        for _ in 0..tries {
            if at == NONE || i - at as usize > WINDOW {
                break;
            }
            let from = at as usize;
            if data[from + best] == data[i + best] {
                let n = common(&data[from..], &data[i..i + limit]);
                if n > best {
                    best = n;
                    distance = i - from;
                    if n >= enough || n == limit {
                        break;
                    }
                }
            }
            let next = previous[from % WINDOW];
            // An overwritten slot leads to a newer place: the chain ends there.
            if next == NONE || next >= at {
                break;
            }
            at = next;
        }
        if distance == 0 {
            (0, 0)
        } else {
            (best, distance)
        }
    };
    let (mut i, mut block) = (0, 0);
    while i < data.len() {
        let (mut length, mut distance) = longest(i, &head, &previous, 0);
        remember(i, &mut head, &mut previous);
        // A three-letter match from far away costs more than the letters.
        if length == MIN_MATCH && distance > 4096 {
            length = 0;
        }
        if lazy && length > 0 {
            while length < enough && i + 1 < data.len() {
                let (next, next_distance) = longest(i + 1, &head, &previous, length);
                if next <= length {
                    break;
                }
                e.letter(data[i]);
                i += 1;
                remember(i, &mut head, &mut previous);
                (length, distance) = (next, next_distance);
            }
        }
        if length == 0 {
            e.letter(data[i]);
            i += 1;
        } else {
            e.copy(length, distance);
            for k in i + 1..i + length {
                remember(k, &mut head, &mut previous);
            }
            i += length;
        }
        if e.tokens.len() >= BLOCK || i >= data.len() {
            e.block(&data[block..i], i >= data.len());
            block = i;
        }
    }
    e.w.align();
    e.w.out
}

/// How many bytes both have in common at the start. `b` is not longer than `a`.
#[inline]
fn common(a: &[u8], b: &[u8]) -> usize {
    let mut n = 0;
    for (x, y) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0.iter()) {
        let x = u64::from_le_bytes(*x);
        let y = u64::from_le_bytes(*y);
        if x != y {
            return n + ((x ^ y).trailing_zeros() / 8) as usize;
        }
        n += 8;
    }
    n + a[n..].iter().zip(&b[n..]).take_while(|(x, y)| x == y).count()
}

pub fn compress(data: &[u8], wrapper: Wrapper, level: usize) -> Vec<u8> {
    match wrapper {
        Wrapper::Raw => deflate(data, level, Vec::new()),
        Wrapper::Zlib => {
            let mut out = deflate(data, level, vec![0x78, 0x9c]);
            out.extend_from_slice(&adler32(data, 1).to_be_bytes());
            out
        }
        Wrapper::Gzip => {
            // Without date nor name: the same data always gives the same file.
            let mut out = deflate(data, level, vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255]);
            out.extend_from_slice(&crc32(data, 0).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<Vec<u8>> {
        let mut x = 12345u32;
        let mut noise = |n: usize, mask: u8| -> Vec<u8> {
            (0..n)
                .map(|_| {
                    x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (x >> 16) as u8 & mask
                })
                .collect()
        };
        let words = "la casa roja junto al río crecido ".repeat(5000).into_bytes();
        let mut mixed = noise(70_000, 255);
        mixed.extend_from_slice(&words);
        mixed.extend(noise(200_000, 3));
        vec![
            Vec::new(),
            vec![7],
            b"aaa".to_vec(),
            vec![0; 300_000],
            words,
            noise(100_000, 255),
            noise(100_000, 1),
            mixed,
        ]
    }

    #[test]
    fn what_is_packed_comes_back() {
        for (i, data) in samples().iter().enumerate() {
            for level in 0..=9 {
                for wrapper in [Wrapper::Raw, Wrapper::Zlib, Wrapper::Gzip] {
                    let packed = compress(data, wrapper, level);
                    let back = decompress(&packed, wrapper, data.len());
                    assert!(back.as_ref() == Ok(data), "sample {} level {} {:?}", i, level, wrapper);
                }
            }
        }
    }

    #[test]
    fn a_bomb_is_stopped() {
        let bomb = compress(&vec![0; 10_000_000], Wrapper::Zlib, 9);
        assert!(bomb.len() < 20_000);
        assert!(decompress(&bomb, Wrapper::Zlib, 1_000_000).is_err());
    }

    #[test]
    fn damaged_data_is_an_error_and_never_a_panic() {
        let good = compress(&samples()[7], Wrapper::Gzip, 6);
        for cut in [0, 1, 5, 17, 18, 40, good.len() / 2, good.len() - 1] {
            assert!(decompress(&good[..cut], Wrapper::Gzip, 1 << 20).is_err());
        }
        let mut x = 99u32;
        for _ in 0..3000 {
            let mut bad = good[..2000].to_vec();
            for _ in 0..3 {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let at = (x >> 8) as usize % bad.len();
                bad[at] = x as u8;
            }
            let _ = decompress(&bad[10..], Wrapper::Raw, 1 << 20);
            let _ = decompress(&bad, Wrapper::Gzip, 1 << 20);
        }
    }

    #[test]
    fn checksums_match_the_published_values() {
        assert_eq!(crc32(b"123456789", 0), 0xcbf4_3926);
        assert_eq!(crc32(b"6789", crc32(b"12345", 0)), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia", 1), 0x11e6_0398);
    }
}
