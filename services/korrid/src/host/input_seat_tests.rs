use super::*;
use std::thread;

const LAUNCH_ID: &str = "0123456789abcdef0123456789abcdef";

fn socket_pair() -> (OwnedFd, OwnedFd) {
    let mut fds = [-1; 2];
    assert_eq!(
        unsafe {
            libc::socketpair(
                libc::AF_UNIX,
                libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC,
                0,
                fds.as_mut_ptr(),
            )
        },
        0
    );
    unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) }
}

#[test]
fn ordinary_route_refusal_is_not_terminal_but_real_transport_eof_is() {
    use super::super::input_coordination::test_support;
    use korri_input_contract::{SeatFailure, SeatRequest};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    let lost = Arc::new(AtomicBool::new(false));
    let loss = lost.clone();
    let (coordinator, receiver) =
        test_support::coordinator_until_disconnect(None, move |request| {
            if loss.load(Ordering::SeqCst) {
                return None;
            }
            let mut reply = test_support::reply();
            if matches!(request, SeatRequest::Route { .. }) {
                reply.failure = Some(SeatFailure::Active);
            }
            Some(reply)
        });
    let manager = UnixInputSeatManager::new("unused".into(), Ok(coordinator.clone()));
    manager.initialize(4, None).unwrap();
    assert!(manager.route(None).is_err());
    assert!(
        !manager.is_fenced(),
        "refused route still needs its acknowledgement; no emergency bypass"
    );
    assert!(manager.ready().is_ok());
    lost.store(true, Ordering::SeqCst);
    assert!(coordinator.request(SeatRequest::Poll).is_err());
    receiver.join().unwrap();
    assert!(manager.is_fenced());
    assert!(manager.ready().is_err());
    assert!(manager.route(Some(LAUNCH_ID)).is_err());
}

#[test]
fn production_manager_blocks_launch_until_stored_count_is_acknowledged() {
    use super::super::input_coordination::test_support;
    let mut current = test_support::reply();
    current.recovery_required = true;
    let (coordinator, receiver) = test_support::coordinator(move |request| {
        if let korri_input_contract::SeatRequest::ApplyCount { count } = request {
            current.count = count;
            current.recovery_required = false;
        }
        current.clone()
    });
    let manager = UnixInputSeatManager::new("unused-lease-path".into(), Ok(coordinator.clone()));
    assert!(manager.ready().is_err());
    manager.initialize(6, None).unwrap();
    assert!(manager.ready().is_ok());
    assert_eq!(coordinator.snapshot().unwrap().count, 6);
    drop(manager);
    drop(coordinator);
    receiver.join().unwrap();
}

#[test]
fn mismatched_count_acknowledgement_fences_production_manager() {
    use super::super::input_coordination::test_support;
    let (coordinator, receiver) = test_support::coordinator(|_| test_support::reply());
    let manager = UnixInputSeatManager::new("unused-lease-path".into(), Ok(coordinator.clone()));
    assert!(manager.initialize(6, None).is_err());
    assert!(manager.ready().is_err());
    assert!(coordinator.ready().is_err());
    drop(manager);
    drop(coordinator);
    receiver.join().unwrap();
}

#[test]
fn recovered_live_session_keeps_reservations_instead_of_resizing() {
    use super::super::input_coordination::test_support;
    let mut current = test_support::reply();
    current.count = 6;
    current.session = Some(LAUNCH_ID.into());
    current.recovery_required = true;
    let (coordinator, receiver) = test_support::coordinator(move |request| {
        assert!(!matches!(
            request,
            korri_input_contract::SeatRequest::ApplyCount { .. }
        ));
        if let korri_input_contract::SeatRequest::BeginSession { launch_id, .. } = request {
            assert_eq!(launch_id, LAUNCH_ID);
            current.recovery_required = false;
        }
        current.clone()
    });
    let manager = UnixInputSeatManager::new("unused-lease-path".into(), Ok(coordinator.clone()));
    manager.initialize(6, Some(LAUNCH_ID)).unwrap();
    assert!(manager.ready().is_ok());
    assert_eq!(
        coordinator.snapshot().unwrap().session.as_deref(),
        Some(LAUNCH_ID)
    );
    drop(manager);
    drop(coordinator);
    receiver.join().unwrap();
}

/// korri#723: a receiver that restarted under a live launch holds no
/// session. The manager reserves the journaled launch's seats again: the
/// stored count first, which the receiver demands, then the session.
#[test]
fn restarted_receiver_gets_the_journaled_launch_reserved_again() {
    use super::super::input_coordination::test_support;
    use korri_input_contract::{SeatOrder, SeatRequest};
    use std::sync::{Arc, Mutex};
    let commands = Arc::new(Mutex::new(Vec::new()));
    let (coordinator, receiver) =
        test_support::coordinator(test_support::restarted_receiver(commands.clone()));
    let manager = UnixInputSeatManager::new("unused-lease-path".into(), Ok(coordinator.clone()));

    manager.initialize(6, Some(LAUNCH_ID)).unwrap();

    assert!(manager.ready().is_ok());
    assert!(!manager.is_fenced());
    assert_eq!(
        *commands.lock().unwrap(),
        [
            SeatRequest::ApplyCount { count: 6 },
            SeatRequest::BeginSession {
                launch_id: LAUNCH_ID.into(),
                seat_order: SeatOrder::FirstPress,
            },
        ]
    );
    let held = coordinator.snapshot().unwrap();
    assert_eq!((held.count, held.session.as_deref()), (6, Some(LAUNCH_ID)));
    drop(manager);
    drop(coordinator);
    receiver.join().unwrap();
}

/// A receiver that holds another launch's session did not restart: its
/// seats belong to that launch. The manager refuses and sends it nothing.
#[test]
fn receiver_that_holds_a_different_session_is_refused_and_left_untouched() {
    use super::super::input_coordination::test_support;
    use korri_input_contract::SeatRequest;
    use std::sync::{Arc, Mutex};
    const OTHER: &str = "fedcba9876543210fedcba9876543210";
    let commands = Arc::new(Mutex::new(Vec::new()));
    let seen = commands.clone();
    let mut current = test_support::reply();
    current.count = 6;
    current.session = Some(OTHER.into());
    current.recovery_required = true;
    let (coordinator, receiver) = test_support::coordinator(move |request| {
        if !matches!(request, SeatRequest::Hello | SeatRequest::Poll) {
            seen.lock().unwrap().push(request);
        }
        current.clone()
    });
    let manager = UnixInputSeatManager::new("unused-lease-path".into(), Ok(coordinator.clone()));

    assert_eq!(
        manager.initialize(6, Some(LAUNCH_ID)).unwrap_err(),
        "receiver session differs from authoritative host session"
    );

    assert!(manager.ready().is_err());
    assert!(commands.lock().unwrap().is_empty());
    assert_eq!(
        coordinator.snapshot().unwrap().session.as_deref(),
        Some(OTHER)
    );
    drop(manager);
    drop(coordinator);
    receiver.join().unwrap();
}

/// A restarted receiver that refuses the session and stays connected leaves
/// the pool held for the journaled launch. Only that launch's end lifts the
/// hold, and it applies the count then.
#[test]
fn restarted_receiver_that_refuses_holds_the_pool_until_the_exact_launch_ends() {
    use super::super::input_coordination::test_support;
    use korri_input_contract::{SeatFailure, SeatRequest};
    let mut current = test_support::reply();
    current.recovery_required = true;
    let (coordinator, receiver) = test_support::coordinator(move |request| {
        current.failure = None;
        match request {
            SeatRequest::ApplyCount { count } => {
                current.count = count;
                current.recovery_required = false;
            }
            // The real receiver answers this while its feedback has failed.
            SeatRequest::BeginSession { .. } => current.failure = Some(SeatFailure::NotReady),
            _ => {}
        }
        current.clone()
    });
    let manager = UnixInputSeatManager::new("unused-lease-path".into(), Ok(coordinator.clone()));

    let error = manager.initialize(6, Some(LAUNCH_ID)).unwrap_err();

    assert!(error.contains("lost live session reservations"), "{error}");
    assert!(manager.is_fenced());
    assert!(manager.ready().is_err());
    assert!(
        coordinator.ready().is_ok(),
        "the transport stays for the exact launch's end"
    );
    assert!(manager
        .end_session("fedcba9876543210fedcba9876543210")
        .is_err());
    assert!(manager.is_fenced());
    manager.end_session(LAUNCH_ID).unwrap();
    assert!(manager.ready().is_ok());
    assert!(!manager.is_fenced());
    assert_eq!(coordinator.snapshot().unwrap().count, 6);
    drop(manager);
    drop(coordinator);
    receiver.join().unwrap();
}

/// A restarted receiver whose count acknowledgement does not match fences
/// the transport. Nothing can be held or ended through it, so the error
/// does not point at `korri end`; the next korrid start tries again.
#[test]
fn restarted_receiver_with_a_mismatched_acknowledgement_fences_the_transport() {
    use super::super::input_coordination::test_support;
    let mut current = test_support::reply();
    current.recovery_required = true;
    // It keeps its own count of 4 whatever korrid applies.
    let (coordinator, receiver) = test_support::coordinator(move |_| current.clone());
    let manager = UnixInputSeatManager::new("unused-lease-path".into(), Ok(coordinator.clone()));

    let error = manager.initialize(6, Some(LAUNCH_ID)).unwrap_err();

    assert!(!error.contains("korri end"), "{error}");
    assert!(coordinator.ready().is_err());
    assert!(manager.is_fenced());
    assert!(manager.ready().is_err());
    assert!(manager.end_session(LAUNCH_ID).is_err());
    drop(manager);
    drop(coordinator);
    receiver.join().unwrap();
}

#[test]
fn reset_uses_the_version_one_exact_launch_request_on_the_live_lease_socket() {
    let (client, server) = socket_pair();
    let receiver = thread::spawn(move || {
        let mut descriptor = libc::pollfd {
            fd: server.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        assert_eq!(unsafe { libc::poll(&mut descriptor, 1, 500) }, 1);
        let mut request = [0u8; 34];
        assert_eq!(
            unsafe {
                libc::recv(
                    server.as_raw_fd(),
                    request.as_mut_ptr().cast(),
                    request.len(),
                    0,
                )
            },
            request.len() as isize
        );
        assert_eq!(&request[..2], &[VERSION, RESET]);
        assert_eq!(&request[2..], LAUNCH_ID.as_bytes());
        let reply = [VERSION, 0, 0];
        assert_eq!(
            unsafe {
                libc::send(
                    server.as_raw_fd(),
                    reply.as_ptr().cast(),
                    reply.len(),
                    libc::MSG_NOSIGNAL,
                )
            },
            reply.len() as isize
        );
    });
    let lease = UnixInputSeatLease { fd: client };

    lease.reset(LAUNCH_ID).unwrap();
    receiver.join().unwrap();
}

#[test]
fn reset_receiver_refusal_is_visible() {
    let (client, server) = socket_pair();
    let receiver = thread::spawn(move || {
        let mut descriptor = libc::pollfd {
            fd: server.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        assert_eq!(unsafe { libc::poll(&mut descriptor, 1, 500) }, 1);
        let mut request = [0u8; 34];
        assert_eq!(
            unsafe {
                libc::recv(
                    server.as_raw_fd(),
                    request.as_mut_ptr().cast(),
                    request.len(),
                    0,
                )
            },
            request.len() as isize
        );
        let reply = [VERSION, 1, 5];
        assert_eq!(
            unsafe {
                libc::send(
                    server.as_raw_fd(),
                    reply.as_ptr().cast(),
                    reply.len(),
                    libc::MSG_NOSIGNAL,
                )
            },
            reply.len() as isize
        );
    });
    let lease = UnixInputSeatLease { fd: client };

    assert_eq!(
        lease.reset(LAUNCH_ID).unwrap_err(),
        "input-seat receiver rejected the request"
    );
    receiver.join().unwrap();
}

#[test]
fn only_time_spent_asleep_counts_as_sleep() {
    // Both clocks moved 3 s: awake, however long the wait took.
    assert!(!slept_between((10_000, 5_000), (13_000, 8_000)));
    // CLOCK_BOOTTIME moved 20 s further than CLOCK_MONOTONIC: it slept.
    assert!(slept_between((10_000, 5_000), (33_000, 8_000)));
}
