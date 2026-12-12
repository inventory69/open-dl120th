//! Readings on disk: CSV files, one per measurement, as `read` writes them
//! and the window keeps them in the documents folder.

use std::cmp::Reverse;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::logger::{Config, Sample};
use crate::platform;

/// The readings as CSV: time with UTC offset, temperature, humidity.
pub fn to_csv(config: &Config, samples: &[Sample], tz: &TimeZone) -> String {
    let unit = if config.fahrenheit() { "F" } else { "C" };
    let mut csv = format!("time,temperature_{unit},humidity_percent\n");
    for s in samples {
        let t = s.time.to_zoned_datetime(tz.clone()).strftime("%Y-%m-%dT%H:%M:%S%:z");
        csv += &format!("{t},{:.1},{:.1}\n", s.temp(), s.humidity());
    }
    csv
}

/// One reading of a saved measurement.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reading {
    pub time: Timestamp,
    pub temp: f64,
    pub humidity: f64,
}

/// A saved measurement: at least one reading, in the order they were taken.
#[derive(Clone, Debug)]
pub struct Measurement {
    pub path: PathBuf,
    pub fahrenheit: bool,
    pub readings: Vec<Reading>,
}

impl Measurement {
    /// The file name without `.csv`.
    pub fn stem(&self) -> String {
        self.path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
    }

    /// What the window calls it: the file name without the start time that
    /// `save_csv` adds ("Keller 2026-12-09 14.30" is "Keller"; the time is
    /// shown anyway). A file the user renamed is called by its name.
    pub fn title(&self) -> String {
        let stem = self.stem();
        let numbered =
            |n: &str| n.strip_suffix(')').is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
        let base = match stem.rsplit_once(" (") {
            Some((base, n)) if numbered(n) => base,
            _ => &stem,
        };
        let stamp = |s: &str| {
            s.len() == 16
                && s.bytes().enumerate().all(|(i, b)| match i {
                    4 | 7 => b == b'-',
                    10 => b == b' ',
                    13 => b == b'.',
                    _ => b.is_ascii_digit(),
                })
        };
        let split = base.len().checked_sub(17).and_then(|i| Some((base.get(..i)?, base.get(i + 1..)?)));
        match split {
            Some((name, time)) if !name.trim().is_empty() && base.as_bytes()[name.len()] == b' ' && stamp(time) => {
                name.to_string()
            }
            _ => stem,
        }
    }
}

/// The readings of a CSV file as `to_csv` writes it, with whether it is in
/// Fahrenheit. `None` for any other file or one without readings.
pub fn parse(text: &str) -> Option<(bool, Vec<Reading>)> {
    let mut lines = text.lines();
    let fahrenheit = match lines.next()? {
        "time,temperature_C,humidity_percent" => false,
        "time,temperature_F,humidity_percent" => true,
        _ => return None,
    };
    let readings = lines
        .map(|line| {
            let mut field = line.split(',');
            let reading = Reading {
                time: field.next()?.parse().ok()?,
                temp: field.next()?.parse().ok()?,
                humidity: field.next()?.parse().ok()?,
            };
            field.next().is_none().then_some(reading)
        })
        .collect::<Option<Vec<_>>>()?;
    (!readings.is_empty()).then_some((fahrenheit, readings))
}

/// The measurements saved in `dir`, newest first. Files that are not such a
/// CSV are left out.
pub fn list(dir: &Path) -> Vec<Measurement> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list: Vec<Measurement> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension() == Some(OsStr::new("csv")))
        .filter_map(|path| {
            let (fahrenheit, readings) = parse(&fs::read_to_string(&path).ok()?)?;
            Some(Measurement { path, fahrenheit, readings })
        })
        .collect();
    list.sort_by_key(|m| (Reverse(m.readings[0].time), m.path.clone()));
    list
}

/// Save the readings of the logger named `name` that start at `start` as
/// "NAME YYYY-MM-DD HH.MM.csv" in `dir`, which is created if needed.
pub fn save_csv(dir: &Path, name: &str, start: Timestamp, tz: &TimeZone, csv: &str) -> io::Result<PathBuf> {
    // the logger allows any printable ASCII; a slash would make a folder, a
    // leading dot a hidden file, and Windows forbids the rest (a colon would
    // even hide the readings in a stream of another file there), as well as
    // the control characters a garbled record can hold
    let name = name.replace(|c: char| c.is_control() || "/\\:*?\"<>|".contains(c), "-");
    let name = match name.trim_start_matches('.').trim() {
        "" => crate::lang::pick("Messung", "Measurement"),
        name => name,
    };
    let stem = format!("{name} {}", start.to_zoned_datetime(tz.clone()).strftime("%Y-%m-%d %H.%M"));
    save_new(dir, &stem, "csv", csv.as_bytes())
}

/// Write `contents` to "STEM.EXT" in `dir`. A file that already holds the same
/// bytes is kept and returned (saving the same readings twice makes no copy);
/// any other file is never overwritten: the next free "STEM (2).EXT", "STEM
/// (3).EXT" ... is used. The file is on the disk when this returns: starting a
/// measurement erases the readings on the logger right after.
pub fn save_new(dir: &Path, stem: &str, ext: &str, contents: &[u8]) -> io::Result<PathBuf> {
    let named = |e: io::Error, path: &Path| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
    fs::create_dir_all(dir).map_err(|e| named(e, dir))?;
    let mut n = 1;
    loop {
        let path = dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") });
        match File::create_new(&path) {
            Ok(mut f) => {
                return f.write_all(contents).and_then(|()| f.sync_all()).map(|()| path.clone()).map_err(|e| {
                    // the file is ours and incomplete
                    fs::remove_file(&path).ok();
                    named(e, &path)
                });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if fs::read(&path).map_err(|e| named(e, &path))? == contents {
                    return Ok(path);
                }
            }
            Err(e) => return Err(named(e, &path)),
        }
        n += 1;
    }
}

/// `Datenlogger` (in English `Data Logger`) in the user's documents folder,
/// in the home folder if the desktop names none. Where the other one exists,
/// that one: the measurements stay where they are when the language changes.
pub fn data_dir() -> PathBuf {
    let documents = platform::documents_dir().filter(|dir| dir.is_absolute());
    folder_in(&documents.or_else(std::env::home_dir).unwrap_or_default())
}

fn folder_in(base: &Path) -> PathBuf {
    let names = if crate::lang::english() { ["Data Logger", "Datenlogger"] } else { ["Datenlogger", "Data Logger"] };
    names.iter().map(|name| base.join(name)).find(|dir| dir.is_dir()).unwrap_or_else(|| base.join(names[0]))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::logger::{Setup, decode_samples};
    use jiff::civil::date;

    /// An empty folder in the temp dir, removed by `drop`; its own for every
    /// call, since tests run in parallel.
    pub struct Scratch(pub PathBuf);
    impl Scratch {
        pub fn new(name: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("dl120th-test-{}-{n}-{name}", std::process::id()));
            fs::remove_dir_all(&dir).ok();
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    fn list_names(dir: &Path) -> Vec<std::ffi::OsString> {
        fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name()).collect()
    }

    fn cet() -> TimeZone {
        TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap()
    }

    #[test]
    fn csv_round_trips() {
        let config = Config::from_bytes([0; 64])
            .with_setup(&Setup { name: "X".into(), ..Setup::default() }, date(2024, 3, 5).at(9, 15, 30, 0))
            .unwrap();
        let start = date(2024, 3, 5).at(9, 15, 30, 0).to_zoned_datetime(cet()).unwrap().timestamp();
        let samples = decode_samples(&[0xe6, 0x00, 0xc2, 0x01, 0xfb, 0xff, 0xe8, 0x03], 2, start, 60).unwrap();
        let csv = to_csv(&config, &samples, &cet());
        assert_eq!(
            csv,
            "time,temperature_C,humidity_percent\n\
             2024-03-05T09:15:30+01:00,23.0,45.0\n\
             2024-03-05T09:16:30+01:00,-0.5,100.0\n"
        );
        let (fahrenheit, readings) = parse(&csv).unwrap();
        assert!(!fahrenheit);
        assert_eq!(readings[1], Reading { time: samples[1].time, temp: -0.5, humidity: 100.0 });
    }

    #[test]
    fn parse_refuses_other_files() {
        for text in [
            "",
            "time,temperature_C,humidity_percent\n",
            "time;temperature_C;humidity_percent\n2024-03-05T09:15:30+01:00;23.0;45.0\n",
            "time,temperature_C,humidity_percent\n2024-03-05T09:15:30+01:00,23.0\n",
            "time,temperature_C,humidity_percent\n2024-03-05T09:15:30+01:00,23.0,45.0,1\n",
            "time,temperature_C,humidity_percent\n2024-03-05 09:15,23.0,45.0\n",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
        // saved again by a spreadsheet with Windows line ends: still fine
        let (f, r) = parse("time,temperature_F,humidity_percent\r\n2024-03-05T09:15:30+01:00,73.4,45.0\r\n").unwrap();
        assert!(f && r.len() == 1);
    }

    #[test]
    fn saving_never_overwrites_and_makes_no_copies() {
        let dir = Scratch::new("save");
        let folder = dir.0.join("Datenlogger");
        let start = date(2026, 12, 9).at(14, 30, 5, 0).to_zoned_datetime(cet()).unwrap().timestamp();
        let first = save_csv(&folder, "Keller", start, &cet(), "a").unwrap();
        assert_eq!(first, folder.join("Keller 2026-12-09 14.30.csv"));
        // the same readings again: the same file
        assert_eq!(save_csv(&folder, "Keller", start, &cet(), "a").unwrap(), first);
        // other readings under that name: a new file, the old one stays
        let second = save_csv(&folder, "Keller", start, &cet(), "b").unwrap();
        assert_eq!(second, folder.join("Keller 2026-12-09 14.30 (2).csv"));
        assert_eq!(save_csv(&folder, "Keller", start, &cet(), "b").unwrap(), second);
        assert_eq!(fs::read_to_string(&first).unwrap(), "a");
        // names that would leave the folder or hide the file
        assert_eq!(save_csv(&folder, "../a/b", start, &cet(), "c").unwrap(), folder.join("-a-b 2026-12-09 14.30.csv"));
        assert_eq!(save_csv(&folder, "..", start, &cet(), "d").unwrap(), folder.join("Messung 2026-12-09 14.30.csv"));
        // names Windows does not allow
        let odd = save_csv(&folder, r#"a:b\c*?"<>|"#, start, &cet(), "e").unwrap();
        assert_eq!(odd, folder.join("a-b-c------ 2026-12-09 14.30.csv"));
        // control characters from a garbled record
        let garbled = save_csv(&folder, "a\u{1}b\tc\u{7f}", start, &cet(), "f").unwrap();
        assert_eq!(garbled, folder.join("a-b-c- 2026-12-09 14.30.csv"));
        assert_eq!(list_names(&folder).len(), 6, "every file is in the folder");
    }

    #[test]
    fn saving_names_the_folder_it_cannot_create() {
        let dir = Scratch::new("blocked");
        fs::write(dir.0.join("file"), "").unwrap();
        let folder = dir.0.join("file").join("sub");
        let err = save_new(&folder, "x", "csv", b"").unwrap_err();
        assert!(err.to_string().contains(folder.to_str().unwrap()), "{err}");
    }

    #[test]
    fn the_folder_is_named_in_the_language_unless_one_exists() {
        let dir = Scratch::new("folder");
        assert_eq!(folder_in(&dir.0), dir.0.join("Datenlogger"));
        crate::lang::set_english(true);
        assert_eq!(folder_in(&dir.0), dir.0.join("Data Logger"));
        // the measurements stay where they are when the language changes
        fs::create_dir_all(dir.0.join("Datenlogger")).unwrap();
        assert_eq!(folder_in(&dir.0), dir.0.join("Datenlogger"));
    }

    #[test]
    fn titles_leave_out_the_start_time() {
        let title = |file: &str| Measurement { path: file.into(), fahrenheit: false, readings: Vec::new() }.title();
        assert_eq!(title("/d/Keller 2026-12-09 14.30.csv"), "Keller");
        assert_eq!(title("/d/Keller 2026-12-09 14.30 (2).csv"), "Keller");
        assert_eq!(title("/d/Garage links 2026-12-09 14.30.csv"), "Garage links");
        // renamed by the user, or not a time: as it is
        for name in ["Keller Dezember", "2026-12-09 14.30", "Kellä 2026-12-09 1430", "Keller (alt)", "Ü"] {
            assert_eq!(title(&format!("/d/{name}.csv")), name);
        }
    }

    #[test]
    fn lists_measurements_newest_first() {
        let dir = Scratch::new("list");
        let row = |t: &str| format!("time,temperature_C,humidity_percent\n{t},20.0,50.0\n");
        fs::write(dir.0.join("old.csv"), row("2025-01-01T00:00:00+01:00")).unwrap();
        fs::write(dir.0.join("new.csv"), row("2026-01-01T00:00:00+01:00")).unwrap();
        fs::write(dir.0.join("notes.csv"), "Einkaufsliste\n").unwrap();
        fs::write(dir.0.join("picture.png"), row("2027-01-01T00:00:00+01:00")).unwrap();
        let titles: Vec<String> = list(&dir.0).iter().map(Measurement::title).collect();
        assert_eq!(titles, ["new", "old"]);
        assert!(list(&dir.0.join("missing")).is_empty());
    }
}
