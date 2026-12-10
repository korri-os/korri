//! A plugin's secrets (ADR 0117): systemd credentials, encrypted on this
//! device, that the root plugin host keeps in
//! `/etc/credstore.encrypted/<plugin name>.<name>`. A person sets one with
//! `korri plugins credential set <PLUGIN_ID> <NAME> --credential-stdin`. A
//! service loads one with `LoadCredentialEncrypted=`. A JavaScript plugin
//! names one as `{credential:<name>}` in a request header, and korrid puts
//! the value there when it sends the request: plugin code never holds it.
//! korrid is not root, so it asks the plugin host over the admin socket.

use crate::plugin_admin::{
    PluginAdminRequest, PluginAdminResponse, PluginCredentialNamesRequest, PluginCredentialRequest,
    PluginCredentialSetRequest,
};
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::Arc,
};

/// The placeholder's opening: `{credential:<name>}` (ADR 0117).
const TOKEN: &str = "{credential:";
const REDACTED: &str = "<redacted>";
/// The most a value may be (the plugin host's bound).
const MAX_VALUE_BYTES: usize = 4096;
const MAX_MESSAGE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, thiserror::Error, Eq, PartialEq)]
pub enum PluginSecretError {
    #[error("plugin ID must be @namespace:name with lowercase names")]
    InvalidPluginId,
    #[error("a credential name is lowercase letters, digits and dashes, at most 64 bytes")]
    InvalidName,
    #[error("the credential cannot be empty")]
    Empty,
    #[error("the credential is too long")]
    TooLong,
    #[error("the credential has a line break or another control character, which a request header cannot carry")]
    Unsendable,
    #[error("credential {0} is not set; set it with korri plugins credential set")]
    Missing(String),
    #[error("{TOKEN}...}} has no closing }}")]
    Unclosed,
    #[error("the plugin host cannot reach its credentials")]
    Storage,
}

/// The credentials of one device: set, clear, list and read by name.
pub trait CredentialStore: Send + Sync {
    fn set(&self, plugin_id: &str, name: &str, value: &str) -> Result<(), PluginSecretError>;
    fn clear(&self, plugin_id: &str, name: &str) -> Result<(), PluginSecretError>;
    /// The names set for each plugin, by plugin id.
    fn names(
        &self,
        plugin_ids: &[String],
    ) -> Result<std::collections::BTreeMap<String, Vec<String>>, PluginSecretError>;
    fn value(&self, plugin_id: &str, name: &str) -> Result<Option<String>, PluginSecretError>;
}

pub type Credentials = Arc<dyn CredentialStore>;

/// The plugin host's credentials, through its admin socket. A device without
/// the plugin host has none, and setting one fails.
pub struct AdminCredentials {
    socket: Option<PathBuf>,
}

impl AdminCredentials {
    pub fn from_env() -> Credentials {
        Arc::new(Self {
            socket: std::env::var_os(crate::plugin_repositories::SOCKET_ENV).map(PathBuf::from),
        })
    }

    fn request(
        &self,
        request: &PluginAdminRequest,
    ) -> Result<PluginAdminResponse, PluginSecretError> {
        let socket = self.socket.as_ref().ok_or(PluginSecretError::Storage)?;
        let mut stream = std::os::unix::net::UnixStream::connect(socket)
            .map_err(|_| PluginSecretError::Storage)?;
        let timeout = Some(std::time::Duration::from_secs(30));
        stream
            .set_read_timeout(timeout)
            .map_err(|_| PluginSecretError::Storage)?;
        let bytes = serde_json::to_vec(request).map_err(|_| PluginSecretError::Storage)?;
        stream
            .write_all(&bytes)
            .map_err(|_| PluginSecretError::Storage)?;
        stream
            .shutdown(std::net::Shutdown::Write)
            .map_err(|_| PluginSecretError::Storage)?;
        let mut answer = Vec::new();
        stream
            .take(MAX_MESSAGE_BYTES)
            .read_to_end(&mut answer)
            .map_err(|_| PluginSecretError::Storage)?;
        match serde_json::from_slice(&answer).map_err(|_| PluginSecretError::Storage)? {
            PluginAdminResponse::Refused(failure) => {
                log::debug!("plugin credential refused: {}", failure.message);
                Err(PluginSecretError::Storage)
            }
            response => Ok(response),
        }
    }
}

impl CredentialStore for AdminCredentials {
    fn set(&self, plugin_id: &str, name: &str, value: &str) -> Result<(), PluginSecretError> {
        check(plugin_id, name)?;
        let value = value.trim();
        if value.is_empty() {
            return Err(PluginSecretError::Empty);
        }
        if value.len() > MAX_VALUE_BYTES {
            return Err(PluginSecretError::TooLong);
        }
        if value.chars().any(char::is_control) {
            return Err(PluginSecretError::Unsendable);
        }
        self.request(&PluginAdminRequest::CredentialSet(
            PluginCredentialSetRequest {
                plugin_id: plugin_id.into(),
                name: name.into(),
                value: value.into(),
            },
        ))
        .map(|_| ())
    }

    fn clear(&self, plugin_id: &str, name: &str) -> Result<(), PluginSecretError> {
        check(plugin_id, name)?;
        self.request(&PluginAdminRequest::CredentialClear(
            PluginCredentialRequest {
                plugin_id: plugin_id.into(),
                name: name.into(),
            },
        ))
        .map(|_| ())
    }

    fn names(
        &self,
        plugin_ids: &[String],
    ) -> Result<std::collections::BTreeMap<String, Vec<String>>, PluginSecretError> {
        for plugin_id in plugin_ids {
            check(plugin_id, "x")?;
        }
        if plugin_ids.is_empty() {
            return Ok(Default::default());
        }
        match self.request(&PluginAdminRequest::CredentialNames(
            PluginCredentialNamesRequest {
                plugin_ids: plugin_ids.to_vec(),
            },
        ))? {
            PluginAdminResponse::CredentialNames(names) => Ok(names.names),
            _ => Err(PluginSecretError::Storage),
        }
    }

    fn value(&self, plugin_id: &str, name: &str) -> Result<Option<String>, PluginSecretError> {
        check(plugin_id, name)?;
        match self.request(&PluginAdminRequest::CredentialValue(
            PluginCredentialRequest {
                plugin_id: plugin_id.into(),
                name: name.into(),
            },
        ))? {
            PluginAdminResponse::CredentialValue(value) => Ok(value.value),
            _ => Err(PluginSecretError::Storage),
        }
    }
}

/// `<name>` of `{credential:<name>}`: kebab-case, at most 64 bytes.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn check(plugin_id: &str, name: &str) -> Result<(), PluginSecretError> {
    let segment = |value: &str| crate::plugin::dev::is_segment(value);
    let valid_id = plugin_id
        .split_once(':')
        .is_some_and(|(namespace, plugin)| {
            namespace.strip_prefix('@').is_some_and(segment) && segment(plugin)
        });
    if !valid_id {
        return Err(PluginSecretError::InvalidPluginId);
    }
    if !valid_name(name) {
        return Err(PluginSecretError::InvalidName);
    }
    Ok(())
}

/// Whether a header value names a credential.
pub fn names_a_credential(value: &str) -> bool {
    value.contains(TOKEN)
}

/// `value` with each `{credential:<name>}` replaced by the plugin's
/// credential, and the values it took. A name that is not set fails.
pub fn substitute(
    value: &str,
    plugin_id: &str,
    store: &dyn CredentialStore,
) -> Result<(String, Vec<String>), PluginSecretError> {
    let mut output = String::with_capacity(value.len());
    let mut used = Vec::new();
    let mut rest = value;
    while let Some(start) = rest.find(TOKEN) {
        output.push_str(&rest[..start]);
        let after = &rest[start + TOKEN.len()..];
        let end = after.find('}').ok_or(PluginSecretError::Unclosed)?;
        let name = &after[..end];
        if !valid_name(name) {
            return Err(PluginSecretError::InvalidName);
        }
        let secret = store
            .value(plugin_id, name)?
            .ok_or_else(|| PluginSecretError::Missing(name.to_owned()))?;
        if secret.chars().any(char::is_control) {
            return Err(PluginSecretError::Unsendable);
        }
        output.push_str(&secret);
        used.push(secret);
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    Ok((output, used))
}

/// The headers of one request that hold a plugin's credentials, already in
/// place, and the host they go to. It has no `Debug` and no accessor for a
/// value. It gives the headers for a hop to that host, says whether a text
/// repeats a value, and takes the values out of a text.
#[derive(Clone)]
pub(crate) struct PluginCredential {
    host: String,
    headers: Vec<(String, String)>,
    secrets: Vec<String>,
}

impl PluginCredential {
    /// Puts the plugin's credentials in the headers of one request to `url`
    /// that name them. `None` when no header names one.
    pub(crate) fn for_request(
        url: &url::Url,
        headers: &mut Vec<(String, String)>,
        plugin_id: &str,
        store: &dyn CredentialStore,
    ) -> Result<Option<Self>, PluginSecretError> {
        let mut secret_headers = Vec::new();
        let mut secrets = Vec::new();
        let mut plain = Vec::new();
        for (name, value) in headers.drain(..) {
            if names_a_credential(&value) {
                let (value, used) = substitute(&value, plugin_id, store)?;
                secrets.extend(used);
                secret_headers.push((name, value));
            } else {
                plain.push((name, value));
            }
        }
        *headers = plain;
        if secret_headers.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            host: url.host_str().unwrap_or_default().to_owned(),
            headers: secret_headers,
            secrets,
        }))
    }

    /// The headers, for a hop to the request's own host over HTTPS. A
    /// credential never leaves in clear text and never goes to another host
    /// after a redirect.
    pub(crate) fn headers_for(&self, url: &url::Url) -> Option<&[(String, String)]> {
        (url.scheme() == "https" && self.is_for(url)).then_some(self.headers.as_slice())
    }

    /// As `headers_for`, for a test's loopback server that speaks plain HTTP.
    #[cfg(test)]
    pub(crate) fn headers_over_test_http(&self, url: &url::Url) -> Option<&[(String, String)]> {
        self.is_for(url).then_some(self.headers.as_slice())
    }

    fn is_for(&self, url: &url::Url) -> bool {
        url.host_str() == Some(self.host.as_str())
    }

    /// Whether `text` holds one of the values: as it is, with JSON string
    /// escapes decoded, or percent-decoded once (ADR 0034: never "in a
    /// response"). Any other encoding, such as base64, is not compared.
    pub(crate) fn appears_in(&self, text: &str) -> bool {
        let holds = |text: &str| {
            self.secrets
                .iter()
                .any(|value| text.contains(value.as_str()))
        };
        let percent = |text: &str| text.contains('%') && holds(&percent_decoded(text));
        if holds(text) || percent(text) {
            return true;
        }
        if !text.contains('\\') {
            return false;
        }
        let unescaped = json_unescaped(text);
        holds(&unescaped) || percent(&unescaped)
    }

    /// `text` without the values, for a failure text or a log line built from
    /// something a site or a plugin wrote. A text that holds a value only in
    /// an escaped form is not shown at all.
    pub(crate) fn redact(&self, text: &str) -> String {
        let mut out = text.to_owned();
        let mut secrets = self.secrets.clone();
        secrets.sort_by_key(|value| std::cmp::Reverse(value.len()));
        for value in &secrets {
            out = out.replace(value.as_str(), REDACTED);
        }
        if self.appears_in(&out) {
            REDACTED.to_owned()
        } else {
            out
        }
    }
}

/// A store for tests: values by `(plugin id, name)`.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct MemoryCredentials(
    pub std::sync::Mutex<std::collections::BTreeMap<(String, String), String>>,
);

#[cfg(test)]
impl MemoryCredentials {
    pub(crate) fn with(entries: &[(&str, &str, &str)]) -> Credentials {
        let store = Self::default();
        for (plugin, name, value) in entries {
            store
                .0
                .lock()
                .unwrap()
                .insert(((*plugin).into(), (*name).into()), (*value).into());
        }
        Arc::new(store)
    }
}

#[cfg(test)]
impl CredentialStore for MemoryCredentials {
    fn set(&self, plugin_id: &str, name: &str, value: &str) -> Result<(), PluginSecretError> {
        check(plugin_id, name)?;
        self.0
            .lock()
            .unwrap()
            .insert((plugin_id.into(), name.into()), value.trim().into());
        Ok(())
    }
    fn clear(&self, plugin_id: &str, name: &str) -> Result<(), PluginSecretError> {
        self.0
            .lock()
            .unwrap()
            .remove(&(plugin_id.into(), name.into()));
        Ok(())
    }
    fn names(
        &self,
        plugin_ids: &[String],
    ) -> Result<std::collections::BTreeMap<String, Vec<String>>, PluginSecretError> {
        let values = self.0.lock().unwrap();
        Ok(plugin_ids
            .iter()
            .map(|id| {
                let names = values
                    .keys()
                    .filter(|(plugin, _)| plugin == id)
                    .map(|(_, name)| name.clone())
                    .collect();
                (id.clone(), names)
            })
            .collect())
    }
    fn value(&self, plugin_id: &str, name: &str) -> Result<Option<String>, PluginSecretError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(&(plugin_id.into(), name.into()))
            .cloned())
    }
}

/// `text` with JSON string escapes decoded wherever they stand: `\"`, `\\`,
/// `\/`, `\b`, `\f`, `\n`, `\r`, `\t` and `\uXXXX`, with surrogate pairs
/// joined. In a JSON text a backslash stands only inside a string and always
/// starts an escape, so every string value and every object key comes out
/// exactly as `JSON.parse` gives it, at any depth and without a parse: a body
/// korrid's own parser would refuse, or JSON inside another text, is decoded
/// too. One pass over the text.
fn json_unescaped(text: &str) -> String {
    fn code_unit(rest: &str) -> Option<u32> {
        let digits = rest.get(..4)?;
        digits
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
            .then(|| u32::from_str_radix(digits, 16).ok())
            .flatten()
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let Some(escape) = rest.chars().next() else {
            out.push('\\');
            break;
        };
        let simple = match escape {
            '"' | '\\' | '/' => Some(escape),
            'b' => Some('\u{8}'),
            'f' => Some('\u{c}'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            _ => None,
        };
        if let Some(decoded) = simple {
            out.push(decoded);
            rest = &rest[1..];
        } else if let Some(unit) = escape.eq(&'u').then(|| code_unit(&rest[1..])).flatten() {
            rest = &rest[5..];
            // A high surrogate and the low one that follows are one character.
            let low = (0xd800..0xdc00)
                .contains(&unit)
                .then(|| rest.strip_prefix("\\u").and_then(code_unit))
                .flatten()
                .filter(|low| (0xdc00..0xe000).contains(low));
            let scalar = match low {
                Some(low) => {
                    rest = &rest[6..];
                    0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00)
                }
                None => unit,
            };
            out.push(char::from_u32(scalar).unwrap_or(char::REPLACEMENT_CHARACTER));
        } else {
            // Not a JSON escape: the backslash is itself.
            out.push('\\');
        }
    }
    out.push_str(rest);
    out
}

/// `text` with `%XX` decoded wherever it stands, once. Bytes that are not
/// UTF-8 afterwards become the replacement character.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let decoded = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        match decoded {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placeholder_takes_the_plugins_own_credential_and_names_a_missing_one() {
        let store = MemoryCredentials::with(&[("@korri:steamgriddb", "api-key", "k3y")]);
        let (value, used) =
            substitute("Bearer {credential:api-key}", "@korri:steamgriddb", &*store).unwrap();
        assert_eq!(value, "Bearer k3y");
        assert_eq!(used, ["k3y"]);
        // Another plugin's credential is not this plugin's.
        assert_eq!(
            substitute("{credential:api-key}", "@korri:other", &*store).unwrap_err(),
            PluginSecretError::Missing("api-key".into())
        );
        assert_eq!(
            substitute("{credential:api-key", "@korri:steamgriddb", &*store).unwrap_err(),
            PluginSecretError::Unclosed
        );
        assert_eq!(
            substitute("{credential:Api}", "@korri:steamgriddb", &*store).unwrap_err(),
            PluginSecretError::InvalidName
        );
    }

    #[test]
    fn a_request_carries_its_credential_headers_to_its_own_host_over_https_only() {
        let store = MemoryCredentials::with(&[("@korri:steamgriddb", "api-key", "k3y")]);
        let url = url::Url::parse("https://www.steamgriddb.com/api").unwrap();
        let mut headers = vec![
            (
                "authorization".to_owned(),
                "Bearer {credential:api-key}".to_owned(),
            ),
            ("accept".to_owned(), "application/json".to_owned()),
        ];
        let credential =
            PluginCredential::for_request(&url, &mut headers, "@korri:steamgriddb", &*store)
                .unwrap()
                .unwrap();
        assert_eq!(
            headers,
            [("accept".to_owned(), "application/json".to_owned())]
        );
        assert_eq!(
            credential.headers_for(&url).unwrap(),
            [("authorization".to_owned(), "Bearer k3y".to_owned())]
        );
        for other in [
            "http://www.steamgriddb.com/api",
            "https://cdn2.steamgriddb.com/x",
        ] {
            assert!(credential
                .headers_for(&url::Url::parse(other).unwrap())
                .is_none());
        }
        assert!(credential.appears_in("{\"token\":\"k\\u0033y\"}"));
        assert!(credential.appears_in("x=k%33y"));
        assert_eq!(credential.redact("bad k3y"), "bad <redacted>");
        let mut plain = vec![("accept".to_owned(), "x".to_owned())];
        assert!(
            PluginCredential::for_request(&url, &mut plain, "@korri:steamgriddb", &*store)
                .unwrap()
                .is_none()
        );
    }
}
