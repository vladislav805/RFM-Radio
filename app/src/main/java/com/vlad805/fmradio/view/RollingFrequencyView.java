package com.vlad805.fmradio.view;

import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.os.SystemClock;
import android.util.AttributeSet;
import android.util.TypedValue;
import android.view.View;
import android.view.animation.Interpolator;
import android.view.animation.LinearInterpolator;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.content.ContextCompat;
import androidx.core.view.animation.PathInterpolatorCompat;

import com.google.android.material.color.MaterialColors;
import com.vlad805.fmradio.R;

/**
 * Custom frequency display with mechanical odometer-style rolling digit transitions.
 * Uses tabular figures ({@code tnum}) and right-aligned digit diffing so unchanged digits
 * stay rock-solid while changed digits roll smoothly along the vertical axis.
 */
public final class RollingFrequencyView extends View {
    private static final float DEFAULT_TEXT_SIZE_SP = 44f;
    private static final long NORMAL_DURATION_MS = 240L;
    private static final long RAPID_DURATION_MS = 95L;
    private static final long RAPID_UPDATE_THRESHOLD_MS = 140L;
    private static final float STAGGER_STEP = 0.07f;
    private static final float MAX_STAGGER = 0.24f;
    private static final float TRAVEL_FACTOR = 0.78f;
    private static final int MAX_CHARS = 16;

    private final Paint mPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.SUBPIXEL_TEXT_FLAG);
    private final Paint.FontMetrics mFontMetrics = new Paint.FontMetrics();
    private final Interpolator mDigitInterpolator = PathInterpolatorCompat.create(0.2f, 0.9f, 0.2f, 1.0f);
    private final float[] mPrevCharX = new float[MAX_CHARS];
    private final float[] mTargetCharX = new float[MAX_CHARS];
    private final int[] mChangedOrder = new int[MAX_CHARS];

    private float mTextSizeSp = DEFAULT_TEXT_SIZE_SP;
    private String mPrevText = "";
    private String mTargetText = "";
    private float mPrevWidth = 0f;
    private float mTargetWidth = 0f;
    private int mDirection = 0;
    private int mChangedCount = 0;
    private boolean mUseStagger = false;
    private float mRawProgress = 1f;
    private boolean mAnimationsEnabled = true;
    private long mLastUpdateUptimeMs = 0L;
    @Nullable
    private ValueAnimator mAnimator;

    public RollingFrequencyView(@NonNull final Context context) {
        this(context, null);
    }

    public RollingFrequencyView(@NonNull final Context context, @Nullable final AttributeSet attrs) {
        this(context, attrs, 0);
    }

    public RollingFrequencyView(
            @NonNull final Context context,
            @Nullable final AttributeSet attrs,
            final int defStyleAttr
    ) {
        super(context, attrs, defStyleAttr);
        mPaint.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        mPaint.setFontFeatureSettings("tnum");
        mPaint.setLetterSpacing(-0.03f);
        applyTextSizeSp(DEFAULT_TEXT_SIZE_SP);

        if (isInEditMode()) {
            mTargetText = "102.8";
            mPrevText = mTargetText;
            recomputeMeasurements();
        }
    }

    public void setAnimationsEnabled(final boolean enabled) {
        mAnimationsEnabled = enabled;

        if (!enabled) {
            snapToTarget();
        }
    }

    public void setTextSizeSp(final float sp) {
        if (Math.abs(sp - mTextSizeSp) < 0.01f) {
            return;
        }

        applyTextSizeSp(sp);
        recomputeMeasurements();
        requestLayout();
        invalidate();
    }

    /**
     * Updates the displayed frequency text.
     *
     * @param text      Formatted frequency string (e.g. {@code "102.8"} or {@code "103.40"}).
     * @param direction {@code +1} when tuning up, {@code -1} when tuning down, {@code 0} to snap.
     */
    public void setFrequencyText(@NonNull final String text, final int direction) {
        final String next = text.length() > MAX_CHARS ? text.substring(0, MAX_CHARS) : text;

        if (next.equals(mTargetText)) {
            return;
        }

        final long now = SystemClock.uptimeMillis();
        final boolean isRapid = (now - mLastUpdateUptimeMs) < RAPID_UPDATE_THRESHOLD_MS;
        mLastUpdateUptimeMs = now;

        setContentDescription(next);

        final boolean shouldAnimate = (
                mAnimationsEnabled &&
                direction != 0 &&
                !mTargetText.isEmpty() &&
                isLaidOut()
        );

        if (!shouldAnimate) {
            cancelAnimation();
            mPrevText = next;
            mTargetText = next;
            mDirection = 0;
            mRawProgress = 1f;
            recomputeMeasurements();
            requestLayoutIfWidthNeeded();
            invalidate();
            return;
        }

        mPrevText = mTargetText;
        mTargetText = next;
        mDirection = direction > 0 ? 1 : -1;
        mUseStagger = !isRapid;
        recomputeMeasurements();
        computeChangedSlots();

        if (mChangedCount == 0) {
            snapToTarget();
            return;
        }

        cancelAnimation();
        mRawProgress = 0f;

        final long duration = isRapid ? RAPID_DURATION_MS : NORMAL_DURATION_MS;
        mAnimator = ValueAnimator.ofFloat(0f, 1f);
        mAnimator.setDuration(duration);
        mAnimator.setInterpolator(new LinearInterpolator());
        mAnimator.addUpdateListener(animation -> {
            mRawProgress = (float) animation.getAnimatedValue();
            postInvalidateOnAnimation();
        });
        mAnimator.start();
        requestLayoutIfWidthNeeded();
    }

    private void requestLayoutIfWidthNeeded() {
        final float neededWidth = Math.max(mPrevWidth, mTargetWidth) + getPaddingLeft() + getPaddingRight();

        if (!isLaidOut() || neededWidth > getWidth()) {
            requestLayout();
        }
    }

    public void cancelAnimation() {
        if (mAnimator != null) {
            mAnimator.cancel();
            mAnimator = null;
        }
    }

    private void snapToTarget() {
        cancelAnimation();
        mPrevText = mTargetText;
        mPrevWidth = mTargetWidth;
        mDirection = 0;
        mRawProgress = 1f;
        invalidate();
    }

    private void applyTextSizeSp(final float sp) {
        mTextSizeSp = sp;
        final float px = TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_SP,
                sp,
                getResources().getDisplayMetrics()
        );
        mPaint.setTextSize(px);
        mPaint.getFontMetrics(mFontMetrics);
    }

    private void recomputeMeasurements() {
        mPrevWidth = measurePositions(mPrevText, mPrevCharX);
        mTargetWidth = measurePositions(mTargetText, mTargetCharX);
    }

    private float measurePositions(@NonNull final String text, @NonNull final float[] outX) {
        final int len = text.length();

        for (int i = 0; i < len; i++) {
            outX[i] = i == 0 ? 0f : mPaint.getRunAdvance(text, 0, len, 0, len, false, i);
        }

        return len == 0 ? 0f : mPaint.getRunAdvance(text, 0, len, 0, len, false, len);
    }

    private void computeChangedSlots() {
        final int prevLen = mPrevText.length();
        final int targetLen = mTargetText.length();
        final int maxLen = Math.max(prevLen, targetLen);
        int order = 0;

        for (int fromRight = 0; fromRight < maxLen; fromRight++) {
            final int prevIdx = prevLen - 1 - fromRight;
            final int targetIdx = targetLen - 1 - fromRight;
            final char prevChar = prevIdx >= 0 ? mPrevText.charAt(prevIdx) : '\0';
            final char targetChar = targetIdx >= 0 ? mTargetText.charAt(targetIdx) : '\0';

            if (prevChar != targetChar) {
                mChangedOrder[fromRight] = order++;
            } else {
                mChangedOrder[fromRight] = -1;
            }
        }

        mChangedCount = order;
    }

    static float computeSlotProgress(
            final float rawProgress,
            final int changeOrder,
            final int changedCount,
            final boolean useStagger
    ) {
        if (!useStagger || changedCount <= 1 || changeOrder < 0) {
            return clamp01(rawProgress);
        }

        final float totalDelay = Math.min(MAX_STAGGER, STAGGER_STEP * (changedCount - 1));
        final float step = totalDelay / (changedCount - 1);
        final float start = step * changeOrder;
        final float span = 1f - totalDelay;

        return clamp01((rawProgress - start) / span);
    }

    private static float clamp01(final float value) {
        if (value <= 0f) {
            return 0f;
        }

        if (value >= 1f) {
            return 1f;
        }

        return value;
    }

    @Override
    protected void onMeasure(final int widthMeasureSpec, final int heightMeasureSpec) {
        final float maxTextWidth = Math.max(mPrevWidth, mTargetWidth);
        final int desiredWidth = Math.max(
                getSuggestedMinimumWidth(),
                (int) Math.ceil(maxTextWidth) + getPaddingLeft() + getPaddingRight()
        );
        final int desiredHeight = Math.max(
                getSuggestedMinimumHeight(),
                (int) Math.ceil(mFontMetrics.descent - mFontMetrics.ascent) + getPaddingTop() + getPaddingBottom()
        );

        setMeasuredDimension(
                resolveSize(desiredWidth, widthMeasureSpec),
                resolveSize(desiredHeight, heightMeasureSpec)
        );
    }

    @Override
    protected void onDraw(@NonNull final Canvas canvas) {
        super.onDraw(canvas);

        if (mTargetText.isEmpty() && mPrevText.isEmpty()) {
            return;
        }

        final int baseColor = MaterialColors.getColor(
                this,
                com.google.android.material.R.attr.colorOnSurface,
                ContextCompat.getColor(getContext(), R.color.text_primary)
        );
        final int baseAlpha = Color.alpha(baseColor);
        mPaint.setColor(baseColor);

        final float textHeight = mFontMetrics.descent - mFontMetrics.ascent;
        final float baseline = (getHeight() - textHeight) * 0.5f - mFontMetrics.ascent;

        if (mRawProgress >= 1f || mDirection == 0) {
            final float startX = (getWidth() - mTargetWidth) * 0.5f;
            final int len = mTargetText.length();
            mPaint.setAlpha(baseAlpha);

            for (int i = 0; i < len; i++) {
                canvas.drawText(mTargetText, i, i + 1, startX + mTargetCharX[i], baseline, mPaint);
            }

            return;
        }

        final float globalEased = mDigitInterpolator.getInterpolation(clamp01(mRawProgress));
        final float prevRight = (getWidth() + mPrevWidth) * 0.5f;
        final float targetRight = (getWidth() + mTargetWidth) * 0.5f;
        final float currentRight = prevRight + (targetRight - prevRight) * globalEased;
        final float travel = textHeight * TRAVEL_FACTOR;

        final int prevLen = mPrevText.length();
        final int targetLen = mTargetText.length();
        final int maxLen = Math.max(prevLen, targetLen);

        canvas.save();
        canvas.clipRect(0, 0, getWidth(), getHeight());

        for (int fromRight = 0; fromRight < maxLen; fromRight++) {
            final int prevIdx = prevLen - 1 - fromRight;
            final int targetIdx = targetLen - 1 - fromRight;
            final boolean hasPrev = prevIdx >= 0;
            final boolean hasTarget = targetIdx >= 0;

            final float prevX = hasPrev
                    ? currentRight - (mPrevWidth - mPrevCharX[prevIdx])
                    : 0f;
            final float targetX = hasTarget
                    ? currentRight - (mTargetWidth - mTargetCharX[targetIdx])
                    : 0f;

            final int changeOrder = mChangedOrder[fromRight];

            if (changeOrder < 0 && hasTarget) {
                final float x = hasPrev ? prevX + (targetX - prevX) * globalEased : targetX;
                mPaint.setAlpha(baseAlpha);
                canvas.drawText(mTargetText, targetIdx, targetIdx + 1, x, baseline, mPaint);
                continue;
            }

            final float localRaw = computeSlotProgress(mRawProgress, changeOrder, mChangedCount, mUseStagger);
            final float slotEased = mDigitInterpolator.getInterpolation(localRaw);
            final float outFade = (1f - slotEased) * (1f - slotEased);
            final float inFade = slotEased * slotEased;

            if (hasPrev) {
                final float outY = baseline - mDirection * travel * slotEased;
                mPaint.setAlpha(Math.round(baseAlpha * outFade));
                canvas.drawText(mPrevText, prevIdx, prevIdx + 1, prevX, outY, mPaint);
            }

            if (hasTarget) {
                final float inY = baseline + mDirection * travel * (1f - slotEased);
                mPaint.setAlpha(Math.round(baseAlpha * inFade));
                canvas.drawText(mTargetText, targetIdx, targetIdx + 1, targetX, inY, mPaint);
            }
        }

        canvas.restore();
    }

    @Override
    protected void onDetachedFromWindow() {
        cancelAnimation();
        super.onDetachedFromWindow();
    }
}
