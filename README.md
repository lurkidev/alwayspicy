 <p align="center"><img src="assets/logo.png" width="96" alt="Always Spicy"></p>
<h1 align="center">Always Spicy</h1>
<p align="center">Reapplies Spicetify when Spotify updates.</p>
<p align="center"><img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4?style=flat-square&logo=windows&logoColor=white" alt="Windows 10 and 11"> <img src="https://img.shields.io/badge/language-Rust-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust"> <img src="https://img.shields.io/badge/version-1.2.0-F26B1D?style=flat-square" alt="Version 1.2.0"> <img src="https://img.shields.io/badge/license-MIT-3DA639?style=flat-square" alt="MIT License"></p>

## What it does

- Detects changes to the installed Spotify version.
- Shows a native prompt to reapply Spicetify, with a progress bar.
- Runs Spicetify commands in the background.

## Requirements

- Windows 10 21H2 or later, or Windows 11 (x64).
- Spotify installed using the classic desktop installer.
- Spicetify CLI installed and already applied.
- Stable Rust, the MSVC toolchain and Windows SDK to build from source.

## Installation

**Download:** get the latest Windows build from the [Releases page](https://github.com/lurkidev/alwayspicy/releases).

<p align="center"><a href="https://github.com/lurkidev/alwayspicy/releases/download/1.2.0/AlwaysSpicy-x86-x64.exe"><img src="https://img.shields.io/badge/Download-Windows%20x64-F26B1D?style=for-the-badge&logo=windows&logoColor=white" alt="Download for Windows x64"></a></p>

**Build from source:** to compile the open-source code, install Rust, Visual Studio Build Tools and the Windows SDK, then run from the project root:

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File .\instalar.ps1
```

## Usage

Double-clicking Always Spicy opens Spotify, or brings its window to the foreground if it is already running. When a Spotify update is detected, a prompt offers to reapply Spicetify. If no update is pending, Spotify opens without a prompt. Always Spicy stays in the system tray. Its menu can check for updates, open the log, open the data folder or exit.

## Releases

| Version | Download | Release |
|---|---|---|
| **1.2.0** | [Windows executable](https://github.com/lurkidev/alwayspicy/releases/download/1.2.0/AlwaysSpicy-x86-x64.exe) | [View release](https://github.com/lurkidev/alwayspicy/releases/tag/1.2.0) |

## Limitations

- The Microsoft Store version of Spotify is not supported.
- On Windows 11, pinning the shortcut to the Start menu must be done manually.

## License

Licensed under the MIT License. See [LICENSE](LICENSE).

Always Spicy is not an official Spotify or Spicetify project and is not affiliated with either project.
