//! Force feedback bookkeeping for one seat: the rumble effects a game uploaded
//! to the seat's uinput device, which of them play, and the seat's gain.
//!
//! Timing follows the kernel's memoryless force feedback (`ff-memless.c`):
//! a play of `count` repeats each `delay` then `length`, and length 0 plays
//! until stopped. The level is the sum of every effect that plays now, per
//! motor, saturated, then scaled by the gain.
use std::collections::BTreeMap;

/// Linux `FF_GAIN` full scale; also the gain before a game sets one.
pub const FULL_GAIN: u16 = 0xffff;

/// One uploaded `FF_RUMBLE` effect, as `struct ff_effect` carries it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RumbleEffect {
    pub strong_magnitude: u16,
    pub weak_magnitude: u16,
    pub length_ms: u16,
    pub delay_ms: u16,
}

/// Both motors at one moment.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rumble {
    pub strong_magnitude: u16,
    pub weak_magnitude: u16,
}
impl Rumble {
    pub const OFF: Self = Self {
        strong_magnitude: 0,
        weak_magnitude: 0,
    };
    pub fn is_off(self) -> bool {
        self == Self::OFF
    }
}

#[derive(Clone, Copy, Debug)]
struct Play {
    started_ms: u64,
    count: u32,
}

#[derive(Clone, Debug)]
pub struct SeatRumble {
    effects: BTreeMap<i16, RumbleEffect>,
    playing: BTreeMap<i16, Play>,
    gain: u16,
}
impl Default for SeatRumble {
    fn default() -> Self {
        Self {
            effects: BTreeMap::new(),
            playing: BTreeMap::new(),
            gain: FULL_GAIN,
        }
    }
}
impl SeatRumble {
    /// A new effect, or new parameters for an uploaded one. A playing effect
    /// keeps its play and takes the new magnitudes at once.
    pub fn upload(&mut self, id: i16, effect: RumbleEffect) {
        self.effects.insert(id, effect);
    }
    pub fn erase(&mut self, id: i16) {
        self.effects.remove(&id);
        self.playing.remove(&id);
    }
    /// `EV_FF` with an effect id: a count above zero (re)starts the effect,
    /// zero stops it. Play of an effect that was never uploaded is ignored,
    /// as the kernel never sends one.
    pub fn play(&mut self, id: i16, count: i32, now_ms: u64) {
        match u32::try_from(count) {
            Ok(count) if count > 0 && self.effects.contains_key(&id) => {
                self.playing.insert(
                    id,
                    Play {
                        started_ms: now_ms,
                        count,
                    },
                );
            }
            _ => {
                self.playing.remove(&id);
            }
        }
    }
    pub fn set_gain(&mut self, gain: u16) {
        self.gain = gain;
    }
    /// The seat changed owner: nothing the game played before plays on.
    /// Uploaded effects stay, so the game can play them again.
    pub fn stop_all(&mut self) {
        self.playing.clear();
    }
    /// The session ended: stop everything and forget the game's gain.
    pub fn reset(&mut self) {
        self.playing.clear();
        self.gain = FULL_GAIN;
    }
    /// The seat's rumble at `now_ms`. Plays that have ended are dropped.
    pub fn level(&mut self, now_ms: u64) -> Rumble {
        let effects = &self.effects;
        self.playing.retain(|id, play| {
            effects
                .get(id)
                .is_some_and(|effect| !finished(effect, play, now_ms))
        });
        let (mut strong, mut weak) = (0u32, 0u32);
        for (id, play) in &self.playing {
            let effect = self.effects[id];
            if sounding(&effect, play, now_ms) {
                strong += u32::from(effect.strong_magnitude);
                weak += u32::from(effect.weak_magnitude);
            }
        }
        Rumble {
            strong_magnitude: scale(strong, self.gain),
            weak_magnitude: scale(weak, self.gain),
        }
    }
}

fn finished(effect: &RumbleEffect, play: &Play, now_ms: u64) -> bool {
    if effect.length_ms == 0 {
        return false;
    }
    let cycle = u64::from(effect.delay_ms) + u64::from(effect.length_ms);
    now_ms.saturating_sub(play.started_ms) >= cycle * u64::from(play.count)
}

fn sounding(effect: &RumbleEffect, play: &Play, now_ms: u64) -> bool {
    let elapsed = now_ms.saturating_sub(play.started_ms);
    if effect.length_ms == 0 {
        return elapsed >= u64::from(effect.delay_ms);
    }
    let cycle = u64::from(effect.delay_ms) + u64::from(effect.length_ms);
    elapsed % cycle >= u64::from(effect.delay_ms)
}

fn scale(sum: u32, gain: u16) -> u16 {
    let saturated = sum.min(u32::from(u16::MAX));
    (saturated * u32::from(gain) / u32::from(FULL_GAIN)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rumble(strong: u16, weak: u16, length_ms: u16, delay_ms: u16) -> RumbleEffect {
        RumbleEffect {
            strong_magnitude: strong,
            weak_magnitude: weak,
            length_ms,
            delay_ms,
        }
    }
    fn level(strong: u16, weak: u16) -> Rumble {
        Rumble {
            strong_magnitude: strong,
            weak_magnitude: weak,
        }
    }

    #[test]
    fn an_uploaded_effect_rumbles_only_while_it_plays() {
        let mut seat = SeatRumble::default();
        seat.upload(0, rumble(0x8000, 0x4000, 0, 0));
        assert_eq!(seat.level(0), Rumble::OFF);
        seat.play(0, 1, 10);
        assert_eq!(seat.level(10), level(0x8000, 0x4000));
        assert_eq!(seat.level(60_000), level(0x8000, 0x4000));
        seat.play(0, 0, 60_001);
        assert_eq!(seat.level(60_001), Rumble::OFF);
    }

    #[test]
    fn a_timed_effect_ends_by_itself_after_its_delays_and_repeats() {
        let mut seat = SeatRumble::default();
        seat.upload(3, rumble(0xffff, 0, 100, 50));
        seat.play(3, 2, 1_000);
        assert!(seat.level(1_000).is_off(), "delay before the first repeat");
        assert_eq!(seat.level(1_050).strong_magnitude, 0xffff);
        assert_eq!(seat.level(1_149).strong_magnitude, 0xffff);
        assert!(seat.level(1_150).is_off(), "delay before the second repeat");
        assert_eq!(seat.level(1_200).strong_magnitude, 0xffff);
        assert!(seat.level(1_300).is_off(), "both repeats are over");
        // A finished play is forgotten, so a later time does not revive it.
        assert!(seat.level(1_200).is_off());
    }

    #[test]
    fn playing_effects_add_per_motor_and_saturate() {
        let mut seat = SeatRumble::default();
        seat.upload(0, rumble(0xc000, 0x1000, 0, 0));
        seat.upload(1, rumble(0xc000, 0x2000, 0, 0));
        seat.play(0, 1, 0);
        seat.play(1, 1, 0);
        assert_eq!(seat.level(5), level(0xffff, 0x3000));
    }

    #[test]
    fn gain_scales_both_motors_and_reset_restores_full_gain() {
        let mut seat = SeatRumble::default();
        seat.upload(0, rumble(0xffff, 0x8000, 0, 0));
        seat.set_gain(0x8000);
        seat.play(0, 1, 0);
        assert_eq!(seat.level(1), level(0x8000, 0x4000));
        seat.reset();
        assert!(seat.level(2).is_off(), "reset stops play");
        seat.play(0, 1, 3);
        assert_eq!(seat.level(3), level(0xffff, 0x8000), "reset gain is full");
    }

    #[test]
    fn update_changes_a_playing_effect_and_erase_ends_it() {
        let mut seat = SeatRumble::default();
        seat.upload(2, rumble(0x1000, 0x1000, 0, 0));
        seat.play(2, 1, 0);
        seat.upload(2, rumble(0x2000, 0, 0, 0));
        assert_eq!(seat.level(1), level(0x2000, 0));
        seat.erase(2);
        assert!(seat.level(2).is_off());
        seat.play(2, 1, 3);
        assert!(seat.level(3).is_off(), "an erased effect cannot play");
    }

    #[test]
    fn stop_all_keeps_uploads_so_the_game_can_play_again() {
        let mut seat = SeatRumble::default();
        seat.upload(0, rumble(0x4000, 0, 0, 0));
        seat.set_gain(0x8000);
        seat.play(0, 1, 0);
        seat.stop_all();
        assert!(seat.level(1).is_off());
        seat.play(0, 1, 2);
        assert_eq!(seat.level(2), level(0x2000, 0), "gain survives stop_all");
    }

    #[test]
    fn negative_play_counts_stop_like_zero() {
        let mut seat = SeatRumble::default();
        seat.upload(0, rumble(0x4000, 0, 0, 0));
        seat.play(0, 1, 0);
        seat.play(0, -1, 1);
        assert!(seat.level(1).is_off());
    }
}
