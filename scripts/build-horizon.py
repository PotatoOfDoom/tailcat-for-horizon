#!/usr/bin/env python3
"""Check, test and package the Horizon port against its pinned public source checkout."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
NATIVES = ROOT / "helper/bin"


def run(*args, **kwargs):
    subprocess.run([str(a) for a in args], check=True, **kwargs)


def cargo_executable():
    found = shutil.which("cargo")
    if found:
        return found
    fallback = Path.home() / ".cargo/bin" / ("cargo.exe" if os.name == "nt" else "cargo")
    if fallback.is_file():
        os.environ["PATH"] = str(fallback.parent) + os.pathsep + os.environ.get("PATH", "")
        return str(fallback)
    raise SystemExit("Install Rust 1.95 or newer first.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, help="Horizon checkout at the manifest's pinned commit")
    parser.add_argument("--package-only", action="store_true", help="Skip Rust tests; still validate the package")
    args = parser.parse_args()
    cargo = cargo_executable()
    manifest = tomllib.loads((ROOT / "horizon-mod.toml").read_text())
    package_version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    if package_version != manifest["version"]:
        raise SystemExit("Cargo.toml and horizon-mod.toml versions must match.")
    if not (NATIVES / "checksums.json").is_file():
        run(sys.executable, ROOT / "scripts/build-natives.py")
    checksums = json.loads((NATIVES / "checksums.json").read_text())
    for relative, expected in checksums.items():
        binary = NATIVES / relative
        if not binary.is_file() or hashlib.sha256(binary.read_bytes()).hexdigest() != expected:
            raise SystemExit(f"Helper checksum mismatch: {relative}. Rebuild with scripts/build-natives.py.")
    # Native packages accept Rust source under src/, not arbitrary JSON or executables.
    checksum_source = '// Generated from the shared Go helper checksums.\npub const JSON: &str = r#"' + json.dumps(checksums, indent=2) + '"#;\n'
    checksum_file = ROOT / "src/checksums.rs"
    if not checksum_file.exists() or checksum_file.read_text() != checksum_source:
        checksum_file.write_text(checksum_source, encoding="utf-8")

    if args.source:
        source = args.source.resolve()
        revision = subprocess.check_output(["git", "-C", str(source), "rev-parse", "HEAD"], text=True).strip()
        if revision != manifest["native"]["horizon"]:
            raise SystemExit(f"Source commit {revision} does not match the mod pin {manifest['native']['horizon']}.")
        # A separate development manifest leaves the distributable SDK dependency untouched.
        work = ROOT / ".horizon/check"
        work.mkdir(parents=True, exist_ok=True)
        package_tool = work / "horizon-package.rs"
        package_source = (ROOT / "scripts/horizon-package.rs.in").read_bytes()
        if not package_tool.exists() or package_tool.read_bytes() != package_source:
            package_tool.write_bytes(package_source)
        source_path = lambda path: json.dumps(str(path).replace("\\", "/"))
        dependencies = (ROOT / "Cargo.toml").read_text().split("[dependencies]\n", 1)[1].split("[workspace]", 1)[0]
        dependencies = dependencies.replace('".horizon/sdk/api/crates/horizon-mod-api"', source_path(source / "crates/horizon-mod-api"))
        dev_manifest = (
            '[package]\nname = "tailcat-for-horizon"\nversion = ' + json.dumps(package_version) + '\nedition = "2024"\n'
            '[lib]\npath = "../../src/lib.rs"\n[dependencies]\n' + dependencies +
            '\nhorizon-mod-package = { path = ' + source_path(source / "crates/horizon-mod-package") + ', features = ["index"] }\n'
            '[[bin]]\nname = "package-tailcat"\npath = "horizon-package.rs"\n[workspace]\n'
        )
        (work / "Cargo.toml").write_text(dev_manifest, encoding="utf-8")
        build_manifest = work / "Cargo.toml"
        if not args.package_only:
            run(cargo, "test", "--manifest-path", build_manifest, "--lib")
            run(cargo, "clippy", "--manifest-path", build_manifest, "--all-targets", "--", "-D", "warnings")
        run(cargo, "run", "--manifest-path", build_manifest, "--bin", "package-tailcat", "--", ROOT)
    else:
        if not args.package_only:
            # Fetch the signed SDK before plain Cargo resolves its path dependency.
            run(cargo, "horizon-mod", "hooks", "client_tick_post", cwd=ROOT)
            run(cargo, "test", "--manifest-path", ROOT / "Cargo.toml", "--lib")
            run(cargo, "clippy", "--manifest-path", ROOT / "Cargo.toml", "--all-targets", "--", "-D", "warnings")
        run(cargo, "horizon-mod", "build", cwd=ROOT)
        run(cargo, "horizon-mod", "check", ROOT / "target/horizon-mod/tailcat_for_horizon.hmod", cwd=ROOT)

    output = ROOT / "target/horizon-mod"
    distribution = output / f"tailcat-for-horizon-{package_version}.zip"
    with zipfile.ZipFile(distribution, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.write(output / "tailcat_for_horizon.hmod", "horizon-native-mods/tailcat_for_horizon.hmod")
        for relative in checksums:
            binary = NATIVES / relative
            info = zipfile.ZipInfo("tailcat-for-horizon/native/" + relative)
            info.create_system = 3
            info.external_attr = (stat.S_IFREG | 0o755) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, binary.read_bytes())
        archive.write(ROOT / "LICENSE", "tailcat-for-horizon/LICENSE")
        archive.write(ROOT / "README.md", "tailcat-for-horizon/README.md")
    print(f"Distribution: {distribution}")
    print("The .hmod contains source. A launcher native-build for the pinned game is still required.")


if __name__ == "__main__":
    main()
