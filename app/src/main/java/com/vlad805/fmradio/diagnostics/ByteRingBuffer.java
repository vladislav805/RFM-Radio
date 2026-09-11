package com.vlad805.fmradio.diagnostics;

import java.io.IOException;
import java.io.OutputStream;

final class ByteRingBuffer {
    private final byte[] data;
    private int start;
    private int size;

    ByteRingBuffer(final int capacity) {
        if (capacity <= 0) {
            throw new IllegalArgumentException("capacity must be positive");
        }

        data = new byte[capacity];
    }

    synchronized void append(final byte[] source, final int offset, final int length) {
        if (length <= 0) {
            return;
        }

        if (offset < 0 || length > source.length - offset) {
            throw new IndexOutOfBoundsException();
        }

        if (length >= data.length) {
            System.arraycopy(source, offset + length - data.length, data, 0, data.length);
            start = 0;
            size = data.length;
            return;
        }

        final int overflow = Math.max(0, size + length - data.length);
        start = (start + overflow) % data.length;
        size -= overflow;

        final int writeAt = (start + size) % data.length;
        final int firstPart = Math.min(length, data.length - writeAt);
        System.arraycopy(source, offset, data, writeAt, firstPart);

        if (firstPart < length) {
            System.arraycopy(source, offset + firstPart, data, 0, length - firstPart);
        }

        size += length;
    }

    synchronized void writeTo(final OutputStream output) throws IOException {
        final int firstPart = Math.min(size, data.length - start);
        output.write(data, start, firstPart);

        if (firstPart < size) {
            output.write(data, 0, size - firstPart);
        }
    }

    synchronized int size() {
        return size;
    }
}
