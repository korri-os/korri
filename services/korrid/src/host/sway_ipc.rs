//! Bounded native i3/Sway IPC. A failed exchange discards its connection.
//!
//! Reads can reconnect on the next observation. Commands are never replayed:
//! losing their reply does not mean the compositor did not apply them.

use std::{
    io::{self, Read, Write},
    os::unix::{
        fs::{FileTypeExt, MetadataExt},
        net::UnixStream,
    },
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

const MAGIC: &[u8; 6] = b"i3-ipc";
const MAX_PAYLOAD: usize = 4 * 1024 * 1024;
const OUTPUT_EVENT: u32 = 0x8000_0001;
const WINDOW_EVENT: u32 = 0x8000_0003;

#[derive(Debug, PartialEq, Eq)]
struct SocketStamp {
    device: u64,
    inode: u64,
    owner: u32,
    group: u32,
    mode: u32,
    changed: (i64, i64),
}

impl SocketStamp {
    fn read(path: &std::path::Path) -> io::Result<Self> {
        let metadata = std::fs::metadata(path)?;
        if !metadata.file_type().is_socket() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Sway path is not a socket",
            ));
        }
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            owner: metadata.uid(),
            group: metadata.gid(),
            mode: metadata.mode(),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

#[derive(Debug)]
pub(super) struct SwayIpc {
    socket: PathBuf,
    timeout: Duration,
    stream: Mutex<Option<(SocketStamp, UnixStream)>>,
}

impl SwayIpc {
    pub(super) fn new(socket: PathBuf, timeout: Duration) -> io::Result<Self> {
        if !socket.is_absolute() || timeout.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "absolute Sway socket and positive timeout required",
            ));
        }
        Ok(Self {
            socket,
            timeout,
            stream: Mutex::new(None),
        })
    }

    fn connect(&self, deadline: Instant) -> io::Result<UnixStream> {
        let socket = socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None)?;
        socket.connect_timeout(
            &socket2::SockAddr::unix(&self.socket)?,
            remaining(deadline)?,
        )?;
        Ok(socket.into())
    }

    /// Window and output events. Events have their own connection; they
    /// must never consume command replies.
    pub(super) fn subscribe_events(&self) -> io::Result<SwayEvents> {
        let deadline = Instant::now() + self.timeout;
        let stamp = SocketStamp::read(&self.socket)?;
        let mut stream = self.connect(deadline)?;
        if SocketStamp::read(&self.socket)? != stamp {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Sway socket changed during subscription",
            ));
        }
        let reply = exchange(&mut stream, deadline, 2, br#"["window","output"]"#)?;
        #[derive(serde::Deserialize)]
        struct Reply {
            success: bool,
        }
        let reply: Reply = serde_json::from_str(&reply)?;
        if !reply.success {
            return Err(io::Error::other("Sway refused event subscription"));
        }
        Ok(SwayEvents {
            stream,
            timeout: self.timeout,
            socket: self.socket.clone(),
            stamp,
        })
    }

    pub(super) fn request(&self, kind: u32, payload: &[u8]) -> io::Result<String> {
        if payload.len() > MAX_PAYLOAD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Sway request exceeds limit",
            ));
        }
        let mut connection = self
            .stream
            .lock()
            .map_err(|_| io::Error::other("Sway connection lock poisoned"))?;
        let deadline = Instant::now() + self.timeout;
        // An established Unix connection survives chmod and ACL revocation.
        // Reconnect when socket authority changes so the kernel checks the
        // current permissions, just as it did for each former helper process.
        let stamp = SocketStamp::read(&self.socket)?;
        if connection
            .as_ref()
            .is_some_and(|(previous, _)| previous != &stamp)
        {
            *connection = None;
        }
        if connection.is_none() {
            let stream = self.connect(deadline)?;
            if SocketStamp::read(&self.socket)? != stamp {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Sway socket changed during connection",
                ));
            }
            *connection = Some((stamp, stream));
        }
        let result = exchange(
            &mut connection.as_mut().expect("connected").1,
            deadline,
            kind,
            payload,
        );
        if result.is_err() {
            *connection = None;
        }
        result
    }
}

#[derive(Debug)]
pub(super) struct SwayEvents {
    stream: UnixStream,
    timeout: Duration,
    socket: PathBuf,
    stamp: SocketStamp,
}

impl SwayEvents {
    pub(super) fn next(
        &mut self,
        wait: Duration,
    ) -> io::Result<Option<super::compositor_focus::CompositorEvent>> {
        use super::compositor_focus::CompositorEvent;
        use std::os::fd::AsRawFd;
        if SocketStamp::read(&self.socket)? != self.stamp {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Sway socket authority changed",
            ));
        }
        let mut poll = libc::pollfd {
            fd: self.stream.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ready =
            unsafe { libc::poll(&mut poll, 1, wait.as_millis().min(i32::MAX as u128) as i32) };
        if ready < 0 {
            return Err(io::Error::last_os_error());
        }
        if ready == 0 {
            return Ok(None);
        }
        // Once a frame begins, bound the whole read. An incomplete frame retires
        // this subscription rather than interpreting its tail as a new header.
        // Sway's output event carries only `{"change":"unspecified"}`.
        let (kind, payload) =
            read_frame_of(&mut self.stream, Instant::now() + self.timeout, |kind| {
                matches!(kind, OUTPUT_EVENT | WINDOW_EVENT)
            })?;
        Ok(Some(match kind {
            OUTPUT_EVENT => CompositorEvent::Output,
            _ => CompositorEvent::Window(payload),
        }))
    }
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|duration| !duration.is_zero())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "Sway IPC deadline exceeded"))
}

fn read_exact(stream: &mut UnixStream, mut output: &mut [u8], deadline: Instant) -> io::Result<()> {
    while !output.is_empty() {
        stream.set_read_timeout(Some(remaining(deadline)?))?;
        match stream.read(output) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Sway IPC closed",
                ))
            }
            Ok(count) => output = &mut output[count..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn exchange(
    stream: &mut UnixStream,
    deadline: Instant,
    kind: u32,
    payload: &[u8],
) -> io::Result<String> {
    let mut request = Vec::with_capacity(14 + payload.len());
    request.extend_from_slice(MAGIC);
    request.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    request.extend_from_slice(&kind.to_le_bytes());
    request.extend_from_slice(payload);
    let mut rest = request.as_slice();
    while !rest.is_empty() {
        stream.set_write_timeout(Some(remaining(deadline)?))?;
        match stream.write(rest) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "Sway IPC write stopped",
                ))
            }
            Ok(count) => rest = &rest[count..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
            Err(error) => return Err(error),
        }
    }
    read_frame(stream, deadline, kind)
}

fn read_frame(stream: &mut UnixStream, deadline: Instant, kind: u32) -> io::Result<String> {
    read_frame_of(stream, deadline, |reply_kind| reply_kind == kind).map(|(_, reply)| reply)
}

/// One frame whose type `accept` allows, with that type.
fn read_frame_of(
    stream: &mut UnixStream,
    deadline: Instant,
    accept: impl Fn(u32) -> bool,
) -> io::Result<(u32, String)> {
    let mut header = [0; 14];
    read_exact(stream, &mut header, deadline)?;
    let length = u32::from_le_bytes(header[6..10].try_into().expect("length field")) as usize;
    let reply_kind = u32::from_le_bytes(header[10..14].try_into().expect("type field"));
    if &header[..6] != MAGIC || !accept(reply_kind) || length > MAX_PAYLOAD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Sway IPC reply header",
        ));
    }
    let mut reply = vec![0; length];
    read_exact(stream, &mut reply, deadline)?;
    String::from_utf8(reply)
        .map(|reply| (reply_kind, reply))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
#[path = "sway_ipc_tests.rs"]
mod tests;
