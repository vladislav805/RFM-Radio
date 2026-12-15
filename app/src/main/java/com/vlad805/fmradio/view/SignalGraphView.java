package com.vlad805.fmradio.view;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.DashPathEffect;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.util.AttributeSet;
import android.view.View;

import androidx.annotation.ColorInt;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.content.ContextCompat;

import com.google.android.material.color.MaterialColors;
import com.vlad805.fmradio.R;

import java.util.Collections;
import java.util.List;
import java.util.Locale;

/**
 * Live Material 3 sparkline graph for a single FM signal metric (SINR or RMSSI).
 */
public final class SignalGraphView extends View {
    public enum Metric {
        SINR,
        RMSSI
    }

    private static final int DEFAULT_SINR_MIN = -10;
    private static final int DEFAULT_SINR_MAX = 25;
    private static final int DEFAULT_RMSSI_MIN = -115;
    private static final int DEFAULT_RMSSI_MAX = -50;

    private final Paint mGridPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint mLabelPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint mPlaceholderPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint mLinePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint mFillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint mDotPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint mDotHaloPaint = new Paint(Paint.ANTI_ALIAS_FLAG);

    private final Path mLinePath = new Path();
    private final Path mFillPath = new Path();

    private Metric mMetric = Metric.SINR;
    @ColorInt
    private int mAccentColor = 0;
    private boolean mHasAccentOverride = false;
    private boolean mHighlightStereo = true;
    private List<SignalHistoryBuffer.Sample> mSamples = Collections.emptyList();
    private String mWaitingText = "";
    private String mSecUnit = "s";
    private String mMinUnit = "m";

    public SignalGraphView(@NonNull final Context context) {
        this(context, null);
    }

    public SignalGraphView(@NonNull final Context context, @Nullable final AttributeSet attrs) {
        this(context, attrs, 0);
    }

    public SignalGraphView(
            @NonNull final Context context,
            @Nullable final AttributeSet attrs,
            final int defStyleAttr
    ) {
        super(context, attrs, defStyleAttr);
        final float density = getResources().getDisplayMetrics().density;
        final float scaledDensity = getResources().getDisplayMetrics().scaledDensity;

        mWaitingText = context.getString(R.string.signal_inspector_waiting);
        mSecUnit = context.getString(R.string.signal_inspector_time_sec_unit);
        mMinUnit = context.getString(R.string.signal_inspector_time_min_unit);

        mGridPaint.setStyle(Paint.Style.STROKE);
        mGridPaint.setStrokeWidth(1f * density);
        mGridPaint.setPathEffect(new DashPathEffect(new float[]{3f * density, 4f * density}, 0f));

        mLabelPaint.setTextSize(10f * scaledDensity);
        mLabelPaint.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.NORMAL));

        mPlaceholderPaint.setTextSize(11.5f * scaledDensity);
        mPlaceholderPaint.setTextAlign(Paint.Align.CENTER);

        mLinePaint.setStyle(Paint.Style.STROKE);
        mLinePaint.setStrokeWidth(2.2f * density);
        mLinePaint.setStrokeCap(Paint.Cap.ROUND);
        mLinePaint.setStrokeJoin(Paint.Join.ROUND);

        mFillPaint.setStyle(Paint.Style.FILL);
        mDotPaint.setStyle(Paint.Style.FILL);
        mDotHaloPaint.setStyle(Paint.Style.FILL);
    }

    public void setMetric(@NonNull final Metric metric, @ColorInt final int accentColor) {
        mMetric = metric;
        mAccentColor = accentColor;
        mHasAccentOverride = true;
        invalidate();
    }

    public void setHighlightStereo(final boolean highlightStereo) {
        if (mHighlightStereo == highlightStereo) {
            return;
        }

        mHighlightStereo = highlightStereo;
        invalidate();
    }

    public void setSamples(@NonNull final List<SignalHistoryBuffer.Sample> samples) {
        mSamples = samples;
        invalidate();
    }

    static String formatRelativeAge(
            final long ageMs,
            @NonNull final String secUnit,
            @NonNull final String minUnit
    ) {
        final long totalSec = Math.max(0L, Math.round(ageMs / 1000.0));

        if (totalSec == 0L) {
            return "0" + secUnit;
        }

        if (totalSec < 60L) {
            return "-" + totalSec + secUnit;
        }

        final long mins = totalSec / 60L;
        final long remSec = totalSec % 60L;

        if (remSec == 0L) {
            return "-" + mins + minUnit;
        }

        return String.format(Locale.US, "-%d%s%02d%s", mins, minUnit, remSec, secUnit);
    }

    static float normalize(final int value, final int min, final int max) {
        if (max <= min) {
            return 0.5f;
        }

        final float ratio = (value - min) / (float) (max - min);

        if (ratio <= 0f) {
            return 0f;
        }

        if (ratio >= 1f) {
            return 1f;
        }

        return ratio;
    }

    @Override
    protected void onDraw(@NonNull final Canvas canvas) {
        super.onDraw(canvas);

        final int width = getWidth();
        final int height = getHeight();

        if (width <= 0 || height <= 0) {
            return;
        }

        final float density = getResources().getDisplayMetrics().density;

        final int borderColor = MaterialColors.getColor(
                this,
                com.google.android.material.R.attr.colorOutlineVariant,
                ContextCompat.getColor(getContext(), R.color.rfm_md_secondary_container)
        );
        final int mutedColor = MaterialColors.getColor(
                this,
                com.google.android.material.R.attr.colorOnSurfaceVariant,
                ContextCompat.getColor(getContext(), R.color.text_secondary)
        );
        final int accentColor = mHasAccentOverride
                ? mAccentColor
                : MaterialColors.getColor(
                        this,
                        androidx.appcompat.R.attr.colorPrimary,
                        ContextCompat.getColor(getContext(), R.color.rfm_md_primary)
                );

        mGridPaint.setColor(borderColor);
        mGridPaint.setAlpha(155);
        mLabelPaint.setColor(mutedColor);
        mLabelPaint.setAlpha(190);
        mPlaceholderPaint.setColor(mutedColor);
        mLinePaint.setColor(accentColor);

        final boolean useSinr = mMetric == Metric.SINR;
        int axisMin = useSinr ? DEFAULT_SINR_MIN : DEFAULT_RMSSI_MIN;
        int axisMax = useSinr ? DEFAULT_SINR_MAX : DEFAULT_RMSSI_MAX;
        int validCount = 0;

        for (final SignalHistoryBuffer.Sample s : mSamples) {
            if (useSinr && s.hasSinr()) {
                validCount++;
                axisMin = Math.min(axisMin, s.sinr);
                axisMax = Math.max(axisMax, s.sinr);
            } else if (!useSinr && s.hasRmssi()) {
                validCount++;
                axisMin = Math.min(axisMin, s.rmssi);
                axisMax = Math.max(axisMax, s.rmssi);
            }
        }

        final int axisMid = (axisMin + axisMax) / 2;
        final String maxLabel = String.valueOf(axisMax);
        final String midLabel = String.valueOf(axisMid);
        final String minLabel = String.valueOf(axisMin);

        final float axisLabelWidth = Math.max(
                mLabelPaint.measureText(minLabel),
                mLabelPaint.measureText(maxLabel)
        );
        final float padTop = 8f * density;
        final float xAxisHeight = 16f * density;
        final float padRight = 6f * density;
        final float chartLeft = axisLabelWidth + 8f * density;
        final float chartRight = width - padRight;
        final float chartTop = padTop;
        final float chartBottom = height - xAxisHeight;
        final float chartWidth = Math.max(1f, chartRight - chartLeft);
        final float chartHeight = Math.max(1f, chartBottom - chartTop);

        final float[] gridFracs = {0f, 0.5f, 1f};
        final String[] gridLabels = {maxLabel, midLabel, minLabel};
        final Paint.FontMetrics fm = mLabelPaint.getFontMetrics();
        mLabelPaint.setTextAlign(Paint.Align.LEFT);

        for (int i = 0; i < gridFracs.length; i++) {
            final float y = chartTop + chartHeight * gridFracs[i];
            canvas.drawLine(chartLeft, y, chartRight, y, mGridPaint);
            final float baseline = y - (fm.ascent + fm.descent) * 0.5f;
            canvas.drawText(gridLabels[i], 0f, baseline, mLabelPaint);
        }

        if (validCount < 2) {
            if (validCount == 1) {
                for (int i = mSamples.size() - 1; i >= 0; i--) {
                    final SignalHistoryBuffer.Sample s = mSamples.get(i);

                    if (useSinr && s.hasSinr()) {
                        final float y = chartBottom - normalize(s.sinr, axisMin, axisMax) * chartHeight;
                        drawLiveDot(canvas, chartRight, y, accentColor, density);
                        break;
                    } else if (!useSinr && s.hasRmssi()) {
                        final float y = chartBottom - normalize(s.rmssi, axisMin, axisMax) * chartHeight;
                        drawLiveDot(canvas, chartRight, y, accentColor, density);
                        break;
                    }
                }
            }

            final Paint.FontMetrics pfm = mPlaceholderPaint.getFontMetrics();
            final float centerBaseline = (chartTop + chartBottom) * 0.5f - (pfm.ascent + pfm.descent) * 0.5f;
            canvas.drawText(mWaitingText, (chartLeft + chartRight) * 0.5f, centerBaseline, mPlaceholderPaint);
            return;
        }

        long firstTs = Long.MAX_VALUE;
        long lastTs = Long.MIN_VALUE;

        for (final SignalHistoryBuffer.Sample sample : mSamples) {
            final boolean hasVal = useSinr ? sample.hasSinr() : sample.hasRmssi();

            if (!hasVal) {
                continue;
            }

            if (sample.timestampMs < firstTs) {
                firstTs = sample.timestampMs;
            }

            if (sample.timestampMs > lastTs) {
                lastTs = sample.timestampMs;
            }
        }

        final int monoColor = (mutedColor & 0x00FFFFFF) | (180 << 24);
        final long spanMs = Math.max(0L, lastTs - firstTs);
        final int count = mSamples.size();
        final int maxSlots = Math.max(count - 1, 1);

        boolean started = false;
        boolean runStereo = true;
        float runStartX = chartLeft;
        float prevX = chartLeft;
        float prevY = chartBottom;
        boolean lastStereo = true;

        for (int i = 0; i < count; i++) {
            final SignalHistoryBuffer.Sample sample = mSamples.get(i);
            final boolean hasVal = useSinr ? sample.hasSinr() : sample.hasRmssi();

            if (!hasVal) {
                continue;
            }

            final int val = useSinr ? sample.sinr : sample.rmssi;
            final boolean segStereo = !mHighlightStereo || sample.stereo;
            final float xFrac = spanMs > 0L
                    ? (sample.timestampMs - firstTs) / (float) spanMs
                    : (i / (float) maxSlots);
            final float x = chartLeft + xFrac * chartWidth;
            final float y = chartBottom - normalize(val, axisMin, axisMax) * chartHeight;

            if (!started) {
                started = true;
                runStereo = segStereo;
                runStartX = x;
                mLinePath.reset();
                mFillPath.reset();
                mLinePath.moveTo(x, y);
                mFillPath.moveTo(x, y);
            } else {
                if (segStereo != runStereo) {
                    // Flush previous run up to prevX, then start new run seamlessly from (prevX, prevY)
                    flushRun(canvas, runStartX, prevX, chartTop, chartBottom, runStereo ? accentColor : monoColor, runStereo);
                    runStereo = segStereo;
                    runStartX = prevX;
                    mLinePath.reset();
                    mFillPath.reset();
                    mLinePath.moveTo(prevX, prevY);
                    mFillPath.moveTo(prevX, prevY);
                }

                final float midX = (prevX + x) * 0.5f;
                mLinePath.cubicTo(midX, prevY, midX, y, x, y);
                mFillPath.cubicTo(midX, prevY, midX, y, x, y);
            }

            prevX = x;
            prevY = y;
            lastStereo = segStereo;
        }

        if (!started) {
            return;
        }

        flushRun(canvas, runStartX, prevX, chartTop, chartBottom, runStereo ? accentColor : monoColor, runStereo);
        drawLiveDot(canvas, prevX, prevY, lastStereo ? accentColor : monoColor, density);

        // Draw X-axis time labels (oldest · midpoint · now)
        final float timeBaseline = height - fm.descent - 1f * density;
        final String leftTime = formatRelativeAge(spanMs, mSecUnit, mMinUnit);
        final String midTime = formatRelativeAge(spanMs / 2L, mSecUnit, mMinUnit);
        final String rightTime = formatRelativeAge(0L, mSecUnit, mMinUnit);

        mLabelPaint.setTextAlign(Paint.Align.RIGHT);
        canvas.drawText(rightTime, chartRight, timeBaseline, mLabelPaint);

        if (!leftTime.equals(rightTime)) {
            mLabelPaint.setTextAlign(Paint.Align.LEFT);
            canvas.drawText(leftTime, chartLeft, timeBaseline, mLabelPaint);

            if (!midTime.equals(leftTime) && !midTime.equals(rightTime)) {
                mLabelPaint.setTextAlign(Paint.Align.CENTER);
                canvas.drawText(midTime, (chartLeft + chartRight) * 0.5f, timeBaseline, mLabelPaint);
            }
        }

        mLabelPaint.setTextAlign(Paint.Align.LEFT);
    }

    private void flushRun(
            @NonNull final Canvas canvas,
            final float startX,
            final float endX,
            final float chartTop,
            final float chartBottom,
            final int color,
            final boolean isStereo
    ) {
        if (endX <= startX) {
            return;
        }

        mFillPath.lineTo(endX, chartBottom);
        mFillPath.lineTo(startX, chartBottom);
        mFillPath.close();

        final int topAlpha = isStereo ? 52 : 24;
        final int topFill = (color & 0x00FFFFFF) | (topAlpha << 24);
        final int bottomFill = color & 0x00FFFFFF;
        mFillPaint.setShader(new LinearGradient(
                0, chartTop, 0, chartBottom,
                topFill, bottomFill,
                Shader.TileMode.CLAMP
        ));
        canvas.drawPath(mFillPath, mFillPaint);

        mLinePaint.setColor(color);
        canvas.drawPath(mLinePath, mLinePaint);
    }

    private void drawLiveDot(
            @NonNull final Canvas canvas,
            final float x,
            final float y,
            final int color,
            final float density
    ) {
        mDotHaloPaint.setColor(color);
        mDotHaloPaint.setAlpha(60);
        canvas.drawCircle(x, y, 6.5f * density, mDotHaloPaint);

        mDotPaint.setColor(color);
        canvas.drawCircle(x, y, 3.2f * density, mDotPaint);
    }
}
