# Qualcomm channel detector response

[Channel detection](../fm/channel-detection.md) · [Frequency conversion](../fm/frequency-conversion.md) · [Search results](qualcomm-search-behavior.md) · [Data key](README.md#receiver-measurements)

## Findings and scope

The final debug byte varied with tuning frequency and the requested injection side. At some clean centers the response was nearly linear and reversed sign under forced injection. Other centers moved tens of counts or showed similar slopes for both policies. **Keep automatic injection and treat the byte as a timed diagnostic.** A frequency correction based on one common slope fails across this sample.

The measurements used a stationary Poco X3 Pro (vayu), wired headset antenna, Android 17, LineageOS 24.0-20261220, Android 13 vendor V14.0.3.0.TJUMIXM, 23–24 December 2026. A diagnostic variant of the [Rust HCI backend](https://github.com/vladislav805/RFM-Radio/tree/83f59e7365e1e6b948f48bbf1fbcbd1f5dd4b17f/fmbin-rs/src/backend/hci_qcom) used [this transport](../backends/hci_qcom.md) with AF disabled. See the [firmware evidence](qualcomm-nv.md) for the limits of file identification. No PCM capture, listening comparison, reference transmitter or LO observation accompanied these sweeps.

## Configuration and thresholds

The [receiver configuration](../backends/hci_qcom.md#receiver-configuration) read at startup was `0F 10 01 03 4C 00 01 01 01 00 CC 55 01 00 E0 A5 01 00` including event framing. The test switched to EU 50 kHz and required a fresh, successful 12-byte read matching `01 02 01 hh CC 55 01 00 E0 A5 01 00` before varying only `hh` between 0, 1 and 2. Status and subsequent readback confirmed each requested policy. The forced policy survived tuning. Changing spacing or reapplying EU explicitly wrote automatic policy through the ordinary serializer. This distinction matters when attributing a reset to firmware.

All 15 completed sessions returned `03 0A 6D 73` on the initial threshold read and sent those same four bytes on the normal threshold update. Four earlier stereo and 19 audio-control reads also agreed. This gives bounds 109–115 and midpoint 112. An interrupted lifecycle run was excluded. The normal update preserved all four bytes in the completed sessions. No threshold variation tested causation. See [the Iris condition](../fm/channel-detection.md#historical-iris-validity-test) for a documented use of comparable bounds.

## Frequency response

[Point summaries](detector-response.csv) preserve 201 automatic points and 180 injection comparisons. The automatic sweeps traversed offsets in ascending, descending and seeded randomized order. Each neighborhood used steps of 50 kHz out to ±100 kHz. Two clean centers and the 99.6 MHz noise control extended to ±200 kHz. Offset means **tuned minus nominal frequency**. The noise control has no established carrier. Confirmed tune frequencies matched requests, including half-grid positions.

After each tune request returned, the diagnostic waited 140 ms, then serialized station and debug polls at a target of ten pairs per second. It separated seven early pairs from sixteen primary pairs spanning roughly 1.5 s. Longer comparison windows used 55 primary samples at selected centers. Device monotonic TX and RX timestamps established acquisition order. The session audit counted 27,190 transmissions and 12,819 station/debug pairs across 15 completed sessions. Maximum observed poll latency was 25.22 ms. Four native scan starts overlapped an existing mute request with tuning. Polls and configuration reads stayed serialized. Unsequenced events cannot rule out silent loss.

Each value below is the median across three passes of the unsigned point medians. A PI is supporting evidence from RDS, with absence or incomplete data possible even at a listed frequency.

| Nominal MHz | −100 kHz | −50 kHz | Center | +50 kHz | +100 kHz |
|---:|---:|---:|---:|---:|---:|
|90.1|108|118|111.5|104|104|
|90.6|127.5|119.5|111.5|103.5|95|
|92.0|114.5|100.5|99|95.5|91.5|
|92.4|118.5|118|114|119.5|144|
|93.3|98.5|105.5|108|107|123|
|95.5|97|114|111|104|115|
|97.0|127.5|120|111.5|103.5|96|
|99.6 control|32|26|24|28|44.5|
|103.4|128|119.5|112|104|95.5|
|103.7|139|82|101|96|84|
|104.0|90|103|114|121|136.5|

![Three automatic traversals on a clean center and an asymmetric counterexample](detector.svg)

*Measured point medians. The three traces overlap closely on the left. On the right the upper shoulder rises sharply. Lines connect sampled offsets only.*

The 30 nominal center medians spanned 99–114.5 with median 111.25. Nine fell outside the inclusive bounds, all at 92.0, 93.3 and 103.7 MHz. Across 50 station/offset cells, the median span between orders was 1.25 counts and the maximum was 34.5 at the 103.7 neighborhood. The median descending-minus-ascending difference was zero. Time, reception and previous tune remain confounded. At 90.6 the ascending reading changed from 95 at +100 to 135.5 at +150 kHz. A clean inner slope cannot be extrapolated beyond acquisition.

## Local approximation

A [mixer difference](../fm/frequency-conversion.md#intermediate-frequency-and-injection-side) can change linearly with offset while the same carrier dominates. A falling slope near 16 counts per 100 kHz suggests a local scale of 100 / 16 = 6.25 kHz per count. Using the threshold midpoint as the intercept gives the test model

```text
offset_kHz ≈ (112 − raw_detector) × 6.25
```

Here `raw_detector` is the median of unsigned debug bytes. For each of ten station neighborhoods use five offsets from −100 to +100 kHz and three orders. Exclude the noise control. The three clean anchors (90.6, 97.0, 103.4) were chosen after viewing the curves. Selection favors this model. Repeated points share station and site conditions.

| Mean absolute error in kHz | Selected 45 points | All 150 points |
|---|---:|---:|
|Unsigned median|2.92|64.79|
|Magnitude only, compare absolute estimates and offsets|2.92|28.75|
|Signed reinterpretation of median ≥128 by subtracting 256|109.58|167.88|
|Mask equivalent on median, modulo 128|56.25|103.88|

The last two rows apply transforms to point medians, including half-count values. These operations break continuity near 128. Magnitude discards the direction required for correction. A 50 kHz grid cannot verify a physical one-count step. Neither 6.25 kHz per count nor the implied ±18.75 kHz window represents a calibrated receiver specification.

## Injection-side comparison

Six targets used five offsets under Low–Auto–High–Auto or the opposite forced order. Traversal reversed between forced policies. Five comparison sequences used only −100, 0 and +100 kHz with longer center windows, including reversed initial order on repeated anchors. Each policy block contributes equal weight. The table rounds to one decimal with ties to even. Endpoint slope is `(reading at +100 − reading at −100) / 2` in counts per 100 kHz.

| MHz | Low center | High center | Low slope | High slope |
|---:|---:|---:|---:|---:|
|90.1|111.0|109.5|−4.5|−7.0|
|90.6|112.0|111.5|−15.6|+16.0|
|92.4|114.8|60.2|+16.4|−6.4|
|93.3|107.0|99.0|+15.2|−14.2|
|95.5|112.0|111.0|+6.2|−9.5|
|103.4|111.0|112.0|−15.8|+15.5|
|103.7|101.0|112.0|+2.2|−11.0|
|104.0|112.5|78.0|+25.5|−8.9|

![Forced policy comparison showing slope reversal and a large center shift](injection.svg)

*Means of measured point medians for each requested policy and offset. Additional three-point blocks contribute at the center and endpoints only. The shaded interval shows the observed bounds.*

At 92.4 the paired center changes were 52 and 57 counts while Low minus High SINR changed by only −0.31 and −0.53 and pilot remained high. At 104.0 MHz the mean center moved 34.5 counts. The [Samsung clock exception](../fm/spur-mitigation.md) concerns a different driver. The [vayu tag 76](qualcomm-nv.md#tag-76) sample is FF-filled. No shared cause is established.

An exploratory comparison classified automatic medians by the nearer forced median only when the forced gap was at least eight counts and the nearer distance was at most five. Of 36 position cells, 24 resembled Low, two resembled High and ten were ambiguous. At 103.6, 103.7 and 103.8 MHz the automatic medians were 140, 102 and 115. The outer two resembled High, the middle one Low. Neither a fixed choice per station nor the actual automatic side follows from these resemblances.

## Sampling time

Compare each source with the settled `in_det_out` median at the same 150 automatic inner points. [Field offsets](../fm/signal-metrics.md#detector-observations) differ between notifications, completions and debug responses.

| Observation | Pearson r | Mean absolute difference, counts | Maximum | Within 3 | Same window classification |
|---|---:|---:|---:|---:|---:|
|Initial tune `intf_det_th`|0.694|4.42|63|111/150|137/150|
|First debug `in_det_out`|0.547|4.91|139|112/150|137/150|
|Settled station `intf_det_th` median|0.997|0.74|4|148/150|145/150|

The station median agreed within three counts 98.7% of the time and on window membership 96.7%. The two requests were serialized and sampled at different times. The median time between the station and debug replies across all primary pairs was 47.1 ms. Across **all 381 points**, the first debug observation averaged 0.192 s after tune TX with mean absolute deviation 6.54 counts from the later point median. At the first primary observation (0.905 s) it was 1.88. That sample contributes to the reference median. Acquisition, filtering and changes in dominant signal could contribute. No internal mechanism is identified.

## Byte representation

Across 6,876 primary replies, `in_det_out` covered 153 distinct values from 0 to 174. Two were zero. There was no 255 or within-point jump ≥200. This extends the earlier 91–154 stereo sample without establishing saturation limits.

Raw `io_verc` covered 0–255. Two’s-complement conversion **before aggregation** gave −63…34, median +1, and reduced the mean absolute within-point step from 44.99 to 3.96 counts. Its median was +19 around the noise control and zero at station centers. Pooled correlations were −0.71 with RMSSI and −0.69 with SINR. After removing linear effects of both metrics from automatic inner point values and offsets, residual correlations were +0.006 with signed offset and +0.10 with magnitude. No stable side, validity or correction bit emerged. The signed view is a useful candidate representation. Physical units remain unknown.

A controlled two-carrier experiment with independent level, modulation, offset and LO observation could distinguish frequency sensitivity, interference screening and receiver correction. The available evidence supports reading the existing station byte for diagnostics. It does not justify automatic retuning or a claim about audio quality.

## Acquisition and repeated notifications

On the same Poco with AF disabled, a later experiment sampled 120 arrivals at 13 targets. Direct tunes approached from 100 kHz below or above, from 87.5 MHz or from the target itself. Sixteen visits used ordinary seek. Each trace contained 65 serialized metric/debug pairs, median 19.73 pairs/s. The first debug response arrived a median 65 ms after initial confirmation, the last at 3.31 s. The last byte of the station response agreed with detector window membership in 93.7% of 4,363 individual pairs after 1.5 s. Compare the earlier **point medians** in [sampling time](#sampling-time). Individual reads are more variable and cover different channels.

In 36 visits a second `TUNE_STATUS` carried `sub_event = 0x04` at the same frequency. Median delay was 213 ms. All 29 traces with a debug step of at least 30 counts had this notification in this sample. Seven further traces had it without such a step. At 100.9 MHz it also occurred before either delayed-only probe, with no intermediate diagnostic polls. Repeating the same tune could produce the transition. A single stale copy of the previous station is a poor explanation.

### Matched injection policies

A separate comparison began each visit at 87.5 MHz. Each target had six Auto visits bracketing two Low and two High visits. Forced order and target order reversed on the second pass. Configuration readback checked the policy after tuning. AF remained disabled. Each cell gives the median first event value → median of the per-visit final 16 debug readings' medians. [Per-policy summary](detector-transitions.csv)

| MHz | Auto | Low | High | Auto 04 | Forced 04 |
|---|---|---|---|---:|---:|
|100.9|55 → 133|55.5 → 56.5|128 → 133.25|6/6|0/4|
|102.4|80.5 → 115.5|78.5 → 79|117 → 115.5|5/6|0/4|
|103.85|80 → 101.75|79 → 79.5|101 → 102.25|6/6|0/4|
|90.6|112 → 112|113.5 → 112.25|113 → 111.75|0/6|0/4|

The three transition-prone targets gave **17/18 Auto and 0/12 fixed-side** notifications. The clean control gave none. The Auto medians initially resemble Low and later High. At 102.4 one Auto visit stayed near 93 without a second event, and a forced Low visit stepped by at least 30 counts without one. A 102.4 event took 2.729 s and one at 100.9 took 2.970 s. Neither a fixed settling interval nor a one-to-one mapping from detector jumps to notifications is justified.

**Interpretation.** The intervention supports an association with automatic injection selection or side-dependent processing. No oscillator was observed. The [public tune handler](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L609-L629) copies the event and reports station information without establishing a physical meaning for 04. AFC and other internal corrections remain possible. Keep the identifier numeric. An unchanged frequency with AF disabled provides no basis for classifying it as an AF jump.

## Same-frequency metadata reset

![Tune and lock callbacks with the associated native metadata changes](metadata-reset.svg)

**Confirmed native publication.** On an automatic visit to 102.4 MHz, the helper cleared already decoded metadata when the second tune arrived. Times in this [trace extract](metadata-reset.csv) are relative to the first tune at device monotonic time 66,406,597,717,375 ns. The times refer to associated callbacks. Native JSON was verified independently on stdout and in the send log. The host can drain those streams in different orders.

| Elapsed ms | Callback | Associated native observation |
|---:|---|---|
|0.000|Tune 00, 102400 kHz, detector 86|Frequency 102400, stereo false, RMSSI −62, SINR 20|
|227.275|RDS lock 01|Sync reported|
|1060.743|Programme service 09|PI `7895`, PTY 9, PS `METR`, music|
|1696.952|Programme service 09|PS `METRO`|
|2729.314|Tune 04, 102400 kHz, detector 115|RMSSI −65, SINR 17 and `{"ps":"","pi":"","pty":0,"ms":""}` in the RDS patch|
|2952.063|RDS lock 01|Sync reported again. This alone does not establish label recovery.|

**Where the reset occurs.** For an unsuppressed ordinary tune outside scan or spectrum handling, [events.rs](../../fmbin-rs/src/backend/hci_qcom/events.rs#L178-L315) calls [reset_rds](../../fmbin-rs/src/backend/hci_qcom/state.rs#L212-L231) even at the same frequency. That resets RT+ and PTYN assembly, clock text and cached RT+, ECC, TP, TA and music/speech observations. The outgoing [station_metadata_reset](../../fmbin-rs/src/protocol/state.rs#L41-L65) requests empty PS, RT, PI, country, PTYN, CT and music/speech, PTY zero, TP and TA false, empty AF list and empty supported RT+ fields. Frequency, stereo, RMSSI and SINR come from the tune. [JSON deduplication](../../fmbin-rs/src/protocol/json.rs#L200) explains why this publication contains only four RDS fields and no repeated frequency.

**Android path, verified in source.** [NativeEventParser](../../app/src/main/java/com/vlad805/fmradio/service/fm/communication/NativeEventParser.java#L190-L252) accepts explicit empty strings and PTY zero. [NativeTunerController](../../app/src/main/java/com/vlad805/fmradio/service/fm/implementation/NativeTunerController.java#L677-L685) forwards the patch. In an active session [FMService](../../app/src/main/java/com/vlad805/fmradio/service/FMService.java#L768-L776) applies it on the main thread. [RadioState](../../app/src/main/java/com/vlad805/fmradio/controller/RadioState.java#L274-L350) sets the supplied fields and change bits even without a frequency update. [MainActivity](../../app/src/main/java/com/vlad805/fmradio/activity/MainActivity.java#L598-L612) refreshes station information. [Service consumers](../../app/src/main/java/com/vlad805/fmradio/service/FMService.java#L909-L954) include the enabled notification and a recordable audio service. Its [snapshot](../../app/src/main/java/com/vlad805/fmradio/service/FMService.java#L1075-L1091) includes PS, PI and PTY, omitting music/speech.

**Separate review item.** Clearing valid labels could interrupt continuity. Keeping everything on equal frequency could instead display the wrong programme when reception switches services. Test both outcomes with identity changes, loss of sync and delayed messages. The capture ends at native output. Visible flicker, recording metadata loss and persistent RDS failure were not established.
