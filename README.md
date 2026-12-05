# ALCOMD Discord Presence

This ALCOMD extension shows an approved Unity editing session in Discord desktop. It uses the same public Discord Application ID as ALCOMD v3 and defaults to showing “Editing in Unity”. Project name, Unity version, editor count, and custom text are opt-in settings.

The extension uses the public `background-integration-v1` WIT. The frozen WIT snapshot is in `backend/wit`. The Core handles project observations, local peer authentication, and permission revocation. The guest handles Discord framing, presence and reconnection, and renders settings through Portable UI.

## Install

Open the [Discord Presence listing](https://alcomd.github.io/alcomd-discord-presence/) and select **Install in ALCOMD**, or add the [extension source URL](https://alcomd.github.io/alcomd-discord-presence/sources/com.vrclearn.alcomd-discord-presence.json) in ALCOMD. The [releases page](https://github.com/ALCOMD/alcomd-discord-presence/releases) also offers the `.alcomdextension` archive for local installation.

## Build a development package

Use Rust 1.97.1 and Python 3. Run these commands from an independent checkout.

```sh
rustup target add wasm32-unknown-unknown
cargo test --locked --manifest-path backend/Cargo.toml --target-dir target/backend
cargo build --locked --release --target wasm32-unknown-unknown --manifest-path backend/Cargo.toml --target-dir target/backend
cargo run --locked --manifest-path tools/component/Cargo.toml --target-dir target/tools -- target/backend/wasm32-unknown-unknown/release/alcomd_extension_discord_backend.wasm target/extension.wasm
python tools/package.py --component target/extension.wasm --out target/ALCOMD-Discord-Presence.alcomdextension
```

The archive contains the root `package.json` manifest and the compiled WASM component.

Install the local package through **Extensions** in an ALCOMD build supporting M9. Open the extension details and review the required permissions and local target. Select **Enable** once. Open the extension to review the latest connection status and preview or change privacy settings. Saving settings updates the preview. Closing the ALCOMD window leaves the extension running. Select **Disable** to clear the activity and stop the background guest.

Windows and macOS verify the declared Discord signing identity. On Linux the manifest targets the system package's `/usr/share/discord/Discord` executable.

## Publish a release

Set the new stable version in `package.json` and add its notes to the [changelog](CHANGELOG.md). To preview the release, run **Build and publish a release** in GitHub Actions, select the prepared ref, and enter its `X.Y.Z` version. The run checks the version and builds the candidate on Windows, Ubuntu, and macOS. Its artifact contains the three verified release files.

Push a new `vX.Y.Z` tag for the prepared commit to publish. After CI succeeds, the workflow publishes the verified archive, a byte-identical copy of its root `package.json`, and `SHA256SUMS.txt` covering both files. The tagged workflow starts **Publish extension listing** on the default branch. That workflow uses the [ALCOMD Extension Listing template](https://github.com/ALCOMD/Template-Extension-Listing) and this repository's `source.json` to generate the Pages site and its extension source from the public GitHub Releases. A manual preview ends after the artifact upload.

The source is licensed under AGPL-3.0-only. The vendored WIT files are from the [ALCOMD public extension contract](https://github.com/ALCOMD/ALCOMD/tree/main/specs/extensions/wit/extension-v1).
