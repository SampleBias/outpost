#!/usr/bin/env python3
"""Disposable VM/root only; diagnostic compatibility matrix, not product tests."""
import os
import subprocess
import signal
assert os.geteuid() == 0

def credentials():
    os.setgroups([1000])
    os.setresgid(1000, 0, 0)
    os.setresuid(1000, 0, 0)

for profile in ('sandboxed', 'ephemeral'):
    for mode in (41, 42, 43):
        print(f'CASE profile={profile} mode={mode}', flush=True)
        process = subprocess.Popen(['/opt/outpost-flatpak-proof/portal-probe', profile,
            str(mode), 'real-home'], preexec_fn=credentials,
            env=dict(os.environ, HOME='/home/outpost', XDG_RUNTIME_DIR='/run/user/1000'),
            start_new_session=True)
        try:
            result = process.wait(timeout=75)
            assert result == 0, f'case failed: {profile} / {mode}: {result}'
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait(timeout=5)
