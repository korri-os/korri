//! ADR 0126: on a nested host, the parent session's screen going off (locked,
//! or every lit display dark) freezes the game as a Home press does. While
//! it is off, Home only leaves: no resume and no new launch from this device.
//! Streams to peers and netplay keep running; downloads, the shell and the
//! Steam engine are never frozen by Home.
use crate::{
    authorization::AuthorizationContext, game_routes::SelectedGameLaunchOutcome, host::HostRuntime,
    AppState, RpcFailure, RpcRequest, RpcResponse, ServerMode, SessionLeaveRequest,
    SessionReserveOutcome, SessionStatusOutcome, SessionStatusRequest, SessionStreamPlayOutcome,
    SessionTransitionOutcome,
};
use std::path::Path;

pub(crate) const SCREEN_LOCKED: &str = "ScreenLocked";
/// Polls a display must read dark before the screen counts as off. A dock
/// or mode change blanks a display for a moment; that is not screen off.
const DARK_POLLS: u8 = 3;

/// What a locked screen refuses to a person at this device: Home's resume
/// and every new launch. A peer's call is not a person at this screen.
pub(crate) fn refusal(
    host: &HostRuntime,
    authorization: &AuthorizationContext,
    request: &RpcRequest,
) -> Option<RpcResponse> {
    if matches!(authorization, AuthorizationContext::Peer(_)) || !host.screen_off() {
        return None;
    }
    let failure = || {
        RpcFailure::new(
            SCREEN_LOCKED,
            "The screen is off. Unlock it to resume or start a game.",
        )
    };
    Some(match request {
        RpcRequest::SessionResume(_) => {
            RpcResponse::SessionResume(SessionTransitionOutcome::Err(failure()))
        }
        RpcRequest::SessionReserve(_) => {
            RpcResponse::SessionReserve(SessionReserveOutcome::Err(failure()))
        }
        RpcRequest::SessionStart(_) => {
            RpcResponse::SessionStart(SelectedGameLaunchOutcome::Err(failure()))
        }
        RpcRequest::SessionPrepare(_) => {
            RpcResponse::SessionPrepare(SelectedGameLaunchOutcome::Err(failure()))
        }
        // `korri play` and the shell's launch of a selected route.
        RpcRequest::SelectedGameLaunch(_) => {
            RpcResponse::SelectedGameLaunch(SelectedGameLaunchOutcome::Err(failure()))
        }
        // Accepting an invite starts this device's own game or viewer.
        RpcRequest::InvitesNetplay(_) => {
            RpcResponse::InvitesNetplay(SessionStreamPlayOutcome::Err(failure()))
        }
        RpcRequest::InvitesStreamPlay(_) => {
            RpcResponse::InvitesStreamPlay(SessionStreamPlayOutcome::Err(failure()))
        }
        _ => return None,
    })
}

/// The device's DRM connectors at one poll (`/sys/class/drm`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Displays {
    /// The connectors cannot be read.
    Unknown,
    /// No connector is enabled: at boot, on a host with no display, or after
    /// the parent turned its only screen off (asama disables the panel).
    NoneEnabled,
    /// Every enabled connector is powered off.
    Dark,
    /// At least one enabled connector is on.
    Lit,
}

/// Turns polled facts into screen-off and screen-on changes.
#[derive(Default)]
pub(crate) struct Tracker {
    off: bool,
    dark_polls: u8,
    /// A connector was enabled at some poll. Only then does "none enabled"
    /// mean the screen went off, not a boot or a host with no display.
    seen_enabled: bool,
}

impl Tracker {
    /// `locked` is the session's LockedHint (`None` unknown). Returns the
    /// new state on a change. Unknown facts never turn the screen off and
    /// never turn it back on.
    pub(crate) fn observe(&mut self, locked: Option<bool>, displays: Displays) -> Option<bool> {
        let dark = match displays {
            Displays::Lit => Some(false),
            Displays::Dark => Some(true),
            Displays::NoneEnabled if self.seen_enabled => Some(true),
            Displays::NoneEnabled | Displays::Unknown => None,
        };
        self.seen_enabled |= matches!(displays, Displays::Lit | Displays::Dark);
        self.dark_polls = match dark {
            Some(true) => self.dark_polls.saturating_add(1),
            _ => 0,
        };
        let off = match (locked, dark) {
            (Some(true), _) => true,
            (_, Some(true)) if self.dark_polls >= DARK_POLLS => true,
            (_, Some(true)) | (None, None) => return None,
            _ => false,
        };
        (off != self.off).then(|| {
            self.off = off;
            off
        })
    }
}

/// Read the DRM connectors under `root` (`/sys/class/drm`).
pub(crate) fn displays(root: &Path) -> Displays {
    let read = |path: std::path::PathBuf| std::fs::read_to_string(path).ok();
    let Ok(entries) = std::fs::read_dir(root) else {
        return Displays::Unknown;
    };
    let mut enabled = false;
    for entry in entries.flatten() {
        let connector = entry.path();
        if !entry.file_name().to_string_lossy().contains('-')
            || read(connector.join("enabled")).as_deref().map(str::trim) != Some("enabled")
        {
            continue;
        }
        enabled = true;
        if read(connector.join("dpms")).as_deref().map(str::trim) == Some("On") {
            return Displays::Lit;
        }
    }
    if enabled {
        Displays::Dark
    } else {
        Displays::NoneEnabled
    }
}

/// What a screen-off change did to the live session.
#[derive(Debug)]
pub(crate) enum Applied {
    NoGame,
    PlayedByOthers(String),
    Left(SessionTransitionOutcome),
    StatusUnavailable(String),
}

impl std::fmt::Display for Applied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoGame => f.write_str("no running game"),
            Self::PlayedByOthers(launch) => write!(f, "{launch} kept running: others play it"),
            Self::Left(SessionTransitionOutcome::Ok(result)) => {
                write!(f, "{} frozen at Home", result.launch_id)
            }
            Self::Left(SessionTransitionOutcome::Err(failure)) => {
                write!(
                    f,
                    "Home freeze refused: {} {}",
                    failure.code, failure.message
                )
            }
            Self::StatusUnavailable(code) => write!(f, "session unknown: {code}"),
        }
    }
}

/// Record the change; on screen off, freeze the running game through the
/// same exact `app.session.leave` a Home press sends (inputd), so the
/// overlay, focus and resume are Home's own. `local` is korrid's local
/// control state.
pub(crate) async fn screen_changed(local: &AppState, off: bool) -> Applied {
    let ServerMode::Host(host) = &local.mode else {
        return Applied::NoGame;
    };
    // Set first: a Home press racing this freeze cannot resume the game.
    host.set_screen_off(off);
    if !off {
        return Applied::NoGame;
    }
    let control = AuthorizationContext::LocalUnixControl;
    let status = crate::dispatch(
        local,
        &control,
        RpcRequest::SessionStatus(SessionStatusRequest {}),
    )
    .await;
    let active = match status {
        Ok(RpcResponse::SessionStatus(SessionStatusOutcome::Ok(status))) => status.active,
        // inputd's Home reads these two as "no game" too.
        Ok(RpcResponse::SessionStatus(SessionStatusOutcome::Err(failure)))
            if matches!(
                failure.code.as_str(),
                "NoActiveSession" | "SessionCompleted"
            ) =>
        {
            return Applied::NoGame
        }
        Ok(RpcResponse::SessionStatus(SessionStatusOutcome::Err(failure))) => {
            return Applied::StatusUnavailable(failure.code)
        }
        _ => return Applied::StatusUnavailable("unexpected status reply".into()),
    };
    let Some(active) =
        active.filter(|active| matches!(active.phase.as_deref(), Some("running" | "focus-failed")))
    else {
        return Applied::NoGame;
    };
    if host.played_by_others(&active.launch_id).await {
        return Applied::PlayedByOthers(active.launch_id);
    }
    let leave = RpcRequest::SessionLeave(SessionLeaveRequest {
        expected_launch_id: Some(active.launch_id),
    });
    match crate::dispatch(local, &control, leave).await {
        Ok(RpcResponse::SessionLeave(outcome)) => Applied::Left(outcome),
        _ => Applied::StatusUnavailable("unexpected leave reply".into()),
    }
}

/// Watch the parent session of a nested host. Dedicated devices have no
/// parent session; their display idle is input-driven (ADR 0126).
#[cfg(target_os = "linux")]
pub(crate) fn start(local: AppState) {
    if cfg!(test)
        || std::env::var_os("KORRI_NESTED_SANDBOX").is_none()
        || !matches!(local.mode, ServerMode::Host(_))
    {
        return;
    }
    tokio::spawn(async move {
        let mut tracker = Tracker::default();
        let mut bus = None;
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            let locked = locked_hint(&mut bus).await;
            let dark = displays(Path::new("/sys/class/drm"));
            if let Some(off) = tracker.observe(locked, dark) {
                let applied = screen_changed(&local, off).await;
                eprintln!(
                    "korrid screen {} (locked {locked:?}, dark {dark:?}): {applied}",
                    if off { "off" } else { "on" }
                );
            }
        }
    });
}

/// LockedHint of seat0's active session: the parent desktop on a nested
/// host, where Korri's own compositor holds no logind session.
#[cfg(target_os = "linux")]
async fn locked_hint(bus: &mut Option<zbus::Connection>) -> Option<bool> {
    let timeout = std::time::Duration::from_secs(2);
    if bus.is_none() {
        *bus = tokio::time::timeout(timeout, zbus::Connection::system())
            .await
            .ok()?
            .ok();
    }
    let connection = bus.as_ref()?;
    let read = tokio::time::timeout(timeout, read_locked_hint(connection)).await;
    match read {
        Ok(Ok(locked)) => locked,
        _ => {
            // Reconnect on the next poll: logind or the bus may have restarted.
            *bus = None;
            None
        }
    }
}

#[cfg(target_os = "linux")]
async fn read_locked_hint(connection: &zbus::Connection) -> zbus::Result<Option<bool>> {
    use zbus::{proxy::CacheProperties, zvariant::OwnedObjectPath};
    let proxy = |path: OwnedObjectPath, interface: &'static str| {
        zbus::proxy::Builder::<zbus::Proxy>::new(connection)
            .destination("org.freedesktop.login1")
            .and_then(|builder| builder.path(path))
            .and_then(|builder| builder.interface(interface))
            .map(|builder| builder.cache_properties(CacheProperties::No))
    };
    let seat = proxy(
        OwnedObjectPath::try_from("/org/freedesktop/login1/seat/seat0")?,
        "org.freedesktop.login1.Seat",
    )?
    .build()
    .await?;
    let (_, session): (String, OwnedObjectPath) = seat.get_property("ActiveSession").await?;
    if session.as_str() == "/" {
        return Ok(None);
    }
    let session = proxy(session, "org.freedesktop.login1.Session")?
        .build()
        .await?;
    Ok(Some(session.get_property("LockedHint").await?))
}

#[cfg(test)]
#[path = "screen_lock_tests.rs"]
mod tests;
