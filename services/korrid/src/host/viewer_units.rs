//! Viewer-only systemd effects. Public certificates use unit credentials;
//! neither the daemon nor a game unit opens Moonlight's private identity.
use super::*;

const PIN: &str = "moonlight-server.pem";

/// Where a lifecycle viewer binds its socket (ADR 0060). systemd creates the
/// unit's runtime directory and removes it when the unit stops. The viewer
/// creates `control/` inside it itself (clients/viewer/README.md): that name
/// must not exist before the viewer starts.
pub(crate) fn viewer_lifecycle_socket(launch: &str) -> Result<PathBuf, LaunchUnitError> {
    Ok(Path::new("/run")
        .join(runtime_directory(launch)?)
        .join("control/viewer.sock"))
}

/// The unit's own name, as plugin launches name theirs.
fn runtime_directory(launch: &str) -> Result<String, LaunchUnitError> {
    let unit = SystemdLaunchUnitBackend::unit_name(launch)?;
    Ok(unit.trim_end_matches(UNIT_SUFFIX).to_owned())
}

impl SystemdLaunchUnitBackend {
    /// `controller` is korrid's UID for a lifecycle viewer, None for identity bootstrap.
    pub(super) fn viewer_arguments(
        &self,
        launch: &str,
        command: &[String],
        environment: &BTreeMap<String, String>,
        sandbox: &LaunchSandbox,
        certificate: Option<&str>,
        controller: Option<u32>,
    ) -> Result<Vec<String>, LaunchUnitError> {
        if !self.stream_viewer {
            return Err(LaunchUnitError::new(
                LaunchUnitErrorKind::InvalidConfiguration,
                "viewer effects require the viewer sandbox",
            ));
        }
        let mut env = environment.clone();
        if certificate.is_some() {
            // Transient Environment assignments keep %d literal. These units
            // use the system manager, whose credential directory names the unit.
            let unit = Self::unit_name(launch)?;
            env.insert(
                "KORRI_MOONLIGHT_SERVER_CERTIFICATE".into(),
                format!("/run/credentials/{unit}/{PIN}"),
            );
        }
        let mut args = self.launch_arguments_in_sandbox(launch, command, &env, sandbox)?;
        if let Some(certificate) = certificate {
            crate::host::moonlight_certificate::validate_single_pem(certificate).map_err(|_| {
                LaunchUnitError::new(
                    LaunchUnitErrorKind::InvalidConfiguration,
                    "Invalid Moonlight host certificate",
                )
            })?;
            let position = args
                .iter()
                .position(|arg| arg == "--")
                .expect("unit command separator");
            let escaped = certificate
                .replace('\\', "\\\\")
                .replace('\n', "\\n")
                .replace('\r', "\\r");
            args.insert(
                position,
                format!("--property=SetCredential={PIN}:{escaped}"),
            );
        }
        if let Some(controller) = controller {
            let setfacl = self
                .acl_editor
                .as_ref()
                .filter(|path| valid_protected_path(path))
                .ok_or_else(|| {
                    LaunchUnitError::new(
                        LaunchUnitErrorKind::InvalidConfiguration,
                        "a lifecycle viewer needs KORRID_SETFACL",
                    )
                })?;
            let runtime = runtime_directory(launch)?;
            let position = args
                .iter()
                .position(|arg| arg == "--")
                .expect("unit command separator");
            // The viewer refuses a parent that its group or other users can
            // write, and korrid needs search access to reach the socket. systemd
            // applies RuntimeDirectoryMode again before each Exec command, which
            // resets an ACL mask, so the grant follows the main process start.
            // systemd-run returns only after ExecStartPost has finished.
            args.splice(
                position..position,
                [
                    format!("--property=RuntimeDirectory={runtime}"),
                    "--property=RuntimeDirectoryMode=0700".into(),
                    format!(
                        "--property=ExecStartPost={} -m u:{controller}:x /run/{runtime}",
                        setfacl.display()
                    ),
                ],
            );
        }
        Ok(args)
    }
    pub(super) fn run_viewer_bootstrap(
        &self,
        launch: &str,
        command: &[String],
        environment: &BTreeMap<String, String>,
        sandbox: &LaunchSandbox,
    ) -> Result<String, LaunchUnitError> {
        let mut args = self.viewer_arguments(launch, command, environment, sandbox, None, None)?;
        args.splice(
            0..0,
            [
                "--wait".into(),
                "--pipe".into(),
                "--collect".into(),
                "--property=RuntimeMaxSec=15s".into(),
                "--property=UMask=0077".into(),
                "--property=TimeoutStopSec=5s".into(),
            ],
        );
        // run() bounds both output streams to 64 KiB and has a hard deadline.
        let output = match self.run(&self.systemd_run, &args) {
            Ok(output) if output.status.success() => output,
            other => {
                let cause = match other {
                    Err(error) => error.message,
                    _ => "bootstrap helper failed".into(),
                };
                self.stop(launch)?;
                if self.state(launch)? != LaunchUnitState::Completed {
                    return Err(LaunchUnitError::new(
                        LaunchUnitErrorKind::Failed,
                        "Moonlight bootstrap failed and its unit stop was not confirmed",
                    ));
                }
                return Err(LaunchUnitError::new(
                    LaunchUnitErrorKind::Failed,
                    format!("Moonlight identity bootstrap failed: {cause}"),
                ));
            }
        };
        let certificate = String::from_utf8(output.stdout).map_err(|_| {
            LaunchUnitError::new(
                LaunchUnitErrorKind::Protocol,
                "Moonlight bootstrap returned non-text output",
            )
        })?;
        crate::host::moonlight_certificate::validate_single_pem(&certificate).map_err(|_| {
            LaunchUnitError::new(
                LaunchUnitErrorKind::Protocol,
                "Moonlight bootstrap must return exactly one bounded certificate",
            )
        })?;
        Ok(certificate)
    }
}

#[cfg(test)]
#[path = "viewer_units_tests.rs"]
mod tests;
