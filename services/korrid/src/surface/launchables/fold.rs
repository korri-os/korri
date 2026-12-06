//! Port of `clients/portal/src/launchables/fold-games.ts`: legacy's catalog
//! fold. Games only fold when a host supplied one unambiguous release
//! identity. The local copy wins; remote-only groups use stable host/id
//! ordering.
//!
//! A copy has up to two identities: `identity`, which a provider link sets,
//! and `releaseIdentity`, the release's content identity when the link
//! hides it. Copies that share either one are the same game (ADR 0094).

use std::{cmp::Ordering, collections::HashMap};

use crate::{launcher::LocalGame, Game, GameIdentity, PlayStats};

#[derive(Clone, Debug)]
pub enum GameCopy {
    Local(LocalGame),
    Remote(Game),
}

impl GameCopy {
    pub fn id(&self) -> &str {
        match self {
            Self::Local(game) => &game.id,
            Self::Remote(game) => &game.id,
        }
    }
    pub fn identity(&self) -> Option<&GameIdentity> {
        match self {
            Self::Local(game) => game.identity.as_ref(),
            Self::Remote(game) => game.identity.as_ref(),
        }
    }
    fn release_identity(&self) -> Option<&GameIdentity> {
        match self {
            Self::Local(game) => game.release_identity.as_ref(),
            Self::Remote(game) => game.release_identity.as_ref(),
        }
    }
    pub fn play_stats(&self) -> Option<&PlayStats> {
        match self {
            Self::Local(game) => game.play_stats.as_ref(),
            Self::Remote(game) => game.play_stats.as_ref(),
        }
    }
    pub fn remote(&self) -> Option<&Game> {
        match self {
            Self::Remote(game) => Some(game),
            Self::Local(_) => None,
        }
    }
}

pub struct FoldedGame {
    pub primary: GameCopy,
    pub alternatives: Vec<GameCopy>,
}

fn identity_key(identity: Option<&GameIdentity>) -> Option<String> {
    match identity? {
        GameIdentity::Hash(hash) => Some(format!("hash:{hash}")),
        GameIdentity::Provider(provider) => Some(format!(
            "provider:{}\0{}",
            provider.provider, provider.provider_ref
        )),
    }
}

/// JavaScript `localeCompare` for the ids and host labels this compares.
pub fn locale_compare(left: &str, right: &str) -> Ordering {
    left.to_lowercase()
        .cmp(&right.to_lowercase())
        .then_with(|| right.cmp(left))
}

pub fn compare_copies(left: &GameCopy, right: &GameCopy) -> Ordering {
    match (left, right) {
        (GameCopy::Local(left), GameCopy::Local(right)) => locale_compare(&left.id, &right.id),
        (GameCopy::Remote(left), GameCopy::Remote(right)) => locale_compare(
            left.host.as_deref().unwrap_or(""),
            right.host.as_deref().unwrap_or(""),
        )
        .then_with(|| locale_compare(&left.id, &right.id)),
        (GameCopy::Local(_), GameCopy::Remote(_)) => Ordering::Less,
        (GameCopy::Remote(_), GameCopy::Local(_)) => Ordering::Greater,
    }
}

pub fn fold_game_copies(local_games: &[LocalGame], remote_games: &[Game]) -> Vec<FoldedGame> {
    let copies = local_games
        .iter()
        .cloned()
        .map(GameCopy::Local)
        .chain(remote_games.iter().cloned().map(GameCopy::Remote));
    // Groups in the order of their first copy. A copy whose identities
    // reach two groups joins them into the earlier one.
    let mut groups: Vec<Vec<GameCopy>> = Vec::new();
    let mut group_of: HashMap<String, usize> = HashMap::new();
    for copy in copies {
        let keys: Vec<String> = [copy.identity(), copy.release_identity()]
            .into_iter()
            .filter_map(identity_key)
            .collect();
        let mut reached: Vec<usize> = keys
            .iter()
            .filter_map(|key| group_of.get(key))
            .copied()
            .collect();
        reached.sort_unstable();
        reached.dedup();
        let target = match reached.first() {
            Some(&first) => first,
            None => {
                groups.push(Vec::new());
                groups.len() - 1
            }
        };
        for &other in reached.iter().skip(1) {
            let moved = std::mem::take(&mut groups[other]);
            groups[target].extend(moved);
            for group in group_of.values_mut() {
                if *group == other {
                    *group = target;
                }
            }
        }
        for key in keys {
            group_of.insert(key, target);
        }
        groups[target].push(copy);
    }
    groups
        .into_iter()
        .filter(|group| !group.is_empty())
        .map(|mut group| {
            let primary_index = group
                .iter()
                .position(|copy| matches!(copy, GameCopy::Local(_)))
                .unwrap_or_else(|| {
                    let mut indices: Vec<usize> = (0..group.len()).collect();
                    indices.sort_by(|left, right| compare_copies(&group[*left], &group[*right]));
                    indices[0]
                });
            let primary = group.remove(primary_index);
            group.sort_by(compare_copies);
            FoldedGame {
                primary,
                alternatives: group,
            }
        })
        .collect()
}

/// Play stats for one folded game. Play history is game-centric, not
/// host-centric: the newest lastPlayed across every copy wins, counts and
/// playtime sum. None when no copy has been played.
pub fn merge_play_stats<'a>(copies: impl IntoIterator<Item = &'a GameCopy>) -> Option<PlayStats> {
    let played: Vec<&PlayStats> = copies
        .into_iter()
        .filter_map(GameCopy::play_stats)
        .collect();
    match played.len() {
        0 => None,
        1 => Some(played[0].clone()),
        _ => {
            let mut last_played: Option<String> = None;
            let mut play_count = 0;
            let mut total_playtime_seconds = 0.0;
            for stats in played {
                if let Some(candidate) = &stats.last_played {
                    if last_played.as_ref().is_none_or(|last| candidate > last) {
                        last_played = Some(candidate.clone());
                    }
                }
                play_count += stats.play_count;
                total_playtime_seconds += stats.total_playtime_seconds;
            }
            Some(PlayStats {
                last_played,
                play_count,
                total_playtime_seconds,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    //! Port of `fold-games.test.ts`.
    use super::*;
    use crate::{GameProviderIdentity, GameSource};

    pub fn remote(id: &str, host: Option<&str>, identity: Option<GameIdentity>) -> Game {
        Game {
            id: id.into(),
            title: id.into(),
            host: host.map(Into::into),
            identity,
            release_identity: None,
            source: GameSource {
                device_public_key: None,
                label: host.unwrap_or("This device").into(),
                is_local: false,
            },
            supports_runner_selection: false,
            play_stats: None,
            system: None,
            system_id: None,
            cover_asset_id: None,
            media: None,
        }
    }
    pub fn local(id: &str, identity: Option<GameIdentity>) -> LocalGame {
        LocalGame {
            id: id.into(),
            title: id.into(),
            system: "GBA".into(),
            system_id: Some("gba".into()),
            identity,
            release_identity: None,
            cover_asset_id: None,
            media: None,
            play_stats: None,
        }
    }
    fn hash(value: &str) -> Option<GameIdentity> {
        Some(GameIdentity::Hash(value.into()))
    }

    #[test]
    fn folds_only_shared_identities_and_prefers_the_local_copy() {
        let folded = fold_game_copies(
            &[local("l1", hash("a")), local("l2", None)],
            &[
                remote("r2", Some("zao"), hash("a")),
                remote("r1", Some("aka"), hash("a")),
                remote("r3", Some("zao"), None),
            ],
        );
        assert_eq!(folded.len(), 3);
        assert_eq!(folded[0].primary.id(), "l1");
        assert_eq!(
            folded[0]
                .alternatives
                .iter()
                .map(GameCopy::id)
                .collect::<Vec<_>>(),
            vec!["r1", "r2"]
        );
        assert_eq!(folded[1].primary.id(), "l2");
        assert_eq!(folded[2].primary.id(), "r3");
    }

    /// A provider link hides a copy's release hash in `identity`; the copy
    /// still folds with copies that name the release by its hash, and with
    /// copies that name the same provider item.
    #[test]
    fn a_copy_folds_by_either_of_its_identities() {
        let provider = Some(GameIdentity::Provider(GameProviderIdentity {
            provider: "@simonwjackson:wario-land-4".into(),
            provider_ref: "wario-land-4".into(),
        }));
        let mut linked = local("wario-land-4", provider.clone());
        linked.release_identity = hash("sha256:d16c");
        let folded = fold_game_copies(
            &[linked.clone()],
            &[
                remote("wario-land-4-ue", Some("ibuki"), hash("sha256:d16c")),
                remote("other", Some("ibuki"), hash("sha256:0000")),
            ],
        );
        assert_eq!(folded.len(), 2);
        assert_eq!(folded[0].primary.id(), "wario-land-4");
        assert_eq!(folded[0].alternatives[0].id(), "wario-land-4-ue");
        assert_eq!(folded[1].primary.id(), "other");

        // A hash copy and a provider copy that come before the copy that
        // carries both identities join into one game.
        let mut linked_remote = remote("wl4-thor", Some("thor"), provider.clone());
        linked_remote.release_identity = hash("sha256:d16c");
        let joined = fold_game_copies(
            &[local("wl4", hash("sha256:d16c"))],
            &[remote("wl4-zao", Some("zao"), provider), linked_remote],
        );
        assert_eq!(joined.len(), 1);
        assert_eq!(joined[0].primary.id(), "wl4");
        assert_eq!(
            joined[0]
                .alternatives
                .iter()
                .map(GameCopy::id)
                .collect::<Vec<_>>(),
            vec!["wl4-thor", "wl4-zao"]
        );
    }

    #[test]
    fn remote_only_groups_take_the_first_host_in_order() {
        let provider = Some(GameIdentity::Provider(GameProviderIdentity {
            provider: "bbs".into(),
            provider_ref: "1".into(),
        }));
        let folded = fold_game_copies(
            &[],
            &[
                remote("b", Some("zao"), provider.clone()),
                remote("a", Some("aka"), provider),
            ],
        );
        assert_eq!(folded.len(), 1);
        assert_eq!(folded[0].primary.id(), "a");
        assert_eq!(folded[0].alternatives[0].id(), "b");
    }

    #[test]
    fn merges_play_stats_across_copies() {
        let mut first = remote("a", Some("zao"), None);
        first.play_stats = Some(PlayStats {
            last_played: Some("2026-01-02T00:00:00Z".into()),
            play_count: 2,
            total_playtime_seconds: 10.0,
        });
        let mut second = remote("b", Some("aka"), None);
        second.play_stats = Some(PlayStats {
            last_played: Some("2026-03-01T00:00:00Z".into()),
            play_count: 1,
            total_playtime_seconds: 5.0,
        });
        let third = remote("c", Some("aka"), None);
        let copies = [
            GameCopy::Remote(first),
            GameCopy::Remote(second),
            GameCopy::Remote(third.clone()),
        ];
        let merged = merge_play_stats(&copies).unwrap();
        assert_eq!(merged.last_played.as_deref(), Some("2026-03-01T00:00:00Z"));
        assert_eq!(merged.play_count, 3);
        assert_eq!(merged.total_playtime_seconds, 15.0);
        assert!(merge_play_stats(&[GameCopy::Remote(third)]).is_none());
    }
}
