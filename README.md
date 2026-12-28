# open-dl120th

A free program for the **Voltcraft DL-120TH** USB temperature and humidity data logger, for Linux and Windows. The
vendor software came on a CD for Windows 98 to Vista and is no longer offered; this replaces it. The command is
`dl120th`; in the menu and the window title the program is called "Data Logger" ("Datenlogger" on a German system).

Status: works on Linux and Windows, tested with one logger. A window (German or English) and a command line read the
logger's settings and all readings and start a new measurement; the window shows temperature and humidity as charts.

![The window with a week of readings from a living room: heating, airing and cooking](docs/window.png)

## Install

The [latest release](https://github.com/inventory69/open-dl120th/releases/latest) has packages for Debian, Ubuntu,
Linux Mint, Fedora, openSUSE and Arch Linux, an archive for other Linux distributions (all x86_64), and a setup for
Windows.

### Linux

The packages hold the program, the udev rule that lets the logged-in user read the logger without `sudo`, the menu
entry and the icon:

```sh
sudo apt install ./open-dl120th_*_amd64.deb                        # Debian 12, Ubuntu 22.04, Linux Mint 21 or newer
sudo dnf install ./open-dl120th-*.x86_64.rpm                       # Fedora 43 or newer
sudo zypper in --allow-unsigned-rpm ./open-dl120th-*.x86_64.rpm    # openSUSE Leap 16 or Tumbleweed
sudo pacman -U open-dl120th-*.pkg.tar.zst                          # Arch Linux
```

On any other distribution with glibc 2.35 or newer and systemd, the archive holds the same files for `/usr/local`; the
second command removes them again:

```sh
sudo tar -xzf open-dl120th-*-linux-x86_64.tar.gz -C /usr/local
tar -tzf open-dl120th-*-linux-x86_64.tar.gz | sudo xargs -I{} rm /usr/local/{}
```

Plug the logger in again afterwards, so that the udev rule applies to it.

### Windows

For Windows 10 and 11, 64-bit, on Intel and AMD processors. The setup installs the program, its entry "Data Logger"
("Datenlogger" on a German Windows) in the start menu and the driver package for the logger, also over an earlier
version, and can be removed in the Windows settings; the saved measurements stay. The setup speaks the language of
Windows, German or English.

The setup and the program are not signed, so Windows can get in the way:

- "Windows protected your PC" (SmartScreen) when the setup starts: click "More info", then "Run anyway".
- Smart App Control (Windows 11; Windows Security, "App & browser control"), if it is on, can stop the program. The
  setup then says so and installs nothing. Trying again a few minutes later can help; there is
  [no exception for a single program](https://support.microsoft.com/windows/smart-app-control-faq-285ea03d-fa88-4d56-882e-6698afdb7003).
- Controlled folder access (Windows Security, "Ransomware protection"), if it is on, keeps the program from saving
  measurements until `C:\Program Files\dl120th\open-dl120th.exe` is allowed there.

The driver package (`packaging/windows/dl120th.inf`) holds no code: it assigns the logger to WinUSB, the driver Windows
brings along, on every USB port. Windows accepts only signed packages, so `driver.ps1` signs it on the spot with a
certificate that is deleted again, with its key, as soon as the package is installed. No other tool (Zadig) is needed.

There are two programs in `C:\Program Files\dl120th`: `open-dl120th.exe` opens the window, `dl120th.exe` is the
command line. The license texts are there too.

### From source

The scripts build the packages of the last commit: `packaging/deb.sh` the Debian package and the archive in a
Debian 12 container (needs Docker; runs the tests) into `target/deb/`, `packaging/rpm.sh` in a Leap 16 container
(needs Docker; the build itself runs offline from vendored crates and runs the tests) into `target/rpm/x86_64/`,
`cd packaging/arch && makepkg` next to the `PKGBUILD` (needs `base-devel`; runs the tests), and
`packaging/windows/build.sh` in a container (needs Docker) into `target/windows/`.

Elsewhere, `cargo install --path . --locked` (Rust 1.95 or newer) puts the program into `~/.cargo/bin`, which has to
be in the `PATH` for the menu entry. The menu entry, its icon and the udev rule are then installed by hand, and the
logger plugged in again:

```sh
install -Dm644 packaging/dl120th.desktop ~/.local/share/applications/dl120th.desktop
install -Dm644 packaging/dl120th.svg ~/.local/share/icons/hicolor/scalable/apps/dl120th.svg
sudo install -m 644 packaging/70-dl120th.rules /etc/udev/rules.d/
sudo udevadm control --reload
```

## Window

`dl120th` without arguments opens the window, written for people who do not use a terminal. It speaks German on a
German system and English elsewhere: on Linux the first of `LANGUAGE`, `LC_ALL`, `LC_MESSAGES` and `LANG` that is
set decides, on Windows the display language. Numbers and dates follow the language (`21,5` and `Mi 9.12.2026`, or
`21.5` and `Wed 9 Dec 2026`).

- **Fetch readings** reads all readings and saves them as CSV in the folder `Data Logger`
  (`Datenlogger` on a German system; if one of the two exists already, that one) inside the documents folder, named
  after the measurement and its start time. Reading the same readings again saves no second copy; a file is never
  overwritten. Afterwards the window says that the measurement has ended (unless the memory was full or held no
  readings). If the logger holds only its first reading, it names the cause: an interval under 30 s (which the vendor
  software could set), or else a measurement read before or a flat battery.
- **Start a new measurement** asks for a name, the interval (with how long the memory lasts),
  immediate or button start, and whether the alarm light flashes outside limits. It reads and saves the readings on
  the logger first, with the file on the disk before the logger is erased, and starts nothing if that fails. Once
  started, both buttons stay locked until the logger is unplugged, so that no click reads the new measurement and so
  ends it.
- **Saved measurements** lists the saved CSV files. Temperature and humidity are shown as
  two charts that zoom and pan together (mouse wheel, drag), with the reading under the pointer and the lowest, mean
  and highest value of what is visible. The humidity chart also marks airing and moisture and counts the time above
  70 and 80 % (see [What the readings tell](#what-the-readings-tell)). A measurement can be opened in LibreOffice Calc,
  and its charts saved as a PNG next to its CSV file, as they are shown (dark in the dark theme).
- **Appearance** (bottom left) chooses light, dark or **Automatic**, which follows the
  desktop: on Linux through the XDG desktop portal, also when the desktop switches while the window is open; on
  Windows from the system's setting. The choice is kept in `~/.config/dl120th/theme` (`$XDG_CONFIG_HOME` if set), on
  Windows in `%APPDATA%\dl120th\theme`. Both themes use Noto Sans on Linux (without it, the
  font that fontconfig gives instead) and Segoe UI on Windows, at a large size.
- The window reads the logger only when a button is pressed, never just because it is plugged in, because reading
  ends a running measurement. Afterwards it says to unplug the logger, which runs its battery down on USB.
- Without a time zone set on the computer the window reads and starts nothing, since every time would be wrong.

## What the readings tell

The window derives from temperature and relative humidity what a reading alone does not show. All of it is
looking back at a measurement: the logger shows nothing while it measures, and reading it ends the measurement.

- **Water in the air** (g/m³) and the **dew point**, from temperature and humidity with the Magnus formula
  (coefficients of the WMO guide), in the tooltip of every reading. Unlike relative humidity, the water in the air
  does not change when a room is only heated or cools down; it changes when water comes in or goes out.
- **aired?** (green, pointing down): the water in the air fell by 0.5 g/m³ or more within 30 minutes, which
  mostly means a window was open. In an empty room the largest such change in a week was 0.07 g/m³.
- **moisture came in** (purple, pointing up): it rose by 0.5 g/m³ or more within 30 minutes.
  Within 6 hours after an airing a rise only counts above the level before the airing; otherwise it is just the air
  coming back.
- Both compare each reading with the one 30 minutes before it, and a run of such readings is marked once. With an
  interval over 30 minutes nothing is marked, and the window says so.
- **above 70 %** and **above 80 %**: how long the visible readings were above that relative
  humidity, with the limits of the German Umweltbundesamt's guide on mould (2024): 70 to 80 % at a surface over a
  longer time is enough for mould to grow, from 80 % many species grow.
- **Advice**: if a measurement covers a week or more and water came in at least five times without airing within
  two hours after it, and a third of those times fall within an hour of the same hour of the day, the window names
  that hour and advises airing for 5 to 10 minutes then (as the Umweltbundesamt advises after cooking or showering).

Sources: Umweltbundesamt, *Leitfaden zur Vorbeugung, Erfassung und Sanierung von Schimmelbefall in Gebäuden*
(April 2024) and its page *Wie lüfte ich richtig?*; DIN 4108-2 for the reference room (20 °C, 50 %).

## Command line

```sh
dl120th info                  # settings of the plugged-in logger, with the raw 64-byte record; ends a measurement
dl120th read [FILE]           # all readings as CSV (time with UTC offset, temperature, humidity)
dl120th start NAME INTERVAL_SECS SAMPLES [--button] [--force]
                              # start a new measurement; ERASES the readings on the logger
```

- `read` without a file writes the CSV to standard output. It never overwrites a file; it refuses a name that already
  exists.
- `start` checks its arguments before it touches the logger. The interval is one of the values the vendor software
  offered from 30 s up: 30, 60, 300, 600, 1800, 3600, 7200, 10800, 21600, 43200 or 86400 seconds. Alarm limits are
  kept from the logger (or set to defaults if the logger holds none, or limits that are not whole numbers); the LED
  blinks every 30 s. If the logger still holds readings, `start` refuses until you save them with `read` and add
  `--force`. It prints the configuration it wrote instead of reading it back, which would end the measurement.
- Only one program can use the logger at a time; a second one reports that it is in use.
- The CSV files of `read` and of the window are the same format, so the window lists files saved with `read` too.

## Protocol

All values are little endian. Commands are three bytes `[op, block, packets]`:

| Command | Meaning | Answer |
|---|---|---|
| `00 BB PP` | read `PP` packets of 64 bytes from address `BB * 4096` | header `02 xx yy`, then the data |
| `00 10 01` | read the configuration (address `0x10000`) | header `02 xx yy`, 64 bytes; `xx yy` (u16) = bytes of readings stored |
| `01 40 00` + 64 bytes | write the configuration | 1 byte, `0xff` = accepted |

Samples are 4 bytes each, from address 0: temperature and relative humidity as `i16` in tenths. The time of each
sample is the start time plus `n * interval`. The stored start time is the local wall-clock time of the computer
that configured the logger; started by button, the measurement begins the seconds at offset 0 later.

Configuration record (64 bytes):

| Offset | Type | Field |
|---|---|---|
| 0 | u32 | `0xce` when writing; once the measurement runs, the logger sets the seconds from configuration to button press (0 when started immediately) |
| 4 | u32 | samples to record (max 16000) |
| 8 | u32 | samples recorded |
| 12 | u32 | interval in seconds |
| 16 | u32 | year of the start time |
| 20, 24 | f32 | temperature alarm low, high (whole numbers: the only values other implementations write) |
| 28..32 | u8 × 5 | month, day, hour, minute, second of the start time |
| 33 | u8 | bit 0: Fahrenheit |
| 34 | u8 | `0x80` LED alarm, `0x1f` LED blink interval (10, 20, 30 s), `0x60` unknown (kept) |
| 35 | 16 bytes | name, NUL-padded |
| 51 | u8 | 1 = start by button, 2 = start immediately |
| 52, 56 | f32 | humidity alarm low, high |
| 60 | u32 | same as offset 0 |

Pitfalls found on a real unit:

- Units list their two bulk endpoints in different orders; pick them by direction.
- A transfer cut off half-way (program closed while reading) leaves the logger stuck until a USB reset, so the
  program resets the logger every time it connects. WinUSB offers no reset; on Windows the program clears the
  halt on both endpoints and reads the rest of the old answer, which does the same.
- The vendor request `0x02` that the vdl120 fork sends after connecting puts some units into a state where every
  read returns `0xff`. It is not sent.
- The logger stores a written record byte for byte; only offsets 0, 8 and 60 are then kept by the logger itself.
  Memory is not erased: readings past the count are left over from earlier measurements.
- A measurement takes its first reading when it starts (at once, even on USB, or when the button is pressed), then
  one per interval, also while the logger is plugged in. With an interval under 30 s (2 and 10 s tried, the LED
  blinking every 30 or 10 s) it takes no reading after the first one, although the LED goes on blinking.
- Reading the configuration ends a running measurement, even right after the start; being plugged in does not.
- Started by button, the logger keeps the configuration time at offsets 16 and 28..32 and stores the seconds until
  the press at offsets 0 and 60, as the Android app USB Dataloggerreader reads them. The stored seconds were
  multiples of 15 (45, 90 and 14175 s seen), a few seconds more than the time to the press noted by hand, so the
  time stamps of such a measurement may be up to 15 s late.
- The logger measures from its battery. With a flat battery it still answers over USB and accepts a configuration,
  but does not measure once unplugged (vendor manual: no LED at the start, or the red LED every 60 s), and a
  measurement still waiting for its button is lost when it is unplugged.

## Limits

- The window always records the full 16,000 readings in °C. Other counts and °F are for `dl120th start`.
- Intervals under 30 s are left out (see the pitfalls above), and the LED always blinks every 30 s, the setting
  proven to measure. 5 s, and the LED every 10 or 20 s at intervals of 30 s or more, were never tried.
- If the old readings cannot be read or saved, the window starts no new measurement. `dl120th start --force` can
  still start one, without saving.
- The window lists only CSV files in the format `dl120th` writes; other files in the folder are left alone.
- The window speaks German and English; every other language gets English.
- Airing shows only while the air outside is drier than inside, so mostly in the heating season; in summer few
  airings are marked. Airing for a few minutes can fall between two readings 30 minutes apart; 10 minutes catch
  more of them, with the memory full after 111 days. The marks name no cause: water coming in can be cooking, a
  shower, washing, people or, in summer, damp air from outside. Heating is not marked.
- The time above 70 and 80 % is of the air at the logger. A cold wall or a corner is damper than the room air,
  so the time is a lower bound for the wall. The sensor's humidity is accurate to ±3 % (vendor manual).
- The window does not forecast: it knows neither the weather nor the air outside. The alarm LED with humidity
  limits, which could tell when to air while measuring, has not been tried on a unit.
- On Linux, "Automatic" needs a desktop portal that reports the colour scheme (KDE and GNOME do); without one the
  window is light.
- On a computer whose graphics card has no DirectX 12 driver (a virtual machine, for example) Windows draws the window
  on the processor: everything works, but zooming and moving the charts is sluggish.
- Writing a configuration is proven on one unit. No vendor software exists any more to repair a logger, so the
  record `start` writes was cross-checked against other implementations: it is the same as
  [patrabu/dl120th](https://github.com/patrabu/dl120th) writes, and the same as the Android app
  [USB Dataloggerreader](https://codeberg.org/kollo/USBDataloggerreader-Android) writes except the unknown LED bits
  `0x60`, which `start` keeps from the logger.
- Tested with one logger, USB ID `10c4:0003` (`10c4:ea61` is recognised but untested), on Linux and on a German
  Windows 11. On a German Windows 10 it was tested with a simulated logger; Windows in other languages is untested.
- Windows on ARM processors is not supported: the driver package is for Intel and AMD only, and the setup stops there.
- The packages for Debian, Ubuntu, Linux Mint, Fedora and openSUSE Leap and the archive were installed and the window
  opened in containers; a logger was only read on openSUSE Tumbleweed, Arch Linux and Windows.
- The logger stores the start time as local wall-clock time without a UTC offset. A measurement started in the hour
  that repeats when the clocks go back is read as the earlier of the two hours, so its time stamps are one hour early.
  The record holds nothing that tells the two apart.

## Development

```sh
cargo fmt --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --locked
```

The same with `--target x86_64-pc-windows-gnu` (needs MinGW) builds and checks for Windows; `cargo test --no-run` with
that target leaves a test program to run on a Windows computer.

The tests need no logger: the protocol, every command and the window run against an in-memory fake unit
(`src/fake.rs`) that answers like a real one and can time out, stall, disappear, return `0xff`, reject a
configuration or hang after a transfer that was cut off. Only the USB code itself (`Logger::open`) needs a real unit.
The window tests use [egui_kittest](https://crates.io/crates/egui_kittest) through the accessibility tree, without a
GPU; they check behaviour, not pixels. A test checks the contrast of both colour palettes instead: every text colour
reaches 4.5 : 1 on the surfaces it is used on, lines and marks 3 : 1.

`THIRD-PARTY-LICENSES.txt` is written by `packaging/licenses.sh` (needs
[cargo-about](https://github.com/EmbarkStudios/cargo-about) and `jq`) for the crates Cargo builds on Linux and
Windows. After any change to the dependencies a test fails until the script has run again.

## License

Licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT), at your
option. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work
by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or
conditions.

The program is built from Rust crates under their own licenses (MIT, Apache-2.0 and others), and the window carries
fonts under the SIL Open Font License and the Ubuntu Font Licence. Their texts are in
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), which every package installs.

## Credits

The protocol was reverse engineered by [vdl120](https://sourceforge.net/projects/vdl120/) (public domain), with
fixes from its [GitLab fork](https://gitlab.com/roeles/vdl120) for reading more than 2048 samples.
