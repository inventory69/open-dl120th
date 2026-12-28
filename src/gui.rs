//! The window: is a logger plugged in, fetch its readings, start a new
//! measurement, and the saved measurements as charts. For people who do not
//! use the command line, in German on a German system and in English elsewhere.
//!
//! The logger is only talked to when a button asks for it: reading it ends a
//! running measurement (seen on a unit), and plugged in it drains its battery.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use eframe::egui::{
    self, Align, Button, Color32, ComboBox, CornerRadius, FontFamily, FontId, Id, Layout, Margin, RichText, ScrollArea,
    Sense, Shadow, TextEdit, Theme, ThemePreference, Ui, Vec2, WidgetInfo,
};
use eframe::egui_wgpu::WgpuSetup;
use eframe::wgpu;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::chart::{Chart, count, day, day_time, days, duration, every, local};
use crate::lang::{self, pick, tr};
use crate::logger::{self, Config, INTERVALS, Logger, MAX_SAMPLES, Setup};
use crate::{platform, store};

/// The colours of one theme. The window is a tinted frame (the logger and the
/// list) around a sheet (the measurement); colour is kept for the readings and
/// for what needs attention. Every text colour reaches 4.5 : 1 on the surfaces
/// it is used on, which a test checks.
pub struct Palette {
    /// The frame: the sidebar and the edge around the sheet, tinted green-grey.
    pub frame: Color32,
    /// The sheet with the measurement, the dialog, buttons and fields.
    pub sheet: Color32,
    /// Under the pointer, and the track of the theme switch.
    pub raised: Color32,
    pub pressed: Color32,
    /// The edge of the sheet, of the dialog and of the entry shown.
    pub border: Color32,
    /// The line between the two charts.
    pub rule: Color32,
    /// The edge of buttons and fields.
    pub control: Color32,
    pub grid: Color32,
    pub text: Color32,
    pub muted: Color32,
    /// The one main button: ink, with the sheet colour on it.
    pub primary: Color32,
    pub on_primary: Color32,
    /// Marked text and the chosen entry of a list that pops up.
    pub selection: Color32,
    pub temperature: Color32,
    pub humidity: Color32,
    /// Where water came into the air (airing is marked `positive`).
    pub moist: Color32,
    pub positive: Color32,
    pub negative: Color32,
    pub warning: Color32,
    /// Backgrounds of messages: positive, warning, error (information uses `raised`).
    pub positive_bg: Color32,
    pub warning_bg: Color32,
    pub negative_bg: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const LIGHT: Palette = Palette {
    frame: rgb(0xf1f4f2),
    sheet: rgb(0xffffff),
    raised: rgb(0xe6ebe8),
    pressed: rgb(0xdbe1dd),
    border: rgb(0xdde3df),
    rule: rgb(0xe8ece9),
    control: rgb(0xc3cac6),
    grid: rgb(0xd5dbd8),
    text: rgb(0x131416),
    muted: rgb(0x5a605d),
    primary: rgb(0x131416),
    on_primary: rgb(0xffffff),
    selection: rgb(0xd7e0db),
    temperature: rgb(0xc2410c),
    humidity: rgb(0x1f6fb2),
    moist: rgb(0x9333ea),
    positive: rgb(0x1e7b4f),
    negative: rgb(0xc4242a),
    warning: rgb(0xa86f0c),
    positive_bg: rgb(0xe5f4ea),
    warning_bg: rgb(0xfdf3dc),
    negative_bg: rgb(0xfbe9e8),
};

pub const DARK: Palette = Palette {
    frame: rgb(0x101211),
    sheet: rgb(0x191c1b),
    raised: rgb(0x252a28),
    pressed: rgb(0x2e3431),
    border: rgb(0x2a2f2d),
    rule: rgb(0x262b29),
    control: rgb(0x4a524e),
    grid: rgb(0x3a413d),
    text: rgb(0xeef1ef),
    muted: rgb(0xa6aeaa),
    primary: rgb(0xeef1ef),
    on_primary: rgb(0x101211),
    selection: rgb(0x34403a),
    temperature: rgb(0xf0874a),
    humidity: rgb(0x5aa7e6),
    moist: rgb(0xc084fc),
    positive: rgb(0x4cc488),
    negative: rgb(0xf0707a),
    warning: rgb(0xe8b04a),
    positive_bg: rgb(0x16261d),
    warning_bg: rgb(0x2b2415),
    negative_bg: rgb(0x2e1b1c),
};

/// The palette of the theme shown.
pub fn palette(ctx: &egui::Context) -> &'static Palette {
    match ctx.theme() {
        Theme::Light => &LIGHT,
        Theme::Dark => &DARK,
    }
}

const BODY: f32 = 18.0;
const SMALL: f32 = 15.0;
const SIDEBAR: f32 = 360.0;
/// How often the device list is checked for a logger.
const POLL: Duration = Duration::from_millis(500);
/// Where the desktop's light or dark style is kept for `raw_input_hook`.
const DESKTOP_STYLE: &str = "desktop style";
const ICON: &[u8] = include_bytes!("../packaging/dl120th.png");

/// The semibold weight of the text face, for titles.
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Open the window. `tz` is the local time zone, or why there is none.
pub fn run(tz: Result<TimeZone, String>) -> eframe::Result {
    lang::set_english(!platform::german());
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(name())
            // matches packaging/dl120th.desktop, so the desktop shows its icon
            .with_app_id("dl120th")
            // for Windows and X11, which take the icon from the window
            .with_icon(eframe::icon_data::from_png_bytes(ICON).unwrap_or_default())
            .with_maximized(true)
            .with_min_inner_size([960.0, 640.0]),
        ..Default::default()
    };
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        if cfg!(windows) {
            // part of every Windows 10 and 11, and draws on the processor where the graphics card
            // cannot; Vulkan and OpenGL depend on the card's own driver
            setup.instance_descriptor.backends = wgpu::Backends::DX12;
        }
        // eframe asks for more than egui uses, which cards of the first DirectX 11 years lack
        setup.device_descriptor = Arc::new(|adapter| wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        });
    }
    eframe::run_native(
        "dl120th",
        options,
        Box::new(move |cc| {
            style(&cc.egui_ctx);
            let theme_file = platform::config_dir().map(|dir| dir.join("dl120th").join("theme"));
            cc.egui_ctx.set_theme(theme_file.as_deref().map_or(ThemePreference::System, load_theme));
            let ctx = cc.egui_ctx.clone();
            platform::watch_style(move |theme| {
                ctx.data_mut(|d| d.insert_temp(Id::unique(DESKTOP_STYLE), theme));
                ctx.request_repaint();
            });
            let device = Device { plugged_in: watch(cc.egui_ctx.clone()), open: Arc::new(Logger::open) };
            Ok(Box::new(App::new(device, tz, store::data_dir(), theme_file)))
        }),
    )
}

/// The program's name, as in packaging/dl120th.desktop.
fn name() -> &'static str {
    pick("Datenlogger", "Data Logger")
}

/// Check for a logger in the background and wake the window only when one is
/// plugged in or unplugged: drawing is expensive on computers that have to do
/// it without a graphics driver.
fn watch(ctx: egui::Context) -> Box<dyn Fn() -> bool> {
    let plugged = Arc::new(AtomicBool::new(logger::plugged_in()));
    let latest = plugged.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(POLL);
            let now = logger::plugged_in();
            if latest.swap(now, Ordering::Relaxed) != now {
                ctx.request_repaint();
            }
        }
    });
    Box::new(move || plugged.load(Ordering::Relaxed))
}

/// Light, dark or as the desktop, as chosen last.
fn load_theme(file: &Path) -> ThemePreference {
    match std::fs::read_to_string(file).unwrap_or_default().trim() {
        "light" => ThemePreference::Light,
        "dark" => ThemePreference::Dark,
        _ => ThemePreference::System,
    }
}

fn save_theme(file: &Path, theme: ThemePreference) -> io::Result<()> {
    let word = match theme {
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
        ThemePreference::System => "system",
    };
    std::fs::create_dir_all(file.parent().unwrap_or(file))?;
    std::fs::write(file, word)
}

/// The desktop's font in two weights, large type, and both themes.
fn style(ctx: &egui::Context) {
    // egui's own font is thin and small
    let mut fonts = egui::FontDefinitions::default();
    let mut load = |semibold: bool| {
        let file = platform::font_file(semibold).filter(|path| {
            path.extension().is_some_and(|ext| ["ttf", "otf"].iter().any(|e| ext.eq_ignore_ascii_case(e)))
        });
        let bytes = file.and_then(|path| std::fs::read(path).ok())?;
        let name = if semibold { "system semibold" } else { "system" };
        fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
        Some(name.to_string())
    };
    let (regular_face, semibold_face) = (load(false), load(true));
    let mut regular = fonts.families[&FontFamily::Proportional].clone();
    regular.splice(0..0, regular_face);
    // without a semibold face, titles are set in the regular one
    let mut strong = regular.clone();
    strong.splice(0..0, semibold_face);
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts.families.insert(semibold(), strong);
    ctx.set_fonts(fonts);
    for (theme, p) in [(Theme::Light, &LIGHT), (Theme::Dark, &DARK)] {
        ctx.style_mut_of(theme, |s| visuals(s, p));
    }
    // egui's own is dark; GNOME reports no preference while its style is light
    ctx.options_mut(|o| o.fallback_theme = Theme::Light);
}

fn visuals(s: &mut egui::Style, p: &Palette) {
    use egui::TextStyle::*;
    s.text_styles = [
        (Heading, FontId::new(28.0, semibold())),
        (Body, FontId::proportional(BODY)),
        (Button, FontId::proportional(BODY)),
        (Small, FontId::proportional(SMALL)),
        (Monospace, FontId::monospace(16.0)),
    ]
    .into();
    s.spacing.item_spacing = Vec2::new(10.0, 10.0);
    s.spacing.button_padding = Vec2::new(16.0, 9.0);
    s.spacing.interact_size.y = 40.0;
    s.spacing.combo_width = 260.0;
    s.spacing.icon_width = 20.0;
    s.spacing.icon_width_inner = 10.0;
    let v = &mut s.visuals;
    v.panel_fill = p.frame;
    v.window_fill = p.sheet;
    v.window_stroke = (1.0, p.border).into();
    v.window_corner_radius = 16.into();
    v.menu_corner_radius = 8.into();
    // only what floats has a shadow: the dialog, menus, the reading under the pointer
    let alpha = if v.dark_mode { 110 } else { 28 };
    v.window_shadow = Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(alpha) };
    v.popup_shadow = Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(alpha) };
    v.extreme_bg_color = p.sheet;
    v.faint_bg_color = p.raised;
    v.weak_text_color = Some(p.muted);
    v.hyperlink_color = p.text;
    v.disabled_alpha = 0.6;
    // marked text and the chosen entry of a list; the field typed in gets an ink edge
    v.selection.bg_fill = p.selection;
    v.selection.stroke = (1.5, p.text).into();
    v.text_cursor.stroke.color = p.text;
    let w = &mut v.widgets;
    w.noninteractive.fg_stroke.color = p.text;
    w.noninteractive.bg_stroke.color = p.border;
    w.noninteractive.bg_fill = p.sheet;
    for (state, fill, border) in [
        (&mut w.inactive, p.sheet, p.control),
        (&mut w.hovered, p.raised, p.muted),
        (&mut w.active, p.pressed, p.muted),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = (1.0, border).into();
        state.fg_stroke.color = p.text;
        state.corner_radius = CornerRadius::same(8);
        state.expansion = 0.0;
    }
    w.open = w.hovered;
}

/// How the window reaches the logger; tests pass a fake unit.
pub struct Device<P> {
    /// Whether a logger is plugged in, without talking to it; asked every frame.
    pub plugged_in: Box<dyn Fn() -> bool>,
    pub open: Arc<dyn Fn() -> io::Result<Logger<P>> + Send + Sync>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tone {
    Info,
    Positive,
    Warning,
    Error,
}

/// A message in the window, like KDE's inline messages.
struct Notice {
    tone: Tone,
    text: String,
}

impl Notice {
    fn new(tone: Tone, text: impl Into<String>) -> Option<Self> {
        Some(Self { tone, text: text.into() })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Task {
    Fetch,
    Start,
}

/// Why a task failed: talking to the logger or saving its readings.
enum Failure {
    Logger(io::Error),
    Save(io::Error),
}

enum Msg {
    Progress(usize, usize),
    Saved(PathBuf),
    /// The settings read (fetch) or written (start).
    Done(Result<Config, Failure>),
}

/// A task running on its own thread, so that the window stays responsive.
struct Job {
    task: Task,
    rx: Receiver<Msg>,
    progress: Option<(usize, usize)>,
    saved: Option<PathBuf>,
}

/// Fetch the readings and save them; with `setup`, then start that measurement.
/// The new measurement is only written once the old readings are saved.
fn work<P: Read + Write>(
    open: &dyn Fn() -> io::Result<Logger<P>>,
    tz: &TimeZone,
    dir: &Path,
    setup: Option<Setup>,
    send: &dyn Fn(Msg),
) -> Result<Config, Failure> {
    let mut logger = open().map_err(Failure::Logger)?;
    let config = logger.read_config().map_err(Failure::Logger)?;
    if config.samples_recorded() > 0 {
        let samples = logger
            .read_samples(&config, tz, |done, total| send(Msg::Progress(done, total)))
            .map_err(Failure::Logger)?;
        let csv = store::to_csv(&config, &samples, tz);
        let path = store::save_csv(dir, &config.name(), samples[0].time, tz, &csv).map_err(Failure::Save)?;
        send(Msg::Saved(path));
    }
    let Some(choice) = setup else {
        return Ok(config);
    };
    let new = config
        .with_setup(&choice, logger::now_civil(tz))
        .map_err(|e| Failure::Logger(io::Error::new(io::ErrorKind::InvalidInput, e)))?;
    logger.write_config(&new).map_err(Failure::Logger)?;
    Ok(new)
}

/// What to do about a logger that failed.
fn explain(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => tr!(
            "Kein Logger gefunden. Bitte den Logger anstecken und nochmal versuchen.",
            "No logger found. Please plug in the logger and try again."
        ),
        io::ErrorKind::ResourceBusy => tr!(
            "Ein anderes Programm benutzt den Logger. Bitte das andere Programm schließen und nochmal versuchen.",
            "Another program is using the logger. Please close the other program and try again."
        ),
        // only on Linux
        io::ErrorKind::PermissionDenied => tr!(
            "Kein Zugriff auf den Logger. Bitte den Logger abziehen, wieder anstecken und nochmal versuchen. Hilft \
             das nicht, fehlt die Geräteregel des Programms (udev).",
            "No access to the logger. Please unplug the logger, plug it in again and try again. If that does not \
             help, the program's device rule (udev) is missing."
        ),
        // only on Windows, where the setup installs the driver
        io::ErrorKind::Unsupported => tr!(
            "Windows hat noch keinen passenden Treiber für den Logger. Bitte das Setup des Programms nochmal \
             ausführen, dann den Logger abziehen und wieder anstecken.",
            "Windows has no driver for the logger yet. Please run the program's setup again, then unplug the \
             logger and plug it in again."
        ),
        _ => tr!(
            "Der Logger antwortet nicht richtig. Bitte den Logger abziehen, wieder anstecken und nochmal versuchen.\n\
             (Fehler: {e})",
            "The logger does not answer properly. Please unplug the logger, plug it in again and try again.\n\
             (Error: {e})"
        ),
    }
}

/// The name as the logger stores it: umlauts spelled out, at most 16 plain characters.
fn logger_name(input: &str) -> Result<String, &'static str> {
    let mut name = String::new();
    for c in input.trim().chars() {
        match c {
            'ä' => name += "ae",
            'ö' => name += "oe",
            'ü' => name += "ue",
            'Ä' => name += "Ae",
            'Ö' => name += "Oe",
            'Ü' => name += "Ue",
            'ß' => name += "ss",
            c if c == ' ' || c.is_ascii_graphic() => name.push(c),
            _ => {
                return Err(pick(
                    "Bitte nur Buchstaben ohne Akzente, Ziffern, Leerzeichen und einfache Satzzeichen.",
                    "Please use only letters without accents, digits, spaces and plain punctuation.",
                ));
            }
        }
    }
    match name.len() {
        0 => Err(pick(
            "Bitte einen Namen eingeben, zum Beispiel den Raum.",
            "Please enter a name, the room for example.",
        )),
        1..=16 => Ok(name),
        _ => Err(pick(
            "Der Name ist zu lang: Der Logger speichert höchstens 16 Zeichen, Umlaute zählen doppelt.",
            "The name is too long: the logger keeps at most 16 characters, and umlauts count twice.",
        )),
    }
}

/// The choices in "Neue Messung starten".
struct Form {
    name: String,
    interval: u32,
    button: bool,
    alarm: bool,
    temp: (i32, i32),
    humidity: (i32, i32),
}

impl Form {
    /// Filled in from the logger's last settings, if they were read.
    fn new(last: Option<&Config>) -> Self {
        let s = last.map(Setup::from_config).unwrap_or_default();
        // the window always writes Celsius
        let temp = if s.fahrenheit { Setup::default().temp_limits } else { s.temp_limits };
        Self {
            name: s.name,
            interval: s.interval_secs,
            button: s.start_by_button,
            alarm: s.led_alarm,
            temp: (temp.0 as i32, temp.1 as i32),
            humidity: (s.humidity_limits.0 as i32, s.humidity_limits.1 as i32),
        }
    }

    fn setup(&self) -> Result<Setup, &'static str> {
        let setup = Setup {
            name: logger_name(&self.name)?,
            samples: MAX_SAMPLES,
            interval_secs: self.interval,
            start_by_button: self.button,
            fahrenheit: false,
            temp_limits: (self.temp.0 as f32, self.temp.1 as f32),
            humidity_limits: (self.humidity.0 as f32, self.humidity.1 as f32),
            led_alarm: self.alarm,
        };
        setup.validate().map_err(|_| {
            pick("Diese Einstellungen nimmt der Logger nicht an.", "The logger does not take these settings.")
        })?;
        Ok(setup)
    }
}

/// Saving a picture of the charts: the buttons are hidden until it is taken.
#[derive(PartialEq)]
enum Picture {
    None,
    Wanted,
    Requested,
}

pub struct App<P> {
    device: Device<P>,
    tz: TimeZone,
    dir: PathBuf,
    /// Why the window cannot work at all.
    fatal: Option<String>,
    plugged: bool,
    /// A measurement was started on the logger plugged in: any further click
    /// would read it and so end it.
    started: bool,
    job: Option<Job>,
    /// About the logger, below its buttons.
    logger_notice: Option<Notice>,
    /// About the measurement shown, above it.
    page_notice: Option<Notice>,
    /// The settings read last, to fill in the next measurement.
    last_config: Option<Config>,
    measurements: Vec<store::Measurement>,
    chart: Option<Chart>,
    form: Option<Form>,
    reset_view: bool,
    picture: Picture,
    picture_rect: egui::Rect,
    pictures: (Sender<io::Result<PathBuf>>, Receiver<io::Result<PathBuf>>),
    /// Where the choice of light, dark or as the desktop is kept.
    theme_file: Option<PathBuf>,
    icon: Option<egui::TextureHandle>,
}

impl<P: Read + Write + 'static> App<P> {
    pub fn new(device: Device<P>, tz: Result<TimeZone, String>, dir: PathBuf, theme_file: Option<PathBuf>) -> Self {
        let (tz, fatal) = match tz {
            Ok(tz) => (tz, None),
            Err(e) => (
                TimeZone::UTC,
                Some(tr!(
                    "Die Zeitzone dieses Computers ist nicht eingestellt ({e}). Ohne sie stimmen die Uhrzeiten \
                     der Messwerte nicht. Bitte die Zeitzone in den Systemeinstellungen festlegen und das \
                     Programm neu starten.",
                    "This computer's time zone is not set ({e}). Without it, the times of the readings are \
                     wrong. Please set the time zone in the system settings and start the program again."
                )),
            ),
        };
        let mut app = Self {
            device,
            tz,
            dir,
            fatal,
            plugged: false,
            started: false,
            job: None,
            logger_notice: None,
            page_notice: None,
            last_config: None,
            measurements: Vec::new(),
            chart: None,
            form: None,
            reset_view: false,
            picture: Picture::None,
            picture_rect: egui::Rect::NOTHING,
            pictures: mpsc::channel(),
            theme_file,
            icon: None,
        };
        app.refresh(None);
        app
    }

    /// Read the saved measurements again and show `path`, or keep the one shown.
    fn refresh(&mut self, path: Option<&Path>) {
        self.measurements = store::list(&self.dir);
        let keep = path.map(Path::to_path_buf).or_else(|| self.chart.as_ref().map(|c| c.measurement.path.clone()));
        let pick = keep.and_then(|p| self.measurements.iter().find(|m| m.path == p)).or(self.measurements.first());
        self.chart = pick.cloned().map(|m| Chart::new(m, &self.tz));
        self.reset_view = true;
    }

    fn select(&mut self, i: usize) {
        self.chart = Some(Chart::new(self.measurements[i].clone(), &self.tz));
        self.page_notice = None;
    }

    /// The whole window, once per frame.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let p = palette(&ctx);
        egui::Panel::left("logger")
            .exact_size(SIDEBAR)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(p.frame).inner_margin(Margin::same(20)))
            .show(ui, |ui| self.sidebar(ui));
        // the measurement on a sheet, inset from the window's edges
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.frame).inner_margin(Margin { left: 0, right: 8, top: 8, bottom: 8 }))
            .show(ui, |ui| {
                egui::Frame::new()
                    .fill(p.sheet)
                    .stroke((1.0, p.border))
                    .corner_radius(16)
                    .inner_margin(Margin::same(24))
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        self.page(ui);
                    });
            });
        self.dialog(&ctx);
        self.take_picture(&ctx);
    }

    /// Whether a logger is plugged in, and what the task thread reports.
    fn poll(&mut self, ctx: &egui::Context) {
        let plugged = (self.device.plugged_in)();
        if plugged != self.plugged {
            self.plugged = plugged;
            self.started = false;
            // unplugged, the reminders are done, but what went wrong (often the
            // unplugging itself, noticed here only later) stays to be read;
            // plugged in, a new logger starts afresh
            let keep = |n: &Notice| !plugged && matches!(n.tone, Tone::Warning | Tone::Error);
            if !self.logger_notice.as_ref().is_some_and(keep) {
                self.logger_notice = None;
            }
        }

        let mut done = None;
        if let Some(job) = &mut self.job {
            while let Ok(msg) = job.rx.try_recv() {
                match msg {
                    Msg::Progress(n, total) => job.progress = Some((n, total)),
                    Msg::Saved(path) => job.saved = Some(path),
                    Msg::Done(result) => done = Some(result),
                }
            }
        }
        if let Some(result) = done
            && let Some(job) = self.job.take()
        {
            self.finish(job, result);
        }
        if let Ok(result) = self.pictures.1.try_recv() {
            self.picture = Picture::None;
            self.page_notice = match result {
                Ok(path) => {
                    let path = path.display();
                    Notice::new(Tone::Positive, tr!("Bild gespeichert: {path}", "Picture saved: {path}"))
                }
                Err(e) => {
                    let hint = platform::save_hint(&e);
                    Notice::new(
                        Tone::Error,
                        tr!(
                            "Das Bild konnte nicht gespeichert werden.{hint}\n({e})",
                            "The picture could not be saved.{hint}\n({e})"
                        ),
                    )
                }
            };
        }
        // closing the window during a task would cut the logger off
        if ctx.input(|i| i.viewport().close_requested()) && self.job.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.logger_notice = Notice::new(
                Tone::Warning,
                pick("Bitte warten, bis der Logger fertig ist.", "Please wait until the logger is done."),
            );
        }
    }

    fn start_job(&mut self, ctx: &egui::Context, task: Task, setup: Option<Setup>) {
        let (tx, rx) = mpsc::channel();
        let (open, tz, dir, ctx) = (self.device.open.clone(), self.tz.clone(), self.dir.clone(), ctx.clone());
        let english = lang::english();
        std::thread::spawn(move || {
            lang::set_english(english);
            let send = |msg| {
                tx.send(msg).ok();
                ctx.request_repaint();
            };
            send(Msg::Done(work(&*open, &tz, &dir, setup, &send)));
        });
        self.job = Some(Job { task, rx, progress: None, saved: None });
        self.logger_notice = None;
    }

    fn finish(&mut self, job: Job, result: Result<Config, Failure>) {
        if let Some(path) = &job.saved {
            self.refresh(Some(path));
            self.page_notice = None;
        }
        let saved = if job.saved.is_some() {
            pick("\nDie bisherigen Messwerte sind gesichert.", "\nThe readings so far are saved.")
        } else {
            ""
        };
        self.logger_notice = match (job.task, result) {
            (Task::Fetch, Ok(config)) => {
                let notice = self.fetched(&config);
                self.last_config = Some(config);
                notice
            }
            (Task::Start, Ok(config)) => {
                let name = config.name();
                let how = every(config.interval_secs());
                let text = if config.start_by_button() {
                    tr!(
                        "Die Messung „{name}“ ({how}) wartet auf den Knopf.\nBitte den Logger jetzt abziehen, an \
                         den Messort bringen und dort den Knopf drücken, bis beide Lämpchen gleichzeitig blinken.",
                        "The measurement “{name}” ({how}) waits for the button.\nPlease unplug the logger now, take \
                         it where it is to measure and press its button there until both lights flash together."
                    )
                } else {
                    tr!(
                        "Die Messung „{name}“ läuft ({how}).\nBitte den Logger jetzt abziehen und an den Messort \
                         bringen.",
                        "The measurement “{name}” is running ({how}).\nPlease unplug the logger now and take it \
                         where it is to measure."
                    )
                };
                self.last_config = Some(config);
                self.started = true;
                Notice::new(Tone::Positive, text + saved)
            }
            (task, Err(Failure::Save(e))) => {
                let not_started = match task {
                    Task::Start => pick(
                        "\nDie neue Messung wurde deshalb nicht gestartet.",
                        "\nSo the new measurement was not started.",
                    ),
                    Task::Fetch => "",
                };
                let hint = platform::save_hint(&e);
                Notice::new(
                    Tone::Error,
                    tr!(
                        "Die Messwerte konnten nicht gespeichert werden.{hint}{not_started}\n({e})",
                        "The readings could not be saved.{hint}{not_started}\n({e})"
                    ),
                )
            }
            (Task::Fetch, Err(Failure::Logger(e))) => Notice::new(Tone::Error, explain(&e)),
            (Task::Start, Err(Failure::Logger(e))) => {
                let why = explain(&e);
                Notice::new(
                    Tone::Error,
                    tr!(
                        "Die neue Messung konnte nicht gestartet werden. {why}{saved}",
                        "The new measurement could not be started. {why}{saved}"
                    ),
                )
            }
        };
    }

    /// How full the logger was, that reading it ended the measurement, and
    /// that it should be unplugged now. Name, interval and start are shown
    /// with the readings.
    fn fetched(&self, c: &Config) -> Option<Notice> {
        let unplug = pick(
            "Bitte den Logger jetzt abziehen, damit sich seine Batterie nicht entlädt.",
            "Please unplug the logger now, so that its battery does not run down.",
        );
        let n = c.samples_recorded().min(MAX_SAMPLES);
        if n == 0 {
            return Notice::new(
                Tone::Info,
                tr!("Auf dem Logger sind keine Messwerte.\n{unplug}", "There are no readings on the logger.\n{unplug}"),
            );
        }
        let (got, of) = (count(n.into()), count(c.samples_configured().into()));
        let got = tr!("{got} von {of} Messwerten geholt und gespeichert.", "{got} of {of} readings fetched and saved.");
        let ended = pick(
            "Die Messung ist damit beendet. Für weitere Messwerte bitte eine neue Messung starten.",
            "This ends the measurement. For more readings, please start a new measurement.",
        );
        let only_first = n == 1 && c.samples_configured() > 1;
        // a measurement takes its first reading when it starts; under 30 s a
        // unit took no further one (older versions of this program offered 2 to 10 s)
        if only_first && c.interval_secs() < 30 {
            let how = every(c.interval_secs());
            let why = tr!(
                "Mit einem Messtakt unter 30 Sekunden (hier {how}) misst der Logger nur den ersten Wert. Bitte \
                 eine neue Messung mit mindestens 30 Sekunden starten.",
                "At an interval under 30 seconds (here {how}) the logger takes only the first reading. Please \
                 start a new measurement with at least 30 seconds."
            );
            return Notice::new(Tone::Warning, format!("{got}\n{why}\n{unplug}"));
        }
        // otherwise it was read before (which ends a measurement) or, with a
        // flat battery, it records nothing once unplugged (vendor manual: no LED)
        let running = c.start(&self.tz).map(|t| (Timestamp::now() - t).as_secs());
        if only_first && running.is_some_and(|secs| secs > (3 * c.interval_secs() as i64).max(120)) {
            let why = pick(
                "Seit dem Start kam kein Messwert dazu: Entweder wurde die Messung schon früher ausgelesen, \
                 oder die Batterie ist leer.",
                "No reading came in since the start: either the measurement was read before, or the battery is \
                 flat.",
            );
            return Notice::new(Tone::Warning, format!("{got}\n{why}\n{ended}\n{unplug}"));
        }
        if n < c.samples_configured() {
            return Notice::new(Tone::Info, format!("{got}\n{ended}\n{unplug}"));
        }
        Notice::new(Tone::Info, format!("{got}\n{unplug}"))
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let p = palette(ui.ctx());
        // the program, by its icon and name
        let icon = self.icon.get_or_insert_with(|| {
            let png = eframe::icon_data::from_png_bytes(ICON).unwrap_or_default();
            let image = egui::ColorImage::from_rgba_unmultiplied([png.width as usize, png.height as usize], &png.rgba);
            let smooth =
                egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
            ui.ctx().load_texture("icon", image, smooth)
        });
        ui.horizontal(|ui| {
            ui.add(egui::Image::new((icon.id(), Vec2::splat(32.0))));
            ui.label(RichText::new(name()).size(22.0).family(semibold()));
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            let text = match (self.job.is_some(), self.plugged) {
                (true, _) => pick("Logger wird gelesen", "Reading the logger"),
                (false, true) => pick("Logger angesteckt", "Logger plugged in"),
                (false, false) => pick("Kein Logger angesteckt", "No logger plugged in"),
            };
            // like the logger's own green lamp
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            if self.plugged {
                ui.painter().circle_filled(dot.center(), 6.0, p.positive);
            } else {
                ui.painter().circle_stroke(dot.center(), 5.0, (1.5, p.muted));
            }
            ui.label(text);
        });
        let full = Vec2::new(ui.available_width(), 44.0);
        if let Some(job) = &self.job {
            let (text, fraction) = match (job.task, job.progress) {
                (Task::Fetch, Some((n, total))) => {
                    let (done, all) = (count(n as u64), count(total as u64));
                    (
                        tr!("Messwerte werden geholt: {done} von {all}", "Fetching readings: {done} of {all}"),
                        n as f32 / total as f32,
                    )
                }
                (Task::Start, Some((n, total))) if n < total => {
                    let (done, all) = (count(n as u64), count(total as u64));
                    (
                        tr!("Messwerte werden gesichert: {done} von {all}", "Saving readings: {done} of {all}"),
                        n as f32 / total as f32,
                    )
                }
                (Task::Start, Some(_)) => {
                    (tr!("Neue Messung wird eingerichtet …", "Setting up the new measurement …"), 1.0)
                }
                (_, None) => (tr!("Verbindung zum Logger …", "Connecting to the logger …"), 0.0),
            };
            ui.add(egui::ProgressBar::new(fraction).desired_height(10.0).fill(p.primary));
            ui.label(text);
        } else {
            // without a time zone the times written and saved would be wrong
            let ready = self.plugged && !self.started && self.fatal.is_none();
            if ui.add_enabled(ready, primary(p, fetch_label(), ready).min_size(full)).clicked() {
                self.start_job(ui.ctx(), Task::Fetch, None);
            }
            if ui.add_enabled(ready, Button::new(start_label()).min_size(full)).clicked() {
                self.form = Some(Form::new(self.last_config.as_ref()));
            }
            small(
                ui,
                match (self.plugged, self.started) {
                    (true, true) => pick(
                        "Bis zum Abziehen gesperrt, damit die neue Messung nicht aus Versehen endet.",
                        "Locked until unplugged, so that the new measurement does not end by mistake.",
                    ),
                    (true, false) => {
                        pick("Das Auslesen beendet die laufende Messung.", "Reading ends the running measurement.")
                    }
                    (false, _) => pick(
                        "Zum Auslesen oder Starten den Logger in einen USB-Anschluss stecken.",
                        "To read or start, plug the logger into a USB port.",
                    ),
                },
                p.muted,
            );
        }
        if let Some(n) = &self.logger_notice {
            // a long one scrolls on a small screen instead of covering what is below
            let room = (ui.available_height() - 240.0).max(60.0);
            ScrollArea::vertical()
                .id_salt("notice")
                .auto_shrink([false, true])
                .min_scrolled_height(0.0)
                .max_height(room)
                .show(ui, |ui| notice(ui, n));
        }
        ui.add_space(16.0);

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            if ui.button(pick("Ordner öffnen", "Open folder")).on_hover_text(self.dir.display().to_string()).clicked()
            {
                let opened = std::fs::create_dir_all(&self.dir).and_then(|()| platform::open_folder(&self.dir));
                if let Err(e) = opened {
                    let dir = self.dir.display();
                    self.page_notice = Notice::new(
                        Tone::Error,
                        tr!(
                            "Der Ordner {dir} ließ sich nicht öffnen ({e}).",
                            "The folder {dir} could not be opened ({e})."
                        ),
                    );
                }
            }
            ui.add_space(6.0);
            if let Some(choice) = theme_switch(ui) {
                ui.ctx().set_theme(choice);
                if let Some(file) = &self.theme_file
                    && let Err(e) = save_theme(file, choice)
                {
                    self.page_notice = Notice::new(
                        Tone::Error,
                        tr!(
                            "Die Darstellung ließ sich nicht speichern ({e}).",
                            "The appearance could not be saved ({e})."
                        ),
                    );
                }
            }
            small(ui, pick("Darstellung", "Appearance"), p.muted);
            ui.add_space(6.0);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.label(RichText::new(pick("Gespeicherte Messungen", "Saved measurements")).family(semibold()));
                if self.measurements.is_empty() {
                    ui.label(RichText::new(pick("Noch keine", "None yet")).color(p.muted));
                }
                let shown = self.chart.as_ref().map(|c| c.measurement.path.clone());
                let mut picked = None;
                // never taller than the room left, or it would cover what is below
                ScrollArea::vertical().auto_shrink(false).min_scrolled_height(0.0).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, m) in self.measurements.iter().enumerate() {
                        let first = local(m.readings[0].time, &self.tz);
                        let last = local(m.readings[m.readings.len() - 1].time, &self.tz);
                        let n = m.readings.len() as u64;
                        let range = days(&first, &last);
                        let values = match n {
                            1 => pick("Wert", "reading"),
                            _ => pick("Werte", "readings"),
                        };
                        let sub = format!("{range} · {} {values}", count(n));
                        if list_item(ui, &m.title(), &sub, shown.as_ref() == Some(&m.path)).clicked() {
                            picked = Some(i);
                        }
                    }
                });
                if let Some(i) = picked {
                    self.select(i);
                }
            });
        });
    }

    fn page(&mut self, ui: &mut Ui) {
        let p = palette(ui.ctx());
        if let Some(text) = &self.fatal {
            notice(ui, &Notice { tone: Tone::Error, text: text.clone() });
            return;
        }
        if let Some(n) = &self.page_notice {
            notice(ui, n);
        }
        let Some(chart) = &mut self.chart else {
            ui.add_space(ui.available_height() / 3.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(pick("Noch keine Messungen gespeichert", "No measurements saved yet"))
                        .size(24.0)
                        .family(semibold()),
                );
                let fetch = fetch_label();
                ui.label(
                    RichText::new(tr!(
                        "Logger anstecken und auf „{fetch}“ klicken.",
                        "Plug in the logger and click “{fetch}”."
                    ))
                    .color(p.muted),
                );
            });
            return;
        };
        let m = &chart.measurement;
        let (first, last) = (m.readings[0].time, m.readings[m.readings.len() - 1].time);
        let interval = chart.interval().map(|secs| format!(" · {}", every(secs as u32))).unwrap_or_default();
        let n = m.readings.len() as u64;
        let (title, path) = (m.title(), m.path.clone());
        let mut action = None;
        // the buttons beside the title, or below it when the window is too narrow
        let buttons = self.picture == Picture::None;
        let width = |text: &str, font| ui.painter().layout_no_wrap(text.into(), font, p.text).size().x;
        let pad = 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
        let wanted = width(&title, FontId::new(28.0, semibold()))
            + action_texts().iter().map(|(label, _)| width(label, FontId::proportional(BODY)) + pad).sum::<f32>();
        let beside = wanted + 24.0 <= ui.available_width();
        let rect = ui
            .scope(|ui| {
                ui.horizontal(|ui| {
                    ui.heading(title);
                    if buttons && beside {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| action = actions(ui, true));
                    }
                });
                let (from, to) = (day_time(&local(first, &self.tz)), day_time(&local(last, &self.tz)));
                let values = match n {
                    1 => pick("Messwert", "reading"),
                    _ => pick("Messwerte", "readings"),
                };
                let values = format!("{} {values}", count(n));
                ui.label(
                    RichText::new(tr!("{from} bis {to}{interval} · {values}", "{from} to {to}{interval} · {values}"))
                        .color(p.muted),
                );
                if buttons && !beside {
                    ui.horizontal_wrapped(|ui| action = actions(ui, false));
                }
                if let Some(text) = chart.advice() {
                    notice(ui, &Notice { tone: Tone::Info, text });
                }
                ui.add_space(12.0);
                chart.show(ui, &self.tz, std::mem::take(&mut self.reset_view), p);
            })
            .response
            .rect;
        self.picture_rect = rect.expand(12.0);
        match action {
            Some(Action::Whole) => self.reset_view = true,
            Some(Action::Picture) => self.picture = Picture::Wanted,
            Some(Action::Table) => {
                if let Err(e) = platform::open_in_calc(&path, "--infilter=CSV:44,34,76,1,,1033") {
                    let path = path.display();
                    self.page_notice = Notice::new(
                        Tone::Error,
                        tr!(
                            "LibreOffice ließ sich nicht starten ({e}). Die Messwerte liegen in {path}.",
                            "LibreOffice could not be started ({e}). The readings are in {path}."
                        ),
                    );
                }
            }
            None => {}
        }
    }

    /// Once the buttons are hidden: a screenshot, cut to the charts, saved
    /// next to the readings.
    fn take_picture(&mut self, ctx: &egui::Context) {
        if self.picture != Picture::Wanted {
            return;
        }
        let Some(chart) = &self.chart else {
            self.picture = Picture::None;
            return;
        };
        self.picture = Picture::Requested;
        let (tx, ctx2) = (self.pictures.0.clone(), ctx.clone());
        let (rect, ppp) = (self.picture_rect, ctx.pixels_per_point());
        let (dir, stem) = (self.dir.clone(), chart.measurement.stem());
        ctx.request_screenshot(move |image| {
            let [w, h] = image.resolution();
            let px = |v: f32, max: usize| ((v * ppp).round().max(0.0) as usize).min(max);
            let (x0, y0, x1, y1) = (px(rect.min.x, w), px(rect.min.y, h), px(rect.max.x, w), px(rect.max.y, h));
            let mut rgba = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
            for y in y0..y1 {
                for p in &image.pixels()[y * w + x0..y * w + x1] {
                    rgba.extend_from_slice(&p.to_array());
                }
            }
            let mut png = Vec::new();
            let encoded = image::RgbaImage::from_raw((x1 - x0) as u32, (y1 - y0) as u32, rgba)
                .ok_or_else(|| io::Error::other("empty picture"))
                .and_then(|img| {
                    img.write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(io::Error::other)
                });
            tx.send(encoded.and_then(|()| store::save_new(&dir, &stem, "png", &png))).ok();
            ctx2.request_repaint();
        });
    }

    /// "New measurement": choices, then the logger is saved and written.
    fn dialog(&mut self, ctx: &egui::Context) {
        let Some(form) = &mut self.form else {
            return;
        };
        let mut start = None;
        let mut cancel = false;
        let modal = egui::Modal::new(Id::unique("new measurement"))
            .frame(egui::Frame::window(&ctx.global_style()).inner_margin(Margin::same(28)))
            .show(ctx, |ui| {
                ui.set_width(600.0);
                ui.label(
                    RichText::new(pick("Neue Messung starten", "Start a new measurement"))
                        .size(24.0)
                        .family(semibold()),
                );
                ui.add_space(8.0);
                let setup = form.setup();
                let p = palette(ui.ctx());
                egui::Grid::new("choices").num_columns(2).spacing([20.0, 14.0]).show(ui, |ui| {
                    let label = form_label(ui, "Name");
                    ui.vertical(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut form.name)
                                .hint_text(pick("Raum eingeben, z. B. Keller", "Enter the room, e.g. Cellar"))
                                .desired_width(320.0),
                        )
                        .labelled_by(label.id);
                        match logger_name(&form.name) {
                            Ok(name) if name != form.name.trim() => {
                                small(
                                    ui,
                                    tr!(
                                        "Gespeichert wird „{name}“: Der Logger kennt keine Umlaute.",
                                        "Saved as “{name}”: the logger knows no umlauts."
                                    ),
                                    p.muted,
                                );
                            }
                            Err(e) if !form.name.trim().is_empty() => small(ui, e, p.negative),
                            _ => {}
                        }
                    });
                    ui.end_row();

                    let label = form_label(ui, pick("Messtakt", "Interval"));
                    ui.vertical(|ui| {
                        ComboBox::from_id_salt("interval")
                            .selected_text(every(form.interval))
                            .show_ui(ui, |ui| {
                                for secs in INTERVALS {
                                    ui.selectable_value(&mut form.interval, secs, every(secs));
                                }
                            })
                            .response
                            .labelled_by(label.id);
                        let lasts = MAX_SAMPLES as i64 * form.interval as i64;
                        let until = if form.button {
                            tr!(" ab dem Knopfdruck", " from the press of the button")
                        } else {
                            let end = Timestamp::now().checked_add(jiff::SignedDuration::from_secs(lasts)).ok();
                            let end = end.map(|t| day(&local(t, &self.tz)));
                            end.map(|end| tr!(", bis etwa {end}", ", until about {end}")).unwrap_or_default()
                        };
                        let (n, time) = (count(MAX_SAMPLES.into()), duration(lasts));
                        small(
                            ui,
                            tr!(
                                "Der Speicher reicht für {n} Messwerte: {time}{until}.",
                                "The memory holds {n} readings: {time}{until}."
                            ),
                            p.muted,
                        );
                    });
                    ui.end_row();

                    form_label(ui, "Start");
                    ui.vertical(|ui| {
                        ui.radio_value(&mut form.button, false, pick("Sofort", "At once"));
                        ui.radio_value(
                            &mut form.button,
                            true,
                            pick("Wenn der Knopf am Logger gedrückt wird", "When the logger's button is pressed"),
                        );
                    });
                    ui.end_row();

                    form_label(ui, "Alarm");
                    ui.vertical(|ui| {
                        ui.checkbox(
                            &mut form.alarm,
                            pick(
                                "Alarm-Lämpchen blinkt außerhalb dieser Grenzen",
                                "Alarm light flashes outside these limits",
                            ),
                        );
                        ui.add_enabled_ui(form.alarm, |ui| {
                            let (t, h) = (&mut form.temp, &mut form.humidity);
                            limits(ui, pick("Temperatur", "Temperature"), &mut t.0, &mut t.1, -40..=70, "°C");
                            limits(ui, pick("Luftfeuchte", "Humidity"), &mut h.0, &mut h.1, 0..=100, "%");
                        });
                    });
                    ui.end_row();
                });
                ui.add_space(8.0);
                small(
                    ui,
                    pick(
                        "Vorher werden die Messwerte auf dem Logger gesichert, danach gelöscht.",
                        "First the readings on the logger are saved, then erased.",
                    ),
                    p.muted,
                );
                ui.add_space(8.0);
                // one row, right-aligned: on its own the layout would take all the height left
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let go = pick("Messung starten", "Start measurement");
                        if ui.add_enabled(setup.is_ok(), primary(p, go, setup.is_ok())).clicked() {
                            start = setup.ok();
                        }
                        if ui.button(pick("Abbrechen", "Cancel")).clicked() {
                            cancel = true;
                        }
                    })
                });
            });
        if cancel || modal.should_close() {
            self.form = None;
        }
        if let Some(setup) = start {
            self.form = None;
            self.start_job(ctx, Task::Start, Some(setup));
        }
    }
}

impl<P: Read + Write + 'static> eframe::App for App<P> {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }

    /// The desktop's light or dark style as `platform::watch_style` reports it,
    /// where winit reports none; egui follows it while the choice is "Automatisch" ("Automatic").
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(Some(theme)) = ctx.data(|d| d.get_temp::<Option<Theme>>(Id::unique(DESKTOP_STYLE))) {
            raw_input.system_theme = Some(theme);
        }
    }
}

/// The label of a row in a form: right-aligned, level with the first line
/// of its field, like KDE's forms.
fn form_label(ui: &mut Ui, text: &str) -> egui::Response {
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        ui.add_space(7.0);
        ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Extend))
    })
    .inner
}

fn fetch_label() -> &'static str {
    pick("Messwerte holen", "Fetch readings")
}

fn start_label() -> &'static str {
    pick("Neue Messung starten …", "New measurement …")
}

/// What can be done with the measurement shown.
#[derive(Clone, Copy)]
enum Action {
    Whole,
    Picture,
    Table,
}

const ACTIONS: [Action; 3] = [Action::Whole, Action::Picture, Action::Table];

/// The labels of `ACTIONS`, with a hint each.
fn action_texts() -> [(&'static str, &'static str); 3] {
    [
        (
            pick("Ganze Messung zeigen", "Show whole measurement"),
            pick("Auch per Doppelklick ins Diagramm", "Also by a double click into the chart"),
        ),
        (
            pick("Als Bild speichern", "Save as picture"),
            pick(
                "Die Diagramme als PNG-Bild neben die Messwerte legen",
                "Put the charts as a PNG picture next to the readings",
            ),
        ),
        (
            pick("In LibreOffice öffnen", "Open in LibreOffice"),
            pick("Die Messwerte als Tabelle öffnen", "Open the readings as a spreadsheet"),
        ),
    ]
}

/// The buttons of `ACTIONS`, in reverse for a right-to-left row; the one clicked.
fn actions(ui: &mut Ui, reverse: bool) -> Option<Action> {
    let mut clicked = None;
    let mut order: Vec<_> = ACTIONS.into_iter().zip(action_texts()).collect();
    if reverse {
        order.reverse();
    }
    for (action, (label, hint)) in order {
        if ui.button(label).on_hover_text(hint).clicked() {
            clicked = Some(action);
        }
    }
    clicked
}

fn small(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.label(RichText::new(text).size(SMALL).color(color));
}

/// The one main action: filled in ink. Disabled, it looks like any other
/// button, since a dimmed ink fill would leave its label hard to read.
fn primary<'a>(p: &Palette, text: &'a str, enabled: bool) -> Button<'a> {
    if enabled { Button::new(RichText::new(text).color(p.on_primary)).fill(p.primary) } else { Button::new(text) }
}

/// "Temperatur von [0] bis [40] °C"
fn limits(ui: &mut Ui, what: &str, lo: &mut i32, hi: &mut i32, range: std::ops::RangeInclusive<i32>, unit: &str) {
    ui.horizontal(|ui| {
        ui.add_sized([110.0, 20.0], egui::Label::new(what));
        ui.label(pick("von", "from"));
        let max = *hi;
        ui.add(egui::DragValue::new(lo).range(*range.start()..=max).suffix(format!(" {unit}")))
            .on_hover_text(tr!("{what}: untere Grenze", "{what}: lower limit"));
        ui.label(pick("bis", "to"));
        let min = *lo;
        ui.add(egui::DragValue::new(hi).range(min..=*range.end()).suffix(format!(" {unit}")))
            .on_hover_text(tr!("{what}: obere Grenze", "{what}: upper limit"));
    });
}

/// A message, tinted by what it is about; information is a plain card.
fn notice(ui: &mut Ui, n: &Notice) {
    let p = palette(ui.ctx());
    let (fill, edge) = match n.tone {
        Tone::Info => (p.sheet, p.control),
        Tone::Positive => (p.positive_bg, p.positive),
        Tone::Warning => (p.warning_bg, p.warning),
        Tone::Error => (p.negative_bg, p.negative),
    };
    egui::Frame::new().fill(fill).stroke((1.0, edge)).corner_radius(8).inner_margin(Margin::symmetric(14, 12)).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.label(&n.text);
        },
    );
}

/// An entry of the list of measurements: title and a line below. The one
/// shown is set like the sheet that shows it.
fn list_item(ui: &mut Ui, title: &str, sub: &str, selected: bool) -> egui::Response {
    let p = palette(ui.ctx());
    let width = ui.available_width();
    let layout =
        |text: &str, size, color| ui.painter().layout(text.into(), FontId::proportional(size), color, width - 28.0);
    let (title_text, sub_text) = (layout(title, BODY, p.text), layout(sub, SMALL, p.muted));
    let height = title_text.size().y + sub_text.size().y + 20.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    response.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, selected, title));
    let (fill, edge) = match (selected, response.hovered()) {
        (true, _) => (p.sheet, p.border),
        (false, true) => (p.raised, Color32::TRANSPARENT),
        (false, false) => (Color32::TRANSPARENT, Color32::TRANSPARENT),
    };
    let edge = if response.has_focus() { egui::Stroke::new(2.0, p.text) } else { egui::Stroke::new(1.0, edge) };
    ui.painter().rect(rect, 8, fill, edge, egui::StrokeKind::Inside);
    let top = rect.min + Vec2::new(14.0, 9.0);
    let below = top + Vec2::new(0.0, title_text.size().y + 2.0);
    ui.painter().galley(top, title_text, p.text);
    ui.painter().galley(below, sub_text, p.muted);
    response
}

/// Light, dark or as the desktop: three choices in one track.
fn theme_switch(ui: &mut Ui) -> Option<ThemePreference> {
    let p = palette(ui.ctx());
    let current = ui.ctx().options(|o| o.theme_preference);
    let mut picked = None;
    egui::Frame::new().fill(p.raised).corner_radius(10).inner_margin(Margin::same(3)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (choice, label, hint) in [
                (
                    ThemePreference::System,
                    pick("Automatisch", "Automatic"),
                    pick("Hell oder dunkel, wie im System eingestellt", "Light or dark, as set in the system"),
                ),
                (ThemePreference::Light, pick("Hell", "Light"), pick("Immer hell", "Always light")),
                (ThemePreference::Dark, pick("Dunkel", "Dark"), pick("Immer dunkel", "Always dark")),
            ] {
                let selected = choice == current;
                let text = ui.painter().layout_no_wrap(label.into(), FontId::proportional(BODY), p.text);
                let (rect, response) = ui.allocate_exact_size(text.size() + Vec2::new(28.0, 14.0), Sense::click());
                response.widget_info(|| WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));
                let fill = match (selected, response.hovered()) {
                    (true, _) => p.sheet,
                    (false, true) => p.pressed,
                    (false, false) => Color32::TRANSPARENT,
                };
                let edge = match (response.has_focus(), selected) {
                    (true, _) => egui::Stroke::new(2.0, p.text),
                    (false, true) => egui::Stroke::new(1.0, p.border),
                    (false, false) => egui::Stroke::NONE,
                };
                ui.painter().rect(rect, 8, fill, edge, egui::StrokeKind::Inside);
                ui.painter().galley(rect.center() - text.size() / 2.0, text, p.text);
                if response.on_hover_text(hint).clicked() {
                    picked = Some(choice);
                }
            }
        });
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeLogger, Fault, SharedFake};
    use crate::store::tests::Scratch;
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use jiff::civil::{DateTime, date};
    use std::cell::Cell;
    use std::rc::Rc;

    struct Rig {
        harness: Harness<'static, App<SharedFake>>,
        fake: SharedFake,
        plugged: Rc<Cell<bool>>,
        dir: Scratch,
    }

    impl Rig {
        fn folder(&self) -> PathBuf {
            self.dir.0.join("Datenlogger")
        }
        fn click(&mut self, label: &str) {
            self.harness.get_by_label(label).click();
            self.harness.run_ok();
        }
        fn type_name(&mut self, text: &str) {
            let field = self.harness.get_by_role_and_label(Role::TextInput, "Name");
            field.focus();
            field.type_text(text);
            self.harness.run_ok();
        }
        /// Run frames until the task thread is done.
        fn finish(&mut self) {
            for _ in 0..2000 {
                if self.harness.state().job.is_none() {
                    self.harness.run_ok();
                    return;
                }
                self.harness.step();
                std::thread::sleep(Duration::from_millis(1));
            }
            panic!("the task did not finish");
        }
        fn notice(&self) -> String {
            self.harness.state().logger_notice.as_ref().map(|n| n.text.clone()).unwrap_or_default()
        }
        fn files(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.folder())
                .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                .unwrap_or_default();
            names.sort();
            names
        }
    }

    /// A unit holding `samples` of the measurement `setup` started at `start`,
    /// also with an interval this program no longer writes.
    fn unit(setup: Setup, start: DateTime, samples: &[(i16, i16)]) -> FakeLogger {
        let valid = Setup { interval_secs: 60, ..setup.clone() };
        let mut raw = *Config::from_bytes([0; 64]).with_setup(&valid, start).unwrap().as_bytes();
        raw[12..16].copy_from_slice(&setup.interval_secs.to_le_bytes());
        raw[8..12].copy_from_slice(&(samples.len() as u32).to_le_bytes());
        // once running, the logger replaces the 0xce marks: 0 = button pressed at once
        raw[0] = 0;
        raw[60] = 0;
        FakeLogger::new(&Config::from_bytes(raw), samples)
    }
    /// "Old", every 60 s, started by button.
    fn old() -> Setup {
        Setup { name: "Old".into(), start_by_button: true, ..Setup::default() }
    }
    fn holding(samples: &[(i16, i16)]) -> FakeLogger {
        unit(old(), date(2024, 3, 5).at(9, 15, 30, 0), samples)
    }

    fn rig_with(fake: FakeLogger, name: &str, open: Option<io::ErrorKind>) -> Rig {
        build(fake, name, open, Ok(TimeZone::UTC))
    }
    fn build(fake: FakeLogger, name: &str, open: Option<io::ErrorKind>, tz: Result<TimeZone, String>) -> Rig {
        let fake = SharedFake::new(fake);
        let plugged = Rc::new(Cell::new(true));
        let dir = Scratch::new(name);
        let shared = fake.clone();
        let device = Device {
            plugged_in: Box::new({
                let plugged = plugged.clone();
                move || plugged.get()
            }),
            open: Arc::new(move || match open {
                Some(kind) => Err(io::Error::new(kind, "refused")),
                None => Ok(Logger::new(shared.clone())),
            }),
        };
        let app = App::new(device, tz, dir.0.join("Datenlogger"), Some(dir.0.join("theme")));
        let mut harness = Harness::builder()
            .with_size([1400.0, 900.0])
            .with_context_setup(style)
            .build_ui_state(|ui, app: &mut App<SharedFake>| app.show(ui), app);
        harness.run_ok();
        Rig { harness, fake, plugged, dir }
    }
    fn rig(fake: FakeLogger, name: &str) -> Rig {
        rig_with(fake, name, None)
    }
    fn disabled(rig: &Rig, label: &str) -> bool {
        rig.harness.get_by_label(label).accesskit_node().is_disabled()
    }
    const BUTTONS: [&str; 2] = ["Messwerte holen", "Neue Messung starten …"];

    #[test]
    fn without_a_logger_nothing_can_be_started() {
        let mut rig = rig(holding(&[]), "unplugged");
        rig.plugged.set(false);
        rig.harness.step();
        rig.harness.run_ok();
        assert!(BUTTONS.iter().all(|b| disabled(&rig, b)));
        rig.harness.get_by_label("Kein Logger angesteckt");
        rig.harness.get_by_label("Noch keine Messungen gespeichert");
        assert!(rig.fake.get().received.is_empty(), "the logger is not touched");
    }

    #[test]
    fn without_a_time_zone_nothing_can_be_started() {
        let rig = build(holding(&[(230, 450)]), "no-zone", None, Err("no zone".into()));
        rig.harness.get_by_label_contains("Zeitzone dieses Computers ist nicht eingestellt");
        rig.harness.get_by_label("Logger angesteckt");
        assert!(BUTTONS.iter().all(|b| disabled(&rig, b)), "times would be written in UTC");
    }

    #[test]
    fn plugging_in_does_not_read_the_logger() {
        let mut rig = rig(holding(&[(230, 450)]), "plugged");
        rig.harness.run_steps(10);
        rig.harness.get_by_label("Logger angesteckt");
        assert!(rig.fake.get().received.is_empty());
    }

    #[test]
    fn the_window_draws_nothing_while_nothing_happens() {
        let mut rig = rig(holding(&[(230, 450), (-5, 1000)]), "idle");
        let next = |rig: &Rig| rig.harness.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert_eq!(next(&rig), Duration::MAX);
        // also with a chart on the page and a notice about the logger
        rig.click("Messwerte holen");
        rig.finish();
        assert_eq!(next(&rig), Duration::MAX);
    }

    #[test]
    fn fetching_saves_the_readings_and_shows_them() {
        let mut rig = rig(holding(&[(230, 450), (-5, 1000)]), "fetch");
        rig.click("Messwerte holen");
        rig.finish();
        assert_eq!(rig.files(), ["Old 2024-03-05 09.15.csv"]);
        let csv = std::fs::read_to_string(rig.folder().join("Old 2024-03-05 09.15.csv")).unwrap();
        assert_eq!(
            csv,
            "time,temperature_C,humidity_percent\n\
             2024-03-05T09:15:30+00:00,23.0,45.0\n\
             2024-03-05T09:16:30+00:00,-0.5,100.0\n"
        );
        assert_eq!(rig.fake.get().received, [[0x00, 0x10, 0x01], [0x00, 0x00, 0x40]]);
        let notice = rig.notice();
        assert!(notice.contains("2 von 16.000 Messwerten geholt") && notice.contains("abziehen"), "{notice}");
        assert!(notice.contains("Die Messung ist damit beendet."), "{notice}");
        // shown at once: selected in the list and as the page title
        assert_eq!(rig.harness.get_all_by_label("Old").count(), 2);
        rig.harness.get_by_label_contains("Di 5.3.2024, 9:15 bis Di 5.3.2024, 9:16");

        // fetched again: no second file
        rig.click("Messwerte holen");
        rig.finish();
        assert_eq!(rig.files(), ["Old 2024-03-05 09.15.csv"]);

        // unplugged: the reminder is done
        rig.plugged.set(false);
        rig.harness.run_steps(5);
        assert_eq!(rig.notice(), "");
        rig.harness.get_by_label("Kein Logger angesteckt");
    }

    #[test]
    fn the_window_follows_a_task_that_takes_a_while() {
        let mut rig = rig(holding(&[(230, 450); 2000]), "slow");
        // the task thread waits for the unit as long as the test holds it
        let unit = rig.fake.0.clone();
        let held = unit.lock().unwrap();
        rig.click("Messwerte holen");
        rig.harness.run_steps(20);
        assert!(rig.harness.state().job.is_some(), "still running");
        rig.harness.get_by_label("Logger wird gelesen");
        rig.harness.get_by_label("Verbindung zum Logger …");
        assert!(rig.harness.query_by_label("Messwerte holen").is_none(), "no second start");
        drop(held);
        rig.finish();
        assert!(rig.notice().contains("2.000 von 16.000"), "{}", rig.notice());
    }

    #[test]
    fn an_empty_logger_saves_nothing() {
        let mut rig = rig(holding(&[]), "empty");
        rig.click("Messwerte holen");
        rig.finish();
        assert!(rig.notice().contains("keine Messwerte"), "{}", rig.notice());
        assert!(rig.files().is_empty());
    }

    #[test]
    fn a_full_logger_is_not_called_ended() {
        let samples = [(230, 450), (231, 451)];
        let mut rig = rig(unit(Setup { samples: 2, ..old() }, date(2024, 3, 5).at(9, 15, 30, 0), &samples), "full");
        rig.click("Messwerte holen");
        rig.finish();
        let notice = rig.notice();
        assert!(notice.contains("2 von 2 Messwerten") && !notice.contains("beendet"), "{notice}");
    }

    #[test]
    fn a_single_reading_names_both_causes() {
        // started immediately a year ago, and still only the first reading
        let setup = Setup { start_by_button: false, ..old() };
        let mut rig = rig(unit(setup, date(2025, 1, 1).at(12, 0, 0, 0), &[(230, 450)]), "battery");
        rig.click("Messwerte holen");
        rig.finish();
        let notice = rig.notice();
        assert_eq!(rig.harness.state().logger_notice.as_ref().map(|n| n.tone), Some(Tone::Warning));
        assert!(notice.contains("schon früher ausgelesen") && notice.contains("Batterie ist leer"), "{notice}");
        assert!(notice.contains("beendet"), "{notice}");
    }

    #[test]
    fn a_single_reading_under_30_s_blames_the_interval() {
        // as older versions of this program started it, and read at once
        let setup = Setup { interval_secs: 10, ..old() };
        let mut rig = rig(unit(setup, date(2025, 6, 1).at(8, 0, 0, 0), &[(230, 450)]), "short");
        rig.click("Messwerte holen");
        rig.finish();
        let notice = rig.notice();
        assert!(notice.contains("unter 30 Sekunden (hier alle 10 Sekunden)"), "{notice}");
        assert!(!notice.contains("Batterie ist leer"), "{notice}");
    }

    #[test]
    fn errors_say_what_to_do() {
        for (kind, says) in [
            (io::ErrorKind::NotFound, "Kein Logger gefunden"),
            (io::ErrorKind::ResourceBusy, "anderes Programm"),
            (io::ErrorKind::PermissionDenied, "Kein Zugriff"),
            (io::ErrorKind::Unsupported, "Treiber"),
        ] {
            let mut rig = rig_with(holding(&[]), "errors", Some(kind));
            rig.click("Messwerte holen");
            rig.finish();
            assert!(rig.notice().contains(says), "{kind:?}: {}", rig.notice());
        }
        let mut fake = holding(&[(230, 450); 3000]);
        fake.fault = Some(Fault::SilentAfter(5000));
        let mut rig = rig(fake, "cut-off");
        rig.click("Messwerte holen");
        rig.finish();
        assert!(rig.notice().contains("antwortet nicht richtig"), "{}", rig.notice());
        assert!(rig.files().is_empty());
        // unplugged half-way, which the window notices only later: the error stays
        rig.plugged.set(false);
        rig.harness.run_steps(5);
        assert!(rig.notice().contains("antwortet nicht richtig"), "{}", rig.notice());
        // plugged in again: a fresh start
        rig.plugged.set(true);
        rig.harness.run_steps(5);
        assert_eq!(rig.notice(), "");
    }

    #[test]
    fn the_window_stays_open_while_the_logger_is_busy() {
        let mut rig = rig(holding(&[(230, 450); 2000]), "close");
        let close = |rig: &mut Rig| {
            let root = rig.harness.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default();
            root.events.push(egui::ViewportEvent::Close);
            rig.harness.step();
            rig.harness.output().viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::CancelClose)
        };
        let unit = rig.fake.0.clone();
        let held = unit.lock().unwrap();
        rig.click("Messwerte holen");
        assert!(close(&mut rig), "closing would cut the logger off");
        assert!(rig.notice().contains("Bitte warten"), "{}", rig.notice());
        drop(held);
        rig.finish();
        assert!(!close(&mut rig), "closes once the logger is done");
    }

    #[test]
    fn a_new_measurement_saves_the_old_readings_first() {
        let mut rig = rig(holding(&[(230, 450), (231, 451), (232, 452)]), "start");
        rig.click("Neue Messung starten …");
        rig.type_name("Küche");
        rig.harness.get_by_label_contains("Gespeichert wird „Kueche“");
        rig.harness.get_by_role_and_label(Role::ComboBox, "Messtakt").click();
        rig.harness.run_ok();
        rig.click("alle 10 Minuten");
        rig.harness.get_by_label_contains("111 Tage");
        rig.click("Messung starten");
        rig.finish();

        assert_eq!(rig.files(), ["Old 2024-03-05 09.15.csv"]);
        let fake = rig.fake.get();
        let new = fake.config();
        assert_eq!(fake.received[..2], [[0x00, 0x10, 0x01], [0x00, 0x00, 0x40]], "read and saved first");
        assert_eq!(fake.received[2..], [&[0x01, 0x40, 0x00][..], new.as_bytes()], "then written, not read back");
        assert_eq!((new.name(), new.interval_secs(), new.samples_configured()), ("Kueche".into(), 600, MAX_SAMPLES));
        assert!(!new.start_by_button() && !new.fahrenheit());
        drop(fake);
        let notice = rig.notice();
        assert!(
            notice.contains("„Kueche“ läuft") && notice.contains("abziehen") && notice.contains("gesichert"),
            "{notice}"
        );
    }

    #[test]
    fn a_started_measurement_is_not_read_until_unplugged() {
        let mut rig = rig(holding(&[]), "started");
        rig.click("Neue Messung starten …");
        rig.type_name("Neu");
        rig.click("Messung starten");
        rig.finish();
        // a click now would read the logger and so end the new measurement
        assert!(BUTTONS.iter().all(|b| disabled(&rig, b)));
        rig.harness.get_by_label_contains("Bis zum Abziehen gesperrt");
        let sent = rig.fake.get().received.len();
        rig.plugged.set(false);
        rig.harness.run_steps(5);
        rig.plugged.set(true);
        rig.harness.run_steps(5);
        assert!(BUTTONS.iter().all(|b| !disabled(&rig, b)), "free again once plugged in again");
        assert_eq!(rig.fake.get().received.len(), sent, "and still not read");
    }

    #[test]
    fn no_new_measurement_when_the_readings_cannot_be_saved() {
        let mut rig = rig(holding(&[(230, 450)]), "unsaved");
        std::fs::write(rig.folder(), "a file where the folder should be").unwrap();
        rig.click("Neue Messung starten …");
        rig.type_name("Neu");
        rig.click("Messung starten");
        rig.finish();
        assert!(rig.notice().contains("nicht gestartet"), "{}", rig.notice());
        assert!(!rig.fake.get().received.iter().any(|m| m[..] == [0x01, 0x40, 0x00]), "nothing written");
    }

    #[test]
    fn the_dialog_refuses_names_the_logger_cannot_store() {
        let mut rig = rig(holding(&[]), "names");
        rig.click("Neue Messung starten …");
        rig.type_name("Wohnzimmer Süd-Ost");
        rig.harness.get_by_label_contains("zu lang");
        assert!(rig.harness.get_by_label("Messung starten").accesskit_node().is_disabled());
        rig.click("Abbrechen");
        assert!(rig.harness.state().form.is_none());
        assert!(rig.fake.get().received.is_empty());
    }

    #[test]
    fn a_long_notice_covers_nothing_in_a_small_window() {
        let mut rig = rig(holding(&[]), "long-notice");
        rig.harness.set_size(Vec2::new(960.0, 640.0));
        rig.harness.state_mut().logger_notice = Some(Notice { tone: Tone::Error, text: "a long story ".repeat(60) });
        rig.harness.run_ok();
        let heading = rig.harness.get_by_label("Gespeicherte Messungen").rect();
        let below = rig.harness.get_by_label("Noch keine").rect();
        let appearance = rig.harness.get_by_label("Darstellung").rect();
        assert!(heading.top() > rig.harness.get_by_label(BUTTONS[1]).rect().bottom());
        assert!(below.bottom() <= appearance.top(), "{below} runs into {appearance}");
        // tiling desktops ignore the smallest size
        rig.harness.set_size(Vec2::new(500.0, 200.0));
        rig.harness.run_ok();
    }

    #[test]
    fn saved_measurements_are_listed_newest_first() {
        let rig = rig(holding(&[]), "list");
        std::fs::create_dir_all(rig.folder()).unwrap();
        let row = |t: &str| format!("time,temperature_C,humidity_percent\n{t},20.0,50.0\n");
        std::fs::write(rig.folder().join("Keller.csv"), row("2025-01-01T00:00:00+00:00")).unwrap();
        std::fs::write(rig.folder().join("Bad.csv"), row("2026-01-01T00:00:00+00:00")).unwrap();
        let mut rig = Rig { harness: rig.harness, ..rig };
        rig.harness.state_mut().refresh(None);
        rig.harness.run_ok();
        assert_eq!(rig.harness.get_all_by_label("Bad").count(), 2, "newest shown");
        rig.click("Keller");
        assert_eq!(rig.harness.get_all_by_label("Keller").count(), 2);
    }

    /// A saved measurement of `days` days with a reading every `interval` s from
    /// 9.3.2026, 0:00 UTC: 20 °C and 50 %, the window open from 7:00 to 7:30
    /// and cooking at 18:00, after which the air dries slowly.
    fn daily(rig: &mut Rig, days: i64, interval: i64) {
        let start = date(2026, 3, 9).at(0, 0, 0, 0).to_zoned_datetime(TimeZone::UTC).unwrap().timestamp();
        let mut csv = String::from("time,temperature_C,humidity_percent\n");
        for i in 0..days * 86_400 / interval {
            let t = start + jiff::SignedDuration::from_secs(i * interval);
            let (temp, humidity) = match i * interval % 86_400 / 60 {
                420..450 => (18.0, 38.0),
                m @ 1080.. => (20.0, (72 - 2 * (m - 1080) / 30).max(50) as f64),
                _ => (20.0, 50.0),
            };
            csv += &format!("{},{temp:.1},{humidity:.1}\n", t.to_zoned_datetime(TimeZone::UTC).strftime("%FT%T%:z"));
        }
        std::fs::create_dir_all(rig.folder()).unwrap();
        std::fs::write(rig.folder().join("Wohnzimmer.csv"), csv).unwrap();
        rig.harness.state_mut().refresh(None);
        rig.harness.run_ok();
    }

    /// Whether the node labelled `key` beside the humidity title runs into its figures.
    fn overlaps_figures(rig: &Rig, key: &str) -> bool {
        let key = rig.harness.get_by_label(key).rect();
        ["Tiefstwert", "Mittelwert", "Höchstwert", "über 70 %", "über 80 %"]
            .into_iter()
            .chain(["Lowest", "Average", "Highest", "above 70 %", "above 80 %"])
            .flat_map(|figure| rig.harness.query_all_by_label_contains(figure))
            .any(|figure| figure.rect().intersects(key))
    }

    #[test]
    fn a_measurement_shows_airing_moisture_and_damp_hours() {
        let mut rig = rig(holding(&[]), "air");
        daily(&mut rig, 10, 1800);
        rig.harness.get_by_label("gelüftet?");
        rig.harness.get_by_label("Feuchte kam dazu");
        // above 70 % only at 18:00, half an hour a day
        rig.harness.get_by_label("über 70 %\n5 Stunden");
        rig.harness.get_by_label("über 80 %\nnie");
        rig.harness.get_by_label_contains("Feuchte kam meist gegen 18 Uhr dazu");
        assert!(!overlaps_figures(&rig, "Feuchte kam dazu"));
        assert!(rig.harness.query_by_label_contains("nur bei einem Takt bis 30 Minuten").is_none());
        assert!(rig.fake.get().received.is_empty(), "the logger is not touched");
    }

    #[test]
    fn the_tooltip_tells_water_dew_point_and_jumps() {
        let mut rig = rig(holding(&[]), "tooltip");
        daily(&mut rig, 2, 1800);
        // across the humidity chart, a little below its figures
        let rect = rig.harness.get_by_label_contains("über 70 %").rect();
        let page = rig.harness.get_by_label("Luftfeuchte").rect();
        let mut seen = Vec::new();
        // the tooltip shows the reading nearest to the pointer, so twice: high and low
        for (x, y) in (page.left() as i32..rect.right() as i32).step_by(4).flat_map(|x| [(x, 40.0), (x, 120.0)]) {
            rig.harness.hover_at(egui::pos2(x as f32, rect.bottom() + y));
            rig.harness.run_ok();
            seen.extend(
                rig.harness
                    .query_all_by_label_contains("g/m³ Wasser")
                    .map(|n| n.accesskit_node().value().unwrap_or_default()),
            );
        }
        // 7:00: 18 °C and 38 %, half an hour after 20 °C and 50 %
        let aired = "Mo 9.3.2026, 7:00\n18,0 °C   38,0 %\n5,8 g/m³ Wasser · Taupunkt 3,5 °C\n\
                     Gelüftet? 2,8 g/m³ weniger Wasser in 30 Minuten";
        assert!(seen.iter().any(|s| s == aired), "{seen:?}");
        assert!(seen.iter().any(|s| s.contains("\nFeuchte kam dazu: 3,8 g/m³ mehr in 30 Minuten")), "{seen:?}");
        assert!(seen.iter().any(|s| s.ends_with("8,6 g/m³ Wasser · Taupunkt 9,3 °C")), "{seen:?}");
    }

    #[test]
    fn hourly_readings_mark_no_airing_and_say_why() {
        let mut rig = rig(holding(&[]), "hourly");
        daily(&mut rig, 10, 3600);
        let note = "Lüften markiert das Programm nur bei einem Takt bis 30 Minuten.";
        assert!(!overlaps_figures(&rig, note));
        assert!(rig.harness.query_by_label("gelüftet?").is_none());
        assert!(rig.harness.query_by_label_contains("Feuchte kam meist").is_none());
        // the hours are counted all the same
        rig.harness.get_by_label("über 70 %\n10 Stunden");
    }

    #[test]
    fn the_window_speaks_english_on_other_systems() {
        lang::set_english(true);
        let mut rig = rig(holding(&[(230, 450), (-5, 1000)]), "english");
        rig.harness.get_by_label("Data Logger");
        rig.harness.get_by_label("Logger plugged in");
        rig.click("Fetch readings");
        rig.finish();
        let notice = rig.notice();
        assert!(notice.contains("2 of 16,000 readings fetched and saved.\nThis ends the measurement."), "{notice}");
        rig.harness.get_by_label("Tue 5 Mar 2024, 9:15 to Tue 5 Mar 2024, 9:16 · every minute · 2 readings");
        rig.click("New measurement …");
        rig.harness.get_by_role_and_label(Role::ComboBox, "Interval").click();
        rig.harness.run_ok();
        rig.click("every 10 minutes");
        rig.harness.get_by_label_contains("The memory holds 16,000 readings: 111 days from the press of the button.");
        rig.click("Cancel");
        // ten days at half an hour: marks, damp hours and advice
        daily(&mut rig, 10, 1800);
        rig.click("Wohnzimmer");
        rig.harness.get_by_label("aired?");
        rig.harness.get_by_label("moisture came in");
        rig.harness.get_by_label("above 70 %\n5 hours");
        rig.harness.get_by_label("above 80 %\nnever");
        rig.harness.get_by_label_contains("Moisture came in mostly around 18:00");
        assert!(!overlaps_figures(&rig, "moisture came in"));
        assert!(rig.fake.get().received.len() == 2, "read once, nothing written");
    }

    /// The contrast ratio of two colours as WCAG defines it.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |c: Color32| {
            let linear = |v: u8| {
                let v = v as f32 / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
        };
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_is_readable_in_both_themes() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        for (theme, p) in [("light", &LIGHT), ("dark", &DARK)] {
            let surfaces =
                [p.frame, p.sheet, p.raised, p.pressed, p.selection, p.positive_bg, p.warning_bg, p.negative_bg];
            for (i, bg) in surfaces.into_iter().enumerate() {
                for fg in [p.text, p.muted] {
                    assert!(contrast(fg, bg) >= 4.5, "{theme}: text {fg:?} on surface {i}: {:.2}", contrast(fg, bg));
                }
            }
            assert!(contrast(p.on_primary, p.primary) >= 4.5, "{theme}: main button");
            // chart titles are set in their colours, mistakes in the dialog in red
            for fg in [p.temperature, p.humidity, p.negative] {
                assert!(contrast(fg, p.sheet) >= 4.5, "{theme}: {fg:?}: {:.2}", contrast(fg, p.sheet));
            }
            // graphics need 3 : 1: the lamp in the sidebar, the edges of messages
            for fg in [p.positive, p.warning, p.negative] {
                assert!(contrast(fg, p.frame) >= 3.0, "{theme}: {fg:?}: {:.2}", contrast(fg, p.frame));
            }
            // and the marks of airing and moisture on the chart
            for fg in [p.positive, p.moist] {
                assert!(contrast(fg, p.sheet) >= 3.0, "{theme}: {fg:?}: {:.2}", contrast(fg, p.sheet));
            }
        }
    }

    #[test]
    fn the_choice_of_light_or_dark_is_kept() {
        let mut rig = rig(holding(&[]), "theme");
        let file = rig.dir.0.join("theme");
        assert_eq!(load_theme(&file), ThemePreference::System, "nothing chosen yet");
        rig.click("Dunkel");
        assert_eq!(rig.harness.ctx.theme(), Theme::Dark);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "dark");
        assert_eq!(load_theme(&file), ThemePreference::Dark);
        rig.click("Hell");
        assert_eq!(rig.harness.ctx.theme(), Theme::Light);
        assert_eq!(load_theme(&file), ThemePreference::Light);
        rig.click("Automatisch");
        assert_eq!(rig.harness.ctx.options(|o| o.theme_preference), ThemePreference::System);
        assert_eq!(load_theme(&file), ThemePreference::System);
        std::fs::write(&file, "purple\n").unwrap();
        assert_eq!(load_theme(&file), ThemePreference::System);
        assert!(rig.fake.get().received.is_empty(), "the logger is not touched");
    }

    #[test]
    fn the_desktop_style_reaches_egui() {
        let mut rig = rig(holding(&[]), "desktop");
        let ctx = rig.harness.ctx.clone();
        let hooked = |rig: &mut Rig, winit| {
            let mut raw = egui::RawInput { system_theme: winit, ..Default::default() };
            eframe::App::raw_input_hook(rig.harness.state_mut(), &ctx, &mut raw);
            raw.system_theme
        };
        // on Windows nothing is reported this way, and winit's value stays
        assert_eq!(hooked(&mut rig, Some(Theme::Light)), Some(Theme::Light));
        ctx.data_mut(|d| d.insert_temp(Id::unique(DESKTOP_STYLE), Some(Theme::Dark)));
        assert_eq!(hooked(&mut rig, None), Some(Theme::Dark));
        // no preference, or no portal: light
        ctx.data_mut(|d| d.insert_temp(Id::unique(DESKTOP_STYLE), None::<Theme>));
        assert_eq!(hooked(&mut rig, None), None);
        let fresh = egui::Context::default();
        style(&fresh);
        assert_eq!(fresh.theme(), Theme::Light);
    }

    #[test]
    fn names_are_spelled_for_the_logger() {
        assert_eq!(logger_name(" Küche "), Ok("Kueche".into()));
        assert_eq!(logger_name("Maß 2/3"), Ok("Mass 2/3".into()));
        assert!(logger_name("").is_err());
        assert!(logger_name("Café").unwrap_err().contains("Akzente"));
        assert!(logger_name("Äußeres Gewächs").unwrap_err().contains("zu lang"));
    }
}
