package com.vlad805.fmradio.diagnostics;

import org.junit.Test;

import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;

import static org.junit.Assert.assertEquals;

public class ByteRingBufferTest {
    @Test
    public void retainsNewestBytesWhenBufferWraps() throws Exception {
        final ByteRingBuffer buffer = new ByteRingBuffer(8);

        append(buffer, "abcde");
        append(buffer, "fghijk");

        assertEquals("defghijk", contents(buffer));
        assertEquals(8, buffer.size());
    }

    @Test
    public void oversizedAppendRetainsItsTail() throws Exception {
        final ByteRingBuffer buffer = new ByteRingBuffer(5);

        append(buffer, "before");
        append(buffer, "123456789");

        assertEquals("56789", contents(buffer));
    }

    private static void append(final ByteRingBuffer buffer, final String value) {
        final byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
        buffer.append(bytes, 0, bytes.length);
    }

    private static String contents(final ByteRingBuffer buffer) throws Exception {
        final ByteArrayOutputStream output = new ByteArrayOutputStream();
        buffer.writeTo(output);
        return output.toString(StandardCharsets.UTF_8.name());
    }
}
