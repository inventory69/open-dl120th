mod air;
mod chart;
#[cfg(test)]
mod fake;
mod gui;
mod lang;
mod logger;
mod platform;
mod store;

use std::borrow::Cow;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use jiff::tz::TimeZone;
use logger::{Config, Logger, Setup};

const USAGE: &str = "\
usage:
  dl120th                         open the window
  dl120th info                    show the logger's settings (ends a running measurement)
  dl120th read [FILE]             download all readings as CSV (to a new FILE or stdout)
  dl120th start NAME INTERVAL_SECS SAMPLES [--button] [--force]
                                  start a new measurement (ERASES the logger),
                                  INTERVAL_SECS: 30, 60, 300, 600, 1800, 3600, 7200,
                                    10800, 21600, 43200 or 86400,
                                  --button: start when the logger's button is pressed,
                                  --force: erase readings that are still on the logger";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.is_empty() {
        // Windows started from the menu shows no error output: without this, a crash closes
        // the window without a word
        let print = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |crash| {
            print(crash);
            lang::set_english(!platform::german()); // on any thread
            let text = lang::tr!("Das Programm ist abgestürzt: {crash}", "The program crashed: {crash}");
            platform::show_error(&report(&text));
        }));
        return match gui::run(local_tz().map_err(|e| e.to_string())) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: cannot open the window: {e}\n{USAGE}");
                let text = lang::tr!("Das Fenster lässt sich nicht öffnen: {e}", "The window cannot be opened: {e}");
                platform::show_error(&report(&text));
                ExitCode::FAILURE
            }
        };
    }
    match run(&args, local_tz, Logger::open) {
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Some(Ok(())) => ExitCode::SUCCESS,
        Some(Err(e)) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// An error's text, with where to send it.
fn report(text: &str) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let url = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues");
    lang::tr!(
        "{text}\n\nBitte diese Meldung (Version {version}) hier melden:\n{url}",
        "{text}\n\nPlease report this message (version {version}) here:\n{url}"
    )
}

/// Run the command in `args`; `None` if they make no command. The time zone
/// and the logger come from outside, so tests can pass a fake unit.
fn run<P: Read + Write>(
    args: &[OsString],
    tz: impl FnOnce() -> io::Result<TimeZone>,
    open: impl FnOnce() -> io::Result<Logger<P>>,
) -> Option<io::Result<()>> {
    let words: Vec<Cow<str>> = args.iter().map(|a| a.to_string_lossy()).collect();
    let words: Vec<&str> = words.iter().map(|w| w.as_ref()).collect();
    Some(match words.as_slice() {
        ["info"] => tz().and_then(|tz| info(open, &tz)),
        ["read"] => tz().and_then(|tz| read(open, &tz, None)),
        // the file name as given, even if it is not UTF-8
        ["read", file] if !file.starts_with('-') => tz().and_then(|tz| read(open, &tz, Some(Path::new(&args[1])))),
        // each flag at most once, nothing else
        ["start", name, interval, samples, flags @ ..]
            if flags.len() == flags.contains(&"--button") as usize + flags.contains(&"--force") as usize =>
        {
            let (button, force) = (flags.contains(&"--button"), flags.contains(&"--force"));
            tz().and_then(|tz| start(open, &tz, name, interval, samples, button, force))
        }
        _ => return None,
    })
}

/// The local time zone. The logger stores wall-clock time, so guessing (jiff
/// falls back to UTC) would shift every time stamp.
fn local_tz() -> io::Result<TimeZone> {
    TimeZone::try_system().map_err(|e| {
        io::Error::other(format!("cannot determine the local time zone ({e}); check TZ and the system settings"))
    })
}

fn info<P: Read + Write>(open: impl FnOnce() -> io::Result<Logger<P>>, tz: &TimeZone) -> io::Result<()> {
    let config = open()?.read_config()?;
    print!("{}", config_text(&config, tz));
    Ok(())
}

/// The settings as `info` shows them, with the raw record for bug reports and backups.
fn config_text(c: &Config, tz: &TimeZone) -> String {
    let unit = if c.fahrenheit() { "°F" } else { "°C" };
    let start = c
        .start(tz)
        .map_or("invalid".into(), |t| t.to_zoned_datetime(tz.clone()).strftime("%Y-%m-%d %H:%M:%S").to_string());
    let (tl, th) = c.temp_limits();
    let (hl, hh) = c.humidity_limits();
    let mut text = format!(
        "name:        {}\n\
         started:     {start}{}\n\
         interval:    {} s\n\
         recorded:    {} of {}\n\
         temp limits: {tl} to {th} {unit}\n\
         rh limits:   {hl} to {hh} %\n\
         led:         every {} s, alarm {}\n",
        c.name(),
        if c.start_by_button() { " (start by button)" } else { "" },
        c.interval_secs(),
        c.samples_recorded(),
        c.samples_configured(),
        c.led_interval_secs(),
        if c.led_alarm() { "on" } else { "off" },
    );
    for (i, row) in c.as_bytes().chunks(16).enumerate() {
        let hex: Vec<String> = row.iter().map(|b| format!("{b:02x}")).collect();
        text += &format!("{:13}{}\n", if i == 0 { "raw:" } else { "" }, hex.join(" "));
    }
    text
}

fn read<P: Read + Write>(
    open: impl FnOnce() -> io::Result<Logger<P>>,
    tz: &TimeZone,
    file: Option<&Path>,
) -> io::Result<()> {
    let Some(path) = file else {
        return io::stdout().write_all(download(open, tz)?.as_bytes());
    };
    let taken = |kind| io::Error::new(kind, format!("{} already exists", path.display()));
    // Fail before the download if the name is taken. The file itself is only
    // created once the readings are in memory (nothing is left behind when
    // the download fails or is cut off), and create_new never overwrites.
    if path.exists() {
        return Err(taken(io::ErrorKind::AlreadyExists));
    }
    let csv = download(open, tz)?;
    let mut f = File::create_new(path).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => taken(e.kind()),
        _ => io::Error::new(e.kind(), format!("{}: {e}", path.display())),
    })?;
    f.write_all(csv.as_bytes()).inspect_err(|_| {
        // the file is ours and incomplete; the write error is what counts
        std::fs::remove_file(path).ok();
    })
}

fn download<P: Read + Write>(open: impl FnOnce() -> io::Result<Logger<P>>, tz: &TimeZone) -> io::Result<String> {
    let mut logger = open()?;
    let config = logger.read_config()?;
    let samples = logger.read_samples(&config, tz, |done, total| eprint!("\r{done}/{total}"))?;
    eprintln!();
    Ok(store::to_csv(&config, &samples, tz))
}

fn start<P: Read + Write>(
    open: impl FnOnce() -> io::Result<Logger<P>>,
    tz: &TimeZone,
    name: &str,
    interval: &str,
    samples: &str,
    button: bool,
    force: bool,
) -> io::Result<()> {
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidInput, format!("{what} must be a whole number"));
    let rejected = |e: String| io::Error::new(io::ErrorKind::InvalidInput, e);
    let choice = Setup {
        name: name.into(),
        interval_secs: interval.parse().map_err(|_| bad("INTERVAL_SECS"))?,
        samples: samples.parse().map_err(|_| bad("SAMPLES"))?,
        start_by_button: button,
        ..Setup::default()
    };
    // check what was typed before the logger is touched: opening resets it,
    // and reading its settings stops a running measurement
    choice.validate().map_err(rejected)?;

    let mut logger = open()?;
    let old = logger.read_config()?;
    if old.samples_recorded() > 0 && !force {
        return Err(io::Error::other(format!(
            "the logger holds {} readings that a new measurement erases; \
             save them with `dl120th read FILE`, then add --force",
            old.samples_recorded()
        )));
    }
    let Setup { name, interval_secs, samples, start_by_button, .. } = choice;
    let setup = Setup { name, interval_secs, samples, start_by_button, ..Setup::from_config(&old) };
    let new = old.with_setup(&setup, logger::now_civil(tz)).map_err(rejected)?;
    logger.write_config(&new)?;
    // Show what was written. Reading it back would stop the measurement that
    // has just started (seen on a unit).
    print!("{}", config_text(&new, tz));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeLogger, Fault};
    use jiff::civil::date;
    use std::path::PathBuf;

    fn args(line: &str) -> Vec<OsString> {
        line.split(' ').map(OsString::from).collect()
    }
    fn utc() -> io::Result<TimeZone> {
        Ok(TimeZone::UTC)
    }
    fn never() -> io::Result<Logger<FakeLogger>> {
        panic!("the logger must not be touched")
    }

    /// A unit with a measurement "Old" (every 60 s from 2024-03-05 09:15:30)
    /// that holds `samples`.
    fn holding(samples: &[(i16, i16)]) -> FakeLogger {
        let setup = Setup { name: "Old".into(), ..Setup::default() };
        let config = Config::from_bytes([0; 64]).with_setup(&setup, date(2024, 3, 5).at(9, 15, 30, 0)).unwrap();
        let mut raw = *config.as_bytes();
        raw[8..12].copy_from_slice(&(samples.len() as u32).to_le_bytes());
        FakeLogger::new(&Config::from_bytes(raw), samples)
    }

    /// A file name in the temp dir that is free.
    fn scratch(name: impl AsRef<std::ffi::OsStr>) -> PathBuf {
        let mut file = OsString::from(format!("dl120th-test-{}-", std::process::id()));
        file.push(name);
        let path = std::env::temp_dir().join(file);
        std::fs::remove_file(&path).ok();
        path
    }

    #[test]
    fn rejects_what_is_not_a_command() {
        for line in [
            "",
            "info now",
            "read -h",
            "read a b",
            "start Test 10",
            "start Test 10 50 --now",
            "start Test 10 50 --force --force",
        ] {
            assert!(run(&args(line), utc, never).is_none(), "{line}");
        }
        // flags in any order; the interval is wrong, so the logger stays untouched
        let err = run(&args("start Test 1 50 --force --button"), utc, never).unwrap().unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn info_reads_the_settings_once() {
        let mut fake = holding(&[]);
        run(&args("info"), utc, || Ok(Logger::new(&mut fake))).unwrap().unwrap();
        assert_eq!(fake.received, [[0x00, 0x10, 0x01]]);
    }

    #[test]
    fn info_shows_the_settings_and_the_raw_record() {
        let mut raw = *holding(&[(230, 450); 3]).config().as_bytes();
        raw[34] |= 0x60; // bits nobody knows: the raw rows show them
        assert_eq!(
            config_text(&Config::from_bytes(raw), &TimeZone::UTC),
            "name:        Old\n\
             started:     2024-03-05 09:15:30\n\
             interval:    60 s\n\
             recorded:    3 of 16000\n\
             temp limits: 0 to 40 °C\n\
             rh limits:   35 to 75 %\n\
             led:         every 30 s, alarm off\n\
             raw:         ce 00 00 00 80 3e 00 00 03 00 00 00 3c 00 00 00\n\
             \x20            e8 07 00 00 00 00 00 00 00 00 20 42 03 05 09 0f\n\
             \x20            1e 00 7e 4f 6c 64 00 00 00 00 00 00 00 00 00 00\n\
             \x20            00 00 00 02 00 00 0c 42 00 00 96 42 ce 00 00 00\n"
        );
    }

    #[test]
    fn start_checks_its_arguments_before_it_touches_the_logger() {
        let lines = ["Test 1 50", "Test 10 50", "Test 30s 50", "Seventeen_chars__ 30 50", "Test 30 0", "Test 30 16001"];
        for line in lines.into_iter().chain(["Test -5 50", "Test 30 many"]) {
            let err = run(&args(&format!("start {line} --force")), utc, never).unwrap().unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{line}");
        }
    }

    #[test]
    fn start_does_not_erase_readings_without_force() {
        let mut fake = holding(&[(230, 450); 3]);
        let err = run(&args("start Test 30 50"), utc, || Ok(Logger::new(&mut fake))).unwrap().unwrap_err();
        assert!(err.to_string().contains("holds 3 readings"), "{err}");
        assert_eq!(fake.received, [[0x00, 0x10, 0x01]], "only the settings were read");
    }

    #[test]
    fn start_writes_the_measurement_and_does_not_read_it_back() {
        let mut fake = holding(&[(230, 450); 3]);
        let old = fake.config();
        run(&args("start Test 30 50 --button --force"), utc, || Ok(Logger::new(&mut fake))).unwrap().unwrap();
        let new = fake.config();
        // reading the settings would stop the measurement that just started
        assert_eq!(fake.received, [&[0x00, 0x10, 0x01][..], &[0x01, 0x40, 0x00], new.as_bytes()]);
        assert_eq!((new.name(), new.interval_secs(), new.samples_configured()), ("Test".into(), 30, 50));
        assert!(new.start_by_button() && new.start_civil().is_some());
        assert_eq!(new.samples_recorded(), 0);
        // the rest is kept from the old measurement, but the LED blinks every 30 s
        assert_eq!((new.temp_limits(), new.humidity_limits()), (old.temp_limits(), old.humidity_limits()));
        assert_eq!((new.led_alarm(), new.led_interval_secs()), (old.led_alarm(), 30));
    }

    #[test]
    fn start_works_on_a_logger_with_garbled_settings() {
        let mut fake = FakeLogger::new(&Config::from_bytes([0xff; 64]), &[]);
        run(&args("start Test 60 100 --force"), utc, || Ok(Logger::new(&mut fake))).unwrap().unwrap();
        let new = fake.config();
        assert_eq!(
            (new.temp_limits(), new.humidity_limits(), new.led_interval_secs()),
            ((32.0, 104.0), (35.0, 75.0), 30)
        );
    }

    #[test]
    fn start_reports_a_rejected_write() {
        let mut fake = holding(&[]);
        fake.fault = Some(Fault::RejectWrite(0x01));
        let err = run(&args("start Test 30 50"), utc, || Ok(Logger::new(&mut fake))).unwrap().unwrap_err();
        assert!(err.to_string().contains("rejected"), "{err}");
    }

    /// A valid file name that is no valid Unicode.
    fn odd_name() -> OsString {
        #[cfg(not(windows))]
        return std::os::unix::ffi::OsStringExt::from_vec(b"m\xe4rz.csv".to_vec());
        #[cfg(windows)]
        return std::os::windows::ffi::OsStringExt::from_wide(&[0x6d, 0xd800, 0x2e, 0x63, 0x73, 0x76]);
    }

    #[test]
    fn read_saves_the_readings_as_csv() {
        // a file name that is not Unicode is used as it is
        let path = scratch(odd_name());
        let mut fake = holding(&[(230, 450), (-5, 1000)]);
        let args = [OsString::from("read"), path.clone().into_os_string()];
        run(&args, utc, || Ok(Logger::new(&mut fake))).unwrap().unwrap();
        let csv = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            csv,
            "time,temperature_C,humidity_percent\n\
             2024-03-05T09:15:30+00:00,23.0,45.0\n\
             2024-03-05T09:16:30+00:00,-0.5,100.0\n"
        );
    }

    #[test]
    fn read_never_overwrites_a_file() {
        let path = scratch("exists.csv");
        std::fs::write(&path, "earlier readings").unwrap();
        let err = read(never, &TimeZone::UTC, Some(&path)).unwrap_err();
        let kept = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((err.kind(), kept.as_str()), (io::ErrorKind::AlreadyExists, "earlier readings"));
    }

    #[test]
    fn read_leaves_no_file_when_the_download_fails() {
        let path = scratch("cut-off.csv");
        let mut fake = holding(&[(230, 450); 3000]);
        fake.fault = Some(Fault::SilentAfter(5000));
        let err = read(|| Ok(Logger::new(&mut fake)), &TimeZone::UTC, Some(&path)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(!path.exists());
    }

    #[test]
    fn read_names_the_file_it_cannot_create() {
        let path = scratch("no-such-folder").join("readings.csv");
        let mut fake = holding(&[(230, 450)]);
        let err = read(|| Ok(Logger::new(&mut fake)), &TimeZone::UTC, Some(&path)).unwrap_err();
        assert!(err.to_string().contains("no-such-folder"), "{err}");
    }

    #[test]
    fn every_command_reports_a_missing_logger() {
        let gone = || -> io::Result<Logger<FakeLogger>> { Err(io::Error::new(io::ErrorKind::NotFound, "no logger")) };
        for line in ["info", "read", "start Test 30 50"] {
            assert_eq!(run(&args(line), utc, gone).unwrap().unwrap_err().kind(), io::ErrorKind::NotFound, "{line}");
        }
    }

    #[test]
    fn a_missing_time_zone_stops_every_command() {
        let no_tz = || Err(io::Error::other("no time zone"));
        for line in ["info", "read", "start Test 30 50"] {
            assert!(run(&args(line), no_tz, never).unwrap().is_err(), "{line}");
        }
    }

    #[test]
    fn the_third_party_licenses_follow_the_dependencies() {
        // when this fails, run packaging/licenses.sh (README, Development)
        let listed: Vec<&str> =
            include_str!("../THIRD-PARTY-LICENSES.txt").lines().filter_map(|l| l.strip_prefix("- ")).collect();
        // the file names every crate as the lock file has it, built or not, so
        // that any change to the dependencies shows
        let mut locked = Vec::new();
        let mut name = "";
        for line in include_str!("../Cargo.lock").lines() {
            if let Some(n) = line.strip_prefix("name = \"") {
                name = n.trim_end_matches('"');
            } else if let Some(v) = line.strip_prefix("version = \"")
                && name != "open-dl120th"
            {
                locked.push(format!("{name} {}", v.trim_end_matches('"')));
            }
        }
        assert!(locked.len() > 100, "{} crates", locked.len());
        let unlisted: Vec<_> = locked.iter().filter(|c| !listed.contains(&c.as_str())).collect();
        let unlocked: Vec<_> = listed.iter().filter(|&c| !locked.iter().any(|l| l == c)).collect();
        assert!(unlisted.is_empty(), "not in the file: {unlisted:?}");
        assert!(unlocked.is_empty(), "not in Cargo.lock: {unlocked:?}");
    }
}
