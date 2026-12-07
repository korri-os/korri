#!/usr/bin/env nix-shell
#! nix-shell -i python3 -p python3 git
"""File-size ratchet for the "Code shape" rule.

Every tracked file (`git ls-files`) whose extension has a limit in
size-check.toml, and that no exemption glob matches, must stay under its
limit. A file already over its limit is listed in `.size-baseline` with its
line count; it may stay there or shrink, never grow.

  size-check.py            check; exit 1 when a baselined file grew or a new
                           file went over its limit
  size-check.py --update   lower baseline counts and drop files that are back
                           under their limit (never raises or adds), then check
  size-check.py --list     print every file over its limit as `path count`

Rust functions over the configured length give a warning, never a failure.
The function scan is a lexical heuristic (strings and comments blanked,
braces counted), not a parser.
"""

import argparse
import fnmatch
import re
import subprocess
import sys
import time
import tomllib
from pathlib import Path

CONFIG = Path(".github/ci/size-check.toml")
BASELINE = Path(".size-baseline")


def load_config(root):
    with open(root / CONFIG, "rb") as handle:
        config = tomllib.load(handle)
    limits = {f".{ext}": int(n) for ext, n in config["limits"].items()}
    globs = [g for group in config.get("exempt", {}).values() for g in group]
    fn_max = int(config.get("functions", {}).get("rust_max_lines", 0))
    return limits, globs, fn_max


def tracked_files(root):
    out = subprocess.run(
        ["git", "-C", str(root), "ls-files", "-z"],
        check=True,
        stdout=subprocess.PIPE,
    ).stdout
    return [p.decode() for p in out.split(b"\0") if p]


def is_exempt(path, globs):
    return any(fnmatch.fnmatchcase(path, g) for g in globs)


def line_count(data):
    if not data:
        return 0
    return data.count(b"\n") + (0 if data.endswith(b"\n") else 1)


def measure(root, limits, globs):
    """Return {path: (lines, limit)} for checked files, and their text for Rust."""
    sizes = {}
    rust = {}
    for path in tracked_files(root):
        limit = limits.get(Path(path).suffix)
        if limit is None or is_exempt(path, globs):
            continue
        full = root / path
        if full.is_symlink() or not full.is_file():
            continue
        data = full.read_bytes()
        sizes[path] = (line_count(data), limit)
        if path.endswith(".rs"):
            rust[path] = data.decode("utf-8", errors="replace")
    return sizes, rust


def read_baseline(root):
    baseline = {}
    file = root / BASELINE
    if not file.exists():
        return baseline
    for number, raw in enumerate(file.read_text().splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        path, _, count = line.rpartition(" ")
        if not path or not count.isdigit():
            raise ValueError(f"{BASELINE}:{number}: expected `path count`: {raw!r}")
        baseline[path] = int(count)
    return baseline


def write_baseline(root, baseline):
    lines = [
        "# Files over the Code shape size limit, with their line counts.",
        "# Written by `nix run .#size-check -- --update`; counts only go down.",
    ]
    lines += [f"{path} {count}" for path, count in sorted(baseline.items())]
    (root / BASELINE).write_text("\n".join(lines) + "\n")


def ratchet(baseline, sizes):
    """Lower counts and drop entries back under the limit; never raise or add."""
    updated = {}
    for path, old in baseline.items():
        lines, limit = sizes.get(path, (0, None))
        if limit is None or lines <= limit:
            continue
        updated[path] = min(old, lines)
    return updated


def evaluate(baseline, sizes):
    """Return (warnings, failures, notes) as message lists."""
    warnings, failures, notes = [], [], []
    for path, (lines, limit) in sorted(sizes.items()):
        allowed = baseline.get(path)
        if lines <= limit:
            if allowed is not None:
                notes.append(f"{path}: {lines} lines, back under {limit}; run --update to drop it")
            continue
        if allowed is None:
            failures.append(f"{path}: {lines} lines, over the {limit}-line limit and not in {BASELINE}")
        elif lines > allowed:
            failures.append(f"{path}: grew from {allowed} to {lines} lines (limit {limit}); split it first")
        else:
            warnings.append(f"{path}: {lines} lines, over the {limit}-line limit (baseline {allowed})")
            if lines < allowed:
                notes.append(f"{path}: shrank from {allowed} to {lines}; run --update to lock it in")
    for path in sorted(set(baseline) - set(sizes)):
        notes.append(f"{path}: in {BASELINE} but not a checked file; run --update to drop it")
    return warnings, failures, notes


_SPECIAL = re.compile(r"//|/\*|(?<![A-Za-z0-9_])b?r#*\"|\"|'")
_RAW_STRING = re.compile(r'b?r(#*)"')
_CHAR = re.compile(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]{1,6}\}|.)|[^\\'\n])'")


def blank_rust(text):
    """Replace comments, strings and char literals with spaces; keep newlines."""
    out = []
    i, n = 0, len(text)

    def blank(chunk):
        out.append(re.sub(r"[^\n]", " ", chunk))

    while i < n:
        m = _SPECIAL.search(text, i)
        if m is None:
            out.append(text[i:])
            break
        out.append(text[i : m.start()])
        i = m.start()
        c = text[i]
        if text.startswith("//", i):
            end = text.find("\n", i)
            end = n if end < 0 else end
            blank(text[i:end])
            i = end
        elif text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            blank(text[i:j])
            i = j
        elif c in "rb" and (m := _RAW_STRING.match(text, i)):
            close = '"' + m.group(1)
            end = text.find(close, m.end())
            end = n if end < 0 else end + len(close)
            blank(text[i:end])
            i = end
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            blank(text[i : j + 1])
            i = j + 1
        elif c == "'" and (m := _CHAR.match(text, i)):
            blank(m.group(0))
            i = m.end()
        else:
            out.append(c)
            i += 1
    return "".join(out)


_FN = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)")
_BODY = re.compile(r"[{;]")
_BRACE = re.compile(r"[{}]")


def long_functions(text, max_lines):
    """Yield (name, first line, length) for fns with a body over max_lines."""
    code = blank_rust(text)
    closes, stack = {}, []
    for brace in _BRACE.finditer(code):
        if brace.group() == "{":
            stack.append(brace.start())
        elif stack:
            closes[stack.pop()] = brace.start()
    for m in _FN.finditer(code):
        body = _BODY.search(code, m.end())
        if body is None or body.group() == ";" or body.start() not in closes:
            continue
        start = code.count("\n", 0, m.start()) + 1
        length = code.count("\n", m.start(), closes[body.start()]) + 1
        if length > max_lines:
            yield m.group(1), start, length


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--update", action="store_true", help="lower the baseline; never raise it")
    mode.add_argument("--list", action="store_true", help="print every file over its limit")
    parser.add_argument("--root", type=Path, default=Path.cwd())
    args = parser.parse_args(argv)

    started = time.monotonic()
    root = args.root
    limits, globs, fn_max = load_config(root)
    sizes, rust = measure(root, limits, globs)

    if args.list:
        for path, (lines, limit) in sorted(sizes.items()):
            if lines > limit:
                print(f"{path} {lines}")
        return 0

    baseline = read_baseline(root)
    if args.update:
        updated = ratchet(baseline, sizes)
        if updated != baseline:
            write_baseline(root, updated)
            print(f"size-check: {BASELINE} now holds {len(updated)} files (was {len(baseline)})", file=sys.stderr)
        baseline = updated

    warnings, failures, notes = evaluate(baseline, sizes)
    for message in warnings:
        print(f"warning: {message}")
    if fn_max:
        for path, text in sorted(rust.items()):
            for name, line, length in long_functions(text, fn_max):
                print(f"warning: {path}:{line}: fn {name} is {length} lines (limit {fn_max})")
    for message in notes:
        print(f"note: {message}")
    for message in failures:
        print(f"error: {message}")
    elapsed = time.monotonic() - started
    print(
        f"size-check: {len(sizes)} files checked, {len(warnings)} baselined over the limit, "
        f"{len(failures)} failures, {elapsed:.2f}s",
        file=sys.stderr,
    )
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
