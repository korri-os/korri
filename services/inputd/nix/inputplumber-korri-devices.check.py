"""Check Korri's own InputPlumber composites (not upstream profiles).

Each one must hold to the policy that inputplumber-data.nix applies to the
selected upstream profiles: one evdev source, auto_manage and persist, and the
xb360, mouse and keyboard targets. It must sort before 65-generic_gamepad.yaml,
so it claims its pad before the generic catch-all does.
"""

from pathlib import Path
import sys

import yaml

root, upstream = map(Path, sys.argv[1:])
expected = {
    "60-razer_kishi_v2.yaml": ("1532", "0712", "razer_kishi_v2"),
    "61-korri-gamesir_g8_plus.yaml": ("3537", "1108", "dinput_generic"),
    "61-korri-nacon_mg_x.yaml": ("3285", "0304", "dinput_generic"),
}
devices = sorted((root / "devices").glob("*.yaml"))
assert [p.name for p in devices] == sorted(expected), devices
for path in devices:
    vendor, product, map_id = expected[path.name]
    profile = yaml.safe_load(path.read_text())
    assert path.name < "65-generic_gamepad.yaml", path.name
    assert profile["version"] == 1 and profile["kind"] == "CompositeDevice"
    assert profile["options"] == {"auto_manage": True, "persist": True}, path.name
    assert profile["target_devices"] == ["xb360", "mouse", "keyboard"], path.name
    assert profile["maximum_sources"] == 1 and profile["matches"] == [], path.name
    (source,) = profile["source_devices"]
    # Consumer Control and Keyboard can share the joystick's vendor/product.
    assert source == {
        "group": "gamepad",
        "udev": {
            "subsystem": "input",
            "sys_name": "event*",
            "attributes": [
                {"name": "id/vendor", "value": vendor},
                {"name": "id/product", "value": product},
            ],
            "properties": [{"name": "ID_INPUT_JOYSTICK", "value": "1"}],
        },
        "capability_map_id": map_id,
    }, (path.name, source)


def axes(mapping):
    return [
        (event["evdev"]["event_code"], event["evdev"]["value_type"])
        for event in mapping["source_events"]
    ]


# A centred right stick must not appear as two half-pressed triggers.
expected_axes = {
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
}
for directory, map_id in [(root, "razer_kishi_v2"), (upstream, "dinput_generic")]:
    data = yaml.safe_load((directory / f"capability_maps/{map_id}.yaml").read_text())
    assert data["id"] == map_id
    targets = {
        m["name"]: (axes(m), m["target_event"]["gamepad"])
        for m in data["mapping"]
        if map_id == "razer_kishi_v2" or m["name"] in expected_axes
    }
    assert targets == expected_axes, (map_id, targets)
print("Korri InputPlumber: Kishi V2, GameSir-G8+ and Nacon MG-X use one joystick each")
