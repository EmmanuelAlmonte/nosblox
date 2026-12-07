//! SL1 (docs/design/session-lifecycle.md section 5; rows L8, L9, L19): nosblox stays
//! open while a game runs. The close button hides the window (macOS) or minimizes it
//! (other platforms), Quit asks first, and the app looks for a running session at
//! start. With no game running, close and Quit exit as before: the `ExitRequested`
//! hook in main.rs lets presence go offline first.
//!
//! The decision ([`step`]) is a pure function; the window and menu glue stays thin.

use crate::ports::{self, PortRuntime, Ports, PORT_PACKAGES};
use crate::social::SocialHub;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{Emitter, Manager};

/// Sent when the close button kept the app open (the window hid or minimized); the
/// window shows its one-time note. No payload.
pub(crate) const STAYS_OPEN: &str = "lifecycle://stays-open";
/// Sent when Quit was chosen while a game runs; the window shows the quit dialog.
/// No payload.
pub(crate) const QUIT_ASKED: &str = "lifecycle://quit-asked";
/// The one window (tauri.conf.json).
pub(crate) const MAIN_WINDOW: &str = "main";
/// The app's own Quit item, which replaces the standard one on macOS (rule 3).
#[cfg(target_os = "macos")]
pub(crate) const QUIT_ITEM: &str = "nosblox-quit";
/// Rule 1: the fresh status read is bounded to this.
pub(crate) const GAME_CHECK: Duration = Duration::from_secs(2);

/// Rule 1's answer: does a game run?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GameState {
    /// Status says no session runs, and nothing is in flight.
    Idle,
    /// Status reports a running session for a port.
    Running,
    /// A Play, Join or Stop (or another `PORT_BUSY` step) is in flight in this app.
    InFlight,
    /// The status read failed or took longer than its bound: a game may be running.
    Unknown,
}
impl GameState {
    /// Every answer but [`Self::Idle`] counts as "a game runs".
    pub(crate) fn runs(self) -> bool {
        self != Self::Idle
    }
    fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::InFlight => "in-flight",
            Self::Unknown => "unknown",
        }
    }
}

/// How the player asked the app to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trigger {
    /// The window's close button (red button, Alt+F4, Cmd+W).
    Close,
    /// The app's Quit item (Cmd+Q), macOS only.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Quit,
}
impl Trigger {
    fn name(self) -> &'static str {
        match self {
            Self::Close => "close",
            Self::Quit => "quit",
        }
    }
}

/// What the app does about a [`Trigger`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Exit the usual way (rule 4): presence goes offline first.
    Exit,
    /// Hide the window; the app stays in the Dock (rule 2, macOS).
    Hide,
    /// Minimize the window (rule 2, other platforms).
    Minimize,
    /// Show the window and the quit dialog (rule 3).
    Ask,
}
impl Step {
    fn name(self) -> &'static str {
        match self {
            Self::Exit => "exit",
            Self::Hide => "hide",
            Self::Minimize => "minimize",
            Self::Ask => "ask",
        }
    }
}

/// Rules 2 to 4: what to do about `trigger` given rule 1's answer.
pub(crate) fn step(trigger: Trigger, game: GameState, macos: bool) -> Step {
    if !game.runs() {
        return Step::Exit;
    }
    match trigger {
        Trigger::Close if macos => Step::Hide,
        Trigger::Close => Step::Minimize,
        Trigger::Quit => Step::Ask,
    }
}

/// Rule 1 (blocking): `in_flight`, else read each port's current session within `bound`.
/// A failed or late read answers [`GameState::Unknown`].
pub(crate) fn game_state(
    in_flight: bool,
    ports: Result<Ports, String>,
    bound: Duration,
) -> GameState {
    if in_flight {
        return GameState::InFlight;
    }
    let Ok(mut ports) = ports else {
        return GameState::Unknown;
    };
    ports.bounds.status.timeout = bound;
    let (send, receive) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("nosblox-game-check".into())
        .spawn(move || {
            let mut state = GameState::Idle;
            for package in PORT_PACKAGES {
                let running = ports.session_facts(package).map(|facts| facts.running);
                match running {
                    Ok(true) => {
                        state = GameState::Running;
                        break;
                    }
                    Ok(false) => {}
                    Err(_) => state = GameState::Unknown,
                }
            }
            let _ = send.send(state);
        });
    if spawned.is_err() {
        return GameState::Unknown;
    }
    receive.recv_timeout(bound).unwrap_or(GameState::Unknown)
}

/// Rule 1 for the exit path: off the async runtime, with this app's in-flight state.
pub(crate) async fn check_game(ports: Result<Ports, String>) -> GameState {
    let in_flight = ports::action_in_flight();
    tauri::async_runtime::spawn_blocking(move || game_state(in_flight, ports, GAME_CHECK))
        .await
        .unwrap_or(GameState::Unknown)
}

/// Rule 3's "Stop the game and quit": Stop for every port package (the Stop button's
/// path and bound). Stop succeeding, or reporting that nothing runs, calls `exit`; a
/// failed Stop returns its error and the app stays open. While a Play, Join or build is
/// in flight (`busy`) nothing is stopped: a Stop could answer "nothing runs" just before
/// that game starts, and the app would exit under it.
pub(crate) async fn stop_and_quit(
    hub: &Arc<SocialHub>,
    runtime: &PortRuntime,
    ports: Result<Ports, String>,
    busy: impl Fn() -> bool,
    exit: impl FnOnce(),
) -> Result<(), String> {
    let busy_error = || {
        "PORT_BUSY: BO2Rust is still building or starting. Wait for it to finish, then quit again"
            .to_string()
    };
    if busy() {
        return Err(busy_error());
    }
    let ports = ports?;
    for package in PORT_PACKAGES {
        match ports::stop(hub, runtime, ports.clone(), package.into()).await {
            Ok(_) => {}
            Err(error) if ports::error_code(&error) == "SESSION_NOT_RUNNING" => {}
            Err(error) => return Err(error),
        }
    }
    if busy() {
        return Err(busy_error());
    }
    exit();
    Ok(())
}

/// The window asked for "Stop the game and quit" (rule 3). On success the app exits;
/// the window may not get the answer.
#[tauri::command]
pub(crate) async fn app_stop_and_quit(
    app: tauri::AppHandle,
    hub: tauri::State<'_, Arc<SocialHub>>,
    runtime: tauri::State<'_, PortRuntime>,
    diag_op: Option<String>,
) -> Result<(), String> {
    let ports = Ports::locate().map(|ports| ports.with_op(diag_op.as_deref()));
    if let Err(error) = &ports {
        crate::diag::port_action("stop", None, diag_op.as_deref(), &Err(error.clone()), None);
    }
    let exit_app = app.clone();
    crate::diag::scoped(
        diag_op.as_deref(),
        stop_and_quit(
            hub.inner(),
            runtime.inner(),
            ports,
            ports::busy,
            move || {
                crate::diag::lifecycle("stop-and-quit", "stopped", "exit");
                quit_usual(&exit_app);
            },
        ),
    )
    .await
}

/// A close or Quit decision runs; another request meanwhile is ignored.
static DECIDING: AtomicBool = AtomicBool::new(false);

/// Rules 2 to 4, after the close request was prevented or the Quit item chosen: asks
/// rule 1 off the UI thread, then acts.
pub(crate) fn decide(app: &tauri::AppHandle, trigger: Trigger) {
    if DECIDING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let game = check_game(Ports::locate()).await;
        DECIDING.store(false, Ordering::SeqCst);
        let next = step(trigger, game, cfg!(target_os = "macos"));
        crate::diag::lifecycle(trigger.name(), game.name(), next.name());
        let window = app.get_webview_window(MAIN_WINDOW);
        match next {
            Step::Exit if trigger == Trigger::Close => close_usual(&app),
            Step::Exit => quit_usual(&app),
            Step::Hide => {
                if let Some(window) = window {
                    let _ = window.hide();
                }
                let _ = app.emit(STAYS_OPEN, ());
            }
            Step::Minimize => {
                if let Some(window) = window {
                    let _ = window.minimize();
                }
                let _ = app.emit(STAYS_OPEN, ());
            }
            Step::Ask => {
                show_main(&app);
                let _ = app.emit(QUIT_ASKED, ());
            }
        }
    });
}

/// Shows, unminimizes and focuses the window (the Dock icon, the quit dialog).
pub(crate) fn show_main(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The close button with no game running, exactly as before SL1: the window goes, and
/// the last window's `ExitRequested` (main.rs) exits once presence went offline.
fn close_usual(app: &tauri::AppHandle) {
    crate::terminate::allow_exit();
    match app.get_webview_window(MAIN_WINDOW) {
        Some(window) if window.destroy().is_ok() => {}
        _ => app.exit(0),
    }
}

/// Quit the usual way: the window hides at once, then `ExitRequested` (main.rs) exits
/// once presence went offline. Also "Stop the game and quit"'s exit. Both usual exits
/// first let `terminate:` through (terminate.rs), so the Dock veto never blocks them.
fn quit_usual(app: &tauri::AppHandle) {
    crate::terminate::allow_exit();
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.hide();
    }
    app.exit(0);
}

/// Rule 5: the app's own look at start, before any page asks. A running session gets
/// its watcher and its waiting join details; a CLI that cannot be found is left to the
/// page, which shows why.
pub(crate) fn start(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(ports) = Ports::locate() else {
            return;
        };
        let hub = app.state::<Arc<SocialHub>>().inner().clone();
        let looked = ports::start_look(&hub, app.state::<PortRuntime>().inner(), ports).await;
        if let Ok(looked) = looked {
            if looked.watch {
                ports::run_watch(&app);
            }
            if looked.ingame {
                crate::ingame::run(&app);
            }
        }
    });
}

/// macOS (rule 3): the default menu with its Quit item replaced by the app's own, on
/// Cmd+Q. The standard item calls `terminate:`, which no hook can stop. Everything
/// else (About, Services, Hide, the Edit menu's shortcuts, Window) stays as Tauri
/// builds it.
#[cfg(target_os = "macos")]
pub(crate) fn menu(app: &tauri::AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, MenuItemKind};
    let menu = Menu::default(app)?;
    let first = menu.items()?.into_iter().next();
    if let Some(MenuItemKind::Submenu(app_menu)) = first {
        let items = app_menu.items()?;
        // The app menu ends with the standard Quit item (tauri menu.rs `Menu::default`).
        let last = items.len().checked_sub(1);
        if let Some(last) = last.filter(|&at| matches!(items[at], MenuItemKind::Predefined(_))) {
            app_menu.remove_at(last)?;
            let quit = MenuItem::with_id(
                app,
                QUIT_ITEM,
                format!("Quit {}", app.package_info().name),
                true,
                Some("CmdOrCtrl+Q"),
            )?;
            app_menu.append(&quit)?;
        }
    }
    Ok(menu)
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
