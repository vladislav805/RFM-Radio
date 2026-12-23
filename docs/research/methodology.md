# A reproducible receiver experiment

[Research index](README.md) · [Hardware checklist](../../AGENTS.md) · [Stereo examples](qualcomm-stereo-behavior.md)

## 1. Identify and isolate

Record model and codename, system and vendor builds separately, ABI, RFM revision and clean/dirty status, diagnostic patch hash, antenna and audio path. Check out a disposable copy of the exact source under test. Retain any relevant uncommitted changes separately. Do not copy previous diagnostic patches over a newer backend without reviewing the serializer and test coverage. Use [the native guide](../../fmbin-rs/AGENTS.md) for build and host tests. Keep diagnostic binaries out of the installed app and its assets.

Example read-only preflight for an authorized development device, with the selected serial in `ANDROID_SERIAL`. Do not publish the serial or full property dumps.

```sh
adb devices -l
adb shell getprop ro.product.device
adb shell getprop ro.build.fingerprint
adb shell getprop ro.vendor.build.fingerprint
adb shell getprop ro.product.cpu.abilist
adb shell 'ls -l /dev/radio0 /sys/class/video4linux/radio0/device/driver'
adb shell 'ps -A | grep -Ei "fmbin|fmradio|bluetooth"'
adb shell 'dumpsys audio | grep -Ei "fm.tuner|headset|headphone"'
```

Check the active app and prior helper sessions. A persistent Bluetooth service alone is not evidence that the tuner is owned. Never compete with a running owner. Use a unique temporary path, compare device and host hashes, verify `--probe`, the launch `ready` backend, process maps and enabled state. No system libraries, firmware or NV need replacement.

## 2. Capture and command logging

- Keep the wired antenna stationary. Log RF site changes, AF, spacing, region, hard mute, capture gain and output state. Use [verified FM_TUNER](../fm/audio-routing.md) with no acoustic monitoring for noisy channels. Fail a take on unexpected route, silence, format or transport loss.
- Record continuous signed little-endian 16-bit stereo at 48 kHz. A frame is four bytes. A 17 ms read is 816 frames. Log read index, length and route checks. Record AudioTimestamp frame position and timestamp using `TIMEBASE_MONOTONIC`. Estimate frame-zero time by the median of `timestamp_ns − position × 10⁹ / sample_rate`. Check residuals, gaps, non-monotonic positions and unexplained discontinuities. Do not align by host USB arrival if device times are available.
- In an isolated helper log complete [HCI frames](../backends/hci_qcom.md) and device monotonic timestamps at TX and RX, including asynchronous events, command IDs, receiver state, retunes and every automatic reapplication. Match completion to opcode, preserve negative statuses and rejected lengths, count timeouts, retries and late responses. Clear stale state before the next test. An unnumbered event stream cannot prove that no event was dropped.
- Start at the normal cadence. For faster research polls, suppress the ordinary poller in the diagnostic build and serialize station and debug requests, targeting 10 pairs/s only after stable operation. Log latency and back off or stop on errors. Repeat a take with no polling. Never bypass flow control to achieve a nominal rate.
- Log three kinds of evidence separately. A success status acknowledges a request. A dedicated getter can return a state at a particular instant. A PCM change demonstrates behavior and still may not reveal the underlying parameter. GET_BLEND_TABLE is not a getter for SET_STEREO_MODE.

## 3. Design comparisons

Survey the band and dwell at candidates before classifying. Include strong centered reception, a naturally weak center, deliberate offsets and at least two noise channels for common-gain work. Interstation noise can vary. Detuning does not establish interference. Use automatic stereo and forced mono as controls, isolate one byte at a time and verify every unrelated byte. Keep strict allowlists. No table SET, guessed opcodes, default-data writes or persistent configuration changes.

Alternate starting order across takes. Keep a single tune through reversals, including repeated identical requests to identify command transients. For the [center and offset comparison](qualcomm-stereo-behavior.md#center-and-offset-comparison) use two usable 21 s blocks per state after 4.5 s settling. For [gain](qualcomm-soft-mute.md) use two 12 s blocks per state starting 3.5 s after TX, ending 0.5 s before the next nominal command. Keep transitions in raw files. Include forced-mono transitions to measure PCM latency separately from the reported mode. With no forced-mono response, first check whether input was already effectively mono.

For persistence, establish a clear positive contrast. Seed each control separately. Test the same frequency, away/back, disable/enable and orderly helper restart. Suppress automatic stereo and mute requests only during the specific diagnostic interval and verify their absence in TX. Compare the untouched result with immediate explicit controls. A host writing the same value again demonstrates reapplication. Even a reproducible untouched audio signature is only indirect evidence for retained firmware state.

### Detector and search comparisons

For a receiver-only study, separate [tuning and injection sweeps](qualcomm-channel-detector.md#frequency-response) from [search notifications](qualcomm-search-behavior.md#native-search). Log the confirmed frequency, read-back policy and thresholds, tune subevent, early readings and settled distribution. Keep the final station and debug bytes separately with their device timestamps. Record unavailable observations explicitly. Silence or a lack of audio capture cannot establish audio quality.

Predeclare reference frequencies and exclusions, retain unlisted hits and report missed references. Count stops per traversal separately from distinct frequencies. Cross direction with spacing and record wraps. Compare classification and local ranking on held-out station groups. Repeated polls of the same signal share conditions.

Keep the device clock at the TX and RX callback boundary separate from host receipt of stdout and stderr. Match command responses by opcode. Group asynchronous events by actual search and tune transmissions, then verify the event order and response counts. A phase label attached while draining a pipe can lag. Preserve untagged late events after cancel and count duplicate ends before backend dispatch. Separate baseline passes from preset changes. Compare observed lists with helper publications and trace Java behavior separately.

For RDS, align PI-bearing messages to tune confirmation, retain early and late messages separately and compare both approach directions. Pair explicit state resets with their triggering callbacks. Do not equate lock with successful decoding or a native send with a visible UI change. [Lifecycle evidence](qualcomm-search-lifecycle.md) distinguishes hardware timing from simulated replacement.

## 4. Measure without integer overflow

This snippet accepts a selected continuous stereo window. Widen *before* adding or subtracting. A squared difference can exceed signed 32-bit range. Compute power in floating point.

```python
import numpy as np

def measure(raw_pcm16le, rate=48000, tolerance=0):
    x = np.frombuffer(raw_pcm16le, dtype="<i2").reshape(-1, 2)
    left, right = x.astype(np.int32).T
    mid = (left + right) * 0.5
    mask = np.abs(left - right) <= tolerance
    edges = np.flatnonzero(np.diff(np.r_[False, mask, False])).reshape(-1, 2)
    for start, end in edges:
        if (end - start) * 1000 >= 5 * rate:
            rms = np.sqrt(np.mean(mid[start:end] ** 2))
            yield start, end, (end - start) * 1000 / rate, rms / 32768
```

Endpoints are exclusive. Repeat with tolerances 8 and 32 raw counts, report Mid RMS, exact run durations and censored edges, and check signed L−R bias. Use `20 log10(RMS(Side)/RMS(Mid))` with zero and silent cases identified separately. Pool powers before taking a ratio when combining unequal durations. Total channel power is mean Mid² plus mean Side². Check saturation near the rails even without exact endpoint counts. Compare aligned 5 ms flanks, 100 ms width variation, HF energy and envelope spectra. For status agreement, specify sample-and-hold policy, latency, frame length and width threshold. Compare temporal proximity to a chance baseline.

For RF matching, group frames by the same signed RMSSI/SINR pair and compare modes with identical cell weights, for example the smaller count in each shared cell. Report overlap, individual block contrasts and effects of reversal. Hundreds of adjacent frames are not hundreds of independent trials. Match content with a controlled transmitter if possible. Without one, do not claim THD, true separation, pilot thresholds or subjective superiority. Common fixed gain across listening copies preserves comparative level.

## 5. Finish even on error

Restore the approved baseline for the session, verify TX and acknowledgements, then disable and shut down the receiver. Confirm helper exit and route release. The Poco investigation restored soft mute enabled and automatic stereo. Keep original PCM, clock and raw logs together with checksums, analysis version and source revision outside Git. Verify copies before removing only the temporary files created by the run. Publish sanitized small evidence tables. Document negative results with the observed RF range, whether a trigger actually occurred and which control proved the test was sensitive.
