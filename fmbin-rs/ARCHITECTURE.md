# Native FM Backend (`fmbin`): Hardware & Protocol Specification

> **Implementation note:** `fmbin` is implemented in Rust under `fmbin-rs/`
> (the legacy C++ `native/` directory has been removed). See
> [`fmbin-rs/AGENTS.md`](AGENTS.md) for the live Rust module layout, `unsafe`
> boundaries, and current test/build commands. This document preserves the deep
> hardware, vendor driver, and protocol reverse-engineering reference (some
> historical file/class names below reflect the original C++ structure).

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

Three implementations share the `Backend` interface.

| Backend | Selection condition | Hardware interface |
| --- | --- | --- |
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
  -> ctl_server.cpp request framing -> command_router.cpp dispatch
  -> Backend interface
  -> v4l2_qcom, v4l2_rtc6226, v4l2_exynos or hci_qcom
  -> asynchronous hardware event/callback or periodic RMSSI sample
  -> newline-delimited JSON response/event on stdout
  -> Android NativeEventParser
  -> RadioStatePatch / application event
```

## Source Map

### Shared Native Layer

| Path | Responsibility |
| --- | --- |
| `native/main.cpp` | Process entrypoint, backend lifetime and server callbacks |
| `native/command_router.cpp` | Text command parsing, backend dispatch and response timing |
| `native/backend.h` | Common C++ base interface implemented by all backends |
| `native/backend_log.h` | `Logger` writes scoped messages to stderr using the backend's prefix |
| `native/backend_factory.cpp` | Runtime detection and singleton backend creation |
| `native/backend/v4l2_base/` | Abstract V4L2 base class (`V4l2BackendBase`) |
| `native/backend/v4l2_qcom/` | Qualcomm V4L2 backend, Tavarua event processing and scan state |
| `native/backend/v4l2_exynos/` | Samsung Exynos V4L2 backend, driver controls and `S610RdsDecoder` |
| `native/backend/hci_qcom/` | Qualcomm FM HCI backend (`hci_qcom_backend.cpp`, `hci_qcom_backend.h`, `hci_qcom_protocol.h`) |
| `native/rds_group_decoder.cpp` / `.h` | Shared 4-block raw RDS group decoder (`RdsGroupDecoder`) used by `v4l2_exynos` and `hci_qcom` |
| `native/ctl_server.cpp` | Standard-I/O command loop, process-liveness handling, and asynchronous event writer |
| `native/ctl_json.cpp` | JSON serialization and state-patch deduplication |
| `native/ctl_protocol.cpp` | Strict request-ID and command-line frame parser |
| `native/startup_config.cpp` | Strict parser for the complete `enable` command |
| `native/region_profile.cpp` | Region limits and vendor mappings |
| `native/rds_parser.cpp` | Shared parsers for PS, RT, AF, and station lists |
| `native/scan_result.cpp` | Shared bounded, deduplicated, sorted sequential-scan results |
| `native/periodic_deadline.cpp` | Testable monotonic deadline arithmetic for native RMSSI polling |
| `native/rmssi.h` | Shared signed-low-byte RMSSI decoding used by all backends |
| `native/monotonic_clock.h` | Shared monotonic millisecond clock for native timing |
| `native/backend/qcom_fm_controls.h` | Qualcomm private V4L2 control identifiers |
| `native/frequency_format.h` | Frequency-list formatting used by logging/dedup |
| `native/hex_dump.h` / `.cpp` | Shared hex dump string formatting utility |
| `native/types.h` | Primitive compatibility types and booleans |

### Qualcomm Helium Layer

| Path | Responsibility |
| --- | --- |
| `native/backend/hci_qcom/hci_qcom_backend.cpp` | `HciQcomBackend` `Backend` implementation, `libfm-hci.so` transport, HCI commands/events, scan, processed + validated raw RDS |
| `native/backend/hci_qcom/hci_qcom_protocol.h` | Frozen `libfm-hci.so` C ABI (`fm_hci_init`/`transmit`/`close`), Qualcomm FM HCI opcodes, events, structs |

### Qualcomm V4L2 Layer

| Path | Responsibility |
| --- | --- |
| `native/backend/v4l2_base/v4l2_backend_base.h` | Shared V4L2 device handle, control I/O, and frequency unit conversion |
| `native/backend/v4l2_qcom/v4l2_qcom_backend.cpp` | Qualcomm V4L2 backend initialization, receiver controls, tuning and search commands |
| `native/backend/v4l2_qcom/v4l2_qcom_events.cpp` | Tavarua event IDs, event loop and shutdown, private buffer reads and RDS extraction |
| `native/backend/v4l2_qcom/v4l2_scan_state.cpp` | Testable sequential-scan collection and cancellation state |
| `native/backend/v4l2_qcom/v4l2_qcom_types.h` | Qualcomm V4L2 buffer indices, RDS group masks, receiver types and state |

### Android Bridge

| Path | Responsibility |
| --- | --- |
| `app/src/main/java/com/vlad805/fmradio/service/FMService.java` | Orchestrator: driver and audio construction, command intents, app broadcasts, notifications |
| `app/src/main/java/com/vlad805/fmradio/service/fm/IFMController.java` | Controller contract implemented by all drivers |
| `app/src/main/java/com/vlad805/fmradio/service/fm/IFMEventListener.java` | Event-listener registration contract |
| `app/src/main/java/com/vlad805/fmradio/service/fm/IFMEventPoller.java` | Poll contract; no current driver implements it (legacy of the old polled controller) |
| `app/src/main/java/com/vlad805/fmradio/service/fm/FMEventCallback.java` | Event callback surface implemented by `FMService` |
| `app/src/main/java/com/vlad805/fmradio/service/fm/communication/Request.java` | Command object with per-command timeouts (default 1000 ms) |
| `app/src/main/java/com/vlad805/fmradio/service/fm/implementation/Empty.java` | No-op driver for unsupported devices |
| `app/src/main/java/com/vlad805/fmradio/service/fm/implementation/QualcommNative.java` | Unified native controller, launch and complete startup command |
| `app/src/main/java/com/vlad805/fmradio/service/fm/implementation/AbstractQualcommNativeController.java` | Binary installation, owned process lifecycle, public controller behavior |
| `app/src/main/java/com/vlad805/fmradio/service/fm/communication/NativeProcessSession.java` | Root process session, command queue, timeouts, standard-I/O readers/writer, and exit monitoring |
| `app/src/main/java/com/vlad805/fmradio/service/fm/communication/NativeEventParser.java` | JSON event validation and dispatch |
| `app/src/main/java/com/vlad805/fmradio/service/fm/RadioStatePatch.java` | Java representation of partial radio state |

The wider app architecture (audio routing, recording, favorites, settings)
is documented in `app/ARCHITECTURE.md`.

## Build and Packaging

`native/CMakeLists.txt` uses C++20 and C11 and builds all shared, HAL, and
legacy sources into `fmbin`. The executable links `dl` for runtime HAL loading.

`native/build.sh` cross-compiles with Android NDK for:

| Android ABI | Asset name |
| --- | --- |
| `armeabi-v7a` | `app/src/main/assets/fmbin-armv7a` |
| `arm64-v8a` | `app/src/main/assets/fmbin-aarch64` |

Android builds pin NDK `29.0.14033849` and CMake `3.22.1` for both `fmbin` and
the app's JNI library. `native/build.sh` resolves those exact versions from the
Android SDK and fails when they are unavailable instead of selecting another
installed toolchain.

The minimum native platform is Android 21. Build output is staged under
`BUILD_ROOT`, defaulting to `/tmp/rfm-radio-native`. Asset binaries are ignored
by Git and must be regenerated.

Useful commands from the repository root:

```sh
make test-native
make build-native
make build-debug
```

Equivalent direct commands:

```sh
./native/build.sh
./gradlew --no-daemon :app:assembleDebug
```

Gradle invokes `native/build.sh` before application `preBuild`. The separate
`externalNativeBuild` configuration in `app/build.gradle` refers to
`app/src/main/cpp`, not this backend.

## Process and Android Lifecycle

`QualcommNative.getBinaryName()` selects `fmbin-<arch>`. The controller copies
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
       stereo=<0|1> soft_mute=<0|1> antenna=<0..255> af=<0|1>
```

`QualcommNative.shouldApplyStartupPreferences()` returns false because this
complete command applies all startup configuration atomically from the app's
point of view.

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
| `jump <direction>` | Move one configured spacing step | Numeric frequency |
| `seekhw <direction>` | Begin hardware seek | `ok` |
| `power_mode <low|other>` | Set low or normal power | `ok` |
| `set_stereo <0|1>` | Select mono/stereo mode | `ok` |
| `set_soft_mute <0|1>` | Enable or disable weak-signal attenuation | `ok` |
| `set_notch_filter <0|1|2>` | Set hardware notch filter (0=auto, 1=low, 2=high) | `ok` |
| `set_signal_threshold <very_weak\|weak\|strong\|very_strong>` | Set seek/scan sensitivity preset (Qualcomm writes `SIGNAL_TH` 0..3 and `SINR_THRESHOLD` 0/3/8/16 dB; RTC6226 writes `SIGNAL_TH` 4/8/16/24 dBµV; S610 maps to unsigned RSSI byte 151/156/160/166) | `ok` |
| `set_volume <0..15>` | Set hardware FM gain (`V4L2_CID_AUDIO_VOLUME` on Exynos; no-op elsewhere, immediate response without 300 ms delay) | `ok` |
| `set_force_use <usage> <config>` | Call `android::AudioSystem::setForceUse(usage, config)` as root via `libaudioclient.so`/`libmedia.so` when app lacks `MODIFY_AUDIO_ROUTING` (immediate response) | `ok` |
| `set_antenna <value>` | Select antenna | `ok` |
| `set_region <name>` | Change region and clamp current tune if needed | `ok` |
| `set_spacing <50|100|200>` | Change channel spacing | `ok` |
| `searchhw` | Begin full station search | `ok` |
| `search_cancel` | Cancel active search | `ok` |
| `auto_af <0|1>` | Toggle automatic AF jump | `ok` |
| `slimbus <0|1>` | Toggle HAL audio transport; no-op success on legacy | `ok` |

While the tuner is enabled, the native command loop requests RMSSI from the
selected backend every two seconds. Legacy reads `VIDIOC_G_TUNER.signal`; HAL
uses the asynchronous station-parameter callback. Polling is suppressed while
the receiver is disabled or a tune, seek, or full scan is in progress. Android
does not send a polling command.

The `enable` parser is strict. It requires exactly seven unique named parameters,
rejects unknown or duplicate keys, validates booleans, spacing, antenna, and
region, and requires the initial frequency to be inside the selected region.

Most other numeric commands use `atoi` through `parse_int_arg()`. Invalid text
therefore becomes zero and partial numeric strings may be accepted. Runtime
`setfreq` does not validate against the current band, and runtime antenna does
not enforce the startup parser's `0..255` range.

Common textual errors include:

| Error | Meaning |
| --- | --- |
| `ERR_IVD_FRQ` | Missing command argument |
| `ERR_IVD_CFG` | Invalid complete config, region, or spacing; also an invalid `set_soft_mute`, `set_notch_filter`, or `set_signal_threshold` argument |
| `ERR_UNK_CMD` | Empty or unknown command |
| `ERR_UNSUPPORTED` | No backend or unsupported device |
| `ERR_FAILED` | Generic backend operation failure |
| `ERR_ALREADY_ENABLED` | Legacy `enable` rejected because receiver is already enabled |
| `ERR_UNV_ANT` | Legacy antenna value rejected |
| `ERR_CNS_REG` | Legacy region/band could not be set |

Both `response_t.code` (as `ok`) and its `data` string are transmitted.

Java-side response handling details:

- Success is matched by a string-prefix `ok` check on the response `data`
  field (`QualcommNative`); the JSON `ok` field is currently ignored by the
  Java bridge.
- The base controller's `enableImpl` in
  `AbstractQualcommNativeController` sends a bare `enable` with no
  parameters and is dead code: the strict parser always rejects it. Only
  `QualcommNative.enableImpl` sends the complete seven-parameter command.
- HAL `setFrequencyImpl` suppresses a repeated tune within 1500 ms
  (`DUPLICATE_TUNE_WINDOW_MS`).
- The recorder sample rate is selected by backend kind: 48000 Hz for HAL
  and 44100 Hz for legacy (`QualcommNative.getRecorderSampleRate()`).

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

`ctl_server.cpp` maintains a mutex-protected state cache and suppresses patches
that do not change cached values. The cache is updated after successful
writing of the complete JSON line. Protocol writes are mutex-serialized because
vendor callbacks may emit events concurrently with command responses.

## Backend Detection

`backend_factory.cpp` checks in this order and logs the observed `radio0`
driver name once on stderr (`drv/detect`):

1. `/sys/class/video4linux/radio0/name` (when readable) must contain `iris` or
   `tavarua` (case-insensitive) alongside `/dev/radio0` to select legacy
   (`BackendKind::kV4l2Qcom`). If the sysfs name node is absent while
   `/dev/radio0` exists, legacy fallback is retained for older kernels.
2. A name containing `s610` alongside `/dev/radio0` selects Samsung Exynos S610
   (`BackendKind::kV4l2Exynos`, protocol token `v4l2_exynos`).
3. Other names (`si4709`, etc.) or empty names do not select a V4L2 backend and
   fall through. Existence of `libfm-hci.so` in known system_ext, vendor,
   system vendor, system, or ODM 32/64-bit locations selects Qualcomm FM HCI
   (`BackendKind::kHciQcom`).
4. Otherwise no backend is available (`BackendKind::kNone` / `ERR_UNSUPPORTED`).

Detection tests file existence and the sysfs driver name string only. It does not prove that `/dev/radio0` can
be opened or that `libfm-hci.so` can bind to the HAL service.

The detector checks absolute paths for `libfm-hci.so`, and the HCI backend
attempts `dlopen()` across those paths before falling back to `"libfm-hci.so"`.

## Region Model

| Region | Range kHz | Emphasis | RDS mode | Legacy band | HAL region |
| --- | ---: | --- | --- | ---: | ---: |
| `eu` | 87500-108000 | 50 us | RDS | 1 | 1 |
| `us` | 87500-108000 | 75 us | RBDS | 1 | 0 |
| `jp` | 76000-95000 | 50 us | RDS | 2 | 2 |
| `jp_wide` | 76000-108000 | 50 us | RDS | 3 | 3 |

Changing region at runtime also updates emphasis and RDS standard. Both
adapters clamp the current frequency to the new limits when necessary.

Reverse-engineering notes in `native/.ideas/region.md` report that a stock FM2
application was observed writing vendor region `4` while controlling actual
limits through explicit lower/upper controls. Current code intentionally uses
the table above. Treat changes to this mapping as hardware-sensitive.

## Qualcomm FM HCI Backend (`hci_qcom`)

### ABI and Initialization

`native/backend/hci_qcom/hci_qcom_protocol.h` defines the 3-symbol `libfm-hci.so`
C ABI (`fm_hci_init`, `fm_hci_transmit`, `fm_hci_close`) and Qualcomm's Helium
FM HCI command/event packet layouts (opcodes, event codes, unpacked request
structs, packed `hci_ev_tune_status`).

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

Tune writes the IRIS frequency control. The tune callback updates frequency,
clears station-specific RDS state, and emits a state patch.

HAL `jump` uses configured spacing and wraps at region limits. Direction is
normalized by sign.

Seek configures search mode and dwell, then writes the IRIS seek control. The
immediate `seekhw` response only acknowledges command acceptance. Java does not
parse it as a frequency. `HeliumScanState::seeking` tracks an accepted ordinary
seek so `seek_complete_cb` updates frequency, clears RDS, emits the
authoritative state patch, and sends a single `seek_done` only for a live
`seekhw` request (rejecting overlapping `seekhw` / `searchhw` while active).
Both callbacks use `make_station_metadata_reset_patch()` for PS, RT, PI,
country, PTY, TP, AF and all RT+ fields. A standalone seek completion thus
clears the previous track in the frequency update before emitting `seek_done`.

### Full Search

HAL full search currently uses a sequential scan state machine rather than the
defined strong-list search mode:

```text
tune to lower band
set scan search mode and dwell
seek upward
collect unique frequencies from scan_next_cb
finish when seek_complete_cb reports the vendor's terminal SEARCH_COMPLETE
retain wrap detection as a fallback for vendor variants
sort frequencies
send search_done
```

Both sequential backends use the shared `ScanResultCollector` for validation,
deduplication, the 64-station bound, and sorted result snapshots. HAL retains
its own callback lifecycle and wrap fallback. At most 64 frequencies are
retained. The scan has no timeout. If callback
ordering provides neither terminal completion nor a detectable wrap, search may
remain active indefinitely. Terminal completion sends an empty station list when
the scan found no stations. Device testing confirmed that the HAL may emit the
terminal seek-complete callback twice and then tune back to the lower band; only
the first callback completes the active scan and sends `search_done`, and the
duplicate callback is ignored because neither `scan.active` nor `scan.seeking`
remains set.

A Qualcomm search-list callback is also registered and can independently parse
and emit station results. If a vendor emits both scan-next and search-list
callbacks, two different completion messages are possible. Deduplication is
local to repeated search-list payloads and does not unify both mechanisms.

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
(`V4L2_PRIVATE_BASE + 0x2c`). Both backends attempt SINR first and fall
back to RMSSI if SINR is unsupported or fails (`HeliumMetricRequestResult::kUnsupported`
or V4L2 control failure). Busy, scan-active, or settle-window skipped requests
do not change capability or emit metric clears. Whenever the active metric
changes in either direction (SINR to RMSSI fallback, including synchronous HAL
rejection, or RMSSI to SINR recovery), the inactive metric is explicitly cleared
via `RADIO_PATCH_CLEAR_METRIC` (`"sinr": null` / `"rmssi": null`). Repeated or
already-absent metric clears are deduplicated at JSON serialization time in
`ctl_json.cpp`, where cleared fields normalize back to `RADIO_PATCH_ABSENT_METRIC`.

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
configuration, and Slimbus control. `QualcommNative.refreshAudioRoute()` toggles
Slimbus off then on for HAL devices. Native code does not configure the wider
Android AudioPolicy/AudioManager route. `kV4l2CtrlAudioPath` exists but is not
currently used.

## Legacy V4L2 Backend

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
  is an intra-backend transport fallback and does not cross into `HalHeliumBackend`.

On the legacy firmware path (`direct_v4l2_transport_ == false`), after
`STATE=RX`, `command_setup_receiver()` issues two non-fatal vendor steps
(`V4L2_CID_TUNE_POWER_LEVEL = 7` and a `VIDIOC_G_TUNER` probe), configures mute,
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
unmute last
```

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

On `RADIO_DISABLED` or loop exit, the event thread marks state off, closes the
radio file descriptor via `V4l2BackendBase::close_device()` (which atomically
exchanges `fd_radio_` with `-1` so each descriptor is closed at most once), and
exits itself.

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
tunes to the current region's lower bound, then the driver traverses the band
after one hardware-seek request. `TUNE_SUCC` records a
pending frequency, `SCAN_NEXT` confirms and collects it, and `SEEK_COMPLETE`
sorts and emits the result as `search_done`. At most 64 unique stations are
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

1. Native patch structure in `ctl_server.h`.
2. Native serialization/cache in `ctl_json.*`.
3. Backend event construction.
4. Java parsing in `NativeEventParser` and state representation.
5. Native host tests for JSON and parsers.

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

Shared server logs use `srv/<scope>`. Backend logs use `helium/<scope>`,
`qcv4l2/<scope>` or `exynos/<scope>` and pad the scope to seven characters.

Legacy and HAL backend logs use the same shape:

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

Several HAL setters update software state before hardware control success. A
failed stereo update is especially notable: cached mode can make a repeated
request appear already applied. When changing setters, update cached state only
at a point consistent with callback and failure semantics.

## Tests and Verification Boundaries

Host-side GoogleTest is enabled with `RFM_NATIVE_TESTS=ON`. Current tests cover:

- PS, RT, AF, and station-list parsing
- JSON serialization and state-cache behavior
- standard-I/O request-frame parsing
- command validation before backend lookup, `jump` frequency replies, volume
  results, `set_force_use` dispatch and both shutdown aliases (`tests/command_router_test.cpp`)
- strict startup configuration parsing
- HAL shutdown callback waits, pending OFF/rollback cleanup, timeout, and retry
  using an injected vendor interface (not device HAL libraries)
- Legacy V4L2 Qcom lifecycle transitions (repeated `enable` rejection,
  `disable` -> `enable` recovery, setup/timeout rollback joining the event
  thread) and bidirectional metric switching using fake fd/ioctl/sleep
  overrides (`tests/v4l2_qcom_lifecycle_test.cpp`)
- HAL signal-metric switching, sync/async SINR fallback, recovery clears, and
  skipped-poll preservation (`tests/hal_metric_test.cpp`)
- Backend detection allowlist/fallback matrix (`tests/backend_factory_test.cpp`)
- region profiles and frequency clamping
- frequency-list formatting
- shared sequential-scan result collection
- legacy sequential-scan state transitions
- signed-low-byte RMSSI decoding (`tests/rmssi_test.cpp`)
- RMSSI polling deadline arithmetic with an injected clock
  (`tests/periodic_deadline_test.cpp`)

Current host tests do not cover:

- standard-I/O process transport and EOF-driven shutdown
- `dlopen` and vendor ABI compatibility
- device HAL callback lifecycle or HAL scan state machine
- legacy ioctl and event-thread behavior
- synchronization, shutdown, or Android/native end-to-end behavior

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

- `native/AGENTS.md` — dense auto-loaded summary for routine work in
  `native/`.
- this document — full specification for deep protocol or vendor rework.
- `app/AGENTS.md` and `app/ARCHITECTURE.md` — the Android side,
  including the bridge classes above.

- `native/README.md` is a shorter human-oriented overview; treat the command
  tables here as canonical when they disagree.
- `native/backend/v4l2_qcom/README.md`, `native/backend/v4l2_exynos/README.md`,
  and `native/backend/hci_qcom/README.md` summarize each backend directory.

Use source code and this document for current navigation. Update this document
when architecture, protocol, lifecycle, or known invariants change.
