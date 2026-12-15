package com.vlad805.fmradio.view;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.text.Layout;
import android.util.AttributeSet;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.core.graphics.ColorUtils;

import com.google.android.material.textfield.TextInputEditText;
import com.vlad805.fmradio.helper.RecordSchemaHelper;

import java.util.Collections;
import java.util.List;

/**
 * {@link TextInputEditText} that draws rounded pill outlines behind parsed template placeholders
 * without altering character widths, cursor placement, or IME behavior.
 */
public class TemplateEditText extends TextInputEditText {
	private final Paint mFillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
	private final Paint mStrokePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
	private final RectF mRect = new RectF();
	private final float mCornerRadiusPx;
	private final float mHorizontalInsetPx;
	private final float mVerticalInsetPx;

	private List<RecordSchemaHelper.TemplateToken> mTokens = Collections.emptyList();
	private int mValidColor;
	private int mErrorColor;

	public TemplateEditText(@NonNull final Context context, @Nullable final AttributeSet attrs) {
		super(context, attrs);
		final float density = context.getResources().getDisplayMetrics().density;
		mCornerRadiusPx = 5f * density;
		mHorizontalInsetPx = 0.5f * density;
		mVerticalInsetPx = 1f * density;

		mFillPaint.setStyle(Paint.Style.FILL);
		mStrokePaint.setStyle(Paint.Style.STROKE);
		mStrokePaint.setStrokeWidth(Math.max(1f, density));
	}

	public void setTemplateHighlightColors(final int validColor, final int errorColor) {
		mValidColor = validColor;
		mErrorColor = errorColor;
		invalidate();
	}

	public void setTemplateTokens(@NonNull final List<RecordSchemaHelper.TemplateToken> tokens) {
		mTokens = tokens;
		invalidate();
	}

	@Override
	protected void onDraw(@NonNull final Canvas canvas) {
		drawTokenPills(canvas);
		super.onDraw(canvas);
	}

	private void drawTokenPills(@NonNull final Canvas canvas) {
		final Layout layout = getLayout();

		if (layout == null || mTokens.isEmpty()) {
			return;
		}

		final int textLength = layout.getText().length();
		final int padLeft = getTotalPaddingLeft() - getScrollX();
		final int padTop = getTotalPaddingTop() - getScrollY();
		final int lastLineIndex = layout.getLineCount() - 1;
		final float spacingAdd = layout.getSpacingAdd();

		for (final RecordSchemaHelper.TemplateToken token : mTokens) {
			if (token.start < 0 || token.start >= token.end || token.end > textLength) {
				continue;
			}

			final int baseColor = token.valid ? mValidColor : mErrorColor;
			mFillPaint.setColor(ColorUtils.setAlphaComponent(baseColor, 0x1E));
			mStrokePaint.setColor(ColorUtils.setAlphaComponent(baseColor, 0x66));

			final int startLine = layout.getLineForOffset(token.start);
			final int endLine = layout.getLineForOffset(token.end - 1);

			for (int line = startLine; line <= endLine; line++) {
				final float rawLeft = line == startLine
						? layout.getPrimaryHorizontal(token.start)
						: layout.getLineLeft(line);
				final float rawRight;

				if (line == endLine) {
					rawRight = token.end == layout.getLineEnd(line)
							? layout.getLineRight(line)
							: layout.getPrimaryHorizontal(token.end);
				} else {
					rawRight = layout.getLineRight(line);
				}

				if (rawRight <= rawLeft) {
					continue;
				}

				final float top = padTop + layout.getLineTop(line) + mVerticalInsetPx;
				final float bottom = padTop + layout.getLineBottom(line)
						- (line == lastLineIndex ? 0f : spacingAdd)
						- mVerticalInsetPx;

				mRect.set(
						padLeft + rawLeft + mHorizontalInsetPx,
						top,
						padLeft + rawRight - mHorizontalInsetPx,
						bottom
				);
				canvas.drawRoundRect(mRect, mCornerRadiusPx, mCornerRadiusPx, mFillPaint);
				canvas.drawRoundRect(mRect, mCornerRadiusPx, mCornerRadiusPx, mStrokePaint);
			}
		}
	}
}
