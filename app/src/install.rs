//! Where the app lives: `%LOCALAPPDATA%\Programs\AuxPlayer\auxplayer.exe`.
//!
//! A release build started from anywhere else (a fresh download, say) copies itself there and
//! starts that copy, so Startup and updates refer to one place. Debug builds never install
//! themselves, unless AUX_INSTALL_DIR names a folder to try it in.

use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

use crate::update;

pub const EXE_NAME: &str = "auxplayer.exe";

fn install_dir() -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        return std::env::var_os("AUX_INSTALL_DIR").map(PathBuf::from);
    }
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs").join("AuxPlayer"))
}

/// The installed executable's path.
pub fn exe() -> Option<PathBuf> {
    install_dir().map(|d| d.join(EXE_NAME))
}

/// Whether this build installs itself and updates.
pub fn enabled() -> bool {
    install_dir().is_some()
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
        _ => false,
    }
}

/// True when this process is the installed copy (its exact path, not a folder that looks like it).
pub fn is_installed() -> bool {
    match (std::env::current_exe(), exe()) {
        (Ok(me), Some(target)) => same_path(&me, &target),
        _ => false,
    }
}

/// Copies this executable over the installed one. A running installed copy must have been asked
/// to quit first; if its file is still busy it is renamed aside, as an update does.
pub fn place_self() -> Result<PathBuf, String> {
    let failed = |what: &str| format!("Aux couldn't install itself ({what}).");
    let target = exe().ok_or_else(|| failed("no install folder"))?;
    let me = std::env::current_exe().map_err(|_| failed("can't read its own file"))?;
    let bytes = std::fs::read(&me).map_err(|_| failed("can't read its own file"))?;
    std::fs::create_dir_all(target.parent().unwrap_or(&target)).map_err(|_| failed("can't create its folder"))?;
    update::replace(&target, &bytes, update::Version::current()).map_err(|_| failed("can't write its file"))?;
    Ok(target)
}

/// The Start menu's Programs folder. Debug builds use AUX_START_MENU, never the real one.
fn start_menu_dir() -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        return std::env::var_os("AUX_START_MENU").map(PathBuf::from);
    }
    unsafe {
        use windows::Win32::UI::Shell::{FOLDERID_Programs, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
        let p = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None).ok()?;
        let dir = p.to_string().ok().map(PathBuf::from);
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        dir
    }
}

/// Puts "Aux" in the Start menu, pointing at the installed copy, so Windows search finds it and
/// it can be started again after Quit (the widget is otherwise the only way in). Made again at
/// the next start if it is removed. Needs COM initialised on this thread.
pub fn add_to_start_menu() {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let (Some(dir), Some(target)) = (start_menu_dir(), exe()) else { return };
    let link = dir.join("Aux.lnk");
    if link.exists() {
        return;
    }
    let _ = std::fs::create_dir_all(&dir);
    unsafe {
        let Ok(sl) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else { return };
        let _ = sl.SetPath(&HSTRING::from(target.as_os_str()));
        if let Some(folder) = target.parent() {
            let _ = sl.SetWorkingDirectory(&HSTRING::from(folder.as_os_str()));
        }
        let _ = sl.SetDescription(&HSTRING::from("Play your Spotify playlists from the taskbar"));
        if let Ok(file) = sl.cast::<IPersistFile>() {
            let _ = file.Save(&HSTRING::from(link.as_os_str()), true);
        }
    }
}

/// Removes what an earlier update or install left beside the installed copy.
pub fn clean_up() {
    if let Some(target) = exe() {
        let (new, old) = update::side_files(&target);
        let _ = std::fs::remove_file(new);
        // The copy that was replaced may take a moment to exit.
        for _ in 0..20 {
            if std::fs::remove_file(&old).is_ok() || !old.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

/// Waits up to `timeout` for process `pid` to exit. True once it has (or it can't be opened).
pub fn wait_for_exit(pid: u32, timeout: Duration) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let done = WaitForSingleObject(h, timeout.as_millis() as u32) == WAIT_OBJECT_0;
        let _ = CloseHandle(h);
        done
    }
}
