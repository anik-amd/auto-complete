# Greywrite Implementation Plan (v0.1)

Goal: tiny Windows tray app that shows inline AI autocomplete in any text field,
using any OpenAI-compatible API (default: OpenLapwing at `http://127.0.0.1:8399/v1`).
No local Rust/Go toolchain on the dev machine: all builds/tests run in a GitHub
Codespace (targeted `cargo check --target x86_64-pc-windows-msvc`) and GitHub
Actions (real Windows build + tests + e2e mock).

## Architecture

```
crates/greywrite-core   (pure Rust, runs/tests on Linux + Windows)
  config.rs   Config JSON (%APPDATA%\Greywrite\config.json), defaults, clamping, load/save
  prompt.rs   system + user prompt builder (few-shot style examples)
  fit.rs      clean model output, leading space, overlap trim, word cap
  policy.rs   when to ask for a completion, inline vs pill display
  typo.rs     local dictionary typo detection (Damerau-Levenshtein 1, edit generation)
  accept.rs   Tab = next phrase, Ctrl+Right/Shift+Tab = next word
  style.rs    learned few-shot samples from accepted suggestions
  stats.rs    counters persisted to stats.json
  api.rs      OpenAI-compatible blocking client (reqwest + rustls) + mock-server tests

crates/greywrite        (Windows binary, Win32 only)
  main.rs       CLI (--version/--help/--selftest/--complete/--probe/--exit-after-ms) + app wiring
  app.rs        state machine: debounce -> context read -> typo/API -> overlay -> hotkeys -> inject
  uia.rs        MTA reader thread, IUIAutomation2 timeouts, text pattern, caret rect, font attributes
  events.rs     SetWinEventHook (foreground / value change / text selection change) -> WM_APP_ACTIVITY
  overlay.rs    layered click-through no-activate topmost tool window, GDI mask rendering
  inject.rs     SendInput: unicode text, backspaces, key forwarding
  hotkeys.rs    RegisterHotKey only while suggestion visible + manual trigger
  tray.rs       Shell_NotifyIconW tray icon + popup menu, runtime-drawn HICON
  settings.rs   native Win32 settings window (modeless, created programmatically)
  api_worker.rs background thread; coalesces requests by generation id
  autostart.rs  HKCU Run registry value
  single_instance.rs  named mutex + FindWindow handoff to open Settings
```

## Safety / privacy
- No keyboard hook, no keystroke log. WinEvents only signal "something changed" and
  never carry typed text. Text is read via UI Automation only after a typing pause.
- Password fields (`IsPassword`), password managers, terminals, logon/lock UI, and
  own process are skipped.
- Overlay is `WS_EX_TRANSPARENT | WS_EX_NOACTIVATE` and excluded from capture
  (`WDA_EXCLUDEFROMCAPTURE`).
- Nothing but text context + app name is sent to the configured API base URL.

## Tasks
1. Scaffold workspace/core + tests; push; open Codespace; `cargo test -p greywrite-core`.
2. Implement Windows app modules; iterate `cargo check --target x86_64-pc-windows-msvc`.
3. CI: ubuntu core tests/clippy/fmt; windows workspace tests, clippy, release build,
   `--selftest`, `--complete` e2e against PowerShell mock server, GUI smoke.
4. Tag release workflow: exe + sha256 on GitHub Releases.
5. Remove Codespace to preserve free-tier quota.
