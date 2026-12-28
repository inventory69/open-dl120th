//! What the desktop does differently on Linux and on Windows: where the
//! documents and settings are, which font and style it uses, how other
//! programs are started.

pub use imp::*;

#[cfg(not(windows))]
mod imp {
    use std::ffi::OsStr;
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use eframe::egui::Theme;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::OwnedValue;

    /// The documents folder as the desktop names it (`~/Dokumente` on a German system).
    pub fn documents_dir() -> Option<PathBuf> {
        let out = Command::new("xdg-user-dir").arg("DOCUMENTS").output().ok().filter(|out| out.status.success())?;
        Some(PathBuf::from(OsStr::from_bytes(out.stdout.strip_suffix(b"\n").unwrap_or(&out.stdout))))
    }

    /// Where programs keep their settings.
    pub fn config_dir() -> Option<PathBuf> {
        let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|dir| dir.is_absolute());
        xdg.or_else(|| std::env::home_dir().map(|home| home.join(".config")))
    }

    /// Whether the desktop speaks German.
    pub fn german() -> bool {
        german_in(|name| std::env::var(name).ok())
    }

    /// The first language the desktop asks for (`LANGUAGE`, a list), else the
    /// locale of messages, as gettext reads them.
    fn german_in(var: impl Fn(&str) -> Option<String>) -> bool {
        ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|name| var(name).filter(|value| !value.is_empty()))
            .is_some_and(|value| value.starts_with("de"))
    }

    /// The font KDE uses, in its regular or semibold weight.
    pub fn font_file(semibold: bool) -> Option<PathBuf> {
        let style = if semibold { "Noto Sans:style=SemiBold" } else { "Noto Sans:style=Regular" };
        let out = Command::new("fc-match").args(["-f", "%{file}", style]).output().ok()?;
        Some(PathBuf::from(OsStr::from_bytes(&out.stdout)))
    }

    /// Follow the desktop's light or dark style, which winit does not report on
    /// Linux: `changed` gets it from the XDG desktop portal (KDE, GNOME), once
    /// and on every change; `None` is no preference, or no portal.
    pub fn watch_style(changed: impl Fn(Option<Theme>) + Send + 'static) {
        // on a thread: the portal may first have to be started
        std::thread::spawn(move || {
            let key = ("org.freedesktop.appearance", "color-scheme");
            let signals = Connection::session()
                .and_then(|bus| {
                    let portal = Proxy::new(
                        &bus,
                        "org.freedesktop.portal.Desktop",
                        "/org/freedesktop/portal/desktop",
                        "org.freedesktop.portal.Settings",
                    )?;
                    let signals = portal.receive_signal_with_args("SettingChanged", &[(0, key.0), (1, key.1)])?;
                    // not its successor `ReadOne`, which Debian 12 and Ubuntu 22.04 do not have
                    if let Ok(value) = portal.call("Read", &key) {
                        changed(style(value));
                    }
                    Ok(signals)
                })
                .ok();
            for message in signals.into_iter().flatten() {
                if let Ok((_, _, value)) = message.body().deserialize::<(String, String, OwnedValue)>() {
                    changed(style(value));
                }
            }
        });
    }

    /// The portal's `color-scheme`: 1 prefers dark, 2 prefers light, 0 neither.
    /// `Read` wraps it in a second variant, which `downcast_ref` looks into.
    fn style(value: OwnedValue) -> Option<Theme> {
        match value.downcast_ref::<u32>() {
            Ok(1) => Some(Theme::Dark),
            Ok(2) => Some(Theme::Light),
            _ => None,
        }
    }

    pub fn open_folder(dir: &Path) -> io::Result<()> {
        launch(Command::new("xdg-open").arg(dir))
    }

    pub fn open_in_calc(csv: &Path, import: &str) -> io::Result<()> {
        launch(Command::new("libreoffice").args(["--calc", import]).arg(csv))
    }

    /// Start a program and let it run on its own.
    fn launch(command: &mut Command) -> io::Result<()> {
        let mut child = command.spawn()?;
        // collect it when it exits, or it stays in the process table until we do
        std::thread::spawn(move || child.wait());
        Ok(())
    }

    /// What to add when a file cannot be saved; the error says enough.
    pub fn save_hint(_error: &io::Error) -> &'static str {
        ""
    }

    /// The window could not be opened: a program started from the menu has no
    /// other place to say so than its error output, which `main` writes anyway.
    pub fn show_error(_text: &str) {}

    #[cfg(test)]
    mod tests {
        use zbus::zvariant::Value;

        use super::*;

        #[test]
        fn the_portal_names_the_style() {
            assert_eq!(style(OwnedValue::from(1u32)), Some(Theme::Dark));
            assert_eq!(style(OwnedValue::from(2u32)), Some(Theme::Light));
            assert_eq!(style(OwnedValue::from(0u32)), None);
            assert_eq!(style(OwnedValue::from(7u32)), None);
            assert_eq!(style(OwnedValue::from(true)), None);
            let wrapped = Value::Value(Box::new(Value::U32(1)));
            assert_eq!(style(OwnedValue::try_from(wrapped).unwrap()), Some(Theme::Dark));
        }

        #[test]
        fn german_is_read_like_gettext_does() {
            let with = |vars: &[(&str, &str)]| {
                german_in(|name| vars.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()))
            };
            assert!(with(&[("LANG", "de_DE.UTF-8")]));
            assert!(with(&[("LANG", "de_AT.UTF-8")]));
            assert!(!with(&[("LANG", "en_US.UTF-8")]));
            assert!(!with(&[]), "nothing set: English");
            // KDE's language setting comes first, and an empty one counts as unset
            assert!(!with(&[("LANGUAGE", "en_GB:de"), ("LANG", "de_DE.UTF-8")]));
            assert!(with(&[("LANGUAGE", ""), ("LC_MESSAGES", "de_CH.UTF-8"), ("LANG", "en_US.UTF-8")]));
            assert!(!with(&[("LC_ALL", "C"), ("LANG", "de_DE.UTF-8")]));
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::{OsStr, OsString};
    use std::io;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::ptr::{null, null_mut};

    use eframe::egui::Theme;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_Device_ID_ListW,
    };
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::System::SystemServices::LANG_GERMAN;
    use windows_sys::Win32::UI::Shell::{
        FOLDERID_Documents, FOLDERID_RoamingAppData, SHGetKnownFolderPath, ShellExecuteW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL};
    use windows_sys::core::GUID;

    fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain([0]).collect()
    }

    /// Whether a USB device is plugged in, even one Windows has no driver for.
    /// `nusb` leaves those out, and asks every device on every call.
    pub fn usb_present(vendor: u16, product: u16) -> bool {
        let filter = wide(format!(r"USB\VID_{vendor:04X}&PID_{product:04X}"));
        let mut ids = [0u16; 1024];
        let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
        // SAFETY: the filter is NUL-terminated and the length is that of the
        // buffer, which stays empty when there is no such device.
        unsafe { CM_Get_Device_ID_ListW(filter.as_ptr(), ids.as_mut_ptr(), ids.len() as u32, flags) };
        ids[0] != 0
    }

    /// The documents folder, wherever it was moved to (OneDrive does that).
    pub fn documents_dir() -> Option<PathBuf> {
        known_folder(&FOLDERID_Documents)
    }

    /// Where programs keep their settings: `AppData\Roaming`.
    pub fn config_dir() -> Option<PathBuf> {
        known_folder(&FOLDERID_RoamingAppData)
    }

    fn known_folder(id: &GUID) -> Option<PathBuf> {
        let mut path = null_mut();
        // SAFETY: on success `path` is a NUL-terminated string; it is copied
        // and freed here, as the function asks for in either case.
        unsafe {
            let result = SHGetKnownFolderPath(id, 0, null_mut(), &mut path);
            let dir = (result >= 0).then(|| {
                let len = (0..).take_while(|&i| *path.add(i) != 0).count();
                PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(path, len)))
            });
            CoTaskMemFree(path.cast());
            dir
        }
    }

    /// Whether Windows speaks German, in any country.
    pub fn german() -> bool {
        // SAFETY: takes nothing and only returns a number.
        let id = unsafe { GetUserDefaultUILanguage() };
        u32::from(id) & 0x3ff == LANG_GERMAN
    }

    /// The font Windows uses, in its regular or semibold weight.
    pub fn font_file(semibold: bool) -> Option<PathBuf> {
        let file = if semibold { r"Fonts\seguisb.ttf" } else { r"Fonts\segoeui.ttf" };
        Some(PathBuf::from(std::env::var_os("SystemRoot")?).join(file))
    }

    /// Windows reports its light or dark style through winit itself.
    pub fn watch_style(_changed: impl Fn(Option<Theme>) + Send + 'static) {}

    pub fn open_folder(dir: &Path) -> io::Result<()> {
        shell_open(dir.as_os_str(), None)
    }

    /// LibreOffice is not in the `PATH` on Windows, but registered for the shell.
    pub fn open_in_calc(csv: &Path, import: &str) -> io::Result<()> {
        let mut parameters = OsString::from(format!("--calc {import} \""));
        parameters.push(csv); // a Windows path holds no quotes
        parameters.push("\"");
        shell_open(OsStr::new("soffice.exe"), Some(&parameters))
    }

    /// Open a folder or start a program the way the Explorer does.
    fn shell_open(file: &OsStr, parameters: Option<&OsStr>) -> io::Result<()> {
        let (verb, file, parameters) = (wide("open"), wide(file), parameters.map(wide));
        // SAFETY: all strings are NUL-terminated and outlive the call.
        let result = unsafe {
            let parameters = parameters.as_ref().map_or(null(), |p| p.as_ptr());
            ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), parameters, null(), SW_SHOWNORMAL)
        };
        // "greater than 32" is how it reports success
        if result as usize > 32 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    /// What to add when a file cannot be saved. Windows' controlled folder access
    /// keeps unknown programs from writing to the documents and only says "file
    /// not found" (or "access denied").
    pub fn save_hint(error: &io::Error) -> &'static str {
        match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied => crate::lang::pick(
                "\nVermutlich schützt Windows den Ordner. Bitte das Programm in „Windows-Sicherheit“ unter \
                 „Ransomware-Schutz“ zulassen.",
                "\nWindows probably protects the folder. Please allow the program in Windows Security under \
                 “Ransomware protection”.",
            ),
            _ => "",
        }
    }

    /// The window could not be opened, or crashed: say so in a message box,
    /// because the program started from the menu has no error output.
    pub fn show_error(text: &str) {
        let (text, title) = (wide(text), wide(crate::lang::pick("Datenlogger", "Data Logger")));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
    }
}
