//! Recognize windows of one exact launch and execute bounded Sway operations.
//!
//! Process ownership, never window titles, chooses the game. Ambiguous or
//! unreadable compositor facts cannot authorize focus or placement.

use serde::Deserialize;
use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Duration};

/// The compositor operations korrid needs to return to a game. Keeping this
/// behind a trait means session tests never depend on a live compositor.
pub(crate) trait CompositorControl: Send + Sync + std::fmt::Debug {
    fn tree(&self) -> Result<String, String>;
    fn subscribe_events(&self) -> Result<Box<dyn CompositorEvents>, String> {
        Err("event subscription unavailable".into())
    }
    fn outputs(&self) -> Result<String, String> {
        Err("output observation unavailable".into())
    }
    fn focus(&self, node_id: i64) -> Result<(), String>;
    fn focus_game(&self, node_id: i64) -> Result<(), String> {
        self.focus(node_id)
    }
    fn command(&self, _command: &str) -> Result<(), String> {
        Err("compositor placement unavailable".into())
    }
}

/// The Sway commands that bring window `node` out of the scratchpad onto the
/// current workspace.
///
/// Korri's Sway holds every new window in the scratchpad (`for_window [all]
/// move scratchpad`). An X11 game that asks for fullscreen as it maps
/// (RetroArch) is then fullscreen with no workspace, and Sway 1.12 crashes in
/// `container_detach` when such a window moves to a workspace (SIGSEGV; seen
/// on the Tab S6 with Korri nested in Denial, 2026-12-15). Leaving fullscreen
/// first keeps the move safe. Every caller enables fullscreen again after it.
pub(crate) fn unhide_commands(node: i64) -> [String; 2] {
    [
        format!("[con_id={node}] fullscreen disable"),
        format!("[con_id={node}] move container to workspace current"),
    ]
}

/// [`unhide_commands`] as one batch fragment.
pub(crate) fn unhide_batch(node: i64) -> String {
    unhide_commands(node).join("; ")
}

/// One compositor event korrid acts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CompositorEvent {
    /// A window event, as Sway's JSON.
    Window(String),
    /// An output appeared, went, or changed power or mode. Sway's output
    /// event says no more than that, so the outputs are read again.
    Output,
}

pub(crate) trait CompositorEvents: Send {
    fn next(&mut self, wait: Duration) -> Result<Option<CompositorEvent>, String>;
}

impl CompositorEvents for super::sway_ipc::SwayEvents {
    fn next(&mut self, wait: Duration) -> Result<Option<CompositorEvent>, String> {
        self.next(wait).map_err(|error| error.to_string())
    }
}

/// Only a new window of the exact launch can end its first-frame wait.
/// PID membership is supplied by the existing unit/cgroup owner, not metadata.
pub(crate) fn first_frame_window(
    event: &str,
    launch_pids: &BTreeSet<i32>,
    shell_pids: &BTreeSet<i32>,
) -> Result<Option<FocusCandidate>, String> {
    #[derive(Deserialize)]
    struct Event {
        change: String,
        container: TreeNode,
    }
    let event: Event = serde_json::from_str(event).map_err(|error| error.to_string())?;
    Ok((event.change == "new")
        .then_some(event.container)
        .and_then(|node| {
            node.pid
                .filter(|pid| {
                    node.id > 0
                        && *pid > 0
                        && launch_pids.contains(pid)
                        && !shell_pids.contains(pid)
                })
                .map(|pid| FocusCandidate {
                    node_id: node.id,
                    pid,
                })
        }))
}

/// Native Sway IPC. Clones share one bounded request/reply connection.
#[derive(Debug, Clone)]
pub(crate) struct SwayCompositorControl {
    ipc: Arc<super::sway_ipc::SwayIpc>,
}

impl SwayCompositorControl {
    pub(crate) fn new(socket: PathBuf, timeout: Duration) -> Option<Self> {
        Some(Self {
            ipc: Arc::new(super::sway_ipc::SwayIpc::new(socket, timeout).ok()?),
        })
    }

    /// Focus a stream viewer and fill its output. Moonlight runs windowed,
    /// and Sway otherwise tiles it beside the shell, which kept half of the
    /// RG353M's screen for a stream. Focusing the shell later leaves
    /// fullscreen again, so each return to the viewer requests it anew.
    pub(crate) fn focus_fullscreen(&self, node_id: i64) -> Result<(), String> {
        self.command(&format!(
            "{}; [con_id={node_id}] floating disable; [con_id={node_id}] fullscreen enable; [con_id={node_id}] focus",
            unhide_batch(node_id)
        ))
    }
}

impl CompositorControl for SwayCompositorControl {
    fn subscribe_events(&self) -> Result<Box<dyn CompositorEvents>, String> {
        self.ipc
            .subscribe_events()
            .map(|events| Box::new(events) as Box<dyn CompositorEvents>)
            .map_err(|error| error.to_string())
    }
    fn outputs(&self) -> Result<String, String> {
        self.ipc.request(3, b"").map_err(|error| error.to_string())
    }
    fn command(&self, command: &str) -> Result<(), String> {
        let answer = self
            .ipc
            .request(0, command.as_bytes())
            .map_err(|error| error.to_string())?;
        #[derive(Deserialize)]
        struct Reply {
            success: bool,
            error: Option<String>,
        }
        let replies: Vec<Reply> = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
        if replies.is_empty() {
            return Err("empty sway command reply".into());
        }
        for reply in replies {
            if !reply.success {
                return Err(reply.error.unwrap_or_else(|| "sway command refused".into()));
            }
        }
        Ok(())
    }

    fn tree(&self) -> Result<String, String> {
        self.ipc.request(4, b"").map_err(|error| error.to_string())
    }

    fn focus(&self, node_id: i64) -> Result<(), String> {
        self.command(&format!("[con_id={node_id}] focus"))
    }
    fn focus_game(&self, node_id: i64) -> Result<(), String> {
        self.command(&format!(
            "[con_id={node_id}] opacity 1; [con_id={node_id}] focus"
        ))
    }
}

/// A node of Sway's `get_tree` reply. Unknown fields are ignored so a
/// compositor upgrade cannot break session focus.
#[derive(Debug, Deserialize)]
struct TreeNode {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    pid: Option<i32>,
    /// The window title. The shell titles a surface's further pane windows
    /// `korri-pane:<pane>` (ADR 0086, [`PANE_TITLE_PREFIX`]).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    focused: bool,
    #[serde(default)]
    rect: Option<WindowRectangle>,
    /// Sway's node type: `root`, `output`, `workspace`, `con`, `floating_con`.
    #[serde(default, rename = "type")]
    kind: Option<String>,
    /// 0 none, 1 its workspace, 2 global.
    #[serde(default)]
    fullscreen_mode: u8,
    /// `auto_off`, `auto_on`, `user_off` or `user_on`.
    #[serde(default)]
    floating: Option<String>,
    #[serde(default)]
    nodes: Vec<TreeNode>,
    #[serde(default)]
    floating_nodes: Vec<TreeNode>,
}

/// How Sway holds one window now: the output it is on (none while it is
/// hidden in the scratchpad), and whether it is fullscreen and floating.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowHold {
    pub(crate) node_id: i64,
    pub(crate) pid: i32,
    /// `Some(pane)` for a surface's further pane window (ADR 0086).
    pub(crate) pane: Option<String>,
    pub(crate) output: Option<String>,
    pub(crate) fullscreen: u8,
    pub(crate) floating: bool,
}

/// Every window in the tree with how Sway holds it. Sway keeps the
/// scratchpad on the `__i3` output; a window there has no output.
pub(crate) fn window_holds(tree: &str) -> Result<Vec<WindowHold>, String> {
    fn visit(node: &TreeNode, output: Option<&str>, holds: &mut Vec<WindowHold>) {
        let output = match node.kind.as_deref() {
            Some("output") => node.name.as_deref().filter(|name| *name != "__i3"),
            _ => output,
        };
        if let Some(pid) = node.pid.filter(|pid| *pid > 0) {
            holds.push(WindowHold {
                node_id: node.id,
                pid,
                pane: pane_of(node).map(str::to_owned),
                output: output.map(str::to_owned),
                fullscreen: node.fullscreen_mode,
                floating: matches!(node.floating.as_deref(), Some("auto_on" | "user_on")),
            });
        }
        for child in node.nodes.iter().chain(node.floating_nodes.iter()) {
            visit(child, output, holds);
        }
    }
    let root: TreeNode = serde_json::from_str(tree).map_err(|error| error.to_string())?;
    let mut holds = Vec::new();
    visit(&root, None, &mut holds);
    Ok(holds)
}

/// Sway get_tree's committed `rect`, not its initial natural `geometry`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WindowRectangle {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

pub(crate) fn window_rectangle(tree: &str, node_id: i64) -> Result<WindowRectangle, String> {
    fn find(node: &TreeNode, id: i64) -> Option<&WindowRectangle> {
        if node.id == id {
            return node.rect.as_ref();
        }
        node.nodes
            .iter()
            .chain(node.floating_nodes.iter())
            .find_map(|child| find(child, id))
    }
    let root: TreeNode = serde_json::from_str(tree).map_err(|error| error.to_string())?;
    find(&root, node_id)
        .filter(|rect| rect.width > 0 && rect.height > 0)
        .cloned()
        .ok_or_else(|| "exact launch has no committed window rectangle".into())
}

pub(crate) fn shell_node(tree: &str, shell_pids: &BTreeSet<i32>) -> Result<i64, String> {
    shell_window(tree, shell_pids).map(|window| window.node_id)
}

pub(crate) fn shell_window(
    tree: &str,
    shell_pids: &BTreeSet<i32>,
) -> Result<FocusCandidate, String> {
    fn visit(node: &TreeNode, shell_pids: &BTreeSet<i32>, windows: &mut Vec<FocusCandidate>) {
        if let Some(pid) = node.pid.filter(|pid| shell_pids.contains(pid)) {
            // A surface's further pane windows are not the shell's window.
            if pane_of(node).is_none() {
                windows.push(FocusCandidate {
                    node_id: node.id,
                    pid,
                });
            }
        }
        for child in node.nodes.iter().chain(node.floating_nodes.iter()) {
            visit(child, shell_pids, windows);
        }
    }
    let root: TreeNode = serde_json::from_str(tree).map_err(|e| e.to_string())?;
    let mut windows = Vec::new();
    visit(&root, shell_pids, &mut windows);
    if windows.len() != 1 {
        return Err("no unique shell window".into());
    }
    Ok(windows.remove(0))
}

/// The title prefix of a surface's further pane windows (ADR 0086). The
/// shell sets it on each window it maps for a pane other than the first, so
/// korrid can tell those windows from the shell's own window, which shares
/// their process.
pub(crate) const PANE_TITLE_PREFIX: &str = "korri-pane:";

fn pane_of(node: &TreeNode) -> Option<&str> {
    node.name.as_deref()?.strip_prefix(PANE_TITLE_PREFIX)
}

/// The shell's further pane windows: each pane id with its window's node.
pub(crate) fn pane_windows(
    tree: &str,
    shell_pids: &BTreeSet<i32>,
) -> Result<Vec<(String, i64)>, String> {
    fn visit(node: &TreeNode, shell_pids: &BTreeSet<i32>, windows: &mut Vec<(String, i64)>) {
        if node.pid.is_some_and(|pid| shell_pids.contains(&pid)) {
            if let Some(pane) = pane_of(node) {
                windows.push((pane.to_owned(), node.id));
            }
        }
        for child in node.nodes.iter().chain(node.floating_nodes.iter()) {
            visit(child, shell_pids, windows);
        }
    }
    let root: TreeNode = serde_json::from_str(tree).map_err(|e| e.to_string())?;
    let mut windows = Vec::new();
    visit(&root, shell_pids, &mut windows);
    Ok(windows)
}

/// One window that the exact unit owns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FocusCandidate {
    pub(crate) node_id: i64,
    pub(crate) pid: i32,
}

pub(crate) use crate::FocusOwnership;

/// What korrid may do with the compositor for one exact launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FocusTarget {
    /// Exactly one window belongs to the launch; focusing it is unambiguous.
    Window(FocusCandidate),
    /// The launch owns no window yet, or its window is already gone.
    NoWindow,
    /// Several windows belong to the launch. korrid refuses to guess.
    Ambiguous(Vec<FocusCandidate>),
    /// The compositor reply could not be read.
    Unreadable(String),
}

/// Select the window of one launch from a Sway tree snapshot.
///
/// `launch_pids` are the processes of that exact launch unit. `shell_pids`
/// are the current processes owned by the shell unit, never window metadata.
pub(crate) fn select_focus_target(
    tree: &str,
    launch_pids: &BTreeSet<i32>,
    shell_pids: &BTreeSet<i32>,
) -> FocusTarget {
    let root: TreeNode = match serde_json::from_str(tree) {
        Ok(root) => root,
        Err(error) => return FocusTarget::Unreadable(error.to_string()),
    };
    select_focus_target_from_root(&root, launch_pids, shell_pids)
}

fn select_focus_target_from_root(
    root: &TreeNode,
    launch_pids: &BTreeSet<i32>,
    shell_pids: &BTreeSet<i32>,
) -> FocusTarget {
    if launch_pids.is_empty() {
        return FocusTarget::NoWindow;
    }
    let mut candidates = Vec::new();
    collect(root, launch_pids, shell_pids, &mut candidates);
    candidates.sort_by_key(|candidate| candidate.node_id);
    match candidates.len() {
        0 => FocusTarget::NoWindow,
        1 => FocusTarget::Window(candidates.remove(0)),
        _ => FocusTarget::Ambiguous(candidates),
    }
}

fn collect(
    node: &TreeNode,
    launch_pids: &BTreeSet<i32>,
    shell_pids: &BTreeSet<i32>,
    found: &mut Vec<FocusCandidate>,
) {
    if let Some(pid) = node.pid {
        // A window is only a game window when the launch itself owns the
        // process. Titles and classes are attacker-controlled decoration.
        if launch_pids.contains(&pid) && !is_excluded(node, shell_pids) {
            found.push(FocusCandidate {
                node_id: node.id,
                pid,
            });
        }
    }
    for child in node.nodes.iter().chain(node.floating_nodes.iter()) {
        collect(child, launch_pids, shell_pids, found);
    }
}

/// Classify restart ownership only after the same unique exact-launch window
/// selection used by Return succeeds. Focus facts never loosen that rule.
pub(crate) fn focused_ownership(
    tree: &str,
    launch_pids: &BTreeSet<i32>,
    shell_pids: &BTreeSet<i32>,
) -> Result<FocusOwnership, String> {
    let root: TreeNode = serde_json::from_str(tree).map_err(|error| error.to_string())?;
    let candidate = match select_focus_target_from_root(&root, launch_pids, shell_pids) {
        FocusTarget::Window(candidate) => candidate,
        FocusTarget::NoWindow => return Err("exact launch has no compositor window".into()),
        FocusTarget::Ambiguous(_) => {
            return Err("exact launch has multiple compositor windows".into());
        }
        FocusTarget::Unreadable(error) => return Err(error),
    };
    let mut focused = Vec::new();
    collect_focused(&root, &mut focused);
    if focused.len() != 1 {
        return Err("compositor tree does not identify one focused node".into());
    }
    let focused = focused[0];
    if focused.id == candidate.node_id && focused.pid == Some(candidate.pid) {
        Ok(FocusOwnership::Launch)
    } else if is_excluded(focused, shell_pids) {
        Ok(FocusOwnership::Excluded)
    } else {
        Ok(FocusOwnership::Other)
    }
}

fn collect_focused<'a>(node: &'a TreeNode, found: &mut Vec<&'a TreeNode>) {
    if node.focused {
        found.push(node);
    }
    for child in node.nodes.iter().chain(node.floating_nodes.iter()) {
        collect_focused(child, found);
    }
}

fn is_excluded(node: &TreeNode, shell_pids: &BTreeSet<i32>) -> bool {
    node.pid.is_some_and(|pid| shell_pids.contains(&pid))
}

/// One display: the unique window owned by the shell unit takes the whole
/// screen and focus, then korrid proves it kept focus. Acknowledgement alone
/// cannot complete Leave. Focus alone is not enough either: Sway's `focus`
/// first takes fullscreen from a window that hides the one focused
/// (sway/commands/focus.c), so the game drops to a tile, and the shell's own
/// fullscreen request does not hold under Sway (`--placement fullscreen`
/// leaves `fullscreen_mode` 0). The overlay then sat beside the game (ibuki,
/// 2026-11-14).
pub(crate) fn present_shell_window(
    control: &dyn CompositorControl,
    pids: &BTreeSet<i32>,
) -> Result<i64, String> {
    let id = shell_node(&control.tree()?, pids)?;
    // A refused fullscreen leaves the two windows side by side, but input
    // still reaches the shell: report it, and let the proven focus decide.
    if let Err(reason) = control.command(&format!(
        "{}; [con_id={id}] floating disable; [con_id={id}] fullscreen enable",
        unhide_batch(id)
    )) {
        eprintln!("korrid: ShellFullscreenFailed {{ node: {id}, reason: {reason} }}");
    }
    control.focus(id)?;
    let focused = shell_focus_target(&control.tree()?, pids)?;
    if focused != id {
        return Err("shell window changed during focus".into());
    }
    Ok(focused)
}

/// Readback of the committed focus, also used after a placement batch that
/// already focused the shell. Do not send another focus effect just to prove it.
pub(crate) fn shell_focus_target(tree: &str, pids: &BTreeSet<i32>) -> Result<i64, String> {
    let id = shell_node(tree, pids)?;
    let root: TreeNode = serde_json::from_str(tree).map_err(|error| error.to_string())?;
    let mut focused = Vec::new();
    collect_focused(&root, &mut focused);
    if focused.len() != 1 || focused[0].id != id || !is_excluded(focused[0], pids) {
        return Err("compositor did not confirm shell focus".into());
    }
    Ok(id)
}

/// What korrid did about bringing one launch to the front.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FocusOutcome {
    Focused(i64),
    /// The launch owns no window, or several windows made the exact target
    /// ambiguous. A configured compositor cannot prove game focus.
    NothingToFocus,
    /// The compositor was reachable but the focus attempt itself failed.
    Failed(String),
}

/// Bring the unique window of one exact launch to the front, or report that
/// no unique target could be proven.
pub(crate) fn focus_launch_window(
    control: &dyn CompositorControl,
    launch_pids: &BTreeSet<i32>,
    shell_pids: &BTreeSet<i32>,
) -> FocusOutcome {
    front_launch_window(control, launch_pids, shell_pids, false)
}

/// One display: the resumed game takes the whole screen back from the shell
/// (`present_shell_window`), then focus.
pub(crate) fn cover_with_launch_window(
    control: &dyn CompositorControl,
    launch_pids: &BTreeSet<i32>,
    shell_pids: &BTreeSet<i32>,
) -> FocusOutcome {
    front_launch_window(control, launch_pids, shell_pids, true)
}

fn front_launch_window(
    control: &dyn CompositorControl,
    launch_pids: &BTreeSet<i32>,
    shell_pids: &BTreeSet<i32>,
    fullscreen: bool,
) -> FocusOutcome {
    // A launch with no processes owns no window, so the compositor is not
    // consulted at all and a compositor problem cannot fail that resume.
    if launch_pids.is_empty() {
        return FocusOutcome::NothingToFocus;
    }
    let tree = match control.tree() {
        Ok(tree) => tree,
        Err(error) => return FocusOutcome::Failed(error),
    };
    match select_focus_target(&tree, launch_pids, shell_pids) {
        FocusTarget::Window(candidate) => {
            let node = candidate.node_id;
            // As in `present_shell_window`: only the proven focus decides.
            if fullscreen {
                if let Err(reason) = control.command(&format!(
                    "{}; [con_id={node}] floating disable; [con_id={node}] fullscreen enable",
                    unhide_batch(node)
                ))
                {
                    eprintln!("korrid: GameFullscreenFailed {{ node: {node}, reason: {reason} }}");
                }
            }
            match control.focus_game(node) {
                Ok(()) => FocusOutcome::Focused(node),
                Err(error) => FocusOutcome::Failed(error),
            }
        }
        FocusTarget::NoWindow | FocusTarget::Ambiguous(_) => FocusOutcome::NothingToFocus,
        FocusTarget::Unreadable(error) => FocusOutcome::Failed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Debug, Default)]
    struct ScriptedCompositor {
        tree: String,
        tree_error: Option<String>,
        focus_error: Option<String>,
        focused: Mutex<Vec<i64>>,
    }

    impl CompositorControl for ScriptedCompositor {
        fn tree(&self) -> Result<String, String> {
            match &self.tree_error {
                Some(error) => Err(error.clone()),
                None => Ok(self.tree.clone()),
            }
        }

        fn focus(&self, node_id: i64) -> Result<(), String> {
            self.focused.lock().unwrap().push(node_id);
            match &self.focus_error {
                Some(error) => Err(error.clone()),
                None => Ok(()),
            }
        }
    }

    #[test]
    fn first_frame_matches_only_new_windows_of_the_exact_launch() {
        for (event, matches) in [
            (r#"{"change":"new","container":{"id":3,"pid":9100}}"#, true),
            (
                r#"{"change":"focus","container":{"id":3,"pid":9100}}"#,
                false,
            ),
            (r#"{"change":"new","container":{"id":3,"pid":9200}}"#, false),
            (r#"{"change":"new","container":{"id":3,"pid":4100}}"#, false),
            (
                r#"{"change":"new","container":{"id":3,"app_id":"game"}}"#,
                false,
            ),
            (r#"{"change":"new","container":{"id":0,"pid":9100}}"#, false),
        ] {
            assert_eq!(
                first_frame_window(event, &pids(&[9100, 4100]), &pids(&[4100]))
                    .unwrap()
                    .is_some(),
                matches,
                "{event}"
            );
        }
        assert!(first_frame_window("bad", &pids(&[9100]), &pids(&[])).is_err());
    }

    #[test]
    fn reads_exact_launch_and_excluded_shell_focus_from_the_tree() {
        let launch = pids(&[9100]);
        let game_focused = r#"{"id":1,"nodes":[{"id":2,"pid":4100,"app_id":"korri-shell","focused":false},{"id":3,"pid":9100,"focused":true}]}"#;
        let shell_focused = r#"{"id":1,"nodes":[{"id":2,"pid":4100,"app_id":"korri-shell","focused":true},{"id":3,"pid":9100,"focused":false}]}"#;
        assert_eq!(
            focused_ownership(game_focused, &launch, &pids(&[4100])).unwrap(),
            FocusOwnership::Launch
        );
        assert_eq!(
            focused_ownership(shell_focused, &launch, &pids(&[4100])).unwrap(),
            FocusOwnership::Excluded
        );
    }

    #[test]
    fn restart_ownership_rejects_ambiguous_launch_windows_and_focus_facts() {
        let launch = pids(&[9100, 9101]);
        let ambiguous_launch = r#"{"id":1,"nodes":[
            {"id":2,"pid":4100,"app_id":"korri-shell","focused":true},
            {"id":3,"pid":9100,"focused":false},
            {"id":4,"pid":9101,"focused":false}
        ]}"#;
        assert!(focused_ownership(ambiguous_launch, &launch, &pids(&[4100])).is_err());

        let multiple_focused_launch_nodes = r#"{"id":1,"nodes":[
            {"id":3,"pid":9100,"focused":true},
            {"id":4,"pid":9101,"focused":true}
        ]}"#;
        assert!(focused_ownership(multiple_focused_launch_nodes, &launch, &pids(&[4100])).is_err());

        let several_focused = r#"{"id":1,"nodes":[
            {"id":2,"pid":4100,"app_id":"korri-shell","focused":true},
            {"id":3,"pid":9100,"focused":true}
        ]}"#;
        assert!(focused_ownership(several_focused, &pids(&[9100]), &pids(&[4100])).is_err());

        let mismatched_pid = r#"{"id":1,"nodes":[
            {"id":2,"pid":4100,"app_id":"korri-shell","focused":true},
            {"id":3,"pid":9200,"focused":false}
        ]}"#;
        assert!(focused_ownership(mismatched_pid, &pids(&[9100]), &pids(&[4100])).is_err());
    }

    #[test]
    fn focuses_the_window_of_the_exact_launch() {
        let compositor = ScriptedCompositor {
            tree: tree(9100),
            ..ScriptedCompositor::default()
        };
        assert_eq!(
            focus_launch_window(&compositor, &pids(&[9100]), &pids(&[4100])),
            FocusOutcome::Focused(4)
        );
        assert_eq!(*compositor.focused.lock().unwrap(), vec![4]);
    }

    #[test]
    fn a_launch_without_a_window_is_not_a_failure_and_focuses_nothing() {
        let compositor = ScriptedCompositor {
            tree: tree(9100),
            ..ScriptedCompositor::default()
        };
        assert_eq!(
            focus_launch_window(&compositor, &pids(&[7777]), &pids(&[4100])),
            FocusOutcome::NothingToFocus
        );
        assert!(compositor.focused.lock().unwrap().is_empty());
    }

    #[test]
    fn a_launch_with_no_processes_never_asks_the_compositor_anything() {
        let compositor = ScriptedCompositor {
            tree_error: Some("socket missing".into()),
            ..ScriptedCompositor::default()
        };
        assert_eq!(
            focus_launch_window(&compositor, &pids(&[]), &pids(&[4100])),
            FocusOutcome::NothingToFocus
        );
    }

    #[test]
    fn an_unreachable_compositor_is_reported_instead_of_focusing() {
        let compositor = ScriptedCompositor {
            tree_error: Some("socket missing".into()),
            ..ScriptedCompositor::default()
        };
        assert_eq!(
            focus_launch_window(&compositor, &pids(&[9100]), &pids(&[4100])),
            FocusOutcome::Failed("socket missing".into())
        );
        assert!(compositor.focused.lock().unwrap().is_empty());
    }

    #[test]
    fn a_failed_focus_command_is_reported() {
        let compositor = ScriptedCompositor {
            tree: tree(9100),
            focus_error: Some("swaymsg failed".into()),
            ..ScriptedCompositor::default()
        };
        assert_eq!(
            focus_launch_window(&compositor, &pids(&[9100]), &pids(&[4100])),
            FocusOutcome::Failed("swaymsg failed".into())
        );
    }

    #[test]
    fn native_control_requires_an_absolute_socket_and_a_real_timeout() {
        let absolute = PathBuf::from("/run/korri-compositor/sway-ipc.sock");
        assert!(SwayCompositorControl::new(absolute.clone(), Duration::from_secs(2)).is_some());
        assert!(SwayCompositorControl::new(absolute, Duration::ZERO).is_none());
        assert!(
            SwayCompositorControl::new("sway-ipc.sock".into(), Duration::from_secs(2)).is_none()
        );
    }

    /// Two windows of one Sway workspace: the shell and a game.
    fn tree(game_pid: i32) -> String {
        format!(
            r#"{{
              "id": 1, "nodes": [
                {{"id": 2, "nodes": [
                  {{"id": 3, "pid": 4100, "app_id": "korri-shell",
                    "nodes": [], "floating_nodes": []}},
                  {{"id": 4, "pid": {game_pid}, "app_id": null,
                    "window_properties": {{"class": "Neverball"}},
                    "nodes": [], "floating_nodes": []}}
                ], "floating_nodes": []}}
              ], "floating_nodes": []
            }}"#
        )
    }

    fn pids(values: &[i32]) -> BTreeSet<i32> {
        values.iter().copied().collect()
    }

    #[test]
    fn selects_the_window_owned_by_the_exact_launch() {
        assert_eq!(
            select_focus_target(&tree(9100), &pids(&[9100, 9101]), &pids(&[4100])),
            FocusTarget::Window(FocusCandidate {
                node_id: 4,
                pid: 9100
            })
        );
    }

    #[test]
    fn refuses_a_launch_that_owns_no_window() {
        assert_eq!(
            select_focus_target(&tree(9100), &pids(&[7777]), &pids(&[4100])),
            FocusTarget::NoWindow
        );
    }

    #[test]
    fn never_focuses_the_shell_even_when_it_shares_the_launch() {
        // A shared-UID host means the surface host can appear among launch
        // processes. Focusing it would hide the game behind the hub.
        assert_eq!(
            select_focus_target(&tree(9100), &pids(&[4100]), &pids(&[4100])),
            FocusTarget::NoWindow
        );
    }

    #[test]
    fn ignores_a_window_that_only_claims_the_game_by_name() {
        let imposter = r#"{"id": 1, "nodes": [
            {"id": 5, "pid": 6000, "app_id": null,
             "window_properties": {"class": "Neverball"},
             "nodes": [], "floating_nodes": []}
          ], "floating_nodes": []}"#;
        assert_eq!(
            select_focus_target(imposter, &pids(&[9100]), &pids(&[4100])),
            FocusTarget::NoWindow
        );
    }

    #[test]
    fn refuses_to_guess_between_several_windows_of_one_launch() {
        let two = r#"{"id": 1, "nodes": [
            {"id": 7, "pid": 9100, "app_id": null, "nodes": [], "floating_nodes": []},
            {"id": 6, "pid": 9101, "app_id": null, "nodes": [], "floating_nodes": []}
          ], "floating_nodes": []}"#;
        assert_eq!(
            select_focus_target(two, &pids(&[9100, 9101]), &pids(&[4100])),
            FocusTarget::Ambiguous(vec![
                FocusCandidate {
                    node_id: 6,
                    pid: 9101
                },
                FocusCandidate {
                    node_id: 7,
                    pid: 9100
                },
            ])
        );
    }

    #[test]
    fn finds_a_floating_game_window() {
        let floating = r#"{"id": 1, "nodes": [], "floating_nodes": [
            {"id": 8, "pid": 9100, "app_id": null, "nodes": [], "floating_nodes": []}
          ]}"#;
        assert_eq!(
            select_focus_target(floating, &pids(&[9100]), &pids(&[4100])),
            FocusTarget::Window(FocusCandidate {
                node_id: 8,
                pid: 9100
            })
        );
    }

    #[test]
    fn tolerates_unknown_compositor_fields() {
        let extended = r#"{"id": 1, "type": "root", "unknown": {"a": 1}, "nodes": [
            {"id": 9, "pid": 9100, "app_id": null, "shell": "xwayland",
             "nodes": [], "floating_nodes": []}
          ], "floating_nodes": []}"#;
        assert_eq!(
            select_focus_target(extended, &pids(&[9100]), &pids(&[4100])),
            FocusTarget::Window(FocusCandidate {
                node_id: 9,
                pid: 9100
            })
        );
    }

    #[test]
    fn reports_an_unreadable_compositor_reply_instead_of_focusing() {
        assert!(matches!(
            select_focus_target("not json", &pids(&[9100]), &pids(&[4100])),
            FocusTarget::Unreadable(_)
        ));
    }

    #[test]
    fn refuses_focus_for_a_launch_with_no_processes() {
        assert_eq!(
            select_focus_target(&tree(9100), &pids(&[]), &pids(&[4100])),
            FocusTarget::NoWindow
        );
    }
}

/// The same producer used by korri-compositor-readiness.nix. rect is already
/// logical/post-transform (including scale), unlike current_mode's panel size.
pub(crate) fn launch_display() -> Option<crate::launcher::plugin_launch::PluginDisplay> {
    // Standalone/headless korrid may have no configured compositor or output.
    // Leave the fact absent; a modifier that needs it must refuse, not guess.
    let control = SwayCompositorControl::new(
        std::env::var_os("KORRID_COMPOSITOR_CONTROL_SOCKET")?.into(),
        Duration::from_secs(1),
    )?;
    display_from_outputs(&control.outputs().ok()?)
}

pub(super) fn display_from_outputs(
    json: &str,
) -> Option<crate::launcher::plugin_launch::PluginDisplay> {
    #[derive(Deserialize)]
    struct Output {
        active: bool,
        #[serde(default)]
        focused: bool,
        rect: Rect,
    }
    #[derive(Deserialize)]
    struct Rect {
        width: u32,
        height: u32,
    }
    let outputs: Vec<Output> = serde_json::from_str(json).ok()?;
    let active: Vec<_> = outputs.into_iter().filter(|output| output.active).collect();
    let output = if active.len() == 1 {
        &active[0]
    } else {
        let focused: Vec<_> = active.iter().filter(|v| v.focused).collect();
        if focused.len() != 1 {
            return None;
        }
        focused[0]
    };
    (output.rect.width > 0 && output.rect.height > 0).then_some(
        crate::launcher::plugin_launch::PluginDisplay {
            width: output.rect.width,
            height: output.rect.height,
        },
    )
}

#[cfg(test)]
mod display_tests {
    use super::*;
    #[test]
    fn display_uses_logical_post_transform_geometry_not_panel_mode() {
        let output = r#"[{"active":true,"current_mode":{"width":1080,"height":1240},"transform":"90","rect":{"x":0,"y":0,"width":1240,"height":1080}}]"#;
        assert_eq!(
            display_from_outputs(output),
            Some(crate::launcher::plugin_launch::PluginDisplay {
                width: 1240,
                height: 1080
            })
        );
        assert!(display_from_outputs("[]").is_none());
        assert!(display_from_outputs("bad JSON").is_none());
        assert!(
            display_from_outputs(r#"[{"active":true,"rect":{"width":0,"height":1080}}]"#).is_none()
        );
        assert!(
            display_from_outputs(r#"[{"active":false,"rect":{"width":1240,"height":1080}}]"#)
                .is_none()
        );
    }
    #[test]
    fn display_never_guesses_between_active_outputs() {
        let outputs = r#"[{"active":true,"focused":false,"rect":{"width":1920,"height":1080}},{"active":true,"focused":true,"rect":{"width":1240,"height":1080}}]"#;
        assert_eq!(display_from_outputs(outputs).unwrap().width, 1240);
        assert!(
            display_from_outputs(&outputs.replace("\"focused\":true", "\"focused\":false"))
                .is_none()
        );
    }
}
