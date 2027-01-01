# App Architecture: AI Reference

Deep second-level reference for the Java/Android side of RFM-Radio. The
dense auto-loaded summary lives in `app/AGENTS.md`; this document holds the
per-class detail, flows, notification ids, settings inventory, and dead-code
inventory. Implementation is the source of truth — update this document when
architecture changes.

Paths below are relative to
`app/src/main/java/com/vlad805/fmradio/` unless stated otherwise.

## Overview

The app is a controller over a native root process (`fmbin`, see
`fmbin-rs/ARCHITECTURE.md`). Android-side responsibilities:

1. Detect the tuner driver and construct the controller (`FMService`).
2. Own the native process lifecycle and coordinate commands via Local Binder.
3. Route FM audio (device-dependent) and expose recording.
4. Render state (frequency, RDS, signal) and manage favorites.

Communication model, end to end:

```text
UI (MainActivity / SettingsActivity)
  -> RadioClient (bindService BIND_AUTO_CREATE + pending command queue)
  -> FMService.LocalBinder -> RadioServiceController (in-process main thread)
  -> NativeTunerController
  -> Request -> NativeProcessSession -> su -> fmbin stdin
  -> fmbin stdout JSON -> NativeEventParser
  -> FMEventCallback (marshaled to main looper in FMService)
  -> RadioState reducers (single RadioState instance in FMService)
  -> StateListener (persistent state + SET_INITIAL snapshot) / EventListener (one-shot events)
```

External OS entry points (`FMNotificationManager` `PendingIntent`s and
`CallReceiver`) still deliver `Intent` actions (`FMService.ACTION_*`) to
`FMService.onStartCommand(...)`. `C.java` holds only `C.RecordFormat` and
`C.Config`; preference keys (`Storage.Key.*` + internal keys) and defaults
live in `Storage.java`.

## Package Inventory

| Package | Files | Notes |
| --- | --- | --- |
| (root) | 3 | `Storage` (`SharedPreferences` wrapper), `Utils`, `UtilsLocalization` |
| `activity/` | 6 | see UI section |
| `controller/` | 7 | `RadioServiceController`, `RadioClient`, `StateListener`, `EventListener`, `FavoriteController`, `RadioState`, `TunerStatus` |
| `enums/` | 2 | `Direction`, `TunerDriver` (with backend capability flags) |
| `fragments/` | 1 | `PreferencesFragment` (declarative `res/xml/preferences.xml`) |
| `helper/` | 7 + `helper/json/` 2 | `Audio`, `TunerDriverDetector`, `RecordSchemaHelper`, `JSONFile`, … |
| `models/` | 3 | `FavoriteStation`, `FavoriteFile`, `RtPlusInfo` |
| `preferences/` | 4 | `BandUtils`, `DescriptionPreference`, `RecordingPathInfoPreference`, `DiagnosticLogPreviewPreference` |
| `receivers/` | 1 | `CallReceiver` |
| `service/` | 2 | `FMService`, `FMNotificationManager` |
| `service/audio/` | 12 | `AudioOutput`, `AudioOutputDevices`, `AudioRouteController`, `BluetoothPcmBridge`, `AudioSelection`, `AudioLifecycle`, `RoutedAudioPolicy`, `QualcommRoutedAudio`, `SamsungS610Audio`, `AudioService`, `RoutingAudioService`, `LightAudioService` |
| `service/fm/` | 3 | `FMEventCallback`, `RadioStatePatch`, `RecordError` |
| `service/fm/communication/` | 3 | `NativeProcessSession`, `NativeEventParser`, `Request` |
| `service/fm/implementation/` | 2 | `NativeTunerController`, `TunerCommandFormat` |
| `service/recording/` | 14 | see Recording section |
| `service/streaming/` | 0 | empty leftover directory |
| `view/` | 10 + `view/adapter/` 1 | see UI section |

`app/src/main/cpp/` builds the JNI recording libraries `libmp3encoder.so` (LAME 4.0)
and `libopusencoder.so` (libopus 1.6.1 and libopusenc 0.3).

## FMService

`service/FMService.java`. Manifest: runs in the main app process (single-process),
`foregroundServiceType="mediaPlayback|microphone"`, not exported. Implements
`RadioServiceController` (exposed via `FMService.LocalBinder`) and
`FMEventCallback`, and registers strong-referenced listeners on
`Storage.get(this)` and `FavoriteController.get(this)`.

- **Thread safety**: all `FMEventCallback`, `RecordingListener`, and
  `OnFavoritesChangeListener` callbacks marshal onto `Looper.getMainLooper()`
  via `runOnMainThread(...)`. `mState`, `mAudioLifecycle`, `mNotifications`,
  `mStateListeners`, and `mEventListeners` are accessed exclusively on the main
  thread.
- `FMService.isTunerActive()`: `volatile boolean` updated on the main thread
  reflecting an active tuner status (excluding `IDLE`, `ROOT_ACCESS_DENIED`,
  and `FATAL_ERROR`). `CallReceiver` checks this before sending `ACTION_STOP`
  so calls never start an idle or failed service.
- `onCreate`: initializes `Storage`, the sole `RadioState` instance (seeded
  with `mStorage.getLastFrequency()`), `FavoriteController.get(this)` +
  `mFavoritesListener`, `FMNotificationManager` (`createChannels()` for
  `playback_channel_v3`, `record_channel`, `recording_channel_v2`),
  `mPreferenceChangeListener`, and the provisional `NativeTunerController` (or
  `null` on `NONE`). Audio is not instantiated in `onCreate`.
- `onBind`: returns `LocalBinder`, giving bound UI clients direct access to
  `RadioServiceController`.
- `onStartCommand`: returns `START_NOT_STICKY`. Handles only external actions:
  - `ACTION_START` — promotion to `Started` service triggered inside `enable()`.
  - `ACTION_STOP` — delegates to `disable()`.
  - `ACTION_RECORD_START` / `ACTION_RECORD_STOP` — delegates to
    `startRecord()` / `stopRecord()`.
  - `ACTION_NOTIFICATION_SEEK` / `ACTION_WIDGET_SEEK` (`EXTRA_SEEK_DIRECTION`) —
    dispatches `ButtonAction` (`STEP` → `jump(...)`, `SEEK` → `hwSeek(...)`,
    `FAVORITES` → `navigateThroughFavorite(...)`) according to
    `app_button_notification` / `app_button_widget`.
- `enable()`: idempotent (no-op if status is already `INSTALLING`, `INSTALLED`,
  `LAUNCHING`, `LAUNCHED`, `ENABLING`, or `ENABLED`). Promotes the service via
  `startService(ACTION_START)` and drives `prepareBinary()` → `INSTALLED` →
  `launch()` → `LAUNCHED` → `attachAudioService()` +
  `enable()` → `ENABLED` → `onEnabled()` + `startForeground()`.
- `stopPlaybackSession(boolean gracefulTunerDisable)`: separated from
  `onDestroy()` so `disable()` works cleanly even while `MainActivity` remains
  bound (`BIND_AUTO_CREATE`). Stops active recording, cancels recording
  progress notification, stops audio and clears `mAudioService`/`mAudioLifecycle`,
  calls `mTunerDriver.disable()` (which sends `disable` then stops/kills `fmbin`)
  or `mTunerDriver.kill()` so no root `fmbin` lingers in `IDLE`, resets `mState`
  to `TunerStatus.IDLE` (clearing RDS/signal/speaker/recording while preserving
  last frequency), and calls `stopForeground(true)` + `stopSelf()`. Keeps
  `Storage` and `FavoriteController` listeners registered while bound.
- `onDestroy()`: tears down any active playback session, ensures
  `mTunerDriver.kill()`, unregisters `Storage` and `FavoriteController`
  listeners, clears listener sets, and resets `sTunerActive = false`.
- `onInternalStateChanged(int mode)`: centralized side effects on every
  `mState` mutation — updates `sTunerActive`, persists `frequency_last` on
  `SET_FREQUENCY`, pushes `RdsSnapshot` to `IAudioRecordable.updateRds(...)`
  on frequency/RDS changes, refreshes the foreground playback notification
  when `ENABLED` (avoiding redundant `startForeground()` calls on periodic
  recording progress ticks), and notifies all `StateListener`s.
- `addStateListener(StateListener)`: adds listener and immediately invokes
  `onStateUpdated(mState, RadioState.INITIAL_SNAPSHOT_MASK)`.
- `setAudioOutput(AudioOutput)`: switches `AudioOutput` (`HEADPHONES` / `SPEAKER` /
  `BLUETOOTH`) via `mAudioService.setOutput(...)` and updates `mState` via
  `mState.applyAudioOutput(...)` (also driven by `AudioService.OnOutputChangedListener`
  on playback start and hotplug transitions, and `OnDisconnectStopListener` → `disable()`
  when `audio_stop_on_disconnect` is enabled).
- `onPreferenceChanged`: updates pre-roll on `RECORDING_PRE_ROLL_SECONDS`, updates
  disconnect behavior on `AUDIO_STOP_ON_DISCONNECT`, refreshes playback notification on
  `NOTIFICATION_SHOW_RDS`, and forwards tuner preference changes
  (`NativeTunerController.isTunerPreferenceKey`) to `setupTunerByPreferences` only when
  `mState.getStatus() == TunerStatus.ENABLED`.
- Backend resolution: `TunerDriverDetector.getTunerDriver()` gates launching
  `fmbin` (`/sys/class/video4linux/radio0/name` allowlist `iris`/`tavarua` or
  `/dev/radio0` fallback → `V4L2_QCOM`; `s610` → `V4L2_EXYNOS`;
  `libfm-hci.so` → `HCI_QCOM` (with legacy `"HAL_HELIUM"` alias); else `NONE`). On ready handshake,
  `TunerDriverDetector.resolveNativeBackend()` overrides the guess when a
  recognized backend is reported; explicit `"none"` fails launch without
  creating hardware audio.
- Audio selection (`AudioSelection` + `AudioLifecycle`): API ≥ 26 →
  `QUALCOMM_ROUTED` / `SAMSUNG_ROUTED` (`RoutingAudioService`), API 23–25 →
  `PCM_LOOPBACK` (`LightAudioService`), `NONE` → no hardware audio.
- `getPreferredRecorder()`: `recording_format` + bitrate + `recording_channels` →
  WAV (`RecordRawService`) / MP3 96–320 kbps (`RecordLameService`) / Opus 48–160 kbps (`RecordOpusService`),
  each supporting stereo (2 ch) or downmixed mono (1 ch). Each recording has
  its own listener. The service checks listener identity on the main thread
  and blocks another start until the current recording finishes.
  The sample rate comes from `mAudioService.getPcmFormat().sampleRateHz()` (48000 on
  routed capture, 44100 on loopback).
- Notifications (`service/FMNotificationManager.java`): playback id 1027
  (MediaStyle without session token — keeping our 4-button notification free of
  Android 13+ SystemUI media-card animations on RDS PS/RT updates and the
  non-functional system output switcher; seek/stop/record/seek actions using
  `FMService.ACTION_*`; `FMService` calls
  `ServiceCompat.startForeground(1027, notification, FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)`),
  recording progress
  id 1029, recorded-item (built from `RecordingResult`, with delete intent into
  `RecordingDeleteActivity`) id 1030 under tag `"recording:<uri|path>"`. Title:
  frequency | PS (if `notification_show_ps`) or favorite name (via
  `FavoriteController.getFavoriteTitle(frequency)`); text: RT.
- Media session (`FMService`): `MediaSessionCompat` active while `ENABLED`
  (reporting `speed = 1f`, paired with `AudioService.pulsePlaybackActivity()`'s
  brief 200 ms silent `MODE_STATIC AudioTrack` pulse on Android 12+ when
  `RoutingAudioService` is active so the system routes wired headset and
  Bluetooth media keys to RFM without keeping `AudioFlinger` awake). Maps
  Play/Pause/Stop, Skip Next/Previous (honoring
  `app_button_headset`), and custom record actions, and publishes
  deduplicated station/RT metadata for AVRCP and external controllers.

## Controller Layer

- `controller/RadioServiceController.java` — interface exposed by
  `FMService.LocalBinder`: `getState()`, `enable()`, `disable()`,
  `setFrequency()`, `jump()`, `hwSeek()`, `hwSearch()`, `cancelHwSearch()`,
  `setAudioOutput()`, `startRecord()`, `stopRecord()`,
  `addStateListener()`/`removeStateListener()`,
  `addEventListener()`/`removeEventListener()`.
- `controller/RadioClient.java` — Activity-scoped `ServiceConnection` wrapper
  (`connect()`/`disconnect()`). Binds with `BIND_AUTO_CREATE`, holds a
  `mFallbackState` seeded with saved frequency prior to connection, queues
  commands issued before `onServiceConnected()` in FIFO `mPendingCommands`
  (cleared on `disconnect()`), and unregisters listeners on `disconnect()`.
  Does not call `startService()` (`FMService.enable()` owns `Started` promotion).
- `controller/StateListener.java` — persistent state observer
  (`onStateUpdated(RadioState, int changeMask)`).
- `controller/EventListener.java` — one-shot transient event observer with
  default no-op methods (`onSearchProgress`, `onSearchDone`, `onSearchFailed`,
  `onInvalidAntennaError`, `onRecordingFinished`, `onRecordingFailed`,
  `onTunerError`).
- `controller/RadioState.java` — plain in-process state model (no `Parcelable`)
  holding `SET_*` change-mask constants, `INITIAL_SNAPSHOT_MASK`, and pure
  reducers (`applyStatus`, `applyFrequency`, `applyPatch` with partial RT+
  merge and signal/AF reset on frequency change, `applyRecordingStarted`,
  `applyRecordingProgress`, `applyRecordingStopped`, `applyForceSpeaker`).
- `controller/FavoriteController.java` (extends `JSONFile<FavoriteFile>`) —
  thread-safe in-process singleton (`FavoriteController.get(Context)`,
  package-private constructors for JVM tests), `OnFavoritesChangeListener`
  (`CopyOnWriteArraySet`), cached `getFavoriteTitle(int kHz)`,
  `replaceCurrentListStations(List<FavoriteStation>)`, favorites CRUD,
  rename/remove (blocked for `default`), `importList` (JSON validation, 1 MB
  `MAX_IMPORT_BYTES`, name sanitizing, `_N` uniquification),
  `exportList`/`exportAllLists` (ZIP), `migrateLegacyFavorites()` from
  `/sdcard/RFM/favorites`.
- `enums/TunerDriver.java` — `V4L2_QCOM` / `V4L2_RTC6226` / `V4L2_EXYNOS` / `HCI_QCOM` / `NONE`,
  carrying backend capability flags (`hasKnownCapabilities`, `supportsSoftMute`,
  `supportsNotchFilter`, `supportsAntenna`, `supportsAutoAf`,
  `supportsJapanWide`, `supportsStereoDetection`, `supportsClockTime`, `getJapanStandardUpperKhz`).

## service/fm/ Contract

- `FMEventCallback` — typed callbacks (`onStatusChanged`, `onFrequencyChanged`,
  `onStatePatch`,
  `onInvalidAntennaError`, `onError`, `onTunerDisabled`, `onUnexpectedExit`);
  implemented by `FMService`.
- `FMEventCallback.Scan` belongs to one `searchhw` request. Start errors use
  that callback directly. The stdout reader captures it under the session
  lock before parsing progress or a terminal result. On the main looper the
  service checks that the same scan is still active before delivery to its
  original listeners. Unregistering drops that listener from the scan.
  Cancel, replacement and playback teardown invalidate pending deliveries.
  This ownership is local to Java and adds no ID to vendor events.
- `RadioStatePatch.java` — nullable fields (frequency, ps, rt, pi, country,
  pty, af, stereo, rmssi, sinr, and RT+ fields indexed by content type
  with per-field update and deletion); `isEmpty()`. `NativeEventParser` reads
  each RT+ field directly under its content type name, such as `ITEM.TITLE`.
  The parser, state, overlay and recording snapshots use the same string keys.
- `RecordError.java` — simple `Throwable` subtype for recording errors.

## service/fm/implementation/

`NativeTunerController.java` (`final`) — the only real driver:

- Binary management: asset `fmbin-<arch>` (selected by `Process.is64Bit()` for the installed APK) →
  `/data/data/<appId>/files/`, `Os.chmod 0755`, installed version in
  `SharedPreferences` key `bin_version_native` and APK `lastUpdateTime` in
  `bin_apk_update_time`.
  `isObsolete()` = `BuildConfig.DEBUG || version != VERSION_CODE ||
  apkUpdateTime != packageInfo.lastUpdateTime` — debug builds and updated
  APKs reinstall. `prepareBinary()` repairs a lost execute bit in place.
- `sendCommand(Request)` under `mSessionLock`; no session → immediate
  `IOException("Native process is not running")`.
- `startNativeProcess(timeoutMs)` — creates `NativeProcessSession`, forwards
  events to `mEventCallback`, and wires `handleUnexpectedNativeExit` as the
  lifecycle listener (calls `mEventCallback.onUnexpectedExit(exitCode)`).
- `launch()`: background thread `"NativeTunerLaunch"` —
  `Utils.runAsRoot("true")` (root probe; denial → `RootAccessDeniedError` →
  `TunerStatus.ROOT_ACCESS_DENIED`), stops any lingering previous session,
  `killall fmbin-*`, 150 ms sleep, `startNativeProcess(5000)` (ready
  handshake), then `Request("init", 10000)`.
  Launch workers serialize root setup. Only the current launch publishes its
  helper after the handshake. Cancellation during startup invalidates that
  owner immediately and leaves cleanup on the worker.
- Success test: `response.startsWith("ok")` — the JSON `ok` field is
  ignored throughout the Java bridge.
- `enable()`: one atomic
  `enable freq= region= spacing= stereo= soft_mute= antenna= af=` command
  formatted by `TunerCommandFormat` for the detected `TunerDriver` (clamping
  frequency to `BandUtils` band limits and normalizing unsupported preferences
  to safe defaults to avoid startup rollback), followed by non-default
  `set_notch_filter` (when `supportsNotchFilter()`) and `set_signal_threshold`.
- `disable()`: sends `disable` (5 s timeout) and then detaches and stops the
  `NativeProcessSession` on `"NativeTunerStop"` so no root `fmbin` lingers.
- `applyPreference` checks `TunerCommandFormat.shouldApplyPreference(mDriverKind, key)`
  before mapping preferences to `set_spacing`, `set_region`,
  `set_soft_mute`, `set_notch_filter`, `set_signal_threshold`,
  `set_antenna` (emitting `onInvalidAntennaError()` on `ERR_UNV_ANT`),
  `auto_af`.
  `setupTunerByPreferences(changed)` reads `SharedPreferences` via `Storage`
  and calls `applyStereoMode` for live stereo edits (3 s timeout). V4L2 also
  reapplies the mode after spacing changes. Startup and live commands use
  `stereoArgument` to send `auto`, `mono` or (on HCI only) `prefer_stereo`.
  The helper ships in the APK. An older helper rejecting the new argument
  triggers normal enable or request error handling.
- `setFrequency`: `HCI_QCOM` only — suppresses a repeated tune within
  `DUPLICATE_TUNE_WINDOW_MS` = 1500 ms (cleared on non-`ok` reply or error),
  uses a 4000 ms timeout so native search cancellation + drain can complete, and
  waits for the hardware `state` patch instead of optimistically updating
  frequency on dispatch `ok`.
- `refreshAudioRoute()`: `HCI_QCOM` only — `slimbus 0` then `slimbus 1` (2000 ms
  timeouts each); restarts the audio transport when the output device
  changes. No-op on V4L2 backends.
- `kill()` → detaches session and runs background graceful stop escalation.

`TunerCommandFormat.java` — package-private command formatter and capability gate:
- `regionName`: 1→eu, 2→jp, 3→jp_wide, 4→us (default `eu`).
- `spacingKhz`: 1→50, 2→100, 3→200 (default `100`).
- `shouldApplyPreference(driver, key)`: filters unsupported controls when `driver.hasKnownCapabilities()`.
- `enable(...)`: formats the atomic `enable` command string, sanitizing unsupported preferences for the active `TunerDriver`.

## service/fm/communication/

`NativeProcessSession.java` (~550 lines) — owns the root process:

- `start(timeoutMs)`: `ProcessBuilder("su")`, writes `exec '<binary>'`
  (shell-quoted), waits on a `CountDownLatch` for
  `{"type":"ready","pid":N,"backend":"..."}` (`backend` overrides
  local sysfs fallback detection in `NativeTunerController`/`FMService` when present).
  Protocol mismatch or pid ≤ 0 → launch failure.
- Threads: `NativeStdout` (parses lines; non-JSON → warn+skip),
  `NativeStderr` (→ logcat `fmbin`; Java bridge logs under `rfm/native`), `NativeProcessWaiter` (exit
  monitor, 50 ms liveness poll).
- Command queue: `ArrayDeque<Request>` + one `activeRequest`; monotonic
  request ids; frame `"<id>\t<command>\n"`; commands containing `\t`,
  `\r`, or `\n` are rejected as invalid framing. Timeouts run on a
  single-threaded scheduled executor.
- `stop(timeoutMs)`: sets `stopping`, fails the queue, writes `shutdown`
  outside the queue, awaits the response, closes stdin, then escalates:
  `kill -TERM <pid>` → `destroy()` → `kill -KILL`. A repeated stop waits
  for the in-flight one (+3500 ms). A failed detached stop logs the failure
  and never signals by name. Name-based cleanup remains in serialized launch
  preparation and the busy-binary installation retry.
- Unexpected exit (after handshake, not a planned stop) fails all pending
  and queued requests and notifies the lifecycle listener.

`NativeEventParser.java`: `state` → validated `RadioStatePatch`
(frequency ≤ 0 → drop; rmssi/sinr outside [-128, 127] → drop, `null` →
`RMSSI_UNKNOWN`/`SINR_UNKNOWN`; country must match `[A-Z]{2}`; pty < 0 → drop;
AF with negatives → drop; PS/RT/RT+ trimmed with newlines → spaces);
`enabled`, `disabled`, and `seek_done` → deliberately ignored (Java command
completion owns enable/disable lifecycle and seek frequency arrives via `state`
patches); `search_progress` → `onSearchProgress`; `search_done` →
`onSearchDone`; `search_failed` → `onSearchFailed`; anything else → warning.

`NativeEventParser` reads `rds.tp` as a boolean when the key is present.
An omitted key preserves the current value. `RadioState.hasTrafficProgramme()`
defaults to false and returns to false on idle. The tuner card shows TP beside
the PS label while the flag is true.

For Qualcomm V4L2, RTC6226, and `HCI_QCOM`, `NativeTunerController.jump()`
takes the displayed frequency from the tune event's `state` patch. The numeric
command reply acknowledges the target and can arrive before or after the event.
Exynos also applies the frequency returned by `jump`.

`Request.java` — command object: `command` + `timeout` (default 1000 ms),
fluent `onResponse`/`onError`, `fire`/`fireError`. Per-command timeouts
used by `NativeTunerController`: `init` 10000, `enable`/`disable` 5000,
`setfreq` 4000 on HCI (1000 otherwise), `seekhw` 4000, `jump` 4000 on HCI
(1500 otherwise), `searchhw` 6000 on HCI (4000 otherwise), `slimbus` 2000 ms.

The HCI scan start timer begins at dispatch, before writing stdin. Queue time
is excluded. Rust handles `searchhw` synchronously. The remaining cancellation
drain (up to 2000 ms from cancellation, including time spent awaiting its ACK)
precedes mute and tune transmission. After tune submission the band-edge wait
gets a fresh 2000 ms. Mute, tune, scan submission and error-path unmute use raw
transmits without another completion wait. One additional 2000 ms command
window provides margin for those calls, locks, scheduling and both pipe
directions. These costs have no hard upper bound. The separate 60 s inactivity
watchdog runs during scanning.

HCI terminal events can precede the start reply. The session consumes the
first terminal outcome and ignores late replies by request ID. If startup
times out while still owned, queue cancellation before the next request so
a late start can release mute. Events lack wire IDs. Rust still handles the
cancel tail and pre-acceptance events after a retry is dispatched.

## service/audio/

- `AudioOutput.java` — output device enum (`HEADPHONES`, `SPEAKER`).
- `AudioService.java` (abstract) — `AudioManager`, `mSampleRate` 44100,
  `mBufferSize` 16384, `mAudioSource` 1998 (the unofficial FM source);
  `getAudioRecorder()` (stereo PCM16, `STATE_INITIALIZED` check);
  `requestForFocus(boolean)` — the only AudioFocus point
  (`AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK`, `STREAM_MUSIC`); `getOutput()` /
  `setOutput(AudioOutput)` and `setPreRollEnabled` hooks.
- `RoutedAudioPolicy.java` — output-routing contract for `RoutingAudioService`:
  `applyRoute(enabled, output, updateVolume)`,
  `onMusicVolumeChanged(output)`, `getOutput(requestedOutput)`,
  `afterOutputChanged(output)`.
- `QualcommRoutedAudio.java` — Qualcomm `RoutedAudioPolicy` implementation:
  `AudioManager.setParameters` (`fm_status` reset check, `fm_volume`,
  `fm_mute=0`, `fm_routing=<DEVICE_OUT_FM | DEVICE_OUT_SPEAKER |
  DEVICE_OUT_WIRED_HEADSET>`, `handle_fm`), hidden `AudioSystem` device masks
  via reflection with fallback, `fm_volume` gain computation
  (`getStreamVolumeDb` on API ≥ 28, linear index below), framework route
  (`setCommunicationDevice`/`clearCommunicationDevice` on API ≥ 31 and
  `setSpeakerphoneOn`), V4L2 `FOR_MEDIA` force-use, and `HCI_QCOM`-only Slimbus
  refresh callback.
- `SamsungS610Audio.java` — Samsung Exynos S610 `RoutedAudioPolicy`:
  `g_fmradio_mute`, `g_fmradio_enable`, `AudioSystem.setForceUse(FOR_FM=8)`
  speaker routing (direct call with root `set_force_use` fallback in `fmbin`
  when `MODIFY_AUDIO_ROUTING` is denied), and scaled 0..15 hardware volume
  updates via `HardwareVolumeController` (`NativeTunerController.setVolume`
  with completion callback). Distinguishes requested vs confirmed applied
  volume (`getAppliedVolume()`) using strict generation matching so
  failed/stale updates roll back deduplication without corrupting capture gain.
- `AudioRouteController.java` + `AudioOutputDevices.java` — pure JVM-tested
  routing state machine owned by `AudioService` (shared by `RoutingAudioService`
  and `LightAudioService`). Takes `ConnectedDevices` snapshots from
  `AudioManager.getDevices(GET_DEVICES_OUTPUTS)` so initial `AudioDeviceCallback`
  bursts and input/output duplicates never trigger spurious switches. Resolves
  initial route on playback start (`HEADPHONES` if wired, else `SPEAKER`),
  switches `SPEAKER -> HEADPHONES` on wired plug-in (preserving `BLUETOOTH` when
  a wire is plugged in as an antenna), falls back to `HEADPHONES` on Bluetooth
  disconnect when wired headphones are connected, and handles disconnect with no
  remaining headset according to `audio_stop_on_disconnect` (`STOP_PLAYBACK` vs
  `SWITCH_TO_SPEAKER`).
- `BluetoothPcmBridge.java` — non-blocking `AudioTrack` (`MODE_STREAM`,
  `setPreferredDevice`) fed from `RoutingAudioService`'s `TYPE_FM_TUNER` capture
  loop when `AudioOutput.BLUETOOTH` is active.
- `RoutingAudioService.java` (API ≥ 26) — owns audio focus, hidden
  `VOLUME_CHANGED_ACTION` listener, Bluetooth PCM bridge lifecycle, and FM capture
  (`AudioRecord` 48000 Hz stereo PCM16 with `setPreferredDevice(TYPE_FM_TUNER)`
  found by `findFmTunerInputDevice`; Samsung Exynos also tries source `11`,
  `fmradio_recoding=on/off`, `MediaSession` volume bypass, and
  `compensateExynosVolume` guarded by `ExynosGainCompensationTracker` across
  `recordBufferShorts` drain transitions); `Fm2RecordPcm` thread feeds both
  `PcmRecorderSession` and `BluetoothPcmBridge`. Delegates low-level output
  routing and volume updates to its `RoutedAudioPolicy`. Does not run a duplicate
  recording progress timer.
- `LightAudioService.java` (API < 26 loopback) — `AudioRecord` (source
  1998, 44100) → `AudioTrack` (`STREAM_MUSIC`) loop on a thread; the same
  `PcmRecorderSession.append()` sits on the capture path; same pre-roll;
  retains `FOR_MEDIA` speaker toggle (and `HCI_QCOM` Slimbus callback if used).
  Each worker owns and releases both devices. Stop detaches its history and
  unblocks native I/O asynchronously. Partial output writes advance by shorts.
  Both capture paths append once per read and use the same queued writer.

The routed reader is shared by history, recording and the Bluetooth bridge.
On API 30+ the service adds the microphone foreground type before opening it
and drops it on failure or last close. A cold request needs RECORD_AUDIO and
a visible activity or a direct notification/widget action. Android can still
deny promotion. When playback starts in the background with pre-roll enabled,
`RoutingAudioService` defers pre-roll silently (`RecordError.captureDeferred`)
instead of showing an error toast and activates it via
`RFMApplication.VisibilityListener` → `retryDeferredPreRoll()` on the next
`0 → 1` activity visibility transition (guarded against duplicate readers,
retry loops after genuine errors, missing permission, disabled history, or
teardown). Explicit recording starts still require immediate eligibility and
report failures visibly. On API 29+ the recording callback and active
configuration query check client silencing for this session. Failure preserves
partial PCM and discards history. Quiet samples alone carry no such information.

## service/recording/

Data flow:

```text
AudioService capture thread
  -> PcmRecorderSession (ring buffer + rdsHistory)
  -> FmPcmWriter thread (bounded queue, backpressure)
  -> IFMRecorder.record(short[], int)          (PCM)
  -> RecordService.writePcm                    (encode + write)
  -> RecordingListener (marshaled to main looper in FMService)
     -> RadioState.applyRecording* + FMNotificationManager + EventListener
RDS: FMService.onInternalStateChanged -> updateRds(RdsSnapshot)
  -> PcmRecorderSession.updateRds (PCM position, 1s throttle on signal-only changes)
  -> RecordService.recordRds -> RfmMetadataCodec (RFM1) -> RecordingMetadataIO
```

- `PcmFormat.java` — `PCM16_STEREO_44100` and `PCM16_STEREO_48000` with
  `sampleRateHz()`, `channelCount()`, and `matches(sampleRateHz, channelCount)`
  used to configure and validate capture, pre-roll, and recorders.
- `IAudioRecordable` — `startRecord(IFMRecorder)`, `stopRecord()`,
  `updateRds(RdsSnapshot)`; implemented by both audio services.
- `IFMRecorder` — `startRecord(initialDurationMillis)`, `record(short[],
  int)`, `recordRds(positionMillis, RdsSnapshot)` (default no-op),
  `stopRecord()`.
- `RecordingListener.java` — typed recording lifecycle callbacks
  (`onRecordingStarted`, `onRecordingProgress`, `onRecordingCompleted`,
  `onRecordingFailed`).
- `RecordingResult.java` — immutable value object carrying size, duration,
  display path/name, and audio URI/path.
- `PcmRecorderSession.java` (~300 lines) — PCM ring buffer sized
  `sampleRate × channels × preRollSeconds` (pre-roll =
  `C.Config.RECORDING_PRE_ROLL_SECONDS` = 5 s, opt-in via
  `recording_save_past`); `rdsHistory` is a deque of
  `RdsChange{sample, snapshot}` pruned to one baseline before the oldest
  retained PCM. `start(recorder)` snapshots history, replays RDS relative
  to the recording start, then streams PCM through the `FmPcmWriter`
  thread (`ArrayBlockingQueue` of 256 chunks, FINISH marker). `stop()`
  drains the queue before `stopRecord()`. `clearHistory()` only when idle.
  Snapshot creation and file/encoder startup remain synchronous. A full queue
  applies backpressure. RDS updates use an independent metadata lock. Finish
  detaches the list before flushing, serializing or notifying listeners.
- `RecordService.java` (abstract) — state machine
  IDLE/RECORDING/FINISHING/DONE. `startRecord` creates the file via
  `RecordingStorage.create()` and invokes `RecordingListener.onRecordingStarted(...)`. `record()` passes PCM to the selected writer and emits
  `onRecordingProgress(...)` when accepted PCM crosses a whole second.
  `RadioState` keeps that duration for the controls and widget. The recording
  notification uses the same count. The UI has no independent clock.
  `stopRecord()` flushes the encoder,
  closes streams, `RecordingTarget.commit()`/`abort()`,
  and notifies `onRecordingCompleted(RecordingResult)` or
  `onRecordingFailed(IOException)`. Duration =
  max(initialDuration, acceptedPcmSamples/sampleRate/2). A PCM write error stops further writes.
  Finalization reports write, encoder drain, and stream close errors and discards the failed file.
- `RecordRawService.java` — WAV (mono or stereo): writes a 44-byte header at start,
  downmixes stereo PCM to mono when configured, patches chunk sizes at stop, and
  appends the `rfmr` RIFF chunk with `RFM1` metadata.
- `RecordLameService.java` — MP3 through `LameMp3Encoder` (CBR 96–320 kbps,
  quality 5, 1 or 2 channels; JNI selects `MONO` + `lame_encode_buffer` for mono
  and `JOINT_STEREO` + `lame_encode_buffer_interleaved` for stereo); `flush()`
  with a 7200 buffer on finalization, then prepends ID3v2.3 (`TIT2`, `TDRC`,
  `TENC`, and `PRIV` `com.vlad805.fmradio.rfm1`) before `commit()`.
- `LameMp3Encoder.java` — JNI wrapper for `libmp3encoder`
  (`nativeInit` / `nativeEncodeInterleaved` / `nativeFlush` /
  `nativeClose`).
- `RecordOpusService.java` — `.opus` (`audio/ogg`), mono or stereo VBR at
  48–160 kbps. `OggOpusEncoder` feeds the capture sample rate, channel count, and
  bitrate to libopusenc and writes complete Ogg pages to the recording stream. On
  finalization, `OggOpusTagRewriter` injects `RFM_META=<Base64(RFM1)>` into
  `OpusTags` and updates subsequent page sequence numbers and Ogg CRC-32 without
  touching audio packets.
- `RfmMetadata.java` / `RfmMetadataEvent.java` / `RfmMetadataCodec.java` / `WaveformAccumulator.java` —
  compact binary `RFM1` format: 10-byte little-endian header (`"RFM1"`, `uint16 version=1`,
  `uint32 uncompressedSize` capped at 4 MiB) + unconditional zlib payload containing
  `uint16 waveformCount` + `uint8[waveformCount]` peaks (0..255, target 240 bins) +
  `uint32 eventCount` + delta-encoded events (`uint32 timeMs`, `uint16 changedMask`,
  only changed fields for frequency, PI, PTY, TP, stereo, RMSSI, SINR, country, PS, RT, RT+).
- `RecordingMetadataIO.java` / `OggOpusTagRewriter.java` / `OggCrc32.java` —
  container-level readers/writers for WAV `rfmr`, MP3 ID3v2 `PRIV`, and Ogg Opus `OpusTags`.
- `RecordingStorage.java` — target factory: directory/filename templates
  from `recording_directory_template` and `recording_filename_template` via
  `RecordSchemaHelper.prepareString`. Legacy dollar templates remain unused.
  Temporary files live in `cacheDir/recordings`. API ≥ 29 →
  MediaStore (`Music/RFM-Recordings/…`, IS_PENDING, copy after recording),
  below → direct file. Sanitizing rejects `..`, `/`, `\`.
  `requiresStoragePermission()`: `< Q` only. `deletePublished()` via ContentResolver or file (canonical
  path check).
- `RecordingTarget.java` — temp → published lifecycle;
  `commitToFile()` (rename with copy fallback),
  `commitToMediaStore()`.
- `RdsSnapshot.java` holds frequency, PS, RT, PI and the complete immutable
  `RtPlusInfo`. Snapshot equality includes every populated RT+ field.

## Favorites

Storage: JSON files in `getExternalFilesDir()/favorites/<name>.json`
(`{"items":[{"frequency":…,"title":…}]}`); the active list name is the
`SharedPreferences` key `favorites_list_current` (default `"default"`). No SQLite.

- In-process singleton: `FavoriteController.get(context)` maintains a
  `CopyOnWriteArraySet<OnFavoritesChangeListener>` and an in-memory frequency →
  title map rebuilt on `reload()` and `save()`.
- `MainActivity`, `FavoritesView`, `FavoriteListsBottomSheet`, and `FMService`
  share the singleton; all mutations (`save`, `setCurrentFavoriteList`,
  `addList`, `renameList`, `removeList`, `importList`,
  `replaceCurrentListStations`) automatically notify listeners.
- Import: `FavoriteController.importList` (JSON) or
  `FavoriteListTransferHelper` via `FavoriteListsBottomSheet` (ZIP via `ZipInputStream`, multiple lists).
- Export: single list or all lists as ZIP via SAF (`ACTION_CREATE_DOCUMENT`).
- A completed hardware search (`EventListener.onSearchDone`) replaces the
  current list via `FavoriteController.replaceCurrentListStations(...)`.
- `FavoriteStation(JSONObject)` defaults the frequency to **108100** —
  outside the EU band; malformed JSON silently produces it.

## UI

- `MainActivity` — startup gates: `Utils.isRootEnvironmentAvailable()` (checks
  for `su` only) and `TunerDriverDetector.isDeviceSupported()`; failure →
  `StartupBlockedActivity` (two reasons: root required / unsupported device).
  Uses `RadioClient` (bound in `onStart()`, unbound in `onStop()`) and
  `FavoriteController.get(this)`. On `SET_INITIAL`, evaluate `app_auto_startup`
  once when `IDLE`. The retired power preference is ignored. Active reception
  stays NORMAL through Home, disconnect and resume. In `onStop()`, if
  `HW_SEARCH` is active while finishing or changing
  configurations, cancels search and dismisses `mSearchProgress` (and
  `onDestroy()` also dismisses `mSearchProgress` to avoid `WindowLeaked`).
  Runtime permissions: recording (`RECORD_AUDIO`, storage when needed) with a
  "don't ask again → open settings" flow; playback `RECORD_AUDIO` only for
  API < 26 (`LightAudioService`). Menu: settings, speaker (`toggleSpeaker()`), about.
  Station scan (`hwSearch`) lives in the `FavoritesView` header bar.
- `FavoriteListsBottomSheet` — Material 3 `BottomSheetDialogFragment` list
  manager opened from `FavoritesView`, using `FavoriteController.get(this)` and
  `FavoriteListTransferHelper`: switch active list, create/rename/remove,
  export (single JSON or all as ZIP), and import (JSON or ZIP via SAF
  `ActivityResultLauncher`).
- `SettingsActivity` — hosts `PreferencesFragment`; binds `RadioClient` in
  `onStart()`/`onStop()` to observe `EventListener.onInvalidAntennaError()` →
  toast.
- `RecordingsActivity` — Material 3 folder browser (`Music/RFM-Recordings`)
  with pluralized folder recording counts, file sort selector (`recordings_sort`),
  long-press context menus (folder delete, file share/rename/delete), MediaStore
  `RecoverableSecurityException` handling, and trim job execution. Delegates the
  persistent wrap-content bottom sheet (`include_recording_player_sheet.xml`)
  with scrim — mini-player bar (collapsed) and player/trim drawer (expanded) —
  to `RecordingPlayerController`. `RecordingPlayerController` reuses
  `include_tuner_display.xml` + `include_rt_plus_overlay.xml` via
  `RecordingTunerBinder` to replay embedded `RFM1` RDS/signal/stereo events live
  alongside `WaveformView` (scrubbing, multi-row frequency-labeled station-switch
  markers, and interactive trim range handles), Prev/Play-Pause/Next controls,
  `±0.2s` trim steppers, preview, and `⋮` Share/Rename/Trim/Export Video/Delete
  menu. `RecordingVideoExporter` + `EglSurfaceRenderer` export recordings with
  `RFM1` metadata as `960×720` H.264+AAC MP4 videos (`Movies/RFM-Recordings`)
  rendering `export_video_frame.xml` offscreen with animations disabled.
  Background playback is backed by `RecordingPlaybackService` (`mediaPlayback`
  foreground service with `MediaStyle` Prev/Play-Pause/Next/Stop notification).
  Trimming uses `RecordingTrimmer` (`WavTrimmer` lossless PCM, `Mp3Trimmer`
  lossless MPEG frames, `OpusTrimmer` via `OggOpusDecoder` + `OggOpusEncoder`)
  with automatic `RFM1` metadata/waveform slicing and Save-as-Copy or
  Replace-Original modes. Live FM (`FMService.enable()`) and local playback
  (`RecordingAudioPlayer`) are mutually exclusive and pause on
  `ACTION_AUDIO_BECOMING_NOISY`. Uses `RecordingAudioPlayer` (`MediaPlayer` for
  WAV/MP3/API 29+ Opus, and `OggOpusDecoder` JNI + `AudioTrack` for API 23–28
  Opus).
- `RecordingDeleteActivity` — dialog activity (noHistory, excludeFromRecents)
  with self-contained `EXTRA_*` keys; deletes
  audio via `RecordingStorage.deletePublished`, cancels the
  notification.
- Views: `RadioUIView` (Material 3 card with `RollingFrequencyView` odometer digit
  display, PS/RT/PTY/PI, long-press RT copy, animated TP/TA/MS badges, RT+ toggle
  and scrollable overlay of click-to-copy fields with localized labels, statuses),
  `FrequencyDialView` (custom Canvas drum-style horizontal frequency dial themed via
  Material 3 `MaterialColors` with fling physics, haptic ticks, glowing favorite
  markers with scrub preview pill; band/spacing from `BandUtils`),
  `FavoritesView`/`FavoritesRecyclerView`/`FavoritePanelAdapter` (Material 3
  2/3-column preset grid controlled by `app_favorites_columns`, observing
  `FavoriteController` on attach/detach, showing filled bookmark state with
  tap-to-rename when the active frequency is already saved, and delegating station
  selection and add-current-station requests via `OnStationActionListener` to
  `MainActivity`), `SignalStrength.levelForRmssi` (thresholds −105/−91/−81/−71/−61 →
  five bars). `MainControlsView` owns the main screen's transport deck animations,
  power button progress/color state, and animated `MONO/STEREO`, `AF`, and `REC`
  Material pills (`applyPillStyle`: `ChangeBounds` + color interpolation).
  `AudioOutputBottomSheet` presents headphones/speaker/Bluetooth switching via a
  Material 3 `BottomSheetDialog` (`bottom_sheet_audio_output`) with live
  `AudioDeviceCallback` updates for wired headset availability and connected
  Bluetooth sink name, `SignalInspectorController`
  owns `SignalHistoryBuffer` (80 samples), the live stacked SINR/RMSSI
  `SignalGraphView` inspector bottom sheet (`bottom_sheet_signal_inspector`), and
  `extended_signal_info` polling (350 ms while open, 2000 ms normal),
  `StationScanCoordinator` manages the band scan dialog/progress flow and tunes
  non-empty scan results (`FMService` owns pre-scan frequency restoration on
  cancel, failure, and empty scan completion), and
  `RadioPermissionHelper` encapsulates recording and legacy playback runtime
  permission requests.

## Settings

`PreferencesFragment` inflates declarative XML preferences from
`res/xml/preferences.xml` (backed by `res/values/arrays.xml`). The preference
theme uses `res/layout/pref_row.xml` for section links and settings, with
themed circular icons and a trailing Material switch for toggle settings.
Section navigation slides and fades the list with a horizontal Material
shared-axis transition. Back reverses the motion under the fixed toolbar.
The stereo list delegates persistence to `Storage` so displaying an effective
fallback never overwrites the saved mode. `StereoMode.effectiveFor` maps
`prefer_stereo` to auto unless `supportsPreferStereo()` is true. The detector
uses the last known backend while off. Unknown drivers offer auto and mono.

The fragment applies `TunerDriver` capability gating (disabling unsupported options and
filtering Exynos to narrow 76–90 MHz Japan band), antenna numeric validation,
pre-roll warning/permission prompt, and version check clicks in Java.
The update check reads `latest` from GitHub Pages' `app_version.json`.
The Update button opens the GitHub release page from `latest.url`.
Categories: Tuner, RDS, Recording, App, Notifications, Info. Store: standard
AndroidX `DefaultSharedPreferences` wrapped by typed getters/setters on
`Storage.get(context)` (retaining `applicationContext`). Low-level storage
details (decimal strings for UI-bound `ListPreference`/`EditTextPreference`
numeric keys vs native primitives for internal non-UI keys) are encapsulated
inside `Storage.java`.

| Key | Default | Meaning |
| --- | --- | --- |
| `tuner_region` | `"1"` (1) | 1=EU, 2=JP std, 3=JP wide, 4=US |
| `tuner_spacing` | `"2"` (2) | 1=50, 2=100, 3=200 kHz |
| `tuner_stereo_mode` | `"auto"` | `auto`, `prefer_stereo` (HCI only), `mono`. Missing, mistyped or invalid values use auto. Migrate the old Boolean once (true to auto, false to mono). |
| `tuner_soft_mute` | true | weak-signal attenuation |
| `tuner_notch_filter` | `"0"` (0) | 0=Auto, 1=Low, 2=High EMI notch filter |
| `tuner_antenna` | `"0"` (0) | 0 headphones, 1 internal |
| `tuner_signal_threshold` | `"weak"` | `very_weak` / `weak` / `strong` / `very_strong` seek sensitivity |
| `rds_auto_af` | false | automatic AF jump |
| `rds_ct_display` | `"time"` | RDS CT display mode: `"hidden"`, `"time"`, `"full"` |
| `recording_directory_template` | `{year}-{month}-{date}` | directory template |
| `recording_filename_template` | `RFM-{year}{month}{date}-{hour}{minute}{second}-{frequency}` | filename template (`{year}`, `{month}`, `{date}`, `{hour}`, `{minute}`, `{second}`, `{frequency}`, `{pi}`, `{counter}`) |
| `recording_format` | `"mp3"` | `"mp3"`, `"opus"`, `"wav"` (`RecordingFormat`) |
| `recording_bitrate_mp3` | `"192"` (192) | MP3 CBR kbps (`96`/`128`/`160`/`192`/`256`/`320`) |
| `recording_bitrate_opus` | `"96"` (96) | Opus VBR kbps (`48`/`64`/`80`/`96`/`128`/`160`) |
| `recording_channels` | `"2"` (2) | 2=Stereo, 1=Mono |
| `recording_pre_roll_seconds` | `"0"` (0) | pre-roll PCM RAM buffer: 0/5/10/15/30 s (confirm + mic permission) |
| `recording_disable_auto_af` | true | temporarily suppress Auto-AF during active recording |
| `recording_show_notify` | true | recording progress notification |
| `app_auto_startup` | false | start audio on app launch |
| `audio_stop_on_disconnect` | true | stop playback vs fall back to speaker when active headset disconnects |
| `app_button_notification` | `"seek"` | notification prev/next action (`step` / `seek` / `favorites`, `ButtonAction`) |
| `app_button_widget` | `"seek"` | widget prev/next action (`step` / `seek` / `favorites`, `ButtonAction`) |
| `app_button_headset` | `"seek"` | headset media next/prev action (`step` / `seek` / `favorites`, `ButtonAction`) |
| `notification_show_ps` | true | PS in the notification title |
| `diagnostics_logging` | false | opt-in 16 MB RAM logcat ring buffer (`screen_diagnostics`) |
| `frequency_last` | 87500 | internal native `int`, restored on enable |
| `detected_backend` | `""` | internal `String`, persisted `TunerDriver` name |
| `bin_version_native` | — | internal native `int`, installed fmbin version |
| `bin_apk_update_time` | — | internal native `long`, APK `lastUpdateTime` when fmbin was installed |

`SharedPreferences` changes reach `FMService` through its strong-referenced
`OnSharedPreferenceChangeListener` → `setupTunerByPreferences` (when `ENABLED`),
notification refresh (`notification_show_ps`), pre-roll toggle, and diagnostic
log collector start/stop (`diagnostics_logging`).

## Build

`app/build.gradle`: `applicationId` `com.vlad805.fmradio` (debug suffix
`.dev`), minSdk 23, targetSdk 34, compileSdk 37, Java 11, ABI filters
`armeabi-v7a`/`arm64-v8a`, NDK `29.0.14033849`, CMake `3.22.1`.
`externalNativeBuild` points at `src/main/cpp` (MP3 and Opus encoders). FM backend
integration: task `buildFmbinNative` (Exec → `fmbin-rs/build.sh`) →
`verifyNativeAssets` (asserts `fmbin-armv7a`/`fmbin-aarch64` in assets) →
`preBuild`. The `universalDebug` variant packages both ABIs. Each release
flavor (`armv7` or `arm64`) filters the JNI libraries and excludes the other
ABI’s `fmbin` from assets. Both release APKs share the application ID and
version, use R8, and support signing through `ANDROID_RELEASE_*`. Permissions: `INTERNET`, `RECORD_AUDIO`, `MODIFY_AUDIO_SETTINGS`,
`FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_MEDIA_PLAYBACK`, `POST_NOTIFICATIONS`,
`READ_MEDIA_AUDIO`, `READ/WRITE_EXTERNAL_STORAGE` (scoped by `maxSdkVersion`), `READ_PHONE_STATE`.

## JVM Unit Tests

`app/src/test/java/…` (JUnit4): `RadioStateTest` (clear semantics + pure
reducers `applyStatus`, `applyFrequency`, `applyPatch`, recording/speaker
masks), `RadioClientTest` (pending command FIFO queue, disconnect cleanup,
immediate `SET_INITIAL` snapshot), `FavoriteControllerTest` (listener
notifications, cached `getFavoriteTitle`, `replaceCurrentListStations`, list
switch/rename/remove), `NativeEventParserTest` (typed `FMEventCallback`
dispatch, validation, partial RT+, duplicate lifecycle suppression),
`SignalStrengthTest` (RMSSI thresholds → bars), `RequestTest` (dispatch),
`FMNotificationManagerTest` (playback title/body precedence, compact actions,
`RecordingResult` tags, channel ids),
`TunerCommandFormatTest` (atomic enable command, region/spacing mapping),
`TunerDriverDetectorTest` (allowlist + handshake backend resolution),
`TunerDriverCapabilitiesTest` (backend capability flags + `BandUtils`
limits/spacing), `StorageTest` (string-backed UI preference parsing, native
type round-trips, `ClassCastException` safety, and `preferences.xml` ↔
`Storage` key/default parity), `AudioSelectionTest` (API/backend matrix),
`AudioLifecycleTest` (start/stop ordering, idempotent teardown),
`AudioRouteControllerTest` (initial route, offline plug/unplug, callback dedup, wired plug/unplug, BT antenna preservation, disconnect stop vs speaker fallback, manual selection validation),
`QualcommRoutedAudioTest` (parameter order, `fm_status` reset, V4L2
`FOR_MEDIA` vs `HCI_QCOM` Slimbus, loopback speaker toggle),
`RoutingAudioServiceTest`, `SamsungS610AudioTest`, `PcmFormatTest`
(stereo formats, mismatch rejection, routed V4L2 48 kHz),
`PcmRecorderSessionTest` (pre-roll wrap, partial history, live-only, RDS
ordering, signal throttling, backpressure), `RfmMetadataCodecTest` (RFM1 delta encoding,
zlib round-trip, slicing), `WaveformAccumulatorTest`, `RecordingMetadataIOTest`
(WAV/MP3/Opus container round-trips + Ogg CRC32), `RecordingStorageTest` (path containment and template validation),
`RecordingEncodingTest` (stereo-to-mono downmix, size/min estimates, `RecordingFormat`),
`ByteRingBufferTest` (16 MB RAM diagnostic log ring buffer wrapping/tail retention),
`DiagnosticLogCollectorTest` (50-line preview formatting and retention).
No instrumented tests.

## Dead Code and Traps Inventory

1. `service/streaming/` — empty directory.
2. `FavoriteStation` JSON default 108100 kHz.
3. `AudioService.mAudioSource = 1998` — an unofficial FM source constant;
   device-dependent.
4. Hidden APIs via reflection (`AudioSystem.DEVICE_OUT_*`, `setForceUse`)
   and `AudioManager.setParameters("fm_…")` — vendor-dependent by design.
5. `LightAudioService` writes to `PcmRecorderSession` synchronously on the
   audio thread.
6. Debug builds always reinstall `fmbin` (`isObsolete()` includes
   `BuildConfig.DEBUG`) — frequent binary copies are expected during
   debugging.
7. `Utils.runAsRoot` has a 15-second shell timeout.
8. Bridge success matching is `data.startsWith("ok")`; the `ok` field is
   unused (see `NativeTunerController`).
