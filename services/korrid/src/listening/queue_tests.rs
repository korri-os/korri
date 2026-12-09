use super::*;

fn ep(id: &str, day: Option<f64>, played: bool) -> Episode {
    Episode {
        id: id.into(),
        published_at: day,
        played,
    }
}

// Newest first, as ossicle returns them.
fn feed() -> Vec<Episode> {
    vec![
        ep("e5", Some(5.0), false),
        ep("e4", Some(4.0), true),
        ep("e3", Some(3.0), false),
        ep("e2", Some(2.0), false),
        ep("undated", None, false),
        ep("e1", Some(1.0), false),
    ]
}

#[test]
fn play_replaces_with_later_unplayed_episodes_forward_in_time() {
    let q = play(&feed(), "e2").unwrap();
    assert_eq!(q.now.as_deref(), Some("e2"));
    // e4 is played, so skipped; undated and older ones never follow.
    assert_eq!(q.up_next, vec!["e3", "e5"]);
}

#[test]
fn the_newest_has_nothing_after_it_so_listening_stops() {
    let mut q = play(&feed(), "e5").unwrap();
    assert!(q.up_next.is_empty());
    assert_eq!(q.ended(), None);
    assert!(q.is_empty());
}

#[test]
fn an_unknown_item_plays_nothing() {
    assert_eq!(play(&feed(), "missing"), None);
}

#[test]
fn ended_starts_the_next_then_stops() {
    let mut q = play(&feed(), "e2").unwrap();
    assert_eq!(q.ended().as_deref(), Some("e3"));
    assert_eq!(q.ended().as_deref(), Some("e5"));
    assert_eq!(q.ended(), None);
}

#[test]
fn switched_moves_on_and_drops_what_came_before() {
    let mut q = play(&feed(), "e1").unwrap();
    assert_eq!(q.up_next, vec!["e2", "e3", "e5"]);
    q.handed_next = Some("e2".into());
    assert!(q.switched("e2"));
    assert_eq!(q.now.as_deref(), Some("e2"));
    assert_eq!(q.up_next, vec!["e3", "e5"]);
    assert_eq!(q.handed_next, None);
}

#[test]
fn a_handed_next_that_was_removed_is_reported_for_skipping() {
    let mut q = play(&feed(), "e1").unwrap();
    q.handed_next = Some("e2".into());
    assert!(q.remove("e2"));
    assert!(!q.switched("e2"));
}

#[test]
fn jump_drops_the_items_before_it() {
    let mut q = play(&feed(), "e1").unwrap();
    assert!(q.jump("e3"));
    assert_eq!(q.now.as_deref(), Some("e3"));
    assert_eq!(q.up_next, vec!["e5"]);
    assert!(!q.jump("e2"));
}

#[test]
fn the_queue_round_trips_for_the_state_record() {
    let q = play(&feed(), "e2").unwrap();
    let text = serde_json::to_string(&q).unwrap();
    assert_eq!(serde_json::from_str::<Queue>(&text).unwrap(), q);
}
