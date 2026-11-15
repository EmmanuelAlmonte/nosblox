//! Unit tests of the tip flow's shutdown rules (`zap.rs`): the history file
//! is removed with the identity right after the service shuts down, so
//! nothing may write it after that, and shutdown waits for a write that is in
//! progress.
//!
//! They need the flow's private parts, so they are a child module of `zap`.
//! Everything that needs a relay or a provider is in `tests/zap_flow.rs`.
//! Nothing here makes a request: the production LNURL client is built and
//! never asked for anything, and every data folder is a temporary one.

use super::*;
use crate::zap_history::ZAP_HISTORY_FILE;
use nostr::key::Keys;
use std::fs;
use std::path::PathBuf;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "nosblox-zap-unit-{}-{}-{name}",
            std::process::id(),
            new_id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn history_file(&self) -> PathBuf {
        self.0.join(ZAP_HISTORY_FILE)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn flow(dir: &TempDir) -> ZapFlow {
    ZapFlow::new(ZapClient::production(), &dir.0, Duration::from_secs(1))
}

/// A public zap's entry as `zap_prepare` records it.
fn entry(number: u8) -> ZapHistoryEntry {
    ZapHistoryEntry {
        time: 1_800_000_000 + u64::from(number),
        target_kind: ZapTargetKind::Contact,
        recipient: Keys::generate().public_key().to_hex(),
        amount_sat: 21,
        mode: ZapMode::Public,
        provider_domain: "pay.example.test".to_owned(),
        payment_hash: format!("{number:02x}").repeat(32),
        state: ZapState::Waiting,
    }
}

#[tokio::test]
async fn no_invoice_is_recorded_after_shutdown() {
    let dir = TempDir::new("record");
    let owner = Keys::generate().public_key();
    let flow = flow(&dir);
    // Control: an open flow records.
    flow.record(&owner, entry(1)).unwrap();
    assert!(dir.history_file().exists());

    flow.shutdown().await;
    // The identity is removed right after shutdown, and its history with it.
    fs::remove_file(dir.history_file()).unwrap();
    // A prepare step that was past its commit when shutdown ran gets here.
    let refused = flow.record(&owner, entry(2)).unwrap_err();
    assert_eq!(refused.code, ErrorCode::ZapSessionExpired);
    assert!(
        !dir.history_file().exists(),
        "the history file came back after shutdown"
    );
}

#[tokio::test]
async fn a_watch_that_ends_after_shutdown_writes_nothing() {
    let dir = TempDir::new("watch");
    let owner = Keys::generate().public_key();
    let flow = flow(&dir);
    let shown = entry(1);
    flow.record(&owner, shown.clone()).unwrap();

    // Control: while the flow is open, the first to end a watch writes its
    // last state, and only the first.
    let ended = AtomicBool::new(false);
    let shared = &flow.shared;
    shared.write_last_state(
        &ended,
        &owner,
        &shown.payment_hash,
        ZapState::WatchEnded,
        true,
    );
    assert!(ended.load(Ordering::SeqCst));
    let after_first = fs::read_to_string(dir.history_file()).unwrap();
    assert!(after_first.contains("\"watch-ended\""));
    shared.write_last_state(
        &ended,
        &owner,
        &shown.payment_hash,
        ZapState::InvoiceExpired,
        true,
    );
    assert_eq!(fs::read_to_string(dir.history_file()).unwrap(), after_first);

    // A watch task that reaches its end only after shutdown returned.
    let late = entry(2);
    flow.record(&owner, late.clone()).unwrap();
    let saved = fs::read_to_string(dir.history_file()).unwrap();
    flow.shutdown().await;
    let ended = AtomicBool::new(false);
    shared.write_last_state(
        &ended,
        &owner,
        &late.payment_hash,
        ZapState::ReceiptSeen,
        true,
    );
    assert!(ended.load(Ordering::SeqCst));
    assert_eq!(
        fs::read_to_string(dir.history_file()).unwrap(),
        saved,
        "history was written after shutdown"
    );
}

#[test]
fn shutdown_waits_for_a_history_write_in_progress() {
    let dir = TempDir::new("wait");
    let flow = flow(&dir);
    let returned = AtomicBool::new(false);
    std::thread::scope(|scope| {
        // A history write in progress holds this lock for as long as it runs.
        let writing = lock(&flow.shared.history_lock);
        let closing = scope.spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap()
                .block_on(flow.shutdown());
            returned.store(true, Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(300));
        let early = returned.load(Ordering::SeqCst);
        drop(writing);
        closing.join().unwrap();
        assert!(
            !early,
            "shutdown returned while a history write was in progress"
        );
    });
    assert!(returned.load(Ordering::SeqCst));
}
