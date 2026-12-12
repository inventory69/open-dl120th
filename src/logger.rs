//! USB protocol of the Voltcraft DL-120TH temperature/humidity logger.
//!
//! Reverse engineered by the vdl120 project (public domain), with fixes from
//! its GitLab fork. Everything is little endian.
//!
//! Commands are 3 bytes: `[op, block, packets]`. Reading memory returns a
//! 3-byte header followed by `packets * 64` bytes from address `block * 4096`.
//! The configuration lives at block 0x10, the samples start at block 0.

use std::io::{self, Read, Write};
use std::time::Duration;

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
#[cfg(windows)]
use nusb::Endpoint;
use nusb::io::{EndpointRead, EndpointWrite};
use nusb::transfer::{Bulk, Direction, In, Out};
use nusb::{Interface, MaybeFuture};

pub const VENDOR_ID: u16 = 0x10c4;
/// Older units enumerate as 0x0003, newer ones as 0xea61 (Silabs USBXpress).
pub const PRODUCT_IDS: [u16; 2] = [0x0003, 0xea61];

pub const MAX_SAMPLES: u32 = 16_000;
/// The intervals the vendor software offered, in seconds, from 30 s up. Its
/// 2, 5 and 10 s are left out: with 2 or 10 s a unit took the first reading
/// and no further one, also with the LED blinking every 10 s.
pub const INTERVALS: [u32; 11] = [30, 60, 300, 600, 1800, 3600, 7200, 10_800, 21_600, 43_200, 86_400];
/// The LED blink interval every measurement is written with: the one proven on a
/// unit with 30 s, 60 s and 1800 s. The logger also takes 10 and 20 s.
const LED_SECS: u8 = 30;
const TIMEOUT: Duration = Duration::from_secs(5);
/// How long a logger may take to go on with an answer that was cut off.
#[cfg(windows)]
const DRAIN_TIMEOUT: Duration = Duration::from_millis(200);
pub const BLOCK: usize = 4096;
/// The configuration record is the first 64 bytes of this block.
pub const CONFIG_BLOCK: u8 = 0x10;

/// The 64-byte configuration record, kept raw so that bytes we do not
/// understand survive a read-modify-write unchanged.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Config {
    raw: [u8; 64],
}

impl Config {
    pub fn from_bytes(raw: [u8; 64]) -> Self {
        Self { raw }
    }
    pub fn as_bytes(&self) -> &[u8; 64] {
        &self.raw
    }

    fn u32_at(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.raw[at..at + 4].try_into().unwrap())
    }
    fn set_u32(&mut self, at: usize, v: u32) {
        self.raw[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn f32_at(&self, at: usize) -> f32 {
        f32::from_le_bytes(self.raw[at..at + 4].try_into().unwrap())
    }
    fn set_f32(&mut self, at: usize, v: f32) {
        self.raw[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    pub fn name(&self) -> String {
        let field = &self.raw[35..51];
        let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
        field[..end].iter().map(|&b| b as char).collect()
    }
    pub fn samples_configured(&self) -> u32 {
        self.u32_at(4)
    }
    pub fn samples_recorded(&self) -> u32 {
        self.u32_at(8)
    }
    pub fn interval_secs(&self) -> u32 {
        self.u32_at(12)
    }
    pub fn fahrenheit(&self) -> bool {
        self.raw[33] & 1 == 1
    }
    pub fn led_alarm(&self) -> bool {
        self.raw[34] & 0x80 != 0
    }
    pub fn led_interval_secs(&self) -> u8 {
        self.raw[34] & 0x1f
    }
    /// true: logging starts when the button on the logger is pressed.
    pub fn start_by_button(&self) -> bool {
        self.raw[51] == 1
    }
    pub fn temp_limits(&self) -> (f32, f32) {
        (self.f32_at(20), self.f32_at(24))
    }
    pub fn humidity_limits(&self) -> (f32, f32) {
        (self.f32_at(52), self.f32_at(56))
    }

    /// Wall-clock time the measurement was configured, as stored (local time).
    pub fn start_civil(&self) -> Option<DateTime> {
        let r = &self.raw;
        let year = i16::try_from(self.u32_at(16)).ok()?;
        DateTime::new(year, r[28] as i8, r[29] as i8, r[30] as i8, r[31] as i8, r[32] as i8, 0).ok()
    }

    /// Start of the measurement as an instant, reading the stored wall clock in `tz`.
    /// Started by button, the logger keeps the configuration time and stores the
    /// seconds until the button was pressed at offsets 0 and 60 (seen on a unit,
    /// as the Android app USB Dataloggerreader reads them); waiting for the
    /// button, both still hold 0xce and nothing is recorded.
    pub fn start(&self, tz: &TimeZone) -> Option<Timestamp> {
        let configured = self.start_civil()?.to_zoned_datetime(tz.clone()).ok()?.timestamp();
        let pressed = self.start_by_button() && self.samples_recorded() > 0 && self.u32_at(0) == self.u32_at(60);
        let delay = if pressed { self.u32_at(0) } else { 0 };
        configured.checked_add(SignedDuration::from_secs(delay.into())).ok()
    }

    /// A new configuration for `setup`, starting at wall-clock time `now`.
    /// Bytes outside the known fields are kept from `self`.
    pub fn with_setup(&self, setup: &Setup, now: DateTime) -> Result<Config, String> {
        setup.validate()?;
        let mut c = self.clone();
        c.set_u32(0, 0xce); // 0xce marks a config write, both at start and end
        c.set_u32(60, 0xce);
        c.set_u32(4, setup.samples);
        c.set_u32(8, 0);
        c.set_u32(12, setup.interval_secs);
        c.set_u32(16, now.year() as u32);
        c.raw[28..33].copy_from_slice(&[
            now.month() as u8,
            now.day() as u8,
            now.hour() as u8,
            now.minute() as u8,
            now.second() as u8,
        ]);
        c.set_f32(20, setup.temp_limits.0);
        c.set_f32(24, setup.temp_limits.1);
        c.set_f32(52, setup.humidity_limits.0);
        c.set_f32(56, setup.humidity_limits.1);
        c.raw[33] = (c.raw[33] & !1) | setup.fahrenheit as u8;
        // bits 0x60 have an unknown meaning: keep them
        c.raw[34] = (c.raw[34] & 0x60) | (setup.led_alarm as u8) << 7 | LED_SECS;
        c.raw[35..51].fill(0);
        c.raw[35..35 + setup.name.len()].copy_from_slice(setup.name.as_bytes());
        c.raw[51] = if setup.start_by_button { 1 } else { 2 };
        Ok(c)
    }
}

/// What the user can choose for a new measurement.
#[derive(Clone, Debug)]
pub struct Setup {
    pub name: String,
    pub samples: u32,
    pub interval_secs: u32,
    pub start_by_button: bool,
    pub fahrenheit: bool,
    pub temp_limits: (f32, f32),
    pub humidity_limits: (f32, f32),
    pub led_alarm: bool,
}

impl Default for Setup {
    /// vdl120's defaults; the name has to be chosen by the user.
    fn default() -> Self {
        Self {
            name: String::new(),
            samples: MAX_SAMPLES,
            interval_secs: 60,
            start_by_button: false,
            fahrenheit: false,
            temp_limits: (0.0, 40.0),
            humidity_limits: (35.0, 75.0),
            led_alarm: false,
        }
    }
}

impl Setup {
    /// The current settings of the logger, as a starting point for the next run.
    /// A field the logger holds no valid value for (blank or garbled record)
    /// gets the default, so that it cannot block the next start.
    pub fn from_config(c: &Config) -> Self {
        let mut s = Self {
            name: c.name(),
            samples: c.samples_configured(),
            interval_secs: c.interval_secs(),
            start_by_button: c.start_by_button(),
            fahrenheit: c.fahrenheit(),
            temp_limits: c.temp_limits(),
            humidity_limits: c.humidity_limits(),
            led_alarm: c.led_alarm(),
        };
        let d = Self::default();
        if !s.name_ok() {
            s.name = d.name;
        }
        if !s.samples_ok() {
            s.samples = d.samples;
        }
        if !s.interval_ok() {
            s.interval_secs = d.interval_secs;
        }
        if !s.temp_ok() {
            s.temp_limits = if s.fahrenheit { (32.0, 104.0) } else { d.temp_limits };
        }
        if !s.humidity_ok() {
            s.humidity_limits = d.humidity_limits;
        }
        s
    }

    fn name_ok(&self) -> bool {
        let n = self.name.len();
        (1..=16).contains(&n) && self.name.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
    }
    fn samples_ok(&self) -> bool {
        (1..=MAX_SAMPLES).contains(&self.samples)
    }
    fn interval_ok(&self) -> bool {
        INTERVALS.contains(&self.interval_secs)
    }
    fn temp_max(&self) -> f32 {
        if self.fahrenheit { 158.0 } else { 70.0 }
    }
    /// Whole numbers only: every other implementation writes just the upper
    /// half of the f32 (vdl120's lookup table), so only those are known to work.
    fn limits_ok((lo, hi): (f32, f32), max: f32) -> bool {
        let ok = |v: f32| v.fract() == 0.0 && v <= max;
        ok(lo) && ok(hi) && lo <= hi
    }
    fn temp_ok(&self) -> bool {
        self.temp_limits.0 >= -40.0 && Self::limits_ok(self.temp_limits, self.temp_max())
    }
    fn humidity_ok(&self) -> bool {
        self.humidity_limits.0 >= 0.0 && Self::limits_ok(self.humidity_limits, 100.0)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.name_ok() {
            return Err("name must be 1 to 16 plain ASCII characters".into());
        }
        if !self.samples_ok() {
            return Err(format!("number of samples must be 1 to {MAX_SAMPLES}"));
        }
        if !self.interval_ok() {
            let list: Vec<String> = INTERVALS.iter().map(u32::to_string).collect();
            return Err(format!("interval must be one of {} seconds", list.join(", ")));
        }
        if !self.temp_ok() {
            return Err(format!(
                "temperature limits must be whole numbers from -40 to {}, low <= high",
                self.temp_max()
            ));
        }
        if !self.humidity_ok() {
            return Err("humidity limits must be whole numbers from 0 to 100, low <= high".into());
        }
        Ok(())
    }
}

/// One reading. Values are in tenths, as the logger stores them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sample {
    pub time: Timestamp,
    pub temp_tenths: i16,
    pub humidity_tenths: i16,
}

impl Sample {
    pub fn temp(&self) -> f64 {
        self.temp_tenths as f64 / 10.0
    }
    pub fn humidity(&self) -> f64 {
        self.humidity_tenths as f64 / 10.0
    }
}

/// Decode raw sample memory (4 bytes per sample) into readings `interval` apart.
/// `None` if a time stamp would fall outside the range of `Timestamp`.
pub fn decode_samples(mem: &[u8], count: usize, start: Timestamp, interval_secs: u32) -> Option<Vec<Sample>> {
    mem.as_chunks::<4>()
        .0
        .iter()
        .take(count)
        .enumerate()
        .map(|(i, &[t0, t1, h0, h1])| {
            Some(Sample {
                time: start.checked_add(SignedDuration::from_secs(i as i64 * interval_secs as i64)).ok()?,
                temp_tenths: i16::from_le_bytes([t0, t1]),
                humidity_tenths: i16::from_le_bytes([h0, h1]),
            })
        })
        .collect()
}

fn invalid_data(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

/// An open connection to a logger. Commands go out through `P`'s `Write`
/// side, answers come back through its `Read` side: USB in real use, a fake
/// unit in tests.
pub struct Logger<P = Usb> {
    port: P,
}

/// The logger's two bulk endpoints.
pub struct Usb {
    rx: EndpointRead<Bulk>,
    tx: EndpointWrite<Bulk>,
    _interface: Interface,
}

/// What gets a logger stuck by a cut-off transfer to answer again without a
/// USB reset (proven on a unit): clear both endpoints, which frees one that
/// was sent another command meanwhile, then read the rest of the old answer.
#[cfg(windows)]
fn restart(
    mut ep_in: Endpoint<Bulk, In>,
    mut ep_out: Endpoint<Bulk, Out>,
) -> io::Result<(EndpointRead<Bulk>, EndpointWrite<Bulk>)> {
    ep_in.clear_halt().wait()?;
    ep_out.clear_halt().wait()?;
    let mut rx = ep_in.reader(64).with_read_timeout(DRAIN_TIMEOUT);
    // at most one answer: header and data, in packets of 64 bytes
    for _ in 0..1 + BLOCK / 64 {
        if rx.read(&mut [0; 64]).is_err() {
            break;
        }
    }
    Ok((rx, ep_out.writer(64)))
}

impl Read for Usb {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.rx.read(buf)
    }
}

impl Write for Usb {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.tx.write(buf)
    }
    /// Sends what is buffered as one transfer, without a zero-length packet.
    fn flush(&mut self) -> io::Result<()> {
        self.tx.flush()
    }
}

/// The first logger in the system's device list. Only the list is read, the
/// logger itself is not touched.
fn find() -> io::Result<nusb::DeviceInfo> {
    nusb::list_devices()
        .wait()?
        .find(|d| d.vendor_id() == VENDOR_ID && PRODUCT_IDS.contains(&d.product_id()))
        .ok_or_else(|| {
            #[cfg(windows)]
            if plugged_in() {
                let msg = "Windows has no driver for the logger; run the setup of open-dl120th again";
                return io::Error::new(io::ErrorKind::Unsupported, msg);
            }
            io::Error::new(io::ErrorKind::NotFound, "no DL-120TH logger found")
        })
}

/// Whether a logger is plugged in, without talking to it (that could stop a
/// running measurement).
pub fn plugged_in() -> bool {
    #[cfg(not(windows))]
    return find().is_ok();
    #[cfg(windows)]
    return PRODUCT_IDS.iter().any(|&id| crate::platform::usb_present(VENDOR_ID, id));
}

impl Logger {
    /// Open the first logger found. `ErrorKind::NotFound` if none is plugged in.
    pub fn open() -> io::Result<Logger> {
        // newer units are claimed by the cp210x serial driver on Linux
        let claim = |device: &nusb::Device| {
            device.detach_and_claim_interface(0).wait().map_err(|e| {
                // WinUSB lets only one program in and denies access to the next
                let denied = cfg!(windows) && e.os_error() == Some(5);
                if denied || e.kind() == nusb::ErrorKind::Busy {
                    return io::Error::new(io::ErrorKind::ResourceBusy, "the logger is in use by another program");
                }
                e.into()
            })
        };
        let device = find()?.open().wait()?;
        let interface = claim(&device)?;
        // A transfer cut off earlier (program closed while reading) leaves the
        // logger stuck until it is reset. Claim it first: a reset goes through
        // even when another program is reading, and would break its download.
        // Windows offers no reset; see `restart` for what is done there.
        #[cfg(not(windows))]
        let interface = {
            device.reset().wait()?;
            drop((interface, device));
            claim(&find()?.open().wait()?)?
        };

        // units differ in descriptor order, so pick the endpoints by direction
        let (mut ep_in, mut ep_out) = (None, None);
        for ep in interface.descriptor().into_iter().flat_map(|d| d.endpoints().collect::<Vec<_>>()) {
            match ep.direction() {
                Direction::In => ep_in = Some(ep.address()),
                Direction::Out => ep_out = Some(ep.address()),
            }
        }
        let missing = || io::Error::other("logger has unexpected USB endpoints");
        let ep_in = interface.endpoint::<Bulk, In>(ep_in.ok_or_else(missing)?)?;
        let ep_out = interface.endpoint::<Bulk, Out>(ep_out.ok_or_else(missing)?)?;
        #[cfg(not(windows))]
        let (rx, tx) = (ep_in.reader(64), ep_out.writer(64));
        #[cfg(windows)]
        let (rx, tx) = restart(ep_in, ep_out)?;
        let (rx, tx) = (rx.with_read_timeout(TIMEOUT), tx.with_write_timeout(TIMEOUT));
        Ok(Logger::new(Usb { rx, tx, _interface: interface }))
    }
}

impl<P: Read + Write> Logger<P> {
    pub fn new(port: P) -> Self {
        Self { port }
    }

    fn send(&mut self, msg: &[u8]) -> io::Result<()> {
        self.port.write_all(msg)?;
        self.port.flush()
    }

    fn read_memory(&mut self, block: u8, packets: u8, out: &mut [u8]) -> io::Result<()> {
        self.send(&[0x00, block, packets])?;
        // 02 xx yy; vdl120 guesses that xx yy is a status. The whole answer
        // must be read: a unit left with unread data hangs until a USB reset.
        let mut header = [0u8; 3];
        self.port.read_exact(&mut header)?;
        if header[0] != 0x02 {
            return Err(invalid_data(format!("logger answered {header:02x?} instead of a data header")));
        }
        self.port.read_exact(&mut out[..packets as usize * 64])
    }

    /// Ends a running measurement, even right after it was started (seen on a
    /// unit); being plugged in does not.
    pub fn read_config(&mut self) -> io::Result<Config> {
        let mut raw = [0u8; 64];
        self.read_memory(CONFIG_BLOCK, 1, &mut raw)?;
        Ok(Config::from_bytes(raw))
    }

    /// Read all recorded samples. `progress(done, total)` is called after each block.
    pub fn read_samples(
        &mut self,
        config: &Config,
        tz: &TimeZone,
        mut progress: impl FnMut(usize, usize),
    ) -> io::Result<Vec<Sample>> {
        let count = config.samples_recorded().min(MAX_SAMPLES) as usize;
        if count == 0 {
            return Ok(Vec::new());
        }
        let interval = config.interval_secs();
        if !(1..=86_400).contains(&interval) {
            return Err(invalid_data(format!("logger reports an interval of {interval} s")));
        }
        let start = config.start(tz).ok_or_else(|| invalid_data("logger has no valid start time".into()))?;
        let blocks = (count * 4).div_ceil(BLOCK);
        let mut mem = vec![0u8; blocks * BLOCK];
        for (b, chunk) in mem.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
            self.read_memory(b as u8, 0x40, chunk)?;
            progress(((b + 1) * BLOCK / 4).min(count), count);
        }
        decode_samples(&mem, count, start, interval)
            .ok_or_else(|| invalid_data("time stamps of the readings are out of range".into()))
    }

    /// Write a new configuration. This erases the recorded samples.
    pub fn write_config(&mut self, config: &Config) -> io::Result<()> {
        self.send(&[0x01, 0x40, 0x00])?;
        self.send(config.as_bytes())?;
        let mut ack = [0u8; 1];
        self.port.read_exact(&mut ack)?;
        if ack[0] != 0xff {
            return Err(io::Error::other(format!("logger rejected the configuration (code {:#04x})", ack[0])));
        }
        Ok(())
    }
}

/// Today's wall-clock time in `tz`, the way the logger wants it.
pub fn now_civil(tz: &TimeZone) -> DateTime {
    Timestamp::now().to_zoned_datetime(tz.clone()).datetime()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeLogger, Fault};
    use jiff::civil::date;

    /// A made-up config record in the layout the original software writes.
    fn sample_config() -> Config {
        let mut raw = [0u8; 64];
        raw[4..8].copy_from_slice(&4000u32.to_le_bytes());
        raw[8..12].copy_from_slice(&3u32.to_le_bytes());
        raw[12..16].copy_from_slice(&600u32.to_le_bytes());
        raw[16..20].copy_from_slice(&2024u32.to_le_bytes());
        raw[20..24].copy_from_slice(&(-10f32).to_le_bytes());
        raw[24..28].copy_from_slice(&35f32.to_le_bytes());
        raw[28..33].copy_from_slice(&[3, 5, 9, 15, 30]);
        raw[34] = 0x74; // unknown bits 0x60, LED every 20 s
        raw[35..43].copy_from_slice(b"Cellar 1");
        raw[51] = 1;
        raw[52..56].copy_from_slice(&20f32.to_le_bytes());
        raw[56..60].copy_from_slice(&80f32.to_le_bytes());
        Config::from_bytes(raw)
    }

    #[test]
    fn parses_fields() {
        let c = sample_config();
        assert_eq!(c.name(), "Cellar 1");
        assert_eq!((c.samples_configured(), c.samples_recorded(), c.interval_secs()), (4000, 3, 600));
        assert_eq!(c.start_civil(), Some(date(2024, 3, 5).at(9, 15, 30, 0)));
        assert_eq!((c.temp_limits(), c.humidity_limits()), ((-10.0, 35.0), (20.0, 80.0)));
        assert!(c.start_by_button() && !c.fahrenheit() && !c.led_alarm());
        assert_eq!(c.led_interval_secs(), 20);
        // vdl120's lookup table: 40 encodes as 0x4220 in the upper half
        assert_eq!(40f32.to_le_bytes()[2..], [0x20, 0x42]);
    }

    #[test]
    fn a_button_start_begins_when_the_button_was_pressed() {
        let start = |button: bool, delay: u32, recorded: u32| {
            let mut raw = *sample_config().as_bytes();
            raw[51] = if button { 1 } else { 2 };
            raw[0..4].copy_from_slice(&delay.to_le_bytes());
            raw[60..64].copy_from_slice(&delay.to_le_bytes());
            raw[8..12].copy_from_slice(&recorded.to_le_bytes());
            Config::from_bytes(raw).start(&TimeZone::UTC).unwrap()
        };
        let configured = start(false, 0, 3);
        let stored = date(2024, 3, 5).at(9, 15, 30, 0).to_zoned_datetime(TimeZone::UTC).unwrap().timestamp();
        assert_eq!(configured, stored);
        let late = |button, delay, recorded| (start(button, delay, recorded) - configured).as_secs();
        // pressed 90 s after configuration, also when that is 0xce = 206 s
        assert_eq!(late(true, 90, 1), 90);
        assert_eq!(late(true, 0xce, 1), 0xce);
        // still waiting for the button, or started immediately
        assert_eq!(late(true, 0xce, 0), 0);
        assert_eq!(late(false, 90, 1), 0);
    }

    #[test]
    fn setup_round_trips_and_keeps_unknown_bits() {
        let old = sample_config();
        let mut s = Setup::from_config(&old);
        s.name = "Living room".into();
        s.interval_secs = 60;
        s.led_alarm = true;
        s.start_by_button = false;
        let now = date(2026, 12, 9).at(10, 5, 0, 0);
        let new = old.with_setup(&s, now).unwrap();
        assert_eq!(new.name(), "Living room");
        assert_eq!((new.interval_secs(), new.samples_recorded()), (60, 0));
        assert_eq!(new.start_civil(), Some(now));
        assert!(new.led_alarm() && !new.start_by_button());
        assert_eq!(new.led_interval_secs(), 30, "LED every 20 s on the old record");
        assert_eq!(new.as_bytes()[34] & 0x60, 0x60, "unknown LED bits kept");
        assert_eq!(new.as_bytes()[0], 0xce);
        assert_eq!(new.as_bytes()[60], 0xce);
        assert_eq!(&new.as_bytes()[35 + 11..51], &[0; 5], "rest of the name zeroed");
    }

    #[test]
    fn rejects_bad_setup() {
        let mut s = Setup::from_config(&sample_config());
        s.name = "seventeen chars!!".into();
        assert!(s.validate().is_err());
        s.name = "ok".into();
        s.humidity_limits = (80.0, 20.0);
        assert!(s.validate().is_err());
        s.humidity_limits = (20.0, 80.0);
        s.samples = 16_001;
        assert!(s.validate().is_err());
        s.samples = 100;
        s.interval_secs = 1; // never offered by the vendor software
        assert!(s.validate().is_err());
        s.interval_secs = 10; // offered, but a unit records only the first reading
        assert!(s.validate().is_err());
        s.interval_secs = 30;
        s.temp_limits = (f32::NAN, 30.0);
        assert!(s.validate().is_err());
        s.temp_limits = (0.0, 22.5);
        assert!(s.validate().unwrap_err().contains("whole numbers"));
        s.temp_limits = (-41.0, 30.0);
        assert!(s.validate().is_err());
        s.temp_limits = (0.0, 30.0);
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn garbled_config_falls_back_to_defaults() {
        // blank record: zero interval and samples
        let s = Setup { name: "Test".into(), ..Setup::from_config(&Config::from_bytes([0; 64])) };
        assert_eq!(s.validate(), Ok(()));
        assert_eq!((s.samples, s.interval_secs), (MAX_SAMPLES, 60));
        // an interval no longer offered
        let mut raw = *sample_config().as_bytes();
        raw[12..16].copy_from_slice(&10u32.to_le_bytes());
        assert_eq!(Setup::from_config(&Config::from_bytes(raw)).interval_secs, 60);
        // erased flash: NaN limits, Fahrenheit bit set
        let s = Setup { name: "Test".into(), ..Setup::from_config(&Config::from_bytes([0xff; 64])) };
        assert_eq!(s.validate(), Ok(()));
        assert_eq!((s.temp_limits, s.humidity_limits), ((32.0, 104.0), (35.0, 75.0)));
        assert_eq!(Setup::from_config(&Config::from_bytes([0xff; 64])).name, "");
        // NaN limits in Celsius
        let mut raw = [0xff; 64];
        raw[33] = 0;
        assert_eq!(Setup::from_config(&Config::from_bytes(raw)).temp_limits, (0.0, 40.0));
    }

    #[test]
    fn decodes_samples_across_dst() {
        // Central European rules, spelled out so the test needs no tz database
        let tz = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        // 26 Oct 2024 23:30 CEST, clocks go back at 03:00 the next morning
        let start = date(2024, 10, 26).at(23, 30, 0, 0).to_zoned_datetime(tz.clone()).unwrap().timestamp();
        let mem = [0xe6, 0x00, 0xc2, 0x01, 0xfb, 0xff, 0xe8, 0x03];
        let s = decode_samples(&mem, 2, start, 4 * 3600).unwrap();
        assert_eq!((s[0].temp(), s[0].humidity()), (23.0, 45.0));
        assert_eq!((s[1].temp(), s[1].humidity()), (-0.5, 100.0));
        // four real hours later is 02:30 winter time, not 03:30
        assert_eq!(s[1].time.to_zoned_datetime(tz).datetime(), date(2024, 10, 27).at(2, 30, 0, 0));
    }

    #[test]
    fn decode_rejects_time_stamps_out_of_range() {
        assert_eq!(decode_samples(&[0; 8], 2, Timestamp::MAX, 1), None);
    }

    /// `sample_config` with `n` made-up readings recorded.
    fn recorded(n: u32) -> (Config, Vec<(i16, i16)>) {
        let mut raw = *sample_config().as_bytes();
        raw[8..12].copy_from_slice(&n.to_le_bytes());
        let samples = (0..n as i16).map(|i| (i % 700 - 200, i % 1001)).collect();
        (Config::from_bytes(raw), samples)
    }

    #[test]
    fn reads_config() {
        let mut fake = FakeLogger::new(&sample_config(), &[]);
        assert_eq!(Logger::new(&mut fake).read_config().unwrap(), sample_config());
        assert_eq!(fake.received, [[0x00, 0x10, 0x01]]);
    }

    #[test]
    fn reads_all_samples_in_whole_blocks() {
        let (config, samples) = recorded(MAX_SAMPLES);
        let mut fake = FakeLogger::new(&config, &samples);
        let mut logger = Logger::new(&mut fake);
        let mut progress = Vec::new();
        let read = logger.read_samples(&config, &TimeZone::UTC, |done, total| progress.push((done, total))).unwrap();
        // the unit still answers, so the last block, only partly used, was read in full
        assert_eq!(logger.read_config().unwrap(), config);

        assert!(read.iter().map(|s| (s.temp_tenths, s.humidity_tenths)).eq(samples));
        let start = config.start(&TimeZone::UTC).unwrap();
        assert_eq!(read[15_999].time, start + SignedDuration::from_secs(15_999 * 600));
        let blocks: Vec<Vec<u8>> = (0..16).map(|b| vec![0x00, b, 0x40]).collect();
        assert_eq!(fake.received[..16], blocks);
        assert_eq!(progress.len(), 16);
        assert_eq!((progress[0], progress[15]), ((1024, 16_000), (16_000, 16_000)));
    }

    #[test]
    fn reads_nothing_when_nothing_is_recorded() {
        // a fresh unit may hold no valid start time either
        let mut raw = *recorded(0).0.as_bytes();
        raw[28] = 0;
        let config = Config::from_bytes(raw);
        let mut fake = FakeLogger::new(&config, &[]);
        assert!(Logger::new(&mut fake).read_samples(&config, &TimeZone::UTC, |_, _| {}).unwrap().is_empty());
        assert!(fake.received.is_empty());
    }

    #[test]
    fn refuses_readings_it_cannot_time_stamp() {
        // interval 0, an interval of more than a day, a year jiff cannot hold
        for (at, value) in [(12, 0u32), (12, 86_401), (16, 70_000)] {
            let (config, samples) = recorded(5);
            let mut raw = *config.as_bytes();
            raw[at..at + 4].copy_from_slice(&value.to_le_bytes());
            let config = Config::from_bytes(raw);
            let mut fake = FakeLogger::new(&config, &samples);
            let err = Logger::new(&mut fake).read_samples(&config, &TimeZone::UTC, |_, _| {}).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData, "{err}");
            assert!(fake.received.is_empty(), "fails before the download");
        }
    }

    #[test]
    fn refuses_time_stamps_past_the_year_9999() {
        let (config, samples) = recorded(5);
        let mut raw = *config.as_bytes();
        raw[12..16].copy_from_slice(&86_400u32.to_le_bytes());
        raw[16..20].copy_from_slice(&9999u32.to_le_bytes());
        raw[28..33].copy_from_slice(&[12, 30, 0, 0, 0]);
        let config = Config::from_bytes(raw);
        let mut fake = FakeLogger::new(&config, &samples);
        let err = Logger::new(&mut fake).read_samples(&config, &TimeZone::UTC, |_, _| {}).unwrap_err();
        assert!(err.to_string().contains("out of range"), "{err}");
    }

    #[test]
    fn writes_config_and_checks_the_answer() {
        let old = sample_config();
        let setup = Setup { name: "New".into(), ..Setup::from_config(&old) };
        let new = old.with_setup(&setup, date(2026, 1, 2).at(3, 4, 5, 0)).unwrap();
        let mut fake = FakeLogger::new(&old, &[]);
        Logger::new(&mut fake).write_config(&new).unwrap();
        assert_eq!(fake.received, [&[0x01, 0x40, 0x00][..], new.as_bytes()]);
        assert_eq!(fake.config(), new);

        let mut fake = FakeLogger::new(&old, &[]);
        fake.fault = Some(Fault::RejectWrite(0x00));
        let err = Logger::new(&mut fake).write_config(&new).unwrap_err();
        assert!(err.to_string().contains("rejected the configuration (code 0x00)"), "{err}");

        fake.fault = Some(Fault::Disconnected);
        assert_eq!(Logger::new(&mut fake).write_config(&new).unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
    }

    #[test]
    fn a_cut_off_download_leaves_the_unit_stuck_until_a_reset() {
        let (config, samples) = recorded(MAX_SAMPLES);
        let mut fake = FakeLogger::new(&config, &samples);
        // the unit goes quiet in the middle of the second block
        fake.fault = Some(Fault::SilentAfter(2 * (3 + BLOCK) - 1000));
        let mut blocks_done = 0;
        let err = Logger::new(&mut fake).read_samples(&config, &TimeZone::UTC, |_, _| blocks_done += 1).unwrap_err();
        assert_eq!((err.kind(), blocks_done), (io::ErrorKind::TimedOut, 1));

        fake.fault = None;
        assert_eq!(Logger::new(&mut fake).read_config().unwrap_err().kind(), io::ErrorKind::TimedOut);
        fake.reset(); // what Logger::open does to a real unit
        assert_eq!(Logger::new(&mut fake).read_config().unwrap(), config);
    }

    #[test]
    fn reports_broken_answers() {
        let cases = [
            (Fault::SilentAfter(2), io::ErrorKind::TimedOut), // header cut short
            (Fault::SilentAfter(3 + 10), io::ErrorKind::TimedOut), // record cut short
            (Fault::AllFf, io::ErrorKind::InvalidData),
            (Fault::Stall, io::ErrorKind::ConnectionReset),
            (Fault::Disconnected, io::ErrorKind::ConnectionAborted),
        ];
        for (fault, kind) in cases {
            let mut fake = FakeLogger::new(&sample_config(), &[]);
            fake.fault = Some(fault);
            let err = Logger::new(&mut fake).read_config().unwrap_err();
            assert_eq!(err.kind(), kind, "{fault:?}: {err}");
        }
    }
}
