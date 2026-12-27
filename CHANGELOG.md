# Changelog

What changed in each version of Aux, newest first.

## [Unreleased]

## [0.7.1] - 2026-12-27

### Changed

- When Spotify can't play a song, Aux says so in plain words and tells you if Spotify skipped it. It also notes the song
  and any request that was refused in a small file on your PC, `playback.log`, to help find out why. See
  [Privacy](README.md#privacy).

### Fixed

- Holding down a Next, Previous or Play key counts as one press. It could skip dozens of songs.
- Pausing or picking another song straight after pressing Next several times is no longer undone a moment later.
- Pressing Next several times quickly goes to the right song when the playlist has a song twice or one that is no longer
  available.
- A song that Spotify kept waiting no longer starts over one you picked after it.
- Pressing Next just after Shuffle play could skip two songs instead of one.

## [0.7.0] - 2026-12-27

### Added

- Keyboard shortcuts of your own for play or pause, next, previous and the volume, which work in any program while Aux is
  signed in. None is set until you pick one: open **Settings**, then **Shortcuts**.

## [0.6.0] - 2026-12-27

### Added

- More than one display: drag the player onto another display's taskbar and it stays there. The panel opens on that
  display too. This needs **Show my taskbar on all displays** in Windows' Settings, under Personalisation, Taskbar,
  Taskbar behaviours. If the display is unplugged the player comes back to the main taskbar, and returns with the display.

## [0.5.1] - 2026-12-27

### Changed

- Dark Glass is much darker, so text on it is easier to read over bright windows and wallpapers.

## [0.5.0] - 2026-12-27

### Added

- Search: click the magnifying glass at the top of the panel, or just start typing. It finds songs in Liked Songs and the
  playlists you made, then in all of Spotify. A song of yours plays from its playlist, which carries on after it; one from
  Spotify plays from its album. Aux forgets what you typed when you leave the search.
- Search inside a playlist or Liked Songs, with the same magnifying glass or by typing, to find a song in a long list.
- Liked Songs shows the cover of each song.
- Two looks to choose in Settings, both off until you tick them. **Cover colour** gives the panel the colours of the
  cover of the song playing. **Glass** makes the whole panel a sheet of glass, with the desktop showing softly through
  it. It shows the desktop as it was when you opened the panel; that picture stays in memory, and is gone once you close it.
- Screen readers can read the player on the taskbar and press its buttons.

### Changed

- The scroll bar is easier to use with the mouse: it grows when you point at it, and you can drag it or click beside it.
- The rows in Settings are a little closer together, to fit the new choices.
- Shorter wording across the panel, and Settings shows Aux's version even when it is up to date.

### Fixed

- The play button on the taskbar starts your last playlist with one of its own songs. After Spotify had carried on with
  other music, it could ask for a song that isn't in the playlist, and nothing played.
- When Spotify turns down the player's sign-in, Aux signs the player in again by itself, and says so if that fails.
- Emoji in playlist and song names show in colour.

### Security

- Aux checks the size of every cover it is sent before using it. A hostile script in Spotify's player page could have
  crashed Aux with a wrong one.
- Aux checks the whole sign-in address before giving it to your browser, and sends your sign-in to Spotify's own
  addresses only.

## [0.4.1] - 2026-12-26

### Changed

- Liked Songs shows that Aux is waiting for your browser while you allow it there, and says so when you have no liked
  songs left.
- Screen readers can read the note shown in place of a playlist's songs.

## [0.4.0] - 2026-12-26

### Added

- Liked Songs: your liked songs are at the top of your playlists, and play and shuffle like one. The first time you
  open them, your browser may ask whether Aux may see them; they play without that too.

### Changed

- Every update now installs by itself in the background, not only important ones. Aux still waits until nothing is
  playing and its panel is closed before it restarts.

### Fixed

- Shuffle at the top of a playlist starts on a random song. It always started with the playlist's first song, and now
  and then shuffle was off afterwards.

## [0.3.3] - 2026-12-23

### Changed

- Dragging the player along the taskbar: it follows the pointer smoothly instead of hopping past your apps. Let go on
  top of something, it glides into the nearest free space.

### Fixed

- Shuffle and repeat pressed quickly, or one right after the other, could still end on the wrong choice. 0.3.2 fixed
  only some of these cases.

## [0.3.2] - 2026-12-23

### Fixed

- Pressing shuffle or repeat several times quickly always ends on the last choice.

## [0.3.1] - 2026-12-23

### Fixed

- Dragging the player along the taskbar: held about halfway past your apps, it no longer flickers from one side to
  the other, a right-click no longer opens the menu, and it can't stay stuck to the pointer after you let go.
- Another program's taskbar widget can be dragged across the player without pushing it away, and the two no longer
  take turns putting themselves in front.
- Clicking the player no longer takes the keyboard from the program you are using.
- The player is much less likely to stay missing from the taskbar after Explorer restarts.

## [0.3.0] - 2026-12-23

### Added

- A **+** beside the speaker when Spotify plays a song that isn't in your playlist after it ends: click it to add
  the song to that playlist. If you are already signed in, your browser asks once whether Aux may do this.

### Changed

- Every screen now shares the same spacing, icons, line thickness, corners, sliders and hover colour. Playlist
  covers are larger, shuffle and repeat show a dot when they are on, and messages look like the volume pop-up.
- Eight icons are redrawn so they are sharp at normal screen size, buttons change shade while you press them, and messages
  are shorter.
- The sign-in screen and the pages in your browser are simpler and match Aux, light or dark. When you sign in
  again, the setup steps are folded away.
- **Play** and **Shuffle** at the top of a playlist are now plain icons, like the other buttons.
- The keyboard's Play key plays your last playlist when nothing is playing, like the button on the taskbar.
- The list no longer glides when animations are turned off in Windows.

### Fixed

- Dragging the player along the taskbar: it no longer slides over your apps and then jumps when you let go. It
  hops past them as you drag, stays exactly where you drop it, and closes the open window first.
- Signing out just as Spotify renewed your sign-in could bring it back the next time Aux started.
- Play and Pause in Windows' own media controls could do the opposite of what they say.
- Aux now restarts its player when the part that plays the music crashes.

## [0.2.5] - 2026-12-14

An important update, so it installs by itself in the background.

### Fixed

- The player on the taskbar could end up at the top of the screen, where it couldn't be dragged back. It now
  always goes back into the taskbar.
- The player could stop answering clicks and drags while it still showed on the taskbar. It now takes them
  again within a few seconds.

## [0.2.4] - 2026-12-13

An important update, so it installs by itself in the background.

### Changed

- The sign-in screen is laid out like the rest of Aux: what you need to sign in, read from the top, with the
  **Sign in** button at the foot of the panel.

## [0.2.3] - 2026-12-13

### Added

- Right-click Aux on the taskbar to quit: the menu holds only **Quit Aux**.
- Aux is in the Start menu, so after quitting you can search for **Aux** to start it again.

### Fixed

- Quitting no longer leaves a crash report in Windows' error log.

## [0.2.2] - 2026-12-13

An important update, so it installs by itself in the background.

### Changed

- Updates: Aux's GitHub page is moving from github.com/ahizechi/AuxPlayer to github.com/ahizechi/Aux, and
  this version finds updates at either address. Earlier versions can't follow the move, so this one installs
  by itself first.
- Volume follows loudness: each step of the slider is the same change in loudness, so the lowest settings are
  quiet and the top half still makes a difference. 100% is as loud as before; a volume set before sounds
  quieter, so turn it up once.

### Fixed

- Screen readers: a playlist's **Play** button is now called "Play playlist", apart from the player's Play, and
  "Could not load your playlists." is read out when the list can't load.

### Added

- End-to-end tests (`app/e2e`) that run the real app against a local stand-in for Spotify.

## [0.2.1] - 2026-12-12

An important update, so it installs by itself in the background.

### Fixed

- Signing in for the first time: clicking **Continue** on the setup page did nothing, because the page blocked
  the step to Spotify's sign-in. It now goes on to Spotify.

## [0.2.0] - 2026-12-12

The first public release.

### Added

- A player on the Windows taskbar showing the song playing, with previous, play or pause and next. With nothing
  playing, it offers the playlist you played last. Drag it to move it along the taskbar.
- A panel with your playlists and their songs, and shuffle, previous, play or pause, next, repeat, a progress bar
  and volume.
- Setup in your browser: Aux walks you through making your own Spotify app and pasting its Client ID.
- Light and dark themes, six accent colours, Startup, Media keys, and a choice to hide the song title on the
  taskbar.
- Full keyboard use of the panel, with a visible focus ring, and support for screen readers.
- Signed updates from this repository: important ones install by themselves, and clicking the version in Settings
  installs any newer one.
