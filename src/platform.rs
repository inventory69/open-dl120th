//! What the desktop does differently on Linux and on Windows: where the
//! documents are, which font it uses, how other programs are started.

pub use imp::*;

#[cfg(not(windows))]
mod imp {
    use std::ffi::OsStr;
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// The documents folder as the desktop names it (`~/Dokumente` on a German system).
    pub fn documents_dir() -> Option<PathBuf> {
        let out = Command::new("xdg-user-dir").arg("DOCUMENTS").output().ok().filter(|out| out.status.success())?;
        Some(PathBuf::from(OsStr::from_bytes(out.stdout.strip_suffix(b"\n").unwrap_or(&out.stdout))))
    }

    /// The font KDE uses.
    pub fn font_file() -> Option<PathBuf> {
        let out = Command::new("fc-match").args(["-f", "%{file}", "Noto Sans:style=Regular"]).output().ok()?;
        Some(PathBuf::from(OsStr::from_bytes(&out.stdout)))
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

    /// The window could not be opened: a program started from the menu has no
    /// other place to say so than its error output, which `main` writes anyway.
    pub fn show_error(_text: &str) {}
}

#[cfg(windows)]
mod imp {
    use std::ffi::{OsStr, OsString};
    use std::io;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_Device_ID_ListW,
    };
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath, ShellExecuteW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL};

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
        let mut path = null_mut();
        // SAFETY: on success `path` is a NUL-terminated string; it is copied
        // and freed here, as the function asks for in either case.
        unsafe {
            let result = SHGetKnownFolderPath(&FOLDERID_Documents, 0, null_mut(), &mut path);
            let dir = (result >= 0).then(|| {
                let len = (0..).take_while(|&i| *path.add(i) != 0).count();
                PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(path, len)))
            });
            CoTaskMemFree(path.cast());
            dir
        }
    }

    /// The font Windows uses.
    pub fn font_file() -> Option<PathBuf> {
        Some(PathBuf::from(std::env::var_os("SystemRoot")?).join(r"Fonts\segoeui.ttf"))
    }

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

    /// The window could not be opened: say so in a message box, because the
    /// program started from the menu has no error output.
    pub fn show_error(text: &str) {
        let (text, title) = (wide(text), wide("Datenlogger"));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
    }
}
