package com.vlad805.fmradio.diagnostics;

import org.junit.Test;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

public class DiagnosticLogCollectorTest {
    @Test
    public void formatPreviewLineStripsThreadtimePrefix() {
        final String raw = "12-15 19:56:50.123 12345 12367 D fmbin   : hci/rds    : pi=7703 ps=`MAXIMUM `";

        assertEquals(
                "19:56:50 D/fmbin: hci/rds    : pi=7703 ps=`MAXIMUM `",
                DiagnosticLogCollector.formatPreviewLine(raw)
        );
    }

    @Test
    public void formatPreviewLineHandlesSlashTags() {
        final String raw = "12-15 19:56:50.125 12345 12367 I rfm/service: Starting radio session: driver=HCI_QCOM";

        assertEquals(
                "19:56:50 I/rfm/service: Starting radio session: driver=HCI_QCOM",
                DiagnosticLogCollector.formatPreviewLine(raw)
        );
    }

    @Test
    public void formatPreviewLinePreservesNonThreadtimeLines() {
        assertEquals(
                "--- RFM diagnostics: collector starting ---",
                DiagnosticLogCollector.formatPreviewLine("  --- RFM diagnostics: collector starting ---  ")
        );
        assertEquals("", DiagnosticLogCollector.formatPreviewLine("   "));
        assertEquals("", DiagnosticLogCollector.formatPreviewLine(null));
    }

    @Test
    public void recentPreviewRetainsOnlyLatestFiftyLines() {
        final DiagnosticLogCollector collector = new DiagnosticLogCollector();

        for (int i = 1; i <= 65; i++) {
            collector.appendLine("12-15 19:56:50.000 100 200 D fmbin: line " + i);
        }

        final String preview = collector.getRecentPreviewText();
        final String[] lines = preview.split("\n");

        assertEquals(DiagnosticLogCollector.RECENT_LINES_LIMIT, lines.length);
        assertEquals("19:56:50 D/fmbin: line 16", lines[0]);
        assertEquals("19:56:50 D/fmbin: line 65", lines[lines.length - 1]);
        assertFalse(preview.contains("line 15"));
        assertTrue(collector.getBufferedBytes() > 0);
    }
}
