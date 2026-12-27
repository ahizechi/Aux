//! Media keys (play/pause, next, previous, stop) from any keyboard, including keys a keyboard's
//! own software maps to them. A low-level keyboard hook sees them system-wide; while Aux is
//! signed in it takes them (so they don't also reach another player) and posts them to the main
//! window, a held one once. The hook does nothing else with keystrokes and returns at once for
//! every other key.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static TARGET: AtomicIsize = AtomicIsize::new(0);
static MSG: AtomicIsize = AtomicIsize::new(0);
static LIVE: AtomicBool = AtomicBool::new(false);
/// The media key held down (0 for none) and when Windows last reported it down, in its milliseconds.
static HELD: AtomicU32 = AtomicU32::new(0);
static HELD_AT: AtomicU32 = AtomicU32::new(0);
/// A held key repeats after at most a second and then faster. A later press is a new one, even if
/// the release before it was never seen.
const REPEAT_WITHIN: u32 = 1100;

/// Installs the hook on this thread (it needs this thread's message loop). Key presses arrive at
/// `hwnd` as `msg` with the virtual-key code in wParam.
pub fn install(hwnd: HWND, msg: u32) -> Option<HHOOK> {
    TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
    MSG.store(msg as isize, Ordering::Relaxed);
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(module.into()), 0).ok()
    }
}

/// Whether Aux takes the media keys now (signed in to Spotify).
pub fn set_live(on: bool) {
    LIVE.store(on, Ordering::Relaxed);
}

pub fn is_media(vk: u32) -> bool {
    vk == VK_MEDIA_PLAY_PAUSE.0 as u32 || vk == VK_MEDIA_NEXT_TRACK.0 as u32 || vk == VK_MEDIA_PREV_TRACK.0 as u32 || vk == VK_MEDIA_STOP.0 as u32
}

/// Whether this is a held key's repeat rather than a press.
fn repeated(vk: u32, time: u32) -> bool {
    let same = HELD.swap(vk, Ordering::Relaxed) == vk;
    let before = HELD_AT.swap(time, Ordering::Relaxed);
    same && time.wrapping_sub(before) < REPEAT_WITHIN
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && LIVE.load(Ordering::Relaxed) {
        let k = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        if is_media(k.vkCode) {
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if !down {
                HELD.store(0, Ordering::Relaxed);
            } else if !repeated(k.vkCode, k.time) {
                let hwnd = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
                let _ = PostMessageW(Some(hwnd), MSG.load(Ordering::Relaxed) as u32, WPARAM(k.vkCode as usize), LPARAM(0));
            }
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}
