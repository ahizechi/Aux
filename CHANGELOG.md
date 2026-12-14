# Changelog

What changed in each version of Aux, newest first.

## [Unreleased]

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
