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
| `fmbin-rs/` | Rust `fmbin` executable: all four FM backends, protocol, host tests |
| `.githooks/` | Git hooks (documentation sync reminder) |
| `.github/` | CI: native tests, debug APK, unit tests, tagged releases |
| `fastlane/` | Store metadata and screenshots |
| `LINKS.md` | External reference material links |
| [docs/](docs/README.md) | Hardware engineering guide, backend decisions and reproducible research |

`app/src/main/cpp/` builds the MP3 and Ogg Opus recording encoders and is
unrelated to the FM backend. `app/src/main/assets/fmbin-*` are git-ignored
artifacts produced by `fmbin-rs/build.sh` and must be regenerated locally.

## Subdirectory Guides

Nested `AGENTS.md` files are loaded automatically when working inside their
directory:

- `app/AGENTS.md` — Java/Android architecture, bridge traps, audio, recording
- `fmbin-rs/AGENTS.md` — Rust `fmbin` modules, `unsafe` boundaries, protocol, vendor invariants, tests

Deep references — open only for complex rework, they are long:

- `fmbin-rs/ARCHITECTURE.md` — full native & vendor reverse-engineering specification (~1100 lines)
- `app/ARCHITECTURE.md` — full app-side architecture map

## Code Style

Before writing or modifying source code or tests, read and follow
[CODE_STYLE.md](CODE_STYLE.md). Apply formatting rules only to code
you add or change. Preserve unrelated formatting.

## Hardware-specific development and research

Use the smallest relevant path through [the engineering guide](docs/README.md).
An ordinary view layout change needs the app guide and UI tests. Consult the
relevant measurements when evaluating a hardware-dependent claim.

| Task | Read first |
| --- | --- |
| Select a backend or diagnose a missing node | [Architecture](docs/architecture.md), [detector](docs/backends/README.md) |
| Receiver configuration and injection policy | [Frequency conversion](docs/fm/frequency-conversion.md), [HLSI and configuration bytes](docs/backends/hci_qcom.md#receiver-configuration) |
| Station detection, thresholds or missed stations | [Detection and thresholds](docs/fm/channel-detection.md), [seek and scan behavior](docs/research/qualcomm-search-behavior.md) |
| Separate seek from scan qualification | [Search paths](docs/backends/hci_qcom.md#search-requests), [balanced seek](docs/research/qualcomm-search-behavior.md#balanced-ordinary-seek) |
| Search cancellation, replacement, duplicate or delayed events | [Lifecycle](docs/research/qualcomm-search-lifecycle.md), [validate before replacing favorites](docs/research/qualcomm-search-lifecycle.md#replacement-hazards) |
| Same-frequency tune notifications and RDS resets | [Timing](docs/fm/signal-metrics.md#repeated-tune-notifications), [metadata reset](docs/research/qualcomm-channel-detector.md#same-frequency-metadata-reset) |
| Search sensitivity and threshold preservation | [Preset mappings](docs/fm/channel-detection.md#sensitivity-presets), [readbacks](docs/research/qualcomm-search-behavior.md#sensitivity-comparison) |
| Qualcomm detector diagnostics | [Measurement sources](docs/fm/signal-metrics.md#detector-observations), [response and limitations](docs/research/qualcomm-channel-detector.md) |
| Qualcomm stereo controls | [HCI](docs/backends/hci_qcom.md), [payloads](docs/fm/stereo-blend.md) |
| Signal metrics, badge or recording history | [Status sources and clocks](docs/fm/signal-metrics.md) |
| Qualcomm V4L2 seek, RDS and RTC6226 | [Shared implementation and exceptions](docs/backends/v4l2_qcom.md) |
| Samsung tuning or blend constants | [S610](docs/backends/v4l2_exynos.md), [spurs](docs/fm/spur-mitigation.md) |
| FM playback, capture or attenuation | [Audio routing](docs/fm/audio-routing.md), [soft mute](docs/fm/soft-mute.md) |
| Hardware experiments | [Procedure and restoration](docs/research/methodology.md), [evidence index](docs/research/README.md) |
| Firmware or NV analysis | [Byte layout and hashes](docs/research/qualcomm-nv.md), [open questions](docs/research/open-questions.md) |

### Preserve the boundaries

- Java owns service state, preferences, playback and recording. The native
  helper owns hardware requests, callbacks and partial state publications.
  Keep requested mode, command status, readback, asynchronous notification
  and actual PCM distinct. An omitted patch field does not mean false.
  Never replace saved intent with a transient stereo observation.
- Check the current Rust factory and actual selected driver. Some Qualcomm
  phones use a vendor FM HCI service without `/dev/radio0`. RTC6226 shares a
  module with Iris but differs in blocking flags, readiness, FIFOs and live
  stereo source. Respect the RDS-before-band sequence and unmute last.
- On S610 the frequency ioctl uses kHz × 16000, hardware mute is inverted
  and volume affects capture. Its configured stereo mode cannot establish
  pilot lock. The 3172 coefficient is RFM's request. The examined kernel's
  soft default is 2394. Preserve conditional clock and filter exceptions
  such as 104000 kHz until the running kernel and hardware are checked.
- On HCI preserve command serialization, RX callback ownership, timeout
  rollback and disable/close ordering. The command buffer is C-owned after
  successful enqueue. Do not mix allocator ownership or wait for an event
  while holding a lock required by its callback.

### Receiver configuration and search

- Preserve unrelated bytes on every complete configuration write. Region and
  spacing rebuild the request with automatic injection. A readback of policy
  cannot establish the actual oscillator choice.
- Keep signal level separate from channel detection. A SINR change must
  preserve sample count and both detector thresholds. Compare raw detector
  bytes unsigned unless a different representation is independently verified.
- Keep operation, confirmed frequency and timing with each observation.
  Distinguish initial tune, seek stop, scan candidate and settled polls.
  The window midpoint is not a calibrated zero. One site's returns cannot
  justify automatic correction or hard rejection of stations.

- A cancel acknowledgment can precede delayed tunes and duplicate ends.
  Test immediate replacement and missing events. Validate ownership and
  completeness before replacing favorites. Preserve the difference between
  unchanged frequency and unchanged service identity.

### Receiver settings and lifecycle

- Check storage, launch arguments, live commands and backend support together.
  The [stereo mapping](docs/fm/stereo-blend.md#configuration-by-purpose)
  for Qualcomm HCI `0x4C06` is Automatic (`auto`) = `00 01 00 00`,
  Prefer stereo (`prefer_stereo`) = `00 00 00 00`, Mono (`mono`) = `01 01 00 00`.
  This checkout's Boolean preference exposes only Automatic (true) and
  Mono (false). Preserve both meanings on migration. Only HCI has verified
  signal-blend control here. Keep Automatic as the fallback for unsupported
  Prefer stereo requests on V4L2 drivers. Disabling blending can increase
  hiss and cannot guarantee stereo. Changing the two trailing flags needs
  independent evidence of a useful effect beyond command acceptance.
- Keep the existing [Soft Mute](docs/fm/soft-mute.md) preference independent.
  Reapply stereo and soft mute on enable and helper reconstruction. On the tested Poco, automatic
  narrowing and attenuation survived ordinary retunes and disappeared after
  a receiver cycle with those requests omitted. During scan preserve the
  soft setting through hard mute and unmute. Distinguish behavioral
  evidence from a direct readback.
- Preserve the tune and stereo-event policy unless separately justified.
  Station metrics, pilot observations and measured width can disagree.
  The [pilot diagnostic](docs/fm/signal-metrics.md) has uncertain polarity.
  Inspector refresh, native polling and recording metadata have separate clocks.
  [Audio onsets](docs/research/qualcomm-stereo-behavior.md#periodic-stereo-narrowing)
  clustered near a 100.65–100.89 ms grid on one Poco even when the indicator
  stayed stereo. Compare timestamped events with PCM before changing status
  handling. The grid supplies neither a UI timer nor an event latency.
- Separate [host command packing](docs/backends/hci_qcom.md) from
  [controller execution](docs/research/qualcomm-nv.md#controller-code-and-delegation).
  The downloadable patch delegates work beyond its image. NV records are
  configuration data. File presence alone cannot identify active code or
  settings. Check build and board selection when comparing devices.
- Preserve full raw frames in diagnostics. The Poco's successful blend read
  returned 58 bytes matching [FM NV tag 44](docs/research/qualcomm-nv.md#tag-44-and-get_blend_table).
  Public headers describe 57. Neither length establishes a write contract.
  BlendType 0 can coexist with active blending.

### Validate and restore

Host tests cover packing, parser bounds, state races and timeouts. Use a
matching phone for acceptance, timing, route changes and audio. Isolate
the diagnostic build, verify device and single ownership, leave the
installed app intact, keep gain fixed and avoid audible interstation noise.
For capture, verify the actual FM_TUNER route, align device monotonic clocks
and widen samples before adding or subtracting. Compare repeated reversals
and positive controls. A different song or higher Side energy is insufficient
evidence of better separation.

Log and verify restoration of the agreed baseline even on errors. Disable,
shut down and check helper exit. Verify local copies before removing only
the temporary files created by the run. Keep serials, full logs, firmware
and recordings outside Git. Update the linked engineering notes when a
hardware result changes, with revision, conditions and counterexamples.

## Build and Test Commands

| Command | Purpose |
| --- | --- |
| `make test-native` | Rust `fmbin` host unit & integration tests + Clippy (`--locked`) |
| `(cd fmbin-rs && cargo fmt --check)` | Rust formatting check (enforced in CI) |
| `make test-java` | JVM unit tests (`:app:testDebugUnitTest`) |
| `make test` | Rust native + Java test suites |
| `make build-native` | Cross-compile Rust `fmbin` (`fmbin-rs/build.sh`) into `app/src/main/assets` |
| `make build-debug` | Debug APK; Gradle `preBuild` re-runs `fmbin-rs/build.sh` |
| `make build-release` | ARMv7 and ARM64 release APKs (unsigned without `ANDROID_RELEASE_*`) |

Native builds pin NDK `29.0.14033849` (and CMake `3.22.1` for the MP3/Opus
recording codecs in `app/src/main/cpp/`) and Rust `1.100.1` via root
`rust-toolchain.toml` (which auto-installs `armv7-linux-androideabi`,
`aarch64-linux-android`, `clippy`, and `rustfmt` under `rustup`).
`fmbin-rs/build.sh` uses `--locked`, `--remap-path-prefix`, and
`--build-id=none` for reproducible release APKs.
The recording codec submodules require `git submodule update --init --recursive`
after cloning.

## Verification Rules of Thumb

- Rust parser, protocol, region, JSON, or config changes → `make test-native` and `(cd fmbin-rs && cargo fmt --check)`.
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

1. `app/AGENTS.md` and/or `fmbin-rs/AGENTS.md` — keep the dense summaries true.
2. `app/ARCHITECTURE.md` and/or `fmbin-rs/ARCHITECTURE.md` —
   keep the deep references true.
3. `fmbin-rs/README.md` when the public command list changes.

Implementation is the source of truth; documentation follows it. The
pre-commit hook below prints a reminder but does not replace this check.

## Git Hooks

A non-blocking documentation reminder hook lives in `.githooks/pre-commit`.
Enable it once per clone:

```sh
git config core.hooksPath .githooks
```

It prints a warning when code under `app/` or `fmbin-rs/` is committed without
any change to `AGENTS.md` or `ARCHITECTURE.md`; it never blocks a commit.
