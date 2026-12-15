use crate::{
    federation::reach::BitrateChange, launcher::plugin_launch::PluginDisplay,
    live_display::ViewerResize, MoonlightCertificateProvisioned, RpcFailure,
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::CString,
    fs, io, mem,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{ffi::OsStrExt, fs::FileTypeExt, fs::MetadataExt, fs::PermissionsExt},
    },
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const MAX_FRAME_BYTES: usize = 16_384;
const MAX_CERTIFICATE_BYTES: usize = 12_288;
const DEFAULT_TIMEOUT: Duration = Duration::from_millis(1_500);
// Sunshine answers a resize within 3 s: patch 0044's 2.5 s request lifetime
// and the 0.5 s that patch 0046 waits after it before it withdraws.
const RESIZE_TIMEOUT: Duration = Duration::from_millis(4_000);

/// Sunshine serves one control connection at a time (patch 0020's serve
/// loop), and a resize holds it for up to 3 s. A client that connected
/// meanwhile would wait in Sunshine's listen queue while its own deadline
/// ran, give up, and still have its frame applied later. So this process
/// sends one operation at a time, and each deadline starts at its turn.
/// Turns go first in, first out: a waiting resize must not run after a
/// newer one that restores the size.
struct SocketTurns {
    // (the next ticket to hand out, the ticket whose turn it is)
    tickets: std::sync::Mutex<(u64, u64)>,
    changed: std::sync::Condvar,
}

static SOCKET_TURNS: SocketTurns = SocketTurns {
    tickets: std::sync::Mutex::new((0, 0)),
    changed: std::sync::Condvar::new(),
};

/// Held for one operation; the next ticket's turn begins when it drops.
struct SocketTurn;

impl Drop for SocketTurn {
    fn drop(&mut self) {
        SOCKET_TURNS.lock().1 += 1;
        SOCKET_TURNS.changed.notify_all();
    }
}

impl SocketTurns {
    fn lock(&self) -> std::sync::MutexGuard<'_, (u64, u64)> {
        self.tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn socket_turn() -> SocketTurn {
    let mut tickets = SOCKET_TURNS.lock();
    let ticket = tickets.0;
    tickets.0 += 1;
    while tickets.1 != ticket {
        tickets = SOCKET_TURNS
            .changed
            .wait(tickets)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    SocketTurn
}

/// True when a failure proves that Sunshine did not apply the frame: korrid
/// never sent it, or Sunshine refused it before any change. After any other
/// failure (a timeout, a failed exchange, an answer korrid cannot read, a
/// failure korrid does not know) Sunshine may still apply it. Such an outcome
/// is never a refusal, and the record of a provision then stays.
pub(crate) fn proves_not_applied(failure: &RpcFailure) -> bool {
    matches!(
        failure.code.as_str(),
        // Refused in korrid before the socket.
        "StreamCertificateControlBusy"
            | "InvalidMoonlightHostUuid"
            | "InvalidMoonlightClientCertificate"
            // The socket is absent or failed its checks before a frame was sent.
            | "StreamCertificateControlUnavailable"
            | "StreamCertificateControlInvalid"
            // Sunshine refused before any change, or restored its state.
            | "HostMismatch"
            | "StreamCertificateControlPersistenceFailed"
            | "StreamCertificateControlStateIntegrityFailed"
    )
}
const SOCKET_ENV: &str = "KORRID_STREAM_CERTIFICATE_CONTROL_SOCKET";
const SOCKET_GID_ENV: &str = "KORRID_STREAM_CERTIFICATE_CONTROL_GID";
const SOCKET_PEER_UID_ENV: &str = "KORRID_STREAM_CERTIFICATE_CONTROL_PEER_UID";
const SOCKET_PEER_GID_ENV: &str = "KORRID_STREAM_CERTIFICATE_CONTROL_PEER_GID";
const SOCKET_MODE: u32 = 0o660;

pub trait MoonlightCertificateAdapter: Send + Sync {
    /// Bounded readiness probe. Returns true only when the protected control
    /// channel passes every path, credential, mode, connect, and peer check.
    /// It never sends a certificate operation and never mutates state.
    fn available(&self) -> bool;
    fn attest(&self, host_uuid: &str) -> Result<bool, RpcFailure>;
    fn provision(
        &self,
        host_uuid: &str,
        client_certificate: &str,
    ) -> Result<MoonlightCertificateProvisioned, RpcFailure>;
    fn revoke(&self, host_uuid: &str, client_certificate: &str) -> Result<bool, RpcFailure>;
    /// Patch 0046: Sunshine resizes the encoder of the one running stream
    /// that holds this client certificate. Ok is the encoder's own answer;
    /// Err is a failure of the channel or of the request.
    fn resize(
        &self,
        host_uuid: &str,
        client_certificate: &str,
        display: &PluginDisplay,
    ) -> Result<ViewerResize, RpcFailure>;
    /// Patch 0047: Sunshine changes the bitrate of the one running stream
    /// that holds this client certificate (ADR 0125). `kbps` is the bitrate
    /// a client asks for at launch. Ok is the encoder's own answer.
    fn bitrate(
        &self,
        _host_uuid: &str,
        _client_certificate: &str,
        _kbps: u32,
    ) -> Result<BitrateChange, RpcFailure> {
        Ok(BitrateChange::Unavailable)
    }
}

pub fn production_adapter() -> Arc<dyn MoonlightCertificateAdapter> {
    match SocketCertificateAdapter::from_env() {
        Ok(adapter) => Arc::new(adapter),
        Err(failure) => Arc::new(UnavailableCertificateAdapter { failure }),
    }
}

#[derive(Clone)]
struct UnavailableCertificateAdapter {
    failure: RpcFailure,
}

impl MoonlightCertificateAdapter for UnavailableCertificateAdapter {
    fn available(&self) -> bool {
        false
    }

    fn attest(&self, _host_uuid: &str) -> Result<bool, RpcFailure> {
        Err(self.failure.clone())
    }

    fn provision(
        &self,
        _host_uuid: &str,
        _client_certificate: &str,
    ) -> Result<MoonlightCertificateProvisioned, RpcFailure> {
        Err(self.failure.clone())
    }

    fn revoke(&self, _host_uuid: &str, _client_certificate: &str) -> Result<bool, RpcFailure> {
        Err(self.failure.clone())
    }

    fn resize(
        &self,
        _host_uuid: &str,
        _client_certificate: &str,
        _display: &PluginDisplay,
    ) -> Result<ViewerResize, RpcFailure> {
        Err(self.failure.clone())
    }
}

#[derive(Clone)]
struct SocketCertificateAdapter {
    path: PathBuf,
    expected_path_uid: u32,
    expected_path_gid: u32,
    expected_peer_uid: u32,
    expected_peer_gid: u32,
    expected_mode: u32,
    timeout: Duration,
    resize_timeout: Duration,
}

impl SocketCertificateAdapter {
    fn from_env() -> Result<Self, RpcFailure> {
        let path = std::env::var_os(SOCKET_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                failure(
                    "StreamCertificateControlUnavailable",
                    "Stream certificate control socket is not configured",
                )
            })?;
        let expected_path_gid = std::env::var(SOCKET_GID_ENV)
            .map_err(|_| {
                failure(
                    "StreamCertificateControlInvalid",
                    "Stream certificate control socket group is not configured",
                )
            })?
            .parse::<u32>()
            .map_err(|_| {
                failure(
                    "StreamCertificateControlInvalid",
                    "Stream certificate control socket group is invalid",
                )
            })?;
        let expected_peer_uid = required_id_env(SOCKET_PEER_UID_ENV, "peer user")?;
        let expected_peer_gid = required_id_env(SOCKET_PEER_GID_ENV, "peer group")?;
        Ok(Self {
            path,
            expected_path_uid: 0,
            expected_path_gid,
            expected_peer_uid,
            expected_peer_gid,
            expected_mode: SOCKET_MODE,
            timeout: DEFAULT_TIMEOUT,
            resize_timeout: RESIZE_TIMEOUT,
        })
    }

    #[cfg(test)]
    fn for_test(
        path: PathBuf,
        expected_path_uid: u32,
        expected_path_gid: u32,
        expected_peer_uid: u32,
        expected_peer_gid: u32,
        expected_mode: u32,
    ) -> Self {
        Self {
            path,
            expected_path_uid,
            expected_path_gid,
            expected_peer_uid,
            expected_peer_gid,
            expected_mode,
            timeout: Duration::from_millis(500),
            resize_timeout: Duration::from_millis(500),
        }
    }

    fn request(&self, request: EncodedSocketRequest) -> Result<SocketSuccess, RpcFailure> {
        self.exchange(&request, self.timeout)?
            .into_result(request.operation)
    }

    fn exchange(
        &self,
        request: &EncodedSocketRequest,
        timeout: Duration,
    ) -> Result<SocketResponse, RpcFailure> {
        let _turn = socket_turn();
        let socket_identity = self.validate_path()?;
        let response = send_seqpacket(
            &self.path,
            socket_identity,
            self.expected_peer_uid,
            self.expected_peer_gid,
            &request.bytes,
            timeout,
        )
        .map_err(socket_failure)?;
        serde_json::from_slice(&response).map_err(|_| {
            failure(
                "StreamCertificateControlProtocol",
                "Stream certificate control returned an invalid response",
            )
        })
    }

    fn validate_path(&self) -> Result<SocketIdentity, RpcFailure> {
        if !self.path.is_absolute() {
            return Err(path_failure());
        }
        let parent = self.path.parent().ok_or_else(path_failure)?;
        let parent_metadata = fs::symlink_metadata(parent).map_err(|_| path_failure())?;
        if !parent_metadata.file_type().is_dir()
            || parent_metadata.file_type().is_symlink()
            || parent_metadata.uid() != self.expected_path_uid
            || parent_metadata.permissions().mode() & 0o022 != 0
        {
            return Err(path_failure());
        }
        let metadata = fs::symlink_metadata(&self.path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                failure(
                    "StreamCertificateControlUnavailable",
                    "Stream certificate control socket is unavailable",
                )
            } else {
                path_failure()
            }
        })?;
        if !metadata.file_type().is_socket()
            || metadata.file_type().is_symlink()
            || metadata.uid() != self.expected_path_uid
            || metadata.gid() != self.expected_path_gid
            || metadata.permissions().mode() & 0o7777 != self.expected_mode
        {
            return Err(path_failure());
        }
        Ok(SocketIdentity {
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SocketIdentity {
    device: u64,
    inode: u64,
}

fn required_id_env(name: &str, label: &str) -> Result<u32, RpcFailure> {
    std::env::var(name)
        .map_err(|_| {
            failure(
                "StreamCertificateControlInvalid",
                &format!("Stream certificate control {label} is not configured"),
            )
        })?
        .parse::<u32>()
        .map_err(|_| {
            failure(
                "StreamCertificateControlInvalid",
                &format!("Stream certificate control {label} is invalid"),
            )
        })
}

impl MoonlightCertificateAdapter for SocketCertificateAdapter {
    fn available(&self) -> bool {
        let _turn = socket_turn();
        let Ok(socket_identity) = self.validate_path() else {
            return false;
        };
        probe_seqpacket(
            &self.path,
            socket_identity,
            self.expected_peer_uid,
            self.expected_peer_gid,
            self.timeout,
        )
        .is_ok()
    }

    fn attest(&self, host_uuid: &str) -> Result<bool, RpcFailure> {
        validate_host_uuid(host_uuid)?;
        match self.request(
            SocketRequest {
                operation: SocketOperation::Attest,
                host_uuid,
                certificate: None,
                display: None,
                bitrate_kbps: None,
            }
            .encode()?,
        )? {
            SocketSuccess::Attested(matched) => Ok(matched),
            _ => Err(protocol_failure()),
        }
    }

    fn provision(
        &self,
        host_uuid: &str,
        client_certificate: &str,
    ) -> Result<MoonlightCertificateProvisioned, RpcFailure> {
        validate_host_uuid(host_uuid)?;
        validate_single_pem(client_certificate)?;
        match self.request(
            SocketRequest {
                operation: SocketOperation::Provision,
                host_uuid,
                certificate: Some(client_certificate),
                display: None,
                bitrate_kbps: None,
            }
            .encode()?,
        )? {
            SocketSuccess::Changed {
                changed: _,
                server_certificate,
            } => {
                // Sunshine said ok, so it applied the provision: a server
                // certificate korrid cannot read is no proof of the opposite.
                validate_single_pem(&server_certificate).map_err(|_| protocol_failure())?;
                Ok(MoonlightCertificateProvisioned { server_certificate })
            }
            _ => Err(protocol_failure()),
        }
    }

    fn revoke(&self, host_uuid: &str, client_certificate: &str) -> Result<bool, RpcFailure> {
        match self.request(encode_revoke_request(host_uuid, client_certificate)?)? {
            SocketSuccess::Changed {
                changed,
                server_certificate,
            } => {
                validate_single_pem(&server_certificate).map_err(|_| protocol_failure())?;
                Ok(changed)
            }
            _ => Err(protocol_failure()),
        }
    }

    fn resize(
        &self,
        host_uuid: &str,
        client_certificate: &str,
        display: &PluginDisplay,
    ) -> Result<ViewerResize, RpcFailure> {
        validate_host_uuid(host_uuid)?;
        validate_single_pem(client_certificate)?;
        let request = SocketRequest {
            operation: SocketOperation::Resize,
            host_uuid,
            certificate: Some(client_certificate),
            display: Some(display),
            bitrate_kbps: None,
        }
        .encode()?;
        self.exchange(&request, self.resize_timeout)?
            .into_resize(display)
    }

    fn bitrate(
        &self,
        host_uuid: &str,
        client_certificate: &str,
        kbps: u32,
    ) -> Result<BitrateChange, RpcFailure> {
        validate_host_uuid(host_uuid)?;
        validate_single_pem(client_certificate)?;
        let request = SocketRequest {
            operation: SocketOperation::Bitrate,
            host_uuid,
            certificate: Some(client_certificate),
            display: None,
            bitrate_kbps: Some(kbps),
        }
        .encode()?;
        // Patch 0047 changes the encoder as patch 0046 resizes it, in the same time.
        self.exchange(&request, self.resize_timeout)?.into_bitrate()
    }
}

/// Pure preparation shared with offline whole-inventory preflight. JSON
/// escaping can exceed the frame limit even when the PEM envelope is bounded.
pub(crate) fn encode_revoke_request(
    host_uuid: &str,
    client_certificate: &str,
) -> Result<EncodedSocketRequest, RpcFailure> {
    validate_host_uuid(host_uuid)?;
    validate_single_pem(client_certificate)?;
    SocketRequest {
        operation: SocketOperation::Revoke,
        host_uuid,
        certificate: Some(client_certificate),
        display: None,
        bitrate_kbps: None,
    }
    .encode()
}

pub fn validate_single_pem(value: &str) -> Result<(), RpcFailure> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    if value.is_empty() || value.len() > MAX_CERTIFICATE_BYTES || value.contains('\0') {
        return Err(invalid_certificate());
    }
    let begin = value.find(BEGIN).ok_or_else(invalid_certificate)?;
    if !value[..begin].chars().all(char::is_whitespace)
        || value[begin + BEGIN.len()..].contains(BEGIN)
    {
        return Err(invalid_certificate());
    }
    let end_start = value.find(END).ok_or_else(invalid_certificate)?;
    if end_start <= begin + BEGIN.len() || value[end_start + END.len()..].contains(END) {
        return Err(invalid_certificate());
    }
    if !value[end_start + END.len()..]
        .chars()
        .all(char::is_whitespace)
    {
        return Err(invalid_certificate());
    }
    Ok(())
}

pub fn validate_host_uuid(host_uuid: &str) -> Result<(), RpcFailure> {
    if host_uuid.is_empty() || host_uuid.len() > 256 || host_uuid.contains('\0') {
        Err(failure(
            "InvalidMoonlightHostUuid",
            "Moonlight host UUID is invalid",
        ))
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum SocketOperation {
    Attest,
    Provision,
    Revoke,
    Resize,
    Bitrate,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SocketRequest<'a> {
    operation: SocketOperation,
    host_uuid: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    certificate: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    display: Option<&'a PluginDisplay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bitrate_kbps: Option<u32>,
}

// Keep response validation tied to the operation whose bounded bytes were encoded.
pub(crate) struct EncodedSocketRequest {
    operation: SocketOperation,
    bytes: Vec<u8>,
}

impl SocketRequest<'_> {
    fn encode(&self) -> Result<EncodedSocketRequest, RpcFailure> {
        let bytes = serde_json::to_vec(self).map_err(|_| {
            failure(
                "StreamCertificateControlInvalid",
                "Stream certificate control request could not be encoded",
            )
        })?;
        if bytes.len() > MAX_FRAME_BYTES {
            return Err(failure(
                "StreamCertificateControlInvalid",
                "Stream certificate control request is too large",
            ));
        }
        Ok(EncodedSocketRequest {
            operation: self.operation,
            bytes,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SocketResponse {
    status: String,
    #[serde(default)]
    matched: Option<bool>,
    #[serde(default)]
    changed: Option<bool>,
    #[serde(default, rename = "serverCertificate")]
    server_certificate: Option<String>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    display: Option<PluginDisplay>,
    #[serde(default, rename = "encoderKbps")]
    encoder_kbps: Option<u32>,
}

enum SocketSuccess {
    Attested(bool),
    Changed {
        changed: bool,
        server_certificate: String,
    },
}

impl SocketResponse {
    fn into_result(self, operation: SocketOperation) -> Result<SocketSuccess, RpcFailure> {
        match self.status.as_str() {
            "error"
                if self.matched.is_none()
                    && self.changed.is_none()
                    && self.server_certificate.is_none()
                    && self.display.is_none()
                    && self.encoder_kbps.is_none() =>
            {
                let code = self.code.ok_or_else(protocol_failure)?;
                Err(map_stream_error(&code))
            }
            "ok" if self.code.is_none()
                && self.display.is_none()
                && self.encoder_kbps.is_none() =>
            {
                match operation {
                    SocketOperation::Attest => {
                        match (self.matched, self.changed, self.server_certificate) {
                            (Some(matched), None, None) => Ok(SocketSuccess::Attested(matched)),
                            _ => Err(protocol_failure()),
                        }
                    }
                    SocketOperation::Provision | SocketOperation::Revoke => {
                        match (self.matched, self.changed, self.server_certificate) {
                            (None, Some(changed), Some(server_certificate)) => {
                                Ok(SocketSuccess::Changed {
                                    changed,
                                    server_certificate,
                                })
                            }
                            _ => Err(protocol_failure()),
                        }
                    }
                    // A resize and a bitrate change have their own answers.
                    SocketOperation::Resize | SocketOperation::Bitrate => Err(protocol_failure()),
                }
            }
            _ => Err(protocol_failure()),
        }
    }

    /// Patch 0046's answer: the confirmed size, or patch 0044's reason. The
    /// stream ended, its encoder has no live resolution, or Sunshine has no
    /// patch 0046: unavailable. A pending request, a failed encoder or a size
    /// out of bounds: refused.
    fn into_resize(self, asked: &PluginDisplay) -> Result<ViewerResize, RpcFailure> {
        if self.matched.is_some() || self.changed.is_some() || self.server_certificate.is_some() {
            return Err(protocol_failure());
        }
        if self.encoder_kbps.is_some() {
            return Err(protocol_failure());
        }
        match (self.status.as_str(), self.code, self.display) {
            ("ok", None, Some(display)) if display == *asked => Ok(ViewerResize::Applied),
            ("error", Some(code), None) => match code.as_str() {
                "UnsupportedEncoder" | "StreamEnded" => Ok(ViewerResize::Unavailable),
                // A Sunshine with patch 0020 but not 0046 refuses the frame.
                "InvalidFrame" | "UnknownOperation" => Ok(ViewerResize::Unavailable),
                "Conflict" | "ApplyFailed" | "InvalidBounds" => Ok(ViewerResize::Refused),
                _ => Err(map_stream_error(&code)),
            },
            _ => Err(protocol_failure()),
        }
    }
}

impl SocketResponse {
    /// Patch 0047's answer: the encoder's bitrate, or patch 0044's reason, read
    /// as a resize's (into_resize). A Sunshine without patch 0047 refuses the
    /// frame: unavailable.
    fn into_bitrate(self) -> Result<BitrateChange, RpcFailure> {
        if self.matched.is_some()
            || self.changed.is_some()
            || self.server_certificate.is_some()
            || self.display.is_some()
        {
            return Err(protocol_failure());
        }
        match (self.status.as_str(), self.code, self.encoder_kbps) {
            ("ok", None, Some(_)) => Ok(BitrateChange::Applied),
            ("error", Some(code), None) => match code.as_str() {
                "UnsupportedEncoder" | "StreamEnded" => Ok(BitrateChange::Unavailable),
                "InvalidFrame" | "UnknownOperation" => Ok(BitrateChange::Unavailable),
                "Conflict" | "ApplyFailed" | "InvalidBounds" => Ok(BitrateChange::Refused),
                _ => Err(map_stream_error(&code)),
            },
            _ => Err(protocol_failure()),
        }
    }
}

fn map_stream_error(code: &str) -> RpcFailure {
    match code {
        "HostMismatch" => failure("HostMismatch", "Stream host UUID does not match"),
        "InvalidCertificate" => invalid_certificate(),
        "PersistenceFailed" => failure(
            "StreamCertificateControlPersistenceFailed",
            "Stream host could not persist certificate control state",
        ),
        "StateIntegrityFailed" => failure(
            "StreamCertificateControlStateIntegrityFailed",
            "Stream certificate control state integrity failed",
        ),
        "InvalidFrame" | "UnknownOperation" | "ResponseTooLarge" => protocol_failure(),
        "InvalidState" | "InternalError" => failure(
            "StreamCertificateControlFailed",
            "Stream certificate control request failed",
        ),
        _ => protocol_failure(),
    }
}

/// Connects to the protected control socket and performs every identity and
/// peer-credential check, without sending a frame. The returned descriptor
/// is dropped by the caller; the peer sees one connect and one close.
fn probe_seqpacket(
    path: &Path,
    expected_identity: SocketIdentity,
    expected_peer_uid: u32,
    expected_peer_gid: u32,
    timeout: Duration,
) -> io::Result<()> {
    connect_seqpacket(
        path,
        expected_identity,
        expected_peer_uid,
        expected_peer_gid,
        timeout,
    )
    .map(drop)
}

fn connect_seqpacket(
    path: &Path,
    expected_identity: SocketIdentity,
    expected_peer_uid: u32,
    expected_peer_gid: u32,
    timeout: Duration,
) -> io::Result<OwnedFd> {
    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let path_bytes = path.as_os_str().as_bytes();
    let sun_path_capacity = unsafe { mem::zeroed::<libc::sockaddr_un>() }.sun_path.len();
    if path_bytes.is_empty() || path_bytes.len() >= sun_path_capacity {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid socket path",
        ));
    }
    let mut address: libc::sockaddr_un = unsafe { mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let c_path = CString::new(path_bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid socket path"))?;
    unsafe {
        std::ptr::copy_nonoverlapping(
            c_path.as_ptr(),
            address.sun_path.as_mut_ptr(),
            c_path.as_bytes_with_nul().len(),
        );
    }
    let address_len =
        (mem::size_of::<libc::sa_family_t>() + c_path.as_bytes_with_nul().len()) as libc::socklen_t;
    let connected = unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&raw const address).cast::<libc::sockaddr>(),
            address_len,
        )
    };
    if connected != 0 {
        let error = io::Error::last_os_error();
        let raw = error.raw_os_error();
        if raw != Some(libc::EINPROGRESS) && raw != Some(libc::EAGAIN) {
            return Err(error);
        }
        wait_for_connect(fd.as_raw_fd(), timeout)?;
    }
    let connected_metadata = fs::symlink_metadata(path)?;
    if !connected_metadata.file_type().is_socket()
        || connected_metadata.dev() != expected_identity.device
        || connected_metadata.ino() != expected_identity.inode
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "connected socket path changed",
        ));
    }
    validate_peer_credentials(fd.as_raw_fd(), expected_peer_uid, expected_peer_gid)?;
    Ok(fd)
}

fn send_seqpacket(
    path: &Path,
    expected_identity: SocketIdentity,
    expected_peer_uid: u32,
    expected_peer_gid: u32,
    request: &[u8],
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    let fd = connect_seqpacket(
        path,
        expected_identity,
        expected_peer_uid,
        expected_peer_gid,
        timeout,
    )?;
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags < 0
        || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags & !libc::O_NONBLOCK) } != 0
    {
        return Err(io::Error::last_os_error());
    }
    set_socket_timeouts(fd.as_raw_fd(), timeout)?;
    let sent = unsafe {
        libc::send(
            fd.as_raw_fd(),
            request.as_ptr().cast(),
            request.len(),
            libc::MSG_NOSIGNAL,
        )
    };
    if sent < 0 {
        return Err(io::Error::last_os_error());
    }
    if sent as usize != request.len() {
        return Err(io::Error::new(
            io::ErrorKind::WriteZero,
            "partial socket frame",
        ));
    }
    let mut response = vec![0_u8; MAX_FRAME_BYTES];
    let received = unsafe {
        libc::recv(
            fd.as_raw_fd(),
            response.as_mut_ptr().cast(),
            response.len(),
            libc::MSG_TRUNC,
        )
    };
    if received < 0 {
        return Err(io::Error::last_os_error());
    }
    let received = received as usize;
    if received == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "socket closed",
        ));
    }
    if received > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "socket frame is too large",
        ));
    }
    response.truncate(received);
    Ok(response)
}

fn validate_peer_credentials(
    fd: libc::c_int,
    expected_uid: u32,
    expected_gid: u32,
) -> io::Result<()> {
    let mut credentials: libc::ucred = unsafe { mem::zeroed() };
    let mut length = mem::size_of::<libc::ucred>() as libc::socklen_t;
    if unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut credentials).cast(),
            &mut length,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    if length as usize != mem::size_of::<libc::ucred>()
        || credentials.uid != expected_uid
        || credentials.gid != expected_gid
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unexpected certificate control peer",
        ));
    }
    Ok(())
}

fn wait_for_connect(fd: libc::c_int, timeout: Duration) -> io::Result<()> {
    let timeout_ms = timeout.as_millis().min(i32::MAX as u128) as i32;
    let mut descriptor = libc::pollfd {
        fd,
        events: libc::POLLOUT,
        revents: 0,
    };
    let ready = unsafe { libc::poll(&mut descriptor, 1, timeout_ms) };
    if ready == 0 {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "socket connect timed out",
        ));
    }
    if ready < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut socket_error: libc::c_int = 0;
    let mut length = mem::size_of::<libc::c_int>() as libc::socklen_t;
    if unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_ERROR,
            (&raw mut socket_error).cast(),
            &mut length,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    if socket_error != 0 {
        return Err(io::Error::from_raw_os_error(socket_error));
    }
    Ok(())
}

fn set_socket_timeouts(fd: libc::c_int, timeout: Duration) -> io::Result<()> {
    let value = libc::timeval {
        tv_sec: timeout.as_secs() as libc::time_t,
        tv_usec: timeout.subsec_micros() as libc::suseconds_t,
    };
    for option in [libc::SO_SNDTIMEO, libc::SO_RCVTIMEO] {
        let result = unsafe {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                option,
                (&raw const value).cast(),
                mem::size_of::<libc::timeval>() as libc::socklen_t,
            )
        };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn socket_failure(error: io::Error) -> RpcFailure {
    let code = match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "StreamCertificateControlTimeout",
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
            "StreamCertificateControlUnavailable"
        }
        io::ErrorKind::PermissionDenied => "StreamCertificateControlInvalid",
        _ => "StreamCertificateControlFailed",
    };
    failure(code, "Stream certificate control request failed")
}

fn path_failure() -> RpcFailure {
    failure(
        "StreamCertificateControlInvalid",
        "Stream certificate control socket failed validation",
    )
}

fn protocol_failure() -> RpcFailure {
    failure(
        "StreamCertificateControlProtocol",
        "Stream certificate control returned an invalid response",
    )
}

fn invalid_certificate() -> RpcFailure {
    failure(
        "InvalidMoonlightClientCertificate",
        "Moonlight client certificate must be one bounded PEM certificate",
    )
}

fn failure(code: &str, message: &str) -> RpcFailure {
    RpcFailure::new(code, message)
}

#[cfg(test)]
#[path = "../identity_cli/grant_retirement_tests.rs"]
mod grant_retirement_tests;

#[cfg(test)]
#[path = "moonlight_certificate_tests.rs"]
mod tests;
