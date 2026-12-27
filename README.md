# Aux

**Your Spotify playlists, liked songs and search, right on the Windows taskbar.**

[![Downloads](https://raw.githubusercontent.com/ahizechi/Aux/badges/downloads.svg)](https://github.com/ahizechi/Aux/releases)

Aux plays your Spotify playlists from a small player on the taskbar, so you don't need the Spotify app open. Pick a
playlist or search for a song, then play, pause, skip, seek, shuffle and repeat from the taskbar or the panel above it.
It uses Spotify's own web player, so it plays what your Premium account plays.

https://github.com/user-attachments/assets/764023ea-187c-4096-8c30-8e4a0e2446d8

<p>
  <img src="docs/images/flyout.png" height="265" alt="The Aux panel: Liked Songs and the playlists with their covers and song counts, and below them the current song with its cover, a progress bar, and shuffle, previous, pause, next and repeat buttons">
  <img src="docs/images/search.png" height="265" alt="Search in Aux: the box says nemzzz, with songs from your own playlists listed first and songs from Spotify below them">
  <img src="docs/images/songs.png" height="265" alt="A playlist opened in Aux: its songs listed by title, artist and length, the first one playing, with search, play and shuffle icons at the top">
  <img src="docs/images/settings.png" height="265" alt="Aux settings: theme, accent colour, tick boxes for Cover colour, Glass, Song title, Startup and Media keys, Sign out, the version, and Quit">
</p>
<p>
  <img src="docs/images/cover-colour.png" height="300" alt="Cover colour: the panel in dark red, taken from the cover of the song playing">
  <img src="docs/images/glass.png" height="300" alt="Glass, with Cover colour on: the panel as see-through glass over a sunset picture, with the colours behind it blurred">
</p>
<p>
  <img src="docs/images/widget.png" height="47" alt="The Aux player on the taskbar: the song's cover, title and artist with a progress line, and previous, play and next buttons">
</p>

## What you need

- Windows 10 or 11.
- **Spotify Premium.** Spotify's web player only plays for Premium accounts.
- A free **Spotify app** of your own, made on Spotify's developer site. Aux walks you through it the first time you
  sign in, and it takes a couple of minutes. [Why?](#why-do-i-need-my-own-spotify-app)

## Download

1. Download the `.exe` from the [latest release](https://github.com/ahizechi/Aux/releases/latest).
2. Open it. If Windows shows **Windows protected your PC**, click **More info**, then **Run anyway**. Windows shows
   this for apps from small developers that haven't paid for a code-signing certificate.
3. Aux installs itself, adds itself to the Start menu and appears on the taskbar. You can delete the file you
   downloaded.

To quit, right-click Aux on the taskbar and choose **Quit Aux**. To start it again, search for **Aux** in the Start
menu.

## Setup

The first time, click **Sign in to Spotify** on the taskbar, then **Sign in**. A page opens in your browser and
takes you through these steps:

1. Open the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard) and log in with your Spotify
   Premium account. Accept the developer terms if Spotify asks.
2. Click **Create app** and fill it in:
   - **App name** and **App description:** anything you like, such as "Aux".
   - **Redirect URI:** `http://127.0.0.1:8989/login` (type it exactly, then click **Add**).
   - **Which API/SDKs are you planning to use?** Tick **Web API** and **Web Playback SDK**.
   - Agree to Spotify's terms and click **Save**.
3. On your new app's page, copy the **Client ID** and paste it into the page Aux opened, then click **Continue**.
4. Spotify asks whether Aux may use your account. Click **Agree**, and your playlists appear in Aux.

You only do this once. Aux remembers your Client ID and stays signed in.

**Letting someone else use Aux with your app:** in the dashboard, open your app, go to **User Management**, and add
their name and the email address of their Spotify account. Spotify allows only a few people per app (five when this
was written), and each of them needs Premium. Or they can make their own app the same way.

## How to use it

- **Open the panel:** click the player on the taskbar. If you can't see it, click the small arrow next to the clock
  and look for the Aux icon.
- **Play a playlist:** click it to open it, then click the play or shuffle icon at the top, or click a song.
  Spotify only lists the songs of playlists you made yourself; you can still play or shuffle any other playlist.
  The bars icon marks the playlist playing, and the back arrow takes you to your playlists.
- **Search:** click the magnifying glass at the top of the panel, or just start typing. On your playlists it looks
  through the songs in Liked Songs and the playlists you made, then all of Spotify. A song of yours plays from its
  playlist, which carries on after it; a song from Spotify plays from its album. Inside a playlist it looks through
  just that playlist. Search finds songs by title or artist.
- **Control playback:** the buttons along the bottom are shuffle, previous, play or pause, next and repeat. Click or
  drag the progress bar to jump, and click the speaker for the volume.
- **Liked Songs:** they come first in the list, and play and shuffle like a playlist. If you signed in before Aux had
  them, open Liked Songs and click **Allow in browser** to see the songs. You can play them without that.
- **Add a song to your playlist:** when a playlist of yours ends, Spotify carries on with songs it picks. Click the
  **+** beside the speaker to add the one playing to the end of that playlist. If you signed in before Aux had this
  button, your browser asks once whether Aux may change your playlists.
- **On the taskbar:** previous, play or pause and next work without opening the panel. With nothing playing, the
  play button starts the playlist you played last. Drag the player to move it along the taskbar, or onto another
  display's taskbar. For that, turn on **Show my taskbar on all displays** in Windows' Settings, under Personalisation,
  Taskbar, Taskbar behaviours. If that display is unplugged, the player waits on the main taskbar.
- **Keyboard:** your keyboard's media keys work while Aux is signed in. You can also pick keys of your own for play or
  pause, next, previous and the volume, in **Settings**, **Shortcuts**. In the panel, **Tab** moves between
  controls, **Enter** or **Space** presses one, the arrow keys move through lists and adjust the progress bar and
  volume, and **Esc** goes back or closes the panel. Screen readers can read the panel and the player on the taskbar.
- **Settings** (the sliders button at the top): choose a light or dark look and a colour, then tick or untick:
  - **Cover colour:** the panel takes its colours from the cover of the song playing, in place of the colour you chose.
  - **Glass:** the whole panel is a sheet of glass, with your desktop showing softly through it. To do this Aux takes a
    picture of the screen behind the panel as it opens. It is only ever in memory, and is gone when the panel closes.
  - **Song title:** show the song's title and artist on the taskbar. Untick it for just the cover and buttons.
  - **Startup:** start Aux with Windows.
  - **Media keys:** let Aux take the keyboard's play, pause, next and previous keys.

Make or arrange playlists in Spotify on your phone or the web, and they show up in Aux.

## Updates

Aux updates itself. It checks for a new version every 10 minutes, installs it in the background and restarts when nothing
is playing. To check straight away, open **Settings** and click the version number.

## Privacy

Aux talks only to Spotify and, to check for updates, to this repository on GitHub. It doesn't collect anything about
you.

- Your Spotify sign-in is kept by Windows in Credential Manager on your PC.
- Music plays through Spotify's own web player inside Aux, the same player as on open.spotify.com. Aux never sees
  or saves the audio.
- What you type in the search goes to Spotify, a moment after you stop typing. Aux forgets it, and the songs it found,
  when you leave the search or close the panel. Only album covers may stay in the web player's cache for a while.
- Your Client ID, volume and settings are kept in the Windows registry on your PC.
- When Spotify can't play a song, Aux notes when, which song, and any request that was refused in `playback.log` in
  `%LOCALAPPDATA%\AuxPlayer`. Aux doesn't send it anywhere, and signing out deletes it.

## Uninstall

1. Open Aux, go to **Settings**, untick **Startup**, then click **Quit**.
2. Press **Win + R**, paste `%LOCALAPPDATA%\Programs\AuxPlayer`, press Enter, and delete the folder that opens. Do
   the same for `%LOCALAPPDATA%\AuxPlayer`, which holds the web player's files.
3. Press **Win + R**, paste `%APPDATA%\Microsoft\Windows\Start Menu\Programs`, press Enter, and delete the
   `Aux` shortcut.
4. To remove your sign-in: open **Credential Manager** from the Start menu, choose **Windows Credentials**, and
   remove `Aux/SpotifyRefreshToken`.
5. To remove its settings: press **Win + R**, type `regedit`, press Enter, go to `HKEY_CURRENT_USER\Software\Aux` and
   delete that key.
6. If you won't use it again, delete your app in the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard).

## Questions and problems

### Why do I need my own Spotify app?

Spotify lets each developer app be used by only a handful of people unless Spotify approves it for wide use, which
it doesn't do for personal projects like this one. With your own app, Aux works for you no matter how many other
people use it.

### It says the page has expired, or nothing happens after I paste the Client ID

Click **Sign in** in Aux again to start over. Check that the redirect URI in your Spotify app is exactly
`http://127.0.0.1:8989/login` and that **Web API** and **Web Playback SDK** are ticked.

### Spotify says "INVALID_CLIENT" or that I'm not registered

The Client ID doesn't match your app, or you signed in with a Spotify account that isn't the app's owner or listed
under **User Management**.

### It says Spotify couldn't play a song

Spotify's own player reported the error, and usually goes on to the next song by itself. Try the same song at
[open.spotify.com](https://open.spotify.com) in Microsoft Edge. If it fails there too, the cause is Spotify, your
connection or your PC rather than Aux. If it plays there, [report it](https://github.com/ahizechi/Aux/issues) with the
last lines of `playback.log`: press **Win + R** and paste `%LOCALAPPDATA%\AuxPlayer` to find it. The lines name the songs
that failed.

Something else not working? [Report it here](https://github.com/ahizechi/Aux/issues). If you've found a
security problem, please follow [SECURITY.md](SECURITY.md) instead of posting it publicly.

Developers: see [building from source](docs/building.md).

## Licence

Aux is free and open source under the [MIT licence](LICENSE). It uses the [Geist](https://vercel.com/font) font
under the [SIL Open Font License](app/assets/Geist-OFL.txt).

Aux isn't made, endorsed or supported by Spotify. Spotify is a trademark of Spotify AB. It's for personal,
non-commercial use, under Spotify's [Developer Terms](https://developer.spotify.com/terms).
