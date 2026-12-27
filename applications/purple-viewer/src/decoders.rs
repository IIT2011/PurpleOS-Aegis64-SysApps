//! Pure-Rust `no_std` decoders for Purple Viewer.
//!
//! Decodes real VFS file bytes into renderable pixels, PCM audio streams,
//! spreadsheet grids, document paragraphs, PDF text + embedded PDF images,
//! and per-slide PowerPoint decks + embedded slide images (with full
//! RFC 1951/1950 DEFLATE/zlib inflation).

use crate::inflate::{inflate_raw, inflate_zlib};

pub const MAX_FILE_BYTES: usize = 512 * 1024;
pub const MAX_IMG_W: usize = 320;
pub const MAX_IMG_H: usize = 240;
pub const MAX_IMG_PIXELS: usize = MAX_IMG_W * MAX_IMG_H;
const SCRATCH_IN_CAP: usize = 256 * 1024;
const SCRATCH_OUT_CAP: usize = 512 * 1024;

static mut SCRATCH_IN: [u8; SCRATCH_IN_CAP] = [0u8; SCRATCH_IN_CAP];
static mut SCRATCH_OUT: [u8; SCRATCH_OUT_CAP] = [0u8; SCRATCH_OUT_CAP];

pub struct DecodedImage {
    pub width: usize,
    pub height: usize,
    pub orig_w: u32,
    pub orig_h: u32,
    pub format: &'static str,
    pub has_pixels: bool,
}

impl DecodedImage {
    pub const EMPTY: Self = Self {
        width: 0,
        height: 0,
        orig_w: 0,
        orig_h: 0,
        format: "Image",
        has_pixels: false,
    };
}

#[allow(dead_code)]
pub struct DecodedWav {
    pub valid: bool,
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub data_offset: usize,
    pub data_len: usize,
    pub duration_secs: u32,
    pub peaks: [u8; 24],
}

impl DecodedWav {
    pub const EMPTY: Self = Self {
        valid: false,
        sample_rate: 0,
        channels: 0,
        bits_per_sample: 0,
        data_offset: 0,
        data_len: 0,
        duration_secs: 0,
        peaks: [22; 24],
    };
}

pub struct TextDoc {
    pub lines: [[u8; 76]; 48],
    pub lens: [u8; 48],
    pub count: usize,
    pub pages: u16,
    pub format_label: &'static str,
}

impl TextDoc {
    pub const EMPTY: Self = Self {
        lines: [[0; 76]; 48],
        lens: [0; 48],
        count: 0,
        pages: 1,
        format_label: "Document",
    };

    pub fn clear(&mut self) {
        self.count = 0;
        self.pages = 1;
    }

    pub fn push_line(&mut self, s: &str) {
        if self.count >= self.lines.len() {
            return;
        }
        let mut n = 0usize;
        for b in s.bytes() {
            if n >= 76 { break; }
            let ch = if (0x20..=0x7E).contains(&b) { b } else if b == b'\t' { b' ' } else { continue };
            self.lines[self.count][n] = ch;
            n += 1;
        }
        if n == 0 { return; }
        self.lens[self.count] = n as u8;
        self.count += 1;
    }

    pub fn line_str(&self, idx: usize) -> &str {
        if idx >= self.count { return ""; }
        let n = self.lens[idx] as usize;
        core::str::from_utf8(&self.lines[idx][..n]).unwrap_or("")
    }
}

pub const MAX_SLIDES: usize = 10;

pub struct Slide {
    pub lines: [[u8; 72]; 10],
    pub lens: [u8; 10],
    pub count: usize,
}

impl Slide {
    pub const EMPTY: Self = Self {
        lines: [[0; 72]; 10],
        lens: [0; 10],
        count: 0,
    };

    pub fn push_line(&mut self, s: &str) {
        if self.count >= self.lines.len() { return; }
        let mut n = 0usize;
        for b in s.bytes() {
            if n >= 72 { break; }
            let ch = if (0x20..=0x7E).contains(&b) { b } else if b == b'\t' { b' ' } else { continue };
            self.lines[self.count][n] = ch;
            n += 1;
        }
        if n == 0 { return; }
        self.lens[self.count] = n as u8;
        self.count += 1;
    }

    pub fn line_str(&self, idx: usize) -> &str {
        if idx >= self.count { return ""; }
        let n = self.lens[idx] as usize;
        core::str::from_utf8(&self.lines[idx][..n]).unwrap_or("")
    }
}

pub struct SlideDeck {
    pub slides: [Slide; MAX_SLIDES],
    pub count: usize,
}

impl SlideDeck {
    pub const EMPTY: Self = Self {
        slides: [const { Slide::EMPTY }; MAX_SLIDES],
        count: 0,
    };

    pub fn clear(&mut self) {
        self.count = 0;
        for s in &mut self.slides {
            s.count = 0;
        }
    }
}

pub struct SheetGrid {
    pub cells: [[[u8; 18]; 5]; 14],
    pub lens: [[u8; 5]; 14],
    pub rows: usize,
    pub format_label: &'static str,
}

impl SheetGrid {
    pub const EMPTY: Self = Self {
        cells: [[[0; 18]; 5]; 14],
        lens: [[0; 5]; 14],
        rows: 0,
        format_label: "Spreadsheet",
    };

    pub fn clear(&mut self) {
        self.rows = 0;
        for r in 0..14 {
            self.lens[r] = [0; 5];
        }
    }

    pub fn set_cell(&mut self, r: usize, c: usize, s: &str) {
        if r >= 14 || c >= 5 { return; }
        let mut n = 0usize;
        for b in s.bytes() {
            if n >= 18 { break; }
            if (0x20..=0x7E).contains(&b) {
                self.cells[r][c][n] = b;
                n += 1;
            }
        }
        self.lens[r][c] = n as u8;
        if r + 1 > self.rows {
            self.rows = r + 1;
        }
    }

    pub fn cell_str(&self, r: usize, c: usize) -> &str {
        if r >= self.rows || c >= 5 { return ""; }
        let n = self.lens[r][c] as usize;
        core::str::from_utf8(&self.cells[r][c][..n]).unwrap_or("")
    }
}

pub struct VideoInfo {
    pub container: &'static str,
    pub brand: [u8; 8],
    pub brand_len: usize,
}

impl VideoInfo {
    pub const EMPTY: Self = Self {
        container: "Video",
        brand: [0; 8],
        brand_len: 0,
    };

    #[allow(dead_code)]
    pub fn brand_str(&self) -> &str {
        core::str::from_utf8(&self.brand[..self.brand_len]).unwrap_or("")
    }
}

#[inline]
fn le_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

#[inline]
fn le_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[inline]
fn be_u32(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn fit_dims(ow: u32, oh: u32) -> (usize, usize) {
    if ow == 0 || oh == 0 { return (0, 0); }
    let mut w = ow as usize;
    let mut h = oh as usize;
    if w > MAX_IMG_W {
        h = (h * MAX_IMG_W / w).max(1);
        w = MAX_IMG_W;
    }
    if h > MAX_IMG_H {
        w = (w * MAX_IMG_H / h).max(1);
        h = MAX_IMG_H;
    }
    (w, h)
}

/// Decode PNG, BMP, QOI, PPM/PGM, or TGA into ARGB8888 pixels.
pub fn decode_image(data: &[u8], out_argb: &mut [u32; MAX_IMG_PIXELS]) -> DecodedImage {
    if data.len() >= 24 && &data[0..8] == b"\x89PNG\r\n\x1a\n" {
        return decode_png(data, out_argb);
    }
    if data.len() >= 54 && &data[0..2] == b"BM" {
        return decode_bmp(data, out_argb);
    }
    if data.len() >= 14 && &data[0..4] == b"qoif" {
        return decode_qoi(data, out_argb);
    }
    if data.len() >= 11 && data[0] == b'P' && (data[1] == b'6' || data[1] == b'5') {
        return decode_pnm(data, out_argb);
    }
    if data.len() >= 18 && (data[2] == 2 || data[2] == 3) && (data[16] == 24 || data[16] == 32) {
        return decode_tga(data, out_argb);
    }
    if data.len() >= 3 && data[0] == 0xFF && data[1] == 0xD8 && data[2] == 0xFF {
        return DecodedImage { width: 0, height: 0, orig_w: 0, orig_h: 0, format: "JPEG Image", has_pixels: false };
    }
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return DecodedImage { width: 0, height: 0, orig_w: 0, orig_h: 0, format: "WebP Image", has_pixels: false };
    }
    DecodedImage::EMPTY
}

#[inline]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let pa = (p - a as i32).abs();
    let pb = (p - b as i32).abs();
    let pc = (p - c as i32).abs();
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

fn decode_png(data: &[u8], out: &mut [u32; MAX_IMG_PIXELS]) -> DecodedImage {
    let ow = be_u32(data, 16) as usize;
    let oh = be_u32(data, 20) as usize;
    let bit_depth = data[24];
    let color_type = data[25];
    let interlace = data[28];

    let fallback = DecodedImage { width: 0, height: 0, orig_w: ow as u32, orig_h: oh as u32, format: "PNG Image", has_pixels: false };
    if ow == 0 || oh == 0 || bit_depth != 8 || interlace != 0 { return fallback; }
    let bpp: usize = match color_type {
        0 => 1, 2 => 3, 3 => 1, 4 => 2, 6 => 4, _ => return fallback,
    };

    let mut palette = [[0u8; 3]; 256];
    let mut idat_len = 0usize;
    let idat_buf = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH_IN) };

    let mut pos = 8usize;
    while pos + 12 <= data.len() {
        let len = be_u32(data, pos) as usize;
        let ctype = &data[pos + 4..pos + 8];
        let cstart = pos + 8;
        let cend = cstart.saturating_add(len);
        if cend + 4 > data.len() { break; }
        if ctype == b"PLTE" {
            let entries = (len / 3).min(256);
            for i in 0..entries {
                palette[i] = [data[cstart + i * 3], data[cstart + i * 3 + 1], data[cstart + i * 3 + 2]];
            }
        } else if ctype == b"IDAT" {
            let take = len.min(idat_buf.len().saturating_sub(idat_len));
            idat_buf[idat_len..idat_len + take].copy_from_slice(&data[cstart..cstart + take]);
            idat_len += take;
        } else if ctype == b"IEND" {
            break;
        }
        pos = cend + 4;
    }

    let stride = ow.saturating_mul(bpp);
    let expected = oh.saturating_mul(stride + 1);
    if idat_len == 0 || expected > SCRATCH_OUT_CAP { return fallback; }

    let raw = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH_OUT) };
    let Some(dec_len) = inflate_zlib(&idat_buf[..idat_len], &mut raw[..expected]) else { return fallback; };
    if dec_len < expected { return fallback; }

    for y in 0..oh {
        let row_start = y * (stride + 1);
        let filter = raw[row_start];
        let cur = row_start + 1;
        let prev = if y > 0 { (y - 1) * (stride + 1) + 1 } else { 0 };
        for x in 0..stride {
            let a = if x >= bpp { raw[cur + x - bpp] } else { 0 };
            let b = if y > 0 { raw[prev + x] } else { 0 };
            let c = if y > 0 && x >= bpp { raw[prev + x - bpp] } else { 0 };
            let v = raw[cur + x];
            raw[cur + x] = match filter {
                0 => v,
                1 => v.wrapping_add(a),
                2 => v.wrapping_add(b),
                3 => v.wrapping_add(((a as u16 + b as u16) >> 1) as u8),
                4 => v.wrapping_add(paeth(a, b, c)),
                _ => v,
            };
        }
    }

    let (dw, dh) = fit_dims(ow as u32, oh as u32);
    for dy in 0..dh {
        let sy = (dy * oh) / dh;
        let row = sy * (stride + 1) + 1;
        for dx in 0..dw {
            let sx = (dx * ow) / dw;
            let p = row + sx * bpp;
            let argb = match color_type {
                0 => { let g = raw[p] as u32; 0xFF00_0000 | (g << 16) | (g << 8) | g }
                2 => 0xFF00_0000 | ((raw[p] as u32) << 16) | ((raw[p + 1] as u32) << 8) | (raw[p + 2] as u32),
                3 => { let rgb = palette[raw[p] as usize]; 0xFF00_0000 | ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | (rgb[2] as u32) }
                4 => { let g = raw[p] as u32; ((raw[p + 1] as u32) << 24) | (g << 16) | (g << 8) | g }
                6 => ((raw[p + 3] as u32) << 24) | ((raw[p] as u32) << 16) | ((raw[p + 1] as u32) << 8) | (raw[p + 2] as u32),
                _ => 0xFF00_0000,
            };
            out[dy * dw + dx] = argb;
        }
    }
    DecodedImage { width: dw, height: dh, orig_w: ow as u32, orig_h: oh as u32, format: "PNG Image", has_pixels: true }
}

fn decode_bmp(data: &[u8], out: &mut [u32; MAX_IMG_PIXELS]) -> DecodedImage {
    let pixel_off = le_u32(data, 10) as usize;
    let dib_w = le_u32(data, 18) as i32;
    let dib_h = le_u32(data, 22) as i32;
    let bpp = le_u16(data, 28);
    let comp = le_u32(data, 30);
    if dib_w <= 0 || dib_h == 0 || (bpp != 24 && bpp != 32) || comp != 0 {
        return DecodedImage { width: 0, height: 0, orig_w: dib_w.unsigned_abs(), orig_h: dib_h.unsigned_abs(), format: "BMP Image", has_pixels: false };
    }
    let ow = dib_w as usize;
    let oh = dib_h.unsigned_abs() as usize;
    let top_down = dib_h < 0;
    let bytes_pp = (bpp / 8) as usize;
    let stride = (ow * bytes_pp + 3) & !3;
    let (dw, dh) = fit_dims(ow as u32, oh as u32);
    for dy in 0..dh {
        let sy = (dy * oh) / dh;
        let src_row = if top_down { sy } else { oh - 1 - sy };
        let row_off = pixel_off + src_row * stride;
        for dx in 0..dw {
            let sx = (dx * ow) / dw;
            let off = row_off + sx * bytes_pp;
            if off + bytes_pp <= data.len() {
                let b = data[off] as u32;
                let g = data[off + 1] as u32;
                let r = data[off + 2] as u32;
                let a = if bytes_pp == 4 { data[off + 3] as u32 } else { 0xFF };
                let a = if a == 0 && bytes_pp == 4 { 0xFF } else { a };
                out[dy * dw + dx] = (a << 24) | (r << 16) | (g << 8) | b;
            }
        }
    }
    DecodedImage { width: dw, height: dh, orig_w: ow as u32, orig_h: oh as u32, format: "BMP Image", has_pixels: true }
}

fn decode_tga(data: &[u8], out: &mut [u32; MAX_IMG_PIXELS]) -> DecodedImage {
    let id_len = data[0] as usize;
    let ow = le_u16(data, 12) as usize;
    let oh = le_u16(data, 14) as usize;
    let bpp = data[16];
    let top_down = (data[17] & 0x20) != 0;
    let bytes_pp = (bpp / 8) as usize;
    let start = 18 + id_len;
    if ow == 0 || oh == 0 || start + ow * oh * bytes_pp > data.len() { return DecodedImage::EMPTY; }
    let (dw, dh) = fit_dims(ow as u32, oh as u32);
    for dy in 0..dh {
        let sy = (dy * oh) / dh;
        let src_row = if top_down { sy } else { oh - 1 - sy };
        for dx in 0..dw {
            let sx = (dx * ow) / dw;
            let off = start + (src_row * ow + sx) * bytes_pp;
            let b = data[off] as u32;
            let g = data[off + 1] as u32;
            let r = data[off + 2] as u32;
            let a = if bytes_pp == 4 { data[off + 3] as u32 } else { 0xFF };
            out[dy * dw + dx] = (a << 24) | (r << 16) | (g << 8) | b;
        }
    }
    DecodedImage { width: dw, height: dh, orig_w: ow as u32, orig_h: oh as u32, format: "TGA Image", has_pixels: true }
}

fn decode_pnm(data: &[u8], out: &mut [u32; MAX_IMG_PIXELS]) -> DecodedImage {
    let kind = data[1];
    let mut i = 2usize;
    let next_u32 = |pos: &mut usize| -> Option<u32> {
        while *pos < data.len() {
            let c = data[*pos];
            if c == b'#' {
                while *pos < data.len() && data[*pos] != b'\n' { *pos += 1; }
            } else if c.is_ascii_whitespace() {
                *pos += 1;
            } else { break; }
        }
        let start = *pos;
        let mut val = 0u32;
        while *pos < data.len() && data[*pos].is_ascii_digit() {
            val = val.saturating_mul(10).saturating_add((data[*pos] - b'0') as u32);
            *pos += 1;
        }
        if *pos > start { Some(val) } else { None }
    };
    let (Some(ow_u), Some(oh_u), Some(maxv)) = (next_u32(&mut i), next_u32(&mut i), next_u32(&mut i)) else { return DecodedImage::EMPTY; };
    if ow_u == 0 || oh_u == 0 || maxv == 0 || i >= data.len() { return DecodedImage::EMPTY; }
    i += 1;
    let ow = ow_u as usize;
    let oh = oh_u as usize;
    let (dw, dh) = fit_dims(ow_u, oh_u);

    if kind == b'6' && i + ow * oh * 3 <= data.len() {
        for dy in 0..dh {
            let sy = (dy * oh) / dh;
            for dx in 0..dw {
                let sx = (dx * ow) / dw;
                let off = i + (sy * ow + sx) * 3;
                out[dy * dw + dx] = 0xFF00_0000 | ((data[off] as u32) << 16) | ((data[off + 1] as u32) << 8) | (data[off + 2] as u32);
            }
        }
        return DecodedImage { width: dw, height: dh, orig_w: ow_u, orig_h: oh_u, format: "PPM Image", has_pixels: true };
    }
    if kind == b'5' && i + ow * oh <= data.len() {
        for dy in 0..dh {
            let sy = (dy * oh) / dh;
            for dx in 0..dw {
                let sx = (dx * ow) / dw;
                let g = data[i + sy * ow + sx] as u32;
                out[dy * dw + dx] = 0xFF00_0000 | (g << 16) | (g << 8) | g;
            }
        }
        return DecodedImage { width: dw, height: dh, orig_w: ow_u, orig_h: oh_u, format: "PGM Image", has_pixels: true };
    }
    DecodedImage::EMPTY
}

fn decode_qoi(data: &[u8], out: &mut [u32; MAX_IMG_PIXELS]) -> DecodedImage {
    let ow = be_u32(data, 4) as usize;
    let oh = be_u32(data, 8) as usize;
    if ow == 0 || oh == 0 { return DecodedImage::EMPTY; }
    let (dw, dh) = fit_dims(ow as u32, oh as u32);
    let mut index = [[0u8; 4]; 64];
    let mut px = [0u8, 0u8, 0u8, 255u8];
    let mut run = 0u8;
    let mut p = 14usize;
    let end = data.len().saturating_sub(8);

    for sy in 0..oh {
        let dy = (sy * dh) / oh;
        let write_row = sy == (dy * oh) / dh;
        for sx in 0..ow {
            if run > 0 {
                run -= 1;
            } else if p < end {
                let b1 = data[p]; p += 1;
                if b1 == 0xFE && p + 3 <= end {
                    px[0] = data[p]; px[1] = data[p + 1]; px[2] = data[p + 2]; p += 3;
                } else if b1 == 0xFF && p + 4 <= end {
                    px[0] = data[p]; px[1] = data[p + 1]; px[2] = data[p + 2]; px[3] = data[p + 3]; p += 4;
                } else if (b1 & 0xC0) == 0x00 {
                    px = index[(b1 & 0x3F) as usize];
                } else if (b1 & 0xC0) == 0x40 {
                    px[0] = px[0].wrapping_add(((b1 >> 4) & 3).wrapping_sub(2));
                    px[1] = px[1].wrapping_add(((b1 >> 2) & 3).wrapping_sub(2));
                    px[2] = px[2].wrapping_add((b1 & 3).wrapping_sub(2));
                } else if (b1 & 0xC0) == 0x80 && p < end {
                    let b2 = data[p]; p += 1;
                    let vg = (b1 & 0x3F).wrapping_sub(32);
                    px[0] = px[0].wrapping_add(vg.wrapping_sub(8).wrapping_add((b2 >> 4) & 0x0F));
                    px[1] = px[1].wrapping_add(vg);
                    px[2] = px[2].wrapping_add(vg.wrapping_sub(8).wrapping_add(b2 & 0x0F));
                } else if (b1 & 0xC0) == 0xC0 {
                    run = b1 & 0x3F;
                }
                let hash = (px[0] as usize * 3 + px[1] as usize * 5 + px[2] as usize * 7 + px[3] as usize * 11) & 63;
                index[hash] = px;
            }
            if write_row {
                let dx = (sx * dw) / ow;
                out[dy * dw + dx] = ((px[3] as u32) << 24) | ((px[0] as u32) << 16) | ((px[1] as u32) << 8) | (px[2] as u32);
            }
        }
    }
    DecodedImage { width: dw, height: dh, orig_w: ow as u32, orig_h: oh as u32, format: "QOI Image", has_pixels: true }
}

/// Extract the first embedded `/Subtype /Image` XObject from a PDF into `out_argb`.
pub fn extract_pdf_image(data: &[u8], out_argb: &mut [u32; MAX_IMG_PIXELS]) -> DecodedImage {
    let mut pos = 0usize;
    while let Some(rel) = find_subslice(&data[pos..], b"/Subtype /Image") {
        let hit = pos + rel;
        let dict_start = hit.saturating_sub(256);
        let dict_end = (hit + 384).min(data.len());
        let dict = &data[dict_start..dict_end];
        let ow = parse_pdf_int_key(dict, b"/Width ").unwrap_or(0) as usize;
        let oh = parse_pdf_int_key(dict, b"/Height ").unwrap_or(0) as usize;
        let is_gray = find_subslice(dict, b"DeviceGray").is_some();
        let is_flate = find_subslice(dict, b"FlateDecode").is_some();
        let bpp = if is_gray { 1usize } else { 3usize };

        if ow > 0 && oh > 0 && ow <= 2048 && oh <= 2048 {
            if let Some(srel) = find_subslice(&data[hit..], b"stream") {
                let mut s = hit + srel + 6;
                if s < data.len() && data[s] == b'\r' { s += 1; }
                if s < data.len() && data[s] == b'\n' { s += 1; }
                if let Some(erel) = find_subslice(&data[s..], b"endstream") {
                    let raw_stream = &data[s..s + erel];
                    let expected = ow.saturating_mul(oh).saturating_mul(bpp);
                    let pixels: &[u8] = if is_flate && expected <= SCRATCH_OUT_CAP {
                        let out = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH_OUT) };
                        if let Some(n) = inflate_zlib(raw_stream, &mut out[..expected]) {
                            &out[..n]
                        } else {
                            &[]
                        }
                    } else if !is_flate {
                        raw_stream
                    } else {
                        &[]
                    };
                    if pixels.len() >= expected {
                        let (dw, dh) = fit_dims(ow as u32, oh as u32);
                        for dy in 0..dh {
                            let sy = (dy * oh) / dh;
                            for dx in 0..dw {
                                let sx = (dx * ow) / dw;
                                let p = (sy * ow + sx) * bpp;
                                out_argb[dy * dw + dx] = if bpp == 1 {
                                    let g = pixels[p] as u32;
                                    0xFF00_0000 | (g << 16) | (g << 8) | g
                                } else {
                                    0xFF00_0000 | ((pixels[p] as u32) << 16) | ((pixels[p + 1] as u32) << 8) | (pixels[p + 2] as u32)
                                };
                            }
                        }
                        return DecodedImage {
                            width: dw,
                            height: dh,
                            orig_w: ow as u32,
                            orig_h: oh as u32,
                            format: "Embedded Image",
                            has_pixels: true,
                        };
                    }
                }
            }
        }
        pos = hit + 15;
    }
    DecodedImage::EMPTY
}

fn parse_pdf_int_key(dict: &[u8], key: &[u8]) -> Option<u32> {
    let idx = find_subslice(dict, key)?;
    let mut i = idx + key.len();
    while i < dict.len() && dict[i] == b' ' { i += 1; }
    let start = i;
    let mut val = 0u32;
    while i < dict.len() && dict[i].is_ascii_digit() {
        val = val.saturating_mul(10).saturating_add((dict[i] - b'0') as u32);
        i += 1;
    }
    if i > start { Some(val) } else { None }
}

/// Parse a PPTX ZIP into individual slides (`SlideDeck`) and decode any embedded slide image.
pub fn parse_pptx_deck(data: &[u8], deck: &mut SlideDeck, out_argb: &mut [u32; MAX_IMG_PIXELS]) -> DecodedImage {
    deck.clear();
    let mut slide_img = DecodedImage::EMPTY;
    if data.len() < 30 || &data[0..4] != b"PK\x03\x04" {
        return slide_img;
    }
    let out = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH_OUT) };
    let mut off = 0usize;
    while off + 30 <= data.len() {
        if &data[off..off + 4] != b"PK\x03\x04" { break; }
        let comp = le_u16(data, off + 8);
        let comp_sz = le_u32(data, off + 18) as usize;
        let name_len = le_u16(data, off + 26) as usize;
        let extra_len = le_u16(data, off + 28) as usize;
        let nstart = off + 30;
        let dstart = nstart + name_len + extra_len;
        if dstart > data.len() { break; }
        let pend = dstart.saturating_add(comp_sz).min(data.len());
        let name = core::str::from_utf8(&data[nstart..nstart + name_len]).unwrap_or("");

        if name.starts_with("ppt/slides/slide") && name.ends_with(".xml") && deck.count < MAX_SLIDES {
            let sidx = deck.count;
            let xml_slice: &[u8] = if comp == 0 {
                &data[dstart..pend]
            } else if comp == 8 {
                if let Some(n) = inflate_raw(&data[dstart..pend], out) { &out[..n] } else { &[] }
            } else { &[] };
            extract_xml_to_slide(xml_slice, &mut deck.slides[sidx]);
            deck.count += 1;
        } else if !slide_img.has_pixels && name.starts_with("ppt/media/") {
            let media_slice: &[u8] = if comp == 0 {
                &data[dstart..pend]
            } else if comp == 8 {
                if let Some(n) = inflate_raw(&data[dstart..pend], out) { &out[..n] } else { &[] }
            } else { &[] };
            if !media_slice.is_empty() {
                slide_img = decode_image(media_slice, out_argb);
            }
        }

        off = pend;
        if comp_sz == 0 && name_len == 0 { break; }
    }
    slide_img
}

fn extract_xml_to_slide(xml: &[u8], slide: &mut Slide) {
    let mut i = 0usize;
    while i < xml.len() && slide.count < 10 {
        if xml[i] == b'>' {
            let start = i + 1;
            let mut end = start;
            while end < xml.len() && xml[end] != b'<' { end += 1; }
            if end > start {
                if let Ok(s) = core::str::from_utf8(&xml[start..end]) {
                    let t = s.trim();
                    if !t.is_empty() { slide.push_line(t); }
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
}

pub fn decode_wav(data: &[u8]) -> DecodedWav {
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return DecodedWav::EMPTY;
    }
    let mut off = 12usize;
    let mut sr = 44100u32;
    let mut ch = 2u16;
    let mut bps = 16u16;
    let mut data_off = 0usize;
    let mut data_len = 0usize;

    while off + 8 <= data.len() {
        let id = &data[off..off + 4];
        let sz = le_u32(data, off + 4) as usize;
        off += 8;
        if id == b"fmt " && off + 16 <= data.len() {
            ch = le_u16(data, off + 2);
            sr = le_u32(data, off + 4);
            bps = le_u16(data, off + 14);
        } else if id == b"data" {
            data_off = off;
            data_len = sz.min(data.len().saturating_sub(off));
            break;
        }
        off = off.saturating_add(sz + (sz & 1));
    }
    if data_len == 0 || sr == 0 || ch == 0 { return DecodedWav::EMPTY; }
    let bytes_per_sec = sr.saturating_mul(ch as u32).saturating_mul((bps / 8).max(1) as u32).max(1);
    let dur = (data_len as u32) / bytes_per_sec;

    let mut peaks = [16u8; 24];
    let step = (data_len / 24).max(2);
    for b in 0..24 {
        let start = data_off + b * step;
        let end = (start + step).min(data_off + data_len);
        let mut max_amp = 0u32;
        if bps == 16 {
            let mut p = start;
            while p + 1 < end {
                let s = i16::from_le_bytes([data[p], data[p + 1]]).unsigned_abs() as u32;
                if s > max_amp { max_amp = s; }
                p += 64;
            }
            peaks[b] = ((max_amp * 100) / 32768).clamp(14, 100) as u8;
        } else {
            let mut p = start;
            while p < end {
                let s = (data[p] as i32 - 128).unsigned_abs();
                if s > max_amp { max_amp = s; }
                p += 32;
            }
            peaks[b] = ((max_amp * 100) / 128).clamp(14, 100) as u8;
        }
    }
    DecodedWav { valid: true, sample_rate: sr, channels: ch, bits_per_sample: bps, data_offset: data_off, data_len, duration_secs: dur, peaks }
}

pub fn parse_delimited_sheet(data: &[u8], delim: u8, grid: &mut SheetGrid) {
    grid.clear();
    grid.format_label = "Spreadsheet";
    let Ok(text) = core::str::from_utf8(data) else { return };
    for line in text.lines() {
        if grid.rows >= 14 { break; }
        let r = grid.rows;
        let mut col = 0usize;
        let mut ci = 0usize;
        let mut in_quotes = false;
        for b in line.bytes() {
            if b == b'"' { in_quotes = !in_quotes; continue; }
            if b == delim && !in_quotes {
                grid.lens[r][col] = ci as u8;
                col += 1;
                ci = 0;
                if col >= 5 { break; }
                continue;
            }
            if col < 5 && ci < 18 && (0x20..=0x7E).contains(&b) {
                grid.cells[r][col][ci] = b;
                ci += 1;
            }
        }
        if col < 5 { grid.lens[r][col] = ci as u8; }
        grid.rows += 1;
    }
}

pub fn parse_xlsx_sheet(data: &[u8], grid: &mut SheetGrid) {
    grid.clear();
    grid.format_label = "Excel Spreadsheet";
    if data.len() < 30 || &data[0..4] != b"PK\x03\x04" { return; }
    let out = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH_OUT) };
    let mut off = 0usize;
    let mut row = 0usize;
    let mut col = 0usize;
    while off + 30 <= data.len() && row < 14 {
        if &data[off..off + 4] != b"PK\x03\x04" { break; }
        let comp = le_u16(data, off + 8);
        let comp_sz = le_u32(data, off + 18) as usize;
        let name_len = le_u16(data, off + 26) as usize;
        let extra_len = le_u16(data, off + 28) as usize;
        let nstart = off + 30;
        let dstart = nstart + name_len + extra_len;
        if dstart > data.len() { break; }
        let pend = dstart.saturating_add(comp_sz).min(data.len());
        let name = core::str::from_utf8(&data[nstart..nstart + name_len]).unwrap_or("");
        if name == "xl/sharedStrings.xml" || name == "xl/worksheets/sheet1.xml" {
            let xml_slice: &[u8] = if comp == 0 {
                &data[dstart..pend]
            } else if comp == 8 {
                if let Some(n) = inflate_raw(&data[dstart..pend], out) { &out[..n] } else { &[] }
            } else { &[] };
            let mut i = 0usize;
            while i < xml_slice.len() && row < 14 {
                if xml_slice[i] == b'>' {
                    let s = i + 1;
                    let mut e = s;
                    while e < xml_slice.len() && xml_slice[e] != b'<' { e += 1; }
                    if e > s {
                        if let Ok(txt) = core::str::from_utf8(&xml_slice[s..e]) {
                            let t = txt.trim();
                            if !t.is_empty() {
                                grid.set_cell(row, col, t);
                                col += 1;
                                if col >= 5 { col = 0; row += 1; }
                            }
                        }
                    }
                    i = e;
                } else { i += 1; }
            }
        }
        off = pend;
        if comp_sz == 0 && name_len == 0 { break; }
    }
}

pub fn parse_document(data: &[u8], ext: &str, doc: &mut TextDoc) {
    doc.clear();
    if data.len() >= 5 && &data[0..5] == b"%PDF-" {
        doc.format_label = "PDF Document";
        doc.pages = count_subslice(data, b"/Type /Page").max(1) as u16;
        extract_pdf_text(data, doc);
        if doc.count < 8 {
            let out = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH_OUT) };
            let mut i = 0usize;
            while i + 10 < data.len() && doc.count < 40 {
                if &data[i..i + 6] == b"stream" {
                    let mut s = i + 6;
                    if s < data.len() && data[s] == b'\r' { s += 1; }
                    if s < data.len() && data[s] == b'\n' { s += 1; }
                    if let Some(rel_end) = find_subslice(&data[s..], b"endstream") {
                        if let Some(n) = inflate_zlib(&data[s..s + rel_end], out) {
                            extract_pdf_text(&out[..n], doc);
                        }
                        i = s + rel_end + 9;
                        continue;
                    }
                }
                i += 1;
            }
        }
        return;
    }

    if data.len() >= 30 && &data[0..4] == b"PK\x03\x04" {
        doc.format_label = "Word Document";
        let out = unsafe { &mut *core::ptr::addr_of_mut!(SCRATCH_OUT) };
        let mut off = 0usize;
        while off + 30 <= data.len() && doc.count < 48 {
            if &data[off..off + 4] != b"PK\x03\x04" { break; }
            let comp = le_u16(data, off + 8);
            let comp_sz = le_u32(data, off + 18) as usize;
            let name_len = le_u16(data, off + 26) as usize;
            let extra_len = le_u16(data, off + 28) as usize;
            let nstart = off + 30;
            let dstart = nstart + name_len + extra_len;
            if dstart > data.len() { break; }
            let pend = dstart.saturating_add(comp_sz).min(data.len());
            let name = core::str::from_utf8(&data[nstart..nstart + name_len]).unwrap_or("");
            if name == "word/document.xml" {
                if comp == 0 {
                    extract_xml_text(&data[dstart..pend], doc);
                } else if comp == 8 {
                    if let Some(n) = inflate_raw(&data[dstart..pend], out) {
                        extract_xml_text(&out[..n], doc);
                    }
                }
            }
            off = pend;
            if comp_sz == 0 && name_len == 0 { break; }
        }
        doc.pages = ((doc.count / 15) + 1) as u16;
        return;
    }

    doc.format_label = if ext.eq_ignore_ascii_case("md") {
        "Markdown"
    } else if ext.eq_ignore_ascii_case("rtf") {
        "Rich Text Document"
    } else {
        "Text Document"
    };
    if let Ok(text) = core::str::from_utf8(data) {
        for line in text.lines() {
            if doc.count >= 48 { break; }
            doc.push_line(line);
        }
        doc.pages = ((doc.count / 15) + 1) as u16;
    }
}

fn extract_pdf_text(data: &[u8], doc: &mut TextDoc) {
    let mut i = 0usize;
    while i + 4 < data.len() && doc.count < 48 {
        if data[i] == b'(' {
            let start = i + 1;
            let mut end = start;
            while end < data.len() && data[end] != b')' && end - start < 72 { end += 1; }
            if end + 3 < data.len() && (data[end + 1..end + 4].starts_with(b"Tj") || data[end + 1..end + 4].starts_with(b" Tj")) {
                if let Ok(s) = core::str::from_utf8(&data[start..end]) {
                    let t = s.trim();
                    if !t.is_empty() { doc.push_line(t); }
                }
            }
            i = end + 1;
        } else { i += 1; }
    }
}

fn extract_xml_text(xml: &[u8], doc: &mut TextDoc) {
    let mut i = 0usize;
    while i < xml.len() && doc.count < 48 {
        if xml[i] == b'>' {
            let start = i + 1;
            let mut end = start;
            while end < xml.len() && xml[end] != b'<' { end += 1; }
            if end > start {
                if let Ok(s) = core::str::from_utf8(&xml[start..end]) {
                    let t = s.trim();
                    if !t.is_empty() { doc.push_line(t); }
                }
            }
            i = end;
        } else { i += 1; }
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() { return None; }
    for i in 0..=(haystack.len() - needle.len()) {
        if &haystack[i..i + needle.len()] == needle { return Some(i); }
    }
    None
}

fn count_subslice(haystack: &[u8], needle: &[u8]) -> usize {
    if needle.is_empty() || haystack.len() < needle.len() { return 0; }
    let mut count = 0;
    let mut i = 0;
    while i + needle.len() <= haystack.len() {
        if &haystack[i..i + needle.len()] == needle {
            count += 1;
            i += needle.len();
        } else { i += 1; }
    }
    count
}

pub fn inspect_video(data: &[u8]) -> VideoInfo {
    let mut info = VideoInfo::EMPTY;
    if data.len() >= 12 && &data[4..8] == b"ftyp" {
        info.container = "MP4 Video";
        info.brand[..4].copy_from_slice(&data[8..12]);
        info.brand_len = 4;
    } else if data.len() >= 4 && data[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        info.container = "MKV / WebM Video";
    } else if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"AVI " {
        info.container = "AVI Video";
    } else if data.len() >= 4 && &data[0..4] == b"OggS" {
        info.container = "Ogg Video";
    }
    info
}
