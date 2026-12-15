package com.vlad805.fmradio.service.recording;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

import java.io.File;

public class RecordingStorageTest {
    @Rule
    public final TemporaryFolder temporaryFolder = new TemporaryFolder();

    @Test
    public void acceptsFileInsideRecordingDirectory() throws Exception {
        final File root = temporaryFolder.newFolder("RFM-Recordings");
        final File recording = new File(new File(root, "station"), "recording.mp3");

        assertTrue(RecordingStorage.isFileInsideDirectory(root, recording));
    }

    @Test
    public void rejectsFileOutsideRecordingDirectory() throws Exception {
        final File root = temporaryFolder.newFolder("RFM-Recordings");
        final File sibling = temporaryFolder.newFolder("RFM-Recordings-old");
        final File recording = new File(sibling, "recording.mp3");

        assertFalse(RecordingStorage.isFileInsideDirectory(root, recording));
    }

    @Test
    public void rejectsPathTraversal() throws Exception {
        final File root = temporaryFolder.newFolder("RFM-Recordings");
        final File recording = new File(root, "../recording.mp3");

        assertFalse(RecordingStorage.isFileInsideDirectory(root, recording));
    }

    @Test
    public void validatesFilenameTemplatesAndRejectsUnsafeCharacters() {
        assertTrue(RecordingStorage.isValidFilenameTemplate("RFM-{year}{month}{date}-{hour}{minute}{second}-{frequency}"));
        assertTrue(RecordingStorage.isValidFilenameTemplate("{counter}_{pi}"));
        assertFalse(RecordingStorage.isValidFilenameTemplate(""));
        assertFalse(RecordingStorage.isValidFilenameTemplate("   "));
        assertFalse(RecordingStorage.isValidFilenameTemplate("dir/file"));
        assertFalse(RecordingStorage.isValidFilenameTemplate("dir\\file"));
        assertFalse(RecordingStorage.isValidFilenameTemplate("FM-{hour}:{minute}"));
        assertFalse(RecordingStorage.isValidFilenameTemplate("FM-*{frequency}"));
        assertFalse(RecordingStorage.isValidFilenameTemplate("FM-?{frequency}"));
        assertFalse(RecordingStorage.isValidFilenameTemplate("FM-\"{pi}\""));
        assertFalse(RecordingStorage.isValidFilenameTemplate("FM-<test>"));
        assertFalse(RecordingStorage.isValidFilenameTemplate("FM-a|b"));
        assertFalse(RecordingStorage.isValidFilenameTemplate("FM-.."));
        assertFalse(RecordingStorage.isValidFilenameTemplate("FM-trailing."));
        assertFalse(RecordingStorage.isValidFilenameTemplate("FM-{unknown}"));
    }

    @Test
    public void validatesDirectoryTemplatesAndAllowsNestedSubdirectories() {
        assertTrue(RecordingStorage.isValidDirectoryTemplate(""));
        assertTrue(RecordingStorage.isValidDirectoryTemplate("{year}-{month}-{date}"));
        assertTrue(RecordingStorage.isValidDirectoryTemplate("{year}/{month}"));
        assertFalse(RecordingStorage.isValidDirectoryTemplate("../escape"));
        assertFalse(RecordingStorage.isValidDirectoryTemplate("{year}:{month}"));
        assertFalse(RecordingStorage.isValidDirectoryTemplate("bad*/{date}"));
        assertFalse(RecordingStorage.isValidDirectoryTemplate("{year}/{bad}"));
    }
}
