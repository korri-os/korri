#!/usr/bin/env nix-shell
#! nix-shell -i python3 -p python3 git
"""Tests for size-check.py on a throwaway Git repository."""

import contextlib
import importlib.util
import io
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("size-check.py")
spec = importlib.util.spec_from_file_location("size_check", SCRIPT)
sc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sc)

CONFIG = """
[limits]
rs = 10
ts = 5
[functions]
rust_max_lines = 4
[exempt]
generated = ["contracts/generated/*"]
vendored = ["*/vendor/*"]
fixtures = ["*/fixtures/*"]
"""


class Repo:
    def __init__(self, root):
        self.root = root
        subprocess.run(["git", "init", "-q", str(root)], check=True)
        self.write(".github/ci/size-check.toml", CONFIG)

    def write(self, path, text):
        full = self.root / path
        full.parent.mkdir(parents=True, exist_ok=True)
        full.write_text(text)
        subprocess.run(["git", "-C", str(self.root), "add", path], check=True)

    def lines(self, path, n):
        self.write(path, "x\n" * n)

    def run(self, *args):
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            code = sc.main(["--root", str(self.root), *args])
        return code, out.getvalue()

    def baseline(self):
        return sc.read_baseline(self.root)


class SizeCheckTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = Repo(Path(self.tmp.name))

    def tearDown(self):
        self.tmp.cleanup()

    def test_new_file_over_limit_fails(self):
        self.repo.lines("src/a.rs", 11)
        code, out = self.repo.run()
        self.assertEqual(code, 1)
        self.assertIn("error: src/a.rs: 11 lines", out)

    def test_files_at_limit_and_without_a_limit_pass(self):
        self.repo.lines("src/a.rs", 10)
        self.repo.lines("ui/b.ts", 5)
        self.repo.lines("docs/c.md", 500)
        self.assertEqual(self.repo.run(), (0, ""))

    def test_exempt_paths_are_not_checked(self):
        for path in ("contracts/generated/a.ts", "clients/vendor/b.rs", "tests/fixtures/c.rs"):
            self.repo.lines(path, 100)
        self.assertEqual(self.repo.run()[0], 0)

    def test_untracked_file_is_not_checked(self):
        (self.repo.root / "loose.rs").write_text("x\n" * 100)
        self.assertEqual(self.repo.run()[0], 0)

    def test_baselined_file_warns_and_passes_until_it_grows(self):
        self.repo.lines("src/a.rs", 12)
        self.repo.write(".size-baseline", "src/a.rs 12\n")
        code, out = self.repo.run()
        self.assertEqual(code, 0)
        self.assertIn("warning: src/a.rs: 12 lines", out)
        self.repo.lines("src/a.rs", 13)
        code, out = self.repo.run()
        self.assertEqual(code, 1)
        self.assertIn("grew from 12 to 13", out)

    def test_update_lowers_and_drops_but_never_raises_or_adds(self):
        self.repo.lines("src/shrunk.rs", 11)
        self.repo.lines("src/under.rs", 3)
        self.repo.lines("src/grown.rs", 20)
        self.repo.lines("src/new.rs", 30)
        self.repo.write(".size-baseline", "src/shrunk.rs 15\nsrc/under.rs 12\nsrc/grown.rs 14\nsrc/gone.rs 40\n")
        code, out = self.repo.run("--update")
        self.assertEqual(code, 1)
        self.assertEqual(self.repo.baseline(), {"src/shrunk.rs": 11, "src/grown.rs": 14})
        self.assertIn("grew from 14 to 20", out)
        self.assertIn("src/new.rs: 30 lines", out)

    def test_list_prints_every_file_over_its_limit(self):
        self.repo.lines("src/a.rs", 11)
        self.repo.lines("ui/b.ts", 6)
        self.repo.lines("ui/c.ts", 5)
        self.assertEqual(self.repo.run("--list"), (0, "src/a.rs 11\nui/b.ts 6\n"))

    def test_long_rust_function_only_warns(self):
        self.repo.write(
            "src/f.rs",
            'fn long() {\n    let s = "}";\n    // }\n    let c = \'}\';\n    let r = r#"}"#;\n}\n'
            "fn short<'a>(x: &'a str) {\n}\ntrait T { fn decl(&self); }\n",
        )
        code, out = self.repo.run()
        self.assertEqual(code, 0)
        self.assertEqual(out, "warning: src/f.rs:1: fn long is 6 lines (limit 4)\n")

    def test_malformed_baseline_is_an_error(self):
        self.repo.write(".size-baseline", "src/a.rs twelve\n")
        with self.assertRaises(ValueError):
            self.repo.run()


if __name__ == "__main__":
    unittest.main()
