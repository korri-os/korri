//! A play gets one ULID when first heard, not when its URL is resolved.
use super::music::TrackEvent;
pub(super) fn heard_now(id: &str, album: Option<&str>) -> TrackEvent {
    let time: chrono::DateTime<chrono::Utc> = std::time::SystemTime::now().into();
    // ULID: 48-bit UTC milliseconds and 80 random bits, Crockford base32.
    let mut bits = ((time.timestamp_millis() as u128) << 80) | (rand::random::<u128>() >> 48);
    let mut digits = [0; 26];
    for digit in digits.iter_mut().rev() {
        *digit = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"[(bits & 31) as usize];
        bits >>= 5;
    }
    TrackEvent {
        id: String::from_utf8(digits.to_vec()).unwrap(),
        track_id: id.into(),
        album_id: album.map(str::to_owned),
        device_id: String::new(),
        listened_at: time.to_rfc3339(),
        context: "queue",
        completed: false,
    }
}
