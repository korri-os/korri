//! ADR 0039: pure layout choice. Runner ids and emulator settings are opaque.
use crate::plugin::{RunnerRecord, SystemRecord};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Display {
    pub name: String,
    pub main: bool,
    /// ADR 0109: the device declares this display its companion display,
    /// where overlay-type panes go. Absent means not the companion, as the
    /// host option `compositor.companionDisplay` defaults to none.
    #[serde(default)]
    pub companion: bool,
    pub unwatched: bool,
    pub mode: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Hardware path, not a compositor input identifier.
    pub touch: Option<String>,
    /// Sway's output transform. After `configured_displays`, `width` and
    /// `height` are the logical (post-transform, post-scale) size every
    /// placement uses; `mode` stays the panel's native mode.
    pub transform: Transform,
    /// Sway's output scale. Absent means 1, the host option's default.
    #[serde(default)]
    pub scale: Scale,
}

/// Sway's output scale in its own steps of 1/120: Sway rounds a configured
/// scale to one (sway/config/output.c), the wp_fractional_scale_v1 step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale(u32);

impl Default for Scale {
    fn default() -> Self {
        Scale(120)
    }
}

impl Scale {
    /// What Sway stores: the configured float, rounded to 1/120, as a float.
    fn value(self) -> f32 {
        (f64::from(self.0) / 120.0) as f32
    }

    /// wlroots' `wlr_output_effective_resolution`: the turned size divided
    /// by the scale in single precision, truncated.
    fn logical(self, side: u32) -> u32 {
        (side as f32 / self.value()) as u32
    }
}

impl<'de> Deserialize<'de> for Scale {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Sway reads the configured value as a float (strtof).
        let configured = f64::deserialize(deserializer)? as f32;
        let steps = (f64::from(configured) * 120.0).round();
        if !steps.is_finite() || steps < 1.0 || steps > f64::from(u16::MAX) {
            return Err(serde::de::Error::custom("invalid display scale"));
        }
        Ok(Scale(steps as u32))
    }
}

impl Serialize for Scale {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(f64::from(self.0) / 120.0)
    }
}

/// Sway's own transform vocabulary (`output <name> transform <t>`); flipped
/// transforms have no device yet.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Transform {
    #[serde(rename = "normal")]
    Normal,
    #[serde(rename = "90")]
    Rotate90,
    #[serde(rename = "180")]
    Rotate180,
    #[serde(rename = "270")]
    Rotate270,
}

impl Transform {
    fn swaps_axes(self) -> bool {
        matches!(self, Transform::Rotate90 | Transform::Rotate270)
    }
}

/// The panel's native size, which its mode names.
fn native_size(display: &Display) -> Option<(u32, u32)> {
    let (size, _) = display.mode.split_once('@')?;
    let (width, height) = size.split_once('x')?;
    let side = |s: &str| {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    Some((side(width)?, side(height)?))
}

/// The size Sway lays a display out in: its native size turned, then scaled.
fn logical_size(display: &Display, (width, height): (u32, u32)) -> (u32, u32) {
    let (width, height) = if display.transform.swaps_axes() {
        (height, width)
    } else {
        (width, height)
    };
    (display.scale.logical(width), display.scale.logical(height))
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub layout: Option<String>,
    pub global: bool,
    pub width: u32,
    pub height: u32,
    pub outputs: Vec<String>,
}

pub fn configured_displays() -> Result<Vec<Display>, String> {
    let Some(value) = std::env::var_os("KORRID_DISPLAYS") else {
        return Ok(Vec::new());
    };
    parse_displays(&value.to_string_lossy())
}

/// The published facts carry the native mode size. Every placement works in
/// Sway's layout space, so turn and scale each display's size here, once.
pub(crate) fn parse_displays(value: &str) -> Result<Vec<Display>, String> {
    let mut displays: Vec<Display> =
        serde_json::from_str(value).map_err(|e| format!("invalid display facts: {e}"))?;
    for display in &mut displays {
        if native_size(display) != Some((display.width, display.height)) {
            return Err("configured mode disagrees with display geometry".into());
        }
        (display.width, display.height) = logical_size(display, (display.width, display.height));
    }
    if displays.iter().filter(|d| d.main).count() != 1
        || displays.iter().filter(|d| d.companion).count() > 1
        || displays.iter().any(|d| {
            (d.main && d.companion)
                || d.width == 0
                || d.height == 0
                || configured_refresh(d).is_err()
                || d.name.is_empty()
                || !d
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return Err("invalid display geometry, main or companion display".into());
    }
    Ok(displays)
}

// Mode is the native Sway value authored in the Nix display option. Validate
// it before inserting it in an IPC command, without maintaining another mode.
fn configured_refresh(display: &Display) -> Result<&str, String> {
    let native = native_size(display)
        .filter(|&native| logical_size(display, native) == (display.width, display.height))
        .ok_or("configured mode disagrees with display geometry")?;
    let prefix = format!("{}x{}@", native.0, native.1);
    let refresh = display
        .mode
        .strip_prefix(&prefix)
        .ok_or("configured mode disagrees with display geometry")?;
    let number = refresh.strip_suffix("Hz").unwrap_or(refresh);
    if number.is_empty()
        || !number.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || !number
            .parse::<f64>()
            .is_ok_and(|n| n.is_finite() && n > 0.0)
    {
        return Err("invalid configured display refresh".into());
    }
    Ok(refresh)
}

// Runtime presentation order, not a change to the physical display facts.
#[derive(Clone, Copy, Default)]
pub(crate) enum DisplayOrder {
    #[default]
    Configured,
    Swapped,
}

impl DisplayOrder {
    pub fn toggled(self) -> Self {
        match self {
            Self::Configured => Self::Swapped,
            Self::Swapped => Self::Configured,
        }
    }

    pub fn displays(
        self,
        mut ds: Vec<Display>,
        outputs: Option<&str>,
    ) -> Result<Vec<Display>, String> {
        let Some([top, bottom]) = watched_stack(&ds) else {
            return Ok(ds);
        };
        let names = outputs.and_then(active_outputs).unwrap_or_default();
        let mut active = [top, bottom]
            .into_iter()
            .filter(|&i| names.contains(&ds[i].name));
        match (active.next(), active.next()) {
            (Some(_), Some(_)) if matches!(self, Self::Swapped) => {
                // Anchor the reversed stack at the same top edge, even if heights differ.
                let y = ds[top].y;
                ds[top].y = i32::try_from(i64::from(y) + i64::from(ds[bottom].height))
                    .map_err(|_| "display position overflow")?;
                ds[bottom].y = y;
                (ds[top].main, ds[bottom].main) = (ds[bottom].main, ds[top].main);
                // ADR 0109: the companion is a role, and the AYN key
                // exchanges roles, so it trades panels with the main one.
                (ds[top].companion, ds[bottom].companion) =
                    (ds[bottom].companion, ds[top].companion);
            }
            (Some(i), None) => {
                let mut only = ds.swap_remove(i);
                only.main = true;
                only.companion = false;
                return Ok(vec![only]);
            }
            (None, _) => ds.retain(|d| d.main),
            _ => {}
        }
        Ok(ds)
    }
}

pub(crate) fn watched_stack(displays: &[Display]) -> Option<[usize; 2]> {
    let mut watched = displays.iter().enumerate().filter(|(_, d)| !d.unwatched);
    let (a, first) = watched.next()?;
    let (b, second) = watched.next()?;
    match watched.next() {
        None if stack(first, second) => Some([a, b]),
        None if stack(second, first) => Some([b, a]),
        _ => None,
    }
}

fn stack(main: &Display, other: &Display) -> bool {
    i64::from(main.y) + i64::from(main.height) == i64::from(other.y)
        && i64::from(main.x) < i64::from(other.x) + i64::from(other.width)
        && i64::from(other.x) < i64::from(main.x) + i64::from(main.width)
}

pub(crate) fn assign_game(plan: &mut Placement, displays: &[Display]) -> Result<(), String> {
    let main = displays.iter().find(|d| d.main).ok_or("no main display")?;
    plan.global = false;
    plan.outputs = vec![main.name.clone()];
    plan.width = main.width;
    plan.height = main.height;
    if let [first, second] = displays {
        let other = if first.main { second } else { first };
        if plan.layout.is_some()
            && stack(main, other)
            && (main.x, main.width, main.height) == (other.x, other.width, other.height)
        {
            plan.global = true;
            plan.height = main
                .height
                .checked_add(other.height)
                .ok_or("display extent overflow")?;
            plan.outputs.push(other.name.clone());
        }
    }
    Ok(())
}

pub fn choose(
    system: Option<&SystemRecord>,
    runner: &RunnerRecord,
    displays: &[Display],
) -> Result<Placement, String> {
    let main = displays.iter().find(|d| d.main).ok_or("no main display")?;
    let mut plan = Placement {
        layout: None,
        global: false,
        width: main.width,
        height: main.height,
        outputs: vec![main.name.clone()],
    };
    if runner.layouts.is_empty() {
        return Ok(plan);
    }
    let panes = system.and_then(|s| s.panes.as_deref()).unwrap_or(&[]);
    if panes.len() <= 1 {
        return Ok(plan);
    }
    // The first real relation is upper-above-lower. Match the declaration's
    // geometry, never its emulator-specific layout id.
    if panes.len() != 2 {
        return Err("unsupported pane arrangement".into());
    }
    let (id, _) = runner
        .layouts
        .iter()
        .find(|(_, layout)| {
            if layout.panes.len() != 2 {
                return false;
            }
            let Some(upper) = layout.panes.get(&panes[0]) else {
                return false;
            };
            let Some(lower) = layout.panes.get(&panes[1]) else {
                return false;
            };
            [
                upper.x.value(),
                upper.y.value(),
                upper.width.value(),
                upper.height.value(),
                lower.x.value(),
                lower.y.value(),
                lower.width.value(),
                lower.height.value(),
            ] == [0.0, 0.0, 1.0, 0.5, 0.0, 0.5, 1.0, 0.5]
        })
        .ok_or("runner has no layout for declared pane arrangement")?;
    plan.layout = Some(id.clone());
    if system.and_then(|s| s.arrangement.as_deref()) == Some("upper-above-lower") {
        assign_game(&mut plan, displays)?;
    }
    Ok(plan)
}

/// The viewer's own size: an unwatched display has no fixed resolution, so
/// the stream needs no scaling (owner, 2026-11-09). Only the 4096-per-side
/// encoder limit scales it down, keeping the aspect ratio.
pub(crate) fn client_shape(
    viewer: &crate::launcher::plugin_launch::PluginDisplay,
) -> Result<crate::launcher::plugin_launch::PluginDisplay, String> {
    use crate::launcher::plugin_launch::PluginDisplay;
    if viewer.width < 8 || viewer.height < 8 {
        return Err("viewer display must have at least eight pixels per side".into());
    }
    let width = f64::from(viewer.width);
    let height = f64::from(viewer.height);
    let scale = 1.0_f64.min(4096.0 / width).min(4096.0 / height);
    let width = (width * scale) as u32 & !7;
    let height = (height * scale) as u32 & !7;
    if width == 0 || height == 0 {
        return Err("viewer aspect ratio cannot fit an eight-pixel-aligned output mode".into());
    }
    Ok(PluginDisplay { width, height })
}

// Sway's mode fields, unlike the launch treaty. refresh is in mHz.
#[derive(Deserialize)]
struct SwayMode {
    width: u32,
    height: u32,
    #[serde(default)]
    refresh: u32,
}

#[derive(Deserialize)]
struct SwayOutput {
    name: String,
    current_mode: Option<SwayMode>,
    #[serde(default)]
    modes: Vec<SwayMode>,
}

fn sway_output(
    control: &dyn super::compositor_focus::CompositorControl,
    name: &str,
) -> Result<Option<SwayOutput>, String> {
    let outputs: Vec<SwayOutput> = serde_json::from_str(&control.outputs()?)
        .map_err(|e| format!("invalid Sway outputs: {e}"))?;
    Ok(outputs.into_iter().find(|o| o.name == name))
}

fn output_size(
    control: &dyn super::compositor_focus::CompositorControl,
    name: &str,
) -> Result<crate::launcher::plugin_launch::PluginDisplay, String> {
    use crate::launcher::plugin_launch::PluginDisplay;
    sway_output(control, name)?
        .and_then(|o| o.current_mode)
        .map(|m| PluginDisplay {
            width: m.width,
            height: m.height,
        })
        .ok_or_else(|| format!("output {name} has no current mode"))
}

/// The output's own mode for this size, at the refresh nearest the configured
/// one, as a Sway mode value. A custom mode builds its own CVT timing, which
/// some sinks refuse even for a size they list (aka's dummy plug at 4K60).
/// Sway can accept a plain `mode` for an unlisted size without changing
/// anything, so only a listed mode qualifies.
fn listed_mode(
    output: &SwayOutput,
    size: &crate::launcher::plugin_launch::PluginDisplay,
    refresh: &str,
) -> Option<String> {
    let wanted = refresh
        .strip_suffix("Hz")
        .unwrap_or(refresh)
        .parse::<f64>()
        .ok()?
        * 1000.0;
    let mode = output
        .modes
        .iter()
        .filter(|m| m.width == size.width && m.height == size.height && m.refresh > 0)
        .min_by(|a, b| {
            (f64::from(a.refresh) - wanted)
                .abs()
                .total_cmp(&(f64::from(b.refresh) - wanted).abs())
        })?;
    // Sway matches a listed mode by rounding the rate to mHz, so print it exactly.
    let rate = format!("{}.{:03}", mode.refresh / 1000, mode.refresh % 1000);
    let rate = rate.trim_end_matches('0').trim_end_matches('.');
    Some(format!("{}x{}@{rate}Hz", mode.width, mode.height))
}

/// None means this placement is outside client shaping. Errors are launch warnings.
pub(crate) fn apply_client_shape(
    control: Option<&dyn super::compositor_focus::CompositorControl>,
    displays: &[Display],
    placement: &mut Placement,
    viewer: Option<&crate::launcher::plugin_launch::PluginDisplay>,
) -> Result<Option<crate::launcher::plugin_launch::PluginDisplay>, String> {
    let Some(viewer) = viewer else {
        return Ok(None);
    };
    let main = displays.iter().find(|d| d.main).ok_or("no main display")?;
    if !main.unwatched
        || placement.layout.is_some()
        || placement.global
        || placement.outputs != [main.name.clone()]
    {
        return Ok(None);
    }
    let size = client_shape(viewer)?;
    let refresh = configured_refresh(main)?;
    let control = control.ok_or("compositor unavailable for viewer display")?;
    let set = |mode: &str| -> Result<(), String> {
        control.command(&format!("output {} mode {mode}", main.name))?;
        if output_size(control, &main.name)? != size {
            return Err("compositor did not confirm viewer display size".into());
        }
        Ok(())
    };
    let result = (|| {
        let listed = sway_output(control, &main.name)?
            .and_then(|output| listed_mode(&output, &size, refresh));
        let custom = format!("--custom {}x{}@{}", size.width, size.height, refresh);
        match listed {
            None => set(&custom),
            Some(listed) => set(&listed).or_else(|first| {
                set(&custom).map_err(|reason| format!("listed mode {listed}: {first}; {reason}"))
            }),
        }
    })();
    if let Err(reason) = result {
        // A refused/mismatched mode may have changed the output. Restore
        // the configured mode before composing the configured-size launch.
        return match control.command(&configured_mode_command(main)) {
            Ok(()) => Err(reason),
            Err(restore) => Err(format!(
                "{reason}; configured mode restore failed: {restore}"
            )),
        };
    }
    placement.width = size.width;
    placement.height = size.height;
    Ok(Some(size))
}

fn configured_mode_command(display: &Display) -> String {
    format!("output {} mode {}", display.name, display.mode)
}

fn restore_commands(
    control: &dyn super::compositor_focus::CompositorControl,
    displays: &[Display],
    game: Option<&Placement>,
) -> Result<Vec<String>, String> {
    let mut commands = Vec::new();
    if game.is_none() {
        for display in displays.iter().filter(|d| d.main && d.unwatched) {
            let current = output_size(control, &display.name)?;
            if Some((current.width, current.height)) != native_size(display) {
                configured_refresh(display)?;
                commands.push(configured_mode_command(display));
            }
        }
    }
    Ok(commands)
}

/// The configured displays Sway reports active now, and always the main one.
/// A surface placed on an absent output would hold focus where nobody can
/// see it. When Sway's outputs cannot be read, only the main display counts.
pub(crate) fn present_displays(displays: &[Display], outputs: Option<&str>) -> Vec<Display> {
    let active = outputs.and_then(active_outputs).unwrap_or_default();
    displays
        .iter()
        .filter(|d| d.main || active.contains(&d.name))
        .cloned()
        .collect()
}

fn active_outputs(outputs: &str) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    struct Output {
        name: String,
        #[serde(default)]
        active: bool,
    }
    let outputs: Vec<Output> = serde_json::from_str(outputs).ok()?;
    Some(
        outputs
            .into_iter()
            .filter(|o| o.active)
            .map(|o| o.name)
            .collect(),
    )
}

pub(crate) fn both_active(displays: &[Display], pair: [usize; 2], outputs: &str) -> bool {
    active_outputs(outputs)
        .is_some_and(|names| pair.iter().all(|&i| names.contains(&displays[i].name)))
}

fn position_commands(displays: &[Display]) -> Vec<String> {
    if watched_stack(displays).is_none() {
        return Vec::new();
    }
    displays
        .iter()
        .filter(|d| !d.unwatched)
        .map(|d| format!("output {} position {} {}", d.name, d.x, d.y))
        .collect()
}

/// ADR 0109: the session's companion display, asked as a role. Today the
/// only source is a display the device declares; `displays` is already
/// narrowed to what is present and in the current role order.
pub fn companion_display(displays: &[Display]) -> Option<&Display> {
    displays.iter().find(|d| d.companion && !d.main)
}

/// ADR 0109: overlay-type panes fill the companion display whenever the
/// session has one, whatever shows there; otherwise they go over the game
/// on the main display. What the game occupies never moves them.
pub fn overlay_display(displays: &[Display]) -> Option<&Display> {
    companion_display(displays).or_else(|| displays.iter().find(|d| d.main))
}

/// ADR 0109, ADR 0110: whether the overlay of a Leave will lie over the game.
/// Only then does it need the still of the paused frame: on the companion
/// display it fills a window of its own. `outputs` is Sway's `get_outputs`,
/// read as the overlay placement reads it (`place_surface_timed`).
pub(crate) fn overlay_lies_over_game(displays: &[Display], outputs: Option<&str>) -> bool {
    companion_display(&present_displays(displays, outputs)).is_none()
}

/// Every output power transition uses the same content assignment. A
/// display's declared touch follows its power (ADR 0086, amended
/// 2026-12-10): enabled after the output lights, disabled before it darkens.
pub(crate) fn power_commands(displays: &[Display], occupied: &[String]) -> Vec<String> {
    power_commands_with(displays, occupied, display_touch::touch_inputs)
}

pub(crate) fn power_commands_with(
    displays: &[Display],
    occupied: &[String],
    touch_inputs: impl Fn(&str) -> Vec<String>,
) -> Vec<String> {
    let mut commands = Vec::new();
    for d in displays {
        let on = occupied.contains(&d.name);
        let output = format!("output {} power {}", d.name, if on { "on" } else { "off" });
        let touch = d.touch.as_deref().map(&touch_inputs).unwrap_or_default();
        let touch = touch.into_iter().map(|id| {
            format!(
                "input \"{id}\" events {}",
                if on { "enabled" } else { "disabled" }
            )
        });
        if on {
            commands.push(output);
            commands.extend(touch);
        } else {
            commands.extend(touch);
            commands.push(output);
        }
    }
    commands
}

/// A command from `power_commands` that darkens a display or its touch.
pub(crate) fn darkens(command: &str) -> bool {
    command.ends_with(" power off") || command.ends_with(" events disabled")
}

pub(crate) fn game_commands(
    displays: &[Display],
    placement: &Placement,
    node: i64,
    focus: bool,
) -> Result<Vec<String>, String> {
    let main = displays.iter().find(|d| d.main).ok_or("no main display")?;
    let power = power_commands(displays, &placement.outputs);
    let mut commands = position_commands(displays);
    commands.extend(power.iter().filter(|command| !darkens(command)).cloned());
    commands.push(format!(
        "[con_id={node}] move container to workspace current"
    ));
    commands.push(format!("[con_id={node}] fullscreen disable"));
    commands.push(format!("[con_id={node}] floating disable"));
    commands.push(format!(
        "[con_id={node}] move container to output {}",
        main.name
    ));
    commands.push(format!(
        "[con_id={node}] fullscreen enable{}",
        if placement.global { " global" } else { "" }
    ));
    // Placement is a handoff: focus the exact game only after its output and
    // fullscreen recipe, before powering off unused displays.
    commands.push(format!("[con_id={node}] opacity 1"));
    if focus {
        commands.push(format!("[con_id={node}] focus"));
    }
    // Focus first. DRM disable is a blocking tail of this same IPC batch,
    // never a prerequisite for the game receiving activation.
    commands.extend(power.into_iter().filter(|command| darkens(command)));
    Ok(commands)
}

pub(crate) fn apply(
    control: &dyn super::compositor_focus::CompositorControl,
    commands: &[String],
) -> Result<(), String> {
    for command in commands {
        control.command(command)?;
    }
    Ok(())
}

/// A launched process may not have mapped a window yet. That is progress,
/// not a compositor failure, and must remain retryable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GamePlacementStatus {
    AwaitingWindow,
    Placed(i64),
}

pub(crate) fn place_game(
    control: &dyn super::compositor_focus::CompositorControl,
    displays: &[Display],
    placement: &Placement,
    pids: &std::collections::BTreeSet<i32>,
    excluded: &std::collections::BTreeSet<i32>,
    focus: bool,
) -> Result<GamePlacementStatus, String> {
    use super::compositor_focus::{select_focus_target, FocusTarget};
    let tree = control.tree()?;
    let candidate = match select_focus_target(&tree, pids, excluded) {
        FocusTarget::Window(candidate) => candidate,
        FocusTarget::NoWindow => return Ok(GamePlacementStatus::AwaitingWindow),
        FocusTarget::Ambiguous(_) => return Err("several windows found for exact launch".into()),
        FocusTarget::Unreadable(reason) => return Err(reason),
    };
    if let Err(reason) =
        control.command(&game_commands(displays, placement, candidate.node_id, focus)?.join("; "))
    {
        // Same runner layout, restored to the main display. Never choose a
        // different layout because an effect failed.
        let main = displays.iter().find(|d| d.main).ok_or("no main display")?;
        let fallback = Placement {
            layout: placement.layout.clone(),
            global: false,
            width: main.width,
            height: main.height,
            outputs: vec![main.name.clone()],
        };
        let _ = control
            .command(&game_commands(displays, &fallback, candidate.node_id, focus)?.join("; "));
        return Err(reason);
    }
    Ok(GamePlacementStatus::Placed(candidate.node_id))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisplaySwapRequest {}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum DisplaySwapOutcome {
    Ok,
    Err(crate::RpcFailure),
}

/// ADR 0086 (amended 2026-12-10): the hold on the display key turns the
/// companion display and its touch dark or lit.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompanionPowerRequest {}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum CompanionPowerOutcome {
    Ok,
    Err(crate::RpcFailure),
}

#[typeshare::typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayWakeRequest {}

#[typeshare::typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum DisplayWakeOutcome {
    Ok,
    Err(crate::RpcFailure),
}

#[typeshare::typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayIdleRequest {}

#[typeshare::typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum DisplayIdleOutcome {
    Ok,
    Err(crate::RpcFailure),
}

#[typeshare::typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SurfaceDisplaysRequest {
    /// The shown package's panes (ADR 0086); absent for a package with one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panes: Option<korri_surface_treaty::SurfacePackagePanes>,
    pub overlay: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_id: Option<String>,
    /// Only answer which windows the panes would get now; no effect.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check: bool,
}

/// Where a surface placement left the shell: the main-display facts the host
/// keeps for itself, and the windows a package with panes gets (ADR 0086).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfacePlaced {
    pub rectangles: Vec<SurfaceDisplay>,
    pub windows: Option<Vec<korri_surface_treaty::SurfaceWindow>>,
    /// ADR 0109: the overlay's window lies over the game.
    pub over_game: bool,
}

/// ADR 0109: an overlay lies over the game when it fell back to the main
/// display, because the session has no companion display. A catalog
/// placement never does.
pub(crate) fn over_game(overlay: bool, rectangles: &[SurfaceDisplay]) -> bool {
    overlay && rectangles.first().is_some_and(|d| d.main)
}

#[typeshare::typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct SurfaceDisplay {
    pub id: String,
    pub main: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub touch: bool,
}

/// What a placement tells the surface root: the windows a package's panes
/// get (absent for a package without panes), and whether the gameplay
/// overlay's window lies over the game (ADR 0109).
#[typeshare::typeshare]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SurfaceDisplaysPlaced {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<Vec<korri_surface_treaty::SurfaceWindow>>,
    pub over_game: bool,
}

#[typeshare::typeshare]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "_tag", content = "payload")]
pub enum SurfaceDisplaysOutcome {
    Ok(SurfaceDisplaysPlaced),
    Err(crate::RpcFailure),
}

/// `app.surface.displays`: the host places the shell's windows. A brain
/// places nothing: both panes share window 0, and an overlay has nothing
/// else to stand on than the game.
pub(crate) async fn answer(
    host: Option<&super::HostRuntime>,
    request: SurfaceDisplaysRequest,
) -> SurfaceDisplaysOutcome {
    let result = match host {
        Some(host) => host
            .surface_displays(request)
            .await
            .map(|p| SurfaceDisplaysPlaced {
                windows: p.windows,
                over_game: p.over_game,
            }),
        None => Ok(SurfaceDisplaysPlaced {
            windows: surface_windows(request.panes.as_ref(), None),
            over_game: request.overlay,
        }),
    };
    match result {
        Ok(placed) => SurfaceDisplaysOutcome::Ok(placed),
        Err(message) => {
            eprintln!("korrid: PlacementFailed {{ reason: {message} }}");
            SurfaceDisplaysOutcome::Err(crate::RpcFailure::new("PlacementFailed", message))
        }
    }
}

/// ADR 0086: the output a surface's lower pane gets. A configured display
/// that is not the main one, that Sway reports active (connected and
/// enabled), and that sits directly under the main display with some
/// horizontal overlap. The main display must be active too. Power is not
/// asked: korrid itself powers an unused display off.
pub(crate) fn lower_output(displays: &[Display], outputs: &str) -> Option<String> {
    let active = active_outputs(outputs)?;
    let main = displays
        .iter()
        .find(|d| d.main && active.contains(&d.name))?;
    displays
        .iter()
        .find(|d| !d.main && !d.unwatched && active.contains(&d.name) && stack(main, d))
        .map(|d| d.name.clone())
}

/// ADR 0086: which panes each window holds. Two windows when the lower
/// output exists, else both panes in window 0.
pub(crate) fn surface_windows(
    panes: Option<&korri_surface_treaty::SurfacePackagePanes>,
    lower: Option<&str>,
) -> Option<Vec<korri_surface_treaty::SurfaceWindow>> {
    use korri_surface_treaty::SurfaceWindow;
    let panes = panes?;
    Some(match lower {
        Some(_) => panes
            .panes
            .iter()
            .map(|pane| SurfaceWindow {
                panes: vec![pane.clone()],
            })
            .collect(),
        None => vec![SurfaceWindow {
            panes: panes.panes.clone(),
        }],
    })
}

/// Fullscreen each further pane window on the lower output. A pane window
/// that has not mapped yet gets no command: the shell declares again once it
/// has drawn, and that declare places it.
pub(crate) fn pane_window_commands(
    tree: &str,
    shell_pids: &std::collections::BTreeSet<i32>,
    panes: &korri_surface_treaty::SurfacePackagePanes,
    lower: &str,
) -> Result<Vec<String>, String> {
    let windows = super::compositor_focus::pane_windows(tree, shell_pids)?;
    let mut commands = Vec::new();
    for (pane, node) in windows {
        if panes.panes.iter().skip(1).any(|p| *p == pane) {
            commands.extend(pane_node_commands(node, lower));
        }
    }
    Ok(commands)
}

/// One pane window, fullscreen and tiled on `lower`. Sway floats a tiled
/// window that moves onto a workspace with a fullscreen window, so the
/// window is tiled only after the move. A floating fullscreen window falls
/// back to its small floating size when another window takes fullscreen.
fn pane_node_commands(node: i64, lower: &str) -> [String; 5] {
    [
        format!("[con_id={node}] move container to workspace current"),
        format!("[con_id={node}] fullscreen disable"),
        format!("[con_id={node}] move container to output {lower}"),
        format!("[con_id={node}] floating disable"),
        format!("[con_id={node}] fullscreen enable"),
    ]
}

/// ADR 0086: the commands that give each further pane window its lower
/// output back, or none. A pane window that is fullscreen, tiled and on
/// `lower` is in place. While another window holds fullscreen on `lower`,
/// or anywhere globally, the panes wait: korrid takes the output back when
/// that window closes or leaves fullscreen, and never takes it from it.
pub(crate) fn lower_pane_reclaim_commands(
    tree: &str,
    shell_pids: &std::collections::BTreeSet<i32>,
    panes: &korri_surface_treaty::SurfacePackagePanes,
    lower: &str,
) -> Result<Vec<String>, String> {
    let holds = super::compositor_focus::window_holds(tree)?;
    let ours = |hold: &super::compositor_focus::WindowHold| {
        shell_pids.contains(&hold.pid)
            && hold
                .pane
                .as_ref()
                .is_some_and(|pane| panes.panes.iter().skip(1).any(|p| p == pane))
    };
    let held_elsewhere = holds.iter().any(|hold| {
        !ours(hold)
            && (hold.fullscreen == 2
                || (hold.fullscreen == 1 && hold.output.as_deref() == Some(lower)))
    });
    if held_elsewhere {
        return Ok(Vec::new());
    }
    Ok(holds
        .iter()
        .filter(|hold| ours(hold))
        .filter(|hold| {
            hold.output.as_deref() != Some(lower) || hold.fullscreen != 1 || hold.floating
        })
        .flat_map(|hold| pane_node_commands(hold.node_id, lower))
        .collect())
}

pub(crate) fn surface_rectangles(
    displays: &[Display],
    game: Option<&Placement>,
) -> Vec<SurfaceDisplay> {
    let selected: Vec<&Display> = if game.is_some() {
        overlay_display(displays).into_iter().collect()
    } else {
        displays.iter().filter(|d| d.main).collect()
    };
    let x = selected.iter().map(|d| d.x).min().unwrap_or(0);
    let y = selected.iter().map(|d| d.y).min().unwrap_or(0);
    selected
        .into_iter()
        .map(|d| SurfaceDisplay {
            id: d.name.clone(),
            main: d.main,
            x: d.x - x,
            y: d.y - y,
            width: d.width,
            height: d.height,
            touch: d.touch.is_some(),
        })
        .collect()
}

/// A surface's lower pane and the output it goes on (ADR 0086).
pub(crate) type LowerPane<'a> = (&'a korri_surface_treaty::SurfacePackagePanes, &'a str);

pub(crate) fn place_surface(
    control: &dyn super::compositor_focus::CompositorControl,
    displays: &[Display],
    game: Option<&Placement>,
    pids: &std::collections::BTreeSet<i32>,
    shell_pids: &std::collections::BTreeSet<i32>,
    lower: Option<LowerPane<'_>>,
) -> Result<Vec<SurfaceDisplay>, String> {
    let started = std::time::Instant::now();
    let mut timings = SurfacePlacementTimings::default();
    let result = place_surface_timed(
        control,
        displays,
        game,
        pids,
        shell_pids,
        lower,
        &mut timings,
    );
    if displays.len() > 1 && game.is_none() {
        let outcome = if result.is_ok() { "Changed" } else { "Failed" };
        eprintln!("<6>korrid: PlacementTransition {{ target: Catalog, outcome: {outcome}, total_ms: {}, phases_ms: {{\"shell_tree\": {}, \"shell_power\": {}, \"shell_geometry\": {}}} }}", started.elapsed().as_millis(), timings.tree_ms, timings.power_ms, timings.geometry_ms);
    }
    result
}

#[derive(Default)]
pub(crate) struct SurfacePlacementTimings {
    pub tree_ms: u128,
    pub power_ms: u128,
    pub geometry_ms: u128,
}

pub(crate) fn place_surface_timed(
    control: &dyn super::compositor_focus::CompositorControl,
    displays: &[Display],
    game: Option<&Placement>,
    pids: &std::collections::BTreeSet<i32>,
    shell_pids: &std::collections::BTreeSet<i32>,
    lower: Option<LowerPane<'_>>,
    timings: &mut SurfacePlacementTimings,
) -> Result<Vec<SurfaceDisplay>, String> {
    // A lower pane belongs to the catalog only; a game holds the displays then.
    let lower = lower.filter(|_| game.is_none());
    use super::compositor_focus::{select_focus_target, FocusTarget};
    // A game's overlay takes the companion display only if Sway has that output now.
    let rectangles = match game {
        Some(_) if displays.len() > 1 => surface_rectangles(
            &present_displays(displays, control.outputs().ok().as_deref()),
            game,
        ),
        _ => surface_rectangles(displays, game),
    };
    let restore = restore_commands(control, displays, game)?;
    if displays.len() <= 1 {
        if !restore.is_empty() {
            control.command(&restore.join("; "))?;
        }
        return Ok(rectangles);
    }
    let start = std::time::Instant::now();
    let tree = control.tree();
    timings.tree_ms = start.elapsed().as_millis();
    let tree = tree?;
    let shell = super::compositor_focus::shell_node(&tree, shell_pids)?;
    let mut occupied = game.map(|p| p.outputs.clone()).unwrap_or_default();
    occupied.extend(rectangles.iter().map(|d| d.id.clone()));
    occupied.extend(lower.map(|(_, output)| output.to_owned()));
    let pane_commands = match lower {
        Some((panes, output)) => pane_window_commands(&tree, shell_pids, panes, output)?,
        None => Vec::new(),
    };
    let mut commands = restore;
    if let Some(game) = game.filter(|p| p.global || watched_stack(displays).is_some()) {
        let candidate = match select_focus_target(&tree, pids, shell_pids) {
            FocusTarget::Window(c) => c,
            _ => return Err("no unique game window for overlay".into()),
        };
        let main = displays.iter().find(|d| d.main).ok_or("no main display")?;
        // Keep the game at its assigned size and position without fullscreen
        // covering an overlay (or holding the game on its previous output).
        commands.extend([
            format!("[con_id={}] fullscreen disable", candidate.node_id),
            format!("[con_id={}] floating enable", candidate.node_id),
            format!(
                "[con_id={}] resize set width {} px height {} px",
                candidate.node_id, game.width, game.height
            ),
            format!(
                "[con_id={}] move absolute position {} px {} px",
                candidate.node_id, main.x, main.y
            ),
        ]);
    }
    let first = rectangles.first().ok_or("surface has no display")?;
    let origin = displays
        .iter()
        .find(|d| d.name == first.id)
        .ok_or("display missing")?;
    let power = power_commands(displays, &occupied);
    if game.is_none() {
        // Surfaces never span outputs. Normal fullscreen selects the main
        // output even when the previous shell presentation was a companion-display
        // overlay. Focus before the blocking unused-output power-off tail.
        commands.extend([
            format!("[con_id={shell}] move container to workspace current"),
            format!("[con_id={shell}] fullscreen disable"),
        ]);
        // Release the pane's fullscreen before Stage moves into its workspace.
        commands.extend(pane_commands);
        // Tile only after the move, as for a pane window (`pane_node_commands`).
        commands.extend([
            format!("[con_id={shell}] move container to output {}", origin.name),
            format!("[con_id={shell}] floating disable"),
            format!("[con_id={shell}] fullscreen enable"),
        ]);
        commands.push(format!("[con_id={shell}] focus"));
        commands.extend(power.iter().filter(|command| darkens(command)).cloned());
    } else {
        commands.extend([
            format!("[con_id={shell}] move container to workspace current"),
            format!("[con_id={shell}] fullscreen disable"),
            format!("[con_id={shell}] floating enable"),
            format!(
                "[con_id={shell}] resize set width {} px height {} px",
                first.width, first.height
            ),
            format!(
                "[con_id={shell}] move absolute position {} px {} px",
                origin.x, origin.y
            ),
            format!("[con_id={shell}] focus"),
        ]);
    }
    let start = std::time::Instant::now();
    let mut before_geometry = position_commands(displays);
    before_geometry.extend(if game.is_none() {
        power
            .into_iter()
            .filter(|command| !darkens(command))
            .collect::<Vec<_>>()
    } else {
        power
    });
    let result = control.command(&before_geometry.join("; "));
    timings.power_ms = start.elapsed().as_millis();
    result?;
    let start = std::time::Instant::now();
    let result = control.command(&commands.join("; "));
    timings.geometry_ms = start.elapsed().as_millis();
    result?;
    Ok(rectangles)
}

#[path = "display_touch.rs"]
mod display_touch;

#[cfg(test)]
#[path = "display_placement_tests.rs"]
mod tests;
