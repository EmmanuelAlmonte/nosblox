use super::*;

#[test]
fn relay_defaults_and_private_plaintext_admission() {
    let public = RelayEntry::public("wss://public.test", true, true);
    assert!(!public.private && !public.plaintext_confirmed);
    let mut private = RelayEntry {
        private: true,
        plaintext_confirmed: true,
        ..RelayEntry::public("ws://192.168.1.1", true, true)
    };
    assert_eq!(
        nosblox_social::relays::validate_relay_entry(&private, false).unwrap(),
        "ws://192.168.1.1"
    );
    private.plaintext_confirmed = false;
    assert_eq!(
        nosblox_social::relays::validate_relay_entry(&private, false)
            .unwrap_err()
            .code,
        ErrorCode::InvalidRelayUrl
    );
}

#[test]
fn auth_url_requires_the_latest_secure_signer_url_and_is_consumed_after_opening() {
    let hub = SocialHub::from_config(Err("unused test configuration".into()));
    let sink = hub.auth_sink();
    let url = "https://signer.example/approve";
    let other = "https://signer.example/other";
    let refused = "INVALID_SIGNER_URI: That approval link did not come from your signer app.";
    let open_count = std::cell::Cell::new(0);
    let open = |url: &str| {
        crate::admit::signer_approval_url(url)?;
        open_count.set(open_count.get() + 1);
        Ok(())
    };

    assert_eq!(hub.open_auth_url_with(url, open).unwrap_err(), refused);
    sink.auth_url("http://signer.example/approve".into());
    assert_eq!(
        hub.open_auth_url_with("http://signer.example/approve", open)
            .unwrap_err(),
        refused
    );
    sink.auth_url(other.into());
    sink.auth_url(url.into());
    assert_eq!(hub.auth_url.lock().unwrap().as_deref(), Some(url));
    assert_eq!(hub.open_auth_url_with(other, open).unwrap_err(), refused);
    assert_eq!(open_count.get(), 0);
    assert!(hub
        .open_auth_url_with(url, |_| Err("OPEN_FAILED: test failure".into()))
        .is_err());
    assert_eq!(hub.auth_url.lock().unwrap().as_deref(), Some(url));
    hub.open_auth_url_with(url, open).unwrap();
    assert_eq!(open_count.get(), 1);
    assert!(hub.auth_url.lock().unwrap().is_none());
    assert_eq!(hub.open_auth_url_with(url, open).unwrap_err(), refused);
    assert_eq!(open_count.get(), 1);
    assert!(decide_auth_url(Some("https://"), "https://").is_err());
}

/// The variable the local data folder comes from, and that folder below it.
const ROOT_VAR: &str = if cfg!(target_os = "macos") {
    "HOME"
} else if cfg!(target_os = "linux") {
    "XDG_DATA_HOME"
} else {
    "LOCALAPPDATA"
};
fn local_root(root: &std::path::Path) -> std::path::PathBuf {
    if cfg!(target_os = "macos") {
        root.join("Library/Application Support")
    } else {
        root.to_path_buf()
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_data_root_uses_absolute_xdg_or_home() {
    let dir = |xdg: Option<&str>, home: Option<&str>| {
        local_data_root(&|name| match name {
            "XDG_DATA_HOME" => xdg.map(OsString::from),
            "HOME" => home.map(OsString::from),
            _ => None,
        })
    };
    assert_eq!(
        dir(Some("/tmp/xdg"), Some("/tmp/home")).unwrap(),
        PathBuf::from("/tmp/xdg")
    );
    assert_eq!(
        dir(Some("relative"), Some("/tmp/home")).unwrap(),
        PathBuf::from("/tmp/home/.local/share")
    );
    assert!(dir(Some("relative"), Some("relative")).is_err());
}

// Not in a `zap-lab` build: there `config_from` follows the lab rule instead, which
// the `lab_*` tests below cover in every build.
#[cfg(not(feature = "zap-lab"))]
#[test]
fn release_ignores_environment_hooks() {
    let root = std::env::temp_dir();
    let config = config_from(
        |name| match name {
            name if name == ROOT_VAR => Some(root.clone().into()),
            "NOSBLOX_DATA_DIR" => Some("relative-override".into()),
            "NOSBLOX_SOCIAL_ALLOW_LOOPBACK" => Some("1".into()),
            "NOSBLOX_SOCIAL_RELAYS" => Some("ws://127.0.0.1:1234".into()),
            _ => None,
        },
        false,
    )
    .unwrap();
    let production = SocialConfig::production(local_root(&root).join("nosblox/social"));
    assert_eq!(config.data_dir, production.data_dir);
    assert_eq!(config.default_relays, production.default_relays);
    assert_eq!(config.discovery_relays, production.discovery_relays);
    assert!(!config.allow_loopback_ws);
}

// Not in a `zap-lab` build: there the data folder must be the lab's and every relay
// `ws://127.0.0.1:<port>`; this test's folder and its `ws://localhost` relay are neither.
#[cfg(not(feature = "zap-lab"))]
#[test]
fn debug_honors_environment_hooks() {
    let root = std::env::temp_dir();
    let config = config_from(
        |name| match name {
            "NOSBLOX_DATA_DIR" => Some(root.clone().into()),
            "NOSBLOX_SOCIAL_ALLOW_LOOPBACK" => Some("1".into()),
            "NOSBLOX_SOCIAL_RELAYS" => Some("ws://127.0.0.1:1234, ws://localhost:2345".into()),
            _ => None,
        },
        true,
    )
    .unwrap();
    assert_eq!(config.data_dir, root.join("social"));
    assert!(config.allow_loopback_ws);
    assert!(config.discovery_relays.is_empty());
    assert_eq!(config.default_relays.len(), 2);
    assert_eq!(config.default_relays[0].url, "ws://127.0.0.1:1234");
    assert_eq!(config.default_relays[1].url, "ws://localhost:2345");
    assert!(config.default_relays.iter().all(|r| r.read && r.write));
}

// Not in a `zap-lab` build: there `config_from` follows the lab rule instead, which
// the `lab_*` tests below cover in every build.
#[cfg(not(feature = "zap-lab"))]
#[test]
fn relative_data_directory_is_rejected() {
    let error = config_from(
        |name| (name == "NOSBLOX_DATA_DIR").then(|| "relative".into()),
        true,
    )
    .unwrap_err();
    assert_eq!(error, "IO: data directory must be absolute");
}

// Not in a `zap-lab` build: there `config_from` follows the lab rule instead, which
// the `lab_*` tests below cover in every build.
#[cfg(not(feature = "zap-lab"))]
#[test]
fn missing_or_relative_local_app_data_is_rejected() {
    assert!(config_from(|_| None, false).unwrap_err().starts_with("IO:"));
    assert_eq!(
        config_from(|name| (name == ROOT_VAR).then(|| "relative".into()), false,).unwrap_err(),
        "IO: data directory must be absolute"
    );
}

// ---- The regtest lab rule (cargo feature `zap-lab`) -----------------------------------
// `config_for` takes the rule as an argument, so these run in every build. They read
// no real environment variable: every value is given here. The lab folders are
// synthetic, in the temporary folder, and removed when each test ends.

const LAB_RELAYS: &str = "ws://127.0.0.1:7777";

/// A synthetic lab folder as `lab/lightning/setup.ps1` lays it out: `ca.der` beside
/// where `app-data` goes. The file holds synthetic bytes, not a certificate.
struct LabFolder(PathBuf);

impl LabFolder {
    /// The folder alone, without `ca.der`.
    fn bare() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nosblox-desktop-lab-rule-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn new() -> Self {
        let lab = Self::bare();
        std::fs::write(lab.0.join("ca.der"), b"synthetic bytes, not a certificate").unwrap();
        lab
    }
    fn path(&self, below: &str) -> String {
        let path = self.0.join(below);
        path.to_str().expect("a UTF-8 temporary folder").to_string()
    }
    /// `<lab>/app-data`: the one data folder the lab rule accepts.
    fn data(&self) -> String {
        self.path("app-data")
    }
}

impl Drop for LabFolder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).expect("remove the synthetic lab folder");
    }
}

/// A folder name outside any lab folder. Nothing is created there.
fn unmade_dir() -> String {
    let dir = std::env::temp_dir().join("nosblox-lab-rule-test");
    dir.to_str().expect("a UTF-8 temporary folder").to_string()
}

/// The configuration with exactly these variables set, by the lab rule or without.
fn configured(vars: &[(&str, &str)], debug: bool, lab: bool) -> Result<SocialConfig, String> {
    config_for(
        |name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        },
        debug,
        lab,
    )
}

fn lab_error(vars: &[(&str, &str)]) {
    for debug in [false, true] {
        let error = configured(vars, debug, true).unwrap_err();
        assert_eq!(error, LAB_ENV_REQUIRED, "{vars:?}");
    }
}

/// Control for the refusals: the same variables with a good value are accepted.
fn lab_accepted(vars: &[(&str, &str)]) -> SocialConfig {
    configured(vars, false, true).unwrap_or_else(|error| panic!("{vars:?}: {error}"))
}

#[test]
fn lab_error_is_one_fixed_sentence_with_its_own_code() {
    assert_eq!(
        LAB_ENV_REQUIRED,
        "LAB_ENV_REQUIRED: The lab build needs its own data folder and local relays. Start it with the lab script."
    );
    // The rule follows how the social crate was built, not this crate's own feature.
    let source = include_str!("social.rs");
    let lab = r#"let lab = nosblox_social::zap::build_network_name() != "mainnet";"#;
    assert_eq!(source.matches(lab).count(), 1);
    assert_eq!(source.matches("config_for(var, debug, lab)").count(), 1);
    assert_eq!(source.matches("config_for(").count(), 2);
    assert!(!source.contains("cfg!(feature"));
}

/// The lab rule applies exactly when the social crate's tips are not on mainnet, so
/// the lab client never runs with the normal configuration (the real data folder and
/// public relays), also when only the social crate's feature was named.
#[test]
fn the_lab_rule_follows_the_social_crates_build() {
    let lab = nosblox_social::zap::build_network_name() != "mainnet";
    let root = std::env::temp_dir();
    let result = config_from(
        |name| (name == ROOT_VAR).then(|| root.clone().into()),
        false,
    );
    match result {
        Err(error) => assert!(lab && error == LAB_ENV_REQUIRED, "{error}"),
        Ok(config) => {
            assert!(!lab);
            assert_eq!(config.data_dir, local_root(&root).join("nosblox/social"));
        }
    }
    // This crate's feature only forwards to the social crate's.
    if cfg!(feature = "zap-lab") {
        assert!(lab);
    }
    #[cfg(feature = "zap-lab")]
    assert_eq!(LAB_CA_FILE, nosblox_social::zap_lab::LAB_CA_FILE);
    assert_eq!((LAB_DATA_FOLDER, LAB_CA_FILE), ("app-data", "ca.der"));
}

#[test]
fn lab_without_a_data_directory_is_refused() {
    let lab = LabFolder::new();
    let root = std::env::temp_dir();
    let root_text = root.to_str().unwrap();
    // The default folder is there to fall back to, and the lab rule never does.
    lab_error(&[(ROOT_VAR, root_text), ("NOSBLOX_SOCIAL_RELAYS", LAB_RELAYS)]);
    lab_error(&[("NOSBLOX_SOCIAL_RELAYS", LAB_RELAYS)]);
    for dir in ["", "relative", "lab\\data", "./lab", "app-data"] {
        lab_error(&[
            ("NOSBLOX_DATA_DIR", dir),
            ("NOSBLOX_SOCIAL_RELAYS", LAB_RELAYS),
        ]);
    }
    // The default nosblox folder itself, however it is spelled.
    let default = local_root(&root).join("nosblox");
    let default = default.to_str().unwrap();
    for dir in [
        default.to_string(),
        default.to_uppercase(),
        format!("{default}{}", std::path::MAIN_SEPARATOR),
    ] {
        lab_error(&[
            (ROOT_VAR, root_text),
            ("NOSBLOX_DATA_DIR", &dir),
            ("NOSBLOX_SOCIAL_RELAYS", LAB_RELAYS),
        ]);
    }
    assert!(same_folder(
        std::path::Path::new(&default.to_uppercase()),
        std::path::Path::new(default)
    ));
    assert!(!same_folder(
        std::path::Path::new(&format!("{default}-lab")),
        std::path::Path::new(default)
    ));
    // Any `..`, also one that leads to a real lab data folder: `<lab>/sub/../app-data`
    // is named `app-data` and its parent holds `ca.der`, and it is refused all the same.
    std::fs::create_dir(lab.0.join("sub")).unwrap();
    let dotted = lab.0.join("sub").join("..").join("app-data");
    assert!(dotted.parent().unwrap().join("ca.der").is_file());
    lab_error(&[
        ("NOSBLOX_DATA_DIR", dotted.to_str().unwrap()),
        ("NOSBLOX_SOCIAL_RELAYS", LAB_RELAYS),
    ]);
    // Control: the lab's own data folder is accepted with the same relays.
    let config = lab_accepted(&[
        (ROOT_VAR, root_text),
        ("NOSBLOX_DATA_DIR", &lab.data()),
        ("NOSBLOX_SOCIAL_RELAYS", LAB_RELAYS),
    ]);
    assert_eq!(config.data_dir, lab.0.join("app-data").join("social"));
}

/// The positive rule, which does not depend on how a path is spelled: the data
/// folder is named `app-data` and the folder it is in holds a file `ca.der`.
#[test]
fn lab_data_directory_must_be_the_lab_folders_app_data() {
    let lab = LabFolder::new();
    let relays = ("NOSBLOX_SOCIAL_RELAYS", LAB_RELAYS);
    // Accepted with the marker. The data folder itself need not exist yet.
    assert!(!lab.0.join("app-data").exists());
    let config = lab_accepted(&[("NOSBLOX_DATA_DIR", &lab.data()), relays]);
    assert_eq!(config.data_dir, lab.0.join("app-data").join("social"));
    let trailing = format!("{}{}", lab.data(), std::path::MAIN_SEPARATOR);
    lab_accepted(&[("NOSBLOX_DATA_DIR", &trailing), relays]);

    // Refused when the folder is not named `app-data`, though `ca.der` is beside it
    // or in it.
    std::fs::create_dir(lab.0.join("app-data")).unwrap();
    std::fs::write(lab.0.join("app-data").join("ca.der"), b"synthetic").unwrap();
    for dir in [
        lab.path("data"),
        lab.path("app-data-2"),
        lab.path("App-Data"),
        lab.path("nosblox"),
        lab.0.to_str().unwrap().to_string(),
        lab.0
            .join("app-data")
            .join("social")
            .to_str()
            .unwrap()
            .to_string(),
    ] {
        lab_error(&[("NOSBLOX_DATA_DIR", &dir), relays]);
    }

    // Refused without `ca.der` in the parent folder: missing, or a folder of that name.
    let empty = LabFolder::bare();
    lab_error(&[("NOSBLOX_DATA_DIR", &empty.data()), relays]);
    std::fs::create_dir(empty.0.join("ca.der")).unwrap();
    lab_error(&[("NOSBLOX_DATA_DIR", &empty.data()), relays]);
    // A `ca.der` inside the data folder is not the marker.
    std::fs::create_dir(empty.0.join("app-data")).unwrap();
    std::fs::write(empty.0.join("app-data").join("ca.der"), b"synthetic").unwrap();
    lab_error(&[("NOSBLOX_DATA_DIR", &empty.data()), relays]);
    // Control: the same folder is accepted once the file is there.
    std::fs::remove_dir(empty.0.join("ca.der")).unwrap();
    std::fs::write(empty.0.join("ca.der"), b"synthetic").unwrap();
    lab_accepted(&[("NOSBLOX_DATA_DIR", &empty.data()), relays]);
    // A folder that was never made, as the earlier rule would have accepted.
    lab_error(&[("NOSBLOX_DATA_DIR", &unmade_dir()), relays]);
}

#[test]
fn lab_without_relays_is_refused() {
    let lab = LabFolder::new();
    let dir = lab.data();
    lab_error(&[("NOSBLOX_DATA_DIR", &dir)]);
    // Allowing loopback is not a relay list.
    lab_error(&[
        ("NOSBLOX_DATA_DIR", &dir),
        ("NOSBLOX_SOCIAL_ALLOW_LOOPBACK", "1"),
    ]);
    for relays in ["", " ", ",", "ws://127.0.0.1:7777,", ",ws://127.0.0.1:7777"] {
        lab_error(&[
            ("NOSBLOX_DATA_DIR", &dir),
            ("NOSBLOX_SOCIAL_RELAYS", relays),
        ]);
    }
    // Control: the folder is good, so only the relays were refused.
    lab_accepted(&[
        ("NOSBLOX_DATA_DIR", &dir),
        ("NOSBLOX_SOCIAL_RELAYS", LAB_RELAYS),
    ]);
}

#[test]
fn lab_with_any_relay_but_127_0_0_1_and_a_port_is_refused() {
    let lab = LabFolder::new();
    let dir = lab.data();
    for relays in [
        "wss://relay.example.test",
        "ws://relay.example.test",
        "ws://192.168.1.20:7777",
        "ws://127.0.0.2:7777",
        "ws://127.0.0.1.example.test:7777",
        "ws://localhost.example.test",
        "ws://user@127.0.0.1:7777",
        // The other names of this PC: the lab provider binds 127.0.0.1 only, and the
        // social crate's transport refuses them in a lab build.
        "ws://localhost:7777",
        "ws://localhost",
        "ws://LOCALHOST:7777",
        "ws://[::1]:7777",
        "ws://[::1]",
        "ws://0.0.0.0:7777",
        "ws://127.1:7777",
        // No port, a port that is not a number from 1 to 65535, or anything after it.
        "ws://127.0.0.1",
        "ws://127.0.0.1:",
        "ws://127.0.0.1:0",
        "ws://127.0.0.1:65536",
        "ws://127.0.0.1:7777/relay",
        "ws://127.0.0.1:7777?x=1",
        "ws://127.0.0.1:7777#x",
        // A secure URL is never a lab relay, also to this PC.
        "wss://127.0.0.1:7777",
        "wss://localhost",
        "http://127.0.0.1:7777",
        "127.0.0.1:7777",
        // One relay outside the rule refuses the whole list.
        "ws://127.0.0.1:7777,wss://relay.example.test",
        "wss://relay.example.test, ws://127.0.0.1:7778",
        "ws://127.0.0.1:7777, ws://localhost:7778",
        "ws://127.0.0.1:7777,ws://[::1]:7779",
    ] {
        lab_error(&[
            ("NOSBLOX_DATA_DIR", &dir),
            ("NOSBLOX_SOCIAL_RELAYS", relays),
        ]);
    }
}

#[test]
fn lab_with_relays_on_127_0_0_1_is_accepted() {
    let lab = LabFolder::new();
    let dir = lab.data();
    let relays = "ws://127.0.0.1:7777, ws://127.0.0.1:7778,WS://127.0.0.1:65535/";
    // Loopback is on whatever the variable says, and the debug flag changes nothing.
    for (loopback, debug) in [(None, false), (Some("0"), false), (Some("1"), true)] {
        let mut vars = vec![
            ("NOSBLOX_DATA_DIR", dir.as_str()),
            ("NOSBLOX_SOCIAL_RELAYS", relays),
        ];
        if let Some(value) = loopback {
            vars.push(("NOSBLOX_SOCIAL_ALLOW_LOOPBACK", value));
        }
        let config = configured(&vars, debug, true).unwrap();
        assert_eq!(config.data_dir, PathBuf::from(&dir).join("social"));
        assert!(config.allow_loopback_ws);
        assert!(config.discovery_relays.is_empty());
        let urls: Vec<&str> = config
            .default_relays
            .iter()
            .map(|relay| relay.url.as_str())
            .collect();
        // Each is held in the one spelling the rule names.
        assert_eq!(
            urls,
            [
                "ws://127.0.0.1:7777",
                "ws://127.0.0.1:7778",
                "ws://127.0.0.1:65535"
            ]
        );
        assert!(config
            .default_relays
            .iter()
            .all(|relay| relay.read && relay.write && !relay.private));
        // Every relay it holds passes the crate's own rule for this configuration.
        nosblox_social::relays::validate_relay_list(&config.default_relays, true).unwrap();
    }
}

/// A lab build started without its folder and relays: nothing that needs the social
/// configuration runs, no service starts, and the default folder is never opened.
#[tokio::test]
async fn lab_without_its_environment_answers_the_lab_error_and_starts_nothing() {
    let hub = SocialHub::from_config(configured(&[], false, true));
    assert_eq!(hub.social_config().unwrap_err(), LAB_ENV_REQUIRED);
    assert_eq!(hub.identity_get().await.unwrap_err(), LAB_ENV_REQUIRED);
    assert_eq!(hub.social_get().await.unwrap_err(), LAB_ENV_REQUIRED);
    let target = BTreeMap::from([
        ("kind".to_string(), "contact".to_string()),
        ("pubkey".to_string(), "ab".repeat(32)),
    ]);
    assert_eq!(hub.zap_open(target).await.unwrap_err(), LAB_ENV_REQUIRED);
    assert_eq!(hub.zap_history().await.unwrap_err(), LAB_ENV_REQUIRED);
    // No service ever started, so no tip session is live.
    assert!(hub.running_service().await.is_none());
    let expired = hub.zap_resolve("0".repeat(32)).await.unwrap_err();
    assert!(expired.starts_with("ZAP_SESSION_EXPIRED:"), "{expired}");
    hub.shutdown().await;
}

#[test]
fn without_the_lab_rule_nothing_changes() {
    let root = std::env::temp_dir();
    let root_text = root.to_str().unwrap();
    let dir = unmade_dir();
    let vars = [
        (ROOT_VAR, root_text),
        ("NOSBLOX_DATA_DIR", dir.as_str()),
        ("NOSBLOX_SOCIAL_ALLOW_LOOPBACK", "1"),
        ("NOSBLOX_SOCIAL_RELAYS", "wss://relay.example.test"),
    ];
    // Release: every hook is ignored, as `release_ignores_environment_hooks` says.
    let production = SocialConfig::production(local_root(&root).join("nosblox/social"));
    let release = configured(&vars, false, false).unwrap();
    assert_eq!(release.data_dir, production.data_dir);
    assert_eq!(release.default_relays, production.default_relays);
    assert_eq!(release.discovery_relays, production.discovery_relays);
    assert!(!release.allow_loopback_ws);
    // Debug: the hooks are honoured, and a public relay is still allowed there. The
    // folder needs no lab marker and the relays no fixed address.
    let debug = configured(&vars, true, false).unwrap();
    assert_eq!(debug.data_dir, PathBuf::from(&dir).join("social"));
    assert!(debug.allow_loopback_ws);
    assert_eq!(debug.default_relays[0].url, "wss://relay.example.test");
    // Neither is the lab error, and nothing is required.
    assert!(configured(&[(ROOT_VAR, root_text)], false, false).is_ok());
    assert!(configured(&[(ROOT_VAR, root_text)], true, false).is_ok());
    assert_eq!(
        configured(&[("NOSBLOX_DATA_DIR", "relative")], true, false).unwrap_err(),
        "IO: data directory must be absolute"
    );
}

// ---- The manifest: the lab feature only forwards, and nothing turns it on ------------------

/// `Cargo.toml` without its comments, line by line.
fn manifest_lines() -> Vec<String> {
    include_str!("../Cargo.toml")
        .lines()
        .map(|line| {
            line.split('#')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_string()
        })
        .collect()
}

#[test]
fn the_manifest_keeps_the_lab_feature_off_and_forwarding_only() {
    const FEATURE: &str = r#"zap-lab = ["nosblox-social/zap-lab"]"#;
    let lines = manifest_lines();
    // Audit all features. The playtest flag only enables its JSON decoder.
    let start = lines.iter().position(|line| line == "[features]").unwrap();
    let features: Vec<&str> = lines[start + 1..]
        .iter()
        .map(String::as_str)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.is_empty())
        .collect();
    assert_eq!(
        features,
        ["default = []", FEATURE, r#"live-playtest = ["dep:serde"]"#]
    );
    assert_eq!(lines.iter().filter(|line| *line == "[features]").count(), 1);
    // Outside that one line nothing names the feature: no dependency turns it on.
    let named: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("zap-lab"))
        .collect();
    assert_eq!(named, [FEATURE]);
    // The social crate is one plain path dependency, with no feature list.
    let social: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("nosblox-social") && *line != FEATURE)
        .collect();
    assert_eq!(
        social,
        [r#"nosblox-social = { path = "../../../crates/nosblox-social" }"#]
    );
    assert!(!social[0].contains("features"));
    // Control: with its comments the file names it no more often (twice on that line).
    assert_eq!(include_str!("../Cargo.toml").matches("zap-lab").count(), 2);
    // A lab build is a debug build only (main.rs refuses to compile it for release).
    let main = include_str!("main.rs");
    assert!(
        main.contains("#[cfg(all(feature = \"zap-lab\", not(debug_assertions)))]\ncompile_error!(")
    );
}

#[cfg(windows)]
mod windows {
    use super::*;
    use nosblox_social::{npub, IdentityKind};
    use nostr_connect::signer::{
        NostrConnectKeys, NostrConnectRemoteSigner, NostrConnectSignerActions,
    };
    use nostr_sdk::{
        client::Client,
        local_relay::LocalRelay,
        prelude::{Filter, Keys, Kind, NostrConnectRequest, PublicKey},
    };
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "nosblox-tauri-social-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(fs::canonicalize(path).unwrap())
        }

        fn config(&self, url: String) -> SocialConfig {
            let mut config = SocialConfig::production(self.0.clone());
            config.default_relays = vec![relay_entry(url)];
            config.discovery_relays.clear();
            config.allow_loopback_ws = true;
            config.timeout = Duration::from_secs(3);
            config.signer_timeout = Duration::from_secs(3);
            config
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).expect("remove this test's temporary social directory");
        }
    }

    fn relay_entry(url: String) -> RelayEntry {
        RelayEntry::public(url, true, true)
    }

    async fn setup() -> (TestDir, LocalRelay, Arc<SocialHub>) {
        let dir = TestDir::new();
        let relay = LocalRelay::new();
        relay.run().await.unwrap();
        let hub = SocialHub::new_for_tests(dir.config(relay.url().await.to_string()));
        (dir, relay, hub)
    }

    struct SignerActions(Arc<AtomicU64>);

    impl NostrConnectSignerActions for SignerActions {
        fn approve(&self, _client: &PublicKey, _request: &NostrConnectRequest) -> bool {
            self.0.fetch_add(1, Ordering::Relaxed);
            true
        }
    }

    struct TestSigner {
        signer: NostrConnectRemoteSigner,
        user: PublicKey,
        requests: Arc<AtomicU64>,
        task: tokio::task::JoinHandle<()>,
    }

    impl TestSigner {
        fn new(url: &str) -> Self {
            let user = Keys::generate();
            let signer = NostrConnectRemoteSigner::new(
                NostrConnectKeys::new(Keys::generate(), user.clone()),
                [url],
                None,
                None,
            )
            .unwrap();
            let requests = Arc::new(AtomicU64::new(0));
            let server = signer.clone();
            let actions = SignerActions(requests.clone());
            let task = tokio::spawn(async move { server.serve(actions).await.unwrap() });
            Self {
                signer,
                user: user.public_key(),
                requests,
                task,
            }
        }

        async fn shutdown(self) {
            self.task.abort();
            let _ = self.task.await;
        }
    }

    #[tokio::test]
    async fn remote_connect_get_follow_restart_and_remove() {
        let (dir, relay, hub) = setup().await;
        let url = relay.url().await.to_string();
        let signer = TestSigner::new(&url);
        let identity = hub
            .identity_connect_remote(signer.signer.bunker_uri().to_string())
            .await
            .unwrap();
        assert_eq!(identity.kind, IdentityKind::Remote);
        assert_eq!(identity.pubkey, signer.user.to_hex());
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity.clone()));
        assert!(dir.0.join("identity.json").is_file());
        let target = npub(&Keys::generate().public_key());
        let follow = hub.social_follow(target.clone(), None).await.unwrap();
        assert_eq!(follow.accepted_by.len(), 1);
        assert_eq!(follow.snapshot.contacts[0].npub, target);

        let client = Client::default();
        client.add_relay(url.as_str()).and_connect().await.unwrap();
        let events = client
            .fetch_events(Filter::new().author(signer.user).kind(Kind::ContactList))
            .timeout(Duration::from_secs(3))
            .await
            .unwrap();
        assert_eq!(events.len(), 1);
        let event = events.iter().next().unwrap();
        assert_eq!(event.pubkey, signer.user);
        event.verify().unwrap();
        client.shutdown().await;

        hub.stop_service().await;
        drop(hub);
        let hub = SocialHub::new_for_tests(dir.config(url));
        assert!(hub.service.lock().await.is_none());
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity));
        assert_eq!(hub.social_get().await.unwrap().unwrap().contacts.len(), 1);
        assert!(hub
            .social_unfollow(target)
            .await
            .unwrap()
            .snapshot
            .contacts
            .is_empty());
        hub.identity_remove(true).await.unwrap();
        assert!(hub.identity_get().await.unwrap().is_none());
        assert!(!dir.0.join("identity.json").exists());
        assert!(!dir.0.join("social-snapshot.json").exists());
        signer.shutdown().await;
        relay.shutdown();
    }

    #[tokio::test]
    async fn remote_connect_checks_existing_identity_before_signer_contact() {
        let (dir, relay, hub) = setup().await;
        let url = relay.url().await.to_string();
        let signer = TestSigner::new(&url);
        let identity = hub.identity_create().await.unwrap();
        let before = fs::read(dir.0.join("identity.json")).unwrap();
        for uri in [signer.signer.bunker_uri().to_string(), "invalid".into()] {
            assert!(hub
                .identity_connect_remote(uri)
                .await
                .unwrap_err()
                .starts_with("IDENTITY_EXISTS:"));
        }
        assert_eq!(signer.requests.load(Ordering::Relaxed), 0);
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity.clone()));
        assert_eq!(hub.service().await.unwrap().identity(), identity);
        assert_eq!(fs::read(dir.0.join("identity.json")).unwrap(), before);
        let client = Client::default();
        client.add_relay(url.as_str()).and_connect().await.unwrap();
        assert!(client
            .fetch_events(Filter::new().kind(Kind::NostrConnect))
            .timeout(Duration::from_secs(3))
            .await
            .unwrap()
            .is_empty());
        client.shutdown().await;
        hub.identity_remove(true).await.unwrap();
        signer.shutdown().await;
        relay.shutdown();
    }

    #[tokio::test]
    async fn create_get_follow_and_sync() {
        let (_dir, relay, hub) = setup().await;
        assert!(hub.identity_get().await.unwrap().is_none());
        assert!(hub.social_get().await.unwrap().is_none());
        assert!(hub
            .social_sync()
            .await
            .unwrap_err()
            .starts_with("IDENTITY_MISSING:"));
        let identity = hub.identity_create().await.unwrap();
        assert_eq!(identity.kind, IdentityKind::Local);
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity.clone()));
        let empty = hub.social_get().await.unwrap().unwrap();
        assert_eq!(empty.owner, identity.pubkey);
        assert!(empty.contacts.is_empty());
        assert!(empty.own_profile.is_none());
        assert!(empty.synced_at.is_none());
        let set = hub
            .social_relays_set(vec![relay_entry(relay.url().await.to_string())])
            .await
            .unwrap();
        assert_eq!(set.accepted_by.len(), 1);
        let target = npub(&Keys::generate().public_key());
        hub.social_follow(target.clone(), Some("Friend".into()))
            .await
            .unwrap();
        let snapshot = hub.social_get().await.unwrap().unwrap();
        assert_eq!(snapshot.contacts.len(), 1);
        assert_eq!(snapshot.contacts[0].npub, target);
        assert_eq!(snapshot.contacts[0].petname.as_deref(), Some("Friend"));
        let sync = hub.social_sync().await.unwrap();
        assert_eq!(sync.answered.len(), 1);
        assert!(sync.failed.is_empty());
        assert!(sync.snapshot.synced_at.is_some());
        let edited = hub
            .social_profile_update(ProfileEdit {
                name: Some("Player".into()),
                ..ProfileEdit::default()
            })
            .await
            .unwrap();
        assert_eq!(
            edited.snapshot.own_profile.unwrap().name.as_deref(),
            Some("Player")
        );
        assert!(hub
            .social_unfollow(target)
            .await
            .unwrap()
            .snapshot
            .contacts
            .is_empty());
        hub.identity_remove(true).await.unwrap();
    }

    #[tokio::test]
    async fn remove_requires_confirmation_and_deletes_both_files() {
        let (dir, _relay, hub) = setup().await;
        let identity = hub.identity_create().await.unwrap();
        hub.social_sync().await.unwrap();
        assert!(dir.0.join("identity.json").is_file());
        assert!(dir.0.join("social-snapshot.json").is_file());
        assert_eq!(
            hub.identity_remove(false).await.unwrap_err(),
            "CONFIRMATION_REQUIRED: Confirm removal first."
        );
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity));
        // The tip history is bound to this identity (verification-and-tips.md 3.8):
        // it is removed with it, so another identity never inherits it.
        let history = zap_history_file(&hub.social_config().unwrap());
        assert_eq!(history, dir.0.join("zaps.json"));
        fs::write(&history, b"synthetic history").unwrap();
        hub.identity_remove(true).await.unwrap();
        assert!(hub.identity_get().await.unwrap().is_none());
        assert!(hub.social_get().await.unwrap().is_none());
        assert!(!dir.0.join("identity.json").exists());
        assert!(!dir.0.join("social-snapshot.json").exists());
        assert!(!history.exists());
        // Control: with no history file, removal still succeeds (the next test).
    }

    /// Without an identity no tip starts, no session is live and there is no history.
    #[tokio::test]
    async fn zap_commands_without_an_identity() {
        let (_dir, _relay, hub) = setup().await;
        let target = BTreeMap::from([
            ("kind".to_string(), "contact".to_string()),
            ("pubkey".to_string(), Keys::generate().public_key().to_hex()),
        ]);
        assert_eq!(
            hub.zap_open(target).await.unwrap_err(),
            "IDENTITY_MISSING: Create or import an identity first."
        );
        assert!(hub.zap_history().await.unwrap().is_empty());
        let expired = "ZAP_SESSION_EXPIRED: This tip is no longer open. Start it again.";
        let id = "0".repeat(32);
        assert_eq!(hub.zap_resolve(id.clone()).await.unwrap_err(), expired);
        assert_eq!(hub.zap_prepare(id.clone(), 0.0).await.unwrap_err(), expired);
        assert_eq!(hub.zap_status(id.clone()).await.unwrap_err(), expired);
        assert_eq!(
            hub.zap_open_wallet_with(id.clone(), |_| panic!("an opener ran"))
                .await
                .unwrap_err(),
            expired
        );
        assert_eq!(hub.zap_close(id).await.unwrap_err(), expired);
        assert!(hub.service.lock().await.is_none());
        // After a removal, too: the service is gone and so is every session.
        hub.identity_create().await.unwrap();
        assert!(hub.zap_history().await.unwrap().is_empty());
        assert!(hub.service.lock().await.is_some());
        hub.identity_remove(true).await.unwrap();
        assert_eq!(hub.zap_status("0".repeat(32)).await.unwrap_err(), expired);
        assert!(hub.zap_history().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn watch_cannot_follow() {
        let (_dir, _relay, hub) = setup().await;
        let identity = hub
            .identity_watch(npub(&Keys::generate().public_key()))
            .await
            .unwrap();
        assert_eq!(identity.kind, IdentityKind::ReadOnly);
        assert!(hub
            .social_follow(npub(&Keys::generate().public_key()), None)
            .await
            .unwrap_err()
            .starts_with("IDENTITY_READ_ONLY:"));
        hub.identity_remove(true).await.unwrap();
    }

    #[tokio::test]
    async fn encrypted_backup_restores_the_same_identity() {
        let (_dir, _relay, hub) = setup().await;
        let identity = hub.identity_create().await.unwrap();
        let backup = hub
            .identity_export_backup("test password".into())
            .await
            .unwrap();
        assert!(backup.starts_with("ncryptsec1"));
        hub.identity_remove(true).await.unwrap();
        let restored = hub
            .identity_import_encrypted(backup, "test password".into())
            .await
            .unwrap();
        assert_eq!(identity, restored);
        hub.identity_remove(true).await.unwrap();
    }

    #[tokio::test]
    async fn invalid_import_and_duplicate_create_are_rejected() {
        let (_dir, _relay, hub) = setup().await;
        assert!(hub
            .identity_import("garbage".into())
            .await
            .unwrap_err()
            .starts_with("INVALID_KEY:"));
        let identity = hub.identity_create().await.unwrap();
        assert!(hub
            .identity_create()
            .await
            .unwrap_err()
            .starts_with("IDENTITY_EXISTS:"));
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity));
        hub.identity_remove(true).await.unwrap();
    }

    #[tokio::test]
    async fn concurrent_creates_are_serialized() {
        let (_dir, _relay, hub) = setup().await;
        let (first, second) = tokio::join!(hub.identity_create(), hub.identity_create());
        let (identity, error) = match (first, second) {
            (Ok(identity), Err(error)) | (Err(error), Ok(identity)) => (identity, error),
            _ => panic!("Exactly one identity creation must succeed"),
        };
        assert!(error.starts_with("IDENTITY_EXISTS:"));
        assert_eq!(hub.identity_get().await.unwrap(), Some(identity));
        assert_eq!(
            hub.service().await.unwrap().identity(),
            hub.identity_get().await.unwrap().unwrap()
        );
        hub.identity_remove(true).await.unwrap();
    }

    #[tokio::test]
    async fn service_starts_lazily_for_a_stored_identity() {
        let (dir, relay, hub) = setup().await;
        let identity = hub.identity_create().await.unwrap();
        hub.stop_service().await;
        drop(hub);
        let hub = SocialHub::new_for_tests(dir.config(relay.url().await.to_string()));
        assert!(hub.service.lock().await.is_none());
        assert_eq!(
            hub.social_get().await.unwrap().unwrap().owner,
            identity.pubkey
        );
        assert!(hub.service.lock().await.is_some());
        hub.identity_remove(true).await.unwrap();
    }
}
