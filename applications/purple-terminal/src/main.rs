//! Native Ring-3 Purple Terminal (`.apapplication`).
//!
//! Plain modern Ghostty/Kitty-style frosted-glass terminal running entirely in
//! userspace via `purple-application-api` (`set_glass`, `present`, `poll_event`,
//! `SYS_SHELL_COMMAND`, `SYS_SHELL_PROMPT`, and `SYS_CLIPBOARD_*`).

#![no_std]
#![no_main]

use core::ffi::CStr;
use core::panic::PanicInfo;
use purple_application_api::{self as api, event, EventRecord};
use purple_ui_kit::{
    alloc_framebuffer, clipboard_get, clipboard_push, init_glass_window, resize_framebuffer,
    shell_command, shell_prompt, Canvas, Rect,
};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    api::exit_process(1)
}

const TITLE: &[u8] = b"Purple Terminal\0";
const DEFAULT_W: u64 = 780;
const DEFAULT_H: u64 = 480;

const TAB_BAR_H: i32 = 40;
const FOOTER_H: i32 = 28;
const PAD_X: i32 = 16;
const PAD_Y: i32 = 12;
const LINE_H: i32 = 18;

const MAX_TABS: usize = 4;
const MAX_LINES: usize = 160;
const LINE_CAP: usize = 120;
const INPUT_CAP: usize = 160;
const HIST_CAP: usize = 16;

// Lucide 18x18 icon indices in assets/lucide_terminal.alpha:
// 0: terminal, 1: plus, 2: minus, 3: square, 4: x
const LUCIDE_TERMINAL: &[u8; 5 * 18 * 18] = include_bytes!("../assets/lucide_terminal.alpha");
const ICO_TERM: usize = 0;
const ICO_PLUS: usize = 1;
const ICO_MINUS: usize = 2;
const ICO_SQUARE: usize = 3;
const ICO_X: usize = 4;

// Line kind tags for clean subtle coloring without heavy cards
const KIND_BANNER: u8 = 0;
const KIND_CMD: u8 = 1;
const KIND_OUT: u8 = 2;
const KIND_DIR: u8 = 3;
const KIND_ERR: u8 = 4;

#[derive(Clone, Copy)]
struct Line {
    kind: u8,
    len: u8,
    buf: [u8; LINE_CAP],
}

impl Line {
    const fn empty() -> Self {
        Self {
            kind: KIND_OUT,
            len: 0,
            buf: [0; LINE_CAP],
        }
    }

    fn set(&mut self, kind: u8, text: &str) {
        self.kind = kind;
        let bytes = text.as_bytes();
        let n = bytes.len().min(LINE_CAP);
        self.buf[..n].copy_from_slice(&bytes[..n]);
        self.len = n as u8;
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len as usize]).unwrap_or("")
    }
}

struct Tab {
    active: bool,
    id: u8,
    lines: [Line; MAX_LINES],
    line_count: usize,
    scroll: usize,
    input: [u8; INPUT_CAP],
    input_len: usize,
    prompt: [u8; 64],
    prompt_len: usize,
    history: [[u8; INPUT_CAP]; HIST_CAP],
    hist_lens: [u8; HIST_CAP],
    hist_count: usize,
    hist_pos: usize,
}

impl Tab {
    const fn empty() -> Self {
        Self {
            active: false,
            id: 1,
            lines: [Line::empty(); MAX_LINES],
            line_count: 0,
            scroll: 0,
            input: [0; INPUT_CAP],
            input_len: 0,
            prompt: [0; 64],
            prompt_len: 0,
            history: [[0; INPUT_CAP]; HIST_CAP],
            hist_lens: [0; HIST_CAP],
            hist_count: 0,
            hist_pos: 0,
        }
    }

    fn init(&mut self, id: u8) {
        self.active = true;
        self.id = id;
        self.line_count = 0;
        self.scroll = 0;
        self.input_len = 0;
        self.hist_count = 0;
        self.hist_pos = 0;
        self.refresh_prompt();
        self.push_line(KIND_BANNER, "AegisShell | Type help for commands.");
    }

    fn refresh_prompt(&mut self) {
        if let Ok(n) = shell_prompt(&mut self.prompt) {
            if n > 0 {
                self.prompt_len = n;
                return;
            }
        }
        let fallback = b"PurpleOS@User ~$ ";
        self.prompt[..fallback.len()].copy_from_slice(fallback);
        self.prompt_len = fallback.len();
    }

    fn prompt_str(&self) -> &str {
        core::str::from_utf8(&self.prompt[..self.prompt_len]).unwrap_or("PurpleOS@User ~$ ")
    }

    fn push_line(&mut self, kind: u8, text: &str) {
        if self.line_count >= MAX_LINES {
            self.lines.copy_within(1..MAX_LINES, 0);
            self.line_count = MAX_LINES - 1;
        }
        self.lines[self.line_count].set(kind, text);
        self.line_count += 1;
        self.scroll = 0;
    }

    fn push_output(&mut self, raw: &str) {
        for line in raw.split('\n') {
            let trimmed = line.trim_end_matches('\r');
            if trimmed.is_empty() {
                continue;
            }
            let kind = if trimmed.starts_with("Error")
                || trimmed.starts_with("Unknown")
                || trimmed.starts_with("error:")
            {
                KIND_ERR
            } else if trimmed.starts_with("Boot ") || trimmed.contains("System ") {
                KIND_DIR
            } else {
                KIND_OUT
            };
            let bytes = trimmed.as_bytes();
            let mut off = 0;
            let wrap = 92;
            while off < bytes.len() {
                let end = (off + wrap).min(bytes.len());
                if let Ok(seg) = core::str::from_utf8(&bytes[off..end]) {
                    self.push_line(kind, seg);
                }
                off = end;
            }
        }
    }

    fn submit(&mut self, out_buf: &mut [u8]) -> bool {
        let mut cmd_copy = [0u8; INPUT_CAP];
        let len = self.input_len;
        cmd_copy[..len].copy_from_slice(&self.input[..len]);
        self.input_len = 0;

        let cmd = core::str::from_utf8(&cmd_copy[..len]).unwrap_or("").trim();

        let mut echo = [0u8; LINE_CAP];
        let p = self.prompt_str().as_bytes();
        let pn = p.len().min(LINE_CAP);
        echo[..pn].copy_from_slice(&p[..pn]);
        let rem = LINE_CAP.saturating_sub(pn);
        let cn = cmd.len().min(rem);
        echo[pn..pn + cn].copy_from_slice(&cmd.as_bytes()[..cn]);
        if let Ok(s) = core::str::from_utf8(&echo[..pn + cn]) {
            self.push_line(KIND_CMD, s);
        }

        if cmd.is_empty() {
            return false;
        }

        if self.hist_count < HIST_CAP {
            self.history[self.hist_count][..len].copy_from_slice(&cmd_copy[..len]);
            self.hist_lens[self.hist_count] = len as u8;
            self.hist_count += 1;
        } else {
            self.history.copy_within(1..HIST_CAP, 0);
            self.hist_lens.copy_within(1..HIST_CAP, 0);
            self.history[HIST_CAP - 1][..len].copy_from_slice(&cmd_copy[..len]);
            self.hist_lens[HIST_CAP - 1] = len as u8;
        }
        self.hist_pos = self.hist_count;

        if cmd == "clear" {
            self.line_count = 0;
            self.scroll = 0;
            return false;
        }
        if cmd == "exit" {
            return true;
        }

        match shell_command(cmd, out_buf) {
            Ok(n) => {
                if let Ok(text) = core::str::from_utf8(&out_buf[..n]) {
                    self.push_output(text);
                }
            }
            Err(_) => {
                self.push_line(KIND_ERR, "Command rejected or shell capability unavailable.");
            }
        }
        self.refresh_prompt();
        false
    }
}

struct AppState {
    tabs: [Tab; MAX_TABS],
    active_tab: usize,
    next_id: u8,
    status_hint: [u8; 48],
    status_hint_len: usize,
}

impl AppState {
    const fn new() -> Self {
        Self {
            tabs: [Tab::empty(), Tab::empty(), Tab::empty(), Tab::empty()],
            active_tab: 0,
            next_id: 2,
            status_hint: [0; 48],
            status_hint_len: 0,
        }
    }

    fn init(&mut self) {
        self.tabs[0].init(1);
        self.active_tab = 0;
        self.next_id = 2;
        self.set_hint("AegisShell  |  Ready");
    }

    fn set_hint(&mut self, s: &str) {
        let b = s.as_bytes();
        let n = b.len().min(self.status_hint.len());
        self.status_hint[..n].copy_from_slice(&b[..n]);
        self.status_hint_len = n;
    }

    fn hint_str(&self) -> &str {
        core::str::from_utf8(&self.status_hint[..self.status_hint_len])
            .unwrap_or("AegisShell  |  Ready")
    }

    fn add_tab(&mut self) {
        for i in 0..MAX_TABS {
            if !self.tabs[i].active {
                let id = self.next_id;
                self.next_id = self.next_id.wrapping_add(1).max(1);
                self.tabs[i].init(id);
                self.active_tab = i;
                return;
            }
        }
    }

    fn close_tab(&mut self, idx: usize) -> bool {
        if idx >= MAX_TABS || !self.tabs[idx].active {
            return false;
        }
        self.tabs[idx].active = false;
        let mut first_alive = None;
        for i in 0..MAX_TABS {
            if self.tabs[i].active {
                first_alive = Some(i);
                break;
            }
        }
        match first_alive {
            Some(i) => {
                self.active_tab = i;
                false
            }
            None => true,
        }
    }

    fn render(&self, canvas: &mut Canvas<'_>) {
        let w = canvas.width as i32;
        let h = canvas.height as i32;

        // 1. Translucent obsidian-amethyst glass backdrop
        canvas.clear(0xD610_0A1C);
        canvas.stroke_rounded_rect(0, 0, w, h, 0, 0x44C4_B5FD);

        // 2. Unified frosted tab bar
        canvas.fill_rect(0, 0, w, TAB_BAR_H, 0x6215_0D24);
        canvas.draw_hline(0, TAB_BAR_H - 1, w, 0x33C4_B5FD);

        // Left terminal icon badge
        canvas.fill_rounded_rect(10, 8, 26, 24, 6, 0x33A8_55F7);
        canvas.draw_lucide_18(LUCIDE_TERMINAL, ICO_TERM, 14, 11, 0xFFE9_D5FF);

        // Tabs
        let mut tx = 44;
        for i in 0..MAX_TABS {
            if !self.tabs[i].active {
                continue;
            }
            let is_active = i == self.active_tab;
            let tab_w = 112;
            if is_active {
                canvas.fill_rounded_rect(tx, 6, tab_w, 28, 7, 0x6A26_1840);
                canvas.stroke_rounded_rect(tx, 6, tab_w, 28, 7, 0x55A8_55F7);
                canvas.fill_rect(tx + 10, 6, tab_w - 20, 2, 0xFFA8_55F7);
            } else {
                canvas.fill_rounded_rect(tx, 8, tab_w, 24, 6, 0x261B_122E);
            }
            let mut label = [b'S', b'h', b'e', b'l', b'l', b' ', b'1'];
            label[6] = b'0' + (self.tabs[i].id % 10);
            let label_str = core::str::from_utf8(&label).unwrap_or("Shell");
            let fg = if is_active { 0xFFF8_FAFC } else { 0xFFB8_A9D4 };
            canvas.draw_text(tx + 12, 12, label_str, fg, is_active);
            canvas.draw_lucide_18(LUCIDE_TERMINAL, ICO_X, tx + tab_w - 22, 11, 0xFF9E_8FC0);
            tx += tab_w + 6;
        }

        // '+' new tab button
        canvas.fill_rounded_rect(tx, 9, 24, 22, 6, 0x2A23_173B);
        canvas.draw_lucide_18(LUCIDE_TERMINAL, ICO_PLUS, tx + 3, 11, 0xFFD8_B4FE);

        // Right-side minimal window controls (-, [], x)
        let close_x = w - 32;
        let max_x = w - 60;
        let min_x = w - 88;
        canvas.draw_lucide_18(LUCIDE_TERMINAL, ICO_MINUS, min_x, 11, 0xFFB8_A9D4);
        canvas.draw_lucide_18(LUCIDE_TERMINAL, ICO_SQUARE, max_x, 11, 0xFFB8_A9D4);
        canvas.draw_lucide_18(LUCIDE_TERMINAL, ICO_X, close_x, 11, 0xFFE2_D8F8);

        // 3. Plain monospace terminal text stream
        let body_top = TAB_BAR_H + PAD_Y;
        let body_bottom = h - FOOTER_H - 8;
        let visible_rows = ((body_bottom - body_top) / LINE_H).max(1) as usize;
        let tab = &self.tabs[self.active_tab];

        let total = tab.line_count + 1;
        let max_scroll = total.saturating_sub(visible_rows);
        let scroll = tab.scroll.min(max_scroll);
        let end_idx = total.saturating_sub(scroll);
        let start_idx = end_idx.saturating_sub(visible_rows);

        let mut cy = body_top;
        for idx in start_idx..end_idx {
            if idx < tab.line_count {
                let line = &tab.lines[idx];
                let text = line.as_str();
                match line.kind {
                    KIND_BANNER => {
                        canvas.draw_mono_clipped(PAD_X, cy, text, w - PAD_X * 2, 0xFFB4_A6D4, false);
                    }
                    KIND_CMD => {
                        if let Some(dollar) = text.find("$ ") {
                            let split = dollar + 2;
                            canvas.draw_mono(PAD_X, cy, &text[..split], 0xFFC0_84FC, true);
                            canvas.draw_mono_clipped(
                                PAD_X + (split as i32) * 8,
                                cy,
                                &text[split..],
                                w - PAD_X * 2 - (split as i32) * 8,
                                0xFFF8_FAFC,
                                false,
                            );
                        } else {
                            canvas.draw_mono_clipped(PAD_X, cy, text, w - PAD_X * 2, 0xFFF8_FAFC, false);
                        }
                    }
                    KIND_DIR => {
                        canvas.draw_mono_clipped(PAD_X, cy, text, w - PAD_X * 2, 0xFF7D_D3FC, false);
                    }
                    KIND_ERR => {
                        canvas.draw_mono_clipped(PAD_X, cy, text, w - PAD_X * 2, 0xFFFB_7185, false);
                    }
                    _ => {
                        canvas.draw_mono_clipped(PAD_X, cy, text, w - PAD_X * 2, 0xFFE8_E2F5, false);
                    }
                }
            } else {
                let prompt = tab.prompt_str();
                canvas.draw_mono(PAD_X, cy, prompt, 0xFFC0_84FC, true);
                let px = PAD_X + (prompt.len() as i32) * 8;
                let inp = core::str::from_utf8(&tab.input[..tab.input_len]).unwrap_or("");
                canvas.draw_mono_clipped(px, cy, inp, w - px - PAD_X - 12, 0xFFF8_FAFC, false);
                let cursor_x = (px + (inp.len() as i32) * 8).min(w - PAD_X - 10);
                canvas.fill_rounded_rect(cursor_x - 2, cy - 1, 13, 18, 3, 0x44A8_55F7);
                canvas.fill_rect(cursor_x, cy + 1, 9, 14, 0xFFA8_55F7);
            }
            cy += LINE_H;
        }

        // 4. Quiet bottom status bar
        let foot_y = h - FOOTER_H;
        canvas.fill_rect(0, foot_y, w, FOOTER_H, 0x5812_0B20);
        canvas.draw_hline(0, foot_y, w, 0x2EC4_B5FD);
        canvas.draw_text(PAD_X, foot_y + 6, self.hint_str(), 0xFF9F_91BD, false);
        canvas.draw_text(w - 154, foot_y + 6, "Ctrl+C/V  |  UTF-8", 0xFF8B_7DA8, false);
    }

    fn handle_click(&mut self, x: i32, y: i32, w: i32) -> bool {
        if y < TAB_BAR_H {
            if Rect::new(w - 36, 4, 32, 32).contains(x, y) {
                return true;
            }
            let mut tx = 44;
            for i in 0..MAX_TABS {
                if !self.tabs[i].active {
                    continue;
                }
                let tab_w = 112;
                let close_rect = Rect::new(tx + tab_w - 24, 6, 22, 28);
                if close_rect.contains(x, y) {
                    return self.close_tab(i);
                }
                if Rect::new(tx, 6, tab_w, 28).contains(x, y) {
                    self.active_tab = i;
                    return false;
                }
                tx += tab_w + 6;
            }
            if Rect::new(tx, 6, 28, 28).contains(x, y) {
                self.add_tab();
            }
        }
        false
    }
}

static mut APP: AppState = AppState::new();
static mut SHELL_OUT: [u8; 8192] = [0; 8192];

#[no_mangle]
pub extern "C" fn _start() -> ! {
    let title = unsafe { CStr::from_bytes_with_nul_unchecked(TITLE) };
    let (window, mut width, mut height) = init_glass_window(title, DEFAULT_W, DEFAULT_H);
    let mut frame = alloc_framebuffer(width, height);

    let app = unsafe { &mut *core::ptr::addr_of_mut!(APP) };
    let out_buf = unsafe { &mut *core::ptr::addr_of_mut!(SHELL_OUT) };
    app.init();

    {
        let mut canvas = Canvas::new(frame, width, height);
        app.render(&mut canvas);
    }
    let _ = api::present(window, frame);

    const APP_MENU_SPEC: &str = "M:Shell\nI:New Tab|Ctrl+T|101\nI:Clear Screen|Ctrl+L|102\nI:Run ktest||103\nI:Close Window|Ctrl+Q|199\nM:Edit\nI:Copy Input|Ctrl+C|202\nI:Paste Text|Ctrl+V|203\nI:Paste File Path||204\nI:Clear Input|Esc|201\nM:View\nI:Scroll to Bottom||301\nI:Scroll Up|PgUp|302\nI:Scroll Down|PgDn|303\n";
    let _ = purple_ui_kit::export_app_menus(window, APP_MENU_SPEC);

    let mut evt = EventRecord::default();
    let mut prev_left = false;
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
                        101 => {
                            app.add_tab();
                            dirty = true;
                        }
                        102 => {
                            let tab = &mut app.tabs[app.active_tab];
                            tab.line_count = 0;
                            tab.scroll = 0;
                            dirty = true;
                        }
                        103 => {
                            let tab = &mut app.tabs[app.active_tab];
                            tab.input[..5].copy_from_slice(b"ktest");
                            tab.input_len = 5;
                            tab.submit(out_buf);
                            dirty = true;
                        }
                        201 => {
                            app.tabs[app.active_tab].input_len = 0;
                            dirty = true;
                        }
                        202 => {
                            let tab = &app.tabs[app.active_tab];
                            if tab.input_len > 0 {
                                let _ = purple_ui_kit::clipboard_push_typed(
                                    purple_ui_kit::ClipboardKind::Text,
                                    &tab.input[..tab.input_len],
                                );
                            }
                            dirty = true;
                        }
                        203 => {
                            let mut cbuf = [0u8; 160];
                            if let Ok((_k, n)) = purple_ui_kit::clipboard_get_typed(purple_ui_kit::ClipboardKind::Text, &mut cbuf) {
                                let tab = &mut app.tabs[app.active_tab];
                                for &b in &cbuf[..n] {
                                    if tab.input_len < tab.input.len() && b >= 0x20 && b <= 0x7E {
                                        tab.input[tab.input_len] = b;
                                        tab.input_len += 1;
                                    }
                                }
                                dirty = true;
                            }
                        }
                        204 => {
                            let mut cbuf = [0u8; 160];
                            if let Ok((_k, n)) = purple_ui_kit::clipboard_get_typed(purple_ui_kit::ClipboardKind::File, &mut cbuf) {
                                let tab = &mut app.tabs[app.active_tab];
                                for &b in &cbuf[..n] {
                                    if tab.input_len < tab.input.len() && b >= 0x20 && b <= 0x7E {
                                        tab.input[tab.input_len] = b;
                                        tab.input_len += 1;
                                    }
                                }
                                dirty = true;
                            }
                        }
                        301 => {
                            app.tabs[app.active_tab].scroll = 0;
                            dirty = true;
                        }
                        302 => {
                            app.tabs[app.active_tab].scroll = app.tabs[app.active_tab].scroll.saturating_add(6);
                            dirty = true;
                        }
                        303 => {
                            app.tabs[app.active_tab].scroll = app.tabs[app.active_tab].scroll.saturating_sub(6);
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
                    let wheel = (rec.detail >> 8) as i8;
                    if wheel != 0 {
                        let tab = &mut app.tabs[app.active_tab];
                        if wheel > 0 {
                            tab.scroll = tab.scroll.saturating_add(3);
                        } else {
                            tab.scroll = tab.scroll.saturating_sub(3);
                        }
                        dirty = true;
                    }
                    if left && !prev_left {
                        if app.handle_click(rec.x, rec.y, width as i32) {
                            let _ = api::close_window(window);
                            let _ = api::free(frame.as_mut_ptr());
                            api::exit_process(0);
                        }
                        dirty = true;
                    }
                    prev_left = left;
                }
                event::KEY => {
                    let ch = (rec.x & 0xFF) as u8;
                    match ch {
                        b'\r' | b'\n' => {
                            let tab = &mut app.tabs[app.active_tab];
                            if tab.submit(out_buf) {
                                let _ = api::close_window(window);
                                let _ = api::free(frame.as_mut_ptr());
                                api::exit_process(0);
                            }
                            app.set_hint("AegisShell  |  Ready");
                            dirty = true;
                        }
                        0x03 => {
                            // Ctrl+C: copy current input (or last line) to clipboard
                            let tab = &app.tabs[app.active_tab];
                            let copied = if tab.input_len > 0 {
                                core::str::from_utf8(&tab.input[..tab.input_len]).unwrap_or("")
                            } else if tab.line_count > 0 {
                                tab.lines[tab.line_count - 1].as_str()
                            } else {
                                ""
                            };
                            if !copied.is_empty() && clipboard_push(copied).is_ok() {
                                app.set_hint("AegisShell  |  Copied to clipboard");
                                dirty = true;
                            }
                        }
                        0x16 => {
                            // Ctrl+V: paste from system clipboard into active input
                            let mut clip = [0u8; 256];
                            if let Ok(n) = clipboard_get(0, &mut clip) {
                                let tab = &mut app.tabs[app.active_tab];
                                for &b in &clip[..n] {
                                    if (0x20..=0x7E).contains(&b) && tab.input_len < INPUT_CAP {
                                        tab.input[tab.input_len] = b;
                                        tab.input_len += 1;
                                    }
                                }
                                tab.scroll = 0;
                                app.set_hint("AegisShell  |  Pasted from clipboard");
                                dirty = true;
                            }
                        }
                        0x08 | 0x7F => {
                            let tab = &mut app.tabs[app.active_tab];
                            if tab.input_len > 0 {
                                tab.input_len -= 1;
                                dirty = true;
                            }
                        }
                        0x0C => {
                            let tab = &mut app.tabs[app.active_tab];
                            tab.line_count = 0;
                            tab.scroll = 0;
                            dirty = true;
                        }
                        0x20..=0x7E => {
                            let tab = &mut app.tabs[app.active_tab];
                            if tab.input_len < INPUT_CAP {
                                tab.input[tab.input_len] = ch;
                                tab.input_len += 1;
                                tab.scroll = 0;
                                dirty = true;
                            }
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
