package com.vlad805.fmradio.helper;

import org.junit.Test;

import java.util.Arrays;
import java.util.Calendar;
import java.util.Collections;
import java.util.GregorianCalendar;
import java.util.List;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

public class RecordSchemaHelperTest {
    @Test
    public void prepareStringFormatsFixedWidthDateTimeFrequencyPiAndCounter() {
        final Calendar cal = new GregorianCalendar(2026, Calendar.JANUARY, 5, 9, 4, 7);

        assertEquals(
                "2026-01-05",
                RecordSchemaHelper.prepareString("{year}-{month}-{date}", 87500, false, "d210", 1, cal)
        );
        assertEquals(
                "RFM-20260105-090407-0875",
                RecordSchemaHelper.prepareString(
                        "RFM-{year}{month}{date}-{hour}{minute}{second}-{frequency}",
                        87500,
                        false,
                        "d210",
                        1,
                        cal
                )
        );
        assertEquals(
                "007-D210-10340",
                RecordSchemaHelper.prepareString("{counter}-{pi}-{frequency}", 103400, true, "d210", 7, cal)
        );
        assertEquals(
                "10345",
                RecordSchemaHelper.prepareString("{frequency}", 103450, true, null, 1, cal)
        );
        assertEquals(
                "08750",
                RecordSchemaHelper.prepareString("{frequency}", 87500, true, null, 1, cal)
        );
    }

    @Test
    public void normalizePiFallsBackToZerosForMissingOrInvalidValues() {
        assertEquals("D210", RecordSchemaHelper.normalizePi(" d210 "));
        assertEquals("0000", RecordSchemaHelper.normalizePi(null));
        assertEquals("0000", RecordSchemaHelper.normalizePi(""));
        assertEquals("0000", RecordSchemaHelper.normalizePi("123"));
        assertEquals("0000", RecordSchemaHelper.normalizePi("GHIJ"));
    }

    @Test
    public void computeNextCounterFindsMaxExistingCounterInDirectory() {
        final String template = "RFM-{counter}-{frequency}";

        assertEquals(1, RecordSchemaHelper.computeNextCounter(template, Collections.emptyList()));
        assertEquals(
                8,
                RecordSchemaHelper.computeNextCounter(
                        template,
                        Arrays.asList(
                                "RFM-001-0875.mp3",
                                "RFM-002-1034.wav",
                                "RFM-007-10345.opus",
                                "unrelated-999.mp3"
                        )
                )
        );
    }

    @Test
    public void computeNextCounterHandlesDateTimeAndPiPlaceholders() {
        final String template = "RFM-{year}{month}{date}-{hour}{minute}{second}-{pi}-{counter}";

        assertEquals(
                13,
                RecordSchemaHelper.computeNextCounter(
                        template,
                        Arrays.asList(
                                "RFM-20261215-091500-D210-001.mp3",
                                "RFM-20261215-143022-0000-012.mp3"
                        )
                )
        );
    }

    @Test
    public void usesCounterDetectsPlaceholderCaseInsensitively() {
        assertTrue(RecordSchemaHelper.usesCounter("RFM-{counter}"));
        assertTrue(RecordSchemaHelper.usesCounter("RFM-{COUNTER}-{frequency}"));
        assertFalse(RecordSchemaHelper.usesCounter("RFM-{year}-{frequency}"));
        assertFalse(RecordSchemaHelper.usesCounter(null));
    }

    @Test
    public void findInvalidPlaceholderDetectsUnknownAndMalformedBraces() {
        assertEquals(null, RecordSchemaHelper.findInvalidPlaceholder("RFM-{year}{month}{date}-{counter}"));
        assertEquals(null, RecordSchemaHelper.findInvalidPlaceholder("{YEAR}-{PI}-{FREQUENCY}"));
        assertEquals(null, RecordSchemaHelper.findInvalidPlaceholder("plain-name"));
        assertEquals("{yeer}", RecordSchemaHelper.findInvalidPlaceholder("RFM-{yeer}"));
        assertEquals("{}", RecordSchemaHelper.findInvalidPlaceholder("RFM-{}"));
        assertEquals("{year", RecordSchemaHelper.findInvalidPlaceholder("RFM-{year"));
        assertEquals("}", RecordSchemaHelper.findInvalidPlaceholder("RFM-year}"));
        assertEquals("{{", RecordSchemaHelper.findInvalidPlaceholder("RFM-{{year}}"));
    }

    @Test
    public void parseTokensReturnsExactSpansAndValidity() {
        final List<RecordSchemaHelper.TemplateToken> tokens =
                RecordSchemaHelper.parseTokens("RFM-{year}-{yeer}-{counter");

        assertEquals(3, tokens.size());

        assertEquals(4, tokens.get(0).start);
        assertEquals(10, tokens.get(0).end);
        assertEquals("{year}", tokens.get(0).raw);
        assertTrue(tokens.get(0).valid);

        assertEquals(11, tokens.get(1).start);
        assertEquals(17, tokens.get(1).end);
        assertEquals("{yeer}", tokens.get(1).raw);
        assertFalse(tokens.get(1).valid);

        assertEquals(18, tokens.get(2).start);
        assertEquals(26, tokens.get(2).end);
        assertEquals("{counter", tokens.get(2).raw);
        assertFalse(tokens.get(2).valid);
    }
}
