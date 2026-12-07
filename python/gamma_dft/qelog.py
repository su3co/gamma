"""Capture a QE stage's combined output without letting its log fill the disk."""

import os
import re
import signal
import subprocess
from collections import deque
from math import isfinite


def run_logged(command, inp, log, env, max_log_mb):
    if type(max_log_mb) not in (float, int) or not isfinite(max_log_mb) or max_log_mb <= 0:
        raise ValueError("max_log_mb must be finite and positive")
    limit = int(max_log_mb * 1024**2)
    overflow = False
    with inp.open("rb") as src, log.open("wb") as dst, subprocess.Popen(
        command, stdin=src, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        cwd=log.parent, env=env, start_new_session=(os.name == "posix"),
    ) as proc:
        reached_eof = False
        try:
            while chunk := proc.stdout.read1(64 * 1024):
                room = limit - dst.tell()
                dst.write(chunk[:room])
                if len(chunk) > room:
                    overflow = True
                    break
            else:
                reached_eof = True
        finally:
            if not reached_eof:
                if os.name == "posix":
                    try:
                        os.killpg(proc.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                else:
                    subprocess.run(["taskkill", "/F", "/T", "/PID", str(proc.pid)], capture_output=True)
                    proc.kill()
            proc.stdout.close()
        status = proc.wait()

    # Also bound individual lines: a broken launcher can omit all newlines.
    errors, tail = [], deque(maxlen=3)
    done = unconverged = detail = False
    problem = re.compile(r"error|fail|cannot|unable|fatal|not achieved|overflow|signal|abort", re.I)
    with log.open("rb") as stream:
        while raw := stream.readline(4096):
            line = raw.decode(errors="replace").strip()
            if not line:
                continue
            if overflow and not raw.endswith(b"\n") and errors:
                continue
            tail.append(line[:240])
            done |= "JOB DONE." in line
            unconverged |= "convergence NOT achieved" in line
            if len(errors) < 5 and (detail or problem.search(line)):
                message = line[:240]
                if message not in errors:
                    errors.append(message)
            detail = "Error in routine" in line
    if overflow or status or not done or unconverged:
        reason = f"exceeded max_log_mb ({max_log_mb:g} MiB)" if overflow else "failed"
        raise ValueError(f"{log.stem} {reason}, see {log.name}: " + " | ".join(errors or tail))
