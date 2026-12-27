//! The text being typed in the search box. Places in it are counted in UTF-16 units, as Windows'
//! messages, the clipboard and the text layout count them.

use std::ops::Range;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Globalization::{FoldStringW, MAP_COMPOSITE};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;

/// The longest text it takes.
const LIMIT: usize = 100;

#[derive(Default)]
pub struct Field {
    text: Vec<u16>,
    /// Where typing goes.
    caret: usize,
    /// The selection's other end: the caret's own place when nothing is selected.
    anchor: usize,
}

fn space(unit: u16) -> bool {
    matches!(unit, 0x20 | 0xA0 | 0x3000)
}

impl Field {
    pub fn units(&self) -> &[u16] {
        &self.text
    }

    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn selected(&self) -> &[u16] {
        &self.text[self.selection()]
    }

    /// Moves the caret, selecting what it passes when `select`.
    pub fn go(&mut self, to: usize, select: bool) {
        self.caret = to.min(self.text.len());
        if !select {
            self.anchor = self.caret;
        }
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    /// Puts `new` in place of the selection, as one line and as much of it as fits.
    pub fn insert(&mut self, new: &[u16]) {
        let at = self.selection();
        let room = LIMIT - (self.text.len() - at.len());
        let mut new: Vec<u16> = new
            .iter()
            .map(|&u| if matches!(u, 0x09 | 0x0A | 0x2028 | 0x2029) { 0x20 } else { u })
            .filter(|&u| u >= 0x20 && !(0x7F..0xA0).contains(&u))
            .take(room)
            .collect();
        // Not half of a character that takes two units.
        if new.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
            new.pop();
        }
        let end = at.start + new.len();
        self.text.splice(at, new);
        self.go(end, false);
    }

    /// Deletes the selection, or without one from the caret to `to`.
    pub fn delete(&mut self, to: usize) {
        if self.selection().is_empty() {
            self.go(to, true);
        }
        let at = self.selection();
        let start = at.start;
        self.text.drain(at);
        self.go(start, false);
    }

    /// The start of the word before the caret, or of the one after it.
    pub fn word(&self, back: bool) -> usize {
        let t = &self.text;
        let mut i = self.caret;
        if back {
            while i > 0 && space(t[i - 1]) {
                i -= 1;
            }
            while i > 0 && !space(t[i - 1]) {
                i -= 1;
            }
        } else {
            while i < t.len() && !space(t[i]) {
                i += 1;
            }
            while i < t.len() && space(t[i]) {
                i += 1;
            }
        }
        i
    }
}

/// Text as it is compared in a search: small letters without their accents, and plain apostrophes.
pub fn plain(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    // Splits each accented letter into the letter and its accents.
    let mut split = vec![0u16; wide.len() * 4];
    let n = unsafe { FoldStringW(MAP_COMPOSITE, &wide, Some(&mut split)) };
    let split = if n > 0 { &split[..n as usize] } else { &wide[..] };
    String::from_utf16_lossy(split)
        .chars()
        .filter(|c| !('\u{300}'..='\u{36F}').contains(c))
        .map(|c| if c == '\u{2019}' { '\'' } else { c })
        .collect::<String>()
        .to_lowercase()
}

const CF_UNICODETEXT: u32 = 13;

/// Puts `text` on the clipboard.
pub fn copy(hwnd: HWND, text: &[u16]) {
    unsafe {
        if text.is_empty() || OpenClipboard(Some(hwnd)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, (text.len() + 1) * 2) {
            let to = GlobalLock(memory) as *mut u16;
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(text.as_ptr(), to, text.len());
                let _ = GlobalUnlock(memory);
            }
            // The clipboard owns the memory once it has taken it.
            if to.is_null() || SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))).is_err() {
                let _ = GlobalFree(Some(memory));
            }
        }
        let _ = CloseClipboard();
    }
}

/// The start of the clipboard's text: more than the box takes, however much there is.
pub fn paste(hwnd: HWND) -> Vec<u16> {
    let mut text = Vec::new();
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return text;
        }
        if let Ok(data) = GetClipboardData(CF_UNICODETEXT) {
            let memory = HGLOBAL(data.0);
            let from = GlobalLock(memory) as *const u16;
            if !from.is_null() {
                let len = (GlobalSize(memory) / 2).min(LIMIT * 4);
                text.extend(std::slice::from_raw_parts(from, len).iter().take_while(|&&u| u != 0));
                let _ = GlobalUnlock(memory);
            }
        }
        let _ = CloseClipboard();
    }
    text
}
