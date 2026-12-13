#!/usr/bin/python3 -I
"""Privileged session owner. Installed alongside model.py in a root-owned directory."""
import ctypes
import fcntl
import json
import os
import select
import signal
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from model import compile_config

CORE = "/usr/bin/sing-box"


def bind_lifetime():
    # PR_SET_PDEATHSIG. Also cover parent exit before prctl.
    if ctypes.CDLL(None).prctl(1, signal.SIGTERM, 0, 0, 0) or os.getppid() == 1:
        os._exit(1)


def session(config, control, core=CORE):
    proc = subprocess.Popen([core, "run", "-c", "stdin"], stdin=subprocess.PIPE,
                            env={"PATH": "/usr/bin"}, cwd="/", preexec_fn=bind_lifetime)
    try:
        proc.stdin.write(json.dumps(config).encode())
        proc.stdin.close()
        while proc.poll() is None:
            if select.select([control], [], [], 0.25)[0]:
                return
        raise RuntimeError(f"sing-box остановлен (код {proc.returncode})")
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(8)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


def main():
    os.umask(0o077)
    with open("/run/splitray-linux.lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        control = sys.stdin.buffer.raw
        line = control.readline(1048577)
        if not line.endswith(b"\n") or len(line) > 1048576:
            raise ValueError("Некорректный размер профиля")
        session(compile_config(json.loads(line)), control)


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        sys.exit(str(exc))
