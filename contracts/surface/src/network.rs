//! Network: how this device reaches the network, its Wi-Fi and its battery.
//! Re-exported from the crate root; split out of `lib.rs` only to keep files
//! small.

use super::*;

/// How this device reaches the network right now. Grounded in legacy
/// `DeviceNetworkState` (`product/platform/device/device-facts.ts`: kind
/// wifi/ethernet, name, strengthPercent) and NetworkManager's primary
/// connection. `Wired` covers any non-Wi-Fi link NetworkManager reports as up.
/// `strengthPercent` is NetworkManager `AccessPoint.Strength`, 0 to 100.
#[typeshare(serialized_as = "SurfaceNetworkConnectionWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "_tag", rename_all_fields = "camelCase")]
pub enum SurfaceNetworkConnection {
    Offline,
    Wired,
    Wifi {
        ssid: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        strength_percent: Option<u32>,
    },
}

/// One Wi-Fi network as NetworkManager's scan reports it. Access points that
/// share an SSID appear once, at their strongest. `id` is opaque: hand it back
/// unchanged to `ConnectWifi`.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceWifiNetwork {
    pub id: String,
    pub ssid: String,
    /// NetworkManager `AccessPoint.Strength`, 0 to 100.
    pub strength_percent: u32,
    /// True when the access point asks for a key (WPA/RSN flags set).
    pub secured: bool,
    /// True when NetworkManager already holds a saved profile for this SSID,
    /// so connecting needs no password.
    pub known: bool,
}

/// The last connection attempt. Korri hands finished, user-facing copy.
/// `passwordRejected`: NetworkManager rejected the key (state reason
/// no-secrets or supplicant failure). The surface may offer to type it again.
#[typeshare(serialized_as = "SurfaceWifiAttemptWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "_tag", rename_all_fields = "camelCase")]
pub enum SurfaceWifiAttempt {
    Idle,
    Connecting {
        ssid: String,
    },
    Failed {
        ssid: String,
        message: String,
        password_rejected: bool,
    },
}

/// `NoAdapter`: NetworkManager reports no Wi-Fi device on this machine.
/// `Available`: `scanning` while a scan Korri asked for still runs;
/// `networks` strongest first, empty when the last scan found nothing.
#[typeshare(serialized_as = "SurfaceWifiWire")]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "_tag", rename_all_fields = "camelCase")]
pub enum SurfaceWifi {
    NoAdapter,
    Available {
        scanning: bool,
        networks: Vec<SurfaceWifiNetwork>,
        attempt: SurfaceWifiAttempt,
    },
}

/// This device's battery. Grounded in legacy `DeviceBatteryReady`
/// (`product/platform/device/device-facts.ts`: percent, charging) with
/// `percent` made optional (ADR 0094). `charging` is the power_supply
/// `status` "Charging". `percent` (0 to 100) is present only when the
/// device declares its capacity events verified; korrid never publishes a
/// percent that can be stale.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceBattery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<f64>,
    pub charging: bool,
}

/// Present only when this host can read and change the device's network.
#[typeshare]
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceNetwork {
    pub connection: SurfaceNetworkConnection,
    pub wifi: SurfaceWifi,
}
