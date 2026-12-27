//! What Aux keeps between runs: the Spotify refresh token in Windows Credential Manager
//! (encrypted by Windows for the signed-in user, kept on this PC), a few settings and the last
//! playlist played under HKCU\Software\Aux, and the Start-with-Windows entry. Nothing else is written by the app;
//! the web view keeps its own profile folder (see engine.rs).

use windows::core::{w, HSTRING, PWSTR};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
};
use windows::Win32::System::Registry::*;

const TARGET: &str = "Aux/SpotifyRefreshToken";
const KEY: &str = r"Software\Aux";

/// Debug builds only: AUX_PROFILE=<name> gives a copy its own registry key, sign-in, data folder,
/// Startup entry and single-instance lock, so it runs as a new user beside the installed copy. "" otherwise.
pub fn profile_suffix() -> String {
    if !cfg!(debug_assertions) {
        return String::new();
    }
    match std::env::var("AUX_PROFILE") {
        Ok(p) if !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()) => format!("-{p}"),
        _ => String::new(),
    }
}

fn reg_key() -> HSTRING {
    HSTRING::from(format!("{KEY}{}", profile_suffix()))
}

fn target() -> HSTRING {
    HSTRING::from(format!("{TARGET}{}", profile_suffix()))
}
fn run_name() -> HSTRING {
    HSTRING::from(format!("Aux{}", profile_suffix()))
}
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn refresh_token() -> Option<String> {
    read_token(&target())
}

fn read_token(target: &HSTRING) -> Option<String> {
    unsafe {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        CredReadW(target, CRED_TYPE_GENERIC, None, &mut p).ok()?;
        let c = &*p;
        let words = std::slice::from_raw_parts(c.CredentialBlob as *const u16, c.CredentialBlobSize as usize / 2);
        let token = String::from_utf16(words).ok();
        std::ptr::write_bytes(c.CredentialBlob, 0, c.CredentialBlobSize as usize);
        CredFree(p as *const _);
        token.filter(|t| !t.is_empty())
    }
}

pub fn set_refresh_token(token: Option<&str>) {
    let target = target();
    unsafe {
        match token {
            Some(t) => {
                let mut blob: Vec<u16> = t.encode_utf16().collect();
                let user = w!("Spotify");
                let c = CREDENTIALW {
                    Flags: CRED_FLAGS(0),
                    Type: CRED_TYPE_GENERIC,
                    TargetName: PWSTR(target.as_ptr() as *mut u16),
                    Comment: PWSTR::null(),
                    LastWritten: FILETIME::default(),
                    CredentialBlobSize: (blob.len() * 2) as u32,
                    CredentialBlob: blob.as_mut_ptr() as *mut u8,
                    Persist: CRED_PERSIST_LOCAL_MACHINE,
                    AttributeCount: 0,
                    Attributes: std::ptr::null_mut(),
                    TargetAlias: PWSTR::null(),
                    UserName: PWSTR(user.0 as *mut u16),
                };
                let _ = CredWriteW(&c, 0);
                for v in blob.iter_mut() {
                    std::ptr::write_volatile(v, 0);
                }
            }
            None => {
                let _ = CredDeleteW(&target, CRED_TYPE_GENERIC, None);
            }
        }
    }
}

pub fn get_u32(name: &str, default: u32) -> u32 {
    let mut v = 0u32;
    let mut len = 4u32;
    let ok = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &reg_key(), &HSTRING::from(name), RRF_RT_REG_DWORD, None,
            Some(&mut v as *mut u32 as *mut _), Some(&mut len))
        .is_ok()
    };
    if ok { v } else { default }
}

pub fn set_u32(name: &str, v: u32) {
    unsafe {
        let mut key = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, &reg_key(), None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None,
            &mut key, None).is_ok()
        {
            let bytes = v.to_le_bytes();
            let _ = RegSetValueExW(key, &HSTRING::from(name), None, REG_DWORD, Some(&bytes));
            let _ = RegCloseKey(key);
        }
    }
}

fn get_str(name: &str) -> String {
    let mut len = 0u32;
    unsafe {
        let _ = RegGetValueW(HKEY_CURRENT_USER, &reg_key(), &HSTRING::from(name), RRF_RT_REG_SZ, None, None, Some(&mut len));
    }
    let mut buf = vec![0u16; len as usize / 2 + 1];
    let mut len = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &reg_key(), &HSTRING::from(name), RRF_RT_REG_SZ, None,
            Some(buf.as_mut_ptr() as *mut _), Some(&mut len))
        .is_ok()
    };
    if ok { String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]) } else { String::new() }
}

fn set_str(name: &str, v: &str) {
    unsafe {
        let mut key = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, &reg_key(), None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None,
            &mut key, None).is_ok()
        {
            let w: Vec<u16> = v.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2);
            let _ = RegSetValueExW(key, &HSTRING::from(name), None, REG_SZ, Some(bytes));
            let _ = RegCloseKey(key);
        }
    }
}

/// Playlist ids, kept as one value with spaces between (Spotify's ids have none).
pub fn list(name: &str) -> Vec<String> {
    get_str(name).split_whitespace().map(String::from).collect()
}

pub fn set_list(name: &str, ids: &[String]) {
    set_str(name, &ids.join(" "));
}

/// The display whose taskbar the widget was dragged to (band.rs), empty for the main one.
pub fn band_display() -> String {
    get_str("BandDisplay")
}

pub fn set_band_display(display: &str) {
    set_str("BandDisplay", display);
}

/// The Client ID of the person's own Spotify developer app ("" until the setup page has one).
pub fn client_id() -> String {
    get_str("ClientId")
}

pub fn set_client_id(id: &str) {
    set_str("ClientId", id);
}

pub fn delete_value(name: &str) {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &reg_key(), None, KEY_SET_VALUE, &mut key).is_ok() {
            let _ = RegDeleteValueW(key, &HSTRING::from(name));
            let _ = RegCloseKey(key);
        }
    }
}

/// The playlist played last and the song it was on, so the taskbar widget can start it again
/// when nothing is playing. Kept under the app's key; forgotten on sign-out.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct LastPlayed {
    pub uri: String,
    pub name: String,
    pub img: String,
    pub track: String,
}

const LAST: [&str; 4] = ["LastPlaylist", "LastName", "LastImage", "LastTrack"];

impl LastPlayed {
    pub fn load() -> Option<LastPlayed> {
        let [uri, name, img, track] = LAST.map(get_str);
        (!uri.is_empty() && !name.is_empty()).then_some(LastPlayed { uri, name, img, track })
    }

    pub fn save(&self) {
        for (k, v) in LAST.iter().zip([&self.uri, &self.name, &self.img, &self.track]) {
            set_str(k, v);
        }
    }

    pub fn forget() {
        for k in LAST {
            delete_value(k);
        }
    }
}

/// HKCU DWORD outside the app's key (Windows' theme settings).
pub fn system_u32(path: &str, name: &str) -> Option<u32> {
    let mut v = 0u32;
    let mut len = 4u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_DWORD, None,
            Some(&mut v as *mut u32 as *mut _), Some(&mut len))
        .is_ok()
        .then_some(v)
    }
}

/// Whether Windows shows a light taskbar.
pub fn taskbar_light() -> bool {
    system_u32(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "SystemUsesLightTheme").unwrap_or(0) != 0
}

/// Whether Windows' transparency effects are on (Settings, Accessibility, Visual effects).
pub fn transparency_on() -> bool {
    system_u32(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "EnableTransparency").unwrap_or(1) != 0
}

/// The theme chosen in Settings: 0 as Windows' taskbar, 1 light, 2 dark.
pub fn theme() -> u8 {
    get_u32("Theme", 0).min(2) as u8
}

/// Whether that choice means dark now.
pub fn dark(theme: u8) -> bool {
    match theme {
        1 => false,
        2 => true,
        _ => !taskbar_light(),
    }
}

fn exe_command() -> String {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    format!("\"{exe}\"")
}

pub fn starts_with_windows() -> bool {
    let mut buf = [0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), &run_name(), RRF_RT_REG_SZ, None,
            Some(buf.as_mut_ptr() as *mut _), Some(&mut len))
        .is_ok()
    };
    ok && String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]).eq_ignore_ascii_case(&exe_command())
}

/// When Startup is on but points at another copy of Aux (one that installed itself from a
/// download), points it at this one.
pub fn repoint_start_with_windows() {
    let set = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), &run_name(), RRF_RT_REG_SZ, None, None, None).is_ok()
    };
    if set && !starts_with_windows() {
        set_start_with_windows(true);
    }
}

pub fn set_start_with_windows(on: bool) {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(RUN), None, KEY_SET_VALUE, &mut key).is_err() {
            return;
        }
        if on {
            let v: Vec<u16> = exe_command().encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
            let _ = RegSetValueExW(key, &run_name(), None, REG_SZ, Some(bytes));
        } else {
            let _ = RegDeleteValueW(key, &run_name());
        }
        let _ = RegCloseKey(key);
    }
}

/// %LOCALAPPDATA%\AuxPlayer, for the web view's profile and the crash log. Not "Aux": that is
/// a reserved device name, which older Windows and many tools refuse as a folder.
pub fn data_dir() -> std::path::PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(format!("AuxPlayer{}", profile_suffix()))
}
