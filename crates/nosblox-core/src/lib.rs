pub mod approval;
pub mod cache;
pub mod catalog;
pub mod components;
pub mod curator;
pub mod deploy;
pub mod detect;
pub mod hub;
pub mod inspect;
mod inspect_archive;
mod inspect_jvm;
mod inspect_macho;
mod inspect_pe;
pub mod ports;
pub mod reports;
pub mod setup;
pub mod signature;
pub mod supervisor;
pub mod trust;
pub mod userfiles;
pub mod util;

#[derive(Debug)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Self::new("IO", value.to_string())
    }
}
impl From<serde_json::Error> for Error {
    fn from(value: serde_json::Error) -> Self {
        Self::new("INVALID_JSON", value.to_string())
    }
}
pub type Result<T> = std::result::Result<T, Error>;
