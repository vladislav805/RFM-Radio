# Native FM Backend (`fmbin`): Hardware & Protocol Specification

> **See also:** [`fmbin-rs/AGENTS.md`](AGENTS.md) for the dense auto-loaded
> summary of module layout, `unsafe` boundaries, and build/test commands. This
> document is the deep hardware, vendor driver, and protocol specification.

## Purpose and Scope

This document is a deep reference for agents working on the FM radio backend
in `fmbin-rs/`. It describes the Android contract, backend lifecycles, state
and threading model, known constraints, and risky hardware-specific details.

Read this before modifying any of these areas:

- `fmbin-rs/`
- FM controller classes under
  `app/src/main/java/com/vlad805/fmradio/service/fm/`
- native FM assets or build integration in `app/build.gradle`

The native component controls device-specific radio hardware and is difficult
to exercise on a host. Preserve observed vendor ordering unless hardware logs
or a device test demonstrate that it can change safely.

## Executive Model

`fmbin-rs/` builds one executable named `fmbin`, not a JNI library. The Android
application copies an ABI-specific executable from assets into its private
files directory, starts it as root, and owns it through redirected standard
input, output, and error streams.

Four backend kinds share the `Backend` trait (with `v4l2_qcom` and `v4l2_rtc6226` sharing the `V4l2QcomBackend` implementation).

| Backend | Selection condition | Hardware interface |
| --- | --- | --- |
| `v4l2_rtc6226` | `/dev/radio0` exists and `/sys/class/video4linux/radio0/name` or `device/driver` symlink contains `rtc6226` | Direct V4L2 + Richwave RTC6226 `read()` RDS transport |
| `v4l2_qcom` | `/dev/radio0` exists and `/sys/class/video4linux/radio0/name` contains `iris`/`tavarua` (or the sysfs name node is absent) | Direct V4L2 and Qualcomm private controls |
| `hci_qcom` | Neither V4L2 driver matches and `libfm-hci.so` exists | Direct Qualcomm FM HCI transport (`libfm-hci.so`) |
| `v4l2_exynos` | `/dev/radio0` exists and its sysfs name contains `s610` | Direct V4L2 and Samsung private controls |

The process detects the backend kind at startup for the ready message. The first
command requiring a backend calls `create_backend()` with that kind, and the
process retains the singleton until exit, including after an initialization failure.

## Hardware Verification

See the `Tested devices` table in the root `README.md` for the current list of
verified devices, OS versions, and backends. Treat behavior observed on those
devices as evidence for the corresponding backend, not as a universal Qualcomm
contract. Re-test hardware-sensitive changes on the matching backend whenever
possible.

High-level data flow:

```text
Android
  -> NativeProcessSession -> su -> exec fmbin
  -> request-id + tab + text command on stdin
  -> protocol/stdio.rs request framing -> protocol/command.rs dispatch
  -> Backend trait
  -> v4l2_qcom, v4l2_rtc6226, v4l2_exynos or hci_qcom
  -> asynchronous hardware event/callback or periodic RMSSI sample
  -> newline-delimited JSON response/event on stdout
  -> Android NativeEventParser
  -> RadioStatePatch / application event
```

## Source Map

### Shared Rust Layer (`fmbin-rs/src/`)

| Path | Responsibility |
| --- | --- |
| `fmbin-rs/src/main.rs` | Process entrypoint (`--probe`), `ProcessHost`, backend lifetime, signal shutdown, `_exit()` for `hci_qcom` |
| `fmbin-rs/src/log.rs` | `Logger` + `log_msg!` writing `{prefix}/{scope:<7}: {msg}` to stderr |
| `fmbin-rs/src/protocol/` | `stdio.rs` (command loop + periodic signal poll), `frame.rs` (strict `<id>\t<cmd>`), `command.rs` (router), `state.rs` (patch structs), `json.rs` (`serde_json` + deduplicating state cache) |
| `fmbin-rs/src/radio/` | `config.rs` (strict `enable` parser), `region.rs` (region limits/mappings), `scan.rs` (`ScanResultCollector`), `spectrum.rs` (50 kHz sweep grid & median), `rmssi.rs`, `deadline.rs` |
| `fmbin-rs/src/rds/` | `ebu_latin.rs`, `group_decoder.rs` (shared 4-block raw RDS decoder for `v4l2_exynos` and `hci_qcom`), `parser.rs`, `rt_plus.rs` |
| `fmbin-rs/src/sys/` | `v4l2_abi.rs` (mirrored kernel ABI), `v4l2.rs` (safe ioctl wrapper), `signal.rs`, `android.rs` (system properties + `AudioSystem::setForceUse`) |
| `fmbin-rs/src/backend/` | `mod.rs` (`Backend` trait, `BackendKind`), `factory.rs` (runtime detection & construction), `qcom_controls.rs`, `v4l2_base.rs` |

### Qualcomm FM HCI Layer (`fmbin-rs/src/backend/hci_qcom/`)

| Path | Responsibility |
| --- | --- |
| `mod.rs` | `HciQcomBackend` public `Backend` facade, enable/disable/tune/seek/scan/metrics, 15 s single-seek watchdog |
| `protocol.rs` | Frozen `libfm-hci.so` C ABI (`fm_hci_init`/`transmit`/`close`), opcodes, events, packet structs |
| `state.rs` | `HciCore`, `HciState`, `PendingCmd`, busy/expiration checks, timeout constants |
| `tuner.rs` | Raw/sync HCI command transmit (`send_cmd_*`), `apply_recv_conf`, `apply_signal_threshold`, `apply_mute` |
| `rds.rs` | `apply_rds_config`, processed PS/RT/ECC/RT+/AF and validated raw 4A/10A RDS handlers |
| `events.rs` | `HciEventHandler` dispatch, `CMD_COMPLETE` / `CMD_STATUS` waiters, tune/stereo/search/station-param handlers |
| `ffi.rs` | `dlopen("libfm-hci.so")`, `FmHciTransport` trait, `calloc`/`free` memory contract, `extern "C"` callbacks |
| `spectrum.rs` | 50 kHz band spectrum sweep worker |

### Qualcomm V4L2 & Richwave RTC6226 Layer (`fmbin-rs/src/backend/v4l2_qcom/`)

| Path | Responsibility |
| --- | --- |
| `mod.rs` | `V4l2QcomBackend` public `Backend` facade (serves both `v4l2_qcom` and `v4l2_rtc6226`) |
| `protocol.rs` | Qualcomm V4L2 buffer indices, Tavarua event IDs, RDS group masks, receiver enums and config structs |
| `state.rs` | `QcomCore`, `QcomVariant`, `QcomSysOps`, testable `V4l2ScanState` seek/scan state machine |
| `tuner.rs` | Low-level V4L2 controls (`apply_*`, `read_*`, `start_hw_seek`, `publish_metrics`) |
| `rds.rs` | `apply_rds_config` and V4L2 buffer extractors (PS, RT, AF, raw ECC, RT+, eRT) |
| `events.rs` | Async event loop, private `VIDIOC_DQBUF` reads, RTC6226 FIFO `read()` transport |
| `bootstrap.rs` | `classify_v4l2_bootstrap_mode`, `fm_dl`/`fm_qsoc_patches`/direct open, prepare/setup/disable/rollback, event thread lifecycle |
| `spectrum.rs` | 50 kHz band spectrum sweep worker |

### Samsung Exynos S610 Layer (`fmbin-rs/src/backend/v4l2_exynos/`)

| Path | Responsibility |
| --- | --- |
| `mod.rs` | `V4l2ExynosBackend` public `Backend` facade and `Drop` |
| `protocol.rs` | Samsung S610 V4L2 control IDs, bitmasks, and `FAC_VALUE` frequency multiplier |
| `state.rs` | `ExynosCore`, `VolumeState`, busy/worker state |
| `tuner.rs` | `open_device`, `apply_*` / `read_*` S610 controls (`kHz * 16000` units, inverted mute, band limits, metrics, volume sync) |
| `rds.rs` | `S610RdsDecoder` (wrapping shared `RdsGroupDecoder`), `apply_rds`, FIFO drain, and polling `rds_worker` |
| `search.rs` | `O_NONBLOCK` `start_hw_seek`, `seek_worker`, bounded `search_worker` with top-of-band `EINVAL` handling, `stop_search_thread` |
| `spectrum.rs` | 50 kHz band spectrum sweep worker |

### Android Bridge

| Path | Responsibility |
| --- | --- |
| `app/src/main/java/com/vlad805/fmradio/service/FMService.java` | Orchestrator: single-process service, `LocalBinder`, `RadioState`, audio lifecycle, notifications, diagnostic log collector |
| `app/src/main/java/com/vlad805/fmradio/service/fm/FMEventCallback.java` | Event callback surface implemented by `FMService` |
| `app/src/main/java/com/vlad805/fmradio/service/fm/RadioStatePatch.java` | Java representation of partial radio state |
| `app/src/main/java/com/vlad805/fmradio/service/fm/implementation/NativeTunerController.java` | Sole tuner controller: binary install/repair, `fmbin --probe`, process lifecycle, typed commands |
| `app/src/main/java/com/vlad805/fmradio/service/fm/implementation/TunerCommandFormat.java` | Atomic `enable` command formatting and region/spacing mapping |
| `app/src/main/java/com/vlad805/fmradio/service/fm/communication/NativeProcessSession.java` | Root process session, command queue, timeouts, standard-I/O readers/writer, exit monitoring |
| `app/src/main/java/com/vlad805/fmradio/service/fm/communication/NativeEventParser.java` | JSON event validation and dispatch |
| `app/src/main/java/com/vlad805/fmradio/service/fm/communication/Request.java` | Command object with per-command timeouts (default 1000 ms) |

The wider app architecture (audio routing, recording, favorites, settings)
is documented in `app/ARCHITECTURE.md`.

## Build and Packaging

`fmbin-rs/Cargo.toml` builds the Rust `fmbin` binary using Rust `1.100.1`
(pinned via root `rust-toolchain.toml`, which installs `armv7-linux-androideabi`,
`aarch64-linux-android`, `clippy`, and `rustfmt`).

`fmbin-rs/build.sh` cross-compiles with Cargo and Android NDK `29.0.14033849`
(`--locked`, `--remap-path-prefix`, `--build-id=none` for reproducible builds):

| Android ABI | Asset name |
| --- | --- |
| `armeabi-v7a` | `app/src/main/assets/fmbin-armv7a` |
| `arm64-v8a` | `app/src/main/assets/fmbin-aarch64` |

The minimum native Android API target is 21 (kept for the `android-5-compat`
branch). Asset binaries are ignored by Git and regenerated locally.

Useful commands from the repository root:

```sh
make test-native
make build-native
make build-debug
```

Equivalent direct commands:

```sh
./fmbin-rs/build.sh
./gradlew --no-daemon :app:assembleDebug
```

Gradle invokes `fmbin-rs/build.sh` before application `preBuild`. The separate
`externalNativeBuild` configuration in `app/build.gradle` builds CMake `3.22.1`
MP3/Opus recording encoders in `app/src/main/cpp`, not this backend.

## Process and Android Lifecycle

`NativeTunerController.getBinaryName()` selects `fmbin-<arch>`. The controller copies
that asset to `/data/data/<application-id>/files/` and applies mode `755` as the
application UID before recording the installed version. An up-to-date binary
which has lost its execute bits is repaired in place during preparation. The
controller then verifies root access, kills an old process, and launches the
executable through a long-lived `su` session. Java sends an `exec` shell command
and then retains the resulting process and all three standard streams. Native
stderr is drained into Android logcat with tag `fmbin`; stdout is reserved
exclusively for protocol JSON.

Normal launch sequence:

```text
copy/install asset if needed
repair and verify executable mode
verify root access with a bounded background request
kill old fmbin process
start su and exec fmbin without backgrounding
wait up to 5 seconds for the native ready handshake
send "init" with a 10 second timeout
```

Normal enable sequence sends one complete command assembled from preferences:

```text
enable freq=<kHz> region=<eu|us|jp|jp_wide> spacing=<50|100|200> \
       stereo=<auto|prefer_stereo|mono> soft_mute=<0|1> antenna=<0..255> af=<0|1>
```

`NativeTunerController.enable()` sends this complete command atomically so all
startup configuration is applied in one step without separate follow-up calls.

`StartupConfig.stereo` and `Backend::set_stereo` carry `StereoMode`.
Both commands require a mode name. V4L2 rejects explicit `prefer_stereo` before I/O.
On HCI the [payload table](../docs/fm/stereo-blend.md#configuration-by-purpose)
applies at enable and runtime. Failure during setup triggers rollback.
The receiver's Boolean stereo patch is independent of this request.

Normal shutdown is owned by `NativeProcessSession`:

```text
send "disable"
send "shutdown"
native performs backend cleanup and acknowledges the request
close native stdin and wait for process exit
fall back to TERM, then KILL by the handshake PID on timeout
```

`shutdown` and its compatibility alias `exit` perform backend cleanup before
the command loop exits. EOF or HUP on stdin and TERM/HUP signals reach the same
cleanup path. This makes loss of the Java service process fail closed: the
kernel closes its pipe descriptors, native sees EOF, disables the receiver,
and exits. `FMService` returns `START_NOT_STICKY`; a process-death restart with
no command stops instead of silently recreating a disconnected service.

Root access is effectively required for device nodes, system properties,
module setup, and vendor controls.

Root denial or a timed-out root probe terminates launch with
`ROOT_ACCESS_DENIED`, which shows a root-specific error. A failed ready
handshake or `init` timeout terminates the owned process and reports
`LAUNCH_FAILED` instead of leaving the controller in `LAUNCHING`.

## Standard-I/O Protocol

### Transport

| Direction | Stream | Payload |
| --- | --- | --- |
| Android to native | stdin | `<request-id>\t<command>\n` encoded as UTF-8 |
| Native to Android | stdout | One UTF-8 JSON object per line |
| Native to Android | stderr | Diagnostic log lines forwarded to logcat |

The native loop handles commands serially. `NativeProcessSession` normally
keeps one request in flight, attaches a monotonically increasing ID, and uses
that ID to match JSON responses. `shutdown` may be written behind an in-flight
command so teardown does not wait for Java's regular command queue.

Native announces a successful exec with (where `backend` is `"v4l2_qcom"`, `"v4l2_rtc6226"`, `"v4l2_exynos"`, `"hci_qcom"`, or `"none"`):

```json
{"type":"ready","pid":1234,"backend":"v4l2_qcom"}
```

Command responses use:

```json
{"type":"response","id":7,"ok":true,"data":"ok"}
```

Native successful responses are delayed by 300 ms in `make_ok()`. This delay is
intentional and documented as preserving Java/native timing relative to
asynchronous hardware events. Do not remove it casually.

The response `ok` field is derived from `response_t.code`; `data` retains the
existing textual success/error values. Newline framing removes the old trailing
NUL behavior.

### Commands

| Command | Meaning | Response on success |
| --- | --- | --- |
| `init` | Detect and initialize backend | `ok` |
| `enable ...` | Complete startup and initial tune | `ok` |
| `disable` | Turn receiver off | `ok` |
| `shutdown` | Clean up the backend and exit the command loop (alias: `exit`) | `ok` |
| `setfreq <kHz>` | Tune to absolute frequency | `ok` |
| `jump <-1\|1>` | Move one configured spacing step | Numeric frequency |
| `seekhw <-1\|1>` | Begin hardware seek | `ok` |
| `power_mode <low\|normal>` | Set low or normal power | `ok` |
| `set_stereo <auto\|prefer_stereo\|mono>` | Select reception mode | `ok` |
| `set_soft_mute <0\|1\|false\|true>` | Enable or disable weak-signal attenuation | `ok` |
| `set_notch_filter <0\|1\|2>` | Set hardware notch filter (0=auto, 1=low, 2=high) | `ok` |
| `set_signal_threshold <very_weak\|weak\|strong\|very_strong>` | Set seek/scan sensitivity preset (Qualcomm HCI writes `SIGNAL_TH` 0..3 and `SINR` 0/3/8/16 dB; Qualcomm V4L2 writes `SINR_THRESHOLD` 0/3/8/16 dB first and falls back to legacy `SIGNAL_TH` 0..3 if unsupported; RTC6226 writes `SIGNAL_TH` 4/8/16/24 dBµV; S610 maps to unsigned RSSI byte 151/156/160/166) | `ok` |
| `set_volume <0..15>` | Set hardware FM gain (`V4L2_CID_AUDIO_VOLUME` on Exynos; no-op elsewhere) | `ok` |
| `set_force_use <usage> <config>` | Call `android::AudioSystem::setForceUse(usage, config)` as root via `libaudioclient.so`/`libmedia.so` when app lacks `MODIFY_AUDIO_ROUTING` | `ok` |
| `set_antenna <0..255>` | Select antenna | `ok` |
| `set_region <name>` | Change region and clamp current tune if needed | `ok` |
| `set_spacing <50\|100\|200>` | Change channel spacing | `ok` |
| `searchhw` | Begin full station search | `ok` |
| `search_cancel` | Cancel active search | `ok` |
| `auto_af <0\|1\|false\|true>` | Toggle automatic AF jump | `ok` |
| `slimbus <0\|1\|false\|true>` | Toggle `hci_qcom` audio transport; no-op success on V4L2 backends | `ok` |

While the tuner is enabled, the native command loop requests signal metrics from the
selected backend every two seconds. Qualcomm V4L2 reads `VIDIOC_G_TUNER.signal`
(or `V4L2_CTRL_SINR`); `hci_qcom` sends `HCI_OP_FM_READ_STATION_PARAM_REQ`. Polling
is suppressed while the receiver is disabled or a tune, seek, or full scan is in
progress. Android does not send a polling command.

The `enable` parser is strict. It requires exactly seven unique named parameters,
rejects unknown or duplicate keys, validates booleans, spacing, antenna, and
region, and requires the initial frequency to be inside the selected region.

All command arguments are validated strictly before touching the backend:
missing required arguments return `ERR_IVD_FRQ`, while malformed numbers,
unexpected trailing arguments, or out-of-range values return `ERR_IVD_CFG`
(no silent fallback to defaults such as volume 15 or mono). `setfreq` requires
a frequency within the supported `76000..=108000` kHz band, `jump`/`seekhw`
require `-1` or `1`, `power_mode` requires `low` or `normal`, boolean controls
accept `0`/`1`/`false`/`true`, `set_antenna` enforces `0..=255`, `set_volume`
enforces `0..=15`, and `set_force_use` enforces two non-negative integers.

Common textual errors include:

| Error | Meaning |
| --- | --- |
| `ERR_IVD_FRQ` | Missing required command argument |
| `ERR_IVD_CFG` | Malformed, extra, or out-of-range command argument or invalid startup config |
| `ERR_UNK_CMD` | Empty or unknown command |
| `ERR_UNSUPPORTED` | No backend or unsupported device |
| `ERR_FAILED` | Generic backend operation failure |
| `ERR_ALREADY_ENABLED` | Qualcomm V4L2 `enable` rejected because receiver is already enabled |
| `ERR_UNV_ANT` | Antenna value rejected |
| `ERR_CNS_REG` | Region/band could not be set |

Both `Response::ok` (JSON `ok`) and its `data` string are transmitted.

Java-side response handling details:

- Success is matched by a string-prefix `"ok"` check on the response `data`
  field (`NativeTunerController.isOkResponse`); the JSON `ok` field is ignored by
  the Java bridge.
- `NativeTunerController.enable()` sends the complete seven-parameter `enable`
  command atomically.
- `HCI_QCOM` `setFrequency` suppresses a repeated tune within 1500 ms
  (`DUPLICATE_TUNE_WINDOW_MS`, cleared on non-`ok` reply or error); both
  `setFrequency` and `jump` use a 4000 ms timeout and wait for the hardware
  `state` patch rather than faking frequency from the dispatch reply.
  `set_frequency` (and `jump`, which delegates to it) on `hci_qcom` cancels any
  active seek or scan via `HCI_OP_CANCEL_SEARCH` + `drain_cancel()` before
  transmitting `HCI_OP_TUNE_STATION` and reconciles UI state on rejected or
  timed-out tunes.
- On Qualcomm Iris (`v4l2_qcom`), `set_region` preserves a legal settled
  frequency across lower-band changes by refreshing cached station parameters
  via `VIDIOC_G_TUNER` after `recv_conf` writes and re-anchoring the tuner if
  the driver shifted its internal frequency offset.
- The recorder sample rate comes from `AudioService.getPcmFormat()`: 48000 Hz on
  `RoutingAudioService` (API ≥ 26) and 44100 Hz on `LightAudioService` (API < 26).

### Asynchronous Events

State is sent as partial patches:

```json
{
  "type": "state",
  "frequency": 101700,
  "stereo": true,
  "rds": {
    "ps": "STATION",
    "rt": "Radio text",
    "pi": "7756",
    "country": "UA",
    "pty": 7,
    "ptyn": "3BE3DA",
    "ct": "2026-12-13 01:48:00",
    "tp": true,
    "ta": false,
    "ms": "music",
    "af": [99500, 103200]
  }
}
```

Only changed/present fields are included. Supported state fields are frequency,
stereo, RMSSI, SINR, PS, RT, PI, country, PTY, PTYN, CT, TP, TA, M/S, RT+ and AF frequencies. RMSSI is a signed
receiver value serialized as a top-level `rmssi` field. Country is a two-letter
code decoded from the registered ECC and PI country-code combination.
`rds.ptyn` carries the up to 8-character Programme Type Name from group 10A.
`rds.ct` carries station-local Clock Time and Date from group 4A formatted as
`YYYY-MM-DD HH:MM:00`.
The booleans `rds.tp` and `rds.ta` signal Traffic Programme and active Traffic
Announcement respectively (default `false`); `rds.ms` is `"music"`, `"speech"`,
or `""` when unknown. A station metadata reset clears these fields when active.
Patches omitting them preserve their current values.

Seek completion (emitted for single hardware seeks even when landing back on the
cached frequency):

```json
{"type":"seek_done"}
```

Search progress (emitted during `searchhw` when the unique station count increases):

```json
{"type":"search_progress","count":3}
```

Search completion:

```json
{"type":"search_done","stations":[87500,101700]}
```

On Exynos S610 a non-wrapping seek can return `EINVAL` at the top of the band.
The scan reads the stopped frequency with `VIDIOC_G_FREQUENCY`. A match with
the selected upper limit completes the scan with the stations already found.
A different frequency or a failed read produces `search_failed`.

Disable notification:

```json
{"type":"disabled"}
```

Java can parse an `enabled` event, but current native code does not send one.
The Java controller considers a successful `enable` command response to be the
enable completion.

`protocol/stdio.rs` and `protocol/json.rs` maintain a mutex-protected state cache
and suppress patches that do not change cached values. The cache is updated after
writing the complete JSON line. Protocol writes are serialized under
`io::stdout().lock()` because vendor callbacks may emit events concurrently with
command responses.

## Backend Detection

`backend/factory.rs` checks in this order and logs the observed `radio0`
driver name once on stderr (`drv/detect`):

1. `/sys/class/video4linux/radio0/device/driver` symlink or `radio0/name`
   containing `rtc6226` alongside `/dev/radio0` selects Richwave RTC6226
   (`BackendKind::V4l2Rtc6226`, protocol token `v4l2_rtc6226`).
2. `/sys/class/video4linux/radio0/name` containing `iris` or `tavarua`
   (case-insensitive) alongside `/dev/radio0` selects Qualcomm V4L2
   (`BackendKind::V4l2Qcom`, protocol token `v4l2_qcom`). If the sysfs name node
   is absent while `/dev/radio0` exists, Qualcomm V4L2 fallback is retained for
   older kernels.
3. A name containing `s610` alongside `/dev/radio0` selects Samsung Exynos S610
   (`BackendKind::V4l2Exynos`, protocol token `v4l2_exynos`).
4. Other names (`si4709`, etc.) or empty names do not select a V4L2 backend and
   fall through. Existence of `libfm-hci.so` in known `system_ext`, `vendor`,
   `system/vendor`, `system`, or `odm` 32/64-bit locations selects Qualcomm FM HCI
   (`BackendKind::HciQcom`, protocol token `hci_qcom`).
5. Otherwise no backend is available (`BackendKind::None` / `ERR_UNSUPPORTED`).

Detection tests file existence and the sysfs driver name string only. It does not prove that `/dev/radio0` can
be opened or that `libfm-hci.so` can bind to the HAL service.

The detector checks absolute paths for `libfm-hci.so`, and the HCI backend
attempts `dlopen()` across those paths before falling back to `"libfm-hci.so"`.

## Region Model

| Region | Range kHz | Emphasis | RDS mode | V4L2 band | HCI region |
| --- | ---: | --- | --- | ---: | ---: |
| `eu` | 87500-108000 | 50 us | RDS | 1 | 1 |
| `us` | 87500-108000 | 75 us | RBDS | 1 | 0 |
| `jp` | 76000-95000 | 50 us | RDS | 2 | 2 |
| `jp_wide` | 76000-108000 | 50 us | RDS | 3 | 3 |

Changing region at runtime also updates emphasis and RDS standard. All
backends clamp the current frequency to the new limits when necessary.

On S610, `apply_band` requests `V4L2_CID_TUNE_DEEMPHASIS` (`0x00a10901`)
on enable and region changes. The menu uses 1 for 50 µs and 2 for 75 µs.
A failed de-emphasis write logs a warning and allows tuning to continue.

Earlier reverse-engineering notes reported that a stock FM2 application was
observed writing vendor region `4` while controlling actual limits through
explicit lower/upper controls. Current code intentionally uses the table above.
Treat changes to this mapping as hardware-sensitive.

## Qualcomm FM HCI Backend (`hci_qcom`)

### ABI and Initialization

`fmbin-rs/src/backend/hci_qcom/protocol.rs` defines the 3-symbol `libfm-hci.so`
C ABI (`fm_hci_init`, `fm_hci_transmit`, `fm_hci_close`) and Qualcomm's Cherokee/Helium
FM HCI command/event packet layouts (opcodes, event codes, request structs, and
`hci_ev_tune_status`).

Initialization in `HciQcomBackend::init()` performs:

```text
dlopen(libfm-hci.so)
dlsym("fm_hci_init", "fm_hci_transmit", "fm_hci_close")
fm_hci_init(&hci_hal_)
mark runtime initialized
```

`libfm-hci.so` transparently wraps HIDL `vendor.qti.hardware.fm@1.0::IFmHci`
and AIDL `vendor.qti.hardware.fm.IFmHci`. Incoming raw RDS groups
(`HCI_EV_RDS_RX_DATA = 0x08`) feed the shared `RdsGroupDecoder`, while
`kHciOpSetRdsGrpProc` retains `AF_EBL` (`0x08`) and optional `AF_JUMP_ENABLE`
(`0x10`) for hardware `HCI_EV_FM_AF_LIST` (`0x0B`) and Auto-AF.

### Runtime State and Synchronization

`HciQcomBackend` owns:

- `libfm-hci.so` handle and `FmHciTransport` function table (injectable for tests)
- initialized/enabled/disable-pending/cleanup flags
- configured region, range, spacing, stereo, antenna, soft mute, notch filter, signal threshold, and Slimbus state
- current frequency, tune/seek/scan state, and `ScanResultCollector`
- shared `RdsGroupDecoder`
- `cmd_tx_lock_` / `cmd_cond_` for synchronous `HCI_EV_CMD_COMPLETE` waits and `event_cond_` for shutdown/tune synchronization

HCI event callbacks run on `libfm-hci.so`'s RX thread and synchronize via `state_lock_`.

Important locking caveat: `vendor_set()` holds `state_lock_` while calling
vendor `set_fm_ctrl()`, and initialization calls vendor `hal_init()` while
holding the same non-recursive mutex. If a vendor implementation invokes a
callback synchronously from either call, and that callback also locks state,
the process can deadlock. Do not expand this locking pattern without examining
callback behavior.

### Enable and Disable

The adapter's complete enable sequence is:

```text
configure_startup(config)
enable_receiver()
set_frequency(initial frequency)
rollback with disable on failure
```

The low-level enable sequence is approximately:

```text
initialize HAL if needed
reset enabled state
attempt Slimbus on (failure is logged but is not fatal)
set receiver STATE to RX
wait up to 2 seconds for enabled_cb
apply runtime controls
read diagnostic control snapshot
apply post-enable RDS and power controls
```

Runtime controls include region, explicit lower/upper bounds, spacing, stereo,
antenna, emphasis, RDS/RBDS standard, signal threshold, and soft mute.
Post-enable setup configures raw and processed RDS masks, low-power state, and
AF jump.

For a normal-power startup, post-enable setup deliberately writes low power and
then normal power before reapplying processed RDS configuration. Reference
Helium initializes its cached power mode to normal and sends the asynchronous
signal, RDS-sync, and stereo event mask only when that cached value changes. A
direct initial normal request is therefore a no-op and leaves only tune-status
snapshots. Device testing confirmed that one low-to-normal transition enables
subsequent stereo-to-mono events when the headphone antenna is disconnected.
This workaround is best-effort: both writes are attempted, but failure does not
abort receiver enable because tuning and synchronous status snapshots still
work without the asynchronous event mask.

Disable writes receiver state off, then disables Slimbus. It does not wait for
`disabled_cb`. The callback clears enabled/mode state and sends the JSON
`disabled` event. The library is not unloaded during normal shutdown.

HAL shutdown waits up to 2000 ms for `disabled_cb`, including when an earlier
`disable` or enable rollback already requested OFF. Runtime state tracks cleanup
separately from enabled state: cleanup is required as soon as enable starts and
only the disabled callback confirms it. A pending OFF is not sent again; an OFF
that failed to submit can be retried. The adapter delegates shutdown to this
runtime state, including enable without an explicit `init`. Missing callbacks
produce a timeout log, after which process exit continues. EOF and TERM/HUP use
the same shutdown wait; only legacy retains the fixed EOF/signal settle delay.

After explicit backend cleanup and the shutdown response (or the callback wait
on EOF/signal), `main()` uses `_exit()` for the HAL backend. On Poco X3 Pro with
crDroid 11.12, normal libc exit runs the system `libfm-hci.so` global
`fm_hci_t` destructor, whose joinable `std::thread` causes `std::terminate()`
even after FM OFF and the RX worker's exit. Bypassing static destructors avoids
this vendor crash; it does not replace receiver cleanup. Protocol messages use
direct writes, and stdout/stderr are flushed before `_exit()`.
The reference `fm_hci_close()` in the sibling
`rfm-radio-useful-repos/android_vendor_qcom_opensource_fm-commonsys/fm_hci/fm_hci.cpp`
joins TX but leaves RX joinable; Helium frees its receiver structures before
calling `disabled_cb`. Waiting for that callback does not fix the RX destructor.

### Tune, Jump, and Seek

HCI sends TUNE_STATION and keeps the latest request separate from confirmed
frequency. Jump uses configured spacing and wraps at region limits. Ordinary
seek pairs SEARCH_COMPLETE and TUNE_STATUS in either order. Explicit tunes
and real frequency changes reset station-specific fields. Idle refreshes at
the same confirmed frequency keep RDS and update reception metrics.

On HCI and Iris, same-frequency PI changes are guarded by `SameFreqPiGuard`:
an initial nonzero PI is accepted immediately, `pi == 0` is accepted without
resetting or confirming a candidate, a single differing nonzero PS/RT packet is
quarantined before mutating metadata or sync-loss state, and a second
consecutive matching differing nonzero PS/RT packet confirms the station change
and emits one `station_metadata_reset()` (clearing AF and RT+). Auxiliary
packets (RT+, ECC, AF, raw RDS) drop mismatched nonzero PIs against the trusted
PI without advancing the guard; RTC6226 keeps its existing PI behavior. An
explicit lock loss has a 10 s grace period checked by normal polling. Lock
recovery or fresh accepted PS/RT cancels expiry. HCI also checks the polled
sync flag. Vendor RT+ offsets can outlive the text that supplied them. An
invalid replacement item range clears that field while awaiting more text. A
valid range alone cannot establish which message was intended.

### Full Search

HCI tunes to the upper band edge and waits for confirmation before scanning
upward. It collects up to 64 unique frequencies and cancels on wrap or capacity.
A terminal event publishes the sorted result, including an empty list.
Metric polling fails stalled scans after 60 s without progress and checks
missing replacement Command Status against the scan setup timeout.

CANCEL_SEARCH acknowledgment is separate from completion. Before a new
search, drain the cancellation tail (`CancelKind::Scan` waits for
`SEARCH_COMPLETE` plus the matching `02`/`04` restore pair; `CancelKind::Seek`
completes on `SEARCH_COMPLETE` plus `02` because strong restored stations on
Helium do not emit `04`; `CancelKind::LateSeekTune` absorbs one late tune
within 500 ms when seek already saw `SEARCH_COMPLETE`), bounded by the setup
timeout. Completing a drain while idle updates `confirmed`/`current` and
publishes coherently to prevent native/UI split-brain. An explicit tune
supersedes the drain without flashing the scan-edge frequency. After observing
successful SEARCH_STATIONS status (`search_status_seen`), gate replacement
events with per-operation `awaiting_search_status` (cleared on cancel, transmit
failure, error `CMD_STATUS`, timeout, and `disable`/`enable`). Events after
acceptance have no operation identifier and can still be ambiguous.

### RMSSI and SINR

The app-facing signal indicator uses RMSSI only. HAL requests
`kV4l2CtrlIrisRmssi` (`0x00980934`) and receives the signed low byte through
`fm_get_station_param_cb`. `HeliumRmssiState` keeps the pending request, request
frequency, pause state, and timeout-log state together so late callbacks from a
previous frequency are not published for the current station.

RMSSI remains paused from the start of enable until `tune_cb`, and from the
start of disable through `disabled_cb`. The vendor callbacks are authoritative
for `HeliumRuntimeState::enabled`; a failed disable only resumes RMSSI when that state
still reports the receiver as enabled.

`tune_cb` requests one immediate RMSSI refresh after publishing the new
frequency. The two-second command-loop polling remains the periodic fallback.
If an older request is still pending, the immediate refresh is skipped and the
normal pending-request guard prevents overlap.

Qualcomm drivers also expose SINR through `kV4l2CtrlIrisSinr`
(`V4L2_PRIVATE_BASE + 0x2c`) and HCI `GET_STATION_PARAM` / `TUNE_STATUS`.
Qualcomm HCI publishes both SINR and RMSSI from the single HCI response packet
(zero extra commands); Qualcomm V4L2 polls SINR alone (one ioctl) during normal
2 s polling and adds the RMSSI ioctl only while `extended_signal_info 1` is
active (350 ms live polling while the Signal Inspector sheet is open), falling
back cleanly to RMSSI-only (with `MetricPatch::Clear` / `"sinr": null`) if SINR
is unsupported or fails. Busy, scan-active, or settle-window skipped requests do
not change capability or emit metric clears. Repeated or already-absent metric
clears are deduplicated at JSON serialization time in `protocol/json.rs`, where
cleared fields normalize back to `MetricPatch::Absent`.

### HAL RDS and Audio

Callbacks handle PS, RT, PI, PTY, AF, RT+, ECC, stereo, and RDS synchronization.
App-facing state includes PS, RT, PI, PTY, TP, AF, stereo, country decoded
from ECC plus the PI country nibble, and RT+ fields (sliced against raw RT).

**Traffic flags in the Qualcomm callbacks.** In the incoming HCI Program
Service event, payload bytes 3, 4 and 5 are separate fields for TP
(`ta_prg_code_type`), TA (`ta_ann_code_flag`) and legacy M/S
(`ms_switch_code_flag`). When building the PS callback, Helium copies the
name, PTY and PI, writes zero to byte 4 and drops those three flags. The Poco
X3 Pro binary also writes zero at that offset. In the RT callback the same
offset holds the RadioText A/B toggle. Exposing TA or M/S from the PS event
would require forwarding the corresponding HCI field through the HAL.
[Cherokee PS fields](https://github.com/Sushrut1101/android_vendor_qcom_proprietary/blob/39c82425849dc674f9e65a45fa3df3065f527652/fm/fmtest/fmconfig_cherokee.h#L241-L250) · [Helium PS and RT event layouts](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L595-L612) · [PS and RT callbacks](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L668-L725)

**ECC callback.** Qualcomm's Cherokee test tool names HCI byte 3
`prgm_code_flag` in both the ECC and RT+ tag events. The HAL copies it to
callback byte 4. The example below is from 89.7 MHz on the Poco X3 Pro.
[ECC event layout](https://github.com/Sushrut1101/android_vendor_qcom_proprietary/blob/39c82425849dc674f9e65a45fa3df3065f527652/fm/fmtest/fmconfig_cherokee.h#L288-L298) · [RT+ tag event layout](https://github.com/Sushrut1101/android_vendor_qcom_proprietary/blob/39c82425849dc674f9e65a45fa3df3065f527652/fm/fmtest/fmconfig_cherokee.h#L318-L326) · [ECC callback implementation](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L851-L858)

| Callback offset | Bytes (hex) | Interpretation |
| --- | --- | --- |
| 0 | `0C` | Total length, 12 bytes |
| 1 | `09` | Programme Type (PTY) |
| 2–3 | `72 51` | Programme Identification (PI), big-endian |
| 4 | `01` | Bit 0 carries TP. The log label `ta_tp` prints the whole byte. Only the TP bit has been verified. |
| 5 | `00` | Radio paging codes |
| 6 | `00` | Linkage actuator |
| 7 | `00` | Group 1A variant selector |
| 8–9 | `07 E0` | Paging and Extended Country Code, respectively |
| 10–11 | `00 00` | Programme Item Number (block D), zero in all four station captures |

Helium publishes TP immediately from a full ECC packet, independently of PS
and the variant selector. PS continues to supply the displayed PI. In the
captures at 87.5 and 88.4 MHz, ECC arrived first. Helium decodes the country
when byte 7 (variant) is zero, independently of byte 5 (radio paging codes).
An earlier decoder included the TP flag in the variant check (issue #102).

All four stations in the Poco TP comparison carried variant 0 with ECC `E0`.
At 89.7 MHz, the first PI nibble `7` and ECC `E0` identify Russia and form
the global country code `7E0`. A separate capture at 90.6 MHz in St. Petersburg
carried paging codes 5, variant 0, PI `7850` and ECC `E2`. Its transmitted
country code decodes to `TN` (Tunisia). RadioDNS uses the global country code
together with PI and frequency for FM service lookup. Historical group 1A
could also carry a language code in variant 3
and a Programme Item Number in block D. IEC removed both in 2018.
[ETSI TS 103 270 §5.1.1 and Annex A](https://www.etsi.org/deliver/etsi_ts/103200_103299/103270/01.04.01_60/ts_103270v010401p.pdf) · [IEC 62106-2:2018, foreword](https://cdn.standards.iteh.ai/samples/100536/d004439245b641bb8ea531c79f935701/IEC-62106-2-2018.pdf)

The `rds_avail_status_cb` boolean is a decoder sync/lock snapshot, not a gate
for processed RDS data. A tune-status callback commonly reports `rds_sync=0`
before separate PS or RT events arrive, sometimes without a later sync-true
callback. Both backends therefore log this state as `rds_sync` and continue to
accept valid RDS payloads regardless of the latest value. Station metadata is
cleared on tune/seek context changes, not on transient sync loss.

PS/RT/AF/search callback signatures do not provide explicit buffer lengths.
Parsers use count/length fields inside payloads and must trust vendor memory.
ABI or payload incompatibility can therefore cause out-of-bounds reads.

Audio-related native behavior includes mono/stereo mode, soft mute during
configuration, and Slimbus control. `NativeTunerController.refreshAudioRoute()`
toggles Slimbus off then on for `hci_qcom` devices. Native code does not
configure the wider Android AudioPolicy/AudioManager route.

## Qualcomm V4L2 & Richwave RTC6226 Backend (`v4l2_qcom` / `v4l2_rtc6226`)

### Initialization and Open

`fm_command_open()` performs vendor-specific Android setup before opening the
device:

```text
pre-clear hw.fm.init=0
set hw.fm.mode=normal
set hw.fm.version=0
start fm_dl service
optionally insmod radio-iris-transport.ko
poll hw.fm.init for readiness
on timeout in kFirmwareThenDirect: log and fall back to direct mode
wait for vendor stabilization
open /dev/radio0 with O_RDWR | O_NONBLOCK
wait again before use
```

Bootstrap mode selection is pure (`select_v4l2_bootstrap_mode()`):
- `V4l2BootstrapMode::kDirect`: selected when both `init.svc.fm_dl` and an
  executable `fm_qsoc_patches` are absent.
- `V4l2BootstrapMode::kFirmwareThenDirect` (selected when `fm_dl` or
  `fm_qsoc_patches` is present): pre-clears `hw.fm.init=0` before starting
  `fm_dl` so a stale `1` cannot fake readiness. If `hw.fm.init` times out in
  `command_open()` or `fm_qsoc_patches` fails during `command_setup_receiver()`,
  the backend logs `mode=firmware_failed reason=...`, latches direct transport
  (`direct_v4l2_transport_ = true`) within the same `V4l2QcomBackend` instance,
  and continues via the direct no-firmware sequence (`hw.fm.init=1`, 200 ms
  settle, event thread before `STATE=RX`, and bounded `RADIO_READY` wait). This
  is an intra-backend transport fallback and does not cross into `HciQcomBackend`.

On the legacy firmware path (`direct_v4l2_transport_ == false`), after
`STATE=RX`, `setup_receiver()` issues a non-fatal `VIDIOC_G_TUNER` probe, configures mute,
emphasis, spacing, and antenna, starts the event thread, and performs a bounded
(1 s) non-fatal wait for `TAVARUA_EVT_RADIO_READY` before returning.

`command_open()` polls `hw.fm.init` up to 6 s (`600 × 10 ms`, plus 500 ms and
700 ms settle sleeps and 300 ms `make_ok()` = 7.5 s total, fitting within
Java's 10 s `init` timeout). Once a firmware timeout or `fm_qsoc_patches`
failure latches `firmware_bootstrap_failed_`, subsequent `command_open()` calls
(such as re-enable after `disable()`, where Java's `enable` timeout is 5 s)
skip the `fm_dl` wait and enter direct mode immediately; direct `RADIO_READY`
is bounded to 3 s (`300 × 10 ms`) so `enable` plus `make_ok()` (300 ms) fits
within the 5 s `enable` budget.

The downloader present on Xiaomi Mi A1 keeps it on the firmware path. Xiaomi
Redmi 4A Android 10 uses the direct path. Devices with broken/inert `fm_dl`
definitions (such as Redmi 4 Prime / `markw` on MIUI 10) fall back to the direct
path automatically.

### Enable and Required Ordering

The adapter enable sequence is deliberately ordered:

```text
prepare receiver with emphasis, spacing, and antenna
configure RDS/RBDS
set region band
set stereo/mono
set AF behavior
tune initial frequency
unmute
reconcile Iris soft mute
```

Iris writes both band limits and requested audmode on each S_TUNER. Stereo
events report reception only. If the region control fails after S_TUNER, try
to restore the previous range. After hard unmute, compare cached Soft Mute
with intent. If readback is unavailable, apply the startup request or recover
OFF after scan/spectrum. RTC6226 keeps its pre-tune write.

RDS setup must occur before band setup. Existing code records that the driver
rejects `RDS_ON` if band is configured first. Preserve this ordering unless
verified on target hardware.

Prepare queries V4L2 capabilities, updates Android FM properties, optionally
runs Qualcomm patch download/setup, enables RX, mutes, applies basic controls,
and creates the event thread.

### Driver Operations

The low-level layer uses:

| Operation | API |
| --- | --- |
| Private controls | `VIDIOC_S_CTRL` |
| Band | `VIDIOC_S_TUNER` |
| Tune/get frequency | `VIDIOC_S_FREQUENCY` / `VIDIOC_G_FREQUENCY` |
| RMSSI | `VIDIOC_G_TUNER.signal` |
| Stereo mode | `VIDIOC_S_TUNER.audmode` |
| Seek/search | `VIDIOC_S_HW_FREQ_SEEK` |
| RDS and event buffers | `VIDIOC_DQBUF` |

Frequency conversion uses V4L2 units of 62.5 Hz.

`TAVARUA_EVT_TUNE_SUCC` publishes the new frequency and immediately reads one
RMSSI sample. Sequential full scans skip this one-shot while their scan state
is busy; the native two-second polling supplies the next sample after scan
completion. Both the tune event and periodic adapter path use
`fm_command_publish_rmssi()` so decoding and state-patch behavior stay shared.
After a runtime tune or jump, the adapter pauses RMSSI sampling for a fixed
750 ms settle window (`kMetricSettleMs` in `v4l2_qcom_backend.cpp`) so the
metric can stabilize on the new frequency.

### Event Thread and Concurrency

An event thread dequeues the Qualcomm Tavarua event buffer and interprets each
byte as an event ID. It handles radio ready/disabled, tune/seek, scan progress,
PS/RT/raw RDS, stereo/mono, station lists, AF, ODA, RT+, and ERT.

On `RADIO_DISABLED`, the event thread resets scan/mute/enabled/RDS state, closes
the radio file descriptor via `V4l2Handle::close_device()` (which atomically
exchanges `fd_radio` with `-1` so each descriptor is closed at most once), emits
a single `disabled` event (`disabled_notified` atomic guard), and exits.

During normal operation (`thread_running == true`), `event_thread_loop()` retries
`EINTR`, backs off (`10 ms`) on `EAGAIN`/`EWOULDBLOCK` and `Ok(0)` empty reads,
and on fatal read errors (such as `EIO`/`ENODEV`) resets pending seek/scan,
unmutes any active muted scan, marks `enabled`/`power_on_completed` false, wakes
any spectrum waiter, closes the descriptor, emits `search_failed` (if a scan was
in progress) and a single `disabled` event, allowing a clean subsequent
`enable()`.

On RTC6226, `open_device()` clears `O_NONBLOCK` once on `/dev/radio0` before
starting the event reader (preserving other fd flags and failing closed if
`fcntl` fails) because the RTC6226 driver rejects `VIDIOC_S_HW_FREQ_SEEK` with
`-EWOULDBLOCK` on a nonblocking descriptor. RTC6226 also skips no-op `ANTENNA`
and `AF_JUMP` controls and Qualcomm ODA `RDS_GROUP_MASK`/`RDS_DATA_BUFFER`
writes (while keeping explicit `RDS_ON`), prefers `VIDIOC_DQBUF` (including
FIFO 0 search lists) before latching `read()` fallback on `ENOTTY` with a
256-byte staging buffer, logs a diagnostic `G_TUNER` range readback after
`apply_band()`, and validates AF lists against tuned frequency, trusted LE PI,
and current region bounds (publishing valid empty `count == 0` lists to clear
while ignoring malformed or stale payloads).

Legacy fields such as `fm_storage` and RT+ tags are shared between the command
thread and event thread without a mutex. Any lifecycle or concurrency change
must account for these shared fields rather than assuming this layer is fully
synchronized.

If `enable()` is called while the receiver is already enabled, it rejects fast
with `ERR_ALREADY_ENABLED` without disturbing the active session or event thread.
If `enable()` is called while disabled (including after a prior `disable()` or
failed enable rollback), it first calls `stop_event_thread()` to stop and join
any lingering event thread; if the previous event thread has not stopped within
the bound, `enable()` rejects with `ERR_FAILED` instead of reopening
`/dev/radio0`.

Legacy `pthread_create()` return codes are checked; on `command_setup_receiver()`
failures, `rollback_enable()`, or `command_shutdown()`, `stop_event_thread()`
clears `power_on_completed_` and `thread_running_`, interrupts any in-flight
`VIDIOC_DQBUF` (`interrupt_event_read()`, sending `SIGUSR1` registered without
`SA_RESTART`), waits within a bounded loop for the event thread to finish and
close the descriptor, and joins it only after exit is confirmed.

### Tune, Jump, Seek, and Search

Legacy tune writes `VIDIOC_S_FREQUENCY`.

Legacy `jump` reads the current frequency, applies one spacing step and submits
the result to `VIDIOC_S_FREQUENCY`, leaving band-edge handling to the driver.
Its numeric reply contains the accepted target in kHz. An immediate read
after the write can still return the previous station. The event thread reads
the tuned frequency on `TAVARUA_EVT_TUNE_SUCC` and publishes it to Android.

Legacy seek uses V4L2 hardware seek with mode `SEEK` and dwell value 7. On
verified legacy hardware, the seek-complete event arrives while
`VIDIOC_G_FREQUENCY` still returns the starting frequency. It is diagnostic
only; the subsequent tune event carries the final frequency and emits the
authoritative state patch.

Legacy full search uses ordinary `SCAN` mode so it is not limited to the 20
stations available from Qualcomm's `SCAN_FOR_STRONG` list payload. Native first
tunes to the current region's upper bound and requests an upward wrapping scan.
Iris wraps to the lower edge first. The RTC6226 driver starts its own upward
scan and checks the lower edge on the final wrap. Normally `TUNE_SUCC` records
a pending frequency and `SCAN_NEXT` confirms and collects it.

In [rtc6226_scan](https://android.googlesource.com/kernel/msm/+/213a98609ee3f7fbeebec7abf2bd7f20c55767a3/drivers/media/radio/rtc6226/radio-rtc6226-common.c#386)
a hit on the final wrap queues `TUNE_SUCC` and exits the loop before `SCAN_NEXT`.
At `SEEK_COMPLETE`, RTC6226 also collects a pending tune matching the region's
lower edge (87.5 or 76 MHz) during a non-cancelled scan. This uses the frequency
read at `TUNE_SUCC` because the driver restores the start frequency before
completion. The collector sorts and emits the result as `search_done`.
At most 64 unique stations are
retained to keep the event bounded and compact. Normal completion emits an
empty list when no stations were found. Device testing of
ordinary legacy scan returned 42 stations, confirming that this path exceeds
the former 20-station list limit.

The collector has explicit seek-starting, seeking, scanning, and cancelling
states (plus a pending-tune flag for direct `setfreq`/`jump` requests) protected
by `state_lock_`. This prevents an ordinary seek callback from completing an
active full scan and prevents a delayed `TUNE_SUCC` from a preceding `setfreq`
from consuming a newly registered seek and emitting a premature `seek_done`
before the hardware seek finishes. Tune, jump, region, spacing, low-power, and
overlapping search commands are rejected while a search operation is unresolved. Cancelled scans consume
their terminal `SEEK_COMPLETE` without sending a result, and disable abandons
the operation immediately. The old `NEW_SRCH_LIST` payload is still drained and
logged if received, but no longer completes application full search.
Frequencies retain their native kHz precision.

### Legacy RDS and Disable

Legacy configures processed RDS/RBDS groups, raw group masks, data buffers, and
PS-all behavior. PS, RT, PI, PTY, AF, and RT+ fields (sliced against raw RT)
are forwarded to the client. ERT is logged for diagnostics.

Verified `qcom_v4l2` IRIS kernel interfaces (tested on both `msm8953` Mi A1 and
Redmi 4A) do not expose ECC to userspace. The HCI dispatcher drops
`HCI_EV_EXT_COUNTRY_CODE` (`0x17`), and `TAVARUA_EVT_NEW_RAW_RDS` does not fire
even when group 1A (`0x04`) or 0A (`0x01`) is enabled in
`kV4l2CtrlRdsGroupMask` — raw RDS groups are consumed inside the driver for
ODA/RT+/ERT and are not written to the allocated raw-RDS FIFO. Consequently the
Qualcomm V4L2 backend cannot emit a reliable `country` without a kernel change.
The country nibble in PI alone is ambiguous across ECC regions and must not be
used as a substitute.

ODA events adjust the raw RDS group mask so the driver includes the detected
carrier. ODA and the following RT+ event are unrelated to ECC; ODA discovery
uses group 3A, while ECC would come from group 1A or the dropped HCI event.

Disable writes receiver state off and stops `fm_dl`, then returns before the
hardware disabled event. The event thread closes the descriptor later. This
asynchronous ownership is important during rollback and process termination.

## Shared RDS and JSON Behavior

`rds_parser.cpp` centralizes payload interpretation used by both backends where
possible. It parses and sanitizes PS/RT, decodes HAL AF payloads, and converts
vendor station lists.

PS/RT text is delivered by both backends as raw EBU Latin G0 bytes
(EN 50067:1998 / IEC 62106 Annex E). `parse_rds_text_payload()` converts them
to UTF-8 through `kEbuLatinG0CodePoints` — a 256-entry Unicode code-point
table (mirrored from redsea) with a runtime UTF-8 encoder:
0x80–0xFF are accented/special characters, 0x24/0x5E/0x60/0x7E are remapped
(`¤`, `―`, `‖`, `¯`), and 0x00–0x1F are mapped as low-byte aliases of
0x80–0x9F (high-bit-stripped encoders), except 0x0D which keeps its RT
terminator meaning. The conversion runs AFTER the raw-byte post-processing
(`\r` truncation and trailing padding trim: NUL for both PS and RT, spaces and
0xff vendor padding for RT only) because 0xff is vendor padding
that would otherwise look like a UTF-8 lead byte. `RdsTextPayload::text` is
UTF-8 with `text_len` in UTF-8 bytes; `raw_text` keeps the pre-conversion
bytes because RT+ tag start/length indices refer to raw EBU Latin G0 byte offsets.
Slicing MUST be performed in C++ on `raw_text` before UTF-8 conversion because
EBU Latin G0 byte indices do not align with UTF-8 / Java UTF-16 character indices
when non-ASCII characters or low-byte aliases are present. All three backends
use `RtPlusContext` to merge decoded values by content type. Each received group
contributes up to two tags. Fields 1–53 and 56–63 have displayable values.
The type assignments follow [ETSI TS 102 980, Annex A](https://www.etsi.org/deliver/etsi_ts/102900_102999/102980/02.01.02_60/ts_102980v020102p.pdf#page=19).
The JSON writer uses `get_rds_rt_plus_content_type_name()` for each changed field,
for example `"ITEM.TITLE":"Song"`, `"ITEM.ARTIST":"Artist"` or `"INFO.WEATHER":"Rain"`.
An empty string deletes a field. A station reset clears every published value.
Offsets waiting for the first complete RT are resolved on its arrival. S610
uses the raw item toggle and running bits for the lifetime of item fields.
On a changed RadioText the Qualcomm paths re-evaluate the most recent item offsets. Station information
can span several texts on all three backends.
The Exynos worker reads three-byte blocks and passes the data word, block
type and error bits to `S610RdsDecoder::process_block()`. The decoder assembles
groups and updates its context when it completes a RadioText or receives an
ODA tag pair. When station metadata changes, it returns a patch whose
strings refer to decoder storage. The worker checks the tuning generation,
decodes the block and publishes the patch under the same RDS mutex used for reset.
Each backend clears its context on its existing station reset path and handles
vendor-specific payload validation before updating the tags.

The Java receiver trims PS/RT and replaces newlines with spaces. It rejects
non-positive frequency and negative PTY/array entries.

`RadioStateJsonCache` limits AF output to 50 frequencies. Each protocol message
must remain a single valid JSON line. Any protocol extension must be
implemented in all of these places:

1. Native patch structure in `fmbin-rs/src/protocol/state.rs`.
2. Native serialization/cache in `fmbin-rs/src/protocol/json.rs`.
3. Backend event construction.
4. Java parsing in `NativeEventParser` and state representation.
5. Rust host tests for JSON and parsers.

## Error Handling and Logging

Native logs go to stderr and are forwarded to logcat under `fmbin` (Java bridge
logs use `rfm/native`). Stdout must contain protocol JSON only.

For live RDS flag diagnostics, tune the same station on each receiver and capture
`adb logcat -v time -s fmbin:D rfm/native:D`. S610 logs `flags pi=… group=… B=…` after
PI confirmation, on the first observation and when values change. Bit 10 of
block B carries TP. Groups 0A, 0B and 15B also log TA (bit 4) and legacy M/S
(bit 3, 1 for music, 0 for speech). Other groups log TP alone. Qualcomm PS/RT
lines include the five raw vendor header bytes in `header=[…]`.

For an announcement on the tuned programme, the relevant combination is
`TP=1 TA=1`. With `TP=0 TA=1` the service signals traffic information on a
linked network through EON. Group 14B likewise carries TA for a referenced
programme. IEC 62106-2:2021 also defines a TA bit in group 15A (Long PS).
[IEC 62106-2:2021 §§6.7–6.9 and 7.6.3](https://webstore.iec.ch/en/publication/66725)

| Receiver | RadioText A/B | TP | TA | Legacy M/S |
| --- | --- | --- | --- | --- |
| Galaxy A51, Exynos S610 | Group 2 block B, bit 4, used during RT assembly | Both values observed | Decoded, only 0 observed | Both values observed |
| Poco X3 Pro, Helium | RT callback byte `[4]` | ECC byte `[4]`, bit 0 matched four stations | Dropped from PS callback | Dropped from PS callback |
| Redmi 4A, V4L2 Qualcomm | RT buffer byte `[4]`, both values observed | Unavailable through tested interfaces | Unavailable through tested interfaces | Unavailable through tested interfaces |
| Mi A1, V4L2 Qualcomm | RT buffer byte `[4]`, both values observed | Unavailable through tested interfaces | Unavailable through tested interfaces | Unavailable through tested interfaces |

The published Mi A1 driver copies the incoming `txt_ab_flag` into RT byte
`[4]` and writes zero to PS byte `[4]`, omitting the traffic and M/S fields
of the incoming PS event. The installed Mi A1 framework's `getRTInfo()`
extracts the text starting at offset 5. The Poco's installed `fm_helium.so`
also copies the incoming RadioText A/B byte into RT callback byte `[4]`.
[Xiaomi driver](https://github.com/MiCode/Xiaomi_Kernel_OpenSource/blob/tissot-n-oss/drivers/media/radio/radio-iris.c#L2900) · [FM event layout](https://github.com/MiCode/Xiaomi_Kernel_OpenSource/blob/tissot-n-oss/include/uapi/media/radio-iris.h#L461)

Broadcasters toggle A/B when starting a new RT message. On 89.7 MHz the
Redmi reported 0 for the station phone number and 1 for its web address.
The last SINR sample before both RT updates was 25. On the Mi A1 one update
already carried the new A/B value alongside the end of the previous text.
Treat the toggle as a message boundary hint when consuming processed RT.
[IEC 62106-2 §6.3](https://webstore.iec.ch/en/publication/66725)

On the Poco X3 Pro, ECC callback byte `[4]` matched TP measured on the Galaxy
A51 at the same PI. It was `0x01` on 89.7 and 105.3 MHz and `0x00` on 87.5
and 88.4 MHz. All four RT+ tag callbacks at 93.3 MHz carried `0x01` at
`[4]` for PI `7756`, which the Galaxy A51 received with TP=1 and TA=0.
RT callback byte `[4]` took both values on 89.7 MHz while TP stayed set.

Helium reads `item_toggle` from RT+ callback byte 6 and `item_running` from
byte 7. One packet on 93.3 MHz contained `00 01` at those offsets and now
logs `toggle=0 running=1`. [RT+ tag fields](https://github.com/Sushrut1101/android_vendor_qcom_proprietary/blob/39c82425849dc674f9e65a45fa3df3065f527652/fm/fmtest/fmconfig_cherokee.h#L318-L326) · [HAL buffer copy](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L829-L837)

On the Redmi 4A (`radio-iris`), PS byte `[4]` was zero on 88.4 MHz (TP=0
on the A51) and on 89.7 and 93.3 MHz (TP=1). RT byte `[4]` took both
values on 89.7 MHz. With raw groups 0A, 0B, 1A and 3A enabled (mask
`0x47`), the driver delivered processed PS/RT but no `NEW_RAW_RDS` event.
Directly dequeuing the private raw buffer returned zero bytes on all three
stations. The device reported `device_caps=0x00250000` (RDS capture and
read/write capability bits clear), and a nonblocking `read()` on the tuned
radio descriptor returned `EINVAL`. `VIDIOC_QUERYCTRL`, `VIDIOC_G_CTRL` and `VIDIOC_G_EXT_CTRLS`
returned `EINVAL` for the standard FM RX controls for TP, TA and M/S.

The Mi A1 (`radio-iris`, Android 7.1.2, kernel 3.18.31) also returned zero
in PS byte `[4]` on 88.0 and 88.4 MHz (TP=0) and on 89.7, 93.3 and
105.3 MHz (TP=1), with matching PI on the A51. RT byte `[4]` took both
values on 89.7 MHz. With the same `0x47` mask, the private raw buffer
returned zero bytes and no raw group event arrived. The standard TP, TA and
M/S control queries and reads, as well as `read()` on the tuned device,
returned `EINVAL`.

Shared server logs use `srv/<scope>`, `drv/<scope>`, and `audio/<scope>`.
Backend logs use `hci/<scope>`, `qcv4l2/<scope>`, `rtc6226/<scope>`, or
`exynos/<scope>` and pad the scope to seven characters (`Logger` in `src/log.rs`).

All backends share the same log shape:

```text
<backend>/<scope>: <operation> key=value...
```

Common formatting rules:

- PTY is a decimal program-type number: `pty=%d`.
- PI is a four-digit hexadecimal identifier without a prefix: `pi=%04x`.
- Frequencies and band limits use explicit kHz field names such as
  `frequency_khz`, `lower_khz`, `upper_khz`, and `frequencies_khz`.
- Vendor spacing enums use `spacing_vendor`; 50/100/200 kHz values use
  `spacing_khz`.
- Booleans use `0` or `1`; callback result codes retain the name `status`.
- Control IDs, masks, flags, and raw bytes remain hexadecimal.
- Common asynchronous state logs use the `event` scope. Backend-specific API
  diagnostics remain under `v4l2`, `vendor`, `metric`, or `snap`.

Do not force identical messages for operations with different semantics, such
as legacy station-list search versus HAL sequential scan, or the different
legacy/HAL RT+, ERT, ODA, and ECC payloads.

HAL stores a human-readable `last_error`. Legacy generally maps failures to
fixed public error strings. Legacy control failures often log only a generic
error rather than preserving `errno` details.

HAL configuration uses cumulative `ok &= vendor_set(...)`, so setup continues
after an individual failure. Later successful controls and diagnostic reads can
overwrite the original `last_error`; callers may receive only `ERR_FAILED`.

The HCI field `stereo_requested` records intent before transmission. An enabled
receiver sends the command even on a repeated request, so a failed attempt
can be retried. Only the command completion establishes acceptance.

## Tests and Verification Boundaries

Host-side Rust tests and Clippy run via `make test-native`
(`cd fmbin-rs && cargo test --locked && cargo clippy --locked --all-targets -- -D warnings`,
plus `cargo fmt --check` enforced in CI). Current host tests cover:

- PS, RT, AF, ECC, RT+, and station-list parsing (`tests/rds_and_rt_plus.rs`)
- shared 4-block raw RDS group decoding (CT 4A, PTYN 10A, TP/TA/MS, EBU Latin)
- JSON serialization and state-cache deduplication (`tests/core_and_protocol.rs`)
- standard-I/O request-frame parsing, command router, and subprocess protocol tests (`tests/stdio_subprocess.rs`)
- strict startup configuration parsing, region profiles, frequency clamping, RMSSI decoding, and periodic deadline math
- `hci_qcom` lifecycle, antenna fallback, shutdown timeout, SINR/RMSSI metrics, PS/RT/ECC/RT+, validated raw 4A/10A RDS, rejected tune rollback, single-seek watchdog, and scan wrap (`src/backend/hci_qcom/tests.rs`)
- `v4l2_qcom` and `v4l2_rtc6226` bootstrap classification, lifecycle transitions, RTC6226 `read()` RDS transport, and scan state (`src/backend/v4l2_qcom/tests.rs`)
- `v4l2_exynos` controls, S610 raw RDS decoding, and top-of-band scan handling (`src/backend/v4l2_exynos/tests.rs`)
- backend detection allowlist/fallback matrix (`src/backend/factory.rs`)

Current host tests do not cover:

- `dlopen` and real vendor `libfm-hci.so` / kernel ioctl ABI compatibility
- hardware audio routing, vendor control ordering, or radio RF behavior on real devices

After parser, config, region, or JSON changes, run:

```sh
make test-native
```

After native runtime changes, also run when an Android NDK is available:

```sh
make build-native
```

After bridge, packaging, or protocol changes, run:

```sh
make build-debug
```

Hardware-sensitive changes still require testing on representative legacy and
HAL Qualcomm devices. A successful host test and cross-build cannot validate
vendor control ordering, callback ABI, audio routing, or radio behavior.

## Known Risks and Design Traps

Use this list as a pre-change checklist:

| Risk | Why it matters |
| --- | --- |
| HAL vendor calls under state mutex | Synchronous callbacks can deadlock |
| Reconstructed `fm_helium.so` ABI | Device variants can corrupt callback dispatch |
| Legacy globals without synchronization | Command/event races can close or reuse the fd |
| No legacy-to-HAL fallback | Mere existence of `/dev/radio0` fixes selection |
| Detection path differs from `dlopen` path | HAL detection can pass while loading fails |
| Weak runtime argument parsing | Invalid input silently becomes zero |
| Sequential scans have no timeout | HAL or legacy search can remain active if terminal events are lost |
| Two HAL search completion paths | Duplicate/conflicting station lists are possible |
| Stdout shared by callback threads | All protocol writes must remain serialized and newline framed |
| Standard-output backpressure | A stalled Java reader can block a native callback writer |
| Legacy jump lacks band wrap | Out-of-band tune can be requested |
| Asynchronous vendor disable | HAL waits for disabled_cb with a timeout; legacy uses a settle delay, and both still need device verification |

## Safe Change Guidance

- Preserve the common `Backend` contract unless Android and both adapters are
  updated together.
- Preserve legacy RDS-before-band and tune-before-unmute ordering.
- Avoid holding the HAL state mutex across vendor calls unless synchronous
  callback behavior is proven safe.
- Do not assume HAL and legacy frequency/search semantics are identical.
- Keep stdout protocol-only and ensure every message is valid single-line JSON.
- Keep callbacks lightweight and make lock ownership explicit.
- Do not add compatibility behavior without a concrete target-device need.
- Add host tests for pure parsing, serialization, configuration, and state
  transitions whenever those can be isolated from hardware.
- For device failures, collect `fmbin` and `rfm/*` logs and identify backend kind before
  changing shared code.

## Documentation Caveats

Agent-facing documentation layers:

- `fmbin-rs/AGENTS.md` — dense auto-loaded summary for routine work in
  `fmbin-rs/`.
- this document — full specification for deep protocol or vendor rework.
- `app/AGENTS.md` and `app/ARCHITECTURE.md` — the Android side,
  including the bridge classes above.
- `fmbin-rs/README.md` is a shorter human-oriented overview; treat the command
  tables here as canonical when they disagree.

Use source code and this document for current navigation. Update this document
when architecture, protocol, lifecycle, or known invariants change.
