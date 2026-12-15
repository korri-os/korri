//! The holder changes a running stream's bitrate (ADR 0125). Its reach
//! connection to the viewer judges the path (`federation::reach::rate`);
//! this finds that viewer's stream in Sunshine, as a resize does, through the
//! client certificate this holder provisioned for the viewer's device.
use super::{certificate_worker_failure, HostRuntime};
use crate::federation::reach::{BitrateChange, BitrateSink};
use std::sync::Arc;

impl HostRuntime {
    /// Sunshine's answer for the running stream of `device`'s client
    /// certificate. Busy certificate control is a refusal: nothing changed.
    pub(crate) async fn stream_bitrate(&self, device: String, kbps: u32) -> BitrateChange {
        let grant = crate::authorization::Authorization::stream_client_grant(
            &self.private_state_root,
            &device,
        );
        let Ok(Some((host_uuid, client_certificate))) = grant else {
            return BitrateChange::Unavailable;
        };
        let Ok(permit) = self.certificate_control_permit() else {
            return BitrateChange::Refused;
        };
        let adapter = Arc::clone(&self.moonlight_certificate);
        let answer = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            adapter.bitrate(&host_uuid, &client_certificate, kbps)
        })
        .await
        .map_err(certificate_worker_failure);
        match answer {
            Ok(Ok(change)) => change,
            // No answer read: Sunshine may still change the encoder. The
            // next tick judges what the stream does.
            Ok(Err(failure)) | Err(failure) => {
                eprintln!("korrid: stream bitrate unknown: {}", failure.code);
                BitrateChange::Refused
            }
        }
    }

    /// The reach transport's way to this holder's Sunshine.
    pub(crate) fn stream_bitrate_sink(&self) -> BitrateSink {
        let host = self.clone();
        Arc::new(move |device, kbps| {
            let host = host.clone();
            Box::pin(async move { host.stream_bitrate(device, kbps).await })
        })
    }
}

/// A holder's korrid gives its reach transport the way to Sunshine; a brain
/// has no Sunshine and gives none.
pub(crate) fn install(state: &crate::AppState, directory: &crate::federation::FederationDirectory) {
    if let crate::ServerMode::Host(host) = &state.mode {
        directory.set_stream_bitrate(host.stream_bitrate_sink());
    }
}
