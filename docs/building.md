# Building from source

You need [Rust](https://rustup.rs) (stable, MSVC) and Visual Studio Build Tools with **Desktop development with C++**.
Clone it into a folder with any name but `Aux`, which Windows reserves:

```powershell
git clone https://github.com/ahizechi/Aux AuxPlayer
```

Then in PowerShell, from the `app` folder:

```powershell
. .\scripts\env.ps1
Invoke-ReleaseBuild
```

`Invoke-ReleaseBuild` (from `env.ps1`) is `cargo build --release` with your own folders (cargo's crate cache, your
user profile) replaced by short names in the paths Rust stores in the exe.

`target\release\auxplayer.exe` installs itself to `%LOCALAPPDATA%\Programs\AuxPlayer` when run, and the installed
copy adds an `Aux` shortcut to the Start menu if there isn't one. Start it with
`--portable` to run it where it is instead (a portable copy doesn't update itself).

## Trying changes

`cargo build` makes a debug build, which never installs itself and prints the web player's log to the console.

- `target\debug\auxplayer.exe --preview` draws every panel and taskbar state from invented sample data into
  `..\.tmp\preview`, without signing in or playing anything. `--preview bench` times the drawing.
- `--setup-test` runs the browser setup page on its own and prints what it receives, without contacting Spotify.
- `AUX_PROFILE=<name>` runs a debug build as a new user beside an installed copy: its own settings, sign-in,
  data folder, Startup entry and single-instance lock. `AUX_NO_BROWSER=1` prints the setup page's address instead of opening
  it, so a test browser can open it.
- `--update-test` runs the updater against the folder named by `AUX_INSTALL_DIR`, with `AUX_UPDATE_FEED` pointing
  at a local folder of releases and `AUX_UPDATE_KEY` adding a test signing key. A debug build started from the
  `AUX_INSTALL_DIR` folder acts as the installed copy and puts its Start menu shortcut in `AUX_START_MENU` (none
  without it).
- `cargo clippy --all-targets` should report no warnings.

## Tests

The end-to-end tests in `app/e2e` run the real debug build as the `e2e` profile, beside any installed copy, against
a local stand-in for Spotify: its sign-in, Web API, web player script and cover images, served over HTTPS by
`lib/fake-spotify.mjs`. Chromium's `--host-resolver-rules` (through `AUX_ARGS`) sends Spotify's hosts there and
blocks every other host, so nothing reaches the real Spotify and nothing plays. Sign-in runs in a real headless
Chromium. The flyout is driven the way a screen reader drives it, through its accessibility object
(`lib/driver.ps1`).

The test copies run on a Windows desktop of their own that is never shown, so nothing appears on screen and the
focus stays where it is; after each test the suite checks that no test window reached your desktop. That desktop
has a stand-in taskbar (a `Shell_TrayWnd` window with buttons, a notification area and Windows 11's full-width
content layer) for the taskbar player's tests: where it sits, clicks, dragging, restarts, the taskbar's content
coming in front of it, being taken out of the taskbar, Explorer making the taskbar again, and its Quit menu. Tests
for another display's taskbar (`Shell_SecondaryTrayWnd`) put a second stand-in there, and are skipped on a PC with
one display. The updater's tests run a copy as the installed one and update it from a local folder standing in for GitHub, with a
release signed by a key made for the test. The fake Spotify can also carry on with songs of its own after a playlist
ends, for the tests of the player's plus button.

The tests of the keyboard shortcuts register real Windows hot keys, which other programs may then not use for that
moment, so they only use Ctrl+Alt+Shift with F13 to F24. The driver sends Aux the message Windows sends when one is
pressed; it presses no keys.

```powershell
cd app
cargo build
cd e2e
npm ci
npm test
```

They need Node 22 or later, OpenSSL (Git for Windows has it) and Playwright's Chromium build 1243, which
`npx playwright-core install chromium` downloads if it is missing. A run takes about a minute and a half: `run.mjs`
runs five groups at the same time, each as its own test profile: the updater's tests, which mostly wait for the first
background check (30 s after start), those that sign in through the browser, the search's, the keyboard shortcuts',
and the others. `npm test -- tests/widget.test.mjs` runs just the files named. Set `AUX_E2E_VERBOSE=1` to see the
app's log, and `AUX_E2E_EXE` to run the tests on another build of Aux.

They don't cover the clipboard and input methods (Chinese or Japanese typing, say) in the search box, the media keys (Windows sends key presses only to the desktop on screen) or how Explorer's real
taskbar and the real Spotify behave: the taskbar and Spotify are stand-ins.

## How it works

- Audio comes from Spotify's [Web Playback SDK](https://developer.spotify.com/documentation/web-playback-sdk),
  running in a hidden Microsoft Edge WebView2 whose page (`src/engine.html`) is served from memory at
  `https://aux.localhost/`. The panel and taskbar player are drawn with Direct2D and DirectWrite.
- Sign-in is Spotify's PKCE flow in the system browser. `src/auth.rs` listens on `127.0.0.1:8989` while signing
  in: `/setup` asks for the Client ID, and `/login` receives Spotify's reply. The refresh token is a Windows
  Credential Manager generic credential named `Aux/SpotifyRefreshToken`; settings and the Client ID live under
  `HKEY_CURRENT_USER\Software\Aux`.
- The taskbar player is a layered child window of the taskbar, the main one or another display's, that keeps to free
  space; the taskbar's buttons are found with UI Automation on a worker thread. A tray icon stands in when the taskbar can't host it.
- Updates come from this repository's latest GitHub release, without GitHub's API. Every 10 minutes the app reads
  where `github.com/<repo>/releases/latest` redirects; when that tag is newer it downloads the release's
  executable, `SHA256SUMS.txt` and `SHA256SUMS.txt.sig` together and installs it, so every release reaches every
  installed copy; clicking the version in Settings only checks sooner. The list must carry a valid ECDSA P-256
  signature from a key built into the app. Copies up to 0.3.3 install a release by themselves only when the list names
  a minimum version above theirs, so `release.ps1` always names the new version. The executable must match its
  SHA-256 in the list. The new file is swapped in at once and the app restarts into it when nothing is playing and its
  panel is closed.

## Releases

Releases are built, signed and published from the maintainer's PC with `scripts\release.ps1`.
It uploads to a draft release, checks the draft and only then publishes it, so a failed run leaves
nothing public. Run it again to finish: a tag already on this commit is kept and the draft is
filled again. A published release is never changed.
