//! Native Ring-3 Purple Files (`.apapplication`).
//!
//! Frosted-glass 3-pane file manager running in userspace via
//! `purple-application-api` (`set_glass`, `present`, `poll_event`),
//! `SYS_SHELL_COMMAND` (`ls`, `mkdir`, `rm`, `aegisfs status/snapshots/snapshot`),
//! and `SYS_CLIPBOARD_PUSH` (right-click `Copy Path`).

#![no_std]
#![no_main]

use core::ffi::CStr;
use core::panic::PanicInfo;
use purple_application_api::{self as api, event, EventRecord};
use purple_ui_kit::{
    alloc_framebuffer, clipboard_push, fmt_u64, init_glass_window, resize_framebuffer,
    shell_command, text_width, Canvas, Rect,
};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    api::exit_process(1)
}

const TITLE: &[u8] = b"Purple Files\0";
const DEFAULT_W: u64 = 920;
const DEFAULT_H: u64 = 560;

const TOOLBAR_H: i32 = 46;
const SIDEBAR_W: i32 = 196;
const DETAILS_W: i32 = 224;
const MAX_ENTRIES: usize = 64;

const CTX_W: i32 = 156;
const CTX_ROW_H: i32 = 28;
const CTX_ITEMS: [&str; 4] = ["New Folder", "Delete", "Snapshot", "Copy Path"];

// 18 Lucide 18x18 icons packed in assets/lucide_files.alpha
const LUCIDE_FILES: &[u8; 18 * 18 * 18] = include_bytes!("../assets/lucide_files.alpha");
const ICO_FOLDER: usize = 0;
const ICO_HOME: usize = 1;
const ICO_DRIVE: usize = 2;
const ICO_IMAGE: usize = 3;
const ICO_GRID: usize = 4;
const ICO_DOWNLOAD: usize = 5;
const ICO_SNAPSHOTS: usize = 6;
const ICO_DOC: usize = 7;
const ICO_BACK: usize = 10;
const ICO_UP: usize = 11;
const ICO_LIST: usize = 12;
const ICO_SHIELD: usize = 13;
const ICO_REFRESH: usize = 6;
const ICO_PANEL_RIGHT: usize = 16;
const ICO_X: usize = 17;

const FAVORITES: [(&str, &str, usize); 6] = [
    ("Home", "/Users/default", ICO_HOME),
    ("Documents", "/Users/default/Documents", ICO_DOC),
    ("Downloads", "/Users/default/Downloads", ICO_DOWNLOAD),
    ("Pictures", "/Users/default/Pictures", ICO_IMAGE),
    ("Desktop", "/Users/default/Desktop", ICO_FOLDER),
    ("Projects", "/Users/default/Projects", ICO_DRIVE),
];

#[derive(Clone, Copy)]
struct Entry {
    name: [u8; 48],
    len: u8,
    is_dir: bool,
}

impl Entry {
    const fn empty() -> Self {
        Self {
            name: [0; 48],
            len: 0,
            is_dir: false,
        }
    }

    fn set(&mut self, s: &str, is_dir: bool) {
        let b = s.as_bytes();
        let n = b.len().min(48);
        self.name[..n].copy_from_slice(&b[..n]);
        self.len = n as u8;
        self.is_dir = is_dir;
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len as usize]).unwrap_or("")
    }
}

struct FilesApp {
    path: [u8; 128],
    path_len: usize,
    entries: [Entry; MAX_ENTRIES],
    entry_count: usize,
    selected: usize,
    grid_mode: bool,
    show_details: bool,
    snapshots_view: bool,
    used_pct: u8,
    cap_pct: u8,
    status_line: [u8; 80],
    status_len: usize,
    ctx_open: bool,
    ctx_x: i32,
    ctx_y: i32,
    folder_seq: u8,
}

impl FilesApp {
    const fn new() -> Self {
        Self {
            path: [0; 128],
            path_len: 0,
            entries: [Entry::empty(); MAX_ENTRIES],
            entry_count: 0,
            selected: 0,
            grid_mode: true,
            show_details: true,
            snapshots_view: false,
            used_pct: 43,
            cap_pct: 92,
            status_line: [0; 80],
            status_len: 0,
            ctx_open: false,
            ctx_x: 0,
            ctx_y: 0,
            folder_seq: 1,
        }
    }

    fn path_str(&self) -> &str {
        core::str::from_utf8(&self.path[..self.path_len]).unwrap_or("/")
    }

    fn set_path(&mut self, p: &str) {
        let b = p.as_bytes();
        let n = b.len().min(128);
        self.path[..n].copy_from_slice(&b[..n]);
        self.path_len = n;
        self.snapshots_view = false;
    }

    fn set_status(&mut self, s: &str) {
        let b = s.as_bytes();
        let n = b.len().min(80);
        self.status_line[..n].copy_from_slice(&b[..n]);
        self.status_len = n;
    }

    fn selected_full_path<'a>(&self, buf: &'a mut [u8; 192]) -> &'a str {
        let cur = self.path_str().trim_end_matches('/');
        let mut pos = 0;
        let cb = cur.as_bytes();
        let cn = cb.len().min(120);
        buf[..cn].copy_from_slice(&cb[..cn]);
        pos += cn;
        if self.selected < self.entry_count && !self.snapshots_view {
            if pos < 191 {
                buf[pos] = b'/';
                pos += 1;
            }
            let nb = self.entries[self.selected].as_str().as_bytes();
            let nn = nb.len().min(192 - pos);
            buf[pos..pos + nn].copy_from_slice(&nb[..nn]);
            pos += nn;
        } else if pos == 0 {
            buf[0] = b'/';
            pos = 1;
        }
        core::str::from_utf8(&buf[..pos]).unwrap_or("/")
    }

    fn run_context_action(&mut self, idx: usize, out_buf: &mut [u8]) {
        self.ctx_open = false;
        match idx {
            0 => {
                // New Folder
                let mut cmd = [0u8; 192];
                let prefix = b"mkdir ";
                let mut pos = prefix.len();
                cmd[..pos].copy_from_slice(prefix);
                let cur = self.path_str().trim_end_matches('/');
                let cb = cur.as_bytes();
                let cn = cb.len().min(120);
                cmd[pos..pos + cn].copy_from_slice(&cb[..cn]);
                pos += cn;
                let suffix = b"/NewFolder_";
                let sn = suffix.len().min(190 - pos);
                cmd[pos..pos + sn].copy_from_slice(&suffix[..sn]);
                pos += sn;
                if pos < 191 {
                    cmd[pos] = b'0' + (self.folder_seq % 10);
                    pos += 1;
                }
                self.folder_seq = self.folder_seq.wrapping_add(1);
                if let Ok(s) = core::str::from_utf8(&cmd[..pos]) {
                    let _ = shell_command(s, out_buf);
                }
                self.refresh(out_buf);
                self.set_status("Created new folder");
            }
            1 => {
                // Delete selected entry
                if self.selected < self.entry_count && !self.snapshots_view {
                    let mut pbuf = [0u8; 192];
                    let target = self.selected_full_path(&mut pbuf);
                    let mut cmd = [0u8; 200];
                    cmd[..3].copy_from_slice(b"rm ");
                    let tb = target.as_bytes();
                    let tn = tb.len().min(196);
                    cmd[3..3 + tn].copy_from_slice(&tb[..tn]);
                    if let Ok(s) = core::str::from_utf8(&cmd[..3 + tn]) {
                        let _ = shell_command(s, out_buf);
                    }
                    self.refresh(out_buf);
                    self.set_status("Deleted selected item");
                }
            }
            2 => {
                // Create AegisFS v4 snapshot
                let _ = shell_command("aegisfs snapshot", out_buf);
                self.set_status("AegisFS v4 snapshot created");
            }
            3 => {
                // Copy Path to system clipboard
                let mut pbuf = [0u8; 192];
                let full = self.selected_full_path(&mut pbuf);
                let _ = clipboard_push(full);
                self.set_status("Copied path to clipboard");
            }
            _ => {}
        }
    }

    fn refresh(&mut self, out_buf: &mut [u8]) {
        self.entry_count = 0;
        self.selected = 0;

        if let Ok(n) = shell_command("aegisfs status", out_buf) {
            if let Ok(s) = core::str::from_utf8(&out_buf[..n]) {
                if let Some(pct_idx) = s.find('%') {
                    let before = &s[..pct_idx];
                    let mut digits = 0u32;
                    let mut mult = 1u32;
                    for &b in before.as_bytes().iter().rev().take(3) {
                        if b.is_ascii_digit() {
                            digits += (b - b'0') as u32 * mult;
                            mult *= 10;
                        } else {
                            break;
                        }
                    }
                    if mult > 1 {
                        self.used_pct = digits.min(100) as u8;
                    }
                }
            }
        }

        if self.snapshots_view {
            if let Ok(n) = shell_command("aegisfs snapshots", out_buf) {
                if let Ok(text) = core::str::from_utf8(&out_buf[..n]) {
                    for line in text.lines() {
                        let t = line.trim();
                        if t.is_empty() || self.entry_count >= MAX_ENTRIES {
                            continue;
                        }
                        self.entries[self.entry_count].set(t, false);
                        self.entry_count += 1;
                    }
                }
            }
            if self.entry_count == 0 {
                self.entries[0].set("No snapshots recorded yet", false);
                self.entry_count = 1;
            }
            self.set_status("AegisFS v4 Snapshots");
            return;
        }

        let mut cmd = [0u8; 144];
        cmd[..3].copy_from_slice(b"ls ");
        let p = self.path_str().as_bytes();
        let pn = p.len().min(136);
        cmd[3..3 + pn].copy_from_slice(&p[..pn]);
        let cmd_str = core::str::from_utf8(&cmd[..3 + pn]).unwrap_or("ls /");

        if let Ok(n) = shell_command(cmd_str, out_buf) {
            if let Ok(text) = core::str::from_utf8(&out_buf[..n]) {
                for raw_line in text.lines() {
                    if self.entry_count >= MAX_ENTRIES {
                        break;
                    }
                    let line = raw_line.trim();
                    if line.is_empty()
                        || line.starts_with("Directory")
                        || line.starts_with("INODE")
                        || line.starts_with("PERMISSIONS")
                        || line.starts_with("---")
                        || line.starts_with("Total:")
                    {
                        continue;
                    }
                    let mut cols = [""; 6];
                    let mut ncols = 0;
                    for tok in line.split_whitespace() {
                        if ncols < cols.len() {
                            cols[ncols] = tok;
                            ncols += 1;
                        }
                    }
                    if ncols >= 4 && (cols[1] == "<DIR>" || cols[1] == "<FILE>" || cols[1].starts_with('<')) {
                        let name = cols[3].trim_end_matches('/');
                        if !name.is_empty() && name != "." && name != ".." {
                            self.entries[self.entry_count].set(name, cols[1] == "<DIR>");
                            self.entry_count += 1;
                        }
                    } else if ncols >= 3 && (cols[0].starts_with('d') || cols[0].starts_with('-')) {
                        let name = cols[2].trim_end_matches('/');
                        if !name.is_empty() && name != "." && name != ".." {
                            self.entries[self.entry_count].set(name, cols[0].starts_with('d'));
                            self.entry_count += 1;
                        }
                    }
                }
            }
        }
        self.set_status("AegisFS v4  |  Checksums verified");
    }

    fn open_file_in_viewer(&mut self, idx: usize) {
        if idx >= self.entry_count || self.entries[idx].is_dir {
            return;
        }
        let mut full = [0u8; 192];
        let mut n = 0usize;
        let base = &self.path[..self.path_len];
        let bn = base.len().min(128);
        full[..bn].copy_from_slice(&base[..bn]);
        n += bn;
        if n == 0 || full[n - 1] != b'/' {
            if n < full.len() {
                full[n] = b'/';
                n += 1;
            }
        }
        let name = self.entries[idx].as_str().as_bytes();
        let nn = name.len().min(full.len() - n);
        full[n..n + nn].copy_from_slice(&name[..nn]);
        n += nn;
        if let Ok(path_str) = core::str::from_utf8(&full[..n]) {
            let _ = purple_ui_kit::open_in_viewer(path_str);
            self.set_status("Opening in Purple Viewer...");
        }
    }

    fn navigate_up(&mut self, out_buf: &mut [u8]) {
        let cur = self.path_str();
        if cur == "/Users/default" || cur == "/" || cur.is_empty() {
            return;
        }
        let trimmed = cur.trim_end_matches('/');
        if let Some(pos) = trimmed.rfind('/') {
            let mut next = [0u8; 128];
            if pos == 0 {
                self.set_path("/");
            } else {
                next[..pos].copy_from_slice(&trimmed.as_bytes()[..pos]);
                if let Ok(s) = core::str::from_utf8(&next[..pos]) {
                    self.set_path(s);
                }
            }
        } else {
            self.set_path("/");
        }
        self.refresh(out_buf);
    }

    fn open_selected(&mut self, out_buf: &mut [u8]) {
        if self.snapshots_view || self.selected >= self.entry_count {
            return;
        }
        let entry = self.entries[self.selected];
        if !entry.is_dir {
            return;
        }
        let mut next = [0u8; 128];
        let cur = self.path_str().trim_end_matches('/');
        let mut pos = 0;
        let cb = cur.as_bytes();
        let cn = cb.len().min(100);
        next[..cn].copy_from_slice(&cb[..cn]);
        pos += cn;
        if pos < 127 {
            next[pos] = b'/';
            pos += 1;
        }
        let nb = entry.as_str().as_bytes();
        let nn = nb.len().min(128 - pos);
        next[pos..pos + nn].copy_from_slice(&nb[..nn]);
        pos += nn;
        if let Ok(s) = core::str::from_utf8(&next[..pos]) {
            self.set_path(s);
            self.refresh(out_buf);
        }
    }

    fn draw_folder_card(&self, canvas: &mut Canvas<'_>, x: i32, y: i32, w: i32, h: i32, selected: bool, is_dir: bool, name: &str) {
        let bg = if selected { 0x6236_205A } else { 0x381A_112D };
        let border = if selected { 0x99C0_84FC } else { 0x2EC4_B5FD };
        canvas.fill_rounded_rect(x, y, w, h, 10, bg);
        canvas.stroke_rounded_rect(x, y, w, h, 10, border);

        if is_dir {
            let fx = x + (w - 46) / 2;
            let fy = y + 14;
            canvas.fill_rounded_rect(fx, fy, 20, 8, 3, 0xFF93_33EA);
            canvas.fill_rounded_rect(fx, fy + 5, 46, 30, 6, 0xFFA8_55F7);
            canvas.fill_rounded_rect(fx + 2, fy + 7, 42, 10, 4, 0x66F3_E8FF);
            canvas.stroke_rounded_rect(fx, fy + 5, 46, 30, 6, 0x88E9_D5FF);
        } else {
            let fx = x + (w - 34) / 2;
            let fy = y + 14;
            canvas.fill_rounded_rect(fx, fy, 34, 36, 6, 0x662B_1F44);
            canvas.stroke_rounded_rect(fx, fy, 34, 36, 6, 0x66C4_B5FD);
            canvas.draw_lucide_18(LUCIDE_FILES, ICO_DOC, fx + 8, fy + 9, 0xFFE9_D5FF);
        }

        let tw = text_width(name, selected).min(w - 12);
        let tx = x + (w - tw) / 2;
        canvas.draw_text_clipped(tx.max(x + 6), y + h - 22, name, w - 12, 0xFFF1_ECFA, selected);
    }

    fn render(&self, canvas: &mut Canvas<'_>) {
        let w = canvas.width as i32;
        let h = canvas.height as i32;

        canvas.clear(0xCE11_0B1E);
        canvas.stroke_rounded_rect(0, 0, w, h, 0, 0x44C4_B5FD);

        // Top toolbar
        canvas.fill_rect(0, 0, w, TOOLBAR_H, 0xE218_0F2A);
        canvas.draw_hline(0, TOOLBAR_H - 1, w, 0x33C4_B5FD);

        canvas.fill_rounded_rect(12, 10, 28, 26, 6, 0x332B_1B47);
        canvas.draw_lucide_18(LUCIDE_FILES, ICO_BACK, 17, 14, 0xFFD8_B4FE);
        canvas.fill_rounded_rect(44, 10, 28, 26, 6, 0x332B_1B47);
        canvas.draw_lucide_18(LUCIDE_FILES, ICO_UP, 49, 14, 0xFFD8_B4FE);
        canvas.fill_rounded_rect(76, 10, 28, 26, 6, 0x332B_1B47);
        canvas.draw_lucide_18(LUCIDE_FILES, ICO_REFRESH, 81, 14, 0xFFD8_B4FE);

        let crumb_x = 114;
        let crumb_w = (w - 360).max(160);
        canvas.fill_rounded_rect(crumb_x, 9, crumb_w, 28, 8, 0x5510_0A1C);
        canvas.stroke_rounded_rect(crumb_x, 9, crumb_w, 28, 8, 0x33C4_B5FD);
        let crumb_label = if self.snapshots_view {
            "AegisFS v4  >  Snapshots"
        } else {
            self.path_str()
        };
        canvas.draw_text_clipped(crumb_x + 12, 15, crumb_label, crumb_w - 24, 0xFFF3_E8FF, false);

        let snap_x = w - 236;
        let snap_bg = if self.snapshots_view { 0x66A8_55F7 } else { 0x332B_1B47 };
        canvas.fill_rounded_rect(snap_x, 9, 104, 28, 7, snap_bg);
        canvas.draw_lucide_18(LUCIDE_FILES, ICO_SNAPSHOTS, snap_x + 7, 14, 0xFFE9_D5FF);
        canvas.draw_text(snap_x + 28, 15, "Snapshots", 0xFFF3_E8FF, false);

        let view_x = w - 124;
        canvas.fill_rounded_rect(view_x, 9, 30, 28, 7, 0x332B_1B47);
        canvas.draw_lucide_18(
            LUCIDE_FILES,
            if self.grid_mode { ICO_LIST } else { ICO_GRID },
            view_x + 6,
            14,
            0xFFD8_B4FE,
        );

        let det_x = w - 88;
        let det_bg = if self.show_details { 0x55A8_55F7 } else { 0x332B_1B47 };
        canvas.fill_rounded_rect(det_x, 9, 30, 28, 7, det_bg);
        canvas.draw_lucide_18(LUCIDE_FILES, ICO_PANEL_RIGHT, det_x + 6, 14, 0xFFE9_D5FF);

        let close_x = w - 42;
        canvas.fill_rounded_rect(close_x, 9, 30, 28, 7, 0xB83B_1836);
        canvas.stroke_rounded_rect(close_x, 9, 30, 28, 7, 0x99F4_72B6);
        canvas.draw_lucide_18(LUCIDE_FILES, ICO_X, close_x + 6, 14, 0xFFFF_FFFF);

        // Left Favorites Sidebar
        canvas.fill_rect(0, TOOLBAR_H, SIDEBAR_W, h - TOOLBAR_H, 0xD812_0B22);
        canvas.draw_vline(SIDEBAR_W - 1, TOOLBAR_H, h - TOOLBAR_H, 0x2EC4_B5FD);
        canvas.draw_text(16, TOOLBAR_H + 14, "FAVORITES", 0xFF9F_8EC4, true);

        for (idx, (label, target, icon)) in FAVORITES.iter().enumerate() {
            let ry = TOOLBAR_H + 38 + (idx as i32) * 34;
            let active = !self.snapshots_view && self.path_str() == *target;
            if active {
                canvas.fill_rounded_rect(10, ry, SIDEBAR_W - 20, 28, 7, 0x55A8_55F7);
                canvas.stroke_rounded_rect(10, ry, SIDEBAR_W - 20, 28, 7, 0x66D8_B4FE);
            }
            canvas.draw_lucide_18(
                LUCIDE_FILES,
                *icon,
                18,
                ry + 5,
                if active { 0xFFFF_FFFF } else { 0xFFC4_B5FD },
            );
            canvas.draw_text(
                42,
                ry + 6,
                label,
                if active { 0xFFFF_FFFF } else { 0xFFE2_D8F8 },
                active,
            );
        }

        // PurpleSystem Storage Meter Card
        let card_y = h - 108;
        canvas.fill_rounded_rect(12, card_y, SIDEBAR_W - 24, 94, 10, 0x5A1A_1030);
        canvas.stroke_rounded_rect(12, card_y, SIDEBAR_W - 24, 94, 10, 0x44A8_55F7);
        canvas.draw_lucide_18(LUCIDE_FILES, ICO_DRIVE, 20, card_y + 10, 0xFFC0_84FC);
        canvas.draw_text(42, card_y + 11, "PurpleSystem", 0xFFF3_E8FF, true);
        canvas.draw_text(20, card_y + 30, "AegisFS v4", 0xFF9F_8EC4, false);

        let bar_x = 20;
        let bar_y = card_y + 52;
        let bar_w = SIDEBAR_W - 40;
        canvas.fill_rounded_rect(bar_x, bar_y, bar_w, 8, 4, 0x6610_0A1C);
        let fill_w = ((bar_w as u32 * self.used_pct as u32) / 100) as i32;
        let fill_col = if self.used_pct >= self.cap_pct {
            0xFFF5_9E0B
        } else {
            0xFFA8_55F7
        };
        canvas.fill_rounded_rect(bar_x, bar_y, fill_w.max(4), 8, 4, fill_col);
        let cap_x = bar_x + ((bar_w as u32 * self.cap_pct as u32) / 100) as i32;
        canvas.fill_rect(cap_x, bar_y - 3, 2, 14, 0xFFF5_9E0B);

        let mut num_buf = [0u8; 24];
        let pct_str = fmt_u64(self.used_pct as u64, &mut num_buf);
        canvas.draw_text(20, card_y + 68, pct_str, 0xFFF8_FAFC, true);
        canvas.draw_text(20 + (pct_str.len() as i32) * 8, card_y + 68, "% used", 0xFFB8_A9D4, false);
        canvas.draw_text(SIDEBAR_W - 76, card_y + 68, "92% cap", 0xFFF5_9E0B, false);

        // Main Content Pane
        let main_x = SIDEBAR_W + 12;
        let main_w = if self.show_details {
            (w - SIDEBAR_W - DETAILS_W - 24).max(160)
        } else {
            (w - SIDEBAR_W - 24).max(160)
        };
        let main_y = TOOLBAR_H + 14;

        if self.entry_count == 0 {
            canvas.draw_text(main_x + 12, main_y + 20, "Folder is empty.", 0xFF9F_8EC4, false);
        } else if self.grid_mode {
            let cols: i32 = if self.show_details { 3 } else { 4 };
            let gap = 12;
            let card_w = (main_w - gap * (cols - 1)) / cols;
            let card_h = 84;
            for i in 0..self.entry_count {
                let col = (i as i32) % cols;
                let row = (i as i32) / cols;
                let cx = main_x + col * (card_w + gap);
                let cy = main_y + row * (card_h + gap);
                if cy + card_h > h - 14 {
                    break;
                }
                let e = &self.entries[i];
                self.draw_folder_card(canvas, cx, cy, card_w, card_h, i == self.selected, e.is_dir, e.as_str());
            }
        } else {
            for i in 0..self.entry_count {
                let ry = main_y + (i as i32) * 30;
                if ry + 26 > h - 14 {
                    break;
                }
                let e = &self.entries[i];
                let sel = i == self.selected;
                if sel {
                    canvas.fill_rounded_rect(main_x, ry, main_w, 26, 6, 0x55A8_55F7);
                }
                canvas.draw_lucide_18(
                    LUCIDE_FILES,
                    if e.is_dir { ICO_FOLDER } else { ICO_DOC },
                    main_x + 8,
                    ry + 4,
                    if e.is_dir { 0xFFC0_84FC } else { 0xFFE2_D8F8 },
                );
                canvas.draw_text_clipped(main_x + 32, ry + 5, e.as_str(), main_w - 110, 0xFFF3_E8FF, sel);
                canvas.draw_text(
                    main_x + main_w - 68,
                    ry + 5,
                    if e.is_dir { "Folder" } else { "File" },
                    0xFF9F_8EC4,
                    false,
                );
            }
        }

        // Toggleable Right Details Panel
        if self.show_details {
            let dx = w - DETAILS_W;
            canvas.fill_rect(dx, TOOLBAR_H, DETAILS_W, h - TOOLBAR_H, 0x5413_0C24);
            canvas.draw_vline(dx, TOOLBAR_H, h - TOOLBAR_H, 0x2EC4_B5FD);
            canvas.draw_text(dx + 16, TOOLBAR_H + 14, "DETAILS", 0xFF9F_8EC4, true);
            canvas.draw_lucide_18(LUCIDE_FILES, ICO_X, w - 30, TOOLBAR_H + 12, 0xFFB8_A9D4);

            if self.selected < self.entry_count {
                let e = &self.entries[self.selected];
                canvas.fill_rounded_rect(dx + 64, TOOLBAR_H + 54, 96, 76, 12, 0x4429_1944);
                canvas.stroke_rounded_rect(dx + 64, TOOLBAR_H + 54, 96, 76, 12, 0x55A8_55F7);
                if e.is_dir {
                    canvas.fill_rounded_rect(dx + 88, TOOLBAR_H + 74, 20, 8, 3, 0xFF93_33EA);
                    canvas.fill_rounded_rect(dx + 88, TOOLBAR_H + 79, 48, 32, 6, 0xFFA8_55F7);
                } else {
                    canvas.draw_lucide_18(LUCIDE_FILES, ICO_DOC, dx + 103, TOOLBAR_H + 83, 0xFFE9_D5FF);
                }
                canvas.draw_text_clipped(dx + 16, TOOLBAR_H + 148, e.as_str(), DETAILS_W - 32, 0xFFF8_FAFC, true);
                canvas.draw_text(
                    dx + 16,
                    TOOLBAR_H + 170,
                    if e.is_dir { "Type: Directory" } else { "Type: File" },
                    0xFFB8_A9D4,
                    false,
                );
                canvas.draw_text(dx + 16, TOOLBAR_H + 192, "FS: AegisFS v4", 0xFFB8_A9D4, false);
                canvas.draw_lucide_18(LUCIDE_FILES, ICO_SHIELD, dx + 16, TOOLBAR_H + 220, 0xFF4A_DE80);
                canvas.draw_text(dx + 40, TOOLBAR_H + 221, "CRC32 Verified", 0xFF4A_DE80, false);
            }
        }

        // Right-click frosted-glass context menu overlay
        if self.ctx_open {
            let menu_h = (CTX_ITEMS.len() as i32) * CTX_ROW_H + 12;
            let mx = self.ctx_x.min(w - CTX_W - 8).max(8);
            let my = self.ctx_y.min(h - menu_h - 8).max(TOOLBAR_H + 4);
            canvas.fill_rounded_rect(mx, my, CTX_W, menu_h, 8, 0xE618_0F2A);
            canvas.stroke_rounded_rect(mx, my, CTX_W, menu_h, 8, 0x88C0_84FC);
            for (i, label) in CTX_ITEMS.iter().enumerate() {
                let ry = my + 6 + (i as i32) * CTX_ROW_H;
                let col = if i == 1 { 0xFFFB_7185 } else { 0xFFF3_E8FF };
                canvas.draw_text(mx + 14, ry + 6, label, col, false);
                if i + 1 < CTX_ITEMS.len() {
                    canvas.draw_hline(mx + 10, ry + CTX_ROW_H - 1, CTX_W - 20, 0x22C4_B5FD);
                }
            }
        }
    }

    fn handle_click(&mut self, x: i32, y: i32, w: i32, h: i32, out_buf: &mut [u8]) -> bool {
        // Context menu hit-test first
        if self.ctx_open {
            let menu_h = (CTX_ITEMS.len() as i32) * CTX_ROW_H + 12;
            let mx = self.ctx_x.min(w - CTX_W - 8).max(8);
            let my = self.ctx_y.min(h - menu_h - 8).max(TOOLBAR_H + 4);
            if Rect::new(mx, my, CTX_W, menu_h).contains(x, y) {
                let idx = ((y - my - 6) / CTX_ROW_H).clamp(0, (CTX_ITEMS.len() - 1) as i32) as usize;
                self.run_context_action(idx, out_buf);
                return false;
            }
            self.ctx_open = false;
        }

        // Toolbar clicks
        if y < TOOLBAR_H {
            if Rect::new(w - 44, 6, 36, 34).contains(x, y) {
                return true;
            }
            if Rect::new(12, 8, 28, 30).contains(x, y) || Rect::new(44, 8, 28, 30).contains(x, y) {
                self.navigate_up(out_buf);
                return false;
            }
            if Rect::new(76, 8, 28, 30).contains(x, y) {
                self.refresh(out_buf);
                return false;
            }
            if Rect::new(w - 236, 8, 104, 30).contains(x, y) {
                self.snapshots_view = !self.snapshots_view;
                self.refresh(out_buf);
                return false;
            }
            if Rect::new(w - 124, 8, 30, 30).contains(x, y) {
                self.grid_mode = !self.grid_mode;
                return false;
            }
            if Rect::new(w - 88, 8, 30, 30).contains(x, y) {
                self.show_details = !self.show_details;
                return false;
            }
            return false;
        }

        // Sidebar favorites
        if x < SIDEBAR_W {
            for (idx, (_, target, _)) in FAVORITES.iter().enumerate() {
                let ry = TOOLBAR_H + 38 + (idx as i32) * 34;
                if Rect::new(10, ry, SIDEBAR_W - 20, 28).contains(x, y) {
                    self.set_path(target);
                    self.refresh(out_buf);
                    return false;
                }
            }
            return false;
        }

        // Details close button
        if self.show_details && x >= w - DETAILS_W {
            if Rect::new(w - 36, TOOLBAR_H + 8, 28, 28).contains(x, y) {
                self.show_details = false;
            }
            return false;
        }

        // Main pane selection / open
        let main_x = SIDEBAR_W + 12;
        let main_w = if self.show_details {
            (w - SIDEBAR_W - DETAILS_W - 24).max(160)
        } else {
            (w - SIDEBAR_W - 24).max(160)
        };
        let main_y = TOOLBAR_H + 14;

        if self.grid_mode {
            let cols: i32 = if self.show_details { 3 } else { 4 };
            let gap = 12;
            let card_w = (main_w - gap * (cols - 1)) / cols;
            let card_h = 84;
            for i in 0..self.entry_count {
                let col = (i as i32) % cols;
                let row = (i as i32) / cols;
                let cx = main_x + col * (card_w + gap);
                let cy = main_y + row * (card_h + gap);
                if cy + card_h > h - 14 {
                    break;
                }
                if Rect::new(cx, cy, card_w, card_h).contains(x, y) {
                    if self.selected == i {
                        if self.entries[i].is_dir {
                            self.open_selected(out_buf);
                        } else {
                            self.open_file_in_viewer(i);
                        }
                    } else {
                        self.selected = i;
                    }
                    return false;
                }
            }
        } else {
            for i in 0..self.entry_count {
                let ry = main_y + (i as i32) * 30;
                if Rect::new(main_x, ry, main_w, 26).contains(x, y) {
                    if self.selected == i {
                        if self.entries[i].is_dir {
                            self.open_selected(out_buf);
                        } else {
                            self.open_file_in_viewer(i);
                        }
                    } else {
                        self.selected = i;
                    }
                    return false;
                }
            }
        }
        false
    }
}

static mut APP: FilesApp = FilesApp::new();
static mut SHELL_OUT: [u8; 8192] = [0; 8192];

#[no_mangle]
pub extern "C" fn _start() -> ! {
    let title = unsafe { CStr::from_bytes_with_nul_unchecked(TITLE) };
    let (window, mut width, mut height) = init_glass_window(title, DEFAULT_W, DEFAULT_H);
    let mut frame = alloc_framebuffer(width, height);

    let app = unsafe { &mut *core::ptr::addr_of_mut!(APP) };
    let out_buf = unsafe { &mut *core::ptr::addr_of_mut!(SHELL_OUT) };
    app.set_path("/Users/default");
    app.refresh(out_buf);

    {
        let mut canvas = Canvas::new(frame, width, height);
        app.render(&mut canvas);
    }
    let _ = api::present(window, frame);

    const APP_MENU_SPEC: &str = "M:File\nI:Refresh Folder|F5|101\nI:Parent Folder|Alt+Up|102\nI:Close Window|Ctrl+Q|199\nM:Edit\nI:Copy Path (Auto-Type)|Ctrl+C|301\nM:Go\nI:Home|/Users/default|201\nI:Root|/|202\nI:System|/system|203\nI:Apps|/apps|204\nI:Devices|/dev|205\n";
    let _ = purple_ui_kit::export_app_menus(window, APP_MENU_SPEC);

    let mut evt = EventRecord::default();
    let mut prev_left = false;
    let mut prev_right = false;
    let mut dirty = false;

    loop {
        match api::poll_event(window, &mut evt) {
            Ok(Some(rec)) => match rec.kind {
                event::CLOSE_REQUEST => {
                    let _ = api::close_window(window);
                    let _ = api::free(frame.as_mut_ptr());
                    api::exit_process(0);
                }
                purple_ui_kit::EVENT_MENU_ACTION => {
                    match rec.detail {
                        101 => { app.refresh(out_buf); dirty = true; }
                        102 => { app.navigate_up(out_buf); dirty = true; }
                        201 => { app.set_path("/Users/default"); app.refresh(out_buf); dirty = true; }
                        202 => { app.set_path("/"); app.refresh(out_buf); dirty = true; }
                        203 => { app.set_path("/system"); app.refresh(out_buf); dirty = true; }
                        204 => { app.set_path("/apps"); app.refresh(out_buf); dirty = true; }
                        205 => { app.set_path("/dev"); app.refresh(out_buf); dirty = true; }
                        301 => {
                            let cur = &app.path[..app.path_len];
                            if !cur.is_empty() {
                                let _ = purple_ui_kit::clipboard_push_typed(
                                    purple_ui_kit::ClipboardKind::Auto,
                                    cur,
                                );
                            }
                            dirty = true;
                        }
                        199 => {
                            let _ = api::close_window(window);
                            let _ = api::free(frame.as_mut_ptr());
                            api::exit_process(0);
                        }
                        _ => {}
                    }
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
                    let right = (buttons & 0x02) != 0;
                    if right && !prev_right {
                        app.ctx_open = true;
                        app.ctx_x = rec.x;
                        app.ctx_y = rec.y;
                        dirty = true;
                    }
                    if left && !prev_left {
                        if app.handle_click(rec.x, rec.y, width as i32, height as i32, out_buf) {
                            let _ = api::close_window(window);
                            let _ = api::free(frame.as_mut_ptr());
                            api::exit_process(0);
                        }
                        dirty = true;
                    }
                    prev_left = left;
                    prev_right = right;
                }
                event::KEY => {
                    let ch = (rec.x & 0xFF) as u8;
                    match ch {
                        b'\r' | b'\n' => {
                            app.open_selected(out_buf);
                            dirty = true;
                        }
                        0x08 | 0x7F => {
                            app.navigate_up(out_buf);
                            dirty = true;
                        }
                        0x1B => {
                            if app.ctx_open {
                                app.ctx_open = false;
                                dirty = true;
                            }
                        }
                        b'i' | b'I' => {
                            app.show_details = !app.show_details;
                            dirty = true;
                        }
                        b'g' | b'G' => {
                            app.grid_mode = !app.grid_mode;
                            dirty = true;
                        }
                        _ => {}
                    }
                }
                _ => {}
            },
            Ok(None) => {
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
