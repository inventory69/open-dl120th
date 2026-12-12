//! The two charts of a measurement (temperature and humidity on one time
//! axis) and the German formats the window shows numbers and times in.

use eframe::egui::{self, Color32, Id, RichText, Ui};
use egui_plot::{GridInput, GridMark, HoverPosition, Line, Plot, PlotPoint, PlotPoints, Points};
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, ToSpan, ZonedDateTime};

use crate::gui::{Palette, semibold};
use crate::store::Measurement;

const WEEKDAYS: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
const MONTHS: [&str; 12] =
    ["Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sep.", "Okt.", "Nov.", "Dez."];

/// "Mi 9.12."
fn short_day(z: &ZonedDateTime) -> String {
    format!("{} {}.{}.", WEEKDAYS[z.weekday().to_monday_zero_offset() as usize], z.day(), z.month())
}
/// "Mi 9.12.2026"
pub fn day(z: &ZonedDateTime) -> String {
    format!("{}{}", short_day(z), z.year())
}
/// "20.11.–9.12.2026", "30.12.2026–2.1.2027", or the one day
pub fn days(a: &ZonedDateTime, b: &ZonedDateTime) -> String {
    match (a.date() == b.date(), a.year() == b.year()) {
        (true, _) => day(a),
        (false, true) => format!("{}.{}.–{}.{}.{}", a.day(), a.month(), b.day(), b.month(), b.year()),
        (false, false) => format!("{}.{}.{}–{}.{}.{}", a.day(), a.month(), a.year(), b.day(), b.month(), b.year()),
    }
}
/// "Mi 9.12.2026, 14:30"
pub fn day_time(z: &ZonedDateTime) -> String {
    format!("{}, {}:{:02}", day(z), z.hour(), z.minute())
}
/// `t` in `tz`; the time stamps here come from files and loggers and are far
/// inside the range jiff handles.
pub fn local(t: Timestamp, tz: &TimeZone) -> ZonedDateTime {
    t.to_zoned_datetime(tz.clone())
}
/// "21,3"
fn decimal(v: f64, digits: usize) -> String {
    format!("{v:.digits$}").replace('.', ",")
}
/// "16.000"
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}
/// "8 Stunden", "1 Tag", "333 Tage"
pub fn duration(secs: i64) -> String {
    let (n, one, many) = match secs {
        s if s < 2 * 3600 => (s / 60, "Minute", "Minuten"),
        s if s < 2 * 86_400 => (s / 3600, "Stunde", "Stunden"),
        s => (s / 86_400, "Tag", "Tage"),
    };
    format!("{} {}", count(n.max(0) as u64), if n == 1 { one } else { many })
}
/// "alle 10 Minuten"
pub fn every(secs: u32) -> String {
    match secs {
        60 => "jede Minute".into(),
        3600 => "jede Stunde".into(),
        s if s < 60 => format!("alle {s} Sekunden"),
        s if s < 3600 => format!("alle {} Minuten", s / 60),
        s => format!("alle {} Stunden", s / 3600),
    }
}

/// A distance between grid lines: every `n` of a calendar unit, in local time.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Unit {
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}
type Step = (Unit, i8);

/// The steps the time axis is labelled in, each with the finer step of its
/// thin grid lines.
const STEPS: [(Step, Step); 13] = {
    use Unit::*;
    [
        ((Minute, 1), (Minute, 1)),
        ((Minute, 5), (Minute, 1)),
        ((Minute, 10), (Minute, 5)),
        ((Minute, 30), (Minute, 10)),
        ((Hour, 1), (Minute, 15)),
        ((Hour, 3), (Hour, 1)),
        ((Hour, 6), (Hour, 1)),
        ((Hour, 12), (Hour, 3)),
        ((Day, 1), (Hour, 6)),
        ((Week, 1), (Day, 1)),
        ((Month, 1), (Day, 1)),
        ((Month, 3), (Month, 1)),
        ((Year, 1), (Month, 1)),
    ]
};
/// The grid needs `grid_spacing` to start here to know the screen scale.
const GRID_MIN_PX: f32 = 8.0;
/// Labels on the time axis are at least this far apart.
const LABEL_PX: f64 = 110.0;
/// Lines on the time axis this close to the edge get no label: it would
/// overlap the value axis or stick out of the chart.
const EDGE_PX: f64 = 40.0;
/// Lines on the value axis are at least this far apart.
const VALUE_PX: f64 = 45.0;

/// Thin lines get a step size a hair smaller than any labelled step, which
/// is how `time_label` knows to leave them blank (the plot would label any
/// line with room enough).
const UNLABELLED: f64 = 0.999;

/// About how many seconds a step is (months and years vary).
fn seconds((unit, n): Step) -> f64 {
    n as f64
        * match unit {
            Unit::Minute => 60.0,
            Unit::Hour => 3600.0,
            Unit::Day => 86_400.0,
            Unit::Week => 7.0 * 86_400.0,
            Unit::Month => 2_629_746.0,
            Unit::Year => 31_556_952.0,
        }
}

fn span((unit, n): Step) -> Span {
    match unit {
        Unit::Minute => n.minutes(),
        Unit::Hour => n.hours(),
        Unit::Day => n.days(),
        Unit::Week => n.weeks(),
        Unit::Month => n.months(),
        Unit::Year => n.years(),
    }
}

/// The last whole step at or before `t`: 14:00 for 14:37 in hours, the
/// Monday for weeks, the 1st for months.
fn floor(t: DateTime, (unit, n): Step) -> Option<DateTime> {
    let d = t.date();
    let midnight = |d: Date| d.at(0, 0, 0, 0);
    Some(match unit {
        Unit::Minute => d.at(t.hour(), t.minute() - t.minute() % n, 0, 0),
        Unit::Hour => d.at(t.hour() - t.hour() % n, 0, 0, 0),
        Unit::Day => midnight(d),
        Unit::Week => midnight(d.checked_sub((d.weekday().to_monday_zero_offset() as i64).days()).ok()?),
        Unit::Month => midnight(Date::new(d.year(), d.month() - (d.month() - 1) % n, 1).ok()?),
        Unit::Year => midnight(Date::new(d.year(), 1, 1).ok()?),
    })
}

/// The whole steps from `lo` to `hi` (Unix seconds) in local time, so that
/// days start at local midnight, also across a change to or from summer time.
fn marks(step: Step, lo: f64, hi: f64, tz: &TimeZone) -> Vec<f64> {
    let mut out = Vec::new();
    let Ok(start) = Timestamp::from_second(lo.floor() as i64) else {
        return out;
    };
    let Some(mut t) = floor(local(start, tz).datetime(), step) else {
        return out;
    };
    // a cap against bounds that make no sense; a chart shows far fewer
    while out.len() < 2000 {
        let Ok(z) = t.to_zoned_datetime(tz.clone()) else { break };
        let x = z.timestamp().as_second() as f64;
        if x > hi {
            break;
        }
        // a time that is skipped in spring maps to the same instant as the next
        if x >= lo && out.last() != Some(&x) {
            out.push(x);
        }
        let Ok(next) = t.checked_add(span(step)) else { break };
        t = next;
    }
    out
}

/// The grid of the time axis: labelled lines on whole hours, days, weeks or
/// months (whichever leaves room for the labels) and thinner lines between.
fn time_grid(input: GridInput, tz: &TimeZone) -> Vec<GridMark> {
    let secs_per_px = input.base_step_size / GRID_MIN_PX as f64;
    let (label, minor) = STEPS.into_iter().find(|&(s, _)| seconds(s) / secs_per_px >= LABEL_PX).unwrap_or(STEPS[12]);
    let (lo, hi) = input.bounds;
    let room = lo + EDGE_PX * secs_per_px..=hi - EDGE_PX * secs_per_px;
    let major = marks(label, lo, hi, tz);
    let mut grid: Vec<GridMark> = major
        .iter()
        .map(|&value| GridMark {
            value,
            step_size: if room.contains(&value) { seconds(label) } else { seconds(label) * UNLABELLED },
        })
        .collect();
    if minor != label {
        grid.extend(
            marks(minor, lo, hi, tz)
                .into_iter()
                .filter(|v| !major.contains(v))
                .map(|value| GridMark { value, step_size: seconds(minor) * UNLABELLED }),
        );
    }
    grid
}

/// The label of a line of the time axis: "14:00", the day at midnight,
/// the month, at January with the year.
fn time_label(mark: GridMark, tz: &TimeZone) -> String {
    let labelled = STEPS.iter().any(|&(step, _)| seconds(step) == mark.step_size);
    let Some(t) = Timestamp::from_second(mark.value as i64).ok().filter(|_| labelled) else {
        return String::new();
    };
    let z = local(t, tz);
    if mark.step_size < seconds((Unit::Day, 1)) && (z.hour(), z.minute()) != (0, 0) {
        format!("{}:{:02}", z.hour(), z.minute())
    } else if mark.step_size < seconds((Unit::Month, 1)) {
        short_day(&z)
    } else if mark.step_size < seconds((Unit::Year, 1)) && z.month() != 1 {
        MONTHS[z.month() as usize - 1].into()
    } else if mark.step_size < seconds((Unit::Year, 1)) {
        format!("{} {}", MONTHS[0], z.year())
    } else {
        z.year().to_string()
    }
}

/// The grid of the value axis: lines on round numbers (steps of 1, 2 or 5
/// times a power of ten), far enough apart for their labels.
fn value_grid(input: GridInput) -> Vec<GridMark> {
    let per_px = input.base_step_size / GRID_MIN_PX as f64;
    let wanted = per_px * VALUE_PX;
    let ten = 10f64.powf(wanted.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|f| f * ten).find(|&s| s >= wanted).unwrap_or(10.0 * ten);
    let (lo, hi) = input.bounds;
    let first = (lo / step).ceil() as i64;
    let last = (hi / step).floor() as i64;
    (first..=last.min(first + 100)).map(|k| GridMark { value: k as f64 * step, step_size: step }).collect()
}

/// "21,5 °C" with as many decimals as the grid step needs.
fn value_label(mark: GridMark, unit: &str) -> String {
    let digits = (-mark.step_size.log10().floor()).clamp(0.0, 2.0) as usize;
    format!("{} {unit}", decimal(mark.value, digits))
}

/// Keep the view `(x0, x1)` inside the readings `(a, b)` and at least `min`
/// wide: there is nothing to see before or after a measurement.
fn clamp_view((x0, x1): (f64, f64), (a, b): (f64, f64), min: f64) -> (f64, f64) {
    let (a, b) = if b - a < min { ((a + b - min) / 2.0, (a + b + min) / 2.0) } else { (a, b) };
    if !(x0.is_finite() && x1.is_finite()) {
        return (a, b);
    }
    let width = (x1 - x0).clamp(min, b - a);
    let x0 = x0.clamp(a, b - width);
    (x0, x0 + width)
}

/// The points from `x0` to `x1`.
fn visible(points: &[PlotPoint], (x0, x1): (f64, f64)) -> &[PlotPoint] {
    let from = points.partition_point(|p| p.x < x0);
    let to = points.partition_point(|p| p.x <= x1);
    &points[from..to.max(from)]
}

/// Lowest, highest and mean value; `None` for no points.
fn stats(points: &[PlotPoint]) -> Option<(f64, f64, f64)> {
    let (lo, hi) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.y), hi.max(p.y)));
    (!points.is_empty()).then(|| (lo, hi, points.iter().map(|p| p.y).sum::<f64>() / points.len() as f64))
}

/// One quantity of a measurement.
struct Series {
    name: &'static str,
    unit: &'static str,
    color: fn(&Palette) -> Color32,
    points: Vec<PlotPoint>,
}

/// A saved measurement as two charts that zoom and move together.
pub struct Chart {
    pub measurement: Measurement,
    series: [Series; 2],
    /// The time range shown, in Unix seconds, as of the last frame.
    view: Option<(f64, f64)>,
}

impl Chart {
    pub fn new(measurement: Measurement) -> Self {
        let points = |value: fn(&crate::store::Reading) -> f64| {
            measurement.readings.iter().map(|r| PlotPoint::new(r.time.as_second() as f64, value(r))).collect()
        };
        let unit = if measurement.fahrenheit { "°F" } else { "°C" };
        let series = [
            Series { name: "Temperatur", unit, color: |p| p.temperature, points: points(|r| r.temp) },
            Series { name: "Luftfeuchte", unit: "%", color: |p| p.humidity, points: points(|r| r.humidity) },
        ];
        Self { measurement, series, view: None }
    }

    /// Seconds between two readings; `None` for a single reading.
    pub fn interval(&self) -> Option<i64> {
        let r = &self.measurement.readings;
        (r.len() > 1).then(|| (r[1].time - r[0].time).as_secs())
    }

    /// The two charts in the space that is left in `ui`, one above the other
    /// with a line between; `reset` shows the whole measurement again.
    pub fn show(&mut self, ui: &mut Ui, tz: &TimeZone, reset: bool, p: &Palette) {
        let first = self.series[0].points[0].x;
        let last = self.series[0].points[self.series[0].points.len() - 1].x;
        // zoomed in all the way: ten readings, at least a minute
        let min = self.interval().map_or(3600.0, |i| (10 * i).max(60) as f64);
        let fresh = reset || self.view.is_none();
        let view = if fresh { (first, last) } else { self.view.unwrap_or((first, last)) };
        let link = Id::unique(("chart", &self.measurement.path));
        const GAP: f32 = 32.0;
        let height = ((ui.available_height() - GAP) / 2.0).max(150.0);
        let readings = &self.measurement.readings;
        let unit = self.series[0].unit;
        let mut shown = view;
        for (i, series) in self.series.iter().enumerate() {
            let bottom = i == 1;
            let color = (series.color)(p);
            if bottom {
                // the line between the two, in the middle of the gap
                let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), GAP), egui::Sense::hover());
                ui.painter().hline(line.x_range(), line.center().y, (1.0, p.rule));
            }
            ui.allocate_ui(egui::vec2(ui.available_width(), height), |ui| {
                ui.set_height(height);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(series.name).color(color).size(20.0).family(semibold()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some((lo, hi, mean)) = stats(visible(&series.points, view)) {
                            ui.spacing_mut().item_spacing.x = 32.0;
                            for (label, v) in [("Höchstwert", hi), ("Mittelwert", mean), ("Tiefstwert", lo)] {
                                // the label small above its value, as one text
                                let mut figure =
                                    egui::text::LayoutJob { halign: egui::Align::RIGHT, ..Default::default() };
                                let font = |size| egui::TextFormat::simple(egui::FontId::proportional(size), p.muted);
                                figure.append(&format!("{label}\n"), 0.0, font(15.0));
                                let value = format!("{} {}", decimal(v, 1), series.unit);
                                figure.append(&value, 0.0, egui::TextFormat { color: p.text, ..font(24.0) });
                                ui.label(figure);
                            }
                        }
                    });
                });
                let tz_grid = tz.clone();
                let tz_label = tz.clone();
                let plot = Plot::new(series.name)
                    .id(Id::unique((series.name, &self.measurement.path)))
                    .link_axis(link, [true, false])
                    .link_cursor(link, [true, false])
                    .allow_scroll(false)
                    .allow_zoom([true, false])
                    .allow_drag([true, false])
                    .allow_boxed_zoom(false)
                    .show_background(false)
                    .show_axes([bottom, true])
                    .grid_color(p.grid)
                    // labelled lines clearly stronger than the ones between
                    .grid_fade(0.6)
                    .grid_spacing(GRID_MIN_PX..=300.0)
                    .cursor_color(p.muted)
                    .x_grid_spacer(move |input| time_grid(input, &tz_grid))
                    .x_axis_formatter(move |mark, _| time_label(mark, &tz_label))
                    .y_grid_spacer(value_grid)
                    .y_axis_formatter(|mark, _| value_label(mark, series.unit))
                    .y_axis_min_width(84.0)
                    .label_formatter(|pos| {
                        let (HoverPosition::NearDataPoint { position, .. } | HoverPosition::Elsewhere { position }) =
                            *pos;
                        let pts = &series.points;
                        let i = pts.partition_point(|p| p.x < position.x);
                        let i = match i {
                            0 => 0,
                            i if i == pts.len() || position.x - pts[i - 1].x < pts[i].x - position.x => i - 1,
                            i => i,
                        };
                        let r = readings[i];
                        Some(format!(
                            "{}\n{} {unit}   {} %",
                            day_time(&local(r.time, tz)),
                            decimal(r.temp, 1),
                            decimal(r.humidity, 1)
                        ))
                    });
                let response = plot.show(ui, |plot| {
                    let bounds = plot.plot_bounds();
                    // on the first frame the plot does not know the data yet
                    let (mut x0, mut x1) = if fresh { (first, last) } else { (bounds.min()[0], bounds.max()[0]) };
                    // the mouse wheel zooms the time around the pointer
                    let scroll = plot.ctx().input(|i| i.smooth_scroll_delta.y) as f64;
                    if let (true, Some(at)) = (scroll != 0.0 && plot.response().hovered(), plot.pointer_coordinate()) {
                        let factor = (-scroll / 200.0).exp();
                        (x0, x1) = (at.x + (x0 - at.x) * factor, at.x + (x1 - at.x) * factor);
                    }
                    let (x0, x1) = clamp_view((x0, x1), (first, last), min);
                    plot.set_plot_bounds_x(x0..=x1);
                    // the height follows what is shown
                    let shown = visible(&series.points, (x0, x1));
                    let mut floor = 0.0;
                    if let Some((lo, hi, _)) = stats(if shown.is_empty() { &series.points } else { shown }) {
                        let pad = ((hi - lo) * 0.08).max(0.5);
                        plot.set_plot_bounds_y(lo - pad..=hi + pad);
                        floor = lo - pad;
                    }
                    // a faint tint under the line, down to the bottom of the chart
                    let line = Line::new(series.name, PlotPoints::Borrowed(&series.points)).color(color).width(2.0);
                    plot.line(line.fill(floor as f32).fill_alpha(0.08));
                    // single readings would not show as a line
                    if series.points.len() <= 200 {
                        plot.points(
                            Points::new(series.name, PlotPoints::Borrowed(&series.points)).color(color).radius(3.0),
                        );
                    }
                });
                let b = response.transform.bounds();
                shown = (b.min()[0], b.max()[0]);
            });
        }
        self.view = Some(shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn cet() -> TimeZone {
        TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap()
    }
    fn at(y: i16, m: i8, d: i8, h: i8, min: i8) -> f64 {
        date(y, m, d).at(h, min, 0, 0).to_zoned_datetime(cet()).unwrap().timestamp().as_second() as f64
    }
    fn labels(step: Step, lo: f64, hi: f64) -> Vec<String> {
        let tz = cet();
        marks(step, lo, hi, &tz)
            .into_iter()
            .map(|value| time_label(GridMark { value, step_size: seconds(step) }, &tz))
            .collect()
    }

    #[test]
    fn formats_numbers_and_times_the_german_way() {
        assert_eq!(
            (decimal(21.25, 1), decimal(-0.5, 1), decimal(45.0, 0)),
            ("21,2".into(), "-0,5".into(), "45".into())
        );
        assert_eq!(
            (count(1), count(1234), count(16_000), count(1_000_000)),
            ("1".into(), "1.234".into(), "16.000".into(), "1.000.000".into())
        );
        let z = date(2026, 12, 9).at(8, 5, 0, 0).to_zoned_datetime(cet()).unwrap();
        assert_eq!(day_time(&z), "Mi 9.12.2026, 8:05");
        let other = |y, m, d| date(y, m, d).at(23, 0, 0, 0).to_zoned_datetime(cet()).unwrap();
        assert_eq!(
            (days(&z, &other(2026, 12, 9)), days(&other(2026, 11, 20), &z)),
            ("Mi 9.12.2026".into(), "20.11.–9.12.2026".into())
        );
        assert_eq!(days(&z, &other(2027, 1, 2)), "9.12.2026–2.1.2027");
        assert_eq!(
            (duration(16_000 * 2), duration(16_000 * 1800), duration(86_400)),
            ("8 Stunden".into(), "333 Tage".into(), "24 Stunden".into())
        );
        assert_eq!((duration(60), duration(2 * 86_400)), ("1 Minute".into(), "2 Tage".into()));
        let every: Vec<String> = [2, 60, 600, 3600, 86_400].into_iter().map(every).collect();
        assert_eq!(every, ["alle 2 Sekunden", "jede Minute", "alle 10 Minuten", "jede Stunde", "alle 24 Stunden"]);
    }

    #[test]
    fn hours_are_whole_and_midnight_shows_the_day() {
        assert_eq!(
            labels((Unit::Hour, 6), at(2026, 12, 8, 13, 20), at(2026, 12, 9, 13, 0)),
            ["18:00", "Mi 9.12.", "6:00", "12:00"]
        );
        assert_eq!(labels((Unit::Minute, 10), at(2026, 12, 8, 13, 41), at(2026, 12, 8, 14, 5)), ["13:50", "14:00"]);
    }

    #[test]
    fn days_start_at_local_midnight_across_summer_time() {
        // clocks go forward on 29 March 2026 and back on 25 October 2026
        let spring = marks((Unit::Day, 1), at(2026, 3, 28, 12, 0), at(2026, 3, 31, 0, 0), &cet());
        assert_eq!(spring, [at(2026, 3, 29, 0, 0), at(2026, 3, 30, 0, 0), at(2026, 3, 31, 0, 0)]);
        assert_eq!(spring[1] - spring[0], 23.0 * 3600.0);
        let hours = marks((Unit::Hour, 1), at(2026, 3, 29, 1, 30), at(2026, 3, 29, 4, 0), &cet());
        assert_eq!(hours.len(), 2, "02:00 does not exist that night: 03:00 and 04:00");
        let autumn = marks((Unit::Hour, 12), at(2026, 10, 24, 18, 0), at(2026, 10, 26, 1, 0), &cet());
        assert_eq!(autumn, [at(2026, 10, 25, 0, 0), at(2026, 10, 25, 12, 0), at(2026, 10, 26, 0, 0)]);
    }

    #[test]
    fn weeks_start_on_monday_and_months_on_the_first() {
        assert_eq!(
            labels((Unit::Week, 1), at(2026, 12, 2, 9, 0), at(2026, 12, 22, 0, 0)),
            ["Mo 7.12.", "Mo 14.12.", "Mo 21.12."]
        );
        assert_eq!(
            labels((Unit::Month, 1), at(2026, 10, 15, 0, 0), at(2027, 2, 2, 0, 0)),
            ["Nov.", "Dez.", "Jan. 2027", "Feb."]
        );
        assert_eq!(labels((Unit::Month, 3), at(2026, 2, 1, 0, 0), at(2026, 12, 31, 0, 0)), ["Apr.", "Juli", "Okt."]);
    }

    #[test]
    fn the_grid_labels_steps_that_leave_room() {
        let tz = cet();
        // three days on 1200 pixels: a day is 400 px, six hours 100 px, so labels every 12 hours
        let (lo, hi) = (at(2026, 12, 7, 0, 0), at(2026, 12, 10, 0, 0));
        let input = GridInput { bounds: (lo, hi), base_step_size: (hi - lo) / 1200.0 * GRID_MIN_PX as f64 };
        let grid = time_grid(input, &tz);
        let labelled: Vec<f64> = grid.iter().filter(|&&m| !time_label(m, &tz).is_empty()).map(|m| m.value).collect();
        // none within 40 px (2.4 hours) of the edges, where its label would not fit
        assert_eq!(
            labelled,
            [
                at(2026, 12, 7, 12, 0),
                at(2026, 12, 8, 0, 0),
                at(2026, 12, 8, 12, 0),
                at(2026, 12, 9, 0, 0),
                at(2026, 12, 9, 12, 0)
            ]
        );
        // the lines there are drawn all the same, as strong as the labelled ones
        let (major, minor): (Vec<GridMark>, Vec<GridMark>) =
            grid.into_iter().partition(|m| m.step_size >= 12.0 * 3600.0 * UNLABELLED);
        assert_eq!(major.len(), 7, "from edge to edge");
        assert_eq!(minor.len(), 25 - 7, "every three hours, not where a twelve-hour line is");
        assert!(minor.iter().all(|&m| time_label(m, &tz).is_empty()), "and without a label");
    }

    #[test]
    fn the_view_stays_inside_the_measurement() {
        let data = (1000.0, 2000.0);
        assert_eq!(clamp_view((900.0, 1500.0), data, 60.0), (1000.0, 1600.0));
        assert_eq!(clamp_view((0.0, 9000.0), data, 60.0), data);
        assert_eq!(clamp_view((1500.0, 1510.0), data, 60.0), (1500.0, 1560.0));
        assert_eq!(clamp_view((f64::NAN, 1.0), data, 60.0), data);
        // one reading: a window around it
        assert_eq!(clamp_view((5.0, 5.0), (1000.0, 1000.0), 3600.0), (-800.0, 2800.0));
    }

    #[test]
    fn values_are_marked_in_round_steps() {
        // 3 degrees on 450 pixels: a step of 0.5 is 75 px, 0.2 only 30 px
        let input = GridInput { bounds: (18.1, 21.1), base_step_size: 3.0 / 450.0 * GRID_MIN_PX as f64 };
        let values: Vec<f64> = value_grid(input).iter().map(|m| m.value).collect();
        assert_eq!(values, [18.5, 19.0, 19.5, 20.0, 20.5, 21.0]);
        // 50 % on 400 pixels: a step of 5 would be 40 px
        let input = GridInput { bounds: (30.0, 80.0), base_step_size: 50.0 / 400.0 * GRID_MIN_PX as f64 };
        let values: Vec<f64> = value_grid(input).iter().map(|m| m.value).collect();
        assert_eq!(values, [30.0, 40.0, 50.0, 60.0, 70.0, 80.0]);
    }

    #[test]
    fn stats_of_the_visible_points() {
        let points: Vec<PlotPoint> =
            [(0.0, 20.0), (60.0, 22.0), (120.0, 18.0), (180.0, 30.0)].map(|(x, y)| PlotPoint::new(x, y)).into();
        assert_eq!(stats(visible(&points, (30.0, 150.0))), Some((18.0, 22.0, 20.0)));
        assert_eq!(stats(visible(&points, (200.0, 300.0))), None);
        assert_eq!(value_label(GridMark { value: 21.5, step_size: 0.5 }, "°C"), "21,5 °C");
        assert_eq!(value_label(GridMark { value: 40.0, step_size: 10.0 }, "%"), "40 %");
    }
}
