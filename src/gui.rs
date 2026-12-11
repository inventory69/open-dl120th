//! The window: is a logger plugged in, fetch its readings, start a new
//! measurement, and the saved measurements as charts. In German, for people
//! who do not use the command line.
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
    self, Align, Button, Color32, ComboBox, FontFamily, FontId, Id, Layout, Margin, RichText, ScrollArea, Sense,
    TextEdit, Ui, Vec2, WidgetInfo,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::chart::{CARD_STROKE, Chart, count, day, day_time, days, duration, every, local};
use crate::logger::{self, Config, INTERVALS, Logger, MAX_SAMPLES, Setup};
use crate::{platform, store};

// KDE's Breeze Light colours
const WINDOW: Color32 = Color32::from_rgb(0xef, 0xf0, 0xf1);
const BUTTON: Color32 = Color32::from_rgb(0xfc, 0xfc, 0xfc);
const TEXT: Color32 = Color32::from_rgb(0x23, 0x26, 0x29);
const WEAK: Color32 = Color32::from_rgb(0x70, 0x7d, 0x8a);
const ACCENT: Color32 = Color32::from_rgb(0x3d, 0xae, 0xe9);
const LINK: Color32 = Color32::from_rgb(0x29, 0x80, 0xb9);
const SELECTED: Color32 = Color32::from_rgb(0xd6, 0xec, 0xf8);
const SEPARATOR: Color32 = Color32::from_rgb(0xb5, 0xb9, 0xbd);
const NEGATIVE: Color32 = Color32::from_rgb(0xda, 0x44, 0x53);
const NEUTRAL: Color32 = Color32::from_rgb(0xf6, 0x74, 0x00);
const POSITIVE: Color32 = Color32::from_rgb(0x27, 0xae, 0x60);

const BODY: f32 = 18.0;
const SMALL: f32 = 15.0;
const SIDEBAR: f32 = 360.0;
/// How often the device list is checked for a logger.
const POLL: Duration = Duration::from_millis(500);

/// Open the window. `tz` is the local time zone, or why there is none.
pub fn run(tz: Result<TimeZone, String>) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Datenlogger")
            // matches packaging/dl120th.desktop, so the desktop shows its icon
            .with_app_id("dl120th")
            // for Windows and X11, which take the icon from the window
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../packaging/dl120th.png")).unwrap_or_default(),
            )
            .with_maximized(true)
            .with_min_inner_size([960.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "dl120th",
        options,
        Box::new(move |cc| {
            style(&cc.egui_ctx);
            let device = Device { plugged_in: watch(cc.egui_ctx.clone()), open: Arc::new(Logger::open) };
            Ok(Box::new(App::new(device, tz, store::data_dir())))
        }),
    )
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

/// Light theme, large type in the desktop's font, Breeze colours.
fn style(ctx: &egui::Context) {
    // egui's own font is thin and small
    let font = platform::font_file()
        .filter(|path| path.extension().is_some_and(|ext| ["ttf", "otf"].iter().any(|e| ext.eq_ignore_ascii_case(e))));
    if let Some(bytes) = font.and_then(|path| std::fs::read(path).ok()) {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert("system".into(), Arc::new(egui::FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "system".into());
        ctx.set_fonts(fonts);
    }
    ctx.set_theme(egui::Theme::Light);
    ctx.style_mut_of(egui::Theme::Light, |s| {
        use egui::TextStyle::*;
        s.text_styles = [
            (Heading, FontId::proportional(28.0)),
            (Body, FontId::proportional(BODY)),
            (Button, FontId::proportional(BODY)),
            (Small, FontId::proportional(SMALL)),
            (Monospace, FontId::monospace(16.0)),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(10.0, 10.0);
        s.spacing.button_padding = Vec2::new(16.0, 8.0);
        s.spacing.interact_size.y = 36.0;
        s.spacing.combo_width = 260.0;
        s.spacing.icon_width = 20.0;
        s.spacing.icon_width_inner = 10.0;
        let v = &mut s.visuals;
        v.panel_fill = WINDOW;
        v.window_fill = Color32::WHITE;
        v.window_stroke = (1.0, CARD_STROKE).into();
        v.window_corner_radius = 8.into();
        v.extreme_bg_color = Color32::WHITE;
        v.faint_bg_color = Color32::from_rgb(0xf7, 0xf7, 0xf7);
        v.weak_text_color = Some(WEAK);
        v.hyperlink_color = LINK;
        // light blue with blue text: selected menu entries, marked text, and
        // the outline of the field being typed in
        v.selection.bg_fill = SELECTED;
        v.selection.stroke = (1.5, LINK).into();
        let w = &mut v.widgets;
        w.noninteractive.fg_stroke.color = TEXT;
        w.noninteractive.bg_stroke.color = CARD_STROKE;
        for (state, border) in [(&mut w.inactive, SEPARATOR), (&mut w.hovered, ACCENT), (&mut w.active, ACCENT)] {
            state.bg_fill = BUTTON;
            state.weak_bg_fill = BUTTON;
            state.bg_stroke = (1.0, border).into();
            state.fg_stroke.color = TEXT;
            state.corner_radius = 5.into();
            state.expansion = 0.0;
        }
        w.active.weak_bg_fill = SELECTED;
        w.open = w.hovered;
    });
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
        io::ErrorKind::NotFound => "Kein Logger gefunden. Bitte den Logger anstecken und nochmal versuchen.".into(),
        io::ErrorKind::ResourceBusy => {
            "Ein anderes Programm benutzt den Logger. Bitte das andere Programm schließen und nochmal versuchen.".into()
        }
        // only on Linux
        io::ErrorKind::PermissionDenied => "Kein Zugriff auf den Logger. Bitte den Logger abziehen, wieder anstecken \
             und nochmal versuchen. Hilft das nicht, fehlt die Geräteregel des Programms (udev)."
            .into(),
        // only on Windows, where the setup installs the driver
        io::ErrorKind::Unsupported => "Windows hat noch keinen passenden Treiber für den Logger. Bitte das Setup des \
             Programms nochmal ausführen, dann den Logger abziehen und wieder anstecken."
            .into(),
        _ => format!(
            "Der Logger antwortet nicht richtig. Bitte den Logger abziehen, wieder anstecken und nochmal versuchen.\n\
             (Fehler: {e})"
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
            _ => return Err("Bitte nur Buchstaben ohne Akzente, Ziffern, Leerzeichen und einfache Satzzeichen."),
        }
    }
    match name.len() {
        0 => Err("Bitte einen Namen eingeben, zum Beispiel den Raum."),
        1..=16 => Ok(name),
        _ => Err("Der Name ist zu lang: Der Logger speichert höchstens 16 Zeichen, Umlaute zählen doppelt."),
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
        setup.validate().map_err(|_| "Diese Einstellungen nimmt der Logger nicht an.")?;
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
}

impl<P: Read + Write + 'static> App<P> {
    pub fn new(device: Device<P>, tz: Result<TimeZone, String>, dir: PathBuf) -> Self {
        let (tz, fatal) = match tz {
            Ok(tz) => (tz, None),
            Err(e) => (
                TimeZone::UTC,
                Some(format!(
                    "Die Zeitzone dieses Computers ist nicht eingestellt ({e}). Ohne sie stimmen die Uhrzeiten \
                     der Messwerte nicht. Bitte die Zeitzone in den Systemeinstellungen festlegen und das \
                     Programm neu starten."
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
        };
        app.refresh(None);
        app
    }

    /// Read the saved measurements again and show `path`, or keep the one shown.
    fn refresh(&mut self, path: Option<&Path>) {
        self.measurements = store::list(&self.dir);
        let keep = path.map(Path::to_path_buf).or_else(|| self.chart.as_ref().map(|c| c.measurement.path.clone()));
        let pick = keep.and_then(|p| self.measurements.iter().find(|m| m.path == p)).or(self.measurements.first());
        self.chart = pick.cloned().map(Chart::new);
        self.reset_view = true;
    }

    fn select(&mut self, i: usize) {
        self.chart = Some(Chart::new(self.measurements[i].clone()));
        self.page_notice = None;
    }

    /// The whole window, once per frame.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        egui::Panel::left("logger")
            .exact_size(SIDEBAR)
            .resizable(false)
            .frame(egui::Frame::new().fill(Color32::WHITE).inner_margin(Margin::same(16)))
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(WINDOW).inner_margin(Margin::same(24)))
            .show(ui, |ui| self.page(ui));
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
                Ok(path) => Notice::new(Tone::Positive, format!("Bild gespeichert: {}", path.display())),
                Err(e) => Notice::new(Tone::Error, format!("Das Bild konnte nicht gespeichert werden ({e}).")),
            };
        }
        // closing the window during a task would cut the logger off
        if ctx.input(|i| i.viewport().close_requested()) && self.job.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.logger_notice = Notice::new(Tone::Warning, "Bitte warten, bis der Logger fertig ist.");
        }
    }

    fn start_job(&mut self, ctx: &egui::Context, task: Task, setup: Option<Setup>) {
        let (tx, rx) = mpsc::channel();
        let (open, tz, dir, ctx) = (self.device.open.clone(), self.tz.clone(), self.dir.clone(), ctx.clone());
        std::thread::spawn(move || {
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
        let saved = if job.saved.is_some() { "\nDie bisherigen Messwerte sind gesichert." } else { "" };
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
                    format!(
                        "Die Messung „{name}“ ({how}) wartet auf den Knopf.\nBitte den Logger jetzt abziehen, an \
                         den Messort bringen und dort den Knopf drücken, bis beide Lämpchen gleichzeitig blinken."
                    )
                } else {
                    format!(
                        "Die Messung „{name}“ läuft ({how}).\nBitte den Logger jetzt abziehen und an den Messort \
                         bringen."
                    )
                };
                self.last_config = Some(config);
                self.started = true;
                Notice::new(Tone::Positive, text + saved)
            }
            (task, Err(Failure::Save(e))) => Notice::new(
                Tone::Error,
                format!(
                    "Die Messwerte konnten nicht gespeichert werden ({e}).{}",
                    if task == Task::Start { "\nDie neue Messung wurde deshalb nicht gestartet." } else { "" }
                ),
            ),
            (Task::Fetch, Err(Failure::Logger(e))) => Notice::new(Tone::Error, explain(&e)),
            (Task::Start, Err(Failure::Logger(e))) => Notice::new(
                Tone::Error,
                format!("Die neue Messung konnte nicht gestartet werden. {}{saved}", explain(&e)),
            ),
        };
    }

    /// How full the logger was, that reading it ended the measurement, and
    /// that it should be unplugged now. Name, interval and start are shown
    /// with the readings.
    fn fetched(&self, c: &Config) -> Option<Notice> {
        let unplug = "Bitte den Logger jetzt abziehen, damit sich seine Batterie nicht entlädt.";
        let n = c.samples_recorded().min(MAX_SAMPLES);
        if n == 0 {
            return Notice::new(Tone::Info, format!("Auf dem Logger sind keine Messwerte.\n{unplug}"));
        }
        let got = format!(
            "{} von {} Messwerten geholt und gespeichert.",
            count(n.into()),
            count(c.samples_configured().into())
        );
        let ended = "Die Messung ist damit beendet. Für weitere Messwerte bitte eine neue Messung starten.";
        let only_first = n == 1 && c.samples_configured() > 1;
        // a measurement takes its first reading when it starts; under 30 s a
        // unit took no further one (older versions of this program offered 2 to 10 s)
        if only_first && c.interval_secs() < 30 {
            let why = format!(
                "Mit einem Messtakt unter 30 Sekunden (hier {}) misst der Logger nur den ersten Wert. Bitte \
                 eine neue Messung mit mindestens 30 Sekunden starten.",
                every(c.interval_secs())
            );
            return Notice::new(Tone::Warning, format!("{got}\n{why}\n{unplug}"));
        }
        // otherwise it was read before (which ends a measurement) or, with a
        // flat battery, it records nothing once unplugged (vendor manual: no LED)
        let running = c.start(&self.tz).map(|t| (Timestamp::now() - t).as_secs());
        if only_first && running.is_some_and(|secs| secs > (3 * c.interval_secs() as i64).max(120)) {
            let why = "Seit dem Start kam kein Messwert dazu: Entweder wurde die Messung schon früher ausgelesen, \
                       oder die Batterie ist leer.";
            return Notice::new(Tone::Warning, format!("{got}\n{why}\n{ended}\n{unplug}"));
        }
        if n < c.samples_configured() {
            return Notice::new(Tone::Info, format!("{got}\n{ended}\n{unplug}"));
        }
        Notice::new(Tone::Info, format!("{got}\n{unplug}"))
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        heading(ui, "Logger");
        ui.horizontal(|ui| {
            let (color, text) = match (self.job.is_some(), self.plugged) {
                (true, _) => (ACCENT, "Logger wird gelesen"),
                (false, true) => (POSITIVE, "Logger angesteckt"),
                (false, false) => (SEPARATOR, "Kein Logger angesteckt"),
            };
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 6.0, color);
            ui.label(text);
        });
        let full = Vec2::new(ui.available_width(), 40.0);
        if let Some(job) = &self.job {
            let (text, fraction) = match (job.task, job.progress) {
                (Task::Fetch, Some((n, total))) => (
                    format!("Messwerte werden geholt: {} von {}", count(n as u64), count(total as u64)),
                    n as f32 / total as f32,
                ),
                (Task::Start, Some((n, total))) if n < total => (
                    format!("Messwerte werden gesichert: {} von {}", count(n as u64), count(total as u64)),
                    n as f32 / total as f32,
                ),
                (Task::Start, Some(_)) => ("Neue Messung wird eingerichtet …".into(), 1.0),
                (_, None) => ("Verbindung zum Logger …".into(), 0.0),
            };
            ui.scope(|ui| {
                // the track, which is white by default like the sidebar
                ui.visuals_mut().extreme_bg_color = WINDOW;
                ui.add(egui::ProgressBar::new(fraction).desired_height(10.0).fill(ACCENT));
            });
            ui.label(text);
        } else {
            // without a time zone the times written and saved would be wrong
            let ready = self.plugged && !self.started && self.fatal.is_none();
            let fetch = Button::new(RichText::new("Messwerte holen").color(Color32::WHITE)).fill(ACCENT).min_size(full);
            if ui.add_enabled(ready, fetch).clicked() {
                self.start_job(ui.ctx(), Task::Fetch, None);
            }
            if ui.add_enabled(ready, Button::new("Neue Messung starten …").min_size(full)).clicked() {
                self.form = Some(Form::new(self.last_config.as_ref()));
            }
            ui.label(
                RichText::new(match (self.plugged, self.started) {
                    (true, true) => "Bis zum Abziehen gesperrt, damit die neue Messung nicht aus Versehen endet.",
                    (true, false) => "Das Auslesen beendet die laufende Messung.",
                    (false, _) => "Zum Auslesen oder Starten den Logger in einen USB-Anschluss stecken.",
                })
                .size(SMALL)
                .color(WEAK),
            );
        }
        if let Some(n) = &self.logger_notice {
            notice(ui, n);
        }
        ui.add_space(12.0);

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            if ui.button("Ordner öffnen").on_hover_text(self.dir.display().to_string()).clicked() {
                let opened = std::fs::create_dir_all(&self.dir).and_then(|()| platform::open_folder(&self.dir));
                if let Err(e) = opened {
                    self.page_notice = Notice::new(
                        Tone::Error,
                        format!("Der Ordner {} ließ sich nicht öffnen ({e}).", self.dir.display()),
                    );
                }
            }
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.separator();
                heading(ui, "Gespeicherte Messungen");
                if self.measurements.is_empty() {
                    ui.label(RichText::new("Noch keine").color(WEAK));
                }
                let shown = self.chart.as_ref().map(|c| c.measurement.path.clone());
                let mut picked = None;
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, m) in self.measurements.iter().enumerate() {
                        let first = local(m.readings[0].time, &self.tz);
                        let last = local(m.readings[m.readings.len() - 1].time, &self.tz);
                        let n = m.readings.len() as u64;
                        let range = days(&first, &last);
                        let sub = format!("{range} · {} {}", count(n), if n == 1 { "Wert" } else { "Werte" });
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
                ui.label(RichText::new("Noch keine Messungen gespeichert").size(26.0));
                ui.label(RichText::new("Logger anstecken und auf „Messwerte holen“ klicken.").color(WEAK));
            });
            return;
        };
        let m = &chart.measurement;
        let (first, last) = (m.readings[0].time, m.readings[m.readings.len() - 1].time);
        let interval = chart.interval().map(|secs| format!(" · {}", every(secs as u32))).unwrap_or_default();
        let n = m.readings.len() as u64;
        let (title, path) = (m.title(), m.path.clone());
        let mut action = None;
        let rect = ui
            .scope(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).size(28.0));
                    if self.picture == Picture::None {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            for (label, hint) in [
                                ("In LibreOffice öffnen", "Die Messwerte als Tabelle öffnen"),
                                ("Als Bild speichern", "Die Diagramme als PNG-Bild neben die Messwerte legen"),
                                ("Ganze Messung zeigen", "Auch per Doppelklick ins Diagramm"),
                            ] {
                                if ui.button(label).on_hover_text(hint).clicked() {
                                    action = Some(label);
                                }
                            }
                        });
                    }
                });
                ui.label(
                    RichText::new(format!(
                        "{} bis {}{interval} · {} {}",
                        day_time(&local(first, &self.tz)),
                        day_time(&local(last, &self.tz)),
                        count(n),
                        if n == 1 { "Messwert" } else { "Messwerte" }
                    ))
                    .color(WEAK),
                );
                ui.add_space(4.0);
                chart.show(ui, &self.tz, std::mem::take(&mut self.reset_view));
            })
            .response
            .rect;
        self.picture_rect = rect.expand(12.0);
        match action {
            Some("Ganze Messung zeigen") => self.reset_view = true,
            Some("Als Bild speichern") => self.picture = Picture::Wanted,
            Some(_) => {
                if let Err(e) = platform::open_in_calc(&path, "--infilter=CSV:44,34,76,1,,1033") {
                    self.page_notice = Notice::new(
                        Tone::Error,
                        format!(
                            "LibreOffice ließ sich nicht starten ({e}). Die Messwerte liegen in {}.",
                            path.display()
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

    /// "Neue Messung starten": choices, then the logger is saved and written.
    fn dialog(&mut self, ctx: &egui::Context) {
        let Some(form) = &mut self.form else {
            return;
        };
        let mut start = None;
        let mut cancel = false;
        let modal = egui::Modal::new(Id::unique("new measurement"))
            .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(Margin::same(24)))
            .show(ctx, |ui| {
                ui.set_width(600.0);
                ui.label(RichText::new("Neue Messung starten").size(26.0));
                ui.add_space(8.0);
                let setup = form.setup();
                egui::Grid::new("choices").num_columns(2).spacing([20.0, 14.0]).show(ui, |ui| {
                    let label = form_label(ui, "Name");
                    ui.vertical(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut form.name)
                                .hint_text("Raum eingeben, z. B. Keller")
                                .desired_width(320.0),
                        )
                        .labelled_by(label.id);
                        match logger_name(&form.name) {
                            Ok(name) if name != form.name.trim() => {
                                small(ui, format!("Gespeichert wird „{name}“: Der Logger kennt keine Umlaute."), WEAK);
                            }
                            Err(e) if !form.name.trim().is_empty() => small(ui, e, NEGATIVE),
                            _ => {}
                        }
                    });
                    ui.end_row();

                    let label = form_label(ui, "Messtakt");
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
                            " ab dem Knopfdruck".into()
                        } else {
                            let end = Timestamp::now().checked_add(jiff::SignedDuration::from_secs(lasts)).ok();
                            end.map(|t| format!(", bis etwa {}", day(&local(t, &self.tz)))).unwrap_or_default()
                        };
                        small(
                            ui,
                            format!(
                                "Der Speicher reicht für {} Messwerte: {}{until}.",
                                count(MAX_SAMPLES.into()),
                                duration(lasts)
                            ),
                            WEAK,
                        );
                    });
                    ui.end_row();

                    form_label(ui, "Start");
                    ui.vertical(|ui| {
                        ui.radio_value(&mut form.button, false, "Sofort");
                        ui.radio_value(&mut form.button, true, "Wenn der Knopf am Logger gedrückt wird");
                    });
                    ui.end_row();

                    form_label(ui, "Alarm");
                    ui.vertical(|ui| {
                        ui.checkbox(&mut form.alarm, "Alarm-Lämpchen blinkt außerhalb dieser Grenzen");
                        ui.add_enabled_ui(form.alarm, |ui| {
                            let (t, h) = (&mut form.temp, &mut form.humidity);
                            limits(ui, "Temperatur", &mut t.0, &mut t.1, -40..=70, "°C");
                            limits(ui, "Luftfeuchte", &mut h.0, &mut h.1, 0..=100, "%");
                        });
                    });
                    ui.end_row();
                });
                ui.add_space(8.0);
                small(ui, "Vorher werden die Messwerte auf dem Logger gesichert, danach gelöscht.", WEAK);
                ui.add_space(8.0);
                // one row, right-aligned: on its own the layout would take all the height left
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let go = Button::new(RichText::new("Messung starten").color(Color32::WHITE)).fill(ACCENT);
                        if ui.add_enabled(setup.is_ok(), go).clicked() {
                            start = setup.ok();
                        }
                        if ui.button("Abbrechen").clicked() {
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

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(21.0));
}

fn small(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.label(RichText::new(text).size(SMALL).color(color));
}

/// "Temperatur von [0] bis [40] °C"
fn limits(ui: &mut Ui, what: &str, lo: &mut i32, hi: &mut i32, range: std::ops::RangeInclusive<i32>, unit: &str) {
    ui.horizontal(|ui| {
        ui.add_sized([110.0, 20.0], egui::Label::new(what));
        ui.label("von");
        let max = *hi;
        ui.add(egui::DragValue::new(lo).range(*range.start()..=max).suffix(format!(" {unit}")))
            .on_hover_text(format!("{what}: untere Grenze"));
        ui.label("bis");
        let min = *lo;
        ui.add(egui::DragValue::new(hi).range(min..=*range.end()).suffix(format!(" {unit}")))
            .on_hover_text(format!("{what}: obere Grenze"));
    });
}

/// A message box with a coloured edge, like KDE's inline messages.
fn notice(ui: &mut Ui, n: &Notice) {
    let color = match n.tone {
        Tone::Info => ACCENT,
        Tone::Positive => POSITIVE,
        Tone::Warning => NEUTRAL,
        Tone::Error => NEGATIVE,
    };
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke((1.0, color))
        .corner_radius(5)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(&n.text);
        });
}

/// An entry of the list of measurements: title and a line below, selected in
/// the accent colour like the lists of KDE apps.
fn list_item(ui: &mut Ui, title: &str, sub: &str, selected: bool) -> egui::Response {
    let width = ui.available_width();
    let layout = |text: &str, size| {
        ui.painter().layout(text.into(), FontId::proportional(size), Color32::PLACEHOLDER, width - 24.0)
    };
    let (title_text, sub_text) = (layout(title, BODY), layout(sub, SMALL));
    let height = title_text.size().y + sub_text.size().y + 18.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    response.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, selected, title));
    let (bg, fg, weak) = match (selected, response.hovered()) {
        (true, _) => (ACCENT, Color32::WHITE, Color32::WHITE),
        (false, true) => (ACCENT.gamma_multiply(0.15), TEXT, WEAK),
        (false, false) => (Color32::TRANSPARENT, TEXT, WEAK),
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 5, bg);
    let top = rect.min + Vec2::new(12.0, 8.0);
    let below = top + Vec2::new(0.0, title_text.size().y + 2.0);
    painter.galley(top, title_text, fg);
    painter.galley(below, sub_text, weak);
    response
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
        let app = App::new(device, tz, dir.0.join("Datenlogger"));
        let mut harness = Harness::builder()
            .with_size([1400.0, 900.0])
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

    #[test]
    fn names_are_spelled_for_the_logger() {
        assert_eq!(logger_name(" Küche "), Ok("Kueche".into()));
        assert_eq!(logger_name("Maß 2/3"), Ok("Mass 2/3".into()));
        assert!(logger_name("").is_err());
        assert!(logger_name("Café").unwrap_err().contains("Akzente"));
        assert!(logger_name("Äußeres Gewächs").unwrap_err().contains("zu lang"));
    }
}
