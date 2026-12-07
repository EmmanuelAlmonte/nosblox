//! SL1 (docs/design/session-lifecycle.md section 5, "The Dock's own Quit"): the veto the
//! window library leaves out. The Dock icon's Quit, an AppleScript `quit`, and logout,
//! restart and shutdown send `terminate:` to the application. tao 0.37.1's app delegate
//! (`platform_impl/macos/app_delegate.rs`) implements `applicationWillTerminate:` but not
//! `applicationShouldTerminate:`, so AppKit ended the app without asking.
//!
//! At start ([`install`], macOS only, from the `setup` hook on the main thread) this
//! module adds `applicationShouldTerminate:` to the live delegate's class through the
//! Objective-C runtime (plain `extern "C"`, no new dependency). At terminate time the
//! method answers:
//! - "now" once the app itself is exiting ([`allow_exit`] was called), so the veto never
//!   blocks a real exit;
//! - "now" when memory knows of no game: the last look saw no running session (or no
//!   look ever succeeded) and no Play, Join, Stop or build is in flight. Nothing reads
//!   the CLI or waits here; the flag is set and the app ends as before this veto;
//! - otherwise "cancel", and the Quit decision runs exactly as for Cmd+Q
//!   (`lifecycle::decide(app, Trigger::Quit)`): the fresh check finds the game, the
//!   window shows the quit dialog; it finds none, the app exits the usual way a moment
//!   later (presence goes offline first).
//!
//! Logout, restart and shutdown arrive here too and are not told apart. With no game
//! known they go through at once; with a game known the app cancels them once and shows
//! its dialog, like an app with unsaved documents. A missing CLI never leaves Force Quit
//! as the only way out: with no successful look, memory says "not running".
//!
//! The veto never traps the player: if the decision cannot run (no app handle or state
//! yet, or a panic), the answer is "now". If the setup lookup fails, one `app.lifecycle`
//! record says why and the app stays exactly as before (the Dock's Quit ends it, L10).
//!
//! Tauri's own exit (`AppHandle::exit`) does not go through `terminate:`: tauri app.rs:581
//! sends `RequestExit` (tauri-runtime-wry lib.rs:4300 sets `ControlFlow::ExitWithCode`),
//! tao app_state.rs:403-408 then sends `stop:` to the application, and event_loop.rs:202
//! calls `process::exit`. Setting the flag on every exit path is a safety belt.

use std::sync::atomic::{AtomicBool, Ordering};

/// Set once the app itself is exiting; `terminate:` is then let through at once.
static EXIT_ALLOWED: AtomicBool = AtomicBool::new(false);

/// Every path where the app really exits calls this first, so the veto never blocks it.
pub(crate) fn allow_exit() {
    EXIT_ALLOWED.store(true, Ordering::SeqCst);
}

/// Whether [`allow_exit`] was called.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn exit_allowed() -> bool {
    EXIT_ALLOWED.load(Ordering::SeqCst)
}

/// `NSTerminateCancel`.
pub(crate) const TERMINATE_CANCEL: usize = 0;
/// `NSTerminateNow`.
pub(crate) const TERMINATE_NOW: usize = 1;

/// Type encoding of `- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender`
/// on 64-bit: returns `NSUInteger` (`Q`), takes `self` (`@`), `_cmd` (`:`) and `sender` (`@`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const SHOULD_TERMINATE_TYPES: &std::ffi::CStr = c"Q@:@";

/// Memory's answer for the veto: a game is known when a Play, Join, Stop or build is in
/// flight, or the last look saw a running session.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn game_known(in_flight: bool, seen_running: bool) -> bool {
    in_flight || seen_running
}

/// How the veto answered `terminate:`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) enum Answer {
    /// The app itself is exiting: now.
    Exiting,
    /// Memory knows of no game: now (the caller sets the exit flag first).
    Idle,
    /// A game is known: cancel; the Quit decision runs.
    Cancel,
    /// Memory could not be read, or the decision could not run or panicked: now.
    Failed,
}
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Answer {
    /// The `NSApplicationTerminateReply`.
    pub(crate) fn value(self) -> usize {
        match self {
            Self::Cancel => TERMINATE_CANCEL,
            Self::Exiting | Self::Idle | Self::Failed => TERMINATE_NOW,
        }
    }
    /// The diagnostics word (`app.lifecycle` step).
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Exiting => "now",
            Self::Idle => "now-idle",
            Self::Cancel => "cancel",
            Self::Failed => "now-failed",
        }
    }
}

/// The veto's decision. `allowed`: [`Answer::Exiting`]. Otherwise `known` reads memory
/// without waiting: `Some(false)` is [`Answer::Idle`], `None` (unreadable) is
/// [`Answer::Failed`]. `Some(true)`: `ask` runs the Quit decision and returns whether it
/// ran; it ran, [`Answer::Cancel`], else [`Answer::Failed`]. A panic in either is
/// [`Answer::Failed`].
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn reply(
    allowed: bool,
    known: impl FnOnce() -> Option<bool>,
    ask: impl FnOnce() -> bool,
) -> Answer {
    if allowed {
        return Answer::Exiting;
    }
    let guarded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match known() {
        None => Answer::Failed,
        Some(false) => Answer::Idle,
        Some(true) if ask() => Answer::Cancel,
        Some(true) => Answer::Failed,
    }));
    guarded.unwrap_or(Answer::Failed)
}

/// What [`install`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) enum Setup {
    /// The method was added and the delegate assigned again.
    Installed,
    /// The delegate's class already answers `applicationShouldTerminate:`; left alone.
    Present,
    /// Not on the main thread; nothing changed.
    OffMain,
    /// No `NSApplication` class or shared application.
    NoApp,
    /// The application has no delegate.
    NoDelegate,
    /// The delegate's class could not be read.
    NoClass,
    /// The runtime refused to add the method.
    AddFailed,
}
impl Setup {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Installed => "installed",
            Self::Present => "present",
            Self::OffMain => "off-main",
            Self::NoApp => "no-app",
            Self::NoDelegate => "no-delegate",
            Self::NoClass => "no-class",
            Self::AddFailed => "add-failed",
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) use macos::install;

#[cfg(target_os = "macos")]
mod macos {
    use super::{
        allow_exit, exit_allowed, game_known, reply, Answer, Setup, SHOULD_TERMINATE_TYPES,
        TERMINATE_NOW,
    };
    use crate::lifecycle::{self, Trigger};
    use crate::ports::{self, PortRuntime};
    use std::ffi::{c_char, c_void, CStr};
    use std::sync::OnceLock;
    use tauri::Manager;

    type Id = *mut c_void;
    type Sel = *const c_void;
    type Class = *mut c_void;

    // libobjc is linked into every Cocoa app (tao links it through objc2); naming it here
    // adds no crate.
    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Class;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn object_getClass(object: Id) -> Class;
        fn class_getInstanceMethod(class: Class, sel: Sel) -> *mut c_void;
        // `BOOL` is one byte on both arm64 (`bool`) and x86_64 (`signed char`).
        fn class_addMethod(class: Class, sel: Sel, imp: *const c_void, types: *const c_char) -> u8;
        // Never called as declared: cast to the exact type of each call (arm64 passes
        // variadic arguments differently).
        fn objc_msgSend();
    }

    /// The app handle the veto hands to the Quit decision.
    static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

    /// Adds the veto (see the module comment) and writes one `app.lifecycle` record with
    /// the outcome. Call once, from the `setup` hook (main thread, inside
    /// `applicationDidFinishLaunching:`: tao app_state.rs:284-306 sends `Init`, which
    /// tauri-runtime-wry lib.rs:4119 turns into `Ready`, which runs `setup`, tauri
    /// app.rs:1442).
    pub(crate) fn install(app: &tauri::AppHandle) {
        let _ = APP.set(app.clone());
        // SAFETY: `add_veto` checks it runs on the main thread before touching AppKit,
        // and checks every pointer it reads; see its own comments.
        let outcome = unsafe { add_veto() };
        crate::diag::lifecycle("veto-setup", "none", outcome.name());
    }

    fn sel(name: &CStr) -> Sel {
        // SAFETY: `name` is a NUL-terminated C string; `sel_registerName` only reads it
        // and returns the interned selector (never null for a valid name).
        unsafe { sel_registerName(name.as_ptr()) }
    }

    /// Sends a message taking no argument and returning an object.
    ///
    /// # Safety
    /// `receiver` is a live object (or class) that answers `selector` with that signature.
    unsafe fn send_id(receiver: Id, selector: Sel) -> Id {
        // SAFETY: `objc_msgSend` is called with exactly the signature of the method
        // (`id (id, SEL)`), which is the caller's promise.
        let send: unsafe extern "C" fn(Id, Sel) -> Id =
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        unsafe { send(receiver, selector) }
    }

    /// Sends a message taking no argument and returning `BOOL`.
    ///
    /// # Safety
    /// As [`send_id`], for a method of type `BOOL (id, SEL)`.
    unsafe fn send_bool(receiver: Id, selector: Sel) -> bool {
        // SAFETY: exact signature `BOOL (id, SEL)`; `BOOL` is one byte on 64-bit Apple.
        let send: unsafe extern "C" fn(Id, Sel) -> u8 =
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        unsafe { send(receiver, selector) != 0 }
    }

    /// Sends a message taking one object and returning nothing.
    ///
    /// # Safety
    /// As [`send_id`], for a method of type `void (id, SEL, id)`.
    unsafe fn send_void_id(receiver: Id, selector: Sel, argument: Id) {
        // SAFETY: exact signature `void (id, SEL, id)`.
        let send: unsafe extern "C" fn(Id, Sel, Id) =
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        unsafe { send(receiver, selector, argument) }
    }

    /// # Safety
    /// Objective-C runtime calls; each step checks its result before the next.
    unsafe fn add_veto() -> Setup {
        // SAFETY: `+[NSThread isMainThread]` is a class method of type `BOOL (id, SEL)`
        // and safe on any thread; the class exists in Foundation.
        let thread = unsafe { objc_getClass(c"NSThread".as_ptr()) };
        if thread.is_null() || !unsafe { send_bool(thread, sel(c"isMainThread")) } {
            return Setup::OffMain;
        }
        // SAFETY: a class lookup by name; null if absent.
        let application = unsafe { objc_getClass(c"NSApplication".as_ptr()) };
        if application.is_null() {
            return Setup::NoApp;
        }
        // SAFETY: `+[NSApplication sharedApplication]` is `id (id, SEL)`; on the main
        // thread it returns the one existing application (tao created it first, as its
        // own subclass, event_loop.rs:171).
        let app = unsafe { send_id(application, sel(c"sharedApplication")) };
        if app.is_null() {
            return Setup::NoApp;
        }
        // SAFETY: `-[NSApplication delegate]` is `id (id, SEL)`; `app` is live.
        let delegate = unsafe { send_id(app, sel(c"delegate")) };
        if delegate.is_null() {
            return Setup::NoDelegate;
        }
        // SAFETY: `delegate` is a live object; `object_getClass` reads its isa.
        let class = unsafe { object_getClass(delegate) };
        if class.is_null() {
            return Setup::NoClass;
        }
        let should_terminate = sel(c"applicationShouldTerminate:");
        // SAFETY: `class` is a valid class; the lookup searches superclasses and sends
        // no message. A class that already answers (a later tao) is left alone.
        if !unsafe { class_getInstanceMethod(class, should_terminate) }.is_null() {
            return Setup::Present;
        }
        let imp: extern "C" fn(Id, Sel, Id) -> usize = should_terminate_imp;
        // SAFETY: `imp` has exactly the C signature the encoding `Q@:@` describes
        // (`NSUInteger (id, SEL, id)`), and lives for the whole program.
        let added = unsafe {
            class_addMethod(
                class,
                should_terminate,
                imp as *const c_void,
                SHOULD_TERMINATE_TYPES.as_ptr(),
            )
        };
        if added == 0 {
            return Setup::AddFailed;
        }
        // Assign the same delegate again so AppKit, if it notes at `setDelegate:` time
        // which optional methods the delegate answers, sees the new one. Safe: the
        // delegate is strongly held by tao's `EventLoop` (its `delegate: IdRef`,
        // event_loop.rs:143 and 176) for as long as the event loop runs, so a weak or
        // unretained `delegate` property cannot let it go; and it is the same pointer,
        // so nothing is released or replaced.
        // SAFETY: `-[NSApplication setDelegate:]` is `void (id, SEL, id)`; `app` and
        // `delegate` are live, and this is the main thread.
        unsafe { send_void_id(app, sel(c"setDelegate:"), delegate) };
        Setup::Installed
    }

    /// `- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender`.
    /// Never unwinds across the FFI boundary: any panic answers "now".
    extern "C" fn should_terminate_imp(_this: Id, _cmd: Sel, _sender: Id) -> usize {
        std::panic::catch_unwind(|| {
            let app = APP.get();
            let answer = reply(
                exit_allowed(),
                || {
                    let runtime = app?.try_state::<PortRuntime>()?;
                    Some(game_known(
                        ports::action_in_flight(),
                        runtime.seen_running_now(),
                    ))
                },
                || match app {
                    Some(app) => {
                        lifecycle::decide(app, Trigger::Quit);
                        true
                    }
                    None => false,
                },
            );
            if answer == Answer::Idle {
                allow_exit();
            }
            crate::diag::lifecycle("terminate", "none", answer.name());
            answer.value()
        })
        .unwrap_or(TERMINATE_NOW)
    }
}

#[cfg(test)]
#[path = "terminate_tests.rs"]
mod tests;
