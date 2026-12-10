//! Async reqwest transport. Bytes are streamed to disk and hashed, never buffered
//! as a complete artifact. Every hop pins a checked DNS answer; proxies are off.
use super::{policy, space, Failure};
use crate::plugin::ArtifactFile;
use reqwest::{header, redirect::Policy, Client, Response, StatusCode};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    net::{IpAddr, SocketAddr},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use url::Url;

#[derive(Clone)]
pub(crate) struct DownloadEngine {
    stall_window: Duration,
    retry_delay: Duration,
    addresses: policy::AddressPolicy,
    /// ADR 0113: a turn's text body may go as `application/json` when the
    /// handler names it. Listening turns only; acquisition keeps text/plain.
    listening_turns: bool,
    /// ADR 0121: a turn's text body may go as `application/json`. Listening
    /// and AI turns imply it.
    json_posts: bool,
    /// ADR 0121: an AI turn's POST carries attached files and tool results,
    /// so it has its own limit (`turns::LARGE_POST_BYTES`), as listening does.
    ai_turns: bool,
    /// The largest turn response body. Acquisition: `MAX_TEXT_BYTES`.
    max_text_bytes: u64,
    /// ADR 0092 (#556): game and artifact downloads yield to play.
    pub(super) gate: super::play::Gate,
    /// Test-only file system space, so the free-space floor can be reached.
    #[cfg(test)]
    space: Option<space::Probe>,
    /// Test-only DNS answers, so declared DNS names reach a loopback server.
    #[cfg(test)]
    names: std::collections::BTreeMap<String, IpAddr>,
    /// Test-only: keep the shipped rule for a plugin's secret (HTTPS only)
    /// while the loopback server speaks plain HTTP.
    #[cfg(test)]
    secrets_need_https: bool,
}
impl Default for DownloadEngine {
    fn default() -> Self {
        Self {
            stall_window: Duration::from_secs(60),
            retry_delay: Duration::from_secs(2),
            addresses: policy::AddressPolicy::Public,
            listening_turns: false,
            json_posts: false,
            ai_turns: false,
            max_text_bytes: MAX_TEXT_BYTES,
            gate: Default::default(),
            #[cfg(test)]
            space: None,
            #[cfg(test)]
            names: Default::default(),
            #[cfg(test)]
            secrets_need_https: true,
        }
    }
}

/// The User-Agent of every acquisition request and redirect hop. Cloudflare-
/// fronted sites (coolrom.com) answer 403 to a request without one. It names
/// Korri and does not imitate a browser. A provider turn may set its own.
pub(super) const USER_AGENT: &str = concat!("Korri/", env!("CARGO_PKG_VERSION"));
/// The whole time one artwork image download may take (ADR 0032).
const IMAGE_TIMEOUT: Duration = Duration::from_secs(10);
/// Body text one provider turn response may carry (ADR 0016).
pub(super) const MAX_TEXT_BYTES: u64 = 512 * 1024;

/// The body of a POST and the Content-Type korrid sends with it. korrid owns
/// that header: a provider turn cannot set another one.
#[derive(Clone, Copy)]
pub(super) struct PostBody<'a> {
    pub content_type: &'static str,
    pub text: &'a str,
}

/// The Content-Type of a form POST (ADR 0030, ADR 0016 amendment).
pub(super) const FORM_CONTENT_TYPE: &str = "application/x-www-form-urlencoded";
/// The Content-Type of a raw text POST (ADR 0016, IGDB amendment).
pub(super) const TEXT_CONTENT_TYPE: &str = "text/plain; charset=utf-8";
/// The Content-Type of a JSON text body, in listening turns (ADR 0113).
pub(super) const JSON_CONTENT_TYPE: &str = "application/json";

impl<'a> PostBody<'a> {
    pub(super) fn form(text: &'a str) -> Self {
        Self {
            content_type: FORM_CONTENT_TYPE,
            text,
        }
    }
}

/// A GET or POST a provider asked for, after turn admission.
pub(super) struct TextRequest<'a> {
    pub url: Url,
    pub headers: &'a [(String, String)],
    pub timeout: Option<Duration>,
    pub body: Option<PostBody<'a>>,
    /// The owning plugin's secret (ADR 0034). korrid adds it on each hop to
    /// the secret's own host, and on no other.
    pub credential: Option<&'a crate::plugin_secrets::PluginCredential>,
}

/// The game download a `FinalDownload` names (ADR 0030 Change 2). With a
/// form it is a POST of that `application/x-www-form-urlencoded` body;
/// without one it is a GET.
pub(super) struct GameRequest {
    pub url: String,
    pub form: Option<String>,
}
impl GameRequest {
    #[cfg(test)]
    pub(super) fn get(url: String) -> Self {
        Self { url, form: None }
    }
}

/// Which requests of one chain carry the secret as a header: a request that
/// is HTTPS to the secret's own host, and none after the first request that
/// is not. So a chain that starts elsewhere never carries it, and a chain
/// that leaves the host never carries it again, also when it comes back.
pub(super) struct SecretCarry<'a> {
    engine: &'a DownloadEngine,
    credential: Option<&'a crate::plugin_secrets::PluginCredential>,
}

impl SecretCarry<'_> {
    pub(super) fn header_for(&mut self, url: &Url) -> Option<header::HeaderValue> {
        let header = self
            .credential
            .and_then(|credential| self.engine.secret_header(credential, url));
        if header.is_none() {
            self.credential = None;
        }
        header
    }
}

/// Why korrid holds no token for a plugin's client pair.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum TokenFailure {
    /// The token host refused the client ID and secret (400, 401 or 403), or
    /// the token address is not HTTPS.
    Refused,
    /// DNS, connect, timeout, a redirect, an undeclared host, a large answer.
    Transport(Failure),
    /// Another status, or an answer that holds no Bearer token.
    Invalid(String),
}

impl From<Failure> for TokenFailure {
    fn from(failure: Failure) -> Self {
        Self::Transport(failure)
    }
}

/// The most text korrid reads from a token answer.
const MAX_TOKEN_ANSWER_BYTES: u64 = 64 * 1024;
/// The whole time one token exchange may take.
const TOKEN_TIMEOUT: Duration = Duration::from_secs(30);

/// Why a chain of requests gave no response.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum ChainFailure {
    Transport(Failure),
    /// A redirect's address held the plugin's secret, as it is or
    /// percent-encoded. korrid did not send a request there, to that host or
    /// to any other. `host` is the host that sent the redirect, never the
    /// value.
    SecretInRedirect {
        host: String,
    },
}

impl From<Failure> for ChainFailure {
    fn from(failure: Failure) -> Self {
        Self::Transport(failure)
    }
}

impl ChainFailure {
    /// For a download whose failures are the closed transport vocabulary.
    fn transport(self) -> Failure {
        match self {
            Self::Transport(failure) => failure,
            Self::SecretInRedirect { .. } => Failure::Redirect,
        }
    }
}

/// A text response: final URL, lower-cased headers (repeats joined with ", ").
pub(super) struct TextResponse {
    /// The answering hop carried the plugin's secret.
    pub credential_sent: bool,
    pub status: u16,
    pub url: String,
    pub headers: std::collections::BTreeMap<String, String>,
    pub text: String,
}

/// A complete downloaded game in its private staging directory. Dropping it
/// removes the file once the install has used it.
pub(super) struct DownloadedGame {
    pub path: PathBuf,
    #[cfg_attr(not(test), allow(dead_code))] // Tests check the byte count.
    pub bytes: u64,
    /// The first bytes, up to 512: native byte evidence or transport archive.
    pub lead: Vec<u8>,
}
impl Drop for DownloadedGame {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Prefix of every game staging file; startup removes leftovers by it.
pub(super) const STAGING_PREFIX: &str = ".acquire-";
/// The HTTP validator of staged game bytes (RFC 9110 section 8.8): a strong
/// entity tag, else the last-modified date. `If-Range` sends it back, so a
/// server continues only the same file. A weak tag cannot (section 13.1.5).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Validator {
    ETag(String),
    LastModified(String),
}
impl Validator {
    fn of(headers: &header::HeaderMap) -> Option<Self> {
        let text = |name| {
            headers
                .get(name)
                .and_then(|value: &header::HeaderValue| value.to_str().ok())
                .map(str::to_owned)
        };
        text(header::ETAG)
            .filter(|tag| !tag.starts_with("W/"))
            .map(Self::ETag)
            .or_else(|| text(header::LAST_MODIFIED).map(Self::LastModified))
    }
    fn value(&self) -> &str {
        match self {
            Self::ETag(value) | Self::LastModified(value) => value,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Progress {
    pub done: u64,
    pub total: Option<u64>,
    pub rate: Option<f64>,
    /// How the download yields to play now (#556).
    pub pace: Option<super::InstallYield>,
}

/// Whether a response's bytes can be continued later with `Range`: the
/// server answered a range, or says it serves them.
fn ranges_served(response: &Response) -> bool {
    response.status() == StatusCode::PARTIAL_CONTENT
        || response
            .headers()
            .get(header::ACCEPT_RANGES)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.eq_ignore_ascii_case("bytes"))
}

/// How many times one download asks again after a pause for play broke its
/// connection.
const PAUSE_RESUMES: u32 = 10;

impl DownloadEngine {
    /// ADR 0113: listening turns of a `@dev` plugin reach its declared DNS
    /// names on private and tailnet addresses too; never loopback, never an
    /// IP literal (turn admission takes declared DNS names only).
    pub(crate) fn for_private_network() -> Self {
        Self {
            addresses: policy::AddressPolicy::PrivateNetwork,
            ..Self::default()
        }
    }

    /// ADR 0113: listening turns may send a text body as `application/json`
    /// (ossicle's `POST /rpc` takes nothing else).
    pub(crate) fn with_listening_turns(mut self) -> Self {
        self.listening_turns = true;
        self.json_posts = true;
        self
    }

    /// ADR 0121: an AI provider's turn sends its question as JSON (Chat
    /// Completions takes nothing else), up to 1 MiB: the question carries
    /// attached files and tool results. Every other plugin POST keeps 8,192.
    pub(crate) fn with_ai_turns(mut self) -> Self {
        self.json_posts = true;
        self.ai_turns = true;
        self
    }

    pub(super) fn ai_turns(&self) -> bool {
        self.ai_turns
    }

    pub(super) fn json_posts(&self) -> bool {
        self.json_posts
    }

    /// ADR 0113: a listening turn's response may be as large as a handler
    /// input (a feed's episodes: 720 KB for 500 on aka, about 2.2 MB for
    /// 1,500). Acquisition keeps `MAX_TEXT_BYTES`.
    pub(crate) fn with_text_limit(mut self, bytes: u64) -> Self {
        self.max_text_bytes = bytes;
        self
    }

    pub(super) fn listening_turns(&self) -> bool {
        self.listening_turns
    }

    #[cfg(test)]
    pub(crate) fn for_test(stall_window: Duration) -> Self {
        Self {
            stall_window,
            retry_delay: Duration::from_millis(1),
            addresses: policy::AddressPolicy::AllowLoopback,
            listening_turns: false,
            json_posts: false,
            ai_turns: false,
            max_text_bytes: MAX_TEXT_BYTES,
            gate: Default::default(),
            space: None,
            names: Default::default(),
            secrets_need_https: false,
        }
    }

    /// A test engine that treats a plugin's secret as shipped korrid does:
    /// it goes over HTTPS or not at all.
    #[cfg(test)]
    pub(super) fn with_secrets_over_https_only(mut self) -> Self {
        self.secrets_need_https = true;
        self
    }

    /// The secret as a header along one chain of requests (`SecretCarry`).
    pub(super) fn secret_carry<'a>(
        &'a self,
        credential: Option<&'a crate::plugin_secrets::PluginCredential>,
    ) -> SecretCarry<'a> {
        SecretCarry {
            engine: self,
            credential,
        }
    }

    /// Whether a request to `url` gets the plugin's credential, with or
    /// without a token held yet: the rule of `secret_header`.
    pub(super) fn secret_applies(
        &self,
        credential: &crate::plugin_secrets::PluginCredential,
        url: &Url,
    ) -> bool {
        #[cfg(test)]
        if !self.secrets_need_https && !self.addresses.requires_https() {
            return credential.applies_to_over_test_http(url);
        }
        credential.applies_to(url)
    }

    /// Get a token for a plugin's client pair when korrid holds none (ADR
    /// 0034 amendment): one OAuth2 client-credentials POST to the plugin's
    /// declared token address, with the client ID and secret in the form
    /// body, never in the address. HTTPS, a declared host, a public address,
    /// no redirect. A Bearer secret, or a token held already, needs nothing.
    pub(super) async fn ensure_token(
        &self,
        credential: &crate::plugin_secrets::PluginCredential,
        hosts: &[String],
    ) -> Result<(), TokenFailure> {
        let Some(request) = credential.token_request() else {
            return Ok(());
        };
        #[cfg(test)]
        let needs_https = self.secrets_need_https || self.addresses.requires_https();
        #[cfg(not(test))]
        let needs_https = true;
        if needs_https && request.url.scheme() != "https" {
            return Err(TokenFailure::Refused);
        }
        policy::declared(&request.url, policy::Hosts::Only(hosts))?;
        let work = async {
            let client = self.client(&request.url).await?;
            let mut response = client
                .post(request.url.clone())
                .header(header::CONTENT_TYPE, FORM_CONTENT_TYPE)
                .header(header::ACCEPT, "application/json")
                .header(header::ACCEPT_ENCODING, "identity")
                .body(request.form)
                .send()
                .await
                .map_err(transfer)?;
            let status = response.status();
            if status.is_redirection() {
                return Err(Failure::Redirect.into());
            }
            if matches!(status.as_u16(), 400 | 401 | 403) {
                return Err(TokenFailure::Refused);
            }
            if !status.is_success() {
                return Err(TokenFailure::Invalid(format!(
                    "the token host answered HTTP {}",
                    status.as_u16()
                )));
            }
            if response
                .content_length()
                .is_some_and(|length| length > MAX_TOKEN_ANSWER_BYTES)
            {
                return Err(Failure::TooLarge.into());
            }
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(transfer)? {
                if body.len() as u64 + chunk.len() as u64 > MAX_TOKEN_ANSWER_BYTES {
                    return Err(Failure::TooLarge.into());
                }
                body.extend_from_slice(&chunk);
            }
            Ok::<_, TokenFailure>(body)
        };
        let body = tokio::time::timeout(TOKEN_TIMEOUT, work)
            .await
            .map_err(|_| TokenFailure::Transport(Failure::Stalled))??;
        // RFC 6749, section 5.1: `access_token`, `token_type`, and
        // `expires_in` in seconds when the host gives it.
        #[derive(serde::Deserialize)]
        struct Answer {
            access_token: String,
            token_type: String,
            #[serde(default)]
            expires_in: Option<u64>,
        }
        let invalid = || TokenFailure::Invalid("the token answer holds no Bearer token".into());
        let answer: Answer = serde_json::from_slice(&body).map_err(|_| invalid())?;
        if !answer.token_type.eq_ignore_ascii_case("bearer") {
            return Err(invalid());
        }
        credential
            .keep_token(&answer.access_token, answer.expires_in)
            .map_err(|_| invalid())
    }

    /// The header that carries a plugin's secret on a request to `url`, when
    /// that request may carry it: HTTPS to the secret's own host (ADR 0034).
    /// A secret never leaves in clear text. Only a test's loopback server
    /// gets it over plain HTTP, as it gets an artwork image over plain HTTP.
    pub(super) fn secret_header(
        &self,
        credential: &crate::plugin_secrets::PluginCredential,
        url: &Url,
    ) -> Option<header::HeaderValue> {
        #[cfg(test)]
        if !self.secrets_need_https && !self.addresses.requires_https() {
            return credential.authorization_over_test_http(url);
        }
        credential.authorization(url)
    }

    #[cfg(test)]
    pub(super) fn with_space(mut self, probe: space::Probe) -> Self {
        self.space = Some(probe);
        self
    }

    fn space(&self) -> Option<space::Probe> {
        #[cfg(test)]
        return self.space.clone();
        #[cfg(not(test))]
        None
    }

    #[cfg(test)]
    pub(crate) fn with_name(mut self, name: &str, ip: IpAddr) -> Self {
        self.names.insert(name.into(), ip);
        self
    }

    async fn client(&self, url: &Url) -> Result<Client, Failure> {
        policy::validate(url, self.addresses)?;
        let host = url
            .host_str()
            .ok_or(Failure::UnsafeUrl)?
            .trim_matches(['[', ']']);
        let port = url.port_or_known_default().ok_or(Failure::UnsafeUrl)?;
        #[cfg(test)]
        let named = self.names.get(host).copied();
        #[cfg(not(test))]
        let named: Option<IpAddr> = None;
        let addresses: Vec<SocketAddr> = if let Some(ip) = named.or_else(|| host.parse().ok()) {
            vec![SocketAddr::new(ip, port)]
        } else {
            tokio::time::timeout(
                Duration::from_secs(30),
                tokio::net::lookup_host((host, port)),
            )
            .await
            .map_err(|_| Failure::Network)?
            .map_err(|_| Failure::Network)?
            .collect()
        };
        if addresses.is_empty() {
            return Err(Failure::Network);
        }
        let addresses = self.addresses.admit(addresses)?;
        Client::builder()
            .user_agent(USER_AGENT)
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(self.stall_window)
            .resolve_to_addrs(host, &addresses)
            .build()
            .map_err(|_| Failure::Network)
    }

    async fn response(&self, value: &str, offset: u64) -> Result<Response, Failure> {
        let url = Url::parse(value).map_err(|_| Failure::UnsafeUrl)?;
        self.send(url, policy::Hosts::Any, None, None, |request| {
            if offset > 0 {
                request.header(header::RANGE, format!("bytes={offset}-"))
            } else {
                request
            }
        })
        .await
        .map(|(_, response, _)| response)
        .map_err(ChainFailure::transport)
    }

    /// One GET, or one POST for a provider turn or game download, with manual
    /// redirects. Every hop passes the SSRF policy and, for provider traffic,
    /// the owning plugin's declared hosts. After a POST, 301, 302 and 303
    /// continue as a GET with no body and 307 and 308 repeat the POST, as
    /// browsers do (RFC 9110 section 15.4). A plugin's secret is added again
    /// on each hop, and only on a hop to the secret's own host (ADR 0034,
    /// `SecretCarry`). A redirect whose address holds the secret is not
    /// followed. The last value says whether the answering hop carried it.
    async fn send(
        &self,
        mut url: Url,
        hosts: policy::Hosts<'_>,
        mut body: Option<PostBody<'_>>,
        credential: Option<&crate::plugin_secrets::PluginCredential>,
        configure: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    ) -> Result<(Url, Response, bool), ChainFailure> {
        policy::declared(&url, hosts)?;
        let mut carry = self.secret_carry(credential);
        for hops in 0..=5 {
            let client = self.client(&url).await?;
            let request = match body {
                Some(body) => client
                    .post(url.clone())
                    .header(header::CONTENT_TYPE, body.content_type)
                    .body(body.text.to_owned()),
                None => client.get(url.clone()),
            };
            let mut request = configure(request.header(header::ACCEPT_ENCODING, "identity"));
            let authorization = carry.header_for(&url);
            let credential_sent = authorization.is_some();
            if let Some(authorization) = authorization {
                request = request.header(header::AUTHORIZATION, authorization);
                // `Client-ID` of a client pair goes with it, on the same
                // hops only (ADR 0034 amendment).
                for (name, value) in credential
                    .map(|c| c.companion_headers())
                    .unwrap_or_default()
                {
                    request = request.header(name, value);
                }
            }
            let response = request.send().await.map_err(|error| {
                if error.is_timeout() {
                    Failure::Stalled
                } else {
                    Failure::Network
                }
            })?;
            if !response.status().is_redirection() {
                return Ok((url, response, credential_sent));
            }
            if matches!(response.status().as_u16(), 301..=303) {
                body = None;
            }
            let location = response
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or(Failure::Redirect)?;
            // korrid sends the secret as a header to one host and puts it in
            // no address, whoever asks: a site that answers with the secret
            // in a redirect, to another host or to itself, gets no further
            // request. The redirect is checked as the site wrote it and as
            // the address it resolves to, before the next request is built.
            let holds_secret =
                |text: &str| credential.is_some_and(|credential| credential.appears_in(text));
            let sent_by = || ChainFailure::SecretInRedirect {
                host: url.host_str().unwrap_or("the provider").to_owned(),
            };
            if holds_secret(location) {
                return Err(sent_by());
            }
            let next = policy::redirect(&url, location, hops, self.addresses)?;
            if holds_secret(next.as_str()) {
                return Err(sent_by());
            }
            url = next;
            policy::declared(&url, hosts)?;
        }
        Err(Failure::Redirect.into())
    }

    /// A provider turn request: GET or form POST, text capped at 512 KiB, decoded as
    /// UTF-8 with replacement. An HTTP error status is a response.
    pub(super) async fn fetch_text(
        &self,
        request: TextRequest<'_>,
        hosts: &[String],
    ) -> Result<TextResponse, ChainFailure> {
        let work = async {
            let (url, mut response, credential_sent) = self
                .send(
                    request.url,
                    policy::Hosts::Only(hosts),
                    request.body,
                    request.credential,
                    |mut builder| {
                        for (name, value) in request.headers {
                            builder = builder.header(name, value);
                        }
                        builder
                    },
                )
                .await?;
            if response
                .content_length()
                .is_some_and(|length| length > self.max_text_bytes)
            {
                return Err(Failure::TooLarge.into());
            }
            let mut headers = std::collections::BTreeMap::<String, String>::new();
            for (name, value) in response.headers() {
                let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
                headers
                    .entry(name.as_str().to_ascii_lowercase())
                    .and_modify(|joined| {
                        joined.push_str(", ");
                        joined.push_str(&value);
                    })
                    .or_insert(value);
            }
            let status = response.status().as_u16();
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(transfer)? {
                if body.len() as u64 + chunk.len() as u64 > self.max_text_bytes {
                    return Err(Failure::TooLarge.into());
                }
                body.extend_from_slice(&chunk);
            }
            Ok::<_, ChainFailure>(TextResponse {
                credential_sent,
                status,
                url: url.to_string(),
                headers,
                text: String::from_utf8_lossy(&body).into_owned(),
            })
        };
        match request.timeout {
            Some(limit) => tokio::time::timeout(limit, work)
                .await
                .map_err(|_| ChainFailure::Transport(Failure::Stalled))?,
            None => work.await,
        }
    }

    /// The image an artwork candidate names (ADR 0032, section 1, step 3):
    /// HTTPS, one of the plugin's declared hosts, a public address, no
    /// redirect, 10 seconds in all and at most `max_bytes`. It never carries
    /// the plugin's secret.
    pub(super) async fn fetch_image(
        &self,
        url: &Url,
        hosts: &[String],
        max_bytes: usize,
    ) -> Result<Vec<u8>, Failure> {
        if url.scheme() != "https" && self.addresses.requires_https() {
            return Err(Failure::UnsafeUrl);
        }
        policy::declared(url, policy::Hosts::Only(hosts))?;
        let work = async {
            let client = self.client(url).await?;
            let mut response = client
                .get(url.clone())
                .header(header::ACCEPT_ENCODING, "identity")
                .send()
                .await
                .map_err(|error| {
                    if error.is_timeout() {
                        Failure::Stalled
                    } else {
                        Failure::Network
                    }
                })?;
            if response.status().is_redirection() {
                return Err(Failure::Redirect);
            }
            if !response.status().is_success() {
                return Err(Failure::Network);
            }
            if response
                .content_length()
                .is_some_and(|length| length > max_bytes as u64)
            {
                return Err(Failure::TooLarge);
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(transfer)? {
                if bytes.len() + chunk.len() > max_bytes {
                    return Err(Failure::TooLarge);
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(bytes)
        };
        tokio::time::timeout(IMAGE_TIMEOUT, work)
            .await
            .map_err(|_| Failure::Stalled)?
    }

    /// A resolved game with no expected hash: one attempt, streamed to a
    /// private random file, which goes on any failure. Tests use it for the
    /// transport rules that `fetch_game_into` applies.
    #[cfg(test)]
    pub(super) async fn fetch_game(
        &self,
        request: &GameRequest,
        hosts: &[String],
        directory: &Path,
        progress: impl FnMut(Progress),
    ) -> Result<DownloadedGame, Failure> {
        let mut name = [0u8; 12];
        rand::RngCore::fill_bytes(&mut rand::rng(), &mut name);
        let staged = directory.join(format!("{STAGING_PREFIX}{}", hex::encode(name)));
        let result = self
            .fetch_game_into(request, hosts, &staged, None, |_| {}, progress)
            .await;
        if result.is_err() {
            let _ = fs::remove_file(&staged);
        }
        result
    }

    /// A resolved game with no expected hash, streamed to `staged`. No size
    /// cap: the free-space floor (ADR 0030) bounds it. Empty bodies and web
    /// pages are refused (legacy `rejectNonArtifactPayload`).
    ///
    /// ADR 0092: an install resumes from the bytes already in `staged` when
    /// it has their `validator`. korrid asks for the rest with `Range` and
    /// `If-Range` (RFC 9110 sections 14.2 and 13.1.5). A server that ignores
    /// the range, or whose file changed, answers 200 with the whole file,
    /// which replaces the staged bytes. A POST never asks for a range: range
    /// handling is defined only for GET. `kept` hears the validator of the
    /// bytes before the first byte is written. A network failure or a stall
    /// keeps the bytes for a later resume; any other failure deletes them.
    pub(super) async fn fetch_game_into(
        &self,
        request: &GameRequest,
        hosts: &[String],
        staged: &Path,
        validator: Option<&Validator>,
        mut kept: impl FnMut(Option<&Validator>),
        mut progress: impl FnMut(Progress),
    ) -> Result<DownloadedGame, Failure> {
        // #556: a pause for play can outlast the connection. A download that
        // can resume asks again for the rest, from the validator it kept.
        let mut validator = validator.cloned();
        let mut resumes = 0;
        let result = loop {
            let mut paused = false;
            let mut seen = None;
            let result = self
                .transfer_game(
                    request,
                    hosts,
                    staged,
                    validator.as_ref(),
                    &mut |kept_validator: Option<&Validator>| {
                        seen = kept_validator.cloned();
                        kept(kept_validator)
                    },
                    &mut progress,
                    &mut paused,
                )
                .await;
            if seen.is_some() {
                validator = seen;
            }
            match result {
                Err(Failure::Network | Failure::Stalled)
                    if paused && validator.is_some() && resumes < PAUSE_RESUMES =>
                {
                    resumes += 1;
                }
                result => break result,
            }
        };
        match result {
            Ok((bytes, lead)) => Ok(DownloadedGame {
                path: staged.to_path_buf(),
                bytes,
                lead,
            }),
            Err(error @ (Failure::Network | Failure::Stalled)) => Err(error),
            Err(error) => {
                let _ = fs::remove_file(staged);
                Err(error)
            }
        }
    }

    async fn transfer_game(
        &self,
        request: &GameRequest,
        hosts: &[String],
        staged: &Path,
        validator: Option<&Validator>,
        kept: &mut impl FnMut(Option<&Validator>),
        progress: &mut impl FnMut(Progress),
        paused: &mut bool,
    ) -> Result<(u64, Vec<u8>), Failure> {
        let url = Url::parse(&request.url).map_err(|_| Failure::UnsafeUrl)?;
        let existing = fs::symlink_metadata(staged)
            .ok()
            .filter(|metadata| metadata.is_file())
            .map_or(0, |metadata| metadata.len());
        let mut offset = match validator {
            Some(_) if request.form.is_none() => existing,
            _ => 0,
        };
        let (mut response, start, total) = loop {
            let range = (offset > 0).then(|| (offset, validator.expect("resume has a validator")));
            // The game download never carries a plugin's secret.
            let (_, response, _) = self
                .send(
                    url.clone(),
                    policy::Hosts::Only(hosts),
                    request.form.as_deref().map(PostBody::form),
                    None,
                    |builder| match range {
                        Some((offset, validator)) => builder
                            .header(header::RANGE, format!("bytes={offset}-"))
                            .header(header::IF_RANGE, validator.value()),
                        None => builder,
                    },
                )
                .await
                .map_err(ChainFailure::transport)?;
            let status = response.status();
            if offset > 0 && status == StatusCode::RANGE_NOT_SATISFIABLE {
                // The staged bytes are not a prefix the server can continue.
                offset = 0;
                continue;
            }
            if offset > 0 && status == StatusCode::PARTIAL_CONTENT {
                let value = response
                    .headers()
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .ok_or(Failure::Network)?;
                let total = content_range(value, offset)?;
                break (response, offset, total);
            }
            if !status.is_success() || status == StatusCode::PARTIAL_CONTENT {
                return Err(Failure::Network);
            }
            let total = response.content_length();
            break (response, 0, total);
        };
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if content_type.starts_with("text/html") || content_type.starts_with("application/xhtml") {
            return Err(Failure::WebPage);
        }
        let directory = staged.parent().ok_or(Failure::UnsafePath)?;
        let mut floor = space::Floor::new(directory, self.space())?;
        // A declared length never allows a write; it only refuses early a
        // download that can never finish.
        if let Some(remaining) = response.content_length() {
            if remaining > floor.room()? {
                return Err(Failure::NoSpace);
            }
        }
        if start == 0 {
            kept(Validator::of(response.headers()).as_ref());
        }
        // A pause would cost the bytes of a download that cannot resume: it
        // slows instead (#556). Resuming needs a GET, a validator and ranges.
        let resumable = request.form.is_none()
            && (start > 0 || Validator::of(response.headers()).is_some())
            && ranges_served(&response);
        let mut output = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(start == 0)
            .append(start > 0)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(staged)?;
        let mut lead = Vec::with_capacity(512);
        if start > 0 {
            File::options()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(staged)?
                .take(512)
                .read_to_end(&mut lead)?;
        }
        let mut done = start;
        let mut samples = VecDeque::from([(Instant::now(), done)]);
        let (mut window_start, mut window_bytes) = (Instant::now(), done);
        progress(Progress {
            done,
            total,
            rate: None,
            pace: None,
        });
        let mut tick = tokio::time::interval(self.stall_window.min(Duration::from_millis(200)));
        let (mut pace, mut taken) = (None, 0);
        loop {
            let waited = {
                let mut report = |now| {
                    if now != pace {
                        pace = now;
                        progress(Progress {
                            done,
                            total,
                            rate: None,
                            pace: now,
                        });
                    }
                };
                self.gate
                    .take(std::mem::take(&mut taken), resumable, &mut report)
                    .await
            };
            if waited {
                *paused = true;
                window_start = Instant::now();
                window_bytes = done;
                samples = VecDeque::from([(Instant::now(), done)]);
            }
            let chunk = tokio::select! {
                chunk = response.chunk() => Some(chunk.map_err(transfer)?),
                _ = tick.tick() => None,
            };
            if let Some(chunk) = chunk {
                let Some(chunk) = chunk else {
                    break;
                };
                taken = chunk.len() as u64;
                floor.reserve(chunk.len() as u64)?;
                done += chunk.len() as u64;
                if lead.len() < 512 {
                    let take = (512 - lead.len()).min(chunk.len());
                    lead.extend_from_slice(&chunk[..take]);
                    if lead.len() == 512 && html_lead(&lead) {
                        return Err(Failure::WebPage);
                    }
                }
                output.write_all(&chunk)?;
            }
            let now = Instant::now();
            if now.duration_since(window_start) >= self.stall_window {
                if (done - window_bytes) as f64 / now.duration_since(window_start).as_secs_f64()
                    < 1024.0
                {
                    return Err(Failure::Stalled);
                }
                window_start = now;
                window_bytes = done;
            }
            samples.push_back((now, done));
            while samples.len() > 1 && now.duration_since(samples[0].0) > Duration::from_secs(5) {
                samples.pop_front();
            }
            let (first, bytes) = samples[0];
            let elapsed = now.duration_since(first).as_secs_f64();
            progress(Progress {
                done,
                total,
                rate: (elapsed > 0.0).then_some((done - bytes) as f64 / elapsed.max(f64::EPSILON)),
                pace,
            });
        }
        if done == 0 {
            return Err(Failure::Empty);
        }
        if html_lead(&lead) {
            return Err(Failure::WebPage);
        }
        output.sync_all()?;
        Ok((done, lead))
    }

    pub(super) async fn fetch(
        &self,
        file: &ArtifactFile,
        directory: &Path,
        mut progress: impl FnMut(Progress),
    ) -> Result<PathBuf, Failure> {
        let hex = file.sha256.strip_prefix("sha256:").ok_or(Failure::Hash)?;
        let verified = directory.join(hex);
        let part = directory.join(format!("{hex}.part"));
        if verified.exists() {
            let (hash, bytes) = hash_file_async(&verified).await?;
            if hex::encode(hash.finalize()) == hex {
                progress(Progress {
                    done: bytes,
                    total: Some(bytes),
                    rate: None,
                    pace: None,
                });
                return Ok(verified);
            }
            fs::remove_file(&verified)?;
        }
        let mut last = Failure::Network;
        let (mut attempt, mut resumes) = (0, 0);
        while attempt <= 5 {
            if attempt > 0 || resumes > 0 {
                tokio::time::sleep(self.retry_delay).await;
            }
            let mut paused = false;
            match self.attempt(file, &part, &mut progress, &mut paused).await {
                Ok(()) => {
                    fs::rename(&part, &verified)?;
                    return Ok(verified);
                }
                // #556: a pause for play broke the connection; it is no
                // failed attempt.
                Err(Failure::Network | Failure::Stalled) if paused && resumes < PAUSE_RESUMES => {
                    resumes += 1;
                    continue;
                }
                Err(
                    error @ (Failure::UnsafeUrl
                    | Failure::UnsafePath
                    | Failure::Storage
                    | Failure::NoSpace
                    | Failure::Redirect),
                ) => return Err(error),
                Err(error) => last = error,
            }
            attempt += 1;
        }
        Err(last)
    }

    async fn attempt(
        &self,
        file: &ArtifactFile,
        part: &Path,
        progress: &mut impl FnMut(Progress),
        paused: &mut bool,
    ) -> Result<(), Failure> {
        let (mut hash, mut done) = if part.exists() {
            hash_file_async(part).await?
        } else {
            (Sha256::new(), 0)
        };
        let expected = file.sha256.trim_start_matches("sha256:");
        if done > 0 && hex::encode(hash.clone().finalize()) == expected {
            return Ok(());
        }
        let mut response = self.response(&file.url, done).await?;
        if response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
            if part.exists() {
                fs::remove_file(part)?;
            }
            return Err(Failure::Network);
        }
        let total = if response.status() == StatusCode::PARTIAL_CONTENT {
            let value = response
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .ok_or(Failure::Network)?;
            content_range(value, done)?
        } else if response.status() == StatusCode::OK {
            // A server may ignore Range. Never append its complete response.
            done = 0;
            hash = Sha256::new();
            response.content_length()
        } else {
            return Err(Failure::Network);
        };
        let mut output = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(done == 0)
            .append(done > 0)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(part)?;
        let mut samples = VecDeque::from([(Instant::now(), done)]);
        let (mut window_start, mut window_bytes) = (Instant::now(), done);
        progress(Progress {
            done,
            total,
            rate: None,
            pace: None,
        });
        let mut tick = tokio::time::interval(self.stall_window.min(Duration::from_millis(200)));
        // The artifact's hash checks resumed bytes; only ranges are needed.
        let resumable = ranges_served(&response);
        let (mut pace, mut taken) = (None, 0);
        loop {
            let waited = {
                let mut report = |now| {
                    if now != pace {
                        pace = now;
                        progress(Progress {
                            done,
                            total,
                            rate: None,
                            pace: now,
                        });
                    }
                };
                self.gate
                    .take(std::mem::take(&mut taken), resumable, &mut report)
                    .await
            };
            if waited {
                *paused = true;
                window_start = Instant::now();
                window_bytes = done;
                samples = VecDeque::from([(Instant::now(), done)]);
            }
            let chunk = tokio::select! {
                chunk = response.chunk() => Some(chunk.map_err(|error| if error.is_timeout() { Failure::Stalled } else { Failure::Network })?),
                _ = tick.tick() => None,
            };
            if let Some(chunk) = chunk {
                let Some(chunk) = chunk else {
                    break;
                };
                taken = chunk.len() as u64;
                output.write_all(&chunk)?;
                hash.update(&chunk);
                done += chunk.len() as u64;
            }
            let now = Instant::now();
            if now.duration_since(window_start) >= self.stall_window {
                if (done - window_bytes) as f64 / now.duration_since(window_start).as_secs_f64()
                    < 1024.0
                {
                    return Err(Failure::Stalled);
                }
                window_start = now;
                window_bytes = done;
            }
            samples.push_back((now, done));
            while samples.len() > 1 && now.duration_since(samples[0].0) > Duration::from_secs(5) {
                samples.pop_front();
            }
            let (start, bytes) = samples[0];
            let elapsed = now.duration_since(start).as_secs_f64();
            progress(Progress {
                done,
                total,
                rate: (elapsed > 0.0).then_some((done - bytes) as f64 / elapsed.max(f64::EPSILON)),
                pace,
            });
        }
        output.sync_all()?;
        if hex::encode(hash.finalize()) != expected {
            drop(output);
            fs::remove_file(part)?;
            return Err(Failure::Hash);
        }
        Ok(())
    }
}

fn transfer(error: reqwest::Error) -> Failure {
    if error.is_timeout() {
        Failure::Stalled
    } else {
        Failure::Network
    }
}

/// Legacy `HTML_LEAD` over the first 512 bytes, after an optional BOM.
fn html_lead(lead: &[u8]) -> bool {
    let text = String::from_utf8_lossy(lead);
    let text = text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .to_ascii_lowercase();
    let Some(rest) = text.strip_prefix('<') else {
        return false;
    };
    if let Some(after) = rest.strip_prefix("!doctype") {
        return after.starts_with(char::is_whitespace);
    }
    ["html", "head", "body", "script"].iter().any(|tag| {
        rest.strip_prefix(tag)
            .is_some_and(|after| after.starts_with(|c: char| c.is_whitespace() || c == '>'))
    })
}

fn content_range(value: &str, offset: u64) -> Result<Option<u64>, Failure> {
    let (range, total) = value
        .strip_prefix("bytes ")
        .and_then(|v| v.split_once('/'))
        .ok_or(Failure::Network)?;
    let (start, end) = range.split_once('-').ok_or(Failure::Network)?;
    let start = start.parse::<u64>().map_err(|_| Failure::Network)?;
    let end = end.parse::<u64>().map_err(|_| Failure::Network)?;
    let total = if total == "*" {
        None
    } else {
        Some(total.parse::<u64>().map_err(|_| Failure::Network)?)
    };
    if start != offset || end < start || total.is_some_and(|total| end >= total) {
        return Err(Failure::Network);
    }
    Ok(total)
}

fn hash_file(path: &Path) -> Result<(Sha256, u64), Failure> {
    let mut file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Failure::Storage);
    }
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        bytes += count as u64;
    }
    Ok((hash, bytes))
}

async fn hash_file_async(path: &Path) -> Result<(Sha256, u64), Failure> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || hash_file(&path))
        .await
        .map_err(|_| Failure::Storage)?
}
