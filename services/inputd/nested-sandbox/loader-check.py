"""Real loader-order regression: an injected constructor tries a foreign socket."""
import ctypes
import os
from pathlib import Path
import socket
import subprocess
import sys

sandbox, payload, preload = sys.argv[1:]
listener = socket.socket(socket.AF_UNIX)
name = f"korri-loader-check-{os.getpid()}"
listener.bind("\0" + name)
listener.listen(10)
result = Path.cwd() / "preload-result"
environment = dict(os.environ, LD_PRELOAD=preload, PROBE_SOCKET=name, PROBE_RESULT=str(result))

# Control: this exact untrusted constructor reaches the socket before a
# dynamically linked executable's main().
subprocess.run([payload], env=environment, check=True)
assert result.read_text() == "1"
result.unlink()

# The static first executable cannot load it. Only the payload loads it, after
# Landlock, and its attempted parent-socket connection must be denied.
subprocess.run([sandbox, payload], env=environment, check=True)
assert result.read_text() == "0"
result.unlink()


def disable_landlock():
    # A real seccomp boundary returns ENOSYS for the ABI query. The child still
    # receives the hostile loader environment, but must refuse to exec payload.
    class Filter(ctypes.Structure):
        _fields_ = [("code", ctypes.c_ushort), ("jt", ctypes.c_ubyte),
                    ("jf", ctypes.c_ubyte), ("k", ctypes.c_uint)]

    class Program(ctypes.Structure):
        _fields_ = [("length", ctypes.c_ushort), ("filters", ctypes.POINTER(Filter))]

    filters = (Filter * 4)(
        Filter(0x20, 0, 0, 0),             # load seccomp_data.nr
        Filter(0x15, 0, 1, 444),           # landlock_create_ruleset, both targets
        Filter(0x06, 0, 0, 0x50000 | 38),  # SECCOMP_RET_ERRNO | ENOSYS
        Filter(0x06, 0, 0, 0x7FFF0000),    # allow everything else
    )
    libc = ctypes.CDLL(None, use_errno=True)
    assert libc.prctl(38, 1, 0, 0, 0) == 0
    program = Program(len(filters), filters)
    assert libc.prctl(22, 2, ctypes.byref(program), 0, 0) == 0


refused = subprocess.run([sandbox, payload], env=environment,
                         preexec_fn=disable_landlock, capture_output=True, text=True)
assert refused.returncode != 0
assert "ABI >= 6" in refused.stderr and "refusing to exec" in refused.stderr
assert not result.exists(), "LD_PRELOAD ran before the failed ABI check"
print("LD_PRELOAD constructor fenced; disabled ABI refused before any injected code")
