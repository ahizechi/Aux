# Security

## Reporting a problem

If you think you've found a security problem, please tell us privately rather than opening a public issue: go to
this repository's **Security** tab and click **Report a vulnerability**.

The things that matter most:

- **Your Spotify sign-in:** anything that could let your Spotify sign-in (the refresh or access token) end up
  anywhere other than Spotify.
- **The local sign-in page:** anything that could let another program or web page use Aux's sign-in listener on
  `127.0.0.1:8989` to sign Aux in to someone else's account or read your sign-in.
- **Updates:** anything that could make Aux install a file that isn't a genuine, signed release.

## How Aux protects you

- **Sign-in** uses Spotify's own sign-in page in your browser, with PKCE, so Aux never sees your Spotify password.
  The listener on `127.0.0.1:8989` runs only while you're signing in. It answers only on that address, only to the
  page Aux opened (which carries a random key), and only accepts Spotify's reply when it carries the random state
  that sign-in started with.
- **Your sign-in** (Spotify's refresh token) is stored in Windows Credential Manager for your Windows account, on
  your PC only, and is never written to files or logs.
- **The web player** runs in a hidden Microsoft Edge WebView2 that only shows Aux's own page. It can't open other
  pages or windows, and its developer tools are turned off in released builds. Aux never touches the audio.
- **Updates:** the app only downloads from this repository's releases on GitHub, and only installs a file whose
  checksum list carries a valid digital signature from the key built into the app and whose checksum matches.
- It needs no administrator rights and installs no service or driver. It collects nothing about you.

## For reviewers

Relevant code: sign-in in `app/src/auth.rs` and `app/src/engine.html`; the sign-in store in `app/src/store.rs`; the
web player host in `app/src/engine.rs`; updates in `app/src/update.rs`, `app/src/updating.rs`,
`app/src/install.rs` and `app/scripts/release.ps1`. The update signature is ECDSA P-256 over `SHA256SUMS.txt`; the
file's SHA-256 must match that list, and every address, including redirects, must be GitHub's.
