//! The order the playlists are listed in: Liked Songs, then the pinned ones, then the rest, in
//! Spotify's order or the user's own. Only Aux knows of it: nothing changes in Spotify.

use std::collections::HashMap;

use crate::panel::{is_liked, Playlist};
use crate::store;

const PINS: &str = "PinnedPlaylists";
const ORDER: &str = "PlaylistOrder";
const CUSTOM: &str = "CustomOrder";

#[derive(Clone, Default)]
pub struct Arrangement {
    /// The ids of the pinned playlists, top to bottom.
    pins: Vec<String>,
    /// The ids of the playlists in the user's own order, the pinned ones too (for when they are
    /// unpinned). Kept while Spotify's order is chosen, to go back to.
    order: Vec<String>,
    /// The user's own order is used, not Spotify's.
    pub custom: bool,
}

impl Arrangement {
    pub fn load() -> Arrangement {
        Arrangement { pins: store::list(PINS), order: store::list(ORDER), custom: store::get_u32(CUSTOM, 0) != 0 }
    }

    pub fn save(&self) {
        store::set_list(PINS, &self.pins);
        store::set_list(ORDER, &self.order);
        store::set_u32(CUSTOM, self.custom as u32);
    }

    pub fn pinned(&self, pl: &Playlist) -> bool {
        self.pins.contains(&pl.id)
    }

    /// Pins a playlist under those pinned before it, or unpins it.
    pub fn toggle_pin(&mut self, pl: &Playlist) {
        if self.pinned(pl) {
            self.pins.retain(|id| *id != pl.id);
        } else {
            self.pins.push(pl.id.clone());
        }
    }

    pub fn sort(&self, lists: &mut [Playlist]) {
        let places = |ids: &[String]| ids.iter().cloned().enumerate().map(|(i, id)| (id, i)).collect::<HashMap<_, _>>();
        let pins = places(&self.pins);
        let order = if self.custom { places(&self.order) } else { HashMap::new() };
        lists.sort_by_cached_key(|p| {
            if is_liked(&p.uri) {
                (0, 0)
            } else if let Some(&i) = pins.get(&p.id) {
                (1, i)
            } else if let Some(&i) = order.get(&p.id) {
                (3, i)
            } else {
                // Spotify's order; above the user's own when there is one, so a new playlist is seen.
                (2, p.place)
            }
        });
    }

    /// The first and last places the playlist at `i` can be moved to: among the pinned ones or among
    /// the rest. None for Liked Songs, which stays first.
    pub fn span(&self, lists: &[Playlist], i: usize) -> Option<(usize, usize)> {
        let group = |p: &Playlist| (!is_liked(&p.uri)).then(|| self.pinned(p));
        let mine = Some(group(lists.get(i)?)?);
        let first = lists.iter().position(|p| group(p) == mine)?;
        let last = lists.iter().rposition(|p| group(p) == mine)?;
        Some((first, last))
    }

    /// Moves the playlist at `from` in `lists`, as they are listed now, to `to`.
    pub fn shift(&mut self, lists: &[Playlist], from: usize, to: usize) {
        let (Some(moved), Some(there)) = (lists.get(from), lists.get(to)) else { return };
        if from == to {
            return;
        }
        let put = |ids: &mut Vec<String>| {
            ids.retain(|id| *id != moved.id);
            if let Some(at) = ids.iter().position(|id| *id == there.id) {
                ids.insert(if to > from { at + 1 } else { at }, moved.id.clone());
            }
        };
        if self.pinned(moved) {
            put(&mut self.pins);
        } else {
            // All of them as they would be with none pinned.
            let mut all = lists.to_vec();
            Arrangement { pins: Vec::new(), ..self.clone() }.sort(&mut all);
            self.order = all.into_iter().filter(|p| !is_liked(&p.uri)).map(|p| p.id).collect();
            put(&mut self.order);
            self.custom = true;
        }
    }

    /// Forgets it all, on sign-out.
    pub fn forget(&mut self) {
        *self = Arrangement::default();
        for name in [PINS, ORDER, CUSTOM] {
            store::delete_value(name);
        }
    }
}
