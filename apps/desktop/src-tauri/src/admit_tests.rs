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
