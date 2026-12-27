# Niwami

A lightweight, native WhatsApp desktop companion client for Windows built with
**Rust**, **egui**, and **[whatsapp-rust](https://github.com/oxidezap/whatsapp-rust)**.

Niwami is a Windows-focused fork of **[ZapFast](https://github.com/crmne/zapfast)**
(`v0.23.0-beta.2`, commit `b2ef634`). It links to your phone as a genuine
companion device through WhatsApp Linked Devices — no Electron, no Tauri, no
WebView, no Chromium, and no automation.

## Disclaimer

Niwami is an **unofficial** WhatsApp client and is not affiliated with,
endorsed by, or sponsored by WhatsApp LLC or Meta Platforms, Inc. Using an
unofficial client may violate WhatsApp's Terms of Service and could result in
account restrictions or suspension. Use at your own risk, and test with a
dedicated secondary account during development.

## Key Characteristics

- **Native & lightweight**: Rust + `egui`/`eframe` (`glow`, OpenGL 2.1+).
- **Isolated identity**: Uses its own config, state, cache, runtime lock,
  notification ID, and Windows Credential Manager service (`app.niwami.Niwami`)
  so it never collides with an existing ZapFast installation.
- **Single-account mode**: Focused UI and runtime anchored to one linked device.
- **Local-first & encrypted**: SQLCipher message archive protected by a random
  32-byte key stored in Windows Credential Manager.
- **Zero telemetry**: No analytics, no hosted backend, no third-party message
  relay.

## Building on Windows

Prerequisites:
- Rust toolchain (`1.100.1`, `x86_64-pc-windows-msvc`)
- Visual Studio Build Tools 2022 (MSVC + Windows SDK + bundled CMake)
- Strawberry Perl (required for vendored static OpenSSL compilation)

Use the helper script so Strawberry Perl and VS CMake are placed on `PATH`
without overriding MSVC with MinGW:

```powershell
.\scripts\win-cargo.ps1 check --locked
.\scripts\win-cargo.ps1 clippy --locked --all-targets -- -D warnings
.\scripts\win-cargo.ps1 test --locked --all-targets
.\scripts\win-cargo.ps1 build --locked --release
```

See [DEVELOPMENT.md](DEVELOPMENT.md) for architecture notes, phase progress,
baseline measurements, and known limitations.

## License & Attribution

Licensed under the [MIT License](LICENSE).

- Upstream project: [ZapFast](https://github.com/crmne/zapfast) — Copyright (c) 2026 Carmine Paolino (MIT).
- Protocol: [whatsapp-rust](https://github.com/oxidezap/whatsapp-rust).
- UI & desktop foundation: [egui](https://www.egui.rs) and [fastframe](https://github.com/crmne/fastframe).
- Fonts & icons: Inter and Noto Color Emoji (OFL), Lucide (ISC).
- Notification chimes: original synthesized tones created for Niwami (MIT), replacing upstream GPL-2.0 Pidgin sound files.

See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for details.
