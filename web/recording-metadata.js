// RFM1 v1, as written by RecordingMetadataIO and RfmMetadataCodec in the Android app.
const RfmRecording = (() => {
    const FIELD_FREQUENCY = 1 << 0;
    const FIELD_PI = 1 << 1;
    const FIELD_PTY = 1 << 2;
    const FIELD_TP = 1 << 3;
    const FIELD_STEREO = 1 << 4;
    const FIELD_RMSSI = 1 << 5;
    const FIELD_SINR = 1 << 6;
    const FIELD_COUNTRY = 1 << 7;
    const FIELD_PS = 1 << 8;
    const FIELD_RT = 1 << 9;
    const FIELD_RT_PLUS = 1 << 10;
    const KNOWN_FIELDS = (
        FIELD_FREQUENCY | FIELD_PI | FIELD_PTY | FIELD_TP | FIELD_STEREO |
        FIELD_RMSSI | FIELD_SINR | FIELD_COUNTRY | FIELD_PS | FIELD_RT | FIELD_RT_PLUS
    );
    const PI_UNKNOWN = 0xffff;
    const METRIC_UNKNOWN = 0x7fff;

    const maxInnerSize = 4 * 1024 * 1024;
    const maxTagSize = 2 * 1024 * 1024; // WAV and ID3 limit in RecordingMetadataIO.
    const decoder = new TextDecoder();

    function requireData(condition) {
        if (!condition) {
            throw new Error("Invalid recording metadata");
        }
    }

    async function read(file, offset, length) {
        requireData(offset + length <= file.size);

        return new Uint8Array(await file.slice(offset, offset + length).arrayBuffer());
    }

    function startsWith(bytes, prefix) {
        if (bytes.length < prefix.length) {
            return false;
        }

        for (let i = 0; i < prefix.length; i++) {
            if (bytes[i] !== prefix.charCodeAt(i)) {
                return false;
            }
        }

        return true;
    }

    class Reader {
        constructor(bytes) {
            this.bytes = bytes;
            this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
            this.offset = 0;
        }

        take(length) {
            requireData(this.offset + length <= this.bytes.length);

            const slice = this.bytes.subarray(this.offset, this.offset + length);

            this.offset += length;

            return slice;
        }

        u8() {
            return this.view.getUint8(this.offset++);
        }

        u16() {
            const value = this.view.getUint16(this.offset, true);

            this.offset += 2;

            return value;
        }

        u32() {
            const value = this.view.getUint32(this.offset, true);

            this.offset += 4;

            return value;
        }

        metric() {
            const value = this.view.getInt16(this.offset, true);

            this.offset += 2;

            return value === METRIC_UNKNOWN ? null : value;
        }

        string(length) {
            return decoder.decode(this.take(length));
        }
    }

    async function wavTag(file) {
        for (let offset = 12; offset + 8 <= file.size;) {
            const chunk = await read(file, offset, 8);
            const size = new DataView(chunk.buffer).getUint32(4, true);

            if (startsWith(chunk, "rfmr")) {
                requireData(size <= maxTagSize);

                return read(file, offset + 8, size);
            }

            offset += 8 + size + (size % 2);
        }

        return null;
    }

    function syncSafe(bytes) {
        return bytes.reduce((n, b) => n * 128 + (b & 127), 0);
    }

    async function mp3Tag(file, header) {
        const version = header[3];

        if (version !== 3 && version !== 4) {
            return null;
        }

        const owner = "com.vlad805.fmradio.rfm1\0";
        const end = 10 + syncSafe(header.subarray(6, 10));

        requireData(end <= file.size);

        for (let offset = 10; offset + 10 <= end;) {
            const frame = await read(file, offset, 10);

            if (frame[0] === 0) {
                break;
            }

            const size = version === 3
                ? new DataView(frame.buffer).getUint32(4)
                : syncSafe(frame.subarray(4, 8));

            offset += 10;

            requireData(offset + size <= end);

            if (
                startsWith(frame, "PRIV") &&
                size >= owner.length &&
                startsWith(await read(file, offset, owner.length), owner)
            ) {
                requireData(size <= maxTagSize);
                return read(file, offset + owner.length, size - owner.length);
            }

            offset += size;
        }

        return null;
    }

    function opusComment(packet) {
        const r = new Reader(packet);

        if (r.string(8) !== "OpusTags") {
            return null;
        }

        r.take(r.u32()); // Vendor string

        const count = r.u32();

        for (let i = 0; i < count; i++) {
            const comment = r.take(r.u32());

            if (startsWith(comment, "RFM_META=")) {
                const binary = atob(decoder.decode(comment.subarray(9)));

                return Uint8Array.from(binary, char => char.charCodeAt(0));
            }
        }

        return null;
    }

    async function opusTag(file) {
        // OpusHead occupies the first page. OpusTags may span multiple 65,025-byte pages.
        let offset = 0;
        let length = 0;
        const parts = [];

        while (offset < file.size) {
            const header = await read(file, offset, 27);

            requireData(startsWith(header, "OggS") && header[4] === 0);

            const lacing = await read(file, offset + 27, header[26]);
            const start = offset + 27 + lacing.length;
            const pageSize = lacing.reduce((sum, n) => sum + n, 0);

            requireData(start + pageSize <= file.size);

            if (offset === 0) {
                if (pageSize < 8 || !startsWith(await read(file, start, 8), "OpusHead")) {
                    return null;
                }
            } else {
                requireData(lacing.length && Boolean(header[5] & 1) === (parts.length > 0));

                const last = lacing.findIndex(n => n < 255);
                const size = last < 0 ? pageSize : last * 255 + lacing[last];

                length += size;

                requireData(length <= 8 * 1024 * 1024); // Base64 plus other Vorbis comments.

                parts.push(await read(file, start, size));

                if (last >= 0) {
                    const packet = new Uint8Array(length);
                    let pos = 0;

                    for (const part of parts) {
                        packet.set(part, pos);
                        pos += part.length;
                    }

                    return opusComment(packet);
                }
            }

            offset = start + pageSize;
        }

        requireData(parts.length === 0);

        return null;
    }

    async function inflate(data) {
        const header = new Reader(data);

        requireData(header.string(4) === "RFM1" && header.u16() === 1);

        const size = header.u32();

        requireData(size >= 6 && size <= maxInnerSize);

        const stream = new Blob([data.subarray(10)]).stream().pipeThrough(new DecompressionStream("deflate"));
        const reader = stream.getReader();
        const raw = new Uint8Array(size);
        let offset = 0;

        while (true) {
            const { done, value } = await reader.read();

            if (done) {
                break;
            }

            if (offset + value.length > size) {
                await reader.cancel();
                throw new Error("RFM1 size mismatch");
            }

            raw.set(value, offset);
            offset += value.length;
        }

        requireData(offset === size);

        return raw;
    }

    function timeline(bytes) {
        const r = new Reader(bytes);
        const bins = r.u16();

        requireData(bins <= 512);

        const peaks = r.take(bins);
        const count = r.u32();

        requireData(count <= (bytes.length - r.offset) / 6);

        const events = [];
        const state = {
            frequency: 0,
            pi: "",
            pty: 0,
            tp: false,
            stereo: false,
            rmssi: null,
            sinr: null,
            country: "",
            ps: "",
            rt: "",
            rtPlus: [],
        };

        for (let i = 0; i < count; i++) {
            const time = r.u32();
            const mask = r.u16();

            requireData((mask & ~KNOWN_FIELDS) === 0);

            if (mask & FIELD_FREQUENCY) {
                state.frequency = r.u32() | 0;
            }

            if (mask & FIELD_PI) {
                const pi = r.u16();
                state.pi = pi === PI_UNKNOWN ? "" : pi.toString(16).toUpperCase().padStart(4, "0");
            }

            if (mask & FIELD_PTY) {
                state.pty = r.u8();
            }

            if (mask & FIELD_TP) {
                state.tp = Boolean(r.u8());
            }

            if (mask & FIELD_STEREO) {
                state.stereo = Boolean(r.u8());
            }

            if (mask & FIELD_RMSSI) {
                state.rmssi = r.metric();
            }

            if (mask & FIELD_SINR) {
                state.sinr = r.metric();
            }

            if (mask & FIELD_COUNTRY) {
                state.country = r.string(r.u8());
            }

            if (mask & FIELD_PS) {
                state.ps = r.string(r.u8());
            }

            if (mask & FIELD_RT) {
                state.rt = r.string(r.u16());
            }

            if (mask & FIELD_RT_PLUS) {
                state.rtPlus = [];
                const fields = r.u8();

                for (let j = 0; j < fields; j++) {
                    const key = r.string(r.u8());
                    const value = r.string(r.u16());

                    if (key && value) {
                        state.rtPlus.push([key, value]);
                    }
                }
            }

            events.push({ time, ...state });
        }

        return {
            peaks,
            events: events.sort((a, b) => a.time - b.time),
        };
    }

    async function parse(file) {
        const header = await read(file, 0, Math.min(12, file.size));
        let tag;

        if (startsWith(header, "RIFF") && startsWith(header.subarray(8), "WAVE")) {
            tag = await wavTag(file);
        } else if (startsWith(header, "ID3")) {
            tag = await mp3Tag(file, header);
        } else if (startsWith(header, "OggS")) {
            tag = await opusTag(file);
        }

        return tag ? timeline(await inflate(tag)) : null;
    }

    function eventAt(events, time) {
        let lo = 0;
        let hi = events.length;

        while (lo < hi) {
            const mid = Math.floor((lo + hi) / 2);

            if (events[mid].time <= time) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }

        return events[lo - 1];
    }

    return { parse, eventAt };
})();
