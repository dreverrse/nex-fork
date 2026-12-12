//! The local shell: Arch Linux ARM, on the phone, under `proot`.
//!
//! Two Android facts shape this file:
//!
//! * Since Android 10 an app whose `targetSdk` is 29 or more may not execute a file it
//!   wrote itself (W^X). The only place it may execute from is its own
//!   `nativeLibraryDir` — so `proot` ships as `libproot.so` next to `libnex_android.so`
//!   and we find that folder by reading our own library's path out of `/proc/self/maps`.
//! * A full Arch tree is about a hundred megabytes compressed and half a gigabyte unpacked:
//!   too much to carry inside the APK. It is fetched once, into the app's own storage, and
//!   unpacked there. Until that finishes, a pane runs a small script that prints the
//!   download's progress (the app writes it to `debug/bootstrap.log`, which the script reads).
//!
//! The result is a shell that needs no server, no sshd and no second app: open nex, open a
//! pane, and `pacman` installs anything else from the Arch repos.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// Where the rootfs comes from: a release asset of this fork, next to the APK builds.
const ROOTFS_URL: &str =
    "https://github.com/dreverrse/nex-fork/releases/download/rootfs-2026.12.12/arch-rootfs.tar.gz";

/// What that download must hash to: a truncated or replaced tarball is refused, not unpacked.
/// Kept in a file of its own so `sha256sum assets/android/arch-rootfs.sha256` and the release
/// asset can be compared without reading Rust.
const ROOTFS_SHA256: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/android/arch-rootfs.sha256"));

/// Version of the unpacked rootfs. Bump it whenever `ROOTFS_URL` points at a new tree, so an
/// app update unpacks the new one instead of keeping the old tree.
const ROOTFS_VERSION: &str = "arch-2026.12.12d";

/// Where the app keeps the unpacked rootfs, relative to `HOME`.
const ROOTFS_DIR: &str = "arch";

/// The rootfs an earlier build of the app unpacked, deleted once Arch is in place: it is dead
/// weight, and a phone has little room to spare.
const OLD_ROOTFS_DIR: &str = "alpine";

/// The shell `proot` starts inside the rootfs: a login shell, so `/etc/profile` runs.
const SHELL: &str = "/bin/bash";

/// Whether this process already started the download, so opening three panes does not start
/// three.
static BOOTSTRAPPING: AtomicBool = AtomicBool::new(false);

/// The command a local pane runs on Android.
pub fn local_shell() -> Option<Vec<String>> {
    let home = super::home_dir()?;
    let rootfs = home.join(ROOTFS_DIR);
    let marker = rootfs.join(".nex-rootfs");

    if std::fs::read_to_string(&marker).ok().as_deref() != Some(ROOTFS_VERSION) {
        // Not unpacked (or an older tree): start the fetch and give the pane something to run
        // that says what is happening.
        start_bootstrap(&home, &rootfs);
        return Some(bootstrap_shell(&rootfs));
    }

    let proot = native_lib_dir()?.join("libproot.so");
    if !proot.is_file() {
        eprintln!("nex: no libproot.so next to the app's libraries ({})", proot.display());
        return None;
    }
    // `pacman -S` cannot verify a package until the Arch keyring is populated, which needs gpg
    // inside the rootfs. It runs on its own, once, so the first command he types is not held
    // up by it.
    spawn_keyring_init(&proot, &rootfs, &home);
    Some(proot_command(&proot, &rootfs))
}

/// The pane's command once the rootfs is there: `proot` … `/bin/bash -l`.
fn proot_command(proot: &Path, rootfs: &Path) -> Vec<String> {
    vec![
        proot.to_string_lossy().into_owned(),
        // Leave no proot process behind when the pane closes.
        "--kill-on-exit".into(),
        // pacman and most package scripts want to be root; proot fakes uid 0 without touching
        // the kernel's.
        "-0".into(),
        // Android's storage cannot hold hard links, and pacman's database uses them.
        "--link2symlink".into(),
        "-r".into(),
        rootfs.to_string_lossy().into_owned(),
        // What a shell and pacman's scripts expect to find mounted.
        "-b".into(), "/dev".into(),
        "-b".into(), "/proc".into(),
        "-b".into(), "/sys".into(),
        // The phone's shared storage, where the app's own files live.
        "-b".into(), "/storage".into(),
        "-b".into(), "/sdcard".into(),
        // Where `debug_log` writes, so the log can be read from the shell itself.
        "-b".into(), debug_dir().to_string_lossy().into_owned() + ":/debug",
        "-w".into(), "/root".into(),
        // A clean environment: HOME inside the rootfs, and Arch's PATH.
        "/usr/bin/env".into(),
        "-i".into(),
        "HOME=/root".into(),
        "TERM=xterm-256color".into(),
        "PATH=/usr/local/sbin:/usr/local/bin:/usr/bin".into(),
        "LANG=C.UTF-8".into(),
        SHELL.into(),
        "-l".into(),
    ]
}

/// What a pane runs while the rootfs is being fetched: the last lines of the bootstrap log,
/// then a line saying the shell is ready.
fn bootstrap_shell(rootfs: &Path) -> Vec<String> {
    let log = debug_dir().join("bootstrap.log");
    let marker = rootfs.join(".nex-rootfs");
    let script = format!(
        // The log is not wiped on launch: if the app closed on the last attempt, the lines that
        // say where it stopped are still there, at the top of the pane.
        "echo 'nex: menyiapkan Arch Linux ARM (unduh sekali, ±165 MB)'\n\
         echo ''\n\
         LOG='{}'\n\
         MARK='{}'\n\
         if [ -s \"$LOG\" ]; then echo '-- percobaan sebelumnya --'; tail -n 12 \"$LOG\"; echo '-- sekarang --'; fi\n\
         while [ ! -f \"$MARK\" ]; do\n\
           if [ -s \"$LOG\" ]; then tail -n 3 \"$LOG\"; : > \"$LOG\"; fi\n\
           sleep 3\n\
         done\n\
         echo ''\n\
         echo 'Selesai. Tutup pane ini, lalu buka pane baru.'\n",
        log.display(),
        marker.display()
    );
    vec!["/system/bin/sh".into(), "-c".into(), script]
}

/// Fetch and unpack the Arch rootfs in the background, at most once per process.
fn start_bootstrap(home: &Path, rootfs: &Path) {
    if BOOTSTRAPPING.swap(true, Ordering::SeqCst) {
        return;
    }
    let home = home.to_path_buf();
    let rootfs = rootfs.to_path_buf();
    std::thread::spawn(move || {
        // A panic here would otherwise leave the pane showing a download that stopped for no
        // stated reason: the hook writes it, and the catch keeps the app alive to show it.
        install_crash_log();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| download_and_unpack(&home, &rootfs)));
        match result {
            Ok(Ok(())) => log(&format!("rootfs siap di {}", rootfs.display())),
            Ok(Err(err)) => log(&format!("gagal: {err}")),
            Err(_) => log("gagal: panik (lihat baris PANIK di atas)"),
        }
    });
}

/// Send panics to the bootstrap log, backtrace and all: the phone has no console, and a process
/// that dies quietly leaves nothing to read. Installed once, from `android_setup`.
pub fn install_crash_log() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(move |info| {
            log(&format!("PANIK: {info}"));
            let backtrace = std::backtrace::Backtrace::force_capture();
            for line in backtrace.to_string().lines().take(24) {
                log(&format!("  {line}"));
            }
        }));
    });
}

/// Download the tarball, check its hash, unpack it into `rootfs`, and mark it done.
fn download_and_unpack(home: &Path, rootfs: &Path) -> Result<(), String> {
    let _ = rustls_provider();
    let archive = home.join("arch-rootfs.tar.gz.tmp");
    log(&format!("mulai ({ROOTFS_VERSION}) di {}", home.display()));
    log(&format!("mengunduh {ROOTFS_URL}"));

    let response = ureq::get(ROOTFS_URL).call().map_err(|err| format!("unduh gagal: {err}"))?;
    let length = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    let mut body = response.into_body();
    let mut reader = body.as_reader();
    let mut file = std::fs::File::create(&archive).map_err(|err| format!("tidak bisa menulis {}: {err}", archive.display()))?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut written = 0u64;
    let mut next_report = 0u64;
    let mut buffer = vec![0u8; 256 * 1024];
    log(&format!("ukuran {length:?} byte"));
    loop {
        let read = reader.read(&mut buffer).map_err(|err| format!("unduh terputus: {err}"))?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
        file.write_all(&buffer[..read]).map_err(|err| format!("tidak bisa menulis: {err}"))?;
        written += read as u64;
        if written >= next_report {
            let percent = length.map(|total| written * 100 / total.max(1)).unwrap_or(0);
            log(&format!("{} MB{}", written / (1024 * 1024), length.map(|_| format!(" / {percent}%")).unwrap_or_default()));
            next_report = written + 8 * 1024 * 1024;
        }
    }
    drop(file);
    log(&format!("unduhan {written} byte"));

    let hash = hex(digest.finish().as_ref());
    if hash != ROOTFS_SHA256.trim() {
        let _ = std::fs::remove_file(&archive);
        return Err(format!("sha256 tidak cocok: {hash}"));
    }
    log("diperiksa, membongkar…");

    // A partial tree from an older app version: start clean.
    if rootfs.is_dir() {
        let _ = std::fs::remove_dir_all(rootfs);
    }
    std::fs::create_dir_all(rootfs).map_err(|err| format!("tidak bisa membuat {}: {err}", rootfs.display()))?;

    // Entry by entry, not `Archive::unpack`: one entry the phone refuses (a mode Android will
    // not set, a symlink it will not create) must not throw the other 28.000 away, and it has to
    // say which one it was. `Archive::unpack` stops at the first error and says nothing useful.
    let decoder = flate2::read::GzDecoder::new(std::fs::File::open(&archive).map_err(|err| err.to_string())?);
    let mut tar = tar::Archive::new(decoder);
    tar.set_preserve_permissions(true);
    tar.set_overwrite(true);

    let mut unpacked = 0usize;
    let mut failed = 0usize;
    let mut complaints = 0usize;
    let mut entries = tar.entries().map_err(|err| format!("bongkar gagal: {err}"))?;
    while let Some(entry) = entries.next() {
        let mut entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                failed += 1;
                if complaints < 20 {
                    log(&format!("entri rusak: {err}"));
                    complaints += 1;
                }
                continue;
            }
        };
        let path = match entry.path() {
            Ok(path) => rootfs.join(path),
            Err(err) => {
                failed += 1;
                if complaints < 20 {
                    log(&format!("nama entri ditolak: {err}"));
                    complaints += 1;
                }
                continue;
            }
        };
        match entry.unpack(&path) {
            Ok(_) => {
                unpacked += 1;
                if unpacked % 4000 == 0 {
                    log(&format!("entri {unpacked}"));
                }
            }
            Err(err) => {
                failed += 1;
                if complaints < 20 {
                    log(&format!("{} ditolak: {err}", path.display()));
                    complaints += 1;
                }
            }
        }
    }
    log(&format!("bongkar selesai: {unpacked} terpasang, {failed} gagal"));
    if unpacked < 20_000 {
        return Err(format!("pohon tidak lengkap: {unpacked} entri"));
    }

    let _ = std::fs::remove_file(&archive);
    let _ = std::fs::remove_dir_all(home.join(OLD_ROOTFS_DIR));
    std::fs::write(rootfs.join(".nex-rootfs"), ROOTFS_VERSION).map_err(|err| format!("penanda gagal: {err}"))?;
    log("selesai");
    Ok(())
}

/// The `ring` provider for `rustls`, installed once: the APK is built without aws-lc.
fn rustls_provider() -> &'static () {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
    &()
}

/// Mark the start of an app run in the bootstrap log. The pane shows the tail of that log, so
/// "app start" followed by nothing is a crash before the download even began.
pub fn log_startup() {
    log("=== app start ===");
}

/// Append a line to the bootstrap log the pane is reading.
fn log(message: &str) {
    let dir = debug_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("bootstrap.log")) {
        let _ = writeln!(file, "{message}");
    }
    // The same line in logcat (`adb logcat -s nex`), which is where a crash is read from when
    // the app never gets far enough to show the pane again.
    eprintln!("bootstrap: {message}");
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Variables `proot` itself reads: where it may write its temporary files, and where its ELF
/// loaders are (same folder as the binary).
pub fn shell_env() -> Vec<(String, String)> {
    let mut env = vec![
        ("TERM".into(), "xterm-256color".into()),
        ("LANG".into(), "C.UTF-8".into()),
    ];
    if let Some(home) = super::home_dir() {
        let tmp = home.join("tmp");
        let _ = std::fs::create_dir_all(&tmp);
        env.push(("PROOT_TMP_DIR".into(), tmp.to_string_lossy().into_owned()));
    }
    if let Some(lib) = native_lib_dir() {
        // proot loads the guest's ELF through its own loader for binaries the kernel would
        // refuse; both loaders sit beside the binary.
        env.push(("PROOT_LOADER".into(), lib.join("libproot-loader.so").to_string_lossy().into_owned()));
        env.push(("PROOT_LOADER_32".into(), lib.join("libproot-loader32.so").to_string_lossy().into_owned()));
    }
    // Android's seccomp filter hides some syscalls proot would otherwise accelerate with;
    // without this, pacman and gpg die on the first `SIGSYS`.
    env.push(("PROOT_NO_SECCOMP".into(), "1".into()));
    env
}

/// Where `debug_log` writes: the app's own home, under `debug/`.
pub(crate) fn debug_dir() -> PathBuf {
    super::home_dir().unwrap_or_else(|| PathBuf::from("/data/data/io.github.jramirez_codes.nex/files")).join("debug")
}

/// The app's `nativeLibraryDir`: read off the path Android loaded `libnex_android.so` from.
fn native_lib_dir() -> Option<PathBuf> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    maps.lines().find_map(|line| {
        let path = line.split_whitespace().last()?;
        let path = Path::new(path);
        (path.file_name()? == "libnex_android.so").then(|| path.parent().map(Path::to_path_buf))?
    })
}

/// Populate the Arch keyring inside the rootfs, in the background and only once: without it
/// every `pacman -S` stops at "signature from … is unknown trust".
fn spawn_keyring_init(proot: &Path, rootfs: &Path, home: &Path) {
    let done = rootfs.join(".nex-keyring");
    if done.is_file() {
        return;
    }
    let log_path = debug_dir().join("pacman-key.log");
    let _ = std::fs::create_dir_all(debug_dir());
    let Ok(out) = std::fs::File::create(&log_path) else { return };
    let Ok(err) = out.try_clone() else { return };
    let script = "pacman-key --init && pacman-key --populate archlinuxarm && touch /.nex-keyring";
    let mut command = Command::new(proot);
    command
        .args([
            "--kill-on-exit",
            "-0",
            "--link2symlink",
            "-r",
            &rootfs.to_string_lossy(),
            "-b",
            "/dev",
            "-b",
            "/proc",
            "-w",
            "/root",
            "/usr/bin/env",
            "-i",
            "HOME=/root",
            "PATH=/usr/bin",
            "/bin/bash",
            "-c",
            script,
        ])
        .env("PROOT_TMP_DIR", home.join("tmp"))
        .env("PROOT_NO_SECCOMP", "1")
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err);
    if let Some(lib) = native_lib_dir() {
        command
            .env("PROOT_LOADER", lib.join("libproot-loader.so"))
            .env("PROOT_LOADER_32", lib.join("libproot-loader32.so"));
    }
    if let Err(err) = command.spawn() {
        let _ = std::fs::write(&log_path, format!("could not start pacman-key: {err}\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pinned_hash_is_a_hash() {
        let hash = ROOTFS_SHA256.trim();
        assert_eq!(hash.len(), 64, "ROOTFS_SHA256 is not a sha256");
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()), "ROOTFS_SHA256 is not hex");
        assert_ne!(hash.trim_matches('0'), "", "ROOTFS_SHA256 is still the placeholder");
    }

    #[test]
    fn the_url_names_a_tarball() {
        assert!(ROOTFS_URL.starts_with("https://"), "the rootfs must come over TLS");
        assert!(ROOTFS_URL.ends_with(".tar.gz"), "the download is an unpacked later: a .tar.gz");
    }

    #[test]
    fn hex_writes_two_digits_a_byte() {
        assert_eq!(hex(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
    }
}
