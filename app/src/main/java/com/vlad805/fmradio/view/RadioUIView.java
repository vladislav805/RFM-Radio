package com.vlad805.fmradio.view;

import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.animation.ValueAnimator;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.graphics.Color;
import android.text.SpannableStringBuilder;
import android.text.Spanned;
import android.text.style.ForegroundColorSpan;
import android.transition.ChangeBounds;
import android.transition.Fade;
import android.transition.TransitionManager;
import android.transition.TransitionSet;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.TableLayout;
import android.widget.TextView;

import androidx.annotation.NonNull;
import androidx.annotation.StringRes;
import androidx.core.content.ContextCompat;
import androidx.interpolator.view.animation.FastOutSlowInInterpolator;

import com.google.android.material.card.MaterialCardView;
import com.google.android.material.color.MaterialColors;
import com.vlad805.fmradio.R;
import com.vlad805.fmradio.Storage;
import com.vlad805.fmradio.Utils;
import com.vlad805.fmradio.UtilsLocalization;
import com.vlad805.fmradio.controller.RadioState;
import com.vlad805.fmradio.enums.RdsCtDisplayMode;
import com.vlad805.fmradio.enums.TunerDriver;
import com.vlad805.fmradio.helper.TunerDriverDetector;
import com.vlad805.fmradio.helper.Toast;
import com.vlad805.fmradio.models.RtPlusFields;
import com.vlad805.fmradio.models.RtPlusInfo;
import com.vlad805.fmradio.preferences.BandUtils;
import com.vlad805.fmradio.service.recording.RdsSnapshot;

import java.util.Map;

/**
 * UI binder/controller for the tuner frequency, RDS metadata, and RT+ overlay.
 */
public final class RadioUIView {
	private final Context mContext;
	private final Storage mStorage;
	private final RollingFrequencyView mFrequencyView;
	private final TextView mRdsCt;
	private final TextView mRdsPs;
	private final TextView mRdsRt;
	private final TextView mRdsPty;
	private final ViewGroup mRdsMetaRow;
	private final TextView mRdsTp;
	private final TextView mRdsTa;
	private final TextView mRdsMs;
	private final TextView mRdsPtyLabel;
	private final TextView mRdsPi;

	private final View mRtPlusOverlay;
	private final TableLayout mRtPlusFields;
	private final Map<String, String> mRtPlusLabels;
	private RtPlusInfo mDisplayedRtPlus = RtPlusInfo.EMPTY;

	private final MaterialCardView mBtnToggleRtPlus;
	private final View mBtnCloseRtPlus;
	private boolean mRtPlusButtonVisible = false;

	private boolean mShowRtPlusMode = false;
	private boolean mStatusShown;
	private String mLastPtyText = "";
	private String mLastPtyKindLabel = "";
	private String mLastDisplayedPty = "";
	private String mLastPtyLabel = "";
	private String mLastPsText = "";
	private String mLastPiText = "";
	private String mLastRawCt = "";
	private String mLastCtText = "";
	private RdsCtDisplayMode mCtDisplayMode = RdsCtDisplayMode.TIME_ONLY;
	private String mLastRtText = "";
	private String mLastMsText = "";
	private boolean mShowingEmptyRt = true;
	private int mLastFrequencyKhz = -1;
	private ValueAnimator mRtAppendAnimator;

	public RadioUIView(final View root) {
		mContext = root.getContext();
		mStorage = Storage.get(mContext);
		mCtDisplayMode = resolveEffectiveCtDisplayMode();

		mFrequencyView = root.findViewById(R.id.frequency_mhz);
		mRdsCt = root.findViewById(R.id.frequency_ct);
		updateClockTimeDisplay("");
		mRdsPs = root.findViewById(R.id.frequency_ps);
		mRdsRt = root.findViewById(R.id.frequency_rt);
		mRdsPty = root.findViewById(R.id.frequency_pty);
		mRdsMetaRow = root.findViewById(R.id.frequency_ps_meta_row);
		mRdsTp = root.findViewById(R.id.frequency_tp);
		mRdsTa = root.findViewById(R.id.frequency_ta);
		mRdsMs = root.findViewById(R.id.frequency_ms);
		mRdsPtyLabel = root.findViewById(R.id.frequency_pty_label);
		mRdsPi = root.findViewById(R.id.frequency_pi);

		mRtPlusOverlay = root.findViewById(R.id.rt_plus_overlay);
		mRtPlusFields = root.findViewById(R.id.rt_plus_fields);
		mRtPlusLabels = RtPlusFields.localizedLabels(mContext.getResources());

		mBtnToggleRtPlus = root.findViewById(R.id.btn_toggle_rt_plus);
		mBtnToggleRtPlus.setOnClickListener(v -> setRtPlusMode(!mShowRtPlusMode));

		mBtnCloseRtPlus = root.findViewById(R.id.btn_close_rt_plus);
		if (mBtnCloseRtPlus != null) {
			mBtnCloseRtPlus.setOnClickListener(v -> setRtPlusMode(false));
		}

		mRdsRt.setOnLongClickListener(v -> {
			if (mLastRtText.isEmpty()) {
				return false;
			}

			copyToClipboard("RT", mLastRtText);
			return true;
		});

		updateRtModeUi();
		clearMetadata();
	}

	private Context getContext() {
		return mContext;
	}

	public final void setRtPlusMode(final boolean showRtPlus) {
		if (mShowRtPlusMode == showRtPlus) {
			return;
		}
		mShowRtPlusMode = showRtPlus;
		updateRtModeUi();
	}

	private void updateRtModeUi() {
		if (mRtPlusOverlay == null) {
			return;
		}
		final FastOutSlowInInterpolator interpolator = new FastOutSlowInInterpolator();
		if (mShowRtPlusMode) {
			mRtPlusOverlay.animate().cancel();
			mRtPlusOverlay.setScaleX(1f);
			mRtPlusOverlay.setScaleY(1f);
			mRtPlusOverlay.setVisibility(View.VISIBLE);
			final Runnable startShowAnim = () -> {
				alignRtPlusOverlay();
				final float pivotX = mBtnCloseRtPlus != null
						? mBtnCloseRtPlus.getLeft() + mBtnCloseRtPlus.getWidth() * 0.5f
						: mRtPlusOverlay.getWidth() * 0.9f;
				final float pivotY = mBtnCloseRtPlus != null
						? mBtnCloseRtPlus.getTop() + mBtnCloseRtPlus.getHeight() * 0.5f
						: 0f;
				mRtPlusOverlay.setPivotX(pivotX);
				mRtPlusOverlay.setPivotY(pivotY);
				mRtPlusOverlay.setScaleX(0.82f);
				mRtPlusOverlay.setScaleY(0.35f);
				mRtPlusOverlay.setAlpha(0f);
				mRtPlusOverlay.animate()
						.scaleX(1f)
						.scaleY(1f)
						.alpha(1f)
						.setDuration(240L)
						.setInterpolator(interpolator)
						.withEndAction(null)
						.start();
			};
			if (mRtPlusOverlay.isLaidOut()) {
				startShowAnim.run();
			} else {
				mRtPlusOverlay.post(startShowAnim);
			}
		} else {
			mRtPlusOverlay.animate().cancel();
			if (mRtPlusOverlay.getVisibility() == View.VISIBLE && mRtPlusOverlay.isLaidOut()) {
				final float pivotX = mBtnCloseRtPlus != null
						? mBtnCloseRtPlus.getLeft() + mBtnCloseRtPlus.getWidth() * 0.5f
						: mRtPlusOverlay.getWidth() * 0.9f;
				final float pivotY = mBtnCloseRtPlus != null
						? mBtnCloseRtPlus.getTop() + mBtnCloseRtPlus.getHeight() * 0.5f
						: 0f;
				mRtPlusOverlay.setPivotX(pivotX);
				mRtPlusOverlay.setPivotY(pivotY);
				mRtPlusOverlay.animate()
						.scaleX(0.82f)
						.scaleY(0.35f)
						.alpha(0f)
						.setDuration(190L)
						.setInterpolator(interpolator)
						.withEndAction(() -> {
							mRtPlusOverlay.setVisibility(View.GONE);
							mRtPlusOverlay.setScaleX(1f);
							mRtPlusOverlay.setScaleY(1f);
							mRtPlusOverlay.setAlpha(1f);
						})
						.start();
			} else {
				mRtPlusOverlay.setVisibility(View.GONE);
			}
		}
	}

	private void alignRtPlusOverlay() {
		if (mRtPlusOverlay == null || mBtnToggleRtPlus == null || mBtnCloseRtPlus == null) {
			return;
		}

		final int[] toggleLoc = new int[2];
		final int[] closeLoc = new int[2];
		mBtnToggleRtPlus.getLocationInWindow(toggleLoc);
		mBtnCloseRtPlus.getLocationInWindow(closeLoc);

		final float deltaY = toggleLoc[1] - closeLoc[1];
		mRtPlusOverlay.setTranslationY(mRtPlusOverlay.getTranslationY() + deltaY);
	}

	private boolean mAnimationsEnabled = true;

	public void setAnimationsEnabled(final boolean enabled) {
		mAnimationsEnabled = enabled;

		if (mFrequencyView != null) {
			mFrequencyView.setAnimationsEnabled(enabled);
		}

		if (!enabled) {
			cancelRtAppendAnimator();
		}
	}

	public void refreshCtDisplayMode() {
		setCtDisplayMode(resolveEffectiveCtDisplayMode());
	}

	public void setCtDisplayMode(@NonNull final RdsCtDisplayMode mode) {
		if (mCtDisplayMode == mode) {
			return;
		}

		mCtDisplayMode = mode;
		updateClockTimeDisplay(mLastRawCt);
	}

	@NonNull
	private RdsCtDisplayMode resolveEffectiveCtDisplayMode() {
		final TunerDriver driver = TunerDriverDetector.getTunerDriver(mContext);

		if (driver.hasKnownCapabilities() && !driver.supportsClockTime()) {
			return RdsCtDisplayMode.HIDDEN;
		}

		return mStorage.getRdsCtDisplayMode();
	}

	/**
	 * Called when frequency has changed externally
	 * @param kHz Frequency in kHz
	 */
	public final void setFrequency(final int kHz) {
		final int spacing = mStorage.getSpacing();
		final boolean is50Khz = spacing == BandUtils.SPACING_50kHz;
		final int direction = (mLastFrequencyKhz > 0 && kHz != mLastFrequencyKhz)
				? (kHz > mLastFrequencyKhz ? 1 : -1)
				: 0;
		mLastFrequencyKhz = kHz;
		mFrequencyView.setTextSizeSp(is50Khz ? 36f : 44f);
		mFrequencyView.setFrequencyText(Utils.getMHz(kHz, is50Khz ? 2 : 1).trim(), direction);
	}

	public final void setRadioState(final RadioState state) {
		bindMetadata(
				state.getPs(),
				state.getRt(),
				state.getRtPlus(),
				state.getPty(),
				state.getPtyn(),
				state.getCt(),
				state.hasTrafficProgramme(),
				state.hasTrafficAnnouncement(),
				state.getMusicSpeech(),
				state.getPi(),
				state.getCountry()
		);
	}

	public final void setSnapshot(final RdsSnapshot snapshot) {
		if (snapshot.getFrequencyKhz() > 0) {
			setFrequency(snapshot.getFrequencyKhz());
		}

		bindMetadata(
				snapshot.getPs(),
				snapshot.getRt(),
				snapshot.getRtPlus(),
				snapshot.getPty(),
				"",
				"",
				snapshot.hasTrafficProgramme(),
				false,
				"",
				snapshot.getPi(),
				snapshot.getCountry()
		);
	}

	private void bindMetadata(
			final String rawPs,
			final String rawRt,
			final RtPlusInfo rawRtPlus,
			final int pty,
			final String rawPtyn,
			final String rawCt,
			final boolean tp,
			final boolean ta,
			final String rawMs,
			final String rawPi,
			final String rawCountry
	) {
		updateRdsMetaBadges(tp, ta, rawMs);
		final String placeholder = getContext().getString(R.string.rds_placeholder);

		final String ps = rawPs != null ? rawPs.trim() : "";
		final String nextPs = ps.isEmpty() ? placeholder : ps;
		if (!nextPs.equals(mLastPsText)) {
			final boolean isContinuation = (
					!mLastPsText.isEmpty() &&
					!mLastPsText.equals(placeholder) &&
					nextPs.startsWith(mLastPsText)
			);
			mLastPsText = nextPs;
			if (isContinuation) {
				mRdsPs.setText(nextPs);
			} else {
				setTextSmooth(mRdsPs, nextPs);
			}
		}

		final String rtText = rawRt != null ? rawRt.trim() : "";
		if (rtText.isEmpty()) {
			mLastRtText = "";
			final int mutedColor = MaterialColors.getColor(
					mRdsRt,
					com.google.android.material.R.attr.colorOnSurfaceVariant,
					ContextCompat.getColor(getContext(), R.color.text_secondary)
			);
			mRdsRt.setTextColor(mutedColor);
			if (!mShowingEmptyRt) {
				mShowingEmptyRt = true;
				cancelRtAppendAnimator();
				setTextSmooth(mRdsRt, getContext().getString(R.string.rds_rt_empty));
			}
		} else {
			mShowingEmptyRt = false;
			final int primaryTextColor = MaterialColors.getColor(
					mRdsRt,
					com.google.android.material.R.attr.colorOnSurface,
					ContextCompat.getColor(getContext(), R.color.text_primary)
			);
			mRdsRt.setTextColor(primaryTextColor);
			if (!rtText.equals(mLastRtText)) {
				final String prevRt = mLastRtText;
				mLastRtText = rtText;
				if (!prevRt.isEmpty() && rtText.startsWith(prevRt)) {
					animateAppendedRt(rtText, prevRt.length(), primaryTextColor);
				} else {
					cancelRtAppendAnimator();
					setTextSmooth(mRdsRt, rtText);
				}
			}
		}

		final RtPlusInfo rtPlus = rawRtPlus != null ? rawRtPlus : RtPlusInfo.EMPTY;
		showRtPlusFields(rtPlus);

		final boolean hasRtPlus = !rtPlus.isEmpty();
		updateRtPlusButtonVisibility(hasRtPlus);

		if (!hasRtPlus && mShowRtPlusMode) {
			setRtPlusMode(false);
		}

		final int region = mStorage.getRegion();
		final String ptyName = UtilsLocalization.getProgramType(getContext(), pty, region);
		final String ptyBase = ptyName != null ? ptyName.trim() : "";
		final String ptyn = rawPtyn != null ? rawPtyn.trim() : "";
		final String ptyPrefix = getContext().getString(R.string.rds_pty_prefix);
		final String ptynPrefix = getContext().getString(R.string.rds_ptyn_prefix);
		if (!ptyn.isEmpty() && !ptyBase.isEmpty()) {
			mLastPtyText = ptyn + " · " + ptyBase;
			mLastPtyKindLabel = ptynPrefix + " · " + ptyPrefix;
		} else if (!ptyn.isEmpty()) {
			mLastPtyText = ptyn;
			mLastPtyKindLabel = ptynPrefix;
		} else if (!ptyBase.isEmpty()) {
			mLastPtyText = ptyBase;
			mLastPtyKindLabel = ptyPrefix;
		} else {
			mLastPtyText = placeholder;
			mLastPtyKindLabel = ptyPrefix;
		}

		if (!mStatusShown) {
			updatePtyDisplay(mLastPtyKindLabel, mLastPtyText);
		}

		mLastRawCt = rawCt != null ? rawCt : "";
		updateClockTimeDisplay(mLastRawCt);

		final String pi = rawPi != null ? rawPi.trim() : "";
		final String country = rawCountry == null
				? ""
				: UtilsLocalization.formatRdsCountry(rawCountry.trim());
		final String nextPi = pi.isEmpty() ? placeholder : (country.isEmpty() ? pi : country + " · " + pi);
		if (!nextPi.equals(mLastPiText)) {
			mLastPiText = nextPi;
			setTextSmooth(mRdsPi, nextPi);
		}
	}

	private void updateRdsMetaBadges(final boolean tp, final boolean ta, final String rawMs) {
		final int tpVis = tp ? View.VISIBLE : View.GONE;
		final int taVis = ta ? View.VISIBLE : View.GONE;
		final String ms = rawMs != null ? rawMs.trim() : "";
		final String nextMsText;
		final String nextMsDesc;
		final int msVis;

		if ("music".equals(ms)) {
			nextMsText = getContext().getString(R.string.rds_ms_music_label);
			nextMsDesc = getContext().getString(R.string.rds_ms_music_description);
			msVis = View.VISIBLE;
		} else if ("speech".equals(ms)) {
			nextMsText = getContext().getString(R.string.rds_ms_speech_label);
			nextMsDesc = getContext().getString(R.string.rds_ms_speech_description);
			msVis = View.VISIBLE;
		} else {
			nextMsText = "";
			nextMsDesc = "";
			msVis = View.GONE;
		}

		final boolean visibilityChanged = (
				mRdsTp.getVisibility() != tpVis ||
				(mRdsTa != null && mRdsTa.getVisibility() != taVis) ||
				(mRdsMs != null && mRdsMs.getVisibility() != msVis)
		);

		if (visibilityChanged && mAnimationsEnabled && mRdsMetaRow != null && mRdsMetaRow.isLaidOut()) {
			final TransitionSet transition = new TransitionSet()
					.setOrdering(TransitionSet.ORDERING_TOGETHER)
					.addTransition(new ChangeBounds())
					.addTransition(new Fade())
					.setDuration(180L)
					.setInterpolator(new FastOutSlowInInterpolator());
			TransitionManager.beginDelayedTransition(mRdsMetaRow, transition);
		}

		mRdsTp.setVisibility(tpVis);

		if (mRdsTa != null) {
			mRdsTa.setVisibility(taVis);
		}

		if (mRdsMs != null) {
			final boolean wasVisible = mRdsMs.getVisibility() == View.VISIBLE;
			mRdsMs.setVisibility(msVis);

			if (msVis == View.VISIBLE) {
				mRdsMs.setContentDescription(nextMsDesc);

				if (!nextMsText.equals(mLastMsText)) {
					mLastMsText = nextMsText;

					if (wasVisible) {
						setTextSmooth(mRdsMs, nextMsText);
					} else {
						mRdsMs.setText(nextMsText);
					}
				}
			} else {
				mLastMsText = "";
			}
		}
	}

	private void updateClockTimeDisplay(final String rawCt) {
		if (mRdsCt == null) {
			return;
		}

		if (mCtDisplayMode == RdsCtDisplayMode.HIDDEN) {
			mLastCtText = "";
			mRdsCt.setVisibility(View.GONE);
			return;
		}

		final String ct = formatClockTimeForDisplay(rawCt, mCtDisplayMode);

		if (ct.isEmpty()) {
			mLastCtText = "";
			mRdsCt.setVisibility(View.INVISIBLE);
		} else {
			mRdsCt.setVisibility(View.VISIBLE);

			if (!ct.equals(mLastCtText)) {
				mLastCtText = ct;
				setTextSmooth(mRdsCt, ct);
			}
		}
	}

	static String formatClockTimeForDisplay(final String rawCt, @NonNull final RdsCtDisplayMode mode) {
		if (mode == RdsCtDisplayMode.HIDDEN || rawCt == null) {
			return "";
		}

		final String trimmed = rawCt.trim();

		if (trimmed.isEmpty()) {
			return "";
		}

		// Wire format from native is "YYYY-MM-DD HH:MM:SS".
		if (trimmed.length() >= 16 && trimmed.charAt(4) == '-' && trimmed.charAt(7) == '-' && trimmed.charAt(10) == ' ') {
			final String timePart = trimmed.substring(11, 16);

			if (mode == RdsCtDisplayMode.TIME_ONLY) {
				return timePart;
			}

			return trimmed.substring(8, 10) + "."
					+ trimmed.substring(5, 7) + "."
					+ trimmed.substring(0, 4) + " "
					+ timePart;
		}

		return trimmed;
	}

	private void updateRtPlusButtonVisibility(final boolean visible) {
		if (mBtnToggleRtPlus == null || mRtPlusButtonVisible == visible) {
			return;
		}

		mRtPlusButtonVisible = visible;
		mBtnToggleRtPlus.animate().cancel();

		if (!mAnimationsEnabled || !mBtnToggleRtPlus.isLaidOut()) {
			mBtnToggleRtPlus.setAlpha(1f);
			mBtnToggleRtPlus.setScaleX(1f);
			mBtnToggleRtPlus.setScaleY(1f);
			mBtnToggleRtPlus.setVisibility(visible ? View.VISIBLE : View.GONE);
			return;
		}

		final FastOutSlowInInterpolator interpolator = new FastOutSlowInInterpolator();

		if (visible) {
			mBtnToggleRtPlus.setAlpha(0f);
			mBtnToggleRtPlus.setScaleX(0.85f);
			mBtnToggleRtPlus.setScaleY(0.85f);
			mBtnToggleRtPlus.setVisibility(View.VISIBLE);
			mBtnToggleRtPlus.animate()
					.alpha(1f)
					.scaleX(1f)
					.scaleY(1f)
					.setDuration(160L)
					.setInterpolator(interpolator)
					.withEndAction(null)
					.start();
		} else {
			mBtnToggleRtPlus.animate()
					.alpha(0f)
					.scaleX(0.85f)
					.scaleY(0.85f)
					.setDuration(140L)
					.setInterpolator(interpolator)
					.withEndAction(() -> {
						mBtnToggleRtPlus.setVisibility(View.GONE);
						mBtnToggleRtPlus.setAlpha(1f);
						mBtnToggleRtPlus.setScaleX(1f);
						mBtnToggleRtPlus.setScaleY(1f);
					})
					.start();
		}
	}

	private void showRtPlusFields(final RtPlusInfo info) {
		if (info.equals(mDisplayedRtPlus)) {
			return;
		}

		mDisplayedRtPlus = info;
		mRtPlusFields.removeAllViews();
		final LayoutInflater inflater = LayoutInflater.from(mContext);

		for (Map.Entry<String, String> field : info.getFields().entrySet()) {
			final View row = inflater.inflate(R.layout.rt_plus_field, mRtPlusFields, false);
			final TextView label = row.findViewById(R.id.rt_plus_field_label);
			final TextView value = row.findViewById(R.id.rt_plus_field_value);
			final String labelText = mRtPlusLabels.get(field.getKey());
			final String valueText = field.getValue();
			label.setText(labelText);
			value.setText(valueText);
			row.setOnClickListener(v -> {
				if (valueText == null || valueText.trim().isEmpty()) {
					return;
				}

				copyToClipboard(labelText != null ? labelText : "RT+", valueText);
			});
			mRtPlusFields.addView(row);
		}
	}

	private void copyToClipboard(final String label, final String value) {
		final ClipboardManager clipboard = (ClipboardManager) mContext.getSystemService(Context.CLIPBOARD_SERVICE);

		if (clipboard != null) {
			clipboard.setPrimaryClip(ClipData.newPlainText(label, value));
			Toast.create(mContext).text(R.string.copied_to_clipboard).show();
		}
	}

	public final void showStatus(@StringRes final int stringRes) {
		mStatusShown = true;
		updatePtyDisplay("SYS", getContext().getString(stringRes));
	}

	public final void hideStatus() {
		mStatusShown = false;
		final String placeholder = getContext().getString(R.string.rds_placeholder);
		final String label = mLastPtyKindLabel.isEmpty()
				? getContext().getString(R.string.rds_pty_prefix)
				: mLastPtyKindLabel;
		updatePtyDisplay(
				label,
				mLastPtyText.isEmpty() ? placeholder : mLastPtyText
		);
	}

	private void updatePtyDisplay(final String label, final String value) {
		if (!label.equals(mLastPtyLabel)) {
			mLastPtyLabel = label;
			setTextSmooth(mRdsPtyLabel, label);
		}
		if (!value.equals(mLastDisplayedPty)) {
			mLastDisplayedPty = value;
			setTextSmooth(mRdsPty, value);
		}
	}

	private void animateAppendedRt(final String fullText, final int oldLen, final int textColor) {
		cancelRtAppendAnimator();
		if (!mAnimationsEnabled || !mRdsRt.isLaidOut() || oldLen >= fullText.length()) {
			mRdsRt.setText(fullText);
			return;
		}
		mRdsRt.animate().cancel();
		mRdsRt.setAlpha(1f);

		final int targetAlpha = Color.alpha(textColor);
		final int rgb = textColor & 0x00FFFFFF;
		final boolean[] cancelled = { false };
		mRtAppendAnimator = ValueAnimator.ofInt(30, targetAlpha);
		mRtAppendAnimator.setDuration(220L);
		mRtAppendAnimator.addUpdateListener(animation -> {
			final int alpha = (int) animation.getAnimatedValue();
			final SpannableStringBuilder ssb = new SpannableStringBuilder(fullText);
			ssb.setSpan(
					new ForegroundColorSpan((alpha << 24) | rgb),
					oldLen,
					fullText.length(),
					Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
			);
			mRdsRt.setText(ssb);
		});
		mRtAppendAnimator.addListener(new AnimatorListenerAdapter() {
			@Override
			public void onAnimationCancel(final Animator animation) {
				cancelled[0] = true;
			}

			@Override
			public void onAnimationEnd(final Animator animation) {
				if (!cancelled[0]) {
					mRdsRt.setText(fullText);
				}
			}
		});
		mRtAppendAnimator.start();
	}

	private void cancelRtAppendAnimator() {
		if (mRtAppendAnimator != null) {
			mRtAppendAnimator.cancel();
			mRtAppendAnimator = null;
		}
	}

	public void release() {
		cancelRtAppendAnimator();

		if (mFrequencyView != null) {
			mFrequencyView.cancelAnimation();
		}

		if (mBtnToggleRtPlus != null) {
			mBtnToggleRtPlus.animate().cancel();
		}
	}

	private void setTextSmooth(final TextView view, final String text) {
		view.setText(text);
		if (!mAnimationsEnabled || !view.isLaidOut()) {
			view.setAlpha(1f);
			return;
		}
		view.animate().cancel();
		view.setAlpha(0.35f);
		view.animate()
				.alpha(1f)
				.setDuration(160L)
				.start();
	}

	public final void clearMetadata() {
		updateRdsMetaBadges(false, false, "");
		mLastRawCt = "";
		mLastCtText = "";
		if (mRdsCt != null) {
			mRdsCt.setVisibility(mCtDisplayMode == RdsCtDisplayMode.HIDDEN ? View.GONE : View.INVISIBLE);
		}
		final String placeholder = getContext().getString(R.string.rds_placeholder);
		cancelRtAppendAnimator();
		if (!placeholder.equals(mLastPsText) && !mLastPsText.isEmpty()) {
			setTextSmooth(mRdsPs, placeholder);
		} else {
			mRdsPs.setText(placeholder);
		}
		mLastPsText = placeholder;

		if (!placeholder.equals(mLastPiText) && !mLastPiText.isEmpty()) {
			setTextSmooth(mRdsPi, placeholder);
		} else {
			mRdsPi.setText(placeholder);
		}
		mLastPiText = placeholder;

		mLastRtText = "";
		final int mutedColor = MaterialColors.getColor(
				mRdsRt,
				com.google.android.material.R.attr.colorOnSurfaceVariant,
				ContextCompat.getColor(getContext(), R.color.text_secondary)
		);
		mRdsRt.setTextColor(mutedColor);
		if (!mShowingEmptyRt) {
			mShowingEmptyRt = true;
			setTextSmooth(mRdsRt, getContext().getString(R.string.rds_rt_empty));
		} else {
			mRdsRt.setText(R.string.rds_rt_empty);
		}
		showRtPlusFields(RtPlusInfo.EMPTY);
		if (mBtnToggleRtPlus != null) {
			mRtPlusButtonVisible = false;
			mBtnToggleRtPlus.animate().cancel();
			mBtnToggleRtPlus.setAlpha(1f);
			mBtnToggleRtPlus.setScaleX(1f);
			mBtnToggleRtPlus.setScaleY(1f);
			mBtnToggleRtPlus.setVisibility(View.GONE);
		}
		setRtPlusMode(false);
		mLastPtyText = placeholder;
		mLastPtyKindLabel = getContext().getString(R.string.rds_pty_prefix);
		if (!mStatusShown) {
			updatePtyDisplay(mLastPtyKindLabel, placeholder);
		}
	}
}
