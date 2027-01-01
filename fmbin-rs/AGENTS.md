# fmbin-rs/ — Rust FM Backend Auto-Context

This crate builds the root executable `fmbin` (Rust edition 2024, Android NDK
`29.0.14033849` API 21 linkers). It is NOT a JNI library: the app copies an
ABI-specific binary (`fmbin-armv7a` / `fmbin-aarch64`) from
`app/src/main/assets/` into its private files directory, starts it through
`su`, and owns it over a stdin/stdout JSON protocol. `app/src/main/cpp/` builds
the app's MP3 and Opus recording encoders and is unrelated to `fmbin`.

Dependencies are intentionally minimal: `libc`, `serde`, and `serde_json`.
Release profile uses `opt-level = "z"`, `lto = true`, `codegen-units = 1`,
`panic = "abort"`, `strip = true`.

## Module Layout

| Path | Role |
| --- | --- |
| `src/main.rs` | Process entrypoint (`--probe`, `ProcessHost`, `shutdown_and_exit`, `hci_qcom` `_exit()` bypass) |
| `src/lib.rs` | Library root exposing modules for `main.rs` and integration tests |
| `src/log.rs` | `Logger` and `log_msg!` macro writing formatted diagnostics to stderr |
| `src/protocol/stdio.rs` | `StdioEventSink` (state dedup + `io::stdout().lock()` writer) and `run_stdio_loop` (`poll(stdin, deadline)`) |
| `src/protocol/frame.rs` | Strict `<id>\t<command>` request-line parser |
| `src/protocol/command.rs` | `CommandHost` trait (`&self`) and `route_command()` dispatch |
| `src/protocol/state.rs` | `MetricPatch`, `RadioStatePatch`, `RadioStateCache`, `Response`, `EventSink` trait (+ test `RecordingEventSink`) |
| `src/protocol/json.rs` | `serde_json` serialization and state-patch deduplication |
| `src/radio/config.rs` | `StartupRegion`, `SignalThreshold`, `StartupConfig`, strict `enable` parser |
| `src/radio/region.rs` | Region band limits, de-emphasis, RDS/RBDS defaults, frequency clamping |
| `src/radio/scan.rs` | `ScanResultCollector` (bounded at 64, deduplicated, sorted) |
| `src/radio/spectrum.rs` | Fixed 50 kHz spectrum sweep grid (`SPECTRUM_STEP_KHZ`, 3-sample `median_i32`) |
| `src/radio/rmssi.rs` | Signed-low-byte `decode_rmssi()`, frequency list and hex dump formatting |
| `src/radio/deadline.rs` | `monotonic_ms()` and testable `PeriodicDeadline` for 2 s signal polling |
| `src/rds/ebu_latin.rs` | EBU Latin G0 (EN 50067 Annex E) → UTF-8 conversion |
| `src/rds/group_decoder.rs` | Shared 4-block raw RDS group decoder (PI/PTY/PS/ECC 2-hit confirmation, TP/TA/MS, 2A/2B RT, 3A ODA + RT+, 4A CT, 10A PTYN) |
| `src/rds/parser.rs` | PS, RT, AF, ECC, RT+, 4A CT, 10A PTYN assembler, search-list, and raw V4L2 ECC payload parsers |
| `src/rds/rt_plus.rs` | `RtPlusContext` — slices RT+ tags against raw EBU RadioText and tracks fields by 6-bit content type |
| `src/sys/v4l2_abi.rs` | Mirrored Linux V4L2 UAPI structs, constants, and `VIDIOC_*` codes from NDK r29 `<linux/videodev2.h>` with compile-time size/offset assertions for 32-bit and 64-bit ABIs |
| `src/sys/v4l2.rs` | Safe `V4l2Device` trait, closed `Rtc6226Fifo` selector enum, and `RealV4l2Device` isolating all V4L2 syscalls (`ioctl`, `open`, `close`, `read`, `fcntl`, `poll`) |
| `src/sys/signal.rs` | `SIGTERM`/`SIGHUP`/`SIGPIPE` setup, non-`SA_RESTART` `SIGUSR1` + `pthread_kill`, `_exit` |
| `src/sys/android.rs` | `__system_property_get`/`set`, `access(X_OK)`, `system()`, cached `dlopen` for `android::AudioSystem::setForceUse` |
| `src/backend/mod.rs` | `Backend` trait (`Send + Sync`, `&self`), `BackendKind`, `BackendResult` |
| `src/backend/factory.rs` | Runtime backend detection (`detect_backend_kind`, `classify_backend_kind`) and instantiation |
| `src/backend/qcom_controls.rs` | Shared Qualcomm Tavarua/Iris private V4L2 CIDs (`0x0800_0000+`), `SameFreqPiGuard` (2-hit same-frequency PI confirmation), and RDS text logger |
| `src/backend/v4l2_base.rs` | `V4l2Handle` (atomic `fd_radio`, `set_ctrl`/`get_ctrl`) and 62.5 Hz ↔ kHz helpers |
| `src/backend/v4l2_qcom/` | Qualcomm V4L2 (`QcomVariant::Iris`) and Richwave RTC6226 (`QcomVariant::Rtc6226`): `mod.rs`, `protocol.rs`, `state.rs` (`QcomCore`, `V4l2ScanState`), `tuner.rs`, `rds.rs`, `events.rs`, `bootstrap.rs`, `spectrum.rs`, `tests.rs` |
| `src/backend/v4l2_exynos/` | Samsung Exynos S610 (`s610-radio`): `mod.rs`, `protocol.rs`, `state.rs` (`ExynosCore`, `VolumeState`), `tuner.rs`, `rds.rs` (`S610RdsDecoder` + RDS thread), `search.rs`, `spectrum.rs`, `tests.rs` |
| `src/backend/hci_qcom/` | Qualcomm direct FM HCI (`libfm-hci.so`): `mod.rs`, `protocol.rs`, `state.rs` (`HciCore`, `HciState`), `tuner.rs`, `rds.rs`, `events.rs`, `ffi.rs`, `spectrum.rs`, `tests.rs` |
| `tests/` | External integration tests (`core_and_protocol.rs`, `protocol_and_router.rs`, `rds_and_rt_plus.rs`) |

## `unsafe` Boundary

All `unsafe` code is confined to five files:

1. `src/sys/v4l2.rs` — V4L2 syscalls (`open`, `close`, `ioctl`, `read`, `fcntl`, `poll`).
2. `src/sys/signal.rs` — `sigaction`, `pthread_sigmask`, `pthread_self`, `pthread_equal`, `pthread_kill`, `_exit`.
3. `src/sys/android.rs` — `__system_property_get`/`set`, `access`, `system`, `dlopen`/`dlsym`/`transmute` for `AudioSystem::setForceUse`.
4. `src/backend/hci_qcom/ffi.rs` — `dlopen`/`dlsym` of `libfm-hci.so` (`fm_hci_init`, `fm_hci_transmit`, `fm_hci_close`), C `calloc`/`free` command packets, and two `extern "C"` trampolines (`process_event`, `fm_hci_close_done`) slicing raw HCI event packets into safe `&[u8]`.
5. `src/protocol/stdio.rs` — `libc::poll` and `libc::read` on `STDIN_FILENO` in the single-threaded event loop (stdout writes use safe `io::stdout().lock().write_all`).

All parsers, state machines, and backend logic outside those files are 100% safe Rust.

## Source Organization

Follow the [project code style](../CODE_STYLE.md), including the Rust conventions.

- Keep tests in separate files (`tests.rs` inside backend modules or `tests/*.rs`), never inline at the bottom of production source files.
- Keep mirrored kernel/NDK ABI definitions clearly separated in `src/sys/v4l2_abi.rs` with comments stating the source header and layout assertions.
- Keep full vendor control tables and enum variants (e.g., `qcom_controls.rs`, `v4l2_exynos/protocol.rs`, `v4l2_qcom/protocol.rs`, `hci_qcom/protocol.rs`) even when some opcodes are not currently sent — they serve as the driver reference.
- All three backends share a uniform module layout (`mod.rs` public `Backend` facade, `protocol.rs` driver constants/structs, `state.rs` `*Core` + state machines, `tuner.rs` low-level hardware I/O, `rds.rs` RDS setup/decoding, `spectrum.rs` 50 kHz sweep worker, `events.rs` where an async event loop exists, plus one chip-specific module: `bootstrap.rs` / `search.rs` / `ffi.rs`) and consistent internal `*Core` method naming (`open_device`, `apply_*`, `read_*`, `publish_*`, `is_busy`, `start_*_thread` / `stop_*_thread`).

## Backends & Detection

`main()` detects the backend kind once at startup. Passing `--probe` prints the
protocol token (`v4l2_qcom`, `v4l2_rtc6226`, `v4l2_exynos`, `hci_qcom`, or
`none`) to stdout and exits immediately without entering the command loop. The
first command that needs the backend lazily instantiates it via `ProcessHost`
(`OnceLock`).

Detection priority in `classify_backend_kind()`:

1. Prefer `/sys/class/video4linux/radio0/device/driver` symlink when it contains `rtc6226` (Sony production builds may deny reading `radio0/name`); otherwise read `/sys/class/video4linux/radio0/name`.
2. With `/dev/radio0` present:
   - name contains `rtc6226` → `BackendKind::V4l2Rtc6226` (`v4l2_rtc6226`)
   - name contains `iris` or `tavarua` → `BackendKind::V4l2Qcom` (`v4l2_qcom`)
   - name contains `s610` → `BackendKind::V4l2Exynos` (`v4l2_exynos`)
   - unrecognized/empty name falls through to `libfm-hci.so` probe
3. When the sysfs name node is absent while `/dev/radio0` exists → `BackendKind::V4l2Qcom` (legacy fallback).
4. `libfm-hci.so` exists in `/system_ext/lib{64,}`, `/vendor/lib{64,}`, `/system/vendor/lib{64,}`, `/odm/lib{64,}`, or `/system/lib{64,}` → `BackendKind::HciQcom` (`hci_qcom`).
5. Otherwise → `BackendKind::None` (`none`, commands return `ERR_UNSUPPORTED`).

Regions: `eu`/`us` 87500–108000 kHz, `jp` 76000–95000 (76000–90000 on Exynos S610),
`jp_wide` 76000–108000. Standard V4L2 frequency units are 62.5 Hz (`16000` per MHz);
Exynos S610 uses `kHz * 16000`; the JSON protocol always carries kHz.

## Protocol

Transport:
- `stdin`: `<request-id>\t<command>\n` (UTF-8, trailing `\r` tolerated, `id > 0`, unterminated input > 4096 bytes terminates the loop).
- `stdout`: one JSON object per line, serialized with `serde_json` under `io::stdout().lock()`.
- `stderr`: diagnostics (`{prefix}/{scope:<7}: {msg}` via `Logger`) → Android logcat tag `fmbin`.

Ready handshake:
`{"type":"ready","pid":N,"backend":"v4l2_qcom"|"v4l2_rtc6226"|"v4l2_exynos"|"hci_qcom"|"none"}`

Responses:
`{"type":"response","id":N,"ok":true,"data":"ok"}` (or error string).
All commands respond immediately without artificial delay (the legacy 300 ms
`make_ok` sleep has been removed; only unexpected EOF/SIGTERM shutdown on Qcom
V4L2 retains a 300 ms `QCOM_SHUTDOWN_SETTLE_DELAY` in `main.rs`). Java matches
success by an `"ok"` prefix on `data`, not by the JSON `ok` field.

Commands:
`init`, `enable`, `disable`, `setfreq`, `jump`, `seekhw`, `power_mode`,
`set_stereo`, `set_soft_mute`, `set_notch_filter`, `set_signal_threshold`,
`extended_signal_info`, `set_volume`, `set_force_use`, `set_antenna`,
`set_region`, `set_spacing`, `searchhw`, `search_cancel`, `spectrum`,
`spectrum_cancel`, `auto_af`, `slimbus`, `shutdown` (alias `exit`).

- `enable` is strict — exactly seven unique `name=value` parameters in any order:
  `enable freq=<kHz> region=<eu|us|jp|jp_wide> spacing=<50|100|200> stereo=<auto|prefer_stereo|mono> soft_mute=<0|1> antenna=<0..255> af=<0|1>`
  Invalid or out-of-region parameters return `ERR_IVD_CFG`.
- All other commands also validate arity, types, and ranges strictly (returning `ERR_IVD_FRQ` when required arguments are missing and `ERR_IVD_CFG` on malformed values, unexpected trailing tokens, or out-of-range numbers): booleans accept `0`/`1`/`false`/`true`, `power_mode` accepts `low`/`normal`, `jump`/`seekhw` accept `-1`/`1`, `setfreq` requires a frequency within `76000..=108000` kHz, `set_antenna` requires `0..=255`, `set_volume` requires `0..=15`, and `set_force_use` requires two non-negative integers.

Events:
- `state` partial patches (`frequency`, `stereo`, `rmssi`, `sinr`, `rds.{ps,rt,pi,country,pty,ptyn,ct,tp,ta,ms,af,rt_plus}`) — deduplicated in `StdioEventSink` (`RadioStateCache`) against last published values.
- `seek_done`, `search_progress` (`count`), `search_done` (sorted unique kHz array, max 64), `search_failed` (Exynos S610 mid-band `EINVAL`), `spectrum_point` (`frequency`, optional `rmssi`/`sinr`), `spectrum_done` (`cancelled`), `disabled`.
- PS/RT/PTYN text is converted from raw EBU Latin G0 to UTF-8 before JSON; `RtPlusContext` slices against raw pre-conversion bytes. `rds.ct` is local station time formatted `"YYYY-MM-DD HH:MM:00"`; `rds.ms` is `"music"`, `"speech"`, or `""`.

## Vendor & Driver Invariants (do not reorder without device evidence)

- **Qualcomm V4L2 (`v4l2_qcom`, Iris & RTC6226)**:
  - Enable order: prepare (`emphasis` → `spacing` → `antenna`) → RDS setup (`RDS_ON` before band!) → `apply_band()` → `stereo` → `auto_af` → RTC6226 soft mute → `set_frequency` → unmute (`NoMute`) → reconcile Iris soft mute. Both Iris S_TUNER paths include the range and requested audmode. MONO/STEREO events only update reception status. The driver rejects `RDS_ON` if band is configured first. On Iris `set_region`, read the settled frequency before `apply_band()`, and when the lower band edge changes on a legal frequency refresh cached `station_freq` via `G_TUNER` and re-anchor with `apply_frequency_khz()` (without `tune_pending` so `TUNE_SUCC` stays a refresh preserving RDS) only if firmware shifted the channel-offset frequency.
  - Bootstrap supports `Direct` (both `init.svc.fm_dl` and `fm_qsoc_patches` absent) and `FirmwareThenDirect` (pre-clears `hw.fm.init=0`, starts `fm_dl`, loads `/system/lib/modules/radio-iris-transport.ko` if present, falls back to direct mode if `hw.fm.init` times out or `fm_qsoc_patches` fails). Keep legacy SMD/Rome/module paths for `minSdk = 21` devices.
  - RTC6226 full scan can end with `TUNE_SUCC` at the region's lower edge followed by `SEEK_COMPLETE` without `SCAN_NEXT`. Collect only that pending edge on normal completion. Iris still requires `SCAN_NEXT`.
  - `V4l2ScanState` (`SeekStarting` + `tune_pending` + `seek_tune_seen`) closes two real cross-thread races between `VIDIOC_S_HW_FREQ_SEEK` on the command thread and `event_thread_loop()` consuming `EVT_SEEK_COMPLETE` + `EVT_TUNE_SUCC`. Do not simplify away `SeekStarting`.
  - `fd_radio` is atomic (`V4l2Handle::close_device()` uses atomic swap); `stop_event_thread()` interrupts blocking `VIDIOC_DQBUF` via non-`SA_RESTART` `SIGUSR1` (`pthread_kill`) and waits within a bound before joining. `event_thread_loop()` retries `EINTR` while running, backs off (`10 ms`) on `EAGAIN`/`EWOULDBLOCK`/`Ok(0)`, and on fatal read errors clears pending seek/scan, unmutes any muted scan, resets `enabled`/`power_on_completed`, emits `search_failed` (if scanning) and a single `disabled`, and closes the fd so a subsequent `enable()` can cleanly restart.
  - `VIDIOC_DQBUF` MUST set `V4l2Buffer.memory = V4L2_MEMORY_USERPTR (2)`.
  - AF list parsing (`parse_rds_af_payload`) accepts valid empty lists (`count == 0`) to clear stale AFs while rejecting malformed/truncated payloads and overflowed frequencies; `v4l2_qcom` ignores malformed or stale AF lists (mismatched tuned frequency, plus LE PI and band checks on RTC6226) instead of clearing valid AFs. `parse_rds_search_list_payload` rejects truncated/oversized lists.
  - **RTC6226 specifics**: skips `fm_dl` (always direct), clears `O_NONBLOCK` once in `open_device()` (preserving other flags and closing/failing on `fcntl` errors) because RTC6226 rejects `VIDIOC_S_HW_FREQ_SEEK` with `EWOULDBLOCK` on a nonblocking fd, probes `VIDIOC_G_TUNER` instead of waiting for `RADIO_READY`, ignores premature `RADIO_DISABLED` before initial `RADIO_READY`, prefers `VIDIOC_DQBUF` (including FIFO 0 search list) and switches to FIFO-indexed `read(fd, buf, fifo_index)` on `ENOTTY` (always using a fixed 256-byte staging buffer and closed `Rtc6226Fifo` selectors), skips no-op `ANTENNA`/`AF_JUMP` and Qualcomm ODA `RDS_GROUP_MASK`/`RDS_DATA_BUFFER` controls (while retaining explicit `RDS_ON`), preserves `rangelow`/`rangehigh` when updating `audmode` (with diagnostic `G_TUNER` range readback on `apply_band`), reads stereo from `G_TUNER.rxsubchans & V4L2_TUNER_SUB_STEREO` (ignoring `EVT_STEREO`/`EVT_MONO`), decodes search lists as 50 kHz big-endian offsets from the lower band edge, and writes `SIGNAL_THRESHOLD` in dBuV.
- **Qualcomm FM HCI (`hci_qcom`, `libfm-hci.so`)**:
  - Talks directly to `libfm-hci.so` (which wraps HIDL `IFmHci` and AIDL `IFmHci`) via `fm_hci_init`, `fm_hci_transmit`, and `fm_hci_close`. `FmHciHal.hal` MUST be a non-null pointer (`fm_hci_init()` explicitly rejects `!hci_hal->hal` with `FM_HC_STATUS_NULL_POINTER (6)`). Outgoing HCI command packets MUST be allocated with C `calloc` because `libfm-hci.so` calls C `free()` after successful enqueue (and the caller frees only on error). Both `extern "C"` callbacks wrap their bodies in `catch_unwind` (effective in debug/tests; release uses `panic = "abort"` so callbacks also rely on bounds-checked safe parsing covered by malformed-packet tests), and `close_done_cb` clears `ACTIVE_HANDLER`.
  - Synchronous HCI commands serialize through `cmd_tx_lock` and wait on `cmd_cond` for matching `HCI_EV_CMD_COMPLETE` (or non-zero `HCI_EV_CMD_STATUS`). Non-zero `HCI_EV_CMD_STATUS` on async commands (`TUNE_STATION`, `SEARCH_STATIONS`, `GET_STATION_PARAM`, `DISABLE_RECV`) clears pending state, rolls back `current_frequency_khz` to `confirmed_frequency_khz` on rejected tune, wakes waiters, and emits `search_failed`/`seek_done` when an active scan/seek is rejected; `request_signal_metric()` also recovers stale `tune_pending` after 2 s (rolling back frequency) and stalled `seek_active` after 15 s.
  - `HCI_OP_SET_STEREO_MODE` sends `00 01 00 00` for auto, `00 00 00 00` for prefer_stereo and `01 01 00 00` for mono. Use the same [mode names](README.md#protocol-summary) for startup and live commands and reject prefer_stereo on V4L2. `HCI_OP_SET_ANTENNA` and non-zero `HCI_OP_SET_NOTCH_FILTER` errors during `enable()` are non-fatal (some Qualcomm controllers fix antenna in hardware).
  - Processed RDS (`HCI_OP_SET_RDS_GRP_PROC = 0xEF | (auto_af ? 0x10 : 0)`) delivers PS (with TP, TA, and M/S!), incremental RT, AF, ECC, and RT+.
  - Raw RDS (`HCI_OP_SET_RDS_GRP_MASK = (1<<3)|(1<<5)|(1<<8)|(1<<20)`) delivers 12-byte groups (`8 B data + 4 B blockStatus`) over `HCI_EV_RDS_RX_DATA`; all four `blockStatus` bytes must satisfy `(status & 0xF8) == 0x78` before decoding 4A (Clock-Time) and 10A (PTYN).
  - Drain cancellation separately from its ACK before another search (`CancelKind::Scan` drains `SEARCH_COMPLETE` + the `02`/`04` restore pair; `CancelKind::Seek` completes on `SEARCH_COMPLETE` + `00`/`02` because strong restored stations omit `04` and race-completed seeks emit `00`; `CancelKind::LateSeekTune` drains at most one stray tune within 500 ms and publishes it coherently when idle). An explicit `set_frequency()` while seek/scan is active cancels via `HCI_OP_CANCEL_SEARCH` and drains the cancellation tail silently before transmitting `HCI_OP_TUNE_STATION`; stray late `sub_event == 2` cancel-restore tunes cannot overwrite a confirmed manual station, and `TUNE_STATION` error/timeout rollback reconciles UI if `published_frequency_khz != confirmed_frequency_khz`. Idle completion updates `confirmed`/`current`/`published` and publishes coherently so native state and UI cannot diverge; explicit `set_frequency` supersedes the drain without flashing `108000` or stale seek frequencies. On controllers reporting search command status (`search_status_seen`), gate replacement events with per-operation `awaiting_search_status` (cleared on cancel, transmit failure, error `CMD_STATUS`, timeout, and `disable`/`enable`). Untagged events after acceptance remain ambiguous.
  - Ordinary `seek()` requires both `HCI_EV_SEARCH_COMPLETE` and `HCI_EV_TUNE_STATUS` (in either order) before emitting `seek_done`. Full `search()` waits for an exact `EV_TUNE_STATUS(upper_band_khz)` confirmation (failing closed on timeout or rejection so late tune events are never recorded as stations), starts `HCI_SEARCH_MODE_SCAN` (which wraps immediately to `lower_band_khz` so the lower band edge is checked first), cancels on frequency wrap or 64 stations, and emits `search_done` on `HCI_EV_SEARCH_COMPLETE`.
  - Shutdown waits up to 2 s for `HCI_OP_DISABLE_RECV` completion, calls `fm_hci_close` and waits up to 500 ms for `fm_hci_close_done`, and `main()` then calls `signal::exit_immediately()` (`_exit`) to bypass `libfm-hci.so`'s global `fm_hci_t` destructor crash (`SIGABRT` on joinable RX `std::thread`).
- **Samsung Exynos S610 (`v4l2_exynos`, `s610-radio`)**:
  - `v4l2_frequency.frequency` uses `kHz * 16000` (`FAC_VALUE`); `V4L2_CID_AUDIO_MUTE` is inverted (`0 = mute`, `1 = unmute`); Japan band is `76000..90000` kHz.
  - `VIDIOC_S_HW_FREQ_SEEK` returns `-EAGAIN` if `O_NONBLOCK` is set (`start_hw_seek` fails fast on `fcntl` errors and restores `O_NONBLOCK` afterwards), writes `S610_CID_SEEK_MODE = 4` before each seek, and runs on a worker thread cancellable via `S610_CID_SEEK_CANCEL`. `stop_search_thread()` uses a bounded timeout (2 s) and prevents closing `fd` or spawning overlapping workers if a kernel ioctl hangs.
  - Bounded non-wrapping upward scan returns `EINVAL` at the band limit (confirm `VIDIOC_G_FREQUENCY == upper_khz` before emitting `search_done`, else emit `search_failed`), treats `ENODATA`/`ERANGE` as clean V4L2 end-of-band, and fails (`search_failed`) on persistent `EAGAIN` after bounded retries so favorites are never overwritten with a partial list.
  - `S610_CID_RDS_ON = 1` (raw 3-byte blocks; do NOT use `5` which enables the in-kernel parser); `drain_rds_fifo()` polls before reading because `s610_radio_fops_read` blocks when `is_rds_new == 0`; `rds_generation` discards stale FIFO batches after retune; `rds_decoder` lock is held across `send_radio_state_patch()` in both `rds_worker` and `reset_rds_state()` so stale metadata can never be published after a station reset; `S610RdsDecoder` drops blocks with `errors != 0` and requires 2 consecutive hits for PI/PTY/PS/country.
  - `V4L2_CID_AUDIO_VOLUME` (`0..15`) attenuates upstream of PCM capture; `VolumeState { desired, applied }` avoids blocking `set_volume` during active seek/scan and syncs on completion.
  - `use_soft_mute` is hardcoded `TRUE` in `fm_low.c` (`set_soft_mute` is a no-op); `G_TUNER` echoes configured `audmode` only (no live stereo pilot detection); `S610_CID_RSSI_CURR` returns an unsigned byte that must be sign-extended; `S610_CID_SNR_CURR` is clamped to `[-128, 127]`.

HCI and Iris keep RDS on idle same-frequency refreshes. Explicit tunes,
confirmed PI changes (two consecutive differing nonzero PS/RT packets via
`SameFreqPiGuard`; a single differing packet is quarantined without mutating
state, and auxiliary RT+/ECC/AF/raw packets drop mismatched nonzero PIs without
advancing the guard; RTC6226 is unchanged) and persistent lock loss invalidate
station fields. Qualcomm RT+ offsets are raw-byte ranges without a reliable text
version.

## Signal Metrics Polling

`run_stdio_loop` polls `request_signal_metric()` every 2 s by default, or every
350 ms when `extended_signal_info 1` is active (while the Signal Inspector sheet
is open), in the main command thread via `poll(stdin, deadline.remaining_ms())`
(serializing polls with all commands and avoiding extra threads/locks). Qualcomm
HCI publishes both SINR and RMSSI from the same HCI packet (zero extra I/O);
Qualcomm V4L2 polls SINR only (1 ioctl) in normal mode and adds RMSSI when
`extended_signal_info 1` is active (falling back to RMSSI with
`MetricPatch::Clear` when SINR is unsupported; RTC6226 publishes RMSSI only);
Exynos publishes both. Qualcomm V4L2 waits 750 ms (`METRIC_SETTLE_MS`) after
tune/jump before sampling.

## Build & Test

Prerequisites: `rustup` (root `rust-toolchain.toml` pins Rust `1.100.1` and
auto-installs `armv7-linux-androideabi`, `aarch64-linux-android`, `clippy`, and
`rustfmt`), plus Android NDK `29.0.14033849`.

```sh
# Host unit + integration tests (63 tests, no device needed)
(cd fmbin-rs && cargo test --locked)

# Lint and formatting checks (zero warnings)
(cd fmbin-rs && cargo clippy --locked --all-targets -- -D warnings && cargo fmt --check)

# Cross-compile reproducible fmbin-armv7a and fmbin-aarch64 into app/src/main/assets/
./fmbin-rs/build.sh
```

Deep vendor/protocol reverse-engineering references live in
[`ARCHITECTURE.md`](ARCHITECTURE.md).
