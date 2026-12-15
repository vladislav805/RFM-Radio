package com.vlad805.fmradio.preferences;

import android.annotation.SuppressLint;
import android.content.Context;
import android.util.AttributeSet;
import android.view.MotionEvent;
import android.view.View;
import android.widget.ScrollView;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.preference.PreferenceViewHolder;

import com.vlad805.fmradio.R;

import java.util.Objects;

/**
 * Scrollable monospace preview of the latest diagnostic log lines inside Settings.
 */
public class DiagnosticLogPreviewPreference extends DescriptionPreference {
	private static final int AUTO_SCROLL_BOTTOM_SLOP_PX = 48;

	@Nullable
	private String mLogText;
	@Nullable
	private ScrollView mScrollView;
	@Nullable
	private TextView mTextView;

	public DiagnosticLogPreviewPreference(@NonNull final Context context, @Nullable final AttributeSet attrs) {
		super(context, attrs);
		setLayoutResource(R.layout.pref_diagnostic_log_preview);
	}

	public void setLogText(@Nullable final String logText) {
		if (Objects.equals(mLogText, logText)) {
			return;
		}

		mLogText = logText;

		if (mTextView == null) {
			return;
		}

		final boolean stickToBottom = isNearBottom();
		applyText(mTextView);

		if (stickToBottom) {
			scrollToBottom();
		}
	}

	@Override
	@SuppressLint("ClickableViewAccessibility")
	public void onBindViewHolder(@NonNull final PreferenceViewHolder holder) {
		super.onBindViewHolder(holder);

		mScrollView = (ScrollView) holder.findViewById(R.id.diagnostic_log_scroll);
		mTextView = (TextView) holder.findViewById(R.id.diagnostic_log_preview);

		if (mScrollView != null) {
			mScrollView.setOnTouchListener((v, event) -> {
				final int action = event.getActionMasked();

				if (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_MOVE) {
					if (v.canScrollVertically(-1) || v.canScrollVertically(1)) {
						v.getParent().requestDisallowInterceptTouchEvent(true);
					}
				} else if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
					v.getParent().requestDisallowInterceptTouchEvent(false);
				}

				return false;
			});
		}

		if (mTextView != null) {
			applyText(mTextView);
			scrollToBottom();
		}
	}

	private void applyText(@NonNull final TextView target) {
		if (mLogText != null && !mLogText.isEmpty()) {
			target.setText(mLogText);
		} else {
			target.setText(R.string.pref_diagnostics_live_log_empty);
		}
	}

	private boolean isNearBottom() {
		if (mScrollView == null || mScrollView.getChildCount() == 0) {
			return true;
		}

		final View content = mScrollView.getChildAt(0);
		return content.getBottom() - (mScrollView.getHeight() + mScrollView.getScrollY()) <= AUTO_SCROLL_BOTTOM_SLOP_PX;
	}

	private void scrollToBottom() {
		if (mScrollView == null) {
			return;
		}

		final ScrollView scrollView = mScrollView;
		scrollView.post(() -> {
			if (scrollView.getChildCount() == 0) {
				return;
			}

			final int targetY = Math.max(0, scrollView.getChildAt(0).getHeight() - scrollView.getHeight());
			scrollView.scrollTo(0, targetY);
		});
	}
}
