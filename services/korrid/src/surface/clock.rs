//! The local time a surface prints (`SurfaceModel.clockLabel`).
//!
//! The device's time zone can change while korrid runs: every Korri device
//! sets its zone from the network (automatic-timezoned, owner 2026-12-06),
//! and timedated then replaces `/etc/localtime`. glibc's `localtime_r` loads
//! the zone once and keeps it, so each label first calls `tzset`, which reads
//! `TZ` and, when `TZ` is unset, reloads `/etc/localtime` if the file changed.
//! The root's clock tick (every 30 seconds) then shows a new zone within a
//! minute, with no restart.

extern "C" {
    // POSIX; glibc and bionic both export it. The libc crate declares it
    // only for Windows.
    fn tzset();
}

/// Local time now, as the surface should print it.
pub fn clock_label() -> String {
    // SAFETY: time with a null pointer only returns the time.
    label_at(unsafe { libc::time(std::ptr::null_mut()) })
}

/// Local time at `now` (seconds since the Unix epoch) in the zone the system
/// has at this call. An empty label when the time has no local form.
fn label_at(now: libc::time_t) -> String {
    // SAFETY: tzset only updates libc's zone state; localtime_r writes only
    // into the provided struct.
    unsafe {
        tzset();
        let mut local: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut local).is_null() {
            return String::new();
        }
        let hour = local.tm_hour % 12;
        format!(
            "{}:{:02} {}",
            if hour == 0 { 12 } else { hour },
            local.tm_min,
            if local.tm_hour < 12 { "AM" } else { "PM" }
        )
    }
}

/// `SurfaceModel.publishedAt` for a model built at `now`: UTC epoch
/// milliseconds. A clock that reads before the Unix epoch gives no time.
pub fn published_at(now: std::time::SystemTime) -> Option<f64> {
    now.duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|since| since.as_millis() as f64)
}

/// The present as a surface is told it. Both facts are read at one moment
/// and change together, so the time adds no publish of its own.
#[derive(Clone)]
pub(super) struct ClockSample {
    pub(super) label: String,
    pub(super) published_at: Option<f64>,
}

impl ClockSample {
    pub(super) fn now() -> Self {
        Self {
            label: clock_label(),
            published_at: published_at(std::time::SystemTime::now()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::label_at;

    /// 2026-12-07 12:00:00 UTC.
    const NOON_UTC: libc::time_t = 1_796_644_800;

    /// The tests here change the process's `TZ`; one runs at a time.
    static TZ: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Puts `TZ` back as it was when the test ends, also when it fails.
    struct RestoreTz(Option<std::ffi::OsString>);

    impl Drop for RestoreTz {
        fn drop(&mut self) {
            match self.0.take() {
                Some(value) => std::env::set_var("TZ", value),
                None => std::env::remove_var("TZ"),
            }
        }
    }

    #[test]
    fn a_zone_change_shows_in_the_next_label() {
        let _one = TZ.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let _restore = RestoreTz(std::env::var_os("TZ"));
        // POSIX zone rules, so the test needs no zoneinfo files.
        std::env::set_var("TZ", "UTC0");
        assert_eq!(label_at(NOON_UTC), "12:00 PM");
        // America/Denver in December: UTC-7. The process keeps running; only
        // the zone changes, as when timedated sets a new one.
        std::env::set_var("TZ", "MST7");
        assert_eq!(label_at(NOON_UTC), "5:00 AM");
        std::env::set_var("TZ", "UTC0");
        assert_eq!(label_at(NOON_UTC), "12:00 PM");
    }

    #[test]
    fn midnight_and_noon_print_as_twelve() {
        let _one = TZ.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let _restore = RestoreTz(std::env::var_os("TZ"));
        std::env::set_var("TZ", "UTC0");
        assert_eq!(label_at(NOON_UTC - 12 * 3600 + 5 * 60), "12:05 AM");
        assert_eq!(label_at(NOON_UTC + 59 * 60), "12:59 PM");
    }
}
