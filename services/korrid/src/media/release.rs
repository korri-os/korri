//! Releases and streams (ADR 0106, ADR 0123): the schema and admission rules
//! every source's items share, and the `release.resolve-stream` result. A
//! session adds its own rules (listening plays audio releases only).
use super::problem::SourceError;
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// An id or a title longer than this is an invalid output.
const MAX_TEXT_CHARS: usize = 2048;

#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Release {
    pub id: String,
    /// ADR 0093: audio or video.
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

pub(crate) fn text(value: &str, what: &str) -> Result<(), SourceError> {
    let count = value.chars().count();
    if count == 0 || count > MAX_TEXT_CHARS || value.chars().any(char::is_control) {
        return Err(SourceError::Failed(format!(
            "{what} must be 1 to {MAX_TEXT_CHARS} characters without control characters"
        )));
    }
    Ok(())
}

pub(crate) fn seconds(value: f64, what: &str) -> Result<(), SourceError> {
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
    /// The id and the format. Whether the release is audio is the
    /// session's rule.
    pub fn admit(&self) -> Result<(), SourceError> {
        text(&self.id, "release id")?;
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

/// `release.resolve-stream` result.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stream {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Headers the player sends with its request for the stream; a value may
    /// name the plugin's credentials as `{credential:<name>}` (ADR 0117).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[typeshare(serialized_as = "Option<HashMap<String, String>>")]
    pub headers: Option<std::collections::BTreeMap<String, String>>,
}

/// Admitted stream and its headers with the owner's credentials in place.
#[derive(Debug)]
pub struct Resolved {
    pub stream: Stream,
    pub headers: Option<std::collections::BTreeMap<String, String>>,
}

impl Stream {
    /// The player fetches the stream itself: a web address, and headers a
    /// request can carry.
    pub fn admit(&self) -> Result<(), SourceError> {
        web_address(&self.url)?;
        for (name, value) in self.headers.iter().flatten() {
            if reqwest::header::HeaderName::from_bytes(name.as_bytes()).is_err()
                || reqwest::header::HeaderValue::from_str(value).is_err()
            {
                return Err(SourceError::Failed("invalid stream header".into()));
            }
        }
        if let Some(content_type) = &self.content_type {
            text(content_type, "contentType")?;
        }
        Ok(())
    }
}
