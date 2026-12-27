//! Native Ring-3 Purple Settings (`.apapplication`).
//!
//! Frosted liquid-glass 8-tab system settings application running in userspace
//! via `purple-application-api` (`set_glass`, `present`, `poll_event`),
//! `SYS_PREFERENCE_SET`, and `SYS_SHELL_COMMAND` (`wifi`, `power`, `timesync`, `date`).

#![no_std]
#![no_main]

use core::ffi::CStr;
use core::panic::PanicInfo;
use purple_application_api::{self as api, event, EventRecord};
use purple_ui_kit::{
    alloc_framebuffer, fmt_u64, init_glass_window, monitor_snapshot, preference_set,
    resize_framebuffer, shell_command, Canvas, MonitorSnapshot, Rect,
};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    api::exit_process(1)
}

const TITLE: &[u8] = b"Purple Settings\0";
const DEFAULT_W: u64 = 822;
const DEFAULT_H: u64 = 508;
const SIDEBAR_W: i32 = 236;
const TITLEBAR_H: i32 = 44;

const TABS: [&str; 8] = [
    "Appearance & Glass",
    "Display & Scale",
    "Network & Wi-Fi",
    "Sound & Media",
    "Power & Thermal",
    "Time & Region",
    "Security & Aegis",
    "About This PC",
];

const ACCENTS: [(&str, u32, &[u8]); 5] = [
    ("Violet", 0xFFA8_55F7, b"violet\0"),
    ("Amethyst", 0xFFC0_84FC, b"amethyst\0"),
    ("Cyan", 0xFF38_BDF8, b"cyan\0"),
    ("Emerald", 0xFF34_D399, b"emerald\0"),
    ("Rose", 0xFFFB_7185, b"rose\0"),
];

const LUCIDE_SETTINGS: &[u8; 8 * 18 * 18] = include_bytes!("../assets/lucide_settings.alpha");
const THUMB_LIQUID_VIOLET: &[u8; 260 * 84 * 3] =
    include_bytes!("../assets/thumb_liquid_violet.rgb");
const THUMB_OBSIDIAN_FLOW: &[u8; 260 * 84 * 3] =
    include_bytes!("../assets/thumb_obsidian_flow.rgb");

struct SettingsApp {
    active_tab: usize,
    snap: MonitorSnapshot,
    accent_idx: usize,
    wallpaper_idx: usize,
    info_buf: [u8; 1024],
    info_len: usize,
    // Interactive Wi-Fi connect fields (tab 2)
    ssid: [u8; 32],
    ssid_len: usize,
    pass: [u8; 48],
    pass_len: usize,
    focus_field: u8, // 0=none, 1=ssid, 2=pass
    // Loaded .apdrv driver modules dropdown (tab 7)
    drivers_buf: [u8; 2048],
    drivers_len: usize,
    drivers_open: bool,
    drivers_scroll: usize,
}

impl SettingsApp {
    const fn new() -> Self {
        Self {
            active_tab: 0,
            snap: MonitorSnapshot::EMPTY,
            accent_idx: 0,
            wallpaper_idx: 0,
            info_buf: [0; 1024],
            info_len: 0,
            ssid: [0; 32],
            ssid_len: 0,
            pass: [0; 48],
            pass_len: 0,
            focus_field: 0,
            drivers_buf: [0; 2048],
            drivers_len: 0,
            drivers_open: false,
            drivers_scroll: 0,
        }
    }

    fn run_info_cmd(&mut self, cmd: &str, out_buf: &mut [u8]) {
        self.info_len = 0;
        if let Ok(n) = shell_command(cmd, out_buf) {
            let take = n.min(self.info_buf.len());
            self.info_buf[..take].copy_from_slice(&out_buf[..take]);
            self.info_len = take;
        }
    }

    fn load_tab_info(&mut self, out_buf: &mut [u8]) {
        self.info_len = 0;
        if self.active_tab == 7 {
            let _ = monitor_snapshot(&mut self.snap);
            self.run_info_cmd("uname", out_buf);
            self.drivers_len = 0;
            self.drivers_scroll = 0;
            if let Ok(n) = shell_command("lsmod", out_buf) {
                let take = n.min(self.drivers_buf.len());
                self.drivers_buf[..take].copy_from_slice(&out_buf[..take]);
                self.drivers_len = take;
            }
            return;
        }
        let cmd = match self.active_tab {
            2 => "wifi status",
            4 => "power",
            5 => "date",
            6 => "aegisfs status",
            _ => return,
        };
        self.run_info_cmd(cmd, out_buf);
    }

    fn wifi_connect(&mut self, out_buf: &mut [u8]) {
        if self.ssid_len == 0 {
            let msg = b"Enter an SSID before connecting.";
            self.info_buf[..msg.len()].copy_from_slice(msg);
            self.info_len = msg.len();
            return;
        }
        let mut cmd = [0u8; 128];
        let prefix = b"wifi connect ";
        let mut pos = prefix.len();
        cmd[..pos].copy_from_slice(prefix);
        cmd[pos..pos + self.ssid_len].copy_from_slice(&self.ssid[..self.ssid_len]);
        pos += self.ssid_len;
        if self.pass_len > 0 && pos + 1 + self.pass_len < cmd.len() {
            cmd[pos] = b' ';
            pos += 1;
            cmd[pos..pos + self.pass_len].copy_from_slice(&self.pass[..self.pass_len]);
            pos += self.pass_len;
        }
        if let Ok(s) = core::str::from_utf8(&cmd[..pos]) {
            self.run_info_cmd(s, out_buf);
        }
    }

    fn render(&self, canvas: &mut Canvas<'_>) {
        let w = canvas.width as i32;
        let h = canvas.height as i32;
        let accent = ACCENTS[self.accent_idx].1;

        canvas.clear(0xD211_0B1E);
        canvas.stroke_rounded_rect(0, 0, w, h, 0, 0x44C4_B5FD);

        // Titlebar
        canvas.fill_rect(0, 0, w, TITLEBAR_H, 0x6216_0E28);
        canvas.draw_hline(0, TITLEBAR_H - 1, w, 0x33C4_B5FD);
        canvas.draw_text(18, 14, "Purple Settings", 0xFFF8_FAFC, true);
        canvas.fill_rounded_rect(w - 38, 10, 26, 24, 6, 0x332B_1B47);
        canvas.draw_text(w - 29, 14, "x", 0xFFE2_D8F8, false);

        // Left sidebar
        canvas.fill_rect(0, TITLEBAR_H, SIDEBAR_W, h - TITLEBAR_H, 0x5212_0B22);
        canvas.draw_vline(SIDEBAR_W - 1, TITLEBAR_H, h - TITLEBAR_H, 0x2EC4_B5FD);

        for (i, label) in TABS.iter().enumerate() {
            let ry = TITLEBAR_H + 14 + (i as i32) * 38;
            let active = i == self.active_tab;
            if active {
                canvas.fill_rounded_rect(10, ry, SIDEBAR_W - 20, 32, 8, 0x55A8_55F7);
                canvas.stroke_rounded_rect(10, ry, SIDEBAR_W - 20, 32, 8, 0x66D8_B4FE);
            }
            canvas.draw_lucide_18(
                LUCIDE_SETTINGS,
                i,
                18,
                ry + 7,
                if active { 0xFFFF_FFFF } else { 0xFFC4_B5FD },
            );
            canvas.draw_text(
                44,
                ry + 8,
                label,
                if active { 0xFFFF_FFFF } else { 0xFFE2_D8F8 },
                active,
            );
        }

        // Right content pane
        let px = SIDEBAR_W + 24;
        let py = TITLEBAR_H + 20;
        let pw = (w - SIDEBAR_W - 48).max(160);
        canvas.draw_text(px, py, TABS[self.active_tab], 0xFFF8_FAFC, true);
        canvas.draw_hline(px, py + 24, pw, 0x2EC4_B5FD);

        match self.active_tab {
            0 => {
                canvas.draw_text(px, py + 40, "Wallpaper", 0xFFC4_B5FD, true);
                let t1_x = px;
                let t2_x = px + 276;
                let ty = py + 64;
                canvas.draw_rgb24(THUMB_LIQUID_VIOLET, 260, 84, t1_x, ty);
                canvas.stroke_rounded_rect(
                    t1_x - 2,
                    ty - 2,
                    264,
                    88,
                    4,
                    if self.wallpaper_idx == 0 { accent } else { 0x33C4_B5FD },
                );
                canvas.draw_text(t1_x, ty + 92, "Liquid Violet", 0xFFE2_D8F8, self.wallpaper_idx == 0);

                canvas.draw_rgb24(THUMB_OBSIDIAN_FLOW, 260, 84, t2_x, ty);
                canvas.stroke_rounded_rect(
                    t2_x - 2,
                    ty - 2,
                    264,
                    88,
                    4,
                    if self.wallpaper_idx == 1 { accent } else { 0x33C4_B5FD },
                );
                canvas.draw_text(t2_x, ty + 92, "Obsidian Flow", 0xFFE2_D8F8, self.wallpaper_idx == 1);

                canvas.draw_text(px, ty + 132, "Accent Color", 0xFFC4_B5FD, true);
                for (i, (name, col, _)) in ACCENTS.iter().enumerate() {
                    let sx = px + (i as i32) * 104;
                    let sy = ty + 158;
                    let sel = i == self.accent_idx;
                    canvas.fill_rounded_rect(sx, sy, 94, 34, 8, if sel { 0x552B_1B47 } else { 0x3316_0E28 });
                    canvas.stroke_rounded_rect(sx, sy, 94, 34, 8, if sel { *col } else { 0x33C4_B5FD });
                    canvas.fill_rounded_rect(sx + 8, sy + 9, 16, 16, 8, *col);
                    canvas.draw_text(sx + 30, sy + 9, name, 0xFFF3_E8FF, sel);
                }

                canvas.draw_text(
                    px,
                    ty + 216,
                    "Glassy Engine: 160x100 2-pass Gaussian Acrylic (Active)",
                    0xFF9F_8EC4,
                    false,
                );
            }
            1 => {
                canvas.draw_text(px, py + 44, "Display: VirtIO / UEFI GOP 32-bit XRGB", 0xFFE8_E2F5, false);
                canvas.draw_text(px, py + 72, "Scale: 100% Native", 0xFFE8_E2F5, false);
                canvas.draw_text(px, py + 100, "Compositor: Glassy Engine v2 (Ring-3 ARGB Glass)", 0xFFB8_A9D4, false);
            }
            2 => {
                // Interactive Wi-Fi Connect Panel (Intel iwlwifi, Killer, Realtek rtlwifi)
                canvas.draw_text(px, py + 38, "Connect to Wi-Fi (Intel / Killer / Realtek)", 0xFFC4_B5FD, true);

                // SSID input
                let ssid_y = py + 64;
                canvas.draw_text(px, ssid_y + 7, "SSID:", 0xFFB8_A9D4, false);
                let box_x = px + 92;
                let box_w = (pw - 96).min(360);
                canvas.fill_rounded_rect(box_x, ssid_y, box_w, 28, 6, 0x5510_0A1C);
                canvas.stroke_rounded_rect(
                    box_x,
                    ssid_y,
                    box_w,
                    28,
                    6,
                    if self.focus_field == 1 { accent } else { 0x44C4_B5FD },
                );
                let ssid_s = core::str::from_utf8(&self.ssid[..self.ssid_len]).unwrap_or("");
                if ssid_s.is_empty() {
                    canvas.draw_text(box_x + 10, ssid_y + 6, "Click to type network name...", 0xFF7B_6D96, false);
                } else {
                    canvas.draw_text_clipped(box_x + 10, ssid_y + 6, ssid_s, box_w - 20, 0xFFF8_FAFC, false);
                }

                // Passphrase input
                let pass_y = py + 102;
                canvas.draw_text(px, pass_y + 7, "Password:", 0xFFB8_A9D4, false);
                canvas.fill_rounded_rect(box_x, pass_y, box_w, 28, 6, 0x5510_0A1C);
                canvas.stroke_rounded_rect(
                    box_x,
                    pass_y,
                    box_w,
                    28,
                    6,
                    if self.focus_field == 2 { accent } else { 0x44C4_B5FD },
                );
                if self.pass_len == 0 {
                    canvas.draw_text(box_x + 10, pass_y + 6, "WPA2/WPA3 passphrase (optional)", 0xFF7B_6D96, false);
                } else {
                    let mut mask = [b'*'; 48];
                    let mn = self.pass_len.min(48);
                    let mask_s = core::str::from_utf8(&mask[..mn]).unwrap_or("****");
                    canvas.draw_text_clipped(box_x + 10, pass_y + 6, mask_s, box_w - 20, 0xFFF8_FAFC, false);
                    let _ = &mut mask;
                }

                // Action buttons: Scan, Connect, Disconnect
                let btn_y = py + 142;
                canvas.fill_rounded_rect(px, btn_y, 108, 30, 7, 0x442B_1B47);
                canvas.stroke_rounded_rect(px, btn_y, 108, 30, 7, 0x55C4_B5FD);
                canvas.draw_text(px + 20, btn_y + 7, "Scan Wi-Fi", 0xFFF3_E8FF, false);

                canvas.fill_rounded_rect(px + 120, btn_y, 108, 30, 7, 0x66A8_55F7);
                canvas.stroke_rounded_rect(px + 120, btn_y, 108, 30, 7, 0x88E9_D5FF);
                canvas.draw_text(px + 146, btn_y + 7, "Connect", 0xFFFF_FFFF, true);

                canvas.fill_rounded_rect(px + 240, btn_y, 114, 30, 7, 0x442B_1B47);
                canvas.stroke_rounded_rect(px + 240, btn_y, 114, 30, 7, 0x55FB_7185);
                canvas.draw_text(px + 260, btn_y + 7, "Disconnect", 0xFFFDA4AF, false);

                // Live status / scan output box
                let out_y = py + 186;
                canvas.fill_rounded_rect(px, out_y, pw, (h - out_y - 20).max(80), 8, 0x4410_0A1C);
                canvas.stroke_rounded_rect(px, out_y, pw, (h - out_y - 20).max(80), 8, 0x33C4_B5FD);
                let info = core::str::from_utf8(&self.info_buf[..self.info_len]).unwrap_or("");
                let mut ly = out_y + 10;
                for line in info.lines().take(10) {
                    canvas.draw_mono_clipped(px + 10, ly, line.trim_end(), pw - 20, 0xFFE8_E2F5, false);
                    ly += 18;
                }
            }
            5 => {
                // Time & Region with one-click NTP Sync
                canvas.draw_text(px, py + 40, "Network Time Synchronization (SNTP / NTP)", 0xFFC4_B5FD, true);
                let btn_y = py + 68;
                canvas.fill_rounded_rect(px, btn_y, 152, 32, 8, 0x66A8_55F7);
                canvas.stroke_rounded_rect(px, btn_y, 152, 32, 8, 0x88E9_D5FF);
                canvas.draw_text(px + 18, btn_y + 8, "Sync Time (NTP)", 0xFFFF_FFFF, true);

                canvas.draw_text(px + 168, btn_y + 8, "Terminal: timesync  |  ntp", 0xFF9F_8EC4, false);

                let info = core::str::from_utf8(&self.info_buf[..self.info_len]).unwrap_or("");
                let mut ly = py + 118;
                for line in info.lines().take(10) {
                    canvas.draw_mono_clipped(px, ly, line.trim_end(), pw, 0xFFE8_E2F5, false);
                    ly += 20;
                }
            }
            7 => {
                self.render_about_page(canvas, px, py, pw, h, accent);
            }
            4 | 6 => {
                let info = core::str::from_utf8(&self.info_buf[..self.info_len]).unwrap_or("");
                if info.is_empty() {
                    canvas.draw_text(px, py + 44, "Purple OS Aegis64 v0.5.0 (x86_64-unknown-none)", 0xFFE8_E2F5, false);
                    canvas.draw_text(px, py + 72, "Native Ring-3 Userspace Application", 0xFFB8_A9D4, false);
                } else {
                    let mut ly = py + 44;
                    for line in info.lines().take(16) {
                        canvas.draw_mono_clipped(px, ly, line.trim_end(), pw, 0xFFE8_E2F5, false);
                        ly += 20;
                    }
                }
            }
            _ => {
                canvas.draw_text(px, py + 44, "Managed via Aegis64 System Preferences", 0xFFE8_E2F5, false);
                canvas.draw_text(px, py + 72, "All settings persist across boots on AegisFS v4.", 0xFFB8_A9D4, false);
            }
        }
    }

    fn render_about_page(
        &self,
        canvas: &mut Canvas<'_>,
        px: i32,
        py: i32,
        pw: i32,
        h: i32,
        accent: u32,
    ) {
        let mut num_a = [0u8; 24];
        let mut num_b = [0u8; 24];
        let mut line_buf = [0u8; 96];

        // 1. Hero Banner Card
        let hy = py + 34;
        let hh = 82;
        canvas.fill_rounded_rect(px, hy, pw, hh, 12, 0x5818_0F2C);
        canvas.stroke_rounded_rect(px, hy, pw, hh, 12, 0x66C4_B5FD);

        // Glowing Purple OS badge
        canvas.fill_rounded_rect(px + 14, hy + 15, 52, 52, 12, accent);
        canvas.stroke_rounded_rect(px + 14, hy + 15, 52, 52, 12, 0x88FF_FFFF);
        canvas.draw_text(px + 28, hy + 33, "OS", 0xFFFF_FFFF, true);

        canvas.draw_text(px + 80, hy + 16, "Purple OS Aegis64", 0xFFF8_FAFC, true);
        canvas.draw_text(
            px + 80,
            hy + 38,
            "Pure-Rust 64-bit Bare-Metal OS  |  v0.5.0",
            0xFFC4_B5FD,
            false,
        );
        let uname_line = core::str::from_utf8(&self.info_buf[..self.info_len])
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("Aegis64 x86_64-unknown-none");
        canvas.draw_mono_clipped(px + 80, hy + 58, uname_line.trim(), pw - 180, 0xFF9F_8EC4, false);

        // Refresh button inside Hero Card
        let rbtn_x = px + pw - 88;
        let rbtn_y = hy + 25;
        canvas.fill_rounded_rect(rbtn_x, rbtn_y, 74, 30, 8, 0x552B_1B47);
        canvas.stroke_rounded_rect(rbtn_x, rbtn_y, 74, 30, 8, 0x66C4_B5FD);
        canvas.draw_text(rbtn_x + 12, rbtn_y + 7, "Refresh", 0xFFF8_FAFC, false);

        // 2. Hardware Specifications Card
        let hw_y = hy + hh + 14;
        let hw_h = 176;
        canvas.fill_rounded_rect(px, hw_y, pw, hw_h, 12, 0x4815_0D24);
        canvas.stroke_rounded_rect(px, hw_y, pw, hw_h, 12, 0x3EC4_B5FD);
        canvas.draw_text(px + 14, hw_y + 10, "HARDWARE SPECIFICATIONS", 0xFFA7_8BFA, true);
        canvas.draw_hline(px + 14, hw_y + 30, pw - 28, 0x28C4_B5FD);

        let val_x = px + 142;
        let val_w = (pw - 156).max(120);

        // Processor brand
        let brand = core::str::from_utf8(
            &self.snap.cpu_brand[..(self.snap.cpu_brand_len as usize).min(48)],
        )
        .unwrap_or("x86_64 Processor")
        .trim();
        let brand_disp = if brand.is_empty() { "x86_64 Processor" } else { brand };
        canvas.draw_text(px + 14, hw_y + 40, "Processor", 0xFF9F_8EC4, false);
        canvas.draw_text_clipped(val_x, hw_y + 40, brand_disp, val_w, 0xFFF8_FAFC, true);

        // Cores (with live P-core / E-core breakdown when hybrid detected)
        let mut p_cores = 0u32;
        let mut e_cores = 0u32;
        let lim = (self.snap.online_cpus as usize).min(self.snap.core_kinds.len());
        for &k in &self.snap.core_kinds[..lim] {
            if k == 2 {
                p_cores += 1;
            } else if k == 1 {
                e_cores += 1;
            }
        }
        let cores_str = fmt_u64(self.snap.online_cpus as u64, &mut num_a);
        let mut pos = 0usize;
        if p_cores > 0 && e_cores > 0 {
            let p_phys = if p_cores % 2 == 0 { p_cores / 2 } else { p_cores };
            let total_phys = p_phys + e_cores;
            pos = push_str(&mut line_buf, pos, fmt_u64(total_phys as u64, &mut num_b));
            pos = push_str(&mut line_buf, pos, " Cores / ");
            pos = push_str(&mut line_buf, pos, cores_str);
            pos = push_str(&mut line_buf, pos, " Threads (");
            pos = push_str(&mut line_buf, pos, fmt_u64(p_phys as u64, &mut num_b));
            pos = push_str(&mut line_buf, pos, "P/");
            pos = push_str(&mut line_buf, pos, fmt_u64(p_cores as u64, &mut num_b));
            pos = push_str(&mut line_buf, pos, "T + ");
            pos = push_str(&mut line_buf, pos, fmt_u64(e_cores as u64, &mut num_b));
            pos = push_str(&mut line_buf, pos, "E)");
        } else {
            pos = push_str(&mut line_buf, pos, cores_str);
            pos = push_str(&mut line_buf, pos, " Logical Cores (x86_64 SMP)");
        }
        canvas.draw_text(px + 14, hw_y + 66, "CPU Topology", 0xFF9F_8EC4, false);
        canvas.draw_text_clipped(
            val_x,
            hw_y + 66,
            core::str::from_utf8(&line_buf[..pos]).unwrap_or(""),
            val_w,
            0xFF38_BDF8,
            false,
        );

        // Memory (RAM) + usage bar
        let total_mib = self.snap.total_ram_kib / 1024;
        let used_mib = self.snap.used_ram_kib / 1024;
        let total_gib_x10 = (self.snap.total_ram_kib * 10) / (1024 * 1024);
        pos = 0;
        if total_gib_x10 >= 10 {
            pos = push_str(&mut line_buf, pos, fmt_u64(total_gib_x10 / 10, &mut num_a));
            pos = push_str(&mut line_buf, pos, ".");
            pos = push_str(&mut line_buf, pos, fmt_u64(total_gib_x10 % 10, &mut num_b));
            pos = push_str(&mut line_buf, pos, " GiB  (");
        } else {
            pos = push_str(&mut line_buf, pos, fmt_u64(total_mib, &mut num_a));
            pos = push_str(&mut line_buf, pos, " MiB  (");
        }
        pos = push_str(&mut line_buf, pos, fmt_u64(used_mib, &mut num_a));
        pos = push_str(&mut line_buf, pos, " / ");
        pos = push_str(&mut line_buf, pos, fmt_u64(total_mib, &mut num_b));
        pos = push_str(&mut line_buf, pos, " MiB used)");
        canvas.draw_text(px + 14, hw_y + 92, "Memory (RAM)", 0xFF9F_8EC4, false);
        canvas.draw_text_clipped(
            val_x,
            hw_y + 92,
            core::str::from_utf8(&line_buf[..pos]).unwrap_or(""),
            val_w,
            0xFFF8_FAFC,
            false,
        );
        // Compact RAM usage bar
        let ram_pct = if self.snap.total_ram_kib > 0 {
            (self.snap.used_ram_kib * 100) / self.snap.total_ram_kib
        } else {
            0
        };
        let bar_w = (val_w - 16).min(240);
        canvas.fill_rounded_rect(val_x, hw_y + 112, bar_w, 6, 3, 0x6610_0A1C);
        let fill_w = (((bar_w as u64) * ram_pct.min(100)) / 100) as i32;
        canvas.fill_rounded_rect(val_x, hw_y + 112, fill_w.max(4), 6, 3, accent);

        // Graphics & Display
        pos = 0;
        pos = push_str(
            &mut line_buf,
            pos,
            if self.snap.gpu_3d_active != 0 {
                "Aegis3D Accelerated  |  Glassy v2"
            } else {
                "UEFI GOP / VirtIO 32-bit  |  Glassy v2"
            },
        );
        if self.snap.refresh_hz > 0 {
            pos = push_str(&mut line_buf, pos, " @ ");
            pos = push_str(&mut line_buf, pos, fmt_u64(self.snap.refresh_hz as u64, &mut num_a));
            pos = push_str(&mut line_buf, pos, " Hz");
        }
        canvas.draw_text(px + 14, hw_y + 126, "Graphics", 0xFF9F_8EC4, false);
        canvas.draw_text_clipped(
            val_x,
            hw_y + 126,
            core::str::from_utf8(&line_buf[..pos]).unwrap_or(""),
            val_w,
            0xFFE2_D8F8,
            false,
        );

        // Storage
        canvas.draw_text(px + 14, hw_y + 150, "Storage", 0xFF9F_8EC4, false);
        canvas.draw_text_clipped(
            val_x,
            hw_y + 150,
            if self.snap.disk_mounted != 0 {
                "AegisFS v4 (Mounted  |  CoW + CRC32 + Journal)"
            } else {
                "AegisFS v4 (RAM / Unmounted)"
            },
            val_w,
            0xFF34_D399,
            false,
        );

        // 3. System & Security Card (leaves room for the Loaded Driver Modules dropdown bar)
        let dd_bar_h = 34;
        let dd_y = h - dd_bar_h - 14;
        let sys_y = hw_y + hw_h + 10;
        let sys_h = (dd_y - sys_y - 10).max(86);
        canvas.fill_rounded_rect(px, sys_y, pw, sys_h, 12, 0x4815_0D24);
        canvas.stroke_rounded_rect(px, sys_y, pw, sys_h, 12, 0x3EC4_B5FD);
        canvas.draw_text(px + 14, sys_y + 10, "SYSTEM & SECURITY", 0xFFA7_8BFA, true);
        canvas.draw_hline(px + 14, sys_y + 30, pw - 28, 0x28C4_B5FD);

        let policy_name = match self.snap.sched_policy {
            1 => "GamingLowLatency",
            2 => "ThroughputBatch",
            3 => "PowerSave",
            _ => "Balanced",
        };
        pos = 0;
        pos = push_str(&mut line_buf, pos, "AegisSched (");
        pos = push_str(&mut line_buf, pos, policy_name);
        pos = push_str(&mut line_buf, pos, ")  |  ");
        pos = push_str(&mut line_buf, pos, fmt_u64(self.snap.task_count as u64, &mut num_a));
        pos = push_str(&mut line_buf, pos, " active tasks");
        canvas.draw_text(px + 14, sys_y + 40, "Scheduler", 0xFF9F_8EC4, false);
        canvas.draw_text_clipped(
            val_x,
            sys_y + 40,
            core::str::from_utf8(&line_buf[..pos]).unwrap_or(""),
            val_w,
            0xFFE2_D8F8,
            false,
        );

        canvas.draw_text(px + 14, sys_y + 64, "Security", 0xFF9F_8EC4, false);
        canvas.draw_text_clipped(
            val_x,
            sys_y + 64,
            "VoidGate Stateful Firewall  |  AegisDetect  |  KPTI + SMAP",
            val_w,
            0xFFC4_B5FD,
            false,
        );

        if sys_h >= 94 {
            let secs = self.snap.ticks / 100;
            let hrs = secs / 3600;
            let mins = (secs % 3600) / 60;
            let rem_s = secs % 60;
            pos = 0;
            pos = push_str(&mut line_buf, pos, fmt_u64(hrs, &mut num_a));
            pos = push_str(&mut line_buf, pos, "h ");
            pos = push_str(&mut line_buf, pos, fmt_u64(mins, &mut num_b));
            pos = push_str(&mut line_buf, pos, "m ");
            pos = push_str(&mut line_buf, pos, fmt_u64(rem_s, &mut num_a));
            pos = push_str(&mut line_buf, pos, "s   |   Zyrix Package Manager");
            canvas.draw_text(px + 14, sys_y + 84, "Uptime", 0xFF9F_8EC4, false);
            canvas.draw_text_clipped(
                val_x,
                sys_y + 84,
                core::str::from_utf8(&line_buf[..pos]).unwrap_or(""),
                val_w,
                0xFF9F_8EC4,
                false,
            );
        }

        // 4. Collapsible Dropdown: Loaded Driver Modules (.apdrv bundles)
        let drv_text = core::str::from_utf8(&self.drivers_buf[..self.drivers_len]).unwrap_or("");
        let mod_count = count_apdrv_rows(drv_text);

        canvas.fill_rounded_rect(
            px,
            dd_y,
            pw,
            dd_bar_h,
            10,
            if self.drivers_open { 0x6E26_1642 } else { 0x5218_0F2A },
        );
        canvas.stroke_rounded_rect(
            px,
            dd_y,
            pw,
            dd_bar_h,
            10,
            if self.drivers_open { accent } else { 0x4EC4_B5FD },
        );
        canvas.draw_text(
            px + 14,
            dd_y + 9,
            if self.drivers_open { "v" } else { ">" },
            accent,
            true,
        );
        canvas.draw_text(
            px + 30,
            dd_y + 9,
            "Loaded Driver Modules (.apdrv Bundles)",
            0xFFF8_FAFC,
            true,
        );
        pos = 0;
        pos = push_str(&mut line_buf, pos, fmt_u64(mod_count as u64, &mut num_a));
        pos = push_str(&mut line_buf, pos, " loaded");
        canvas.fill_rounded_rect(px + pw - 96, dd_y + 6, 84, 22, 8, 0x552B_1B47);
        canvas.draw_text(
            px + pw - 86,
            dd_y + 9,
            core::str::from_utf8(&line_buf[..pos]).unwrap_or("0"),
            0xFFC4_B5FD,
            false,
        );

        // Expanded frosted dropdown sheet opening upward so it never clips
        if self.drivers_open {
            let pop_h = 204;
            let pop_y = (dd_y - pop_h - 6).max(hy + 12);
            canvas.fill_rounded_rect(px, pop_y, pw, pop_h, 12, 0xE614_0D24);
            canvas.stroke_rounded_rect(px, pop_y, pw, pop_h, 12, 0x77C4_B5FD);

            // Column header
            canvas.draw_text(px + 14, pop_y + 10, "MODULE (.apdrv)", 0xFFA7_8BFA, true);
            canvas.draw_text(px + 210, pop_y + 10, "STATE", 0xFFA7_8BFA, true);
            canvas.draw_text(px + 296, pop_y + 10, "PAGES", 0xFFA7_8BFA, true);
            canvas.draw_text(px + 360, pop_y + 10, "PCI VENDOR:DEVICE", 0xFFA7_8BFA, true);
            canvas.draw_hline(px + 12, pop_y + 28, pw - 24, 0x33C4_B5FD);

            // Up/Down scroll controls when > 7 modules
            if mod_count > 7 {
                canvas.fill_rounded_rect(px + pw - 56, pop_y + 6, 22, 18, 5, 0x552B_1B47);
                canvas.draw_text(px + pw - 49, pop_y + 7, "^", 0xFFF8_FAFC, true);
                canvas.fill_rounded_rect(px + pw - 30, pop_y + 6, 22, 18, 5, 0x552B_1B47);
                canvas.draw_text(px + pw - 23, pop_y + 7, "v", 0xFFF8_FAFC, true);
            }

            if mod_count == 0 {
                canvas.draw_text(
                    px + 14,
                    pop_y + 44,
                    "No external .apdrv bundles currently loaded.",
                    0xFF9F_8EC4,
                    false,
                );
            } else {
                let mut row_idx = 0usize;
                let mut drawn = 0usize;
                for raw_line in drv_text.lines() {
                    let Some((name, state, pages, pci)) = parse_apdrv_row(raw_line) else {
                        continue;
                    };
                    if row_idx < self.drivers_scroll {
                        row_idx += 1;
                        continue;
                    }
                    if drawn >= 7 {
                        break;
                    }
                    let ry = pop_y + 34 + (drawn as i32) * 23;
                    if drawn % 2 == 1 {
                        canvas.fill_rounded_rect(px + 8, ry - 2, pw - 16, 21, 5, 0x2626_1A3D);
                    }
                    canvas.draw_mono_clipped(px + 14, ry + 1, name, 188, 0xFFF8_FAFC, true);
                    let st_col = match state {
                        "RUNNING" => 0xFF34_D399,
                        "LOADED" => 0xFF38_BDF8,
                        "ERROR" => 0xFFFB_7185,
                        _ => 0xFFC4_B5FD,
                    };
                    canvas.draw_mono_clipped(px + 210, ry + 1, state, 78, st_col, true);
                    canvas.draw_mono_clipped(px + 296, ry + 1, pages, 56, 0xFFE2_D8F8, false);
                    canvas.draw_mono_clipped(px + 360, ry + 1, pci, pw - 372, 0xFF9F_8EC4, false);
                    row_idx += 1;
                    drawn += 1;
                }
            }
        }
    }

    fn handle_click(&mut self, x: i32, y: i32, w: i32, h: i32, out_buf: &mut [u8]) -> bool {
        if y < TITLEBAR_H && Rect::new(w - 42, 6, 36, 32).contains(x, y) {
            return true;
        }
        if x < SIDEBAR_W && y >= TITLEBAR_H {
            for i in 0..TABS.len() {
                let ry = TITLEBAR_H + 14 + (i as i32) * 38;
                if Rect::new(10, ry, SIDEBAR_W - 20, 32).contains(x, y) {
                    self.active_tab = i;
                    self.focus_field = 0;
                    self.load_tab_info(out_buf);
                    return false;
                }
            }
        }
        let px = SIDEBAR_W + 24;
        let py = TITLEBAR_H + 20;
        let pw = (w - SIDEBAR_W - 48).max(160);

        if self.active_tab == 0 {
            let ty = py + 64;
            if Rect::new(px, ty, 260, 84).contains(x, y) {
                self.wallpaper_idx = 0;
                let k = unsafe { CStr::from_bytes_with_nul_unchecked(b"wallpaper\0") };
                let v = unsafe { CStr::from_bytes_with_nul_unchecked(b"liquid_violet\0") };
                let _ = preference_set(k, v);
            } else if Rect::new(px + 276, ty, 260, 84).contains(x, y) {
                self.wallpaper_idx = 1;
                let k = unsafe { CStr::from_bytes_with_nul_unchecked(b"wallpaper\0") };
                let v = unsafe { CStr::from_bytes_with_nul_unchecked(b"obsidian_flow\0") };
                let _ = preference_set(k, v);
            }
            for (i, (_, _, val)) in ACCENTS.iter().enumerate() {
                let sx = px + (i as i32) * 104;
                let sy = ty + 158;
                if Rect::new(sx, sy, 94, 34).contains(x, y) {
                    self.accent_idx = i;
                    let k = unsafe { CStr::from_bytes_with_nul_unchecked(b"accent\0") };
                    let v = unsafe { CStr::from_bytes_with_nul_unchecked(val) };
                    let _ = preference_set(k, v);
                }
            }
        } else if self.active_tab == 2 {
            let box_x = px + 92;
            let box_w = (pw - 96).min(360);
            if Rect::new(box_x, py + 64, box_w, 28).contains(x, y) {
                self.focus_field = 1;
            } else if Rect::new(box_x, py + 102, box_w, 28).contains(x, y) {
                self.focus_field = 2;
            } else if Rect::new(px, py + 142, 108, 30).contains(x, y) {
                self.run_info_cmd("wifi scan", out_buf);
            } else if Rect::new(px + 120, py + 142, 108, 30).contains(x, y) {
                self.wifi_connect(out_buf);
            } else if Rect::new(px + 240, py + 142, 114, 30).contains(x, y) {
                self.run_info_cmd("wifi disconnect", out_buf);
            }
        } else if self.active_tab == 5 {
            if Rect::new(px, py + 68, 152, 32).contains(x, y) {
                self.run_info_cmd("timesync", out_buf);
            }
        } else if self.active_tab == 7 {
            let dd_bar_h = 34;
            let dd_y = h - dd_bar_h - 14;
            let hy = py + 34;
            let rbtn_x = px + pw - 88;
            let rbtn_y = hy + 25;
            if Rect::new(rbtn_x, rbtn_y, 74, 30).contains(x, y) {
                self.load_tab_info(out_buf);
            } else if Rect::new(px, dd_y, pw, dd_bar_h).contains(x, y) {
                self.drivers_open = !self.drivers_open;
            } else if self.drivers_open {
                let pop_h = 204;
                let pop_y = (dd_y - pop_h - 6).max(hy + 12);
                let drv_text = core::str::from_utf8(&self.drivers_buf[..self.drivers_len]).unwrap_or("");
                let mod_count = count_apdrv_rows(drv_text);
                if mod_count > 7 && Rect::new(px + pw - 56, pop_y + 6, 22, 18).contains(x, y) {
                    self.drivers_scroll = self.drivers_scroll.saturating_sub(1);
                } else if mod_count > 7 && Rect::new(px + pw - 30, pop_y + 6, 22, 18).contains(x, y) {
                    if self.drivers_scroll + 7 < mod_count {
                        self.drivers_scroll += 1;
                    }
                } else if !Rect::new(px, pop_y, pw, pop_h).contains(x, y) {
                    self.drivers_open = false;
                }
            }
        }
        false
    }

    fn handle_key(&mut self, ch: u8, out_buf: &mut [u8]) -> bool {
        if self.active_tab != 2 || self.focus_field == 0 {
            return false;
        }
        match ch {
            b'\r' | b'\n' => {
                self.wifi_connect(out_buf);
                true
            }
            b'\t' => {
                self.focus_field = if self.focus_field == 1 { 2 } else { 1 };
                true
            }
            0x08 | 0x7F => {
                if self.focus_field == 1 && self.ssid_len > 0 {
                    self.ssid_len -= 1;
                    true
                } else if self.focus_field == 2 && self.pass_len > 0 {
                    self.pass_len -= 1;
                    true
                } else {
                    false
                }
            }
            0x20..=0x7E => {
                if self.focus_field == 1 && self.ssid_len < self.ssid.len() {
                    self.ssid[self.ssid_len] = ch;
                    self.ssid_len += 1;
                    true
                } else if self.focus_field == 2 && self.pass_len < self.pass.len() {
                    self.pass[self.pass_len] = ch;
                    self.pass_len += 1;
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

static mut APP: SettingsApp = SettingsApp::new();
static mut SHELL_OUT: [u8; 8192] = [0; 8192];

#[no_mangle]
pub extern "C" fn _start() -> ! {
    let title = unsafe { CStr::from_bytes_with_nul_unchecked(TITLE) };
    let (window, mut width, mut height) = init_glass_window(title, DEFAULT_W, DEFAULT_H);
    let mut frame = alloc_framebuffer(width, height);

    let app = unsafe { &mut *core::ptr::addr_of_mut!(APP) };
    let out_buf = unsafe { &mut *core::ptr::addr_of_mut!(SHELL_OUT) };

    {
        let mut canvas = Canvas::new(frame, width, height);
        app.render(&mut canvas);
    }
    let _ = api::present(window, frame);

    const APP_MENU_SPEC: &str = "M:Settings\nI:Appearance||101\nI:Display||102\nI:Network||103\nI:System||104\nI:About This PC||105\nI:Close Window|Ctrl+Q|199\nM:Actions\nI:Refresh Tab|F5|201\n";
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
                        101 => { app.active_tab = 0; app.load_tab_info(out_buf); dirty = true; }
                        102 => { app.active_tab = 1; app.load_tab_info(out_buf); dirty = true; }
                        103 => { app.active_tab = 2; app.load_tab_info(out_buf); dirty = true; }
                        104 => { app.active_tab = 5; app.load_tab_info(out_buf); dirty = true; }
                        105 => { app.active_tab = 7; app.load_tab_info(out_buf); dirty = true; }
                        201 => { app.load_tab_info(out_buf); dirty = true; }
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
                    if left && !prev_left {
                        if app.handle_click(rec.x, rec.y, width as i32, height as i32, out_buf) {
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
                    if app.handle_key(ch, out_buf) {
                        dirty = true;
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

fn push_str(buf: &mut [u8], pos: usize, s: &str) -> usize {
    let bytes = s.as_bytes();
    let avail = buf.len().saturating_sub(pos);
    let take = bytes.len().min(avail);
    buf[pos..pos + take].copy_from_slice(&bytes[..take]);
    pos + take
}

/// Parse one data row from `lsmod` (`apdrv::list_modules()`):
/// `<name>  <STATE>  0x<base>  <pages>  <vendor:device>`
fn parse_apdrv_row(line: &str) -> Option<(&str, &str, &str, &str)> {
    let trimmed = line.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("===")
        || trimmed.starts_with("NAME")
        || trimmed.starts_with("No external")
    {
        return None;
    }
    let mut parts = trimmed.split_whitespace();
    let name = parts.next()?;
    let state = parts.next()?;
    if !matches!(state, "RUNNING" | "LOADED" | "ERROR" | "UNKNOWN") {
        return None;
    }
    let _base = parts.next()?;
    let pages = parts.next().unwrap_or("-");
    let pci = parts.next().unwrap_or("-");
    Some((name, state, pages, pci))
}

fn count_apdrv_rows(text: &str) -> usize {
    let mut n = 0usize;
    for line in text.lines() {
        if parse_apdrv_row(line).is_some() {
            n += 1;
        }
    }
    n
}
