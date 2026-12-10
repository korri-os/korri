//! The device's display key, as local control RPCs (ADR 0086, amended
//! 2026-12-05 and 2026-12-10): a tap swaps display roles until the display
//! menu replaces it; a hold turns the companion display and its touch dark or
//! lit. Only the machine-local control socket reaches them.
use super::display_placement::{CompanionPowerOutcome, DisplaySwapOutcome};
use crate::{AppState, RpcFailure, RpcRequest, RpcResponse, RpcSurface, ServerMode};

pub(crate) async fn dispatch(state: &AppState, request: &RpcRequest) -> Option<RpcResponse> {
    let host = match (&state.mode, state.rpc_surface) {
        (ServerMode::Host(host), RpcSurface::LocalControl) => Some(host),
        _ => None,
    };
    let refused = "the display key requires the machine-local control socket";
    Some(match request {
        RpcRequest::DisplaySwap(_) => {
            let result = match host {
                Some(host) => host.swap_displays().await,
                None => Err(refused.into()),
            };
            RpcResponse::DisplaySwap(match result {
                Ok(()) => DisplaySwapOutcome::Ok,
                Err(message) => DisplaySwapOutcome::Err(failure(message)),
            })
        }
        RpcRequest::CompanionPower(_) => {
            let result = match host {
                Some(host) => host.toggle_companion_power().await,
                None => Err(refused.into()),
            };
            RpcResponse::CompanionPower(match result {
                Ok(()) => CompanionPowerOutcome::Ok,
                Err(message) => CompanionPowerOutcome::Err(failure(message)),
            })
        }
        _ => return None,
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
