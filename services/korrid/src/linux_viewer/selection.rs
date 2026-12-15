//! Which installed plugin is this device's Linux viewer (ADR 0061).
//!
//! `@korri:viewer`, when it is enabled and built from korrid's own viewer
//! contract, runs through the lifecycle socket. A missing or mismatched plugin
//! fails the start; there is no fallback client (ADR 0099).
use super::production::{enabled, immutable_file, production_effects, ViewerPlugin};
use super::socket::SocketLinuxStreamViewer;
use super::{
    CertificateProvision, LinuxStreamViewer, LinuxViewerError, LinuxViewerStatus, LocalSeats,
    StreamProbe, ViewerSettings, ViewerSnapshot,
};
use crate::launcher::plugin_launch::PluginDisplay;
use crate::plugin_installation::EnabledPackage;
use futures::future::BoxFuture;
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path, sync::Arc};

/// The Typeshare output of `contracts/viewer`, as this korrid was built with
/// it. `@korri:viewer` declares the same file from the Korri revision it was
/// built from (`files.treaty`). Equal bytes mean one wire contract. Launch
/// arguments and behaviour are not in this file, so a change to them alone
/// is not caught here: the viewer then fails at start instead.
const TREATY: &[u8] = include_bytes!("../../../../contracts/generated/viewer.ts");
/// The generated treaty is a few KiB; the budget only bounds a hostile file.
/// The plugin folder's treaty file (ADR 0117).
pub(super) const TREATY_FILE: &str = "viewer/treaty";
const TREATY_BUDGET: u64 = 1024 * 1024;

fn error(message: impl ToString) -> LinuxViewerError {
    LinuxViewerError::new(message.to_string())
}

/// The production read of a declared treaty file: an immutable store file,
/// bounded.
pub(super) fn read_immutable(path: &Path) -> std::io::Result<Vec<u8>> {
    if !immutable_file(path) {
        return Err(std::io::Error::other(
            "the declared treaty is not an immutable installed file",
        ));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(TREATY_BUDGET + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > TREATY_BUDGET {
        return Err(std::io::Error::other(
            "the declared treaty exceeds its budget",
        ));
    }
    Ok(bytes)
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Refuses an `@korri:viewer` package that was not built from this korrid's
/// viewer contract. The message names both treaty hashes.
pub(super) fn verify_treaty(
    package: &EnabledPackage,
    read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Result<(), LinuxViewerError> {
    let id = ViewerPlugin::Korri.id();
    let Some(path) = package.files.get(TREATY_FILE) else {
        return Err(error(format!(
            "korrid refuses {id}: it declares no treaty file, so its viewer contract is unknown (korrid's treaty is sha256 {})",
            sha256(TREATY)
        )));
    };
    let bytes = read(path).map_err(|cause| {
        error(format!(
            "korrid refuses {id}: its treaty file {} is unreadable: {cause}",
            path.display()
        ))
    })?;
    if bytes != TREATY {
        return Err(error(format!(
            "korrid refuses {id}: it was built from a different viewer contract (its treaty is sha256 {}, korrid's is sha256 {})",
            sha256(&bytes),
            sha256(TREATY)
        )));
    }
    Ok(())
}

/// Requires the enabled Rust viewer and korrid's exact treaty.
pub(super) fn select(
    packages: &[EnabledPackage],
    read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Result<ViewerPlugin, LinuxViewerError> {
    let package = enabled(packages, ViewerPlugin::Korri)?.ok_or_else(|| {
        error(
            "@korri:viewer is not enabled; install and enable a compatible Korri viewer to stream",
        )
    })?;
    verify_treaty(package, read)?;
    Ok(ViewerPlugin::Korri)
}

type Choose = Arc<dyn Fn() -> Result<ViewerPlugin, LinuxViewerError> + Send + Sync>;

/// The daemon's Linux viewer. The certificate broker, the occupied seats and
/// the settings renderer are the caller's; everything else is production.
pub fn installed_viewer(
    provision: CertificateProvision,
    local_seats: LocalSeats,
    settings: ViewerSettings,
    probe: StreamProbe,
) -> Arc<dyn LinuxStreamViewer> {
    let effects = production_effects(provision, local_seats, settings, probe);
    let (viewer_uid, _) = crate::host::configured_runtime_identity();
    let display = effects.clone();
    let start = effects.clone();
    let focus = effects.clone();
    let stop = effects.clone();
    let korri = SocketLinuxStreamViewer::new(
        Arc::new(move || display.display()),
        viewer_uid,
        Arc::new(move |launch, address, _display| {
            let effects = start.clone();
            Box::pin(async move { effects.start_lifecycle(&launch, &address).await })
        }),
        Arc::new(move |launch, background| {
            let effects = focus.clone();
            Box::pin(async move { effects.mutate(&launch, Some(background)).await })
        }),
        Arc::new(move |launch| {
            let effects = stop.clone();
            Box::pin(async move { effects.end_unit(&launch).await })
        }),
    );
    Arc::new(InstalledLinuxStreamViewer::new(
        Arc::new(korri),
        Arc::new(|| {
            let packages = crate::plugin_policy::installed_packages();
            select(&packages, &read_immutable)
        }),
    ))
}

/// Checks the installed plugin at each start. All lifecycle operations stay
/// with the socket adapter even when the plugin is disabled during a stream.
pub(super) struct InstalledLinuxStreamViewer {
    korri: Arc<dyn LinuxStreamViewer>,
    choose: Choose,
}

impl InstalledLinuxStreamViewer {
    pub(super) fn new(korri: Arc<dyn LinuxStreamViewer>, choose: Choose) -> Self {
        Self { korri, choose }
    }
    async fn choose(&self) -> Result<ViewerPlugin, LinuxViewerError> {
        let choose = self.choose.clone();
        tokio::task::spawn_blocking(move || choose())
            .await
            .map_err(error)?
    }
}

impl LinuxStreamViewer for InstalledLinuxStreamViewer {
    fn first_frame<'a>(
        &'a self,
        launch: &'a str,
    ) -> BoxFuture<
        'a,
        Result<
            tokio::sync::watch::Receiver<crate::linux_viewer::ViewerFirstFrame>,
            LinuxViewerError,
        >,
    > {
        self.korri.first_frame(launch)
    }
    fn change_signal(&self) -> Option<Arc<tokio::sync::Notify>> {
        self.korri.change_signal()
    }
    fn display(&self) -> Option<PluginDisplay> {
        self.korri.display()
    }
    fn start<'a>(
        &'a self,
        launch: &'a str,
        address: &'a str,
        display: Option<PluginDisplay>,
    ) -> BoxFuture<'a, Result<(), LinuxViewerError>> {
        Box::pin(async move {
            let plugin = self.choose().await?;
            eprintln!("korrid viewer: launch {launch} uses {}", plugin.id());
            self.korri.start(launch, address, display).await
        })
    }
    fn status<'a>(
        &'a self,
        launch: &'a str,
    ) -> BoxFuture<'a, Result<LinuxViewerStatus, LinuxViewerError>> {
        Box::pin(async move { self.korri.status(launch).await })
    }
    fn background<'a>(&'a self, launch: &'a str) -> BoxFuture<'a, Result<(), LinuxViewerError>> {
        Box::pin(async move { self.korri.background(launch).await })
    }
    fn resume_and_focus<'a>(
        &'a self,
        launch: &'a str,
    ) -> BoxFuture<'a, Result<(), LinuxViewerError>> {
        Box::pin(async move { self.korri.resume_and_focus(launch).await })
    }
    fn stop<'a>(&'a self, launch: &'a str) -> BoxFuture<'a, Result<(), LinuxViewerError>> {
        Box::pin(async move { self.korri.stop(launch).await })
    }
    fn snapshot<'a>(
        &'a self,
        launch: &'a str,
    ) -> BoxFuture<'a, Result<Option<ViewerSnapshot>, LinuxViewerError>> {
        Box::pin(async move { self.korri.snapshot(launch).await })
    }
    fn resize<'a>(
        &'a self,
        launch: &'a str,
        connection: &'a str,
        display: PluginDisplay,
    ) -> BoxFuture<'a, Result<(), LinuxViewerError>> {
        Box::pin(async move { self.korri.resize(launch, connection, display).await })
    }
    fn apply<'a>(
        &'a self,
        launch: &'a str,
        control: &'a str,
        value: Option<korri_surface_treaty::SurfaceGameplayControlValue>,
    ) -> BoxFuture<'a, Result<(), LinuxViewerError>> {
        Box::pin(async move { self.korri.apply(launch, control, value).await })
    }
    fn notice<'a>(
        &'a self,
        launch: &'a str,
        message: &'a str,
    ) -> BoxFuture<'a, Result<(), LinuxViewerError>> {
        Box::pin(async move { self.korri.notice(launch, message).await })
    }
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
