//! Optional presentation defaults for one desktop process, not an access policy.
use std::ffi::OsString;

pub(crate) const BOOT_MARKER: &str = r#"
Object.defineProperty(window, "__NOSBLOX_SAFE_LAUNCH__", {
  value: true, writable: false, configurable: false
});
"#;

pub(crate) fn requested(args: impl IntoIterator<Item = OsString>) -> bool {
    args.into_iter()
        .skip(1) // The executable name is not an argument.
        .take_while(|arg| arg != "--")
        .any(|arg| arg == "--safe-launch")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_launch_requires_an_exact_explicit_process_argument() {
        let parse = |args: &[&str]| requested(args.iter().map(OsString::from));
        assert!(parse(&["nosblox-desktop", "--safe-launch"]));
        for args in [
            &["nosblox-desktop"][..],
            &["--safe-launch"][..],
            &["nosblox-desktop", "--safe-launch=true"][..],
            &["nosblox-desktop", "--SAFE-LAUNCH"][..],
            &["nosblox-desktop", "--", "--safe-launch"][..],
        ] {
            assert!(!parse(args));
        }
    }
}
