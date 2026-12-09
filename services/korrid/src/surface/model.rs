//! Port of `clients/portal/src/surface/surface-model.ts`: Korri's launchables
//! state, expressed in the surface treaty. Everything a surface is allowed to
//! know is decided here, in pure functions, so no surface ever sees a korrid
//! outcome or an error code. Anything Korri cannot honestly report is absent.

use korri_surface_treaty::{
    SurfaceAction, SurfaceAttempt, SurfaceFailure, SurfaceGame, SurfaceGameDownload,
    SurfaceLaunchLocation, SurfaceMedia, SurfaceStatus, SurfaceTrue,
};

use super::{
    downloads::GameDownloadFacts,
    launchables::{
        fold::{compare_copies, locale_compare, merge_play_stats, GameCopy},
        state::{
            is_local_catalog_session, Entry, LaunchNotice, LaunchSubject, LaunchablesState, Loaded,
            Phase,
        },
    },
    shared_play::stream_status_from,
};

/// Section captions. Grouping is Korri's call; the surface only renders it.
const SECTION_CONTINUE: &str = "Continue";
const SECTION_THIS_DEVICE: &str = "This device";

fn primary_copy(entry: &Entry) -> Option<GameCopy> {
    match entry.catalog_entry().unwrap_or(entry) {
        Entry::LocalGame { game, .. } => Some(GameCopy::Local(game.clone())),
        Entry::Game { game, .. } => Some(GameCopy::Remote(game.clone())),
        Entry::NowPlaying { .. } => None,
    }
}

pub fn copy_is_local(copy: &GameCopy) -> bool {
    match copy {
        GameCopy::Local(_) => true,
        GameCopy::Remote(game) => game.source.is_local,
    }
}

pub fn ordered_copies_for_entry(entry: &Entry) -> Vec<GameCopy> {
    let Some(primary) = primary_copy(entry) else {
        return Vec::new();
    };
    let mut copies = vec![primary];
    copies.extend(entry.alternatives().iter().cloned());
    copies.sort_by(|left, right| {
        if copy_is_local(left) != copy_is_local(right) {
            return if copy_is_local(left) {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        compare_copies(left, right)
    });
    copies
}

fn copy_host_key(copy: &GameCopy) -> String {
    match copy {
        GameCopy::Remote(game) if !game.source.is_local => {
            format!("remote:{}", game.host.as_deref().unwrap_or(""))
        }
        _ => "local".into(),
    }
}

fn copy_location_label(copy: &GameCopy) -> String {
    match copy {
        GameCopy::Remote(game) if !game.source.is_local => {
            game.host.clone().unwrap_or_else(|| "Other device".into())
        }
        _ => "This device".into(),
    }
}

fn copy_location_id(copy: &GameCopy) -> String {
    let (kind, host) = match copy {
        GameCopy::Local(_) => ("local", None),
        GameCopy::Remote(game) => ("remote", game.host.clone()),
    };
    serde_json::to_string(&(kind, host, copy.id())).expect("location id serializes")
}

fn distinct_host_copies(entry: &Entry) -> Vec<GameCopy> {
    let mut seen = std::collections::HashSet::new();
    ordered_copies_for_entry(entry)
        .into_iter()
        .filter(|copy| seen.insert(copy_host_key(copy)))
        .collect()
}

/// Host choices for a folded game. Local is always first when it exists.
pub fn launch_locations_for_entry(entry: &Entry) -> Vec<SurfaceLaunchLocation> {
    if entry.is_now_playing() {
        return Vec::new();
    }
    let copies = distinct_host_copies(entry);
    if copies.len() < 2 {
        return Vec::new();
    }
    copies
        .iter()
        .map(|copy| SurfaceLaunchLocation {
            id: copy_location_id(copy),
            label: copy_location_label(copy),
        })
        .collect()
}

/// Resolve an opaque surface choice to one exact copy, with no fallback.
pub fn entry_for_launch_location(entry: &Entry, launch_location_id: &str) -> Option<Entry> {
    let copy = distinct_host_copies(entry)
        .into_iter()
        .find(|candidate| copy_location_id(candidate) == launch_location_id)?;
    // A local record supplies display metadata, not a launch route.
    let launchable = match &copy {
        GameCopy::Local(_) => ordered_copies_for_entry(entry)
            .into_iter()
            .find(|candidate| matches!(candidate, GameCopy::Remote(game) if game.source.is_local))
            .unwrap_or(copy),
        GameCopy::Remote(_) => copy,
    };
    Some(Entry::for_copy(&launchable))
}

/// A game that only other devices hold, as a file release (ADR 0092): what
/// an install of it here needs. `key` is the release key (ADR 0030), from
/// the catalog's `identity` (`GameIdentity::Hash`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerRelease {
    pub key: String,
    pub title: String,
    /// The `SurfaceGame.id` of the presented game.
    pub game_id: String,
    /// The game's id on its holders, for their routes.
    pub holder_game_id: String,
    /// Every device of the catalog that holds this release, in launch
    /// location order.
    pub holders: Vec<super::installs::Holder>,
}

/// The release an install here would take, for a game that only other
/// devices hold. None for a game this device holds, a running session, a
/// game with a provider identity, and a copy with no device key.
pub fn peer_release(entry: &Entry) -> Option<PeerRelease> {
    let Entry::Game { game, .. } = entry else {
        return None;
    };
    let copies = ordered_copies_for_entry(entry);
    if copies.iter().any(copy_is_local) {
        return None;
    }
    let Some(crate::GameIdentity::Hash(key)) = &game.identity else {
        return None;
    };
    let mut holders: Vec<super::installs::Holder> = Vec::new();
    for copy in &copies {
        let GameCopy::Remote(remote) = copy else {
            continue;
        };
        let same =
            matches!(&remote.identity, Some(crate::GameIdentity::Hash(other)) if other == key);
        let Some(device) = remote.source.device_public_key.clone().filter(|_| same) else {
            continue;
        };
        if holders.iter().all(|holder| holder.device != device) {
            holders.push(super::installs::Holder {
                device,
                label: remote.source.label.clone(),
            });
        }
    }
    if holders.is_empty() {
        return None;
    }
    Some(PeerRelease {
        key: key.clone(),
        title: game.title.clone(),
        game_id: entry.key(),
        holder_game_id: game.id.clone(),
        holders,
    })
}

/// Play facts for a game entry. Parses the UTC ISO string once here.
fn play_facts_for_entry(entry: &Entry, game: &mut SurfaceGame) {
    let Some(stats) = merge_play_stats(&ordered_copies_for_entry(entry)) else {
        return;
    };
    let Some(last_played) = &stats.last_played else {
        return;
    };
    let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(last_played) else {
        return;
    };
    game.last_played_at = Some(parsed.timestamp_millis() as f64);
    game.play_count = Some(stats.play_count);
    game.total_playtime_seconds = Some(stats.total_playtime_seconds);
}

fn alternative_location(entry: &Entry) -> Option<String> {
    let primary_key = copy_host_key(&primary_copy(entry)?);
    let visible: Vec<String> = distinct_host_copies(entry)
        .iter()
        .filter(|copy| copy_host_key(copy) != primary_key)
        .map(|copy| {
            if copy_is_local(copy) {
                "this device".into()
            } else {
                copy_location_label(copy)
            }
        })
        .collect();
    (!visible.is_empty()).then(|| format!("Also on {}", visible.join(", ")))
}

/// One stored image as the treaty names it: by `asset_url`, which this
/// device's korrid answers for its own images and for its peers' (ADR 0094).
fn surface_media(stored: &crate::launcher::LocalGameMedia) -> SurfaceMedia {
    SurfaceMedia {
        kind: stored.kind,
        url: crate::game_assets::asset_url(&stored.asset_id),
        width: stored.width,
        height: stored.height,
        color: stored.color.clone(),
    }
}

/// ADR 0094: the images of every given copy of a game that a reachable peer
/// lists, in the given order, each image once by its asset id. No peer has
/// priority; the surface picks by shape (ADR 0091). None when no copy has an
/// image.
fn pooled_media<'a>(copies: impl Iterator<Item = &'a crate::Game>) -> Option<Vec<SurfaceMedia>> {
    let mut seen = std::collections::BTreeSet::new();
    let media: Vec<SurfaceMedia> = copies
        .flat_map(|game| game.media.iter().flatten())
        .filter(|stored| seen.insert(stored.asset_id.as_str()))
        .map(surface_media)
        .collect();
    (!media.is_empty()).then_some(media)
}

fn bare_game(id: String, title: String) -> SurfaceGame {
    SurfaceGame {
        id,
        title,
        launch_locations: None,
        section: None,
        subtitle: None,
        cover_art_url: None,
        resumable: None,
        active_profile: None,
        last_played_at: None,
        play_count: None,
        total_playtime_seconds: None,
        saves: None,
        download: None,
        system_id: None,
        system: None,
        media: None,
        install_here: None,
    }
}

pub fn game_from_entry(entry: &Entry, entries: &[Entry]) -> SurfaceGame {
    match entry {
        Entry::NowPlaying { session, .. } => {
            if let Some(catalog) = entry.catalog_entry() {
                let mut game = game_from_entry(catalog, entries);
                game.section = Some(SECTION_CONTINUE.into());
                game.resumable = Some(true);
                game.subtitle = Some(if is_local_catalog_session(session, entries) {
                    SECTION_THIS_DEVICE.into()
                } else {
                    session.host.clone().unwrap_or_else(|| "Running now".into())
                });
                // Resume names one exact session, not a new launch location.
                // Keep alternatives on the catalog card for when it ends.
                game.launch_locations = None;
                return game;
            }
            let mut game = bare_game(
                entry.key(),
                session
                    .title
                    .clone()
                    .or_else(|| session.game_id.clone())
                    .unwrap_or_else(|| "Current session".into()),
            );
            game.section = Some(SECTION_CONTINUE.into());
            game.subtitle = Some(if is_local_catalog_session(session, entries) {
                SECTION_THIS_DEVICE.into()
            } else {
                session.host.clone().unwrap_or_else(|| "Running now".into())
            });
            game.resumable = Some(true);
            game
        }
        Entry::LocalGame { game: local, .. } => {
            let mut game = bare_game(entry.key(), local.title.clone());
            game.section = Some(SECTION_THIS_DEVICE.into());
            // ADR 0067 and ADR 0094: this device's own fact wins, one fact at
            // a time. The single-value facts this copy lacks come from one
            // peer copy, the first that has any of them, so facts of
            // different peers are not mixed on one card.
            let peers = || entry.alternatives().iter().filter_map(GameCopy::remote);
            let lacks_system = local.system_id.is_none();
            let lacks_cover = local.cover_asset_id.is_none();
            let filler = peers().find(|peer| {
                (lacks_system && peer.system_id.is_some())
                    || (lacks_cover && peer.cover_asset_id.is_some())
            });
            // A release with no system has no badge and is in no system.
            if let Some(system_id) = &local.system_id {
                game.system_id = Some(system_id.clone());
                game.system = Some(local.system.clone());
            } else if let Some(peer) = filler.filter(|peer| peer.system_id.is_some()) {
                game.system_id = peer.system_id.clone();
                game.system = peer.system.clone();
            }
            // The subtitle names the system the card shows: this copy's, or
            // the one filled from the peer copy.
            let system = game.system.as_deref().unwrap_or(&local.system);
            game.subtitle = Some(match alternative_location(entry) {
                None => system.to_owned(),
                Some(alternative) => format!("{system} · {alternative}"),
            });
            // The cover korrid stores for this game, named as a surface host
            // reads it (#129).
            game.cover_art_url = local
                .cover_asset_id
                .as_deref()
                .or_else(|| filler.and_then(|peer| peer.cover_asset_id.as_deref()))
                .map(crate::game_assets::asset_url);
            // Every stored image with its measured size and colour, named
            // as the cover is. A game with none carries no list.
            game.media = local
                .media
                .as_ref()
                .filter(|media| !media.is_empty())
                .map(|media| media.iter().map(surface_media).collect())
                .or_else(|| pooled_media(peers()));
            let locations = launch_locations_for_entry(entry);
            if locations.len() >= 2 {
                game.launch_locations = Some(locations);
            }
            play_facts_for_entry(entry, &mut game);
            game
        }
        Entry::Game { game: remote, .. } => {
            let mut game = bare_game(entry.key(), remote.title.clone());
            let location = if remote.source.is_local {
                Some(SECTION_THIS_DEVICE.to_owned())
            } else {
                remote.host.clone()
            };
            let subtitle: Vec<String> = [location.clone(), alternative_location(entry)]
                .into_iter()
                .flatten()
                .filter(|part| !part.is_empty())
                .collect();
            game.section = Some(location.unwrap_or_else(|| "Other devices".into()));
            if !subtitle.is_empty() {
                game.subtitle = Some(subtitle.join(" · "));
            }
            // ADR 0094: single-value facts come from the copy the card
            // launches, never mixed across peers. A release with no system
            // has no badge and is in no system, as for a local game.
            if let Some(system_id) = &remote.system_id {
                game.system_id = Some(system_id.clone());
                game.system = remote.system.clone();
            }
            game.cover_art_url = remote
                .cover_asset_id
                .as_deref()
                .map(crate::game_assets::asset_url);
            game.media = pooled_media(
                std::iter::once(remote)
                    .chain(entry.alternatives().iter().filter_map(GameCopy::remote)),
            );
            let locations = launch_locations_for_entry(entry);
            if locations.len() >= 2 {
                game.launch_locations = Some(locations);
            }
            play_facts_for_entry(entry, &mut game);
            game
        }
    }
}

/// The game action ids that act on a game's download (ADR 0013).
pub const DOWNLOAD_ACTION_IDS: [&str; 3] = ["download", "cancel-download", "remove-download"];

/// The treaty's `download` for a game, from what korrid's artifacts add up to.
pub fn surface_download_from(facts: Option<&GameDownloadFacts>) -> Option<SurfaceGameDownload> {
    let facts = facts?;
    if !facts.needs {
        return None;
    }
    Some(SurfaceGameDownload {
        queued: facts.queued.then_some(SurfaceTrue),
        progress: facts.progress.clone(),
        bytes: facts.bytes,
    })
}

/// What the download actions of one game are decided from.
#[derive(Clone, Debug)]
pub struct GameDownloadContext {
    pub facts: GameDownloadFacts,
    /// A session of this game is live, here or anywhere korrid reports it.
    pub live: bool,
    /// Korri can take a game action now.
    pub enabled: bool,
}

fn download_actions(context: &GameDownloadContext) -> Vec<SurfaceAction> {
    let GameDownloadContext {
        facts,
        live,
        enabled,
    } = context;
    let mut actions = Vec::new();
    if facts.needs && !facts.active {
        let mut action = SurfaceAction::new("download", "Download", *enabled);
        if let Some(failure) = &facts.failure {
            action = action.with_description(format!("The last try failed. {failure}"));
        }
        actions.push(action);
    }
    if facts.active {
        let mut action = SurfaceAction::new(
            "cancel-download",
            "Cancel download",
            *enabled && facts.stoppable,
        );
        if !facts.stoppable {
            action = action.with_description(if facts.shared {
                "Another game's download needs what is left, so it goes on."
            } else {
                "Unpacking cannot be stopped. It ends on its own."
            });
        }
        actions.push(action);
    }
    if facts.own_ready && !facts.active && !live {
        actions.push(
            SurfaceAction::new("remove-download", "Remove download", *enabled)
                .destructive()
                .with_description(
                    "Deletes its downloaded files from this device. Your saves stay.",
                ),
        );
    }
    actions
}

/// The running session can be continued or stopped. A local game whose files
/// or runtime come from artifacts can be downloaded, cancelled and removed.
pub fn game_actions_for_entry(
    entry: Option<&Entry>,
    download: Option<&GameDownloadContext>,
) -> Vec<SurfaceAction> {
    if matches!(entry, Some(Entry::NowPlaying { .. })) {
        return vec![
            SurfaceAction::new("resume", "Resume", true),
            SurfaceAction::new("end", "End", true).destructive(),
        ];
    }
    download.map(download_actions).unwrap_or_default()
}

/// Surface status names an actual presented entry, never a raw Rust game id.
fn status_game_id(loaded: &Loaded, subject: Option<&LaunchSubject>) -> Option<String> {
    let subject = subject?;
    let entries = &loaded.content.entries;
    if let Some(entry_id) = &subject.entry_id {
        return entries
            .iter()
            .any(|entry| &entry.key() == entry_id)
            .then(|| entry_id.clone());
    }
    let id = subject.id.as_ref()?;
    let (local, launch_id) = match &loaded.phase {
        Phase::Starting { launch_id, .. } => (true, launch_id.clone()),
        Phase::Launching {
            return_launch_id: Some(launch_id),
            ..
        } => (true, Some(launch_id.clone())),
        _ => (false, None),
    };
    let matches = |copy: &GameCopy| {
        copy.id() == id
            && (!local || matches!(copy, GameCopy::Remote(game) if game.source.is_local))
    };
    let games: Vec<&Entry> = entries
        .iter()
        .filter(|entry| {
            !entry.is_now_playing() && ordered_copies_for_entry(entry).iter().any(&matches)
        })
        .collect();
    match games.len() {
        1 => return Some(games[0].key()),
        0 => {}
        _ => return None,
    }
    entries
        .iter()
        .find(|entry| {
            entry.session().is_some_and(|session| {
                Some(&session.launch_id) == launch_id.as_ref()
                    && session.game_id.as_ref() == Some(id)
            })
        })
        .map(Entry::key)
}

fn busy(kicker: String, detail: Option<String>, game_id: Option<String>) -> SurfaceStatus {
    SurfaceStatus::Busy {
        kicker,
        detail,
        failure: None,
        progress: None,
        steps: None,
        actions: None,
        decline_action_id: None,
        game_id,
        reconnecting: None,
    }
}

fn problem(attempt: SurfaceAttempt, failure: SurfaceFailure, can_retry: bool) -> SurfaceStatus {
    SurfaceStatus::Problem {
        attempt,
        failure,
        can_retry,
        game_id: None,
        game_title: None,
    }
}

pub fn status_from(state: &LaunchablesState) -> SurfaceStatus {
    let LaunchablesState::Loaded(loaded) = state else {
        return SurfaceStatus::Browsing;
    };
    let subject = match &loaded.phase {
        Phase::Preparing { subject, .. } | Phase::Launching { subject, .. } => subject.clone(),
        Phase::Starting { subject, .. } => Some(subject.clone()),
        Phase::Ready => match &loaded.content.notice {
            Some(LaunchNotice::Launch { subject, .. }) => subject.clone(),
            _ => None,
        },
        _ => None,
    };
    let game_id = status_game_id(loaded, subject.as_ref());
    let notice_failure = loaded
        .content
        .notice
        .as_ref()
        .map(|notice| notice.failure().clone());
    match &loaded.phase {
        Phase::Preparing { title, .. } => busy(
            format!("Preparing {title}…"),
            Some("Opening your session".into()),
            game_id,
        ),
        Phase::Launching {
            return_launch_id,
            title,
            ..
        } => busy(
            if return_launch_id.is_none() {
                format!("Starting {title}…")
            } else {
                format!("Returning to {title}…")
            },
            Some("Opening your session".into()),
            game_id,
        ),
        Phase::Choosing { choices } => SurfaceStatus::Busy {
            kicker: format!("{} launches are starting", choices.len()),
            detail: notice_failure
                .is_none()
                .then(|| "Cancel each launch you do not want.".into()),
            failure: notice_failure,
            progress: None,
            steps: None,
            actions: Some(
                choices
                    .iter()
                    .enumerate()
                    .map(|(index, choice)| {
                        use super::launchables::state::{CancelState, ChoicePhase};
                        use crate::PendingLaunchPhase;
                        let same_title = choices
                            .iter()
                            .filter(|candidate| candidate.title == choice.title)
                            .count();
                        let number = choices[..=index]
                            .iter()
                            .filter(|candidate| candidate.title == choice.title)
                            .count();
                        let description = if choice.cancel == CancelState::Retry {
                            "Cancel failed. Try again."
                        } else {
                            match choice.phase {
                                ChoicePhase::Pending(PendingLaunchPhase::Reserved) => {
                                    "Waiting to start"
                                }
                                ChoicePhase::Pending(PendingLaunchPhase::Preparing) => "Preparing",
                                ChoicePhase::Pending(PendingLaunchPhase::Committing) => "Starting",
                                ChoicePhase::Waiting => "Waiting for its window",
                                ChoicePhase::Pending(PendingLaunchPhase::Cancelling) => {
                                    "Cancelling"
                                }
                            }
                        };
                        SurfaceAction::new(
                            format!("cancel-pending:{}", choice.launch_id),
                            format!(
                                "Cancel {}{}",
                                choice.title,
                                if same_title > 1 {
                                    format!(" ({number})")
                                } else {
                                    String::new()
                                }
                            ),
                            choice.cancel == CancelState::Retry
                                || (choice.cancel == CancelState::Idle
                                    && choice.phase
                                        != ChoicePhase::Pending(PendingLaunchPhase::Cancelling)),
                        )
                        .with_description(description)
                    })
                    .collect(),
            ),
            decline_action_id: None,
            game_id: None,
            reconnecting: None,
        },
        Phase::Starting {
            title,
            cancelling,
            cancel_retry_available,
            ..
        } => SurfaceStatus::Busy {
            kicker: if *cancelling {
                "Cancelling launch…".into()
            } else {
                format!("Starting {title}…")
            },
            detail: notice_failure.is_none().then(|| {
                if *cancelling {
                    "Waiting for the exact launch to end".into()
                } else {
                    "Opening your session".into()
                }
            }),
            failure: notice_failure,
            progress: None,
            steps: None,
            actions: Some(vec![SurfaceAction::new(
                "cancel-launch",
                if *cancelling && *cancel_retry_available == Some(true) {
                    "Retry Cancel"
                } else {
                    "Cancel"
                },
                !*cancelling || *cancel_retry_available == Some(true),
            )]),
            // Back cancelled the launch, while cancelling is on offer.
            decline_action_id: (!*cancelling || *cancel_retry_available == Some(true))
                .then(|| "cancel-launch".into()),
            game_id,
            reconnecting: None,
        },
        Phase::Stopping { .. } => busy(
            "Ending session…".into(),
            Some("Waiting for the host to finish".into()),
            None,
        ),
        Phase::Recovery if loaded.content.session_problem_dismissed => SurfaceStatus::Browsing,
        Phase::Recovery => problem(
            SurfaceAttempt::RecoverSession,
            notice_failure.unwrap_or(SurfaceFailure::Unexpected),
            true,
        ),
        Phase::Ready => {
            if let Some(shared) = stream_status_from(state) {
                return shared;
            }
            if let Some(reconnecting) = super::reconnecting::status(loaded) {
                return reconnecting;
            }
            if let Some(failure) = loaded
                .session_problem()
                .filter(|_| !loaded.content.session_problem_dismissed)
            {
                // The failed read is the problem now; a notice beside it
                // waits until the read recovers.
                return problem(SurfaceAttempt::RecoverSession, failure, true);
            }
            match &loaded.content.notice {
                None => SurfaceStatus::Browsing,
                Some(notice) => problem_from_notice(notice, game_id),
            }
        }
    }
}

/// `game_id` is the presented entry for the notice's subject.
fn problem_from_notice(notice: &LaunchNotice, game_id: Option<String>) -> SurfaceStatus {
    // Nothing about the failure changed, so an immediate second attempt would
    // fail identically; the user acknowledges instead.
    let subject = match notice {
        LaunchNotice::Launch { subject, .. } => subject.as_ref(),
        _ => None,
    };
    SurfaceStatus::Problem {
        attempt: notice.attempt(),
        failure: notice.failure().clone(),
        can_retry: false,
        game_id: subject.and(game_id),
        game_title: subject.map(|subject| subject.title.clone()),
    }
}

/// Every game Korri publishes, in Korri's order. None while Loading.
pub fn catalog_games(state: &LaunchablesState) -> Option<Vec<SurfaceGame>> {
    let loaded = state.loaded()?;
    let entries = &loaded.content.entries;
    Some(
        entries
            .iter()
            .map(|entry| game_from_entry(entry, entries))
            .collect(),
    )
}

/// Find the entry a surface id refers to. Surface ids are entry keys.
pub fn entry_for_id<'a>(state: &'a LaunchablesState, id: &str) -> Option<&'a Entry> {
    state.entries().iter().find(|entry| entry.key() == id)
}

/// Keep `locale_compare` reachable for callers that sort the way the portal did.
pub fn compare_labels(left: &str, right: &str) -> std::cmp::Ordering {
    locale_compare(left, right)
}
