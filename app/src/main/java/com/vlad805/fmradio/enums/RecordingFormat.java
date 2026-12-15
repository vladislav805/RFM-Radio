package com.vlad805.fmradio.enums;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import java.util.Locale;

/**
 * Container/codec format selected for live FM recording.
 */
public enum RecordingFormat {
	MP3("mp3", "mp3", "audio/mpeg"),
	OPUS("opus", "opus", "audio/ogg"),
	WAV("wav", "wav", "audio/wav");

	private final String mPreferenceValue;
	private final String mExtension;
	private final String mMimeType;

	RecordingFormat(
			@NonNull final String preferenceValue,
			@NonNull final String extension,
			@NonNull final String mimeType
	) {
		mPreferenceValue = preferenceValue;
		mExtension = extension;
		mMimeType = mimeType;
	}

	@NonNull
	public String getPreferenceValue() {
		return mPreferenceValue;
	}

	@NonNull
	public String getExtension() {
		return mExtension;
	}

	@NonNull
	public String getMimeType() {
		return mMimeType;
	}

	@NonNull
	public static RecordingFormat fromPreferenceValue(@Nullable final String raw) {
		if (raw == null) {
			return MP3;
		}

		final String normalized = raw.trim().toLowerCase(Locale.US);

		switch (normalized) {
			case "opus":
				return OPUS;

			case "wav":
				return WAV;

			case "mp3":
			default:
				return MP3;
		}
	}
}
