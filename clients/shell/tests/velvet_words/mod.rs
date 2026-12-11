//! A word shows whole or gives way (#683), at every size the frames cover:
//! the Thor's two windows and the six the package is proven at. Each rule is
//! read from the drawn window, after every press of a walk through it.
//!
//! - A badge is whole and inside its card, or gone; a shelf shows every
//!   system's count or none.
//! - A list's fade never lies over the focused row.
//!
//! Not here: a row's value under its label and the lobby's readout. The
//! harness reads no Text's own width (a hidden measure is compiled away), so
//! those stand on the frames (VELVET_FRAMES) and VelvetRow's rule alone.

use super::*;
use i_slint_backend_testing::{ElementHandle, ElementRoot};
use slint_interpreter::ComponentInstance;

const WORD_SIZES: [(u32, u32); 7] = [
    (1920, 1080),
    (1078, 939),
    (1240, 1080),
    (1280, 720),
    (640, 480),
    (480, 800),
    (320, 240),
];

/// A drawn element's box in the window.
#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn of(e: &ElementHandle) -> Self {
        let at = e.absolute_position();
        let size = e.size();
        Rect {
            x: at.x,
            y: at.y,
            w: size.width,
            h: size.height,
        }
    }
    /// They share more than half a pixel each way.
    fn overlaps(&self, other: &Rect) -> bool {
        self.x + self.w > other.x + 0.5
            && other.x + other.w > self.x + 0.5
            && self.y + self.h > other.y + 0.5
            && other.y + other.h > self.y + 0.5
    }
    fn holds(&self, other: &Rect) -> bool {
        other.x >= self.x - 0.5
            && other.y >= self.y - 0.5
            && other.x + other.w <= self.x + self.w + 0.5
            && other.y + other.h <= self.y + self.h + 0.5
    }
}

fn ided(instance: &ComponentInstance, suffix: &'static str) -> Vec<ElementHandle> {
    instance
        .root_element()
        .query_descendants()
        .match_predicate(move |e| e.id().is_some_and(|id| id.ends_with(suffix)))
        .find_all()
        .into_iter()
        .filter(|e| e.is_valid())
        .collect()
}

fn shown(e: &ElementHandle) -> bool {
    e.is_valid() && !e.is_hidden() && e.computed_opacity() > 0.0
}

/// Play `name`, then `more` presses, at each size, and hand the window after every press to
/// `check` (the window, where it is).
fn walk(
    name: &str,
    more: &[&str],
    check: fn(&ComponentInstance, &str) -> (Vec<String>, usize),
) -> (Vec<String>, usize) {
    install();
    let root = package();
    let views = compile(&root);
    let scenario = scenario(&root, name);
    let mut failures = Vec::new();
    let mut checked = 0;
    for (width, height) in WORD_SIZES {
        let (mut engine, mut korri) = start(&root, &scenario["models"][0], width, height);
        let overlay = korri.model["presentation"]["kind"] == "gameplay-overlay";
        let definition = if overlay {
            views.overlay.clone().unwrap()
        } else {
            views.surface.clone()
        };
        let instance = definition.create().unwrap();
        instance
            .window()
            .set_size(slint::PhysicalSize::new(width, height));
        instance.show().unwrap();
        let mut binder = view::Binder::new(&definition);
        let mut images = ImageCache::new(&root);
        let presses: Vec<String> = scenario["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_owned())
            .chain(more.iter().map(|s| (*s).to_owned()))
            .collect();
        for (n, press) in std::iter::once(None)
            .chain(presses.iter().map(Some))
            .enumerate()
        {
            if let Some(press) = press {
                step(&mut engine, &mut korri, &scenario, press);
            }
            let view = if overlay {
                engine.overlay().unwrap().unwrap()
            } else {
                engine.view().unwrap()
            };
            binder.apply(&instance, &view, &mut images).unwrap();
            for _ in 0..3 {
                render(width, height);
                settle();
            }
            let at = format!("{name} {width}x{height} after {n} presses");
            let (found, count) = check(&instance, &at);
            failures.extend(found);
            checked += count;
        }
        instance.hide().unwrap();
    }
    (failures, checked)
}

/// A shown badge's plate stands inside the card under it; a shelf's counts are all shown or none.
fn badges_whole(instance: &ComponentInstance, at: &str) -> (Vec<String>, usize) {
    let cards: Vec<Rect> = ided(instance, "VelvetTile::card")
        .iter()
        .filter(|e| shown(e))
        .map(Rect::of)
        .collect();
    let card_of = |b: &Rect| cards.iter().find(|card| card.overlaps(b)).copied();
    let mut failures = Vec::new();
    let mut checked = 0;
    for plate in ided(instance, "VelvetBadge::plate")
        .into_iter()
        .filter(shown)
    {
        checked += 1;
        let badge = Rect::of(&plate);
        if let Some(card) = card_of(&badge) {
            if !card.holds(&badge) {
                failures.push(format!(
                    "{at}: a badge ({badge:?}) runs past its card ({card:?})"
                ));
            }
        }
    }
    // A system's count ("2 games"), by the shelf (its card's foot) it stands on: shown or not.
    let count = |label: &str| label.ends_with(" game") || label.ends_with(" games");
    let mut shelves: BTreeMap<i32, (usize, usize)> = BTreeMap::new();
    for words in ided(instance, "VelvetBadge::words") {
        let label = words.accessible_label().unwrap_or_default().to_string();
        let Some(card) = card_of(&Rect::of(&words)) else {
            continue;
        };
        if !count(&label) || card.x < 0.0 {
            continue;
        }
        checked += 1;
        let shelf = shelves
            .entry((card.y + card.h).round() as i32)
            .or_insert((0, 0));
        shelf.0 += 1;
        shelf.1 += usize::from(shown(&words));
    }
    for (foot, (counts, drawn)) in shelves {
        if drawn != 0 && drawn != counts {
            failures.push(format!(
                "{at}: the shelf ending at {foot} shows {drawn} of its {counts} counts"
            ));
        }
    }
    (failures, checked)
}

/// No shown fade lies over the focused row.
fn fades_clear(instance: &ComponentInstance, at: &str) -> (Vec<String>, usize) {
    let Some(focused) = targets::elements(instance)
        .into_iter()
        .find(|e| e.selected && !e.hidden)
    else {
        return (Vec::new(), 0);
    };
    let row = Rect {
        x: focused.x,
        y: focused.y,
        w: focused.w,
        h: focused.h,
    };
    let fades: Vec<Rect> = ["VelvetRows::fade-above", "VelvetRows::fade-below"]
        .into_iter()
        .flat_map(|id| ided(instance, id))
        .filter(shown)
        .map(|e| Rect::of(&e))
        .filter(|fade| fade.h > 0.5)
        .collect();
    let failures = fades
        .iter()
        .filter(|fade| fade.overlaps(&row))
        .map(|fade| format!("{at}: a fade ({fade:?}) lies over the focused row ({row:?})"))
        .collect();
    (failures, fades.len())
}

const DOWN: [&str; 24] = ["down"; 24];

/// Walk each scenario with `more` presses through `check`; fail on what it finds, and when it
/// found nothing to check at all (a renamed id would make the rule pass unread).
fn hold(
    names: &[&str],
    more: &[&str],
    check: fn(&ComponentInstance, &str) -> (Vec<String>, usize),
) {
    let _cpu = sharing();
    let mut failures = Vec::new();
    for name in names {
        let (found, checked) = walk(name, more, check);
        assert!(checked > 0, "{name}: nothing to check");
        failures.extend(found);
    }
    assert!(
        failures.is_empty(),
        "{} failures: {failures:#?}",
        failures.len()
    );
}

#[test]
fn a_badge_is_whole_in_its_card_or_gone() {
    hold(
        &["lobby-systems", "lobby-peer", "lobby"],
        &["right"],
        badges_whole,
    );
}

#[test]
fn a_lists_fade_never_lies_over_the_focused_row() {
    hold(
        &["overlay-stream", "saves", "settings", "launch-settings"],
        &DOWN,
        fades_clear,
    );
}
