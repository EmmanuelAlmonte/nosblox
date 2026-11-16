//! Invoice checks and the QR matrix
//! (docs/design/verification-and-tips.md 3.6 and 3.9, row ZT4).
//!
//! The invoice is text chosen by the recipient's provider. Nothing is shown
//! to the player before `check_invoice` returns `Ok`. Parsing and the
//! signature check are done by the `lightning-invoice` crate; there is no
//! in-house BOLT 11 parser. The checks do not bind the payee: TLS to the
//! provider is the only link between an invoice and a recipient.

use crate::{ErrorCode, Result, SocialError};
use lightning_invoice::{Bolt11Invoice, Bolt11InvoiceDescriptionRef, Currency};
use qrcode::{Color, EcLevel, QrCode};
use serde::Serialize;

/// A nosblox pre-check, applied before the parser sees the text.
pub const MAX_INVOICE_CHARS: usize = 4_096;
/// The invoice must stay payable for at least this long after `now`.
pub const MIN_REMAINING_SECS: u64 = 60;
/// An invoice timestamp may be at most this far ahead of `now`.
pub const MAX_TIMESTAMP_AHEAD_SECS: u64 = 2 * 60 * 60;

/// The network an invoice must be for. Production accepts `Mainnet` alone
/// (`ZapClient::production`); `Regtest` is also the regtest lab build's
/// network (3.15); the others exist for fixtures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZapNetwork {
    /// Human-readable part `lnbc`.
    Mainnet,
    /// `lntb`.
    Testnet,
    /// `lntbs`.
    Signet,
    /// `lnbcrt`.
    Regtest,
}

impl ZapNetwork {
    /// The fixed lower-case word the desktop backend reports for this network.
    pub fn name(self) -> &'static str {
        match self {
            Self::Mainnet => "mainnet",
            Self::Testnet => "testnet",
            Self::Signet => "signet",
            Self::Regtest => "regtest",
        }
    }

    fn currency(self) -> Currency {
        match self {
            Self::Mainnet => Currency::Bitcoin,
            Self::Testnet => Currency::BitcoinTestnet,
            Self::Signet => Currency::Signet,
            Self::Regtest => Currency::Regtest,
        }
    }
}

/// What the invoice description must be bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvoiceBinding<'a> {
    /// Zap modes: the `h` field must equal this SHA-256, the hash of the exact
    /// zap request bytes sent. A `d` description is refused.
    ZapRequest(&'a [u8; 32]),
    /// Private tip: the description is not checked.
    PrivateTip,
}

/// An invoice that passed every check. It can only be made by
/// `check_invoice`, so holding one is the proof that the checks ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedInvoice {
    invoice: String,
    amount_msat: u64,
    payment_hash: String,
    timestamp: u64,
    expires_at: u64,
}

impl CheckedInvoice {
    /// Lower case. The only form kept, compared and shown.
    pub fn as_str(&self) -> &str {
        &self.invoice
    }
    pub fn amount_msat(&self) -> u64 {
        self.amount_msat
    }
    /// 64 lower-case hex characters.
    pub fn payment_hash(&self) -> &str {
        &self.payment_hash
    }
    /// Unix seconds, from the invoice.
    pub fn timestamp(&self) -> u64 {
        self.timestamp
    }
    /// Unix seconds: timestamp plus expiry (3600 s when `x` is absent).
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }
    pub fn is_expired_at(&self, now: u64) -> bool {
        now >= self.expires_at
    }
    /// The QR matrix of the upper-cased invoice, `None` when it does not fit.
    pub fn qr(&self) -> Option<QrMatrix> {
        qr_matrix(&self.invoice.to_ascii_uppercase())
    }
}

fn invalid() -> SocialError {
    SocialError::new(
        ErrorCode::ZapInvoiceInvalid,
        "The Lightning provider sent an invoice nosblox does not accept. Nothing was shown.",
    )
}

fn mismatch() -> SocialError {
    SocialError::new(
        ErrorCode::ZapInvoiceMismatch,
        "The invoice does not match the tip you reviewed. Nothing was shown.",
    )
}

fn expired() -> SocialError {
    SocialError::new(
        ErrorCode::ZapInvoiceExpired,
        "The invoice has expired or its time is wrong. Nothing was shown.",
    )
}

/// The checks of 3.6, in order. `now` is Unix seconds.
///
/// 1. At most 4,096 characters, ASCII, not mixed case (an all-upper-case
///    string is lower-cased once), Bech32 checksum, and the parsed network is
///    exactly `network`. `ZAP_INVOICE_INVALID`.
/// 2. The signature is valid, against the `n` field when present, otherwise
///    by public-key recovery. `ZAP_INVOICE_INVALID`.
/// 3. An amount is present and equals `expected_msat`. `ZAP_INVOICE_MISMATCH`.
/// 4. Zap modes: the `h` field equals the request hash. `ZAP_INVOICE_MISMATCH`.
/// 5. Timestamp plus expiry is at least 60 s after `now`, and the timestamp is
///    at most 2 hours ahead of `now`. `ZAP_INVOICE_EXPIRED`.
///
/// Stricter than BOLT 11 where the crate is: it also requires a payment
/// secret, the matching feature bits and a whole-millisatoshi amount.
pub fn check_invoice(
    pr: &str,
    expected_msat: u64,
    binding: InvoiceBinding<'_>,
    now: u64,
    network: ZapNetwork,
) -> Result<CheckedInvoice> {
    // Check 1, before any parser.
    if pr.len() > MAX_INVOICE_CHARS || !pr.is_ascii() {
        return Err(invalid());
    }
    let has_upper = pr.bytes().any(|b| b.is_ascii_uppercase());
    let has_lower = pr.bytes().any(|b| b.is_ascii_lowercase());
    if has_upper && has_lower {
        return Err(invalid());
    }
    let text = if has_upper {
        pr.to_ascii_lowercase()
    } else {
        pr.to_owned()
    };
    // Checks 1 (checksum) and 2 (signature): `from_str` verifies both.
    let invoice: Bolt11Invoice = text.parse().map_err(|_| invalid())?;
    if invoice.currency() != network.currency() {
        return Err(invalid());
    }
    // Check 3.
    if expected_msat == 0 || invoice.amount_milli_satoshis() != Some(expected_msat) {
        return Err(mismatch());
    }
    // Check 4.
    if let InvoiceBinding::ZapRequest(request_hash) = binding {
        match invoice.description() {
            Bolt11InvoiceDescriptionRef::Hash(hash) => {
                let found: &[u8] = hash.0.as_ref();
                if found != request_hash.as_slice() {
                    return Err(mismatch());
                }
            }
            Bolt11InvoiceDescriptionRef::Direct(_) => return Err(mismatch()),
        }
    }
    // Check 5.
    let timestamp = invoice.duration_since_epoch().as_secs();
    let expires_at = timestamp.saturating_add(invoice.expiry_time().as_secs());
    if expires_at < now.saturating_add(MIN_REMAINING_SECS)
        || timestamp > now.saturating_add(MAX_TIMESTAMP_AHEAD_SECS)
    {
        return Err(expired());
    }
    let payment_hash: &[u8] = invoice.payment_hash().as_ref();
    Ok(CheckedInvoice {
        invoice: text,
        amount_msat: expected_msat,
        payment_hash: hex(payment_hash),
        timestamp,
        expires_at,
    })
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

/// A QR code as rows of `0` (light) and `1` (dark) characters, without a
/// quiet zone: the window draws that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QrMatrix {
    /// Modules per side; also the number of rows.
    pub size: usize,
    pub rows: Vec<String>,
}

/// Encodes `text` with the `qrcode` crate at error-correction level L (the
/// most data per module; the code is read from a screen). `None` when the
/// text does not fit a QR code.
pub fn qr_matrix(text: &str) -> Option<QrMatrix> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L).ok()?;
    let size = code.width();
    let colors = code.to_colors();
    if size == 0 || colors.len() != size.checked_mul(size)? {
        return None;
    }
    let rows = colors
        .chunks(size)
        .map(|row| {
            row.iter()
                .map(|color| if *color == Color::Dark { '1' } else { '0' })
                .collect()
        })
        .collect();
    Some(QrMatrix { size, rows })
}
