use super::*;
use crate::listening::library::Collection;
use korri_surface_treaty::{SurfaceAlbumShelf, SurfaceOpenArtist};

fn library() -> ConfiguredSource {
    let mut source = source();
    for (album, year, ids) in [
        ("undated", None, vec!["u"]),
        ("first", Some(2024), vec!["e1", "b", "muted", "c"]),
        ("tie", Some(2024), vec!["d"]),
        ("new", Some(2026), vec!["n"]),
        ("silent", None, vec!["muted"]),
    ] {
        let tracks=ids.iter().enumerate().map(|(i,id)|serde_json::from_value(json!({"id":id,"albumId":album,"title":format!("Track {id}"),"artist":"Track credit","trackNumber":11-i,"releases":if *id=="muted"{json!([])}else{json!([{"id":id,"audio":true,"format":"atFetch"}])}})).unwrap()).collect();
        let head=serde_json::from_value(json!({"id":album,"title":album,"artist":"Album credit","year":year,"trackCount":ids.len()})).unwrap();
        source.albums.push((head, tracks));
    }
    source
}
fn request(b: &Bench, r: MusicRequest) {
    b.session.perform(Request::Music(r));
}
async fn open_artist(b: &Bench) {
    b.until(
        "paged albums",
        |s| matches!(s.music.albums,Some(SurfaceAlbumShelf::Ready{ref albums}) if albums.len()==5),
    )
    .await;
    request(
        b,
        MusicRequest::Open(Collection::Artist("Album credit".into())),
    );
    let page = b
        .until("artist tracks", |s| {
            matches!(&s.music.open_artist, Some(SurfaceOpenArtist::Ready {tracks,..}) if tracks.len()==8)
        })
        .await;
    let Some(SurfaceOpenArtist::Ready { albums, tracks, .. }) = page.music.open_artist else {
        panic!()
    };
    assert_eq!(
        albums.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["new", "first", "tie", "undated", "silent"]
    );
    assert_eq!(
        tracks
            .iter()
            .map(|t| t.item.item_id.as_str())
            .collect::<Vec<_>>(),
        ["n", "e1", "b", "muted", "c", "d", "u", "muted"]
    );
    assert!(tracks
        .iter()
        .all(|t| t.playable == (t.item.item_id != "muted") && t.item.by == "Track credit"));
}
fn album_play(album: &str, from: Option<&str>) -> MusicRequest {
    MusicRequest::Play {
        collection: Collection::Album(album.into()),
        from: from.map(str::to_owned),
        shuffle: false,
    }
}
fn more(item: &str, next: bool) -> MusicRequest {
    MusicRequest::More {
        item: item.into(),
        next,
    }
}

#[tokio::test]
async fn a_handed_track_displaced_by_play_next_waits_for_its_turn_and_only_heard_plays_report() {
    let mut b = bench_in(tempfile::tempdir().unwrap(), library());
    open_artist(&b).await;
    request(&b, album_play("first", Some("b")));
    let mut player = b.player().await;
    assert!(
        matches!(player.expect().await,Command::LoadCurrent{id,headers:Some(h),..} if id=="b"&& h.len()==1 && h["Authorization"]=="Bearer fixture")
    );
    player
        .say(Event::Loaded {
            id: "b".into(),
            dur: Some(100.),
            seekable: true,
        })
        .await;
    assert_eq!(player.expect().await, Command::Play);
    player.say(Event::Started { id: "b".into() }).await;
    assert!(
        matches!(player.expect().await,Command::LoadNext{id,headers:Some(h),..} if id=="c" && h.len()==1)
    );
    b.session.perform(Request::Pause);
    assert_eq!(player.expect().await, Command::Pause);
    request(&b, more("n", true));
    request(&b, more("c", false));
    request(&b, album_play("silent", None));
    b.until("paused edited queue", |s| {
        s.now
            .as_ref()
            .is_some_and(|n| !n.playing && n.item.episode_id == "b")
            && ids(&s.up_next) == ["n", "c"]
    })
    .await;
    assert!(b.source.events.lock().unwrap().is_empty());
    b.session.perform(Request::Resume);
    assert_eq!(player.expect().await, Command::Play);
    player.say(Event::Started { id: "b".into() }).await;
    player
        .say(Event::Switched {
            from: "b".into(),
            id: "c".into(),
            gapless: true,
        })
        .await;
    assert!(matches!(player.expect().await,Command::LoadCurrent{id,..} if id=="n"));
    b.until("reported album in history",|s|matches!(&s.music.recently_played,Some(SurfaceAlbumShelf::Ready{albums}) if albums.len()==1 && albums[0].id=="first")).await;
    let events = b.source.events.lock().unwrap();
    assert_eq!(events.len(), 1);
    let e = &events[0];
    assert!(e.completed);
    assert_eq!(
        (&*e.track_id, &*e.device_id, e.context),
        ("b", "thor", "queue")
    );
    assert_eq!(e.id.len(), 26);
    assert!(chrono::DateTime::parse_from_rfc3339(&e.listened_at).is_ok());
    drop(events);
    assert_eq!(b.kept().queue.up_next, ["c"]);
    assert!(
        !std::fs::read_to_string(b.dir.path().join(crate::listening::state::FILE))
            .unwrap()
            .contains("Bearer")
    );
}

#[tokio::test]
async fn a_shuffle_survives_restart_and_an_album_track_never_becomes_its_namesake_episode() {
    let mut b = bench_in(tempfile::tempdir().unwrap(), library());
    open_artist(&b).await;
    request(
        &b,
        MusicRequest::Play {
            collection: Collection::Artist("Album credit".into()),
            from: None,
            shuffle: true,
        },
    );
    let mut player = b.player().await;
    assert!(matches!(
        player.expect().await,
        Command::LoadCurrent {
            headers: Some(_),
            ..
        }
    ));
    let kept = b.kept();
    let mut order = kept.queue.up_next.clone();
    order.push(kept.queue.now.clone().unwrap());
    order.sort();
    assert_eq!(order, ["b", "c", "d", "e1", "n", "u"]);
    let saved = tempfile::tempdir().unwrap();
    let mut saved_kept = kept.clone();
    saved_kept.position_seconds = 42.;
    saved_kept.write(saved.path()).unwrap();
    let b2 = bench_in(saved, library());
    let restored = b2
        .until("restored queue", |s| {
            s.now.is_some()
                && s.up_next.len() == 5
                && s.up_next.iter().all(|t| t.album_id.is_some())
        })
        .await;
    assert!(!restored.now.as_ref().unwrap().playing);
    assert_eq!(restored.now.unwrap().item.position_seconds, 42.);
    assert_eq!(ids(&restored.up_next), kept.queue.up_next);
    request(&b, album_play("first", Some("e1")));
    assert!(
        matches!(player.expect().await,Command::LoadCurrent{id,url,headers:Some(_)} if id=="e1" && url=="https://music.test/e1")
    );
    b.session.perform(Request::Play {
        item_id: "e0".into(),
    });
    assert!(matches!(
        player.expect().await,
        Command::LoadCurrent { headers: None, .. }
    ));
    request(&b, more("n", true));
    // A following read of the level proves both requests were processed.
    b.session.perform(Request::SetLevel {
        level: Level::Media,
        value: 23.,
    });
    b.until("level", |s| s.levels.media == 23.).await;
    assert_eq!(b.kept().source_id.as_deref(), Some(SOURCE));
    assert!(!b.kept().queue.up_next.contains(&"n".into()));
}

#[tokio::test]
async fn more_on_empty_stages_paused_and_an_untrusted_player_never_receives_the_load() {
    let mut src = library();
    src.player_id = Some("@other:player/player".into());
    let mut b = bench_in(tempfile::tempdir().unwrap(), src);
    open_artist(&b).await;
    request(&b, more("e1", false));
    b.until("staged music", |s| {
        s.now
            .as_ref()
            .is_some_and(|n| !n.playing && n.item.album_id.as_deref() == Some("first"))
    })
    .await;
    assert!(b.ends.try_recv().is_err());
    b.session.perform(Request::Resume);
    let mut player = b.player().await;
    assert_eq!(player.expect().await, Command::Pause);
    b.until("untrusted player refused", |s| {
        s.now
            .as_ref()
            .is_some_and(|n| !n.playing && n.problem == Some(Problem::PlayerFailed))
    })
    .await;
}

#[tokio::test]
async fn history_joins_only_saved_albums_and_requires_unique_membership_when_no_album_was_reported()
{
    let source = library();
    for (track, album) in [
        ("n", Some("new")),
        ("e1", None),
        ("c", Some("first")),
        ("muted", None),
        ("gone", Some("removed")),
    ] {
        source
            .events
            .lock()
            .unwrap()
            .push(crate::listening::music_report::heard_now(track, album));
    }
    let b = bench_in(tempfile::tempdir().unwrap(), source);
    let model = b
        .until("joined history", |s| {
            matches!(
                s.music.recently_played,
                Some(SurfaceAlbumShelf::Ready { .. })
            )
        })
        .await;
    let Some(SurfaceAlbumShelf::Ready { albums }) = model.music.recently_played else {
        panic!()
    };
    assert_eq!(
        albums.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["first", "new"]
    );
}

#[tokio::test]
async fn a_restored_track_on_two_albums_has_a_kind_but_no_album_link() {
    let mut source = library();
    let mut duplicate = source.albums[1].1[0].clone();
    duplicate.album_id = source.albums[2].0.id.clone();
    source.albums[2].1.push(duplicate);
    source.albums[2].0.track_count += 1;
    let dir = tempfile::tempdir().unwrap();
    let kept = Kept {
        source_id: Some("@dev:pyxis".into()),
        queue: Queue {
            now: Some("e1".into()),
            up_next: vec!["d".into()],
            handed_next: None,
        },
        ..Default::default()
    };
    kept.write(dir.path()).unwrap();
    let b = bench_in(dir, source);
    let s = b
        .until("restored duplicate track", |s| {
            s.now.is_some() && s.up_next.first().is_some_and(|t| t.album_id.is_some())
        })
        .await;
    let item = s.now.unwrap().item;
    assert_eq!(item.kind, korri_surface_treaty::SurfaceListeningKind::Track);
    assert_eq!(item.album_id, None);
}

#[tokio::test]
async fn reopening_or_retrying_a_failed_detail_only_reads_missing_tracks() {
    use korri_surface_treaty::SurfaceOpenAlbum;
    for route in ["album", "artist", "refresh"] {
        let source = library();
        source.failed_tracks.lock().unwrap().push("first".into());
        let b = bench_in(tempfile::tempdir().unwrap(), source);
        b.until("catalog", |s| {
            matches!(s.music.albums, Some(SurfaceAlbumShelf::Ready { .. }))
        })
        .await;
        let open = MusicRequest::Open(if route == "album" {
            Collection::Album("first".into())
        } else {
            Collection::Artist("Album credit".into())
        });
        request(&b, open.clone());
        b.until("failed detail", |s| {
            matches!(s.music.open_artist, Some(SurfaceOpenArtist::Problem { .. }))
                || matches!(s.music.open_album, Some(SurfaceOpenAlbum::Problem { .. }))
        })
        .await;
        b.source.failed_tracks.lock().unwrap().clear();
        if route == "refresh" {
            b.session.refresh()
        } else {
            request(&b, open)
        };
        b.until("retried detail", |s| {
            matches!(&s.music.open_artist, Some(SurfaceOpenArtist::Ready {tracks,..}) if tracks.len()==8)
                || matches!(s.music.open_album, Some(SurfaceOpenAlbum::Ready { .. }))
        })
        .await;
        let reads = b.source.asked_tracks.lock().unwrap();
        assert_eq!(reads.iter().filter(|x| *x == "first").count(), 2);
        assert_eq!(reads.len(), if route == "album" { 2 } else { 6 });
    }
}
#[tokio::test]
async fn generic_refresh_retries_failed_catalog_and_history_without_losing_library() {
    let source = library();
    source.albums_down.store(true, Ordering::SeqCst);
    source.history_down.store(true, Ordering::SeqCst);
    let b = bench_in(tempfile::tempdir().unwrap(), source);
    b.until("failed catalog", |s| {
        matches!(s.music.albums, Some(SurfaceAlbumShelf::Problem { .. }))
    })
    .await;
    b.source.albums_down.store(false, Ordering::SeqCst);
    b.session.refresh();
    b.until("only history failed", |s| {
        matches!(s.music.albums, Some(SurfaceAlbumShelf::Ready { .. }))
            && matches!(
                s.music.recently_played,
                Some(SurfaceAlbumShelf::Problem { .. })
            )
    })
    .await;
    b.source.albums_down.store(true, Ordering::SeqCst);
    b.source.history_down.store(false, Ordering::SeqCst);
    b.session.refresh();
    b.until("recovered history", |s| {
        matches!(s.music.albums, Some(SurfaceAlbumShelf::Ready { .. }))
            && matches!(
                s.music.recently_played,
                Some(SurfaceAlbumShelf::Ready { .. })
            )
    })
    .await;
}

#[tokio::test]
async fn reload_replaces_a_disabled_failed_source_without_rereading_its_healthy_sibling() {
    let source = library();
    let mut new_album = source.albums[0].0.clone();
    new_album.id = "replacement".into();
    new_album.track_count = 0;
    source
        .other_catalogs
        .lock()
        .unwrap()
        .insert("@dev:unreachable".into(), Err(SourceError::Unreachable));
    let b = bench_in(tempfile::tempdir().unwrap(), source);
    b.until("failed catalog beside pyxis", |s| {
        matches!(s.music.albums, Some(SurfaceAlbumShelf::Problem { .. }))
    })
    .await;
    // If Reload discards the successful catalogs too, pyxis can no longer answer.
    b.source.albums_down.store(true, Ordering::SeqCst);
    *b.source.other_catalogs.lock().unwrap() =
        BTreeMap::from([("@dev:replacement".into(), Ok(new_album))]);
    b.source.catalog_reads.lock().unwrap().clear();
    b.session.refresh();
    b.until("pyxis and the newly enabled catalog",|s|matches!(&s.music.albums,Some(SurfaceAlbumShelf::Ready{albums}) if albums.len()==6 && albums.iter().any(|a|a.id=="replacement"))).await;
    assert_eq!(
        *b.source.catalog_reads.lock().unwrap(),
        ["@dev:replacement"]
    );
}

#[tokio::test]
async fn reload_hides_music_shelves_when_the_last_failed_source_is_disabled() {
    let source = source();
    source
        .other_catalogs
        .lock()
        .unwrap()
        .insert("@dev:offline".into(), Err(SourceError::Unreachable));
    let b = bench_in(tempfile::tempdir().unwrap(), source);
    b.until("the only source failed", |s| {
        matches!(s.music.albums, Some(SurfaceAlbumShelf::Problem { .. }))
    })
    .await;
    b.source.other_catalogs.lock().unwrap().clear();
    b.session.refresh();
    b.until("no enabled music source", |s| {
        s.music.albums.is_none() && s.music.recently_played.is_none()
    })
    .await;
    assert_eq!(*b.source.catalog_reads.lock().unwrap(), ["@dev:offline"]);
}

#[tokio::test]
async fn the_dev_install_rescan_adds_and_removes_live_sources_without_rereading_healthy_ones() {
    // Dispatch the same local RPC as korri-plugin-dev, not a surface Reload.
    async fn rescan(state: &crate::AppState) {
        let response = crate::dispatch(
            state,
            &crate::authorization::AuthorizationContext::LocalCli,
            crate::RpcRequest::LibraryFoldersRescan(crate::LibraryFoldersRescanRequest {}),
        )
        .await
        .unwrap();
        assert!(matches!(
            response,
            crate::RpcResponse::LibraryFoldersRescan(crate::LibraryFoldersSnapshotOutcome::Ok(_))
        ));
    }
    let root = tempfile::tempdir().unwrap();
    crate::config::test_fixtures::gba(root.path());
    let (state, _) = crate::brain_app_state(
        "test",
        "https://shell.example",
        root.path(),
        root.path().join("private"),
        crate::plugin_policy::RegistrySource::Selected(Arc::new(
            crate::plugin::PluginRegistry::from_installed(vec![]).unwrap(),
        )),
        crate::config::snapshot::ConfigSnapshotCoordinator::new(root.path()),
        Default::default(),
        None,
        None,
        None,
    );
    let b = bench();
    state.listening.get_or_start(|| b.session.clone());
    b.read().await;
    assert!(b.session.snapshot().music.albums.is_none());
    let album: Album = serde_json::from_value(
        json!({"id":"record","title":"Record","artist":"Artist","trackCount":0}),
    )
    .unwrap();
    b.source
        .other_catalogs
        .lock()
        .unwrap()
        .insert("@dev:pyxis-added".into(), Ok(album));
    rescan(&state).await;
    b.until("installed music source",|s|matches!(&s.music.albums,Some(SurfaceAlbumShelf::Ready{albums}) if albums.len()==1 && albums[0].id=="record")).await;
    // Removing and adding a podcast source must not reread the healthy album shelf.
    b.source.podcasts_disabled.store(true, Ordering::SeqCst);
    rescan(&state).await;
    b.until("disabled podcast gone", |s| {
        s.podcasts.is_empty() && s.continue_listening.is_empty()
    })
    .await;
    assert_eq!(b.source.reads.load(Ordering::SeqCst), 1);
    b.source.podcasts_disabled.store(false, Ordering::SeqCst);
    rescan(&state).await;
    b.read().await;
    b.source.other_catalogs.lock().unwrap().clear();
    rescan(&state).await;
    b.until("disabled music gone", |s| s.music.albums.is_none())
        .await;
    assert_eq!(
        *b.source.catalog_reads.lock().unwrap(),
        ["@dev:pyxis-added"]
    );
    assert_eq!(b.source.reads.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn artist_latency_with_five_slow_track_reads() {
    let mut source = library();
    source.track_delay = Duration::from_millis(150);
    let b = bench_in(tempfile::tempdir().unwrap(), source);
    b.until(
        "album shelf",
        |s| matches!(&s.music.albums,Some(SurfaceAlbumShelf::Ready{albums}) if albums.len()==5),
    )
    .await;
    let start = std::time::Instant::now();
    request(
        &b,
        MusicRequest::Open(Collection::Artist("Album credit".into())),
    );
    let first = b
        .until("first ready artist model", |s| {
            matches!(s.music.open_artist, Some(SurfaceOpenArtist::Ready { .. }))
        })
        .await;
    let first_at = start.elapsed();
    let Some(SurfaceOpenArtist::Ready { albums, tracks, .. }) = first.music.open_artist else {
        unreachable!()
    };
    b.until("complete artist model",|s|matches!(&s.music.open_artist,Some(SurfaceOpenArtist::Ready{tracks,..}) if tracks.len()==8)).await;
    let peak = b.source.peak_tracks.load(Ordering::SeqCst);
    eprintln!("artist timing: five albums, 150 ms/read; first ready {first_at:?} ({} albums, {} rows), complete {:?}, peak {peak} reads",albums.len(),tracks.len(),start.elapsed());
    assert_eq!(albums.len(), 5);
    assert!(tracks.is_empty());
    assert_eq!(peak, 4);
}

#[tokio::test]
async fn an_artist_fills_in_album_order_and_never_refetches_ready_or_loading_albums() {
    use korri_surface_treaty::SurfaceOpenAlbum;
    let mut source = library();
    for id in ["new", "first", "undated", "silent"] {
        source
            .track_gates
            .insert(id.into(), Arc::new(tokio::sync::Semaphore::new(0)));
    }
    let mut other = source.albums[0].0.clone();
    other.id = "other".into();
    other.artist = "Other".into();
    other.track_count = 0;
    source.albums.push((other, vec![]));
    let b = bench_in(tempfile::tempdir().unwrap(), source);
    b.until("album shelf", |s| {
        matches!(s.music.albums, Some(SurfaceAlbumShelf::Ready { .. }))
    })
    .await;
    let open = |collection| request(&b, MusicRequest::Open(collection));
    let artist = Collection::Artist("Album credit".into());
    open(Collection::Album("tie".into()));
    b.until("cached album",|s|matches!(&s.music.open_album,Some(SurfaceOpenAlbum::Ready{album,..}) if album.id=="tie")).await;
    open(artist.clone());
    let shown = |s: &Snapshot, expected: &[&str]| matches!(&s.music.open_artist,Some(SurfaceOpenArtist::Ready{artist,albums,tracks}) if artist=="Album credit" && albums.len()==5 && tracks.iter().map(|t|t.item.item_id.as_str()).eq(expected.iter().copied()));
    b.until("all albums and just the cached rows", |s| shown(s, &["d"]))
        .await;
    // The album page joins its pending artist read; the last album in
    // display order answers before the newest. Actual empty release rows count.
    open(Collection::Album("new".into()));
    b.source.track_gates["silent"].add_permits(1);
    b.until("silent album arrived", |s| shown(s, &["d", "muted"]))
        .await;
    b.source.track_gates["new"].add_permits(1);
    b.until("newest album arrived", |s| {
        shown(s, &["n", "d", "muted"])
            && matches!(s.music.open_album, Some(SurfaceOpenAlbum::Ready { .. }))
    })
    .await;
    request(
        &b,
        MusicRequest::Play {
            collection: artist.clone(),
            from: None,
            shuffle: false,
        },
    );
    b.source.track_gates["first"].add_permits(1);
    let partial = b
        .until("one album still pending", |s| {
            shown(s, &["n", "e1", "b", "muted", "c", "d", "muted"])
        })
        .await;
    assert!(
        partial.now.is_none(),
        "Play must not replace the queue with a partial artist"
    );
    b.source.track_gates["undated"].add_permits(1);
    let full = ["n", "e1", "b", "muted", "c", "d", "u", "muted"];
    b.until("complete artist and queue", |s| {
        shown(s, &full) && s.now.is_some() && ids(&s.up_next) == ["e1", "b", "c", "d", "u"]
    })
    .await;
    open(Collection::Artist("Other".into()));
    b.until("other artist",|s|matches!(&s.music.open_artist,Some(SurfaceOpenArtist::Ready{artist,..}) if artist=="Other")).await;
    open(artist);
    b.until("earlier artist immediately complete", |s| shown(s, &full))
        .await;
    let mut reads = b.source.asked_tracks.lock().unwrap().clone();
    reads.retain(|id| id != "other");
    reads.sort();
    assert_eq!(reads, ["first", "new", "silent", "tie", "undated"]);
}
