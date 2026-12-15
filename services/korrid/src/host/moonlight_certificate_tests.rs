use super::*;

#[test]
fn pem_validation_is_exact_and_redacted() {
    let pem = "-----BEGIN CERTIFICATE-----\nbody\n-----END CERTIFICATE-----\n";
    assert!(validate_single_pem(pem).is_ok());
    for invalid in [
        "",
        "not pem",
        "x-----BEGIN CERTIFICATE-----\nbody\n-----END CERTIFICATE-----",
        "-----BEGIN CERTIFICATE-----\nbody\n-----END CERTIFICATE-----x",
        "-----BEGIN CERTIFICATE-----\nbody\n-----END CERTIFICATE-----\n-----BEGIN CERTIFICATE-----\nbody\n-----END CERTIFICATE-----",
    ] {
        let error = validate_single_pem(invalid).unwrap_err();
        assert_eq!(error.code, "InvalidMoonlightClientCertificate");
        if !invalid.is_empty() {
            assert!(!error.message.contains(invalid));
        }
    }
}

#[test]
fn revoke_encoding_preserves_certificate_and_accepts_only_bounded_frames() {
    let host = "sunshine-host";
    let pem = "-----BEGIN CERTIFICATE-----\nbody\n-----END CERTIFICATE-----\n";
    let base = encode_revoke_request(host, pem).unwrap();
    let remaining = MAX_FRAME_BYTES - base.bytes.len();
    let certificate = format!(
        "{pem}{}{}",
        "\n".repeat(remaining / 2),
        " ".repeat(remaining % 2)
    );
    validate_single_pem(&certificate).unwrap();
    let encoded = encode_revoke_request(host, &certificate).unwrap();
    assert_eq!(encoded.bytes.len(), MAX_FRAME_BYTES);
    let wire: serde_json::Value = serde_json::from_slice(&encoded.bytes).unwrap();
    assert_eq!(wire["operation"], "revoke");
    assert_eq!(wire["hostUuid"], host);
    assert_eq!(wire["certificate"], certificate);

    let oversized = format!("{certificate} ");
    validate_single_pem(&oversized).unwrap();
    let error = encode_revoke_request(host, &oversized)
        .err()
        .expect("one extra encoded byte must fail");
    assert_eq!(error.code, "StreamCertificateControlInvalid");
    assert_eq!(
        error.message,
        "Stream certificate control request is too large"
    );
    assert!(!error.message.contains(host));
    assert!(!error.message.contains(pem));
}

pub(super) fn bind_seqpacket(path: &Path) -> OwnedFd {
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0) };
    assert!(fd >= 0, "{}", io::Error::last_os_error());
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let bytes = path.as_os_str().as_bytes();
    let mut address: libc::sockaddr_un = unsafe { mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr().cast(),
            address.sun_path.as_mut_ptr(),
            bytes.len(),
        );
    }
    let len = (mem::size_of::<libc::sa_family_t>() + bytes.len() + 1) as libc::socklen_t;
    assert_eq!(
        unsafe {
            libc::bind(
                fd.as_raw_fd(),
                (&raw const address).cast::<libc::sockaddr>(),
                len,
            )
        },
        0,
        "{}",
        io::Error::last_os_error()
    );
    assert_eq!(unsafe { libc::listen(fd.as_raw_fd(), 4) }, 0);
    fd
}

#[test]
fn socket_adapter_round_trips_one_bounded_seqpacket() {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = root.path().join("certificate.sock");
    let listener = bind_seqpacket(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
    let server = std::thread::spawn(move || {
        let accepted = unsafe {
            OwnedFd::from_raw_fd(libc::accept4(
                listener.as_raw_fd(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                libc::SOCK_CLOEXEC,
            ))
        };
        let mut request = [0_u8; MAX_FRAME_BYTES];
        let size = unsafe {
            libc::recv(
                accepted.as_raw_fd(),
                request.as_mut_ptr().cast(),
                request.len(),
                0,
            )
        };
        assert!(size > 0);
        let request: serde_json::Value = serde_json::from_slice(&request[..size as usize]).unwrap();
        assert_eq!(request["operation"], "provision");
        assert_eq!(request["hostUuid"], "sunshine-host");
        let response = serde_json::json!({
            "status": "ok",
            "changed": true,
            "serverCertificate": "-----BEGIN CERTIFICATE-----\nserver\n-----END CERTIFICATE-----\n"
        })
        .to_string();
        assert_eq!(
            unsafe {
                libc::send(
                    accepted.as_raw_fd(),
                    response.as_ptr().cast(),
                    response.len(),
                    libc::MSG_NOSIGNAL,
                )
            },
            response.len() as isize
        );
    });
    let adapter = SocketCertificateAdapter::for_test(
        path,
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o660,
    );
    let result = adapter
        .provision(
            "sunshine-host",
            "-----BEGIN CERTIFICATE-----\nclient\n-----END CERTIFICATE-----\n",
        )
        .unwrap();
    assert!(result.server_certificate.contains("server"));
    server.join().unwrap();
}

#[test]
fn socket_adapter_availability_probe_connects_without_sending_a_frame() {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = root.path().join("probe.sock");
    let listener = bind_seqpacket(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
    let server = std::thread::spawn(move || {
        let accepted = unsafe {
            OwnedFd::from_raw_fd(libc::accept4(
                listener.as_raw_fd(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                libc::SOCK_CLOEXEC,
            ))
        };
        // The probe must close without writing. A zero-length read is
        // the peer-closed signal on a SOCK_SEQPACKET socket.
        let mut byte = [0_u8; 1];
        let received = unsafe { libc::recv(accepted.as_raw_fd(), byte.as_mut_ptr().cast(), 1, 0) };
        assert_eq!(received, 0, "probe must not send any frame");
    });
    let adapter = SocketCertificateAdapter::for_test(
        path,
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o660,
    );
    assert!(adapter.available());
    server.join().unwrap();
}

#[test]
fn socket_adapter_availability_is_false_for_missing_invalid_and_wrong_peer() {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();

    let missing = SocketCertificateAdapter::for_test(
        root.path().join("missing.sock"),
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o660,
    );
    assert!(!missing.available());

    let wrong_mode = root.path().join("wrong-mode.sock");
    let _mode_listener = bind_seqpacket(&wrong_mode);
    fs::set_permissions(&wrong_mode, fs::Permissions::from_mode(0o666)).unwrap();
    let invalid = SocketCertificateAdapter::for_test(
        wrong_mode,
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o660,
    );
    assert!(!invalid.available());

    let wrong_peer = root.path().join("wrong-peer.sock");
    let peer_listener = bind_seqpacket(&wrong_peer);
    fs::set_permissions(&wrong_peer, fs::Permissions::from_mode(0o660)).unwrap();
    let server = std::thread::spawn(move || {
        let accepted = unsafe {
            OwnedFd::from_raw_fd(libc::accept4(
                peer_listener.as_raw_fd(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                libc::SOCK_CLOEXEC,
            ))
        };
        let mut byte = [0_u8; 1];
        assert_eq!(
            unsafe { libc::recv(accepted.as_raw_fd(), byte.as_mut_ptr().cast(), 1, 0) },
            0
        );
    });
    let mismatched = SocketCertificateAdapter::for_test(
        wrong_peer,
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() }.wrapping_add(1),
        unsafe { libc::getegid() },
        0o660,
    );
    assert!(!mismatched.available());
    server.join().unwrap();

    // A bound path with no listener accepting is still "connected" at
    // the kernel level for AF_UNIX, so a never-accepting server cannot
    // be distinguished from a slow one here. That case is bounded by
    // the connect timeout and covered by the timeout test above.
    let unavailable = UnavailableCertificateAdapter {
        failure: failure("StreamCertificateControlUnavailable", "not configured"),
    };
    assert!(!unavailable.available());
}

#[test]
fn socket_adapter_rejects_a_connected_peer_with_wrong_credentials() {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = root.path().join("wrong-peer.sock");
    let listener = bind_seqpacket(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
    let server = std::thread::spawn(move || {
        let accepted = unsafe {
            OwnedFd::from_raw_fd(libc::accept4(
                listener.as_raw_fd(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                libc::SOCK_CLOEXEC,
            ))
        };
        let mut byte = [0_u8; 1];
        assert_eq!(
            unsafe { libc::recv(accepted.as_raw_fd(), byte.as_mut_ptr().cast(), 1, 0) },
            0
        );
    });
    let adapter = SocketCertificateAdapter::for_test(
        path,
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() }.wrapping_add(1),
        unsafe { libc::getegid() },
        0o660,
    );
    let error = adapter.attest("sunshine-host").unwrap_err();
    assert_eq!(error.code, "StreamCertificateControlInvalid");
    server.join().unwrap();
}

#[test]
fn socket_adapter_distinguishes_missing_and_invalid_paths() {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let missing = SocketCertificateAdapter::for_test(
        root.path().join("missing.sock"),
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o660,
    );
    assert_eq!(
        missing.attest("sunshine-host").unwrap_err().code,
        "StreamCertificateControlUnavailable"
    );

    let path = root.path().join("wrong-mode.sock");
    let _listener = bind_seqpacket(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).unwrap();
    let invalid = SocketCertificateAdapter::for_test(
        path,
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o660,
    );
    assert_eq!(
        invalid.attest("sunshine-host").unwrap_err().code,
        "StreamCertificateControlInvalid"
    );
}

#[test]
fn socket_adapter_maps_timeout_without_exposing_request_material() {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = root.path().join("timeout.sock");
    let listener = bind_seqpacket(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
    let server = std::thread::spawn(move || {
        let accepted = unsafe {
            OwnedFd::from_raw_fd(libc::accept4(
                listener.as_raw_fd(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                libc::SOCK_CLOEXEC,
            ))
        };
        let mut request = [0_u8; MAX_FRAME_BYTES];
        assert!(
            unsafe {
                libc::recv(
                    accepted.as_raw_fd(),
                    request.as_mut_ptr().cast(),
                    request.len(),
                    0,
                )
            } > 0
        );
        std::thread::sleep(Duration::from_millis(100));
    });
    let mut adapter = SocketCertificateAdapter::for_test(
        path,
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o660,
    );
    adapter.timeout = Duration::from_millis(20);
    let error = adapter.attest("sunshine-host").unwrap_err();
    assert_eq!(error.code, "StreamCertificateControlTimeout");
    assert!(!error.message.contains("sunshine-host"));
    server.join().unwrap();
}

enum InvalidSocketReply {
    Bytes(Vec<u8>),
    Close,
}

fn socket_adapter_error_for_reply(reply: InvalidSocketReply) -> RpcFailure {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = root.path().join("invalid-reply.sock");
    let listener = bind_seqpacket(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
    let server = std::thread::spawn(move || {
        let accepted = unsafe {
            OwnedFd::from_raw_fd(libc::accept4(
                listener.as_raw_fd(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                libc::SOCK_CLOEXEC,
            ))
        };
        let mut request = [0_u8; MAX_FRAME_BYTES];
        assert!(
            unsafe {
                libc::recv(
                    accepted.as_raw_fd(),
                    request.as_mut_ptr().cast(),
                    request.len(),
                    0,
                )
            } > 0
        );
        if let InvalidSocketReply::Bytes(response) = reply {
            assert_eq!(
                unsafe {
                    libc::send(
                        accepted.as_raw_fd(),
                        response.as_ptr().cast(),
                        response.len(),
                        libc::MSG_NOSIGNAL,
                    )
                },
                response.len() as isize
            );
        }
    });
    let adapter = SocketCertificateAdapter::for_test(
        path,
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o660,
    );
    let error = adapter.attest("sunshine-host").unwrap_err();
    server.join().unwrap();
    error
}

#[test]
fn socket_adapter_rejects_malformed_json_with_a_redacted_protocol_failure() {
    let secret = "not-json-with-client-certificate-body";
    let error =
        socket_adapter_error_for_reply(InvalidSocketReply::Bytes(secret.as_bytes().to_vec()));
    assert_eq!(error.code, "StreamCertificateControlProtocol");
    assert_eq!(
        error.message,
        "Stream certificate control returned an invalid response"
    );
    assert!(!error.message.contains(secret));
    assert!(!error.message.contains("sunshine-host"));
}

#[test]
fn socket_adapter_rejects_peer_close_without_exposing_request_material() {
    let error = socket_adapter_error_for_reply(InvalidSocketReply::Close);
    assert_eq!(error.code, "StreamCertificateControlFailed");
    assert_eq!(error.message, "Stream certificate control request failed");
    assert!(!error.message.contains("sunshine-host"));
}

#[test]
fn socket_adapter_rejects_an_oversized_seqpacket_via_msg_trunc() {
    let oversized = vec![b'x'; MAX_FRAME_BYTES + 1];
    let error = socket_adapter_error_for_reply(InvalidSocketReply::Bytes(oversized));
    assert_eq!(error.code, "StreamCertificateControlFailed");
    assert_eq!(error.message, "Stream certificate control request failed");
    assert!(!error.message.contains("sunshine-host"));
}

const CLIENT_PEM: &str = "-----BEGIN CERTIFICATE-----\nclient\n-----END CERTIFICATE-----\n";
const PORTRAIT: PluginDisplay = PluginDisplay {
    width: 720,
    height: 1280,
};

/// One resize against a real seqpacket server that answers `reply`
/// after `delay`. Returns the request it read and the adapter's result.
fn resize_with_reply(
    reply: serde_json::Value,
    delay: Duration,
    timeout: Duration,
    resize_timeout: Duration,
) -> (serde_json::Value, Result<ViewerResize, RpcFailure>) {
    exchange_with_reply(reply, delay, timeout, resize_timeout, |adapter| {
        adapter.resize("sunshine-host", CLIENT_PEM, &PORTRAIT)
    })
}

/// One operation against a real seqpacket server that answers `reply`:
/// the request it read, and the adapter's result.
fn exchange_with_reply<R>(
    reply: serde_json::Value,
    delay: Duration,
    timeout: Duration,
    resize_timeout: Duration,
    call: impl FnOnce(&SocketCertificateAdapter) -> R,
) -> (serde_json::Value, R) {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = root.path().join("resize.sock");
    let listener = bind_seqpacket(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
    let server = std::thread::spawn(move || {
        let accepted = unsafe {
            OwnedFd::from_raw_fd(libc::accept4(
                listener.as_raw_fd(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                libc::SOCK_CLOEXEC,
            ))
        };
        let mut request = [0_u8; MAX_FRAME_BYTES];
        let size = unsafe {
            libc::recv(
                accepted.as_raw_fd(),
                request.as_mut_ptr().cast(),
                request.len(),
                0,
            )
        };
        assert!(size > 0);
        std::thread::sleep(delay);
        let response = reply.to_string();
        unsafe {
            libc::send(
                accepted.as_raw_fd(),
                response.as_ptr().cast(),
                response.len(),
                libc::MSG_NOSIGNAL,
            )
        };
        serde_json::from_slice::<serde_json::Value>(&request[..size as usize]).unwrap()
    });
    let mut adapter = SocketCertificateAdapter::for_test(
        path,
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o660,
    );
    adapter.timeout = timeout;
    adapter.resize_timeout = resize_timeout;
    let result = call(&adapter);
    (server.join().unwrap(), result)
}

fn bitrate_answer(
    reply: serde_json::Value,
) -> (serde_json::Value, Result<BitrateChange, RpcFailure>) {
    let wait = Duration::from_millis(500);
    exchange_with_reply(reply, Duration::ZERO, wait, wait, |adapter| {
        adapter.bitrate("sunshine-host", CLIENT_PEM, 40_000)
    })
}

/// Patch 0047 (ADR 0125): patch 0020's fields with the bitrate, and each
/// answer of the encoder read as a resize's.
#[test]
fn bitrate_sends_the_kbps_and_reads_the_encoders_answer() {
    let (request, answer) =
        bitrate_answer(serde_json::json!({"status": "ok", "encoderKbps": 31_308}));
    assert_eq!(
        request,
        serde_json::json!({
            "operation": "bitrate",
            "hostUuid": "sunshine-host",
            "certificate": CLIENT_PEM,
            "bitrateKbps": 40_000,
        })
    );
    assert_eq!(answer.unwrap(), BitrateChange::Applied);
    for (code, change) in [
        ("UnsupportedEncoder", BitrateChange::Unavailable),
        ("StreamEnded", BitrateChange::Unavailable),
        // A Sunshine with patch 0020 but not 0047.
        ("UnknownOperation", BitrateChange::Unavailable),
        ("Conflict", BitrateChange::Refused),
        ("ApplyFailed", BitrateChange::Refused),
        ("InvalidBounds", BitrateChange::Refused),
    ] {
        let reply = serde_json::json!({"status": "error", "code": code});
        assert_eq!(bitrate_answer(reply).1.unwrap(), change, "{code}");
    }
    for reply in [
        serde_json::json!({"status": "ok"}),
        serde_json::json!({"status": "ok", "display": {"width": 720, "height": 1280}}),
        serde_json::json!({"status": "ok", "encoderKbps": 1, "code": "Conflict"}),
    ] {
        assert!(bitrate_answer(reply).1.is_err());
    }
    // A resize never takes a bitrate answer for its own.
    assert!(resize_answer(serde_json::json!({"status": "ok", "encoderKbps": 1})).is_err());
}

fn resize_answer(reply: serde_json::Value) -> Result<ViewerResize, RpcFailure> {
    resize_with_reply(
        reply,
        Duration::ZERO,
        Duration::from_millis(500),
        Duration::from_millis(500),
    )
    .1
}

/// Sunshine said ok, so it applied the provision or the revocation. A
/// server certificate that korrid cannot read afterwards is an answer
/// korrid cannot trust, never proof that nothing was applied.
#[test]
fn an_unreadable_server_certificate_after_ok_is_a_protocol_failure() {
    type Call = fn(&SocketCertificateAdapter) -> RpcFailure;
    let calls: [(&str, Call); 2] = [
        ("provision", |adapter| {
            adapter.provision("sunshine-host", CLIENT_PEM).unwrap_err()
        }),
        ("revoke", |adapter| {
            adapter.revoke("sunshine-host", CLIENT_PEM).unwrap_err()
        }),
    ];
    for (operation, call) in calls {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let path = root.path().join("unreadable.sock");
        let listener = bind_seqpacket(&path);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
        let server = std::thread::spawn(move || {
            let accepted = unsafe {
                OwnedFd::from_raw_fd(libc::accept4(
                    listener.as_raw_fd(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    libc::SOCK_CLOEXEC,
                ))
            };
            let mut request = [0_u8; MAX_FRAME_BYTES];
            assert!(
                unsafe {
                    libc::recv(
                        accepted.as_raw_fd(),
                        request.as_mut_ptr().cast(),
                        request.len(),
                        0,
                    )
                } > 0
            );
            let response = serde_json::json!({
                "status": "ok",
                "changed": true,
                "serverCertificate": "not a certificate"
            })
            .to_string();
            unsafe {
                libc::send(
                    accepted.as_raw_fd(),
                    response.as_ptr().cast(),
                    response.len(),
                    libc::MSG_NOSIGNAL,
                )
            };
        });
        let adapter = SocketCertificateAdapter::for_test(
            path,
            unsafe { libc::geteuid() },
            unsafe { libc::getegid() },
            unsafe { libc::geteuid() },
            unsafe { libc::getegid() },
            0o660,
        );
        let failure = call(&adapter);
        server.join().unwrap();
        assert_eq!(
            failure.code, "StreamCertificateControlProtocol",
            "{operation}"
        );
        assert!(!proves_not_applied(&failure), "{operation}");
    }
}

/// Turns go in the order they were asked for. Otherwise an older resize
/// could run after a newer one that restores the size, and leave the
/// encoder at the size that the viewer gave up on.
#[test]
fn turns_are_served_in_the_order_they_were_asked_for() {
    let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let first = socket_turn();
    let older = {
        let order = order.clone();
        std::thread::spawn(move || {
            let _turn = socket_turn();
            order.lock().unwrap().push("older");
        })
    };
    // The older operation now waits for its turn.
    std::thread::sleep(Duration::from_millis(100));
    drop(first);
    // A newer one asks at once, as the thread that just finished can.
    {
        let _turn = socket_turn();
        order.lock().unwrap().push("newer");
    }
    older.join().unwrap();
    assert_eq!(*order.lock().unwrap(), ["older", "newer"]);
}

/// Sunshine serves one connection at a time (patch 0020's serve loop). A
/// provision that connects while a resize still holds Sunshine must wait
/// for its turn here, with its deadline starting at that turn. Otherwise
/// it times out in korrid while its frame waits in Sunshine's queue, and
/// Sunshine applies it after korrid reported a failure.
#[test]
fn a_certificate_operation_waits_for_its_turn_before_its_deadline_starts() {
    use std::sync::mpsc;
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let path = root.path().join("serial.sock");
    let listener = bind_seqpacket(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
    let (serving, served) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut operations = Vec::new();
        for hold in [Duration::from_millis(400), Duration::ZERO] {
            let accepted = unsafe {
                OwnedFd::from_raw_fd(libc::accept4(
                    listener.as_raw_fd(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    libc::SOCK_CLOEXEC,
                ))
            };
            let mut request = [0_u8; MAX_FRAME_BYTES];
            let size = unsafe {
                libc::recv(
                    accepted.as_raw_fd(),
                    request.as_mut_ptr().cast(),
                    request.len(),
                    0,
                )
            };
            assert!(size > 0);
            let request: serde_json::Value =
                serde_json::from_slice(&request[..size as usize]).unwrap();
            let operation = request["operation"].as_str().unwrap().to_owned();
            serving.send(operation.clone()).unwrap();
            std::thread::sleep(hold);
            let response = match operation.as_str() {
                "resize" => serde_json::json!({"status": "ok", "display": request["display"]}),
                _ => serde_json::json!({
                    "status": "ok",
                    "changed": true,
                    "serverCertificate": "-----BEGIN CERTIFICATE-----\nserver\n-----END CERTIFICATE-----\n"
                }),
            }
            .to_string();
            // A client that gave up has closed: its frame was still applied.
            unsafe {
                libc::send(
                    accepted.as_raw_fd(),
                    response.as_ptr().cast(),
                    response.len(),
                    libc::MSG_NOSIGNAL,
                )
            };
            operations.push(operation);
        }
        operations
    });
    let mut adapter = SocketCertificateAdapter::for_test(
        path,
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o660,
    );
    adapter.timeout = Duration::from_millis(150);
    adapter.resize_timeout = Duration::from_millis(2_000);
    let resizing = {
        let adapter = adapter.clone();
        std::thread::spawn(move || adapter.resize("sunshine-host", CLIENT_PEM, &PORTRAIT))
    };
    // Sunshine has the resize's frame; the provision comes after it.
    assert_eq!(served.recv().unwrap(), "resize");
    let provisioned = adapter.provision("sunshine-host", CLIENT_PEM);
    assert!(provisioned.is_ok(), "{:?}", provisioned.err());
    assert_eq!(resizing.join().unwrap().unwrap(), ViewerResize::Applied);
    assert_eq!(server.join().unwrap(), ["resize", "provision"]);
}

#[test]
fn resize_sends_patch_0020s_fields_with_the_display_and_reads_the_applied_size() {
    let (request, result) = resize_with_reply(
        serde_json::json!({"status": "ok", "display": {"width": 720, "height": 1280}}),
        Duration::ZERO,
        Duration::from_millis(500),
        Duration::from_millis(500),
    );
    assert_eq!(
        request,
        serde_json::json!({
            "operation": "resize",
            "hostUuid": "sunshine-host",
            "certificate": CLIENT_PEM,
            "display": {"width": 720, "height": 1280}
        })
    );
    assert_eq!(result.unwrap(), ViewerResize::Applied);
}

#[test]
fn resize_reads_each_refusal_of_the_encoder() {
    for (code, answer) in [
        ("UnsupportedEncoder", ViewerResize::Unavailable),
        ("StreamEnded", ViewerResize::Unavailable),
        ("InvalidFrame", ViewerResize::Unavailable),
        ("UnknownOperation", ViewerResize::Unavailable),
        ("Conflict", ViewerResize::Refused),
        ("ApplyFailed", ViewerResize::Refused),
        ("InvalidBounds", ViewerResize::Refused),
    ] {
        assert_eq!(
            resize_answer(serde_json::json!({"status": "error", "code": code})).unwrap(),
            answer,
            "{code}"
        );
    }
    let mismatch =
        resize_answer(serde_json::json!({"status": "error", "code": "HostMismatch"})).unwrap_err();
    assert_eq!(mismatch.code, "HostMismatch");
    let unknown =
        resize_answer(serde_json::json!({"status": "error", "code": "Peer"})).unwrap_err();
    assert_eq!(unknown.code, "StreamCertificateControlProtocol");
}

#[test]
fn resize_refuses_an_answer_that_is_not_the_asked_size_or_shape() {
    for reply in [
        serde_json::json!({"status": "ok", "display": {"width": 1280, "height": 720}}),
        serde_json::json!({"status": "ok"}),
        serde_json::json!({"status": "ok", "display": {"width": 720, "height": 1280}, "changed": true}),
        serde_json::json!({"status": "ok", "matched": true}),
    ] {
        assert_eq!(
            resize_answer(reply.clone()).unwrap_err().code,
            "StreamCertificateControlProtocol",
            "{reply}"
        );
    }
}

#[test]
fn resize_waits_for_the_encoder_longer_than_a_certificate_operation() {
    // Sunshine answers within its own wait (patch 0046); the trust
    // operations keep their shorter deadline.
    let (_, result) = resize_with_reply(
        serde_json::json!({"status": "ok", "display": {"width": 720, "height": 1280}}),
        Duration::from_millis(100),
        Duration::from_millis(20),
        Duration::from_millis(1_000),
    );
    assert_eq!(result.unwrap(), ViewerResize::Applied);
    assert!(RESIZE_TIMEOUT > DEFAULT_TIMEOUT);
    assert!(RESIZE_TIMEOUT >= Duration::from_millis(3_500));
}

#[test]
fn an_unavailable_adapter_refuses_a_resize_with_its_own_failure() {
    let unavailable = UnavailableCertificateAdapter {
        failure: failure("StreamCertificateControlUnavailable", "not configured"),
    };
    assert_eq!(
        unavailable
            .resize("sunshine-host", CLIENT_PEM, &PORTRAIT)
            .unwrap_err()
            .code,
        "StreamCertificateControlUnavailable"
    );
}

#[test]
fn socket_response_requires_the_exact_operation_shape() {
    let attest: SocketResponse = serde_json::from_str(r#"{"status":"ok","matched":true}"#).unwrap();
    assert!(matches!(
        attest.into_result(SocketOperation::Attest),
        Ok(SocketSuccess::Attested(true))
    ));
    let wrong: SocketResponse =
        serde_json::from_str(r#"{"status":"ok","changed":true,"serverCertificate":"secret"}"#)
            .unwrap();
    assert!(wrong.into_result(SocketOperation::Attest).is_err());
    let error: SocketResponse =
        serde_json::from_str(r#"{"status":"error","code":"HostMismatch"}"#).unwrap();
    let error = match error.into_result(SocketOperation::Provision) {
        Err(error) => error,
        Ok(_) => panic!("error response must fail"),
    };
    assert_eq!(error.code, "HostMismatch");
    assert!(!error.message.contains("secret"));

    let peer_controlled: SocketResponse =
        serde_json::from_str(r#"{"status":"error","code":"PeerControlledCode"}"#).unwrap();
    let error = match peer_controlled.into_result(SocketOperation::Provision) {
        Err(error) => error,
        Ok(_) => panic!("unknown peer error must fail"),
    };
    assert_eq!(error.code, "StreamCertificateControlProtocol");
    assert!(!error.message.contains("PeerControlledCode"));
}
