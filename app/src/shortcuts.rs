//! The user's own keyboard shortcuts for play or pause, next, previous and the volume, which work in
//! any program while Aux is signed in. None is set until the user picks one. They are Windows hot
//! keys (RegisterHotKey), not part of the media keys' keyboard hook: Windows does the matching, so
//! Aux sees no other key press, and it says when another program already has the keys.

use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::{keys, store};

/// What each shortcut does, in the order they are listed. A shortcut's place here is also its
/// hot key's id.
pub const NAMES: [&str; 5] = ["Play or pause", "Next", "Previous", "Volume up", "Volume down"];
pub const PLAY: usize = 0;
pub const NEXT: usize = 1;
pub const PREVIOUS: usize = 2;
pub const VOLUME_UP: usize = 3;
pub const VOLUME_DOWN: usize = 4;
const VALUES: [&str; 5] = ["ShortcutPlay", "ShortcutNext", "ShortcutPrevious", "ShortcutVolumeUp", "ShortcutVolumeDown"];

const NOT_ENOUGH: &str = "Use Ctrl, Alt or Win with another key, or one of F1 to F24 by itself.";
const F12_TAKEN: &str = "Windows keeps F12 for itself. Add Ctrl, Alt or Win.";

/// A key and the modifiers held with it, stored as one number: MOD_ bits, then the virtual key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Combo {
    mods: u8,
    vk: u8,
}

impl Combo {
    /// A stored number, unless it is nothing Aux would have stored.
    pub fn from_number(n: u32) -> Option<Combo> {
        let c = Combo { mods: (n >> 8) as u8, vk: n as u8 };
        (n <= 0xFFFF && c.mods <= 0xF && c.problem().is_none()).then_some(c)
    }

    fn number(self) -> u32 {
        u32::from(self.mods) << 8 | u32::from(self.vk)
    }

    /// Why it can't be a shortcut, if it can't.
    fn problem(self) -> Option<&'static str> {
        let vk = VIRTUAL_KEY(self.vk.into());
        // Mouse buttons, locks, what input methods and scripts send in place of a key, and the media
        // keys, which have their own setting.
        let not_a_key = matches!(self.vk, 0..=6 | 0xFF) || is_modifier(vk) || matches!(vk, VK_CAPITAL | VK_NUMLOCK | VK_SCROLL | VK_PROCESSKEY | VK_PACKET) || keys::is_media(vk.0.into());
        let held = self.mods & (MOD_CONTROL | MOD_ALT | MOD_WIN).0 as u8 != 0;
        if !not_a_key && !held && vk == VK_F12 {
            return Some(F12_TAKEN);
        }
        // Shift alone isn't enough: typing would set it off.
        (not_a_key || !held && !(VK_F1.0..=VK_F24.0).contains(&vk.0)).then_some(NOT_ENOUGH)
    }

    /// Its name in words, with the key as the keyboard's layout calls it.
    pub fn name(self) -> String {
        let mut keys = mod_names(self.mods);
        keys.push(key_name(VIRTUAL_KEY(self.vk.into())));
        keys.join("+")
    }

    /// Each of its keys as its cap is labelled: short, as all of them have to fit one row.
    fn caps(self) -> Vec<String> {
        let vk = VIRTUAL_KEY(self.vk.into());
        let mut keys = mod_names(self.mods);
        keys.push(match vk {
            VK_LEFT => "\u{2190}".into(),
            VK_UP => "\u{2191}".into(),
            VK_RIGHT => "\u{2192}".into(),
            VK_DOWN => "\u{2193}".into(),
            VK_PRIOR => "PgUp".into(),
            VK_NEXT => "PgDn".into(),
            _ => key_name(vk),
        });
        keys
    }
}

/// The names of MOD_ bits, in the order Windows writes them.
fn mod_names(mods: u8) -> Vec<String> {
    let all = [(MOD_CONTROL, "Ctrl"), (MOD_ALT, "Alt"), (MOD_SHIFT, "Shift"), (MOD_WIN, "Win")];
    all.iter().filter(|(bit, _)| mods & bit.0 as u8 != 0).map(|(_, name)| name.to_string()).collect()
}

fn is_modifier(vk: VIRTUAL_KEY) -> bool {
    matches!(vk, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN | VK_LSHIFT | VK_RSHIFT | VK_LCONTROL | VK_RCONTROL | VK_LMENU | VK_RMENU)
}

fn key_name(vk: VIRTUAL_KEY) -> String {
    // Layouts have no names for F13 and up.
    if (VK_F1.0..=VK_F24.0).contains(&vk.0) {
        return format!("F{}", vk.0 - VK_F1.0 + 1);
    }
    let mut buf = [0u16; 64];
    let len = unsafe {
        let code = MapVirtualKeyW(vk.0.into(), MAPVK_VK_TO_VSC_EX);
        // Windows leaves out that these are not the number pad's keys, which have the same codes.
        let apart = matches!(vk, VK_PRIOR | VK_NEXT | VK_END | VK_HOME | VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN | VK_INSERT | VK_DELETE | VK_DIVIDE);
        let extended = apart || code >> 8 == 0xE0;
        GetKeyNameTextW(((code & 0xFF) << 16 | u32::from(extended) << 24) as i32, &mut buf)
    };
    if len > 0 { String::from_utf16_lossy(&buf[..len as usize]) } else { format!("Key {}", vk.0) }
}

/// The modifiers held down now, as MOD_ bits.
fn mods_held() -> u8 {
    let down = |vk: VIRTUAL_KEY| unsafe { GetKeyState(vk.0.into()) } < 0;
    let held = [(MOD_ALT, down(VK_MENU)), (MOD_CONTROL, down(VK_CONTROL)), (MOD_SHIFT, down(VK_SHIFT)), (MOD_WIN, down(VK_LWIN) || down(VK_RWIN))];
    held.iter().filter(|h| h.1).map(|h| h.0 .0 as u8).sum()
}

#[derive(Clone, Copy, Default)]
struct Slot {
    combo: Option<Combo>,
    /// Windows has it as Aux's hot key now.
    live: bool,
    /// Windows wouldn't have it when last asked. It stays saved, and is asked for again.
    refused: bool,
}

#[derive(Default)]
pub struct Shortcuts {
    slots: [Slot; NAMES.len()],
    /// The one waiting for its keys to be pressed.
    recording: Option<usize>,
    /// The modifiers held so far for it (MOD_ bits), which its row shows.
    held: u8,
    /// Why the keys just pressed weren't taken.
    error: Option<String>,
    /// The key that ended the recording: still held down, it repeats.
    last: VIRTUAL_KEY,
}

impl Shortcuts {
    pub fn load() -> Shortcuts {
        let slots = VALUES.map(|v| Slot { combo: Combo::from_number(store::get_u32(v, 0)), ..Default::default() });
        Shortcuts { slots, ..Default::default() }
    }

    /// Gives Windows the hot keys, or takes them back when not `on` (signed out) and while one is being
    /// recorded, so that pressing one records it. Those Windows refused before are tried again.
    pub fn sync(&mut self, hwnd: HWND, on: bool) {
        let active = on && self.recording.is_none();
        for (i, s) in self.slots.iter_mut().enumerate() {
            if s.live && !active {
                s.release(hwnd, i);
            } else if let Some(c) = s.combo.filter(|_| active && !s.live) {
                s.live = register(hwnd, i, c).is_ok();
                s.refused = !s.live;
            }
            s.refused &= on;
        }
    }

    pub fn recording(&self) -> bool {
        self.recording.is_some()
    }

    /// Waits for the keys of shortcut `i`. Sync after this and after `stop`.
    pub fn record(&mut self, i: usize) {
        self.recording = Some(i);
        self.held = 0;
        self.error = None;
    }

    pub fn stop(&mut self) {
        self.recording = None;
        self.error = None;
    }

    /// A key pressed in the flyout. True when it was for the recording, so it does nothing else. Keys
    /// that can't be used are said to be so, and it goes on waiting; the shortcut before stays saved
    /// until there are new ones.
    pub fn key(&mut self, hwnd: HWND, vk: VIRTUAL_KEY, repeat: bool) -> bool {
        let Some(i) = self.recording else {
            let held = repeat && vk == self.last;
            if !held {
                self.last = VIRTUAL_KEY(0);
            }
            return held;
        };
        self.held = mods_held();
        // (Repeats also come from the Enter or Space that started this.)
        if repeat || is_modifier(vk) {
            return true;
        }
        let combo = Combo { mods: mods_held(), vk: vk.0 as u8 };
        let new = match vk {
            VK_ESCAPE if combo.mods == 0 => self.slots[i].combo,
            VK_BACK | VK_DELETE if combo.mods == 0 => None,
            _ => {
                self.error = self.refusal(hwnd, i, combo);
                if self.error.is_some() {
                    return true;
                }
                Some(combo)
            }
        };
        self.set(i, new);
        self.last = vk;
        true
    }

    /// Leaves shortcut `i`, the one being recorded, without keys.
    pub fn clear(&mut self, i: usize) {
        self.set(i, None);
    }

    fn set(&mut self, i: usize, new: Option<Combo>) {
        if new != self.slots[i].combo {
            store::set_u32(VALUES[i], new.map_or(0, Combo::number));
            self.slots[i] = Slot { combo: new, ..Default::default() };
        }
        self.stop();
    }

    /// A key was let go. True when that changes what the row being recorded shows.
    pub fn released(&mut self) -> bool {
        let now = if self.recording() { mods_held() } else { 0 };
        let before = std::mem::replace(&mut self.held, now);
        before != self.held
    }

    /// Why shortcut `i` can't be `combo`: Windows is asked too, by taking it for a moment.
    fn refusal(&self, hwnd: HWND, i: usize, combo: Combo) -> Option<String> {
        if let Some(problem) = combo.problem() {
            return Some(problem.into());
        }
        if let Some(j) = (0..NAMES.len()).find(|&j| j != i && self.slots[j].combo == Some(combo)) {
            return Some(format!("{} already uses {}.", NAMES[j], combo.name()));
        }
        match register(hwnd, i, combo) {
            Ok(()) => {
                unregister(hwnd, i);
                None
            }
            Err(e) if e.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() => Some(format!("Another program is using {}.", combo.name())),
            Err(_) => Some(format!("Windows won\u{2019}t let Aux use {}.", combo.name())),
        }
    }

    /// Which shortcut a WM_HOTKEY is for. None when it was on its way as that shortcut changed.
    pub fn pressed(&self, id: usize, keys: u32) -> Option<usize> {
        let s = self.slots.get(id).filter(|s| s.live)?;
        let c = s.combo?;
        (keys & 0xF == c.mods.into() && keys >> 16 == c.vk.into()).then_some(id)
    }

    /// What shortcut `i` is, in words, for its row.
    pub fn shown(&self, i: usize) -> String {
        match self.slots[i].combo {
            _ if self.waiting(i) && self.held != 0 => mod_names(self.held).join("+") + "+\u{2026}",
            _ if self.waiting(i) => "Press keys".into(),
            Some(c) => c.name(),
            None => "None".into(),
        }
    }

    /// The keys to draw for shortcut `i`: its own, or those held so far while it is recorded.
    pub fn caps(&self, i: usize) -> Vec<String> {
        if self.waiting(i) { mod_names(self.held) } else { self.slots[i].combo.map_or(Vec::new(), Combo::caps) }
    }

    pub fn is_set(&self, i: usize) -> bool {
        self.slots[i].combo.is_some()
    }

    pub fn waiting(&self, i: usize) -> bool {
        self.recording == Some(i)
    }

    pub fn refused(&self, i: usize) -> bool {
        self.slots[i].refused && !self.waiting(i)
    }

    /// The line under the shortcuts, and whether it says something is wrong.
    pub fn note(&self) -> (String, bool) {
        if let Some(e) = &self.error {
            return (e.clone(), true);
        }
        if let Some(i) = self.recording {
            let how = if self.is_set(i) { "Backspace clears it and Esc cancels." } else { "Esc cancels." };
            // Windows gives keys another program has to that program alone: Aux isn't told.
            return (format!("{how} If nothing happens, another program is using those keys."), false);
        }
        let refused: Vec<&str> = (0..NAMES.len()).filter(|&i| self.refused(i)).map(|i| NAMES[i]).collect();
        if !refused.is_empty() {
            return (format!("Another program is using the keys for {}.", refused.join(" and ").to_lowercase()), true);
        }
        ("These work in any program while Aux is signed in. Choose one to change it.".into(), false)
    }

    /// Debug builds' `--preview`: a shortcut that is set, and whether Windows refused it.
    #[cfg(debug_assertions)]
    pub fn sample(&mut self, i: usize, number: u32, refused: bool) {
        self.slots[i] = Slot { combo: Combo::from_number(number), refused, ..Default::default() };
    }

    #[cfg(debug_assertions)]
    pub fn sample_recording(&mut self, held: u8, error: Option<&str>) {
        self.held = held;
        self.error = error.map(Into::into);
    }
}

impl Slot {
    fn release(&mut self, hwnd: HWND, i: usize) {
        unregister(hwnd, i);
        self.live = false;
    }
}

fn register(hwnd: HWND, i: usize, c: Combo) -> windows::core::Result<()> {
    // Held down, only the volume goes on changing.
    let once = if matches!(i, VOLUME_UP | VOLUME_DOWN) { HOT_KEY_MODIFIERS(0) } else { MOD_NOREPEAT };
    unsafe { RegisterHotKey(Some(hwnd), i as i32, HOT_KEY_MODIFIERS(c.mods.into()) | once, c.vk.into()) }
}

fn unregister(hwnd: HWND, i: usize) {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), i as i32);
    }
}
