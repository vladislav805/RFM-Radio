package com.vlad805.fmradio.enums;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import java.util.Locale;

/**
 * Display mode for RDS Clock Time (CT) on the main tuner display.
 */
public enum RdsCtDisplayMode {
	HIDDEN("hidden"),
	TIME_ONLY("time"),
	FULL("full");

	private final String mPreferenceValue;

	RdsCtDisplayMode(@NonNull final String preferenceValue) {
		mPreferenceValue = preferenceValue;
	}

	@NonNull
	public String getPreferenceValue() {
		return mPreferenceValue;
	}

	@NonNull
	public static RdsCtDisplayMode fromPreferenceValue(@Nullable final String raw) {
		if (raw == null) {
			return TIME_ONLY;
		}

		final String normalized = raw.trim().toLowerCase(Locale.US);

		switch (normalized) {
			case "hidden":
				return HIDDEN;

			case "full":
				return FULL;

			case "time":
			default:
				return TIME_ONLY;
		}
	}
}
