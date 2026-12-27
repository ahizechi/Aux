//! The flyout's content: what it shows, how it is laid out and drawn, and which control is where.
//! Sizes are in layout units (1/96 inch); the window scales them to the monitor.
//!
//! Layout (the approved design, flyout C): a 48-unit header, then the playlists (or a playlist's
//! songs, the search, or Settings), with the player docked at the bottom.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use crate::arrange::Arrangement;
use crate::field::{plain, Field};
use crate::gfx::{self, rect, Align, Font, Gfx, Icon, Line, Paint, Rgb, Theme};
use crate::{glass, look};

pub const WIDTH: f32 = 300.0;
const HEADER: f32 = 48.0;
/// Space around the rows of a list.
const INSET: f32 = 6.0;
const ROW: f32 = 40.0;
const SONG_ROW: f32 = 44.0;
/// The line over each group of a search's results.
const HEAD_ROW: f32 = 30.0;
/// The fewest characters searched for without Enter.
pub const SEARCH_MIN: usize = 2;
/// How many songs from the user's own playlists show above Spotify's, until all are asked for.
pub const OWN_SHOWN: usize = 3;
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
/// The search box: its height, and where its text ends (the clear button follows).
const BOX_H: f32 = 30.0;
const BOX_TEXT_END: f32 = ROW_END - ICON / 2.0 - CTRL / 2.0 - 2.0;
/// Corners: covers, tick boxes and swatches; buttons and rows; and what floats above the rest.
const R_SMALL: f32 = 4.0;
const R_CTRL: f32 = 6.0;
const R_POP: f32 = 8.0;
/// The flyout's own corners as a sheet of glass.
const R_SHEET: f32 = 26.0;
/// How far the list fades out under the header and above the player, on glass.
const FADE: f32 = 16.0;
/// The scroll bar: how far in from the right edge it answers the pointer, how wide it is at rest
/// and in use, and the least height that is easy to take hold of.
const BAR_ZONE: f32 = 14.0;
const BAR: f32 = 3.0;
const BAR_HOT: f32 = 8.0;
const BAR_MIN: f32 = 32.0;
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
    /// Pin a playlist above the others, or unpin it.
    Pin(usize),
    Back,
    PlayAll,
    ShuffleAll,
    Track(usize),
    /// Play a song a search found in one of the user's own playlists, from that playlist.
    Own(usize),
    /// Show every song found in the user's own playlists.
    AllOwn,
    /// Open the search: for any song, or in the playlist open for one of its songs.
    Search,
    /// The box the search is typed in.
    SearchBox,
    ClearSearch,
    Settings,
    /// Settings: the theme (0 follows Windows, 1 light, 2 dark).
    Theme(u8),
    /// Settings: the accent colour (an index into `gfx::ACCENTS`).
    Accent(usize),
    /// Settings: the background takes its colour from the cover of the song playing.
    CoverColour,
    /// Settings: the flyout is one sheet of glass over the screen behind it.
    Glass,
    /// Settings: the playlists are in the user's own order (true) or as Spotify lists them.
    Sort(bool),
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
    /// The list's scroll bar: for the pointer only, the keyboard has the rows.
    ScrollBar,
}

impl Act {
    pub fn slider(self) -> bool {
        matches!(self, Act::Seek | Act::Volume)
    }

    /// A list row: the arrow keys move between these.
    fn row(self) -> bool {
        matches!(self, Act::Playlist(_) | Act::Track(_) | Act::Own(_))
    }

    /// The list row a control belongs to: a pin's playlist, or the row itself.
    fn on_row(self) -> Option<Act> {
        match self {
            Act::Pin(i) => Some(Act::Playlist(i)),
            a => a.row().then_some(a),
        }
    }

    /// The control's id for screen readers (MSAA child id): stable while the list changes.
    pub fn child_id(self) -> i32 {
        match self {
            Act::Playlist(i) => 100_000 + i as i32,
            Act::Track(i) => 200_000 + i as i32,
            Act::Own(i) => 300_000 + i as i32,
            Act::Pin(i) => 400_000 + i as i32,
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
            Act::CoverColour => 25,
            Act::Glass => 26,
            Act::Search => 27,
            Act::SearchBox => 28,
            Act::ClearSearch => 29,
            Act::AllOwn => 30,
            Act::Sort(custom) => 31 + i32::from(custom),
            // Not one of the controls: the flyout itself.
            Act::ScrollBar => 0,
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
    /// A box to type in.
    Text,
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
    /// Its place in Spotify's order.
    pub place: usize,
}

/// Whether a playlist address is the user's Liked Songs, which plays like a playlist but isn't one.
pub fn is_liked(uri: &str) -> bool {
    uri.starts_with("spotify:user:") && uri.ends_with(":collection")
}

/// Whether Spotify lists a playlist's songs: the user's own, and Liked Songs.
fn is_listed(pl: &Playlist) -> bool {
    pl.own || is_liked(&pl.uri)
}

/// How many songs a search found, in words.
fn songs_found(n: usize) -> String {
    match n {
        0 => NO_SONGS.into(),
        1 => "1 song found".into(),
        _ => format!("{} songs found", thousands(n as u64)),
    }
}

/// How well a song answers a search for `query` (as `plain` gives it), best first; None when a word
/// of it is in neither the name nor the artists.
fn rank(tr: &Track, query: &str) -> Option<u8> {
    let name = plain(&tr.name);
    let artists = plain(&tr.artists);
    if !query.split_whitespace().all(|w| name.contains(w) || artists.contains(w)) {
        return None;
    }
    Some(if name.starts_with(query) { 0 } else if name.contains(query) { 1 } else { 2 })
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
    /// Its album's cover, where the list shows one: Liked Songs (a playlist's rows have their
    /// numbers) and the songs a search found.
    pub img: String,
}

#[derive(Default)]
pub struct Tracks {
    pub items: Vec<Track>,
    pub readable: bool,
    pub loading: bool,
    /// Only the first songs are here, the rest being on their way.
    pub more: bool,
    /// The sign-in may not list them (Liked Songs, before that was asked for): offers to ask.
    pub ask: bool,
    pub msg: Option<String>,
}

/// A song a search found: it plays from its album.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub track: Track,
    pub album: String,
}

/// A song in one of the user's own playlists: the playlist's id and the song's place in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    pub list: String,
    pub at: usize,
}

/// The search box and what it found: on its own screen any song, and over an open playlist the
/// songs of that one. Kept only while the box is open.
#[derive(Default)]
pub struct Search {
    pub field: Field,
    /// How far the text has moved left to keep the caret in the box.
    shift: f32,
    /// The caret shows now (it blinks).
    pub caret: bool,
    /// The pointer is selecting text.
    pub selecting: bool,
    /// The first half of a character that is typed in two.
    pub high: Option<u16>,
    /// What was last asked for, and the number of that search: answers to others are dropped.
    pub asked: String,
    pub number: u32,
    pub loading: bool,
    pub found: Vec<Found>,
    pub msg: Option<String>,
    /// What the user's own playlists were looked through for, the songs that have it, and whether
    /// all of them show.
    pub looked: String,
    pub own: Vec<Own>,
    pub all: bool,
    /// Over an open playlist: the places of its songs that have what is typed.
    pub hits: Vec<usize>,
}

impl Search {
    /// What to search for.
    pub fn query(&self) -> String {
        self.field.text().trim().to_string()
    }

    /// The text laid out as it is drawn.
    pub fn line(&self, g: &Gfx) -> Option<Line> {
        g.line(self.field.units(), Font::Body, BOX_H)
    }

    /// The place in the text under `x`.
    pub fn at(&self, g: &Gfx, x: f32) -> usize {
        self.line(g).map_or(0, |l| l.at(x - TEXT_X + self.shift))
    }

    /// Drops the results, and the answer to a search on its way.
    pub fn forget(&mut self) {
        self.number += 1;
        self.asked.clear();
        self.loading = false;
        self.msg = None;
        self.looked.clear();
        self.own.clear();
        self.all = false;
        self.found.clear();
    }

    /// Drops the text too.
    pub fn end(&mut self) {
        *self = Search { number: self.number + 1, ..Default::default() };
    }

    /// What shows in place of Spotify's songs, when there are none and none are on their way.
    fn note(&self) -> Option<String> {
        if self.msg.is_some() {
            return self.msg.clone();
        }
        (!self.asked.is_empty() && !self.loading && self.found.is_empty()).then(|| NO_SONGS.to_string())
    }

    /// How many of the user's own songs show.
    fn own_rows(&self) -> usize {
        if self.all { self.own.len() } else { self.own.len().min(OWN_SHOWN) }
    }

    /// Where the results' parts start in the list: the user's own songs, the line over Spotify's
    /// and Spotify's songs.
    fn parts(&self) -> (f32, f32, f32) {
        let own = INSET + HEAD_ROW;
        let line = own + self.own_rows() as f32 * SONG_ROW;
        (own, line, line + HEAD_ROW)
    }
}

/// What the search says before anything is typed.
const SEARCH_HINT: &str = "Songs in your playlists, then any song on Spotify.";
const SEARCH_THIS: &str = "Search this playlist";
const SEARCHING: &str = "Searching";
const NO_SONGS: &str = "No songs found.";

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

/// The widest cover asked for, in pixels.
pub const COVER_MAX: u32 = 256;
/// How long a cover whose fetch failed waits before it is asked for again.
const COVER_RETRY: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Main,
    Playlist(usize),
    Search,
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
    pub cover_colour: bool,
    pub glass: bool,
}

/// A playlist being dragged to another place in the list.
#[derive(Clone, Copy)]
pub struct Carry {
    pub from: usize,
    /// Where it goes when let go.
    pub to: usize,
    /// The first and last places it can go.
    span: (usize, usize),
    /// How far down the row it is held, and where the pointer is.
    hold: f32,
    y: f32,
}

pub struct Ui {
    pub status: Status,
    pub status_msg: String,
    /// A sign-in is stored, so the player is expected to connect by itself.
    pub remembered: bool,
    pub playlists: Option<Vec<Playlist>>,
    pub playlists_msg: Option<String>,
    /// The order they are in.
    pub arranged: Arrangement,
    pub carry: Option<Carry>,
    /// Where the mouse button went down.
    pub pressed_at: (f32, f32),
    /// The account's Spotify plan as Spotify names it ("premium", "free"), once known.
    pub plan: String,
    pub tracks: HashMap<String, Tracks>,
    pub search: Search,
    /// The search box is open over the playlist open, for its songs.
    pub sifting: bool,
    /// Where that playlist was scrolled to before.
    pub songs_scroll: f32,
    pub now: Playing,
    /// The last playlist played (its URI), which songs Spotify adds after it can go into.
    pub home: String,
    /// A song is on its way into a playlist.
    pub adding: bool,
    pub volume: f32,
    pub muted_from: Option<f32>,
    /// The volume pop-up is open.
    pub vol_open: bool,
    /// The scroll bar is held, this far down from its top.
    pub grab: Option<f32>,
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
    /// The sheet of glass the flyout is made of while open, when Settings asks for it: where it was
    /// last pressed, how strongly it glows there, and Windows' transparency effects being off.
    pub sheet: Option<glass::Sheet>,
    pub touched: (f32, f32),
    pub glow: f32,
    pub frosted: bool,
    pub toast: Option<String>,
    /// The browser is asking whether Aux may list Liked Songs.
    pub allowing: bool,
    /// The cover whose colour the background has, and its hue and saturation.
    pub tint: Option<(String, (f32, f32))>,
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
    /// Where the search box's caret was last drawn, for Windows (an input method's window goes there).
    pub caret_at: Option<(f32, f32)>,
}

impl Ui {
    pub fn new(volume: f32, flags: Flags, remembered: bool) -> Ui {
        Ui {
            status: Status::Starting,
            status_msg: String::new(),
            remembered,
            playlists: None,
            playlists_msg: None,
            arranged: Arrangement::default(),
            carry: None,
            pressed_at: (0.0, 0.0),
            plan: String::new(),
            tracks: HashMap::new(),
            search: Search::default(),
            sifting: false,
            songs_scroll: 0.0,
            now: Playing::default(),
            home: String::new(),
            adding: false,
            volume,
            muted_from: None,
            vol_open: false,
            grab: None,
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
            sheet: None,
            touched: (0.0, 0.0),
            glow: 0.0,
            frosted: !crate::store::transparency_on(),
            toast: None,
            allowing: false,
            tint: None,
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
            caret_at: None,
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
            _ if self.over_bar(x, y) => return Some(Act::ScrollBar),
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
    /// wrapping round. The list counts once: Tab goes from its row, and that row's pin, to the next
    /// control.
    pub fn move_focus(&mut self, backwards: bool) {
        self.keyboard = true;
        let mut order: Vec<Act> = Vec::new();
        for &(_, a) in self.reachable() {
            // One stop for the list: the focused row, else the first row drawn.
            if a.row() {
                if order.iter().any(|o| o.row()) {
                    continue;
                }
                let here = self.focus.and_then(Act::on_row).filter(|f| self.hits.iter().any(|h| h.1 == *f));
                order.push(here.unwrap_or(a));
            } else if a.on_row().is_some_and(|row| !order.contains(&row)) {
                continue; // another row's pin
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

    /// The rows of the list that can be picked, top to bottom.
    fn rows(&self) -> Vec<Act> {
        let playable = |t: &Track| !t.uri.is_empty();
        match self.view {
            View::Main => (0..self.playlists.as_ref().map_or(0, |l| l.len())).map(Act::Playlist).collect(),
            View::Playlist(_) => (0..self.song_rows()).map(|r| self.song_at(r)).filter(|&j| self.song(j).is_some_and(|s| playable(s.0))).map(Act::Track).collect(),
            View::Search => {
                let s = &self.search;
                let found = s.found.iter().enumerate().filter(|(_, f)| playable(&f.track));
                (0..s.own_rows()).map(Act::Own).chain(found.map(|(j, _)| Act::Track(j))).collect()
            }
            View::Settings => Vec::new(),
        }
    }

    /// Where a row is in the list, and its height.
    fn row_place(&self, a: Act) -> Option<(f32, f32)> {
        let nth = |n: usize| (INSET + n as f32 * SONG_ROW, SONG_ROW);
        match (a, self.view) {
            (Act::Playlist(i) | Act::Pin(i), _) => Some((INSET + i as f32 * ROW, ROW)),
            (Act::Own(j), _) => Some((self.search.parts().0 + j as f32 * SONG_ROW, SONG_ROW)),
            (Act::Track(j), View::Search) => Some((self.search.parts().2 + j as f32 * SONG_ROW, SONG_ROW)),
            (Act::Track(j), _) if self.sifted() => self.search.hits.iter().position(|&h| h == j).map(nth),
            (Act::Track(j), _) => Some(nth(j)),
            _ => None,
        }
    }

    /// Up and Down on a list row: the row above or below (skipping songs that can't play), and
    /// from the first row to the search box. False when the focus isn't on a row.
    pub fn move_row(&mut self, up: bool) -> bool {
        let Some(a) = self.focus.and_then(Act::on_row) else { return false };
        self.keyboard = true;
        let rows = self.rows();
        let next = match rows.iter().position(|r| *r == a) {
            Some(0) if up => self.box_open().then_some(Act::SearchBox),
            Some(i) => rows.get(if up { i - 1 } else { i + 1 }).copied(),
            None => rows.first().copied(),
        };
        if let Some(n) = next {
            self.focus = Some(n);
        }
        self.reveal_focus();
        true
    }

    /// Puts the playlists in order again after a change to it, the focus staying on its playlist.
    pub fn arrange(&mut self) {
        let Some(lists) = self.playlists.as_mut() else { return };
        let on = match self.focus {
            Some(Act::Playlist(i) | Act::Pin(i)) => lists.get(i).map(|p| p.id.clone()),
            _ => None,
        };
        self.arranged.sort(lists);
        if let Some(at) = on.and_then(|id| lists.iter().position(|p| p.id == id)) {
            self.focus = Some(if matches!(self.focus, Some(Act::Pin(_))) { Act::Pin(at) } else { Act::Playlist(at) });
            if self.keyboard {
                self.reveal_focus();
            }
        }
    }

    /// Moves the playlist at `from` to `to`.
    pub fn shift(&mut self, from: usize, to: usize) {
        if let Some(lists) = &self.playlists {
            self.arranged.shift(lists, from, to);
            self.arrange();
        }
    }

    /// The place above or below the playlist the focus is on, if it can go there, and its own.
    pub fn next_place(&self, up: bool) -> Option<(usize, usize)> {
        let Some(Act::Playlist(i)) = self.focus.filter(|_| self.view == View::Main) else { return None };
        let (first, last) = self.arranged.span(self.playlists.as_ref()?, i)?;
        let to = if up { i.checked_sub(1)? } else { i + 1 };
        (first..=last).contains(&to).then_some((i, to))
    }

    /// Picks up the playlist the mouse button went down on, once the pointer, now at `y`, has moved
    /// far enough up or down to mean it.
    pub fn pick_up(&mut self, y: f32) -> bool {
        const SLOP: f32 = 5.0;
        let Some(Act::Playlist(from)) = self.pressed.filter(|_| self.view == View::Main) else { return false };
        let down = self.pressed_at.1;
        if (y - down).abs() < SLOP {
            return false;
        }
        let Some(span) = self.playlists.as_ref().and_then(|l| self.arranged.span(l, from)) else { return false };
        let hold = (down - self.list_top - INSET + self.scroll - from as f32 * ROW).clamp(0.0, ROW);
        self.carry = Some(Carry { from, to: from, span, hold, y });
        self.pressed = None;
        self.hover = None;
        self.goal = None;
        self.carry_to(y);
        true
    }

    /// The pointer is at `y` with a playlist held: finds the place under it.
    pub fn carry_to(&mut self, y: f32) {
        let (top, scroll) = (self.list_top + INSET, self.scroll);
        if let Some(c) = &mut self.carry {
            c.y = y;
            let middle = y - c.hold + ROW / 2.0 - top + scroll;
            c.to = ((middle / ROW).max(0.0) as usize).clamp(c.span.0, c.span.1);
        }
    }

    /// With a playlist held near the top or bottom of the list, scrolls it that way for one frame
    /// (`dt` seconds). Returns true while it is moving.
    pub fn carry_step(&mut self, dt: f32) -> bool {
        const EDGE_ZONE: f32 = 24.0;
        const SPEED: f32 = 360.0; // units a second, with the pointer at the edge or past it
        let Some(c) = self.carry else { return false };
        let above = self.list_top + EDGE_ZONE - c.y;
        let below = c.y - (self.list_top + self.list_height - EDGE_ZONE);
        let pull = if above > 0.0 { -above } else { below.max(0.0) };
        let before = self.scroll;
        self.scroll = (before + (pull / EDGE_ZONE).clamp(-1.0, 1.0) * SPEED * dt).clamp(0.0, self.max_scroll());
        self.carry_to(c.y);
        self.scroll != before
    }

    /// Whether the search box is open: on its own screen, or over the playlist open.
    pub fn box_open(&self) -> bool {
        self.view == View::Search || self.sifting
    }

    /// Whether typing goes to the search box.
    pub fn editing(&self) -> bool {
        self.box_open() && self.focus == Some(Act::SearchBox)
    }

    /// Down from the search box: the first song found.
    pub fn first_found(&mut self) {
        if let Some(&first) = self.rows().first() {
            self.keyboard = true;
            self.focus = Some(first);
            self.reveal_focus();
        }
    }

    /// Whether the open playlist shows only the songs that have what is typed.
    fn sifted(&self) -> bool {
        self.sifting && !self.search.query().is_empty()
    }

    /// What a search in the playlist open says when none of the songs here has what is typed.
    fn no_hits(&self) -> &'static str {
        let View::Playlist(i) = self.view else { return NO_SONGS };
        let more = self.playlist(i).and_then(|p| self.tracks.get(&p.id)).is_some_and(|t| t.more);
        if more { SEARCHING } else { NO_SONGS }
    }

    /// The songs of the playlist open.
    fn open_songs(&self) -> &[Track] {
        let View::Playlist(i) = self.view else { return &[] };
        self.playlist(i).and_then(|p| self.tracks.get(&p.id)).map_or(&[], |t| &t.items)
    }

    /// How many songs of the playlist open show, and the song in the `row`th place shown.
    fn song_rows(&self) -> usize {
        if self.sifted() { self.search.hits.len() } else { self.open_songs().len() }
    }
    fn song_at(&self, row: usize) -> usize {
        if self.sifted() { self.search.hits.get(row).copied().unwrap_or(usize::MAX) } else { row }
    }

    /// Which places of the playlist open are in view.
    fn songs_in_view(&self) -> std::ops::Range<usize> {
        let first = ((self.scroll - INSET) / SONG_ROW).floor().max(0.0) as usize;
        let last = ((self.scroll + self.list_height) / SONG_ROW).ceil() as usize + 1;
        first..last.min(self.song_rows())
    }

    /// Frees the covers that nothing shows any more: all but those of the playlists, the songs found,
    /// the songs in view, the song playing and `last`, the widget's playlist.
    pub fn tidy_art(&mut self, last: &str) {
        let own = self.search.own.iter().take(self.search.own_rows()).filter_map(|o| self.own_song(o)).map(|s| &s.1.img);
        let songs = self.songs_in_view().filter_map(|at| self.open_songs().get(self.song_at(at))).map(|t| &t.img);
        let lists = self.playlists.iter().flatten().map(|p| &p.img);
        let keep: HashSet<String> = self.search.found.iter().map(|f| &f.track.img).chain(own).chain(songs).chain(lists).cloned().collect();
        self.images.retain(|url, _| *url == self.now.img || url == last || keep.contains(url));
    }

    /// Whether there is anything to search: the library, or songs in the playlist open.
    pub fn searchable(&self) -> bool {
        self.library()
            && match self.view {
                View::Main | View::Search => true,
                View::Playlist(_) => !self.open_songs().is_empty(),
                View::Settings => false,
            }
    }

    /// The song at `own` and its playlist.
    pub fn own_song(&self, own: &Own) -> Option<(&Playlist, &Track)> {
        let pl = self.playlists.as_ref()?.iter().find(|p| p.id == own.list)?;
        Some((pl, self.tracks.get(&pl.id)?.items.get(own.at)?))
    }

    /// The playlists a search looks through, by their place among all of them, and their songs once
    /// asked for.
    fn own_lists(&self) -> impl Iterator<Item = (usize, &Playlist, Option<&Tracks>)> {
        let lists = self.playlists.iter().flatten().enumerate();
        lists.filter(|(_, p)| is_listed(p) && p.count != 0).map(|(i, p)| (i, p, self.tracks.get(&p.id)))
    }

    /// The next of those whose songs aren't here yet, unless one is on its way: they are asked for
    /// one at a time.
    pub fn next_unread(&self) -> Option<usize> {
        if self.own_lists().any(|(_, _, t)| t.is_some_and(|t| t.loading)) {
            return None;
        }
        self.own_lists().find(|(_, _, t)| t.is_none()).map(|(i, _, _)| i)
    }

    /// What the line over the user's own songs says when it isn't how many there are.
    fn own_note(&self) -> &'static str {
        let waiting = self.playlists.is_none() || self.own_lists().any(|(_, _, t)| t.is_none_or(|t| t.loading || t.more));
        if waiting && self.status != Status::Failed {
            SEARCHING
        } else if self.playlists.is_none() {
            "Didn\u{2019}t load"
        } else if self.own_lists().any(|(_, _, t)| t.is_none_or(|t| t.msg.is_some())) {
            "Some didn\u{2019}t load"
        } else if self.search.own.is_empty() {
            "None"
        } else {
            ""
        }
    }

    /// Looks for what is typed in the songs already here: the open playlist's, or all of the user's
    /// own playlists'. Done again when songs arrive, keeping the focus and the place in the list.
    pub fn look(&mut self) {
        let query = plain(&self.search.query());
        if self.sifting {
            self.search.hits = if query.is_empty() {
                Vec::new()
            } else {
                self.open_songs().iter().enumerate().filter(|(_, t)| rank(t, &query).is_some()).map(|(j, _)| j).collect()
            };
            return;
        }
        if self.view != View::Search {
            return;
        }
        // One letter is in every song: it is looked for only once asked for with Enter.
        let few = self.search.query().chars().count() < SEARCH_MIN && self.search.query() != self.search.asked;
        let query = if few { String::new() } else { query };
        let mut own: Vec<(u8, Own)> = Vec::new();
        for (_, pl, tracks) in self.own_lists().filter(|_| !query.is_empty()) {
            let mut seen = HashSet::new();
            for (at, tr) in tracks.map_or(&[][..], |t| &t.items).iter().enumerate() {
                if let Some(rank) = rank(tr, &query).filter(|_| !tr.uri.is_empty()) {
                    if seen.insert(tr.uri.as_str()) {
                        own.push((rank, Own { list: pl.id.clone(), at }));
                    }
                }
            }
        }
        own.sort_by_key(|o| o.0); // keeps the playlists' order within a rank
        let own: Vec<Own> = own.into_iter().map(|o| o.1).collect();
        if query != self.search.looked {
            self.search.all = false;
        } else if own == self.search.own {
            return;
        }
        let rows = self.search.own_rows();
        let focused = match self.focus {
            Some(Act::Own(j)) => self.search.own.get(j).cloned(),
            _ => None,
        };
        self.search.looked = query;
        self.search.own = own;
        if let Some(f) = focused {
            let at = self.search.own.iter().position(|o| *o == f).filter(|&j| j < self.search.own_rows());
            self.focus = Some(at.map_or(Act::SearchBox, Act::Own));
        }
        if self.scroll > 0.0 {
            self.scroll = (self.scroll + (self.search.own_rows() as f32 - rows as f32) * SONG_ROW).max(0.0);
        }
        self.hover = None;
        self.pressed = None;
    }

    /// Spotify's songs in the search were replaced: a press on one is off, and a list scrolled into
    /// them goes back to the top. The user's own songs above stay as they are.
    pub fn spotify_changed(&mut self) {
        if self.scroll > self.search.parts().1 {
            self.scroll_to(0.0);
        }
        self.hover = self.hover.filter(|a| !matches!(a, Act::Track(_)));
        self.pressed = self.pressed.filter(|a| !matches!(a, Act::Track(_)));
    }

    /// Whether the song playing is `tr`, from the playlist `pl`.
    fn plays_from(&self, pl: &Playlist, tr: &Track) -> bool {
        self.now.active && self.now.ctx == pl.uri && !tr.uri.is_empty() && tr.uri == self.now.uri
    }

    /// The song in row `j` of the list open, and whether it is the one playing.
    fn song(&self, j: usize) -> Option<(&Track, bool)> {
        let now = &self.now;
        match self.view {
            View::Playlist(p) => {
                let pl = self.playlist(p)?;
                let tr = self.tracks.get(&pl.id)?.items.get(j)?;
                Some((tr, self.plays_from(pl, tr)))
            }
            // A song found is that song wherever it plays from, and in the user's region.
            View::Search => {
                let tr = &self.search.found.get(j)?.track;
                Some((tr, now.active && !tr.uri.is_empty() && (tr.uri == now.uri || tr.uri == now.from)))
            }
            _ => None,
        }
    }

    /// Scrolls the focused list row into view.
    pub fn reveal_focus(&mut self) {
        let Some((y, h)) = self.focus.and_then(|f| self.row_place(f)) else { return };
        // The first row brings what is above it into view too.
        let first = self.rows().first() == self.focus.as_ref();
        let (top, bottom) = (if first { 0.0 } else { y - INSET }, y + h + INSET);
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
            // Whether it is pinned is its state.
            Act::Pin(i) => {
                let pl = self.playlist(i);
                (format!("Pin {}", pl.map_or("playlist", |p| &p.name)), Toggle(pl.is_some_and(|p| self.arranged.pinned(p))), None)
            }
            Act::Track(j) => {
                let Some((tr, playing)) = self.song(j) else { return (s("Song"), Button, None) };
                let mut name = if tr.artists.is_empty() { tr.name.clone() } else { format!("{} by {}", tr.name, tr.artists) };
                if playing {
                    name += ", playing";
                }
                (name, Button, None)
            }
            Act::Own(j) => {
                let Some((pl, tr)) = self.search.own.get(j).and_then(|o| self.own_song(o)) else { return (s("Song"), Button, None) };
                let by = if tr.artists.is_empty() { String::new() } else { format!(" by {}", tr.artists) };
                let playing = if self.plays_from(pl, tr) { ", playing" } else { "" };
                (format!("{}{by}, in {}{playing}", tr.name, pl.name), Button, None)
            }
            Act::AllOwn => (format!("Show all {} in your playlists", thousands(self.search.own.len() as u64)), Button, None),
            Act::AllowLiked => (s(ALLOW), Button, None),
            Act::Back => (s("Back"), Button, None),
            // Not "Play": the player's own button has that name.
            Act::PlayAll => (s("Play playlist"), Button, None),
            Act::ShuffleAll => (s("Shuffle play"), Button, None),
            Act::Search if self.view != View::Main => (s(SEARCH_THIS), Button, None),
            Act::Search => (s("Search"), Button, None),
            Act::SearchBox => (s(self.search_label()), Text, Some(self.search.field.text())),
            Act::ClearSearch => (s("Clear search"), Button, None),
            Act::Settings => (s("Settings"), Button, None),
            Act::Theme(i) => {
                let name = ["System theme", "Light theme", "Dark theme"][i.min(2) as usize];
                (s(name), Choice(self.flags.theme == i), None)
            }
            Act::Accent(i) => {
                const NAMES: [&str; 6] = ["Purple", "Blue", "Teal", "Green", "Orange", "Pink"];
                (format!("{} accent", NAMES.get(i).unwrap_or(&"Other")), Choice(self.flags.accent == i), None)
            }
            Act::CoverColour => (s("Cover colour"), Toggle(self.flags.cover_colour), None),
            Act::Glass => (s("Glass"), Toggle(self.flags.glass), None),
            Act::Sort(custom) => (s(if custom { "Sort by custom order" } else { "Sort by recent" }), Choice(self.arranged.custom == custom), None),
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
            Act::ScrollBar => (s("Scroll bar"), Slider, None),
        }
    }

    /// What the search box is for.
    fn search_label(&self) -> &'static str {
        if self.sifting { SEARCH_THIS } else { "Search songs" }
    }

    /// What the flyout is called for a screen reader.
    pub fn accessible_name(&self) -> &'static str {
        match self.view {
            View::Settings => "Aux settings",
            View::Playlist(_) => "Aux playlist",
            View::Search => "Aux search",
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
                View::Playlist(_) if self.sifted() && self.search.hits.is_empty() => Some(self.no_hits().into()),
                View::Playlist(_) if self.sifted() => Some(songs_found(self.search.hits.len())),
                View::Playlist(i) => self.playlist(i).and_then(|pl| {
                    let tracks = self.tracks.get(&pl.id)?;
                    if tracks.ask && self.allowing { Some(WAITING.into()) } else { songs_note(pl, tracks) }
                }),
                View::Search if self.search.looked.is_empty() => Some(SEARCH_HINT.into()),
                View::Search if self.search.loading || self.search.asked.is_empty() => Some(SEARCHING.into()),
                View::Search => {
                    let spotify = self.search.note().unwrap_or_else(|| songs_found(self.search.found.len()));
                    let own = self.search.own.len();
                    Some(if own == 0 { spotify } else { format!("{own} in your playlists. {spotify}") })
                }
                _ => None,
            },
            Status::Connecting => Some("Connecting".into()),
            Status::Waiting => Some("Finish in your browser".into()),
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

    /// Puts the list at `y`, ending any glide.
    pub fn scroll_to(&mut self, y: f32) {
        self.scroll = y.clamp(0.0, self.max_scroll());
        self.goal = None;
    }

    /// The scroll bar's top and height, when the list is longer than its space.
    fn bar(&self) -> Option<(f32, f32)> {
        let (content, over) = (self.content_height(), self.max_scroll());
        if over <= 0.5 || self.list_height < BAR_MIN * 2.0 {
            return None;
        }
        let track = self.list_height - 6.0;
        let h = (track * self.list_height / content).max(BAR_MIN);
        Some((self.list_top + 3.0 + (track - h) * (self.scroll / over).clamp(0.0, 1.0), h))
    }

    fn over_bar(&self, x: f32, y: f32) -> bool {
        (WIDTH - BAR_ZONE..WIDTH).contains(&x) && y >= self.list_top && y < self.list_top + self.list_height && self.bar().is_some()
    }

    /// Takes hold of the scroll bar at `y`. Pressed beside it, it comes to the pointer first.
    pub fn grab_bar(&mut self, y: f32) {
        let Some((top, h)) = self.bar() else { return };
        self.grab = Some(if y >= top && y < top + h { y - top } else { h / 2.0 });
        self.drag_bar(y);
    }

    /// Moves the list with the scroll bar held, the pointer now at `y`.
    pub fn drag_bar(&mut self, y: f32) {
        let (Some(grab), Some((_, h))) = (self.grab, self.bar()) else { return };
        let room = (self.list_height - 6.0 - h).max(1.0);
        self.scroll_to((y - grab - self.list_top - 3.0) / room * self.max_scroll());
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

    /// Moves the light under a press one frame (`dt` seconds) on. Returns true while it is changing.
    pub fn glow_step(&mut self, dt: f32) -> bool {
        if self.sheet.is_none() {
            return false;
        }
        let on = self.drag.is_some() || self.pressed.is_some_and(|a| self.held(a));
        self.glow = if on { (self.glow + dt / 0.09).min(1.0) } else { (self.glow - dt / 0.4).max(0.0) };
        self.glow != f32::from(u8::from(on))
    }

    fn content_height(&self) -> f32 {
        match self.view {
            View::Main => self.playlists.as_ref().map_or(0.0, |p| p.len() as f32 * ROW + INSET * 2.0),
            View::Playlist(_) if self.sifted() && self.search.hits.is_empty() => 0.0,
            View::Playlist(_) => self.song_rows() as f32 * SONG_ROW + INSET * 2.0,
            View::Search if self.search.looked.is_empty() => 0.0,
            // With nothing of Spotify's yet, room for the note.
            View::Search => self.search.parts().2 + (self.search.found.len() as f32 * SONG_ROW).max(56.0) + INSET,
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

    /// Whether the song playing is in a playlist; None until its songs are loaded.
    pub fn plays_in(&self, pl: &Playlist) -> Option<bool> {
        let n = &self.now;
        let songs = self.tracks.get(&pl.id).filter(|t| t.readable && !t.loading)?;
        // The same song from another album counts as being there.
        let same = |t: &Track| t.uri == n.uri || (!n.from.is_empty() && t.uri == n.from) || (t.name == n.name && t.artists == n.artists);
        Some(songs.items.iter().any(same))
    }

    /// The playlist the song playing can be added to: its `source`, when the song isn't in it.
    pub fn add_to(&self) -> Option<&Playlist> {
        let pl = self.source().filter(|_| self.now.uri.starts_with("spotify:track:")).and_then(|i| self.playlist(i))?;
        (self.plays_in(pl) == Some(false)).then_some(pl)
    }

    pub fn drop_bitmaps(&mut self) {
        for i in self.images.values_mut() {
            i.bmp = None;
        }
        if let Some(s) = &mut self.sheet {
            s.drop_bitmap();
        }
    }

    /// Forgets covers and song lists that were asked for but not delivered (the player page
    /// stopped), so they are asked for again.
    pub fn forget_pending(&mut self) {
        self.images.retain(|_, i| !i.px.is_empty());
        self.tracks.retain(|_, t| !t.loading && !t.more);
        if self.search.loading {
            self.search.loading = false;
            self.search.number += 1;
            self.search.msg = Some("Couldn\u{2019}t search. Press Enter to try again.".into());
        }
    }

    /// Asks for url at px pixels unless it is already here or on its way (the taskbar widget).
    pub fn request_cover(&mut self, url: &str, px: u32) {
        let retry = self.images.get(url).is_some_and(|i| i.failed.is_some_and(|t| t.elapsed() > COVER_RETRY));
        if !url.is_empty() && (retry || !self.images.contains_key(url)) {
            self.images.insert(url.to_string(), Img::default());
            self.want.push((url.to_string(), px.clamp(16, COVER_MAX)));
        }
    }

    /// The cover for `url` drawn `dip` units wide, once it has arrived.
    fn image(&mut self, p: &Paint, url: &str, dip: f32) -> Option<ID2D1Bitmap> {
        if url.is_empty() {
            return None;
        }
        // Dragging the scroll bar passes too many songs to fetch a cover for each: once it is let go.
        if self.grab.is_none() {
            self.request_cover(url, (dip * self.scale).ceil() as u32);
        }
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
        p.outline(r, R_CTRL, t.edge.mix(t.text, 0.12), (t.solid * 1.5).min(1.0), 1.0);
        p.text(label, font, r, t.text, Align::Center, true);
        self.add(r, a);
    }

    /// The width of a small outlined button for `label`.
    fn outlined_w(p: &Paint, label: &str) -> f32 {
        p.g.measure(label, Font::Label, 100.0).0.ceil() + 24.0
    }

    /// The hue and saturation the background takes from the cover playing. The colour before stays
    /// until the next song's cover is here, so changing song doesn't flash the plain background.
    fn cover_tint(&mut self) -> Option<(f32, f32)> {
        if !self.flags.cover_colour || !self.now.active {
            self.tint = None;
        } else if self.tint.as_ref().is_none_or(|(url, _)| *url != self.now.img) {
            match self.images.get(&self.now.img) {
                Some(i) if !i.px.is_empty() => self.tint = Some((self.now.img.clone(), look::cover_tint(&i.px))),
                Some(i) if i.failed.is_some() => self.tint = None,
                _ => {}
            }
        }
        self.tint.as_ref().map(|t| t.1)
    }

    pub fn render(&mut self, p: &Paint, t: &Theme, now: Instant) {
        let tint = self.cover_tint();
        let own = tint.map(|c| look::tinted(t, c));
        let t = own.as_ref().unwrap_or(t);
        let clear = Self::on_glass(t);
        let t = if self.glass_sheet(p, t) {
            &clear
        } else {
            if let Some(c) = tint {
                let (top, bottom) = look::backdrop(t.dark, c);
                look::gradient(p, rect(0.0, 0.0, WIDTH, self.viewport), top, bottom);
            }
            t
        };
        self.hits.clear();
        self.dock_top = None;
        self.caret_at = None;
        self.pop = None;
        let lib = self.library();
        if let View::Playlist(i) = self.view {
            if !lib || self.playlist(i).is_none() {
                self.view = View::Main;
                self.sifting = false;
            }
        }
        if self.view == View::Search && !lib {
            self.view = View::Main;
        }
        let top = HEADER + 1.0;
        let bottom = self.viewport;
        match self.view {
            View::Settings => {
                self.header_back(p, t, "Settings");
                self.header_line(p, t);
                self.settings(p, t, top, bottom);
            }
            _ if !lib => {
                // The screen itself says what is happening, so the header has no status.
                let signing_in = matches!(self.status, Status::SignedOut | Status::Waiting);
                self.header_main(p, t, if signing_in { "Sign in" } else { "Aux" }, false);
                self.header_line(p, t);
                self.signin(p, t, top, bottom);
            }
            view => {
                let dock = (bottom - DOCK).max(top);
                match view {
                    View::Playlist(i) if !self.sifting => self.header_songs(p, t, i),
                    View::Playlist(_) => self.header_search(p, t),
                    View::Search => self.header_search(p, t),
                    _ => self.header_main(p, t, "Playlists", true),
                }
                self.header_line(p, t);
                let mut list_top = top;
                if self.status == Status::Failed {
                    list_top += INSET + self.banner(p, t, top);
                }
                match view {
                    View::Playlist(i) => self.songs(p, t, i, list_top, dock),
                    View::Search => self.found(p, t, list_top, dock),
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
            self.popover(p, t, r);
            p.text(&msg, Font::Small, rect(r.left + 11.0, r.top, w - 22.0, 36.0), t.text, Align::Center, true);
        }
    }

    /// Draws the sheet of glass and the light under a press, if the flyout is made of it.
    fn glass_sheet(&mut self, p: &Paint, t: &Theme) -> bool {
        let g = self.glass(t, R_SHEET);
        let Some(sheet) = &mut self.sheet else { return false };
        if sheet.draw(p, &g).is_err() {
            self.sheet = None;
            return false;
        }
        if self.glow > 0.0 {
            let a = self.glow * if t.dark { 0.10 } else { 0.45 };
            p.light(rect(0.0, 0.0, WIDTH, self.viewport), R_SHEET, self.touched, 110.0, a);
        }
        true
    }

    /// The line under the header; on glass the list fades out there instead.
    fn header_line(&self, p: &Paint, t: &Theme) {
        if self.sheet.is_none() {
            p.fill(rect(0.0, HEADER, WIDTH, 1.0), 0.0, t.line, t.solid);
        }
    }

    /// The surface of the bar at the foot, from `y` down: on glass only a line inside the margins.
    fn foot(&self, p: &Paint, t: &Theme, y: f32) {
        if self.sheet.is_some() {
            p.fill(rect(EDGE, y, WIDTH - EDGE * 2.0, 1.0), 0.0, t.line, t.solid);
        } else {
            p.fill(rect(0.0, y, WIDTH, self.viewport - y), 0.0, t.dock, 1.0);
            p.fill(rect(0.0, y, WIDTH, 1.0), 0.0, t.line, 1.0);
        }
    }

    /// The keyboard focus: a ring in the text colour just outside the control, round for the
    /// round ones. Shown only while the keyboard is in use, and only for a control drawn now.
    fn focus_ring(&self, p: &Paint, t: &Theme) {
        if !self.keyboard {
            return;
        }
        // The search box has its caret instead.
        let Some(f) = self.focus.filter(|f| *f != Act::SearchBox) else { return };
        let Some(&(r, _)) = self.reachable().iter().find(|h| h.1 == f) else { return };
        let r = D2D_RECT_F { left: r.left - 2.0, top: r.top - 2.0, right: r.right + 2.0, bottom: r.bottom + 2.0 };
        let radius = match f {
            Act::Toggle | Act::Seek | Act::Volume => (r.bottom - r.top) / 2.0,
            _ => R_CTRL + 2.0,
        };
        p.outline(r, radius, t.text, 0.9, 2.0);
    }

    // ---- Headers --------------------------------------------------------------------------------

    /// The screen's title, "Connecting" until the player is ready (with `status`; the banner says
    /// when it is offline) and the Search and Settings buttons.
    fn header_main(&mut self, p: &Paint, t: &Theme, title: &str, status: bool) {
        p.text(title, Font::Strong, rect(EDGE, 0.0, 120.0, HEADER), t.text, Align::Left, true);
        let gear = icon_box(ROW_END - ICON / 2.0, HEADER / 2.0);
        let mut first = gear;
        if self.library() {
            first = rect(gear.left - CTRL, gear.top, CTRL, CTRL);
            self.button(p, t, first, Act::Search, true);
            p.icon(Icon::Search, first.left + CTRL / 2.0, HEADER / 2.0, ICON, if self.hot(Act::Search) { t.text } else { t.muted });
        }
        self.button(p, t, gear, Act::Settings, true);
        p.icon(Icon::Sliders, ROW_END - ICON / 2.0, HEADER / 2.0, ICON, if self.hot(Act::Settings) { t.text } else { t.muted });
        if status && !matches!(self.status, Status::Ready | Status::Failed) {
            let word = "Connecting";
            let w = p.g.measure(word, Font::Small, 200.0).0.ceil();
            let right = first.left - 8.0;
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

    /// Back, then the search box: its text, with the caret and what is selected, and a button that
    /// empties it.
    fn header_search(&mut self, p: &Paint, t: &Theme) {
        self.back_button(p, t);
        let y = (HEADER - BOX_H) / 2.0;
        let r = rect(TEXT_X - 8.0, y, WIDTH - INSET - (TEXT_X - 8.0), BOX_H);
        p.fill(r, R_CTRL, t.track, t.solid);
        self.add(r, Act::SearchBox);
        let editing = self.editing();
        let w = BOX_TEXT_END - TEXT_X;
        if self.search.field.is_empty() {
            p.text(self.search_label(), Font::Body, rect(TEXT_X, y, w, BOX_H), t.muted, Align::Left, true);
        } else {
            let clear = icon_box(ROW_END - ICON / 2.0, HEADER / 2.0);
            self.button(p, t, clear, Act::ClearSearch, true);
            p.icon(Icon::Clear, ROW_END - ICON / 2.0, HEADER / 2.0, ICON, if self.hot(Act::ClearSearch) { t.text } else { t.muted });
        }
        let Some(line) = self.search.line(p.g) else { return };
        let caret = line.x(self.search.field.caret());
        let end = line.x(self.search.field.units().len());
        self.search.shift = self.search.shift.clamp((caret - w + 1.0).max(0.0), caret.max(0.0)).min((end - w + 1.0).max(0.0));
        let x = TEXT_X - self.search.shift;
        p.clip(rect(TEXT_X - 1.0, y, w + 2.0, BOX_H));
        let selection = self.search.field.selection();
        if editing && !selection.is_empty() {
            for (left, width) in line.spans(selection) {
                p.fill(rect(x + left, y + 5.0, width, BOX_H - 10.0), 2.0, t.accent, 0.4);
            }
        }
        p.line(&line, x, y, t.text);
        if editing && self.search.caret {
            p.fill(rect(self.on_pixel(x + caret), y + 6.0, 1.0, BOX_H - 12.0), 0.0, t.text, 1.0);
        }
        p.unclip();
        self.caret_at = editing.then_some((x + caret, y + 6.0));
    }

    fn on_pixel(&self, x: f32) -> f32 {
        (x * self.scale).round() / self.scale
    }

    /// Back, the playlist's name, then search, play and shuffle play, as icons like every other header's.
    fn header_songs(&mut self, p: &Paint, t: &Theme, i: usize) {
        let name = self.playlist(i).map(|p| p.name.clone()).unwrap_or_default();
        self.back_button(p, t);
        let cy = HEADER / 2.0;
        let shuffle = icon_box(ROW_END - ICON / 2.0, cy);
        let play = rect(shuffle.left - CTRL, shuffle.top, CTRL, CTRL);
        let mut first = play;
        if self.searchable() {
            first = rect(play.left - CTRL, play.top, CTRL, CTRL);
            self.button(p, t, first, Act::Search, true);
            p.icon(Icon::Search, first.left + CTRL / 2.0, cy, ICON, if self.hot(Act::Search) { t.text } else { t.muted });
        }
        p.text(&name, Font::Strong, rect(TEXT_X, 0.0, first.left - 8.0 - TEXT_X, HEADER), t.text, Align::Left, true);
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
        if self.sheet.is_some() {
            p.fill(r, R_CTRL, t.text, 0.08);
        } else {
            p.fill(r, R_CTRL, t.dock, 1.0);
            p.outline(r, R_CTRL, t.edge, 1.0, 1.0);
        }
        p.text(&msg, Font::Small, rect(r.left + 8.0, r.top + (h - th) / 2.0, tw, th + 2.0), t.text, Align::Left, false);
        let b = rect(r.right - 6.0 - w, r.top + (h - 28.0) / 2.0, w, 28.0);
        self.outlined(p, t, b, "Retry", Font::Label, Act::Retry);
        h
    }

    // ---- Lists ----------------------------------------------------------------------------------

    /// Grey placeholder rows while the playlists, a playlist's `songs` or a search load, shaped like
    /// the rows that will replace them: with `covers`, or a number in their place.
    fn skeleton(&self, p: &Paint, t: &Theme, top: f32, bottom: f32, songs: bool, covers: bool) {
        const W: [f32; 8] = [120.0, 90.0, 140.0, 100.0, 80.0, 130.0, 70.0, 110.0];
        let row = if songs { SONG_ROW } else { ROW };
        let mut y = top + INSET;
        let mut i = 0;
        while y + row <= bottom {
            let w = W[i % W.len()];
            if covers {
                p.fill(rect(EDGE, y + (row - SLOT) / 2.0, SLOT, SLOT), R_SMALL, t.track, t.solid);
            } else {
                p.fill(rect(EDGE + SLOT / 2.0 - 5.0, y + 18.0, 10.0, 8.0), R_SMALL, t.track, t.solid);
            }
            if songs {
                p.fill(rect(TEXT_X, y + 10.0, w, 9.0), R_SMALL, t.track, t.solid);
                p.fill(rect(TEXT_X, y + 27.0, w * 0.6, 8.0), R_SMALL, t.track, t.solid);
            } else {
                p.fill(rect(TEXT_X, y + 15.0, w, 10.0), R_SMALL, t.track, t.solid);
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
                self.skeleton(p, t, top, bottom, false, true);
            }
            return;
        };
        if n == 0 {
            self.note(p, t, "No playlists yet. Make one in Spotify.", top);
            return;
        }
        let clip = rect(0.0, top, WIDTH, self.list_height);
        let soft = self.clip_list(p, clip);
        let first = ((self.scroll - INSET) / ROW).floor().max(0.0) as usize;
        let last = (((self.scroll + self.list_height) / ROW).ceil() as usize + 1).min(n);
        for at in first..last {
            // While one is dragged, the others make room for it where it would go.
            let i = match self.carry {
                Some(c) if at == c.to => continue,
                Some(c) => {
                    let i = if at > c.to { at - 1 } else { at };
                    if i >= c.from { i + 1 } else { i }
                }
                None => at,
            };
            let y = top + INSET + at as f32 * ROW - self.scroll;
            self.list_row(p, t, clip, i, y);
        }
        p.unclip_soft(soft);
        if let Some(c) = self.carry {
            let y = (c.y - c.hold).min(bottom - ROW).max(top);
            self.popover(p, t, rect(INSET, y, WIDTH - INSET * 2.0, ROW));
            self.list_row(p, t, clip, c.from, y);
        }
        self.scrollbar(p, t);
    }

    /// The playlist at `i`, drawn at `y`: its cover and name, then how many songs it has (or the bars
    /// when it is playing), with a pin before that if it is pinned. Under the pointer or the
    /// keyboard's focus the button to pin or unpin it takes their place.
    fn list_row(&mut self, p: &Paint, t: &Theme, clip: D2D_RECT_F, i: usize, y: f32) {
        let Some(pl) = self.playlist(i).cloned() else { return };
        let (act, pin) = (Act::Playlist(i), Act::Pin(i));
        let row = rect(INSET, y, WIDTH - INSET * 2.0, ROW);
        self.wash(p, t, row, if self.hot(pin) { pin } else { act });
        let cover = rect(EDGE, y + (ROW - SLOT) / 2.0, SLOT, SLOT);
        match self.image(p, &pl.img, SLOT) {
            Some(b) => p.image(&b, cover, R_SMALL),
            None => {
                p.fill(cover, R_SMALL, t.track, t.solid);
                // No cover at all (an empty playlist), rather than one still on its way.
                if is_liked(&pl.uri) {
                    p.icon(Icon::Heart, cover.left + SLOT / 2.0, y + ROW / 2.0, ICON, t.muted);
                } else if pl.img.is_empty() {
                    p.icon(Icon::Note, cover.left + SLOT / 2.0, y + ROW / 2.0, 14.0, t.faint);
                }
            }
        }
        let playing = self.now.active && self.now.ctx == pl.uri;
        let can_pin = !is_liked(&pl.uri);
        let pinned = can_pin && self.arranged.pinned(&pl);
        let at_it = |a: Option<Act>| a == Some(act) || a == Some(pin);
        let button = can_pin && self.carry.is_none() && (at_it(self.hover) || self.keyboard && at_it(self.focus));
        let spot = icon_box(ROW_END - ICON / 2.0, y + ROW / 2.0);
        let right = if button { spot.left - 4.0 } else { row.right - 8.0 };
        let mut side = if playing {
            p.icon(Icon::Bars, right - 6.0, y + ROW / 2.0, 12.0, t.accent_text);
            12.0
        } else if pl.count >= 0 && !button {
            let c = thousands(pl.count as u64);
            let w = p.g.measure(&c, Font::Small, 100.0).0.ceil();
            p.text(&c, Font::Small, rect(right - w - 2.0, y, w + 2.0, ROW), t.faint, Align::Right, true);
            w
        } else {
            0.0
        };
        if pinned && !button {
            side += if side > 0.0 { 8.0 } else { 0.0 };
            p.icon(Icon::Pinned, right - side - 6.0, y + ROW / 2.0, 12.0, t.faint);
            side += 12.0;
        }
        let tx = TEXT_X;
        // One accent mark per row: the bars; the name stays in the text colour.
        p.text(&pl.name, Font::Body, rect(tx, y, right - side - 12.0 - tx, ROW), t.text, Align::Left, true);
        if row.bottom > clip.top && row.top < clip.bottom {
            self.add(clip_rect(row, clip), act);
            if button {
                self.wash(p, t, spot, pin);
                p.icon(if pinned { Icon::Pinned } else { Icon::Pin }, ROW_END - ICON / 2.0, y + ROW / 2.0, ICON, if self.hot(pin) { t.text } else { t.muted });
            }
            // There for a screen reader on every row, drawn or not.
            if can_pin && spot.bottom > clip.top && spot.top < clip.bottom {
                self.add(clip_rect(spot, clip), pin);
            }
        }
    }

    fn songs(&mut self, p: &Paint, t: &Theme, i: usize, top: f32, bottom: f32) {
        let Some(pl) = self.playlist(i).cloned() else { return };
        self.list_top = top;
        self.list_height = (bottom - top).max(0.0);
        self.keep_in_range();
        let liked = is_liked(&pl.uri);
        let Some(tracks) = self.tracks.get(&pl.id) else {
            self.skeleton(p, t, top, bottom, true, liked);
            return;
        };
        if tracks.loading {
            self.skeleton(p, t, top, bottom, true, liked);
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
        if self.song_rows() == 0 {
            self.note(p, t, self.no_hits(), top);
            return;
        }
        let clip = rect(0.0, top, WIDTH, self.list_height);
        let soft = self.clip_list(p, clip);
        for at in self.songs_in_view() {
            let j = self.song_at(at);
            let Some((tr, current)) = self.song(j).map(|(tr, c)| (tr.clone(), c)) else { break };
            let y = top + INSET + at as f32 * SONG_ROW - self.scroll;
            // Liked Songs come from anywhere, so their albums' covers tell them apart, not numbers.
            if liked {
                self.found_row(p, t, clip, y, Act::Track(j), &tr, &tr.artists, &tr.img, current);
                continue;
            }
            let row = rect(INSET, y, WIDTH - INSET * 2.0, SONG_ROW);
            let playable = !tr.uri.is_empty();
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
            Self::song_text(p, t, &tr, &tr.artists, y, false);
            if playable && row.bottom > clip.top && row.top < clip.bottom {
                self.add(clip_rect(row, clip), Act::Track(j));
            }
        }
        p.unclip_soft(soft);
        self.scrollbar(p, t);
    }

    /// A song row's name, the line `under` it and its length, with the bars in place of the length
    /// when `bars`.
    fn song_text(p: &Paint, t: &Theme, tr: &Track, under: &str, y: f32, bars: bool) {
        let right = WIDTH - INSET - 8.0;
        let side = if bars {
            p.icon(Icon::Bars, right - 6.0, y + SONG_ROW / 2.0, 12.0, t.accent_text);
            12.0
        } else if tr.ms > 0 {
            let len = clock(tr.ms as f64);
            let w = p.g.measure(&len, Font::Small, 100.0).0.ceil();
            p.text(&len, Font::Small, rect(right - w - 2.0, y, w + 2.0, SONG_ROW), t.faint, Align::Right, true);
            w
        } else {
            0.0
        };
        let tw = right - side - 12.0 - TEXT_X;
        let ink = if tr.uri.is_empty() { t.faint } else { t.text };
        p.text(&tr.name, Font::Body, rect(TEXT_X, y + 5.5, tw, 17.0), ink, Align::Left, true);
        p.text(under, Font::Small, rect(TEXT_X, y + 22.5, tw, 16.0), t.muted, Align::Left, true);
    }

    /// What a search found: the songs in the user's own playlists, each with its playlist's cover
    /// and name, then Spotify's, each with its album's cover. The last results stay while the next
    /// search is on its way.
    fn found(&mut self, p: &Paint, t: &Theme, top: f32, bottom: f32) {
        self.list_top = top;
        self.list_height = (bottom - top).max(0.0);
        self.keep_in_range();
        if self.search.looked.is_empty() {
            self.note(p, t, SEARCH_HINT, top);
            return;
        }
        let clip = rect(0.0, top, WIDTH, self.list_height);
        let soft = self.clip_list(p, clip);
        let (own, line, found) = self.search.parts();
        let from = top - self.scroll;
        self.own_line(p, t, from + INSET, clip);
        for j in 0..self.search.own_rows() {
            let y = from + own + j as f32 * SONG_ROW;
            let Some((pl, tr)) = self.search.own.get(j).and_then(|o| self.own_song(o)) else { break };
            let (tr, current) = (tr.clone(), self.plays_from(pl, tr));
            // The playlist first: it is where the song goes on from.
            let under = if tr.artists.is_empty() { pl.name.clone() } else { format!("{} \u{B7} {}", pl.name, tr.artists) };
            // Liked Songs has no cover of its own, so there each song has its album's.
            let img = if is_liked(&pl.uri) { tr.img.clone() } else { pl.img.clone() };
            self.found_row(p, t, clip, y, Act::Own(j), &tr, &under, &img, current);
        }
        Self::group_line(p, t, from + line, "Spotify");
        if let Some(msg) = self.search.note() {
            p.text(&msg, Font::Body, rect(EDGE, from + found + 6.0, WIDTH - EDGE * 2.0, 50.0), t.muted, Align::Left, false);
        } else if self.search.found.is_empty() {
            self.skeleton(p, t, from + found - INSET, bottom, true, true);
        }
        for j in 0..self.search.found.len() {
            let y = from + found + j as f32 * SONG_ROW;
            let Some((tr, current)) = self.song(j).map(|(tr, c)| (tr.clone(), c)) else { break };
            self.found_row(p, t, clip, y, Act::Track(j), &tr, &tr.artists, &tr.img, current);
        }
        p.unclip_soft(soft);
        self.scrollbar(p, t);
    }

    /// The line over a group of results.
    fn group_line(p: &Paint, t: &Theme, y: f32, name: &str) {
        p.text(name, Font::Label, rect(EDGE, y, WIDTH - EDGE * 2.0, HEAD_ROW), t.muted, Align::Left, true);
    }

    /// The line over the user's own songs: at its right, showing all of them when there are more, or
    /// how the search is going.
    fn own_line(&mut self, p: &Paint, t: &Theme, y: f32, clip: D2D_RECT_F) {
        Self::group_line(p, t, y, "Your playlists");
        let more = self.search.own.len() > self.search.own_rows();
        let word = if more { format!("Show all {}", thousands(self.search.own.len() as u64)) } else { self.own_note().to_string() };
        if word.is_empty() {
            return;
        }
        let w = p.g.measure(&word, Font::Small, 200.0).0.ceil();
        let r = rect(ROW_END - w - 8.0, y + 3.0, w + 16.0, HEAD_ROW - 6.0);
        if more {
            self.wash(p, t, r, Act::AllOwn);
            if r.bottom > clip.top && r.top < clip.bottom {
                self.add(clip_rect(r, clip), Act::AllOwn);
            }
        }
        let ink = if more && self.hot(Act::AllOwn) { t.text } else { t.muted };
        p.text(&word, Font::Small, r, ink, Align::Center, true);
    }

    /// A song's row with a cover (a note in its place when there is none), its text and its hit area.
    #[allow(clippy::too_many_arguments)]
    fn found_row(&mut self, p: &Paint, t: &Theme, clip: D2D_RECT_F, y: f32, a: Act, tr: &Track, under: &str, img: &str, current: bool) {
        let row = rect(INSET, y, WIDTH - INSET * 2.0, SONG_ROW);
        if row.bottom <= clip.top || row.top >= clip.bottom {
            return;
        }
        let playable = !tr.uri.is_empty();
        if playable {
            self.wash(p, t, row, a);
        }
        let cover = rect(EDGE, y + (SONG_ROW - SLOT) / 2.0, SLOT, SLOT);
        match self.image(p, img, SLOT) {
            Some(b) => p.image(&b, cover, R_SMALL),
            None => {
                p.fill(cover, R_SMALL, t.track, t.solid);
                if img.is_empty() {
                    p.icon(Icon::Note, cover.left + SLOT / 2.0, y + SONG_ROW / 2.0, 14.0, t.muted);
                }
            }
        }
        Self::song_text(p, t, tr, under, y, current);
        if playable {
            self.add(clip_rect(row, clip), a);
        }
    }

    /// Clips to the list: on glass it fades out at both ends instead of being cut off.
    fn clip_list(&self, p: &Paint, clip: D2D_RECT_F) -> bool {
        if self.sheet.is_none() {
            p.clip(clip);
            return false;
        }
        p.clip_soft(clip, FADE, (self.scroll / FADE).min(1.0))
    }

    /// The flyout's glass, as a piece with corners of `radius`.
    fn glass(&self, t: &Theme, radius: f32) -> glass::Glass {
        glass::Glass {
            dark: t.dark,
            radius,
            tint: if t.dark { t.dock.mix(Rgb(0), 0.5) } else { t.dock.mix(Rgb(0xFFFFFF), 0.6) },
            frosted: self.frosted,
        }
    }

    /// The colours of what is on glass: whatever is passing behind takes some of their contrast.
    fn on_glass(t: &Theme) -> Theme {
        let ink = t.muted.mix(t.text, 0.5);
        // The dark theme's accents are no lighter than they need to be on its own background.
        let accent_text = if t.dark { t.accent_text.mix(t.text, 0.2) } else { t.accent_text };
        Theme { muted: ink, faint: ink, track: t.text, line: t.text, edge: t.text, solid: 0.14, accent_text, ..*t }
    }

    /// What floats above the rest (the volume pop-up and messages): glass too when the flyout is.
    fn popover(&self, p: &Paint, t: &Theme, r: D2D_RECT_F) {
        if self.sheet.is_none() || glass::draw(p, r, &self.glass(t, (r.bottom - r.top) / 2.0)).is_err() {
            popover(p, t, r);
        }
    }

    /// The scroll bar: thin at rest, wider under the pointer and while held.
    fn scrollbar(&self, p: &Paint, t: &Theme) {
        let Some((y, h)) = self.bar() else { return };
        let hot = self.grab.is_some() || self.hover == Some(Act::ScrollBar);
        let w = if hot { BAR_HOT } else { BAR };
        p.fill(rect(WIDTH - 2.0 - w, y, w, h), w / 2.0, t.muted, if self.grab.is_some() { 0.9 } else if hot { 0.65 } else { 0.4 });
    }

    // ---- The docked player ----------------------------------------------------------------------

    /// The player, top to bottom: the song (cover, title and artist, a plus when it isn't in the
    /// playlist it followed, and the speaker button that opens the volume pop-up); the seek bar with
    /// the times under it; then shuffle, previous, play or pause, next and repeat, spread across the
    /// width.
    fn dock(&mut self, p: &Paint, t: &Theme, y0: f32, now: Instant) {
        self.foot(p, t, y0);
        let live = self.now.active;
        let dur = self.now.dur_ms;
        let off = |c: Rgb| if live { c } else { c.mix(t.dock, 0.55) };
        let (left, right) = (EDGE, ROW_END);

        // 1. The song: the cover, the title and artist, and the speaker at the right edge.
        let cover = rect(left, y0 + 1.0 + 12.0, COVER, COVER);
        let cy = cover.top + COVER / 2.0;
        let img = self.now.img.clone();
        match self.image(p, &img, COVER).filter(|_| live) {
            Some(b) => p.image(&b, cover, R_SMALL),
            None => {
                p.fill(cover, R_SMALL, t.track, t.solid);
                p.icon(Icon::Note, cover.left + COVER / 2.0, cy, ICON, t.faint);
            }
        }
        let (title, sub) = match self.status {
            _ if live => (self.now.name.as_str(), self.now.artists.as_str()),
            Status::Ready => ("Nothing playing", "Pick a playlist"),
            // The banner says why, or on the playlists the header says it is connecting.
            Status::Failed => ("Nothing playing", ""),
            _ if self.view == View::Main => ("Nothing playing", ""),
            _ => ("Connecting\u{2026}", ""),
        };
        // The speaker's icon ends on the right edge, like the counts in the list.
        let speaker = icon_box(right - ICON / 2.0, cy);
        let tx = cover.right + 10.0;
        let plus = self.add_to().is_some().then(|| rect(speaker.left - CTRL, speaker.top, CTRL, CTRL));
        let tw = plus.unwrap_or(speaker).left - 6.0 - tx;
        let ty = if sub.is_empty() { cy - 8.5 } else { cy - 17.0 };
        p.text(title, Font::BodyMedium, rect(tx, ty, tw, 17.0), t.text, Align::Left, true);
        p.text(sub, Font::Small, rect(tx, cy + 1.0, tw, 16.0), t.muted, Align::Left, true);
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
        self.slider(p, t, (left, right), sy, frac, timed && self.hot(Act::Seek));
        if timed {
            self.add(rect(left - 6.0, sy - 8.0, right - left + 12.0, 16.0), Act::Seek);
        }
        let (elapsed, total) = if timed { (clock(pos), clock(dur)) } else { ("-:--".to_string(), "-:--".to_string()) };
        let ty = sy + 6.0;
        let ink = off(t.faint);
        p.text(&elapsed, Font::Tiny, rect(left, ty, 60.0, 13.0), ink, Align::Left, true);
        p.text(&total, Font::Tiny, rect(right - 60.0, ty, 60.0, 13.0), ink, Align::Right, true);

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
        self.popover(p, t, r);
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
        self.slider(p, t, (v0, v1), cy, vol.clamp(0.0, 1.0), true);
        self.add(rect(v0 - 6.0, cy - 10.0, v1 - v0 + 12.0, 20.0), Act::Volume);
        let level = format!("{}%", (vol.clamp(0.0, 1.0) * 100.0).round() as u32);
        p.text(&level, Font::Tiny, rect(r.right - 12.0 - 30.0, cy - 7.0, 30.0, 14.0), t.faint, Align::Right, true);
    }

    /// A slider from `x.0` to `x.1`, filled to `frac`, with its handle when `handle`.
    fn slider(&self, p: &Paint, t: &Theme, x: (f32, f32), cy: f32, frac: f32, handle: bool) {
        p.fill(rect(x.0, cy - 2.0, x.1 - x.0, 4.0), 2.0, t.track, t.solid);
        let fx = x.0 + (x.1 - x.0) * frac;
        if frac > 0.0 {
            p.fill(rect(x.0, cy - 2.0, (fx - x.0).max(4.0), 4.0), 2.0, t.accent, 1.0);
        }
        if handle {
            p.circle(fx.clamp(x.0 + 6.0, x.1 - 6.0), cy, 6.0, t.text, 1.0);
        }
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
                "Aux signs in by itself once you\u{2019}re done.",
                Some(("Cancel", Act::Cancel, false)),
            ),
            Status::Starting => ("Starting\u{2026}", "", None),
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
                p.fill(n, R_CTRL, t.track, t.solid);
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

    /// Two groups under one rule, as in AccountSwitcher: the look, then the
    /// options and the account. They are centred above the version and Quit, which are pinned to
    /// the foot of the flyout (as tall as on the playlists screen).
    fn settings(&mut self, p: &Paint, t: &Theme, top: f32, bottom: f32) {
        let account = self.account();
        const ROW_H: f32 = 31.0;
        let rule_h = INSET + 1.0 + INSET;
        let rows = ROW_H * if account { 9.0 } else { 8.0 } + rule_h;
        let room = bottom - HEADER - 1.0 - top;
        let mut y = top + ((room - rows) / 2.0).max(INSET).round();
        let label = |s: &str, y: f32, w: f32| p.text(s, Font::Body, rect(EDGE, y, w, ROW_H), t.text, Align::Left, true);

        // A few words to choose from, the chosen one on a soft pill; no boxed track.
        let words = |ui: &mut Ui, y: f32, text: &str, choices: &[(&str, Act, bool)]| {
            label(text, y, 100.0);
            let widths: Vec<f32> = choices.iter().map(|c| p.g.measure(c.0, Font::Label, 100.0).0.ceil() + 16.0).collect();
            // The last word ends on the margin; its pill, like every hover fill, reaches 8 past it.
            const GAP: f32 = 4.0;
            let mut x = ROW_END + 8.0 - widths.iter().sum::<f32>() - GAP * (choices.len() - 1) as f32;
            for (&(name, act, on), w) in choices.iter().zip(&widths) {
                let r = rect(x, y + (ROW_H - 28.0) / 2.0, *w, 28.0);
                if on {
                    p.fill(r, R_CTRL, t.track, t.solid);
                } else {
                    ui.wash(p, t, r, act);
                }
                let ink = if on || ui.hot(act) { t.text } else { t.muted };
                p.text(name, Font::Label, r, ink, Align::Center, true);
                ui.add(r, act);
                x += w + GAP;
            }
        };
        let theme = self.flags.theme;
        words(self, y, "Theme", &[("System", Act::Theme(0), theme == 0), ("Light", Act::Theme(1), theme == 1), ("Dark", Act::Theme(2), theme == 2)]);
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

        let tick_row = |ui: &mut Ui, y: f32, text: &str, act: Act, on: bool| {
            let row = rect(INSET, y, WIDTH - INSET * 2.0, ROW_H);
            ui.wash(p, t, row, act);
            label(text, y, 200.0);
            tick_box(p, t, ROW_END, y + ROW_H / 2.0, on, ui.hot(act));
            ui.add(row, act);
        };
        for (text, act, on) in [("Cover colour", Act::CoverColour, self.flags.cover_colour), ("Glass", Act::Glass, self.flags.glass)] {
            tick_row(self, y, text, act, on);
            y += ROW_H;
        }

        y += INSET;
        p.fill(rect(EDGE, y, WIDTH - EDGE * 2.0, 1.0), 0.0, t.line, t.solid);
        y += 1.0 + INSET;

        // How the playlists are listed.
        let custom = self.arranged.custom;
        words(self, y, "Sort", &[("Recent", Act::Sort(false), !custom), ("Custom", Act::Sort(true), custom)]);
        y += ROW_H;

        let ticks = [
            // Short labels: "Song title" is the song's title on the taskbar widget.
            ("Song title", Act::BandText, self.flags.band_text),
            ("Startup", Act::Startup, self.flags.startup),
            ("Media keys", Act::MediaKeys, self.flags.keys),
        ];
        for (text, act, on) in ticks {
            tick_row(self, y, text, act, on);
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
        self.foot(p, t, fy - 1.0);
        // The version, which checks for an update when clicked (in the installed copy), with how
        // that went in its place.
        let version = match self.updates {
            Updates::Checking => "Checking\u{2026}".to_string(),
            Updates::UpToDate => concat!("Version ", env!("CARGO_PKG_VERSION"), ", up to date").to_string(),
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
