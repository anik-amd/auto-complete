# Greywrite

System-wide inline AI autocomplete for Windows. Small Rust tray app. Uses any OpenAI-compatible API. Default is OpenLapwing at http://127.0.0.1:8399/v1.

## Keys

- Right Arrow or Tab: accept next phrase
- Shift+Right: change suggestion
- Ctrl+Right or Shift+Tab: accept one word
- Esc: dismiss
- Ctrl+Shift+Space: ask now
- Right Arrow or Tab on typo pill: fix typo

## Settings

Use the tray icon to open Settings. Set base URL, API key, and model. Config and stats live in %APPDATA%\Greywrite.

## CLI

    greywrite --probe
    greywrite --complete "Hello"
    greywrite --selftest

## Build

    cargo build --release --workspace

## License

MIT
