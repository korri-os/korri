//! Narrow, ungrabbed access to physical system-key nodes, independent of InputPlumber.
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    future::poll_fn,
    io,
    os::{
        fd::AsRawFd,
        unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    task::Poll,
    time::{Duration, Instant},
};

use crate::devices::InputEventStream;
use evdev::{raw_stream::RawDevice, EventType};

// Linux input-event-codes.h: KEY_1..KEY_0, Q..P, A..L, Z..M, SPACE, ENTER.
// Explicitly omit punctuation and media keys: Consumer Control nodes are allowed.
pub const TYPING_KEYS: &[u16] = &[
    2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 30, 31, 32, 33, 34, 35,
    36, 37, 38, 44, 45, 46, 47, 48, 49, 50, 57, 28,
];

pub fn eligible_keys(keys: &[u16]) -> bool {
    keys.iter().any(|key| matches!(key, 114 | 115))
        && !keys.iter().any(|key| TYPING_KEYS.contains(key))
}

const KEY_F24: u16 = 194;

fn ayn_node(sysfs: &Path) -> bool {
    sysfs
        .components()
        .any(|part| part.as_os_str() == "gpio-keys-ayn")
}

/// The device's dedicated display key node (ADR 0086). The ACL helper grants
/// inputd read access to it as to a volume-key node.
pub fn thor_ayn(keys: &[u16], sysfs: &Path) -> bool {
    keys == [KEY_F24] && ayn_node(sysfs)
}

pub fn is_uinput(sys_root: &Path, path: &Path) -> bool {
    path.starts_with(sys_root.join("devices/virtual/input"))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemKeyDevice {
    pub id: String,
    pub path: PathBuf,
    sysfs: PathBuf,
    rdev: u64,
}

/// Discovery reads only public sysfs facts. Open validates the descriptor again.
pub fn discover(sys_root: &Path, device_root: &Path) -> io::Result<Vec<SystemKeyDevice>> {
    let mut devices = Vec::new();
    for entry in fs::read_dir(sys_root.join("class/input"))? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(number) = name.to_str().and_then(|s| s.strip_prefix("event")) else {
            continue;
        };
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let inspect = || -> Option<SystemKeyDevice> {
            let sysfs = fs::canonicalize(entry.path()).ok()?;
            if !sysfs.starts_with(sys_root.join("devices")) || is_uinput(sys_root, &sysfs) {
                return None;
            }
            let capabilities = entry.path().join("device/capabilities");
            let events = crate::source_topology::parse_bitmap(
                &fs::read_to_string(capabilities.join("ev")).ok()?,
            )?;
            if !crate::source_topology::bitmap_has(&events, 1) {
                return None;
            }
            let bitmap = crate::source_topology::parse_bitmap(
                &fs::read_to_string(capabilities.join("key")).ok()?,
            )?;
            let keys = (0..=0x2ff)
                .filter(|key| crate::source_topology::bitmap_has(&bitmap, usize::from(*key)))
                .collect::<Vec<u16>>();
            if !eligible_keys(&keys) && !thor_ayn(&keys, &sysfs) {
                return None;
            }
            let dev = fs::read_to_string(entry.path().join("dev")).ok()?;
            let (major, minor) = dev.trim().split_once(':')?;
            let rdev = libc::makedev(major.parse().ok()?, minor.parse().ok()?);
            Some(SystemKeyDevice {
                id: format!(
                    "system-keys:{}",
                    sysfs.strip_prefix(sys_root).ok()?.display()
                ),
                path: device_root.join(name.clone()),
                sysfs,
                rdev,
            })
        };
        if let Some(device) = inspect() {
            devices.push(device);
        }
    }
    devices.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(devices)
}

fn open(expected: &SystemKeyDevice, sys_root: &Path) -> io::Result<InputEventStream> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(&expected.path)?;
    let metadata = file.metadata()?;
    let sysfs = fs::canonicalize(sys_root.join(format!(
        "dev/char/{}:{}",
        libc::major(metadata.rdev()),
        libc::minor(metadata.rdev())
    )))?;
    if !metadata.file_type().is_char_device()
        || metadata.rdev() != expected.rdev
        || sysfs != expected.sysfs
        || is_uinput(sys_root, &sysfs)
    {
        return Err(io::Error::other("system key descriptor identity changed"));
    }
    let device = RawDevice::from_fd(file.into())?;
    let keys = device
        .supported_keys()
        .map(|keys| keys.iter().map(|k| k.0).collect::<Vec<_>>())
        .unwrap_or_default();
    let ayn = thor_ayn(&keys, &sysfs);
    if !device.supported_events().contains(EventType::KEY) || !(eligible_keys(&keys) || ayn) {
        return Err(io::Error::other(
            "system key descriptor capabilities changed",
        ));
    }
    // EV_SYN's mask is the event-type mask, not the SYN code mask (evdev ABI).
    // The masks only narrow what the kernel queues; `SystemKey::from_key`
    // drops every other code. The Thor's kernel (7.3.5) refuses EVIOCSMASK
    // with EINVAL on every node (measured 2026-12-10), so that refusal
    // leaves the node unmasked rather than unread.
    tolerate_unsupported_mask(set_mask(device.as_raw_fd(), 0, &[0b11]))?;
    let mut keys = [0u8; KEY_F24 as usize / 8 + 1];
    let allowed: &[u16] = if ayn { &[KEY_F24] } else { &[114, 115] };
    for &key in allowed {
        keys[usize::from(key / 8)] |= 1 << (key % 8);
    }
    tolerate_unsupported_mask(set_mask(device.as_raw_fd(), 1, &keys))?;
    Ok(Box::pin(device.into_event_stream()?))
}

fn tolerate_unsupported_mask(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.raw_os_error() == Some(libc::EINVAL) => Ok(()),
        other => other,
    }
}

fn set_mask(fd: i32, event_type: u32, codes: &[u8]) -> io::Result<()> {
    #[repr(C)]
    struct InputMask {
        event_type: u32,
        codes_size: u32,
        codes_ptr: u64,
    }
    let mask = InputMask {
        event_type,
        codes_size: codes.len() as u32,
        codes_ptr: codes.as_ptr() as u64,
    };
    // _IOW('E', 0x93, struct input_mask), fixed-size Linux UAPI on both targets.
    if unsafe { libc::ioctl(fd, 0x40104593, &mask) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

struct Opened {
    descriptor: SystemKeyDevice,
    events: InputEventStream,
}
#[derive(Default)]
pub struct SystemKeys {
    opened: BTreeMap<String, Opened>,
    cursor: usize,
    display_key: DisplayKey,
}

pub enum SystemKeyEvent {
    Key { id: String, code: u16, value: i32 },
    Lost { id: String },
    DisplayKey(DisplayKeyAction),
}

/// A raw key from one system-key node, before the display key's timing.
pub enum SystemKey {
    Key {
        id: String,
        code: u16,
        value: i32,
    },
    /// The device's dedicated display key: 1 press, 0 release, 2 repeat.
    DisplayKey {
        value: i32,
    },
}

impl SystemKey {
    pub fn from_key(id: String, ayn: bool, code: u16, value: i32) -> Option<Self> {
        match code {
            KEY_F24 if ayn => Some(Self::DisplayKey { value }),
            114 | 115 if !ayn => Some(Self::Key { id, code, value }),
            _ => None,
        }
    }
}

/// ADR 0086 (amended 2026-12-10): a tap and a hold on the display key are two
/// actions. The hold fires when the key has been down this long, not on release.
pub const DISPLAY_KEY_HOLD: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayKeyAction {
    /// Released before the hold: the display menu (next slice; the swap until then).
    Tap,
    /// Down for `DISPLAY_KEY_HOLD`: the companion display's power.
    Hold,
}

/// Tokio's clock, so a paused test clock drives the hold too.
fn now() -> Instant {
    tokio::time::Instant::now().into_std()
}

/// The display key's own timing. One press gives one action: a tap on an
/// early release, or a hold once the key has been down `DISPLAY_KEY_HOLD`.
#[derive(Debug, Default)]
pub struct DisplayKey {
    pressed: Option<Instant>,
    held: bool,
}

impl DisplayKey {
    pub fn key(&mut self, value: i32, now: Instant) -> Option<DisplayKeyAction> {
        match value {
            1 if self.pressed.is_none() => {
                self.pressed = Some(now);
                self.held = false;
                None
            }
            0 => {
                let pressed = self.pressed.take();
                let early = pressed.is_some_and(|at| now < at + DISPLAY_KEY_HOLD);
                // A release that comes late but before the timer ran is a hold.
                match (pressed.is_some(), self.held, early) {
                    (true, false, true) => Some(DisplayKeyAction::Tap),
                    (true, false, false) => Some(DisplayKeyAction::Hold),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// When the hold fires, while the key is down and the hold has not fired.
    pub fn deadline(&self) -> Option<Instant> {
        self.pressed
            .filter(|_| !self.held)
            .map(|at| at + DISPLAY_KEY_HOLD)
    }

    pub fn advance(&mut self, now: Instant) -> Option<DisplayKeyAction> {
        let due = self.deadline().is_some_and(|deadline| now >= deadline);
        if due {
            self.held = true;
        }
        due.then_some(DisplayKeyAction::Hold)
    }

    /// The key's node went away: forget the press, fire nothing.
    pub fn lost(&mut self) {
        *self = Self::default();
    }
}

impl SystemKeys {
    /// Returned source ids must be cleared from shortcut state before more input.
    pub fn reconcile(&mut self, sys_root: &Path, device_root: &Path) -> Vec<String> {
        let devices = match discover(sys_root, device_root) {
            Ok(devices) => devices,
            Err(error) => {
                tracing::warn!(event = "inputd_system_keys_discovery_failed", error_kind = ?error.kind());
                Vec::new()
            }
        };
        let retired = self
            .opened
            .iter()
            .filter(|(_, opened)| !devices.contains(&opened.descriptor))
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in &retired {
            self.opened.remove(id);
        }
        for descriptor in devices {
            if self.opened.contains_key(&descriptor.id) {
                continue;
            }
            match open(&descriptor, sys_root) {
                Ok(events) => {
                    self.opened
                        .insert(descriptor.id.clone(), Opened { descriptor, events });
                }
                Err(error) => {
                    tracing::debug!(event = "inputd_system_keys_open_failed", error_kind = ?error.kind())
                }
            }
        }
        retired
    }

    /// Remains pending with no devices, so it can run independently of controllers.
    pub async fn next_event(&mut self) -> SystemKeyEvent {
        loop {
            let deadline = self.display_key.deadline();
            let opened = &mut self.opened;
            let cursor = &mut self.cursor;
            let polled = poll_fn(|cx| {
                let ids = opened.keys().cloned().collect::<Vec<_>>();
                for offset in 0..ids.len() {
                    let index = (*cursor + offset) % ids.len();
                    if let Poll::Ready(event) = opened
                        .get_mut(&ids[index])
                        .unwrap()
                        .events
                        .as_mut()
                        .poll_next(cx)
                    {
                        *cursor = (index + 1) % ids.len();
                        return Poll::Ready((ids[index].clone(), event));
                    }
                }
                Poll::Pending
            });
            let next = match deadline {
                Some(deadline) => tokio::select! {
                    next = polled => Some(next),
                    _ = tokio::time::sleep_until(deadline.into()) => None,
                },
                None => Some(polled.await),
            };
            let Some((id, event)) = next else {
                if let Some(action) = self.display_key.advance(now()) {
                    return SystemKeyEvent::DisplayKey(action);
                }
                continue;
            };
            match event {
                Some(Ok(event)) if event.event_type().0 == 0 && event.code() != 3 => {}
                Some(Ok(event)) if event.event_type().0 == 1 => {
                    let ayn = ayn_node(&self.opened[&id].descriptor.sysfs);
                    match SystemKey::from_key(id, ayn, event.code(), event.value()) {
                        Some(SystemKey::Key { id, code, value }) => {
                            return SystemKeyEvent::Key { id, code, value }
                        }
                        Some(SystemKey::DisplayKey { value }) => {
                            if let Some(action) = self.display_key.key(value, now()) {
                                return SystemKeyEvent::DisplayKey(action);
                            }
                        }
                        None => {}
                    }
                }
                _ => {
                    if ayn_node(&self.opened[&id].descriptor.sysfs) {
                        self.display_key.lost();
                    }
                    self.opened.remove(&id);
                    return SystemKeyEvent::Lost { id };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[tokio::test]
    async fn dropped_stream_retires_the_source_without_replaying_queued_events() {
        let mut keys = SystemKeys::default();
        let id = "system-keys:gpio".to_owned();
        keys.opened.insert(
            id.clone(),
            Opened {
                descriptor: SystemKeyDevice {
                    id: id.clone(),
                    path: "/dev/input/event0".into(),
                    sysfs: "/sys/devices/gpio/event0".into(),
                    rdev: 0,
                },
                events: Box::pin(futures_util::stream::iter([
                    Ok(evdev::InputEvent::new(1, 114, 1)),
                    Ok(evdev::InputEvent::new(0, 3, 0)),
                    Ok(evdev::InputEvent::new(1, 115, 1)),
                ])),
            },
        );
        assert!(matches!(
            keys.next_event().await,
            SystemKeyEvent::Key {
                code: 114,
                value: 1,
                ..
            }
        ));
        assert!(matches!(keys.next_event().await, SystemKeyEvent::Lost { id: lost } if lost == id));
        assert!(keys.opened.is_empty());
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(10), keys.next_event())
                .await
                .is_err()
        );
    }

    #[test]
    fn a_kernel_without_event_masks_leaves_the_node_readable() {
        let einval = || Err(io::Error::from_raw_os_error(libc::EINVAL));
        assert!(tolerate_unsupported_mask(einval()).is_ok());
        assert!(tolerate_unsupported_mask(Ok(())).is_ok());
        let eperm = Err(io::Error::from_raw_os_error(libc::EPERM));
        assert!(tolerate_unsupported_mask(eperm).is_err());
    }

    #[test]
    fn a_tap_and_a_hold_on_the_display_key_are_two_actions() {
        let start = Instant::now();
        let ms = |n| start + Duration::from_millis(n);
        let mut key = DisplayKey::default();
        // Tap: released before the hold.
        assert_eq!(key.key(1, ms(0)), None);
        assert_eq!(key.deadline(), Some(ms(500)));
        assert_eq!(key.advance(ms(499)), None);
        assert_eq!(key.key(0, ms(200)), Some(DisplayKeyAction::Tap));
        assert_eq!(key.deadline(), None);
        // Hold: fires at the threshold, once, and the release adds nothing.
        assert_eq!(key.key(1, ms(1000)), None);
        assert_eq!(key.key(2, ms(1300)), None);
        assert_eq!(key.advance(ms(1500)), Some(DisplayKeyAction::Hold));
        assert_eq!(key.advance(ms(1600)), None);
        assert_eq!(key.key(0, ms(2500)), None);
        // A late release the timer has not seen yet is still a hold.
        assert_eq!(key.key(1, ms(3000)), None);
        assert_eq!(key.key(0, ms(3600)), Some(DisplayKeyAction::Hold));
        // A lost node forgets the press.
        assert_eq!(key.key(1, ms(4000)), None);
        key.lost();
        assert_eq!(key.key(0, ms(4100)), None);
        // A release with no press fires nothing.
        assert_eq!(key.key(0, ms(5000)), None);
    }

    #[tokio::test(start_paused = true)]
    async fn the_hold_fires_on_the_threshold_while_the_key_is_down() {
        use futures_util::StreamExt;
        let mut keys = SystemKeys::default();
        let id = "system-keys:ayn".to_owned();
        keys.opened.insert(
            id.clone(),
            Opened {
                descriptor: SystemKeyDevice {
                    id: id.clone(),
                    path: "/dev/input/event9".into(),
                    sysfs: "/sys/devices/platform/gpio-keys-ayn/input/input9/event9".into(),
                    rdev: 0,
                },
                events: Box::pin(
                    futures_util::stream::iter([
                        Ok(evdev::InputEvent::new(1, KEY_F24, 1)),
                        Ok(evdev::InputEvent::new(0, 0, 0)),
                    ])
                    .chain(futures_util::stream::pending()),
                ),
            },
        );
        let started = tokio::time::Instant::now();
        assert!(matches!(
            keys.next_event().await,
            SystemKeyEvent::DisplayKey(DisplayKeyAction::Hold)
        ));
        assert!(started.elapsed() >= DISPLAY_KEY_HOLD);
    }

    #[test]
    fn every_typing_key_excludes_a_volume_node() {
        let expected = (2..=11)
            .chain(16..=25)
            .chain(30..=38)
            .chain(44..=50)
            .chain([57, 28])
            .collect::<Vec<_>>();
        assert_eq!(TYPING_KEYS, expected);
        for key in expected {
            assert!(!eligible_keys(&[115, key]));
        }
        assert!(eligible_keys(&[113, 114, 115, 164]));
        assert!(!eligible_keys(&[164]));
    }

    #[test]
    fn discovery_allows_gpio_resin_and_uhid_but_not_typing_or_uinput() {
        let root = tempfile::tempdir().unwrap();
        let sys = root.path();
        fs::create_dir_all(sys.join("class/input")).unwrap();
        for (index, device, keys, ev) in [
            (0, "platform/gpio-keys", vec![115], "3"),
            (1, "platform/resin", vec![114], "3"),
            (2, "virtual/misc/uhid/pad", vec![114, 115, 164], "3"),
            (3, "platform/keyboard", vec![115, 16], "3"),
            (4, "virtual/input/pad", vec![115], "3"),
            (5, "platform/no-ev-key", vec![115], "1"),
            (6, "platform/gpio-keys-ayn", vec![194], "3"),
            (7, "platform/keyboard-f24", vec![194], "3"),
            (8, "virtual/input/gpio-keys-ayn", vec![194], "3"),
        ] {
            let event = sys.join(format!("devices/{device}/input/input{index}/event{index}"));
            fs::create_dir_all(event.join("device/capabilities")).unwrap();
            let mut bitmap = [0u64; 4];
            for key in keys {
                bitmap[key / 64] |= 1 << (key % 64);
            }
            fs::write(
                event.join("device/capabilities/key"),
                bitmap
                    .iter()
                    .rev()
                    .map(|word| format!("{word:x}"))
                    .collect::<Vec<_>>()
                    .join(" "),
            )
            .unwrap();
            fs::write(event.join("device/capabilities/ev"), ev).unwrap();
            fs::write(event.join("dev"), format!("13:{}", 64 + index)).unwrap();
            symlink(&event, sys.join(format!("class/input/event{index}"))).unwrap();
        }
        let found = discover(sys, Path::new("/dev/input")).unwrap();
        assert_eq!(found.len(), 4);
        assert!(found
            .iter()
            .any(|d| d.path == Path::new("/dev/input/event6")));
        assert!(found
            .iter()
            .any(|d| d.path == Path::new("/dev/input/event2")));
    }
}
