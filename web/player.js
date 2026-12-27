"use strict";

const byId = id => document.getElementById(id);
const audio = byId("audio");
const picker = byId("file");
const seek = byId("seek");
const play = byId("play");
const canvas = byId("waveform");
const ctx = canvas.getContext("2d");
const panel = byId("panel");
const bars = document.querySelectorAll(".signal__bar");
const dash = "—";

const ptyNames = {
    RDS: [
        "", "News", "Affairs", "Information", "Sport", "Education", "Drama", "Culture", "Science", "Varied", "Pop", "Rock",
        "Easy", "Light Classic", "Classical", "Other Music", "Weather", "Finance", "Children", "Social", "Religion", "Phone-in",
        "Travel", "Leisure", "Jazz", "Country", "National", "Oldies", "Folk", "Documentary", "Alarm Test", "Alarm",
    ],
    RBDS: [
        "", "News", "Information", "Sports", "Talk", "Rock", "Classic Rock", "Adult Hits", "Soft Rock", "Top 40", "Country",
        "Oldies", "Soft", "Nostalgia", "Jazz", "Classical", "R&B", "Soft R&B", "Foreign", "Relig. Music", "Relig. Talk",
        "Personality", "Public", "College", "Spanish Talk", "Latin", "Hip Hop", "Unassigned", "Unassigned", "Weather", "Emerg. Test", "Emergency",
    ],
};

const rtPlusLabels = {
    "ITEM.TITLE": "Title",
    "ITEM.ALBUM": "Album",
    "ITEM.TRACKNUMBER": "Track number",
    "ITEM.ARTIST": "Artist",
    "ITEM.COMPOSITION": "Composition",
    "ITEM.MOVEMENT": "Movement",
    "ITEM.CONDUCTOR": "Conductor",
    "ITEM.COMPOSER": "Composer",
    "ITEM.BAND": "Band or orchestra",
    "ITEM.COMMENT": "Comment",
    "ITEM.GENRE": "Genre",
    "INFO.NEWS": "News",
    "INFO.NEWS.LOCAL": "Local news",
    "INFO.STOCKMARKET": "Stock market",
    "INFO.SPORT": "Sport",
    "INFO.LOTTERY": "Lottery",
    "INFO.HOROSCOPE": "Horoscope",
    "INFO.DAILY_DIVERSION": "Daily diversion",
    "INFO.HEALTH": "Health",
    "INFO.EVENT": "Event",
    "INFO.SCENE": "Local scene",
    "INFO.CINEMA": "Cinema",
    "INFO.TV": "Television",
    "INFO.DATE_TIME": "Date and time",
    "INFO.WEATHER": "Weather",
    "INFO.TRAFFIC": "Traffic",
    "INFO.ALARM": "Emergency alert",
    "INFO.ADVERTISEMENT": "Advertisement",
    "INFO.URL": "Web link",
    "INFO.OTHER": "Other information",
    "STATIONNAME.SHORT": "Short station name",
    "STATIONNAME.LONG": "Full station name",
    "PROGRAMME.NOW": "Current programme",
    "PROGRAMME.NEXT": "Next programme",
    "PROGRAMME.PART": "Programme segment",
    "PROGRAMME.HOST": "Presenter",
    "PROGRAMME.EDITORIAL_STAFF": "Editorial team",
    "PROGRAMME.FREQUENCY": "Broadcast frequency",
    "PROGRAMME.HOMEPAGE": "Station website",
    "PROGRAMME.SUBCHANNEL": "Subchannel",
    "PHONE.HOTLINE": "Hotline",
    "PHONE.STUDIO": "Studio phone",
    "PHONE.OTHER": "Other phone",
    "SMS.STUDIO": "Studio SMS",
    "SMS.OTHER": "Other SMS number",
    "EMAIL.HOTLINE": "Hotline email",
    "EMAIL.STUDIO": "Studio email",
    "EMAIL.OTHER": "Other email",
    "MMS.OTHER": "MMS number",
    "CHAT": "Chat message",
    "CHAT.CENTER": "Chat address",
    "VOTE.QUESTION": "Poll question",
    "VOTE.CENTRE": "Where to vote",
    "PRIVATE.56": "Station-defined field 56",
    "PRIVATE.57": "Station-defined field 57",
    "PRIVATE.58": "Station-defined field 58",
    "DESCRIPTOR.PLACE": "Location",
    "DESCRIPTOR.APPOINTMENT": "Scheduled time",
    "DESCRIPTOR.IDENTIFIER": "Identifier",
    "DESCRIPTOR.PURCHASE": "Where to order",
    "DESCRIPTOR.GET_DATA": "Further details",
};

let metadata;
let activeEvent;
let fileUrl;
let frequencyChanges = [];
let markerLabels = [];

function frequencyText(khz) {
    return (khz / 1000).toFixed(khz % 100 === 0 ? 1 : 2);
}

function countryText(code) {
    if (!/^[A-Z]{2}$/.test(code)) {
        return code;
    }

    const flag = String.fromCodePoint(...[...code].map(c => 0x1f1e6 + c.charCodeAt(0) - 65));

    return code + " " + flag;
}

function signalLevel(event) {
    const levels = [];

    if (event?.rmssi != null) {
        levels.push([-105, -90, -80, -70, -60].filter(n => event.rmssi >= n).length);
    }

    if (event?.sinr != null) {
        levels.push([-5, 0, 5, 10, 15].filter(n => event.sinr > n).length);
    }

    return levels.length ? Math.min(...levels) : 0;
}

function showEvent(event) {
    const set = (id, value) => {
        byId(id).textContent = value || dash;
    };

    set("frequency", event?.frequency > 0 && frequencyText(event.frequency));
    set("pi", [countryText(event?.country || ""), event?.pi].filter(Boolean).join(" · "));
    set("ps", event?.ps);
    set("rt", event?.rt);
    set("pty", ptyNames[byId("region").value][event?.pty]);
    byId("tp").hidden = !event?.tp;
    set("mode", event && (event.stereo ? "Stereo" : "Mono"));
    byId("mode").classList.toggle("tuner__mode_stereo", Boolean(event?.stereo));

    const level = signalLevel(event);
    bars.forEach((bar, i) => bar.classList.toggle("signal__bar_active", i < level));

    if (event?.rtPlus !== activeEvent?.rtPlus || !event) {
        const details = byId("rt-plus");

        details.hidden = !event?.rtPlus.length;

        if (details.hidden) {
            details.open = false;
        }

        const rows = [];
        for (const [key, value] of event?.rtPlus || []) {
            const dt = document.createElement("dt");
            const dd = document.createElement("dd");
            dt.className = "rt-plus__label";
            dt.title = key;
            dt.textContent = Object.hasOwn(rtPlusLabels, key) ? rtPlusLabels[key] : key;
            dd.textContent = value;
            rows.push(dt, dd);
        }

        byId("rt-fields").replaceChildren(...rows);
    }

    activeEvent = event;
}

function padByZero(n) {
    return String(n).padStart(2, "0");
}

function clock(seconds) {
    const s = Math.floor(seconds || 0);

    if (s >= 3600) {
        return Math.floor(s / 3600) + ":" + padByZero(Math.floor(s / 60) % 60) + ":" + padByZero(s % 60);
    }

    return Math.floor(s / 60) + ":" + padByZero(s % 60);
}

function layoutWave() {
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    const scale = window.devicePixelRatio || 1;
    canvas.width = Math.round(width * scale);
    canvas.height = Math.round(height * scale);
    ctx.setTransform(scale, 0, 0, scale, 0, 0);
    ctx.font = "12px monospace";

    markerLabels = [];
    const rowEnd = [-1, -1];
    for (const event of frequencyChanges) {
        const x = width * event.time / (1000 * audio.duration);

        if (!Number.isFinite(x) || x > width) {
            continue;
        }

        const label = frequencyText(event.frequency);
        const w = ctx.measureText(label).width + 6;
        const left = Math.max(0, Math.min(width - w, x - w / 2));
        const row = rowEnd.findIndex(end => end < left);

        if (row < 0) {
            continue;
        }

        markerLabels.push({ x, label, left, w, top: row * 15 });
        rowEnd[row] = left + w + 3;
    }

    drawWave();
}

function drawWave() {
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    const progress = audio.duration > 0 ? audio.currentTime / audio.duration : 0;

    ctx.clearRect(0, 0, width, height);

    const peaks = metadata?.peaks;
    const top = markerLabels.length ? 32 : 4;
    const middle = (height + top) / 2;

    if (peaks?.length) {
        const count = Math.min(peaks.length, Math.max(1, Math.floor(width / 3)));
        const step = width / count;

        for (let i = 0; i < count; i++) {
            const from = Math.floor(i * peaks.length / count);
            const to = Math.floor((i + 1) * peaks.length / count);
            const h = Math.max(2, (height - top - 4) * Math.max(...peaks.subarray(from, to)) / 255);
            ctx.fillStyle = i / count < progress ? "#9dcfff" : "#59626b";
            ctx.fillRect(i * step, middle - h / 2, Math.max(1, step - 1), h);
        }
    } else {
        ctx.fillStyle = "#59626b";
        ctx.fillRect(0, middle, width, 3);
        ctx.fillStyle = "#9dcfff";
        ctx.fillRect(0, middle, width * progress, 3);
    }

    for (const { x, label, left, w, top } of markerLabels) {
        ctx.fillStyle = "#ad9cbc";
        ctx.fillRect(x, top + 14, 1, height - top - 14);
        ctx.fillStyle = "#594768";
        ctx.fillRect(left, top, w, 14);
        ctx.fillStyle = "#fff";
        ctx.fillText(label, left + 3, top + 11);
    }

    if (!seek.disabled) {
        ctx.fillStyle = "#dcecff";
        ctx.fillRect(Math.min(width - 2, progress * width), top, 2, height - top);
    }
}

let previewTime = null;

function syncPosition() {
    const time = audio.currentTime;
    const event = metadata && RfmRecording.eventAt(metadata.events, time * 1000);

    if (event !== activeEvent) {
        showEvent(event);
    }

    byId("elapsed").textContent = clock(previewTime ?? time);
    seek.value = time;
    seek.setAttribute("aria-valuetext", clock(time));
    drawWave();
}

function syncControls() {
    const ready = Boolean(fileUrl && audio.readyState >= 1 && !audio.error);
    const canSeek = ready && Number.isFinite(audio.duration) && audio.duration > 0;

    if (!canSeek) {
        previewTime = null;
    }

    play.disabled = !ready;
    seek.disabled = byId("back").disabled = byId("forward").disabled = !canSeek;
    seek.max = canSeek ? audio.duration : 1;
    byId("duration").textContent = clock(canSeek ? audio.duration : 0);
    play.classList.toggle("transport__button_playing", !audio.paused && !audio.ended);
    play.setAttribute("aria-label", audio.paused || audio.ended ? "Play" : "Pause");
    syncPosition();
}

async function openFile(file) {
    if (!file) {
        return;
    }

    const url = URL.createObjectURL(file);
    audio.pause();
    const previous = fileUrl;
    fileUrl = url;
    audio.src = url;
    audio.load();

    if (previous) {
        URL.revokeObjectURL(previous);
    }

    metadata = null;
    frequencyChanges = [];
    showEvent(null);
    byId("filename").textContent = file.name;
    byId("metadata-status").textContent = "Reading recording metadata…";
    byId("audio-status").textContent = "";
    layoutWave();
    syncControls();

    try {
        const result = await RfmRecording.parse(file);

        if (fileUrl !== url) {
            return;
        }

        metadata = result;
        let lastFrequency = 0;

        for (const event of result?.events || []) {
            if (event.frequency <= 0) {
                continue;
            }

            if (lastFrequency && event.frequency !== lastFrequency && event.time > 0) {
                frequencyChanges.push(event);
            }

            lastFrequency = event.frequency;
        }

        byId("metadata-status").textContent = result?.events.length ? "" : "This file has no recorded tuner events.";
        layoutWave();
        syncPosition();
    } catch {
        if (fileUrl === url) {
            byId("metadata-status").textContent = "Could not read the embedded RFM metadata.";
        }
    }
}

picker.addEventListener("change", () => {
    openFile(picker.files[0]);
    picker.value = "";
});

for (const name of ["dragover", "drop"]) {
    window.addEventListener(name, e => {
        if (!e.dataTransfer.types.includes("Files")) {
            return;
        }

        e.preventDefault();
        panel.classList.toggle("player__panel_dragging", name === "dragover");

        if (name === "drop") {
            openFile(e.dataTransfer.files[0]);
        }
    });
}

window.addEventListener("dragleave", e => {
    if (!e.relatedTarget) {
        panel.classList.remove("player__panel_dragging");
    }
});

play.addEventListener("click", async () => {
    if (!audio.paused) {
        return audio.pause();
    }

    const url = fileUrl;

    try {
        await audio.play();
    } catch (error) {
        if (url === fileUrl && error.name !== "AbortError") {
            byId("audio-status").textContent = "Could not start audio playback.";
        }
    }
});

audio.addEventListener("error", () => {
    if (audio.error) {
        byId("audio-status").textContent = "This browser could not play the audio in this file.";
    }

    syncControls();
});

for (const name of ["loadedmetadata", "durationchange"]) {
    audio.addEventListener(name, () => {
        layoutWave();
        syncControls();
    });
}

for (const name of ["play", "pause", "ended"]) {
    audio.addEventListener(name, syncControls);
}

for (const name of ["timeupdate", "seeking", "seeked"]) {
    audio.addEventListener(name, syncPosition);
}

function seekTo(time) {
    audio.currentTime = Math.max(0, Math.min(time, audio.duration));
    syncPosition();
}

function previewPosition(event) {
    if (seek.disabled || event.pointerType === "touch") {
        return;
    }

    const { left, width } = seek.getBoundingClientRect();
    const fraction = Math.max(0, Math.min(1, (event.clientX - left) / width));

    previewTime = Math.round(fraction * audio.duration * 1000) / 1000;
    byId("elapsed").textContent = clock(previewTime);
}

function clearPreview() {
    previewTime = null;
    byId("elapsed").textContent = clock(audio.currentTime);
}

seek.addEventListener("pointerenter", previewPosition);
seek.addEventListener("pointermove", previewPosition);
seek.addEventListener("pointerleave", clearPreview);
seek.addEventListener("pointercancel", clearPreview);
seek.addEventListener("input", () => seekTo(seek.valueAsNumber));
seek.addEventListener("keydown", e => {
    if (["ArrowLeft", "ArrowRight"].includes(e.key)) {
        e.preventDefault();
        seekTo(audio.currentTime + (e.key === "ArrowLeft" ? -1 : 1));
    }
});

byId("back").addEventListener("click", () => seekTo(audio.currentTime - 10));
byId("forward").addEventListener("click", () => seekTo(audio.currentTime + 10));
byId("region").addEventListener("change", () => showEvent(activeEvent));

new ResizeObserver(layoutWave).observe(canvas);
