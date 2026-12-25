//! Errors specific to the CoreDevice services.

use thiserror::Error;

/// Failures specific to talking to the device's CoreDevice services.
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum CoreDeviceError {
    /// The device returned an error envelope instead of the expected output
    /// (typically a populated `CoreDevice.error` in the response). The string is
    /// the device's own error detail.
    #[error("device returned an error: {0}")]
    DeviceError(String),

    /// A field the response was required to contain was absent.
    #[error("device response missing required field `{0}`")]
    MissingField(&'static str),

    /// A field was present but had a type or shape we couldn't interpret.
    #[error("device response field `{0}` had an unexpected type or shape")]
    MalformedField(&'static str),

    /// An AVConference media negotiation blob (offer/answer) failed to encode or
    /// decode.
    #[error("media negotiation blob error: {0}")]
    Negotiation(String),

    /// A touchscreen report contained more contacts than the device supports.
    #[error("touchscreen report has {0} contacts; at most 5 are supported")]
    TooManyTouchscreenContacts(usize),

    /// A touchscreen contact identity was outside the supported range.
    #[error("touchscreen contact identity {0} is outside 0..5")]
    InvalidTouchscreenContactIdentity(u8),

    /// A touchscreen report used the same contact identity more than once.
    #[error("touchscreen contact identity {0} is duplicated")]
    DuplicateTouchscreenContactIdentity(u8),

    /// A multi-touch tap was requested without any contact positions.
    #[error("multi-touch tap requires at least one contact")]
    NoTouchscreenContacts,

    /// A caller-supplied argument was outside the range the device accepts.
    #[error("invalid argument: {0}")]
    InvalidArgument(&'static str),
}

impl CoreDeviceError {
    /// The device's error in its own words: its domain, its number, and what is said in the
    /// archive that comes with it. All of it as it came when nothing of that is found.
    pub fn told(e: &plist::Value) -> Self {
        let Some(d) = e.as_dictionary() else { return Self::DeviceError(format!("{e:?}")) };
        let mut said = Vec::new();
        for v in d.values() {
            let archive = match v {
                plist::Value::String(s) => { said.push(s.clone()); continue }
                plist::Value::Integer(i) => { said.push(i.to_string()); continue }
                plist::Value::Data(b) => plist::from_bytes::<plist::Value>(b).ok(),
                _ => None,
            };
            let Some(all) = archive.as_ref().and_then(|a| a.as_dictionary()).and_then(|a| a.get("$objects")).and_then(|a| a.as_array()) else { continue };
            for o in all {
                match o {
                    plist::Value::String(s) if !s.starts_with("NS") && !s.starts_with('$') => said.push(s.clone()),
                    // What is behind it, when there is something.
                    plist::Value::Dictionary(d) => said.extend(d.get("NSCode").and_then(|c| c.as_signed_integer()).map(|c| c.to_string())),
                    _ => {}
                }
            }
        }
        Self::DeviceError(if said.is_empty() { format!("{e:?}") } else { said.join(", ") })
    }

    pub fn sub_code(&self) -> i32 {
        match self {
            Self::DeviceError(_) => 1,
            Self::MissingField(_) => 2,
            Self::MalformedField(_) => 3,
            Self::Negotiation(_) => 4,
            Self::TooManyTouchscreenContacts(_) => 5,
            Self::InvalidTouchscreenContactIdentity(_) => 6,
            Self::DuplicateTouchscreenContactIdentity(_) => 7,
            Self::NoTouchscreenContacts => 8,
            Self::InvalidArgument(_) => 9,
        }
    }
}
