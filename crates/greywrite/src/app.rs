//! Tray application state, hidden message window, timers and event handling.

use crate::api_worker::{ApiRequest, ApiWorker};
use crate::autostart;
use crate::events::{
    EventHooks, WM_APP_ACTIVITY, WM_APP_API, WM_APP_CTX, WM_APP_FOREGROUND, WM_APP_SHOW_SETTINGS,
    WM_APP_TRAY,
};
use crate::hotkeys::{
    Hotkeys, HOTKEY_CTRL_RIGHT, HOTKEY_ESC, HOTKEY_MANUAL, HOTKEY_RIGHT, HOTKEY_SHIFT_RIGHT,
    HOTKEY_SHIFT_TAB, HOTKEY_TAB,
};
use crate::inject;
use crate::overlay::{Overlay, OverlayContent};
use crate::settings;
use crate::single_instance::{self, HIDDEN_WINDOW_CLASS};
use crate::tray;
use crate::uia::{self, Context, Limits, ReadCmd};
use crate::win;
use greywrite_core::accept;
use greywrite_core::config::{config_path, data_dir};
use greywrite_core::policy::{self, DisplayMode};
use greywrite_core::stats::Stats;
use greywrite_core::style::StyleStore;
use greywrite_core::{build_messages, check_typo, clean_completion, Config, TypoFix};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HBRUSH, HCURSOR, HICON, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const TIMER_DEBOUNCE: usize = 1;
const TIMER_FALLBACK: usize = 2;
const TIMER_VERIFY: usize = 3;
const TIMER_EXIT: usize = 99;

/// Processes where inline completion should never appear.
const SKIPPED_APPS: &[&str] = &[
    "greywrite.exe",
    "keepass.exe",
    "keepassxc.exe",
    "1password.exe",
    "bitwarden.exe",
    "lastpass.exe",
    "dashlane.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "windowsterminal.exe",
    "conhost.exe",
    "openconsole.exe",
    "mintty.exe",
    "wezterm-gui.exe",
    "alacritty.exe",
    "logonui.exe",
    "lockapp.exe",
];

#[derive(Debug, Clone, Copy, Default)]
pub struct GuiOptions {
    pub no_first_run: bool,
    pub no_settings: bool,
    pub exit_after_ms: Option<u64>,
}

#[derive(Clone)]
enum Active {
    Suggestion {
        text: String,
        ctx: Context,
        sig: u64,
    },
    Typo {
        fix: TypoFix,
        ctx: Context,
        sig: u64,
    },
}

impl Active {
    fn sig(&self) -> u64 {
        match self {
            Active::Suggestion { sig, .. } | Active::Typo { sig, .. } => *sig,
        }
    }

    fn ctx(&self) -> &Context {
        match self {
            Active::Suggestion { ctx, .. } | Active::Typo { ctx, .. } => ctx,
        }
    }
}

struct Pending {
    id: u64,
    ctx: Context,
    before: String,
    after: String,
    sig: u64,
    /// Text to avoid repeating when the user asks for a different suggestion.
    avoid: Option<String>,
    /// Number of duplicate-avoidance retries already spent.
    retries: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReadPurpose {
    Normal,
    Manual,
    Verify,
}

pub struct App {
    pub self_ref: Weak<RefCell<App>>,
    pub settings_hwnd: Option<HWND>,
    pub config: Config,
    pub stats: Stats,
    pub style: StyleStore,
    hwnd: HWND,
    overlay: Overlay,
    tray_icon: HICON,
    tray_added: bool,
    hooks: Option<EventHooks>,
    hotkeys: Hotkeys,
    api: ApiWorker,
    reader_tx: Sender<ReadCmd>,
    stats_path: PathBuf,
    style_path: PathBuf,
    config_path: PathBuf,
    generation: u64,
    active: Option<Active>,
    pending: Option<Pending>,
    dismissed_sig: Option<u64>,
    paused: bool,
    no_settings: bool,
    read_purpose: ReadPurpose,
    suppress_activity_until: Instant,
    taskbar_created_msg: u32,
}

fn is_skipped_app(lower_name: &str) -> bool {
    SKIPPED_APPS.iter().any(|s| *s == lower_name)
}

fn foreground_hwnd() -> HWND {
    unsafe { GetForegroundWindow() }
}

pub fn run(opts: GuiOptions) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // Single instance: a second launch just asks the first one to open Settings.
    let _guard = match single_instance::acquire()? {
        Some(guard) => guard,
        None => {
            single_instance::signal_existing();
            return Ok(());
        }
    };

    let cfg_path = config_path();
    let (config, existed) = Config::load_or_default(&cfg_path);
    let first_run = !existed;
    if first_run {
        // Persist defaults so closing Settings on first run does not repeat it.
        let _ = config.save(&cfg_path);
    }
    if config.autostart {
        let _ = autostart::set_enabled(true, &win::exe_path());
    }

    let data = data_dir();
    let stats_path = data.join("stats.json");
    let style_path = data.join("style.json");
    let stats = Stats::load(&stats_path);
    let style = StyleStore::load(&style_path);

    let overlay = Overlay::create()?;

    // Hidden top-level window: receives WinEvent/tray messages and owns timers.
    let class_w = win::wide(HIDDEN_WINDOW_CLASS);
    let title_w = win::wide("Greywrite");
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(hidden_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: win::hinstance(),
            hIcon: HICON(std::ptr::null_mut()),
            hCursor: HCURSOR(std::ptr::null_mut()),
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            hIconSm: HICON(std::ptr::null_mut()),
        };
        RegisterClassExW(&wc);
    }
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(win::hinstance()),
            None,
        )
    }
    .map_err(|e| format!("failed to create hidden window: {e}"))?;

    let tray_icon = tray::create_icon(32);
    let tray_added =
        !tray_icon.0.is_null() && tray::add(hwnd, tray_icon, "Greywrite - inline autocomplete");

    let taskbar_name = win::wide("TaskbarCreated");
    let taskbar_created_msg = unsafe { RegisterWindowMessageW(PCWSTR(taskbar_name.as_ptr())) };

    let (reader_tx, reader_rx) = mpsc::channel();
    uia::spawn_reader(reader_rx);
    let api = ApiWorker::spawn();
    let hooks = EventHooks::install(hwnd);

    let mut hotkeys = Hotkeys::default();
    hotkeys.register_manual(hwnd);

    let app = Rc::new(RefCell::new(App {
        self_ref: Weak::new(),
        settings_hwnd: None,
        config,
        stats,
        style,
        hwnd,
        overlay,
        tray_icon,
        tray_added,
        hooks: Some(hooks),
        hotkeys,
        api,
        reader_tx,
        stats_path,
        style_path,
        config_path: cfg_path,
        generation: 0,
        active: None,
        pending: None,
        dismissed_sig: None,
        paused: false,
        no_settings: opts.no_settings,
        read_purpose: ReadPurpose::Normal,
        suppress_activity_until: Instant::now(),
        taskbar_created_msg,
    }));
    app.borrow_mut().self_ref = Rc::downgrade(&app);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&app) as isize);
    }

    if first_run && !opts.no_settings {
        settings::open(&app);
    }
    if let Some(ms) = opts.exit_after_ms {
        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_EXIT, ms.max(1) as u32, None);
        }
    }

    let mut msg = MSG::default();
    loop {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Tear down the settings window outside of any borrow.
    let settings_hwnd = app.borrow_mut().settings_hwnd.take();
    if let Some(h) = settings_hwnd {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
    app.borrow_mut().shutdown();
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
    }
    drop(app);
    Ok(())
}

impl App {
    fn limits(&self) -> Limits {
        Limits {
            context_chars: self.config.context_chars,
            after_chars: self.config.after_chars,
        }
    }

    fn bump(&mut self) -> u64 {
        self.generation += 1;
        self.api.set_generation(self.generation);
        self.generation
    }

    fn tooltip(&self) -> String {
        if self.paused {
            "Greywrite - paused".to_string()
        } else {
            "Greywrite - inline autocomplete".to_string()
        }
    }

    fn update_tray_tooltip(&mut self) {
        if !self.tray_icon.0.is_null() && self.tray_added {
            tray::update_tooltip(self.hwnd, self.tray_icon, &self.tooltip());
        }
    }

    pub fn readd_tray(&mut self) {
        if self.tray_icon.0.is_null() {
            return;
        }
        let tip = self.tooltip();
        self.tray_added = tray::add(self.hwnd, self.tray_icon, &tip);
    }

    fn save_stats(&self) {
        let _ = self.stats.save(&self.stats_path);
    }

    fn set_timer(&self, id: usize, ms: u32) {
        unsafe {
            let _ = SetTimer(Some(self.hwnd), id, ms.max(1), None);
        }
    }

    fn kill_timer(&self, id: usize) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), id);
        }
    }

    fn arm_debounce(&mut self) {
        self.set_timer(TIMER_DEBOUNCE, self.config.debounce_ms as u32);
    }

    fn stop_suggestion(&mut self) {
        self.overlay.hide();
        if self.hotkeys.accept_registered {
            self.hotkeys.unregister_accept(self.hwnd);
        }
        self.active = None;
        self.pending = None;
        self.kill_timer(TIMER_VERIFY);
    }

    fn schedule_read(&mut self, purpose: ReadPurpose) {
        self.kill_timer(TIMER_DEBOUNCE);
        let id = self.bump();
        self.read_purpose = purpose;
        let limits = self.limits();
        let _ = self.reader_tx.send(ReadCmd::Async {
            id,
            hwnd: win::isize_from_hwnd(self.hwnd),
            msg: WM_APP_CTX,
            limits,
        });
    }

    fn read_sync(&self) -> Option<Context> {
        let (tx, rx) = mpsc::channel();
        self.reader_tx
            .send(ReadCmd::Sync {
                reply: tx,
                limits: self.limits(),
            })
            .ok()?;
        match rx.recv_timeout(Duration::from_millis(1200)) {
            Ok(Ok(ctx)) => Some(ctx),
            _ => None,
        }
    }

    fn on_activity(&mut self) {
        if Instant::now() < self.suppress_activity_until {
            return;
        }
        self.dismissed_sig = None;
        self.kill_timer(TIMER_FALLBACK);
        self.stop_suggestion();
        let _ = self.bump();
        self.arm_debounce();
    }

    fn on_foreground(&mut self) {
        self.suppress_activity_until = Instant::now();
        self.kill_timer(TIMER_FALLBACK);
        self.kill_timer(TIMER_DEBOUNCE);
        self.dismissed_sig = None;
        self.stop_suggestion();
        let _ = self.bump();
        self.arm_debounce();
    }

    fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_DEBOUNCE => {
                self.kill_timer(TIMER_DEBOUNCE);
                self.schedule_read(ReadPurpose::Normal);
            }
            TIMER_FALLBACK => {
                self.kill_timer(TIMER_FALLBACK);
                self.schedule_read(ReadPurpose::Normal);
            }
            TIMER_VERIFY => {
                self.kill_timer(TIMER_VERIFY);
                self.schedule_read(ReadPurpose::Verify);
            }
            _ => {}
        }
    }

    fn eligible(&self, ctx: &Context) -> bool {
        if ctx.is_password || !ctx.has_text_pattern {
            return false;
        }
        let hwnd = win::hwnd_from_isize(ctx.hwnd);
        if !win::is_valid_hwnd(hwnd) {
            return false;
        }
        let pid = if ctx.pid != 0 {
            ctx.pid
        } else {
            win::window_pid(hwnd)
        };
        if pid == std::process::id() {
            return false;
        }
        let name = if ctx.app_name.is_empty() {
            win::process_exe_name(pid)
        } else {
            ctx.app_name.clone()
        };
        !is_skipped_app(&name.to_ascii_lowercase())
    }

    fn on_context(&mut self, id: u64, result: Result<Context, String>) {
        if id != self.generation {
            return;
        }
        let purpose = self.read_purpose;
        let Ok(ctx) = result else {
            if purpose == ReadPurpose::Verify {
                self.stop_suggestion();
            }
            return;
        };
        match purpose {
            ReadPurpose::Verify => {
                let still_valid = match &self.active {
                    Some(Active::Suggestion { ctx: actx, sig, .. }) => {
                        ctx.hwnd == actx.hwnd
                            && self.eligible(&ctx)
                            && policy::context_signature(&ctx.before, &ctx.after) == *sig
                    }
                    _ => false,
                };
                if still_valid {
                    if let Some(Active::Suggestion { ctx: actx, sig, .. }) = &mut self.active {
                        let new_sig = policy::context_signature(&ctx.before, &ctx.after);
                        *actx = ctx;
                        *sig = new_sig;
                    }
                    self.rerender_active();
                } else {
                    self.stop_suggestion();
                    self.process_ctx(ctx, false);
                }
            }
            ReadPurpose::Normal | ReadPurpose::Manual => {
                if self.active.is_some() {
                    return;
                }
                self.process_ctx(ctx, purpose == ReadPurpose::Manual);
            }
        }
    }

    fn request_completion(
        &mut self,
        ctx: &Context,
        sig: u64,
        avoid: Option<String>,
        retries: u8,
        temperature: f32,
    ) {
        let examples = if self.config.learn_style {
            self.style.examples(3)
        } else {
            Vec::new()
        };
        let messages = build_messages(
            &ctx.before,
            &ctx.after,
            &ctx.app_name,
            self.config.max_words,
            &examples,
        );
        let id = self.bump();
        self.pending = Some(Pending {
            id,
            ctx: ctx.clone(),
            before: ctx.before.clone(),
            after: ctx.after.clone(),
            sig,
            avoid,
            retries,
        });
        self.stats.requests += 1;
        self.save_stats();
        self.api.submit(ApiRequest {
            id,
            messages,
            max_tokens: self.config.max_tokens(),
            temperature,
            config: self.config.clone(),
            hwnd: win::isize_from_hwnd(self.hwnd),
            msg: WM_APP_API,
        });
    }

    fn process_ctx(&mut self, ctx: Context, manual: bool) {
        if foreground_hwnd() != win::hwnd_from_isize(ctx.hwnd) {
            return;
        }
        if !self.eligible(&ctx) {
            return;
        }
        if !manual && self.config.fix_typos {
            if let Some(fix) = check_typo(&ctx.before) {
                let inline = policy::display_mode(&ctx.after) == DisplayMode::Inline;
                if self.hotkeys.register_accept(self.hwnd, inline) {
                    let sig = policy::context_signature(&ctx.before, &ctx.after);
                    if !self.present(Active::Typo { fix, ctx, sig }) {
                        self.hotkeys.unregister_accept(self.hwnd);
                    }
                }
                return;
            }
        }
        let allowed = if manual {
            policy::should_request_manual(&ctx.before, &self.config)
        } else {
            policy::should_request(&ctx.before, &ctx.after, &self.config)
        };
        if !allowed {
            return;
        }
        let sig = policy::context_signature(&ctx.before, &ctx.after);
        if !manual && self.dismissed_sig == Some(sig) {
            return;
        }
        self.request_completion(&ctx, sig, None, 0, self.config.temperature);
    }

    fn present(&mut self, active: Active) -> bool {
        let Some(caret) = active.ctx().effective_caret() else {
            return false;
        };
        let shown = match &active {
            Active::Suggestion { text, ctx, .. } => match policy::display_mode(&ctx.after) {
                DisplayMode::Inline => self.overlay.show(&OverlayContent::Ghost {
                    text,
                    caret,
                    font: &ctx.font,
                }),
                DisplayMode::Pill => self.overlay.show(&OverlayContent::Pill {
                    text,
                    caret,
                    hint: None,
                }),
            },
            Active::Typo { fix, .. } => self.overlay.show(&OverlayContent::Pill {
                text: &fix.replacement,
                caret,
                hint: Some("→ to fix"),
            }),
        };
        if shown {
            self.active = Some(active);
        } else {
            self.overlay.hide();
        }
        shown
    }

    /// Re-render the current suggestion after the caret moved slightly.
    fn rerender_active(&mut self) -> bool {
        let Some(active) = self.active.take() else {
            return false;
        };
        if self.present(active) {
            true
        } else {
            self.hotkeys.unregister_accept(self.hwnd);
            false
        }
    }

    fn on_api_result(&mut self, id: u64, result: Result<String, String>) {
        if id != self.generation {
            return;
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        if pending.id != id {
            return;
        }
        match result {
            Err(_) => {
                self.stats.failures += 1;
                self.save_stats();
            }
            Ok(raw) => {
                let Some(text) =
                    clean_completion(&raw, &pending.before, &pending.after, self.config.max_words)
                else {
                    return;
                };
                // "Change suggestion": if the model repeated itself, retry once
                // with a hotter sample before showing anything.
                if pending.avoid.as_deref() == Some(text.as_str()) && pending.retries == 0 {
                    let temp = (self.config.temperature + 0.95).clamp(0.8, 1.3);
                    self.request_completion(&pending.ctx, pending.sig, pending.avoid, 1, temp);
                    return;
                }
                if foreground_hwnd() != win::hwnd_from_isize(pending.ctx.hwnd) {
                    return;
                }
                let inline = policy::display_mode(&pending.ctx.after) == DisplayMode::Inline;
                if !self.hotkeys.register_accept(self.hwnd, inline) {
                    return;
                }
                let active = Active::Suggestion {
                    text,
                    ctx: pending.ctx,
                    sig: pending.sig,
                };
                if self.present(active) {
                    self.stats.suggestions_shown += 1;
                    self.save_stats();
                } else {
                    self.hotkeys.unregister_accept(self.hwnd);
                }
            }
        }
    }

    fn arm_fallback_refresh(&mut self) {
        self.kill_timer(TIMER_FALLBACK);
        self.set_timer(TIMER_FALLBACK, self.config.debounce_ms as u32 + 150);
    }

    fn on_hotkey(&mut self, id: i32) {
        if id == HOTKEY_MANUAL {
            if self.paused {
                return;
            }
            self.kill_timer(TIMER_FALLBACK);
            self.kill_timer(TIMER_DEBOUNCE);
            self.stop_suggestion();
            self.schedule_read(ReadPurpose::Manual);
            return;
        }
        if self.active.is_none() {
            self.stop_suggestion();
            return;
        }
        if id == HOTKEY_ESC {
            if let Some(active) = &self.active {
                self.dismissed_sig = Some(active.sig());
            }
            self.stop_suggestion();
            let _ = self.bump();
            return;
        }
        if !matches!(
            id,
            HOTKEY_TAB
                | HOTKEY_RIGHT
                | HOTKEY_SHIFT_RIGHT
                | HOTKEY_SHIFT_TAB
                | HOTKEY_CTRL_RIGHT
        ) {
            return;
        }
        let Some(active) = self.active.clone() else {
            return;
        };
        let valid = match self.read_sync() {
            Some(current) => {
                current.hwnd == active.ctx().hwnd
                    && !current.is_password
                    && self.eligible(&current)
                    && policy::context_signature(&current.before, &current.after) == active.sig()
            }
            None => false,
        };
        if !valid {
            // The suggestion no longer matches the field: replay the key.
            inject::forward_hotkey(id);
            self.stop_suggestion();
            let _ = self.bump();
            self.arm_debounce();
            return;
        }

        match active {
            Active::Typo { fix, .. } => {
                if id == HOTKEY_TAB || id == HOTKEY_RIGHT {
                    let backspaces = accept::backspaces_for_typo(&fix.original);
                    inject::apply_typo_fix(backspaces, &fix.replacement);
                    self.stats.typo_fixes += 1;
                    self.save_stats();
                    self.dismissed_sig = None;
                    self.stop_suggestion();
                    let _ = self.bump();
                    self.arm_fallback_refresh();
                } else {
                    inject::forward_hotkey(id);
                    self.stop_suggestion();
                    let _ = self.bump();
                    self.arm_debounce();
                }
            }
            Active::Suggestion { text, ctx, sig } => {
                if id == HOTKEY_SHIFT_RIGHT {
                    // Ask again for the same context with a different sample.
                    self.stop_suggestion();
                    let temp = (self.config.temperature + 0.45).clamp(0.7, 1.2);
                    self.request_completion(&ctx, sig, Some(text), 0, temp);
                    return;
                }
                // Right Arrow (inline mode) behaves like Tab: accept a phrase.
                let (chunk, rest) = if id == HOTKEY_TAB || id == HOTKEY_RIGHT {
                    accept::next_phrase(&text)
                } else {
                    accept::next_word(&text)
                };
                if chunk.is_empty() {
                    return;
                }
                let chunk = chunk.to_string();
                let rest = rest.to_string();
                // Hide before typing so the ghost never lingers over changed text.
                self.overlay.hide();
                inject::send_unicode(&chunk);
                self.stats.accepted += 1;
                self.save_stats();
                if self.config.learn_style && self.style.add_sample(chunk.trim()) {
                    let _ = self.style.save(&self.style_path);
                }
                let _ = self.bump();
                if rest.is_empty() || rest.trim().is_empty() {
                    self.stop_suggestion();
                    self.arm_fallback_refresh();
                    return;
                }
                // Wait briefly for the target's UIA text to reflect the chunk.
                let old_hwnd = ctx.hwnd;
                let mut settled: Option<Context> = None;
                for attempt in 0..8 {
                    if attempt > 0 {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    if let Some(c) = self.read_sync() {
                        if c.hwnd == old_hwnd
                            && c.has_text_pattern
                            && !c.is_password
                            && c.before.ends_with(&chunk)
                        {
                            settled = Some(c);
                            break;
                        }
                    }
                }
                let Some(new_ctx) = settled else {
                    self.stop_suggestion();
                    self.arm_fallback_refresh();
                    return;
                };
                let new_sig = policy::context_signature(&new_ctx.before, &new_ctx.after);
                let inline = policy::display_mode(&new_ctx.after) == DisplayMode::Inline;
                let next = Active::Suggestion {
                    text: rest,
                    ctx: new_ctx,
                    sig: new_sig,
                };
                if self.hotkeys.register_accept(self.hwnd, inline) && self.present(next) {
                    self.suppress_activity_until = Instant::now() + Duration::from_millis(250);
                    self.kill_timer(TIMER_VERIFY);
                    self.set_timer(TIMER_VERIFY, 260);
                } else {
                    self.stop_suggestion();
                    self.arm_fallback_refresh();
                }
            }
        }
    }

    pub fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        self.stop_suggestion();
        self.kill_timer(TIMER_DEBOUNCE);
        self.kill_timer(TIMER_FALLBACK);
        let _ = self.bump();
        self.update_tray_tooltip();
        if !self.paused {
            self.arm_debounce();
        }
    }

    pub fn toggle_autostart(&mut self) {
        let new_state = !self.config.autostart;
        if autostart::set_enabled(new_state, &win::exe_path()).is_ok() {
            self.config.autostart = new_state;
            let _ = self.config.save(&self.config_path);
        }
    }

    pub fn apply_config(&mut self, mut cfg: Config) -> Result<(), String> {
        cfg.sanitize();
        if cfg.autostart != self.config.autostart || cfg.autostart {
            autostart::set_enabled(cfg.autostart, &win::exe_path())?;
        }
        cfg.save(&self.config_path)
            .map_err(|e| format!("saving config failed: {e}"))?;
        self.config = cfg;
        self.dismissed_sig = None;
        self.stop_suggestion();
        self.kill_timer(TIMER_DEBOUNCE);
        self.kill_timer(TIMER_FALLBACK);
        let _ = self.bump();
        self.update_tray_tooltip();
        Ok(())
    }

    pub fn settings_closed(&mut self) {
        self.settings_hwnd = None;
    }

    pub fn shutdown(&mut self) {
        self.stop_suggestion();
        for id in [TIMER_DEBOUNCE, TIMER_FALLBACK, TIMER_VERIFY, TIMER_EXIT] {
            self.kill_timer(id);
        }
        self.hotkeys.unregister_all(self.hwnd);
        self.save_stats();
        let _ = self.style.save(&self.style_path);
        if self.tray_added {
            tray::remove(self.hwnd);
            self.tray_added = false;
        }
        if !self.tray_icon.0.is_null() {
            unsafe {
                let _ = DestroyIcon(self.tray_icon);
            }
        }
        self.hooks = None;
    }
}

fn open_settings(cell: &RefCell<App>) {
    let (rc, allowed) = {
        let app = cell.borrow();
        (app.self_ref.upgrade(), !app.no_settings)
    };
    if !allowed {
        return;
    }
    if let Some(rc) = rc {
        settings::open(&rc);
    }
}

unsafe extern "system" fn hidden_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const RefCell<App>;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let cell = unsafe { &*ptr };
    match msg {
        WM_APP_ACTIVITY => {
            cell.borrow_mut().on_activity();
            LRESULT(0)
        }
        WM_APP_FOREGROUND => {
            cell.borrow_mut().on_foreground();
            LRESULT(0)
        }
        WM_TIMER => {
            let id = wparam.0;
            if id == TIMER_EXIT {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_EXIT);
                    PostQuitMessage(0);
                }
            } else {
                cell.borrow_mut().on_timer(id);
            }
            LRESULT(0)
        }
        WM_APP_CTX => {
            let id = wparam.0 as u64;
            let boxed = unsafe { Box::from_raw(lparam.0 as *mut Result<Context, String>) };
            cell.borrow_mut().on_context(id, *boxed);
            LRESULT(0)
        }
        WM_APP_API => {
            let id = wparam.0 as u64;
            let boxed = unsafe { Box::from_raw(lparam.0 as *mut Result<String, String>) };
            cell.borrow_mut().on_api_result(id, *boxed);
            LRESULT(0)
        }
        WM_HOTKEY => {
            cell.borrow_mut().on_hotkey(wparam.0 as i32);
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let mouse = (lparam.0 as u32) & 0xFFFF;
            if mouse == WM_RBUTTONUP || mouse == WM_CONTEXTMENU {
                let (paused, auto) = {
                    let app = cell.borrow();
                    (app.paused, app.config.autostart)
                };
                let cmd = tray::show_menu(hwnd, paused, auto);
                if cmd != 0 {
                    match cmd {
                        tray::ID_SETTINGS => open_settings(cell),
                        tray::ID_PAUSE => cell.borrow_mut().toggle_pause(),
                        tray::ID_AUTOSTART => cell.borrow_mut().toggle_autostart(),
                        tray::ID_EXIT => unsafe { PostQuitMessage(0) },
                        _ => {}
                    }
                }
            } else if mouse == WM_LBUTTONDBLCLK {
                open_settings(cell);
            }
            LRESULT(0)
        }
        WM_APP_SHOW_SETTINGS => {
            open_settings(cell);
            LRESULT(0)
        }
        _ => {
            let taskbar_msg = cell.borrow().taskbar_created_msg;
            if taskbar_msg != 0 && msg == taskbar_msg {
                cell.borrow_mut().readd_tray();
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}
