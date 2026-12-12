//! Self-updates of the installed copy: a background check every 10 minutes installs only a
//! release made mandatory, a click on the version in Settings installs any newer one, and the app
//! restarts into what was installed once it is free (nothing playing and the flyout closed), or
//! straight away when the click asked for it.

use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer};

use crate::panel::Updates;
use crate::{install, panel_visible, toast, update, with, App, WM_QUIT_APP, WM_UPDATED};

/// Looks for a new release (main window timer).
const T_UPDATE: usize = 20;
/// An update is in place: restarts into it once the app is free (main window timer).
const T_RESTART_UPDATE: usize = 21;
/// How often a waiting restart looks again whether the app is free (milliseconds).
const RESTART_POLL: u32 = 5000;

/// What an update check found.
pub enum Found {
    /// Nothing newer.
    Nothing,
    /// A newer release this copy isn't required to install; only asking installs it.
    Optional,
    /// A release now in place on disk.
    Installed(update::Version),
}

/// The worker's result, collected on the UI thread (WM_UPDATED).
static DONE: Mutex<Option<Result<Found, String>>> = Mutex::new(None);

/// The update state the app keeps.
#[derive(Default)]
pub struct State {
    /// A check is running.
    running: bool,
    /// The running check was asked for (a click on the version).
    asked: bool,
    /// The version installed beside this copy, waiting for a restart.
    installed: Option<update::Version>,
    /// The restart goes ahead even while the app is in use, and opens the flyout.
    restart_asked: bool,
}

/// Whether this copy updates itself: the installed copy.
pub fn offered() -> bool {
    install::enabled() && install::is_installed()
}

/// Looks for a newer release on a worker thread and, when this copy should take it, downloads,
/// verifies and swaps it in. `asked`: the user clicked the version in Settings, which installs any
/// newer release and shows how it went. Otherwise (the regular background check) only a release
/// whose signed list sets a minimum version above this one is installed.
pub fn start(app: &mut App, asked: bool) {
    if app.ui.updates == Updates::Off {
        return;
    }
    if asked {
        app.update.asked = true;
        app.ui.updates = Updates::Checking;
        crate::invalidate(app.panel);
    }
    let Some(exe) = install::exe() else { return };
    if app.update.running {
        return;
    }
    app.update.running = true;
    let after = app.update.installed.unwrap_or_else(update::Version::current);
    let main = app.main.0 as usize;
    std::thread::spawn(move || {
        let result = (|| {
            let Some(latest) = update::latest_version()?.filter(|v| *v > after) else { return Ok(Found::Nothing) };
            let bytes = if asked {
                update::download_release(latest)?
            } else {
                // The executable is downloaded only once the signed list says this copy must update.
                let sums = update::signed_sums(latest)?;
                if !update::signed_minimum(&sums).is_some_and(|m| after < m) {
                    return Ok(Found::Optional);
                }
                update::download(latest, &sums)?
            };
            update::replace(&exe, &bytes, latest)?;
            Ok(Found::Installed(latest))
        })();
        *DONE.lock().unwrap() = Some(result);
        unsafe {
            let _ = PostMessageW(Some(HWND(main as *mut _)), WM_UPDATED, WPARAM(0), LPARAM(0));
        }
    });
}

/// The worker finished (WM_UPDATED).
pub fn on_done(app: &mut App) {
    let Some(result) = DONE.lock().unwrap().take() else { return };
    app.update.running = false;
    let asked = std::mem::take(&mut app.update.asked);
    match result {
        Ok(found) => {
            match found {
                Found::Installed(v) => app.update.installed = Some(v),
                // The click came while a background check was running: check again, as asked.
                Found::Optional if asked => return start(app, true),
                Found::Optional | Found::Nothing => {}
            }
            if app.update.installed.is_some() {
                app.update.restart_asked |= asked;
                return restart_when_free(app);
            }
            if asked {
                app.ui.updates = Updates::UpToDate;
            }
        }
        // A failed background check (offline, GitHub busy) is simply tried again next time.
        Err(e) => {
            if asked {
                app.ui.updates = Updates::Idle;
                toast(app, e);
            }
        }
    }
    crate::invalidate(app.panel);
}

/// Restarting now would cut nothing short: nothing is playing and the flyout is closed (or the
/// user asked for the update).
fn free(app: &App) -> bool {
    let playing = app.ui.now.active && !app.ui.now.paused;
    app.update.restart_asked || (!playing && !panel_visible(app))
}

fn restart_when_free(app: &mut App) {
    if free(app) {
        restart(app);
    } else {
        unsafe { SetTimer(Some(app.main), T_RESTART_UPDATE, RESTART_POLL, None) };
    }
}

/// Starts the updated copy (showing its flyout when the user asked for the update) and quits
/// this one.
fn restart(app: &mut App) {
    let Some(exe) = install::exe() else { return };
    let me = unsafe { GetCurrentProcessId() }.to_string();
    let mut args = vec!["--updated", me.as_str()];
    if app.update.restart_asked {
        args.push("--open");
    }
    match std::process::Command::new(&exe).args(&args).spawn() {
        Ok(_) => unsafe {
            let _ = PostMessageW(Some(app.main), WM_QUIT_APP, WPARAM(0), LPARAM(0));
        },
        Err(_) => {
            app.update.installed = None;
            app.update.restart_asked = false;
            app.ui.updates = Updates::Idle;
            toast(app, "Aux was updated. Quit and start it again to finish.");
        }
    }
}

/// Starts the background checks; the first waits a little, so starting with Windows isn't slowed
/// by it.
pub fn schedule(main: HWND) {
    unsafe { SetTimer(Some(main), T_UPDATE, 30_000, None) };
}

/// Handles the main window's update timers. False for another timer.
pub fn on_timer(hwnd: HWND, id: usize) -> bool {
    match id {
        T_UPDATE => {
            unsafe { SetTimer(Some(hwnd), T_UPDATE, update::CHECK_EVERY.as_millis() as u32, None) };
            with(|a| start(a, false));
        }
        T_RESTART_UPDATE => {
            let waiting = with(|a| {
                if a.update.installed.is_some() && free(a) {
                    restart(a);
                }
                a.update.installed.is_some()
            });
            if waiting != Some(true) {
                unsafe {
                    let _ = KillTimer(Some(hwnd), T_RESTART_UPDATE);
                }
            }
        }
        _ => return false,
    }
    true
}
