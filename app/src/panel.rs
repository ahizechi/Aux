//! The flyout's content: what it shows, how it is laid out and drawn, and which control is where.
//! Sizes are in layout units (1/96 inch); the window scales them to the monitor.
//!
//! Layout (the approved design, flyout C): a 48-unit header, then the playlists (or a playlist's
//! songs, or Settings), with the player docked at the bottom.

use std::collections::HashMap;
use std::time::Instant;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use crate::gfx::{self, rect, Align, Font, Icon, Paint, Rgb, Theme};

pub const WIDTH: f32 = 300.0;
const HEADER: f32 = 48.0;
/// Space around the rows of a list.
const INSET: f32 = 6.0;
const ROW: f32 = 40.0;
const SONG_ROW: f32 = 44.0;
/// The docked player's cover.
const COVER: f32 = 36.0;
/// The play button's diameter, and the other controls' square.
const PLAY: f32 = 30.0;
const CTRL: f32 = 28.0;
/// The docked player, top to bottom: a hairline, padding, the song row (the cover's height), the
/// gap to the seek bar, the bar to its times, the times, the gap to the controls, the controls
/// and padding.
const DOCK: f32 = 1.0 + 12.0 + COVER + 14.0 + 6.0 + 13.0 + 4.0 + PLAY + 10.0;
/// The volume pop-up above the player's speaker button.
const POP_W: f32 = 184.0;
const POP_H: f32 = 40.0;
/// The flyout's height on every screen (it doesn't change between them): five and a
/// half playlist rows above the player, so the half row says there is more. The screen may make it
/// shorter.
pub const HEIGHT: f32 = HEADER + 1.0 + INSET + ROW * 5.5 + DOCK;
/// The side margin: text, icons and controls start and end this far in, on every screen; hover
/// fills reach 8 further, to the rows' INSET.
const EDGE: f32 = 14.0;
/// The right margin, where row controls, counts, header buttons and the footer end.
const ROW_END: f32 = WIDTH - EDGE;
/// The column every row starts with: a playlist's cover, a song's number, the back arrow. The text
/// after it starts at the same place on every screen.
const SLOT: f32 = 28.0;
const TEXT_X: f32 = EDGE + SLOT + 10.0;
/// Icons in controls.
const ICON: f32 = 16.0;
/// The button that asks to list Liked Songs.
const ALLOW: &str = "Allow in browser";
const WAITING: &str = "Waiting for your browser";
/// Corners: covers, tick boxes and swatches; buttons and rows; and what floats above the rest.
const R_SMALL: f32 = 4.0;
const R_CTRL: f32 = 6.0;
const R_POP: f32 = 8.0;
/// The scroll step for the wheel and the arrow keys.
pub const STEP: f32 = ROW;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    SignIn,
    Retry,
    /// Stop waiting for the browser sign-in.
    Cancel,
    Toggle,
    Prev,
    Next,
    Shuffle,
    Repeat,
    Seek,
    Volume,
    Mute,
    /// Open or close the volume pop-up.
    VolumeMenu,
    /// Add the song playing to the playlist it followed.
    AddSong,
    /// Open a playlist's songs.
    Playlist(usize),
    Back,
    PlayAll,
    ShuffleAll,
    Track(usize),
    Settings,
    /// Settings: the theme (0 follows Windows, 1 light, 2 dark).
    Theme(u8),
    /// Settings: the accent colour (an index into `gfx::ACCENTS`).
    Accent(usize),
    /// Settings: show the song's name and artist in the taskbar widget.
    BandText,
    /// Settings: start with Windows.
    Startup,
    /// Settings: media keys.
    MediaKeys,
    SignOut,
    /// Liked Songs: asks in the browser to let Aux list them.
    AllowLiked,
    /// Settings: the version, which checks for an update (and installs it).
    CheckUpdates,
    Quit,
}

impl Act {
    pub fn slider(self) -> bool {
        matches!(self, Act::Seek | Act::Volume)
    }

    /// A list row: the arrow keys move between these.
    fn row(self) -> Option<usize> {
        match self {
            Act::Playlist(i) | Act::Track(i) => Some(i),
            _ => None,
        }
    }

    /// The control's id for screen readers (MSAA child id): stable while the list changes.
    pub fn child_id(self) -> i32 {
        match self {
            Act::Playlist(i) => 100_000 + i as i32,
            Act::Track(i) => 200_000 + i as i32,
            Act::Theme(i) => 200 + i as i32,
            Act::Accent(i) => 300 + i as i32,
            Act::SignIn => 1,
            Act::Retry => 2,
            Act::Cancel => 3,
            Act::Toggle => 4,
            Act::Prev => 5,
            Act::Next => 6,
            Act::Shuffle => 7,
            Act::Repeat => 8,
            Act::Seek => 9,
            Act::Volume => 10,
            Act::Mute => 11,
            Act::VolumeMenu => 12,
            Act::Back => 13,
            Act::PlayAll => 14,
            Act::ShuffleAll => 15,
            Act::Settings => 16,
            Act::BandText => 17,
            Act::Startup => 18,
            Act::MediaKeys => 19,
            Act::SignOut => 20,
            Act::CheckUpdates => 21,
            Act::Quit => 22,
            Act::AddSong => 23,
            Act::AllowLiked => 24,
        }
    }
}

/// What kind of control a screen reader is told it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    Button,
    /// One of a set (theme, accent); true when chosen.
    Choice(bool),
    /// A tick box or an on/off button; true when on.
    Toggle(bool),
    Slider,
    /// A button that opens a pop-up; true while it is open.
    Menu(bool),
}

/// A drawn control as a screen reader sees it.
#[derive(Clone, PartialEq)]
pub struct Control {
    pub area: D2D_RECT_F,
    pub action: Act,
    pub name: String,
    pub value: Option<String>,
    pub kind: ControlKind,
}

/// The updater as Settings shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Updates {
    /// This copy doesn't update itself (a debug or portable build).
    Off,
    Idle,
    Checking,
    UpToDate,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    /// The player page is loading.
    Starting,
    SignedOut,
    /// Waiting for the browser sign-in.
    Waiting,
    Connecting,
    Ready,
    /// The player can't run (WebView2 missing, Premium needed, it keeps stopping, …).
    Failed,
}

#[derive(Clone, Debug, Default)]
pub struct Playlist {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub own: bool,
    /// -1 when Spotify didn't say.
    pub count: i64,
    pub img: String,
    /// Spotify's mark for this version of the playlist: another one means its songs changed.
    pub snapshot: String,
}

/// Whether a playlist address is the user's Liked Songs, which plays like a playlist but isn't one.
pub fn is_liked(uri: &str) -> bool {
    uri.starts_with("spotify:user:") && uri.ends_with(":collection")
}

/// What a playlist's screen says in place of songs, when it has none to show.
fn songs_note(pl: &Playlist, tracks: &Tracks) -> Option<String> {
    if tracks.loading || !tracks.ask && tracks.readable && !tracks.items.is_empty() {
        return None;
    }
    let note = match (tracks.ask, tracks.readable) {
        (true, _) => "Spotify needs your OK to show Aux your liked songs. You can play them without it.",
        (_, true) if is_liked(&pl.uri) => "No liked songs yet. Like some in Spotify.",
        (_, true) => "This playlist has no songs.",
        _ => "Spotify only lists the songs of your own playlists. You can still play this one.",
    };
    Some(tracks.msg.clone().unwrap_or_else(|| note.to_string()))
}

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub name: String,
    pub artists: String,
    pub uri: String,
    pub ms: u64,
}

#[derive(Default)]
pub struct Tracks {
    pub items: Vec<Track>,
    pub readable: bool,
    pub loading: bool,
    /// The sign-in may not list them (Liked Songs, before that was asked for): offers to ask.
    pub ask: bool,
    pub msg: Option<String>,
}

pub struct Playing {
    pub active: bool,
    pub paused: bool,
    pub pos_ms: f64,
    pub dur_ms: f64,
    /// When `pos_ms` was reported.
    pub at: Instant,
    pub shuffle: bool,
    /// 0 off, 1 the playlist, 2 the song.
    pub repeat: u8,
    pub ctx: String,
    pub name: String,
    pub artists: String,
    pub uri: String,
    /// The playlist's copy of the song when Spotify plays a regional stand-in for it.
    pub from: String,
    pub img: String,
}

impl Default for Playing {
    fn default() -> Self {
        Playing {
            active: false,
            paused: true,
            pos_ms: 0.0,
            dur_ms: 0.0,
            at: Instant::now(),
            shuffle: false,
            repeat: 0,
            ctx: String::new(),
            name: String::new(),
            artists: String::new(),
            uri: String::new(),
            from: String::new(),
            img: String::new(),
        }
    }
}

impl Playing {
    pub fn position(&self, now: Instant) -> f64 {
        let run = if self.paused { 0.0 } else { now.saturating_duration_since(self.at).as_secs_f64() * 1000.0 };
        (self.pos_ms + run).clamp(0.0, self.dur_ms.max(0.0))
    }
}

#[derive(Default)]
pub struct Img {
    pub size: u32,
    pub px: Vec<u8>,
    pub bmp: Option<ID2D1Bitmap>,
    /// When fetching it last failed: it is asked for again once `COVER_RETRY` has passed.
    pub failed: Option<Instant>,
}

/// How long a cover whose fetch failed waits before it is asked for again.
const COVER_RETRY: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Main,
    Playlist(usize),
    Settings,
}

/// The choices in Settings, as last read or set.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flags {
    pub startup: bool,
    pub keys: bool,
    /// 0 follows Windows, 1 light, 2 dark.
    pub theme: u8,
    /// An index into `gfx::ACCENTS`.
    pub accent: usize,
    /// The widget shows the song's name and artist (else only the cover and buttons).
    pub band_text: bool,
}

pub struct Ui {
    pub status: Status,
    pub status_msg: String,
    /// A sign-in is stored, so the player is expected to connect by itself.
    pub remembered: bool,
    pub playlists: Option<Vec<Playlist>>,
    pub playlists_msg: Option<String>,
    /// The account's Spotify plan as Spotify names it ("premium", "free"), once known.
    pub plan: String,
    pub tracks: HashMap<String, Tracks>,
    pub now: Playing,
    /// The last playlist played (its URI), which songs Spotify adds after it can go into.
    pub home: String,
    /// A song is on its way into a playlist.
    pub adding: bool,
    pub volume: f32,
    pub muted_from: Option<f32>,
    /// The volume pop-up is open.
    pub vol_open: bool,
    pub view: View,
    pub flags: Flags,
    pub scroll: f32,
    /// The list's scroll position, kept while a playlist or Settings is open.
    pub main_scroll: f32,
    /// Where the list is gliding to (wheel and arrow keys), in this view; `scroll` follows it a
    /// frame at a time. None when still.
    goal: Option<(View, f32)>,
    pub hover: Option<Act>,
    pub pressed: Option<Act>,
    /// The control the keyboard is on (Tab, the arrow keys); its ring shows while `keyboard`.
    pub focus: Option<Act>,
    /// The keyboard was used last, so the focus ring shows (a click hides it).
    pub keyboard: bool,
    pub updates: Updates,
    /// A slider being dragged, and its value (0 to 1).
    pub drag: Option<(Act, f32)>,
    pub toast: Option<String>,
    /// The browser is asking whether Aux may list Liked Songs.
    pub allowing: bool,
    pub images: HashMap<String, Img>,
    /// Covers to fetch: (url, pixels).
    pub want: Vec<(String, u32)>,
    /// Device pixels per layout unit.
    pub scale: f32,
    /// The window's height in layout units, set by the window.
    pub viewport: f32,
    hits: Vec<(D2D_RECT_F, Act)>,
    vol_bar: (f32, f32),
    seek_bar: (f32, f32),
    /// The volume pop-up while it shows, and where its own hit areas start in `hits`.
    pop: Option<(D2D_RECT_F, usize)>,
    list_top: f32,
    pub list_height: f32,
    dock_top: Option<f32>,
}

impl Ui {
    pub fn new(volume: f32, flags: Flags, remembered: bool) -> Ui {
        Ui {
            status: Status::Starting,
            status_msg: String::new(),
            remembered,
            playlists: None,
            playlists_msg: None,
            plan: String::new(),
            tracks: HashMap::new(),
            now: Playing::default(),
            home: String::new(),
            adding: false,
            volume,
            muted_from: None,
            vol_open: false,
            view: View::Main,
            flags,
            scroll: 0.0,
            main_scroll: 0.0,
            goal: None,
            hover: None,
            pressed: None,
            focus: None,
            keyboard: false,
            updates: Updates::Off,
            drag: None,
            toast: None,
            allowing: false,
            images: HashMap::new(),
            want: Vec::new(),
            scale: 1.0,
            viewport: HEIGHT,
            hits: Vec::new(),
            vol_bar: (0.0, 1.0),
            seek_bar: (0.0, 1.0),
            pop: None,
            list_top: HEADER,
            list_height: 0.0,
            dock_top: None,
        }
    }

    /// Whether Settings shows the account row (the plan and Sign out).
    fn account(&self) -> bool {
        self.signed_in() || self.remembered
    }

    pub fn signed_in(&self) -> bool {
        matches!(self.status, Status::Connecting | Status::Ready)
    }

    /// Whether the flyout shows the playlists and the player (rather than the sign-in screen):
    /// signed in, or expected to be (a stored sign-in while the player starts or is offline).
    pub fn library(&self) -> bool {
        self.signed_in() || (self.remembered && matches!(self.status, Status::Starting | Status::Failed))
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Act> {
        let inside = |r: &D2D_RECT_F| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        // The volume pop-up covers the list: only its own controls answer under it.
        let from = match self.pop {
            Some((r, from)) if inside(&r) => from,
            _ => 0,
        };
        self.hits[from..].iter().rev().find(|(r, _)| inside(r)).map(|(_, a)| *a)
    }

    /// The controls the keyboard can reach now, in drawing order: only the volume pop-up's own
    /// while it is open.
    fn reachable(&self) -> &[(D2D_RECT_F, Act)] {
        match self.pop {
            Some((_, from)) if self.vol_open => &self.hits[from..],
            _ => &self.hits,
        }
    }

    /// Moves the keyboard focus to the next control (Tab) or the previous one (Shift+Tab),
    /// wrapping round. The list counts once: Tab goes from its row to the next control.
    pub fn move_focus(&mut self, backwards: bool) {
        self.keyboard = true;
        let mut order: Vec<Act> = Vec::new();
        for &(_, a) in self.reachable() {
            // One stop for the list: the focused row, else the first row drawn.
            if a.row().is_some() {
                if order.iter().any(|o| o.row().is_some()) {
                    continue;
                }
                let here = self.focus.filter(|f| f.row().is_some() && self.hits.iter().any(|h| h.1 == *f));
                order.push(here.unwrap_or(a));
            } else {
                order.push(a);
            }
        }
        if order.is_empty() {
            self.focus = None;
            return;
        }
        let at = self.focus.and_then(|f| order.iter().position(|o| *o == f));
        let n = order.len();
        let next = match (at, backwards) {
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
            (None, false) => 0,
            (None, true) => n - 1,
        };
        self.focus = Some(order[next]);
        self.reveal_focus();
    }

    /// Up and Down on a list row: the row above or below (skipping songs that can't play).
    /// False when the focus isn't on a row.
    pub fn move_row(&mut self, up: bool) -> bool {
        let Some(a) = self.focus else { return false };
        let Some(i) = a.row() else { return false };
        self.keyboard = true;
        let next = match (a, self.view) {
            (Act::Playlist(_), _) => {
                let n = self.playlists.as_ref().map_or(0, |l| l.len());
                if up { i.checked_sub(1) } else { Some(i + 1).filter(|&j| j < n) }.map(Act::Playlist)
            }
            (Act::Track(_), View::Playlist(p)) => {
                let id = self.playlist(p).map(|x| x.id.clone()).unwrap_or_default();
                let items = self.tracks.get(&id).map(|t| t.items.as_slice()).unwrap_or(&[]);
                let playable = |j: &usize| items.get(*j).is_some_and(|t| !t.uri.is_empty());
                if up { (0..i).rev().find(playable) } else { (i + 1..items.len()).find(playable) }.map(Act::Track)
            }
            _ => None,
        };
        if let Some(n) = next {
            self.focus = Some(n);
        }
        self.reveal_focus();
        true
    }

    /// Scrolls the focused list row into view.
    pub fn reveal_focus(&mut self) {
        let Some(i) = self.focus.and_then(Act::row) else { return };
        let h = if matches!(self.focus, Some(Act::Track(_))) { SONG_ROW } else { ROW };
        let (top, bottom) = (i as f32 * h, INSET * 2.0 + (i + 1) as f32 * h);
        let at = match self.goal {
            Some((v, g)) if v == self.view => g,
            _ => self.scroll,
        };
        if top < at {
            self.glide_by(top - at);
        } else if bottom > at + self.list_height {
            self.glide_by(bottom - at - self.list_height);
        }
    }

    /// The controls as a screen reader sees them: what each is called, what it is and its value.
    pub fn controls(&self) -> Vec<Control> {
        self.reachable()
            .iter()
            .map(|&(area, action)| {
                let (name, kind, value) = self.describe(action);
                Control { area, action, name, value, kind }
            })
            .collect()
    }

    fn describe(&self, a: Act) -> (String, ControlKind, Option<String>) {
        use ControlKind::*;
        let playing_ctx = |uri: &str| self.now.active && self.now.ctx == uri;
        let s = |x: &str| x.to_string();
        let percent = format!("{}%", (self.volume * 100.0).round());
        match a {
            Act::SignIn => (s("Sign in"), Button, None),
            Act::Retry => (s("Try again"), Button, None),
            Act::Cancel => (s("Cancel sign-in"), Button, None),
            Act::Toggle => (s(if self.now.active && !self.now.paused { "Pause" } else { "Play" }), Button, None),
            Act::Prev => (s("Previous"), Button, None),
            Act::Next => (s("Next"), Button, None),
            Act::Shuffle => (s("Shuffle"), Toggle(self.now.shuffle), None),
            Act::Repeat => (s("Repeat"), Button, Some(s(["Off", "Playlist", "Song"][self.now.repeat.min(2) as usize]))),
            Act::Seek => {
                let pos = self.now.position(Instant::now());
                (s("Position"), Slider, Some(format!("{} of {}", clock(pos), clock(self.now.dur_ms))))
            }
            Act::Volume => (s("Volume"), Slider, Some(percent)),
            Act::Mute => (s("Mute"), Toggle(self.muted_from.is_some()), None),
            Act::VolumeMenu => (s("Volume"), Menu(self.vol_open), Some(percent)),
            Act::AddSong => (format!("Add to {}", self.add_to().map_or("playlist", |p| &p.name)), Button, None),
            Act::Playlist(i) => {
                let Some(pl) = self.playlist(i) else { return (s("Playlist"), Button, None) };
                let mut name = pl.name.clone();
                if pl.count >= 0 {
                    name += &format!(", {} songs", thousands(pl.count as u64));
                }
                if playing_ctx(&pl.uri) {
                    name += ", playing";
                }
                (name, Button, None)
            }
            Act::Track(j) => {
                let song = || {
                    let View::Playlist(p) = self.view else { return None };
                    let pl = self.playlist(p)?;
                    Some((pl, self.tracks.get(&pl.id)?.items.get(j)?))
                };
                let Some((pl, tr)) = song() else { return (s("Song"), Button, None) };
                let mut name = if tr.artists.is_empty() { tr.name.clone() } else { format!("{} by {}", tr.name, tr.artists) };
                if playing_ctx(&pl.uri) && tr.uri == self.now.uri {
                    name += ", playing";
                }
                (name, Button, None)
            }
            Act::AllowLiked => (s(ALLOW), Button, None),
            Act::Back => (s("Back"), Button, None),
            // Not "Play": the player's own button has that name.
            Act::PlayAll => (s("Play playlist"), Button, None),
            Act::ShuffleAll => (s("Shuffle play"), Button, None),
            Act::Settings => (s("Settings"), Button, None),
            Act::Theme(i) => {
                let name = ["System theme", "Light theme", "Dark theme"][i.min(2) as usize];
                (s(name), Choice(self.flags.theme == i), None)
            }
            Act::Accent(i) => {
                const NAMES: [&str; 6] = ["Purple", "Blue", "Teal", "Green", "Orange", "Pink"];
                (format!("{} accent", NAMES.get(i).unwrap_or(&"Other")), Choice(self.flags.accent == i), None)
            }
            Act::BandText => (s("Song title"), Toggle(self.flags.band_text), None),
            Act::Startup => (s("Startup"), Toggle(self.flags.startup), None),
            Act::MediaKeys => (s("Media keys"), Toggle(self.flags.keys), None),
            Act::SignOut => (s("Sign out"), Button, None),
            Act::CheckUpdates => {
                let v = env!("CARGO_PKG_VERSION");
                let state = if self.updates == Updates::UpToDate { ", up to date" } else { "" };
                (format!("Version {v}{state}. Check for updates"), Button, None)
            }
            Act::Quit => (s("Quit"), Button, None),
        }
    }

    /// What the flyout is called for a screen reader.
    pub fn accessible_name(&self) -> &'static str {
        match self.view {
            View::Settings => "Aux settings",
            View::Playlist(_) => "Aux playlist",
            View::Main => "Aux",
        }
    }

    /// The status a screen reader can read out: what is wrong, or what is happening.
    pub fn accessible_status(&self) -> Option<String> {
        if let Some(t) = &self.toast {
            return Some(t.clone());
        }
        match self.status {
            // The list's own note when the playlists couldn't load: it is all that is shown.
            Status::Ready if self.playlists.is_none() => self.playlists_msg.clone(),
            Status::Ready => match self.view {
                View::Playlist(i) => self.playlist(i).and_then(|pl| {
                    let tracks = self.tracks.get(&pl.id)?;
                    if tracks.ask && self.allowing { Some(WAITING.into()) } else { songs_note(pl, tracks) }
                }),
                _ => None,
            },
            Status::Connecting => Some("Connecting".into()),
            Status::Waiting => Some("Finish signing in in your browser".into()),
            Status::Starting => Some("Starting".into()),
            Status::SignedOut | Status::Failed if !self.status_msg.is_empty() => Some(self.status_msg.clone()),
            Status::SignedOut => Some("Signed out".into()),
            Status::Failed => Some("The player can\u{2019}t start".into()),
        }
    }

    /// Whether (x, y) is outside the volume pop-up and its speaker button, so a click there
    /// closes it.
    pub fn off_volume_menu(&self, x: f32, y: f32) -> bool {
        let over = self.pop.is_some_and(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom);
        !over && self.hit(x, y) != Some(Act::VolumeMenu)
    }

    /// Whether (x, y) is over the docked player or its volume pop-up (where the wheel sets the
    /// volume).
    pub fn in_dock(&self, x: f32, y: f32) -> bool {
        let over_pop = self.pop.is_some_and(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom);
        over_pop || self.dock_top.is_some_and(|d| y >= d)
    }

    /// A slider's value at x.
    pub fn slider_value(&self, a: Act, x: f32) -> f32 {
        let (x0, x1) = if a == Act::Seek { self.seek_bar } else { self.vol_bar };
        ((x - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0)
    }

    /// Jumps the list by `dy` (dragging the scroll bar), ending any glide.
    pub fn scroll_by(&mut self, dy: f32) {
        let max = self.max_scroll();
        self.scroll = (self.scroll + dy).clamp(0.0, max);
        self.goal = None;
    }

    /// Keeps the list's position within its content. It leaves a glide going: this runs every
    /// frame, and ending the glide here stopped each wheel notch after one frame's step.
    fn keep_in_range(&mut self) {
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn max_scroll(&self) -> f32 {
        (self.content_height() - self.list_height).max(0.0)
    }

    /// Starts (or extends) a glide of the list by `dy`.
    pub fn glide_by(&mut self, dy: f32) {
        let from = match self.goal {
            Some((v, g)) if v == self.view => g,
            _ => self.scroll,
        };
        self.goal = Some((self.view, (from + dy).clamp(0.0, self.max_scroll())));
    }

    /// Whether the list is still gliding in this view.
    pub fn gliding(&self) -> bool {
        self.goal.is_some_and(|(v, _)| v == self.view)
    }

    /// Puts the list where it was gliding to, for when Windows' animations are off.
    pub fn glide_end(&mut self) {
        if let Some((_, g)) = self.goal.take_if(|(v, _)| *v == self.view) {
            self.scroll = g;
        }
    }

    /// Moves the list one frame (`dt` seconds) toward where it is gliding. Returns true while it
    /// is still moving.
    pub fn glide_step(&mut self, dt: f32) -> bool {
        let Some((v, g)) = self.goal else { return false };
        if v != self.view {
            self.goal = None;
            return false;
        }
        let g = g.clamp(0.0, self.max_scroll());
        let d = g - self.scroll;
        if d.abs() < 0.5 {
            self.scroll = g;
            self.goal = None;
            return false;
        }
        // Eases out: about 90% of the way in 110 ms, whatever the frame rate.
        self.scroll += d * (1.0 - (-dt / 0.048).exp());
        true
    }

    fn content_height(&self) -> f32 {
        match self.view {
            View::Main => self.playlists.as_ref().map_or(0.0, |p| p.len() as f32 * ROW + INSET * 2.0),
            View::Playlist(i) => {
                let id = self.playlist(i).map(|p| p.id.as_str()).unwrap_or("");
                self.tracks.get(id).map_or(0.0, |t| t.items.len() as f32 * SONG_ROW + INSET * 2.0)
            }
            View::Settings => 0.0,
        }
    }

    pub fn playlist(&self, i: usize) -> Option<&Playlist> {
        self.playlists.as_ref().and_then(|p| p.get(i))
    }

    /// The user's own playlist the song playing came from or after. When a playlist ends Spotify
    /// goes on with songs of its choosing, at first still naming the playlist and later not.
    pub fn source(&self) -> Option<usize> {
        let l = self.playlists.as_ref().filter(|_| self.now.active)?;
        let at = |uri: &str| l.iter().position(|p| p.uri == uri);
        at(if self.now.ctx.is_empty() { &self.home } else { &self.now.ctx }).filter(|&i| l[i].own)
    }

    /// The playlist the song playing can be added to: its `source`, when the song isn't in it.
    pub fn add_to(&self) -> Option<&Playlist> {
        let n = &self.now;
        let pl = self.source().filter(|_| n.uri.starts_with("spotify:track:")).and_then(|i| self.playlist(i))?;
        let songs = self.tracks.get(&pl.id).filter(|t| t.readable && !t.loading)?;
        // The same song from another album counts as being there.
        let same = |t: &Track| t.uri == n.uri || (!n.from.is_empty() && t.uri == n.from) || (t.name == n.name && t.artists == n.artists);
        (!songs.items.iter().any(same)).then_some(pl)
    }

    pub fn drop_bitmaps(&mut self) {
        for i in self.images.values_mut() {
            i.bmp = None;
        }
    }

    /// Forgets covers and song lists that were asked for but not delivered (the player page
    /// stopped), so they are asked for again.
    pub fn forget_pending(&mut self) {
        self.images.retain(|_, i| !i.px.is_empty());
        self.tracks.retain(|_, t| !t.loading);
    }

    /// Asks for url at px pixels unless it is already here or on its way (the taskbar widget).
    pub fn request_cover(&mut self, url: &str, px: u32) {
        let retry = self.images.get(url).is_some_and(|i| i.failed.is_some_and(|t| t.elapsed() > COVER_RETRY));
        if !url.is_empty() && (retry || !self.images.contains_key(url)) {
            self.images.insert(url.to_string(), Img::default());
            self.want.push((url.to_string(), px.clamp(16, 256)));
        }
    }

    /// The cover for `url` drawn `dip` units wide, once it has arrived.
    fn image(&mut self, p: &Paint, url: &str, dip: f32) -> Option<ID2D1Bitmap> {
        if url.is_empty() {
            return None;
        }
        self.request_cover(url, (dip * self.scale).ceil() as u32);
        let i = self.images.get_mut(url)?;
        if i.bmp.is_none() && !i.px.is_empty() {
            i.bmp = gfx::bitmap(p.rt, i.size, &i.px);
        }
        i.bmp.clone()
    }

    fn add(&mut self, r: D2D_RECT_F, a: Act) {
        self.hits.push((r, a));
    }

    fn hot(&self, a: Act) -> bool {
        self.hover == Some(a) || self.drag.is_some_and(|d| d.0 == a)
    }

    /// Under the pointer with the button down: letting go here does it.
    fn held(&self, a: Act) -> bool {
        self.pressed == Some(a) && self.hover == Some(a)
    }

    /// The hover or pressed fill of `a`, if it is either.
    fn wash(&self, p: &Paint, t: &Theme, r: D2D_RECT_F, a: Act) {
        if self.hot(a) {
            wash(p, t, r, self.held(a));
        }
    }

    /// The fill of a solid button on `under`: the text colour, fading towards it under the
    /// pointer and further while pressed.
    fn solid(&self, t: &Theme, under: Rgb, a: Act) -> Rgb {
        t.text.mix(under, if self.held(a) { 0.3 } else if self.hot(a) { 0.15 } else { 0.0 })
    }

    /// A square icon button: its hover fill (when enabled) and its hit area.
    fn button(&mut self, p: &Paint, t: &Theme, r: D2D_RECT_F, a: Act, enabled: bool) {
        if enabled {
            self.wash(p, t, r, a);
            self.add(r, a);
        }
    }

    /// An outlined text button (Retry, Sign out, Cancel), `r` tall as given.
    fn outlined(&mut self, p: &Paint, t: &Theme, r: D2D_RECT_F, label: &str, font: Font, a: Act) {
        self.wash(p, t, r, a);
        p.outline(r, R_CTRL, t.edge.mix(t.text, 0.12), 1.0, 1.0);
        p.text(label, font, r, t.text, Align::Center, true);
        self.add(r, a);
    }

    /// The width of a small outlined button for `label`.
    fn outlined_w(p: &Paint, label: &str) -> f32 {
        p.g.measure(label, Font::Label, 100.0).0.ceil() + 24.0
    }

    pub fn render(&mut self, p: &Paint, t: &Theme, now: Instant) {
        self.hits.clear();
        self.dock_top = None;
        self.pop = None;
        let lib = self.library();
        if let View::Playlist(i) = self.view {
            if !lib || self.playlist(i).is_none() {
                self.view = View::Main;
            }
        }
        let top = HEADER + 1.0;
        let bottom = self.viewport;
        match self.view {
            View::Settings => {
                self.header_back(p, t, "Settings");
                p.fill(rect(0.0, HEADER, WIDTH, 1.0), 0.0, t.line, 1.0);
                self.settings(p, t, top, bottom);
            }
            _ if !lib => {
                if matches!(self.status, Status::SignedOut | Status::Waiting) {
                    p.text("Sign in", Font::Strong, rect(EDGE, 0.0, 120.0, HEADER), t.text, Align::Left, true);
                    self.header_main(p, t, false);
                } else {
                    self.header_main(p, t, true);
                }
                p.fill(rect(0.0, HEADER, WIDTH, 1.0), 0.0, t.line, 1.0);
                self.signin(p, t, top, bottom);
            }
            view => {
                let dock = (bottom - DOCK).max(top);
                match view {
                    View::Playlist(i) => self.header_songs(p, t, i),
                    _ => self.header_main(p, t, true),
                }
                p.fill(rect(0.0, HEADER, WIDTH, 1.0), 0.0, t.line, 1.0);
                let mut list_top = top;
                if self.status == Status::Failed {
                    list_top += INSET + self.banner(p, t, top);
                }
                match view {
                    View::Playlist(i) => self.songs(p, t, i, list_top, dock),
                    _ => self.list(p, t, list_top, dock),
                }
                self.dock(p, t, dock, now);
                self.dock_top = Some(dock);
                if self.vol_open {
                    self.volume_menu(p, t, dock);
                }
            }
        }
        if self.dock_top.is_none() {
            self.vol_open = false;
        }
        self.focus_ring(p, t);
        if let Some(msg) = self.toast.clone() {
            let (w, _) = p.g.measure(&msg, Font::Small, 1000.0);
            let w = (w.ceil() + 24.0).min(WIDTH - INSET * 2.0);
            let y = self.dock_top.unwrap_or(self.viewport) - INSET - 36.0;
            let r = rect(((WIDTH - w) / 2.0).round(), y, w, 36.0);
            popover(p, t, r);
            p.text(&msg, Font::Small, rect(r.left + 11.0, r.top, w - 22.0, 36.0), t.text, Align::Center, true);
        }
    }

    /// The keyboard focus: a ring in the text colour just outside the control, round for the
    /// round ones. Shown only while the keyboard is in use, and only for a control drawn now.
    fn focus_ring(&self, p: &Paint, t: &Theme) {
        if !self.keyboard {
            return;
        }
        let Some(f) = self.focus else { return };
        let Some(&(r, _)) = self.reachable().iter().find(|h| h.1 == f) else { return };
        let r = D2D_RECT_F { left: r.left - 2.0, top: r.top - 2.0, right: r.right + 2.0, bottom: r.bottom + 2.0 };
        let radius = match f {
            Act::Toggle | Act::Seek | Act::Volume => (r.bottom - r.top) / 2.0,
            _ => R_CTRL + 2.0,
        };
        p.outline(r, radius, t.text, 0.9, 2.0);
    }

    // ---- Headers --------------------------------------------------------------------------------

    /// What the view holds ("Playlists", once signed in; the app's name isn't shown), "Connecting"
    /// until the player is ready (the banner says when it is offline) and the Settings button.
    /// Signed out, the header says "Sign in" instead (drawn by the caller).
    fn header_main(&mut self, p: &Paint, t: &Theme, status: bool) {
        if status {
            p.text("Playlists", Font::Strong, rect(EDGE, 0.0, 120.0, HEADER), t.text, Align::Left, true);
        }
        let gear = icon_box(ROW_END - ICON / 2.0, HEADER / 2.0);
        self.button(p, t, gear, Act::Settings, true);
        p.icon(Icon::Sliders, ROW_END - ICON / 2.0, HEADER / 2.0, ICON, if self.hot(Act::Settings) { t.text } else { t.muted });
        if status && !matches!(self.status, Status::Ready | Status::Failed) {
            let word = "Connecting";
            let w = p.g.measure(word, Font::Small, 200.0).0.ceil();
            let right = gear.left - 8.0;
            p.text(word, Font::Small, rect(right - w, 0.0, w + 2.0, HEADER), t.muted, Align::Left, true);
            p.circle(right - w - 6.0 - 3.5, HEADER / 2.0, 3.5, t.warn, 1.0);
        }
    }

    fn back_button(&mut self, p: &Paint, t: &Theme) {
        let cx = EDGE + SLOT / 2.0;
        self.button(p, t, icon_box(cx, HEADER / 2.0), Act::Back, true);
        p.icon(Icon::Back, cx, HEADER / 2.0, ICON, if self.hot(Act::Back) { t.text } else { t.muted });
    }

    fn header_back(&mut self, p: &Paint, t: &Theme, title: &str) {
        self.back_button(p, t);
        p.text(title, Font::Strong, rect(TEXT_X, 0.0, ROW_END - TEXT_X, HEADER), t.text, Align::Left, true);
    }

    /// Back, the playlist's name, then play and shuffle play, as icons like every other header's.
    fn header_songs(&mut self, p: &Paint, t: &Theme, i: usize) {
        let name = self.playlist(i).map(|p| p.name.clone()).unwrap_or_default();
        self.back_button(p, t);
        let cy = HEADER / 2.0;
        let shuffle = icon_box(ROW_END - ICON / 2.0, cy);
        let play = rect(shuffle.left - CTRL, shuffle.top, CTRL, CTRL);
        p.text(&name, Font::Strong, rect(TEXT_X, 0.0, play.left - 8.0 - TEXT_X, HEADER), t.text, Align::Left, true);
        self.button(p, t, play, Act::PlayAll, true);
        p.icon(Icon::Play, play.left + CTRL / 2.0, cy, ICON, t.text);
        self.button(p, t, shuffle, Act::ShuffleAll, true);
        p.icon(Icon::Shuffle, shuffle.left + CTRL / 2.0, cy, ICON, if self.hot(Act::ShuffleAll) { t.text } else { t.muted });
    }

    /// Why the player stopped (or "The player went offline.") with Retry, above the list.
    /// Returns its height.
    fn banner(&mut self, p: &Paint, t: &Theme, top: f32) -> f32 {
        let msg = if self.status_msg.is_empty() { "The player went offline." } else { self.status_msg.as_str() }.to_string();
        let w = Self::outlined_w(p, "Retry");
        let tw = WIDTH - INSET * 2.0 - 8.0 - 6.0 - w - 8.0;
        let th = p.g.measure(&msg, Font::Small, tw).1.ceil();
        let h = (th + 20.0).max(ROW);
        let r = rect(INSET, top + INSET, WIDTH - INSET * 2.0, h);
        p.fill(r, R_CTRL, t.dock, 1.0);
        p.outline(r, R_CTRL, t.edge, 1.0, 1.0);
        p.text(&msg, Font::Small, rect(r.left + 8.0, r.top + (h - th) / 2.0, tw, th + 2.0), t.text, Align::Left, false);
        let b = rect(r.right - 6.0 - w, r.top + (h - 28.0) / 2.0, w, 28.0);
        self.outlined(p, t, b, "Retry", Font::Label, Act::Retry);
        h
    }

    // ---- Lists ----------------------------------------------------------------------------------

    /// Grey placeholder rows while the playlists (or, with `songs`, a playlist's songs) load,
    /// shaped like the rows that will replace them.
    fn skeleton(&self, p: &Paint, t: &Theme, top: f32, bottom: f32, songs: bool) {
        const W: [f32; 8] = [120.0, 90.0, 140.0, 100.0, 80.0, 130.0, 70.0, 110.0];
        let row = if songs { SONG_ROW } else { ROW };
        let mut y = top + INSET;
        let mut i = 0;
        while y + row <= bottom {
            let w = W[i % W.len()];
            if songs {
                p.fill(rect(EDGE + SLOT / 2.0 - 5.0, y + 18.0, 10.0, 8.0), R_SMALL, t.track, 1.0);
                p.fill(rect(TEXT_X, y + 10.0, w, 9.0), R_SMALL, t.track, 1.0);
                p.fill(rect(TEXT_X, y + 27.0, w * 0.6, 8.0), R_SMALL, t.track, 1.0);
            } else {
                p.fill(rect(EDGE, y + (ROW - SLOT) / 2.0, SLOT, SLOT), R_SMALL, t.track, 1.0);
                p.fill(rect(TEXT_X, y + 15.0, w, 10.0), R_SMALL, t.track, 1.0);
            }
            y += row;
            i += 1;
        }
    }

    /// The same status line as the header's Connecting: a dot and a word.
    fn waiting(&self, p: &Paint, t: &Theme, y: f32) {
        p.circle(EDGE + 3.5, y + 8.0, 3.5, t.warn, 1.0);
        p.text(WAITING, Font::Small, rect(EDGE + 13.0, y, WIDTH - EDGE * 2.0 - 13.0, 16.0), t.muted, Align::Left, true);
    }

    /// A short message where the rows would be.
    fn note(&self, p: &Paint, t: &Theme, msg: &str, top: f32) {
        p.text(msg, Font::Body, rect(EDGE, top + 14.0, WIDTH - EDGE * 2.0, 80.0), t.muted, Align::Left, false);
    }

    fn list(&mut self, p: &Paint, t: &Theme, top: f32, bottom: f32) {
        self.list_top = top;
        self.list_height = (bottom - top).max(0.0);
        self.keep_in_range();
        let Some(n) = self.playlists.as_ref().map(|l| l.len()) else {
            if let Some(msg) = self.playlists_msg.clone() {
                self.note(p, t, &msg, top);
            } else if self.status == Status::Failed {
                // The banner above says why.
                self.note(p, t, "No playlists loaded yet.", top);
            } else {
                self.skeleton(p, t, top, bottom, false);
            }
            return;
        };
        if n == 0 {
            self.note(p, t, "No playlists yet. Make one in Spotify.", top);
            return;
        }
        let clip = rect(0.0, top, WIDTH, self.list_height);
        p.clip(clip);
        let first = ((self.scroll - INSET) / ROW).floor().max(0.0) as usize;
        let last = (((self.scroll + self.list_height) / ROW).ceil() as usize + 1).min(n);
        for i in first..last {
            let Some(pl) = self.playlist(i).cloned() else { break };
            let y = top + INSET + i as f32 * ROW - self.scroll;
            let row = rect(INSET, y, WIDTH - INSET * 2.0, ROW);
            self.wash(p, t, row, Act::Playlist(i));
            let cover = rect(EDGE, y + (ROW - SLOT) / 2.0, SLOT, SLOT);
            match self.image(p, &pl.img, SLOT) {
                Some(b) => p.image(&b, cover, R_SMALL),
                None => {
                    p.fill(cover, R_SMALL, t.track, 1.0);
                    // No cover at all (an empty playlist), rather than one still on its way.
                    if is_liked(&pl.uri) {
                        p.icon(Icon::Heart, cover.left + SLOT / 2.0, y + ROW / 2.0, ICON, t.muted);
                    } else if pl.img.is_empty() {
                        p.icon(Icon::Note, cover.left + SLOT / 2.0, y + ROW / 2.0, 14.0, t.faint);
                    }
                }
            }
            let playing = self.now.active && self.now.ctx == pl.uri;
            let right = row.right - 8.0;
            let side = if playing {
                p.icon(Icon::Bars, right - 6.0, y + ROW / 2.0, 12.0, t.accent_text);
                12.0
            } else if pl.count >= 0 {
                let c = thousands(pl.count as u64);
                let w = p.g.measure(&c, Font::Small, 100.0).0.ceil();
                p.text(&c, Font::Small, rect(right - w - 2.0, y, w + 2.0, ROW), t.faint, Align::Right, true);
                w
            } else {
                0.0
            };
            let tx = TEXT_X;
            // One accent mark per row: the bars; the name stays in the text colour.
            p.text(&pl.name, Font::Body, rect(tx, y, right - side - 12.0 - tx, ROW), t.text, Align::Left, true);
            if row.bottom > clip.top && row.top < clip.bottom {
                self.add(clip_rect(row, clip), Act::Playlist(i));
            }
        }
        p.unclip();
        self.scrollbar(p, t);
    }

    fn songs(&mut self, p: &Paint, t: &Theme, i: usize, top: f32, bottom: f32) {
        let Some(pl) = self.playlist(i).cloned() else { return };
        self.list_top = top;
        self.list_height = (bottom - top).max(0.0);
        self.keep_in_range();
        let Some(tracks) = self.tracks.get(&pl.id) else {
            self.skeleton(p, t, top, bottom, true);
            return;
        };
        if tracks.loading {
            self.skeleton(p, t, top, bottom, true);
            return;
        }
        let ask = tracks.ask;
        if let Some(msg) = songs_note(&pl, tracks) {
            self.note(p, t, &msg, top);
            if ask {
                let y = top + 14.0 + p.g.measure(&msg, Font::Body, WIDTH - EDGE * 2.0).1.ceil() + 14.0;
                self.outlined(p, t, rect(EDGE, y, Self::outlined_w(p, ALLOW), CTRL), ALLOW, Font::Label, Act::AllowLiked);
                if self.allowing {
                    self.waiting(p, t, y + CTRL + 14.0);
                }
            }
            return;
        }
        let Some(tracks) = self.tracks.get(&pl.id) else { return };
        let n = tracks.items.len();
        let clip = rect(0.0, top, WIDTH, self.list_height);
        p.clip(clip);
        let first = ((self.scroll - INSET) / SONG_ROW).floor().max(0.0) as usize;
        let last = (((self.scroll + self.list_height) / SONG_ROW).ceil() as usize + 1).min(n);
        let in_ctx = self.now.active && self.now.ctx == pl.uri;
        for j in first..last {
            let Some(tr) = self.tracks.get(&pl.id).and_then(|t| t.items.get(j)).cloned() else { break };
            let y = top + INSET + j as f32 * SONG_ROW - self.scroll;
            let row = rect(INSET, y, WIDTH - INSET * 2.0, SONG_ROW);
            let playable = !tr.uri.is_empty();
            let current = in_ctx && playable && tr.uri == self.now.uri;
            if playable {
                self.wash(p, t, row, Act::Track(j));
            }
            // The song playing shows the bars (as in the playlists list) in place of its number,
            // the one accent mark in the row.
            if current {
                p.icon(Icon::Bars, EDGE + SLOT / 2.0, y + SONG_ROW / 2.0, 12.0, t.accent_text);
            } else {
                p.text(&(j + 1).to_string(), Font::Small, rect(EDGE - 6.0, y, SLOT + 12.0, SONG_ROW), t.faint, Align::Center, true);
            }
            let right = row.right - 8.0;
            let len = if tr.ms > 0 { clock(tr.ms as f64) } else { String::new() };
            let lw = if len.is_empty() { 0.0 } else { p.g.measure(&len, Font::Small, 100.0).0.ceil() };
            if !len.is_empty() {
                p.text(&len, Font::Small, rect(right - lw - 2.0, y, lw + 2.0, SONG_ROW), t.faint, Align::Right, true);
            }
            let tx = TEXT_X;
            let tw = right - lw - 12.0 - tx;
            let ink = if playable { t.text } else { t.faint };
            p.text(&tr.name, Font::Body, rect(tx, y + 5.5, tw, 17.0), ink, Align::Left, true);
            p.text(&tr.artists, Font::Small, rect(tx, y + 22.5, tw, 16.0), t.muted, Align::Left, true);
            if playable && row.bottom > clip.top && row.top < clip.bottom {
                self.add(clip_rect(row, clip), Act::Track(j));
            }
        }
        p.unclip();
        self.scrollbar(p, t);
    }

    fn scrollbar(&self, p: &Paint, t: &Theme) {
        let content = self.content_height();
        let overflow = content - self.list_height;
        if overflow > 0.5 && self.list_height > 0.0 {
            let h = (self.list_height * self.list_height / content).max(20.0);
            let y = self.list_top + 3.0 + (self.list_height - 6.0 - h) * self.scroll / overflow;
            p.fill(rect(WIDTH - 5.0, y, 3.0, h), 1.5, t.muted, 0.4);
        }
    }

    // ---- The docked player ----------------------------------------------------------------------

    /// The player, top to bottom: the song (cover, title and artist, a plus when it isn't in the
    /// playlist it followed, and the speaker button that opens the volume pop-up); the seek bar with
    /// the times under it; then shuffle, previous, play or pause, next and repeat, spread across the
    /// width.
    fn dock(&mut self, p: &Paint, t: &Theme, y0: f32, now: Instant) {
        p.fill(rect(0.0, y0, WIDTH, DOCK), 0.0, t.dock, 1.0);
        p.fill(rect(0.0, y0, WIDTH, 1.0), 0.0, t.line, 1.0);
        let live = self.now.active;
        let dur = self.now.dur_ms;
        let off = |c: Rgb| if live { c } else { c.mix(t.dock, 0.55) };
        let (left, right) = (EDGE, WIDTH - EDGE);

        // 1. The song: the cover, the title and artist, and the speaker at the right edge.
        let cover = rect(left, y0 + 1.0 + 12.0, COVER, COVER);
        let cy = cover.top + COVER / 2.0;
        let img = self.now.img.clone();
        match self.image(p, &img, COVER).filter(|_| live) {
            Some(b) => p.image(&b, cover, R_SMALL),
            None => {
                p.fill(cover, R_SMALL, t.track, 1.0);
                p.icon(Icon::Note, cover.left + COVER / 2.0, cy, ICON, t.faint);
            }
        }
        let (title, sub) = if live {
            (self.now.name.clone(), self.now.artists.clone())
        } else if self.status == Status::Failed {
            // The banner says why.
            ("Nothing playing".to_string(), String::new())
        } else if self.status != Status::Ready {
            ("Connecting\u{2026}".to_string(), "Starting the player".to_string())
        } else {
            ("Nothing playing".to_string(), "Pick a playlist".to_string())
        };
        // The speaker's icon ends on the right edge, like the counts in the list.
        let speaker = icon_box(right - ICON / 2.0, cy);
        let tx = cover.right + 10.0;
        let plus = self.add_to().is_some().then(|| rect(speaker.left - CTRL, speaker.top, CTRL, CTRL));
        let tw = plus.unwrap_or(speaker).left - 6.0 - tx;
        let ty = if sub.is_empty() { cy - 8.5 } else { cy - 17.0 };
        p.text(&title, Font::BodyMedium, rect(tx, ty, tw, 17.0), t.text, Align::Left, true);
        p.text(&sub, Font::Small, rect(tx, cy + 1.0, tw, 16.0), t.muted, Align::Left, true);
        if let Some(r) = plus {
            self.button(p, t, r, Act::AddSong, !self.adding);
            let ink = if self.adding { t.muted.mix(t.dock, 0.55) } else if self.hot(Act::AddSong) { t.text } else { t.muted };
            p.icon(Icon::Plus, r.left + CTRL / 2.0, cy, ICON, ink);
        }
        let vol = match self.drag {
            Some((Act::Volume, v)) => v,
            _ => self.volume,
        };
        if self.vol_open && !self.hot(Act::VolumeMenu) {
            wash(p, t, speaker, false);
        }
        self.button(p, t, speaker, Act::VolumeMenu, true);
        let ink = if self.vol_open || self.hot(Act::VolumeMenu) { t.text } else { t.muted };
        p.icon(if vol <= 0.001 { Icon::Mute } else { Icon::Volume }, speaker.left + CTRL / 2.0, cy, ICON, ink);

        // 2. Seek: the bar across the full width, the time so far and the song's length under it.
        // It can be clicked or dragged; under the pointer it shows its handle.
        let sy = cover.bottom + 14.0;
        let timed = live && dur > 0.0;
        let pos = match self.drag {
            Some((Act::Seek, v)) => v as f64 * dur,
            _ => self.now.position(now),
        };
        let frac = if timed { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
        self.seek_bar = (left, right);
        slider(p, t, (left, right), sy, frac, timed && self.hot(Act::Seek));
        if timed {
            self.add(rect(left - 6.0, sy - 8.0, right - left + 12.0, 16.0), Act::Seek);
        }
        let (elapsed, total) = if timed { (clock(pos), clock(dur)) } else { ("-:--".to_string(), "-:--".to_string()) };
        let ty = sy + 6.0;
        p.text(&elapsed, Font::Tiny, rect(left, ty, 60.0, 13.0), off(t.faint), Align::Left, true);
        p.text(&total, Font::Tiny, rect(right - 60.0, ty, 60.0, 13.0), off(t.faint), Align::Right, true);

        // 3. The controls, evenly spread: play in the middle, and shuffle and repeat with their
        // icons on the ends of the seek bar.
        let cy = ty + 13.0 + 4.0 + PLAY / 2.0;
        let mid = WIDTH / 2.0;
        let gap = (right - left - ICON) / 4.0;
        let (first, last) = (left + ICON / 2.0, right - ICON / 2.0);
        let play = rect(mid - PLAY / 2.0, cy - PLAY / 2.0, PLAY, PLAY);
        // Shuffle and repeat: when on, the accent and a dot under the icon.
        let repeat = if self.now.repeat == 2 { Icon::RepeatOne } else { Icon::Repeat };
        for (cx, act, icon, on) in [(first, Act::Shuffle, Icon::Shuffle, self.now.shuffle), (last, Act::Repeat, repeat, self.now.repeat > 0)] {
            self.button(p, t, icon_box(cx, cy), act, live);
            let on = live && on;
            p.icon(icon, cx, cy, ICON, if on { t.accent_text } else { off(t.muted) });
            if on {
                p.circle(cx, cy + 12.0, 1.5, t.accent_text, 1.0);
            }
        }
        for (cx, act, icon) in [(mid - gap, Act::Prev, Icon::Prev), (mid + gap, Act::Next, Icon::Next)] {
            self.button(p, t, icon_box(cx, cy), act, live);
            p.icon(icon, cx, cy, ICON, off(t.text));
        }
        let fill = if live { self.solid(t, t.dock, Act::Toggle) } else { t.text.mix(t.dock, 0.55) };
        // The one round control.
        p.circle(mid, cy, PLAY / 2.0, fill, 1.0);
        let glyph = if live && !self.now.paused { Icon::Pause } else { Icon::Play };
        p.icon(glyph, mid, cy, 14.0, t.dock);
        if live {
            self.add(play, Act::Toggle);
        }
    }

    /// The volume pop-up, above the player's speaker button: mute, the slider and the level.
    fn volume_menu(&mut self, p: &Paint, t: &Theme, dock: f32) {
        let r = rect(WIDTH - INSET - POP_W, dock - INSET - POP_H, POP_W, POP_H);
        popover(p, t, r);
        self.pop = Some((r, self.hits.len()));
        let cy = r.top + POP_H / 2.0;
        let vol = match self.drag {
            Some((Act::Volume, v)) => v,
            _ => self.volume,
        };
        let mute = icon_box(r.left + INSET + CTRL / 2.0, cy);
        self.button(p, t, mute, Act::Mute, true);
        p.icon(if vol <= 0.001 { Icon::Mute } else { Icon::Volume }, mute.left + CTRL / 2.0, cy, ICON, if self.hot(Act::Mute) { t.text } else { t.muted });
        let (v0, v1) = (mute.right + 6.0, r.right - 12.0 - 30.0 - 6.0);
        self.vol_bar = (v0, v1);
        slider(p, t, (v0, v1), cy, vol.clamp(0.0, 1.0), true);
        self.add(rect(v0 - 6.0, cy - 10.0, v1 - v0 + 12.0, 20.0), Act::Volume);
        let level = format!("{}%", (vol.clamp(0.0, 1.0) * 100.0).round() as u32);
        p.text(&level, Font::Tiny, rect(r.right - 12.0 - 30.0, cy - 7.0, 30.0, 14.0), t.faint, Align::Right, true);
    }

    // ---- Signed out -----------------------------------------------------------------------------

    /// The screen before the library: what signing in takes, waiting for the browser, the player
    /// starting or failing to. Laid out like the other screens: content from the top, under the
    /// header, and the one action pinned to the foot of the flyout.
    fn signin(&mut self, p: &Paint, t: &Theme, top: f32, bottom: f32) {
        let x = EDGE;
        let w = ROW_END - x;
        let mut y = top + 20.0;
        let para = |p: &Paint, y: &mut f32, text: &str, font: Font, ink: Rgb| {
            let h = p.g.measure(text, font, w).1.ceil();
            p.text(text, font, rect(x, *y, w, h + 4.0), ink, Align::Left, false);
            *y += h;
        };
        let failed_msg;
        // Signed out, the header's "Sign in" is the title.
        let (title, body, action): (&str, &str, Option<(&str, Act, bool)>) = match self.status {
            Status::Waiting => (
                "Finish in your browser",
                "Follow the page that opened in your browser. Aux signs in by itself once you\u{2019}re done.",
                Some(("Cancel", Act::Cancel, false)),
            ),
            Status::Starting => ("Starting\u{2026}", "Getting the player ready.", None),
            Status::Failed => {
                failed_msg = if self.status_msg.is_empty() { "Something went wrong.".to_string() } else { self.status_msg.clone() };
                ("The player can\u{2019}t start", failed_msg.as_str(), Some(("Try again", Act::Retry, true)))
            }
            _ => ("", "", Some(("Sign in", Act::SignIn, true))),
        };
        if !title.is_empty() {
            p.text(title, Font::Title, rect(x, y, w, 22.0), t.text, Align::Left, true);
            y += 30.0;
            para(p, &mut y, body, Font::Body, t.muted);
        }

        if self.status == Status::Waiting {
            y += 20.0;
            self.waiting(p, t, y);
        }

        if self.status == Status::SignedOut {
            // What it takes, as numbered steps like the browser page's.
            p.text("You\u{2019}ll need", Font::Small, rect(x, y, w, 16.0), t.faint, Align::Left, true);
            y += 26.0;
            let items = [
                ("Spotify Premium", "Free accounts can\u{2019}t play in Aux."),
                ("A Spotify app of your own", "Free. Your browser shows you how."),
            ];
            let (tx, tw) = (TEXT_X, ROW_END - TEXT_X);
            for (i, (head, note)) in items.iter().enumerate() {
                let n = rect(x, y - 3.0, SLOT, SLOT);
                p.fill(n, R_CTRL, t.track, 1.0);
                p.text(&(i + 1).to_string(), Font::Label, n, t.text, Align::Center, true);
                p.text(head, Font::BodyMedium, rect(tx, y, tw, 22.0), t.text, Align::Left, true);
                let nh = p.g.measure(note, Font::Small, tw).1.ceil();
                p.text(note, Font::Small, rect(tx, y + 23.0, tw, nh + 4.0), t.muted, Align::Left, false);
                y += 23.0 + nh + 16.0;
            }
            if !self.status_msg.is_empty() {
                y += 2.0;
                let msg = self.status_msg.clone();
                para(p, &mut y, &msg, Font::Small, t.bad);
            }
        }

        if let Some((label, act, solid)) = action {
            let r = rect(x, bottom - EDGE - 32.0, w, 32.0);
            if solid {
                p.fill(r, R_CTRL, self.solid(t, t.bg, act), 1.0);
                p.text(label, Font::Label, r, t.bg, Align::Center, true);
                self.add(r, act);
            } else {
                self.outlined(p, t, r, label, Font::Label, act);
            }
        }
    }

    // ---- Settings -------------------------------------------------------------------------------

    /// Two groups under one rule, as in AccountSwitcher: the look (theme and accent), then the
    /// options and the account. They are centred above the version and Quit, which are pinned to
    /// the foot of the flyout (as tall as on the playlists screen).
    fn settings(&mut self, p: &Paint, t: &Theme, top: f32, bottom: f32) {
        // Taller than the lists' rows, so the centred block fills the space without a gap.
        const ROW_H: f32 = 44.0;
        let account = self.account();
        let rule_h = INSET + 1.0 + INSET;
        let rows = ROW_H * if account { 6.0 } else { 5.0 } + rule_h;
        let room = bottom - HEADER - 1.0 - top;
        let mut y = top + ((room - rows) / 2.0).max(INSET).round();
        let label = |s: &str, y: f32, w: f32| p.text(s, Font::Body, rect(EDGE, y, w, ROW_H), t.text, Align::Left, true);

        // Theme: the three words, the chosen one on a soft pill; no boxed track.
        label("Theme", y, 100.0);
        let names = ["System", "Light", "Dark"];
        let widths: Vec<f32> = names.iter().map(|n| p.g.measure(n, Font::Label, 100.0).0.ceil() + 16.0).collect();
        // The last word ends on the margin; its pill, like every hover fill, reaches 8 past it.
        const GAP: f32 = 4.0;
        let mut x = ROW_END + 8.0 - widths.iter().sum::<f32>() - GAP * 2.0;
        for (i, (name, w)) in names.iter().zip(&widths).enumerate() {
            let r = rect(x, y + (ROW_H - 28.0) / 2.0, *w, 28.0);
            let act = Act::Theme(i as u8);
            let on = self.flags.theme == i as u8;
            if on {
                p.fill(r, R_CTRL, t.track, 1.0);
            } else {
                self.wash(p, t, r, act);
            }
            let ink = if on || self.hot(act) { t.text } else { t.muted };
            p.text(name, Font::Label, r, ink, Align::Center, true);
            self.add(r, act);
            x += w + GAP;
        }
        y += ROW_H;

        // Accent: squares like the tick boxes under them, the chosen one ticked.
        label("Accent", y, 120.0);
        let n = gfx::ACCENTS.len();
        let step = 28.0;
        let cy = y + ROW_H / 2.0;
        for (i, (c, _)) in gfx::ACCENTS.iter().enumerate() {
            let cx = ROW_END - 8.0 - (n - 1 - i) as f32 * step;
            let act = Act::Accent(i);
            let r = icon_box(cx, cy);
            self.wash(p, t, r, act);
            p.fill(rect(cx - 8.0, cy - 8.0, 16.0, 16.0), R_SMALL, *c, 1.0);
            if self.flags.accent == i {
                tick(p, cx, cy);
            }
            self.add(r, act);
        }
        y += ROW_H;

        y += INSET;
        p.fill(rect(EDGE, y, WIDTH - EDGE * 2.0, 1.0), 0.0, t.line, 1.0);
        y += 1.0 + INSET;

        let ticks = [
            // Short labels: "Song title" is the song's title on the taskbar widget.
            ("Song title", Act::BandText, self.flags.band_text),
            ("Startup", Act::Startup, self.flags.startup),
            ("Media keys", Act::MediaKeys, self.flags.keys),
        ];
        for (text, act, on) in ticks {
            let row = rect(INSET, y, WIDTH - INSET * 2.0, ROW_H);
            self.wash(p, t, row, act);
            label(text, y, 200.0);
            tick_box(p, t, ROW_END, y + ROW_H / 2.0, on, self.hot(act));
            self.add(row, act);
            y += ROW_H;
        }

        // The account: who is signed in, and Sign out as a quiet text button like Quit (not the
        // whole row, so a stray click on the name doesn't sign out).
        if account {
            // Spotify's own word for the plan, once it has said; development-mode apps are often
            // not told.
            let mut plan = self.plan.clone();
            if let Some(c) = plan.get_mut(..1) {
                c.make_ascii_uppercase();
            }
            let who = if plan.is_empty() { "Spotify".to_string() } else { format!("Spotify {plan}") };
            let sw = 8.0 + p.g.measure("Sign out", Font::Label, 100.0).0.ceil() + 8.0;
            let b = rect(ROW_END + 8.0 - sw, y + (ROW_H - 28.0) / 2.0, sw, 28.0);
            label(&who, y, b.left - 12.0 - EDGE);
            self.wash(p, t, b, Act::SignOut);
            let ink = if self.hot(Act::SignOut) { t.text } else { t.muted };
            p.text("Sign out", Font::Label, rect(b.left + 8.0, b.top, sw - 16.0 + 2.0, 28.0), ink, Align::Left, true);
            self.add(b, Act::SignOut);
        }
        // Footer: the version and Quit, on the same bar as the player on the other screens.
        let fy = bottom - HEADER;
        p.fill(rect(0.0, fy - 1.0, WIDTH, HEADER + 1.0), 0.0, t.dock, 1.0);
        p.fill(rect(0.0, fy - 1.0, WIDTH, 1.0), 0.0, t.line, 1.0);
        // The version, which checks for an update when clicked (in the installed copy), with how
        // that went in its place.
        let version = match self.updates {
            Updates::Checking => "Checking\u{2026}".to_string(),
            Updates::UpToDate => "Up to date".to_string(),
            Updates::Off | Updates::Idle => concat!("Version ", env!("CARGO_PKG_VERSION")).to_string(),
        };
        let clickable = matches!(self.updates, Updates::Idle | Updates::UpToDate);
        let vw = p.g.measure(&version, Font::Small, 200.0).0.ceil();
        let vr = rect(EDGE - 8.0, fy + (HEADER - 28.0) / 2.0, vw + 16.0, 28.0);
        let hot = clickable && self.hot(Act::CheckUpdates);
        if clickable {
            self.wash(p, t, vr, Act::CheckUpdates);
        }
        p.text(&version, Font::Small, rect(EDGE, fy, vw + 2.0, HEADER), if hot { t.text } else { t.faint }, Align::Left, true);
        if clickable {
            self.add(vr, Act::CheckUpdates);
        }
        let qw = 8.0 + ICON + 6.0 + p.g.measure("Quit", Font::Label, 100.0).0.ceil() + 8.0;
        let quit = rect(ROW_END + 8.0 - qw, fy + (HEADER - 28.0) / 2.0, qw, 28.0);
        self.wash(p, t, quit, Act::Quit);
        // Quiet until under the pointer, like Sign out above.
        let ink = if self.hot(Act::Quit) { t.text } else { t.muted };
        p.icon(Icon::Power, quit.left + 8.0 + ICON / 2.0, fy + HEADER / 2.0, ICON, ink);
        p.text("Quit", Font::Label, rect(quit.left + 30.0, quit.top, qw - 30.0 - 8.0 + 2.0, 28.0), ink, Align::Left, true);
        self.add(quit, Act::Quit);
    }
}

/// The one hover fill, for rows and buttons on any surface, and its stronger one while pressed.
fn wash(p: &Paint, t: &Theme, r: D2D_RECT_F, held: bool) {
    let a = if t.dark { 0.07 } else { 0.06 };
    p.fill(r, R_CTRL, t.text, if held { a * 2.0 } else { a });
}

/// The square an icon button takes up, centred on (cx, cy).
fn icon_box(cx: f32, cy: f32) -> D2D_RECT_F {
    rect(cx - CTRL / 2.0, cy - CTRL / 2.0, CTRL, CTRL)
}

/// What floats above the rest (the volume pop-up and messages): a raised surface with an edge and
/// a soft shadow.
fn popover(p: &Paint, t: &Theme, r: D2D_RECT_F) {
    for s in 1..=4 {
        let s = s as f32 * 1.5;
        let shadow = D2D_RECT_F { left: r.left - s, top: r.top - s + 3.0, right: r.right + s, bottom: r.bottom + s + 3.0 };
        p.fill(shadow, R_POP + s, Rgb(0), if t.dark { 0.06 } else { 0.035 });
    }
    p.fill(r, R_POP, if t.dark { t.dock.mix(t.text, 0.05) } else { Rgb(0xFFFFFF) }, 1.0);
    p.outline(r, R_POP, t.edge.mix(t.text, 0.06), 1.0, 1.0);
}

/// A slider from `x.0` to `x.1`, filled to `frac`, with its handle when `handle`.
fn slider(p: &Paint, t: &Theme, x: (f32, f32), cy: f32, frac: f32, handle: bool) {
    p.fill(rect(x.0, cy - 2.0, x.1 - x.0, 4.0), 2.0, t.track, 1.0);
    let fx = x.0 + (x.1 - x.0) * frac;
    if frac > 0.0 {
        p.fill(rect(x.0, cy - 2.0, (fx - x.0).max(4.0), 4.0), 2.0, t.accent, 1.0);
    }
    if handle {
        p.circle(fx.clamp(x.0 + 6.0, x.1 - 6.0), cy, 6.0, t.text, 1.0);
    }
}

/// The tick on a filled 16-unit square: dark, which reads on every accent.
fn tick(p: &Paint, cx: f32, cy: f32) {
    p.polyline(&[(cx - 3.8, cy + 0.2), (cx - 1.1, cy + 2.9), (cx + 3.8, cy - 2.7)], Rgb(0x111113), 1.75);
}

/// A tick box whose right edge is at `right`, centred on `cy`: filled with the accent and ticked
/// when on, an outline (darker under the pointer) when off.
fn tick_box(p: &Paint, t: &Theme, right: f32, cy: f32, on: bool, hot: bool) {
    let r = rect(right - 16.0, cy - 8.0, 16.0, 16.0);
    if on {
        p.fill(r, R_SMALL, t.accent, 1.0);
        tick(p, right - 8.0, cy);
    } else {
        let edge = if hot { t.muted } else { t.faint };
        p.outline(r, R_SMALL, edge, 1.0, 1.0);
    }
}

fn clip_rect(r: D2D_RECT_F, c: D2D_RECT_F) -> D2D_RECT_F {
    D2D_RECT_F { left: r.left, right: r.right, top: r.top.max(c.top), bottom: r.bottom.min(c.bottom) }
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// m:ss, or h:mm:ss for an hour or more.
pub fn clock(ms: f64) -> String {
    let s = (ms.max(0.0) / 1000.0).floor() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
