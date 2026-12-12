use std::{fmt, io};

#[derive(Debug)]
pub enum Error {
    Cancelled,
    Message(String),
}
pub type Result<T> = std::result::Result<T, Error>;

pub fn fail<T>(m: impl Into<String>) -> Result<T> {
    Err(Error::Message(m.into()))
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("cancelled"),
            Self::Message(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for Error {}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Message(e.to_string())
    }
}
impl From<ureq::Error> for Error {
    fn from(e: ureq::Error) -> Self {
        Self::Message(format!("network: {e}"))
    }
}
