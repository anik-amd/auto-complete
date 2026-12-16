//! Greywrite: system-wide inline AI autocomplete for Windows.
//!
//! The GUI tray application lives behind `#[cfg(windows)]`; the CLI helpers
//! (`--complete`, `--probe`, `--selftest`, `--version`, `--help`) work on any
//! platform so they can be exercised in CI and scripts.

#![allow(dead_code)]
#![allow(clippy::too_many_arguments)]

#[cfg(windows)]
mod api_worker;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod events;
#[cfg(windows)]
mod hotkeys;
#[cfg(windows)]
mod inject;
#[cfg(windows)]
mod overlay;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod single_instance;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod uia;
#[cfg(windows)]
mod win;

use greywrite_core::config::{config_path, Config};
use greywrite_core::{build_messages, clean_completion, OpenAiClient};
use std::io::Read;
use std::process::ExitCode;

const HELP: &str = "\
Greywrite - system-wide inline AI autocomplete for Windows

USAGE:
    greywrite [OPTIONS]

OPTIONS:
    --version, -V         Print version and exit
    --help, -h            Show this help
    --selftest            Run built-in self tests and exit
    --probe               Check the API endpoint and list available models
    --complete <text>     Print a cleaned completion for <text> and exit
                          (use `-` to read the text from stdin)
        --base-url <url>    Override API base URL
        --api-key <key>     Override API key
        --model <id>        Override model id
        --max-words <n>     Maximum words in the completion
        --temperature <f>   Sampling temperature
        --timeout-ms <n>    Request timeout in milliseconds
        --after <text>      Text after the caret (for --complete)
        --app-name <name>   Application name shown to the model
    --no-first-run        Do not open Settings automatically on first launch
    --no-settings         Disable the Settings window
";

#[derive(Default)]
struct Cli {
    help: bool,
    version: bool,
    selftest: bool,
    probe: bool,
    complete: Option<String>,
    base_url: Option<String>,
    api_key: Option<String>,
    model: Option<String>,
    max_words: Option<u32>,
    temperature: Option<f32>,
    timeout_ms: Option<u64>,
    after: Option<String>,
    app_name: Option<String>,
    no_first_run: bool,
    no_settings: bool,
    exit_after_ms: Option<u64>,
}

fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let mut next = |name: &str| -> Result<String, String> {
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("missing value for {name}"))
        };
        match arg {
            "--help" | "-h" => cli.help = true,
            "--version" | "-V" => cli.version = true,
            "--selftest" => cli.selftest = true,
            "--probe" => cli.probe = true,
            "--no-first-run" => cli.no_first_run = true,
            "--no-settings" => cli.no_settings = true,
            "--complete" => cli.complete = Some(next("--complete")?),
            "--base-url" => cli.base_url = Some(next("--base-url")?),
            "--api-key" => cli.api_key = Some(next("--api-key")?),
            "--model" => cli.model = Some(next("--model")?),
            "--after" => cli.after = Some(next("--after")?),
            "--app-name" => cli.app_name = Some(next("--app-name")?),
            "--max-words" => {
                let v = next("--max-words")?;
                cli.max_words = Some(
                    v.parse::<u32>()
                        .map_err(|_| format!("invalid --max-words value: {v}"))?,
                );
            }
            "--temperature" => {
                let v = next("--temperature")?;
                cli.temperature = Some(
                    v.parse::<f32>()
                        .map_err(|_| format!("invalid --temperature value: {v}"))?,
                );
            }
            "--timeout-ms" => {
                let v = next("--timeout-ms")?;
                cli.timeout_ms = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("invalid --timeout-ms value: {v}"))?,
                );
            }
            "--exit-after-ms" => {
                let v = next("--exit-after-ms")?;
                cli.exit_after_ms = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("invalid --exit-after-ms value: {v}"))?,
                );
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        i += 1;
    }
    Ok(cli)
}

fn config_from_cli(cli: &Cli) -> Config {
    let (mut cfg, _) = Config::load_or_default(&config_path());
    if let Some(v) = &cli.base_url {
        cfg.base_url = v.clone();
    }
    if let Some(v) = &cli.api_key {
        cfg.api_key = v.clone();
    }
    if let Some(v) = &cli.model {
        cfg.model = v.clone();
    }
    if let Some(v) = cli.max_words {
        cfg.max_words = v;
    }
    if let Some(v) = cli.temperature {
        cfg.temperature = v;
    }
    if let Some(v) = cli.timeout_ms {
        cfg.request_timeout_ms = v;
    }
    cfg.sanitize();
    cfg
}

fn cmd_complete(cli: &Cli, text_arg: &str) -> ExitCode {
    let before = if text_arg == "-" {
        let mut buf = String::new();
        if let Err(e) = std::io::stdin().read_to_string(&mut buf) {
            eprintln!("greywrite: reading stdin failed: {e}");
            return ExitCode::from(1);
        }
        buf.trim_end_matches(['\r', '\n']).to_string()
    } else {
        text_arg.to_string()
    };
    let after = cli.after.clone().unwrap_or_default();
    let cfg = config_from_cli(cli);
    let app_name = cli.app_name.as_deref().unwrap_or("cli");
    let messages = build_messages(&before, &after, app_name, cfg.max_words, &[]);
    let client = OpenAiClient::from_config(&cfg);
    match client.complete(&messages, cfg.max_tokens(), cfg.temperature) {
        Ok(raw) => {
            if let Some(cleaned) = clean_completion(&raw, &before, &after, cfg.max_words) {
                println!("{cleaned}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("greywrite: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_probe(cli: &Cli) -> ExitCode {
    let cfg = config_from_cli(cli);
    let client = OpenAiClient::from_config(&cfg);
    match client.list_models() {
        Ok(models) => {
            if models.is_empty() {
                println!("Connected, but no models were listed.");
            } else {
                for m in models {
                    println!("{m}");
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("greywrite: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(windows)]
fn run_gui(cli: &Cli) -> ExitCode {
    let opts = app::GuiOptions {
        no_first_run: cli.no_first_run,
        no_settings: cli.no_settings,
        exit_after_ms: cli.exit_after_ms,
    };
    match app::run(opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("greywrite: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(not(windows))]
fn run_gui(cli: &Cli) -> ExitCode {
    let _ = (cli.no_first_run, cli.no_settings, cli.exit_after_ms);
    eprintln!(
        "greywrite: the tray application runs on Windows only. \
         Use --complete, --probe, --selftest or --help here."
    );
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = match parse_args(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("greywrite: {e}");
            eprintln!("Try 'greywrite --help'.");
            return ExitCode::from(2);
        }
    };
    if cli.help {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if cli.version {
        println!("greywrite {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if cli.selftest {
        return match greywrite_core::selftest() {
            Ok(()) => {
                println!("selftest ok");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("selftest failed: {e}");
                ExitCode::from(1)
            }
        };
    }
    if cli.probe {
        return cmd_probe(&cli);
    }
    if let Some(text) = cli.complete.clone() {
        return cmd_complete(&cli, &text);
    }
    run_gui(&cli)
}
