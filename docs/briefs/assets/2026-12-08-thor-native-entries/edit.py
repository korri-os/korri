#!/usr/bin/env python3
"""Write the AYN Thor's @korri:native release entries into a copy of library.yaml.

Usage: edit.py IN OUT

Line edits only, so every other byte of the 21,000-line file stays as it is.
Each edit checks the exact lines it expects and stops on any surprise.
"""
import sys

ICO_HASH = "sha256:21c14bf98ce4646b51945e1221ccabb898207ef1458d6c873b91911ec347abce"
WL4_HASH = "sha256:d16c7bf6e62bb84049fff1b387108fbd1e6e2cd38ca994ab5310dd9cbf9ba414"

ENTRIES = {
    ICO_HASH: [
        "      program: /var/lib/korri/programs/ico/ico",
        "      paths:",
        "        save: '{saves}/ico-pc/ico-pc/memcard'",
        "        states: '{saves}/ico-pc/ico-pc/states'",
        "        logs: '{saves}/ico-pc/ico-pc/logs'",
    ],
    WL4_HASH: [
        "      program: /var/lib/korri/programs/wario-land-4/wario-land-4",
        "      paths:",
        "        save: '{saves}/wl4-recomp/wl4'",
    ],
}
WL4_RUNNER = "    runner: '@simonwjackson:wario-land-4/wario-land-4'"


def main(src: str, dst: str) -> None:
    lines = open(src, encoding="utf-8").read().split("\n")
    out: list[str] = []
    i = 0
    done: set[str] = set()
    removed_runner = False
    while i < len(lines):
        line = lines[i]
        out.append(line)
        i += 1
        for value, entry in ENTRIES.items():
            if line == f"        value: {value}":
                if value in done:
                    sys.exit(f"{value}: found twice")
                # Drop an earlier program/paths block on this release (the
                # 2026-12-08 ICO entry with bare relative paths).
                while i < len(lines) and (
                    lines[i].startswith("      program: ")
                    or lines[i] == "      paths:"
                    or lines[i].startswith("        ")
                ):
                    i += 1
                if lines[i] != "      args:":
                    sys.exit(f"{value}: expected '      args:' after the identity, got {lines[i]!r}")
                out.extend(entry)
                done.add(value)
        if line == WL4_RUNNER:
            out.pop()
            removed_runner = True
    if done != set(ENTRIES) or not removed_runner:
        sys.exit(f"incomplete: entries {sorted(done)}, WL4 runner removed: {removed_runner}")
    open(dst, "w", encoding="utf-8").write("\n".join(out))


if __name__ == "__main__":
    main(*sys.argv[1:3])
