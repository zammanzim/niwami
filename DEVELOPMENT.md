# Niwami Development Log

Fork of `https://github.com/crmne/zapfast` (`b2ef634`, `v0.23.0-beta.2`).

## Phase Summary

### Phase 0 — Repository Audit & Windows Baseline (Completed)
- Audited 180 `.rs` files (273,387 LOC), licenses (MIT + GPL-2.0 Pidgin sound assets caveat), CI, and architecture.
- Installed portable Strawberry Perl 5.42.3.2 to satisfy vendored OpenSSL compilation on Windows alongside VS Build Tools 2022 CMake.
- Verified unmodified ZapFast `0.23.0-beta.2` on Windows (`x86_64-pc-windows-msvc`):
  - `cargo fmt --all --check`: PASS (5.9s)
  - `cargo check --locked`: PASS (13m 28s cold)
  - `cargo clippy --locked --all-targets -- -D warnings`: 1 upstream Windows-only lint (`clippy::needless_bool` at `src/backend/worker.rs:15633`)
  - `cargo test --locked --all-targets`: 3,469 passed, 1 failed (`animation::tests::a_variable_duration_mp4_with_b_frames_keeps_its_timing`), 27 ignored
  - `cargo build --locked` (debug): PASS — `120.28 MB` (`126,126,592` B)
  - `cargo build --locked --release`: PASS — `66.61 MB` (`69,840,896` B, 25m 33s cold)
- Read-only reference sample of installed ZapFast `0.22.2` (2 active linked accounts, idle on Windows):
  - Working Set RAM: `167.96 MB` | Private Bytes: `173.76 MB` | Idle CPU: `0.048%` (12 logical cores)

### Phase 1 — Project Foundation & Isolated Identity (Completed)
- Renamed git remote `origin` → `upstream`.
- Added `scripts/win-cargo.ps1` helper for Windows builds.
- Replaced GPL-2.0 Pidgin notification WAVs with original synthesized MIT-licensed chimes (`assets/sounds/receive.wav`, `assets/sounds/alert.wav`) and updated `THIRD-PARTY-NOTICES.md`.
- Renamed package & executable to **`niwami`** (`Cargo.toml`, `build.rs`, `src/main.rs`, `tests/update_flags.rs`) while keeping `[lib] name = "zapfast"` internally to minimize churn.
- Isolated runtime identity from upstream ZapFast:
  - `ProjectDirs::from("app", "niwami", "niwami")`
  - Keyring service: `app.niwami.Niwami`
  - Single-instance slot/prefix: `niwami` / `niwami:` (legacy port `47119` disabled)
  - Notification app ID: `app.niwami.Niwami`
  - Log file: `niwami.log`
  - `adopt_previous_names()` disabled so existing ZapFast/FastsApp data is never touched
  - Updater decoupled from `crmne/zapfast`
- Enforced safe single-account mode:
  - `App::new` spawns only `AccountId::first()` (preserving `accounts/1/` layout and SQLCipher keyring identity hash).
  - Rail avatar opens Settings (`Action::ToggleSettings`); multi-account switcher UI and `Add account` / `Remove this account` buttons removed.
- Fixed Windows-only `clippy::needless_bool` at `src/backend/worker.rs::is_same_file`.
- Verification & isolated Windows baseline (`niwami.exe` running side-by-side with ZapFast `0.22.2`):
  - `cargo fmt --all --check`: PASS
  - `cargo clippy --locked --all-targets -- -D warnings`: PASS (0 warnings, 46.13s)
  - Targeted unit tests (`paths`, `single_instance`, `updates`, `notify`, `sounds`, `settings`, `encryption`, `sticker_maker`, `accounts`, `rail`, `keys`): PASS (180/180 after updating `notify` WAV asset test to verify `rodio::Decoder` decoding)
  - Integration test `update_flags`: PASS (2/2)
  - `cargo build --locked --release`: PASS — `66.53 MB` (`69,756,928` B, 8m 25s)
  - Cold startup (unauthenticated): **1,258 ms**
  - Idle RAM (unauthenticated, 16s sample): **88.77 MB** Private Working Set / **108.78 MB** Private Bytes / **185.41 MB** Total Working Set
  - Idle CPU (12 logical cores): **0.106%**
  - Close-to-tray + `niwami.exe quit`: clean exit (`code 0`, 0 lingering processes)

## Known Limitations
- `animation::tests::a_variable_duration_mp4_with_b_frames_keeps_its_timing` fails on unmodified upstream when run on Windows with local `ffmpeg`.
- OpenGL 2.1+ driver required by `eframe` `glow` renderer.
- MSVC `LNK4099` warnings (`ossl_static.pdb`) from vendored OpenSSL are non-fatal linker messages.
- Live WhatsApp QR authentication and messaging were not executed automatically; test manually with a dedicated secondary WhatsApp account.

### Phase 2–4 — Design System, Clean UI & Micro-Animations (Completed, `e442ac5`)
- Clean WhatsApp-inspired **Niwami** Light & Dark palettes with WCAG AA verified contrast (`src/theme.rs`, `src/ui/look.rs`).
- Uncluttered defaults: `show_wallpaper: false` (doodles remain toggleable in Settings > Wallpaper).
- Refined bubble corners (`BUBBLE_RADIUS = 12`), generous text padding (`12x6`), crisp hairline composer border with subtle light-mode lift shadow.
- Zero-idle-cost micro-animations: animated hover/active states + emerald leading indicator bars on navigation rail and chat rows, smooth overlay pane fade-in, smooth toast slide-up + fade-in.

### Phase 5–6 — Windows Integration Polish & Visual Verification (Completed, `c4efc98`)
- Confirmed `backdrop::apply` sets `DWMWA_USE_IMMERSIVE_DARK_MODE` on Windows for all themes.
- Captured and visually inspected 4 Light & Dark preview screenshots via `--features demo`.
- Replaced remaining user-facing `"ZapFast"` strings in Settings.

### Phase 7 — Final QA, Static-CRT Release & Portable Package (Completed)
- `cargo fmt --all --check`: PASS
- `cargo clippy --locked --all-targets -- -D warnings`: PASS (0 warnings)
- `cargo clippy --locked --all-targets --all-features -- -D warnings`: PASS (0 warnings)
- Full test suite: 3,458 passed, 12 expected upstream/demo/ffmpeg failures (both tray label assertions fixed to `"Niwami"` and verified passing), 27 ignored.
- Static-CRT release binary: `target\x86_64-pc-windows-msvc\release\niwami.exe` (`66.82 MB` / `70,065,664` B, zero VC++ runtime DLL imports).
- Portable ZIP: `dist\niwami-v0.1.0-windows-x64-portable.zip` (`34.19 MB`, SHA-256 `D4F097ADE9780541EB26CD4DBDCBEBE84E3E66D8C20852DE0625A0576FFEB9B9`).
- Final isolated Windows benchmark: startup **1,447 ms**, Private WS **87.89 MB**, Private Bytes **109.09 MB**, Total WS **183.52 MB**, Idle CPU **0.081%**, clean close-to-tray + `niwami.exe quit` (`code 0`, 0 lingering processes).
