"""Check Korri's own InputPlumber composites (not upstream profiles).

Each one must hold to the policy that inputplumber-data.nix applies to the
selected upstream profiles: one evdev source, auto_manage and persist, and the
xb360, mouse and keyboard targets. It must sort before 65-generic_gamepad.yaml,
so it claims its pad before the generic catch-all does.
"""

from pathlib import Path
import sys

import yaml

root = Path(sys.argv[1])
devices = sorted((root / "devices").glob("*.yaml"))
maps = {
    data["id"]: data
    for data in (yaml.safe_load(p.read_text()) for p in (root / "capability_maps").glob("*.yaml"))
}
assert [p.name for p in devices] == ["60-razer_kishi_v2.yaml"], devices
for path in devices:
    profile = yaml.safe_load(path.read_text())
    assert path.name < "65-generic_gamepad.yaml", path.name
    assert profile["version"] == 1 and profile["kind"] == "CompositeDevice"
    assert profile["options"] == {"auto_manage": True, "persist": True}, path.name
    assert profile["target_devices"] == ["xb360", "mouse", "keyboard"], path.name
    sources = profile["source_devices"]
    assert profile["maximum_sources"] == 1 and len(sources) == 1, path.name
    for source in sources:
        assert not {"hidraw", "iio", "led", "tty", "evdev"} & set(source), source
        assert source["udev"]["subsystem"] == "input", source
        assert source["udev"]["sys_name"] == "event*", source
        assert source["capability_map_id"] in maps, source

# Razer Kishi V2 (USB 1532:0712), gamepad interface under hid-generic.
kishi = yaml.safe_load((root / "devices/60-razer_kishi_v2.yaml").read_text())
(source,) = kishi["source_devices"]
assert source["udev"]["attributes"] == [
    {"name": "id/vendor", "value": "1532"},
    {"name": "id/product", "value": "0712"},
]
# Only the gamepad interface: the consumer control node stays out.
assert source["udev"]["properties"] == [{"name": "ID_INPUT_JOYSTICK", "value": "1"}]
assert source["capability_map_id"] == "razer_kishi_v2"


def axes(mapping):
    return [
        (event["evdev"]["event_code"], event["evdev"]["value_type"])
        for event in mapping["source_events"]
    ]


targets = {
    m["name"]: (axes(m), m["target_event"]["gamepad"]) for m in maps["razer_kishi_v2"]["mapping"]
}
# hid-generic: right stick ABS_Z/ABS_RZ, triggers ABS_BRAKE (left) and
# ABS_GAS (right). InputPlumber's own evdev translation reads ABS_Z/ABS_RZ
# as triggers and drops ABS_BRAKE/ABS_GAS.
assert targets == {
    "Left Stick": (
        [("ABS_X", "joystick_x"), ("ABS_Y", "joystick_y")],
        {"axis": {"name": "LeftStick"}},
    ),
    "Right Stick": (
        [("ABS_Z", "joystick_x"), ("ABS_RZ", "joystick_y")],
        {"axis": {"name": "RightStick"}},
    ),
    "Left Trigger": ([("ABS_BRAKE", "trigger")], {"trigger": {"name": "LeftTrigger"}}),
    "Right Trigger": ([("ABS_GAS", "trigger")], {"trigger": {"name": "RightTrigger"}}),
}, targets
print("Korri InputPlumber devices: Razer Kishi V2, one evdev source, xb360 target")
