package com.vlad805.fmradio.view;

import android.content.Context;
import android.text.Layout;
import android.view.ContextThemeWrapper;
import android.view.LayoutInflater;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.TextView;

import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;

import com.vlad805.fmradio.R;
import com.vlad805.fmradio.models.RtPlusInfo;
import com.vlad805.fmradio.service.recording.RdsSnapshot;

import org.junit.Test;
import org.junit.runner.RunWith;

import java.util.Collections;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;

@RunWith(AndroidJUnit4.class)
public class RadioUIViewTest {
    private static final int TEST_WIDTH_PX = 1080;

    @Test
    public void longRtWrapsToSecondLineAfterRtPlusButtonHides() {
        final Context targetContext = InstrumentationRegistry.getInstrumentation().getTargetContext();
        final Context themedContext = new ContextThemeWrapper(targetContext, R.style.AppCompatTheme);

        final FrameLayout[] rootHolder = new FrameLayout[1];
        final RadioUIView[] uiHolder = new RadioUIView[1];

        InstrumentationRegistry.getInstrumentation().runOnMainSync(() -> {
            final FrameLayout root = new FrameLayout(themedContext);
            final LayoutInflater inflater = LayoutInflater.from(themedContext);
            inflater.inflate(R.layout.include_tuner_display, root, true);
            inflater.inflate(R.layout.include_rt_plus_overlay, root, true);

            layoutAtWidth(root, TEST_WIDTH_PX);

            final RadioUIView ui = new RadioUIView(root);
            ui.setAnimationsEnabled(true);

            // 1. Station with RT+ (shows the RT+ pill and narrows frequency_rt).
            final RtPlusInfo rtPlus = new RtPlusInfo(Collections.singletonMap("ITEM.TITLE", "Track"));
            ui.setSnapshot(new RdsSnapshot(103400, "DFM", "Short RT", "7709", rtPlus, "RU", 10, false, true, 0, 0));
            layoutAtWidth(root, TEST_WIDTH_PX);

            // 2. Tune to another station without RT+ (hides RT+ pill), then receive progressive RT.
            ui.setSnapshot(new RdsSnapshot(102800, "FOURTY-O", "", "4F15", RtPlusInfo.EMPTY, "", 10, false, false, 0, 0));
            layoutAtWidth(root, TEST_WIDTH_PX);

            ui.setSnapshot(new RdsSnapshot(
                    102800,
                    "FOURTY-O",
                    "JETZT: CHILL OUT - 41 FOURTY-ONE",
                    "4F15",
                    RtPlusInfo.EMPTY,
                    "",
                    10,
                    false,
                    false,
                    0,
                    0
            ));
            ui.setSnapshot(new RdsSnapshot(
                    102800,
                    "FOURTY-O",
                    "JETZT: CHILL OUT - 41 FOURTY-ONE ELECTRIC LOUNGE MIX",
                    "4F15",
                    RtPlusInfo.EMPTY,
                    "",
                    10,
                    false,
                    false,
                    0,
                    0
            ));

            rootHolder[0] = root;
            uiHolder[0] = ui;
        });

        // Allow hide/append animations to settle.
        try {
            Thread.sleep(350L);
        } catch (final InterruptedException e) {
            Thread.currentThread().interrupt();
        }

        InstrumentationRegistry.getInstrumentation().runOnMainSync(() -> {
            final FrameLayout root = rootHolder[0];
            layoutAtWidth(root, TEST_WIDTH_PX);

            final View rtPlusBtn = root.findViewById(R.id.btn_toggle_rt_plus);
            final TextView rtView = root.findViewById(R.id.frequency_rt);

            assertEquals(View.GONE, rtPlusBtn.getVisibility());

            final Layout layout = rtView.getLayout();
            assertNotNull(layout);
            assertEquals("First line of RadioText must not be ellipsized", 0, layout.getEllipsisCount(0));
            assertTrue("Long RadioText must wrap onto 2 lines", layout.getLineCount() >= 2);
            assertEquals(
                    "JETZT: CHILL OUT - 41 FOURTY-ONE ELECTRIC LOUNGE MIX".length(),
                    layout.getLineEnd(1)
            );

            uiHolder[0].release();
        });
    }

    @Test
    public void longRtWrapsToSecondLineWhileRtPlusButtonIsVisible() {
        final Context targetContext = InstrumentationRegistry.getInstrumentation().getTargetContext();
        final Context themedContext = new ContextThemeWrapper(targetContext, R.style.AppCompatTheme);

        InstrumentationRegistry.getInstrumentation().runOnMainSync(() -> {
            final FrameLayout root = new FrameLayout(themedContext);
            final LayoutInflater inflater = LayoutInflater.from(themedContext);
            inflater.inflate(R.layout.include_tuner_display, root, true);
            inflater.inflate(R.layout.include_rt_plus_overlay, root, true);

            layoutAtWidth(root, TEST_WIDTH_PX);

            final RadioUIView ui = new RadioUIView(root);
            ui.setAnimationsEnabled(false);

            final String fullRt = "HUGEL*DAVID GUETTA*FRENCH MONTANA*AIDAN MARTIN - SHINE";
            final RtPlusInfo rtPlus = new RtPlusInfo(Collections.singletonMap("ITEM.TITLE", "SHINE"));
            ui.setSnapshot(new RdsSnapshot(103400, "DFM", fullRt, "7709", rtPlus, "RU", 10, false, true, 0, 0));
            layoutAtWidth(root, TEST_WIDTH_PX);

            final View rtPlusBtn = root.findViewById(R.id.btn_toggle_rt_plus);
            final TextView rtView = root.findViewById(R.id.frequency_rt);

            assertEquals(View.VISIBLE, rtPlusBtn.getVisibility());

            final Layout layout = rtView.getLayout();
            assertNotNull(layout);
            assertEquals("First line of RadioText must not be ellipsized", 0, layout.getEllipsisCount(0));
            assertTrue("Long RadioText must wrap onto 2 lines", layout.getLineCount() >= 2);

            ui.release();
        });
    }

    private static void layoutAtWidth(final View view, final int widthPx) {
        final int widthSpec = View.MeasureSpec.makeMeasureSpec(widthPx, View.MeasureSpec.EXACTLY);
        final int heightSpec = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
        view.measure(widthSpec, heightSpec);
        view.layout(0, 0, view.getMeasuredWidth(), view.getMeasuredHeight());
    }
}
