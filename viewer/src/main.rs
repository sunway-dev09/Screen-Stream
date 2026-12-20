#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use eframe::egui;
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{connect, Error as WsError, Message};

struct Frame {
    w: usize,
    h: usize,
    rgb: Vec<u8>,
}

#[derive(Default)]
struct Shared {
    frame: Mutex<Option<Frame>>,
    status: Mutex<String>,
    stop: AtomicBool,
}

impl Shared {
    fn set_status(&self, s: &str) {
        *self.status.lock().unwrap() = s.to_string();
    }
}

fn set_read_timeout(stream: &mut MaybeTlsStream<std::net::TcpStream>) {
    let t = Some(Duration::from_millis(500));
    match stream {
        MaybeTlsStream::Plain(s) => {
            let _ = s.set_read_timeout(t);
        }
        MaybeTlsStream::Rustls(s) => {
            let _ = s.get_mut().set_read_timeout(t);
        }
        _ => {}
    }
}

fn is_timeout(e: &WsError) -> bool {
    matches!(e, WsError::Io(io) if matches!(
        io.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    ))
}

/// Satu sesi koneksi. Return Err kalau putus (nanti dicoba lagi).
fn session(url: &str, shared: &Arc<Shared>, ctx: &egui::Context) -> Result<(), String> {
    shared.set_status("Menyambung...");
    ctx.request_repaint();
    let (mut ws, _) = connect(url).map_err(|e| format!("Gagal sambung: {e}"))?;
    set_read_timeout(ws.get_mut());
    shared.set_status("Tersambung. Menunggu HP...");
    ctx.request_repaint();

    let mut decoder = Decoder::new().map_err(|e| format!("Decoder gagal: {e}"))?;
    let mut have_config = false;
    let mut have_key = false;

    while !shared.stop.load(Ordering::Relaxed) {
        let msg = match ws.read() {
            Ok(m) => m,
            Err(e) if is_timeout(&e) => continue,
            Err(e) => return Err(format!("Putus: {e}")),
        };
        match msg {
            Message::Text(t) => {
                if t == "offline" {
                    shared.set_status("HP belum/tidak mengirim.");
                } else if t == "online" {
                    shared.set_status("HP tersambung. Menunggu gambar...");
                    // HP baru mulai: decoder baru.
                    decoder = Decoder::new().map_err(|e| format!("Decoder gagal: {e}"))?;
                    have_config = false;
                    have_key = false;
                }
                ctx.request_repaint();
            }
            Message::Binary(data) => {
                if data.len() < 2 {
                    continue;
                }
                let (kind, nal) = (data[0], &data[1..]);
                match kind {
                    0 => {
                        let _ = decoder.decode(nal);
                        have_config = true;
                        continue;
                    }
                    1 if have_config => have_key = true,
                    2 if have_key => {}
                    _ => continue,
                }
                match decoder.decode(nal) {
                    Ok(Some(yuv)) => {
                        let (w, h) = yuv.dimensions();
                        let mut rgb = vec![0u8; w * h * 3];
                        yuv.write_rgb8(&mut rgb);
                        *shared.frame.lock().unwrap() = Some(Frame { w, h, rgb });
                        shared.set_status("Live");
                        ctx.request_repaint();
                    }
                    Ok(None) => {}
                    Err(_) => {
                        // Frame rusak: tunggu keyframe berikutnya.
                        have_key = false;
                    }
                }
            }
            Message::Close(_) => return Err("Server menutup koneksi".into()),
            _ => {}
        }
    }
    let _ = ws.close(None);
    Ok(())
}

fn run_viewer(url: String, shared: Arc<Shared>, ctx: egui::Context) {
    while !shared.stop.load(Ordering::Relaxed) {
        match session(&url, &shared, &ctx) {
            Ok(()) => break,
            Err(e) => {
                shared.set_status(&format!("{e}. Coba lagi..."));
                ctx.request_repaint();
                for _ in 0..20 {
                    if shared.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
    shared.set_status("Berhenti.");
    ctx.request_repaint();
}

// ---- Tampilan ----------------------------------------------------------

const BG: egui::Color32 = egui::Color32::from_rgb(14, 16, 32);
const SURFACE: egui::Color32 = egui::Color32::from_rgb(23, 26, 48);
const FIELD: egui::Color32 = egui::Color32::from_rgb(16, 18, 42);
const BORDER: egui::Color32 = egui::Color32::from_rgb(42, 46, 77);
const TEXT: egui::Color32 = egui::Color32::from_rgb(242, 243, 250);
const MUTED: egui::Color32 = egui::Color32::from_rgb(154, 158, 192);
const ACCENT: egui::Color32 = egui::Color32::from_rgb(34, 211, 238);
const ON_ACCENT: egui::Color32 = egui::Color32::from_rgb(8, 16, 28);
const HINT: egui::Color32 = egui::Color32::from_rgb(90, 95, 138);
const DANGER: egui::Color32 = egui::Color32::from_rgb(248, 113, 113);

fn setup_style(ctx: &egui::Context) {
    // Pakai font sistem Windows kalau ada, supaya terasa native.
    let mut fonts = egui::FontDefinitions::default();
    for (name, path) in [
        ("segoe", "C:\\Windows\\Fonts\\segoeui.ttf"),
        ("segoe-bold", "C:\\Windows\\Fonts\\segoeuib.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_string(), egui::FontData::from_owned(bytes));
        }
    }
    if fonts.font_data.contains_key("segoe") {
        fonts
            .families
            .get_mut(&egui::FontFamily::Proportional)
            .unwrap()
            .insert(0, "segoe".to_string());
    }
    let bold = if fonts.font_data.contains_key("segoe-bold") {
        vec!["segoe-bold".to_string()]
    } else {
        fonts.families[&egui::FontFamily::Proportional].clone()
    };
    fonts
        .families
        .insert(egui::FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = SURFACE;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT.linear_multiply(0.35);
    v.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
    let r = egui::Rounding::same(8.0);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.rounding = r;
    }
    v.widgets.inactive.bg_fill = SURFACE;
    v.widgets.inactive.weak_bg_fill = SURFACE;
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
    v.widgets.hovered.bg_fill = egui::Color32::from_rgb(32, 36, 66);
    v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(32, 36, 66);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT.linear_multiply(0.6));
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Idle,
    Live,
    Error,
}

fn kind_of(status: &str) -> Kind {
    if status.starts_with("Live") {
        Kind::Live
    } else if status.contains("Gagal") || status.contains("Putus") || status.contains("menutup") {
        Kind::Error
    } else {
        Kind::Idle
    }
}

fn bold(text: &str, size: f32) -> egui::RichText {
    egui::RichText::new(text)
        .size(size)
        .family(egui::FontFamily::Name("bold".into()))
}

fn hint(text: &str) -> egui::RichText {
    egui::RichText::new(text).color(HINT)
}

fn dot(ui: &mut egui::Ui, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

fn label_small(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text.to_uppercase()).size(11.0).color(MUTED));
}

fn cfg_path() -> Option<std::path::PathBuf> {
    std::env::var_os("APPDATA")
        .map(|p| std::path::PathBuf::from(p).join("ScreenViewer").join("config.txt"))
}

fn load_cfg() -> (String, String) {
    if let Some(p) = cfg_path() {
        if let Ok(t) = std::fs::read_to_string(p) {
            let mut it = t.lines();
            let s = it.next().unwrap_or("ws://").to_string();
            let r = it.next().unwrap_or("").to_string();
            return (s, r);
        }
    }
    ("ws://".into(), String::new())
}

fn save_cfg(server: &str, room: &str) {
    if let Some(p) = cfg_path() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, format!("{server}\n{room}\n"));
    }
}

struct App {
    server: String,
    room: String,
    shared: Option<Arc<Shared>>,
    texture: Option<egui::TextureHandle>,
    fullscreen: bool,
    autostart: bool,
}

impl App {
    fn new() -> Self {
        let (mut server, mut room) = load_cfg();
        let args: Vec<String> = std::env::args().collect();
        let autostart = args.len() >= 3;
        if autostart {
            server = args[1].clone();
            room = args[2].clone();
        }
        Self {
            server,
            room,
            shared: None,
            texture: None,
            fullscreen: false,
            autostart,
        }
    }

    fn can_connect(&self) -> bool {
        self.server.trim().len() > 5 && !self.room.trim().is_empty()
    }

    fn start(&mut self, ctx: &egui::Context) {
        let base = self.server.trim().trim_end_matches('/').to_string();
        let url = format!("{}/ws/{}?role=view", base, self.room.trim());
        save_cfg(self.server.trim(), self.room.trim());
        let shared = Arc::new(Shared::default());
        let s2 = shared.clone();
        let c2 = ctx.clone();
        thread::spawn(move || run_viewer(url, s2, c2));
        self.shared = Some(shared);
    }

    fn stop(&mut self, ctx: &egui::Context) {
        if let Some(s) = self.shared.take() {
            s.stop.store(true, Ordering::Relaxed);
        }
        self.texture = None;
        if self.fullscreen {
            self.fullscreen = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
    }

    fn connect_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let avail = ui.available_rect_before_wrap();
        let w = 380.0_f32.min(avail.width() - 32.0).max(260.0);
        let rect = egui::Rect::from_center_size(avail.center(), egui::vec2(w, 340.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
            egui::Frame::none()
                .fill(SURFACE)
                .stroke(egui::Stroke::new(1.0_f32, BORDER))
                .rounding(egui::Rounding::same(14.0))
                .inner_margin(egui::Margin::same(24.0))
                .show(ui, |ui| {
                    ui.set_width(w - 48.0);
                    ui.label(bold("Screen Viewer", 22.0));
                    ui.label(egui::RichText::new("Tonton layar HP di komputer ini.").color(MUTED));
                    ui.add_space(14.0);

                    label_small(ui, "Server");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.server)
                            .hint_text(hint("ws://alamat:port"))
                            .margin(egui::vec2(10.0, 8.0))
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(4.0);
                    label_small(ui, "Kode room");
                    let room = ui.add(
                        egui::TextEdit::singleline(&mut self.room)
                            .hint_text(hint("123456"))
                            .font(egui::TextStyle::Monospace)
                            .margin(egui::vec2(10.0, 8.0))
                            .desired_width(f32::INFINITY),
                    );
                    let enter = room.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));

                    ui.add_space(14.0);
                    let btn = egui::Button::new(
                        bold("Sambung", 15.0).color(ON_ACCENT),
                    )
                    .fill(ACCENT)
                    .stroke(egui::Stroke::NONE)
                    .rounding(egui::Rounding::same(10.0))
                    .min_size(egui::vec2(ui.available_width(), 42.0));
                    let enabled = self.can_connect();
                    let clicked = ui
                        .with_layout(
                            egui::Layout::top_down_justified(egui::Align::Center),
                            |ui| ui.add_enabled(enabled, btn),
                        )
                        .inner
                        .clicked();
                    if (clicked || enter) && self.can_connect() {
                        self.start(ctx);
                    }
                });
        });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        let status = self
            .shared
            .as_ref()
            .map(|s| s.status.lock().unwrap().clone())
            .unwrap_or_default();
        let kind = kind_of(&status);
        egui::TopBottomPanel::top("bar")
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let c = match kind {
                        Kind::Live => ACCENT,
                        Kind::Error => DANGER,
                        Kind::Idle => MUTED,
                    };
                    dot(ui, c);
                    ui.label(egui::RichText::new(status).color(if kind == Kind::Idle {
                        MUTED
                    } else {
                        TEXT
                    }));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let b = egui::Button::new(egui::RichText::new("Putus").color(DANGER))
                            .stroke(egui::Stroke::new(1.0_f32, DANGER.linear_multiply(0.6)))
                            .fill(BG);
                        if ui.add(b).clicked() {
                            self.stop(ctx);
                        }
                    });
                });
            });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.autostart {
            self.autostart = false;
            if self.can_connect() {
                self.start(ctx);
            }
        }

        // Ambil frame terbaru.
        if let Some(sh) = &self.shared {
            if let Some(f) = sh.frame.lock().unwrap().take() {
                let img = egui::ColorImage::from_rgb([f.w, f.h], &f.rgb);
                match &mut self.texture {
                    Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                    None => {
                        self.texture =
                            Some(ctx.load_texture("screen", img, egui::TextureOptions::LINEAR))
                    }
                }
            }
        }

        if self.shared.is_none() {
            egui::CentralPanel::default().show(ctx, |ui| {
                self.connect_card(ui, ctx);
            });
            return;
        }

        if !self.fullscreen {
            self.status_bar(ctx);
        }
        if self.fullscreen && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.fullscreen = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(egui::Color32::BLACK))
            .show(ctx, |ui| {
                if let Some(tex) = &self.texture {
                    let avail = ui.available_size();
                    let ts = tex.size_vec2();
                    let k = (avail.x / ts.x).min(avail.y / ts.y);
                    let size = ts * k;
                    ui.centered_and_justified(|ui| {
                        let r = ui.add(
                            egui::Image::new((tex.id(), size)).sense(egui::Sense::click()),
                        );
                        if r.double_clicked() {
                            self.fullscreen = !self.fullscreen;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                                self.fullscreen,
                            ));
                        }
                    });
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            egui::RichText::new("Menunggu layar dari HP...")
                                .size(16.0)
                                .color(MUTED),
                        );
                    });
                }
            });
    }
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 600.0])
            .with_min_inner_size([480.0, 400.0])
            .with_title("Screen Viewer")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon256.png"))
                    .expect("ikon rusak"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "Screen Viewer",
        opts,
        Box::new(|cc| {
            setup_style(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    )
}
