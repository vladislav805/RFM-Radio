# RFM-Radio — Agent Guide

Real FM hardware radio app for rooted Android devices on Qualcomm Snapdragon
and Samsung Exynos platforms. A single native root executable (`fmbin`) drives
the receiver through one of four backends — Qualcomm V4L2 (`v4l2_qcom`),
Richwave RTC6226 (`v4l2_rtc6226`), Samsung Exynos S610 (`v4l2_exynos`), or
Qualcomm FM HCI (`hci_qcom` / `libfm-hci.so`) — and the Java app owns it
over a stdin/stdout JSON protocol.

## Directory Map

| Path | Role |
| --- | --- |
| `app/` | Android application: UI, `FMService`, audio, recording, favorites |
| `fmbin-rs/` | Active Rust `fmbin` executable: all four FM backends, protocol, host tests |
| `native/` | Legacy C++ `fmbin` reference & deep vendor architecture docs (kept until Rust device validation completes) |
| `.githooks/` | Git hooks (documentation sync reminder) |
| `.github/` | CI: native tests, debug APK, unit tests, tagged releases |
| `fastlane/` | Store metadata and screenshots |
| `LINKS.md` | External reference material links |

`app/src/main/cpp/` builds the MP3 and Ogg Opus recording encoders and is
unrelated to the FM backend. `app/src/main/assets/fmbin-*` are git-ignored
artifacts produced by `fmbin-rs/build.sh` and must be regenerated locally.

## Subdirectory Guides

Nested `AGENTS.md` files are loaded automatically when working inside their
directory:

- `app/AGENTS.md` — Java/Android architecture, bridge traps, audio, recording
- `fmbin-rs/AGENTS.md` — active Rust `fmbin` modules, `unsafe` boundaries, protocol, vendor invariants, tests
- `native/AGENTS.md` — legacy C++ `fmbin` summary

Deep references — open only for complex rework, they are long:

- `native/ARCHITECTURE.md` — full native & vendor reverse-engineering specification (~1100 lines)
- `app/ARCHITECTURE.md` — full app-side architecture map

## Build and Test Commands

| Command | Purpose |
| --- | --- |
| `make test-native-rs` | Rust `fmbin` host unit & integration tests + Clippy (`--locked`) |
| `(cd fmbin-rs && cargo fmt --check)` | Rust formatting check (enforced in CI) |
| `make test-native-cpp` | Legacy C++ GoogleTest suite (no device needed) |
| `make test-native` | Both Rust (`test-native-rs`) and legacy C++ (`test-native-cpp`) suites |
| `make test-java` | JVM unit tests (`:app:testDebugUnitTest`) |
| `make test` | Rust + legacy C++ + Java test suites |
| `make build-native` | Cross-compile Rust `fmbin` (`fmbin-rs/build.sh`) into `app/src/main/assets` |
| `make build-debug` | Debug APK; Gradle `preBuild` re-runs `fmbin-rs/build.sh` |
| `make build-release` | ARMv7 and ARM64 release APKs (unsigned without `ANDROID_RELEASE_*`) |

Native builds pin NDK `29.0.14033849` (and CMake `3.22.1` for the recording
codecs / legacy C++ code) and Rust `1.100.1` via root `rust-toolchain.toml`
(which auto-installs `armv7-linux-androideabi`, `aarch64-linux-android`,
`clippy`, and `rustfmt` under `rustup`). `fmbin-rs/build.sh` uses `--locked`,
`--remap-path-prefix`, and `--build-id=none` for reproducible release APKs.
The recording codec submodules require `git submodule update --init --recursive`
after cloning.

## Verification Rules of Thumb

- Rust parser, protocol, region, JSON, or config changes → `make test-native-rs` and `(cd fmbin-rs && cargo fmt --check)`.
- Rust runtime changes → add `make build-native`.
- Java bridge, packaging, or protocol changes → add `make build-debug` and `make test-java`.
- Hardware-sensitive changes (vendor ordering, callbacks, audio) cannot be
  validated on the host and need a real device.

## External Reference Repositories

Third-party reference sources used for reverse engineering are kept in a
separate local directory outside this repository:

- https://github.com/crdroidandroid/android_vendor_qcom_opensource_fm-commonsys —
  Qualcomm commonsys FM stack (`fm_hci`, Helium receiver)
- https://github.com/LineageOS/android_hardware_qcom_fm — LineageOS FM HAL
  (Helium)
- https://github.com/iusmac/RevampedFMRadio — third-party Qualcomm FM app
  (legacy V4L2 usage; a second local checkout is used for HAL work)
- https://github.com/sethsong90/vendor_qcom — Qualcomm vendor trees
- https://github.com/LineageOS/android_hardware_samsung_slsi_fm — LineageOS Samsung SLSI FM HAL (Exynos S610)
- https://github.com/LineageOS/android_hardware_qcom_audio-ar — LineageOS Qualcomm AudioReach PAL Audio HAL (`hal/audio_extn/FM.cpp`: `handle_fm`, `fm_routing`, `fm_mute`, `fm_volume`)
- https://github.com/sonyxperiadev/vendor-qcom-opensource-fm — Sony Open Devices Qualcomm FM stack (`libfm_jni/`: `FmPerformanceParams.cpp`, `ConfigFmThs.cpp`, `FM_Const.h`)

Do not scan, search, or read these repositories unless the user explicitly
requests it and points to their location. The deep references already cite
the exact files from them where needed.

## Documentation Sync Policy

Before finishing any task, check whether the change touched:

- the native command set, JSON protocol, or backend behavior;
- the native↔Java bridge, `Request` timeouts, or event parsing;
- `FMService` orchestration, audio routing, recording, or favorites;
- controller hierarchy, service architecture, or build integration.

If it did, update the matching documents within the same session:

1. `app/AGENTS.md`, `fmbin-rs/AGENTS.md`, and/or `native/AGENTS.md` — keep the dense summaries true.
2. `app/ARCHITECTURE.md` and/or `native/ARCHITECTURE.md` —
   keep the deep references true.
3. `fmbin-rs/README.md` (and `native/README.md` while retained) when the public command list changes.

Implementation is the source of truth; documentation follows it. The
pre-commit hook below prints a reminder but does not replace this check.

## Git Hooks

A non-blocking documentation reminder hook lives in `.githooks/pre-commit`.
Enable it once per clone:

```sh
git config core.hooksPath .githooks
```

It prints a warning when code under `app/`, `fmbin-rs/`, or `native/` is committed without
any change to `AGENTS.md` or `ARCHITECTURE.md`; it never blocks a commit.
