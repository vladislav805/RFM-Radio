# Signal measurements and the stereo indicator

[FM basics](fundamentals.md) · [Status measurements](../research/qualcomm-stereo-behavior.md#stereo-status-and-pcm-agreement) · [Recording route](audio-routing.md)

Strength describes received level. Signal-to-interference-plus-noise ratio (SINR) describes wanted signal relative to competing energy. A strong reflection or adjacent transmitter can raise measured power while lowering intelligibility. Treat RMSSI as a vendor level estimate. A dBm or dB label in the UI is not a traceable calibration. Do not equate RSSI, RMSSI, SNR and SINR across chips.

## Three controller reports and one audio path

In [events.rs](../../fmbin-rs/src/backend/hci_qcom/events.rs), `handle_tune_status` and `handle_stereo_status` can set `patch.stereo`. The station-parameter completion path checks the pending request, length and success, then updates RMSSI and SINR only. This is the code at the [study baseline](https://github.com/vladislav805/RFM-Radio/tree/83f59e7365e1e6b948f48bbf1fbcbd1f5dd4b17f/fmbin-rs/src/backend/hci_qcom).

| Source | Field origin, zero-based | Limitation |
|---|---|---|
| TUNE_STATUS `01` | [12-byte parameters](../../fmbin-rs/src/backend/hci_qcom/protocol.rs), subevent at 0, LE i32 kHz at 1–4, signed RSSI at 6, stereo_prg at 7, signed SINR at 10, `intf_det_th` at 11 | Snapshot, with special handling during scans and rapid jumps |
| HCI_EV_STEREO_STATUS `03` | First parameter nonzero means reported stereo | Asynchronous and potentially delayed |
| GET_STATION_PARAM `4C0A` | After the complete event's credit and opcode, status replaces the subevent. Relative to the **11 data bytes after status**, RMSSI is at 5, stereo at 6, SINR at 9 and `intf_det_th` at 10. | Discrete samples can miss or overrepresent changes |
| FM_TUNER PCM | Compare L and R, Mid RMS and Side/Mid | Programme, interference, digital offsets and gains all affect width |

RMSSI and SINR in the station response are signed bytes. For example, `B5` becomes −75 after [sign extension](../../fmbin-rs/src/radio/rmssi.rs). Keep the [requested mode](stereo-blend.md) separate from the reported programme state. RFM uses tune and asynchronous events for the badge. Substituting sampled `stereo_prg` can increase flicker and worsen agreement with audio when signal blending is disabled. See [agreement and latency measurements](../research/qualcomm-stereo-behavior.md#stereo-status-and-pcm-agreement).

### Why sample inequality fails

In a six-second forced-mono capture without diagnostic polling, **every frame had different left and right samples**. Widening PCM16 to signed 32-bit before subtraction gave L−R from +3 to +6 counts, mean +4.30, population standard deviation 0.94 and maximum absolute difference 6. Channel correlation was 0.99999999 and Side/Mid was −69.23 dB. A tiny persistent bias accounts for most of this residual. The output was effectively mono. See the [original window reference](../research/qualcomm-stereo-behavior.md#short-channel-equality-intervals).

Check bias and near-equality alongside exact equality, Mid level and [measured width](fundamentals.md). Even substantial Side energy can come from noise. Measuring separation requires a known input. The pilot diagnostic can remain high during forced mono. Reporting latency can exceed the time it takes decoded audio to change.

Detecting energy near 19 kHz and tracking its phase are different decisions. A phase-locked loop (PLL) adjusts a local reference to follow the pilot. The [debug structure](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L700-L708) places `pilot_pil` fifth, matching the one-based `PILOTPLL` selector below. The [getter](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L425-L443) selects other bytes. Neither polarity nor the criteria for lock are documented there. Even perfect tracking would not tell us the applied blend or whether a listener hears distinct positions.

A [tuned-center recording](../research/qualcomm-stereo-behavior.md#predicting-onsets-at-channel-center) retained the stereo indication across 24 exact collapses. Faster polling samples another controller state and can miss transitions between polls. It cannot recover the decoded audio or establish a constant delay for correcting the badge.

## Station debug

[Helium diagnostic request](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal_cmds.c#L441-L447) `STATION_DBG_PARAM` (`0xFC07`) returns status then [seven bytes](https://android.googlesource.com/kernel/msm/+/25423157b70a8f2250860e72e63b29e28872220c/include/uapi/media/radio-iris.h#642). Column two gives raw unsigned ranges from 7,279 samples in the [center and offset comparison](../research/qualcomm-stereo-behavior.md#center-and-offset-comparison). Names are source-backed, meanings have varying support.

| Data byte | Observed | Interpretation and counterexample |
|---|---|---|
|0 blend|0–1|Often high during narrowing, zero with signal blending disabled in this comparison. No calibrated mapping to a gain.|
|1 soft_mute|0–1|Candidate activity bit. Often low even when requested. See [soft mute](soft-mute.md).|
|2 inf_blend|0|Candidate interference-blend activity. Rare highs in [isolated control tests](../research/qualcomm-stereo-behavior.md#monostereo-switching-and-isolated-controls) warrant an independent interference test.|
|3 inf_soft_mute|0|Possible interference attenuation. Trigger, polarity and gain unknown.|
|4 pilot_pil|0–1|[PILOTPLL alias](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L1199-L1205) suggests lock. High during strong-center forced mono and long weak-station collapses, low on another effectively mono station. No calibrated pilot threshold or proof of wide output.|
|5 io_verc|0–255|Raw diagnostic selected by a [HAL callback](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L426-L440). Signedness and scale unresolved.|
|6 in_det_out|91–154|Wider sweeps reached 0–174. Analyze as unsigned. Physical quantity and unit unresolved.|

## Detector observations

The [Helium tune layout](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L568-L578) and [station response](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L671-L673) share a frequency and station fields. In a tune notification, `sub_event` precedes frequency. In a successful metric completion, status occupies that position after credits and opcode. From frequency onward the offsets match. Service availability, RDS sync and mute are at 5, 8 and 9 in tune parameters, or 4, 7 and 8 after station status. The final field is `intf_det_th` in both structures. [RFM](../../fmbin-rs/src/backend/hci_qcom/protocol.rs) parses it as `u8` in tune events. The periodic response handler currently publishes only the two signal metrics.

- A tune or search-related station notification samples acquisition. The observed scan candidate and seek stop paths delivered tune subevents 1 and 2 respectively. Correlate them with the active operation. An [end-of-scan return](../research/qualcomm-search-behavior.md#native-search) can also use subevent 2.
- An asynchronous stereo event carries a stereo indication independently. Neither detector field measures decoded audio width.
- The [debug response](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L700-L708) has `io_verc` at data byte 5 and `in_det_out` at 6 after status. The [mask names](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio-helium.h#L1197-L1205) and [callback](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L426-L440) distinguish `IOVERC` from `INFDETOUT`. Plain C `char` leaves signed interpretation dependent on the build.

In [150 automatic points](../research/qualcomm-channel-detector.md#sampling-time), settled station and debug medians correlated at 0.997. Their mean absolute difference was 0.74 counts, 98.7% were within three counts and 96.7% agreed on membership in the measured detector window. An initial tune value could differ by 63 counts. Samples arrive at different times during acquisition. Logging the existing station byte could provide a useful diagnostic without extra polling. Keep source and time attached to each reading.

[Historical Iris validity testing](channel-detection.md#historical-iris-validity-test) compares `in_det_out` against two interference thresholds. In the Poco sweeps the byte varied with frequency and [injection policy](../backends/hci_qcom.md#receiver-configuration). Signed reinterpretation or masking bit 7 damaged the clean-station relationship. Preserve unsigned values through comparisons. The field has no established calibration as an AFC error, frequency deviation or interference power.

For `io_verc`, retain the original octet. A separate two’s-complement view reduced large jumps and correlated with reception quality. No stable side flag or physical unit was found. See [representation tests](../research/qualcomm-channel-detector.md#byte-representation).

### Repeated tune notifications

Record every `TUNE_STATUS` with its raw `sub_event`, operation, frequency and timestamp. Subevent `0x04` can follow a normal tune or a search return at unchanged frequency with AF disabled. Keep it numeric. Neither an AF jump nor a complete new station identity follows from that byte. [Timed measurements](../research/qualcomm-channel-detector.md#acquisition-and-repeated-notifications) show why a universal settling delay fails.

The native patch can explicitly clear PS, PI, PTY and music/speech while omitting an unchanged frequency. Distinguish an absent field from a reset value. Review the [confirmed metadata reset](../research/qualcomm-channel-detector.md#same-frequency-metadata-reset) and [PI limitations](channel-detection.md#identity-and-center-selection) before suppressing repeated tunes or preserving labels.

## Three different clocks in RFM

1. [Native loop](../../fmbin-rs/src/main.rs) targets 2000 ms normally and 350 ms with `extended_signal_info 1`. Requests can be skipped while busy. [Iris](../backends/v4l2_qcom.md) can skip a second level ioctl in normal mode. HCI gets both in one response. Samsung sign-extends the RSSI byte and clamps SNR to −128…127.
2. [SignalInspectorController](../../app/src/main/java/com/vlad805/fmradio/view/SignalInspectorController.java) enables extended polling while its sheet is open, disables it on dismissal and uses a separate 350 ms display ticker. A redraw need not represent a new sample.
3. [FMService](../../app/src/main/java/com/vlad805/fmradio/service/FMService.java) forwards state to [PcmRecorderSession](../../app/src/main/java/com/vlad805/fmradio/service/recording/PcmRecorderSession.java). Equal snapshots are dropped. With the same [RDS core](../../app/src/main/java/com/vlad805/fmradio/service/recording/RdsSnapshot.java), including stereo, signal-only updates must be at least one captured second apart (`sampleRate × channelCount` interleaved samples). Core changes bypass this throttle. Events at the same sample can coalesce. Recording metadata cannot reconstruct a 10 Hz diagnostic trace.
