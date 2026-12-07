use super::*;

const ALL: [GameState; 4] = [
    GameState::Idle,
    GameState::Running,
    GameState::InFlight,
    GameState::Unknown,
];

/// SL1 rule 1: only a clean "nothing runs" counts as no game; a running session, a
/// Play/Join/Stop in flight and a failed or late read all count as a game.
#[test]
fn sl1_rule1_only_a_clean_idle_answer_is_no_game() {
    assert!(!GameState::Idle.runs());
    for state in [GameState::Running, GameState::InFlight, GameState::Unknown] {
        assert!(state.runs(), "{state:?}");
    }
}

/// SL1 rules 2 to 4 for every trigger, answer and platform.
#[test]
fn sl1_close_hides_or_minimizes_and_quit_asks_while_a_game_runs() {
    for macos in [true, false] {
        // Rule 4: no game, both ways exit as before.
        assert_eq!(step(Trigger::Close, GameState::Idle, macos), Step::Exit);
        assert_eq!(step(Trigger::Quit, GameState::Idle, macos), Step::Exit);
        for game in ALL.into_iter().filter(|game| game.runs()) {
            // Rule 2: the window never closes; macOS hides it, other platforms minimize.
            assert_eq!(
                step(Trigger::Close, game, macos),
                if macos { Step::Hide } else { Step::Minimize },
                "{game:?} macos={macos}"
            );
            // Rule 3: Quit shows the window and asks.
            assert_eq!(step(Trigger::Quit, game, macos), Step::Ask, "{game:?}");
        }
    }
}

/// Rule 1: a Play or Join in flight answers "in flight" without reading status, and a
/// missing CLI answers "may be running".
#[test]
fn sl1_rule1_in_flight_and_no_cli_need_no_status_read() {
    let missing = || Err("CLI_MISSING: stand-in".to_string());
    assert_eq!(game_state(true, missing(), GAME_CHECK), GameState::InFlight);
    assert_eq!(game_state(false, missing(), GAME_CHECK), GameState::Unknown);
}

/// The diagnostics words are fixed and distinct.
#[test]
fn sl1_lifecycle_record_words_are_fixed() {
    let games: Vec<_> = ALL.iter().map(|game| game.name()).collect();
    assert_eq!(games, ["idle", "running", "in-flight", "unknown"]);
    assert_eq!(
        (Trigger::Close.name(), Trigger::Quit.name()),
        ("close", "quit")
    );
    let steps: Vec<_> = [Step::Exit, Step::Hide, Step::Minimize, Step::Ask]
        .iter()
        .map(|step| step.name())
        .collect();
    assert_eq!(steps, ["exit", "hide", "minimize", "ask"]);
}

/// The glue the tests cannot drive (no window here) is wired in main.rs: the close
/// request is prevented before anything else, the new command is registered, the Dock
/// click shows the window, and the macOS menu and its handler stay macOS only.
#[test]
fn sl1_window_and_menu_glue_is_wired() {
    let main = include_str!("main.rs");
    for wired in [
        "mod lifecycle;",
        "lifecycle::app_stop_and_quit,",
        "api.prevent_close();\n                    lifecycle::decide(window.app_handle(), lifecycle::Trigger::Close);",
        "lifecycle::start(app.handle());",
        "#[cfg(target_os = \"macos\")]\n            if let tauri::RunEvent::Reopen { .. } = event {\n                lifecycle::show_main(app);",
        "#[cfg(target_os = \"macos\")]\n    let builder = builder.menu(lifecycle::menu).on_menu_event(",
        "lifecycle::decide(app, lifecycle::Trigger::Quit);",
    ] {
        assert!(main.contains(wired), "{wired}");
    }
    // The ExitRequested hook that lets presence go offline first is still there.
    assert!(main.contains("hub.shutdown_for_exit(move || {"));
    // The Dock's own Quit: the veto is installed in setup (macOS only), and the real
    // exit after presence went offline lets `terminate:` through first.
    for wired in [
        "mod terminate;",
        "#[cfg(target_os = \"macos\")]\n            terminate::install(app.handle());\n            Ok(())",
        "terminate::allow_exit();\n                        app.exit(0);",
    ] {
        assert!(main.contains(wired), "{wired}");
    }
    // Every usual exit in lifecycle.rs (close, Quit, "Stop the game and quit", which
    // calls `quit_usual`) sets the flag before it exits.
    let lifecycle = include_str!("lifecycle.rs");
    assert_eq!(
        lifecycle.matches("crate::terminate::allow_exit();").count(),
        2
    );
    assert_eq!(lifecycle.matches("app.exit(0)").count(), 2);
    assert!(lifecycle.contains("quit_usual(&exit_app);"));
    // No tray icon and no new plugin (rule 7).
    assert!(!main.contains("tray"));
    assert_eq!(main.matches(".plugin(").count(), 1);
}
