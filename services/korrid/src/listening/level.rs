//! Finding the player's PipeWire stream (ADR 0112, grounded by the aka
//! spikes): a stream node names its client by `client.id`; the client carries
//! `pipewire.sec.pid`, set by the kernel; that process's cgroup names the
//! player's unit. A property the player sets itself is never trusted, and a
//! node id is never identity (ids are reused after a restart).

use serde_json::Value;

/// The node ids of the audio output streams whose client's process runs in
/// `unit`, read from `pw-dump` output and a cgroup lookup.
pub fn player_nodes(
    dump: &Value,
    unit: &str,
    cgroup_of: impl Fn(u32) -> Option<String>,
) -> Vec<u64> {
    let Some(objects) = dump.as_array() else {
        return Vec::new();
    };
    let client_pid = |client: u64| {
        objects.iter().find_map(|object| {
            (object["id"].as_u64() == Some(client)
                && object["type"].as_str() == Some("PipeWire:Interface:Client"))
            .then(|| props(object)["pipewire.sec.pid"].as_u64())
            .flatten()
        })
    };
    objects
        .iter()
        .filter(|object| object["type"].as_str() == Some("PipeWire:Interface:Node"))
        .filter(|node| props(node)["media.class"].as_str() == Some("Stream/Output/Audio"))
        .filter_map(|node| {
            let client = props(node)["client.id"].as_u64()?;
            let pid = u32::try_from(client_pid(client)?).ok()?;
            let cgroup = cgroup_of(pid)?;
            in_unit(&cgroup, unit)
                .then(|| node["id"].as_u64())
                .flatten()
        })
        .collect()
}

fn props(object: &Value) -> &Value {
    &object["info"]["props"]
}

/// Whether a `/proc/<pid>/cgroup` text places the process in `unit`.
pub fn in_unit(cgroup: &str, unit: &str) -> bool {
    cgroup.lines().any(|line| {
        line.rsplit_once(':')
            .map(|(_, path)| path.split('/').any(|part| part == unit))
            .unwrap_or(false)
    })
}

/// A level from 0 to 100 as PipeWire's cubic volume, as `wpctl` sets it
/// (the spike: wpctl 0.30 is stored as 0.027).
pub fn channel_volume(level: f64) -> f64 {
    let linear = level.clamp(0.0, 100.0) / 100.0;
    linear * linear * linear
}

#[cfg(test)]
#[path = "level_tests.rs"]
mod tests;
