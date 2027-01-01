package com.vlad805.fmradio;

import android.content.Context;
import android.content.SharedPreferences;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.annotation.VisibleForTesting;
import androidx.preference.PreferenceManager;

import com.vlad805.fmradio.enums.AppTheme;
import com.vlad805.fmradio.enums.ButtonAction;
import com.vlad805.fmradio.enums.RdsCtDisplayMode;
import com.vlad805.fmradio.enums.RecordingFormat;
import com.vlad805.fmradio.enums.StereoMode;
import com.vlad805.fmradio.service.audio.AudioRouteController;

/**
 * Typed settings wrapper around the application's default {@link SharedPreferences}.
 *
 * UI-bound numeric preferences ({@code ListPreference} / {@code EditTextPreference}) are stored as
 * decimal strings by AndroidX Preference and safely parsed internally. Internal non-UI values
 * ({@code LAST_FREQUENCY}, binary metadata, etc.) use native primitive types.
 */
public final class Storage {
	/**
	 * Public preference keys for UI-bound settings defined in {@code res/xml/preferences.xml}.
	 */
	public static final class Key {
		public static final String TUNER_REGION = "tuner_region";
		public static final String TUNER_SPACING = "tuner_spacing";
		public static final String TUNER_ANTENNA = "tuner_antenna";
		public static final String TUNER_STEREO_MODE = "tuner_stereo_mode";
		public static final String TUNER_SOFT_MUTE = "tuner_soft_mute";
		public static final String TUNER_NOTCH_FILTER = "tuner_notch_filter";
		public static final String TUNER_SIGNAL_THRESHOLD = "tuner_signal_threshold";
		public static final String AUDIO_STOP_ON_DISCONNECT = "audio_stop_on_disconnect";

		public static final String RDS_AUTO_AF = "rds_auto_af";
		public static final String RDS_CT_DISPLAY = "rds_ct_display";

		public static final String RECORDING_DIRECTORY = "recording_directory_template";
		public static final String RECORDING_FILENAME = "recording_filename_template";
		public static final String RECORDING_FORMAT = "recording_format";
		public static final String RECORDING_BITRATE_MP3 = "recording_bitrate_mp3";
		public static final String RECORDING_BITRATE_OPUS = "recording_bitrate_opus";
		public static final String RECORDING_CHANNELS = "recording_channels";
		/** Duration (seconds) of recent PCM retained before Record is pressed (0 = off). */
		public static final String RECORDING_PRE_ROLL_SECONDS = "recording_pre_roll_seconds";
		public static final String RECORDING_DISABLE_AUTO_AF = "recording_disable_auto_af";
		public static final String RECORDING_SHOW_NOTIFY = "recording_show_notify";

		public static final String APP_AUTO_STARTUP = "app_auto_startup";
		public static final String APP_FAVORITES_COLUMNS = "app_favorites_columns";
		public static final String APP_THEME = "app_theme";
		public static final String APP_BUTTON_NOTIFICATION = "app_button_notification";
		public static final String APP_BUTTON_WIDGET = "app_button_widget";
		public static final String APP_BUTTON_HEADSET = "app_button_headset";

		public static final String NOTIFICATION_SHOW_RDS = "notification_show_ps";

		public static final String DIAGNOSTICS_LOGGING = "diagnostics_logging";

		private Key() {}
	}

	// Internal non-UI keys (package-private for StorageTest).
	static final String KEY_LAST_FREQUENCY = "frequency_last";
	static final String KEY_DETECTED_BACKEND = "detected_backend";
	static final String KEY_BINARY_VERSION_NATIVE = "bin_version_native";
	static final String KEY_BINARY_APK_UPDATE_TIME = "bin_apk_update_time";
	static final String KEY_FAVORITES_LIST_CURRENT = "favorites_list_current";
	static final String KEY_RECORDINGS_SORT = "recordings_sort";
	static final String KEY_ONBOARDING_COMPLETED = "onboarding_completed";

	// Shared defaults needed by external callers.
	public static final int DEFAULT_LAST_FREQUENCY = 87500;
	public static final int DEFAULT_NOTCH_FILTER = 0;
	public static final String DEFAULT_SIGNAL_THRESHOLD = "weak";
	public static final String DEFAULT_FAVORITES_LIST = "default";

	/** Default values kept alongside their keys (package-private for StorageTest). */
	static final class Default {
		static final int LAST_FREQUENCY = DEFAULT_LAST_FREQUENCY;
		static final int TUNER_REGION = 1;
		static final int TUNER_SPACING = 2;
		static final int TUNER_ANTENNA = 0;
		static final StereoMode TUNER_STEREO_MODE = StereoMode.AUTO;
		static final boolean TUNER_SOFT_MUTE = true;
		static final int TUNER_NOTCH_FILTER = DEFAULT_NOTCH_FILTER;
		static final String TUNER_SIGNAL_THRESHOLD = DEFAULT_SIGNAL_THRESHOLD;
		static final boolean AUDIO_STOP_ON_DISCONNECT = true;

		static final boolean RDS_AUTO_AF = false;
		static final RdsCtDisplayMode RDS_CT_DISPLAY = RdsCtDisplayMode.TIME_ONLY;

		static final String RECORDING_DIRECTORY = "{year}-{month}-{date}";
		static final String RECORDING_FILENAME = "RFM-{year}{month}{date}-{hour}{minute}{second}-{frequency}";
		static final RecordingFormat RECORDING_FORMAT = RecordingFormat.MP3;
		static final int RECORDING_BITRATE_MP3 = 192;
		static final int RECORDING_BITRATE_OPUS = 96;
		static final int RECORDING_CHANNELS = 2;
		/** Pre-roll capture is opt-in (0 = off) because it keeps audio capture active. */
		static final int RECORDING_PRE_ROLL_SECONDS = 0;
		static final boolean RECORDING_DISABLE_AUTO_AF = true;
		static final boolean RECORDING_SHOW_NOTIFY = true;

		static final boolean APP_AUTO_STARTUP = false;
		static final int APP_FAVORITES_COLUMNS = 3;
		static final AppTheme APP_THEME = AppTheme.SYSTEM;
		static final ButtonAction APP_BUTTON_ACTION = ButtonAction.SEEK;

		static final boolean NOTIFICATION_SHOW_RDS = true;

		static final boolean DIAGNOSTICS_LOGGING = false;

		static final String FAVORITES_LIST_CURRENT = DEFAULT_FAVORITES_LIST;

		private Default() {}
	}

	private static volatile Storage sInstance;

	private final SharedPreferences mPreferences;

	@VisibleForTesting
	public Storage(@NonNull final SharedPreferences preferences) {
		mPreferences = preferences;

		if (!preferences.contains(Key.TUNER_STEREO_MODE) && preferences.contains("tuner_stereo")) {
			final StereoMode mode = getPrefBoolean("tuner_stereo", true) ? StereoMode.AUTO : StereoMode.MONO;
			setStereoMode(mode);
		}
	}

	@NonNull
	public static Storage get(@NonNull final Context ctx) {
		Storage instance = sInstance;
		if (instance == null) {
			synchronized (Storage.class) {
				instance = sInstance;
				if (instance == null) {
					final SharedPreferences prefs = PreferenceManager.getDefaultSharedPreferences(
							ctx.getApplicationContext()
					);
					instance = new Storage(prefs);
					sInstance = instance;
				}
			}
		}
		return instance;
	}

	/**
	 * Registers a listener on the underlying {@link SharedPreferences}.
	 * Callers must hold a strong reference to {@code listener} and unregister it when done.
	 */
	public void registerOnChangeListener(
			@NonNull final SharedPreferences.OnSharedPreferenceChangeListener listener
	) {
		mPreferences.registerOnSharedPreferenceChangeListener(listener);
	}

	public void unregisterOnChangeListener(
			@NonNull final SharedPreferences.OnSharedPreferenceChangeListener listener
	) {
		mPreferences.unregisterOnSharedPreferenceChangeListener(listener);
	}

	// --- Tuner preferences (UI-bound) ---

	public int getRegion() {
		return getPrefInt(Key.TUNER_REGION, Default.TUNER_REGION);
	}

	public void setRegion(final int region) {
		putPrefInt(Key.TUNER_REGION, region);
	}

	public int getSpacing() {
		return getPrefInt(Key.TUNER_SPACING, Default.TUNER_SPACING);
	}

	@NonNull
	public StereoMode getStereoMode() {
		return StereoMode.fromPreferenceValue(
				getPrefString(Key.TUNER_STEREO_MODE, Default.TUNER_STEREO_MODE.getPreferenceValue())
		);
	}

	public void setStereoMode(@NonNull final StereoMode mode) {
		putString(Key.TUNER_STEREO_MODE, mode.getPreferenceValue());
	}

	public boolean isSoftMuteEnabled() {
		return getPrefBoolean(Key.TUNER_SOFT_MUTE, Default.TUNER_SOFT_MUTE);
	}

	public int getNotchFilter() {
		return getPrefInt(Key.TUNER_NOTCH_FILTER, Default.TUNER_NOTCH_FILTER);
	}

	@NonNull
	public String getSignalThreshold() {
		return getPrefString(Key.TUNER_SIGNAL_THRESHOLD, Default.TUNER_SIGNAL_THRESHOLD);
	}

	public int getAntenna() {
		return getPrefInt(Key.TUNER_ANTENNA, Default.TUNER_ANTENNA);
	}

	public boolean isStopOnHeadsetDisconnect() {
		return getPrefBoolean(Key.AUDIO_STOP_ON_DISCONNECT, Default.AUDIO_STOP_ON_DISCONNECT);
	}

	@NonNull
	public AudioRouteController.DisconnectBehavior getAudioDisconnectBehavior() {
		return isStopOnHeadsetDisconnect()
				? AudioRouteController.DisconnectBehavior.STOP_PLAYBACK
				: AudioRouteController.DisconnectBehavior.SWITCH_TO_SPEAKER;
	}

	// --- RDS preferences (UI-bound) ---

	public boolean isAutoAfEnabled() {
		return getPrefBoolean(Key.RDS_AUTO_AF, Default.RDS_AUTO_AF);
	}

	@NonNull
	public RdsCtDisplayMode getRdsCtDisplayMode() {
		return RdsCtDisplayMode.fromPreferenceValue(
				getPrefString(Key.RDS_CT_DISPLAY, Default.RDS_CT_DISPLAY.getPreferenceValue())
		);
	}

	// --- Recording preferences (UI-bound) ---

	@NonNull
	public String getRecordingDirectory() {
		return getPrefString(Key.RECORDING_DIRECTORY, Default.RECORDING_DIRECTORY);
	}

	@NonNull
	public String getRecordingFilename() {
		return getPrefString(Key.RECORDING_FILENAME, Default.RECORDING_FILENAME);
	}

	@NonNull
	public RecordingFormat getRecordingFormat() {
		return RecordingFormat.fromPreferenceValue(
				getPrefString(Key.RECORDING_FORMAT, Default.RECORDING_FORMAT.getPreferenceValue())
		);
	}

	public int getRecordingMp3BitrateKbps() {
		return getPrefInt(Key.RECORDING_BITRATE_MP3, Default.RECORDING_BITRATE_MP3);
	}

	public int getRecordingOpusBitrateKbps() {
		return getPrefInt(Key.RECORDING_BITRATE_OPUS, Default.RECORDING_BITRATE_OPUS);
	}

	public int getRecordingBitrateKbps(@NonNull final RecordingFormat format) {
		switch (format) {
			case MP3:
				return getRecordingMp3BitrateKbps();

			case OPUS:
				return getRecordingOpusBitrateKbps();

			case WAV:
			default:
				return 0;
		}
	}

	public int getRecordingChannels() {
		final int raw = getPrefInt(Key.RECORDING_CHANNELS, Default.RECORDING_CHANNELS);
		return raw == 1 ? 1 : 2;
	}

	public int getRecordingPreRollSeconds() {
		return Math.max(0, getPrefInt(Key.RECORDING_PRE_ROLL_SECONDS, Default.RECORDING_PRE_ROLL_SECONDS));
	}

	public boolean isRecordingDisableAutoAfEnabled() {
		return getPrefBoolean(Key.RECORDING_DISABLE_AUTO_AF, Default.RECORDING_DISABLE_AUTO_AF);
	}

	public boolean isRecordingShowNotify() {
		return getPrefBoolean(Key.RECORDING_SHOW_NOTIFY, Default.RECORDING_SHOW_NOTIFY);
	}

	// --- Application & notification preferences (UI-bound) ---

	public boolean isAutoStartupEnabled() {
		return getPrefBoolean(Key.APP_AUTO_STARTUP, Default.APP_AUTO_STARTUP);
	}

	public int getFavoritesColumns() {
		final int cols = getPrefInt(Key.APP_FAVORITES_COLUMNS, Default.APP_FAVORITES_COLUMNS);
		return cols == 2 ? 2 : 3;
	}

	@NonNull
	public AppTheme getAppTheme() {
		return AppTheme.fromPreferenceValue(
				getPrefString(Key.APP_THEME, Default.APP_THEME.getPreferenceValue())
		);
	}

	public boolean isNotificationShowRds() {
		return getPrefBoolean(Key.NOTIFICATION_SHOW_RDS, Default.NOTIFICATION_SHOW_RDS);
	}

	@NonNull
	public ButtonAction getNotificationButtonAction() {
		return getButtonAction(Key.APP_BUTTON_NOTIFICATION);
	}

	@NonNull
	public ButtonAction getWidgetButtonAction() {
		return getButtonAction(Key.APP_BUTTON_WIDGET);
	}

	@NonNull
	public ButtonAction getHeadsetButtonAction() {
		return getButtonAction(Key.APP_BUTTON_HEADSET);
	}

	@NonNull
	private ButtonAction getButtonAction(@NonNull final String key) {
		return ButtonAction.fromPreferenceValue(
				getPrefString(key, Default.APP_BUTTON_ACTION.getPreferenceValue())
		);
	}

	public boolean isDiagnosticLoggingEnabled() {
		return getPrefBoolean(Key.DIAGNOSTICS_LOGGING, Default.DIAGNOSTICS_LOGGING);
	}

	// --- Internal state (non-UI, native types) ---

	public int getLastFrequency() {
		return getInt(KEY_LAST_FREQUENCY, Default.LAST_FREQUENCY);
	}

	public void setLastFrequency(final int frequencyKhz) {
		putInt(KEY_LAST_FREQUENCY, frequencyKhz);
	}

	@NonNull
	public String getDetectedBackend() {
		return getPrefString(KEY_DETECTED_BACKEND, "");
	}

	public void setDetectedBackend(@Nullable final String backendName) {
		putString(KEY_DETECTED_BACKEND, backendName);
	}

	@NonNull
	public String getCurrentFavoriteList() {
		return getPrefString(KEY_FAVORITES_LIST_CURRENT, Default.FAVORITES_LIST_CURRENT);
	}

	public void setCurrentFavoriteList(@NonNull final String listName) {
		putString(KEY_FAVORITES_LIST_CURRENT, listName);
	}

	public int getNativeBinaryVersion() {
		return getInt(KEY_BINARY_VERSION_NATIVE, 0);
	}

	public void setNativeBinaryVersion(final int versionCode) {
		putInt(KEY_BINARY_VERSION_NATIVE, versionCode);
	}

	public long getBinaryApkUpdateTime() {
		return getLong(KEY_BINARY_APK_UPDATE_TIME, 0L);
	}

	public void setBinaryApkUpdateTime(final long updateTimeMs) {
		putLong(KEY_BINARY_APK_UPDATE_TIME, updateTimeMs);
	}

	public int getRecordingsSort() {
		return getInt(KEY_RECORDINGS_SORT, 0);
	}

	public void setRecordingsSort(final int sortOrder) {
		putInt(KEY_RECORDINGS_SORT, sortOrder);
	}

	public boolean isOnboardingCompleted() {
		return getPrefBoolean(KEY_ONBOARDING_COMPLETED, false) || !getDetectedBackend().isEmpty();
	}

	public void setOnboardingCompleted(final boolean completed) {
		mPreferences.edit().putBoolean(KEY_ONBOARDING_COMPLETED, completed).apply();
	}

	// --- Validation & low-level parsing helpers ---

	/**
	 * Returns true if {@code rawValue} trims to a valid non-negative decimal integer.
	 */
	public static boolean isValidNonNegativeInt(@Nullable final String rawValue) {
		if (rawValue == null) {
			return false;
		}
		final String trimmed = rawValue.trim();
		if (trimmed.isEmpty()) {
			return false;
		}
		try {
			return Integer.parseInt(trimmed) >= 0;
		} catch (final NumberFormatException e) {
			return false;
		}
	}

	/**
	 * Safely parses a decimal string stored by an AndroidX {@code ListPreference} or
	 * {@code EditTextPreference}, returning {@code defaultValue} on null, blank, or invalid input.
	 */
	static int parsePrefInt(@Nullable final String rawValue, final int defaultValue) {
		if (rawValue == null) {
			return defaultValue;
		}
		final String trimmed = rawValue.trim();
		if (trimmed.isEmpty()) {
			return defaultValue;
		}
		try {
			return Integer.parseInt(trimmed);
		} catch (final NumberFormatException e) {
			return defaultValue;
		}
	}

	private int getPrefInt(@NonNull final String key, final int defaultValue) {
		try {
			return parsePrefInt(mPreferences.getString(key, null), defaultValue);
		} catch (final ClassCastException e) {
			try {
				return mPreferences.getInt(key, defaultValue);
			} catch (final ClassCastException ignored) {
				return defaultValue;
			}
		}
	}

	private void putPrefInt(@NonNull final String key, final int value) {
		mPreferences.edit().putString(key, String.valueOf(value)).apply();
	}

	private int getInt(@NonNull final String key, final int defaultValue) {
		try {
			return mPreferences.getInt(key, defaultValue);
		} catch (final ClassCastException e) {
			try {
				return parsePrefInt(mPreferences.getString(key, null), defaultValue);
			} catch (final ClassCastException ignored) {
				return defaultValue;
			}
		}
	}

	private void putInt(@NonNull final String key, final int value) {
		mPreferences.edit().putInt(key, value).apply();
	}

	private long getLong(@NonNull final String key, final long defaultValue) {
		try {
			return mPreferences.getLong(key, defaultValue);
		} catch (final ClassCastException e) {
			try {
				return mPreferences.getInt(key, (int) defaultValue);
			} catch (final ClassCastException ignored) {
				return defaultValue;
			}
		}
	}

	private void putLong(@NonNull final String key, final long value) {
		mPreferences.edit().putLong(key, value).apply();
	}

	@NonNull
	private String getPrefString(@NonNull final String key, @NonNull final String defaultValue) {
		try {
			final String val = mPreferences.getString(key, defaultValue);
			return val != null ? val : defaultValue;
		} catch (final ClassCastException e) {
			return defaultValue;
		}
	}

	private void putString(@NonNull final String key, @Nullable final String value) {
		mPreferences.edit().putString(key, value).apply();
	}

	private boolean getPrefBoolean(@NonNull final String key, final boolean defaultValue) {
		try {
			return mPreferences.getBoolean(key, defaultValue);
		} catch (final ClassCastException e) {
			return defaultValue;
		}
	}
}
