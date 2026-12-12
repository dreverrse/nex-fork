# nex berdiri sendiri: shell Arch Linux di HP

Pane di nex adalah shell sungguhan di dalam HP: **Arch Linux ARM (aarch64)** di bawah `proot`,
dibongkar ke penyimpanan privat aplikasi. Tidak ada sshd, tidak ada server, tidak ada aplikasi
kedua. `pacman` memasang apa pun dari repo Arch.

## Kenapa harus lewat `proot`

| Halangan | Akibatnya | Jalan keluarnya |
|---|---|---|
| Android 10+ melarang app `targetSdk ≥ 29` mengeksekusi berkas yang ia tulis sendiri (W^X) | `proot` tidak bisa ditaruh di storage app lalu dijalankan | `proot` ikut masuk APK sebagai `lib/arm64-v8a/libproot.so`; `nativeLibraryDir` satu-satunya folder yang boleh dieksekusi |
| App tidak tahu path `nativeLibraryDir` tanpa JNI | tidak bisa memanggil proot | dibaca dari `/proc/self/maps`: baris yang memuat `libnex_android.so` |
| `pacman` butuh root, hard link, dan `/proc` | paket gagal dipasang | `proot -0 --link2symlink`, plus `-b /proc -b /dev -b /sys -b /storage -b /sdcard` |
| Android memakai seccomp | `pacman`/`gpg` mati `SIGSYS` | `PROOT_NO_SECCOMP=1` |
| Pohon Arch ±163 MB terkompresi, 521 MB di disk | tidak masuk APK | diunduh sekali dari aset rilis, dibongkar ke storage privat |

## Rootfs: diunduh sekali, bukan ditanam di APK

1. Rilis `rootfs-2026.12.12` di `dreverrse/nex-fork` memuat `arch-rootfs.tar.gz` (164.714.682 B).
2. Pada pane pertama, aplikasi mengunduhnya dengan `ureq` (rustls + ring; bukan aws-lc, karena
   APK dibangun tanpa cmake) ke `$HOME/arch-rootfs.tar.gz.tmp`.
3. Hasilnya dibandingkan dengan `assets/android/arch-rootfs.sha256`. Tidak cocok → berkas
   dibuang, tidak dibongkar. CI memastikan hash itu benar-benar ada di dalam `libnex_android.so`.
4. Selagi mengunduh, pane menjalankan `/system/bin/sh` yang menampilkan tiga baris terakhir
   `$HOME/debug/bootstrap.log` setiap tiga detik.
5. Sesudah selesai: pohon dibongkar ke `$HOME/arch`, penanda `.nex-rootfs` ditulis paling akhir
   (pohon setengah jadi dibongkar ulang pada start berikutnya), folder `alpine` dari versi lama
   dihapus.

## Isi pohon

125 paket dari repo ALARM: `filesystem`, `glibc`, `bash`, `coreutils`, `pacman`,
`archlinuxarm-keyring`, `ca-certificates`, `nano`, `less`, `vim`, `which`, `procps-ng`, `tar`,
`gzip`, `bzip2`, `xz`, `zstd`, `grep`, `sed`, `gawk`, `findutils`, `diffutils`, `curl`,
`iproute2`, `iputils`, dan seluruh dependensinya.

Sengaja tidak dipasang: `systemd` (container tidak punya init), `binutils` +
`libmakepkg-dropins` (hanya untuk membangun paket di HP). `pacman -S systemd` memasangnya kembali
kalau perlu.

Pohon dibangun tanpa menjalankan pacman dan tanpa mengeksekusi biner ARM apa pun:
`local/arch/assemble.py` membaca `core.db`/`extra.db` ALARM, menyelesaikan dependensi, lalu
menulis arsip anggota demi anggota langsung dari `*.pkg.tar.xz` — hard link jadi salinan penuh —
plus `/etc` dan basis data `/var/lib/pacman/local` sendiri. Tidak lewat disk: penyimpanan mesin
build tidak punya hard link, dan setiap alat di sana mengarang symlink `.l2s.*` yang menunjuk
path absolut (1.026 sempat masuk ke arsip lama).

## Keyring

`pacman -S` menolak paket tanpa keyring. Pada pane pertama, setelah pohon ada, aplikasi
menjalankan `pacman-key --init && pacman-key --populate archlinuxarm` sekali di latar belakang
(keluaran ke `$HOME/debug/pacman-key.log`, penanda `arch/.nex-keyring`). Kalau `pacman` mengeluh
"unknown trust", jalankan sendiri:

```sh
pacman-key --init && pacman-key --populate archlinuxarm
```

## Yang berubah di kode

| Berkas | Isi |
|---|---|
| `src/platform/android/mod.rs` | `LOCAL_SHELLS = true`; `shell_env()` dan `local_shell_command()` delegasi ke `rootfs` |
| `src/platform/android/rootfs.rs` | unduh + bongkar rootfs, cari `libproot.so`, susun argv proot, keyring sekali |
| `src/platform/mod.rs` | `local_shell_command()` default `None` untuk platform lain |
| `src/terminal/mod.rs` | command pane: `-e` → `command` di config → `local_shell_command()` |
| `assets/android/arch-rootfs.sha256` | patokan hash unduhan |
| `.github/workflows/apk-agents.yml` | unduh proot aarch64, masukkan ke `lib/arm64-v8a/`, `zipalign`, `apksigner`, cek URL + hash ada di pustaka |

Perintah yang dijalankan sebuah pane di HP:

```
<libdir>/libproot.so --kill-on-exit -0 --link2symlink
  -r <HOME>/arch
  -b /dev -b /proc -b /sys -b /storage -b /sdcard -b <HOME>/debug:/debug
  -w /root
  /usr/bin/env -i HOME=/root TERM=xterm-256color PATH=/usr/local/sbin:/usr/local/bin:/usr/bin LANG=C.UTF-8
  /bin/bash -l
```

## Sudah diuji, dan yang belum

Diuji sungguhan:

* pohon Arch dibangun ulang dari repo ALARM: 125 paket, `usr/bin/pacman` dan `usr/bin/bash` ada,
  `usr/lib/os-release` = Arch Linux ARM, 164.714.682 B terkompresi;
* `sha256sum arch-rootfs.tar.gz` = `16cddfff…8b3d3b`, sama dengan aset yang diunggah, dan
  `tar tzf` membacanya tanpa galat (28.967 entri, 0 entri `.l2s.*`, 125 entri basis data pacman
  di `/var/lib/pacman/local`);
* APK hasil CI (12.805.743 B) memuat `libproot.so` + loadernya, dan `libnex_android.so` memuat
  URL aset, hash patokan, dan teks progres — diperiksa ulang dari APK yang diunduh.

Belum diuji — butuh HP:

* `proot` benar-benar jalan dari `nativeLibraryDir` di Android 14 dengan `targetSdk 34`;
* unduhan 163 MB dan pembongkaran 521 MB di storage privat;
* `pacman -S` setelah keyring selesai.

Kalau pane mati, logcat adalah sumbernya:

```
adb logcat -s nex:V | grep -i "proot\|rootfs\|nex:"
```

## Memasang

```sh
adb uninstall io.github.jramirez_codes.nex   # tanda tangan beda dari rilis resmi
adb install nex-0.17.0-localshell-android-arm64.apk
```

Tanpa adb: buka APK-nya dari file manager, hapus dulu nex resmi.

Pane pertama menampilkan progres unduhan, lalu berhenti dengan "Selesai. Tutup pane ini, lalu
buka pane baru." Setelah itu:

```sh
pacman -Syu
pacman -S git nodejs python go
```
