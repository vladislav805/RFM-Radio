package com.vlad805.fmradio.service;

import com.vlad805.fmradio.controller.RadioState;
import com.vlad805.fmradio.service.fm.RadioStatePatch;
import com.vlad805.fmradio.service.recording.RdsSnapshot;
import com.vlad805.fmradio.service.recording.RfmMetadata;
import com.vlad805.fmradio.service.recording.RfmMetadataCodec;
import com.vlad805.fmradio.service.recording.RfmMetadataEvent;

import org.junit.Test;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import static org.junit.Assert.assertEquals;

public class RecordingTimelineTest {
    @Test public void refreshAndTagClearSurviveRecordingRoundTrip() throws Exception {
        RadioState state = new RadioState();
        RadioStatePatch initial = new RadioStatePatch();
        initial.setFrequency(96200);
        initial.setPs("XtremeFM");
        initial.setPi("7709");
        initial.setRt("Song");
        initial.setRtPlusFields(Map.of("ITEM.TITLE", "Song"));
        state.applyPatch(initial);
        List<RfmMetadataEvent> timeline = new ArrayList<>();
        timeline.add(new RfmMetadataEvent(0, FMService.createRdsSnapshot(state)));
        RadioStatePatch refresh = new RadioStatePatch();
        refresh.setStereo(false);
        refresh.setRmssi(-74);
        refresh.setSinr(18);
        state.applyPatch(refresh);
        timeline.add(new RfmMetadataEvent(120000, FMService.createRdsSnapshot(state)));
        RadioStatePatch clear = new RadioStatePatch();
        clear.setRtPlusFields(Map.of("ITEM.TITLE", ""));
        state.applyPatch(clear);
        timeline.add(new RfmMetadataEvent(121000, FMService.createRdsSnapshot(state)));
        RfmMetadata decoded = RfmMetadataCodec.decode(RfmMetadataCodec.encode(new RfmMetadata(null, timeline)));
        RdsSnapshot kept = decoded.getEventAt(120000).getSnapshot();
        assertEquals("XtremeFM", kept.getPs());
        assertEquals("7709", kept.getPi());
        assertEquals("Song", kept.getRt());
        assertEquals(-74, kept.getRmssi());
        assertEquals("Song", kept.getRtPlus().get("ITEM.TITLE"));
        assertEquals("", decoded.getEventAt(121000).getSnapshot().getRtPlus().get("ITEM.TITLE"));
    }

    @Test public void stationIdentityRemainsStableWithoutSpuriousResetAndClearsOnceOnConfirmedChange() throws Exception {
        RadioState state = new RadioState();
        RadioStatePatch initial = new RadioStatePatch();
        initial.setFrequency(103400);
        initial.setPs("DFM");
        initial.setPi("7709");
        initial.setRt("BODYBANGERS");
        initial.setCountry("RU");
        state.applyPatch(initial);

        List<RfmMetadataEvent> timeline = new ArrayList<>();
        timeline.add(new RfmMetadataEvent(0, FMService.createRdsSnapshot(state)));

        // After native quarantines a transient mismatch, the next valid RT update keeps PS/PI/country intact.
        RadioStatePatch rtUpdate = new RadioStatePatch();
        rtUpdate.setRt("BODYBANG");
        state.applyPatch(rtUpdate);
        timeline.add(new RfmMetadataEvent(10000, FMService.createRdsSnapshot(state)));

        // Confirmed station change resets old metadata once and applies the new station.
        RadioStatePatch confirmedChange = new RadioStatePatch();
        confirmedChange.setPs("NEWSTAT");
        confirmedChange.setPi("7F0D");
        confirmedChange.setRt("");
        confirmedChange.setCountry("");
        state.applyPatch(confirmedChange);
        timeline.add(new RfmMetadataEvent(20000, FMService.createRdsSnapshot(state)));

        RfmMetadata decoded = RfmMetadataCodec.decode(RfmMetadataCodec.encode(new RfmMetadata(null, timeline)));
        RdsSnapshot at10s = decoded.getEventAt(10000).getSnapshot();
        assertEquals("DFM", at10s.getPs());
        assertEquals("7709", at10s.getPi());
        assertEquals("BODYBANG", at10s.getRt());
        assertEquals("RU", at10s.getCountry());

        RdsSnapshot at20s = decoded.getEventAt(20000).getSnapshot();
        assertEquals("NEWSTAT", at20s.getPs());
        assertEquals("7F0D", at20s.getPi());
        assertEquals("", at20s.getRt());
        assertEquals("", at20s.getCountry());
    }

    @Test
    public void rtFirstAcquiresPiAndZeroPiPsPreservesOrLeavesIdentityUnknownInRfm1() throws Exception {
        final RadioState state = new RadioState();
        final List<RfmMetadataEvent> timeline = new ArrayList<>();

        // Fresh tune -> RT-only patch with leading-zero lowercase hex PI (Iris formatting).
        final RadioStatePatch rtFirst = new RadioStatePatch();
        rtFirst.setFrequency(103400);
        rtFirst.setRt("First RT Only");
        rtFirst.setPi("a1b");
        state.applyPatch(rtFirst);
        timeline.add(new RfmMetadataEvent(0, FMService.createRdsSnapshot(state)));

        // Zero-PI PS omits PI on the wire (patch.getPi() == null) while updating PS/PTY.
        final RadioStatePatch zeroPs = new RadioStatePatch();
        zeroPs.setPs("DFM");
        zeroPs.setPty(10);
        state.applyPatch(zeroPs);
        timeline.add(new RfmMetadataEvent(5000, FMService.createRdsSnapshot(state)));

        // Retune clears station metadata including PI; fresh zero-PI PS leaves PI unknown.
        final RadioStatePatch retuneReset = new RadioStatePatch();
        retuneReset.setFrequency(102800);
        retuneReset.setPs("");
        retuneReset.setRt("");
        retuneReset.setPi("");
        retuneReset.setPty(0);
        state.applyPatch(retuneReset);

        final RadioStatePatch freshZeroPs = new RadioStatePatch();
        freshZeroPs.setPs("ZERO PS");
        freshZeroPs.setPty(11);
        state.applyPatch(freshZeroPs);
        timeline.add(new RfmMetadataEvent(10000, FMService.createRdsSnapshot(state)));

        // First nonzero RT on the new station (HCI 4-digit uppercase hex) establishes PI.
        final RadioStatePatch newRtFirst = new RadioStatePatch();
        newRtFirst.setRt("New Station RT");
        newRtFirst.setPi("0F0D");
        state.applyPatch(newRtFirst);
        timeline.add(new RfmMetadataEvent(15000, FMService.createRdsSnapshot(state)));

        final RfmMetadata decoded = RfmMetadataCodec.decode(
                RfmMetadataCodec.encode(new RfmMetadata(null, timeline))
        );

        final RdsSnapshot at0s = decoded.getEventAt(0).getSnapshot();
        assertEquals("", at0s.getPs());
        assertEquals("First RT Only", at0s.getRt());
        assertEquals("0A1B", at0s.getPi());

        final RdsSnapshot at5s = decoded.getEventAt(5000).getSnapshot();
        assertEquals("DFM", at5s.getPs());
        assertEquals(10, at5s.getPty());
        assertEquals("0A1B", at5s.getPi());

        final RdsSnapshot at10s = decoded.getEventAt(10000).getSnapshot();
        assertEquals("ZERO PS", at10s.getPs());
        assertEquals("", at10s.getPi());

        final RdsSnapshot at15s = decoded.getEventAt(15000).getSnapshot();
        assertEquals("ZERO PS", at15s.getPs());
        assertEquals("New Station RT", at15s.getRt());
        assertEquals("0F0D", at15s.getPi());
    }
}
