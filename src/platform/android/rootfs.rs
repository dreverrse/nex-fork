//! The local shell: Alpine Linux, on the phone, under `proot`.
//!
//! Two Android facts shape this file:
//!
//! * Since Android 10 an app whose `targetSdk` is 29 or more may not execute a file it
//!   wrote itself (W^X). The only place it may execute from is its own
//!   `nativeLibraryDir` — so `proot` ships as `libproot.so` next to `libnex_android.so`
//!   and we find that folder by reading our own library's path out of `/proc/self/maps`.
//! * Nothing in Alpine's rootfs may be unpacked to storage the kernel refuses to read
//!   as bytes; it is read from `libnex_android.so`'s own data section instead (the
//!   minirootfs is embedded, see `assets/android/alpine-minirootfs.tar.gz`), and
//!   written into the app's private folder on first run.
//!
//! The result is a shell that needs no server, no sshd and no second app: open nex,
//! open a pane, and `apk`, `gcc`, `python3` and the agent CLIs are there.

use std::path::{Path, PathBuf};

/// Alpine 3.20 aarch64 minirootfs, gzipped (4.0 MB). Embedded so the first pane works
/// with the phone offline.
const ROOTFS: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/android/alpine-minirootfs.tar.gz"));

/// Version of the unpacked rootfs. Bump it whenever `ROOTFS` changes, so an app update
/// unpacks the new one instead of keeping the old tree.
const ROOTFS_VERSION: &str = "alpine-3.20.3";

/// Where the app keeps the unpacked rootfs, relative to `HOME`.
const ROOTFS_DIR: &str = "alpine";

/// The shell `proot` starts inside the rootfs: a login shell, so `/etc/profile` runs.
const SHELL: &str = "/bin/sh";

/// The command a local pane runs on Android: `proot` with the Alpine rootfs, or `None`
/// while the app has no writable home (then the pane has nothing to run and the UI says so).
pub fn local_shell() -> Option<Vec<String>> {
    let home = super::home_dir()?;
    let rootfs = home.join(ROOTFS_DIR);
    let marker = rootfs.join(".nex-rootfs");
    if std::fs::read_to_string(&marker).ok().as_deref() != Some(ROOTFS_VERSION) {
        if let Err(err) = unpack(&rootfs) {
            eprintln!("nex: could not unpack the Alpine rootfs into {}: {err}", rootfs.display());
            return None;
        }
        // The marker is written last: a half-unpacked tree is unpacked again next start.
        let _ = std::fs::write(&marker, ROOTFS_VERSION);
    }

    let proot = native_lib_dir()?.join("libproot.so");
    if !proot.is_file() {
        eprintln!("nex: no libproot.so next to the app's libraries ({})", proot.display());
        return None;
    }

    let argv = vec![
        proot.to_string_lossy().into_owned(),
        // Leave no proot process behind when the pane closes.
        "--kill-on-exit".into(),
        // `apk` and most package scripts want to be root; proot fakes uid 0 without
        // touching the kernel's.
        "-0".into(),
        // Android's storage cannot hold hard links, and apk's own database uses them.
        "--link2symlink".into(),
        "-r".into(),
        rootfs.to_string_lossy().into_owned(),
        // What a shell and apk's scripts expect to find mounted.
        "-b".into(), "/dev".into(),
        "-b".into(), "/proc".into(),
        "-b".into(), "/sys".into(),
        // The phone's shared storage, where the app's own files live.
        "-b".into(), "/storage".into(),
        "-b".into(), "/sdcard".into(),
        // Where `debug_log` writes, so the log can be read from the shell itself.
        "-b".into(), debug_dir().to_string_lossy().into_owned() + ":/debug",
        "-w".into(), "/root".into(),
        // A clean environment: HOME inside the rootfs, and Alpine's PATH.
        "/usr/bin/env".into(),
        "-i".into(),
        "HOME=/root".into(),
        "TERM=xterm-256color".into(),
        "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".into(),
        "LANG=C.UTF-8".into(),
        SHELL.into(),
        "-l".into(),
    ];
    Some(argv)
}

/// Variables `proot` itself reads: where it may write its temporary files, and where its
/// ELF loaders are (same folder as the binary).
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
    // without this, apk and gcc die on the first `SIGSYS`.
    env.push(("PROOT_NO_SECCOMP".into(), "1".into()));
    env
}

/// Where `debug_log` writes: the app's own home, under `debug/`.
fn debug_dir() -> PathBuf {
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

/// Unpack the embedded minirootfs, replacing whatever was there.
fn unpack(rootfs: &Path) -> std::io::Result<()> {
    if rootfs.is_dir() {
        // A partial tree from an older version: start clean, so no stale busybox survives.
        std::fs::remove_dir_all(rootfs)?;
    }
    std::fs::create_dir_all(rootfs)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(ROOTFS));
    archive.set_preserve_permissions(true);
    archive.set_overwrite(true);
    archive.unpack(rootfs)?;
    // `apk` and the shell want a resolver of their own; the guest has no network config yet.
    let _ = std::fs::write(rootfs.join("etc/resolv.conf"), "nameserver 1.1.1.1\nnameserver 8.8.8.8\n");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn the_rootfs_ships_with_the_app() {
        // The minirootfs is a gzip stream and starts with its magic bytes.
        assert_eq!(&ROOTFS[..2], &[0x1f, 0x8b], "assets/android/alpine-minirootfs.tar.gz is not gzip");
        assert!(ROOTFS.len() > 3_000_000);
    }

    #[test]
    fn the_archive_is_a_tar_of_alpine() {
        let mut decoder = flate2::read::GzDecoder::new(ROOTFS);
        let mut head = vec![0u8; 512];
        decoder.read_exact(&mut head).expect("tar header");
        let name = String::from_utf8_lossy(&head[..20]).trim_end_matches('\0').trim().to_string();
        assert!(name.starts_with('.') || name.starts_with("bin") || name.starts_with("etc"), "unexpected first entry: {name}");
    }
}
