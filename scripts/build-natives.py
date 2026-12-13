#!/usr/bin/env python3
"""Build all Horizon helpers with the Go version pinned in helper/go.mod."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
HELPER = ROOT / "helper"
TARGETS = (
    ("windows", "amd64"), ("windows", "arm64"),
    ("darwin", "amd64"), ("darwin", "arm64"),
    ("linux", "amd64"), ("linux", "arm64"),
)


def main():
    bootstrap = shutil.which("go")
    if not bootstrap:
        candidate = Path(os.environ.get("ProgramFiles", "C:/Program Files")) / "Go/bin/go.exe"
        if candidate.is_file():
            bootstrap = str(candidate)
    if not bootstrap:
        raise SystemExit("Install Go 1.21+ first; it downloads the pinned build toolchain automatically.")
    version = re.search(r"^go (\S+)$", (HELPER / "go.mod").read_text(), re.MULTILINE).group(1)
    env = os.environ.copy()
    env.pop("GOROOT", None)
    env.update(GOTOOLCHAIN="go" + version, CGO_ENABLED="0")
    env.setdefault("GOMAXPROCS", "4")
    actual = subprocess.check_output([bootstrap, "env", "GOVERSION"], cwd=HELPER, env=env, text=True).strip()
    if actual != "go" + version:
        raise SystemExit(f"Toolchain mismatch: expected go{version}, got {actual}")
    print(f"Building all helpers with {actual}", flush=True)
    output = HELPER / "bin"
    output.mkdir(exist_ok=True)
    # Do not replace packaged helpers until every target has built successfully.
    with tempfile.TemporaryDirectory(prefix="native-build-", dir=output) as temporary:
        staging = Path(temporary)
        sums = {}
        for goos, goarch in TARGETS:
            name = "mclink-helper.exe" if goos == "windows" else "mclink-helper"
            relative = f"{goos}-{goarch}/{name}"
            target = staging / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target_env = dict(env, GOOS=goos, GOARCH=goarch)
            print(f"Building {goos}/{goarch}", flush=True)
            subprocess.run([
                bootstrap, "build", "-p=2", "-mod=readonly", "-buildvcs=false",
                "-tags=ts_omit_ssh", "-trimpath", "-ldflags=-s -w",
                "-o", str(target), "./cmd/mclink-helper",
            ], cwd=HELPER, env=target_env, check=True)
            sums[relative] = hashlib.sha256(target.read_bytes()).hexdigest()
        for relative in sums:
            destination = output / relative
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(staging / relative, destination)
            if not relative.endswith(".exe"):
                destination.chmod(0o755)
        (output / "checksums.json").write_text(json.dumps(sums, indent=2) + "\n", encoding="utf-8")
        horizon_source = ROOT / "src/checksums.rs"
        if horizon_source.parent.is_dir():
            horizon_source.write_text(
                '// Generated from the shared Go helper checksums.\npub const JSON: &str = r#"'
                + json.dumps(sums, indent=2) + '"#;\n', encoding="utf-8",
            )
    print("Updated all six helpers and Horizon checksums.", flush=True)


if __name__ == "__main__":
    main()
