# Tailcat for Horizon

Native Rust port of the original [Tailcat for Minecraft Fabric client mod](https://github.com/tailscale/tailcat-for-minecraft), for Minecraft **26.3** on Horizon.
It reuses the existing Go helper, WireGuard/NAT traversal/DERP transport, and `mcl1_` invitations.
No Tailscale installation or TUN interface is required.

## Compatibility and status

Version 0.1.1 pins Horizon commit `11cd4438f756aa5ed1fb90802dfde0cf7a9e38be` from
[horizon-rust/horizon](https://github.com/horizon-rust/horizon), the launcher version
`nightly-2026-12-06-11cd443` (the Dec 6 build, shown as Stable in the launcher).
Its render-frame mixin uses the
game's ordinary `lan_control`/`lan_open` path to publish the integrated server.
It therefore requires this exact game build and its native SDK; an arbitrary installed
Nightly cannot be substituted. The launcher compiles native mod source against that SDK.

The Windows x64 native build has passed against the published SDK, including mixin
transformation and installation. Five Rust tests, Clippy and package validation pass.
A fresh test world also passed an offscreen game check: the pause-menu button opens
the dialog, sharing publishes the LAN server and produces an invitation, and Stop ends
the share. The test game exits without leaving a helper running.
A two-player Minecraft session and native builds on other platforms still need validation.
Keep the supplied `Cargo.lock`: shared registry dependencies must match the SDK's versions.

The original Fabric mod targets 1.21.1. Invitations use the same format, but both players
must run compatible Minecraft protocol versions. A 1.21.1 client cannot join a 26.3 world.
The Fabric development offline-auth bypass is deliberately not carried into the port.

Both sides must use the updated helper. Invitations made by the old August 2026
helper lack the separate discovery key current Tailcat requires, and are rejected.
Restart the share to issue a fresh invitation after updating. The `mcl1_` envelope
is unchanged; its Tailcat address now includes discovery and WireGuard pre-shared keys.

## Build

Requirements: Rust 1.95+ with Clippy, Python 3.11+, Go 1.21+ and Git.
Run the commands below from the root of this repository. The Go helper source is included
under `helper/`. On a fresh checkout the package builder cross-compiles all six helpers
into `helper/bin/` with the pinned Go 1.27.4 toolchain. The helper uses Tailcat v0.8.0
and Tailscale v1.106.3. After changing helper source, run `python scripts/build-natives.py`
and then rebuild the Horizon distribution.

With a published SDK and `cargo-horizon-mod` installed:

```sh
python scripts/build-horizon.py
```

When the SDK release is unavailable, check and package against the public source:

```sh
git clone --filter=blob:none https://github.com/horizon-rust/horizon .horizon/source
git -C .horizon/source checkout 11cd4438f756aa5ed1fb90802dfde0cf7a9e38be
python scripts/build-horizon.py --source .horizon/source
```

`--source` verifies the commit, uses a separate development Cargo manifest under
`.horizon/check/`, runs Rust tests and Clippy, and packs and reopens the `.hmod` using
Horizon's own package library. The distributable manifest keeps the required
`.horizon/sdk/api/crates/horizon-mod-api` dependency. The source checkout and SDK are
ignored by Git. `--package-only` skips tests but retains package validation.

Outputs:

- `target/horizon-mod/tailcat_for_horizon.hmod`: native source package.
- `target/horizon-mod/tailcat-for-horizon-0.1.1.zip`: game-folder distribution with all six helpers.

These paths are relative to the repository root. No game executable, SDK, player data or Minecraft
assets are included. Keep this repository's BSD licence and generate the Go dependency
notices before publishing a release, as for the original mod.

## Install and use

1. Extract the distribution ZIP into the **game folder of a test instance**. This creates
   `horizon-native-mods/tailcat_for_horizon.hmod` and `tailcat-for-horizon/native/...`.
   Horizon refuses executable payloads inside `.hmod`; the helpers must stay beside it.
   On Unix, ensure the matching helper is executable (`chmod u+x .../mclink-helper`).
2. Enable `tailcat_for_horizon` in Horizon's Mods UI, or add
   `mod.tailcat_for_horizon:true` to that instance's `horizon-mods.txt`.
   If you installed an earlier ZIP, move `tailcat_for_horizon.hmod` from `horizon-mods/`
   into `horizon-native-mods/`. The launcher only discovers native builds in the latter.
3. Install/select `nightly-2026-12-06-11cd443`, then use the launcher's native-mod build
   and explicitly trust native code. Later Nightlies need a separate port.
   With its CLI, the source project can also be built using:

   ```sh
   horizon-launcher native-build . --version nightly-2026-12-06-11cd443 --instance "Tailcat Test" --trust-native-code
   ```

4. Host: open a singleplayer world, pause, click **Share with Tailcat** at the upper left,
   then **Share with Tailcat** in the dialog. Once ready, **Copy invitation** and send it
   privately to the joining player.
5. Guest: on the title screen or Multiplayer, click **Connect with Tailcat**, paste the
   invitation and connect. Keyboard users can open either dialog with **Ctrl+Shift+T**;
   Tab, Enter, Ctrl+V and Escape work within the dialog.

Back/Escape closes the dialog while a host share continues; it cancels a pending join.
**Stop Tailcat** terminates the current session;
leaving the host world or the joined remote world also ends its helper session. Closing the
game closes helper stdin, and a background worker kills/reaps an unresponsive helper.
Startup times out after 20 seconds. The helper is hash-checked before every start.

Stopping Tailcat revokes the tunnel invitation. As with the Fabric mod, the world remains
published to the ordinary LAN until you close the world. This mod never changes its
authentication or guest-command settings.
