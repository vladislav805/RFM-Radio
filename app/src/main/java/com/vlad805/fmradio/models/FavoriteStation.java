package com.vlad805.fmradio.models;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

/**
 * Favorite FM station entry (frequency in kHz and user-defined title).
 */
public class FavoriteStation {
	private int mFrequency;
	private String mTitle;

	public FavoriteStation(final int frequency, @Nullable final String title) {
		mFrequency = frequency;
		mTitle = title != null ? title : "";
	}

	public FavoriteStation(final int frequency) {
		this(frequency, "");
	}

	public int getFrequency() {
		return mFrequency;
	}

	@NonNull
	public String getTitle() {
		return mTitle;
	}

	public void setFrequency(final int frequency) {
		mFrequency = frequency;
	}

	public void setTitle(@Nullable final String title) {
		mTitle = title != null ? title : "";
	}
}
