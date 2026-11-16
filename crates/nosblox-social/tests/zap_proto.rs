//! Zap building blocks that need no socket: the address policy (ZA1), the pay
//! request and addresses (ZA3), the zap request (ZA4, pure parts), the invoice
//! checks (ZA5, ZA10c), the receipt (ZA6, validation and bookkeeping), the
//! history store (ZT6) and the split (ZT11).
//!
//! Every fixture is synthetic and built here: hosts under `.test`, keys
//! generated in the test or fixed synthetic constants, invoices signed in the
//! test. Nothing contacts a network and nothing touches a real data folder.

use bech32::primitives::decode::CheckedHrpstring;
use bech32::primitives::iter::Fe32IterExt;
use bech32::{Bech32, Bech32m};
use lightning_invoice::{
    Currency, InvoiceBuilder, PayeePubKey, PaymentSecret, RouteHint, RouteHintHop, RoutingFees,
};
use nosblox_social::signer::EventSigner;
use nosblox_social::snapshot::{RelayPrivacy, StoredSocial};
use nosblox_social::zap_history::{
    MAX_ZAP_HISTORY_ENTRIES, ZAP_HISTORY_FILE, ZapHistoryEntry, ZapHistoryStore, ZapTargetKind,
};
use nosblox_social::zap_http::{DialError, ZapClient, ZapClock, ZapDialer, ZapResolver, ZapStream};
use nosblox_social::zap_invoice::{
    CheckedInvoice, InvoiceBinding, MAX_INVOICE_CHARS, ZapNetwork, check_invoice, qr_matrix,
};
use nosblox_social::zap_lnurl::{
    PayAddress, PayRequest, lnurl_encode, parse_invoice_reply, parse_lud06, parse_lud16,
    parse_pay_request, pay_address, sat_range, select_tip_profile,
};
use nosblox_social::zap_policy::{
    MAX_URL_BYTES, ZapUrl, check_addresses, is_public_address, percent_encode, validate_host,
};
use nosblox_social::zap_receipt::{
    RECEIPT_RELAY_EVENT_CAP, ReceiptExpectation, ReceiptRefusal, ReceiptWatch, WatchStep, ZapState,
};
use nosblox_social::zap_request::{
    SignedZapRequest, ZapMode, ZapRequestParts, anonymous_zap_relays, anonymous_zap_request,
    check_comment, public_zap_relays, public_zap_request, unsigned_zap_request,
};
use nosblox_social::zap_split::{check_shares, check_total, review_split, split_total};
use nosblox_social::{ErrorCode, RelayEntry, SocialConfig, SocialError};
use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind, Tag, UnsignedEvent};
use nostr::key::{Keys, PublicKey};
use nostr::types::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::ops::Deref;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ---- Shared helpers -------------------------------------------------------

/// A fixed "now" for every pure check: 2027-01-15.
const NOW: u64 = 1_800_000_000;

fn code<T: std::fmt::Debug>(result: Result<T, SocialError>) -> ErrorCode {
    result.expect_err("expected a refusal").code
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let pair = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap();
            out.push(u8::from_str_radix(pair, 16).unwrap());
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn query_value<'a>(target: &'a str, name: &str) -> Option<&'a str> {
    let (_, query) = target.split_once('?')?;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

// ---- Invoice builder (synthetic node keys, signed in the test) -------------

/// `bitcoin::secp256k1::PublicKey`, named through a public projection because
/// `bitcoin` is not a direct dependency of this crate.
type NodePublicKey = <PayeePubKey as Deref>::Target;

/// Synthetic test keys. They guard nothing and are used only in these tests.
const NODE_SECRET_HEX: &str = "e126f68f7eafcc8b74f54d269fe206be715000f94dac067d1c04a8ca3b2db734";
const OTHER_NODE_SECRET_HEX: &str =
    "0101010101010101010101010101010101010101010101010101010101010101";

#[derive(Clone)]
enum Description {
    Hash([u8; 32]),
    Text(&'static str),
}

#[derive(Clone)]
struct InvoiceSpec {
    currency: Currency,
    amount_msat: Option<u64>,
    description: Description,
    timestamp: u64,
    expiry: Option<u64>,
    /// An `n` field naming a key that did not sign: a bad signature.
    wrong_payee: bool,
    /// Single-hop route hints, to lengthen the invoice.
    hints: u64,
}

impl InvoiceSpec {
    fn zap(amount_msat: u64, request_hash: [u8; 32]) -> Self {
        Self {
            currency: Currency::Bitcoin,
            amount_msat: Some(amount_msat),
            description: Description::Hash(request_hash),
            timestamp: NOW,
            expiry: None,
            wrong_payee: false,
            hints: 0,
        }
    }
}

fn build_invoice(spec: &InvoiceSpec) -> String {
    let secp = Default::default();
    let secret = NODE_SECRET_HEX.parse().unwrap();
    let other = OTHER_NODE_SECRET_HEX.parse().unwrap();
    let node: NodePublicKey = NodePublicKey::from_secret_key(&secp, &secret);
    let other_node: NodePublicKey = NodePublicKey::from_secret_key(&secp, &other);
    let mut builder = InvoiceBuilder::new(spec.currency.clone());
    if let Some(amount_msat) = spec.amount_msat {
        builder = builder.amount_milli_satoshis(amount_msat);
    }
    if let Some(expiry) = spec.expiry {
        builder = builder.expiry_time(Duration::from_secs(expiry));
    }
    if spec.wrong_payee {
        builder = builder.payee_pub_key(other_node);
    }
    for hint in 0..spec.hints {
        builder = builder.private_route(RouteHint(vec![RouteHintHop {
            src_node_id: node,
            short_channel_id: hint,
            fees: RoutingFees {
                base_msat: 1,
                proportional_millionths: 1,
            },
            cltv_expiry_delta: 40,
            htlc_minimum_msat: None,
            htlc_maximum_msat: None,
        }]));
    }
    let builder = match &spec.description {
        Description::Hash(hash) => builder.description_hash(hex(hash).parse().unwrap()),
        Description::Text(text) => builder.description((*text).to_owned()),
    };
    builder
        .payment_hash("11".repeat(32).parse().unwrap())
        .payment_secret(PaymentSecret([7; 32]))
        .duration_since_epoch(Duration::from_secs(spec.timestamp))
        .min_final_cltv_expiry_delta(144)
        .build_signed(|hash| secp.sign_ecdsa_recoverable(hash, &secret))
        .unwrap()
        .to_string()
}

fn check(
    pr: &str,
    expected_msat: u64,
    binding: InvoiceBinding<'_>,
) -> Result<CheckedInvoice, SocialError> {
    check_invoice(pr, expected_msat, binding, NOW, ZapNetwork::Mainnet)
}

// ---- ZA1: address policy ---------------------------------------------------

#[test]
fn za1_refused_host_names() {
    let long_label = format!("{}.example.test", "a".repeat(64));
    let long_name = format!("{}.test", ["abcdefgh"; 31].join("."));
    assert!(long_name.len() > 253);
    for name in [
        "",
        ".",
        "localhost",
        "LOCALHOST",
        "localhost.",
        "example",
        "intranet",
        "printer.local",
        "a.b.localhost",
        "corp.internal",
        "router.lan",
        "nas.home.arpa",
        "home.arpa",
        "abcdefghijklmnop.onion",
        "pay.example.LOCAL",
        "127.0.0.1",
        "8.8.8.8",
        "1.1",
        "example.123",
        "example.0x7f",
        "0x7f.0.0.1",
        "2130706433",
        "[::1]",
        "::1",
        "2606:4700::1111",
        "pay..example.test",
        ".example.test",
        "pay.example.test..",
        "-pay.example.test",
        "pay-.example.test",
        "pay_1.example.test",
        "pay example.test",
        "pay.example.test:443",
        "user@pay.example.test",
        "p\u{e4}y.example.test",
        "pay.example.test/",
        "pay%2eexample.test",
        long_label.as_str(),
        long_name.as_str(),
    ] {
        assert_eq!(
            code(validate_host(name)),
            ErrorCode::ZapHostRefused,
            "{name:?}"
        );
    }
}

#[test]
fn za1_accepted_host_names_are_normalised() {
    // Control for the refusals above: ordinary DNS names pass.
    for (name, expected) in [
        ("pay.example.test", "pay.example.test"),
        ("PAY.Example.TEST", "pay.example.test"),
        ("pay.example.test.", "pay.example.test"),
        ("xn--bcher-kva.example.test", "xn--bcher-kva.example.test"),
        ("a-1.b2.example.test", "a-1.b2.example.test"),
        ("123.example.test", "123.example.test"),
        // Not a refused suffix: only whole labels count.
        ("notlocal.example.test", "notlocal.example.test"),
        ("mylan.example.test", "mylan.example.test"),
        ("local.example.test", "local.example.test"),
    ] {
        assert_eq!(validate_host(name).unwrap(), expected, "{name:?}");
    }
    let label = "a".repeat(63);
    assert!(validate_host(&format!("{label}.example.test")).is_ok());
}

#[test]
fn za1_refused_urls() {
    let long = format!("https://pay.example.test/{}", "a".repeat(MAX_URL_BYTES));
    for url in [
        "http://pay.example.test/",
        "HTTPS://pay.example.test/",
        "ftp://pay.example.test/",
        "//pay.example.test/",
        "pay.example.test/",
        "https:/pay.example.test/",
        "https://user@pay.example.test/",
        "https://user:pass@pay.example.test/",
        "https://pay.example.test@evil.example.test/",
        "https://pay.example.test:443@evil.example.test/",
        "https://pay.example.test/path#fragment",
        "https://pay.example.test/#",
        "https://pay.example.test:8443/",
        "https://pay.example.test:80/",
        "https://pay.example.test:/",
        "https://pay.example.test:0443/",
        "https://pay.example.test:443:443/",
        "https://127.0.0.1/",
        "https://[::1]/",
        "https://[2606:4700::1111]:443/",
        "https://localhost/",
        "https://example/",
        "https://printer.local/lnurlp",
        "https://pay.example.test/a b",
        "https://pay.example.test/a\r\nHost: evil.example.test",
        "https://pay.example.test/a\tb",
        "https://pay.example.test/\u{e4}",
        "https://pay.example.test\\@evil.example.test/",
        "https://pay.example.test/a\"b",
        "https://pay.example.test/<a>",
        "https://pay%2eexample.test/",
        "https:///path",
        "https://",
        long.as_str(),
    ] {
        assert_eq!(
            code(ZapUrl::parse(url)),
            ErrorCode::ZapHostRefused,
            "{url:?}"
        );
    }
}

#[test]
fn za1_accepted_urls_keep_one_parsed_host_and_target() {
    for (url, host, target) in [
        ("https://pay.example.test", "pay.example.test", "/"),
        ("https://pay.example.test/", "pay.example.test", "/"),
        ("https://PAY.example.test:443/cb", "pay.example.test", "/cb"),
        (
            "https://pay.example.test./cb?x=1",
            "pay.example.test",
            "/cb?x=1",
        ),
        ("https://pay.example.test?x=1", "pay.example.test", "/?x=1"),
        (
            "https://pay.example.test/.well-known/lnurlp/alice",
            "pay.example.test",
            "/.well-known/lnurlp/alice",
        ),
        (
            "https://pay.example.test/cb?a=%41&b=c:d@e",
            "pay.example.test",
            "/cb?a=%41&b=c:d@e",
        ),
    ] {
        let parsed = ZapUrl::parse(url).unwrap();
        assert_eq!(parsed.host(), host, "{url}");
        assert_eq!(parsed.target(), target, "{url}");
        assert_eq!(parsed.as_str(), url);
    }
    let exact = format!(
        "https://pay.example.test/{}",
        "a".repeat(MAX_URL_BYTES - 25)
    );
    assert_eq!(exact.len(), MAX_URL_BYTES);
    assert!(ZapUrl::parse(&exact).is_ok());
}

#[test]
fn za1_refused_ipv4_ranges() {
    for address in [
        "0.0.0.0",
        "0.1.2.3",
        "0.255.255.255",
        "10.0.0.0",
        "10.255.255.255",
        "100.64.0.0",
        "100.127.255.255",
        "127.0.0.1",
        "127.255.255.255",
        "169.254.0.1",
        "169.254.169.254",
        "172.16.0.0",
        "172.31.255.255",
        "192.0.0.0",
        "192.0.0.255",
        "192.0.2.1",
        "192.168.0.1",
        "192.168.255.255",
        "198.18.0.0",
        "198.19.255.255",
        "198.51.100.7",
        "203.0.113.7",
        "224.0.0.1",
        "239.255.255.255",
        "240.0.0.1",
        "255.255.255.254",
        "255.255.255.255",
    ] {
        let address: IpAddr = address.parse().unwrap();
        assert!(!is_public_address(address), "{address}");
        assert_eq!(
            code(check_addresses(&[address])),
            ErrorCode::ZapHostRefused,
            "{address}"
        );
    }
}

#[test]
fn za1_public_ipv4_just_outside_each_range_is_accepted() {
    // Control: the first address on either side of each refused range.
    for address in [
        "1.0.0.0",
        "9.255.255.255",
        "11.0.0.0",
        "100.63.255.255",
        "100.128.0.0",
        "126.255.255.255",
        "128.0.0.0",
        "169.253.255.255",
        "169.255.0.0",
        "172.15.255.255",
        "172.32.0.0",
        "191.255.255.255",
        "192.0.1.0",
        "192.0.3.0",
        "192.167.255.255",
        "192.169.0.0",
        "198.17.255.255",
        "198.20.0.0",
        "198.51.99.255",
        "198.51.101.0",
        "203.0.112.255",
        "203.0.114.0",
        "223.255.255.255",
        "93.184.216.34",
    ] {
        let address: IpAddr = address.parse().unwrap();
        assert!(is_public_address(address), "{address}");
        assert!(check_addresses(&[address]).is_ok(), "{address}");
    }
}

#[test]
fn za1_ipv6_is_an_allowlist() {
    for address in [
        "::",
        "::1",
        "::ffff:8.8.8.8",
        "::ffff:127.0.0.1",
        "::8.8.8.8",
        "64:ff9b::808:808",
        "100::1",
        "fc00::1",
        "fd12:3456:789a::1",
        "fe80::1",
        "febf::1",
        "fec0::1",
        "ff02::1",
        "ff0e::1",
        "1fff:ffff::1",
        "4000::1",
        "2001::1",
        "2001:0:1::1",
        "2001:1ff:ffff::1",
        "2001:db8::1",
        "2001:db8:ffff::1",
        "2002::1",
        "2002:808:808::1",
    ] {
        let address: IpAddr = address.parse().unwrap();
        assert!(!is_public_address(address), "{address}");
        assert_eq!(
            code(check_addresses(&[address])),
            ErrorCode::ZapHostRefused,
            "{address}"
        );
    }
    // Control: inside 2000::/3 and outside the three carved-out blocks.
    for address in [
        "2000::1",
        "2001:200::1",
        "2001:db7:ffff::1",
        "2001:db9::1",
        "2003::1",
        "2606:4700:4700::1111",
        "2a00:1450:4001::1",
        "3fff:ffff::1",
    ] {
        let address: IpAddr = address.parse().unwrap();
        assert!(is_public_address(address), "{address}");
    }
}

#[test]
fn za1_every_resolved_address_must_be_public() {
    let public: IpAddr = "93.184.216.34".parse().unwrap();
    let public6: IpAddr = "2606:4700:4700::1111".parse().unwrap();
    assert!(check_addresses(&[public, public6]).is_ok());
    for private in ["10.0.0.5", "127.0.0.1", "fd00::1", "::1", "169.254.169.254"] {
        let private: IpAddr = private.parse().unwrap();
        // One public and one private address: refused as a whole, either order.
        assert_eq!(
            code(check_addresses(&[public, private])),
            ErrorCode::ZapHostRefused
        );
        assert_eq!(
            code(check_addresses(&[private, public, public6])),
            ErrorCode::ZapHostRefused
        );
    }
    // No address at all is a DNS failure, not a policy refusal.
    assert_eq!(
        code(check_addresses(&[])),
        ErrorCode::ZapProviderUnreachable
    );
}

#[test]
fn percent_encoding_leaves_only_the_unreserved_set() {
    assert_eq!(percent_encode("AZaz09-._~"), "AZaz09-._~");
    assert_eq!(
        percent_encode("{\"a\":[1,2]}&x=#/?% +"),
        "%7B%22a%22%3A%5B1%2C2%5D%7D%26x%3D%23%2F%3F%25%20%2B"
    );
    assert_eq!(percent_encode("\u{e9}\r\n"), "%C3%A9%0D%0A");
    let callback = ZapUrl::parse("https://pay.example.test/cb").unwrap();
    let with = callback
        .with_query(&[("amount", "1000"), ("comment", "a b&c=d")])
        .unwrap();
    assert_eq!(with.target(), "/cb?amount=1000&comment=a%20b%26c%3Dd");
    assert_eq!(with.host(), "pay.example.test");
    // `&` when the callback already has a query (LUD-06 step 5).
    let callback = ZapUrl::parse("https://pay.example.test/cb?id=7").unwrap();
    let with = callback.with_query(&[("amount", "1000")]).unwrap();
    assert_eq!(with.target(), "/cb?id=7&amount=1000");
    assert_eq!(
        with.as_str(),
        "https://pay.example.test/cb?id=7&amount=1000"
    );
    // A query that would make the request line unbounded is refused.
    let huge = "x".repeat(20_000);
    assert_eq!(
        code(callback.with_query(&[("comment", huge.as_str())])),
        ErrorCode::ZapProviderInvalid
    );
}

// ---- ZA3: addresses and the pay request -------------------------------------

/// `../nips/57.md` line 51: the `lnurl` tag of the example zap request, kept
/// as the opaque published string. It is the one known-answer vector for the
/// `lnurl` encoding. What it decodes to is never written out here (rule 1.9):
/// the tests decode it and check its form. Everything else uses the synthetic
/// address below.
const NIP57_LNURL: &str =
    "lnurl1dp68gurn8ghj7um5v93kketj9ehx2amn9uh8wetvdskkkmn0wahz7mrww4excup0dajx2mrv92x9xp";

/// The URL the vector encodes, decoded with the `bech32` crate itself and not
/// with the code under test.
fn nip57_decoded_url() -> String {
    let checked = CheckedHrpstring::new::<Bech32>(NIP57_LNURL).unwrap();
    assert_eq!(checked.hrp().to_lowercase(), "lnurl");
    String::from_utf8(checked.byte_iter().collect()).unwrap()
}

/// A synthetic `lud06` pay URL, on another host than the `lud16` fixtures so
/// a test can tell which of the two was used.
const LUD06_URL: &str = "https://lnurl.example.test/.well-known/lnurlp/bob";

/// `LUD06_URL` as a `lud06` value, encoded with the `bech32` crate itself.
fn lud06_fixture() -> String {
    bech32_with::<Bech32>("lnurl", LUD06_URL.as_bytes())
}

#[test]
fn za3_lud16_forms() {
    let address = parse_lud16("alice@pay.example.test").unwrap();
    assert_eq!(address.address, "alice@pay.example.test");
    assert_eq!(address.provider_domain, "pay.example.test");
    assert_eq!(
        address.url.as_str(),
        "https://pay.example.test/.well-known/lnurlp/alice"
    );
    assert_eq!(address.url.host(), "pay.example.test");
    assert_eq!(address.url.target(), "/.well-known/lnurlp/alice");
    assert_eq!(address.lnurl, lnurl_encode(address.url.as_str()).unwrap());
    // The domain is lower-cased; the whole username charset is accepted.
    let address = parse_lud16("a-z_0.9@PAY.Example.TEST").unwrap();
    assert_eq!(address.address, "a-z_0.9@pay.example.test");
    let longest = "u".repeat(64);
    assert!(parse_lud16(&format!("{longest}@pay.example.test")).is_ok());

    let too_long = format!("{}@pay.example.test", "u".repeat(65));
    for bad in [
        "",
        "alice",
        "@pay.example.test",
        "alice@",
        "Alice@pay.example.test",
        "alice+tag@pay.example.test",
        "al ice@pay.example.test",
        "al/ice@pay.example.test",
        "al%2fice@pay.example.test",
        "al\u{e9}ce@pay.example.test",
        ".@pay.example.test",
        "..@pay.example.test",
        "alice@pay.example.test@evil.example.test",
        "alice@pay.example.test/path",
        "alice@pay.example.test:443",
        "alice@pay example.test",
        too_long.as_str(),
    ] {
        assert_eq!(
            code(parse_lud16(bad)),
            ErrorCode::ZapAddressInvalid,
            "{bad:?}"
        );
    }
    // A well-formed address on a host the policy refuses.
    for bad in [
        "alice@localhost",
        "alice@example",
        "alice@127.0.0.1",
        "alice@printer.local",
        "alice@corp.internal",
        "alice@abcdefghijklmnop.onion",
        "alice@-bad.example.test",
    ] {
        assert_eq!(code(parse_lud16(bad)), ErrorCode::ZapHostRefused, "{bad:?}");
    }
}

#[test]
fn za3_lnurl_known_answer_from_nip57() {
    // What the published string decodes to, by the `bech32` crate alone.
    let url = nip57_decoded_url();
    // Its form: an https pay URL of the LUD-16 shape, one host and one name.
    let rest = url.strip_prefix("https://").expect("an https URL");
    let (host, path) = rest.split_once('/').expect("a path");
    let name = path
        .strip_prefix(".well-known/lnurlp/")
        .expect("the LUD-16 path");
    assert!(host.contains('.') && !host.contains(['@', ':', '?', '#']));
    assert!(!name.is_empty() && !name.contains(['/', '?', '#']));

    // Encoding that URL gives exactly the value in 57.md ...
    assert_eq!(lnurl_encode(&url).unwrap(), NIP57_LNURL);
    // ... and the `lud06` reader decodes the value to that URL.
    let address = parse_lud06(NIP57_LNURL).unwrap();
    assert_eq!(address.url.as_str(), url);
    assert_eq!(address.url.host(), host);
    assert_eq!(address.url.target(), format!("/{path}"));
    assert_eq!(address.provider_domain, host);
    assert_eq!(address.lnurl, NIP57_LNURL);
    assert_eq!(address.address, NIP57_LNURL);
    // The same value through the lud16 route.
    assert_eq!(
        parse_lud16(&format!("{name}@{host}")).unwrap().lnurl,
        NIP57_LNURL
    );
}

fn bech32_with<Ck: bech32::Checksum>(prefix: &str, data: &[u8]) -> String {
    bech32::encode::<Ck>(bech32::Hrp::parse(prefix).unwrap(), data).unwrap()
}

fn files_under(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Rule 1.9: no real person's Lightning address is committed. The 57.md
/// example is kept only as the opaque string above; the host and the name it
/// encodes are decoded here at run time and must not be written out in any
/// file of this crate.
#[test]
fn the_nip57_example_address_is_spelled_in_no_file_of_this_crate() {
    let url = nip57_decoded_url();
    let (host, path) = url
        .strip_prefix("https://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let name = path.strip_prefix(".well-known/lnurlp/").unwrap();
    assert!(host.contains('.') && !name.is_empty() && !name.contains('/'));
    let needles = [
        host.to_owned(),
        format!("{name}@"),
        format!("lnurlp/{name}"),
    ];
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for folder in ["src", "tests", "examples"] {
        files_under(&root.join(folder), &mut files);
    }
    assert!(
        files.len() > 40,
        "the scan found only {} files",
        files.len()
    );
    let mut holds_vector = 0;
    for file in &files {
        let text = String::from_utf8_lossy(&std::fs::read(file).unwrap()).to_ascii_lowercase();
        for needle in &needles {
            assert!(
                !text.contains(needle.as_str()),
                "{} spells the decoded example address",
                file.display()
            );
        }
        holds_vector += usize::from(text.contains(NIP57_LNURL));
    }
    // Control: the scan reads the files; this one holds the opaque vector.
    assert_eq!(holds_vector, 1);
}

#[test]
fn za3_lud06_decode() {
    let lud06 = lud06_fixture();
    // Control: the fixture is what the reader accepts and the encoder gives.
    let address = parse_lud06(&lud06).unwrap();
    assert_eq!(address.url.as_str(), LUD06_URL);
    assert_eq!(address.provider_domain, "lnurl.example.test");
    assert_eq!(address.lnurl, lud06);
    assert_eq!(lnurl_encode(LUD06_URL).unwrap(), lud06);
    // An all-upper-case string is accepted; the kept form is lower case.
    let upper = lud06.to_ascii_uppercase();
    assert_ne!(upper, lud06);
    let address = parse_lud06(&upper).unwrap();
    assert_eq!(address.lnurl, lud06);
    assert_eq!(address.url.as_str(), LUD06_URL);

    let mut mixed = lud06.clone();
    mixed.replace_range(10..11, &lud06[10..11].to_ascii_uppercase());
    assert_ne!(mixed, lud06);
    let mut wrong_checksum = lud06.clone();
    let last = if wrong_checksum.ends_with('q') {
        "p"
    } else {
        "q"
    };
    wrong_checksum.replace_range(wrong_checksum.len() - 1.., last);
    let bech32m = bech32_with::<Bech32m>("lnurl", LUD06_URL.as_bytes());
    let wrong_prefix = bech32_with::<Bech32>("lnurx", LUD06_URL.as_bytes());
    let not_ascii = bech32_with::<Bech32>("lnurl", "https://pay.example.test/\u{e9}".as_bytes());
    let too_long = bech32_with::<Bech32>(
        "lnurl",
        format!("https://pay.example.test/{}", "a".repeat(600)).as_bytes(),
    );
    assert!(too_long.len() <= 1023, "fixture must be decodable");
    let over_limit = format!("{}{}", lud06, "q".repeat(1024));
    for bad in [
        "",
        "lnurl",
        "lnurl1",
        "not bech32",
        mixed.as_str(),
        wrong_checksum.as_str(),
        bech32m.as_str(),
        wrong_prefix.as_str(),
        not_ascii.as_str(),
        over_limit.as_str(),
    ] {
        assert_eq!(
            code(parse_lud06(bad)),
            ErrorCode::ZapAddressInvalid,
            "{bad:?}"
        );
    }
    // Control: the long fixture decodes; it is only too long to refuse here.
    assert!(parse_lud06(&too_long).is_ok());

    // A valid encoding of a URL the policy refuses.
    for url in [
        "http://pay.example.test/lnurlp/alice",
        "https://127.0.0.1/lnurlp/alice",
        "https://localhost/lnurlp/alice",
        "https://pay.example.test:8443/lnurlp/alice",
        "https://user@pay.example.test/lnurlp/alice",
        "https://pay.example.test/lnurlp/alice#frag",
        "https://alice.onion/lnurlp/alice",
    ] {
        let encoded = bech32_with::<Bech32>("lnurl", url.as_bytes());
        assert_eq!(
            code(parse_lud06(&encoded)),
            ErrorCode::ZapHostRefused,
            "{url}"
        );
    }
}

#[test]
fn za3_lud16_wins_and_lud06_is_only_a_fallback() {
    let lud06 = lud06_fixture();
    let both = pay_address(Some("alice@pay.example.test"), Some(lud06.as_str())).unwrap();
    assert_eq!(both.address, "alice@pay.example.test");
    assert_eq!(both.provider_domain, "pay.example.test");
    let fallback = pay_address(None, Some(lud06.as_str())).unwrap();
    assert_eq!(fallback.provider_domain, "lnurl.example.test");
    assert_eq!(fallback.url.as_str(), LUD06_URL);
    let empty_lud16 = pay_address(Some(""), Some(lud06.as_str())).unwrap();
    assert_eq!(empty_lud16.provider_domain, "lnurl.example.test");
    // A present but refused lud16 never falls back to lud06.
    assert_eq!(
        code(pay_address(
            Some("Alice@pay.example.test"),
            Some(lud06.as_str())
        )),
        ErrorCode::ZapAddressInvalid
    );
    assert_eq!(code(pay_address(None, None)), ErrorCode::ZapNoAddress);
    assert_eq!(
        code(pay_address(Some(""), Some(""))),
        ErrorCode::ZapNoAddress
    );
}

fn provider_keys() -> Keys {
    Keys::generate()
}

fn pay_request_json(provider: &Keys) -> Value {
    json!({
        "tag": "payRequest",
        "callback": "https://cb.example.test/lnurlp/alice/callback",
        "minSendable": 1000,
        "maxSendable": 100_000_000_000u64,
        "metadata": "[[\"text/plain\",\"Tips for alice\"]]",
        "commentAllowed": 120,
        "allowsNostr": true,
        "nostrPubkey": provider.public_key().to_hex(),
    })
}

fn parse_json(value: &Value) -> Result<PayRequest, SocialError> {
    parse_pay_request(value.to_string().as_bytes())
}

#[test]
fn za3_valid_pay_request() {
    let provider = provider_keys();
    let request = parse_json(&pay_request_json(&provider)).unwrap();
    assert_eq!(request.callback.host(), "cb.example.test");
    assert_eq!(request.callback_domain(), "cb.example.test");
    assert_eq!(
        (request.min_sendable, request.max_sendable),
        (1000, 100_000_000_000)
    );
    assert_eq!((request.min_sat, request.max_sat), (1, 1_000_000));
    assert_eq!(request.comment_allowed, 120);
    assert_eq!(request.comment_max(), 120);
    assert_eq!(request.nostr_pubkey, Some(provider.public_key()));
    assert!(request.can_zap());
    assert!(request.accepts(1) && request.accepts(1_000_000) && !request.accepts(1_000_001));

    // Unknown members are ignored; commentAllowed defaults to 0.
    let mut value = pay_request_json(&provider);
    value["extra"] = json!({"nested": [1, 2, 3]});
    value.as_object_mut().unwrap().remove("commentAllowed");
    let request = parse_json(&value).unwrap();
    assert_eq!(request.comment_allowed, 0);
    assert_eq!(request.comment_max(), 0);
    // A huge commentAllowed is cut to the nosblox limit.
    value["commentAllowed"] = json!(u64::MAX);
    assert_eq!(parse_json(&value).unwrap().comment_max(), 280);
}

#[test]
fn za3_every_malformed_pay_request_field_is_refused_with_its_code() {
    let provider = provider_keys();
    let base = pay_request_json(&provider);
    let with = |key: &str, value: Value| {
        let mut changed = base.clone();
        changed[key] = value;
        changed
    };
    let without = |key: &str| {
        let mut changed = base.clone();
        changed.as_object_mut().unwrap().remove(key);
        changed
    };
    let invalid = [
        without("tag"),
        with("tag", json!("withdrawRequest")),
        with("tag", json!("payrequest")),
        with("tag", json!(1)),
        without("callback"),
        with("callback", json!(7)),
        with("callback", json!(null)),
        with("callback", json!(["https://cb.example.test/"])),
        without("minSendable"),
        without("maxSendable"),
        with("minSendable", json!("1000")),
        with("minSendable", json!(1000.0)),
        with("minSendable", json!(1000.5)),
        with("minSendable", json!(-1)),
        with("minSendable", json!(0)),
        with("minSendable", json!(null)),
        with("maxSendable", json!("100000")),
        with("maxSendable", json!(1e30)),
        with("maxSendable", json!(999)),
        without("metadata"),
        with("metadata", json!(["text/plain", "x"])),
        with("metadata", json!("m".repeat(8 * 1024 + 1))),
        with("commentAllowed", json!("120")),
        with("commentAllowed", json!(-1)),
        with("commentAllowed", json!(1.5)),
    ];
    for value in &invalid {
        assert_eq!(
            code(parse_json(value)),
            ErrorCode::ZapProviderInvalid,
            "{value}"
        );
    }
    // Control: the metadata bound is inclusive.
    assert!(parse_json(&with("metadata", json!("m".repeat(8 * 1024)))).is_ok());

    // Not a JSON object at all, or one with a repeated key.
    for body in [
        "",
        "   ",
        "null",
        "true",
        "42",
        "\"payRequest\"",
        "[]",
        "[{\"tag\":\"payRequest\"}]",
        "{",
        "{\"tag\":\"payRequest\"",
        "<html>not json</html>",
        "{\"tag\":\"payRequest\",\"tag\":\"payRequest\"}",
    ] {
        assert_eq!(
            code(parse_pay_request(body.as_bytes())),
            ErrorCode::ZapProviderInvalid,
            "{body:?}"
        );
    }
    let duplicate_callback = format!(
        "{{\"callback\":\"https://evil.example.test/\",{}",
        &base.to_string()[1..]
    );
    assert_eq!(
        code(parse_pay_request(duplicate_callback.as_bytes())),
        ErrorCode::ZapProviderInvalid
    );
    let integer_too_large = base
        .to_string()
        .replace("100000000000", "18446744073709551616");
    assert_eq!(
        code(parse_pay_request(integer_too_large.as_bytes())),
        ErrorCode::ZapProviderInvalid
    );
}

#[test]
fn za3_provider_error_reply_never_shows_its_reason() {
    let reason = "<b>Pay 1 BTC to bc1qevil</b> https://evil.example.test";
    for body in [
        json!({"status": "ERROR", "reason": reason}),
        json!({"status": "error", "reason": reason}),
        json!({"status": "ERROR"}),
        // An error reply that also looks like a pay request is still an error.
        {
            let mut both = pay_request_json(&provider_keys());
            both["status"] = json!("ERROR");
            both["reason"] = json!(reason);
            both
        },
    ] {
        let error = parse_json(&body).unwrap_err();
        assert_eq!(error.code, ErrorCode::ZapProviderError, "{body}");
        assert!(!error.to_string().contains("evil"), "{error}");
        assert!(!error.to_string().contains("BTC"), "{error}");
        let error = parse_invoice_reply(body.to_string().as_bytes()).unwrap_err();
        assert_eq!(error.code, ErrorCode::ZapProviderError);
        assert!(!error.to_string().contains("evil"), "{error}");
    }
    // Control: `status: OK` is not an error.
    let mut ok = pay_request_json(&provider_keys());
    ok["status"] = json!("OK");
    assert!(parse_json(&ok).is_ok());
}

#[test]
fn za3_callback_on_a_refused_host_is_refused() {
    let provider = provider_keys();
    for callback in [
        "http://cb.example.test/callback",
        "https://127.0.0.1/callback",
        "https://10.0.0.1/callback",
        "https://[::1]/callback",
        "https://localhost/callback",
        "https://router.lan/callback",
        "https://cb.example.test:8443/callback",
        "https://user@cb.example.test/callback",
        "https://cb.example.test/callback#frag",
        "https://cb.example.test/call back",
        "/relative/callback",
        "",
    ] {
        let mut value = pay_request_json(&provider);
        value["callback"] = json!(callback);
        assert_eq!(
            code(parse_json(&value)),
            ErrorCode::ZapHostRefused,
            "{callback:?}"
        );
    }
    let mut value = pay_request_json(&provider);
    value["callback"] = json!(format!("https://cb.example.test/{}", "a".repeat(2048)));
    assert_eq!(code(parse_json(&value)), ErrorCode::ZapHostRefused);
    // Control: a callback on another public host is accepted and reported.
    let mut value = pay_request_json(&provider);
    value["callback"] = json!("https://other.example.test/cb?id=1");
    assert_eq!(
        parse_json(&value).unwrap().callback_domain(),
        "other.example.test"
    );
}

#[test]
fn za3_zap_support_needs_allows_nostr_and_a_valid_key() {
    let provider = provider_keys();
    let key = provider.public_key().to_hex();
    let cases = [
        (json!(true), json!(key.clone()), true),
        (json!(true), json!(key.to_ascii_uppercase()), true),
        (json!(false), json!(key.clone()), false),
        (json!("true"), json!(key.clone()), false),
        (json!(1), json!(key.clone()), false),
        (json!(null), json!(key.clone()), false),
        (json!(true), json!(null), false),
        (json!(true), json!(""), false),
        (json!(true), json!(&key[..63]), false),
        (json!(true), json!(format!("{key}00")), false),
        (json!(true), json!("zz".repeat(32)), false),
        // 64 hex characters that are not a point on the curve.
        (json!(true), json!("ff".repeat(32)), false),
        (json!(true), json!(format!("npub1{}", &key[..59])), false),
        (json!(true), json!(7), false),
    ];
    for (allows, pubkey, expected) in cases {
        let mut value = pay_request_json(&provider);
        value["allowsNostr"] = allows.clone();
        value["nostrPubkey"] = pubkey.clone();
        // Never a refusal: without zap support a private tip is still offered.
        let request = parse_json(&value).unwrap();
        assert_eq!(request.can_zap(), expected, "{allows} {pubkey}");
    }
    let mut value = pay_request_json(&provider);
    value.as_object_mut().unwrap().remove("allowsNostr");
    assert!(!parse_json(&value).unwrap().can_zap());
}

#[test]
fn za3_whole_sat_range_rounding_and_empty_range() {
    assert_eq!(sat_range(1500, 100_000).unwrap(), (2, 100));
    assert_eq!(sat_range(1000, 1500).unwrap(), (1, 1));
    assert_eq!(sat_range(1, 1000).unwrap(), (1, 1));
    assert_eq!(sat_range(1, u64::MAX).unwrap(), (1, 1_000_000));
    assert_eq!(
        sat_range(1_000_000_000, u64::MAX).unwrap(),
        (1_000_000, 1_000_000)
    );
    for (min, max) in [
        (1, 999),
        (1_000_000_001, u64::MAX),
        (1001, 1999),
        (u64::MAX, u64::MAX),
        (u64::MAX - 1, u64::MAX),
    ] {
        assert_eq!(
            code(sat_range(min, max)),
            ErrorCode::ZapRangeEmpty,
            "{min} {max}"
        );
    }
    // The same rule through the pay request.
    let mut value = pay_request_json(&provider_keys());
    value["minSendable"] = json!(1);
    value["maxSendable"] = json!(999);
    assert_eq!(code(parse_json(&value)), ErrorCode::ZapRangeEmpty);
    value["minSendable"] = json!(1500);
    value["maxSendable"] = json!(2_500_999);
    let request = parse_json(&value).unwrap();
    assert_eq!((request.min_sat, request.max_sat), (2, 2500));
}

#[test]
fn za3_invoice_reply_needs_a_string_pr() {
    assert_eq!(
        parse_invoice_reply(br#"{"pr":"lnbc1example","routes":[]}"#).unwrap(),
        "lnbc1example"
    );
    for body in [
        "{}",
        "{\"pr\":null}",
        "{\"pr\":7}",
        "{\"pr\":[\"lnbc1\"]}",
        "{\"invoice\":\"lnbc1\"}",
        "[\"lnbc1\"]",
        "\"lnbc1\"",
        "",
        "{\"pr\":\"a\",\"pr\":\"b\"}",
    ] {
        assert_eq!(
            code(parse_invoice_reply(body.as_bytes())),
            ErrorCode::ZapProviderInvalid,
            "{body:?}"
        );
    }
}

// ---- Tip profile selection (3.2, finding 41) ---------------------------------

fn profile(keys: &Keys, created_at: u64, content: Value) -> Event {
    EventBuilder::new(Kind::Metadata, content.to_string())
        .custom_created_at(Timestamp::from_secs(created_at))
        .finalize(keys)
        .unwrap()
}

#[test]
fn tip_profile_takes_the_newest_valid_kind_0_of_the_recipient() {
    let recipient = Keys::generate();
    let attacker = Keys::generate();
    let old = profile(&recipient, 100, json!({"lud16": "old@pay.example.test"}));
    let new = profile(
        &recipient,
        200,
        json!({"lud16": "new@pay.example.test", "name": "A"}),
    );
    // A later-dated kind 0 from another key (the relay client does not check
    // that an event matches the filter).
    let forged = profile(&attacker, 900, json!({"lud16": "evil@evil.example.test"}));
    // A later event of the recipient that is not kind 0.
    let note = EventBuilder::new(
        Kind::TextNote,
        json!({"lud16": "note@evil.example.test"}).to_string(),
    )
    .custom_created_at(Timestamp::from_secs(800))
    .finalize(&recipient)
    .unwrap();
    // A later kind 0 with a signature that does not verify.
    let mut bad_signature = profile(&recipient, 700, json!({"lud16": "sig@evil.example.test"}));
    bad_signature.sig = old.sig;
    // A later kind 0 whose content was changed after signing.
    let mut altered = profile(&recipient, 600, json!({"lud16": "ok@pay.example.test"}));
    altered.content = json!({"lud16": "altered@evil.example.test"}).to_string();
    // A later kind 0 that is over the size limit.
    let oversize = profile(
        &recipient,
        500,
        json!({"lud16": "big@evil.example.test", "about": "x".repeat(70 * 1024)}),
    );
    let events = [
        forged,
        note,
        bad_signature,
        altered,
        oversize,
        old.clone(),
        new.clone(),
    ];
    let selected = select_tip_profile(&recipient.public_key(), &events, None).unwrap();
    assert_eq!(selected.event, new);
    assert_eq!(selected.address.address, "new@pay.example.test");
    // The order the relays answered in does not matter.
    let mut reversed = events.to_vec();
    reversed.reverse();
    let selected = select_tip_profile(&recipient.public_key(), &reversed, None).unwrap();
    assert_eq!(selected.event, new);
    // Control: on its own, each rejected event leaves no candidate.
    for ignored in &events[..5] {
        assert_eq!(
            code(select_tip_profile(
                &recipient.public_key(),
                std::slice::from_ref(ignored),
                None
            )),
            ErrorCode::ZapNoAddress
        );
    }
}

#[test]
fn tip_profile_tie_stale_cache_and_missing_address() {
    let recipient = Keys::generate();
    let key = recipient.public_key();
    // Equal created_at: the lower event id wins (NIP-01).
    let a = profile(&recipient, 300, json!({"lud16": "a@pay.example.test"}));
    let b = profile(&recipient, 300, json!({"lud16": "b@pay.example.test"}));
    let lower = if a.id < b.id { a.clone() } else { b.clone() };
    for events in [[a.clone(), b.clone()], [b.clone(), a.clone()]] {
        assert_eq!(
            select_tip_profile(&key, &events, None).unwrap().event,
            lower
        );
    }
    // The cache holds a newer profile than any relay returned: refused.
    let events = [a.clone()];
    assert_eq!(
        code(select_tip_profile(&key, &events, Some(301))),
        ErrorCode::ZapProfileStale
    );
    // Control: a cache that is as old or older does not refuse.
    assert!(select_tip_profile(&key, &events, Some(300)).is_ok());
    assert!(select_tip_profile(&key, &events, Some(1)).is_ok());

    assert_eq!(
        code(select_tip_profile(&key, &[], None)),
        ErrorCode::ZapNoAddress
    );
    for content in [
        json!({"name": "no address"}),
        json!({"lud16": null, "lud06": 7}),
        json!({"lud16": ""}),
        json!(["lud16", "a@pay.example.test"]),
        json!("a@pay.example.test"),
    ] {
        let events = [profile(&recipient, 400, content.clone())];
        assert_eq!(
            code(select_tip_profile(&key, &events, None)),
            ErrorCode::ZapNoAddress,
            "{content}"
        );
    }
    // The newest profile decides, even when it has no usable address and an
    // older one had: the recipient removed it.
    let events = [
        a.clone(),
        profile(&recipient, 400, json!({"name": "removed"})),
    ];
    assert_eq!(
        code(select_tip_profile(&key, &events, None)),
        ErrorCode::ZapNoAddress
    );
    // Content that is not JSON, and an address the rules refuse.
    let not_json = EventBuilder::new(Kind::Metadata, "not json")
        .custom_created_at(Timestamp::from_secs(500))
        .finalize(&recipient)
        .unwrap();
    assert_eq!(
        code(select_tip_profile(&key, &[not_json], None)),
        ErrorCode::ZapNoAddress
    );
    let local = [profile(&recipient, 600, json!({"lud16": "a@localhost"}))];
    assert_eq!(
        code(select_tip_profile(&key, &local, None)),
        ErrorCode::ZapHostRefused
    );
    let lud06 = [profile(&recipient, 700, json!({"lud06": lud06_fixture()}))];
    assert_eq!(
        select_tip_profile(&key, &lud06, None)
            .unwrap()
            .address
            .provider_domain,
        "lnurl.example.test"
    );
}

// ---- ZA4: the zap request ---------------------------------------------------

fn social_config() -> SocialConfig {
    // Never used for I/O: the relay rules below are pure functions.
    let mut config = SocialConfig::production(PathBuf::from("zap-proto-not-used"));
    config.default_relays = vec![
        RelayEntry::public("wss://default-one.relay.test", true, true),
        RelayEntry::public("wss://default-two.relay.test", true, true),
    ];
    config.discovery_relays = vec!["wss://discovery.relay.test".to_owned()];
    config
}

fn social_with(owner: &Keys, relays: Vec<RelayEntry>) -> StoredSocial {
    let mut social = StoredSocial::empty(&owner.public_key());
    social.local_relays = Some(relays);
    social
}

fn private_relay(url: &str) -> RelayEntry {
    RelayEntry {
        private: true,
        ..RelayEntry::public(url, true, true)
    }
}

#[test]
fn za4_public_relays_are_the_public_read_relays_in_list_order() {
    let owner = Keys::generate();
    let config = social_config();
    let privacy = RelayPrivacy {
        private_relays: vec![
            private_relay("wss://private.relay.test"),
            // Also in the public list: the private mark wins.
            private_relay("wss://both.relay.test"),
        ],
        ..RelayPrivacy::default()
    };
    let social = social_with(
        &owner,
        vec![
            RelayEntry::public("wss://b.relay.test", true, true),
            RelayEntry::public("wss://write-only.relay.test", false, true),
            RelayEntry::public("wss://both.relay.test", true, true),
            RelayEntry::public("wss://a.relay.test", true, false),
        ],
    );
    let relays = public_zap_relays(&social, &config, &privacy).unwrap();
    // List order (not sorted); no write-only, private or discovery relay.
    assert_eq!(relays, ["wss://b.relay.test", "wss://a.relay.test"]);

    // Seven public read relays: the first six.
    let seven: Vec<RelayEntry> = (1..=7)
        .map(|n| RelayEntry::public(format!("wss://r{n}.relay.test"), true, true))
        .collect();
    let relays = public_zap_relays(&social_with(&owner, seven), &config, &privacy).unwrap();
    assert_eq!(relays.len(), 6);
    assert_eq!(relays[0], "wss://r1.relay.test");
    assert_eq!(relays[5], "wss://r6.relay.test");

    // No list of their own: the default relays (a new player can zap).
    let relays = public_zap_relays(
        &StoredSocial::empty(&owner.public_key()),
        &config,
        &RelayPrivacy::default(),
    )
    .unwrap();
    assert_eq!(
        relays,
        [
            "wss://default-one.relay.test",
            "wss://default-two.relay.test"
        ]
    );
    assert!(!relays.iter().any(|url| url.contains("discovery")));
}

#[test]
fn za4_relay_refusals() {
    let owner = Keys::generate();
    let config = social_config();
    let private_only = RelayPrivacy {
        private_only: true,
        private_relays: vec![private_relay("wss://private.relay.test")],
        ..RelayPrivacy::default()
    };
    let social = social_with(
        &owner,
        vec![RelayEntry::public("wss://a.relay.test", true, true)],
    );
    assert_eq!(
        code(public_zap_relays(&social, &config, &private_only)),
        ErrorCode::ZapPrivateOnly
    );
    assert_eq!(
        code(anonymous_zap_relays(&config, &private_only)),
        ErrorCode::ZapPrivateOnly
    );
    // Not private-only, but no public read relay: only write relays and a
    // private read relay.
    let privacy = RelayPrivacy {
        private_relays: vec![private_relay("wss://private.relay.test")],
        ..RelayPrivacy::default()
    };
    let write_only = social_with(
        &owner,
        vec![RelayEntry::public("wss://w.relay.test", false, true)],
    );
    assert_eq!(
        code(public_zap_relays(&write_only, &config, &privacy)),
        ErrorCode::ZapNoRelays
    );
    // The anonymous zap does not depend on the player's list.
    assert!(anonymous_zap_relays(&config, &privacy).is_ok());
    let mut no_defaults = social_config();
    no_defaults.default_relays.clear();
    assert_eq!(
        code(anonymous_zap_relays(&no_defaults, &privacy)),
        ErrorCode::ZapNoRelays
    );
    // Control: with the same settings the public zap still has the list.
    assert!(public_zap_relays(&social, &no_defaults, &privacy).is_ok());
}

#[test]
fn za4_anonymous_relays_never_come_from_the_identity() {
    let config = social_config();
    let alice = Keys::generate();
    let bob = Keys::generate();
    let alice_social = social_with(
        &alice,
        vec![RelayEntry::public("wss://alice.relay.test", true, true)],
    );
    let bob_social = social_with(
        &bob,
        vec![RelayEntry::public("wss://bob.relay.test", true, true)],
    );
    let alice_privacy = RelayPrivacy {
        private_relays: vec![private_relay("wss://alice-private.relay.test")],
        ..RelayPrivacy::default()
    };
    let bob_privacy = RelayPrivacy::default();
    let alice_anonymous = anonymous_zap_relays(&config, &alice_privacy).unwrap();
    let bob_anonymous = anonymous_zap_relays(&config, &bob_privacy).unwrap();
    // Two identities with different relay lists: identical anonymous relays,
    // exactly the configured default relays in configured order.
    assert_eq!(alice_anonymous, bob_anonymous);
    assert_eq!(
        alice_anonymous,
        [
            "wss://default-one.relay.test",
            "wss://default-two.relay.test"
        ]
    );
    // Control: their public zaps name their own, different lists.
    let alice_public = public_zap_relays(&alice_social, &config, &alice_privacy).unwrap();
    let bob_public = public_zap_relays(&bob_social, &config, &bob_privacy).unwrap();
    assert_eq!(alice_public, ["wss://alice.relay.test"]);
    assert_eq!(bob_public, ["wss://bob.relay.test"]);
    assert_ne!(alice_public, bob_public);

    // A default relay the player marked private is still never named.
    let marked = RelayPrivacy {
        private_relays: vec![private_relay("wss://default-one.relay.test")],
        ..RelayPrivacy::default()
    };
    assert_eq!(
        anonymous_zap_relays(&config, &marked).unwrap(),
        ["wss://default-two.relay.test"]
    );
    // A malformed or repeated default entry is skipped, and at most six are named.
    let mut many = social_config();
    many.default_relays = (1..=8)
        .map(|n| RelayEntry::public(format!("wss://d{n}.relay.test"), true, true))
        .collect();
    many.default_relays
        .insert(0, RelayEntry::public("http://not-a-relay.test", true, true));
    many.default_relays
        .insert(1, RelayEntry::public("wss://d1.relay.test", true, true));
    let relays = anonymous_zap_relays(&many, &RelayPrivacy::default()).unwrap();
    assert_eq!(relays.len(), 6);
    assert_eq!(relays[0], "wss://d1.relay.test");
    assert_eq!(relays[1], "wss://d2.relay.test");
}

struct RequestFixture {
    recipient: Keys,
    relays: Vec<String>,
    address: PayAddress,
}

impl RequestFixture {
    fn new() -> Self {
        Self {
            recipient: Keys::generate(),
            relays: vec![
                "wss://one.relay.test".to_owned(),
                "wss://two.relay.test".to_owned(),
            ],
            address: parse_lud16("alice@pay.example.test").unwrap(),
        }
    }

    fn parts<'a>(&'a self, amount_sat: u64, comment: &'a str) -> ZapRequestParts<'a> {
        ZapRequestParts {
            recipient: self.recipient.public_key(),
            relays: &self.relays,
            amount_sat,
            address: &self.address,
            comment,
            created_at: NOW,
        }
    }
}

async fn sign_with(
    keys: &Keys,
    parts: &ZapRequestParts<'_>,
) -> Result<SignedZapRequest, SocialError> {
    let signer = EventSigner::Local(keys.clone());
    let owner = keys.public_key();
    public_zap_request(parts, owner, |unsigned| async move {
        signer.sign(owner, unsigned).await
    })
    .await
}

#[tokio::test]
async fn za4_public_request_has_exactly_the_tags_of_the_spec() {
    let fixture = RequestFixture::new();
    let identity = Keys::generate();
    let comment = "Thanks \u{1f44d} for the \"mod\" & more";
    let request = sign_with(&identity, &fixture.parts(21, comment))
        .await
        .unwrap();
    let event = Event::from_json(request.json()).unwrap();
    event.verify().unwrap();
    assert_eq!(event.kind, Kind::ZapRequest);
    assert_eq!(event.kind.as_u16(), 9734);
    assert_eq!(event.pubkey, identity.public_key());
    assert_eq!(event.created_at.as_secs(), NOW);
    assert_eq!(event.content, comment);
    let tags: Vec<Vec<String>> = event
        .tags
        .iter()
        .map(|tag| tag.as_slice().to_vec())
        .collect();
    assert_eq!(
        tags,
        vec![
            vec![
                "relays".to_owned(),
                "wss://one.relay.test".to_owned(),
                "wss://two.relay.test".to_owned()
            ],
            vec!["amount".to_owned(), "21000".to_owned()],
            vec!["lnurl".to_owned(), fixture.address.lnurl.clone()],
            vec!["p".to_owned(), fixture.recipient.public_key().to_hex()],
        ]
    );
    // No e, a, k or P tag: the public record names no package.
    for forbidden in ["e", "a", "k", "P"] {
        assert!(!tags.iter().any(|tag| tag[0] == forbidden));
    }
    assert_eq!(request.id(), event.id);
    assert_eq!(request.author(), identity.public_key());
    assert_eq!(request.recipient(), fixture.recipient.public_key());
    assert_eq!(request.amount_msat(), 21_000);
    assert_eq!(request.created_at(), NOW);
    assert_eq!(request.lnurl(), fixture.address.lnurl);
    assert_eq!(request.relays(), fixture.relays.as_slice());
}

#[tokio::test]
async fn za4_the_bytes_hashed_are_the_bytes_sent() {
    let fixture = RequestFixture::new();
    let identity = Keys::generate();
    let provider = provider_keys();
    let request = sign_with(&identity, &fixture.parts(21, "a & b = c? #1 100%"))
        .await
        .unwrap();
    assert_eq!(request.sha256(), &sha256(request.json().as_bytes()));

    let pay_request = parse_json(&pay_request_json(&provider)).unwrap();
    let url = pay_request.zap_callback(&request).unwrap();
    assert_eq!(url.host(), "cb.example.test");
    let target = url.target();
    assert!(
        target.starts_with("/lnurlp/alice/callback?amount=21000&nostr=%7B"),
        "{target}"
    );
    // Every byte outside the unreserved set is percent-encoded.
    let (_, query) = target.split_once('?').unwrap();
    assert!(
        query
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~%&=".contains(&b))
    );
    assert_eq!(query.matches('&').count(), 2);
    assert_eq!(query.matches('=').count(), 3);
    // The `nostr` value decodes to exactly the hashed bytes.
    let sent = percent_decode(query_value(target, "nostr").unwrap());
    assert_eq!(sent, request.json());
    assert_eq!(sha256(sent.as_bytes()), *request.sha256());
    // One amount: the query value, the tag and the invoice amount.
    assert_eq!(query_value(target, "amount"), Some("21000"));
    assert_eq!(query_value(target, "lnurl"), Some(request.lnurl()));
    let event = Event::from_json(&sent).unwrap();
    let amount_tag = event
        .tags
        .iter()
        .find(|tag| tag.as_slice()[0] == "amount")
        .unwrap();
    assert_eq!(amount_tag.as_slice()[1], "21000");
    // A callback that already has a query gets `&`.
    let mut value = pay_request_json(&provider);
    value["callback"] = json!("https://cb.example.test/cb?session=9");
    let url = parse_json(&value).unwrap().zap_callback(&request).unwrap();
    assert!(
        url.target()
            .starts_with("/cb?session=9&amount=21000&nostr=")
    );

    // Control: another comment gives other bytes and another hash.
    let other = sign_with(&identity, &fixture.parts(21, "other"))
        .await
        .unwrap();
    assert_ne!(other.sha256(), request.sha256());
    assert_ne!(other.json(), request.json());
}

#[tokio::test]
async fn za4_callback_refuses_what_the_provider_does_not_accept() {
    let fixture = RequestFixture::new();
    let identity = Keys::generate();
    let provider = provider_keys();
    let request = sign_with(&identity, &fixture.parts(21, "")).await.unwrap();
    // A provider without zap support cannot get a zap request.
    let mut value = pay_request_json(&provider);
    value["allowsNostr"] = json!(false);
    let no_zap = parse_json(&value).unwrap();
    assert_eq!(
        code(no_zap.zap_callback(&request)),
        ErrorCode::ZapModeUnavailable
    );
    // An amount outside the provider's range.
    let mut value = pay_request_json(&provider);
    value["minSendable"] = json!(50_000);
    let narrow = parse_json(&value).unwrap();
    assert_eq!(
        code(narrow.zap_callback(&request)),
        ErrorCode::ZapAmountRange
    );
    assert_eq!(
        code(narrow.private_callback(21, "")),
        ErrorCode::ZapAmountRange
    );
    assert!(narrow.private_callback(50, "").is_ok());
}

#[test]
fn za4_private_tip_sends_amount_and_comment_only() {
    let provider = provider_keys();
    let pay_request = parse_json(&pay_request_json(&provider)).unwrap();
    let url = pay_request.private_callback(21, "").unwrap();
    assert_eq!(url.target(), "/lnurlp/alice/callback?amount=21000");
    let url = pay_request.private_callback(21, "thanks & bye").unwrap();
    assert_eq!(
        url.target(),
        "/lnurlp/alice/callback?amount=21000&comment=thanks%20%26%20bye"
    );
    // Never a zap request or an lnurl value.
    assert_eq!(query_value(url.target(), "nostr"), None);
    assert_eq!(query_value(url.target(), "lnurl"), None);
    // commentAllowed is 120 characters here.
    assert!(
        pay_request
            .private_callback(21, &"\u{e9}".repeat(120))
            .is_ok()
    );
    assert_eq!(
        code(pay_request.private_callback(21, &"c".repeat(121))),
        ErrorCode::ZapCommentTooLong
    );
    let mut value = pay_request_json(&provider);
    value.as_object_mut().unwrap().remove("commentAllowed");
    let no_comments = parse_json(&value).unwrap();
    assert_eq!(
        code(no_comments.private_callback(21, "x")),
        ErrorCode::ZapCommentTooLong
    );
    assert!(no_comments.private_callback(21, "").is_ok());
}

#[test]
fn za4_comment_rule() {
    let limit = "\u{1f600}".repeat(280);
    let over = "\u{1f600}".repeat(281);
    for mode in [ZapMode::Public, ZapMode::Anonymous] {
        // Characters, not bytes; the provider's limit does not apply to zaps.
        assert!(check_comment(&limit, mode, 0).is_ok());
        assert_eq!(
            code(check_comment(&over, mode, 1000)),
            ErrorCode::ZapCommentTooLong
        );
    }
    assert!(check_comment("", ZapMode::Private, 0).is_ok());
    assert!(check_comment("12345", ZapMode::Private, 5).is_ok());
    assert_eq!(
        code(check_comment("123456", ZapMode::Private, 5)),
        ErrorCode::ZapCommentTooLong
    );
    assert_eq!(
        code(check_comment(&over, ZapMode::Private, 1000)),
        ErrorCode::ZapCommentTooLong
    );
    let fixture = RequestFixture::new();
    assert!(anonymous_zap_request(&fixture.parts(1, &limit)).is_ok());
    assert_eq!(
        code(anonymous_zap_request(&fixture.parts(1, &over))),
        ErrorCode::ZapCommentTooLong
    );
}

#[test]
fn za4_request_input_bounds() {
    let fixture = RequestFixture::new();
    let author = Keys::generate().public_key();
    for amount in [0, 1_000_001, u64::MAX] {
        assert_eq!(
            code(unsigned_zap_request(&fixture.parts(amount, ""), author)),
            ErrorCode::ZapAmountRange
        );
    }
    assert!(unsigned_zap_request(&fixture.parts(1, ""), author).is_ok());
    assert!(unsigned_zap_request(&fixture.parts(1_000_000, ""), author).is_ok());
    let mut none = RequestFixture::new();
    none.relays.clear();
    assert_eq!(
        code(unsigned_zap_request(&none.parts(1, ""), author)),
        ErrorCode::ZapNoRelays
    );
    let mut seven = RequestFixture::new();
    seven.relays = (1..=7).map(|n| format!("wss://r{n}.relay.test")).collect();
    assert_eq!(
        code(unsigned_zap_request(&seven.parts(1, ""), author)),
        ErrorCode::Internal
    );
}

#[tokio::test]
async fn za4_anonymous_request_uses_a_new_key_every_time() {
    let fixture = RequestFixture::new();
    let identity = Keys::generate();
    let first = anonymous_zap_request(&fixture.parts(21, "hi")).unwrap();
    let second = anonymous_zap_request(&fixture.parts(21, "hi")).unwrap();
    assert_ne!(first.author(), second.author());
    assert_ne!(first.id(), second.id());
    for request in [&first, &second] {
        let event = Event::from_json(request.json()).unwrap();
        event.verify().unwrap();
        assert_eq!(event.pubkey, request.author());
        assert_ne!(event.pubkey, identity.public_key());
        assert_ne!(event.pubkey, fixture.recipient.public_key());
        assert_eq!(event.kind.as_u16(), 9734);
        assert_eq!(event.tags.len(), 4);
        assert_eq!(request.sha256(), &sha256(request.json().as_bytes()));
    }
    // Control: the public request is signed by the identity, every time.
    let public_one = sign_with(&identity, &fixture.parts(21, "hi"))
        .await
        .unwrap();
    let public_two = sign_with(&identity, &fixture.parts(21, "hi"))
        .await
        .unwrap();
    assert_eq!(public_one.author(), identity.public_key());
    assert_eq!(public_two.author(), identity.public_key());
}

#[tokio::test]
async fn za4_what_the_signer_returns_is_checked_against_the_request() {
    let fixture = RequestFixture::new();
    let identity = Keys::generate();
    let owner = identity.public_key();
    let parts = fixture.parts(21, "original");
    type Change = fn(&mut UnsignedEvent);
    let changes: [(&str, Change); 5] = [
        ("content", |event| event.content = "changed".to_owned()),
        ("extra tag", |event| {
            event
                .tags
                .push(Tag::parse(["e", &"00".repeat(32)]).unwrap())
        }),
        ("amount tag", |event| {
            let mut tags: Vec<Tag> = event.tags.iter().cloned().collect();
            tags[1] = Tag::parse(["amount", "2100000"]).unwrap();
            event.tags = tags.into_iter().collect();
        }),
        ("created_at", |event| {
            event.created_at = Timestamp::from_secs(NOW + 1)
        }),
        ("kind", |event| event.kind = Kind::TextNote),
    ];
    for (name, change) in changes {
        let keys = identity.clone();
        let result = public_zap_request(&parts, owner, |mut unsigned| async move {
            change(&mut unsigned);
            unsigned.id = None;
            Ok(unsigned.finalize(&keys).unwrap())
        })
        .await;
        assert_eq!(code(result), ErrorCode::RemoteSignerMismatch, "{name}");
    }
    // A signer that answers with another key's (valid) signature.
    let other = Keys::generate();
    let result = public_zap_request(&parts, owner, |unsigned| async move {
        let mut theirs = unsigned;
        theirs.pubkey = other.public_key();
        theirs.id = None;
        Ok(theirs.finalize(&other).unwrap())
    })
    .await;
    assert_eq!(code(result), ErrorCode::RemoteSignerMismatch);
    // A signature that does not verify.
    let keys = identity.clone();
    let result = public_zap_request(&parts, owner, |unsigned| async move {
        let mut event = unsigned.clone().finalize(&keys).unwrap();
        let mut again = unsigned;
        again.content = "x".to_owned();
        again.id = None;
        event.sig = again.finalize(&keys).unwrap().sig;
        Ok(event)
    })
    .await;
    assert_eq!(code(result), ErrorCode::RemoteSignerMismatch);
    // A refusing or unreachable signer: its code passes through unchanged.
    for refusal in [
        ErrorCode::RemoteSignerRejected,
        ErrorCode::RemoteSignerUnreachable,
    ] {
        let result = public_zap_request(&parts, owner, |_| async move {
            Err(SocialError::new(refusal, "refused"))
        })
        .await;
        assert_eq!(code(result), refusal);
    }
    // A read-only identity has no signer; the service refuses before this.
    // Control: the exact event, signed by the owner, is accepted.
    assert!(sign_with(&identity, &parts).await.is_ok());
}

// ---- ZA5: invoice checks ------------------------------------------------------

const REQUEST_HASH: [u8; 32] = [0x5a; 32];

fn zap_binding() -> InvoiceBinding<'static> {
    InvoiceBinding::ZapRequest(&REQUEST_HASH)
}

#[test]
fn za5_a_valid_invoice_passes() {
    let pr = build_invoice(&InvoiceSpec::zap(21_000, REQUEST_HASH));
    assert!(pr.starts_with("lnbc210n1"), "{pr}");
    let invoice = check(&pr, 21_000, zap_binding()).unwrap();
    assert_eq!(invoice.as_str(), pr);
    assert_eq!(invoice.amount_msat(), 21_000);
    assert_eq!(invoice.payment_hash(), "11".repeat(32));
    assert_eq!(invoice.timestamp(), NOW);
    assert_eq!(invoice.expires_at(), NOW + 3600);
    assert!(!invoice.is_expired_at(NOW + 3599));
    assert!(invoice.is_expired_at(NOW + 3600));
    // The amount matches whatever multiplier it is written with.
    for amount_msat in [1_000, 10_000, 2_500_000, 100_000_000, 1_000_000_000] {
        let pr = build_invoice(&InvoiceSpec::zap(amount_msat, REQUEST_HASH));
        assert_eq!(
            check(&pr, amount_msat, zap_binding())
                .unwrap()
                .amount_msat(),
            amount_msat,
            "{pr}"
        );
    }
}

#[test]
fn za5_wrong_and_missing_amount() {
    let pr = build_invoice(&InvoiceSpec::zap(21_000, REQUEST_HASH));
    for expected in [20_999, 21_001, 21, 2_100, 210_000, 0, u64::MAX] {
        assert_eq!(
            code(check(&pr, expected, zap_binding())),
            ErrorCode::ZapInvoiceMismatch,
            "{expected}"
        );
    }
    let amountless = build_invoice(&InvoiceSpec {
        amount_msat: None,
        ..InvoiceSpec::zap(0, REQUEST_HASH)
    });
    assert!(amountless.starts_with("lnbc1"), "{amountless}");
    for binding in [zap_binding(), InvoiceBinding::PrivateTip] {
        assert_eq!(
            code(check(&amountless, 21_000, binding)),
            ErrorCode::ZapInvoiceMismatch
        );
        assert_eq!(
            code(check(&amountless, 0, binding)),
            ErrorCode::ZapInvoiceMismatch
        );
    }
}

#[test]
fn za5_description_hash_binds_the_zap_request() {
    let pr = build_invoice(&InvoiceSpec::zap(21_000, REQUEST_HASH));
    let mut other = REQUEST_HASH;
    other[31] ^= 1;
    assert_eq!(
        code(check(&pr, 21_000, InvoiceBinding::ZapRequest(&other))),
        ErrorCode::ZapInvoiceMismatch
    );
    // `d` instead of `h` is refused for a zap, even when the text is the hash.
    let text = build_invoice(&InvoiceSpec {
        description: Description::Text("zap"),
        ..InvoiceSpec::zap(21_000, REQUEST_HASH)
    });
    assert_eq!(
        code(check(&text, 21_000, zap_binding())),
        ErrorCode::ZapInvoiceMismatch
    );
    // Private tip: the description is not checked, either form passes.
    assert!(check(&text, 21_000, InvoiceBinding::PrivateTip).is_ok());
    assert!(check(&pr, 21_000, InvoiceBinding::PrivateTip).is_ok());
    // ... but the amount still is.
    assert_eq!(
        code(check(&text, 22_000, InvoiceBinding::PrivateTip)),
        ErrorCode::ZapInvoiceMismatch
    );
}

#[test]
fn za5_expiry_and_timestamp() {
    let at = |timestamp: u64, expiry: Option<u64>| {
        build_invoice(&InvoiceSpec {
            timestamp,
            expiry,
            ..InvoiceSpec::zap(21_000, REQUEST_HASH)
        })
    };
    // Default expiry is 3600 s: exactly 60 s left passes, 59 s does not.
    assert!(check(&at(NOW - 3540, None), 21_000, zap_binding()).is_ok());
    assert_eq!(
        code(check(&at(NOW - 3541, None), 21_000, zap_binding())),
        ErrorCode::ZapInvoiceExpired
    );
    // An explicit `x` field.
    assert!(check(&at(NOW, Some(60)), 21_000, zap_binding()).is_ok());
    assert_eq!(
        code(check(&at(NOW, Some(59)), 21_000, zap_binding())),
        ErrorCode::ZapInvoiceExpired
    );
    assert_eq!(
        code(check(&at(NOW - 86_400, Some(600)), 21_000, zap_binding())),
        ErrorCode::ZapInvoiceExpired
    );
    let long_lived = check(&at(NOW - 86_400, Some(7 * 86_400)), 21_000, zap_binding()).unwrap();
    assert_eq!(long_lived.expires_at(), NOW + 6 * 86_400);
    // A timestamp at most two hours ahead of now.
    assert!(check(&at(NOW + 7200, None), 21_000, zap_binding()).is_ok());
    assert_eq!(
        code(check(&at(NOW + 7201, None), 21_000, zap_binding())),
        ErrorCode::ZapInvoiceExpired
    );
    // The same rule for a private tip.
    assert_eq!(
        code(check(
            &at(NOW - 3541, None),
            21_000,
            InvoiceBinding::PrivateTip
        )),
        ErrorCode::ZapInvoiceExpired
    );
    // `now` is a parameter: the same invoice later is expired.
    let pr = at(NOW, None);
    assert!(check_invoice(&pr, 21_000, zap_binding(), NOW + 3540, ZapNetwork::Mainnet).is_ok());
    assert_eq!(
        code(check_invoice(
            &pr,
            21_000,
            zap_binding(),
            NOW + 3541,
            ZapNetwork::Mainnet
        )),
        ErrorCode::ZapInvoiceExpired
    );
    assert_eq!(
        code(check_invoice(
            &pr,
            21_000,
            zap_binding(),
            u64::MAX,
            ZapNetwork::Mainnet
        )),
        ErrorCode::ZapInvoiceExpired
    );
}

#[test]
fn za5_wrong_network() {
    for (currency, prefix, network) in [
        (Currency::Regtest, "lnbcrt", ZapNetwork::Regtest),
        (Currency::BitcoinTestnet, "lntb", ZapNetwork::Testnet),
        (Currency::Signet, "lntbs", ZapNetwork::Signet),
    ] {
        let pr = build_invoice(&InvoiceSpec {
            currency,
            ..InvoiceSpec::zap(21_000, REQUEST_HASH)
        });
        assert!(pr.starts_with(&format!("{prefix}210n1")), "{pr}");
        // `lnbcrt` starts with `lnbc`: a string-prefix test would accept it.
        assert_eq!(
            code(check(&pr, 21_000, zap_binding())),
            ErrorCode::ZapInvoiceInvalid,
            "{prefix}"
        );
        // Control: the same invoice passes when that network is the one asked for.
        assert!(check_invoice(&pr, 21_000, zap_binding(), NOW, network).is_ok());
    }
    // And a mainnet invoice is refused by every test network.
    let mainnet = build_invoice(&InvoiceSpec::zap(21_000, REQUEST_HASH));
    for network in [ZapNetwork::Regtest, ZapNetwork::Testnet, ZapNetwork::Signet] {
        assert_eq!(
            code(check_invoice(&mainnet, 21_000, zap_binding(), NOW, network)),
            ErrorCode::ZapInvoiceInvalid
        );
    }
}

#[test]
fn za5_bad_signature_and_bad_checksum() {
    // An `n` field naming a key that did not sign.
    let wrong_payee = build_invoice(&InvoiceSpec {
        wrong_payee: true,
        ..InvoiceSpec::zap(21_000, REQUEST_HASH)
    });
    assert_eq!(
        code(check(&wrong_payee, 21_000, zap_binding())),
        ErrorCode::ZapInvoiceInvalid
    );
    // Control: the same builder without the wrong `n` field passes.
    let good = build_invoice(&InvoiceSpec::zap(21_000, REQUEST_HASH));
    assert!(check(&good, 21_000, zap_binding()).is_ok());

    // One changed character: the checksum fails.
    let mut flipped = good.clone().into_bytes();
    let index = flipped.len() - 10;
    flipped[index] = if flipped[index] == b'q' { b'p' } else { b'q' };
    let flipped = String::from_utf8(flipped).unwrap();
    assert_eq!(
        code(check(&flipped, 21_000, zap_binding())),
        ErrorCode::ZapInvoiceInvalid
    );
    // The same data under a Bech32m checksum is refused.
    let checked = CheckedHrpstring::new::<Bech32>(&good).unwrap();
    let hrp = checked.hrp();
    let bech32m: String = checked
        .fe32_iter()
        .with_checksum::<Bech32m>(&hrp)
        .chars()
        .collect();
    assert_ne!(bech32m, good);
    assert_eq!(bech32m.len(), good.len());
    assert_eq!(
        code(check(&bech32m, 21_000, zap_binding())),
        ErrorCode::ZapInvoiceInvalid
    );
    // Control: re-encoding with Bech32 gives the accepted string back.
    let bech32: String = checked
        .fe32_iter()
        .with_checksum::<Bech32>(&hrp)
        .chars()
        .collect();
    assert_eq!(bech32, good);

    for garbage in [
        "",
        "lnbc",
        "lnbc1",
        "lnbc210n1",
        "lightning:lnbc210n1qqqq",
        "not an invoice",
        "lnbc210n1\u{e9}",
        "{\"pr\":\"lnbc\"}",
    ] {
        assert_eq!(
            code(check(garbage, 21_000, zap_binding())),
            ErrorCode::ZapInvoiceInvalid,
            "{garbage:?}"
        );
    }
}

#[test]
fn za5_case_rule() {
    let lower = build_invoice(&InvoiceSpec::zap(21_000, REQUEST_HASH));
    let upper = lower.to_ascii_uppercase();
    // All upper case is lower-cased once; only that form is kept.
    let invoice = check(&upper, 21_000, zap_binding()).unwrap();
    assert_eq!(invoice.as_str(), lower);
    // Mixed case is refused.
    let mut mixed = lower.clone().into_bytes();
    let index = mixed
        .iter()
        .rposition(|byte| byte.is_ascii_lowercase())
        .unwrap();
    mixed[index] = mixed[index].to_ascii_uppercase();
    let mixed = String::from_utf8(mixed).unwrap();
    assert_eq!(
        code(check(&mixed, 21_000, zap_binding())),
        ErrorCode::ZapInvoiceInvalid
    );
    let half = format!("LNBC{}", &lower[4..]);
    assert_eq!(
        code(check(&half, 21_000, zap_binding())),
        ErrorCode::ZapInvoiceInvalid
    );
}

#[test]
fn za5_length_limit() {
    // A valid signed invoice longer than the 1,023 characters plain Bech32
    // allows, and within the 4,096-character limit, passes.
    let long = build_invoice(&InvoiceSpec {
        hints: 20,
        ..InvoiceSpec::zap(21_000, REQUEST_HASH)
    });
    assert!(
        long.len() > 1023 && long.len() <= MAX_INVOICE_CHARS,
        "{}",
        long.len()
    );
    assert!(check(&long, 21_000, zap_binding()).is_ok());
    let longer = build_invoice(&InvoiceSpec {
        hints: 44,
        ..InvoiceSpec::zap(21_000, REQUEST_HASH)
    });
    assert!(
        longer.len() > 3000 && longer.len() <= MAX_INVOICE_CHARS,
        "{}",
        longer.len()
    );
    assert!(check(&longer, 21_000, zap_binding()).is_ok());
    // One that is otherwise valid but over the limit is refused.
    let oversize = build_invoice(&InvoiceSpec {
        hints: 50,
        ..InvoiceSpec::zap(21_000, REQUEST_HASH)
    });
    assert!(oversize.len() > MAX_INVOICE_CHARS, "{}", oversize.len());
    // Control: the parser itself accepts it, so the refusal is the limit.
    assert!(oversize.parse::<lightning_invoice::Bolt11Invoice>().is_ok());
    assert_eq!(
        code(check(&oversize, 21_000, zap_binding())),
        ErrorCode::ZapInvoiceInvalid
    );
    assert_eq!(
        code(check(&"q".repeat(1_000_000), 21_000, zap_binding())),
        ErrorCode::ZapInvoiceInvalid
    );
}

#[test]
fn za5_qr_matrix() {
    let pr = build_invoice(&InvoiceSpec::zap(21_000, REQUEST_HASH));
    let invoice = check(&pr, 21_000, zap_binding()).unwrap();
    let qr = invoice.qr().unwrap();
    assert_eq!(qr.rows.len(), qr.size);
    assert!(
        qr.size >= 21 && (qr.size - 21).is_multiple_of(4),
        "{}",
        qr.size
    );
    for row in &qr.rows {
        assert_eq!(row.len(), qr.size);
        assert!(row.bytes().all(|b| b == b'0' || b == b'1'));
    }
    // The finder pattern in the top-left corner.
    let finder = [
        "1111111", "1000001", "1011101", "1011101", "1011101", "1000001", "1111111",
    ];
    for (row, expected) in qr.rows.iter().zip(finder) {
        assert_eq!(&row[..7], expected);
        assert_eq!(&row[7..8], "0");
    }
    // The backend encodes the upper-cased invoice (the compact QR mode).
    assert_eq!(Some(qr.clone()), qr_matrix(&pr.to_ascii_uppercase()));
    let lower_case = qr_matrix(&pr).unwrap();
    assert!(lower_case.size > qr.size, "{} {}", lower_case.size, qr.size);
    // Deterministic, and serialised as the window expects.
    assert_eq!(invoice.qr(), Some(qr.clone()));
    let value = serde_json::to_value(&qr).unwrap();
    assert_eq!(value["size"], json!(qr.size));
    assert_eq!(value["rows"].as_array().unwrap().len(), qr.size);
    // The longest accepted invoice still fits; text that cannot fit gives none.
    let longest = build_invoice(&InvoiceSpec {
        hints: 44,
        ..InvoiceSpec::zap(21_000, REQUEST_HASH)
    });
    assert!(
        check(&longest, 21_000, zap_binding())
            .unwrap()
            .qr()
            .is_some()
    );
    assert!(qr_matrix(&"A".repeat(4_296)).is_some());
    assert_eq!(qr_matrix(&"A".repeat(4_297)), None);
    assert_eq!(qr_matrix(&"a".repeat(3_000)), None);
}

// ---- ZA10(c): only a client built with test parts accepts a test network ------

struct NoDial;

impl ZapDialer for NoDial {
    fn dial<'a>(
        &'a self,
        _address: SocketAddr,
        _host: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<ZapStream, DialError>> + Send + 'a>> {
        Box::pin(async { Err(DialError::ServerName) })
    }
}

struct NoResolve(AtomicUsize);

impl ZapResolver for NoResolve {
    fn resolve<'a>(
        &'a self,
        _host: &'a str,
    ) -> Pin<Box<dyn Future<Output = std::io::Result<Vec<IpAddr>>> + Send + 'a>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(Vec::new()) })
    }
}

struct FixedClock(u64);

impl ZapClock for FixedClock {
    fn now(&self) -> u64 {
        self.0
    }
}

fn test_client(network: ZapNetwork) -> ZapClient {
    ZapClient::with_test_parts(
        Arc::new(NoDial),
        Arc::new(NoResolve(AtomicUsize::new(0))),
        Arc::new(FixedClock(NOW)),
        network,
    )
}

#[test]
fn za10c_production_client_accepts_mainnet_only() {
    let production = ZapClient::production();
    assert_eq!(production.network(), ZapNetwork::Mainnet);
    let system_now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert!(production.now().abs_diff(system_now) <= 5);
    for (currency, network) in [
        (Currency::Regtest, ZapNetwork::Regtest),
        (Currency::BitcoinTestnet, ZapNetwork::Testnet),
        (Currency::Signet, ZapNetwork::Signet),
    ] {
        let pr = build_invoice(&InvoiceSpec {
            currency: currency.clone(),
            timestamp: system_now,
            ..InvoiceSpec::zap(21_000, REQUEST_HASH)
        });
        assert_eq!(
            code(production.check_invoice(&pr, 21_000, zap_binding())),
            ErrorCode::ZapInvoiceInvalid,
            "{pr}"
        );
        // The client built with test parts for that network accepts the
        // same kind of invoice (its fixed clock is NOW).
        let fixture = build_invoice(&InvoiceSpec {
            currency,
            ..InvoiceSpec::zap(21_000, REQUEST_HASH)
        });
        let client = test_client(network);
        assert_eq!(client.now(), NOW);
        assert!(
            client
                .check_invoice(&fixture, 21_000, zap_binding())
                .is_ok()
        );
        // ... and no other test network does.
        for other in [ZapNetwork::Regtest, ZapNetwork::Testnet, ZapNetwork::Signet] {
            if other != network {
                assert_eq!(
                    code(test_client(other).check_invoice(&fixture, 21_000, zap_binding())),
                    ErrorCode::ZapInvoiceInvalid
                );
            }
        }
    }
    // Control: the production client accepts a mainnet invoice stamped now.
    let mainnet = build_invoice(&InvoiceSpec {
        timestamp: system_now,
        ..InvoiceSpec::zap(21_000, REQUEST_HASH)
    });
    assert!(
        production
            .check_invoice(&mainnet, 21_000, zap_binding())
            .is_ok()
    );
}

/// ZL1: a normal build's client is the production one. The lab client does
/// not exist in it (the constructor is not compiled).
#[cfg(not(feature = "zap-lab"))]
#[test]
fn zl1_a_normal_build_uses_the_production_client() {
    assert_eq!(ZapClient::build_network(), ZapNetwork::Mainnet);
    let client = ZapClient::for_build();
    assert_eq!(client.network(), ZapNetwork::Mainnet);
    let system_now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let regtest = build_invoice(&InvoiceSpec {
        currency: Currency::Regtest,
        timestamp: system_now,
        ..InvoiceSpec::zap(21_000, REQUEST_HASH)
    });
    assert_eq!(
        code(client.check_invoice(&regtest, 21_000, zap_binding())),
        ErrorCode::ZapInvoiceInvalid
    );
}

/// ZL1: a lab build's client accepts regtest invoices and no other network,
/// mainnet included, whatever its roots are. `for_build` gives that client.
#[cfg(feature = "zap-lab")]
#[test]
fn zl1_a_lab_build_accepts_regtest_invoices_only() {
    assert_eq!(ZapClient::build_network(), ZapNetwork::Regtest);
    assert_eq!(ZapNetwork::Regtest.name(), "regtest");
    let system_now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    for client in [
        ZapClient::lab(rustls::RootCertStore::empty()),
        ZapClient::for_build(),
    ] {
        assert_eq!(client.network(), ZapNetwork::Regtest);
        for currency in [
            Currency::Bitcoin,
            Currency::BitcoinTestnet,
            Currency::Signet,
        ] {
            let pr = build_invoice(&InvoiceSpec {
                currency,
                timestamp: system_now,
                ..InvoiceSpec::zap(21_000, REQUEST_HASH)
            });
            assert_eq!(
                code(client.check_invoice(&pr, 21_000, zap_binding())),
                ErrorCode::ZapInvoiceInvalid,
                "{pr}"
            );
        }
        let regtest = build_invoice(&InvoiceSpec {
            currency: Currency::Regtest,
            timestamp: system_now,
            ..InvoiceSpec::zap(21_000, REQUEST_HASH)
        });
        assert!(regtest.starts_with("lnbcrt"));
        assert!(
            client
                .check_invoice(&regtest, 21_000, zap_binding())
                .is_ok()
        );
    }
}

// ---- ZA6: the receipt ---------------------------------------------------------

struct Tip {
    provider: Keys,
    pay_request: PayRequest,
    fixture: RequestFixture,
    request: SignedZapRequest,
    invoice: CheckedInvoice,
    expectation: ReceiptExpectation,
}

fn tip() -> Tip {
    let provider = provider_keys();
    let pay_request = parse_json(&pay_request_json(&provider)).unwrap();
    let fixture = RequestFixture::new();
    let request = anonymous_zap_request(&fixture.parts(21, "thanks")).unwrap();
    let pr = build_invoice(&InvoiceSpec::zap(21_000, *request.sha256()));
    let invoice = check(&pr, 21_000, InvoiceBinding::ZapRequest(request.sha256())).unwrap();
    let expectation =
        ReceiptExpectation::new(&pay_request, &fixture.address, &request, &invoice).unwrap();
    Tip {
        provider,
        pay_request,
        fixture,
        request,
        invoice,
        expectation,
    }
}

fn receipt_with(
    signer: &Keys,
    recipient: &PublicKey,
    bolt11: &[&str],
    description: &[&str],
    created_at: u64,
) -> Event {
    let mut tags = vec![Tag::parse(["p", recipient.to_hex().as_str()]).unwrap()];
    for value in bolt11 {
        tags.push(Tag::parse(["bolt11", value]).unwrap());
    }
    for value in description {
        tags.push(Tag::parse(["description", value]).unwrap());
    }
    EventBuilder::new(Kind::ZapReceipt, "")
        .tags(tags)
        .custom_created_at(Timestamp::from_secs(created_at))
        .finalize(signer)
        .unwrap()
}

fn valid_receipt(tip: &Tip) -> Event {
    receipt_with(
        &tip.provider,
        &tip.fixture.recipient.public_key(),
        &[tip.invoice.as_str()],
        &[tip.request.json()],
        NOW + 5,
    )
}

#[test]
fn za6_the_valid_receipt_is_accepted() {
    let tip = tip();
    let receipt = valid_receipt(&tip);
    assert_eq!(tip.expectation.check(&receipt), Ok(()));
    assert!(tip.expectation.matches_filter(&receipt));
    // The provider may write the invoice in upper case.
    let upper = receipt_with(
        &tip.provider,
        &tip.fixture.recipient.public_key(),
        &[&tip.invoice.as_str().to_ascii_uppercase()],
        &[tip.request.json()],
        NOW + 5,
    );
    assert_eq!(tip.expectation.check(&upper), Ok(()));
    // Byte equality of the description is not required: the provider may
    // serialise the same event again (other key order, other spacing).
    let value: Value = serde_json::from_str(tip.request.json()).unwrap();
    let reordered = serde_json::to_string_pretty(&json!({
        "sig": value["sig"],
        "content": value["content"],
        "tags": value["tags"],
        "kind": value["kind"],
        "created_at": value["created_at"],
        "pubkey": value["pubkey"],
        "id": value["id"],
    }))
    .unwrap();
    assert_ne!(reordered, tip.request.json());
    let reserialised = receipt_with(
        &tip.provider,
        &tip.fixture.recipient.public_key(),
        &[tip.invoice.as_str()],
        &[&reordered],
        NOW + 5,
    );
    assert_eq!(tip.expectation.check(&reserialised), Ok(()));
}

#[test]
fn za6_wrong_receipts_are_ignored_each_for_its_reason() {
    let tip = tip();
    let recipient = tip.fixture.recipient.public_key();
    let invoice = tip.invoice.as_str();
    let request = tip.request.json();

    // Wrong provider key: a valid receipt signed by anyone else.
    let stranger = Keys::generate();
    let forged = receipt_with(&stranger, &recipient, &[invoice], &[request], NOW + 5);
    assert_eq!(
        tip.expectation.check(&forged),
        Err(ReceiptRefusal::Provider)
    );
    // The recipient cannot issue their own receipt either.
    let own = receipt_with(
        &tip.fixture.recipient,
        &recipient,
        &[invoice],
        &[request],
        NOW + 5,
    );
    assert_eq!(tip.expectation.check(&own), Err(ReceiptRefusal::Provider));
    // The provider's key on another kind.
    let not_receipt = EventBuilder::new(Kind::TextNote, "")
        .tags([
            Tag::parse(["p", recipient.to_hex().as_str()]).unwrap(),
            Tag::parse(["bolt11", invoice]).unwrap(),
            Tag::parse(["description", request]).unwrap(),
        ])
        .finalize(&tip.provider)
        .unwrap();
    assert_eq!(
        tip.expectation.check(&not_receipt),
        Err(ReceiptRefusal::Provider)
    );

    // Wrong invoice: another amount, another invoice for the same request,
    // none, or two.
    let other_amount = build_invoice(&InvoiceSpec::zap(42_000, *tip.request.sha256()));
    let other_invoice = build_invoice(&InvoiceSpec {
        timestamp: NOW + 1,
        ..InvoiceSpec::zap(21_000, *tip.request.sha256())
    });
    assert_ne!(other_invoice, invoice);
    for bolt11 in [
        vec![other_amount.as_str()],
        vec![other_invoice.as_str()],
        vec![],
        vec![invoice, invoice],
        vec![invoice, other_amount.as_str()],
        vec![""],
    ] {
        let receipt = receipt_with(&tip.provider, &recipient, &bolt11, &[request], NOW + 5);
        assert_eq!(
            tip.expectation.check(&receipt),
            Err(ReceiptRefusal::Invoice),
            "{bolt11:?}"
        );
    }

    // Bad signature: the provider's key, another event's signature.
    let mut bad_signature = valid_receipt(&tip);
    bad_signature.sig =
        receipt_with(&tip.provider, &recipient, &[invoice], &[request], NOW + 6).sig;
    assert_eq!(
        tip.expectation.check(&bad_signature),
        Err(ReceiptRefusal::Signature)
    );
    // A receipt whose tags were changed after signing.
    let mut altered_event = valid_receipt(&tip);
    altered_event.tags.push(Tag::parse(["x", "y"]).unwrap());
    assert_eq!(
        tip.expectation.check(&altered_event),
        Err(ReceiptRefusal::Signature)
    );

    // Altered description: the `id` member is kept, the content or a tag is
    // changed, so the recomputed id no longer matches.
    let value: Value = serde_json::from_str(request).unwrap();
    let mut altered_content = value.clone();
    altered_content["content"] = json!("send it to someone else");
    let mut altered_amount = value.clone();
    altered_amount["tags"][1][1] = json!("2100000");
    let mut altered_recipient = value.clone();
    altered_recipient["tags"][3][1] = json!(Keys::generate().public_key().to_hex());
    // Another valid zap request (other id): a different tip to the same person.
    let other_request = anonymous_zap_request(&tip.fixture.parts(21, "thanks")).unwrap();
    let other_amount_request = anonymous_zap_request(&tip.fixture.parts(42, "thanks")).unwrap();
    for description in [
        vec![altered_content.to_string()],
        vec![altered_amount.to_string()],
        vec![altered_recipient.to_string()],
        vec![other_request.json().to_owned()],
        vec![other_amount_request.json().to_owned()],
        vec![],
        vec![request.to_owned(), request.to_owned()],
        vec!["not json".to_owned()],
        vec![String::new()],
        vec!["{}".to_owned()],
        vec![format!("{request}{}", " ".repeat(40_000))],
    ] {
        let description: Vec<&str> = description.iter().map(String::as_str).collect();
        let receipt = receipt_with(&tip.provider, &recipient, &[invoice], &description, NOW + 5);
        assert_eq!(
            tip.expectation.check(&receipt),
            Err(ReceiptRefusal::Description),
            "{:?}",
            description.first().map(|text| &text[..text.len().min(60)])
        );
    }
    // Control: with the exact description the same builder is accepted.
    assert_eq!(tip.expectation.check(&valid_receipt(&tip)), Ok(()));
}

#[test]
fn za6_expectation_needs_a_zap_provider_and_a_matching_invoice() {
    let tip = tip();
    let mut value = pay_request_json(&tip.provider);
    value["allowsNostr"] = json!(false);
    let no_zap = parse_json(&value).unwrap();
    assert_eq!(
        code(ReceiptExpectation::new(
            &no_zap,
            &tip.fixture.address,
            &tip.request,
            &tip.invoice
        )),
        ErrorCode::ZapModeUnavailable
    );
    // An invoice for another amount than the request's.
    let pr = build_invoice(&InvoiceSpec::zap(42_000, *tip.request.sha256()));
    let other = check(
        &pr,
        42_000,
        InvoiceBinding::ZapRequest(tip.request.sha256()),
    )
    .unwrap();
    assert_eq!(
        code(ReceiptExpectation::new(
            &tip.pay_request,
            &tip.fixture.address,
            &tip.request,
            &other
        )),
        ErrorCode::ZapInvoiceMismatch
    );
    // Another recipient's address than the one in the request.
    let other_address = parse_lud16("bob@pay.example.test").unwrap();
    assert_eq!(
        code(ReceiptExpectation::new(
            &tip.pay_request,
            &other_address,
            &tip.request,
            &tip.invoice
        )),
        ErrorCode::ZapInvoiceMismatch
    );
    assert_eq!(tip.expectation.provider(), tip.provider.public_key());
    assert_eq!(
        tip.expectation.recipient(),
        tip.fixture.recipient.public_key()
    );
}

#[test]
fn za6_filter_has_authors_p_and_since_and_no_limit() {
    let tip = tip();
    // The earlier of the request time and the invoice time, minus 600 s.
    assert_eq!(tip.expectation.since(), NOW - 600);
    let filter = serde_json::to_value(tip.expectation.filter()).unwrap();
    assert_eq!(
        filter,
        json!({
            "kinds": [9735],
            "authors": [tip.provider.public_key().to_hex()],
            "#p": [tip.fixture.recipient.public_key().to_hex()],
            "since": NOW - 600,
        })
    );
    // An invoice stamped earlier than the request moves `since` back.
    let fixture = RequestFixture::new();
    let request = anonymous_zap_request(&fixture.parts(21, "")).unwrap();
    let pr = build_invoice(&InvoiceSpec {
        timestamp: NOW - 1000,
        ..InvoiceSpec::zap(21_000, *request.sha256())
    });
    let invoice = check(&pr, 21_000, InvoiceBinding::ZapRequest(request.sha256())).unwrap();
    let expectation =
        ReceiptExpectation::new(&tip.pay_request, &fixture.address, &request, &invoice).unwrap();
    assert_eq!(expectation.since(), NOW - 1600);

    // The filter is applied again locally.
    let recipient = tip.fixture.recipient.public_key();
    let at = |created_at: u64| {
        receipt_with(
            &tip.provider,
            &recipient,
            &[tip.invoice.as_str()],
            &[tip.request.json()],
            created_at,
        )
    };
    // A PC clock that runs fast: the receipt is stamped before the request.
    assert!(tip.expectation.matches_filter(&at(NOW - 300)));
    assert!(tip.expectation.matches_filter(&at(NOW - 600)));
    assert!(!tip.expectation.matches_filter(&at(NOW - 601)));
    let other_recipient = receipt_with(
        &tip.provider,
        &Keys::generate().public_key(),
        &[tip.invoice.as_str()],
        &[tip.request.json()],
        NOW,
    );
    assert!(!tip.expectation.matches_filter(&other_recipient));
    let other_author = receipt_with(
        &Keys::generate(),
        &recipient,
        &[tip.invoice.as_str()],
        &[tip.request.json()],
        NOW,
    );
    assert!(!tip.expectation.matches_filter(&other_author));
}

fn watch(tip: &Tip, relays: &[&str]) -> ReceiptWatch {
    let relays: Vec<String> = relays.iter().map(|relay| (*relay).to_owned()).collect();
    ReceiptWatch::new(tip.expectation.clone(), &relays, NOW)
}

#[test]
fn za6_the_valid_receipt_is_accepted_once() {
    let tip = tip();
    let receipt = valid_receipt(&tip);
    let mut watch = watch(&tip, &["wss://one.relay.test", "wss://two.relay.test"]);
    assert_eq!(watch.state(NOW), ZapState::Waiting);
    assert!(watch.is_running(NOW));
    assert_eq!(
        watch.offer("wss://one.relay.test", &receipt),
        WatchStep::ReceiptSeen
    );
    assert_eq!(watch.state(NOW), ZapState::ReceiptSeen);
    assert!(!watch.is_running(NOW));
    // The same receipt again, from the same relay or another: not reported twice.
    assert_eq!(
        watch.offer("wss://one.relay.test", &receipt),
        WatchStep::Ignored
    );
    assert_eq!(
        watch.offer("wss://two.relay.test", &receipt),
        WatchStep::Ignored
    );
    // A seen receipt stays seen after the invoice expires or the dialog closes.
    watch.close();
    assert_eq!(watch.state(NOW + 100_000), ZapState::ReceiptSeen);

    // A relay that is not part of the watch delivers nothing.
    let mut other = self::watch(&tip, &["wss://one.relay.test"]);
    assert_eq!(
        other.offer("wss://stranger.relay.test", &receipt),
        WatchStep::Ignored
    );
    assert_eq!(other.state(NOW), ZapState::Waiting);
    // A receipt stamped before `since` fails the local filter.
    let stale = receipt_with(
        &tip.provider,
        &tip.fixture.recipient.public_key(),
        &[tip.invoice.as_str()],
        &[tip.request.json()],
        NOW - 601,
    );
    assert_eq!(tip.expectation.check(&stale), Ok(()));
    assert_eq!(
        other.offer("wss://one.relay.test", &stale),
        WatchStep::Ignored
    );
    assert_eq!(other.state(NOW), ZapState::Waiting);
    // Control: the watch that ignored those still accepts the valid one.
    assert_eq!(
        other.offer("wss://one.relay.test", &receipt),
        WatchStep::ReceiptSeen
    );
}

#[test]
fn za6_each_relay_has_its_own_cap() {
    let tip = tip();
    let recipient = tip.fixture.recipient.public_key();
    let receipt = valid_receipt(&tip);
    // Older receipts for the same recipient from the same provider key.
    let old_request = anonymous_zap_request(&tip.fixture.parts(5, "old")).unwrap();
    let old_invoice = build_invoice(&InvoiceSpec::zap(5_000, *old_request.sha256()));
    let junk = receipt_with(
        &tip.provider,
        &recipient,
        &[&old_invoice],
        &[old_request.json()],
        NOW,
    );
    assert!(tip.expectation.matches_filter(&junk));

    let mut watch = watch(&tip, &["wss://noisy.relay.test", "wss://quiet.relay.test"]);
    for delivered in 1..RECEIPT_RELAY_EVENT_CAP {
        assert_eq!(
            watch.offer("wss://noisy.relay.test", &junk),
            WatchStep::Ignored,
            "event {delivered}"
        );
    }
    assert_eq!(
        watch.relays(),
        ["wss://noisy.relay.test", "wss://quiet.relay.test"]
    );
    // The 50th event: the noisy relay leaves; duplicates counted.
    assert_eq!(
        watch.offer("wss://noisy.relay.test", &junk),
        WatchStep::RelayLeft
    );
    assert_eq!(watch.relays(), ["wss://quiet.relay.test"]);
    // Even the valid receipt is not taken from a relay that left ...
    assert_eq!(
        watch.offer("wss://noisy.relay.test", &receipt),
        WatchStep::Ignored
    );
    assert_eq!(watch.state(NOW), ZapState::Waiting);
    // ... but the other relay's budget is untouched.
    assert_eq!(
        watch.offer("wss://quiet.relay.test", &receipt),
        WatchStep::ReceiptSeen
    );

    // The valid receipt as the 50th event of a relay is still accepted.
    let mut watch = self::watch(&tip, &["wss://one.relay.test"]);
    for _ in 1..RECEIPT_RELAY_EVENT_CAP {
        watch.offer("wss://one.relay.test", &junk);
    }
    assert_eq!(
        watch.offer("wss://one.relay.test", &receipt),
        WatchStep::ReceiptSeen
    );

    // Events that fail the filter still count against their relay.
    let mut watch = self::watch(&tip, &["wss://one.relay.test"]);
    let unrelated = EventBuilder::new(Kind::TextNote, "spam")
        .finalize(&Keys::generate())
        .unwrap();
    for _ in 1..RECEIPT_RELAY_EVENT_CAP {
        assert_eq!(
            watch.offer("wss://one.relay.test", &unrelated),
            WatchStep::Ignored
        );
    }
    assert_eq!(
        watch.offer("wss://one.relay.test", &unrelated),
        WatchStep::RelayLeft
    );
    // No relay is left: the watch ended without a receipt.
    assert!(watch.relays().is_empty());
    assert_eq!(watch.state(NOW), ZapState::WatchEnded);
}

#[test]
fn za6_watch_end_states() {
    let tip = tip();
    assert_eq!(tip.invoice.expires_at(), NOW + 3600);
    let mut watch = watch(&tip, &["wss://one.relay.test", "wss://one.relay.test"]);
    assert_eq!(watch.relays(), ["wss://one.relay.test"]);
    // Ten minutes, then the watch has ended; the invoice has not expired.
    assert_eq!(watch.deadline(), NOW + 600);
    assert_eq!(watch.state(NOW + 599), ZapState::Waiting);
    assert_eq!(watch.state(NOW + 600), ZapState::WatchEnded);
    assert_eq!(watch.state(NOW + 3599), ZapState::WatchEnded);
    assert_eq!(watch.state(NOW + 3600), ZapState::InvoiceExpired);
    // The dialog closes.
    assert_eq!(watch.state(NOW + 10), ZapState::Waiting);
    watch.close();
    assert_eq!(watch.state(NOW + 10), ZapState::WatchEnded);
    assert_eq!(
        watch.offer("wss://one.relay.test", &valid_receipt(&tip)),
        WatchStep::Ignored
    );
    assert_eq!(watch.state(NOW + 10), ZapState::WatchEnded);

    // A relay that closes or fails leaves; with none left the watch ends.
    let mut watch = self::watch(&tip, &["wss://one.relay.test", "wss://two.relay.test"]);
    watch.relay_left("wss://one.relay.test");
    assert_eq!(watch.state(NOW), ZapState::Waiting);
    watch.relay_left("wss://two.relay.test");
    assert_eq!(watch.state(NOW), ZapState::WatchEnded);
    // No relay subscribed at all.
    assert_eq!(self::watch(&tip, &[]).state(NOW), ZapState::WatchEnded);

    // An invoice that expires before the ten minutes are over ends the watch.
    let fixture = RequestFixture::new();
    let request = anonymous_zap_request(&fixture.parts(21, "")).unwrap();
    let pr = build_invoice(&InvoiceSpec {
        expiry: Some(120),
        ..InvoiceSpec::zap(21_000, *request.sha256())
    });
    let invoice = check(&pr, 21_000, InvoiceBinding::ZapRequest(request.sha256())).unwrap();
    let expectation =
        ReceiptExpectation::new(&tip.pay_request, &fixture.address, &request, &invoice).unwrap();
    let short = ReceiptWatch::new(expectation, &["wss://one.relay.test".to_owned()], NOW);
    assert_eq!(short.deadline(), NOW + 120);
    assert_eq!(short.state(NOW + 119), ZapState::Waiting);
    assert_eq!(short.state(NOW + 120), ZapState::InvoiceExpired);

    // The closed set, as the window and the history file see it.
    for (state, text) in [
        (ZapState::Waiting, "waiting"),
        (ZapState::ReceiptSeen, "receipt-seen"),
        (ZapState::WatchEnded, "watch-ended"),
        (ZapState::InvoiceExpired, "invoice-expired"),
        (ZapState::NoReceiptExpected, "no-receipt-expected"),
    ] {
        assert_eq!(serde_json::to_value(state).unwrap(), json!(text));
    }
    for (mode, text) in [
        (ZapMode::Public, "public"),
        (ZapMode::Anonymous, "anonymous"),
        (ZapMode::Private, "private"),
    ] {
        assert_eq!(serde_json::to_value(mode).unwrap(), json!(text));
    }
}

// ---- ZT6: the history store -----------------------------------------------------

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-zap-proto-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn entry(recipient: &Keys, number: u64, mode: ZapMode, state: ZapState) -> ZapHistoryEntry {
    ZapHistoryEntry {
        time: NOW + number,
        target_kind: ZapTargetKind::Contact,
        recipient: recipient.public_key().to_hex(),
        amount_sat: 21,
        mode,
        provider_domain: "pay.example.test".to_owned(),
        payment_hash: hex(&sha256(&number.to_be_bytes())),
        state,
    }
}

#[test]
fn zt6_history_round_trip_and_closed_schema() {
    let dir = TempDir::new("history");
    let owner = Keys::generate();
    let recipient = Keys::generate();
    let store = ZapHistoryStore::new(&dir.0);
    // Reading creates nothing.
    assert_eq!(store.load(&owner.public_key()).unwrap(), []);
    assert!(std::fs::read_dir(&dir.0).unwrap().next().is_none());

    let public = entry(&recipient, 1, ZapMode::Public, ZapState::ReceiptSeen);
    let anonymous = ZapHistoryEntry {
        target_kind: ZapTargetKind::Package,
        ..entry(&recipient, 2, ZapMode::Anonymous, ZapState::WatchEnded)
    };
    let private = entry(&recipient, 3, ZapMode::Private, ZapState::NoReceiptExpected);
    for entry in [&public, &anonymous, &private] {
        store.record(&owner.public_key(), entry.clone()).unwrap();
    }
    // One entry per invoice shown, oldest first; every mode keeps the
    // recipient, the provider domain and the payment hash.
    let loaded = store.load(&owner.public_key()).unwrap();
    assert_eq!(loaded, [public.clone(), anonymous.clone(), private.clone()]);
    for entry in &loaded {
        assert_eq!(entry.recipient, recipient.public_key().to_hex());
        assert_eq!(entry.provider_domain, "pay.example.test");
        assert_eq!(entry.payment_hash.len(), 64);
    }

    // The file: exactly the closed schema, no invoice string and no secret.
    let path = dir.0.join(ZAP_HISTORY_FILE);
    let text = std::fs::read_to_string(&path).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["entries", "owner", "version"]);
    assert_eq!(value["version"], json!(1));
    assert_eq!(value["owner"], json!(owner.public_key().to_hex()));
    let first = value["entries"][0].as_object().unwrap();
    let mut keys: Vec<&str> = first.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "amountSat",
            "mode",
            "paymentHash",
            "providerDomain",
            "recipient",
            "state",
            "targetKind",
            "time"
        ]
    );
    assert_eq!(value["entries"][1]["targetKind"], json!("package"));
    assert_eq!(value["entries"][1]["mode"], json!("anonymous"));
    assert_eq!(value["entries"][2]["state"], json!("no-receipt-expected"));
    assert!(!text.contains("lnbc"));
    assert!(!text.contains(&owner.secret_key().to_secret_hex()));
    // Only the history file is in the folder (no temp file left behind).
    let names: Vec<_> = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [std::ffi::OsString::from(ZAP_HISTORY_FILE)]);

    // Removed with the identity; absent is fine.
    store.remove().unwrap();
    store.remove().unwrap();
    assert!(!path.exists());
    assert_eq!(store.load(&owner.public_key()).unwrap(), []);
}

#[test]
fn zt6_history_keeps_500_entries_and_drops_the_oldest() {
    let dir = TempDir::new("cap");
    let owner = Keys::generate();
    let recipient = Keys::generate();
    let store = ZapHistoryStore::new(&dir.0);
    // Seed 500 entries in one write, then add the 501st through the store.
    let entries: Vec<ZapHistoryEntry> = (0..MAX_ZAP_HISTORY_ENTRIES as u64)
        .map(|number| entry(&recipient, number, ZapMode::Public, ZapState::WatchEnded))
        .collect();
    let seeded = json!({
        "version": 1,
        "owner": owner.public_key().to_hex(),
        "entries": entries,
    });
    let path = dir.0.join(ZAP_HISTORY_FILE);
    std::fs::write(&path, serde_json::to_vec(&seeded).unwrap()).unwrap();
    assert_eq!(store.load(&owner.public_key()).unwrap().len(), 500);

    let newest = entry(&recipient, 9_000, ZapMode::Public, ZapState::Waiting);
    store.record(&owner.public_key(), newest.clone()).unwrap();
    let loaded = store.load(&owner.public_key()).unwrap();
    assert_eq!(loaded.len(), 500);
    assert_eq!(loaded[0], entries[1], "the oldest entry was dropped");
    assert_eq!(loaded[499].payment_hash, newest.payment_hash);
    assert!(std::fs::metadata(&path).unwrap().len() <= 1024 * 1024);

    // A file with more than 500 entries is not this store's file.
    let mut too_many = entries.clone();
    too_many.push(newest.clone());
    let seeded = json!({
        "version": 1,
        "owner": owner.public_key().to_hex(),
        "entries": too_many,
    });
    std::fs::write(&path, serde_json::to_vec(&seeded).unwrap()).unwrap();
    assert_eq!(code(store.load(&owner.public_key())), ErrorCode::Io);
}

#[test]
fn zt6_history_never_shows_waiting() {
    let dir = TempDir::new("waiting");
    let owner = Keys::generate().public_key();
    let recipient = Keys::generate();
    let store = ZapHistoryStore::new(&dir.0);
    let waiting = entry(&recipient, 1, ZapMode::Public, ZapState::Waiting);
    store.record(&owner, waiting.clone()).unwrap();
    // On disk the entry is still `waiting` (the session may crash) ...
    let text = std::fs::read_to_string(dir.0.join(ZAP_HISTORY_FILE)).unwrap();
    assert!(text.contains("\"waiting\""));
    // ... and it is read as `watch-ended`.
    let loaded = store.load(&owner).unwrap();
    assert_eq!(loaded[0].state, ZapState::WatchEnded);

    // The watch reports its end.
    assert!(
        store
            .set_state(&owner, &waiting.payment_hash, ZapState::ReceiptSeen)
            .unwrap()
    );
    assert_eq!(store.load(&owner).unwrap()[0].state, ZapState::ReceiptSeen);
    // `receipt-seen` is final: closing the dialog later does not undo it.
    for later in [
        ZapState::WatchEnded,
        ZapState::InvoiceExpired,
        ZapState::Waiting,
    ] {
        assert!(
            !store
                .set_state(&owner, &waiting.payment_hash, later)
                .unwrap()
        );
    }
    assert_eq!(store.load(&owner).unwrap()[0].state, ZapState::ReceiptSeen);

    let second = entry(&recipient, 2, ZapMode::Anonymous, ZapState::Waiting);
    store.record(&owner, second.clone()).unwrap();
    assert!(
        store
            .set_state(&owner, &second.payment_hash, ZapState::WatchEnded)
            .unwrap()
    );
    assert!(
        store
            .set_state(&owner, &second.payment_hash, ZapState::InvoiceExpired)
            .unwrap()
    );
    assert!(
        !store
            .set_state(&owner, &second.payment_hash, ZapState::InvoiceExpired)
            .unwrap()
    );
    assert_eq!(
        store.load(&owner).unwrap()[1].state,
        ZapState::InvoiceExpired
    );
    // A private tip's entry never changes, and nothing becomes one later.
    let private = entry(&recipient, 3, ZapMode::Private, ZapState::NoReceiptExpected);
    store.record(&owner, private.clone()).unwrap();
    assert!(
        !store
            .set_state(&owner, &private.payment_hash, ZapState::ReceiptSeen)
            .unwrap()
    );
    assert!(
        !store
            .set_state(&owner, &second.payment_hash, ZapState::NoReceiptExpected)
            .unwrap()
    );
    // An unknown payment hash changes nothing.
    assert!(
        !store
            .set_state(&owner, &"ab".repeat(32), ZapState::ReceiptSeen)
            .unwrap()
    );
    assert_eq!(store.load(&owner).unwrap().len(), 3);
}

#[test]
fn zt6_history_refuses_invalid_entries() {
    let dir = TempDir::new("invalid");
    let owner = Keys::generate().public_key();
    let recipient = Keys::generate();
    let store = ZapHistoryStore::new(&dir.0);
    let good = entry(&recipient, 1, ZapMode::Public, ZapState::Waiting);
    let bad = [
        ZapHistoryEntry {
            recipient: "npub1example".to_owned(),
            ..good.clone()
        },
        ZapHistoryEntry {
            recipient: good.recipient.to_ascii_uppercase(),
            ..good.clone()
        },
        ZapHistoryEntry {
            recipient: "ff".repeat(32),
            ..good.clone()
        },
        ZapHistoryEntry {
            payment_hash: "11".repeat(31),
            ..good.clone()
        },
        ZapHistoryEntry {
            payment_hash: "GG".repeat(32),
            ..good.clone()
        },
        // Never an invoice in place of the hash.
        ZapHistoryEntry {
            payment_hash: build_invoice(&InvoiceSpec::zap(21_000, REQUEST_HASH)),
            ..good.clone()
        },
        ZapHistoryEntry {
            amount_sat: 0,
            ..good.clone()
        },
        ZapHistoryEntry {
            amount_sat: 1_000_001,
            ..good.clone()
        },
        ZapHistoryEntry {
            provider_domain: "localhost".to_owned(),
            ..good.clone()
        },
        ZapHistoryEntry {
            provider_domain: "Pay.Example.Test".to_owned(),
            ..good.clone()
        },
        ZapHistoryEntry {
            provider_domain: "pay.example.test/<script>".to_owned(),
            ..good.clone()
        },
        // A zap is never `no-receipt-expected`; a private tip is nothing else.
        ZapHistoryEntry {
            state: ZapState::NoReceiptExpected,
            ..good.clone()
        },
        ZapHistoryEntry {
            mode: ZapMode::Private,
            ..good.clone()
        },
    ];
    for entry in bad {
        assert_eq!(
            code(store.record(&owner, entry.clone())),
            ErrorCode::Internal,
            "{entry:?}"
        );
    }
    // Nothing was written.
    assert!(!dir.0.join(ZAP_HISTORY_FILE).exists());
    // Control.
    store.record(&owner, good).unwrap();
    assert_eq!(store.load(&owner).unwrap().len(), 1);
}

#[test]
fn zt6_a_damaged_history_file_never_blocks_a_new_entry() {
    let owner = Keys::generate().public_key();
    let other_owner = Keys::generate().public_key();
    let recipient = Keys::generate();
    let good = entry(&recipient, 1, ZapMode::Public, ZapState::Waiting);
    let valid_for = |owner: &PublicKey| json!({ "version": 1, "owner": owner.to_hex(), "entries": [good.clone()] });
    let mut unknown_field = valid_for(&owner);
    unknown_field["entries"][0]["invoice"] = json!("lnbc1example");
    let mut unknown_top = valid_for(&owner);
    unknown_top["secret"] = json!("x");
    let mut wrong_version = valid_for(&owner);
    wrong_version["version"] = json!(2);
    let mut bad_entry = valid_for(&owner);
    bad_entry["entries"][0]["paymentHash"] = json!("zz");
    let mut bad_state = valid_for(&owner);
    bad_state["entries"][0]["state"] = json!("paid");
    let damaged: Vec<(&str, Vec<u8>)> = vec![
        ("not json", b"{ not json".to_vec()),
        ("empty", Vec::new()),
        ("array", b"[]".to_vec()),
        (
            "another identity",
            valid_for(&other_owner).to_string().into_bytes(),
        ),
        (
            "unknown entry field",
            unknown_field.to_string().into_bytes(),
        ),
        ("unknown top field", unknown_top.to_string().into_bytes()),
        ("version", wrong_version.to_string().into_bytes()),
        ("bad entry", bad_entry.to_string().into_bytes()),
        ("unknown state", bad_state.to_string().into_bytes()),
        ("oversize", vec![b' '; 1024 * 1024 + 1]),
    ];
    for (name, bytes) in damaged {
        let dir = TempDir::new("damaged");
        let path = dir.0.join(ZAP_HISTORY_FILE);
        let store = ZapHistoryStore::new(&dir.0);
        std::fs::write(&path, &bytes).unwrap();
        // Reading reports it and leaves the file as it is.
        assert_eq!(code(store.load(&owner)), ErrorCode::Io, "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name}");
        // A state change finds nothing and writes nothing.
        assert!(
            !store
                .set_state(&owner, &good.payment_hash, ZapState::ReceiptSeen)
                .unwrap()
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name}");
        // A new entry replaces the file; the tip is not held up.
        let new = entry(&recipient, 2, ZapMode::Public, ZapState::Waiting);
        store.record(&owner, new.clone()).unwrap();
        let loaded = store.load(&owner).unwrap();
        assert_eq!(loaded.len(), 1, "{name}");
        assert_eq!(loaded[0].payment_hash, new.payment_hash);
    }
    // Control: the undamaged file loads, and another identity cannot read it.
    let dir = TempDir::new("control");
    let store = ZapHistoryStore::new(&dir.0);
    std::fs::write(dir.0.join(ZAP_HISTORY_FILE), valid_for(&owner).to_string()).unwrap();
    assert_eq!(store.load(&owner).unwrap().len(), 1);
    assert_eq!(code(store.load(&other_owner)), ErrorCode::Io);
}

/// What `record` and `set_state` answer when the history file cannot be read
/// or saved: fixed sentences with their own code, never the operating
/// system's words.
const HISTORY_NOT_SAVED: &str =
    "ZAP_HISTORY_FAILED: Your tip history could not be saved, so no invoice is shown. Try again.";
const HISTORY_NOT_UPDATED: &str = "ZAP_HISTORY_FAILED: Your tip history could not be updated.";

fn folder_names(dir: &TempDir) -> Vec<std::ffi::OsString> {
    let mut names: Vec<_> = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    names
}

#[test]
fn zt6_a_history_file_that_cannot_be_read_is_not_an_empty_history() {
    let dir = TempDir::new("unreadable");
    let owner = Keys::generate().public_key();
    let recipient = Keys::generate();
    let store = ZapHistoryStore::new(&dir.0);
    let path = dir.0.join(ZAP_HISTORY_FILE);
    // A folder where the file belongs: it exists, and reading it fails (at
    // open on Windows, at the first read elsewhere). That is neither "no such
    // file" nor a file with bad content.
    std::fs::create_dir(&path).unwrap();
    let new = entry(&recipient, 1, ZapMode::Public, ZapState::Waiting);

    // Nothing is recorded, so the caller shows no invoice; the text is fixed.
    let refused = store.record(&owner, new.clone()).unwrap_err();
    assert_eq!(refused.code, ErrorCode::ZapHistoryFailed);
    assert_eq!(refused.to_string(), HISTORY_NOT_SAVED);
    // A state change reports the failure instead of "nothing to change".
    let refused = store
        .set_state(&owner, &new.payment_hash, ZapState::ReceiptSeen)
        .unwrap_err();
    assert_eq!(refused.to_string(), HISTORY_NOT_UPDATED);
    assert_eq!(code(store.load(&owner)), ErrorCode::Io);
    // What is at the path was left alone, and no temporary file stays.
    assert!(path.is_dir());
    assert_eq!(
        folder_names(&dir),
        [std::ffi::OsString::from(ZAP_HISTORY_FILE)]
    );

    // Control: with nothing at the path the same entry is recorded.
    std::fs::remove_dir(&path).unwrap();
    store.record(&owner, new.clone()).unwrap();
    assert_eq!(store.load(&owner).unwrap().len(), 1);
    assert!(
        store
            .set_state(&owner, &new.payment_hash, ZapState::ReceiptSeen)
            .unwrap()
    );
}

/// Another program holds the history file for a moment (an indexer, a backup
/// tool, an antivirus scan). The entries already saved must survive it.
#[cfg(windows)]
#[test]
fn zt6_a_locked_history_file_keeps_its_entries() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TempDir::new("locked");
    let owner = Keys::generate().public_key();
    let recipient = Keys::generate();
    let store = ZapHistoryStore::new(&dir.0);
    let path = dir.0.join(ZAP_HISTORY_FILE);
    for number in 1..=3 {
        let old = entry(&recipient, number, ZapMode::Public, ZapState::WatchEnded);
        store.record(&owner, old).unwrap();
    }
    let saved = std::fs::read(&path).unwrap();
    let new = entry(&recipient, 9, ZapMode::Public, ZapState::Waiting);

    // Share mode 0: every other open of the file fails while this handle
    // lives. It is released after 400 ms, which is inside the time the store
    // keeps retrying a blocked rename: a store that took the failed read for
    // an empty history would then replace the three entries with one.
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let result = std::thread::scope(|scope| {
        let attempt = scope.spawn(|| store.record(&owner, new.clone()));
        std::thread::sleep(Duration::from_millis(400));
        drop(lock);
        attempt.join().unwrap()
    });
    assert_eq!(result.unwrap_err().to_string(), HISTORY_NOT_SAVED);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        saved,
        "the saved entries were replaced"
    );

    // The same for a state change while the file is held.
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let old_hash = entry(&recipient, 1, ZapMode::Public, ZapState::WatchEnded).payment_hash;
    assert_eq!(
        store
            .set_state(&owner, &old_hash, ZapState::ReceiptSeen)
            .unwrap_err()
            .to_string(),
        HISTORY_NOT_UPDATED
    );
    drop(lock);
    assert_eq!(std::fs::read(&path).unwrap(), saved);

    // Control: once the file is free the entry is added to the other three.
    store.record(&owner, new.clone()).unwrap();
    let loaded = store.load(&owner).unwrap();
    assert_eq!(loaded.len(), 4);
    assert_eq!(loaded[3].payment_hash, new.payment_hash);
}

#[test]
fn zt6_a_failed_history_write_is_a_fixed_sentence_with_a_zap_code() {
    let dir = TempDir::new("unwritable");
    let owner = Keys::generate().public_key();
    let recipient = Keys::generate();
    let store = ZapHistoryStore::new(&dir.0);
    let path = dir.0.join(ZAP_HISTORY_FILE);
    // The store writes a sibling temporary file first (`write_atomic`). A
    // folder with that name makes every write fail before the history file
    // is touched, on every platform.
    let blocker = dir
        .0
        .join(format!(".{ZAP_HISTORY_FILE}.{}.tmp", std::process::id()));
    std::fs::create_dir(&blocker).unwrap();
    let new = entry(&recipient, 1, ZapMode::Public, ZapState::Waiting);

    let refused = store.record(&owner, new.clone()).unwrap_err();
    assert_eq!(refused.code, ErrorCode::ZapHistoryFailed);
    // The whole text is the fixed sentence: no path, no operating system
    // error text, nothing in the PC's own language.
    assert_eq!(refused.to_string(), HISTORY_NOT_SAVED);
    assert!(!path.exists());

    // The same for a state change of an entry that is on disk.
    std::fs::remove_dir(&blocker).unwrap();
    store.record(&owner, new.clone()).unwrap();
    let saved = std::fs::read(&path).unwrap();
    std::fs::create_dir(&blocker).unwrap();
    let refused = store
        .set_state(&owner, &new.payment_hash, ZapState::ReceiptSeen)
        .unwrap_err();
    assert_eq!(refused.to_string(), HISTORY_NOT_UPDATED);
    assert_eq!(std::fs::read(&path).unwrap(), saved);

    // Control: without the blocker the same change is written.
    std::fs::remove_dir(&blocker).unwrap();
    assert!(
        store
            .set_state(&owner, &new.payment_hash, ZapState::ReceiptSeen)
            .unwrap()
    );
    assert_eq!(store.load(&owner).unwrap()[0].state, ZapState::ReceiptSeen);
}

// ---- ZT11: the split ------------------------------------------------------------

#[test]
fn zt11_shares_follow_the_largest_remainder_rule() {
    // The arithmetic of `splitTip` in apps/desktop/src/api/policy.ts.
    assert_eq!(split_total(100, &[1]).unwrap(), [100]);
    assert_eq!(split_total(100, &[1, 1]).unwrap(), [50, 50]);
    // Ties go in recipient order.
    assert_eq!(split_total(100, &[1, 1, 1]).unwrap(), [34, 33, 33]);
    assert_eq!(split_total(101, &[1, 1, 1]).unwrap(), [34, 34, 33]);
    assert_eq!(split_total(1, &[1, 1]).unwrap(), [1, 0]);
    assert_eq!(split_total(2, &[1, 1, 1]).unwrap(), [1, 1, 0]);
    // The largest remainder first, whatever its position.
    assert_eq!(split_total(10, &[1, 2]).unwrap(), [3, 7]);
    assert_eq!(split_total(10, &[2, 1]).unwrap(), [7, 3]);
    assert_eq!(split_total(100, &[70, 20, 10]).unwrap(), [70, 20, 10]);
    assert_eq!(split_total(7, &[5, 3, 2]).unwrap(), [4, 2, 1]);
    assert_eq!(
        split_total(1_000_000, &[10_000, 1]).unwrap(),
        [999_900, 100]
    );
    assert_eq!(split_total(1_000_000, &[10_000; 8]).unwrap(), [125_000; 8]);
    // Shares always add up to the total and no recipient is dropped.
    for total in [1, 2, 3, 7, 99, 100, 1_001, 999_999, 1_000_000] {
        for weights in [
            vec![1],
            vec![1, 1],
            vec![3, 1],
            vec![1, 2, 3, 4, 5, 6, 7, 8],
            vec![10_000, 1, 1, 9_999],
            vec![7, 7, 7, 7, 7, 7, 7],
        ] {
            let shares = split_total(total, &weights).unwrap();
            assert_eq!(shares.len(), weights.len());
            assert_eq!(shares.iter().sum::<u64>(), total, "{total} {weights:?}");
            // A share is never more than one sat away from its exact part.
            let sum: u64 = weights.iter().sum();
            for (share, weight) in shares.iter().zip(&weights) {
                let floor = total * weight / sum;
                assert!(
                    *share == floor || *share == floor + 1,
                    "{total} {weights:?}"
                );
            }
        }
    }
}

#[test]
fn zt11_split_refusals() {
    for total in [0, 1_000_001, u64::MAX] {
        assert_eq!(code(check_total(total)), ErrorCode::ZapAmountRange);
        assert_eq!(code(split_total(total, &[1, 1])), ErrorCode::ZapAmountRange);
    }
    assert!(check_total(1).is_ok() && check_total(1_000_000).is_ok());
    assert_eq!(code(split_total(100, &[])), ErrorCode::ZapNoRecipients);
    // Nine recipients, and weights outside 1 to 10,000.
    assert_eq!(
        code(split_total(100, &[1; 9])),
        ErrorCode::ZapRecipientsInvalid
    );
    assert!(split_total(100, &[1; 8]).is_ok());
    for weights in [vec![0], vec![1, 0], vec![10_001], vec![1, u64::MAX]] {
        assert_eq!(
            code(split_total(100, &weights)),
            ErrorCode::ZapRecipientsInvalid,
            "{weights:?}"
        );
    }
}

#[test]
fn zt11_a_split_that_does_not_fit_is_refused_as_a_whole() {
    let wide = (1, 1_000_000);
    // Total 1 with two recipients: one share is below 1 sat.
    assert_eq!(
        code(review_split(1, &[(1, wide), (1, wide)])),
        ErrorCode::ZapSplitInvalid
    );
    // A share below one recipient's minimum, or above one's maximum.
    assert_eq!(
        code(review_split(100, &[(1, wide), (1, (51, 1_000_000))])),
        ErrorCode::ZapSplitInvalid
    );
    assert_eq!(
        code(review_split(100, &[(1, (1, 49)), (1, wide)])),
        ErrorCode::ZapSplitInvalid
    );
    // Control: the same split with ranges that fit; no share is moved.
    assert_eq!(
        review_split(100, &[(1, (1, 50)), (1, (50, 1_000_000))]).unwrap(),
        [50, 50]
    );
    // One recipient: the code is the amount one.
    assert_eq!(
        code(review_split(100, &[(1, (101, 1_000_000))])),
        ErrorCode::ZapAmountRange
    );
    assert_eq!(
        code(review_split(100, &[(1, (1, 99))])),
        ErrorCode::ZapAmountRange
    );
    assert_eq!(review_split(100, &[(1, (100, 100))]).unwrap(), [100]);
    assert_eq!(code(check_shares(&[0], &[wide])), ErrorCode::ZapAmountRange);
    assert_eq!(
        code(check_shares(&[5, 0], &[wide, wide])),
        ErrorCode::ZapSplitInvalid
    );
    // A caller bug, not a player error.
    assert_eq!(code(check_shares(&[5, 5], &[wide])), ErrorCode::Internal);
    assert_eq!(code(check_shares(&[], &[])), ErrorCode::Internal);
}

// ---- 3.13: the closed set of codes, and fixed wording ----------------------------

#[test]
fn zap_error_codes_are_the_closed_set_of_the_spec() {
    let codes = [
        (ErrorCode::ZapTargetRefused, "ZAP_TARGET_REFUSED"),
        (ErrorCode::ZapRecipientsInvalid, "ZAP_RECIPIENTS_INVALID"),
        (ErrorCode::ZapNoRecipients, "ZAP_NO_RECIPIENTS"),
        (
            ErrorCode::ZapRecipientUnavailable,
            "ZAP_RECIPIENT_UNAVAILABLE",
        ),
        (ErrorCode::ZapNoAddress, "ZAP_NO_ADDRESS"),
        (ErrorCode::ZapProfileStale, "ZAP_PROFILE_STALE"),
        (ErrorCode::ZapAddressInvalid, "ZAP_ADDRESS_INVALID"),
        (ErrorCode::ZapHostRefused, "ZAP_HOST_REFUSED"),
        (
            ErrorCode::ZapProviderUnreachable,
            "ZAP_PROVIDER_UNREACHABLE",
        ),
        (ErrorCode::ZapProviderInvalid, "ZAP_PROVIDER_INVALID"),
        (ErrorCode::ZapProviderError, "ZAP_PROVIDER_ERROR"),
        (ErrorCode::ZapRangeEmpty, "ZAP_RANGE_EMPTY"),
        (ErrorCode::ZapNotResolved, "ZAP_NOT_RESOLVED"),
        (ErrorCode::ZapNotReviewed, "ZAP_NOT_REVIEWED"),
        (ErrorCode::ZapAmountRange, "ZAP_AMOUNT_RANGE"),
        (ErrorCode::ZapSplitInvalid, "ZAP_SPLIT_INVALID"),
        (ErrorCode::ZapCommentTooLong, "ZAP_COMMENT_TOO_LONG"),
        (ErrorCode::ZapPrivateOnly, "ZAP_PRIVATE_ONLY"),
        (ErrorCode::ZapNoRelays, "ZAP_NO_RELAYS"),
        (ErrorCode::ZapModeUnavailable, "ZAP_MODE_UNAVAILABLE"),
        (ErrorCode::ZapPrepareLimit, "ZAP_PREPARE_LIMIT"),
        (ErrorCode::ZapInvoiceInvalid, "ZAP_INVOICE_INVALID"),
        (ErrorCode::ZapInvoiceMismatch, "ZAP_INVOICE_MISMATCH"),
        (ErrorCode::ZapInvoiceExpired, "ZAP_INVOICE_EXPIRED"),
        (ErrorCode::ZapSessionExpired, "ZAP_SESSION_EXPIRED"),
        (ErrorCode::ZapOpenFailed, "ZAP_OPEN_FAILED"),
        (ErrorCode::ZapHistoryFailed, "ZAP_HISTORY_FAILED"),
    ];
    assert_eq!(codes.len(), 27);
    for (code, text) in codes {
        assert_eq!(code.as_str(), text);
        assert_eq!(serde_json::to_value(code).unwrap(), json!(text));
        let shown = SocialError::new(code, "message").to_string();
        assert_eq!(shown, format!("{text}: message"));
    }
    // An existing code is unchanged.
    assert_eq!(
        ErrorCode::RemoteSignerMismatch.as_str(),
        "REMOTE_SIGNER_MISMATCH"
    );
}

/// The words rule 1.5 forbids as a result. Checked by whole word, ignoring
/// case, in every string literal of the zap modules.
const FORBIDDEN_WORDS: [&str; 7] = [
    "safe",
    "clean",
    "verified",
    "trusted",
    "malware-free",
    "virus-free",
    "paid",
];

fn string_literals(source: &str) -> Vec<String> {
    let mut literals = Vec::new();
    for line in source.lines() {
        let line = line.trim_start();
        if line.starts_with("//") {
            continue;
        }
        let mut rest = line;
        while let Some(start) = rest.find('"') {
            let Some(length) = rest[start + 1..].find('"') else {
                literals.push(rest[start + 1..].to_owned());
                break;
            };
            literals.push(rest[start + 1..start + 1 + length].to_owned());
            rest = &rest[start + 2 + length..];
        }
    }
    literals
}

fn has_word(text: &str, word: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.match_indices(word).any(|(index, _)| {
        let before = lower[..index].chars().next_back();
        let after = lower[index + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric())
            && !after.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

#[test]
fn zap_messages_never_state_a_result_nosblox_cannot_know() {
    let source_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut checked = 0;
    for name in [
        "zap_history.rs",
        "zap_http.rs",
        "zap_invoice.rs",
        "zap_lnurl.rs",
        "zap_policy.rs",
        "zap_receipt.rs",
        "zap_request.rs",
        "zap_split.rs",
    ] {
        let source = std::fs::read_to_string(source_dir.join(name)).unwrap();
        for literal in string_literals(&source) {
            checked += 1;
            for word in FORBIDDEN_WORDS {
                assert!(
                    !has_word(&literal, word),
                    "{name}: {literal:?} holds {word:?}"
                );
            }
        }
    }
    assert!(
        checked > 60,
        "the scan found only {checked} string literals"
    );
    // Control: the check does find the words it looks for.
    assert!(has_word("This file is safe.", "safe"));
    assert!(has_word("Invoice Verified", "verified"));
    assert!(has_word("You paid.", "paid"));
    assert!(!has_word("unsafe prepaid cleaner", "safe"));
    assert!(!has_word("unsafe prepaid cleaner", "paid"));
    assert!(!has_word("unsafe prepaid cleaner", "clean"));
    // Whole-line comments are skipped; a literal in a trailing comment is
    // still read, which only makes the scan stricter.
    assert_eq!(
        string_literals("let a = \"clean\"; // \"trailing\"\n// \"safe\"\nb(\"x\", \"y\")"),
        ["clean", "trailing", "x", "y"]
    );
}
