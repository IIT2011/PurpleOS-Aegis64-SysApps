//! Native Ring-3 Purple System Monitor (`.apapplication`).
//!
//! Live telemetry dashboard for Purple OS Aegis64:
//! - Overview tab: Hybrid CPU topology (P-cores/threads + E-cores), live 32-core
//!   grid, Memory / Kernel Heap / ZRAM meters, and rolling activity sparkline.
//! - Processes tab: Live Ring-0 + Ring-3 process table (`SYS_MONITOR_SNAPSHOT`).
//! - Hardware tab: CPU brand, AegisFS v4 storage health, and subsystem status.

#![no_std]
#![no_main]

use core::ffi::CStr;
use core::panic::PanicInfo;
use purple_application_api::{self as api, event, EventRecord};
use purple_ui_kit::{
    alloc_framebuffer, fmt_u64, init_glass_window, monitor_snapshot, resize_framebuffer, Canvas,
    MonitorSnapshot, Rect,
};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    api::exit_process(1)
}

const TITLE: &[u8] = b"System Monitor\0";
const DEFAULT_W: u64 = 900;
const DEFAULT_H: u64 = 580;
const TOP_H: i32 = 48;
const HIST_LEN: usize = 48;

fn push_str(buf: &mut [u8], pos: usize, s: &str) -> usize {
    let bytes = s.as_bytes();
    let n = bytes.len().min(buf.len().saturating_sub(pos));
    buf[pos..pos + n].copy_from_slice(&bytes[..n]);
    pos + n
}

struct MonitorApp {
    snap: MonitorSnapshot,
    active_tab: usize, // 0 = Overview, 1 = Processes, 2 = Hardware
    ram_hist: [u8; HIST_LEN],
    cpu_hist: [u8; HIST_LEN],
    hist_idx: usize,
    prev_ticks: u64,
}

impl MonitorApp {
    const fn new() -> Self {
        Self {
            snap: MonitorSnapshot::EMPTY,
            active_tab: 0,
            ram_hist: [0; HIST_LEN],
            cpu_hist: [0; HIST_LEN],
            hist_idx: 0,
            prev_ticks: 0,
        }
    }

    fn refresh(&mut self) {
        let _ = monitor_snapshot(&mut self.snap);
        let ram_pct = if self.snap.total_ram_kib > 0 {
            ((self.snap.used_ram_kib * 100) / self.snap.total_ram_kib).min(100) as u8
        } else {
            0
        };
        let mut total_ticks = 0u64;
        let tc = (self.snap.task_count as usize).min(32);
        for i in 0..tc {
            total_ticks = total_ticks.saturating_add(self.snap.tasks[i].cpu_ticks);
        }
        let delta = total_ticks.saturating_sub(self.prev_ticks);
        self.prev_ticks = total_ticks;
        let cpu_pct = (delta.min(100)) as u8;
        self.ram_hist[self.hist_idx] = ram_pct;
        self.cpu_hist[self.hist_idx] = cpu_pct;
        self.hist_idx = (self.hist_idx + 1) % HIST_LEN;
    }

    fn cpu_counts(&self) -> (usize, usize, usize) {
        let online = (self.snap.online_cpus as usize).max(1).min(32);
        let mut p_threads = 0usize;
        let mut e_cores = 0usize;
        for i in 0..online {
            match self.snap.core_kinds[i] {
                0 => p_threads += 1,
                1 => e_cores += 1,
                _ => {}
            }
        }
        (online, p_threads, e_cores)
    }

    fn render(&self, canvas: &mut Canvas<'_>) {
        let w = canvas.width as i32;
        let h = canvas.height as i32;
        if w < 160 || h < 120 {
            canvas.clear(0xD811_0B1E);
            return;
        }

        // Rich frosted dark obsidian glass
        canvas.clear(0xD811_0B1E);
        canvas.stroke_rounded_rect(0, 0, w, h, 0, 0x48C4_B5FD);

        // Top Header Bar
        canvas.fill_rect(0, 0, w, TOP_H, 0xE617_1028);
        canvas.draw_hline(0, TOP_H - 1, w, 0x3AC4_B5FD);
        canvas.draw_text(18, 16, "System Monitor", 0xFFF8_FAFC, true);

        // Segmented Tabs: Overview | Processes | Hardware
        let tab_labels = ["Overview", "Processes", "Hardware"];
        let mut tx = 170;
        for (idx, label) in tab_labels.iter().enumerate() {
            let tw = 98;
            let active = self.active_tab == idx;
            let bg = if active { 0x88A8_55F7 } else { 0x4420_1638 };
            let rim = if active { 0xAAD8_B4FE } else { 0x36C4_B5FD };
            canvas.fill_rounded_rect(tx, 10, tw, 28, 7, bg);
            canvas.stroke_rounded_rect(tx, 10, tw, 28, 7, rim);
            let lx = tx + (tw - (label.len() as i32) * 7) / 2;
            canvas.draw_text(lx.max(tx + 8), 16, label, 0xFFF8_FAFC, active);
            tx += tw + 8;
        }

        // Crisp rounded Close button
        let close_x = w - 40;
        canvas.fill_rounded_rect(close_x, 10, 28, 28, 7, 0xB83B_1836);
        canvas.stroke_rounded_rect(close_x, 10, 28, 28, 7, 0x99F4_72B6);
        canvas.draw_text(close_x + 10, 15, "x", 0xFFFF_FFFF, true);

        match self.active_tab {
            0 => self.render_overview(canvas, w, h),
            1 => self.render_processes(canvas, w, h),
            _ => self.render_hardware(canvas, w, h),
        }
    }

    fn render_overview(&self, canvas: &mut Canvas<'_>, w: i32, h: i32) {
        let pad = 16;
        let gap = 12;
        let y0 = TOP_H + 14;
        let (online, p_threads, e_cores) = self.cpu_counts();
        let hybrid = p_threads > 0 && e_cores > 0;
        let p_phys = if hybrid && p_threads % 2 == 0 { p_threads / 2 } else { p_threads };
        let phys_total = if hybrid { p_phys + e_cores } else { online };

        let total_mib = self.snap.total_ram_kib / 1024;
        let used_mib = self.snap.used_ram_kib / 1024;
        let ram_pct = if self.snap.total_ram_kib > 0 {
            ((self.snap.used_ram_kib * 100) / self.snap.total_ram_kib).min(100)
        } else {
            0
        };

        // Top 3 KPI cards
        let card_w = ((w - pad * 2 - gap * 2) / 3).max(120);
        let card_h = 92;

        // Card 1: CPU Topology
        let c1x = pad;
        canvas.fill_rounded_rect(c1x, y0, card_w, card_h, 10, 0xAA19_112C);
        canvas.stroke_rounded_rect(c1x, y0, card_w, card_h, 10, 0x4AC4_B5FD);
        canvas.draw_text(c1x + 14, y0 + 12, "PROCESSOR", 0xFFA7_96CC, true);
        let mut lbuf = [0u8; 64];
        let mut nb = [0u8; 24];
        let mut p = 0;
        if hybrid {
            p = push_str(&mut lbuf, p, fmt_u64(phys_total as u64, &mut nb));
            p = push_str(&mut lbuf, p, "C / ");
            p = push_str(&mut lbuf, p, fmt_u64(online as u64, &mut nb));
            p = push_str(&mut lbuf, p, "T  (");
            p = push_str(&mut lbuf, p, fmt_u64(p_phys as u64, &mut nb));
            p = push_str(&mut lbuf, p, "P/");
            p = push_str(&mut lbuf, p, fmt_u64(p_threads as u64, &mut nb));
            p = push_str(&mut lbuf, p, "T + ");
            p = push_str(&mut lbuf, p, fmt_u64(e_cores as u64, &mut nb));
            p = push_str(&mut lbuf, p, "E)");
        } else {
            p = push_str(&mut lbuf, p, fmt_u64(online as u64, &mut nb));
            p = push_str(&mut lbuf, p, " Logical CPUs");
        }
        let topo_str = core::str::from_utf8(&lbuf[..p]).unwrap_or("SMP");
        canvas.draw_text_clipped(c1x + 14, y0 + 34, topo_str, card_w - 28, 0xFF38_BDF8, true);
        let brand = core::str::from_utf8(
            &self.snap.cpu_brand[..(self.snap.cpu_brand_len as usize).min(48)],
        )
        .unwrap_or("x86_64 Processor");
        canvas.draw_text_clipped(c1x + 14, y0 + 60, brand, card_w - 28, 0xFFD0_C4E8, false);

        // Card 2: Memory
        let c2x = c1x + card_w + gap;
        canvas.fill_rounded_rect(c2x, y0, card_w, card_h, 10, 0xAA19_112C);
        canvas.stroke_rounded_rect(c2x, y0, card_w, card_h, 10, 0x4AC4_B5FD);
        canvas.draw_text(c2x + 14, y0 + 12, "MEMORY", 0xFFA7_96CC, true);
        let mut mbuf = [0u8; 48];
        let mut mp = 0;
        mp = push_str(&mut mbuf, mp, fmt_u64(used_mib, &mut nb));
        mp = push_str(&mut mbuf, mp, " / ");
        mp = push_str(&mut mbuf, mp, fmt_u64(total_mib, &mut nb));
        mp = push_str(&mut mbuf, mp, " MiB (");
        mp = push_str(&mut mbuf, mp, fmt_u64(ram_pct, &mut nb));
        mp = push_str(&mut mbuf, mp, "%)");
        let mstr = core::str::from_utf8(&mbuf[..mp]).unwrap_or("");
        canvas.draw_text_clipped(c2x + 14, y0 + 34, mstr, card_w - 28, 0xFFF8_FAFC, true);
        let bar_w = (card_w - 28).max(20);
        canvas.fill_rounded_rect(c2x + 14, y0 + 64, bar_w, 10, 5, 0x8810_0A1C);
        let fill_w = ((bar_w as u64 * ram_pct) / 100).max(6) as i32;
        canvas.fill_rounded_rect(c2x + 14, y0 + 64, fill_w.min(bar_w), 10, 5, 0xFFA8_55F7);

        // Card 3: Active Tasks & Kernel Heap
        let c3x = c2x + card_w + gap;
        canvas.fill_rounded_rect(c3x, y0, card_w, card_h, 10, 0xAA19_112C);
        canvas.stroke_rounded_rect(c3x, y0, card_w, card_h, 10, 0x4AC4_B5FD);
        canvas.draw_text(c3x + 14, y0 + 12, "TASKS & HEAP", 0xFFA7_96CC, true);
        let mut tbuf = [0u8; 48];
        let mut tp = 0;
        tp = push_str(&mut tbuf, tp, fmt_u64(self.snap.task_count as u64, &mut nb));
        tp = push_str(&mut tbuf, tp, " Active Tasks");
        canvas.draw_text_clipped(
            c3x + 14,
            y0 + 34,
            core::str::from_utf8(&tbuf[..tp]).unwrap_or(""),
            card_w - 28,
            0xFF34_D399,
            true,
        );
        let mut hbuf = [0u8; 48];
        let mut hp = 0;
        hp = push_str(&mut hbuf, hp, "Heap: ");
        hp = push_str(&mut hbuf, hp, fmt_u64(self.snap.heap_used_bytes / 1024, &mut nb));
        hp = push_str(&mut hbuf, hp, " / ");
        hp = push_str(&mut hbuf, hp, fmt_u64(self.snap.heap_total_bytes / 1024, &mut nb));
        hp = push_str(&mut hbuf, hp, " KiB");
        canvas.draw_text_clipped(
            c3x + 14,
            y0 + 60,
            core::str::from_utf8(&hbuf[..hp]).unwrap_or(""),
            card_w - 28,
            0xFFD0_C4E8,
            false,
        );

        // Middle Section: Logical CPU Topology Grid (all online cores up to 32)
        let gy = y0 + card_h + 14;
        let gh = ((h - gy - 16) / 2).max(120);
        canvas.fill_rounded_rect(pad, gy, w - pad * 2, gh, 10, 0x9916_0F26);
        canvas.stroke_rounded_rect(pad, gy, w - pad * 2, gh, 10, 0x40C4_B5FD);
        canvas.draw_text(pad + 14, gy + 12, "LOGICAL CPU CORES", 0xFFC4_B5FD, true);
        if hybrid {
            canvas.draw_text(w - pad - 210, gy + 12, "Cyan: P-Thread   Green: E-Core", 0xFF9F_8EC4, false);
        }

        let cols = if online <= 8 { 4 } else { 8 };
        let rows = (online + cols - 1) / cols;
        let cell_gap = 8;
        let inner_w = w - pad * 2 - 28;
        let cw = ((inner_w - cell_gap * (cols as i32 - 1)) / cols as i32).max(40);
        let ch = ((gh - 48 - cell_gap * (rows as i32 - 1).max(0)) / rows.max(1) as i32).clamp(24, 44);
        for i in 0..online {
            let r = (i / cols) as i32;
            let c = (i % cols) as i32;
            let cx = pad + 14 + c * (cw + cell_gap);
            let cy = gy + 36 + r * (ch + cell_gap);
            if cy + ch > gy + gh - 6 {
                break;
            }
            let is_e = self.snap.core_kinds[i] == 1;
            let accent = if is_e { 0xFF34_D399 } else { 0xFF38_BDF8 };
            let bg = if is_e { 0x5510_2E26 } else { 0x5512_263B };
            canvas.fill_rounded_rect(cx, cy, cw, ch, 6, bg);
            canvas.stroke_rounded_rect(cx, cy, cw, ch, 6, (0x66 << 24) | (accent & 0x00FF_FFFF));
            let mut cbuf = [0u8; 16];
            let mut cp = 0;
            cp = push_str(&mut cbuf, cp, if is_e { "E" } else { "P" });
            cp = push_str(&mut cbuf, cp, fmt_u64(i as u64, &mut nb));
            canvas.draw_text(cx + 8, cy + (ch - 14) / 2, core::str::from_utf8(&cbuf[..cp]).unwrap_or("C"), accent, true);
        }

        // Bottom Section: Live Activity Sparkline
        let sy = gy + gh + 12;
        let sh = (h - sy - 16).max(80);
        if sh >= 70 {
            canvas.fill_rounded_rect(pad, sy, w - pad * 2, sh, 10, 0x9916_0F26);
            canvas.stroke_rounded_rect(pad, sy, w - pad * 2, sh, 10, 0x40C4_B5FD);
            canvas.draw_text(pad + 14, sy + 10, "LIVE TELEMETRY HISTORY", 0xFFC4_B5FD, true);
            canvas.draw_text(w - pad - 180, sy + 10, "Purple: RAM %   Blue: Activity", 0xFF9F_8EC4, false);

            let gx = pad + 14;
            let gy_chart = sy + 32;
            let gw = (w - pad * 2 - 28).max(48);
            let gh_chart = (sh - 44).max(24);
            canvas.fill_rounded_rect(gx, gy_chart, gw, gh_chart, 6, 0x660E_0918);

            let bar_step = (gw / HIST_LEN as i32).max(2);
            for s in 0..HIST_LEN {
                let idx = (self.hist_idx + s) % HIST_LEN;
                let bx = gx + 4 + (s as i32) * bar_step;
                if bx + bar_step > gx + gw - 4 {
                    break;
                }
                let rv = self.ram_hist[idx] as i32;
                let cv = self.cpu_hist[idx] as i32;
                let rh = ((gh_chart - 6) * rv / 100).max(2);
                let ch_bar = ((gh_chart - 6) * cv / 100).max(2);
                let bw = (bar_step - 2).max(1);
                canvas.fill_rect(bx, gy_chart + gh_chart - 3 - rh, bw, rh, 0x88A8_55F7);
                canvas.fill_rect(bx, gy_chart + gh_chart - 3 - ch_bar, bw, 2, 0xFF38_BDF8);
            }
        }
    }

    fn render_processes(&self, canvas: &mut Canvas<'_>, w: i32, h: i32) {
        let pad = 16;
        let py = TOP_H + 14;
        let ph = (h - py - 16).max(80);
        canvas.fill_rounded_rect(pad, py, w - pad * 2, ph, 10, 0xAA16_0F26);
        canvas.stroke_rounded_rect(pad, py, w - pad * 2, ph, 10, 0x44C4_B5FD);

        // Header row
        canvas.fill_rect(pad + 1, py + 1, w - pad * 2 - 2, 30, 0xCC1E_1435);
        canvas.draw_hline(pad + 1, py + 31, w - pad * 2 - 2, 0x44C4_B5FD);
        let c_pid = pad + 14;
        let c_name = pad + 72;
        let c_ring = (w * 42 / 100).max(220);
        let c_state = (w * 56 / 100).max(300);
        let c_ticks = (w * 70 / 100).max(390);
        let c_mem = (w * 84 / 100).max(480);

        canvas.draw_text(c_pid, py + 8, "PID", 0xFFC4_B5FD, true);
        canvas.draw_text(c_name, py + 8, "PROCESS", 0xFFC4_B5FD, true);
        canvas.draw_text(c_ring, py + 8, "RING", 0xFFC4_B5FD, true);
        canvas.draw_text(c_state, py + 8, "STATE", 0xFFC4_B5FD, true);
        canvas.draw_text(c_ticks, py + 8, "CPU TICKS", 0xFFC4_B5FD, true);
        if c_mem + 50 < w - pad {
            canvas.draw_text(c_mem, py + 8, "MEMORY", 0xFFC4_B5FD, true);
        }

        let count = (self.snap.task_count as usize).min(32);
        let mut ry = py + 38;
        for i in 0..count {
            if ry + 24 > py + ph - 6 {
                break;
            }
            let t = &self.snap.tasks[i];
            if i % 2 == 1 {
                canvas.fill_rect(pad + 2, ry - 3, w - pad * 2 - 4, 24, 0x3324_1840);
            }
            let mut pb = [0u8; 24];
            let mut tb = [0u8; 24];
            let mut mb = [0u8; 24];
            canvas.draw_mono(c_pid, ry, fmt_u64(t.id as u64, &mut pb), 0xFFF8_FAFC, t.id == 0);
            canvas.draw_text_clipped(c_name, ry, t.name_str(), (c_ring - c_name - 10).max(60), 0xFFF1_ECFA, t.is_native != 0);
            let ring = if t.is_user != 0 { "Ring 3" } else { "Ring 0" };
            let rcol = if t.is_user != 0 { 0xFF38_BDF8 } else { 0xFFC0_84FC };
            canvas.draw_text(c_ring, ry, ring, rcol, false);
            let st = match t.state {
                1 => "Ready",
                2 => "Running",
                3 => "Blocked",
                4 => "Sleeping",
                _ => "Idle",
            };
            canvas.draw_text(c_state, ry, st, 0xFF34_D399, false);
            canvas.draw_mono(c_ticks, ry, fmt_u64(t.cpu_ticks, &mut tb), 0xFFE2_D8F8, false);
            if c_mem + 50 < w - pad {
                let mstr = fmt_u64(t.mem_kib as u64, &mut mb);
                canvas.draw_mono(c_mem, ry, mstr, 0xFFE2_D8F8, false);
                canvas.draw_text(c_mem + (mstr.len() as i32) * 8 + 4, ry, "KiB", 0xFF9F_8EC4, false);
            }
            ry += 24;
        }
    }

    fn render_hardware(&self, canvas: &mut Canvas<'_>, w: i32, h: i32) {
        let pad = 16;
        let py = TOP_H + 14;
        let ph = (h - py - 16).max(120);
        canvas.fill_rounded_rect(pad, py, w - pad * 2, ph, 10, 0xAA16_0F26);
        canvas.stroke_rounded_rect(pad, py, w - pad * 2, ph, 10, 0x44C4_B5FD);

        canvas.draw_text(pad + 18, py + 18, "Hardware & Kernel Subsystems", 0xFFF8_FAFC, true);
        let brand = core::str::from_utf8(
            &self.snap.cpu_brand[..(self.snap.cpu_brand_len as usize).min(48)],
        )
        .unwrap_or("x86_64");
        let mut nb1 = [0u8; 24];
        let mut nb2 = [0u8; 24];
        let mut nb3 = [0u8; 24];
        let rows: [(&str, &str, u32); 5] = [
            ("CPU Model", brand, 0xFFF8_FAFC),
            ("Kernel Heap Used (KiB)", fmt_u64(self.snap.heap_used_bytes / 1024, &mut nb1), 0xFF38_BDF8),
            ("Kernel Heap Total (KiB)", fmt_u64(self.snap.heap_total_bytes / 1024, &mut nb2), 0xFFE2_D8F8),
            ("ZRAM Compressed Saved (KiB)", fmt_u64(self.snap.zram_saved_kib, &mut nb3), 0xFF34_D399),
            (
                "AegisFS v4 Storage",
                if self.snap.disk_mounted != 0 { "Mounted (CoW + CRC32 + 92% Cap)" } else { "Offline" },
                if self.snap.disk_mounted != 0 { 0xFF34_D399 } else { 0xFFF5_9E0B },
            ),
        ];
        let mut ry = py + 56;
        for (k, v, col) in rows {
            canvas.draw_text(pad + 18, ry, k, 0xFFB8_A9D4, false);
            canvas.draw_text_clipped(pad + 250, ry, v, (w - pad * 2 - 268).max(80), col, true);
            canvas.draw_hline(pad + 18, ry + 26, w - pad * 2 - 36, 0x24C4_B5FD);
            ry += 36;
        }
    }
}

static mut APP: MonitorApp = MonitorApp::new();

#[no_mangle]
pub extern "C" fn _start() -> ! {
    let title = unsafe { CStr::from_bytes_with_nul_unchecked(TITLE) };
    let (window, mut width, mut height) = init_glass_window(title, DEFAULT_W, DEFAULT_H);
    let mut frame = alloc_framebuffer(width, height);

    let app = unsafe { &mut *core::ptr::addr_of_mut!(APP) };
    app.refresh();

    {
        let mut canvas = Canvas::new(frame, width, height);
        app.render(&mut canvas);
    }
    let _ = api::present(window, frame);

    let mut evt = EventRecord::default();
    let mut prev_left = false;
    let mut dirty = false;
    let mut ticks: u64 = 0;

    loop {
        match api::poll_event(window, &mut evt) {
            Ok(Some(rec)) => match rec.kind {
                event::CLOSE_REQUEST => {
                    let _ = api::close_window(window);
                    let _ = api::free(frame.as_mut_ptr());
                    api::exit_process(0);
                }
                event::RESIZE => {
                    let nw = (rec.x.max(1)) as usize;
                    let nh = (rec.y.max(1)) as usize;
                    if nw != width || nh != height {
                        frame = resize_framebuffer(frame, nw, nh);
                        width = nw;
                        height = nh;
                        dirty = true;
                    }
                }
                event::POINTER => {
                    let buttons = (rec.detail & 0xFF) as u8;
                    let left = (buttons & 0x01) != 0;
                    if left && !prev_left {
                        let mx = rec.x;
                        let my = rec.y;
                        let w = width as i32;
                        if Rect::new(w - 40, 10, 28, 28).contains(mx, my) {
                            let _ = api::close_window(window);
                            let _ = api::free(frame.as_mut_ptr());
                            api::exit_process(0);
                        }
                        for idx in 0..3 {
                            let tx = 170 + (idx as i32) * 106;
                            if Rect::new(tx, 10, 98, 28).contains(mx, my) {
                                app.active_tab = idx;
                                dirty = true;
                            }
                        }
                    }
                    prev_left = left;
                }
                event::KEY => {
                    let ch = (rec.x & 0xFF) as u8;
                    if ch == 27 {
                        let _ = api::close_window(window);
                        let _ = api::free(frame.as_mut_ptr());
                        api::exit_process(0);
                    }
                }
                _ => {}
            },
            Ok(None) => {
                ticks = ticks.wrapping_add(1);
                if ticks % 45 == 0 {
                    app.refresh();
                    dirty = true;
                }
                if dirty {
                    let mut canvas = Canvas::new(frame, width, height);
                    app.render(&mut canvas);
                    let _ = api::present(window, frame);
                    dirty = false;
                }
                let _ = api::sleep_ticks(1);
            }
            Err(_) => {
                let _ = api::yield_now();
            }
        }
    }
}
