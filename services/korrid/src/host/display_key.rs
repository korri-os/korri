//! The device's display key, as local control RPCs (ADR 0086, amended
//! 2026-12-05 and 2026-12-10): a tap swaps display roles until the display
//! menu replaces it; a hold turns the companion display and its touch dark or
//! lit. Only the machine-local control socket reaches them.
use super::display_placement::{CompanionPowerOutcome, DisplaySwapOutcome};
use crate::{AppState, RpcFailure, RpcResponse, RpcSurface, ServerMode};

fn local_host(state: &AppState) -> Result<&super::HostRuntime, String> {
    match (&state.mode, state.rpc_surface) {
        (ServerMode::Host(host), RpcSurface::LocalControl) => Ok(host),
        _ => Err("the display key requires the machine-local control socket".into()),
    }
}

/// `app.displays.swap`: the tap.
pub(crate) async fn swap(state: &AppState) -> RpcResponse {
    let result = match local_host(state) {
        Ok(host) => host.swap_displays().await,
        Err(refused) => Err(refused),
    };
    RpcResponse::DisplaySwap(match result {
        Ok(()) => DisplaySwapOutcome::Ok,
        Err(message) => DisplaySwapOutcome::Err(failure(message)),
    })
}

/// `app.displays.companion.toggle`: the hold.
pub(crate) async fn companion_power(state: &AppState) -> RpcResponse {
    let result = match local_host(state) {
        Ok(host) => host.toggle_companion_power().await,
        Err(refused) => Err(refused),
    };
    RpcResponse::CompanionPower(match result {
        Ok(()) => CompanionPowerOutcome::Ok,
        Err(message) => CompanionPowerOutcome::Err(failure(message)),
    })
}

fn failure(message: String) -> RpcFailure {
    RpcFailure::new("PlacementFailed", message)
}

impl super::HostRuntime {
    pub(crate) async fn swap_displays(&self) -> Result<(), String> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            runtime.control().map_err(|e| e.message)?.swap_displays()
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub(crate) async fn toggle_companion_power(&self) -> Result<(), String> {
        let runtime = self.clone();
        tokio::task::spawn_blocking(move || {
            let control = runtime.control().map_err(|e| e.message)?;
            control.toggle_companion_power()
        })
        .await
        .map_err(|e| e.to_string())?
    }
}
