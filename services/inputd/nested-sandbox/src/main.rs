//! Nested-only exec boundary. Filesystem X sockets are fenced by systemd;
//! Landlock fences abstract Unix sockets without changing IP/netplay networking.
use std::{io, os::unix::process::CommandExt, process::Command};

const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
const LANDLOCK_SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

fn require_abi(abi: libc::c_long) -> Result<(), String> {
    if abi < 6 {
        Err(format!(
            "nested sandbox requires active Landlock ABI >= 6; got {abi}"
        ))
    } else {
        Ok(())
    }
}

fn restrict() -> Result<(), String> {
    // Query first: never silently weaken the boundary on an older kernel/LSM.
    let abi = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<u8>(),
            0,
            LANDLOCK_CREATE_RULESET_VERSION,
        )
    };
    require_abi(abi).map_err(|message| format!("{message}: {}", io::Error::last_os_error()))?;
    let attr = RulesetAttr {
        handled_access_fs: 0,
        handled_access_net: 0,
        scoped: LANDLOCK_SCOPE_ABSTRACT_UNIX_SOCKET,
    };
    let fd = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &attr,
            std::mem::size_of::<RulesetAttr>(),
            0,
        )
    };
    if fd < 0 {
        return Err(format!(
            "create nested Landlock ruleset: {}",
            io::Error::last_os_error()
        ));
    }
    let result = unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            -1
        } else {
            libc::syscall(libc::SYS_landlock_restrict_self, fd, 0) as i32
        }
    };
    let error = io::Error::last_os_error();
    unsafe { libc::close(fd as i32) };
    if result != 0 {
        return Err(format!("enforce nested Landlock ruleset: {error}"));
    }
    Ok(())
}

fn filesystem_display(display: &str) -> Option<String> {
    let number = display.strip_prefix(':')?;
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(format!("unix:/tmp/.X11-unix/X{number}"))
}

fn main() {
    // This executable is static (the Nix build checks PT_INTERP/DT_NEEDED).
    // Capture the payload environment as data, then keep the helper itself
    // clear. Only the payload receives loader variables, after restriction.
    let environment: Vec<_> = std::env::vars_os().collect();
    for (key, _) in &environment {
        std::env::remove_var(key);
    }
    let mut args = std::env::args_os().skip(1);
    let Some(program) = args.next() else {
        eprintln!("usage: korri-nested-sandbox PROGRAM [ARG ...]");
        std::process::exit(2);
    };
    if program == "--check-parent-isolation" {
        let Some(socket) = args.next() else {
            eprintln!("parent isolation check requires a socket path");
            std::process::exit(2);
        };
        // Run by PID 1 with the runtime account's ordinary NSS credentials,
        // not the compositor's service-only group. Covers arbitrary paths,
        // pre-existing public permissions and stale user ACL grants.
        match std::os::unix::net::UnixStream::connect(socket) {
            Err(error) if matches!(error.raw_os_error(), Some(libc::EACCES | libc::EPERM)) => {
                return
            }
            result => {
                eprintln!("parent Wayland isolation failed: runtime account must be denied access, got {result:?}; fix the host ACL/ownership");
                std::process::exit(1);
            }
        }
    }
    if let Err(error) = restrict() {
        eprintln!("korri-nested-sandbox: {error}; refusing to exec");
        std::process::exit(1);
    }
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .envs(environment.iter().cloned());
    // libxcb stops on Landlock's EPERM from its abstract-first attempt.
    // Its standard explicit-path display syntax selects the bound filesystem
    // socket directly; Xlib and x11rb both support this transport spelling.
    if let Some(display) = environment
        .iter()
        .find(|(key, _)| key == "DISPLAY")
        .and_then(|(_, value)| value.to_str())
        .and_then(filesystem_display)
    {
        command.env("DISPLAY", display);
    }
    let error = command.exec();
    eprintln!("korri-nested-sandbox: exec: {error}");
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_filesystem_transport_from_the_published_display_only() {
        assert_eq!(
            filesystem_display(":17").as_deref(),
            Some("unix:/tmp/.X11-unix/X17")
        );
        for value in ["", "localhost:0", ":1.0", ":1 LD_PRELOAD=x", "unix:/tmp/x"] {
            assert_eq!(filesystem_display(value), None);
        }
    }

    #[test]
    fn unsupported_or_disabled_landlock_fails_closed() {
        for abi in -1..6 {
            assert!(require_abi(abi).unwrap_err().contains("ABI >= 6"));
        }
        for abi in 6..10 {
            assert!(require_abi(abi).is_ok());
        }
    }
}
