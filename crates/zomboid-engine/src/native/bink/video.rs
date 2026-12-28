//! Bink 1 video bitstream (revision 'i', no alpha plane), as RAD's SDK decodes it. Written from the SDK's own code,
//! read with REA + Ghidra 12.2 in `natives/libBink2x64.so` (the addresses below are Ghidra's there, image base
//! 0x100000), and the public MultimediaWiki description; no other decoder's code. The SDK's fixed tables (Huffman
//! lookups, pattern orders, dequantisation tables, run lengths) are read at run time from the player's own
//! `natives/libbink64.so`, never stored here. Reading notes: docs/COMPATIBILITY.md ("Bink decoder plan").

/// File offsets in `natives/libbink64.so` (sha256 47497f4eb060801a7fca91cd2947066a8bf9d325215209cb101257ed3ee6b67b):
/// the JNI bridge of zombie.core.textures.VideoTexture, which links RAD's SDK statically (no DT_NEEDED on
/// libBink2x64.so). The same bytes sit in libBink2x64.so at 0x3370, 0x4b40, 0x4760, 0x340c, 0xc520, 0xa4e0, 0xb4e0.
pub const SDK_PATH: &str = if cfg!(windows) {
    "bink2w64.dll"
} else {
    "natives/libbink64.so"
};

/// The coefficient-list position stored at each 8x8 position (row-major), the copy at the end of `0x13aea0`; the
/// residue's byte order (`0x13bb70`) is the same permutation.
const SCAN: [u8; 64] = [
    0, 1, 4, 5, 8, 9, 12, 13, 2, 3, 6, 7, 10, 11, 14, 15, 24, 25, 44, 45, 16, 17, 20, 21, 26, 27,
    46, 47, 18, 19, 22, 23, 28, 29, 32, 33, 48, 49, 52, 53, 30, 31, 34, 35, 50, 51, 54, 55, 36, 37,
    40, 41, 56, 57, 60, 61, 38, 39, 42, 43, 58, 59, 62, 63,
];

/// One of the 16 fixed Huffman trees: a direct lookup of `2^maxbits` entries `(length << 4) | leaf`, LSB first.
#[derive(Clone)]
struct Tree {
    maxbits: u32,
    table: Vec<u8>,
}

/// The SDK's fixed tables.
pub struct BinkTables {
    trees: Vec<Tree>,
    run_lengths: [u8; 4],
    patterns: [[u8; 64]; 16],
    quant_intra: [[i32; 64]; 16],
    quant_inter: [[i32; 64]; 16],
    /// BinkBlit_init's fixed-point numbers: Y, V->R, V->G, U->G, U->B (`* 4096`), the R, G, B offsets (`* 2048`).
    blit: [i32; 8],
}

fn i32_at(b: &[u8], p: usize) -> i32 {
    i32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]])
}

impl BinkTables {
    /// Reads the tables from the bytes of `natives/libbink64.so`; checks the length and that every tree is a
    /// complete prefix code (each leaf fills `2^(maxbits - len)` entries).
    pub fn from_sdk(lib: &[u8]) -> Result<BinkTables, String> {
        use sha2::{Digest, Sha256};
        // The bridge links the SDK statically on Linux. Windows ships it separately.
        let (
            digest,
            tree_maxbits,
            tree_offsets,
            tree_tables,
            run_lengths,
            patterns_base,
            quant_inter,
            quant_intra,
            blit_matrix,
        ) = match lib.len() {
            274600 => (
                "47497f4eb060801a7fca91cd2947066a8bf9d325215209cb101257ed3ee6b67b",
                0x30a00,
                0x30e40,
                0x30a60,
                0x30e80,
                0x38920,
                0x368a0,
                0x378a0,
                0x2f480,
            ),
            421792 => (
                "804f05a1cd57cc59e8bf82f266a67ffe2748b78d6c298ce8e000619136e51c2b",
                0x470c0,
                0x47080,
                0x46ca0,
                0x470d0,
                0x49500,
                0x48500,
                0x47500,
                0x44680,
            ),
            _ => return Err(format!("bink: unsupported SDK length {}", lib.len())),
        };
        if format!("{:x}", Sha256::digest(lib)) != digest {
            return Err("bink: unknown SDK hash".into());
        }
        let mut trees = Vec::with_capacity(16);
        for t in 0..16 {
            let maxbits = lib[tree_maxbits + t] as u32;
            let off = tree_tables + i32_at(lib, tree_offsets + 4 * t) as usize;
            let table = lib[off..off + (1 << maxbits)].to_vec();
            let mut fill = [0u32; 16];
            for &e in &table {
                fill[(e & 15) as usize] += 1;
            }
            for &e in &table {
                let len = (e >> 4) as u32;
                if len == 0 || len > maxbits || fill[(e & 15) as usize] != 1 << (maxbits - len) {
                    return Err(format!("bink: tree {t} is not a complete prefix code"));
                }
            }
            trees.push(Tree { maxbits, table });
        }
        let mut patterns = [[0u8; 64]; 16];
        for (i, p) in patterns.iter_mut().enumerate() {
            p.copy_from_slice(&lib[patterns_base + 64 * i..patterns_base + 64 * (i + 1)]);
        }
        let quant = |base: usize| {
            let mut q = [[0i32; 64]; 16];
            for (i, row) in q.iter_mut().enumerate() {
                for (k, v) in row.iter_mut().enumerate() {
                    *v = i32_at(lib, base + 256 * i + 4 * k);
                }
            }
            q
        };
        Ok(BinkTables {
            trees,
            run_lengths: [
                lib[run_lengths],
                lib[run_lengths + 1],
                lib[run_lengths + 2],
                lib[run_lengths + 3],
            ],
            patterns,
            quant_intra: quant(quant_intra),
            quant_inter: quant(quant_inter),
            blit: {
                let f = |i: usize| {
                    f32::from_le_bytes([
                        lib[blit_matrix + 4 * i],
                        lib[blit_matrix + 4 * i + 1],
                        lib[blit_matrix + 4 * i + 2],
                        lib[blit_matrix + 4 * i + 3],
                    ])
                };
                // (float)(+-0.5) + v, truncated to int then short, as BinkBlit_init does
                let fix = |v: f32| (v + if v >= 0.0 { 0.5 } else { -0.5 }) as i32 as i16 as i32;
                [f(12), f(0), f(1), f(5), f(6)]
                    .map(|v| fix(v * 4096.0))
                    .into_iter()
                    .chain([f(8), f(9), f(10)].map(|v| fix(v * 2048.0)))
                    .collect::<Vec<_>>()
                    .try_into()
                    .map_err(|_| "bink: blit matrix".to_string())?
            },
        })
    }
}

/// LSB-first reader over 32-bit little-endian words; bits past the end read as 0 and set `overrun`.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    overrun: bool,
}

impl Bits<'_> {
    /// The next `n <= 32` bits: one 64-bit little-endian load (zero bytes past the end).
    fn peek(&self, n: u32) -> u32 {
        let at = self.pos >> 3;
        let mut w = [0u8; 8];
        if let Some(s) = self.data.get(at..at + 8) {
            w.copy_from_slice(s);
        } else if let Some(s) = self.data.get(at..) {
            w[..s.len()].copy_from_slice(s);
        }
        let v = u64::from_le_bytes(w) >> (self.pos & 7);
        (v & ((1u64 << n) - 1)) as u32
    }
    fn skip(&mut self, n: u32) {
        self.pos += n as usize;
        if self.pos > self.data.len() * 8 {
            self.overrun = true;
        }
    }
    fn read(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.skip(n);
        v
    }
    fn bit(&mut self) -> bool {
        self.read(1) != 0
    }
    /// The byte offset of the next 32-bit word not yet touched (the SDK returns its word pointer).
    fn end_word(&self) -> usize {
        self.pos.div_ceil(32) * 4
    }
}

/// A tree chosen for a bundle and its leaf order (`0x135da0`).
#[derive(Clone)]
struct Huff {
    tree: usize,
    syms: [u8; 16],
}

impl Huff {
    /// `0x135da0`: 4 bits tree; tree 0 is identity; else 1 bit: explicit (3 bits `n`, `n + 1` symbols of
    /// 4 bits, then the unused ones ascending) or shuffled (2 bits depth, the pair swaps, the merges).
    fn read(b: &mut Bits) -> Huff {
        let tree = b.read(4) as usize;
        let mut syms: [u8; 16] = core::array::from_fn(|i| i as u8);
        if tree != 0 {
            if b.bit() {
                let n = b.read(3) as usize;
                let mut unused = 0xffffu32;
                for s in syms.iter_mut().take(n + 1) {
                    *s = b.read(4) as u8;
                    unused &= !(1 << *s);
                }
                let mut pos = n;
                for c in 0..16u8 {
                    if unused & (1 << c) != 0 {
                        pos += 1;
                        syms[pos] = c;
                        if pos == 15 {
                            break;
                        }
                    }
                }
            } else {
                let depth = b.read(2);
                for size in (0..=depth).map(|i| 1usize << i) {
                    let mut tmp = [0u8; 16];
                    for j in (0..16).step_by(size * 2) {
                        let (mut i1, mut i2, mut o) = (j, j + size, j);
                        let (e1, e2) = (j + size, j + 2 * size);
                        while i1 < e1 && i2 < e2 {
                            if b.bit() {
                                tmp[o] = syms[i2];
                                i2 += 1;
                            } else {
                                tmp[o] = syms[i1];
                                i1 += 1;
                            }
                            o += 1;
                        }
                        for &s in syms[i1..e1].iter().chain(&syms[i2..e2]) {
                            tmp[o] = s;
                            o += 1;
                        }
                    }
                    syms = tmp;
                }
            }
        }
        Huff { tree, syms }
    }

    fn get(&self, t: &BinkTables, b: &mut Bits) -> u8 {
        let tr = &t.trees[self.tree];
        let e = tr.table[b.peek(tr.maxbits) as usize];
        b.skip((e >> 4) as u32);
        self.syms[(e & 15) as usize]
    }
}

/// A bundle: values decoded ahead, consumed by the blocks of the following rows; re-read when exhausted.
struct Bundle<T> {
    huff: Option<Huff>,
    len_bits: u32,
    cap: usize,
    buf: Vec<T>,
    cur: usize,
    end: usize,
}

impl<T: Copy + Default> Bundle<T> {
    fn new(len_bits: u32, cap: usize) -> Self {
        Bundle {
            huff: None,
            len_bits,
            cap,
            buf: vec![T::default(); cap.max(1)],
            cur: 0,
            end: 0,
        }
    }
    fn exhausted(&self) -> bool {
        self.cur == self.end
    }
    /// The count of a refill: `None` for 0 or more than the capacity (the SDK then marks the bundle dead).
    fn start(&mut self, b: &mut Bits, cap: usize) -> Option<usize> {
        let t = b.read(self.len_bits) as usize;
        if t == 0 || t > cap {
            self.cur = 1;
            self.end = 0;
            return None;
        }
        if self.buf.len() < t {
            self.buf.resize(t, T::default());
        }
        self.cur = 0;
        self.end = t;
        Some(t)
    }
    fn next(&mut self) -> Result<T, String> {
        if self.cur >= self.end {
            return Err("bink: bundle read past its end".into());
        }
        self.cur += 1;
        Ok(self.buf[self.cur - 1])
    }
}

/// Number of bits of `v` (the SDK's nibble table at file 0x3380 plus shifts).
fn bit_len(v: u32) -> u32 {
    32 - v.leading_zeros()
}

/// One plane's decode state (`0x133180`), set up per plane.
struct Plane<'t> {
    t: &'t BinkTables,
    block_types: Bundle<u8>,
    sub_types: Bundle<u8>,
    colors: Bundle<u8>,
    col_high: Vec<Huff>,
    col_last: usize,
    pattern: Bundle<u8>,
    x_off: Bundle<i8>,
    y_off: Bundle<i8>,
    intra_dc: Bundle<i16>,
    inter_dc: Bundle<i16>,
    run: Bundle<u8>,
    tmp: [u8; 64],
}

impl<'t> Plane<'t> {
    fn new(t: &'t BinkTables, w: u32) -> Plane<'t> {
        let bw = w >> 3;
        let types_cap = ((bw + 0x20f) & !0xf) as usize;
        let dc_cap = ((((w >> 2) & !1) + 0x40f) & !0xf) as usize / 2;
        let types_bits = bit_len(bw + 0x1ff);
        Plane {
            t,
            block_types: Bundle::new(types_bits, types_cap),
            sub_types: Bundle::new(
                bit_len((w >> 4) + 0x1ff),
                (((w >> 4) + 0x20f) & !0xf) as usize,
            ),
            colors: Bundle::new(bit_len(bw * 64 + 0x1ff), (bw * 64 + 0x200) as usize),
            col_high: Vec::new(),
            col_last: 0,
            pattern: Bundle::new(
                bit_len((w & !7) + 0x1ff),
                (((w & !7) + 0x20f) & !0xf) as usize,
            ),
            x_off: Bundle::new(types_bits, types_cap),
            y_off: Bundle::new(types_bits, types_cap),
            intra_dc: Bundle::new(types_bits, dc_cap),
            inter_dc: Bundle::new(types_bits, dc_cap),
            run: Bundle::new(bit_len(bw * 48 + 0x1ff), (bw * 48 + 0x200) as usize),
            tmp: [0; 64],
        }
    }

    /// The trees in the order the plane stores them.
    fn read_trees(&mut self, b: &mut Bits) {
        self.block_types.huff = Some(Huff::read(b));
        self.sub_types.huff = Some(Huff::read(b));
        self.col_high = (0..16).map(|_| Huff::read(b)).collect();
        self.colors.huff = Some(Huff::read(b));
        self.pattern.huff = Some(Huff::read(b));
        self.x_off.huff = Some(Huff::read(b));
        self.y_off.huff = Some(Huff::read(b));
        self.run.huff = Some(Huff::read(b));
        self.col_last = 0;
    }
}

fn huff_of<T>(bd: &Bundle<T>) -> Result<Huff, String> {
    bd.huff
        .clone()
        .ok_or_else(|| "bink: bundle without a tree".into())
}

/// `0x135600`: block and sub-block types. 1 bit: fill with 4 bits, or values where 12..15 repeat the last value
/// `run_lengths[v - 12]` times (a run longer than what is left ends the refill).
fn read_types(bd: &mut Bundle<u8>, t: &BinkTables, b: &mut Bits) -> Result<(), String> {
    if !bd.exhausted() {
        return Ok(());
    }
    let h = huff_of(bd)?;
    let cap = bd.cap;
    let Some(n) = bd.start(b, cap) else {
        return Ok(());
    };
    if b.bit() {
        let v = b.read(4) as u8;
        bd.buf[..n].fill(v);
        return Ok(());
    }
    let (mut left, mut o, mut last) = (n, 0usize, 0u8);
    while left > 0 {
        let v = h.get(t, b);
        if v < 12 {
            bd.buf[o] = v;
            o += 1;
            left -= 1;
            last = v;
        } else {
            let r = t.run_lengths[(v - 12) as usize] as usize;
            if left < r {
                break;
            }
            left -= r;
            bd.buf[o..o + r].fill(last);
            o += r;
        }
    }
    Ok(())
}

/// `0x135340`: colours, the high nibble with the tree chosen by the previous high nibble (kept across refills).
fn read_colors(p: &mut Plane, b: &mut Bits) -> Result<(), String> {
    if !p.colors.exhausted() {
        return Ok(());
    }
    let low = huff_of(&p.colors)?;
    let cap = p.colors.cap;
    let Some(n) = p.colors.start(b, cap) else {
        return Ok(());
    };
    let fill = b.bit();
    let count = if fill { 1 } else { n };
    for i in 0..count {
        let hi = p.col_high[p.col_last].get(p.t, b);
        p.col_last = hi as usize;
        let lo = low.get(p.t, b);
        p.colors.buf[i] = hi << 4 | lo;
    }
    if fill {
        let v = p.colors.buf[0];
        p.colors.buf[..n].fill(v);
    }
    Ok(())
}

/// The pattern bundle (inline in `0x133180`): two nibbles per byte, the first is the low one.
fn read_pattern(p: &mut Plane, b: &mut Bits) -> Result<(), String> {
    if !p.pattern.exhausted() {
        return Ok(());
    }
    let h = huff_of(&p.pattern)?;
    let cap = p.pattern.cap;
    let Some(n) = p.pattern.start(b, cap) else {
        return Ok(());
    };
    for i in 0..n {
        let lo = h.get(p.t, b);
        let hi = h.get(p.t, b);
        p.pattern.buf[i] = hi << 4 | lo;
    }
    Ok(())
}

/// The run bundle (inline): 1 bit fill with 4 bits, or values.
fn read_run(p: &mut Plane, b: &mut Bits) -> Result<(), String> {
    if !p.run.exhausted() {
        return Ok(());
    }
    let h = huff_of(&p.run)?;
    let cap = p.run.cap;
    let Some(n) = p.run.start(b, cap) else {
        return Ok(());
    };
    if b.bit() {
        let v = b.read(4) as u8;
        p.run.buf[..n].fill(v);
    } else {
        for i in 0..n {
            p.run.buf[i] = h.get(p.t, b);
        }
    }
    Ok(())
}

/// `0x135860`: motion offsets, 4-bit values with a sign bit after every non-zero one (1 = negative).
fn read_motion(bd: &mut Bundle<i8>, t: &BinkTables, b: &mut Bits) -> Result<(), String> {
    if !bd.exhausted() {
        return Ok(());
    }
    let h = huff_of(bd)?;
    let cap = bd.cap;
    let Some(n) = bd.start(b, cap) else {
        return Ok(());
    };
    let signed = |v: u8, b: &mut Bits| {
        if v != 0 && b.bit() {
            -(v as i8)
        } else {
            v as i8
        }
    };
    if b.bit() {
        let v = b.read(4) as u8;
        let v = signed(v, b);
        bd.buf[..n].fill(v);
    } else {
        for slot in &mut bd.buf[..n] {
            let v = h.get(t, b);
            *slot = signed(v, b);
        }
    }
    Ok(())
}

/// `0x135ac0`: DC values: an 11-bit start (inter: 10 bits and a sign bit when non-zero), then chunks of up to 8
/// deltas, each chunk with a 4-bit size (0 = the chunk repeats the current value).
fn read_dc(bd: &mut Bundle<i16>, b: &mut Bits, signed: bool) -> Result<(), String> {
    if !bd.exhausted() {
        return Ok(());
    }
    let cap = bd.cap;
    let Some(n) = bd.start(b, cap) else {
        return Ok(());
    };
    let mut v: i32 = if signed {
        let m = b.read(10) as i32;
        if m != 0 && b.bit() {
            -m
        } else {
            m
        }
    } else {
        b.read(11) as i32
    };
    bd.buf[0] = v as i16;
    let mut o = 1;
    let mut left = n - 1;
    while left > 0 {
        let chunk = left.min(8);
        let bits = b.read(4);
        for _ in 0..chunk {
            if bits != 0 {
                let d = b.read(bits) as i32;
                v += if d != 0 && b.bit() { -d } else { d };
            }
            bd.buf[o] = v as i16;
            o += 1;
        }
        left -= chunk;
    }
    Ok(())
}

/// The work list of `0x13aea0`/`0x13b720`: entries `(index << 2) | mode`; mode 0 is a group of 20 (four now, a
/// mode-1 group of 16 after them), 1 a group of 16 (four groups of 4), 2 a group of 4, 3 a single waiting for its
/// value. Singles are pushed at the front (seen from the next pass), groups appended at the back (seen this pass).
struct WorkList {
    e: [u8; 256],
    head: usize,
    tail: usize,
}

impl WorkList {
    fn new(init: &[u8]) -> WorkList {
        let mut e = [0u8; 256];
        e[128..128 + init.len()].copy_from_slice(init);
        WorkList {
            e,
            head: 128,
            tail: 128 + init.len(),
        }
    }
}

/// What a pass does with a coefficient that gets a value: `true` stops the decode (the residue's count).
trait Sink {
    fn value(&mut self, idx: usize, b: &mut Bits) -> bool;
}

/// One pass over the list (shared by the DCT and the residue): flag bit per live entry, then by mode.
fn walk(l: &mut WorkList, b: &mut Bits, s: &mut dyn Sink) -> bool {
    let start = l.head;
    let mut i = start;
    while i < l.tail {
        let e = l.e[i];
        if e == 0 || !b.bit() {
            i += 1;
            continue;
        }
        let idx = (e >> 2) as usize;
        match e & 3 {
            1 => {
                let base = e & 0xfc;
                l.e[i] = base + 2;
                l.e[l.tail] = base + 0x12;
                l.e[l.tail + 1] = base + 0x22;
                l.e[l.tail + 2] = (e.wrapping_add(0x30) & 0xfc) | 2;
                l.tail += 3;
                continue;
            }
            3 => {
                l.e[i] = 0;
                if s.value(idx, b) {
                    return true;
                }
                i += 1;
                continue;
            }
            m => {
                if m == 0 {
                    l.e[i] = (e & 0xfc) + 0x11;
                } else {
                    l.e[i] = 0;
                }
                for j in 0..4 {
                    if b.bit() {
                        l.head -= 1;
                        l.e[l.head] = (((idx + j) as u8) << 2) | 3;
                    } else if s.value(idx + j, b) {
                        return true;
                    }
                }
                if m != 0 {
                    i += 1;
                }
            }
        }
    }
    false
}

struct DctSink {
    coef: [i32; 64],
    bits: u32,
}

impl Sink for DctSink {
    /// `bits` bits: the low `bits - 1` under an implicit top bit, the top one the sign.
    fn value(&mut self, idx: usize, b: &mut Bits) -> bool {
        let top = 1i32 << (self.bits - 1);
        let v = b.read(self.bits) as i32;
        let m = (v & (top - 1)) | top;
        self.coef[idx] = if v & top != 0 { -m } else { m };
        false
    }
}

/// `0x13aea0`: the 63 AC coefficients, in list order (index 0 untouched).
fn read_dct(b: &mut Bits) -> [i32; 64] {
    let nbits = b.read(4);
    let mut s = DctSink {
        coef: [0; 64],
        bits: nbits,
    };
    let mut l = WorkList::new(&[0x10, 0x60, 0xb0, 7, 0xb, 0xf]);
    let mut bits = nbits;
    while bits >= 1 {
        s.bits = bits;
        walk(&mut l, b, &mut s);
        bits -= 1;
    }
    s.coef
}

struct ResidueSink {
    v: [i8; 64],
    found: Vec<usize>,
    mask: i32,
    left: i32,
}

impl ResidueSink {
    /// The SDK applies `count + 1` values: it stops when the counter equals `count` after applying one.
    fn counted(&mut self) -> bool {
        if self.left == 0 {
            return true;
        }
        self.left -= 1;
        false
    }
}

impl Sink for ResidueSink {
    fn value(&mut self, idx: usize, b: &mut Bits) -> bool {
        self.found.push(idx);
        self.v[idx] = (if b.bit() { -self.mask } else { self.mask }) as i8;
        self.counted()
    }
}

/// `0x13b720`: 3 bits = top plane; per plane the found values grow by the mask (one bit each), then the list walk.
fn read_residue(b: &mut Bits, count: u32) -> [i8; 64] {
    let top = b.read(3);
    let mut s = ResidueSink {
        v: [0; 64],
        found: Vec::new(),
        mask: 1 << top,
        left: count as i32,
    };
    let mut l = WorkList::new(&[0x10, 0x60, 0xb0, 2]);
    for _ in 0..=top {
        for k in 0..s.found.len() {
            if b.bit() {
                let i = s.found[k];
                let c = s.v[i] as i32;
                s.v[i] = (c + if c < 0 { -s.mask } else { s.mask }) as i8;
                if s.counted() {
                    return s.v;
                }
            }
        }
        if walk(&mut l, b, &mut s) {
            return s.v;
        }
        s.mask >>= 1;
    }
    s.v
}

/// `0x13a460` and its siblings: dequantise (`c * q >> 11`) and the separable 8-point integer IDCT, columns then rows;
/// outputs `(x + 0x7f) >> 8`, low byte (no clamp).
fn idct(coef_list: &[i32; 64], dc: i16, q: &[i32; 64]) -> [u8; 64] {
    let mut c = [0i32; 64];
    for (i, v) in c.iter_mut().enumerate() {
        let raw = if i == 0 {
            dc as i32
        } else {
            coef_list[SCAN[i] as usize] as i16 as i32
        };
        *v = raw.wrapping_mul(q[i]) >> 11;
    }
    fn pass(x: [i32; 8]) -> [i32; 8] {
        let a = x[0] + x[4];
        let bb = x[0] - x[4];
        let s26 = x[2] + x[6];
        let d26 = (((x[2] - x[6]) * 0xb50) >> 11) - s26;
        let (e0, e3, e1, e2) = (s26 + a, a - s26, d26 + bb, bb - d26);
        let s53 = x[5] + x[3];
        let d53 = x[5] - x[3];
        let s17 = x[7] + x[1];
        let d17 = x[1] - x[7];
        let o0 = s53 + s17;
        let k = ((d17 + d53) * 0xec8) >> 11;
        let o1 = (((d53 * -0x14e8) >> 11) - o0) + k;
        let o2 = (((s17 - s53) * 0xb50) >> 11) - o1;
        let o3 = (((d17 * 0x8a9) >> 11) - k) + o2;
        [
            e0 + o0,
            e1 + o1,
            e2 + o2,
            e3 - o3,
            e3 + o3,
            e2 - o2,
            e1 - o1,
            e0 - o0,
        ]
    }
    let mut t = [0i32; 64];
    for col in 0..8 {
        let r = pass(core::array::from_fn(|k| c[k * 8 + col]));
        for k in 0..8 {
            t[k * 8 + col] = r[k];
        }
    }
    let mut out = [0u8; 64];
    for row in 0..8 {
        let r = pass(core::array::from_fn(|k| t[row * 8 + k]));
        for k in 0..8 {
            out[row * 8 + k] = ((r[k] + 0x7f) >> 8) as u8;
        }
    }
    out
}

/// One plane's pixels, `w x h` (both multiples of 8).
#[derive(Clone)]
pub struct PlaneBuf {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl PlaneBuf {
    fn new(w: usize, h: usize) -> PlaneBuf {
        PlaneBuf {
            w,
            h,
            px: vec![0; w * h],
        }
    }
}

fn put8(dst: &mut PlaneBuf, x: usize, y: usize, v: &[u8; 64]) {
    for r in 0..8 {
        let o = (y + r) * dst.w + x;
        dst.px[o..o + 8].copy_from_slice(&v[r * 8..r * 8 + 8]);
    }
}

fn put16(dst: &mut PlaneBuf, x: usize, y: usize, v: &[u8; 64]) {
    for r in 0..16 {
        let o = (y + r) * dst.w + x;
        for c in 0..16 {
            dst.px[o + c] = v[(r / 2) * 8 + c / 2];
        }
    }
}

/// The 8x8 of the reference at a motion offset, or `None` when the SDK's linear bound check rejects it.
fn motion_src(refp: &PlaneBuf, x: usize, y: usize, dx: i8, dy: i8) -> Option<[u8; 64]> {
    let off = (y as isize + dy as isize) * refp.w as isize + x as isize + dx as isize;
    let last = ((refp.h - 8) * refp.w + refp.w - 8) as isize;
    if off < 0 || off > last {
        return None;
    }
    let off = off as usize;
    Some(core::array::from_fn(|i| {
        refp.px[off + (i / 8) * refp.w + i % 8]
    }))
}

fn block_at(p: &PlaneBuf, x: usize, y: usize) -> [u8; 64] {
    core::array::from_fn(|i| p.px[(y + i / 8) * p.w + x + i % 8])
}

/// Type 3 (and scaled 3): pattern index, then runs over that pattern's order, 1 bit each: copy or repeat.
fn run_fill(p: &mut Plane, b: &mut Bits) -> Result<[u8; 64], String> {
    let order = p.t.patterns[b.read(4) as usize];
    let (mut left, mut i) = (64usize, 0usize);
    loop {
        let v = p.run.next()? as usize;
        if v >= left {
            break;
        }
        let r = v + 1;
        left -= r;
        if b.bit() {
            let c = p.colors.next()?;
            for _ in 0..r {
                p.tmp[order[i] as usize] = c;
                i += 1;
            }
        } else {
            for _ in 0..r {
                p.tmp[order[i] as usize] = p.colors.next()?;
                i += 1;
            }
        }
        if left <= 1 {
            break;
        }
    }
    if i == 63 {
        p.tmp[order[63] as usize] = p.colors.next()?;
    }
    Ok(p.tmp)
}

/// Type 8: two colours, 8 pattern bytes, bit set = the second colour, bit 0 = left.
fn pattern_fill(p: &mut Plane) -> Result<[u8; 64], String> {
    let c0 = p.colors.next()?;
    let c1 = p.colors.next()?;
    let mut v = [0u8; 64];
    for r in 0..8 {
        let bits = p.pattern.next()?;
        for c in 0..8 {
            v[r * 8 + c] = if bits >> c & 1 != 0 { c1 } else { c0 };
        }
    }
    Ok(v)
}

fn raw_block(p: &mut Plane) -> Result<[u8; 64], String> {
    let mut v = [0u8; 64];
    for x in v.iter_mut() {
        *x = p.colors.next()?;
    }
    Ok(v)
}

fn intra_dct(p: &mut Plane, b: &mut Bits) -> Result<[u8; 64], String> {
    let dc = p.intra_dc.next()?;
    let coef = read_dct(b);
    let q = b.read(4) as usize;
    Ok(idct(&coef, dc, &p.t.quant_intra[q]))
}

/// `0x133180`: one plane; returns the byte offset of the next 32-bit word after the plane's bits.
fn decode_plane(
    t: &BinkTables,
    data: &[u8],
    start: usize,
    dst: &mut PlaneBuf,
    refp: &PlaneBuf,
) -> Result<usize, String> {
    let mut b = Bits {
        data,
        pos: start * 8,
        overrun: false,
    };
    let (w, h) = (dst.w, dst.h);
    let mut p = Plane::new(t, w as u32);
    p.read_trees(&mut b);
    for y in (0..h).step_by(8) {
        read_types(&mut p.block_types, t, &mut b)?;
        read_types(&mut p.sub_types, t, &mut b)?;
        read_colors(&mut p, &mut b)?;
        read_pattern(&mut p, &mut b)?;
        read_motion(&mut p.x_off, t, &mut b)?;
        read_motion(&mut p.y_off, t, &mut b)?;
        read_dc(&mut p.intra_dc, &mut b, false)?;
        read_dc(&mut p.inter_dc, &mut b, true)?;
        read_run(&mut p, &mut b)?;
        let mut x = 0;
        while x < w {
            if b.overrun {
                return Err(format!("bink: plane bits ran out at block ({x}, {y})"));
            }
            let kind = p.block_types.next()?;
            let mut step = 8;
            match kind {
                0 => put8(dst, x, y, &block_at(refp, x, y)),
                1 => {
                    if w - x >= 16 {
                        step = 16;
                        if y & 8 == 0 {
                            let sub = p.sub_types.next()?;
                            if h - y < 16 {
                                step = 8;
                            } else {
                                let v = match sub {
                                    3 => Some(run_fill(&mut p, &mut b)?),
                                    5 => Some(intra_dct(&mut p, &mut b)?),
                                    6 => Some([p.colors.next()?; 64]),
                                    8 => Some(pattern_fill(&mut p)?),
                                    9 => Some(raw_block(&mut p)?),
                                    _ => None,
                                };
                                if let Some(v) = v {
                                    put16(dst, x, y, &v);
                                }
                            }
                        }
                    }
                }
                2 => {
                    let (dx, dy) = (p.x_off.next()?, p.y_off.next()?);
                    if let Some(v) = motion_src(refp, x, y, dx, dy) {
                        put8(dst, x, y, &v);
                    }
                }
                3 => {
                    let v = run_fill(&mut p, &mut b)?;
                    put8(dst, x, y, &v);
                }
                4 => {
                    let (dx, dy) = (p.x_off.next()?, p.y_off.next()?);
                    if let Some(mut v) = motion_src(refp, x, y, dx, dy) {
                        let count = b.read(7);
                        let r = read_residue(&mut b, count);
                        for (i, px) in v.iter_mut().enumerate() {
                            *px = px.wrapping_add(r[SCAN[i] as usize] as u8);
                        }
                        put8(dst, x, y, &v);
                    }
                }
                5 => {
                    let v = intra_dct(&mut p, &mut b)?;
                    put8(dst, x, y, &v);
                }
                6 => put8(dst, x, y, &[p.colors.next()?; 64]),
                7 => {
                    let (dx, dy) = (p.x_off.next()?, p.y_off.next()?);
                    if let Some(mut v) = motion_src(refp, x, y, dx, dy) {
                        let dc = p.inter_dc.next()?;
                        let coef = read_dct(&mut b);
                        let q = b.read(4) as usize;
                        let d = idct(&coef, dc, &t.quant_inter[q]);
                        for (px, dd) in v.iter_mut().zip(d) {
                            *px = px.wrapping_add(dd);
                        }
                        put8(dst, x, y, &v);
                    }
                }
                8 => {
                    let v = pattern_fill(&mut p)?;
                    put8(dst, x, y, &v);
                }
                9 => {
                    let v = raw_block(&mut p)?;
                    put8(dst, x, y, &v);
                }
                _ => {}
            }
            x += step;
        }
    }
    Ok(b.end_word())
}

/// The decoder: two buffers per plane (the SDK's double buffer: blocks it does not write keep that buffer's older
/// content), Y then the two chroma planes in the order they are stored.
pub struct BinkVideo {
    tables: BinkTables,
    pub width: usize,
    pub height: usize,
    bufs: [[PlaneBuf; 3]; 2],
    cur: usize,
}

impl BinkVideo {
    /// Plane sizes as the SDK's `0x114080` rounds them: luma to 8, chroma `ceil(x / 2)` to 8.
    pub fn new(tables: BinkTables, width: usize, height: usize) -> BinkVideo {
        let r8 = |v: usize| (v + 7) & !7;
        let planes = [
            PlaneBuf::new(r8(width), r8(height)),
            PlaneBuf::new(r8(width.div_ceil(2)), r8(height.div_ceil(2))),
            PlaneBuf::new(r8(width.div_ceil(2)), r8(height.div_ceil(2))),
        ];
        BinkVideo {
            tables,
            width,
            height,
            bufs: [planes.clone(), planes],
            cur: 1,
        }
    }

    /// `0x132de0` for a file without alpha: the luma plane after a 32-bit word giving the byte offset of the first
    /// chroma plane; the second chroma plane at the 32-bit word after the first one's bits.
    pub fn decode_frame(&mut self, packet: &[u8]) -> Result<(), String> {
        if packet.len() < 4 {
            return Err("bink: empty video packet".into());
        }
        self.cur ^= 1;
        let [b0, b1] = &mut self.bufs;
        let (dst, refp) = if self.cur == 0 {
            (b0, &*b1)
        } else {
            (b1, &*b0)
        };
        let chroma = u32::from_le_bytes([packet[0], packet[1], packet[2], packet[3]]) as usize;
        decode_plane(&self.tables, packet, 4, &mut dst[0], &refp[0])?;
        let next = decode_plane(&self.tables, packet, chroma, &mut dst[1], &refp[1])?;
        decode_plane(&self.tables, packet, next, &mut dst[2], &refp[2])?;
        Ok(())
    }

    /// The planes of the last decoded frame (Y, then V and U: the first stored chroma plane is V).
    pub fn planes(&self) -> &[PlaneBuf; 3] {
        &self.bufs[self.cur]
    }

    /// What `BinkCopyToBuffer(bink, buf, pitch, height, 0, 0, 6)` writes (BinkVideo::GetCurrentFrame in
    /// `libbink64.so`): surface 6, R G B A bytes, pitch `(width * 4 + 15) & !15`, alpha 255. Read from
    /// `BinkBlit_init` and its SSE2 kernel (file 0x2ad00): chroma upsampled 9/3/3/1 (vertically 3 x row + the row
    /// above for even output rows, below for odd ones; then 3 x column + the left neighbour for even columns, the
    /// right one for odd; edges repeat), fixed-point BT.601 from the SDK's float matrix (`BinkTables::blit`) (`* 4096` and `* 2048`,
    /// rounded half away from zero), `pmulhw`, a 2x2 ordered dither of 0/4/6/2 eighths, `>> 3`, saturated.
    pub fn rgba(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.rgba_into(&mut out);
        out
    }

    /// `rgba` into a reused buffer. The products are tabled: `pmulhw` of a 0..255 luma and of a 0..4080 chroma sum
    /// take few enough values.
    pub fn rgba_into(&self, out: &mut Vec<u8>) {
        let [ky, kvr, kvg, kug, kub, r0, g0, b0] = self.tables.blit;
        let [yp, vp, up] = self.planes();
        let (w, h) = (self.width, self.height);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let pitch = (w * 4 + 15) & !15;
        out.clear();
        out.resize(pitch * h, 0);
        let mulhi = |a: i32, k: i32| (a * k) >> 16;
        let yt: Vec<i32> = (0..256).map(|y| mulhi(y << 7, ky)).collect();
        let tab = |k: i32| (0..4081).map(|s| mulhi(s * 8, k)).collect::<Vec<i32>>();
        let (tvr, tvg, tug, tub) = (tab(kvr), tab(kvg), tab(kug), tab(kub));
        let mut vv = vec![0i32; cw + 2];
        let mut vu = vec![0i32; cw + 2];
        for (row, line) in out.chunks_exact_mut(pitch).enumerate() {
            let m = row >> 1;
            let nb = if row & 1 == 0 {
                m.saturating_sub(1)
            } else if m + 1 < ch {
                m + 1
            } else {
                m
            };
            let (vm, vn) = (&vp.px[m * vp.w..][..cw], &vp.px[nb * vp.w..][..cw]);
            let (um, un) = (&up.px[m * up.w..][..cw], &up.px[nb * up.w..][..cw]);
            for i in 0..cw {
                vv[i + 1] = 3 * vm[i] as i32 + vn[i] as i32;
                vu[i + 1] = 3 * um[i] as i32 + un[i] as i32;
            }
            // the edges repeat
            (vv[0], vv[cw + 1], vu[0], vu[cw + 1]) = (vv[1], vv[cw], vu[1], vu[cw]);
            let d = [[0, 4], [6, 2]][row & 1];
            let ys = &yp.px[row * yp.w..][..w];
            for (x, px) in line[..w * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let i = (x >> 1) + 1;
                let j = if x & 1 == 0 { i - 1 } else { i + 1 };
                let sv = (3 * vv[i] + vv[j]) as usize;
                let su = (3 * vu[i] + vu[j]) as usize;
                let base = yt[ys[x] as usize] + d[x & 1];
                px[0] = ((base + r0 + tvr[sv]) >> 3).clamp(0, 255) as u8;
                px[1] = ((base + g0 + tvg[sv] + tug[su]) >> 3).clamp(0, 255) as u8;
                px[2] = ((base + b0 + tub[su]) >> 3).clamp(0, 255) as u8;
                px[3] = 255;
            }
        }
    }
}
