#!/usr/bin/env python3
"""Network smoke test: pass bytes through two packaged helpers to a loopback TCP server.

Uses Tailcat's public DERP discovery. No Minecraft instance or player data is used.
Invitations and helper diagnostics are never printed.
"""
import hashlib
import json
from pathlib import Path
import platform
import queue
import socket
import subprocess
import threading

ROOT = Path(__file__).resolve().parents[1]


def executable():
    goos = {"Windows": "windows", "Darwin": "darwin", "Linux": "linux"}[platform.system()]
    goarch = {"amd64": "amd64", "x86_64": "amd64", "arm64": "arm64", "aarch64": "arm64"}[platform.machine().lower()]
    relative = f"{goos}-{goarch}/mclink-helper" + (".exe" if goos == "windows" else "")
    native = ROOT / "helper/bin"
    path = native / relative
    expected = json.loads((native / "checksums.json").read_text())[relative]
    if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
        raise RuntimeError("Helper checksum mismatch")
    return path


def start(path, *args):
    process = subprocess.Popen(
        [str(path), *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL, text=True,
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
    )
    events = queue.Queue()

    def read():
        for line in process.stdout:
            try:
                events.put(json.loads(line))
            except json.JSONDecodeError:
                events.put({"type": "error", "code": "invalid_json"})
                return
        events.put({"type": "error", "code": "unexpected_eof"})

    threading.Thread(target=read, daemon=True).start()
    return process, events


def ready(events):
    event = events.get(timeout=30)
    if event.get("type") != "ready":
        raise RuntimeError("Helper failed before ready: " + event.get("code", "unknown"))
    return event


def main():
    path = executable()
    processes = []
    payload = b"tailcat-minecraft-dependency-update-smoke-test"
    backend_errors = queue.Queue()
    try:
        with socket.socket() as backend:
            backend.bind(("127.0.0.1", 0))
            backend.listen(1)
            backend.settimeout(30)

            def echo():
                try:
                    with backend.accept()[0] as connection:
                        connection.settimeout(20)
                        received = bytearray()
                        while len(received) < len(payload):
                            chunk = connection.recv(len(payload) - len(received))
                            if not chunk:
                                raise RuntimeError("Backend received a truncated payload")
                            received.extend(chunk)
                        if bytes(received) != payload:
                            raise RuntimeError("Backend received unexpected bytes")
                        connection.sendall(received)
                except Exception as error:
                    backend_errors.put(error)

            worker = threading.Thread(target=echo, daemon=True)
            worker.start()
            host, host_events = start(path, "host", "--target", f"127.0.0.1:{backend.getsockname()[1]}")
            processes.append(host)
            invitation = ready(host_events)["invite"]
            if not invitation.startswith("mcl1_") or len(invitation) > 8192:
                raise RuntimeError("Invitation does not fit the Horizon input field")
            guest, guest_events = start(path, "join", "--invite", invitation)
            processes.append(guest)
            address = ready(guest_events)["address"]
            host_ip, port = address.rsplit(":", 1)
            if host_ip != "127.0.0.1":
                raise RuntimeError("Guest listener is not loopback-only")
            with socket.create_connection((host_ip, int(port)), timeout=20) as client:
                client.sendall(payload)
                result = bytearray()
                while len(result) < len(payload):
                    chunk = client.recv(len(payload) - len(result))
                    if not chunk:
                        break
                    result.extend(chunk)
                if bytes(result) != payload:
                    raise RuntimeError("Tunnel round trip returned unexpected bytes")
            worker.join(timeout=5)
            if not backend_errors.empty():
                raise backend_errors.get()
            print("PASS: host/join readiness, loopback listener and encrypted TCP round trip")
    finally:
        for process in reversed(processes):
            process.stdin.close()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)
            process.stdout.close()
        print("Helper processes stopped.")


if __name__ == "__main__":
    main()
