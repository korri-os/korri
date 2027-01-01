//! One compositor security context per native game launch. The host keeps
//! the close pipe; the game only sees a bind mount of the listening socket.
use std::{
    collections::BTreeMap,
    fs, io,
    os::{
        fd::{AsFd, AsRawFd},
        unix::{
            fs::PermissionsExt,
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use wayland_client::{
    protocol::{wl_callback, wl_registry},
    Connection, Dispatch, EventQueue, QueueHandle,
};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1::WpSecurityContextManagerV1,
    wp_security_context_v1::WpSecurityContextV1,
};

const PREFIX: &str = "native-wayland-";

// The sandbox modifier is korrid's existing bubblewrap switch, not a
// compositor. Every other modifier keeps its previous mount policy.
pub(super) fn eligible(command: &[String]) -> bool {
    use crate::launcher::plugin_launch::{LaunchComposition, PluginLaunchInput};
    command
        .get(1)
        .is_some_and(|word| matches!(word.as_str(), "plugin-launch" | "plugin-prepare"))
        && command
            .get(3)
            .and_then(|word| serde_json::from_str::<PluginLaunchInput>(word).ok())
            .is_some_and(|input| input.runner_id == crate::config::library::PROGRAM_RUNNER)
        && command
            .get(4)
            .and_then(|word| serde_json::from_str::<LaunchComposition>(word).ok())
            .is_some_and(|composition| {
                composition
                    .modifiers
                    .iter()
                    .all(|modifier| modifier.modifier_id == crate::launcher::bubblewrap::SANDBOX)
            })
}

pub(super) fn environment(id: &str) -> [String; 2] {
    [
        format!("--setenv=XDG_RUNTIME_DIR=/run/korri-game-{id}"),
        format!("--setenv=WAYLAND_DISPLAY={}", Listener::display(id)),
    ]
}

#[derive(Clone, Debug, Default)]
pub(super) struct Listeners(Arc<Mutex<BTreeMap<String, Listener>>>);

impl Listeners {
    pub(super) fn retain(&self, id: &str, listener: Listener) {
        self.0.lock().unwrap().insert(id.into(), listener);
    }

    pub(super) fn remove(&self, id: &str) {
        self.0.lock().unwrap().remove(id);
    }
}

#[derive(Debug)]
struct SocketFile(PathBuf);
impl Drop for SocketFile {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0) {
            log::warn!(
                "cannot remove native Wayland listener {}: {error}",
                self.0.display()
            );
        }
    }
}

#[derive(Debug)]
pub(super) struct Listener {
    _close: std::io::PipeWriter,
    file: SocketFile,
}

impl Listener {
    pub(super) fn open(
        root: &Path,
        id: &str,
        parent: Option<&Path>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        super::systemd_unit::validate_launch_id(id)
            .map_err(|error| io::Error::other(error.message))?;
        let parent = parent.ok_or("compositor has no published Wayland socket")?;
        let path = root.join(format!("{PREFIX}{id}"));
        // root is the daemon-private diagnostics directory (0700), created
        // before this call. Only the game unit receives a bind of this inode.
        let socket = UnixListener::bind(&path)?;
        let file = SocketFile(path);
        fs::set_permissions(&file.0, fs::Permissions::from_mode(0o666))?;
        let (read, close) = io::pipe()?;

        let client = socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None)?;
        client.set_nonblocking(true)?;
        client.connect(&socket2::SockAddr::unix(parent)?)?;
        let connection = Connection::from_socket(UnixStream::from(client))?;
        let mut events = connection.new_event_queue();
        let handle = events.handle();
        let mut state = Context::default();
        let registry = connection.display().get_registry(&handle, ());
        sync(&connection, &mut events, &mut state)?;
        let manager: WpSecurityContextManagerV1 = registry.bind(
            state
                .manager
                .ok_or("compositor does not offer wp_security_context_manager_v1")?,
            1,
            &handle,
            (),
        );
        let context = manager.create_listener(socket.as_fd(), read.as_fd(), &handle, ());
        context.set_sandbox_engine("org.korri.Korri".into());
        context.set_app_id("org.korri.NativeProgram".into());
        context.set_instance_id(id.into());
        context.commit();
        context.destroy();
        sync(&connection, &mut events, &mut state)?;
        Ok(Self {
            _close: close,
            file,
        })
    }

    pub(super) fn bind(&self, id: &str) -> String {
        format!("{}:{}", self.file.0.display(), Self::display(id))
    }

    pub(super) fn display(id: &str) -> String {
        format!("/run/korri-game-{id}/wayland-native")
    }
}

/// A previous daemon's close pipes are gone. Unlink all of its listeners,
/// including those of adopted games. Established clients keep their connection.
pub(super) fn clean_leftovers(root: &Path) {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => {
            log::warn!("cannot scan for old native Wayland listeners: {error}");
            return;
        }
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .and_then(|name| name.strip_prefix(PREFIX))
            .is_some_and(|id| super::systemd_unit::validate_launch_id(id).is_ok())
        {
            drop(SocketFile(entry.path()));
        }
    }
}

#[derive(Default)]
struct Context {
    manager: Option<u32>,
    synced: bool,
}

impl Dispatch<wl_registry::WlRegistry, ()> for Context {
    fn event(
        state: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name, interface, ..
            } if interface == "wp_security_context_manager_v1" => state.manager = Some(name),
            wl_registry::Event::GlobalRemove { name } if state.manager == Some(name) => {
                state.manager = None
            }
            _ => (),
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Context {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.synced = true;
    }
}

wayland_client::delegate_noop!(Context: ignore WpSecurityContextManagerV1);
wayland_client::delegate_noop!(Context: ignore WpSecurityContextV1);

fn sync(
    connection: &Connection,
    events: &mut EventQueue<Context>,
    state: &mut Context,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = Instant::now() + Duration::from_secs(1);
    state.synced = false;
    connection.display().sync(&events.handle(), ());
    events.flush()?;
    loop {
        events.dispatch_pending(state)?;
        if state.synced {
            return Ok(());
        }
        let wait = deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            return Err("compositor security-context round trip timed out".into());
        }
        let Some(read) = events.prepare_read() else {
            continue;
        };
        let mut fd = libc::pollfd {
            fd: read.connection_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut fd, 1, wait.as_millis().max(1) as i32) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error.into());
            }
        } else if ready > 0 {
            read.read()?;
        }
    }
}

#[cfg(test)]
#[path = "native_wayland_tests.rs"]
mod tests;
