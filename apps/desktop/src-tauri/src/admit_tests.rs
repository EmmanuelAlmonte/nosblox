use super::*;

#[test]
fn signer_approval_admits_secure_ascii_urls() {
    for url in [
        "https://signer.example/approve?request=123",
        "https://signer.example/approve/user@example",
    ] {
        assert_eq!(signer_approval_url(url), Ok(url));
    }
    let url = format!("https://signer.example/{}", "a".repeat(2025));
    assert_eq!(url.len(), 2048);
    assert_eq!(signer_approval_url(&url), Ok(url.as_str()));
}

#[test]
fn signer_approval_refuses_unsafe_or_malformed_urls() {
    let long = format!("https://signer.example/{}", "a".repeat(2048));
    for url in [
        "",
        "http://signer.example/approve",
        "javascript:alert(1)",
        "file:///C:/Windows/System32/calc.exe",
        "HTTPS://signer.example/approve",
        "https://user@signer.example/approve",
        "https://user:password@signer.example/approve",
        "https://signer.example/approve now",
        "https://signer.example/approve\n",
        "https://signer.example/approve\0",
        "https://signer.example/approve\u{7f}",
        "https://signer.example/apprové",
        "https://",
        "https:///approve",
        "https://?approve",
        "https://#approve",
        long.as_str(),
    ] {
        assert!(signer_approval_url(url)
            .unwrap_err()
            .starts_with("PAGE_REFUSED:"));
    }
}

const SKSE_PAGE: &str = "https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files";
const ADDRESS_PAGE: &str = "https://www.nexusmods.com/skyrimspecialedition/mods/32444?tab=files";

#[test]
fn official_page_admits_only_nexus_skyrim_special_edition_mod_pages() {
    for page in [
        SKSE_PAGE,
        ADDRESS_PAGE,
        "https://www.nexusmods.com/skyrimspecialedition/mods/30379",
    ] {
        assert_eq!(official_page(page), Ok(page));
    }
    for page in [
        "",
        "http://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files",
        "https://nexusmods.com/skyrimspecialedition/mods/30379?tab=files",
        "https://www.nexusmods.com.example.invalid/skyrimspecialedition/mods/30379",
        "https://www.nexusmods.com@example.invalid/skyrimspecialedition/mods/30379",
        "https://WWW.nexusmods.com/skyrimspecialedition/mods/30379",
        "https://www.nexusmods.com/skyrim/mods/30379?tab=files",
        "https://www.nexusmods.com/skyrimspecialedition/mods/",
        "https://www.nexusmods.com/skyrimspecialedition/mods/?tab=files",
        "https://www.nexusmods.com/skyrimspecialedition/mods/30379/",
        "https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files&file_id=1",
        "https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=description",
        "https://www.nexusmods.com/skyrimspecialedition/mods/30379?tab=files?tab=files",
        "https://www.nexusmods.com/skyrimspecialedition/mods/30379#files",
        "https://www.nexusmods.com/skyrimspecialedition/mods/30379 ",
        "https://www.nexusmods.com/skyrimspecialedition/mods/30379\n",
        "https://www.nexusmods.com/skyrimspecialedition/mods/-1",
        "https://www.nexusmods.com/skyrimspecialedition/mods/3%30",
        "https://www.nexusmods.com/skyrimspecialedition/mods/٣٠٣٧٩",
        "https://www.nexusmods.com/skyrimspecialedition/mods/12345678901",
        "https://www.nexusmods.com/skyrimspecialedition/mods/../../users/1",
        " https://www.nexusmods.com/skyrimspecialedition/mods/30379",
        "file:///C:/Windows/System32/calc.exe",
        "javascript:alert(1)",
        "C:\\Windows\\System32\\cmd.exe",
    ] {
        assert!(
            official_page(page)
                .unwrap_err()
                .starts_with("PAGE_REFUSED:"),
            "{page:?}"
        );
    }
}

#[test]
fn component_ids_are_the_listed_manual_components_only() {
    assert_eq!(component_id("skse64"), Ok("skse64"));
    assert_eq!(component_id("address-library"), Ok("address-library"));
    for id in [
        "",
        "skse",
        "SKSE64",
        "skse64 ",
        "../skse64",
        "skycraft",
        "--json",
    ] {
        assert!(component_id(id)
            .unwrap_err()
            .starts_with("UNKNOWN_COMPONENT:"));
    }
}

#[test]
fn local_paths_admit_drive_letter_files_including_browser_renamed_copies() {
    for path in [
        "C:\\Users\\you\\Downloads\\Skyrim Script Extender (SKSE64) Steam 30379 2.3.1 2026-08-27T16-52Z s6Og0dG94.7z",
        "C:\\Users\\you\\Downloads\\Skyrim Script Extender (SKSE64) Steam 30379 2.3.1 2026-08-27T16-52Z s6Og0dG94 (1).7z",
        "d:/nosblox-test/downloads/Address Library All in One (1.7.104.0) v13.zip",
        "C:\\Users\\Zoë\\日本語 フォルダ\\file.7z",
        "C:\\Downloads\\console.7z",
        "C:\\Downloads\\COM10.zip",
        "C:\\Downloads\\..hidden\\x.zip",
        "C:\\",
    ] {
        assert_eq!(
            windows_local_path(path),
            Ok(PathBuf::from(path)),
            "{path:?}"
        );
    }
}

#[test]
fn local_paths_refuse_network_device_relative_and_stream_paths() {
    let long = format!("C:\\{}", "a".repeat(MAX_PATH_UNITS));
    for path in [
        "",
        "file.7z",
        "Downloads\\file.7z",
        "C:file.7z",
        "C:",
        "\\file.7z",
        "/file.7z",
        "\\\\server\\share\\file.7z",
        "//server/share/file.7z",
        "\\\\?\\C:\\Downloads\\file.7z",
        "\\\\.\\C:\\Downloads\\file.7z",
        "\\\\.\\PhysicalDrive0",
        "\\??\\C:\\Downloads\\file.7z",
        "1:\\Downloads\\file.7z",
        "C:\\Downloads\\..\\Windows\\file.7z",
        "C:/Downloads/../file.7z",
        "C:\\Downloads\\file.7z:hidden",
        "C:\\Downloads\\file.7z::$DATA",
        "C:\\Downloads\\CON",
        "C:\\Downloads\\nul.7z",
        "C:\\Downloads\\Aux \\x.zip",
        "C:\\Downloads\\COM1.zip",
        "C:\\Downloads\\lpt9",
        "C:\\Downloads\\COM¹",
        "C:\\Downloads\\CONOUT$",
        "C:\\Downloads\\file\0.7z",
        "C:\\Downloads\\file\n.7z",
        "C:\\Downloads\\file\u{7f}.7z",
        long.as_str(),
    ] {
        assert!(
            windows_local_path(path)
                .unwrap_err()
                .starts_with("PATH_REQUIRED:"),
            "{path:?}"
        );
    }
}

#[cfg(windows)]
#[test]
fn shipped_admission_is_the_windows_rule() {
    assert!(local_path("C:\\Downloads\\file.7z").is_ok());
    assert!(local_path("\\\\server\\share\\file.7z").is_err());
}

#[test]
fn the_shell_sink_rechecks_the_page_before_opening_anything() {
    // Only refusals are exercised: a test never opens a browser.
    for page in [
        "https://example.invalid/",
        "C:\\Windows\\System32\\cmd.exe",
        "",
    ] {
        assert!(open_in_browser(page)
            .unwrap_err()
            .starts_with("PAGE_REFUSED:"));
    }
}

/// A published BOLT 11 example (mainnet, 250,000 sats): not an invoice of any provider.
const EXAMPLE_INVOICE: &str = "lnbc2500u1pvjluezsp5zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zygspp5qqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqypqdq5xysxxatsyp3k7enxv4jsxqzpu9qrsgquk0rl77nj30yxdy8j9vdx85fkpmdla2087ne0xh8nhedh8w27kyke0lp53ut353s06fv3qfegext0eh0ymjpf39tuven09sam30g4vgpfna3rh";
const WALLET_REFUSAL: &str =
    "ZAP_OPEN_FAILED: No wallet app opened. Scan the QR code or copy the invoice.";

/// Everything the wallet sink must refuse: any network but mainnet, any character
/// outside lower-case letters and digits, anything before or after the one invoice.
fn refused_wallet_uris() -> Vec<String> {
    let invoice = EXAMPLE_INVOICE;
    let mut refused: Vec<String> = [
        "",
        "lightning:",
        "lightning:lnbc",
        "lightning:lnbcx1abc",
        // Regtest, testnet and signet text starts with other letters after `ln`.
        "lightning:lnbcrt2500u1pvjluez",
        "lightning:lntb2500u1pvjluez",
        "lightning:lntbs2500u1pvjluez",
        "lightning:lnurl1dp68gurn8ghj7",
        "lightning:name@pay.example.test",
        "lightning:https://pay.example.test/",
        "lightning://lnbc2500u1pvjluez",
        "lightning:%6cnbc2500u1pvjluez",
        "bitcoin:bc1qexample?lightning=lnbc2500u1pvjluez",
        "https://pay.example.test/lnbc2500u1pvjluez",
        "file:///C:/Windows/System32/calc.exe",
        "C:\\Windows\\System32\\cmd.exe",
        "javascript:alert(1)",
    ]
    .map(String::from)
    .to_vec();
    refused.extend([
        // The invoice alone is not the address the sink runs.
        invoice.to_string(),
        format!("LIGHTNING:{invoice}"),
        format!("Lightning:{invoice}"),
        format!(" lightning:{invoice}"),
        format!("lightning: {invoice}"),
        format!("lightning:{invoice} "),
        format!("lightning:{invoice}\n"),
        format!("lightning:{invoice}\0"),
        format!("lightning:lightning:{invoice}"),
        format!("lightning:{invoice}?x"),
        format!("lightning:{invoice}?amount=1"),
        format!("lightning:{invoice}&x=1"),
        format!("lightning:{invoice}#x"),
        format!("lightning:{invoice}/../x"),
        format!("lightning:{invoice} --help"),
        format!("lightning:{}", invoice.to_uppercase()),
        format!("lightning:{}X", invoice),
        format!("lightning:{invoice}é"),
        // 4,097 characters.
        format!("lightning:lnbc1{}", "q".repeat(MAX_INVOICE_CHARS - 4)),
    ]);
    refused
}

#[test]
fn the_wallet_uri_is_lightning_plus_one_lower_case_mainnet_invoice() {
    let uri = format!("lightning:{EXAMPLE_INVOICE}");
    assert_eq!(wallet_uri(&uri), Ok(uri.as_str()));
    // Control for the length rule: exactly 4,096 characters pass.
    let longest = format!("lightning:lnbc1{}", "q".repeat(MAX_INVOICE_CHARS - 5));
    assert_eq!(longest.len(), "lightning:".len() + MAX_INVOICE_CHARS);
    assert_eq!(wallet_uri(&longest), Ok(longest.as_str()));
    for uri in refused_wallet_uris() {
        assert_eq!(wallet_uri(&uri), Err(WALLET_REFUSAL.into()), "{uri:?}");
    }
    assert_eq!(wallet_open_failed(), WALLET_REFUSAL);
}

#[test]
fn the_wallet_sink_rechecks_the_invoice_before_opening_anything() {
    // Only refusals are exercised: a test never opens a wallet app. Every one is
    // the one fixed sentence, never a browser text.
    for uri in refused_wallet_uris() {
        assert_eq!(open_wallet(&uri), Err(WALLET_REFUSAL.into()), "{uri:?}");
    }
}
#[test]
fn recorded_release_page_is_bound_to_manifest_repo_and_version() {
    let mut package: nosblox_core::catalog::Package =
        serde_json::from_str(include_str!("../../../../manifests/skycraft.json")).unwrap();
    let page = "https://github.com/chasmlol/SkyCraft/releases/tag/v0.1.2";
    assert_eq!(recorded_release_page(&package).unwrap(), page);
    for bad in [
        "https://github.com/chasmlol/SkyCraft/releases/tag/v0.1.3",
        "https://github.com/chasmlol/SkyCraft/releases/tag/v0.1.2?redirect=x",
        "https://github.com/chasmlol/SkyCraft/releases/tag/v0.1.2#payload",
        "https://github.com/other/SkyCraft/releases/tag/v0.1.2",
        "https://github.com@elsewhere/chasmlol/SkyCraft/releases/tag/v0.1.2",
        "file:///release",
    ] {
        package.provenance[0].source_url = bad.into();
        assert!(recorded_release_page(&package).is_err());
    }
    package.provenance[0].source_url = page.into();
    package.provenance[0].source_repo = "https://github.com/other/SkyCraft".into();
    assert!(recorded_release_page(&package).is_err());
    package.provenance[0].source_repo = package.repo.clone();
    let mut conflicting = package.provenance[0].clone();
    conflicting.source_url = "https://github.com/chasmlol/SkyCraft/releases/tag/0.1.2".into();
    package.provenance.push(conflicting);
    assert!(recorded_release_page(&package).is_err());
}
