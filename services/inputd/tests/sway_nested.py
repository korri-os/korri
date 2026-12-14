"""Real Sway nested in a real headless Sway at scale 2.5 (ADR 0124).

The parent output is 1920x1080 pixels, 768x432 logical. Korri's nested Sway
must render 1920x1080 pixels shown at 768x432, ask for fullscreen, call its
window app_id "korri", map parent input in logical coordinates, and exit with
status 0 when the parent closes its window.
"""
import json
import os
from pathlib import Path
import re
import select
import socket
import subprocess
import tempfile
import time

processes = []
logs = []


def start(argv, env, log):
    logs.append(log)
    with log.open("w") as output:
        child = subprocess.Popen(argv, env=env, stdout=output, stderr=output)
    processes.append(child)
    return child


def wait_for(predicate, message, timeout=10):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(0.025)
    raise AssertionError(message)


def ipc(sock_path, kind, command=""):
    types = {"command": 0, "get_outputs": 3, "get_tree": 4}
    payload = command.encode()
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(2)
        sock.connect(str(sock_path))
        sock.sendall(b"i3-ipc" + len(payload).to_bytes(4, "little")
                     + types[kind].to_bytes(4, "little") + payload)

        def read(size):
            data = b""
            while len(data) < size:
                part = sock.recv(size - len(data))
                assert part, "IPC closed early"
                data += part
            return data

        header = read(14)
        assert header[:6] == b"i3-ipc"
        return json.loads(read(int.from_bytes(header[6:10], "little")))


def find(node, predicate):
    if predicate(node):
        return node
    for child in node.get("nodes", []) + node.get("floating_nodes", []):
        found = find(child, predicate)
        if found:
            return found
    return None


def socket_names(root):
    return {p.name for p in root.glob("wayland-*") if p.is_socket()}


def pointer_position(log):
    """The last wl_pointer enter or motion position wev printed."""
    positions = re.findall(r"wl_pointer\] (?:enter|motion): .*x, y: ([\d.]+), ([\d.]+)",
                           log.read_text())
    return tuple(map(float, positions[-1])) if positions else None


with tempfile.TemporaryDirectory() as directory:
    root = Path(directory)
    base = dict(os.environ, XDG_RUNTIME_DIR=directory, WLR_RENDERER="pixman")
    base.pop("WAYLAND_DISPLAY", None)
    parent_sock, child_sock = root / "parent.sock", root / "child.sock"
    parent_config, child_config = root / "parent.conf", root / "child.conf"
    parent_config.write_text("xwayland disable\ndefault_border none\n"
                             "output HEADLESS-1 mode 1920x1080 scale 2.5\n"
                             "seat seat0 fallback true\n")
    child_config.write_text("xwayland disable\ndefault_border none\n"
                            "output WL-1 scale 2.5\n")
    try:
        parent = start(["sway", "--unsupported-gpu", "-c", str(parent_config)],
                       dict(base, SWAYSOCK=str(parent_sock), WLR_BACKENDS="headless",
                            WLR_LIBINPUT_NO_DEVICES="1"), root / "parent.log")
        wait_for(parent_sock.exists, "parent Sway did not start")
        parent_display = wait_for(lambda: socket_names(root), "parent socket missing").pop()
        parent_env = dict(base, WAYLAND_DISPLAY=parent_display)

        # The parent seat needs a pointer before the nested backend binds it.
        pointer = subprocess.Popen(["sway-test-pointer"], env=parent_env,
                                   stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        processes.append(pointer)
        assert select.select([pointer.stdout], [], [], 3)[0]
        assert pointer.stdout.readline() == b"ready\n"

        child = start(["sway", "--unsupported-gpu", "-c", str(child_config)],
                      dict(parent_env, SWAYSOCK=str(child_sock), WLR_BACKENDS="wayland",
                           WLR_WL_FULLSCREEN="1"), root / "child.log")
        wait_for(child_sock.exists, "nested Sway did not start")

        def nested_output():
            outputs = ipc(child_sock, "get_outputs")
            output = outputs[0] if outputs else {}
            mode, rect = output.get("current_mode", {}), output.get("rect", {})
            if (mode.get("width"), mode.get("height"), rect.get("width"),
                    rect.get("height")) == (1920, 1080, 768, 432):
                return output
            return None
        try:
            wait_for(nested_output, "nested output is not 1920x1080 px at 768x432 logical")
        finally:
            print("nested outputs:", json.dumps(ipc(child_sock, "get_outputs")))
        print("PASS: nested mode is the parent's physical size; logical size matches")

        def window():
            return find(ipc(parent_sock, "get_tree"), lambda n: n.get("app_id") == "korri")
        node = wait_for(window, "parent has no window with app_id korri")
        assert node["name"] == "Korri", node["name"]
        wait_for(lambda: window()["fullscreen_mode"] == 1, "nested window is not fullscreen")
        rect = window()["rect"]
        assert (rect["width"], rect["height"]) == (768, 432), rect
        print("PASS: parent sees a fullscreen 768x432 window app_id korri, title Korri")

        # Parent pointer at 100/800, 200/600 of its 768x432 layout is logical
        # (96, 144). The nested client must see the same point.
        child_display = (socket_names(root) - {parent_display}).pop()
        wev_log = root / "wev.log"
        start(["stdbuf", "-oL", "wev"], dict(base, WAYLAND_DISPLAY=child_display), wev_log)
        wait_for(lambda: find(ipc(child_sock, "get_tree"),
                              lambda n: n.get("app_id") == "wev"), "wev did not map")
        pointer.stdin.write(b"m")
        pointer.stdin.flush()
        assert select.select([pointer.stdout], [], [], 3)[0]
        assert pointer.stdout.readline() == b"moved\n"
        def at_target():
            position = pointer_position(wev_log)
            return position if position and abs(position[0] - 96) <= 1 \
                and abs(position[1] - 144) <= 1 else None
        try:
            x, y = wait_for(at_target, "nested client saw the pointer elsewhere")
        finally:
            print("last nested pointer position:", pointer_position(wev_log))
        print(f"PASS: parent pointer at logical (96, 144) reaches the nested client at ({x}, {y})")

        result = ipc(parent_sock, "command", '[app_id="korri"] kill')
        assert all(item.get("success") for item in result), result
        assert child.wait(timeout=10) == 0, child.returncode
        assert parent.poll() is None
        print("PASS: closing the window ends nested Sway with status 0")
    except BaseException:
        for path in logs:
            if path.exists():
                print(f"--- {path.name} ---\n{path.read_text()[-6000:]}")
        raise
    finally:
        for process in reversed(processes):
            if process.poll() is None:
                process.terminate()
        for process in reversed(processes):
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
