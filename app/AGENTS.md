# app/ — Java/Android Auto-Context

Android application of RFM-Radio. Java root:
`app/src/main/java/com/vlad805/fmradio/` (~75 files). `FMService` runs in the
main app process (single-process mode); the app requires root and a supported
FM tuner.
Debug application id: `com.vlad805.fmradio.dev`.

## Package Map

| Package | Role |
| --- | --- |
| (root) | `Storage` — typed `SharedPreferences` wrapper, `Storage.Key`, defaults; `Utils`, `UtilsLocalization` |
| `activity/` | `MainActivity` (entry, gates, lifecycle coordinator), `OnboardingActivity` (first-launch 3-step wizard: root, `fmbin --probe`, permissions), `SettingsActivity`, `AboutActivity`, `RecordingsActivity`, `RecordingDeleteActivity`, `StartupBlockedActivity` |
| `recordings/` | `RecordingsRepository`, `RecordingItem`, `DirectoryListing`, `RecordingsAdapter`, `RecordingPlayerController`, `RecordingPlaybackService`, `RecordingAudioPlayer`, `OggOpusDecoder` (JNI), `RecordingTunerBinder`, `trim/` (`WavTrimmer`, `Mp3Trimmer`, `OpusTrimmer`, `RecordingTrimmer`), `export/` (`RecordingVideoExporter`, `EglSurfaceRenderer`) |
| `controller/` | `RadioServiceController` (local binder contract), `RadioClient` (`ServiceConnection` wrapper + command queue), `StateListener`, `EventListener`, `StationScanCoordinator` (band scan dialogs & persistence), `FavoriteController` (in-process singleton), `FavoritesStore`, `FavoritesDatabase` (SQLite), `RadioState` (pure reducers + `SET_*` masks), `TunerStatus` |
| `service/` | `FMService` — the orchestrator (`LocalBinder` + external `ACTION_*` entry points); `FMNotificationManager` — notification channels and playback/recording presentation |
| `service/audio/` | `AudioOutput`, `AudioSelection`, `AudioLifecycle`, `RoutedAudioPolicy`, `QualcommRoutedAudio`, `SamsungS610Audio`, `AudioService` (abstract), `RoutingAudioService` (API ≥ 26), `LightAudioService` |
| `service/fm/` | Contract: `FMEventCallback` (typed), `RadioStatePatch`, `RecordError` |
| `service/fm/communication/` | `NativeProcessSession`, `NativeEventParser`, `Request` |
| `service/fm/implementation/` | `NativeTunerController`, `TunerCommandFormat` |
| `service/recording/` | `PcmFormat`, `RecordingListener`, `RecordingResult`, WAV/MP3/Opus recording, RDS snapshots, storage |
| `fragments/` | `PreferencesFragment` — declarative `res/xml/preferences.xml` + backend capability gating |
| `view/` | `RadioUIView`, `MainControlsView`, `RollingFrequencyView`, `FrequencyDialView`, `SignalInspectorController`, `SignalGraphView`, `SpectrumGraphView`, `SignalHistoryBuffer`, `AudioOutputBottomSheet`, `BottomSheetUtils`, `WaveformView`, `FavoritesView`, `SignalStrength`, adapters |
| `models/`, `helper/`, `enums/`, `preferences/` | JSON models, `RadioPermissionHelper`, `TunerDriverDetector`, utilities, `TunerDriver` enum (with backend capability flags), `BandUtils` |

`service/streaming/` is an empty leftover. `app/src/main/cpp/` builds the JNI recording encoders `libmp3encoder.so` (LAME) and `libopusencoder.so` (libopus and libopusenc).

## FMService — Orchestrator

`service/FMService.java`. Runs in-process with hybrid `Started + Bound`
lifecycle (`START_NOT_STICKY`). UI talks to it directly via `FMService.LocalBinder`
(`RadioServiceController`) wrapped by `RadioClient`; external OS entry points
(`FMNotificationManager` `PendingIntent`s and `CallReceiver`) use
`FMService.ACTION_START`, `ACTION_STOP`, `ACTION_RECORD_START`,
`ACTION_RECORD_STOP`, and `ACTION_NOTIFICATION_SEEK` (`EXTRA_SEEK_DIRECTION`).
`FMService.isTunerActive()` exposes a `volatile boolean` reflecting an active
tuner status (not `IDLE`, `ROOT_ACCESS_DENIED`, or `FATAL_ERROR`) so
`CallReceiver` avoids starting an idle or failed service.

Key flows:

- **Single source of truth (`mState`)**: `FMService` owns the sole `RadioState`
  instance (initialized with `Storage.getLastFrequency()` in `onCreate()`),
  mutated strictly on the main looper (`runOnMainThread(...)`). All
  `FMEventCallback` and `RecordingListener` callbacks marshal onto the main
  thread before reducing `mState` via `applyStatus` / `applyFrequency` /
  `applyPatch` / `applyRecording*` / `applyForceSpeaker` and running side
  effects in `onInternalStateChanged(mode)`. `addStateListener()` delivers an
  immediate synchronous `RadioState.INITIAL_SNAPSHOT_MASK` (`SET_INITIAL`).
- **Enable chain**: `enable()` is idempotent (ignores `INSTALLING`..`ENABLED`),
  promotes the service via `startService(ACTION_START)`, and runs
  `prepareBinary() → INSTALLED → launch() → LAUNCHED → attachAudioService() +
  enable() → ENABLED → onEnabled() + startForeground()`.
  `ROOT_ACCESS_DENIED` and `FATAL_ERROR` clean up scan ownership, pending
  pre-scan restoration, audio, and tuner and call `stopSelf()`.
- **Playback session teardown (`stopPlaybackSession()`)**: separated from
  `onDestroy()` so calling `disable()` while `MainActivity` stays bound does
  not leave a zombie `fmbin`. Stops recording and audio (clearing
  `mAudioService`/`mAudioLifecycle`), disables and terminates `fmbin`
  (`mTunerDriver.disable()` / `kill()`), resets `mState` to `TunerStatus.IDLE`
  (clearing RDS/signal while keeping last frequency), calls
  `stopForeground(true)` and `stopSelf()`, while keeping `Storage` and
  `FavoriteController` listeners registered until `onDestroy()`.
- `getTunerDriver()`: `TunerDriverDetector` mirrors native detection — checks
  `/sys/class/video4linux/radio0/name` (`iris`/`tavarua` → `V4L2_QCOM`,
  `rtc6226` → `V4L2_RTC6226`, `s610` → `V4L2_EXYNOS`, or fallback to `/dev/radio0`
  when sysfs is absent/SELinux-unreadable) alongside system/vendor paths for
  `libfm-hci.so` (`HCI_QCOM`, also migrating legacy `"HAL_HELIUM"` preference
  values); supported drivers map to `new NativeTunerController(context, kind)`.
- Audio selection: resolved once per session on `LAUNCHED` via
  `AudioSelection.resolve(resolvedDriver, SDK_INT)` and coordinated by
  `AudioLifecycle` (`HCI_QCOM` starts audio before `ENABLE` and stops before
  `DISABLE`; `V4L2_QCOM` starts on `ENABLED` and stops on `DISABLED`/teardown;
  `NONE` creates no hardware audio). Pre-roll preference and current RDS
  snapshot are applied at attachment.
- `setAudioOutput(AudioOutput)` switches `AudioOutput` (`HEADPHONES` /
  `SPEAKER` / `BLUETOOTH`) through `AudioService` (`getOutput()` /
  `setOutput()`) and updates `mState` (`SET_AUDIO_OUTPUT`). All output route
  decisions live in `AudioRouteController` (owned by `AudioService` for both
  `RoutingAudioService` and `LightAudioService`): playback start resolves the
  initial route from `AudioOutputDevices.snapshot()` (`HEADPHONES` when wired
  headphones are plugged in, else `SPEAKER`), plugging wired headphones switches
  `SPEAKER -> HEADPHONES` (leaving `BLUETOOTH` untouched when wires act as an
  antenna), Bluetooth disconnect with wired headphones still plugged in falls
  back to `HEADPHONES`, and disconnect with no remaining headset obeys the live
  `audio_stop_on_disconnect` preference (`STOP_PLAYBACK` calls `FMService.disable()`,
  `SWITCH_TO_SPEAKER` falls back to speaker). `BLUETOOTH`
  mutes the hardware FM output path and reuses `RoutingAudioService`'s
  `TYPE_FM_TUNER` PCM capture loop to stream into `BluetoothPcmBridge`
  (`AudioTrack` with `setPreferredDevice`). Route-specific side effects
  (`FOR_MEDIA` on V4L2, `refreshAudioRoute()` Slimbus restart on `HCI_QCOM`)
  live in the selected audio path/policy.
- Unexpected native exit → `FMEventCallback.onUnexpectedExit(exitCode)` →
  marshaled to main thread in `FMService` → `EventListener.onTunerError(...)` +
  `stopPlaybackSession(false)`.
- Unexpected native `disabled` (e.g. fatal V4L2 event-read `EIO` while `fmbin`
  stays alive) → `NativeEventParser` → `FMEventCallback.onTunerDisabled()`
  (filtered in `NativeTunerController` during explicit `disable()`/`kill()`, and
  ignored in `FMService` unless `status == ENABLED` so startup rollback does not
  double-stop) → `EventListener.onTunerError(...)` + `stopPlaybackSession(false)`.
- `onDestroy()`: tears down any active playback session, ensures
  `mTunerDriver.kill()`, stops and clears `DiagnosticLogCollector`, releases
  `MediaSessionCompat`, unregisters `Storage` and `FavoriteController`
  listeners, clears `StateListener`/`EventListener` sets.
- **Diagnostic logs (`diagnostics/`)**: opt-in via `Storage.Key.DIAGNOSTICS_LOGGING`
  (default `false`) in the dedicated `screen_diagnostics` settings screen. When
  enabled, `FMService` starts a 16 MB RAM ring buffer collector
  (`DiagnosticLogCollector` + `ByteRingBuffer`, root `logcat` filtered to
  FM/audio/runtime tags) on `LAUNCHED` (or immediately on preference toggle while
  active), stops the background `logcat` process on `stopPlaybackSession()` while
  retaining the captured buffer until `onDestroy()`, and releases the buffer
  immediately when the toggle is turned off. The `pref_diagnostics_save` (SAF
  `ACTION_CREATE_DOCUMENT`, streaming ZIP via `exportArchiveToStream()`) and
  `pref_info_diagnostics` (Share sheet via `exportArchive()` + `FileProvider`
  `<cache-path name="diagnostics" />`) buttons and the live 50-line
  `DiagnosticLogPreviewPreference` (polled every 500 ms while the Diagnostics
  screen is resumed, showing compact `HH:mm:ss L/tag: msg` lines) are visible
  only when `diagnostics_logging` is enabled; both export paths pack
  `metadata.txt` + `fm-log.txt` (falling back to a one-shot root `logcat -d`
  snapshot when the ring buffer is empty).
- `MediaSessionCompat`: created in `FMService.onCreate()`, active while
  `ENABLED` (`speed = 1f`), handles Play/Pause/Stop/Skip/Record actions and
  deduplicated station metadata for headset/Bluetooth keys and AVRCP. Intentionally
  not attached to `NotificationCompat.MediaStyle` so RDS PS/RT updates do not
  trigger Android 13+ SystemUI media card re-animations or expose the
  non-functional system output switcher.

## Controller Hierarchy

- `NativeTunerController` (`final`) — the only tuner controller. Owns binary
  install (asset → `/data/data/<pkg>/files/fmbin-<arch>`, chmod 0755, version
  and APK `lastUpdateTime` in `SharedPreferences`; debug builds and mismatched
  APK update times reinstall) and `sendCommand` via the session. Emits all
  lifecycle, frequency, patch, search, antenna, error, and exit notifications
  strictly through typed `FMEventCallback` (no broadcasts, no `stopService`).
  `launch()`: root probe, stop any previous session, `killall fmbin-*`, 5 s
  ready handshake, `init` with 10 s timeout. A cancelled launch cannot publish
  its helper or deliver a late init failure to a replacement session. `enable()` sends one atomic
  `enable` command formatted by `TunerCommandFormat` for the detected
  `TunerDriver` (frequency clamped to `BandUtils` band limits, with unsupported
  preferences sanitized to safe defaults so persisted values never trigger
  startup rollback) plus any supported non-default `set_notch_filter` and
  `set_signal_threshold`. `applyPreference()` likewise skips controls
  unsupported by the detected `TunerDriver`. `disable()` sends `disable` (5 s
  timeout) and then stops the `NativeProcessSession` so no root `fmbin` lingers.
- `TunerCommandFormat` — package-private command formatter and capability gate
  for `regionName`, `spacingKhz`, `shouldApplyPreference`, and the atomic
  `enable` command.
- `Request` — command object; default timeout 1000 ms, per-command overrides
  (init 10 s, enable/disable 5 s, setfreq 4 s on HCI and 1 s otherwise, seekhw 4 s, jump 4 s on HCI and 1.5 s otherwise, searchhw 6 s on HCI and 4 s otherwise,
  slimbus 2 s). On HCI, both `setFrequency` and `jump` wait for the hardware `state` patch rather than reporting success from the dispatch reply, and surface errors on failure/timeout (`setFrequency` also clears the duplicate-tune filter).

## Communication Layer

`NativeProcessSession` owns the root process: `su` + `exec fmbin`, ready
handshake `{"type":"ready","pid":N,"backend":"..."}` (updating
`NativeTunerController`/`FMService` driver kind when sysfs is hidden by SELinux),
serial command queue (`<id>\t<command>\n`; `\t`, `\r`, `\n` are forbidden inside
a command), timeout scheduler, and stop escalation (`shutdown` → stdin close →
TERM → KILL by handshake PID). A failed asynchronous stop only logs the failure.
Native stderr is drained to logcat tag `fmbin`
(while Java bridge events log under `rfm/native`, and other app subsystems use
`rfm/service`, `rfm/audio`, `rfm/record`, `rfm/diag`, `rfm/shell`, `rfm/app`);
stdout is protocol JSON only. `NativeEventParser` validates `state` patches
(frequency > 0, rmssi in [-128, 127], country `[A-Z]{2}`, pty ≥ 0, AF ≥ 0,
PS/RT trimmed, newlines → spaces) and dispatches `onStatePatch`,
`onSearchProgress`, `onSearchDone`, `onSearchFailed`, `onSpectrumPoint`,
`onSpectrumDone`, and `onTunerDisabled` (`disabled`); `enabled` and `seek_done`
are ignored (Java command completion is authoritative for enable lifecycle and
seek frequencies arrive via `state` patches).
`RtPlusInfo` stores a `Map<String, String>` keyed by RT+ content type names.
`NativeEventParser` preserves the keys in `rds.rt_plus`, such as `ITEM.TITLE`
and `INFO.WEATHER`. `RtPlusFields` associates these keys with label resources.
Omitted keys retain
their values. Empty strings clear individual fields and an empty object clears
the RT+ state. The overlay displays populated fields with localized English,
Russian and Polish labels.
`RadioState` stores TP as a boolean, initially false. An omitted `rds.tp`
keeps the current value. A station reset or stopping the tuner clears it.
`RadioUIView` shows TP beside PS when the flag is true. When the station supplies
a country code, the PI line includes its ISO code and flag (e.g. `DE 🇩🇪 · D210`).
For Qualcomm V4L2, RTC6226, and `HCI_QCOM`, `jump` also updates the displayed
frequency through the `state` patch from the tune event. Its numeric reply
acknowledges the target.

## Audio

- `FMService` retains playback foreground status and adds microphone on API 30+
  only for an eligible open of the shared FM reader. Automatic pre-roll capture
  requested during a background playback start defers silently when foreground
  microphone promotion is ineligible (`RecordError.captureDeferred`) and
  recovers automatically via `RFMApplication.VisibilityListener` →
  `RoutingAudioService.retryDeferredPreRoll()` on the next `0 → 1` activity
  visibility transition (without retrying after genuine errors, permission
  denial, pre-roll off, or shutdown). Explicit recording starts and manual
  setting changes still surface errors visibly. Match silencing by session on
  API 29+. A confirmed interruption fails the writer and clears history.
- `RoutingAudioService` (API ≥ 26): owns audio focus, a brief 200 ms silent
  `MODE_STATIC AudioTrack` pulse (`AudioService.pulsePlaybackActivity()`, fired
  on `ENABLED` on Android 12+ so the system assigns `FMService`'s
  `MediaSessionCompat` as the media-button session without holding an `AudioMix`
  wakelock), volume broadcast listener, and FM PCM capture (`AudioRecord` at
  48 kHz stereo with `setPreferredDevice(TYPE_FM_TUNER)`). Delegates vendor
  output routing to `RoutedAudioPolicy` (`QualcommRoutedAudio` or
  `SamsungS610Audio` for Exynos `g_fmradio_*` parameters, hardware volume
  `set_volume`, source 11 capture, `fmradio_recoding`, `VolumeProviderCompat`
  on `FMService`'s `MediaSessionCompat`, and software gain compensation). Does
  not poll recording progress (`RecordService` is the sole progress source).
- `LightAudioService` (API < 26, legacy): `AudioRecord` (source 1998) →
  `AudioTrack` bridge loop at 44.1 kHz with worker-owned devices, retaining `FOR_MEDIA` speaker routing.
- Both implement `IAudioRecordable` (start/stop record, `updateRds`) and feed
  the configurable pre-roll ring buffer (0/5/10/15/30 s) in `PcmRecorderSession`.
- `AudioService.requestForFocus` is the only AudioFocus point
  (`GAIN_TRANSIENT_MAY_DUCK` on `STREAM_MUSIC`).

## Recording

- `FMService.getPreferredRecorder()`: `recording_format` + `recording_bitrate_mp3`/`recording_bitrate_opus` + `recording_channels` prefs →
  `RecordRawService` (WAV, mono/stereo), `RecordLameService` (MP3 96–320 kbps CBR, mono/stereo), or
  `RecordOpusService` (Ogg Opus 48–160 kbps VBR, mono/stereo), passing `FMService`'s `RecordingListener` and initial RDS PI.
- `PcmRecorderSession`: PCM ring buffer (0/5/10/15/30 s pre-roll) plus an RDS-change
  history bound to PCM positions; writer thread with a bounded queue
  (backpressure).
- `RecordService` (abstract): IDLE/RECORDING/FINISHING/DONE state machine,
  independent metadata lock, temp file in `cacheDir/recordings`, publication via `RecordingStorage`
  (MediaStore on API ≥ 29, direct file below), typed `RecordingListener`
  callbacks (`onRecordingStarted`, throttled 750 ms `onRecordingProgress`,
  `onRecordingCompleted(RecordingResult)`, `onRecordingFailed(Throwable)`).
- Embedded `RFM1` metadata: `FMService` `onInternalStateChanged` → `updateRds(RdsSnapshot)` →
  `PcmRecorderSession` (throttles signal-only RMSSI/SINR changes to 1 s) → `RecordService.recordRds`
  + `WaveformAccumulator` (240 peak bins). Encoded via `RfmMetadataCodec` (10-byte `RFM1` header +
  unconditional zlib + delta-encoded events) and embedded before `commit()` via `RecordingMetadataIO`:
  WAV `rfmr` RIFF chunk, MP3 ID3v2.3 `PRIV` (`com.vlad805.fmradio.rfm1`), Ogg Opus `OpusTags`
  (`RFM_META=<Base64>` via `OggOpusTagRewriter`).
- WAV: 44-byte header patched on stop + `rfmr` chunk. MP3: ID3v2.3 tag prepended on finish.

## Favorites

- Stored in SQLite (`favorites.db` via `FavoritesDatabase` implementing
  `FavoritesStore`): tables `favorite_list` (`id`, `name UNIQUE COLLATE NOCASE`)
  and `favorite_station` (`id`, `list_id` with `ON DELETE CASCADE`, `frequency`,
  `title`, `position`). Current list name lives in `SharedPreferences`.
- On startup, `FavoriteController` migrates any leftover JSON files from
  `<externalFilesDir>/favorites/*.json` into SQLite and deletes the migrated
  `.json` files.
- `FavoriteController` (in-process singleton via `FavoriteController.get(context)`):
  `OnFavoritesChangeListener` (`CopyOnWriteArraySet`), cached
  `getFavoriteTitle(int kHz)`, `replaceCurrentListStations(List<FavoriteStation>)`,
  arbitrary non-empty list names (spaces/Unicode/slashes allowed, no control chars,
  max 64 chars), rename/remove (never for `default`), JSON/ZIP import (1 MB limit)
  and export (with filename sanitization).
- `MainActivity`, `FavoritesView`, `FavoriteListsBottomSheet`, and `FMService`
  all share `FavoriteController.get(...)` and subscribe to changes directly.
- `FavoritesRecyclerView` delegates station selection and add-current-station
  requests to `MainActivity` via `OnStationActionListener`.
- Each scan owns its request callbacks. `NativeProcessSession` validates
  `search_done` payloads before clearing `scanRequest` so malformed frames
  cannot consume the terminal slot, arms a bounded 2 s per-scan recovery timer
  if no valid follow-up (`search_done`/`search_failed`/`search_progress`)
  arrives, and cancels that timer on cancel/restart/progress/disconnect.
  `FMService` rechecks scan ownership on the main looper before notifying the
  original listeners and is the single owner of pre-scan station restoration
  (for cancelled, failed, and empty scans, superseded by any newer
  tune/seek/jump/scan/spectrum/stop/error), while `NativeTunerController`
  invalidates the HCI duplicate-tune filter on `hwSearch`/`jump`/`hwSeek`/
  `startSpectrum`/`enable`/`disable`/`kill` so fast restores always reach
  `fmbin`, and `StationScanCoordinator` tunes only non-empty scan results.
- A full hardware search result (`EventListener.onSearchDone`) replaces the
  current list via `FavoriteController.replaceCurrentListStations(...)`.

## UI and Settings

- `MainActivity` gates startup: launches `OnboardingActivity` on first run
  (when `Storage.isOnboardingCompleted()` is false, i.e. neither
  `onboarding_completed` nor `detected_backend` is set). After
  onboarding, verifies `su` present and `TunerDriverDetector.getTunerDriver(this)`
  != `NONE`, else `StartupBlockedActivity`. Binds `RadioClient` in `onStart()` and unbinds in
  `onStop()`. Reception stays in NORMAL across UI transitions. On `SET_INITIAL`
  run `app_auto_startup` once only when `IDLE`. In `onStop()`, cancel/dismiss
  active `HW_SEARCH` when finishing or recreating (also dismissing in
  `onDestroy()` to avoid `WindowLeaked`).
- `SettingsActivity` binds `RadioClient` in `onStart()`/`onStop()` to receive
  `EventListener.onInvalidAntennaError()`.
- Settings (`PreferencesFragment` + `res/xml/preferences.xml` + `res/values/arrays.xml`):
  `tuner_region` (1=EU, 2=JP, 3=JP wide, 4=US), `tuner_spacing` (1=50, 2=100,
  3=200 kHz), `tuner_stereo_mode`, `tuner_soft_mute`, `tuner_notch_filter`,
  `tuner_antenna`, `tuner_signal_threshold`, `rds_auto_af`,
  `recording_directory_template`, `recording_filename_template`,
  `recording_format`, `recording_bitrate_mp3`, `recording_bitrate_opus`,
  `recording_channels`, `recording_pre_roll_seconds`, `recording_disable_auto_af`,
  `recording_show_notify`, `app_auto_startup`, `app_favorites_columns`, `app_theme`,
  `audio_stop_on_disconnect`, `app_button_notification`, `app_button_widget`,
  `app_button_headset`, `notification_show_ps`. Feature availability is driven by
  `TunerDriver` capability flags (`hasKnownCapabilities`, `supportsSoftMute`,
  `supportsNotchFilter`, `supportsAntenna`, `supportsAutoAf`,
  `supportsJapanWide`, `supportsStereoDetection`, `supportsClockTime`, `getJapanStandardUpperKhz`);
  `V4L2_RTC6226` disables no-op `notch_filter`, `antenna`, and `auto_af` controls
  while keeping `soft_mute`, `jp_wide`, stereo detection, and AF
  display; unresolved `NONE` does not disable UI controls.
- Keep recording templates in sync with `RecordSchemaHelper`. Both templates
  support `{year}`, `{month}`, `{date}`, `{hour}`, `{minute}`, `{second}`,
  `{frequency}` and `{pi}`. Only the filename template offers `{counter}`.
- Use `StereoMode` for saved reception policy. Only `supportsPreferStereo()`
  exposes the experimental option. Display and send auto on unsupported or
  unresolved drivers without persisting that fallback. Migrate the old Boolean once (true to auto, false to mono).
  Keep spacing reapplication on V4L2.
- Preference store: standard AndroidX `DefaultSharedPreferences` wrapped by
  typed getters/setters on `Storage.get(context)`; changes reach `FMService`
  via `OnSharedPreferenceChangeListener` (filtered by
  `NativeTunerController.isTunerPreferenceKey`, applied while `ENABLED`).

## Build, Tests, Dead Code

- `app/build.gradle`: minSdk 23, targetSdk 34, ABI filters armeabi-v7a and
  arm64-v8a, NDK 29.0.14033849. `preBuild` runs `fmbin-rs/build.sh` and then
  verifies the `fmbin-*` assets exist. The universal debug APK contains both ABIs.
  The `armv7Release` and `arm64Release` variants each package their own LAME,
  Opus and `fmbin` binaries. The app selects `fmbin` by process bitness.
- JVM tests (`make test-java`): `RadioStateTest`, `RadioClientTest`,
  `FavoriteControllerTest`, `NativeEventParserTest`, `SignalStrengthTest`,
  `RequestTest`, `FMNotificationManagerTest`, `TunerCommandFormatTest`,
  `TunerDriverDetectorTest`, `TunerDriverCapabilitiesTest`, `StorageTest`,
  `AudioSelectionTest`, `AudioLifecycleTest`, `QualcommRoutedAudioTest`,
  `RoutingAudioServiceTest`, `SamsungS610AudioTest`, `PcmFormatTest`,
  `PcmRecorderSessionTest`, `RfmMetadataCodecTest`, `WaveformAccumulatorTest`,
  `RecordingMetadataIOTest`, `RecordingStorageTest`, `NativeTunerProbeTest`,
  `ByteRingBufferTest`, `DiagnosticLogCollectorTest`, `RecordSchemaHelperTest`,
  `FMServiceAutoAfTest`, `RecordingEncodingTest`, `RadioUIViewCtFormatTest`,
  `RollingFrequencyViewTest`, `SignalHistoryBufferTest`.
- Remaining leftovers: `service/streaming/` (empty).

## Critical Android Bridge Traps

- **Success is a string-prefix `"ok"` match on `data`** — the JSON `ok` field
  is ignored (`NativeTunerController.isOkResponse`). Do not rely on `ok`.
- **Duplicate-tune suppression**: HAL `setFrequency` drops repeated tunes
  within 1500 ms (`DUPLICATE_TUNE_WINDOW_MS`).
- **Recorder sample rate comes from the PCM source**: `AudioService.getPcmFormat()`
  returns `PcmFormat.PCM16_STEREO_48000` on `RoutingAudioService` (including
  routed V4L2 on API ≥ 26) and `PcmFormat.PCM16_STEREO_44100` on
  `LightAudioService`; it drives capture validation, pre-roll, WAV headers,
  MP3 encoding, Opus input resampling, and recorded durations.
- **Qualcomm V4L2 RMSSI settle delay**: the `v4l2_qcom` backend waits 750 ms
  (`kMetricSettleMs`) after tune/jump before sampling RMSSI; do not "fix"
  Java-side timing to compensate.

Deep reference: `ARCHITECTURE.md` (same directory) — full package map,
per-class details, notification ids, recording data flow, settings table,
dead-code inventory.
