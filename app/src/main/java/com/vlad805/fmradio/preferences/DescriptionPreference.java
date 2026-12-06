package com.vlad805.fmradio.preferences;

import android.content.Context;
import android.util.AttributeSet;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.preference.Preference;
import androidx.preference.PreferenceViewHolder;

import com.vlad805.fmradio.R;

/**
 * Non-interactive helper text rendered outside grouped preference cards.
 */
public class DescriptionPreference extends Preference {
	public DescriptionPreference(@NonNull final Context context) {
		super(context);
		init();
	}

	public DescriptionPreference(@NonNull final Context context, @Nullable final AttributeSet attrs) {
		super(context, attrs);
		init();
	}

	public DescriptionPreference(
			@NonNull final Context context,
			@Nullable final AttributeSet attrs,
			final int defStyleAttr
	) {
		super(context, attrs, defStyleAttr);
		init();
	}

	public DescriptionPreference(
			@NonNull final Context context,
			@Nullable final AttributeSet attrs,
			final int defStyleAttr,
			final int defStyleRes
	) {
		super(context, attrs, defStyleAttr, defStyleRes);
		init();
	}

	private void init() {
		setLayoutResource(R.layout.pref_description);
		setSelectable(false);
		setPersistent(false);
		setIconSpaceReserved(false);
	}

	@Override
	public void onBindViewHolder(@NonNull final PreferenceViewHolder holder) {
		super.onBindViewHolder(holder);
		holder.setDividerAllowedAbove(false);
		holder.setDividerAllowedBelow(false);
	}
}
