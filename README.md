# ALCOMD Discord Presence

This ALCOMD extension shows a Unity editing session in Discord desktop. It uses the same public Discord Application ID as ALCOMD v3 and defaults to showing “Editing in Unity”. Project name, Unity version, editor count, and custom text are opt-in settings.

Presence is off by default. Open the settings page to start the native process on demand. While activity display is enabled the process polls `unity.sessions.current` via the Core connection. It asks for project metadata only when the user selects project name or Unity version. It talks to Discord over a local named pipe on Windows or Unix socket on Linux and macOS. Your preferences are stored in `settings.json` inside the data directory assigned by ALCOMD.

## Install

Open the [Discord Presence listing](https://alcomd.github.io/alcomd-discord-presence/) and select **Install in ALCOMD**, or add the [extension source URL](https://alcomd.github.io/alcomd-discord-presence/com.vrclearn.alcomd-discord-presence/index.json) in ALCOMD. The [releases page](https://github.com/ALCOMD/alcomd-discord-presence/releases) also offers the `.alcomdextension` archive for local installation.

## Build a development package

Use Rust 1.97.1 and Python 3.11 or later. Windows example:

```sh
cargo test --locked --manifest-path backend/Cargo.toml --target-dir target/backend
cargo build --locked --release --manifest-path backend/Cargo.toml --target-dir target/backend
python -B -m unittest discover -s tests -v
python -B tools/package.py --binary windows-x86_64=target/backend/release/alcomd-discord-presence.exe --out target/ALCOMD-Discord-Presence.alcomdextension
```

Linux and macOS use `linux-x86_64` or `macos-aarch64` and a binary without the `.exe` suffix. Pass one `--binary TARGET=PATH` per build. Development packages include only the supplied platforms. Publication requires all three.

Install the local package through **Extensions** and enable it. Open **Discord Presence** to review the connection status and preview or change what others see. Enable activity to follow Core, or select GUI only to follow the last connected GUI. Presence never keeps Core alive. Disable the extension to clear the activity and stop the process.

## Releases

The [release workflow](.github/workflows/release-extension.yml) validates the assembled package against [its manifest](extension/package.json) and publishes the matching [changelog](CHANGELOG.md) section. See the [extension guides](https://github.com/ALCOMD/Extension-Template-Docs).
