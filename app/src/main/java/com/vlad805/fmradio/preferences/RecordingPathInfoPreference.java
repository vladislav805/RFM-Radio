package com.vlad805.fmradio.preferences;

import android.content.Context;
import android.util.AttributeSet;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.preference.PreferenceViewHolder;

import com.vlad805.fmradio.R;

/**
 * Structured recording path variable reference with a live resolved path preview.
 */
public class RecordingPathInfoPreference extends DescriptionPreference {
	@Nullable
	private String mPreviewPath;

	public RecordingPathInfoPreference(@NonNull final Context context) {
		super(context);
		setLayoutResource(R.layout.pref_recording_path_info);
	}

	public RecordingPathInfoPreference(@NonNull final Context context, @Nullable final AttributeSet attrs) {
		super(context, attrs);
		setLayoutResource(R.layout.pref_recording_path_info);
	}

	public RecordingPathInfoPreference(
			@NonNull final Context context,
			@Nullable final AttributeSet attrs,
			final int defStyleAttr
	) {
		super(context, attrs, defStyleAttr);
		setLayoutResource(R.layout.pref_recording_path_info);
	}

	public RecordingPathInfoPreference(
			@NonNull final Context context,
			@Nullable final AttributeSet attrs,
			final int defStyleAttr,
			final int defStyleRes
	) {
		super(context, attrs, defStyleAttr, defStyleRes);
		setLayoutResource(R.layout.pref_recording_path_info);
	}

	public void setPreviewPath(@Nullable final String previewPath) {
		mPreviewPath = previewPath;
		notifyChanged();
	}

	@Override
	public void onBindViewHolder(@NonNull final PreferenceViewHolder holder) {
		super.onBindViewHolder(holder);
		final TextView previewView = (TextView) holder.findViewById(R.id.recording_path_preview);
		if (previewView != null) {
			previewView.setText(
					mPreviewPath != null
							? mPreviewPath
							: getContext().getString(R.string.pref_recording_preview_invalid)
			);
		}
	}
}
