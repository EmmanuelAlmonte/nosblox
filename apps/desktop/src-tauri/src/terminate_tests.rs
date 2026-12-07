use super::*;
use std::cell::Cell;

/// Once the app itself exits, `terminate:` is let through; memory and the decision are
/// never consulted.
#[test]
fn sl1_veto_lets_an_allowed_exit_through_without_asking() {
    let asked = Cell::new(false);
    let answer = reply(
        true,
        || {
            asked.set(true);
            Some(true)
        },
        || {
            asked.set(true);
            true
        },
    );
    assert_eq!((answer, answer.value()), (Answer::Exiting, TERMINATE_NOW));
    assert!(!asked.get());
}

/// Memory knows of no game (logout with no game, a missing CLI): now, no decision.
#[test]
fn sl1_veto_idle_memory_goes_through_at_once() {
    let asked = Cell::new(false);
    let answer = reply(
        false,
        || Some(game_known(false, false)),
        || {
            asked.set(true);
            true
        },
    );
    assert_eq!((answer, answer.value()), (Answer::Idle, TERMINATE_NOW));
    assert!(!asked.get());
}

/// A running session or a Play, Join, Stop or build in flight: cancel, and the Quit
/// decision runs (dialog, or the usual exit if the fresh check finds no game).
#[test]
fn sl1_veto_cancels_and_asks_when_a_game_is_known() {
    for (in_flight, seen_running) in [(false, true), (true, false), (true, true)] {
        let asked = Cell::new(false);
        let answer = reply(
            false,
            || Some(game_known(in_flight, seen_running)),
            || {
                asked.set(true);
                true
            },
        );
        assert_eq!(
            (answer, answer.value()),
            (Answer::Cancel, TERMINATE_CANCEL),
            "in_flight={in_flight} seen_running={seen_running}"
        );
        assert!(asked.get());
    }
}

/// The veto never traps the player: memory that cannot be read (no app handle or state
/// yet), a decision that cannot run, or a panic all answer now.
#[test]
fn sl1_veto_never_traps_when_memory_or_the_decision_fails() {
    assert_eq!(reply(false, || None, || true), Answer::Failed);
    assert_eq!(reply(false, || Some(true), || false), Answer::Failed);
    assert_eq!(reply(false, || panic!("stand-in"), || true), Answer::Failed);
    assert_eq!(
        reply(false, || Some(true), || panic!("stand-in")),
        Answer::Failed
    );
    assert_eq!(Answer::Failed.value(), TERMINATE_NOW);
}

/// The flag stays set once an exit path set it.
#[test]
fn sl1_exit_flag_is_set_by_allow_exit() {
    allow_exit();
    assert!(exit_allowed());
    allow_exit();
    assert!(exit_allowed());
}

/// AppKit's values and the 64-bit type encoding of `applicationShouldTerminate:`.
#[test]
fn sl1_veto_constants_match_appkit() {
    assert_eq!((TERMINATE_CANCEL, TERMINATE_NOW), (0, 1));
    assert_eq!(SHOULD_TERMINATE_TYPES.to_bytes(), b"Q@:@");
}

/// The diagnostics words are fixed and distinct.
#[test]
fn sl1_veto_record_words_are_fixed() {
    let answers: Vec<_> = [
        Answer::Exiting,
        Answer::Idle,
        Answer::Cancel,
        Answer::Failed,
    ]
    .iter()
    .map(|answer| answer.name())
    .collect();
    assert_eq!(answers, ["now", "now-idle", "cancel", "now-failed"]);
    let words: Vec<_> = [
        Setup::Installed,
        Setup::Present,
        Setup::OffMain,
        Setup::NoApp,
        Setup::NoDelegate,
        Setup::NoClass,
        Setup::AddFailed,
    ]
    .iter()
    .map(|setup| setup.name())
    .collect();
    assert_eq!(
        words,
        [
            "installed",
            "present",
            "off-main",
            "no-app",
            "no-delegate",
            "no-class",
            "add-failed"
        ]
    );
}

/// `unsafe` stays in the macOS part of this module, and every exit path sets the flag.
#[test]
fn sl1_veto_unsafe_is_macos_only_and_exit_paths_set_the_flag() {
    let source = include_str!("terminate.rs");
    let macos = source.find("mod macos {").expect("macos module");
    assert!(!source[..macos].contains("unsafe"));
    let lifecycle = include_str!("lifecycle.rs");
    for path in [
        "fn close_usual(app: &tauri::AppHandle) {\n    crate::terminate::allow_exit();",
        "fn quit_usual(app: &tauri::AppHandle) {\n    crate::terminate::allow_exit();",
    ] {
        assert!(lifecycle.contains(path), "{path}");
    }
}
