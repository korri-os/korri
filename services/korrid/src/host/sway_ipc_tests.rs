use super::*;
use std::{os::unix::net::UnixListener, thread};

fn reply(stream: &mut UnixStream, kind: u32, bytes: &[u8]) {
    let mut request = [0; 14];
    stream.read_exact(&mut request).unwrap();
    assert_eq!(&request[..6], MAGIC);
    assert_eq!(u32::from_le_bytes(request[10..].try_into().unwrap()), kind);
    let mut body = vec![0; u32::from_le_bytes(request[6..10].try_into().unwrap()) as usize];
    stream.read_exact(&mut body).unwrap();
    stream.write_all(MAGIC).unwrap();
    stream
        .write_all(&(bytes.len() as u32).to_le_bytes())
        .unwrap();
    stream.write_all(&kind.to_le_bytes()).unwrap();
    stream.write_all(bytes).unwrap();
}

fn event(stream: &mut UnixStream, kind: u32, event: &[u8]) {
    stream.write_all(MAGIC).unwrap();
    stream
        .write_all(&(event.len() as u32).to_le_bytes())
        .unwrap();
    stream.write_all(&kind.to_le_bytes()).unwrap();
    stream.write_all(event).unwrap();
}

#[test]
fn event_subscription_uses_a_separate_socket_and_bounded_event_frames() {
    use super::super::compositor_focus::CompositorEvent;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sway.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = thread::spawn(move || {
        let (mut events, _) = listener.accept().unwrap();
        let mut request = [0; 14];
        events.read_exact(&mut request).unwrap();
        let mut body = vec![0; u32::from_le_bytes(request[6..10].try_into().unwrap()) as usize];
        events.read_exact(&mut body).unwrap();
        assert_eq!(body, br#"["window","output"]"#);
        event(&mut events, 2, br#"{"success":true}"#);
        let window = br#"{"change":"new","container":{"id":3,"pid":9100}}"#;
        event(&mut events, WINDOW_EVENT, window);
        event(&mut events, OUTPUT_EVENT, br#"{"change":"unspecified"}"#);
        let (mut requests, _) = listener.accept().unwrap();
        reply(&mut requests, 4, b"{}");
        // A workspace event was never asked for.
        event(&mut events, 0x8000_0000, b"{}");
    });
    let control = SwayIpc::new(path, Duration::from_secs(1)).unwrap();
    let mut events = control.subscribe_events().unwrap();
    assert!(matches!(
        events.next(Duration::from_secs(1)).unwrap(),
        Some(CompositorEvent::Window(event)) if event.contains("9100")
    ));
    assert_eq!(
        events.next(Duration::from_secs(1)).unwrap(),
        Some(CompositorEvent::Output)
    );
    assert_eq!(control.request(4, b"").unwrap(), "{}");
    server.join().unwrap();
    assert!(events.next(Duration::from_secs(1)).is_err());
}

#[test]
fn one_connection_serves_multiple_observations() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sway.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        reply(&mut stream, 4, b"{\"nodes\":[]}");
        reply(&mut stream, 3, b"[]");
    });
    let control = SwayIpc::new(path, Duration::from_secs(1)).unwrap();
    assert_eq!(control.request(4, b"").unwrap(), "{\"nodes\":[]}");
    assert_eq!(control.request(3, b"").unwrap(), "[]");
    server.join().unwrap();
}

#[test]
fn changed_socket_permissions_retire_an_existing_connection() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sway.sock");
    let listener = UnixListener::bind(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let server = thread::spawn(move || {
        let (mut first, _) = listener.accept().unwrap();
        reply(&mut first, 4, b"{}");
        // Keep the first connection alive; permission changes must still
        // cause a new connection, not reuse its earlier authorization.
        let (mut second, _) = listener.accept().unwrap();
        reply(&mut second, 4, b"{\"new\":true}");
    });
    let control = SwayIpc::new(path.clone(), Duration::from_secs(1)).unwrap();
    assert_eq!(control.request(4, b"").unwrap(), "{}");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o660)).unwrap();
    assert_eq!(control.request(4, b"").unwrap(), "{\"new\":true}");
    server.join().unwrap();
}

#[test]
fn next_observation_reconnects_after_a_broken_reply() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sway.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = thread::spawn(move || {
        let (mut first, _) = listener.accept().unwrap();
        let mut request = [0; 14];
        first.read_exact(&mut request).unwrap();
        drop(first);
        let (mut second, _) = listener.accept().unwrap();
        reply(&mut second, 4, b"{}");
    });
    let control = SwayIpc::new(path, Duration::from_secs(1)).unwrap();
    assert!(control.request(4, b"").is_err());
    assert_eq!(control.request(4, b"").unwrap(), "{}");
    server.join().unwrap();
}

#[test]
fn oversized_and_mismatched_replies_are_rejected() {
    for (length, kind) in [(MAX_PAYLOAD as u32 + 1, 4u32), (0, 3u32)] {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let task = thread::spawn(move || {
            let mut request = [0; 14];
            server.read_exact(&mut request).unwrap();
            server.write_all(MAGIC).unwrap();
            server.write_all(&length.to_le_bytes()).unwrap();
            server.write_all(&kind.to_le_bytes()).unwrap();
        });
        let error =
            exchange(&mut client, Instant::now() + Duration::from_secs(1), 4, b"").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        task.join().unwrap();
    }
}

#[test]
fn a_command_with_a_lost_reply_is_not_replayed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sway.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut header = [0; 14];
        stream.read_exact(&mut header).unwrap();
        let mut command = vec![0; u32::from_le_bytes(header[6..10].try_into().unwrap()) as usize];
        stream.read_exact(&mut command).unwrap();
        assert_eq!(command, b"[con_id=1] focus");
        drop(stream);
        listener
    });
    let control = SwayIpc::new(path, Duration::from_secs(1)).unwrap();
    assert!(control.request(0, b"[con_id=1] focus").is_err());
    let listener = server.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
}

#[test]
fn fragmented_frames_are_read_completely() {
    let (mut client, mut server) = UnixStream::pair().unwrap();
    let task = thread::spawn(move || {
        let mut request = [0; 14];
        server.read_exact(&mut request).unwrap();
        let mut frame = MAGIC.to_vec();
        frame.extend_from_slice(&2u32.to_le_bytes());
        frame.extend_from_slice(&4u32.to_le_bytes());
        frame.extend_from_slice(b"{}");
        for byte in frame {
            server.write_all(&[byte]).unwrap();
        }
    });
    assert_eq!(
        exchange(&mut client, Instant::now() + Duration::from_secs(1), 4, b"").unwrap(),
        "{}"
    );
    task.join().unwrap();
}

#[test]
fn a_silent_compositor_cannot_block_forever() {
    let (mut client, _server) = UnixStream::pair().unwrap();
    let started = Instant::now();
    assert!(exchange(&mut client, started + Duration::from_millis(30), 4, b"").is_err());
    assert!(started.elapsed() < Duration::from_secs(1));
}

/// ADR 0124: a nested compositor ends when its window closes, and the next
/// one listens at the same path while korrid keeps running. The old event
/// subscription fails; requests and a new subscription reach the new Sway.
#[test]
fn a_restarted_compositor_is_reached_again_at_the_same_path() {
    use super::super::compositor_focus::CompositorEvent;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sway.sock");
    let ipc = SwayIpc::new(path.clone(), Duration::from_secs(2)).unwrap();
    let serve = |listener: UnixListener, tree: &'static [u8]| {
        thread::spawn(move || {
            let (mut commands, _) = listener.accept().unwrap();
            reply(&mut commands, 4, tree);
            let (mut events, _) = listener.accept().unwrap();
            reply(&mut events, 2, br#"{"success":true}"#);
            event(&mut events, OUTPUT_EVENT, br#"{"change":"unspecified"}"#);
            // Both connections close: this Sway exits.
        })
    };

    let first = serve(UnixListener::bind(&path).unwrap(), b"first");
    assert_eq!(ipc.request(4, b"").unwrap(), "first");
    let mut old = ipc.subscribe_events().unwrap();
    assert_eq!(
        old.next(Duration::from_secs(2)).unwrap(),
        Some(CompositorEvent::Output)
    );
    first.join().unwrap();
    // The compositor's ExecStopPost removes its socket.
    std::fs::remove_file(&path).unwrap();
    assert!(old.next(Duration::from_secs(1)).is_err());
    assert!(ipc.request(4, b"").is_err(), "no compositor runs");

    let second = serve(UnixListener::bind(&path).unwrap(), b"second");
    assert!(
        old.next(Duration::from_millis(10)).is_err(),
        "never revived"
    );
    assert_eq!(ipc.request(4, b"").unwrap(), "second");
    let mut new = ipc.subscribe_events().unwrap();
    assert_eq!(
        new.next(Duration::from_secs(2)).unwrap(),
        Some(CompositorEvent::Output)
    );
    second.join().unwrap();
}
