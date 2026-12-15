package com.vlad805.fmradio.view;

import android.view.View;
import android.view.ViewTreeObserver;

import androidx.annotation.NonNull;
import androidx.interpolator.view.animation.FastOutSlowInInterpolator;

import com.google.android.material.bottomsheet.BottomSheetBehavior;
import com.google.android.material.bottomsheet.BottomSheetDialog;

/**
 * Shared setup for Material 3 modal bottom sheets so they expand immediately,
 * slide in smoothly on Android 14/15 (where edge-to-edge dialog window enter
 * animations are skipped), and dismiss with native sheet animation.
 */
public final class BottomSheetUtils {
    private static final long ENTER_DURATION_MS = 260L;

    private BottomSheetUtils() {}

    public static void configureModalSheet(@NonNull final BottomSheetDialog dialog) {
        dialog.setDismissWithAnimation(true);
        dialog.setOnShowListener(d -> {
            final BottomSheetBehavior<?> behavior = dialog.getBehavior();
            behavior.setSkipCollapsed(true);
            behavior.setState(BottomSheetBehavior.STATE_EXPANDED);

            final View sheetView = dialog.findViewById(com.google.android.material.R.id.design_bottom_sheet);

            if (sheetView != null) {
                sheetView.getViewTreeObserver().addOnPreDrawListener(new ViewTreeObserver.OnPreDrawListener() {
                    @Override
                    public boolean onPreDraw() {
                        sheetView.getViewTreeObserver().removeOnPreDrawListener(this);
                        sheetView.setTranslationY(sheetView.getHeight());
                        sheetView.animate()
                                .translationY(0f)
                                .setDuration(ENTER_DURATION_MS)
                                .setInterpolator(new FastOutSlowInInterpolator())
                                .start();
                        return true;
                    }
                });
            }
        });
    }
}
