mod logger;

use std::borrow::Cow;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use jiff::tz::TimeZone;
use logger::{Config, Logger, Setup};

const USAGE: &str = "\
usage:
  dl120th info                    show the logger's settings
  dl120th read [FILE]             download all readings as CSV (to a new FILE or stdout)
  dl120th start NAME INTERVAL_SECS SAMPLES [--button] [--force]
                                  start a new measurement (ERASES the logger),
                                  INTERVAL_SECS: 2, 5, 10, 30, 60, 300, 600, 1800,
                                    3600, 7200, 10800, 21600, 43200 or 86400,
                                  --button: start when the logger's button is pressed,
                                  --force: erase readings that are still on the logger";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let words: Vec<Cow<str>> = args.iter().map(|a| a.to_string_lossy()).collect();
    let words: Vec<&str> = words.iter().map(|w| w.as_ref()).collect();
    let result = match words.as_slice() {
        ["info"] => info(),
        ["read"] => read(None),
        ["read", file] if !file.starts_with('-') => read(Some(Path::new(&args[1]))),
        // each flag at most once, nothing else
        ["start", name, interval, samples, flags @ ..]
            if flags.len() == flags.contains(&"--button") as usize + flags.contains(&"--force") as usize =>
        {
            start(name, interval, samples, flags.contains(&"--button"), flags.contains(&"--force"))
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The local time zone. The logger stores wall-clock time, so guessing (jiff
/// falls back to UTC) would shift every time stamp.
fn local_tz() -> io::Result<TimeZone> {
    TimeZone::try_system().map_err(|e| {
        io::Error::other(format!("cannot determine the local time zone ({e}); check TZ and /etc/localtime"))
    })
}

fn info() -> io::Result<()> {
    let tz = local_tz()?;
    let config = Logger::open()?.read_config()?;
    print_config(&config, &tz);
    Ok(())
}

fn print_config(c: &Config, tz: &TimeZone) {
    let unit = if c.fahrenheit() { "°F" } else { "°C" };
    let start = c
        .start(tz)
        .map_or("invalid".into(), |t| t.to_zoned_datetime(tz.clone()).strftime("%Y-%m-%d %H:%M:%S").to_string());
    let (tl, th) = c.temp_limits();
    let (hl, hh) = c.humidity_limits();
    println!("name:        {}", c.name());
    println!("started:     {start}{}", if c.start_by_button() { " (start by button)" } else { "" });
    println!("interval:    {} s", c.interval_secs());
    println!("recorded:    {} of {}", c.samples_recorded(), c.samples_configured());
    println!("temp limits: {tl} to {th} {unit}");
    println!("rh limits:   {hl} to {hh} %");
    println!("led:         every {} s, alarm {}", c.led_interval_secs(), if c.led_alarm() { "on" } else { "off" });
}

fn read(file: Option<&Path>) -> io::Result<()> {
    let tz = local_tz()?;
    let Some(path) = file else {
        return io::stdout().write_all(download(&tz)?.as_bytes());
    };
    let taken = |kind| io::Error::new(kind, format!("{} already exists", path.display()));
    // Fail before the download if the name is taken. The file itself is only
    // created once the readings are in memory (nothing is left behind when
    // the download fails or is cut off), and create_new never overwrites.
    if path.exists() {
        return Err(taken(io::ErrorKind::AlreadyExists));
    }
    let csv = download(&tz)?;
    let mut f = File::create_new(path).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => taken(e.kind()),
        _ => io::Error::new(e.kind(), format!("{}: {e}", path.display())),
    })?;
    f.write_all(csv.as_bytes()).inspect_err(|_| {
        // the file is ours and incomplete; the write error is what counts
        std::fs::remove_file(path).ok();
    })
}

fn download(tz: &TimeZone) -> io::Result<String> {
    let mut logger = Logger::open()?;
    let config = logger.read_config()?;
    let samples = logger.read_samples(&config, tz, |done, total| eprint!("\r{done}/{total}"))?;
    eprintln!();
    let unit = if config.fahrenheit() { "F" } else { "C" };
    let mut csv = format!("time,temperature_{unit},humidity_percent\n");
    for s in &samples {
        let t = s.time.to_zoned_datetime(tz.clone()).strftime("%Y-%m-%dT%H:%M:%S%:z");
        csv += &format!("{t},{:.1},{:.1}\n", s.temp(), s.humidity());
    }
    Ok(csv)
}

fn start(name: &str, interval: &str, samples: &str, button: bool, force: bool) -> io::Result<()> {
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidInput, format!("{what} must be a whole number"));
    let rejected = |e: String| io::Error::new(io::ErrorKind::InvalidInput, e);
    let tz = local_tz()?;
    let choice = Setup {
        name: name.into(),
        interval_secs: interval.parse().map_err(|_| bad("INTERVAL_SECS"))?,
        samples: samples.parse().map_err(|_| bad("SAMPLES"))?,
        start_by_button: button,
        ..Setup::default()
    };
    // check what was typed before the logger is touched: opening resets it,
    // and reading its settings may stop a running measurement
    choice.validate().map_err(rejected)?;

    let mut logger = Logger::open()?;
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
    let new = old.with_setup(&setup, logger::now_civil(&tz)).map_err(rejected)?;
    logger.write_config(&new)?;
    // Show what was written. Reading it back would stop the measurement that
    // has just started (vdl120: reading the settings stops a measurement).
    print_config(&new, &tz);
    Ok(())
}
