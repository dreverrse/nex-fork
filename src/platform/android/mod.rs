//! Android backend: nex runs its own shell on the phone. A pane is a `proot` session with an
//! Arch rootfs unpacked into the app's private storage (`LOCAL_SHELLS` is true; see
//! `rootfs.rs` for how the binary gets around Android's ban on executing files the app wrote),
//! and panes on an ssh host work as they do everywhere else. Android also sets up none of a
//! unix process's usual surroundings, so [`android_setup`] gives nex a `HOME` and a `TMPDIR` in
//! the app's private storage, and sends stdout and stderr to logcat (see `log.rs`). Links open
//! in the phone's browser through an intent (`browser.rs`).

mod browser;
mod clipboard;
mod downloads;
mod keyboard;
mod log;
mod rootfs;

use std::path::Path;
use std::sync::OnceLock;

pub use super::fontdb::{find_font, nerd_mono_families};
pub use super::no_dnd::Dnd;
pub use super::no_watch::{DirWatch, on_dir_change};
pub use super::unix::{
    FileLock, config_dir, file_mode, format_local_time, home_dir, hostname, is_executable, lock_file, owner_names, pty_options, pty_pid, shell_quote,
    symlink,
};
pub use browser::open_uri;
pub use clipboard::{clipboard_text, mirror_copies};
pub use downloads::downloads_dir;
pub use keyboard::{ask_mic, haptic, mic_allowed, soft_keyboard_visible, sync_soft_keyboard, typed_text};

use super::{ProcInfo, ShortcutStyle, WindowDefaults};

/// Shells run on the phone: a pane is a `proot` session with Arch Linux ARM in the app's own
/// storage (see `rootfs.rs`), so nex needs no ssh host to be useful.
pub const LOCAL_SHELLS: bool = true;

/// The on-screen keyboard: nex asks for it while a terminal has focus.
pub const SOFT_KEYBOARD: bool = true;

/// The system Back button and back gesture, which arrive as `Key::BrowserBack` (winit maps
/// `KEYCODE_BACK` to it, and reports the key as handled, so Android never closes the app on
/// it): Back closes what Escape would, else goes back to the previous tab.
pub const SYSTEM_BACK: bool = true;

pub const SHORTCUTS: ShortcutStyle = ShortcutStyle::Ctrl;

/// Full screen: no OS decorations, no window buttons, any size the screen is, and tabs
/// two and a half to a screen that swipe sideways.
pub const WINDOW: WindowDefaults =
    WindowDefaults { decorations: false, controls: false, titlebar_inset: 0.0, min_size: [0.0, 0.0], transparent: false, scroll_tabs: true };

/// Android's own fonts cover symbols, emoji and CJK.
pub const FALLBACK_FAMILIES: &[&str] = &["Droid Sans Mono", "Noto Sans Symbols", "Noto Sans Symbols 2", "Noto Color Emoji", "Noto Sans CJK JP"];

pub(super) const SANS_SERIF: &str = "Roboto";
pub(super) const MONOSPACE: &str = "Droid Sans Mono";
/// fontdb has no list of Android's font folders.
pub(super) const FONT_DIRS: &[&str] = &["/system/fonts", "/product/fonts"];

/// The activity, for the screen area the system bars leave free ([`content_rect_px`]).
static APP: OnceLock<winit::platform::android::activity::AndroidApp> = OnceLock::new();

/// Run once by `android_main`, before anything reads a path or spawns a thread of its own.
pub fn android_setup(app: &winit::platform::android::activity::AndroidApp) {
    log::to_logcat();
    rootfs::install_crash_log();
    rootfs::log_startup();
    let _ = APP.set(app.clone());
    keyboard::install();
    let Some(data) = app.internal_data_path() else {
        eprintln!("nex: Android gave the app no data folder; nothing will be saved");
        return;
    };
    let tmp = data.join("tmp");
    let _ = std::fs::create_dir_all(&tmp);
    // SAFETY: called first thing in `android_main`, while no other thread of nex reads the
    // environment (android-activity's own threads never touch these variables).
    unsafe {
        std::env::set_var("HOME", &data);
        std::env::set_var("TMPDIR", &tmp);
        std::env::set_var("XDG_CONFIG_HOME", data.join("config"));
        std::env::set_var("XDG_STATE_HOME", data.join("state"));
    }
}

/// The part of the window, in pixels, that the status bar, navigation bar and keyboard leave
/// free: `[left, top, right, bottom]`. The window itself covers the whole screen.
pub fn content_rect_px() -> Option<[f32; 4]> {
    let r = APP.get()?.content_rect();
    (r.right > r.left && r.bottom > r.top).then_some([r.left as f32, r.top as f32, r.right as f32, r.bottom as f32])
}

/// The window keeps eframe's default icon; the launcher icon comes from the APK.
pub fn app_icon() -> Option<egui::IconData> {
    None
}

/// No window buttons to align (macOS only).
pub fn align_window_buttons(_frame: &eframe::Frame, _height: f32) {}

/// Android shows the app's name, not a window title.
pub fn set_window_title(_ctx: &egui::Context, _frame: &eframe::Frame, _title: &str, _buttons_height: Option<f32>) {}

/// Started from the launcher, always.
pub fn opened_from_desktop() -> bool {
    true
}

/// What the local shell needs and does not inherit (`proot`'s tmp dir and loaders).
/// Append a line to `$HOME/debug/nex-keys.log`, which the local shell sees at `/debug` (see
/// `rootfs.rs`). Temporary: it is how input that arrives twice is traced on a phone with no
/// debugger attached.
pub fn debug_log(message: &str) {
    use std::io::Write as _;
    let Some(home) = home_dir() else { return };
    let dir = home.join("debug");
    let _ = std::fs::create_dir_all(&dir);
    let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("nex-keys.log")) else { return };
    let _ = writeln!(file, "{message}");
}

pub fn shell_env() -> Vec<(String, String)> {
    rootfs::shell_env()
}

/// The command a local pane runs: `proot` + the Arch rootfs (fetched once; see `rootfs`).
pub fn local_shell_command() -> Option<Vec<String>> {
    rootfs::local_shell()
}

/// There are no local processes to look at.
pub fn proc_info(_pid: u32) -> ProcInfo {
    ProcInfo::default()
}

pub fn foreground_job(_pid: u32) -> Option<u32> {
    None
}

pub fn process_start(_pid: u32) -> Option<String> {
    None
}

/// Files and images on the clipboard aren't read here (text goes through egui).
pub fn clipboard_files() -> Option<super::ClipboardFiles> {
    None
}

/// Android's allocator needs no tuning.
pub fn tune_allocator() {}
pub fn trim_heap() {}

/// Showing files for other apps over D-Bus is Linux-only (see `platform/linux/file_manager/`).
pub fn file_manager_service(_window_args: &[String]) -> Result<(), String> {
    Err("--file-manager-service is only available on Linux".into())
}

/// System notifications aren't sent on Android yet (they need NotificationManager through
/// JNI, a channel, and the POST_NOTIFICATIONS permission).
pub fn notify(_title: &str, _body: &str) {}

/// Files live on the ssh host, so there are no local apps to open them with.
pub fn apps_for(_path: &Path) -> Vec<super::AppChoice> {
    Vec::new()
}

pub fn open_with(_app: &super::AppChoice, _path: &Path) {}

pub fn mime_type(_path: &Path) -> Option<String> {
    None
}

/// Where to let nex use the microphone, after the OS refused it.
pub const MIC_PERMISSION_HINT: &str = "Allow it in Settings → Apps → nex → Permissions → Microphone, then share again.";
