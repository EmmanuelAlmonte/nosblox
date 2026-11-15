//! Zap receipts, kind 9735: what a receipt must be to count, and the rules of
//! the watch (docs/design/verification-and-tips.md 3.7, row ZT5; NIP-57).
//!
//! This module is the validation and the bookkeeping only: no relay I/O. The
//! service drives `ReceiptWatch` with the events its relay streams deliver.
//!
//! nosblox does not pay and cannot know whether a payment happened. A valid
//! receipt means the recipient's provider reported one; it is not proof of
//! payment. Nothing here is worded as a payment result.

use crate::zap_invoice::CheckedInvoice;
use crate::zap_lnurl::{PayAddress, PayRequest};
use crate::zap_request::SignedZapRequest;
use crate::{ErrorCode, Result, SocialError};
use nostr::event::{Event, EventId, Kind};
use nostr::filter::Filter;
use nostr::key::PublicKey;
use nostr::types::Timestamp;
use serde::{Deserialize, Serialize};

/// Events one relay may deliver to a watch, duplicates and non-matching
/// events included. A relay that reaches it leaves the watch.
pub const RECEIPT_RELAY_EVENT_CAP: usize = 50;
/// The longest a watch runs.
pub const RECEIPT_WATCH_SECS: u64 = 600;
/// `since` is this far before the earlier of the request time and the
/// invoice time, so a provider or a PC with a slow clock is still seen.
pub const RECEIPT_SINCE_MARGIN_SECS: u64 = 600;
/// A receipt's `description` is the zap request nosblox sent, which is small.
const MAX_DESCRIPTION_BYTES: usize = 32 * 1024;
const MAX_BOLT11_TAG_BYTES: usize = 4_096;

/// The one closed set used by `zap_status` and by history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ZapState {
    /// The watch is running.
    Waiting,
    /// A valid receipt arrived: reported by the recipient's provider.
    ReceiptSeen,
    /// The watch ended with no valid receipt; the invoice has not expired.
    WatchEnded,
    /// The watch ended with no valid receipt and the invoice has expired.
    InvoiceExpired,
    /// A private tip.
    NoReceiptExpected,
}

/// What a receipt is compared with. Made from the three things nosblox
/// already checked: the pay request, the signed zap request and the invoice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptExpectation {
    provider: PublicKey,
    recipient: PublicKey,
    request_id: EventId,
    invoice: String,
    amount_msat: u64,
    lnurl: String,
    since: u64,
    invoice_expires_at: u64,
}

impl ReceiptExpectation {
    /// `ZAP_MODE_UNAVAILABLE` when the provider has no `nostrPubkey`;
    /// `ZAP_INVOICE_MISMATCH` when the invoice and the request disagree.
    pub fn new(
        pay_request: &PayRequest,
        address: &PayAddress,
        request: &SignedZapRequest,
        invoice: &CheckedInvoice,
    ) -> Result<Self> {
        let provider = pay_request.nostr_pubkey.ok_or_else(|| {
            SocialError::new(
                ErrorCode::ZapModeUnavailable,
                "This recipient's Lightning provider does not support zaps.",
            )
        })?;
        if invoice.amount_msat() != request.amount_msat() || request.lnurl() != address.lnurl {
            return Err(SocialError::new(
                ErrorCode::ZapInvoiceMismatch,
                "The invoice does not match the tip you reviewed. Nothing was shown.",
            ));
        }
        Ok(Self {
            provider,
            recipient: request.recipient(),
            request_id: request.id(),
            invoice: invoice.as_str().to_owned(),
            amount_msat: invoice.amount_msat(),
            lnurl: address.lnurl.clone(),
            since: request
                .created_at()
                .min(invoice.timestamp())
                .saturating_sub(RECEIPT_SINCE_MARGIN_SECS),
            invoice_expires_at: invoice.expires_at(),
        })
    }

    /// The provider's `nostrPubkey`: the only author a receipt may have.
    pub fn provider(&self) -> PublicKey {
        self.provider
    }
    pub fn recipient(&self) -> PublicKey {
        self.recipient
    }
    /// Unix seconds.
    pub fn since(&self) -> u64 {
        self.since
    }
    pub fn invoice_expires_at(&self) -> u64 {
        self.invoice_expires_at
    }

    /// The subscription filter: `kinds=[9735]`, `authors=[nostrPubkey]`,
    /// `#p=[recipient]`, `since`, and no `limit`.
    pub fn filter(&self) -> Filter {
        Filter::new()
            .kind(Kind::ZapReceipt)
            .author(self.provider)
            .pubkey(self.recipient)
            .since(Timestamp::from_secs(self.since))
    }

    /// The same filter applied locally: a relay is not relied on to honour it.
    pub fn matches_filter(&self, event: &Event) -> bool {
        let recipient = self.recipient.to_hex();
        event.kind == Kind::ZapReceipt
            && event.pubkey == self.provider
            && event.created_at.as_secs() >= self.since
            && event
                .tags
                .iter()
                .any(|tag| tag_value(tag.as_slice(), "p") == Some(recipient.as_str()))
    }

    /// Whether `event` is the receipt for this tip. Checked in this order,
    /// cheapest first; stricter than NIP-57 Appendix F:
    ///
    /// 1. kind 9735, and its public key is the provider's `nostrPubkey`;
    /// 2. its one `bolt11` tag, lower-cased, equals the checked invoice;
    /// 3. the event id and signature are valid;
    /// 4. its one `description` tag parses as an event whose recomputed id is
    ///    valid and equals the id of the zap request nosblox sent (byte
    ///    equality of the description is not required);
    /// 5. that request's `lnurl` tag is the recipient's, and its `amount` tag
    ///    equals the invoice amount.
    pub fn check(&self, event: &Event) -> std::result::Result<(), ReceiptRefusal> {
        if event.kind != Kind::ZapReceipt || event.pubkey != self.provider {
            return Err(ReceiptRefusal::Provider);
        }
        let bolt11 = single_tag(event, "bolt11").ok_or(ReceiptRefusal::Invoice)?;
        if bolt11.len() > MAX_BOLT11_TAG_BYTES || bolt11.to_ascii_lowercase() != self.invoice {
            return Err(ReceiptRefusal::Invoice);
        }
        if event.verify().is_err() {
            return Err(ReceiptRefusal::Signature);
        }
        let description = single_tag(event, "description").ok_or(ReceiptRefusal::Description)?;
        if description.len() > MAX_DESCRIPTION_BYTES {
            return Err(ReceiptRefusal::Description);
        }
        let request = Event::from_json(description).map_err(|_| ReceiptRefusal::Description)?;
        if !request.verify_id() || request.id != self.request_id {
            return Err(ReceiptRefusal::Description);
        }
        if single_tag(&request, "lnurl") != Some(self.lnurl.as_str()) {
            return Err(ReceiptRefusal::Lnurl);
        }
        if single_tag(&request, "amount") != Some(self.amount_msat.to_string().as_str()) {
            return Err(ReceiptRefusal::Amount);
        }
        Ok(())
    }
}

/// Which check an event failed. For tests and logs; never shown as an error:
/// an event that is not the receipt is simply ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptRefusal {
    /// Not kind 9735, or not from the provider's key.
    Provider,
    /// No `bolt11` tag, more than one, or another invoice.
    Invoice,
    /// A bad event id or signature.
    Signature,
    /// No `description`, more than one, not an event, an id that does not
    /// match its fields, or not the request nosblox sent.
    Description,
    /// The request's `lnurl` tag is not the recipient's.
    Lnurl,
    /// The request's `amount` tag is not the invoice amount.
    Amount,
}

fn tag_value<'a>(tag: &'a [String], name: &str) -> Option<&'a str> {
    match tag {
        [first, value, ..] if first == name => Some(value.as_str()),
        _ => None,
    }
}

/// The value of the tag named `name` when the event has exactly one.
fn single_tag<'a>(event: &'a Event, name: &str) -> Option<&'a str> {
    let mut found = event
        .tags
        .iter()
        .filter(|tag| tag.as_slice().first().is_some_and(|first| first == name));
    let tag = found.next()?;
    if found.next().is_some() {
        return None;
    }
    tag.as_slice().get(1).map(String::as_str)
}

/// What one delivered event did to the watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchStep {
    /// Not the receipt (or the watch is over). Counted against its relay.
    Ignored,
    /// Not the receipt, and its relay reached the cap and left the watch.
    RelayLeft,
    /// The valid receipt. Reported once; the watch is over.
    ReceiptSeen,
}

/// The bookkeeping of one receipt watch. Each relay has its own count and its
/// own cap; there is no shared cap, so one relay cannot use up another's.
#[derive(Debug, Clone)]
pub struct ReceiptWatch {
    expectation: ReceiptExpectation,
    /// Relays still in the watch, with the number of events each delivered.
    relays: Vec<(String, usize)>,
    started_at: u64,
    seen: bool,
    closed: bool,
}

impl ReceiptWatch {
    /// `relays` are the URLs named in the request's `relays` tag that
    /// subscribed. A relay that failed to subscribe is simply not listed.
    pub fn new(expectation: ReceiptExpectation, relays: &[String], started_at: u64) -> Self {
        let mut watched: Vec<(String, usize)> = Vec::new();
        for relay in relays {
            if !watched.iter().any(|(url, _)| url == relay) {
                watched.push((relay.clone(), 0));
            }
        }
        Self {
            expectation,
            relays: watched,
            started_at,
            seen: false,
            closed: false,
        }
    }

    pub fn expectation(&self) -> &ReceiptExpectation {
        &self.expectation
    }

    /// Relays still in the watch.
    pub fn relays(&self) -> Vec<&str> {
        self.relays.iter().map(|(url, _)| url.as_str()).collect()
    }

    /// Unix seconds at which the watch ends by time: 10 minutes after it
    /// started, or the invoice expiry, whichever is first.
    pub fn deadline(&self) -> u64 {
        self.started_at
            .saturating_add(RECEIPT_WATCH_SECS)
            .min(self.expectation.invoice_expires_at)
    }

    /// One event delivered by `relay`. It always counts against that relay,
    /// duplicates and events that fail the filter included.
    pub fn offer(&mut self, relay: &str, event: &Event) -> WatchStep {
        if self.seen || self.closed {
            return WatchStep::Ignored;
        }
        let Some(index) = self.relays.iter().position(|(url, _)| url == relay) else {
            return WatchStep::Ignored;
        };
        self.relays[index].1 += 1;
        let at_cap = self.relays[index].1 >= RECEIPT_RELAY_EVENT_CAP;
        if self.expectation.matches_filter(event) && self.expectation.check(event).is_ok() {
            self.seen = true;
            return WatchStep::ReceiptSeen;
        }
        if at_cap {
            self.relays.remove(index);
            return WatchStep::RelayLeft;
        }
        WatchStep::Ignored
    }

    /// A relay closed or failed: it leaves the watch, the others continue.
    pub fn relay_left(&mut self, relay: &str) {
        self.relays.retain(|(url, _)| url != relay);
    }

    /// The dialog closed, or the session ended.
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// Whether the watch still runs at `now`.
    pub fn is_running(&self, now: u64) -> bool {
        self.state(now) == ZapState::Waiting
    }

    /// The watch ends at the first valid receipt, at the invoice expiry, after
    /// 10 minutes, when no relay is left, or when it is closed.
    pub fn state(&self, now: u64) -> ZapState {
        if self.seen {
            ZapState::ReceiptSeen
        } else if now >= self.expectation.invoice_expires_at {
            ZapState::InvoiceExpired
        } else if self.closed || self.relays.is_empty() || now >= self.deadline() {
            ZapState::WatchEnded
        } else {
            ZapState::Waiting
        }
    }
}
