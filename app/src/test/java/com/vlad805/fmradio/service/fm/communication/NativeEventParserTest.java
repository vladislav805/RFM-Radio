package com.vlad805.fmradio.service.fm.communication;

import androidx.annotation.NonNull;
import androidx.annotation.Nullable;

import com.vlad805.fmradio.controller.RadioState;
import com.vlad805.fmradio.controller.TunerStatus;
import com.vlad805.fmradio.models.RtPlusFields;
import com.vlad805.fmradio.service.fm.FMEventCallback;
import com.vlad805.fmradio.service.fm.RadioStatePatch;

import org.junit.Before;
import org.junit.Test;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

public class NativeEventParserTest {
    private RecordingCallback callback;
    private NativeEventParser parser;

    @Before
    public void setUp() {
        callback = new RecordingCallback();
        parser = new NativeEventParser(callback);
    }

    @Test
    public void dispatchesValidStatePatchWithoutIntent() {
        final MapJsonObject rtPlus = new MapJsonObject()
                .put("ITEM.TITLE", "  Song Name\nLine2  ")
                .put("ITEM.ARTIST", "Artist")
                .put("ITEM.ALBUM", "Album");

        final MapJsonObject rds = new MapJsonObject()
                .put("ps", "  ROCK FM  ")
                .put("rt", "Now\nPlaying")
                .put("pi", "1234")
                .put("country", "UA")
                .put("pty", 11)
                .put("af", new ListJsonArray(101700, 102500))
                .put("rt_plus", rtPlus);

        final MapJsonObject message = new MapJsonObject()
                .put("type", "state")
                .put("frequency", 101700)
                .put("stereo", true)
                .put("rmssi", -68)
                .put("sinr", 15)
                .put("rds", rds);

        parser.handle(message);

        assertEquals(1, callback.patches.size());
        final RadioStatePatch patch = callback.patches.get(0);
        assertEquals(Integer.valueOf(101700), patch.getFrequency());
        assertEquals(Boolean.TRUE, patch.getStereo());
        assertEquals(Integer.valueOf(-68), patch.getRmssi());
        assertEquals(Integer.valueOf(15), patch.getSinr());
        assertEquals("ROCK FM", patch.getPs());
        assertEquals("Now Playing", patch.getRt());
        assertEquals("1234", patch.getPi());
        assertEquals("UA", patch.getCountry());
        assertEquals(Integer.valueOf(11), patch.getPty());
        assertNull(patch.getTp());
        assertArrayEquals(new int[]{101700, 102500}, patch.getAf());
        assertEquals("Song Name Line2", patch.getRtPlusFields().get("ITEM.TITLE"));
        assertEquals("Artist", patch.getRtPlusFields().get("ITEM.ARTIST"));
        assertEquals("Album", patch.getRtPlusFields().get("ITEM.ALBUM"));
    }

    @Test
    public void parsesBothTrafficProgrammeValues() {
        for (final boolean tp : new boolean[]{true, false}) {
            parser.handle(new MapJsonObject().put("type", "state").put("rds", new MapJsonObject().put("tp", tp)));
        }
        assertEquals(2, callback.patches.size());
        assertEquals(Boolean.TRUE, callback.patches.get(0).getTp());
        assertEquals(Boolean.FALSE, callback.patches.get(1).getTp());
    }

    @Test
    public void handlesNullSignalMetricsAsUnknownAndRejectsInvalidPayloads() {
        final MapJsonObject nullMetrics = new MapJsonObject()
                .put("type", "state")
                .put("rmssi", null)
                .put("sinr", null);
        parser.handle(nullMetrics);

        assertEquals(1, callback.patches.size());
        assertEquals(Integer.valueOf(RadioState.RMSSI_UNKNOWN), callback.patches.get(0).getRmssi());
        assertEquals(Integer.valueOf(RadioState.SINR_UNKNOWN), callback.patches.get(0).getSinr());

        // Invalid frequency drops patch
        parser.handle(new MapJsonObject().put("type", "state").put("frequency", 0));
        // Invalid country drops patch
        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("rds", new MapJsonObject().put("country", "bad")));
        assertEquals(1, callback.patches.size());
    }

    @Test
    public void dispatchesSearchAndDisabledCallbacksAndIgnoresLifecycleDuplicates() {
        parser.handle(new MapJsonObject().put("type", "enabled"));
        parser.handle(new MapJsonObject().put("type", "disabled"));
        parser.handle(new MapJsonObject().put("type", "seek_done"));

        assertTrue(callback.statuses.isEmpty());
        assertTrue(callback.patches.isEmpty());
        assertEquals(1, callback.tunerDisabledCount);

        NativeEventParser.handleSearch(new MapJsonObject().put("type", "search_progress").put("count", 4), callback);
        NativeEventParser.handleSearch(new MapJsonObject().put("type", "search_done").put("stations", new ListJsonArray(88000, 101700)), callback);
        NativeEventParser.handleSearch(new MapJsonObject().put("type", "search_failed"), callback);

        assertEquals(1, callback.searchProgressCounts.size());
        assertEquals(Integer.valueOf(4), callback.searchProgressCounts.get(0));
        assertEquals(1, callback.searchResults.size());
        assertArrayEquals(new int[]{88000, 101700}, callback.searchResults.get(0));
        assertEquals(1, callback.searchFailedCount);
    }

    @Test
    public void dispatchesSpectrumPointAndDoneEvents() {
        parser.handle(new MapJsonObject()
                .put("type", "spectrum_point")
                .put("frequency", 87500)
                .put("rmssi", -62)
                .put("sinr", 22));
        parser.handle(new MapJsonObject()
                .put("type", "spectrum_point")
                .put("frequency", 87550)
                .put("rmssi", -94));
        parser.handle(new MapJsonObject()
                .put("type", "spectrum_point")
                .put("frequency", 0)
                .put("rmssi", -70));
        parser.handle(new MapJsonObject()
                .put("type", "spectrum_done")
                .put("cancelled", false));
        parser.handle(new MapJsonObject()
                .put("type", "spectrum_done")
                .put("cancelled", true));

        assertEquals(2, callback.spectrumPoints.size());
        assertArrayEquals(new int[]{87500, -62, 22}, callback.spectrumPoints.get(0));
        assertArrayEquals(new int[]{87550, -94, RadioState.SINR_UNKNOWN}, callback.spectrumPoints.get(1));
        assertEquals(List.of(Boolean.FALSE, Boolean.TRUE), callback.spectrumDoneFlags);
    }

    @Test
    public void partialRtPlusObjectSetsOnlyPresentKeys() {
        final MapJsonObject message = new MapJsonObject()
                .put("type", "state")
                .put("rds", new MapJsonObject()
                        .put("rt_plus", new MapJsonObject().put("ITEM.TITLE", "Only Title")));

        parser.handle(message);

        assertEquals(1, callback.patches.size());
        final RadioStatePatch patch = callback.patches.get(0);
        assertEquals("Only Title", patch.getRtPlusFields().get("ITEM.TITLE"));
        assertNull(patch.getRtPlusFields().get("ITEM.ARTIST"));
        assertNull(patch.getRtPlusFields().get("ITEM.ALBUM"));
    }

    @Test
    public void emptyAndNullValuesClearOnlyTheirOwnFields() {
        final RadioState state = new RadioState();
        applyFields(state, new MapJsonObject().put("ITEM.TITLE", "Song").put("ITEM.ALBUM", "Album").put("ITEM.ARTIST", "Artist"));
        assertEquals(Map.of("ITEM.TITLE", "Song", "ITEM.ALBUM", "Album", "ITEM.ARTIST", "Artist"), state.getRtPlus().getFields());
        applyFields(state, new MapJsonObject().put("ITEM.TITLE", ""));
        assertEquals(Map.of("ITEM.ALBUM", "Album", "ITEM.ARTIST", "Artist"), state.getRtPlus().getFields());
        applyFields(state, new MapJsonObject().put("ITEM.ALBUM", null));
        assertEquals(Map.of("ITEM.ARTIST", "Artist"), state.getRtPlus().getFields());
    }

    @Test
    public void preservesTheWireNamesOfAllAssignedContentTypes() {
        final RadioState state = new RadioState();
        final MapJsonObject payload = new MapJsonObject();
        final Map<String, String> expected = new LinkedHashMap<>();
        for (String key : RtPlusFields.names()) {
            final String value = "Field " + key;
            payload.put(key, value);
            expected.put(key, value);
        }

        applyFields(state, payload);
        assertEquals(61, expected.size());
        assertEquals(expected, state.getRtPlus().getFields());
    }

    @Test
    public void unknownRtPlusKeysDoNotProduceAStatePatch() {
        final MapJsonObject fields = new MapJsonObject().put("UNKNOWN", "dummy").put("RESERVED", "reserved")
                .put("1", "numeric").put("25", "numeric")
                .put("title", "Song").put("album", "Album").put("artist", "Artist");
        parser.handle(new MapJsonObject().put("type", "state")
                .put("rds", new MapJsonObject().put("rt_plus", fields)));
        assertTrue(callback.patches.isEmpty());
    }

    @Test
    public void partialUpdatesMergeByContentTypeAndEmptyValuesRemoveRows() {
        final RadioState state = new RadioState();
        applyFields(state, new MapJsonObject().put("ITEM.ARTIST", "Artist").put("INFO.WEATHER", " Rain ")
                .put("RESERVED", "reserved").put("PRIVATE.56", "Station data").put("DESCRIPTOR.GET_DATA", " More\ninfo "));
        assertEquals(4, state.getRtPlus().getFields().size());
        assertEquals("More info", state.getRtPlus().getFields().get("DESCRIPTOR.GET_DATA"));
        applyFields(state, new MapJsonObject().put("ITEM.ARTIST", " ").put("INFO.WEATHER", "").put("PROGRAMME.HOMEPAGE", "fm.example"));
        assertEquals(3, state.getRtPlus().getFields().size());
        assertEquals("Station data", state.getRtPlus().getFields().get("PRIVATE.56"));
        assertNull(state.getRtPlus().getFields().get("INFO.WEATHER"));
        assertNull(state.getRtPlus().getFields().get("ITEM.ARTIST"));
        applyFields(state, new MapJsonObject());
        assertTrue(state.getRtPlus().isEmpty());
    }

    @Test
    public void parsesPtynAndValidatesClockTime() {
        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("rds", new MapJsonObject()
                        .put("ptyn", " 3BE3DA ")
                        .put("ct", "2026-12-13 00:07:00")));

        assertEquals(1, callback.patches.size());
        assertEquals("3BE3DA", callback.patches.get(0).getPtyn());
        assertEquals("2026-12-13 00:07:00", callback.patches.get(0).getCt());

        // Invalid CT payload drops the malformed message.
        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("rds", new MapJsonObject().put("ct", "not-a-timestamp")));
        assertEquals(1, callback.patches.size());
    }

    @Test
    public void parsesTrafficAnnouncementAndMusicSpeechAndRejectsInvalidMs() {
        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("rds", new MapJsonObject()
                        .put("ta", true)
                        .put("ms", "music")));

        assertEquals(1, callback.patches.size());
        assertEquals(Boolean.TRUE, callback.patches.get(0).getTa());
        assertEquals("music", callback.patches.get(0).getMs());

        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("rds", new MapJsonObject().put("ms", "speech")));
        assertEquals(2, callback.patches.size());
        assertEquals("speech", callback.patches.get(1).getMs());

        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("rds", new MapJsonObject().put("ms", "invalid")));
        assertEquals(2, callback.patches.size());
    }

    @Test
    public void rtFirstPiAndZeroPiPsOmissionFlowThroughParserAndRadioState() {
        final RadioState state = new RadioState();

        // Fresh tune -> RT-only patch with PI (no PS) establishes RadioState PI immediately.
        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("frequency", 103400)
                .put("rds", new MapJsonObject()
                        .put("rt", "First RT Only")
                        .put("pi", "0A1B")));
        final RadioStatePatch firstRtPatch = callback.patches.get(0);
        final int firstMask = state.applyPatch(firstRtPatch);
        assertTrue((firstMask & RadioState.SET_PI) != 0);
        assertEquals("", state.getPs());
        assertEquals("First RT Only", state.getRt());
        assertEquals("0A1B", state.getPi());

        // Zero-PI PS omits "pi" -> parser leaves patch.getPi() null and RadioState retains "0A1B".
        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("rds", new MapJsonObject()
                        .put("ps", "  DFM   ")
                        .put("pty", 10)));
        final RadioStatePatch zeroPsPatch = callback.patches.get(1);
        assertNull(zeroPsPatch.getPi());
        final int zeroPsMask = state.applyPatch(zeroPsPatch);
        assertEquals(0, zeroPsMask & RadioState.SET_PI);
        assertEquals("DFM", state.getPs());
        assertEquals(10, state.getPty());
        assertEquals("0A1B", state.getPi());

        // Explicit retune reset clears PI; subsequent fresh zero-PI PS leaves PI empty.
        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("frequency", 102800)
                .put("rds", new MapJsonObject()
                        .put("ps", "")
                        .put("rt", "")
                        .put("pi", "")));
        state.applyPatch(callback.patches.get(2));
        assertEquals("", state.getPi());

        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("rds", new MapJsonObject()
                        .put("ps", "ZERO PS ")
                        .put("pty", 11)));
        state.applyPatch(callback.patches.get(3));
        assertEquals("ZERO PS", state.getPs());
        assertEquals("", state.getPi());

        // Iris lowercase unpadded hex PI on RT-first is preserved verbatim in RadioState.
        parser.handle(new MapJsonObject()
                .put("type", "state")
                .put("rds", new MapJsonObject()
                        .put("rt", "Iris RT")
                        .put("pi", "a1b")));
        state.applyPatch(callback.patches.get(4));
        assertEquals("a1b", state.getPi());
    }

    private void applyFields(final RadioState state, final MapJsonObject fields) {
        parser.handle(new MapJsonObject().put("type", "state")
                .put("rds", new MapJsonObject().put("rt_plus", fields)));
        state.applyPatch(callback.patches.get(callback.patches.size() - 1));
    }

    private static final class RecordingCallback implements FMEventCallback, FMEventCallback.Scan {
        final List<TunerStatus> statuses = new ArrayList<>();
        final List<RadioStatePatch> patches = new ArrayList<>();
        final List<Integer> searchProgressCounts = new ArrayList<>();
        final List<int[]> searchResults = new ArrayList<>();
        final List<int[]> spectrumPoints = new ArrayList<>();
        final List<Boolean> spectrumDoneFlags = new ArrayList<>();
        int searchFailedCount = 0;
        int tunerDisabledCount = 0;

        @Override
        public void onStatusChanged(@NonNull final TunerStatus status) {
            statuses.add(status);
        }

        @Override
        public void onFrequencyChanged(final int frequencyKhz) {}

        @Override
        public void onStatePatch(@NonNull final RadioStatePatch patch) {
            patches.add(patch);
        }

        @Override
        public void onSearchProgress(final int count) {
            searchProgressCounts.add(count);
        }

        @Override
        public void onSearchDone(@NonNull final int[] stations) {
            searchResults.add(stations);
        }

        @Override
        public void onSearchFailed() {
            searchFailedCount++;
        }

        @Override
        public void onSpectrumPoint(final int frequencyKhz, final int rmssi, final int sinr) {
            spectrumPoints.add(new int[]{frequencyKhz, rmssi, sinr});
        }

        @Override
        public void onSpectrumDone(final boolean cancelled) {
            spectrumDoneFlags.add(cancelled);
        }

        @Override
        public void onInvalidAntennaError() {}

        @Override
        public void onError(@NonNull final String message) {}

        @Override
        public void onTunerDisabled() {
            tunerDisabledCount++;
        }

        @Override
        public void onUnexpectedExit(final int exitCode) {}
    }

    private static final class MapJsonObject implements NativeEventParser.JsonObjectView {
        private final Map<String, Object> entries = new LinkedHashMap<>();

        MapJsonObject put(final String key, @Nullable final Object value) {
            entries.put(key, value);
            return this;
        }

        @Override
        public boolean has(final String key) {
            return entries.containsKey(key);
        }

        @Override
        public boolean isNull(final String key) {
            return entries.containsKey(key) && entries.get(key) == null;
        }

        @Override
        public String optString(final String key, final String fallback) {
            final Object val = entries.get(key);
            return val instanceof String ? (String) val : fallback;
        }

        @Override
        public int optInt(final String key, final int fallback) {
            final Object val = entries.get(key);
            return val instanceof Number ? ((Number) val).intValue() : fallback;
        }

        @Override
        public boolean optBoolean(final String key, final boolean fallback) {
            final Object val = entries.get(key);
            return val instanceof Boolean ? (Boolean) val : fallback;
        }

        @Nullable
        @Override
        public NativeEventParser.JsonObjectView optObject(final String key) {
            final Object val = entries.get(key);
            return val instanceof NativeEventParser.JsonObjectView
                    ? (NativeEventParser.JsonObjectView) val
                    : null;
        }

        @Nullable
        @Override
        public NativeEventParser.JsonArrayView optArray(final String key) {
            final Object val = entries.get(key);
            return val instanceof NativeEventParser.JsonArrayView
                    ? (NativeEventParser.JsonArrayView) val
                    : null;
        }

        @Override
        public Iterable<String> keys() {
            return entries.keySet();
        }

        @Override
        public int length() {
            return entries.size();
        }
    }

    private static final class ListJsonArray implements NativeEventParser.JsonArrayView {
        private final int[] items;

        ListJsonArray(final int... items) {
            this.items = items;
        }

        @Override
        public int length() {
            return items.length;
        }

        @Override
        public int optInt(final int index, final int fallback) {
            return index >= 0 && index < items.length ? items[index] : fallback;
        }
    }
}
