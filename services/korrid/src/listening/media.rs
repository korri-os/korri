//! Release schema and admission rules shared by tracks and episodes.
use typeshare::typeshare;
use serde::{Deserialize,Serialize};
use super::problem::SourceError;

/// An id or a title longer than this is an invalid output.
const MAX_TEXT_CHARS: usize = 2048;

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Release {
    pub id: String,
    /// ADR 0093: audio or video. Slice 1 plays audio only, so it is `true`.
    #[typeshare(serialized_as = "ListeningAudioWire")]
    pub audio: bool,
    pub format: ReleaseFormat,
}

/// ADR 0106: `{ "known": "<MIME>" }`, or `"atFetch"` when the format is
/// chosen when the stream resolves.
#[typeshare(serialized_as = "ListeningReleaseFormatWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum ReleaseFormat {
    Known(String),
    AtFetch,
}

pub(super) fn text(value: &str, what: &str) -> Result<(), SourceError> {
    let count = value.chars().count();
    if count == 0 || count > MAX_TEXT_CHARS || value.chars().any(char::is_control) {
        return Err(SourceError::Failed(format!(
            "{what} must be 1 to {MAX_TEXT_CHARS} characters without control characters"
        )));
    }
    Ok(())
}

pub(super) fn seconds(value: f64, what: &str) -> Result<(), SourceError> {
    if !value.is_finite() || value < 0.0 {
        return Err(SourceError::Failed(format!(
            "{what} must be a non-negative number"
        )));
    }
    Ok(())
}

/// An `http(s)` address without credentials, as a provider's are.
pub(crate) fn web_address(value: &str) -> Result<url::Url, SourceError> {
    let url = url::Url::parse(value).map_err(|_| SourceError::Failed("invalid address".into()))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host().is_none()
    {
        return Err(SourceError::Failed(
            "an address must be http(s) without credentials".into(),
        ));
    }
    text(value, "an address")?;
    Ok(url)
}

impl Release {
    pub fn admit(&self) -> Result<(), SourceError> {
        text(&self.id, "release id")?;
        if !self.audio {
            return Err(SourceError::Failed(
                "slice 1 takes audio releases only".into(),
            ));
        }
        if let ReleaseFormat::Known(mime) = &self.format {
            let valid = mime.split_once('/').is_some_and(|(kind, subtype)| {
                !kind.is_empty() && !subtype.is_empty() && !mime.contains(char::is_whitespace)
            });
            if !valid {
                return Err(SourceError::Failed(
                    "format.known must be a MIME type".into(),
                ));
            }
        }
        Ok(())
    }
}

