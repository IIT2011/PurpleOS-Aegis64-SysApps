//! Purple Viewer — Everyday Adaptive Media & Document Viewer (Ring-3 `.apapplication`).
//!
//! Full mouse + keyboard interactive viewer across 7 modes:
//! - Photo (PNG/BMP/QOI/PPM/PGM/TGA pixel decode, zoom, rotate, clickable toolbar)
//! - Audio (WAV PCM hardware streaming, clickable Play/Pause & seek scrubber, waveform)
//! - Video (16:9 cinema player, clickable Play/Pause & scrubber)
//! - PDF (page thumbnails, extracted text + embedded PDF image rendering, zoom)
//! - Word (View Only — crisp document sheet, DOCX inflation, pagination)
//! - Excel (View Only — CSV/TSV/XLSX spreadsheet grid, clickable sheet tabs)
//! - PowerPoint (View Only — per-slide deck, embedded slide images, full-window Slideshow mode)

#![no_std]
#![no_main]

mod decoders;
mod inflate;

use core::ffi::CStr;
use core::panic::PanicInfo;
use decoders::{
    decode_image, decode_wav, extract_pdf_image, inspect_video, parse_delimited_sheet,
    parse_document, parse_pptx_deck, parse_xlsx_sheet, DecodedImage, DecodedWav, SheetGrid,
    SlideDeck, TextDoc, VideoInfo, MAX_FILE_BYTES, MAX_IMG_PIXELS,
};
use purple_application_api::{self as api, event, EventRecord};
use purple_ui_kit::{alloc_framebuffer, fmt_u64, init_glass_window, Canvas, ClipboardKind, Rect};

const TITLE: &[u8] = b"Purple Viewer\0";
const DEFAULT_W: u64 = 840;
const DEFAULT_H: u64 = 540;

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    api::exit_process(1)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewerMode {
    Image,
    Audio,
    Video,
    Pdf,
    Word,
    Excel,
    PowerPoint,
}

impl ViewerMode {
    fn detect(path: &str) -> Self {
        let ext = path.trim().rsplit('.').next().unwrap_or("");
        if eq_any(ext, &["png", "jpg", "jpeg", "webp", "avif", "gif", "heic", "heif", "bmp", "tif", "tiff", "ppm", "pgm", "pbm", "tga", "ico", "qoi", "jxl", "svg", "dng", "cr2", "nef", "arw", "psd"]) {
            Self::Image
        } else if eq_any(ext, &["mp3", "aac", "m4a", "ogg", "oga", "opus", "wma", "wav", "flac", "alac", "aiff", "aif", "pcm", "mid", "midi"]) {
            Self::Audio
        } else if eq_any(ext, &["mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "ts", "m2ts", "3gp", "ogv", "mpeg", "mpg"]) {
            Self::Video
        } else if eq_any(ext, &["pdf", "djvu", "epub", "xps", "ps"]) {
            Self::Pdf
        } else if eq_any(ext, &["docx", "doc", "odt", "rtf", "pages", "txt", "md"]) {
            Self::Word
        } else if eq_any(ext, &["xlsx", "xls", "ods", "csv", "tsv", "numbers"]) {
            Self::Excel
        } else if eq_any(ext, &["pptx", "ppt", "odp", "key"]) {
            Self::PowerPoint
        } else {
            Self::Image
        }
    }

    fn badge(self) -> &'static str {
        match self {
            Self::Image => "Photo",
            Self::Audio => "Audio",
            Self::Video => "Video",
            Self::Pdf => "PDF",
            Self::Word => "Word  -  View Only",
            Self::Excel => "Excel  -  View Only",
            Self::PowerPoint => "PowerPoint  -  View Only",
        }
    }

    fn menu_spec(self) -> &'static str {
        match self {
            Self::Image => "M:File\nI:Open...|Ctrl+O|101\nI:Paste Image|Ctrl+V|102\nI:Close|Ctrl+Q|199\nM:View\nI:Zoom In|+|201\nI:Zoom Out|-|202\nI:Rotate Right|R|204\nI:Actual Size|0|203\n",
            Self::Audio => "M:File\nI:Open...|Ctrl+O|101\nI:Close|Ctrl+Q|199\nM:Playback\nI:Play / Pause|Space|103\nI:Restart|0|203\n",
            Self::Video => "M:File\nI:Open...|Ctrl+O|101\nI:Close|Ctrl+Q|199\nM:Playback\nI:Play / Pause|Space|103\nI:Forward 10s|Right|205\nI:Back 10s|Left|206\nI:Reset View|0|203\n",
            Self::Pdf => "M:File\nI:Open...|Ctrl+O|101\nI:Close|Ctrl+Q|199\nM:Page\nI:Next Page|PgDn|205\nI:Previous Page|PgUp|206\nI:Zoom In|+|201\nI:Zoom Out|-|202\n",
            Self::Word => "M:File\nI:Open...|Ctrl+O|101\nI:Close|Ctrl+Q|199\nM:Document\nI:Next Page|PgDn|205\nI:Previous Page|PgUp|206\nI:Copy File Path|Ctrl+C|207\n",
            Self::Excel => "M:File\nI:Open...|Ctrl+O|101\nI:Close|Ctrl+Q|199\nM:Sheet\nI:Next Sheet|Tab|205\nI:Previous Sheet||206\n",
            Self::PowerPoint => "M:File\nI:Open...|Ctrl+O|101\nI:Close|Ctrl+Q|199\nM:Slides\nI:Start Slideshow|F|208\nI:Next Slide|Space|205\nI:Previous Slide|P|206\nI:First Slide|0|203\n",
        }
    }
}

fn eq_any(ext: &str, list: &[&str]) -> bool {
    list.iter().any(|&c| ext.eq_ignore_ascii_case(c))
}

fn fmt_mmss(secs: u32, buf: &mut [u8; 8]) -> &str {
    let m = (secs / 60).min(99);
    let s = secs % 60;
    buf[0] = b'0' + (m / 10) as u8;
    buf[1] = b'0' + (m % 10) as u8;
    buf[2] = b':';
    buf[3] = b'0' + (s / 10) as u8;
    buf[4] = b'0' + (s % 10) as u8;
    core::str::from_utf8(&buf[..5]).unwrap_or("00:00")
}

static mut FILE_BUF: [u8; MAX_FILE_BYTES] = [0u8; MAX_FILE_BYTES];
static mut IMG_PIXELS: [u32; MAX_IMG_PIXELS] = [0u32; MAX_IMG_PIXELS];

struct ViewerApp {
    mode: ViewerMode,
    slideshow: bool,
    playing: bool,
    zoom_pct: u16,
    rotation_deg: u16,
    page_or_slide: u16,
    total_pages: u16,
    sheet_idx: usize,
    scrub_pct: u16,
    phase: u32,
    file_len: usize,
    file_loaded: bool,
    pcm_cursor: usize,
    img: DecodedImage,
    wav: DecodedWav,
    doc: TextDoc,
    deck: SlideDeck,
    grid: SheetGrid,
    video: VideoInfo,
    path_buf: [u8; 192],
    path_len: usize,
}

impl ViewerApp {
    const fn new() -> Self {
        Self {
            mode: ViewerMode::Image,
            slideshow: false,
            playing: false,
            zoom_pct: 100,
            rotation_deg: 0,
            page_or_slide: 1,
            total_pages: 1,
            sheet_idx: 0,
            scrub_pct: 0,
            phase: 0,
            file_len: 0,
            file_loaded: false,
            pcm_cursor: 0,
            img: DecodedImage::EMPTY,
            wav: DecodedWav::EMPTY,
            doc: TextDoc::EMPTY,
            deck: SlideDeck::EMPTY,
            grid: SheetGrid::EMPTY,
            video: VideoInfo::EMPTY,
            path_buf: [0; 192],
            path_len: 0,
        }
    }

    fn open_path(&mut self, window: u64, path: &str) {
        purple_ui_kit::audio_pcm_stop();
        let n = path.len().min(self.path_buf.len());
        self.path_buf[..n].copy_from_slice(&path.as_bytes()[..n]);
        self.path_len = n;
        self.mode = ViewerMode::detect(path);
        self.slideshow = false;
        self.page_or_slide = 1;
        self.total_pages = 1;
        self.zoom_pct = 100;
        self.rotation_deg = 0;
        self.scrub_pct = 0;
        self.pcm_cursor = 0;
        self.playing = false;
        self.img = DecodedImage::EMPTY;
        self.wav = DecodedWav::EMPTY;
        self.doc.clear();
        self.deck.clear();
        self.grid.clear();
        self.video = VideoInfo::EMPTY;

        let ext = path.trim().rsplit('.').next().unwrap_or("");
        let fbuf = unsafe { &mut *core::ptr::addr_of_mut!(FILE_BUF) };
        let pix = unsafe { &mut *core::ptr::addr_of_mut!(IMG_PIXELS) };
        match purple_ui_kit::read_vfs_file(path, fbuf) {
            Ok(len) if len > 0 => {
                self.file_len = len;
                self.file_loaded = true;
                let data = &fbuf[..len];
                match self.mode {
                    ViewerMode::Image => {
                        self.img = decode_image(data, pix);
                    }
                    ViewerMode::Audio => {
                        self.wav = decode_wav(data);
                        if self.wav.valid {
                            self.playing = true;
                            let _ = purple_ui_kit::audio_pcm_start();
                        }
                    }
                    ViewerMode::Video => {
                        self.video = inspect_video(data);
                        self.playing = true;
                    }
                    ViewerMode::Pdf => {
                        parse_document(data, ext, &mut self.doc);
                        self.img = extract_pdf_image(data, pix);
                        self.total_pages = self.doc.pages.max(1);
                    }
                    ViewerMode::Word => {
                        parse_document(data, ext, &mut self.doc);
                        self.total_pages = self.doc.pages.max(1);
                    }
                    ViewerMode::PowerPoint => {
                        self.img = parse_pptx_deck(data, &mut self.deck, pix);
                        self.total_pages = (self.deck.count as u16).max(1);
                    }
                    ViewerMode::Excel => {
                        if ext.eq_ignore_ascii_case("tsv") {
                            parse_delimited_sheet(data, b'\t', &mut self.grid);
                        } else if ext.eq_ignore_ascii_case("csv") {
                            parse_delimited_sheet(data, b',', &mut self.grid);
                        } else {
                            parse_xlsx_sheet(data, &mut self.grid);
                        }
                    }
                }
            }
            _ => {
                self.file_len = 0;
                self.file_loaded = false;
            }
        }

        let _ = purple_ui_kit::export_app_menus(window, self.mode.menu_spec());
    }

    fn toggle_playback(&mut self) {
        self.playing = !self.playing;
        if self.mode == ViewerMode::Audio {
            if self.playing {
                let _ = purple_ui_kit::audio_pcm_start();
            } else {
                purple_ui_kit::audio_pcm_stop();
            }
        }
    }

    fn seek_to_pct(&mut self, pct: u16) {
        self.scrub_pct = pct.min(100);
        if self.mode == ViewerMode::Audio && self.wav.valid && self.wav.data_len > 0 {
            self.pcm_cursor = ((self.wav.data_len as u64 * self.scrub_pct as u64) / 100) as usize;
            self.pcm_cursor &= !3;
        }
    }

    fn tick_audio_stream(&mut self) {
        if self.mode != ViewerMode::Audio || !self.playing || !self.wav.valid {
            return;
        }
        let fbuf = unsafe { &*core::ptr::addr_of!(FILE_BUF) };
        let start = self.wav.data_offset.saturating_add(self.pcm_cursor);
        let end = self.wav.data_offset.saturating_add(self.wav.data_len).min(fbuf.len());
        if start < end {
            let chunk = (end - start).min(4096);
            let written = purple_ui_kit::audio_pcm_write(&fbuf[start..start + chunk]);
            self.pcm_cursor = self.pcm_cursor.saturating_add(written.max(512));
            if self.wav.data_len > 0 {
                self.scrub_pct = ((self.pcm_cursor * 100) / self.wav.data_len).min(100) as u16;
            }
        } else {
            self.pcm_cursor = 0;
            self.scrub_pct = 0;
        }
    }

    fn path_str(&self) -> &str {
        core::str::from_utf8(&self.path_buf[..self.path_len]).unwrap_or("No file open")
    }

    fn display_name(&self) -> &str {
        let p = self.path_str();
        p.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or("Purple Viewer")
    }

    /// Handle mouse clicks across all 7 modes + full-window Slideshow mode.
    fn handle_click(&mut self, x: i32, y: i32, w: i32, h: i32) {
        // Full-window PowerPoint Slideshow click navigation
        if self.mode == ViewerMode::PowerPoint && self.slideshow {
            let exit_btn = Rect::new(w - 92, 16, 76, 28);
            let prev_btn = Rect::new(w / 2 - 110, h - 46, 86, 28);
            let next_btn = Rect::new(w / 2 + 24, h - 46, 86, 28);
            if exit_btn.contains(x, y) {
                self.slideshow = false;
            } else if prev_btn.contains(x, y) || (x < w / 3 && y > 56 && y < h - 56) {
                self.page_or_slide = self.page_or_slide.saturating_sub(1).max(1);
            } else if next_btn.contains(x, y) || (y > 56 && y < h - 56) {
                if self.page_or_slide < self.total_pages {
                    self.page_or_slide += 1;
                } else {
                    self.slideshow = false;
                }
            }
            return;
        }

        let sx = 20;
        let sy = 62;
        let sw = (w - 40).max(200);
        let sh = (h - 102).max(160);

        match self.mode {
            ViewerMode::Image => {
                // Clickable bottom floating toolbar: [-], [+], [Rotate], [Fit]
                let tb_w = 248;
                let tb_x = sx + (sw - tb_w) / 2;
                let tb_y = sy + sh - 40;
                if Rect::new(tb_x, tb_y, 44, 28).contains(x, y) {
                    self.zoom_pct = self.zoom_pct.saturating_sub(20).max(40);
                } else if Rect::new(tb_x + 50, tb_y, 44, 28).contains(x, y) {
                    self.zoom_pct = (self.zoom_pct + 20).min(200);
                } else if Rect::new(tb_x + 100, tb_y, 76, 28).contains(x, y) {
                    self.rotation_deg = (self.rotation_deg + 90) % 360;
                } else if Rect::new(tb_x + 182, tb_y, 60, 28).contains(x, y) {
                    self.zoom_pct = 100;
                    self.rotation_deg = 0;
                }
            }
            ViewerMode::Audio => {
                let card_w = (sw - 80).min(560).max(260);
                let card_x = sx + (sw - card_w) / 2;
                let ctl_y = sy + sh - 64;
                if Rect::new(card_x + 24, ctl_y - 6, 78, 26).contains(x, y) {
                    self.toggle_playback();
                } else {
                    let bar_x = card_x + 116;
                    let bar_w = (card_w - 140).max(60);
                    if Rect::new(bar_x, ctl_y - 6, bar_w, 24).contains(x, y) {
                        let pct = (((x - bar_x) * 100) / bar_w).clamp(0, 100) as u16;
                        self.seek_to_pct(pct);
                    }
                }
            }
            ViewerMode::Video => {
                let oy = sy + sh - 52;
                let bar_x = sx + 96;
                let bar_w = (sw - 130).max(80);
                if Rect::new(sx + 14, oy, 76, 38).contains(x, y) {
                    self.toggle_playback();
                } else if Rect::new(bar_x, oy + 6, bar_w, 26).contains(x, y) {
                    let pct = (((x - bar_x) * 100) / bar_w).clamp(0, 100) as u16;
                    self.seek_to_pct(pct);
                } else if Rect::new(sx, sy, sw, sh - 54).contains(x, y) {
                    self.toggle_playback();
                }
            }
            ViewerMode::Pdf => {
                let rail_w = 104;
                let thumbs = self.total_pages.min(6) as i32;
                for p in 1..=thumbs {
                    let py = sy + 12 + (p - 1) * 62;
                    if Rect::new(sx + 12, py, rail_w - 24, 50).contains(x, y) {
                        self.page_or_slide = p as u16;
                        return;
                    }
                }
            }
            ViewerMode::Excel => {
                for i in 0..3i32 {
                    let tx = sx + 12 + i * 94;
                    if Rect::new(tx, sy + sh - 32, 86, 22).contains(x, y) {
                        self.sheet_idx = i as usize;
                        return;
                    }
                }
            }
            ViewerMode::PowerPoint => {
                // Top-bar "Slideshow" button
                let badge_w = (self.mode.badge().len() as i32 * 8 + 22).min(230);
                let ss_btn = Rect::new(w - badge_w - 130, 18, 100, 24);
                if ss_btn.contains(x, y) {
                    self.slideshow = true;
                    return;
                }
                // Left slide thumbnail clicks
                let rail_w = 124;
                let slides = self.total_pages.min(6) as i32;
                for s in 1..=slides {
                    let ty = sy + 12 + (s - 1) * 60;
                    if Rect::new(sx + 12, ty, rail_w - 24, 48).contains(x, y) {
                        self.page_or_slide = s as u16;
                        return;
                    }
                }
            }
            ViewerMode::Word => {}
        }
    }

    fn handle_key(&mut self, ch: u8) {
        match ch {
            0x1B => {
                if self.slideshow {
                    self.slideshow = false;
                }
            }
            b' ' => {
                if self.mode == ViewerMode::PowerPoint {
                    if self.page_or_slide < self.total_pages {
                        self.page_or_slide += 1;
                    } else if self.slideshow {
                        self.slideshow = false;
                    }
                } else if matches!(self.mode, ViewerMode::Audio | ViewerMode::Video) {
                    self.toggle_playback();
                } else {
                    self.page_or_slide = (self.page_or_slide + 1).min(self.total_pages);
                }
            }
            b'\r' | b'\n' | b'n' | b'N' => {
                self.page_or_slide = (self.page_or_slide + 1).min(self.total_pages);
            }
            b'p' | b'P' | 0x08 => {
                self.page_or_slide = self.page_or_slide.saturating_sub(1).max(1);
            }
            b'f' | b'F' => {
                if self.mode == ViewerMode::PowerPoint {
                    self.slideshow = !self.slideshow;
                }
            }
            b'+' | b'=' => {
                self.zoom_pct = (self.zoom_pct + 20).min(200);
            }
            b'-' => {
                self.zoom_pct = self.zoom_pct.saturating_sub(20).max(40);
            }
            b'0' => {
                self.zoom_pct = 100;
                self.rotation_deg = 0;
                self.page_or_slide = 1;
                self.seek_to_pct(0);
            }
            b'r' | b'R' => {
                if self.mode == ViewerMode::Image {
                    self.rotation_deg = (self.rotation_deg + 90) % 360;
                }
            }
            _ => {}
        }
    }

    fn render(&self, canvas: &mut Canvas<'_>) {
        let w = canvas.width as i32;
        let h = canvas.height as i32;

        // Full-window borderless PowerPoint Slideshow Mode!
        if self.mode == ViewerMode::PowerPoint && self.slideshow {
            self.render_slideshow_fullscreen(canvas, w, h);
            return;
        }

        canvas.clear(0xD812_0E1C);
        canvas.fill_rounded_rect(8, 8, w - 16, h - 16, 14, 0xCC18_1326);
        canvas.stroke_rounded_rect(8, 8, w - 16, h - 16, 14, 0x33FF_FFFF);

        // Clean top toolbar
        canvas.draw_text_clipped(24, 22, self.display_name(), w - 340, 0xFFF8_FAFC, true);
        let badge = self.mode.badge();
        let bw = (badge.len() as i32 * 8 + 22).min(230);
        if self.mode == ViewerMode::PowerPoint {
            let ss_x = w - bw - 130;
            canvas.fill_rounded_rect(ss_x, 18, 100, 24, 12, 0xFFA8_55F7);
            canvas.draw_text(ss_x + 14, 22, "Slideshow", 0xFFFF_FFFF, true);
        }
        canvas.fill_rounded_rect(w - bw - 22, 18, bw, 24, 12, 0x44A8_55F7);
        canvas.draw_text(w - bw - 11, 22, badge, 0xFFF3_E8FF, false);
        canvas.draw_hline(20, 52, w - 40, 0x1EFF_FFFF);

        let sx = 20;
        let sy = 62;
        let sw = (w - 40).max(200);
        let sh = (h - 102).max(160);

        match self.mode {
            ViewerMode::Image => self.render_image_stage(canvas, sx, sy, sw, sh),
            ViewerMode::Audio => self.render_audio_stage(canvas, sx, sy, sw, sh),
            ViewerMode::Video => self.render_video_stage(canvas, sx, sy, sw, sh),
            ViewerMode::Pdf => self.render_pdf_stage(canvas, sx, sy, sw, sh),
            ViewerMode::Word => self.render_word_stage(canvas, sx, sy, sw, sh),
            ViewerMode::Excel => self.render_excel_stage(canvas, sx, sy, sw, sh),
            ViewerMode::PowerPoint => self.render_ppt_stage(canvas, sx, sy, sw, sh),
        }

        self.render_footer(canvas, w, h);
    }

    fn render_slideshow_fullscreen(&self, canvas: &mut Canvas<'_>, w: i32, h: i32) {
        canvas.clear(0xFF0A_0714);
        let margin = 28;
        let sw = (w - margin * 2).max(240);
        let sh = (h - 112).max(180);
        canvas.fill_rounded_rect(margin, 54, sw, sh, 14, 0xFF1A_1430);
        canvas.stroke_rounded_rect(margin, 54, sw, sh, 14, 0x33A8_55F7);

        // Top-right Exit pill
        canvas.fill_rounded_rect(w - 92, 16, 76, 28, 14, 0x44FF_FFFF);
        canvas.draw_text(w - 72, 22, "Exit", 0xFFF8_FAFC, true);
        canvas.draw_text_clipped(28, 22, self.display_name(), w - 140, 0xFF94_A3B8, false);

        let sidx = (self.page_or_slide.saturating_sub(1) as usize).min(decoders::MAX_SLIDES - 1);
        let has_img = self.img.has_pixels && self.img.width > 0 && self.img.height > 0 && sidx == 0;
        let text_w = if has_img { sw / 2 - 36 } else { sw - 72 };

        if sidx < self.deck.count && self.deck.slides[sidx].count > 0 {
            let sl = &self.deck.slides[sidx];
            for i in 0..sl.count.min(9) {
                let ly = 86 + (i as i32) * 30;
                if ly + 24 > 54 + sh - 16 { break; }
                canvas.draw_text_clipped(margin + 36, ly, sl.line_str(i), text_w, if i == 0 { 0xFFFF_FFFF } else { 0xFFE2_E8F0 }, i == 0);
            }
        } else {
            canvas.draw_text(margin + 36, 92, self.display_name(), 0xFFFF_FFFF, true);
            canvas.draw_text(margin + 36, 128, "Use Space or click to advance slides. Press Esc to exit.", 0xFFB5_AACB, false);
        }

        if has_img {
            let pix = unsafe { &*core::ptr::addr_of!(IMG_PIXELS) };
            let iw = (sw / 2 - 44).min(self.img.width as i32).max(80);
            let ih = (sh - 56).min(self.img.height as i32).max(60);
            let ix = margin + sw - iw - 28;
            let iy = 54 + (sh - ih) / 2;
            canvas.blit_argb_scaled_rotated(pix, self.img.width, self.img.height, ix, iy, iw, ih, 0);
        }

        // Bottom Slideshow controls: [Previous]  Slide X / N  [Next]
        let mut b1 = [0u8; 24];
        let mut b2 = [0u8; 24];
        let cur = fmt_u64(self.page_or_slide as u64, &mut b1);
        let tot = fmt_u64(self.total_pages as u64, &mut b2);
        canvas.fill_rounded_rect(w / 2 - 110, h - 46, 86, 28, 14, 0x33FF_FFFF);
        canvas.draw_text(w / 2 - 90, h - 40, "Prev", 0xFFF8_FAFC, false);
        canvas.draw_text(w / 2 - 14, h - 40, cur, 0xFFFF_FFFF, true);
        canvas.draw_text(w / 2 + 2, h - 40, "/", 0xFF94_A3B8, false);
        canvas.draw_text(w / 2 + 12, h - 40, tot, 0xFFCB_D5E1, false);
        canvas.fill_rounded_rect(w / 2 + 24, h - 46, 86, 28, 14, 0xFFA8_55F7);
        canvas.draw_text(w / 2 + 48, h - 40, "Next", 0xFFFF_FFFF, true);
    }

    fn render_footer(&self, canvas: &mut Canvas<'_>, w: i32, h: i32) {
        let fy = h - 30;
        if !self.file_loaded {
            canvas.draw_text(24, fy, "Press Ctrl+O to open a file", 0xFF94_A3B8, false);
            return;
        }
        let mut b1 = [0u8; 24];
        let mut b2 = [0u8; 24];
        match self.mode {
            ViewerMode::Image => {
                let zs = fmt_u64(self.zoom_pct as u64, &mut b1);
                canvas.draw_text(24, fy, self.img.format, 0xFFCB_D5E1, false);
                if self.img.orig_w > 0 && self.img.orig_h > 0 {
                    let ws = fmt_u64(self.img.orig_w as u64, &mut b2);
                    canvas.draw_text(132, fy, ws, 0xFF94_A3B8, false);
                    let mut b3 = [0u8; 24];
                    let hs = fmt_u64(self.img.orig_h as u64, &mut b3);
                    let ox = 132 + (ws.len() as i32) * 8 + 4;
                    canvas.draw_text(ox, fy, "x", 0xFF94_A3B8, false);
                    canvas.draw_text(ox + 12, fy, hs, 0xFF94_A3B8, false);
                }
                canvas.draw_text(w - 76, fy, zs, 0xFFE9_D5FF, false);
                canvas.draw_text(w - 76 + (zs.len() as i32) * 8 + 2, fy, "%", 0xFFE9_D5FF, false);
            }
            ViewerMode::Pdf | ViewerMode::Word | ViewerMode::PowerPoint => {
                let label = if self.mode == ViewerMode::PowerPoint { "Slide" } else { "Page" };
                let cur = fmt_u64(self.page_or_slide as u64, &mut b1);
                let tot = fmt_u64(self.total_pages as u64, &mut b2);
                canvas.draw_text(24, fy, label, 0xFFCB_D5E1, false);
                canvas.draw_text(74, fy, cur, 0xFFF8_FAFC, true);
                canvas.draw_text(98, fy, "of", 0xFF94_A3B8, false);
                canvas.draw_text(120, fy, tot, 0xFFCB_D5E1, false);
            }
            ViewerMode::Excel => {
                let rs = fmt_u64(self.grid.rows as u64, &mut b1);
                canvas.draw_text(24, fy, rs, 0xFFF8_FAFC, false);
                canvas.draw_text(24 + (rs.len() as i32) * 8 + 6, fy, "rows  (View Only)", 0xFF94_A3B8, false);
            }
            ViewerMode::Audio => {
                canvas.draw_text(24, fy, if self.playing { "Playing" } else { "Paused" }, 0xFFCB_D5E1, false);
            }
            ViewerMode::Video => {
                canvas.draw_text(24, fy, self.video.container, 0xFFCB_D5E1, false);
            }
        }
        let mut sb = [0u8; 24];
        if self.file_len >= 1024 * 1024 {
            let mb = fmt_u64((self.file_len / (1024 * 1024)) as u64, &mut sb);
            canvas.draw_text(w - 146, fy, mb, 0xFF94_A3B8, false);
            canvas.draw_text(w - 146 + (mb.len() as i32) * 8 + 4, fy, "MB", 0xFF94_A3B8, false);
        } else {
            let kb = fmt_u64(((self.file_len + 1023) / 1024) as u64, &mut sb);
            canvas.draw_text(w - 146, fy, kb, 0xFF94_A3B8, false);
            canvas.draw_text(w - 146 + (kb.len() as i32) * 8 + 4, fy, "KB", 0xFF94_A3B8, false);
        }
    }

    fn render_image_stage(&self, canvas: &mut Canvas<'_>, x: i32, y: i32, w: i32, h: i32) {
        canvas.fill_rounded_rect(x, y, w, h, 12, 0xAA0E_0B16);
        let stage_h = h - 48;
        if self.img.has_pixels && self.img.width > 0 && self.img.height > 0 {
            let (base_w, base_h) = if self.rotation_deg % 180 == 90 {
                (self.img.height as i32, self.img.width as i32)
            } else {
                (self.img.width as i32, self.img.height as i32)
            };
            let dw = (base_w * self.zoom_pct as i32 / 100).clamp(32, w - 24);
            let dh = (base_h * self.zoom_pct as i32 / 100).clamp(32, stage_h - 16);
            let dx = x + (w - dw) / 2;
            let dy = y + (stage_h - dh) / 2;
            let tile = 10;
            let mut cy = dy;
            while cy < dy + dh {
                let mut cx = dx;
                while cx < dx + dw {
                    let odd = (((cx - dx) / tile) + ((cy - dy) / tile)) & 1;
                    let col = if odd == 0 { 0xFF26_2133 } else { 0xFF1D_1829 };
                    canvas.fill_rect(cx, cy, tile.min(dx + dw - cx), tile.min(dy + dh - cy), col);
                    cx += tile;
                }
                cy += tile;
            }
            let pix = unsafe { &*core::ptr::addr_of!(IMG_PIXELS) };
            canvas.blit_argb_scaled_rotated(pix, self.img.width, self.img.height, dx, dy, dw, dh, self.rotation_deg);
            canvas.stroke_rounded_rect(dx - 1, dy - 1, dw + 2, dh + 2, 4, 0x33FF_FFFF);
        } else {
            let cw = 320.min(w - 40);
            let ch = 110;
            let cx = x + (w - cw) / 2;
            let cy = y + (stage_h - ch) / 2;
            canvas.fill_rounded_rect(cx, cy, cw, ch, 12, 0x8820_1932);
            canvas.draw_text(cx + 24, cy + 30, self.display_name(), 0xFFF8_FAFC, true);
            let msg = if self.file_loaded { "Preview ready" } else { "Open a photo with Ctrl+O" };
            canvas.draw_text(cx + 24, cy + 60, msg, 0xFF94_A3B8, false);
        }
        // Clickable floating photo toolbar: [-], [+], [Rotate], [Fit]
        let tb_w = 248;
        let tb_x = x + (w - tb_w) / 2;
        let tb_y = y + h - 40;
        canvas.fill_rounded_rect(tb_x, tb_y, 44, 28, 14, 0x4428_1F3E);
        canvas.draw_text(tb_x + 18, tb_y + 6, "-", 0xFFF8_FAFC, true);
        canvas.fill_rounded_rect(tb_x + 50, tb_y, 44, 28, 14, 0x4428_1F3E);
        canvas.draw_text(tb_x + 68, tb_y + 6, "+", 0xFFF8_FAFC, true);
        canvas.fill_rounded_rect(tb_x + 100, tb_y, 76, 28, 14, 0x4428_1F3E);
        canvas.draw_text(tb_x + 114, tb_y + 6, "Rotate", 0xFFF8_FAFC, false);
        canvas.fill_rounded_rect(tb_x + 182, tb_y, 60, 28, 14, 0x44A8_55F7);
        canvas.draw_text(tb_x + 200, tb_y + 6, "Fit", 0xFFFF_FFFF, true);
    }

    fn render_audio_stage(&self, canvas: &mut Canvas<'_>, x: i32, y: i32, w: i32, h: i32) {
        canvas.fill_rounded_rect(x, y, w, h, 12, 0xAA0E_0B16);
        let card_w = (w - 80).min(560).max(260);
        let card_x = x + (w - card_w) / 2;
        canvas.fill_rounded_rect(card_x, y + 20, card_w, h - 40, 14, 0x991E_1730);
        canvas.stroke_rounded_rect(card_x, y + 20, card_w, h - 40, 14, 0x26FF_FFFF);

        canvas.draw_text_clipped(card_x + 24, y + 38, self.display_name(), card_w - 48, 0xFFF8_FAFC, true);
        let mut t1 = [0u8; 8];
        let mut t2 = [0u8; 8];
        let elapsed = (self.wav.duration_secs * self.scrub_pct as u32) / 100;
        let cur_s = fmt_mmss(elapsed, &mut t1);
        let tot_s = fmt_mmss(self.wav.duration_secs, &mut t2);
        canvas.draw_text(card_x + 24, y + 62, cur_s, 0xFF94_A3B8, false);
        canvas.draw_text(card_x + 70, y + 62, "/", 0xFF64_748B, false);
        canvas.draw_text(card_x + 84, y + 62, tot_s, 0xFF94_A3B8, false);

        let bars = 24i32;
        let bw = ((card_w - 48) / bars).max(6);
        let active_bar = (self.scrub_pct as i32 * bars / 100).clamp(0, bars - 1);
        let wave_h = (h - 190).clamp(48, 150);
        let base_y = y + h - 88;
        for i in 0..bars {
            let peak = self.wav.peaks[i as usize] as i32;
            let pulse = if self.playing { ((self.phase as i32 + i * 7) % 12) - 6 } else { 0 };
            let bh = ((peak + pulse) * wave_h / 100).clamp(10, wave_h);
            let col = if i <= active_bar { 0xFF38_BDF8 } else { 0xFFA8_55F7 };
            canvas.fill_rounded_rect(card_x + 24 + i * bw, base_y - bh, (bw - 5).max(3), bh, 3, col);
        }

        let ctl_y = y + h - 64;
        canvas.fill_rounded_rect(card_x + 24, ctl_y - 6, 78, 26, 13, 0xFFA8_55F7);
        canvas.draw_text(card_x + 42, ctl_y - 2, if self.playing { "Pause" } else { "Play" }, 0xFFFF_FFFF, true);
        let bar_x = card_x + 116;
        let bar_w = (card_w - 140).max(60);
        canvas.fill_rounded_rect(bar_x, ctl_y + 4, bar_w, 6, 3, 0x33FF_FFFF);
        let fill = (bar_w * self.scrub_pct as i32 / 100).clamp(6, bar_w);
        canvas.fill_rounded_rect(bar_x, ctl_y + 4, fill, 6, 3, 0xFF38_BDF8);
    }

    fn render_video_stage(&self, canvas: &mut Canvas<'_>, x: i32, y: i32, w: i32, h: i32) {
        canvas.fill_rounded_rect(x, y, w, h, 12, 0xF007_050C);
        if !self.playing {
            let cx = x + w / 2;
            let cy = y + (h - 50) / 2;
            canvas.fill_rounded_rect(cx - 44, cy - 22, 88, 44, 22, 0x88A8_55F7);
            canvas.draw_text(cx - 18, cy - 8, "Play", 0xFFFF_FFFF, true);
        }
        let oy = y + h - 52;
        canvas.fill_rounded_rect(x + 14, oy, w - 28, 38, 10, 0xAA18_1326);
        canvas.draw_text(x + 28, oy + 11, if self.playing { "Pause" } else { "Play" }, 0xFFFF_FFFF, true);
        let sx = x + 96;
        let sw = (w - 130).max(80);
        canvas.fill_rounded_rect(sx, oy + 16, sw, 6, 3, 0x33FF_FFFF);
        let fill = (sw * self.scrub_pct as i32 / 100).clamp(6, sw);
        canvas.fill_rounded_rect(sx, oy + 16, fill, 6, 3, 0xFFA8_55F7);
    }

    fn render_pdf_stage(&self, canvas: &mut Canvas<'_>, x: i32, y: i32, w: i32, h: i32) {
        let rail_w = 104;
        canvas.fill_rounded_rect(x, y, rail_w, h, 10, 0x7711_0D1D);
        let thumbs = self.total_pages.min(6) as i32;
        for p in 1..=thumbs {
            let py = y + 12 + (p - 1) * 62;
            if py + 50 > y + h { break; }
            let sel = p as u16 == self.page_or_slide;
            canvas.fill_rounded_rect(x + 12, py, rail_w - 24, 50, 6, if sel { 0xEEF8_FAFC } else { 0x4426_1E3B });
            if sel {
                canvas.stroke_rounded_rect(x + 11, py - 1, rail_w - 22, 52, 6, 0xFFA8_55F7);
            }
            let mut b = [0u8; 24];
            canvas.draw_text(x + 24, py + 16, fmt_u64(p as u64, &mut b), if sel { 0xFF1A_102B } else { 0xFFCB_D5E1 }, sel);
        }
        let px = x + rail_w + 14;
        let pw = (w - rail_w - 14).max(160);
        canvas.fill_rounded_rect(px, y, pw, h, 8, 0xF8FB_FBFD);

        let mut text_top = y + 22;
        // Render embedded PDF image on page 1 if present!
        if self.page_or_slide == 1 && self.img.has_pixels && self.img.width > 0 && self.img.height > 0 {
            let pix = unsafe { &*core::ptr::addr_of!(IMG_PIXELS) };
            let iw = ((self.img.width as i32) * self.zoom_pct as i32 / 100).clamp(64, pw - 56);
            let ih = ((self.img.height as i32) * self.zoom_pct as i32 / 100).clamp(48, (h / 2).max(80));
            let ix = px + (pw - iw) / 2;
            canvas.blit_argb_scaled_rotated(pix, self.img.width, self.img.height, ix, text_top, iw, ih, 0);
            canvas.stroke_rounded_rect(ix - 1, text_top - 1, iw + 2, ih + 2, 4, 0x3300_0000);
            text_top += ih + 16;
        }

        let start = ((self.page_or_slide.saturating_sub(1)) as usize) * 14;
        if self.doc.count == 0 && !self.img.has_pixels {
            canvas.draw_text(px + 28, text_top, "Open a PDF file with Ctrl+O.", 0xFF64_748B, false);
        } else {
            for i in 0..14 {
                let idx = start + i;
                if idx >= self.doc.count { break; }
                let ly = text_top + (i as i32) * 21;
                if ly + 18 > y + h - 14 { break; }
                canvas.draw_text_clipped(px + 28, ly, self.doc.line_str(idx), pw - 56, 0xFF1E_293B, i == 0 && start == 0);
            }
        }
    }

    fn render_word_stage(&self, canvas: &mut Canvas<'_>, x: i32, y: i32, w: i32, h: i32) {
        canvas.fill_rounded_rect(x, y, w, h, 12, 0x7711_0D1D);
        let pw = (w - 72).min(620).max(240);
        let px = x + (w - pw) / 2;
        canvas.fill_rounded_rect(px, y + 10, pw, h - 20, 8, 0xFAFB_FBFD);
        let start = ((self.page_or_slide.saturating_sub(1)) as usize) * 16;
        if self.doc.count == 0 {
            canvas.draw_text(px + 28, y + 34, "Open a Word or text document with Ctrl+O.", 0xFF64_748B, false);
        } else {
            for i in 0..16 {
                let idx = start + i;
                if idx >= self.doc.count { break; }
                let ly = y + 28 + (i as i32) * 21;
                if ly + 18 > y + h - 22 { break; }
                canvas.draw_text_clipped(px + 28, ly, self.doc.line_str(idx), pw - 56, 0xFF1E_293B, i == 0 && start == 0);
            }
        }
    }

    fn render_excel_stage(&self, canvas: &mut Canvas<'_>, x: i32, y: i32, w: i32, h: i32) {
        canvas.fill_rounded_rect(x, y, w, h, 12, 0xAA0F_0B1A);
        let cols = ["A", "B", "C", "D", "E"];
        let cw = ((w - 58) / 5).max(52);
        canvas.fill_rounded_rect(x + 10, y + 10, w - 20, 26, 6, 0x55A8_55F7);
        for (i, c) in cols.iter().enumerate() {
            let cx = x + 46 + (i as i32) * cw;
            canvas.draw_text(cx + cw / 2 - 4, y + 15, c, 0xFFFF_FFFF, true);
        }
        let max_rows = self.grid.rows.max(8).min(12) as i32;
        for r in 0..max_rows {
            let ry = y + 40 + r * 28;
            if ry + 26 > y + h - 38 { break; }
            let row_bg = if r % 2 == 0 { 0x3026_1E3C } else { 0x1E18_122A };
            canvas.fill_rounded_rect(x + 10, ry, w - 20, 26, 4, row_bg);
            let mut rb = [0u8; 24];
            canvas.draw_text(x + 18, ry + 5, fmt_u64((r + 1) as u64, &mut rb), 0xFF94_A3B8, false);
            if (r as usize) < self.grid.rows {
                for c in 0..5 {
                    let cx = x + 46 + (c as i32) * cw;
                    canvas.draw_vline(cx - 4, ry + 2, 22, 0x1EFF_FFFF);
                    let val = self.grid.cell_str(r as usize, c);
                    if !val.is_empty() {
                        canvas.draw_text_clipped(cx + 2, ry + 5, val, cw - 10, 0xFFF8_FAFC, r == 0);
                    }
                }
            }
        }
        let sheets = ["Sheet 1", "Sheet 2", "Summary"];
        for (i, s) in sheets.iter().enumerate() {
            let tx = x + 12 + (i as i32) * 94;
            let active = i == self.sheet_idx % 3;
            canvas.fill_rounded_rect(tx, y + h - 32, 86, 22, 6, if active { 0x88A8_55F7 } else { 0x2E22_1A36 });
            canvas.draw_text(tx + 12, y + h - 29, s, 0xFFF8_FAFC, active);
        }
    }

    fn render_ppt_stage(&self, canvas: &mut Canvas<'_>, x: i32, y: i32, w: i32, h: i32) {
        let rail_w = 124;
        canvas.fill_rounded_rect(x, y, rail_w, h, 10, 0x7711_0D1D);
        let slides = self.total_pages.min(6) as i32;
        for s in 1..=slides {
            let sy = y + 12 + (s - 1) * 60;
            if sy + 48 > y + h { break; }
            let sel = s as u16 == self.page_or_slide;
            canvas.fill_rounded_rect(x + 12, sy, rail_w - 24, 48, 6, if sel { 0x66A8_55F7 } else { 0x3326_1E3B });
            let mut b = [0u8; 24];
            canvas.draw_text(x + 22, sy + 16, fmt_u64(s as u64, &mut b), 0xFFF8_FAFC, sel);
        }
        let sx = x + rail_w + 14;
        let sw = (w - rail_w - 14).max(180);
        canvas.fill_rounded_rect(sx, y + 10, sw, h - 20, 10, 0xF21F_1836);
        canvas.stroke_rounded_rect(sx, y + 10, sw, h - 20, 10, 0x2AFF_FFFF);

        let sidx = (self.page_or_slide.saturating_sub(1) as usize).min(decoders::MAX_SLIDES - 1);
        let has_img = self.img.has_pixels && self.img.width > 0 && self.img.height > 0 && sidx == 0;
        let text_w = if has_img { sw / 2 - 28 } else { sw - 56 };

        if sidx < self.deck.count && self.deck.slides[sidx].count > 0 {
            let sl = &self.deck.slides[sidx];
            for i in 0..sl.count.min(9) {
                let ly = y + 34 + (i as i32) * 26;
                if ly + 22 > y + h - 24 { break; }
                canvas.draw_text_clipped(sx + 28, ly, sl.line_str(i), text_w, 0xFFF8_FAFC, i == 0);
            }
        } else {
            canvas.draw_text(sx + 28, y + 36, "Open a PowerPoint file with Ctrl+O or click Slideshow.", 0xFF94_A3B8, false);
        }

        if has_img {
            let pix = unsafe { &*core::ptr::addr_of!(IMG_PIXELS) };
            let iw = (sw / 2 - 32).min(self.img.width as i32).max(64);
            let ih = (h - 60).min(self.img.height as i32).max(48);
            let ix = sx + sw - iw - 20;
            let iy = y + 10 + ((h - 20) - ih) / 2;
            canvas.blit_argb_scaled_rotated(pix, self.img.width, self.img.height, ix, iy, iw, ih, 0);
        }
    }
}

static mut APP: ViewerApp = ViewerApp::new();

#[no_mangle]
pub extern "C" fn _start() -> ! {
    let title = unsafe { CStr::from_bytes_with_nul_unchecked(TITLE) };
    let (window, mut width, mut height) = init_glass_window(title, DEFAULT_W, DEFAULT_H);
    let mut frame = alloc_framebuffer(width, height);

    let app = unsafe { &mut *core::ptr::addr_of_mut!(APP) };
    let mut pending = [0u8; 192];
    let plen = purple_ui_kit::take_viewer_open_path(&mut pending);
    if plen > 0 {
        if let Ok(p) = core::str::from_utf8(&pending[..plen]) {
            app.open_path(window, p);
        }
    } else {
        app.open_path(window, "/Users/default/Pictures/sample.png");
    }

    {
        let mut canvas = Canvas::new(frame, width, height);
        app.render(&mut canvas);
    }
    let _ = api::present(window, frame);

    let mut evt = EventRecord::default();
    let mut dirty = false;
    let mut prev_left = false;

    loop {
        match api::poll_event(window, &mut evt) {
            Ok(Some(rec)) => match rec.kind {
                event::CLOSE_REQUEST => {
                    purple_ui_kit::audio_pcm_stop();
                    let _ = api::close_window(window);
                    let _ = api::free(frame.as_mut_ptr());
                    api::exit_process(0);
                }
                event::POINTER => {
                    let buttons = (rec.detail & 0xFF) as u8;
                    let left = (buttons & 0x01) != 0;
                    if left && !prev_left {
                        app.handle_click(rec.x, rec.y, width as i32, height as i32);
                        dirty = true;
                    }
                    prev_left = left;
                }
                event::KEY => {
                    let ch = (rec.x & 0xFF) as u8;
                    app.handle_key(ch);
                    dirty = true;
                }
                purple_ui_kit::EVENT_MENU_ACTION => {
                    match rec.detail {
                        101 => {
                            let mut pbuf = [0u8; 192];
                            if let Ok(n) = purple_ui_kit::file_picker(0, &mut pbuf) {
                                if let Ok(s) = core::str::from_utf8(&pbuf[..n]) {
                                    app.open_path(window, s);
                                }
                            }
                            dirty = true;
                        }
                        102 => {
                            let mut ibuf = [0u8; 192];
                            if let Ok((_k, n)) = purple_ui_kit::clipboard_get_typed(ClipboardKind::Image, &mut ibuf) {
                                if n > 0 {
                                    if let Ok(s) = core::str::from_utf8(&ibuf[..n]) {
                                        app.open_path(window, s);
                                    }
                                }
                            }
                            dirty = true;
                        }
                        103 => { app.toggle_playback(); dirty = true; }
                        201 => { app.zoom_pct = (app.zoom_pct + 20).min(200); dirty = true; }
                        202 => { app.zoom_pct = app.zoom_pct.saturating_sub(20).max(40); dirty = true; }
                        203 => { app.zoom_pct = 100; app.rotation_deg = 0; app.page_or_slide = 1; app.seek_to_pct(0); dirty = true; }
                        204 => { app.rotation_deg = (app.rotation_deg + 90) % 360; dirty = true; }
                        205 => {
                            if app.mode == ViewerMode::Excel {
                                app.sheet_idx = (app.sheet_idx + 1) % 3;
                            } else if app.mode == ViewerMode::Video {
                                app.seek_to_pct((app.scrub_pct + 10).min(100));
                            } else {
                                app.page_or_slide = (app.page_or_slide + 1).min(app.total_pages);
                            }
                            dirty = true;
                        }
                        206 => {
                            if app.mode == ViewerMode::Excel {
                                app.sheet_idx = (app.sheet_idx + 2) % 3;
                            } else if app.mode == ViewerMode::Video {
                                app.seek_to_pct(app.scrub_pct.saturating_sub(10));
                            } else {
                                app.page_or_slide = app.page_or_slide.saturating_sub(1).max(1);
                            }
                            dirty = true;
                        }
                        207 => {
                            let _ = purple_ui_kit::clipboard_push_typed(ClipboardKind::Document, app.path_str().as_bytes());
                            dirty = true;
                        }
                        208 => {
                            if app.mode == ViewerMode::PowerPoint {
                                app.slideshow = !app.slideshow;
                            }
                            dirty = true;
                        }
                        199 => {
                            purple_ui_kit::audio_pcm_stop();
                            let _ = api::close_window(window);
                            let _ = api::free(frame.as_mut_ptr());
                            api::exit_process(0);
                        }
                        _ => {}
                    }
                }
                event::RESIZE => {
                    let nw = (rec.x as usize).max(480);
                    let nh = (rec.y as usize).max(320);
                    if nw != width || nh != height {
                        let _ = api::free(frame.as_mut_ptr());
                        width = nw;
                        height = nh;
                        frame = alloc_framebuffer(width, height);
                        dirty = true;
                    }
                }
                _ => {}
            },
            _ => {
                if app.playing {
                    app.phase = app.phase.wrapping_add(1);
                    if app.mode == ViewerMode::Audio {
                        app.tick_audio_stream();
                    } else if app.phase % 20 == 0 {
                        app.scrub_pct = (app.scrub_pct + 1) % 100;
                    }
                    dirty = true;
                }
                if dirty {
                    let mut canvas = Canvas::new(frame, width, height);
                    app.render(&mut canvas);
                    let _ = api::present(window, frame);
                    dirty = false;
                }
                let _ = api::yield_now();
            }
        }
    }
}
