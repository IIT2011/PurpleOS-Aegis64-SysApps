//! Compact 100% pure-Rust `no_std` RFC 1951 DEFLATE & RFC 1950 zlib inflater.
//!
//! Supports uncompressed (type 0), fixed Huffman (type 1), and dynamic Huffman
//! (type 2) blocks with zero heap allocation. Used by Purple Viewer for PNG
//! IDAT pixel streams and compressed DOCX/XLSX/PPTX/PDF content streams.

const MAX_BITS: usize = 15;

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_cnt: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, bit_buf: 0, bit_cnt: 0 }
    }

    #[inline]
    fn fill(&mut self, n: u32) {
        while self.bit_cnt < n && self.pos < self.data.len() {
            self.bit_buf |= (self.data[self.pos] as u32) << self.bit_cnt;
            self.pos += 1;
            self.bit_cnt += 8;
        }
    }

    #[inline]
    fn read_bits(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        self.fill(n);
        if self.bit_cnt < n {
            return None;
        }
        let v = self.bit_buf & ((1u32 << n) - 1);
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Some(v)
    }

    fn align_byte(&mut self) {
        let drop = self.bit_cnt & 7;
        self.bit_buf >>= drop;
        self.bit_cnt -= drop;
    }

    fn read_u16_le(&mut self) -> Option<u16> {
        let lo = self.read_bits(8)? as u16;
        let hi = self.read_bits(8)? as u16;
        Some(lo | (hi << 8))
    }
}

struct HuffTable {
    counts: [u16; MAX_BITS + 1],
    symbols: [u16; 288],
}

impl HuffTable {
    fn build(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0u16; MAX_BITS + 1];
        for &l in lengths {
            if l as usize > MAX_BITS {
                return None;
            }
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut offsets = [0u16; MAX_BITS + 1];
        let mut total = 0u16;
        for b in 1..=MAX_BITS {
            offsets[b] = total;
            total = total.saturating_add(counts[b]);
        }
        if total as usize > 288 {
            return None;
        }
        let mut symbols = [0u16; 288];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                let idx = offsets[l as usize] as usize;
                if idx < 288 {
                    symbols[idx] = sym as u16;
                    offsets[l as usize] += 1;
                }
            }
        }
        Some(Self { counts, symbols })
    }

    #[inline]
    fn decode(&self, br: &mut BitReader<'_>) -> Option<u16> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for len in 1..=MAX_BITS {
            code |= br.read_bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                let idx = (index + (code - first)) as usize;
                return self.symbols.get(idx).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

/// Inflate a raw RFC 1951 DEFLATE stream into `out`, returning bytes written.
pub fn inflate_raw(input: &[u8], out: &mut [u8]) -> Option<usize> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];

    let mut br = BitReader::new(input);
    let mut out_pos = 0usize;

    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;

        if btype == 0 {
            br.align_byte();
            let len = br.read_u16_le()? as usize;
            let nlen = br.read_u16_le()? as usize;
            if (len ^ 0xFFFF) != nlen {
                return None;
            }
            for _ in 0..len {
                let b = br.read_bits(8)? as u8;
                if out_pos < out.len() {
                    out[out_pos] = b;
                    out_pos += 1;
                }
            }
        } else if btype == 1 || btype == 2 {
            let (lit_table, dist_table) = if btype == 1 {
                let mut lit_lens = [0u8; 288];
                for i in 0..144 { lit_lens[i] = 8; }
                for i in 144..256 { lit_lens[i] = 9; }
                for i in 256..280 { lit_lens[i] = 7; }
                for i in 280..288 { lit_lens[i] = 8; }
                let dist_lens = [5u8; 32];
                (HuffTable::build(&lit_lens)?, HuffTable::build(&dist_lens)?)
            } else {
                let hlit = br.read_bits(5)? as usize + 257;
                let hdist = br.read_bits(5)? as usize + 1;
                let hclen = br.read_bits(4)? as usize + 4;
                if hlit > 286 || hdist > 30 {
                    return None;
                }
                let mut cl_lens = [0u8; 19];
                for i in 0..hclen {
                    cl_lens[CL_ORDER[i]] = br.read_bits(3)? as u8;
                }
                let cl_table = HuffTable::build(&cl_lens)?;
                let total = hlit + hdist;
                let mut lens = [0u8; 320];
                let mut i = 0usize;
                while i < total {
                    let sym = cl_table.decode(&mut br)? as usize;
                    if sym < 16 {
                        lens[i] = sym as u8;
                        i += 1;
                    } else if sym == 16 {
                        if i == 0 {
                            return None;
                        }
                        let rep = br.read_bits(2)? as usize + 3;
                        let prev = lens[i - 1];
                        for _ in 0..rep {
                            if i < total {
                                lens[i] = prev;
                                i += 1;
                            }
                        }
                    } else if sym == 17 {
                        let rep = br.read_bits(3)? as usize + 3;
                        for _ in 0..rep {
                            if i < total {
                                lens[i] = 0;
                                i += 1;
                            }
                        }
                    } else if sym == 18 {
                        let rep = br.read_bits(7)? as usize + 11;
                        for _ in 0..rep {
                            if i < total {
                                lens[i] = 0;
                                i += 1;
                            }
                        }
                    } else {
                        return None;
                    }
                }
                (
                    HuffTable::build(&lens[..hlit])?,
                    HuffTable::build(&lens[hlit..hlit + hdist])?,
                )
            };

            loop {
                let sym = lit_table.decode(&mut br)? as usize;
                if sym < 256 {
                    if out_pos < out.len() {
                        out[out_pos] = sym as u8;
                        out_pos += 1;
                    }
                } else if sym == 256 {
                    break;
                } else if sym <= 285 {
                    let li = sym - 257;
                    let length = LEN_BASE[li] as usize + br.read_bits(LEN_EXTRA[li] as u32)? as usize;
                    let di = dist_table.decode(&mut br)? as usize;
                    if di >= 30 {
                        return None;
                    }
                    let dist = DIST_BASE[di] as usize + br.read_bits(DIST_EXTRA[di] as u32)? as usize;
                    if dist == 0 || dist > out_pos {
                        return None;
                    }
                    for _ in 0..length {
                        let b = out[out_pos - dist];
                        if out_pos < out.len() {
                            out[out_pos] = b;
                            out_pos += 1;
                        }
                    }
                } else {
                    return None;
                }
            }
        } else {
            return None;
        }

        if bfinal != 0 {
            break;
        }
    }

    Some(out_pos)
}

/// Inflate an RFC 1950 zlib stream (2-byte header + raw DEFLATE) into `out`.
pub fn inflate_zlib(input: &[u8], out: &mut [u8]) -> Option<usize> {
    if input.len() < 6 {
        return None;
    }
    let cmf = input[0];
    let flg = input[1];
    if (cmf & 0x0F) != 8 || (((cmf as u16) << 8 | flg as u16) % 31) != 0 {
        return None;
    }
    let start = if (flg & 0x20) != 0 { 6 } else { 2 };
    if start >= input.len() {
        return None;
    }
    inflate_raw(&input[start..], out)
}
