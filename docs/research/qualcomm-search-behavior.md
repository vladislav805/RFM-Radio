# Qualcomm station selection and search behavior

[Detection principles](../fm/channel-detection.md) · [HCI search commands](../backends/hci_qcom.md#search-requests) · [Data key](README.md#receiver-measurements)

**Use seek and scan evidence separately.** The [independent comparison](#independent-scan-comparison) refuted the apparent separation in the first four scans. The detector window can reject listed stations and admit unlisted candidates. [Cancellation and replacement](qualcomm-search-lifecycle.md) have a separate set of failure modes.

## What the station list represents

This comparison used a single [Poco X3 Pro and antenna position](qualcomm-channel-detector.md#findings-and-scope). A [regional assignment list](https://www.morze.ru/radio_tv/radio_tv_spb.htm) supplied 42 reference frequencies independently of signal strength. Review of an apparent false positive led to a correction supported by a [broadcaster announcement](https://www.gpmradio.ru/news-page/uid/44032). The analysis replaced 104.8 with 98.1 MHz and excluded the former frequency and both 100 kHz neighbors from the software benchmark because current use was uncertain. This correction followed error inspection. The list is neither a blind validation set nor a simultaneous census of actual transmissions.

[Reference frequencies](channel-grid.csv) are the rows where tuned and nearest frequencies agree. A listed return means an exact match to an assignment. A missed assignment might have been off air or too weak. An unlisted return could be a valid transmission, the shoulder of another signal or interference. No recorded rejection stream discloses why a controller passed over a candidate.

## Native search

The [backend](../../fmbin-rs/src/backend/hci_qcom/mod.rs) uses search mode 1 for ascending full-band scans after a confirmed upper-edge tune and mode 0 for ordinary seek. [Tune notifications](../fm/signal-metrics.md#detector-observations) carried the final `intf_det_th` byte. Subevent 1 identified scan candidates. Subevent 2 occurred at seek stops and could also return to 108 MHz after a scan. The table counts only the appropriate subevent within its active operation. Search complete is a separate event.

The tables and chart in this section describe the **earlier observations**. The subsequent balanced design follows below.

The interval test below is **109 ≤ value ≤ 115** with no rounding and no SINR condition. It compares reported candidates retrospectively. See [threshold evidence](qualcomm-channel-detector.md#configuration-and-thresholds) for the observed configuration.

| Full scan | Listed inside / listed returned | Missed MHz | Unlisted MHz (detector counts) |
|---|---:|---|---|
|50 kHz|42 / 42|None|None|
|100 kHz|40 / 40|95.0, 95.9|None|
|50 kHz with automatic stereo and soft mute enabled|41 / 41|106.3|103.85 (107)|
|50 kHz with signal blending and soft mute disabled|41 / 41|88.0|90.4 (119), 98.3 (102)|

All **164 listed returns** were in the interval across four scans of the same **42 reference frequencies**. Three unlisted returns were outside. No simultaneous debug reads occurred during these scans. The three exceptions rule out an unconditional requirement that every reported event carry an in-window value. They cannot exclude an earlier internal decision on another sample. Order, time and both audio requests varied together, so no change in recall can be attributed to an audio control.

| Ordinary seek | Stops | Listed | Event inside | First debug inside | Settled median inside | Mean settled fraction inside |
|---|---:|---:|---:|---:|---:|---:|
|Up, 100 kHz|42|42|37|37|37|87.8%|
|Down, 50 kHz|43|42|34|36|37|83.3%|
|Combined|85|84|71|73|74|—|

Both traversals started at a band edge and continued without manual retuning between hits. Repeat stops after wrap and two incomplete edge probes were excluded. Direction and spacing changed together. After each stop, the first of seven early debug replies and the median of sixteen subsequent replies represent separate acquisition stages. A median of 108.5 is outside. [Individual observations](search-observations.csv) retain the count of settled samples inside the interval.

![Share of scan and seek observations in the measured interval](search.svg)

*The scan bar includes all three unlisted candidates. The seek bars describe three readings of the same 85 stops. The counts do not measure specificity over the whole band.*

The additional 103.85 MHz seek stop had event 80 and settled median 98.5. Both traversals stopped outside the settled interval at 93.3, 100.9, 102.4 and 103.7 MHz. At 100.9, initial bytes were 54 and 50 and settled medians 128 and 132. A mandatory event filter would remove 13 listed seek returns and the unlisted stop.

## Independent scan comparison

**The earlier separation did not replicate.** Ten additional native scans used the same reference list, fixed antenna, EU region, automatic injection, automatic stereo, Soft Mute on, AF off and the default weak preset. Each spacing had five passes. The four earlier scans stay outside these totals. The [pass records](search-passes.csv) distinguish these baseline observations from the eight separate sensitivity scans.

| Spacing | Listed / opportunities | Unlisted | Median search duration |
|---|---:|---:|---:|
|50 kHz|204/210|7|15.19 s|
|100 kHz|204/210|6|7.94 s|

Timing runs from search TX to the first completion callback. Equal aggregate recovery hides different misses. For example, 100.5 MHz was missed once at 100 kHz and 103.4 once at 50 kHz. At 107 MHz all first four passes found the station and all final six missed it. Later direct visits had SINR about −6 to −2. The changing reception limits attribution to spacing. These timings do not justify substituting a coarser step on a different regional grid.

All 421 candidate notifications matched additions and final helper arrays in this sample. The installed Android UI was not exercised. Of 408 listed returns, **407 were inside and one outside**. Of 13 unlisted returns, **two were inside and eleven outside**. The following three events contradict perfect separation.

| MHz | Listed | Detector | SINR |
|---|---|---:|---:|
|92.40|Yes|108|16|
|96.80|No|115|3|
|103.85|No|111|7|

The interval was neither necessary nor sufficient for a reference match. Adding SINR ≥3 left the same three counterexamples. SINR alone retained all 408 listed and five unlisted events. At 103.85 two other events gave 116 and 108. A repeated station is not an independent transmitter. Grouping by distinct frequency, 1/42 listed frequencies ever failed the interval and 2/10 unlisted frequencies ever passed. Descriptive 95% Wilson intervals are 0.4–12.3% and 5.7–51.0% respectively. One site and selection of returned candidates limit inference. The [historical Iris test](../fm/channel-detection.md#historical-iris-validity-test) cannot establish the internal Helium decision or which sample it used.

## Balanced ordinary seek

Three full traversals per combination permuted order across sessions. Each began from the opposite band edge. All twelve wrapped to 87.5 MHz upward or 107.8 downward. Exclude the closing stop of each pass. Late here means the median of the final three of five debug probes, near one second. The earlier 85-stop study used longer windows.

| Step and direction | Stops | Listed / 126 | Unlisted | Event inside | Late inside | Median TX to end ms |
|---|---:|---:|---:|---:|---:|---:|
|50 up|127|120|7|97|97|306|
|50 down|123|121|2|101|99|309|
|100 up|123|121|2|95|97|165|
|100 down|126|123|3|99|100|165|

Among 499 stops, **94 of 485 listed stops** were outside at the event and 93 outside late. A universal event filter would discard nearly one in five listed returns. Every stop had one completion followed by tune status a median 34.3 ms later. No stop repeated its initial channel. Three unlisted frequencies recurred twice each, 87.8, 103.2 and 106.25 MHz. None of the twelve traversals returned 90.4, 98.3 or 103.85.

At matched frequencies, median detector differences were zero both for up minus down (239 pairs) and 100 minus 50 kHz (240 pairs). The central 80% spanned −3.2 to +2 and −3 to +2 counts. Pairing excludes missing stops. The modest differences in recovery do not establish an independent directional advantage. At 100.9 the event was 52–67 and late values reached 123–134 in eleven visits, yet one late value was still 54. See [delayed updates](qualcomm-channel-detector.md#acquisition-and-repeated-notifications).

## Sensitivity comparison

Two fresh helper sessions applied all four [existing presets](../fm/channel-detection.md#sensitivity-presets) in reversed orders. Each preset received two 50 kHz scans and ten upward seeks. The fixed weak subset used prior survey RMSSI ≤−68 at 92, 92.4, 100.9, 104 and 105.3 MHz. Results below exclude the ten baseline scans.

| Preset | Level GET hex | Detection GET hex | Listed / 84 | Weak / 10 | Other listed / 74 | Unlisted | Mean scan s | Median seek ms |
|---|---|---|---:|---:|---:|---:|---:|---:|
|very_weak|00|00 0A 6D 73|78|10|68|10|15.24|152|
|weak|01|03 0A 6D 73|82|10|72|5|15.24|155|
|strong|02|08 0A 6D 73|81|10|71|0|15.20|155|
|very_strong|03|10 0A 6D 73|76|7|69|1|15.19|224|

All eight transitions acknowledged both writes with status zero. Both GETs matched after changes, ordinary retunes and scans. Sample count and both bounds were preserved. Fresh helpers started at weak. Explicitly reapplying very_strong reproduced both values. The installed app's recovery after process death was not exercised.

Lowering thresholds did not monotonically improve recall. Weak and strong reached identical destinations from the five seek starts on both passes. Very strong skipped 100.9 once in seek and missed it in both scans. Its scan events included SINR 12 and 15 at 91.1, 12 at 92.4 and 15 at 104.0 despite threshold 16. Event timing, averaging or a different internal input could account for these discrepancies. Both requested parameters changed together. Keep the existing default pending independent validation.

## Programme identity on neighboring channels

Four neighborhoods were traversed in both directions at 50 kHz steps out to ±150 kHz, about 4.6 s per visit. Use raw PS, RadioText and valid raw-group messages at least 200 ms after confirmation. The cutoff reduces stale attribution without ruling out cached messages inside the receiver. Across 56 automatic and 12 forced visits, 24 had PI, 22 with repeated messages and two singletons. No conflict or earlier PI appeared. Median first PI among successes was 0.88 s (10th–90th percentiles 0.56–1.29 s). Repeated notifications may describe the same decode.

All four programs appeared at the center and ±50 kHz in both directions, with no qualifying PI at ±100 or ±150. PI was `7850` at 90.6, `7709` at 103.4, `7235` at 103.7 and `7849` at 106.3 MHz. A seek to 106.25 prompted the last neighborhood check. Both 106.25 visits and the listed 106.3 center yielded `7849` and PS RECORD. This supports reception of the same programme. Multiple transmitters may share its PI.

At 103.65 the same PI survived despite detector medians of 118 and 89. At 103.8 both medians were 115 without decoded PI. Forced Low and High shifted detector medians at 103.55, 103.6 and 103.85 but yielded no PI, so no change of programme was established. Missing RDS alone cannot disqualify a channel.

In eight seven-point traversals a PI match tied all three central frequencies. Fitted RF and RF plus distance both ranked 7/8 centers correctly. Adding distance reduced accepted off-center points from 32/48 to 22/48. These illustrative fits used earlier scan returns excluding the target's nearest-reference group, with scores cut at 0.5. Only three distinct unlisted frequencies were available in training. Evaluate distance as a soft feature on independent sites before any product change.

## Targeted checks of failure cases

[Revisits](detector-exceptions.csv) sampled 24 settled replies in each of two directions. Cases were chosen after inspecting the errors and excluded from fitted models. At 96.2 MHz, 35/48 were inside despite SINR around −3 to −4, RMSSI near −89, no pilot and no decoded name. Occasional RDS flags leave identity uncertain. At 94.3 and 106.8 the counts were 16/48 and 10/48.

Conversely, 102.4 MHz showed PI `7895` and a matching programme service label despite detector medians 122.5 and 123, with only 2/48 inside. At 100.9 the pilot indication persisted with zero of 48 inside. Agreement with the interval alone is insufficient to identify service.

## Software selection benchmark

Two tasks use different criteria. **Ranking** selects the highest score within ±100 kHz of a known reference, so it always chooses something. **Detection** accepts individual frequencies above a threshold. A false positive here means accepting an off-center grid point. A false negative means rejecting a nominal center, subject to the limitations of the reference list.

- The 100 kHz survey made one read after a 290 ms delay at each of 206 frequencies. The [adjusted grid](channel-grid.csv) contains 203 points with 42 centers, 83 immediate neighbors and 18 provisional controls at least 300 kHz from a reference. Other off-center points also contribute to training. Of 203 detector readings, 44 were inside the interval.
- The [settled comparison](detector-response.csv) used ten station neighborhoods with five offsets and three passes each. Its 30 center observations and 120 neighbors reuse those ten stations. Weak means mean center RMSSI ≤−68. The grid has five weak centers and the settled set has six observations from two weak centers.
- Fit logistic regression separately in each dataset, holding out each station with all its points and passes. Scale RMSSI as `(x+70)/12` and SINR as `(x−15)/10`. RF uses both. Add detector distance as `min(abs(det−112),40)/10`. Use unit L2 penalty excluding intercept. For balanced detection maximize average sensitivity and specificity over training scores, using the highest threshold on ties. The fixed Iris-style condition uses SINR ≥3 plus the inclusive window. It estimates no parameters.

Each ranking cell gives exact choices and mean absolute error in kHz. Detection cells show accepted centers, accepted neighbors and missed weak centers, respectively. All shown methods rejected the 18 distant grid controls.

| Score | Grid ranking | Settled ranking | Grid detection | Settled detection |
|---|---:|---:|---:|---:|
|SINR alone|38 / 9.52|27 / 6.67|33 / 17 / 5|16 / 10 / 6|
|RF|38 / 9.52|27 / 6.67|32 / 15 / 5|15 / 25 / 6|
|RF plus absolute detector distance|39 / 7.14|26 / 13.33|38 / 11 / 2|21 / 17 / 3|
|RF plus station byte distance|39 / 7.14|24 / 16.67|37 / 5 / 3|17 / 18 / 4|
|RF plus tune byte distance|41 / 2.38|25 / 8.33|37 / 6 / 3|19 / 40 / 3|
|Fixed Iris-style test|34 / 19.05|18 / 35.00|36 / 4 / 2|21 / 9 / 3|

For the other fitted variants, signed detector deviation is `(det−112)/10` clipped to ±4. The io inputs are the signed median divided by 20 and its absolute value. Station and tune variants substitute their last byte for the detector in the distance term. The [model summaries](channel-benchmark.csv) also show how a fixed probability cutoff of 0.5 missed every weak grid center under RF and RF plus distance. Native scans at 50 and 100 kHz found all five weak grid references on the two initial passes. Ranking with tied scores uses first traversal order for software models. An error of zero on the 40 native 100 kHz hits still leaves two misses.

Absolute distance improved balanced classification but doubled settled ranking error for RF. With the original list, RF plus distance ranked 38 grid centers correctly instead of 39. With training on an earlier survey it tied RF at 38 grid centers and ranked 28 versus 27 settled centers. The gain depends on labels and training. A soft score merits testing in software fallback scans. A hard rejection rule could lose wanted services and cannot recover missed candidates.

## What would establish generality?

Freeze independent labels before inspecting detector values. The balanced study crossed direction with spacing at one site. Repeat on other devices and regional grids, check active transmissions independently and compare event and settled readings at matched delays. Controlled carriers and interferers are needed to identify the controller decision rule. Keep native search while gathering that evidence.
