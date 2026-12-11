# nex berdiri sendiri: shell di HP

Sebelum ini nex hanya jendela: setiap pane adalah sesi ssh ke komputer lain
(`LOCAL_SHELLS = false` di `src/platform/android/mod.rs`). Sesudah patch ini HP-nya
sendiri yang menjalankan shell — Alpine Linux di bawah `proot`, tanpa server, tanpa
sshd, tanpa aplikasi kedua.

## Kenapa harus lewat `proot`

| Halangan | Akibatnya | Jalan keluarnya |
|---|---|---|
| Android 10+ melarang app `targetSdk ≥ 29` mengeksekusi berkas yang ia tulis sendiri (W^X) | `proot` tidak bisa ditaruh di storage app lalu dijalankan | `proot` ikut masuk APK sebagai `lib/arm64-v8a/libproot.so`, dan `nativeLibraryDir` adalah satu-satunya folder yang boleh dieksekusi |
| App tidak tahu path `nativeLibraryDir` tanpa JNI | tidak bisa memanggil proot | dibaca dari `/proc/self/maps`: baris yang memuat `libnex_android.so` |
| `apk` butuh root, hard link, dan `/proc` | paket gagal dipasang | `proot -0 --link2symlink`, plus `-b /proc -b /dev -b /sys -b /storage -b /sdcard` |
| Rootfs 4 MB harus ada saat app pertama dibuka, walau offline | unduhan saat pertama jalan | di-embed ke dalam `libnex_android.so` (`include_bytes!`), dibongkar ke storage privat saat pane pertama |
| Android memakai seccomp | `apk`/`gcc` mati `SIGSYS` | `PROOT_NO_SECCOMP=1` |

## Yang berubah di kode

| Berkas | Isi |
|---|---|
| `src/platform/android/mod.rs` | `LOCAL_SHELLS = true`; `shell_env()` dan `local_shell_command()` delegasi ke `rootfs` |
| `src/platform/android/rootfs.rs` | baru: cari `libproot.so`, bongkar rootfs, susun argv proot |
| `src/platform/mod.rs` | `local_shell_command()` default `None` untuk platform lain |
| `src/terminal/mod.rs` | command pane: `-e` → `command` di config → `local_shell_command()` |
| `assets/android/alpine-minirootfs.tar.gz` | Alpine 3.20.3 aarch64, 3.947.906 B |
| `.github/workflows/apk-agents.yml` | unduh proot aarch64, masukkan ke `lib/arm64-v8a/`, `zipalign`, `apksigner` |

Perintah yang dijalankan sebuah pane di HP:

```
<libdir>/libproot.so --kill-on-exit -0 --link2symlink
  -r <HOME>/alpine
  -b /dev -b /proc -b /sys -b /storage -b /sdcard
  -w /root
  /usr/bin/env -i HOME=/root TERM=xterm-256color PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin LANG=C.UTF-8
  /bin/sh -l
```

## Sudah diuji, dan yang belum

Diuji di mesin ini (aarch64, kernel Android):

* rootfs yang di-embed memang gzip, dan `unpack()` menghasilkan `/etc/alpine-release`
  = 3.20.3, `/bin/busybox` 919.232 B, `/bin/sh` symlink ke busybox.
* APK hasil CI memuat `libproot.so`, `libproot-loader.so`, `libproot-loader32.so`,
  dan `libnex_android.so` dengan gzip rootfs di dalamnya.

Belum diuji — butuh HP:

* `proot` benar-benar jalan dari `nativeLibraryDir` di Android 14 dengan `targetSdk 34`.
* `apk add python3` dan `apk add gcc` di dalam pane.
* opencode/Hermes dikenali sebagai agent dari pane lokal.

Kalau pane-nya mati, logcat adalah sumbernya:

```
adb logcat -s nex:V | grep -i "proot\|rootfs\|nex:"
```

## Memasang

```sh
adb uninstall io.github.jramirez_codes.nex   # tanda tangan beda dari rilis resmi
adb install nex-0.17.0-localshell-android-arm64.apk
```

Tanpa adb: buka APK-nya dari file manager, hapus dulu nex resmi.

Setelah terbuka, pane pertama langsung membongkar rootfs (beberapa detik), lalu:

```
apk update
apk add python3 nodejs gcc make git
```
