package com.vlad805.fmradio.preferences;

import android.content.Context;
import android.util.AttributeSet;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.vlad805.fmradio.R;

/**
 * Structured RDS reference block with badges rendered outside preference cards.
 */
public class RdsInfoPreference extends DescriptionPreference {
	public RdsInfoPreference(@NonNull final Context context) {
		super(context);
		setLayoutResource(R.layout.pref_rds_info);
	}

	public RdsInfoPreference(@NonNull final Context context, @Nullable final AttributeSet attrs) {
		super(context, attrs);
		setLayoutResource(R.layout.pref_rds_info);
	}

	public RdsInfoPreference(
			@NonNull final Context context,
			@Nullable final AttributeSet attrs,
			final int defStyleAttr
	) {
		super(context, attrs, defStyleAttr);
		setLayoutResource(R.layout.pref_rds_info);
	}

	public RdsInfoPreference(
			@NonNull final Context context,
			@Nullable final AttributeSet attrs,
			final int defStyleAttr,
			final int defStyleRes
	) {
		super(context, attrs, defStyleAttr, defStyleRes);
		setLayoutResource(R.layout.pref_rds_info);
	}
}
