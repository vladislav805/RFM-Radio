# fmbin-rs — Rust Native FM Backend

Rust implementation of the `fmbin` root executable that drives FM hardware on
rooted Android devices for RFM-Radio.

> For AI agents: read [`AGENTS.md`](AGENTS.md) for the full module map,
> protocol rules, `unsafe` boundaries, and hardware invariants.

## Output Binaries

`./fmbin-rs/build.sh` cross-compiles two standalone executables into
`app/src/main/assets/`:

- `app/src/main/assets/fmbin-armv7a` (`armv7-linux-androideabi`, Android API 21)
- `app/src/main/assets/fmbin-aarch64` (`aarch64-linux-android`, Android API 21)

## Supported Backends

A single binary auto-detects and supports four hardware backends at runtime
(pass `--probe` to print the detected backend token and exit):

| Token | Hardware | Transport |
| --- | --- | --- |
| `v4l2_qcom` | Qualcomm Iris / Tavarua (`radio-iris`, `radio-tavarua`) | `/dev/radio0` V4L2 ioctls + `VIDIOC_DQBUF` |
| `v4l2_rtc6226` | Richwave RTC6226 (e.g. Sony Xperia 5 IV) | `/dev/radio0` V4L2 ioctls + FIFO `read()` fallback |
| `v4l2_exynos` | Samsung Exynos S610 (`s610-radio`) | `/dev/radio0` V4L2 ioctls + raw 3-byte RDS decoder |
| `hci_qcom` | Qualcomm Cherokee / Helium (`libfm-hci.so`) | Direct `dlopen("libfm-hci.so")` FM HCI transport |

## Directory Structure

```text
fmbin-rs/
├── Cargo.toml
├── build.sh                 # Cross-compiles ARMv7 + ARM64 release binaries
├── src/
│   ├── main.rs              # CLI (--probe), ProcessHost, lifecycle & teardown
│   ├── lib.rs               # Library root
│   ├── log.rs               # Stderr logger (logcat tag `fmbin`)
│   ├── protocol/            # stdio loop, frame parser, command router, state cache, serde JSON
│   ├── radio/               # startup config, regions, scan collector, RMSSI, deadline
│   ├── rds/                 # EBU Latin -> UTF-8, shared group decoder (CT/PTYN/TA/MS), RDS parsers, RT+ slicer
│   ├── sys/                 # Mirrored V4L2 ABI, safe V4l2Device wrapper, signals, Android props/audio
│   └── backend/             # Backend trait, factory, qcom_controls, v4l2_base, v4l2_qcom, v4l2_exynos, hci_qcom
└── tests/                   # Host integration tests (protocol, router, RDS/RT+, subprocess)
```

## Protocol Summary

- **Input (`stdin`)**: `<request-id>\t<command>\n`
- **Output (`stdout`)**: newline-delimited JSON (`ready`, `response`, `state`, `seek_done`, `search_progress`, `search_done`, `search_failed`, `spectrum_point`, `spectrum_done`, `disabled`)
- **Diagnostics (`stderr`)**: structured logs captured by Android under tag `fmbin`

### Supported Commands

- `init`
- `enable freq=<khz> region=<eu|us|jp|jp_wide> spacing=<50|100|200> stereo=<auto|prefer_stereo|mono> soft_mute=<0|1> antenna=<0..255> af=<0|1>`
- `disable`
- `shutdown` / `exit`
- `setfreq <khz>`
- `jump <direction>`
- `seekhw <direction>`
- `power_mode <low|normal>`
- `set_stereo <auto|prefer_stereo|mono>`
- `set_soft_mute <0|1>`
- `set_notch_filter <0|1|2>`
- `set_signal_threshold <very_weak|weak|strong|very_strong>`
- `extended_signal_info <0|1>`
- `set_volume <0..15>`
- `set_force_use <usage> <config>`
- `set_antenna <value>`
- `set_region <eu|us|jp|jp_wide>`
- `set_spacing <50|100|200>`
- `searchhw`
- `search_cancel`
- `spectrum`
- `spectrum_cancel`
- `auto_af <0|1>`
- `slimbus <0|1>`

Both commands accept only `auto` (default policy), `prefer_stereo` (HCI only)
and `mono`. The startup field remains mandatory.
Unknown modes return `ERR_IVD_CFG`. Explicit `prefer_stereo` on V4L2 returns
`ERR_UNSUPPORTED`. Command success acknowledges a request. The Boolean
`state.stereo` remains a separate receiver observation. See the
[wire bytes and limitations](../docs/fm/stereo-blend.md).

## Prerequisites

1. `rustup` (root [`rust-toolchain.toml`](../rust-toolchain.toml) pins Rust `1.100.1` and automatically installs `armv7-linux-androideabi`, `aarch64-linux-android`, `clippy`, and `rustfmt`).
2. Android SDK with NDK `29.0.14033849` (`ANDROID_SDK_ROOT` or `ANDROID_HOME` set, or `sdk.dir` in `local.properties`).

## Build and Test

```bash
# Run host tests (no Android device required)
(cd fmbin-rs && cargo test --locked)

# Run clippy lints and formatting check
(cd fmbin-rs && cargo clippy --locked --all-targets -- -D warnings && cargo fmt --check)

# Build reproducible ARMv7 and ARM64 fmbin assets into app/src/main/assets/
./fmbin-rs/build.sh

# Full debug APK (Gradle preBuild automatically invokes fmbin-rs/build.sh)
./gradlew --no-daemon :app:assembleDebug
```
