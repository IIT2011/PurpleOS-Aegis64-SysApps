//! Shared Ring-3 UI toolkit for native Purple OS `.apapplication` binaries.
//!
//! Provides ARGB8888 frosted-glass canvas primitives, alpha-blended rounded
//! rectangles, 8x16 bitmap text, Lucide 18x18 icon blitting, and typed
//! wrappers for the Aegis64 shell and preference syscalls.

#![no_std]


use core::ffi::CStr;
use purple_application_api::{self as api, StartupRecord};

#[cfg(all(target_os = "none", target_arch = "x86_64"))]
#[global_allocator]
static HEAP: api::heap::KernelHeap = api::heap::KernelHeap::new();

const FONT_CELL_W: usize = 12;
const FONT_CELL_H: usize = 16;
const FONT_GLYPHS: usize = 95;
const FONT_SIZE: usize = FONT_GLYPHS + FONT_GLYPHS * FONT_CELL_W * FONT_CELL_H;

const INTER_REGULAR: &[u8; FONT_SIZE] = include_bytes!("../assets/inter_regular.font");
const INTER_BOLD: &[u8; FONT_SIZE] = include_bytes!("../assets/inter_bold.font");
const MONO_REGULAR: &[u8; FONT_SIZE] = include_bytes!("../assets/mono_regular.font");
const MONO_BOLD: &[u8; FONT_SIZE] = include_bytes!("../assets/mono_bold.font");

pub fn text_width(text: &str, bold: bool) -> i32 {
    let atlas = if bold { INTER_BOLD } else { INTER_REGULAR };
    let mut w = 0i32;
    for b in text.bytes() {
        let idx = if (0x20..=0x7E).contains(&b) { (b - 0x20) as usize } else { 0 };
        w += atlas[idx] as i32;
    }
    w
}

pub const SYS_SHELL_COMMAND: u64 = 0x110a;
pub const SYS_SHELL_PROMPT: u64 = 0x110b;
pub const SYS_PREFERENCE_GET: u64 = 0x110e;
pub const SYS_PREFERENCE_SET: u64 = 0x110f;
pub const SYS_CLIPBOARD_PUSH: u64 = 0x1111;
pub const SYS_CLIPBOARD_GET: u64 = 0x1112;
pub const SYS_MONITOR_SNAPSHOT: u64 = 0x1119;
pub const SYS_APP_MENU_EXPORT: u64 = 0x1121;
pub const SYS_FILE_PICKER: u64 = 0x1122;
pub const SYS_CLIPBOARD_TYPED: u64 = 0x1123;
pub const SYS_AUDIO_PCM: u64 = 0x1124;
pub const EVENT_MENU_ACTION: u32 = 7;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MonitorTaskEntry {
    pub id: u32,
    pub ppid: u32,
    pub state: u8,
    pub priority: u8,
    pub is_user: u8,
    pub is_native: u8,
    pub cpu_id: u8,
    pub name_len: u8,
    pub cgroup_id: u16,
    pub cpu_ticks: u64,
    pub mem_kib: u32,
    pub _pad: u32,
    pub name: [u8; 32],
}

impl MonitorTaskEntry {
    pub const EMPTY: Self = Self {
        id: 0,
        ppid: 0,
        state: 0,
        priority: 0,
        is_user: 0,
        is_native: 0,
        cpu_id: 0,
        name_len: 0,
        cgroup_id: 0,
        cpu_ticks: 0,
        mem_kib: 0,
        _pad: 0,
        name: [0; 32],
    };

    pub fn name_str(&self) -> &str {
        let len = (self.name_len as usize).min(32);
        core::str::from_utf8(&self.name[..len]).unwrap_or("task")
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MonitorSnapshot {
    pub ticks: u64,
    pub online_cpus: u32,
    pub sched_policy: u8,
    pub gpu_3d_active: u8,
    pub disk_mounted: u8,
    pub cpu_brand_len: u8,
    pub total_ram_kib: u64,
    pub free_ram_kib: u64,
    pub used_ram_kib: u64,
    pub heap_used_bytes: u64,
    pub heap_total_bytes: u64,
    pub zram_saved_kib: u64,
    pub zram_pages: u32,
    pub task_count: u16,
    pub refresh_hz: u16,
    pub cpu_brand: [u8; 48],
    pub core_kinds: [u8; 16],
    pub core_busy_ticks: [u64; 16],
    pub tasks: [MonitorTaskEntry; 32],
}

impl MonitorSnapshot {
    pub const EMPTY: Self = Self {
        ticks: 0,
        online_cpus: 1,
        sched_policy: 0,
        gpu_3d_active: 0,
        disk_mounted: 0,
        cpu_brand_len: 0,
        total_ram_kib: 0,
        free_ram_kib: 0,
        used_ram_kib: 0,
        heap_used_bytes: 0,
        heap_total_bytes: 0,
        zram_saved_kib: 0,
        zram_pages: 0,
        task_count: 0,
        refresh_hz: 100,
        cpu_brand: [0; 48],
        core_kinds: [0; 16],
        core_busy_ticks: [0; 16],
        tasks: [MonitorTaskEntry::EMPTY; 32],
    };
}


/// Export this native app's dynamic Global Application Bar menu schema to the compositor.
/// Passing an empty string clears/hides this window's menus from the global bar.
pub fn export_app_menus(window: u64, spec: &str) -> Result<(), i64> {
    let res = syscall3(SYS_APP_MENU_EXPORT, window, spec.as_ptr() as u64, spec.len() as u64);
    if res < 0 { Err(res) } else { Ok(()) }
}

/// Push a NUL-terminated UTF-8 string (<= 256 bytes) to the desktop clipboard.
pub fn clipboard_push(text: &str) -> Result<(), i64> {
    let mut buf = [0u8; 257];
    let n = text.len().min(256);
    buf[..n].copy_from_slice(&text.as_bytes()[..n]);
    buf[n] = 0;
    let res = syscall3(SYS_CLIPBOARD_PUSH, buf.as_ptr() as u64, 0, 0);
    if res < 0 { Err(res) } else { Ok(()) }
}

/// Fetch clipboard entry `index` (0 = most recent) into `out` (max 256 bytes).
pub fn clipboard_get(index: usize, out: &mut [u8]) -> Result<usize, i64> {
    let cap = out.len().min(256);
    let res = syscall3(SYS_CLIPBOARD_GET, index as u64, out.as_mut_ptr() as u64, cap as u64);
    if res < 0 { Err(res) } else { Ok((res as usize).min(cap)) }
}

/// Populate `out` with a live kernel `MonitorSnapshot` via `SYS_MONITOR_SNAPSHOT`.
pub fn monitor_snapshot(out: &mut MonitorSnapshot) -> Result<(), i64> {
    let res = syscall3(
        SYS_MONITOR_SNAPSHOT,
        out as *mut MonitorSnapshot as u64,
        core::mem::size_of::<MonitorSnapshot>() as u64,
        0,
    );
    if res < 0 { Err(res) } else { Ok(()) }
}

/// Reallocate an ARGB8888 framebuffer on `event::RESIZE`.
pub fn resize_framebuffer(old: &'static mut [u8], new_w: usize, new_h: usize) -> &'static mut [u8] {
    let _ = api::free(old.as_mut_ptr());
    alloc_framebuffer(new_w.max(80), new_h.max(80))
}


/// Raw 3-argument syscall helper for `x86_64-unknown-none`.
#[cfg(all(target_os = "none", target_arch = "x86_64"))]
#[inline(always)]
pub fn syscall3(num: u64, a: u64, b: u64, c: u64) -> i64 {
    let ret: i64;
    unsafe {
        core::arch::asm!(
            "syscall",
            inlateout("rax") num => ret,
            in("rdi") a,
            in("rsi") b,
            in("rdx") c,
            out("rcx") _,
            out("r11") _,
            options(nostack),
        );
    }
    ret
}

#[cfg(not(all(target_os = "none", target_arch = "x86_64")))]
pub fn syscall3(_num: u64, _a: u64, _b: u64, _c: u64) -> i64 {
    -38
}

/// Execute an AegisShell command via `SYS_SHELL_COMMAND (0x110a)`.
/// `out` must be at least 8192 bytes (kernel `CAPTURE_LIMIT`).
pub fn shell_command(cmd: &str, out: &mut [u8]) -> Result<usize, i64> {
    let raw = cmd.as_bytes();
    let res = syscall3(
        SYS_SHELL_COMMAND,
        raw.as_ptr() as u64,
        raw.len() as u64,
        out.as_mut_ptr() as u64,
    );
    if res < 0 {
        Err(res)
    } else {
        Ok((res as usize).min(out.len()))
    }
}

/// Fetch the current AegisShell prompt via `SYS_SHELL_PROMPT (0x110b)`.
pub fn shell_prompt(out: &mut [u8]) -> Result<usize, i64> {
    let res = syscall3(
        SYS_SHELL_PROMPT,
        out.as_mut_ptr() as u64,
        out.len() as u64,
        0,
    );
    if res < 0 {
        Err(res)
    } else {
        Ok((res as usize).min(out.len()))
    }
}

/// Read a system preference string via `SYS_PREFERENCE_GET (0x110e)`.
pub fn preference_get(key: &CStr, out: &mut [u8]) -> Result<usize, i64> {
    let res = syscall3(
        SYS_PREFERENCE_GET,
        key.as_ptr() as u64,
        out.as_mut_ptr() as u64,
        out.len() as u64,
    );
    if res < 0 {
        Err(res)
    } else {
        Ok((res as usize).min(out.len()))
    }
}

/// Write a system preference string via `SYS_PREFERENCE_SET (0x110f)`.
pub fn preference_set(key: &CStr, value: &CStr) -> Result<(), i64> {
    let res = syscall3(
        SYS_PREFERENCE_SET,
        key.as_ptr() as u64,
        value.as_ptr() as u64,
        0,
    );
    if res < 0 {
        Err(res)
    } else {
        Ok(())
    }
}

/// Acquire the initial window from the kernel startup record (or create one
/// as a fallback) and enable live frosted-glass composition.
pub fn init_glass_window(title: &CStr, fallback_w: u64, fallback_h: u64) -> (u64, usize, usize) {
    let _ = api::abi_version();
    let (mut win, mut w, mut h) = (0u64, fallback_w, fallback_h);
    if let Ok(addr) = api::startup_record_addr() {
        if addr > 0 {
            let rec = unsafe { &*(addr as *const StartupRecord) };
            win = rec.window;
            if rec.width > 0 {
                w = rec.width;
            }
            if rec.height > 0 {
                h = rec.height;
            }
        }
    }
    if win == 0 {
        match api::create_window(title, w, h) {
            Ok(handle) => {
                win = handle;
                if let Ok((cw, ch)) = api::window_size(win) {
                    if cw > 0 {
                        w = cw as u64;
                    }
                    if ch > 0 {
                        h = ch as u64;
                    }
                }
            }
            Err(_) => api::exit_process(1),
        }
    }
    let _ = api::set_glass(win, true);
    (win, w as usize, h as usize)
}

/// Allocate an ARGB8888 frame buffer via `SYS_MEMORY_MAP`.
pub fn alloc_framebuffer(w: usize, h: usize) -> &'static mut [u8] {
    let bytes = w.saturating_mul(h).saturating_mul(4);
    match api::alloc(bytes as u64) {
        Ok(ptr) if !ptr.is_null() => unsafe { core::slice::from_raw_parts_mut(ptr, bytes) },
        _ => api::exit_process(1),
    }
}

/// Simple rectangle helper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// ARGB8888 software canvas for Ring-3 glass applications.
pub struct Canvas<'a> {
    pub pixels: &'a mut [u8],
    pub width: usize,
    pub height: usize,
}

impl<'a> Canvas<'a> {
    pub fn new(pixels: &'a mut [u8], width: usize, height: usize) -> Self {
        Self {
            pixels,
            width,
            height,
        }
    }

    /// Clear the entire buffer to `argb` (e.g. translucent obsidian tint so the
    /// compositor's live smooth frosted blur shines through).
    pub fn clear(&mut self, argb: u32) {
        api::framebuffer::fill_solid(self.pixels, argb);
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, argb: u32) {
        if x < 0 || y < 0 {
            return;
        }
        let ux = x as usize;
        let uy = y as usize;
        if ux >= self.width || uy >= self.height {
            return;
        }
        let sa = (argb >> 24) & 0xFF;
        if sa == 0 {
            return;
        }
        let off = (uy * self.width + ux) * 4;
        if sa == 255 {
            self.pixels[off..off + 4].copy_from_slice(&argb.to_le_bytes());
            return;
        }
        let dst = u32::from_le_bytes([
            self.pixels[off],
            self.pixels[off + 1],
            self.pixels[off + 2],
            self.pixels[off + 3],
        ]);
        let da = (dst >> 24) & 0xFF;
        let inv = 255 - sa;
        let da_inv = (da * inv + 127) / 255;
        let out_a = (sa + da_inv).min(255);
        if out_a == 0 {
            return;
        }
        let sr = (argb >> 16) & 0xFF;
        let sg = (argb >> 8) & 0xFF;
        let sb = argb & 0xFF;
        let dr = (dst >> 16) & 0xFF;
        let dg = (dst >> 8) & 0xFF;
        let db = dst & 0xFF;
        let r = ((sr * sa + dr * da_inv + out_a / 2) / out_a).min(255);
        let g = ((sg * sa + dg * da_inv + out_a / 2) / out_a).min(255);
        let b = ((sb * sa + db * da_inv + out_a / 2) / out_a).min(255);
        let out = (out_a << 24) | (r << 16) | (g << 8) | b;
        self.pixels[off..off + 4].copy_from_slice(&out.to_le_bytes());
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, argb: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.width as i32);
        let y1 = (y + h).min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let sa = (argb >> 24) & 0xFF;
        if sa == 255 {
            api::framebuffer::fill_rect(
                self.pixels,
                self.width * 4,
                x0 as usize,
                y0 as usize,
                (x1 - x0) as usize,
                (y1 - y0) as usize,
                argb,
            );
            return;
        }
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend_pixel(px, py, argb);
            }
        }
    }

    pub fn fill_rounded_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, argb: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let rad = r.min(w / 2).min(h / 2).max(0);
        let r2 = rad * rad;
        for dy in 0..h {
            let py = y + dy;
            if py < 0 || py >= self.height as i32 {
                continue;
            }
            let inset = if dy < rad {
                let ry = rad - 1 - dy;
                let mut k = rad;
                while k > 0 && (k - 1) * (k - 1) + ry * ry > r2 {
                    k -= 1;
                }
                rad - k
            } else if dy >= h - rad {
                let ry = dy - (h - rad);
                let mut k = rad;
                while k > 0 && (k - 1) * (k - 1) + ry * ry > r2 {
                    k -= 1;
                }
                rad - k
            } else {
                0
            };
            let rx0 = (x + inset).max(0);
            let rx1 = (x + w - inset).min(self.width as i32);
            for px in rx0..rx1 {
                self.blend_pixel(px, py, argb);
            }
        }
    }

    pub fn stroke_rounded_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, argb: u32) {
        if w <= 1 || h <= 1 {
            return;
        }
        let rad = r.min(w / 2).min(h / 2).max(0);
        if rad == 0 {
            self.fill_rect(x, y, w, 1, argb);
            self.fill_rect(x, y + h - 1, w, 1, argb);
            self.fill_rect(x, y + 1, 1, h - 2, argb);
            self.fill_rect(x + w - 1, y + 1, 1, h - 2, argb);
            return;
        }
        let base_a = (argb >> 24) & 0xFF;
        let rgb = argb & 0x00FF_FFFF;
        // Straight segments
        self.fill_rect(x + rad, y, w - rad * 2, 1, argb);
        self.fill_rect(x + rad, y + h - 1, w - rad * 2, 1, argb);
        self.fill_rect(x, y + rad, 1, h - rad * 2, argb);
        self.fill_rect(x + w - 1, y + rad, 1, h - rad * 2, argb);
        // Smooth anti-aliased corner arcs (1px stroke ring)
        let r_out = rad * 4;
        let r_in = (rad - 1).max(0) * 4;
        let r_out2 = r_out * r_out;
        let r_in2 = r_in * r_in;
        let corners = [
            (x, y, rad * 4 - 2, rad * 4 - 2),
            (x + w - rad, y, 2, rad * 4 - 2),
            (x, y + h - rad, rad * 4 - 2, 2),
            (x + w - rad, y + h - rad, 2, 2),
        ];
        for (bx, by, cx, cy) in corners {
            for ly in 0..rad {
                for lx in 0..rad {
                    let mut hits = 0u32;
                    for sy in 0..4 {
                        for sx in 0..4 {
                            let dx = lx * 4 + sx - cx;
                            let dy = ly * 4 + sy - cy;
                            let d2 = dx * dx + dy * dy;
                            if d2 <= r_out2 && d2 >= r_in2 {
                                hits += 1;
                            }
                        }
                    }
                    if hits > 0 {
                        let a = (base_a * hits + 8) / 16;
                        if a > 0 {
                            self.blend_pixel(bx + lx, by + ly, (a << 24) | rgb);
                        }
                    }
                }
            }
        }
    }

    pub fn draw_hline(&mut self, x: i32, y: i32, w: i32, argb: u32) {
        self.fill_rect(x, y, w, 1, argb);
    }

    pub fn draw_vline(&mut self, x: i32, y: i32, h: i32, argb: u32) {
        self.fill_rect(x, y, 1, h, argb);
    }

    fn draw_glyph_from(&mut self, atlas: &[u8; FONT_SIZE], x: i32, y: i32, ch: u8, color: u32) -> i32 {
        let idx = if (0x20..=0x7E).contains(&ch) { (ch - 0x20) as usize } else { 0 };
        let adv = atlas[idx] as i32;
        let rgb = color & 0x00FF_FFFF;
        let alpha_scale = if (color >> 24) == 0 { 255 } else { (color >> 24) & 0xFF };
        let base = FONT_GLYPHS + idx * FONT_CELL_W * FONT_CELL_H;
        for row in 0..FONT_CELL_H {
            let py = y + row as i32;
            let row_off = base + row * FONT_CELL_W;
            for col in 0..FONT_CELL_W {
                let cov = atlas[row_off + col] as u32;
                if cov > 0 {
                    let a = (cov * alpha_scale + 127) / 255;
                    self.blend_pixel(x + col as i32, py, (a << 24) | rgb);
                }
            }
        }
        adv
    }

    /// Draw proportional anti-aliased Inter text.
    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, color: u32, bold: bool) {
        let atlas = if bold { INTER_BOLD } else { INTER_REGULAR };
        let mut cx = x;
        for b in text.bytes() {
            cx += self.draw_glyph_from(atlas, cx, y, b, color);
        }
    }

    /// Draw proportional anti-aliased Inter text clipped to `max_px`.
    pub fn draw_text_clipped(&mut self, x: i32, y: i32, text: &str, max_px: i32, color: u32, bold: bool) {
        let atlas = if bold { INTER_BOLD } else { INTER_REGULAR };
        let limit = x + max_px.max(0);
        let mut cx = x;
        for b in text.bytes() {
            let idx = if (0x20..=0x7E).contains(&b) { (b - 0x20) as usize } else { 0 };
            let adv = atlas[idx] as i32;
            if cx + adv > limit {
                break;
            }
            cx += self.draw_glyph_from(atlas, cx, y, b, color);
        }
    }

    /// Draw anti-aliased Noto Sans Mono text (8px cell advance).
    pub fn draw_mono(&mut self, x: i32, y: i32, text: &str, color: u32, bold: bool) {
        let atlas = if bold { MONO_BOLD } else { MONO_REGULAR };
        let mut cx = x;
        for b in text.bytes() {
            cx += self.draw_glyph_from(atlas, cx, y, b, color);
        }
    }

    /// Draw anti-aliased Noto Sans Mono text clipped to `max_px`.
    pub fn draw_mono_clipped(&mut self, x: i32, y: i32, text: &str, max_px: i32, color: u32, bold: bool) {
        let atlas = if bold { MONO_BOLD } else { MONO_REGULAR };
        let limit = x + max_px.max(0);
        let mut cx = x;
        for b in text.bytes() {
            if cx + 8 > limit {
                break;
            }
            cx += self.draw_glyph_from(atlas, cx, y, b, color);
        }
    }

    /// Blit an 18x18 Lucide alpha mask icon from a packed `.alpha` atlas.
    pub fn draw_lucide_18(&mut self, atlas: &[u8], index: usize, x: i32, y: i32, rgb: u32) {
        let stride = 18 * 18;
        let start = index * stride;
        if start + stride > atlas.len() {
            return;
        }
        let mask = &atlas[start..start + stride];
        let base_rgb = rgb & 0x00FF_FFFF;
        for row in 0..18 {
            for col in 0..18 {
                let a = mask[row * 18 + col] as u32;
                if a > 0 {
                    self.blend_pixel(x + col as i32, y + row as i32, (a << 24) | base_rgb);
                }
            }
        }
    }

    /// Blit a raw RGB24 thumbnail (for Settings wallpaper previews).
    pub fn draw_rgb24(&mut self, rgb: &[u8], img_w: usize, img_h: usize, x: i32, y: i32) {
        if rgb.len() < img_w * img_h * 3 {
            return;
        }
        for row in 0..img_h {
            let py = y + row as i32;
            if py < 0 || py >= self.height as i32 {
                continue;
            }
            for col in 0..img_w {
                let px = x + col as i32;
                if px < 0 || px >= self.width as i32 {
                    continue;
                }
                let off = (row * img_w + col) * 3;
                let argb = 0xFF00_0000
                    | ((rgb[off] as u32) << 16)
                    | ((rgb[off + 1] as u32) << 8)
                    | (rgb[off + 2] as u32);
                self.blend_pixel(px, py, argb);
            }
        }
    }

    /// Blit an ARGB8888 image scaled into `(dx, dy, dw, dh)` with 0/90/180/270-degree rotation.
    pub fn blit_argb_scaled_rotated(
        &mut self,
        src: &[u32],
        sw: usize,
        sh: usize,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
        rot_deg: u16,
    ) {
        if sw == 0 || sh == 0 || dw <= 0 || dh <= 0 || src.len() < sw * sh {
            return;
        }
        let rot = (rot_deg / 90) % 4;
        for py in 0..dh {
            let cy = dy + py;
            if cy < 0 || cy >= self.height as i32 {
                continue;
            }
            for px in 0..dw {
                let cx = dx + px;
                if cx < 0 || cx >= self.width as i32 {
                    continue;
                }
                let (sx, sy) = match rot {
                    1 => {
                        let u = (py as usize * sw) / (dh as usize);
                        let v = sh.saturating_sub(1).saturating_sub((px as usize * sh) / (dw as usize));
                        (u.min(sw - 1), v.min(sh - 1))
                    }
                    2 => {
                        let u = sw.saturating_sub(1).saturating_sub((px as usize * sw) / (dw as usize));
                        let v = sh.saturating_sub(1).saturating_sub((py as usize * sh) / (dh as usize));
                        (u.min(sw - 1), v.min(sh - 1))
                    }
                    3 => {
                        let u = sw.saturating_sub(1).saturating_sub((py as usize * sw) / (dh as usize));
                        let v = (px as usize * sh) / (dw as usize);
                        (u.min(sw - 1), v.min(sh - 1))
                    }
                    _ => {
                        let u = (px as usize * sw) / (dw as usize);
                        let v = (py as usize * sh) / (dh as usize);
                        (u.min(sw - 1), v.min(sh - 1))
                    }
                };
                self.blend_pixel(cx, cy, src[sy * sw + sx]);
            }
        }
    }
}


/// Format an unsigned integer into `buf` and return the formatted `&str`.
pub fn fmt_u64<'a>(mut n: u64, buf: &'a mut [u8; 24]) -> &'a str {
    if n == 0 {
        buf[0] = b'0';
        return core::str::from_utf8(&buf[..1]).unwrap_or("0");
    }
    let mut i = 24;
    while n > 0 && i > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    core::str::from_utf8(&buf[i..]).unwrap_or("0")
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ClipboardKind {
    Text = 0,
    File = 1,
    Document = 2,
    Image = 3,
    Media = 4,
    Auto = 0xFF,
}

/// Push typed data into the kernel's separated clipboard (Text / File / Document / Image).
/// Passing `ClipboardKind::Auto` lets the kernel auto-classify paths & magic bytes.
pub fn clipboard_push_typed(kind: ClipboardKind, data: &[u8]) -> Result<u8, i64> {
    let a = ((kind as u64) << 32) | 0u64;
    let res = syscall3(SYS_CLIPBOARD_TYPED, a, data.as_ptr() as u64, data.len() as u64);
    if res < 0 { Err(res) } else { Ok((res & 0xFF) as u8) }
}

/// Retrieve typed clipboard data for a specific category (or `ClipboardKind::Auto` for latest).
/// Returns `(actual_kind_u8, bytes_written)`.
pub fn clipboard_get_typed(kind: ClipboardKind, out: &mut [u8]) -> Result<(u8, usize), i64> {
    let a = ((kind as u64) << 32) | 1u64;
    let res = syscall3(SYS_CLIPBOARD_TYPED, a, out.as_mut_ptr() as u64, out.len() as u64);
    if res < 0 {
        Err(res)
    } else {
        let k = ((res as u64) >> 32) as u8;
        let n = ((res as u64) & 0xFFFF_FFFF) as usize;
        Ok((k, n))
    }
}

/// Query which clipboard categories currently hold data: `(bitmask, latest_kind_u8)`.
pub fn clipboard_kinds_mask() -> (u8, u8) {
    let res = syscall3(SYS_CLIPBOARD_TYPED, 2, 0, 0);
    if res < 0 {
        (0, 0)
    } else {
        ((res & 0xFF) as u8, ((res >> 8) & 0xFF) as u8)
    }
}

/// Request a validated Open (`mode=0`) or Save (`mode=1`) path from the system File Picker.
pub fn file_picker(mode: u64, out: &mut [u8]) -> Result<usize, i64> {
    let res = syscall3(SYS_FILE_PICKER, mode, out.as_mut_ptr() as u64, out.len() as u64);
    if res < 0 { Err(res) } else { Ok(res as usize) }
}

/// Hand off a double-clicked media/document file path to the OS and launch Purple Viewer.
pub fn open_in_viewer(path: &str) -> Result<(), i64> {
    let res = syscall3(SYS_FILE_PICKER, 2, path.as_ptr() as u64, path.len() as u64);
    if res < 0 { Err(res) } else { Ok(()) }
}

/// Retrieve the pending file path handed off by Purple Files when launching Purple Viewer.
pub fn take_viewer_open_path(out: &mut [u8]) -> usize {
    let res = syscall3(SYS_FILE_PICKER, 3, out.as_mut_ptr() as u64, out.len() as u64);
    if res < 0 { 0 } else { (res as usize).min(out.len()) }
}

/// Read up to `out.len()` bytes from a VFS file using POSIX `SYS_OPEN`/`SYS_READ`/`SYS_CLOSE`.
pub fn read_vfs_file(path: &str, out: &mut [u8]) -> Result<usize, i64> {
    let bytes = path.as_bytes();
    if bytes.is_empty() || bytes.len() >= 255 {
        return Err(-22);
    }
    let mut path_z = [0u8; 256];
    path_z[..bytes.len()].copy_from_slice(bytes);
    path_z[bytes.len()] = 0;

    let fd = syscall3(2 /* SYS_OPEN */, path_z.as_ptr() as u64, 0 /* O_RDONLY */, 0);
    if fd < 0 {
        return Err(fd);
    }
    let mut total = 0usize;
    while total < out.len() {
        let chunk = (out.len() - total).min(4096);
        let n = syscall3(
            0, /* SYS_READ */
            fd as u64,
            unsafe { out.as_mut_ptr().add(total) } as u64,
            chunk as u64,
        );
        if n <= 0 {
            break;
        }
        total += n as usize;
        if (n as usize) < chunk {
            break;
        }
    }
    let _ = syscall3(3 /* SYS_CLOSE */, fd as u64, 0, 0);
    Ok(total)
}

/// Start the kernel hardware audio PCM stream (`SYS_AUDIO_PCM`).
pub fn audio_pcm_start() -> bool {
    syscall3(SYS_AUDIO_PCM, 0, 0, 0) > 0
}

/// Stop the kernel hardware audio PCM stream (`SYS_AUDIO_PCM`).
pub fn audio_pcm_stop() {
    let _ = syscall3(SYS_AUDIO_PCM, 1, 0, 0);
}

/// Submit a chunk of PCM audio bytes to the kernel audio driver.
pub fn audio_pcm_write(pcm: &[u8]) -> usize {
    if pcm.is_empty() {
        return 0;
    }
    let n = syscall3(SYS_AUDIO_PCM, 2, pcm.as_ptr() as u64, pcm.len().min(16384) as u64);
    if n < 0 { 0 } else { n as usize }
}

/// Query `(volume_0_100, hw_available, is_streaming)` from the kernel audio driver.
pub fn audio_status() -> (u8, bool, bool) {
    let v = syscall3(SYS_AUDIO_PCM, 3, 0, 0);
    if v < 0 {
        return (0, false, false);
    }
    ((v & 0xFF) as u8, ((v >> 8) & 1) != 0, ((v >> 16) & 1) != 0)
}
