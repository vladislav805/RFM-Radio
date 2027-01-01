# Qualcomm stereo behavior under changing reception

[Evidence index](README.md) · [Test method](methodology.md) · [Command names](../fm/stereo-blend.md) · [Open questions](open-questions.md)

## Summary

**Conclusion for one Poco X3 Pro.** Disabling signal-dependent blending removed many long intervals of identical channels and sometimes increased output width even when the stereo status stayed high. It left short collapses, could increase high-frequency energy and could not recover missing stereo. RFM exposes this request as an [experimental preference](../fm/stereo-blend.md#settings-and-backend-support) on Qualcomm HCI.

## Test environment

The Poco X3 Pro measurements used isolated diagnostic variants of the [Rust baseline](https://github.com/vladislav805/RFM-Radio/tree/83f59e7365e1e6b948f48bbf1fbcbd1f5dd4b17f/fmbin-rs/src/backend/hci_qcom), 23 December 2026. A stationary vayu used a wired headset antenna and verified FM_TUNER capture at 48 kHz, stereo PCM16. The phone ran LineageOS 24.0-20261220-NIGHTLY, Android 17 API 37 with Android 13 vendor fingerprint V14.0.3.0.TJUMIXM. The [HCI transport](../backends/hci_qcom.md) and [NV evidence](qualcomm-nv.md) describe this particular test stack.

An exact collapse here is contiguous `L == R` in signed original samples. Long means ≥50 ms and short means 5 to <50 ms. [Window evidence](windows.csv) records original WAV hashes, zero-based bounds, counts, total frames in long runs and width in dB. Blank width means zero Side. Durations are clipped to analysis windows. Preserve Mid level to distinguish silence.

### Request key

The [control blocks](controls.csv) use these labels for the four bytes of `SET_STEREO_MODE` in wire order. L as a mode denotes the laboratory tuple. In sample arithmetic L always means the left channel.

| Name | Payload in wire order | Origin and test scope |
|---|---|---|
|A|`00 01 00 00`|RFM and public Helium automatic baseline|
|B|`00 00 00 00`|A with signal blending disabled. Now available as `prefer_stereo`.|
|M|`01 01 00 00`|RFM mono request, positive PCM control|
|C|`00 01 01 01`|Iris default|
|L|`00 00 01 01`|Iris lab combination with signal blending off|
|I / S|`00 01 01 00` / `00 01 00 01`|Interference blend or mono/stereo switching control alone relative to A|
|BI / BS|`00 00 01 00` / `00 00 00 01`|Same independent changes relative to B|

All nine requests returned status zero in completed takes at 92.4, 88.9 and 103.5 MHz. Acceptance provides no readback or evidence for additional values. The [source history](../fm/stereo-blend.md#how-the-historical-evidence-fits-together) explains why these combinations were chosen.

## Signal-dependent stereo blending

At 103.5 MHz, deliberately 100 kHz above DFM, six alternating 30 s windows contributed the central 29 s each. A had **192 long runs totaling 1,581,201 frames (32.9416875 s of 87 s)**. B had none. B still had 1314 short runs. The nearest 100/200/300/400/500/600 ms duration bins contained 107/52/18/8/6/1 long A runs. The quietest long A run had Mid RMS −17.46 dBFS. The original host-aligned 50 ms reads did not supply AudioRecord timestamps. Across 49 shared integer RMSSI/SINR pairs the median selected widths were −38.7 dB in A (114 fragments) and −11.3 dB in B (107), a 27.4 dB difference. On 90.6 the M control gave exact equality across all 18 half-second fragments.

### Center and offset comparison

A survey covered 206 channels. Each fixed-frequency take used A M B A B or B M A B A, with 17 ms reads and device-clock timestamps. Windows started 4.5 s after TX. The figures pool two 21 s windows per A or B condition. M contributed a 6 s control window. The first 90.6 take polled station metrics at about 2.86 Hz and debug at 0.95 Hz. Fast takes target 10 Hz each. The no-polling take has neither during capture.

| MHz | Condition | Long runs A → B | Time in long runs A → B | Side/Mid dB A → B |
|---|---|---:|---:|---:|
|90.6|Radio Vanya center|0 → 0|0 → 0%|−8.9 → −6.9|
|103.4|DFM center|0 → 0|0 → 0%|−10.2 → −9.5|
|90.5|Lower offset|85 → 0|67.1 → 0%|−40.1 → −9.0|
|90.7|Upper offset|106 → 0|53.3 → 0%|−37.4 → −10.4|
|103.3|Lower offset|104 → 0|45.4 → 0%|−37.3 → −9.7|
|103.5|Upper offset|84 → 0|31.7 → 0%|−34.2 → −12.5|
|103.5|No polling|96 → 0|43.0 → 0%|−34.85 → −9.93|
|92.4|Weak listed center, uncertain PS|56 → 0|53.3 → 0%|−39.8 → −7.8|
|92.0|RADIO KP|2 → 4|100 → 99.99%|zero Side → −44.6|
|88.9|HUMOR FM|0 → 0|0 → 0%|−19.0 → −7.5|

![Observed output width by frequency, showing the largest increases at offsets and 92.4](width.svg)

### Weak-signal reception

Neither strong station had long runs to prevent. Differences there can reflect programme changes. At 92.4, 55 common integer signal pairs gave 0% versus 100% of matched 100 ms frames above −20 dB width. The two A windows differed considerably (80.2% and 26.3% long mono). At 88.9, pilot and stereo stayed high in both modes despite an 11.5 dB width difference. At 92.0, pilot and stereo were low. Counting runs alone obscures that almost entire windows were mono.

### Reception at frequency offsets

Across the four polled offsets, 379 long runs occupied 49.4% of A, versus zero in B. Mid changed less than 0.5 dB at each offset. From A to B, 5–15 kHz Side rose by about 21–31 dB and spectral flatness in this band was 0.34–0.38, versus 0.23–0.31 at strong centers. Rapid width changes and a more noise-like difference signal could contribute to the reported tape-like sound. A narrow modulation peak near 10 Hz or its harmonics was not consistent. Neither pitch drift, distortion, true separation nor listening preference can be established from live energy measurements.

## Periodic stereo narrowing

### Comparing receiver events with audio

Fold timestamps onto a repeating circle of trial period `1/f`. The length of the average unit vector `R = |mean(exp(2πift))|` approaches one when observations cluster at the same phase, even if many cycles are empty. Sweep 9.8–10.2 Hz in 0.0005 Hz steps per block, requiring at least five observations. Fitting the clocks separately across eight 21 s detuned Automatic windows gave median periods of 100.781 ms for uncensored onsets of exact equality lasting ≥50 ms, 100.776 ms for asynchronous stereo events and 100.000 ms for polls.

For a cross-check, select the period using **only event arrivals**, then measure phase concentration of PCM onsets at that period. The two streams need no one-to-one correspondence.

| Diagnostic polling | Events | PCM onsets | Event period (ms) | PCM R at event period | PCM R at exactly 10 Hz |
|---|---:|---:|---:|---:|---:|
| Enabled, eight windows | 118 | 376 of 379 runs | 100.761–100.888 | 0.935–0.988 | 0.106–0.394 |
| Disabled, two windows | 21 and 18 | 49 and 47 | 100.675 in both | 0.981 and 0.991 | 0.178 and 0.184 |

PCM phase relative to events ranged from +2.21 to +5.18 ms with polling and was −18.75 and −16.24 ms without it. These differences are modulo a cycle. They cannot separate event delivery delay from audio capture latency or establish that polling changed the clock. Fitting PCM alone without polling gave 100.680 and 100.675 ms. The pattern survived changing PCM reads from 50 to 17 ms and occurred without intervening commands. Ordinary read boundaries and host polling are poor explanations on their own.

### Predicting onsets at channel center

An independent Poco recording at 105.3 MHz contains 5,771,520 stereo PCM16 frames at 48,000 Hz (120.24 s, file SHA-256 `fb5782d183da0709bf29b7c77af05db87f4de07b7416dd68fe6e3655d7fd4f02`). Replaying all 64 [RFM1 metadata updates](../../app/src/main/java/com/vlad805/fmradio/service/recording/RfmMetadataCodec.java) gives stereo from time zero with no recorded change of frequency or stereo indication. No simultaneous HCI trace was available. Metadata cannot exclude unreported transitions.

Compare signed channels exactly for at least 2,400 consecutive frames. The lowest Mid RMS across the 24 intervals was about 2,652 PCM counts. The final interval reaches EOF, so its onset is usable but its full duration is unknown. To reproduce the timing test, divide these zero-based start frames by 48,000 to obtain seconds.

```text
63657 116837 213554 372920 469610 1001228 1054315 1223386
2141258 2194386 2353722 2397289 3015649 3276537 3517956 3648493
3720871 4382737 4682521 5334693 5363790 5373378 5383039 5764691
```

Within each subset, maximize R as above with a 0.0001 Hz step. Round elapsed time since the first onset to the nearest whole number of trial cycles. Fit onset time against cycle number by least squares with a free intercept. Extra digits allow the calculation to be checked on the recording clock.

| Onsets | Fitted period (ms) |
|---|---:|
| All 24 | 100.651269 |
| First 12 | 100.653555 |
| Last 12 | 100.657788 |

Freeze the first-half line (intercept 1328.490 ms). For each later onset take the absolute distance to the nearest predicted tick. Median error was **1.936 ms**, maximum **5.747 ms**. A wider 1–30 Hz sweep at the same step peaked at 9.9353 Hz (R = 0.99234 versus 0.220 at 10 Hz).

This predicts **when a collapse could start**. Successive onsets spanned 2–190 cycles. Duration is a separate quantity. Here 19 intervals lasted 93.5–97 ms and three lasted 194–198 ms. In the earlier 103.5 MHz test, 82 of 84 long A durations were within 6 ms of multiples of 100 ms. A regular opportunity for adaptation can coexist with irregular width fluctuations and little periodic envelope energy. All 24 start frames also have distinct remainders modulo 816 and modulo 2,400, the frame counts for 17 and 50 ms reads. The underlying clock, shortest processing interval and responsible component remain unknown. A faster internal grid could also fit. These measurements provide no universal firmware timer or application scheduling constant.

## Short channel-equality intervals

Reanalysis found 3456 short B intervals across the four polled offsets (25.698 s of 168 s). Median duration was 6.77 ms and median onset spacing 26.33 ms. Median Mid was −14.25 dBFS, only 0.52 dB below adjacent 5 ms flanks. Median width in the first millisecond after recovery was −10.83 dB. About 40.2% of onsets lay within 50 ms of a pilot change, versus 39.9% expected from uniformly sampling the same windows weighted by onset count. The corresponding stereo event comparison was 5.47% versus 4.85%. These polls cannot locate millisecond causes. With an eight-count tolerance the short count rose to 4137. At 92.4 B the corresponding counts were zero and two. The no-polling M control (`quiet-1M` in [windows.csv](windows.csv)) had a 4.3-count mean L−R bias and −69.2 dB width, despite no exact equality. See [why sample inequality fails](../fm/signal-metrics.md#why-sample-inequality-fails).

## Stereo status and PCM agreement

On the strong centers, forced mono made PCM identical in 5–6 ms after TX, but the first matching stereo event arrived after 222–238 ms. Across 16 interpretable M entry/exit boundaries the median PCM latency was 5.0 ms (range 2.5–8.3 ms). This includes timestamp uncertainty.

**Agreement with output proxies** on four polled offsets, pooled valid 10 ms frames. Tune only holds `TUNE_STATUS.stereo_prg`. UI updates that value on asynchronous stereo events. Metric holds the latest `GET_STATION_PARAM.stereo_prg`. Combined also lets polls overwrite the event-driven indicator. The comparison models state updates without measuring UI rendering.

| PCM classified as stereo if… | Mode | Tune only | UI | Metric | Combined |
|---|---|---:|---:|---:|---:|
|Any difference|A|50.9%|63.1%|79.7%|79.7%|
|Any difference|B|25.7%|84.8%|67.8%|67.8%|
|Side/Mid > −20 dB|A|74.9%|50.3%|50.1%|50.1%|
|Side/Mid > −20 dB|B|28.5%|82.4%|66.6%|66.6%|

The held metric changed 1453 times versus 194 UI changes in the selected offset windows under diagnostic polling. Results depend on observation rate, mode and arbitrary threshold. Updating every metric could add flicker and worsen B agreement. Preserve the event-driven badge and keep an optional measured-width display conceptually separate.

Debug `soft_mute` was high in 16 of 7,279 samples despite a continuous ON request, including 14 at 92.0 MHz. `pilot_pil` was low there and could remain high through long collapses at 92.4 MHz. [Common-gain tests](qualcomm-soft-mute.md) examined the activity hypothesis separately.

## Interaction with soft mute

[Soft mute](qualcomm-soft-mute.md) changed noise level by about 17.5 dB even in M. At 92.4 the balanced sequence A1 B1 B0 A0 A0 B0 B1 A1 (digit = soft request) gave a B minus A width change of +29.2 dB with soft ON and +26.0 dB OFF. Debug soft activity was absent throughout those settled cells. The requests can be varied independently. Their interaction while both algorithms engage remains untested.

## Interference blending and the Iris configurations

The historical [Iris lab configuration L](../fm/stereo-blend.md) kept both later flags on while disabling signal blend. After the isolated I/S and BI/BS tests and a return to A, the matched comparison used C/A twice (4 and 8 usable seconds per mode) and B/L in opposite orders (two 8 s blocks each). Means below weight blocks equally. The initial incomplete detuned sequence stopped during baseline and is excluded. See [verified requests and per-block evidence](controls.csv).

| MHz | Mean width A / C, dB | Mean width B / L, dB | Exact short runs B / L | 5–15 kHz Side relative to Mid B / L, dB |
|---|---:|---:|---:|---:|
|92.4|−36.01 / −35.88|−9.59 / −9.03|0 / 0|−20.80 / −19.14|
|88.9|−11.11 / −11.11|−4.25 / −9.99|0 / 0|−15.67 / −20.79|
|103.5 offset|−40.47 / −37.55|−8.77 / −8.77|268 / 270|−17.02 / −16.74|

On the offset, A and C spent about 49% and 48% in long runs. B and L both had zero long runs and spent 12.64% in short ones. Eight-count tolerance gave 312 versus 320 short runs. Mean absolute changes between successive 100 ms widths (floor −60 dB) were 2.91 and 3.18 dB. Both had three asynchronous events and pilot high about 76% of the time. Rare `inf_blend` highs in I and C warrant investigation. Neither lower noise nor improved stability in L follows from these data. Differences at 88.9 include changing programme material. M at the offset reached −67.95 dB width, with L−R of +3 to +6 counts, 0% exact equality and 100% within eight counts. A status-zero acknowledgement cannot settle the semantics of either later flag.

### Mono/stereo switching and isolated controls

At 88.9 MHz the initial B/L width difference reversed in a separate B L L B L B B L comparison with 4 s usable per block. Width was −7.67 versus −7.20 dB and high-band Side relative to Mid was −17.71 versus −17.60 dB. Neither mode had a short exact run. This illustrates how programme changes can dominate a single pair. At 90.6 the isolated flags and C all kept computed station stereo and pilot high, while forced M changed station stereo to zero and kept pilot high. I and S each sat between A controls. BI and BS sat between B controls. Neither later flag alone explained a repeatable gain or width change across these conditions.

A second 103.5 sequence repeated isolated switches. Across the two completed detuned takes, debug `inf_blend` was high in 2/161 settled I samples and 4/200 C samples, with ordinary `blend` high in all six. It remained low in A (0/597), BI (0/80) and L (0/199). `inf_soft_mute` never appeared in the settled flag comparisons. This pattern is consistent with a dependency on both blend requests. Six positives and uncontrolled detuning establish neither the trigger nor a causal interaction. No independent `most_switch` effect emerged.

## Receiver lifecycle

The isolated lifecycle path omitted automatic stereo and mute requests on enable and ordinary mode restoration during a deliberate handoff. Verify absence of `0x4C05` and `0x4C06` in the trace before attributing behavior to persistence. Each comparison here used a 4 s steady window. Same means another explicit tune to the original channel. Back means visiting 90.6 MHz for 2 s and returning. The receiver cycle involved disable and enable in the same process, followed by capture before reapplying either setting.

| 103.5 MHz seed | Explicit width, dB | Same | Back | Debug blend fractions, in order |
|---|---:|---:|---:|---|
| A, soft ON | −37.78 | −41.16 | −35.02 | 0.756 / 0.800 / 0.725 |
| B, soft ON | −9.76 | −12.07 | −12.40 | 0 / 0 / 0 |

After an A seed, the untouched receiver cycle gave −10.41 dB with no reported blending. Reapplying A and soft ON gave −31.55 dB with blend high in 85% of observations. A fresh helper after an A seed gave −11.38 dB and no reported blending before requests. The untouched result resembles B, although the actual tuple is unknown. The positive A control and [gain controls](qualcomm-soft-mute.md#receiver-lifecycle) favor **reapplying both preferences on every enable**. No extra write was needed on these ordinary same-channel or away/back tunes. [Separate operation checks](#search-and-configuration-changes) extend this evidence using diagnostic fields.

After a B seed the untouched receiver cycle and fresh helper produced widths of −12.81 and −11.98 dB with no reported blending. Explicit A/B/A then gave −45.04 / −12.84 / −35.15 dB. The [lifecycle measurements](lifecycle.csv) record only settings sent in each block. This series ended with acknowledged A and soft ON, disable and shutdown.

### Search and configuration changes

On [the same receiver with diagnostic polling](qualcomm-channel-detector.md#findings-and-scope), each stage revisited 103.5 MHz for `blend` and 99.6 MHz for `soft_mute`. Each entry counts high values out of 16 primary debug replies. The two requested pairs were automatic stereo and soft mute enabled (A1), then signal blending and soft mute disabled (B0). Both fields changed together. These checks used no PCM.

| Probe | Initial | After up seek | After spacing to 100 kHz | After EU reapply | After scan at 50 kHz |
|---|---:|---:|---:|---:|---:|
|A1 blend|12|11|13|8|8|
|B0 blend|0|0|0|0|0|
|A1 soft mute|16|16|16|16|16|
|B0 soft mute|0|0|0|0|0|

Between probes within each pair, the helper sent no `0x4C06` requests. Seek, spacing and region changes also sent no `0x4C05`. Scan explicitly sent `03 01` then `00 01` for A1, or `03 00` then `00 00` for B0. The host therefore carried the requested soft setting through hard mute and unmute. The stereo signature persisted without a rewrite. These observations cannot establish retained soft state across scan without those writes, actual gain, audio width or the stored control bits. AF remained off.

An earlier attempt reused a completion label and advanced while scan was busy. Its incomplete readback was excluded. The completed checks used separate labels and restored EU 100 kHz automatic injection by readback, acknowledged automatic stereo and soft mute enabled, then disabled and shut down the receiver.

## Limitations

The strongest evidence concerns long channel-equality intervals on one receiver. A change in width can reflect noise or a different passage of music. Neither the live signal nor an intentional offset isolates a specific source of interference. Resolving the trigger, actual separation and distortion requires controlled FM input. See [open questions](open-questions.md).

## Related field report

The [Redmi 9T (lime) report, issue 119](https://github.com/vladislav805/RFM-Radio/issues/119) concerns reception in motion and audible narrowing despite a stereo indication. Reported software was Android 12, MIUI V14.0.3.0.SJQEUXM. The [attached recording](https://github.com/vladislav805/RFM-Radio/issues/119#issuecomment-7993841310) is 48 kHz stereo PCM16, 4,882,560 frames. File SHA-256 is `9f387ebd464a973dbc5ec533c458bd0ddaf8a52095d54d5833a6a27aa3788807`. A fresh exact comparison found these two runs at least 50 ms long.

| First frame | Exclusive end | Duration | Mid RMS |
|---:|---:|---:|---:|
|2693558|2698026|93.083 ms|−11.86 dBFS|
|2862561|2867076|94.063 ms|−11.52 dBFS|

Both contained substantial audio. Similar durations alone cannot identify the cause. The reporter's active NV, HCI traffic and pilot were not observed. [Firmware similarity](qualcomm-nv.md) supplies a reason to compare the devices, without establishing identical runtime behavior. The Poco tests neither reproduce nor resolve the report on the Redmi.
