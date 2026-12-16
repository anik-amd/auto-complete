# Greywrite

Pith-style, system-wide inline AI autocomplete for Windows — tiny, fast, low-resource, written in Rust. Greywrite works in any text field that exposes Windows UI Automation text, and talks to any OpenAI-compatible API. The default endpoint is a local [OpenLapwing](http://127.0.0.1:8399/v1) gateway; no data leaves your machine unless you point it somewhere else.

> Independent implementation. Greywrite is not affiliated with, and shares no code with, Pith.

## Features

- **Inline ghost text** at the caret after you pause typing, or a small dark pill when text already follows the caret.
- **Accept keys**: `Right Arrow` accepts the next phrase when the ghost sits at the end of your text; `Shift+Right` asks for a different suggestion; `Ctrl+Right` or `Shift+Tab` accepts a single word; `Esc` dismisses. `Tab` still accepts as a fallback (and fixes typos). Accept keys are grabbed globally only while a suggestion is on screen. When text already follows the caret (pill mode), the bare `Right Arrow` is left alone so you can keep moving the caret.
- **Manual trigger**: `Ctrl+Shift+Space` asks for a suggestion right away.
- **Local typo fixes**: after you type a misspelled word and a space, a pill offers the most likely correction (`teh` → `the`); press `Tab` to fix it. Runs fully offline against an embedded 10k-word frequency dictionary.
- **Style learning** (optional): accepted phrases are kept in a small capped local ring and used as few-shot examples.
- **Tray app**: Settings window, Pause/Resume, Start with Windows (HKCU Run key, no admin needed), Exit.
- **Privacy-minded**: no keyboard hook, no key logging, password fields and common password managers/terminals are skipped, and the overlay is excluded from screen capture (`WDA_EXCLUDEFROMCAPTURE`).
- **Small native binary**: raw Win32 + UI Automation, no Electron/WebView/runtime.

## Install

1. Download `greywrite.exe` from [Releases](../../releases) (or grab the artifact from a green CI run).
2. Run it. On first launch the Settings window opens.
   - Keep the defaults if you use OpenLapwing: base URL `http://127.0.0.1:8399/v1`, model `auto`, empty API key.
   - Click **Fetch models** to populate the model list, and **Test connection** to verify.
3. Click **Save**. Greywrite lives in the notification area (tray). Double-click the tray icon to reopen Settings.

The binary is not code-signed, so Windows SmartScreen may warn on first launch: choose **More info → Run anyway**. You can also check the published SHA-256 file from the release.

### Using another OpenAI-compatible API

Set the base URL (with or without `/v1`), model id, and API key in Settings (or in `%APPDATA%\Greywrite\config.json`). Greywrite calls `POST {base}/v1/chat/completions` and `GET {base}/v1/models`.

## Usage

| Action | Shortcut |
| --- | --- |
| Accept the next phrase (sentence/clause up to punctuation) | `Right Arrow` (inline ghost) or `Tab` |
| Change the suggestion (ask again) | `Shift+Right` |
| Accept one word | `Ctrl+Right` or `Shift+Tab` |
| Dismiss the current suggestion | `Esc` |
| Request a suggestion now | `Ctrl+Shift+Space` |
| Accept a typo fix | `Right Arrow` or `Tab` while the typo pill is visible |
| Open Settings | Double-click tray icon or tray menu → Settings |
| Pause / resume | Tray menu → Pause / Resume |
| Quit | Tray menu → Exit |

Greywrite waits for a short pause (`debounce_ms`, default 350 ms) after a text change, then reads the focused field through UI Automation and asks the configured API for a continuation. Suggestions are cleaned locally: leading space normalized, overlap with existing text removed, and the word count capped.

### Where it works

Any app whose focused text control exposes the UI Automation `TextPattern` (Notepad, WordPad, Word, browsers with accessibility enabled, many WinUI/WPF/Win32 edit controls, etc.). Password fields, password managers, terminals/consoles, the logon/lock screen, and Greywrite's own windows are skipped by design.

## Privacy

- WinEvent hooks (`foreground`, `value change`, `text selection change`) only post a generic "activity happened" message to Greywrite's hidden window; they never carry typed characters.
- Text is read via UI Automation only after the typing pause, and only from the focused control. Password fields (`IsPassword`) are ignored before any text is read.
- Requests send the text before/after the caret, the focused app name, and (if style learning is on) up to three recent accepted snippets. Nothing else.
- Local data lives in `%APPDATA%\Greywrite\`: `config.json`, `style.json` (last 16 accepted snippets), `stats.json` (counters).
- The overlay window is click-through, never activates, and is excluded from screen capture.

## Configuration

`%APPDATA%\Greywrite\config.json` is created on first run. Defaults:

```json
{
  "base_url": "http://127.0.0.1:8399/v1",
  "api_key": "",
  "model": "auto",
  "enabled": true,
  "fix_typos": true,
  "learn_style": true,
  "autostart": false,
  "debounce_ms": 350,
  "max_words": 8,
  "temperature": 0.3,
  "context_chars": 1000,
  "after_chars": 400,
  "request_timeout_ms": 6000
}
```

Values are clamped on load (for example `debounce_ms` 80–3000, `max_words` 1–40). The Settings window edits the user-facing subset.

## CLI

The same executable doubles as a small cross-platform CLI (useful for scripts and CI):

```
greywrite --version
greywrite --help
greywrite --selftest
greywrite --probe [--base-url URL] [--api-key KEY] [--model ID]
greywrite --complete "I saw teh" --base-url http://127.0.0.1:8399/v1 --model auto --max-words 8
greywrite --complete - --max-words 4 < input.txt
```

- `--complete` prints the cleaned continuation (or nothing when the model has no useful continuation). It exits nonzero on API errors.
- `--probe` lists model ids from the endpoint.
- Extra GUI flags: `--no-first-run` (do not auto-open Settings on first launch), `--no-settings` (disable the Settings window), and the hidden `--exit-after-ms N` used by the CI smoke test.

## Build from source

Requirements: Windows 10/11 x64 and a Rust toolchain (stable, MSVC target). No OpenSSL, Node, or WebView runtime is needed — TLS is `rustls`.

```powershell
cargo build --release --workspace
.\target\release\greywrite.exe --selftest
```

The release profile is tuned for size (`opt-level = "z"`, LTO, strip, `panic = "abort"`).

Project layout:

```
crates/greywrite-core   platform-free core: config, prompt, output fitting, trigger policy,
                        local typo engine, acceptance splitting, style memory, stats,
                        OpenAI-compatible HTTP client (reqwest + rustls)
crates/greywrite        Windows tray app (raw Win32/UIA) + CLI
scripts/e2e.ps1         end-to-end test against a local PowerShell mock OpenAI server
.github/workflows/ci.yml       Linux tests/clippy/fmt + Windows build, e2e, GUI smoke
.github/workflows/release.yml  tag-triggered release with exe + SHA-256
```

## Continuous integration

- **Linux**: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `--selftest`.
- **Windows**: clippy, tests, release build, `--selftest`, `scripts/e2e.ps1` (mock `/v1/models` and `/v1/chat/completions`), and a short GUI smoke run (`--no-first-run --no-settings --exit-after-ms 1500`). The built `greywrite.exe` is uploaded as an artifact.

## Credits and licenses

- Code: MIT (see `LICENSE`).
- Typo dictionary: `crates/greywrite-core/data/words.txt` is a frequency-ordered list of common single English words compiled for this project's local spell-checking heuristic.
- Built with the [`windows`](https://crates.io/crates/windows) crate; HTTP via `reqwest`/`rustls`.

## Troubleshooting

- **No ghost text in an app**: the focused control may not expose UI Automation `TextPattern`, or the app is in Greywrite's skip list (terminals, password managers). Try Notepad first to confirm the endpoint works.
- **Nothing happens / API errors**: run `greywrite --probe --base-url http://127.0.0.1:8399/v1` or use **Test connection** in Settings. Check that OpenLapwing (or your provider) is running and the model id is valid.
- **Settings window won't open from tray**: launch `greywrite.exe` again; the single-instance handoff asks the running copy to show Settings.
- **Start with Windows**: managed via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `Greywrite`, which stores the quoted path of the executable. Moving the exe requires re-toggling the option.
