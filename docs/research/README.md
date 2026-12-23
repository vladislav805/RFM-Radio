# Research evidence and dataset keys

[Engineering guide](../README.md) · [Measurement method](methodology.md) · [Open questions](open-questions.md)

| Question | Measurements and limitations | Supporting files |
|---|---|---|
| What does the channel detector measure? | [Offset and injection comparisons](qualcomm-channel-detector.md) | [Receiver datasets and plots](#receiver-measurements) |
| Which candidates does the receiver report? | [Seek, scan and software benchmark](qualcomm-search-behavior.md) | [Candidate observations](search-observations.csv) |
| Can an old end or tune finish a new search? | [Cancellation, duplicate events and replacement](qualcomm-search-lifecycle.md) | [Cancellation clocks](search-cancellation.csv), [scan passes](search-passes.csv) |
| Why do labels disappear at unchanged frequency? | [Metadata reset](qualcomm-channel-detector.md#same-frequency-metadata-reset) | [Native timeline](metadata-reset.csv) |
| How do injection, PI and presets affect selection? | [Matched policies](qualcomm-channel-detector.md#matched-injection-policies), [sensitivity and PI](qualcomm-search-behavior.md#sensitivity-comparison) | [Detector transitions](detector-transitions.csv) |
| When does stereo narrow? | [Center and offset comparison](qualcomm-stereo-behavior.md#center-and-offset-comparison), [short intervals](qualcomm-stereo-behavior.md#short-channel-equality-intervals), [indicator agreement](qualcomm-stereo-behavior.md#stereo-status-and-pcm-agreement) | [windows.csv](windows.csv), [width.svg](width.svg) |
| What changes level or width? | [Soft mute](qualcomm-soft-mute.md), [isolated controls and Iris combinations](qualcomm-stereo-behavior.md#interference-blending-and-the-iris-configurations) | [controls.csv](controls.csv) |
| Which requests need reapplication? | [Stereo lifecycle](qualcomm-stereo-behavior.md#receiver-lifecycle), [attenuation lifecycle](qualcomm-soft-mute.md#receiver-lifecycle) | [lifecycle.csv](lifecycle.csv) |
| Which firmware records match the receiver? | [Firmware identity, extraction and comparison](qualcomm-nv.md) | [firmware.csv](firmware.csv) |

## Receiver measurements

These are compact, non-audio extracts from the [Poco receiver study](qualcomm-channel-detector.md#findings-and-scope). Source analysis ZIP SHA-256 `dc2189b421bf68fe743639d07dc26db9623a39890e81d7df9632cbc3969e4536`. Fields are counts unless specified. Blank observations were unavailable. Hex PI values retain leading zeros. The archived point and search tables were checked against raw event and response offsets before extraction. No serials, full telemetry or dynamic RDS text are included.

| Evidence | Content and units |
|---|---|
|[detector-response.csv](detector-response.csv)|381 points from the automatic and injection sweep summaries. `center` and `offset` in kHz sum to confirmed tuning. `hlsi` is policy 0/1/2 for automatic/low/high. Signal means and flag fractions are rounded to four decimal places. `n` counts primary pairs. `tune_det` and `first_det` are event and first debug readings. `metric_det`, `det` and `io_signed` are primary medians from station, debug and signed debug respectively. RMSSI and SINR are means of signed bytes. Pilot and RDS are fractions.|
|[search-observations.csv](search-observations.csv)|252 notifications. `f` is kHz. `listed` marks a reference match. Event detector, RMSSI and SINR are from tune status. Seek adds first debug, settled median and `inside_n` of 16 settled samples inside 109–115 inclusive.|
|[detector-exceptions.csv](detector-exceptions.csv)|14 targeted revisits. Requested kHz, traversal order, median and extrema, mean signal metrics, pilot and RDS fractions, PI, sample count and debug count inside the interval.|
|[channel-grid.csv](channel-grid.csv)|203 adjusted survey rows with center labels in kHz, signed metrics, unsigned detector readings and signed view of `io_verc`. The closest reference wins with ties at the lower frequency.|
|[channel-benchmark.csv](channel-benchmark.csv)|18 fitted model summaries for the grid and settled comparisons. Classification counts use a 0.5 cutoff except `balanced_` columns using a training-fold threshold. Ranking uses scores directly. `near_n` and `empty_n` count adjacent and distant controls, `fp` false positives, `weak_n` weak observations, `weak_fn` misses among them. `ranked`, `miss`, `exact` and `mae_khz` describe neighborhood ranking.|

**Traversal keys.** `asc`, `desc` and `random` denote automatic traversals. `b0`–`b3` are the four policy blocks in a five-offset comparison and `b4`–`b7` the corresponding three-offset comparison. Each sequence alternates a forced side with automatic. Read `hlsi` for the actual request. `scan50` and `scan100` identify initial scans by spacing in kHz. `scan50-on` and `scan50-off` identify repeated scans with signal blending and soft mute both enabled or both disabled. `seekup` uses 100 kHz and `seekdown` uses 50 kHz.

**Model keys.** `rmssi` and `sinr` use a single input. `rf` combines them. Additional inputs relative to RF are signed detector deviation (`signed`), absolute deviation (`distance`), signed and absolute `io_verc` (`io`), both absolute distance and io terms (`both`), or distance using the station or tune field (`metric`, `tune`). See [scoring and limitations](qualcomm-search-behavior.md#software-selection-benchmark).

The [mixer](../fm/mixing.svg) illustrates frequency conversion. The [automatic response](detector.svg) and [injection comparison](injection.svg) plot grouped detector readings. The [search chart](search.svg) summarizes the earlier 252 notifications only. The [independent comparison](qualcomm-search-behavior.md#independent-scan-comparison) revises the interpretation.

[Search passes](search-passes.csv) separates baseline pass number from sensitivity session number. Times are milliseconds, frequencies kHz and blank frequency lists mean none. [Cancellation](search-cancellation.csv) uses search TX for the first two times and cancel acknowledgment for the rest. [Detector transitions](detector-transitions.csv) reports per-policy medians and the maximum observed delay to 04 where present. [Metadata reset](metadata-reset.csv) pairs RX callback times with native RDS patches. Blank patches mean no associated RDS change.

## Capture identifiers

The [test environment](qualcomm-stereo-behavior.md#test-environment) applies to all PCM tables. Each `block` names a take and zero-based slot. The [request key](qualcomm-stereo-behavior.md#request-key) gives exact payloads. A is automatic stereo, B disables signal blending and M forces mono. I and S enable the interference or switching field individually relative to A, BI and BS relative to B. C and L denote the Iris default and laboratory configurations. A trailing 1 or 0 in a command enables or disables soft mute.

The historic `phase` column in `windows.csv` distinguishes six host-aligned windows (1) from fifty device-clock windows (2). The plot title retains the second dataset label. The controls and lifecycle files come from the separate control study (3). These identifiers preserve provenance.

| File | Take prefix | Meaning and MHz |
|---|---|---|
| windows | `103500` | 103.5 upper offset, central 29 s of each slot |
| windows | `vminus`, `v0`, `vplus` | 90.5, 90.6 center, 90.7 |
| windows | `dminus`, `d0`, `dplus` | 103.3, 103.4 center, 103.5 |
| windows | `quiet` | 103.5 without diagnostic polling. For example, `quiet-1M` is the second slot, forced mono. |
| windows | `hit`, `kp`, `humor` | Weak listed center 92.4, effectively mono 92.0, stereo 88.9 |
| controls | `noise1`, `noise2`, `middle` | Interstation 99.6 and 100.0, intermittent attenuation at 92.3 |
| controls | `kp`, `hit`, `strong` | Gain comparisons at 92.0, 92.4 and 90.6 |
| controls | `mono`, `quietNoise` | 99.6 forced mono and automatic without polling |
| controls | `factor` | 92.4 crossing soft mute and signal blending |
| controls | `fh`, `fw`, `det`, `fs` | Flag comparisons at 92.4, 88.9, 103.5 offset and 90.6 |
| controls | `again`, `trig` | 88.9 laboratory comparison repeat and 103.5 interference flag repeat |
| lifecycle | `l99600stock`, `l99600alt` | 99.6 soft mute enabled and disabled |
| lifecycle | `l103500stock`, `l103500alt`, `l103500end` | 103.5 automatic, blending disabled, then fresh helper and reversals |
| lifecycle | `noiseSeed`, `noiseFinish` | Repeated 99.6 handoff after soft mute disabled |

## Units and interpretation

- **PCM tables** use kHz (`kHz` or `freq`) and SHA-256 over each entire WAV. Starts are inclusive, ends exclusive. Windows use zero-based frames at 48 kHz, controls and lifecycle use seconds from WAV start. Zero Side has blank logarithmic levels. Missing observations are blank.
- **windows.csv** has 56 rows. The block suffix identifies the mode. Exact channel-equality runs are short from 5 to <50 ms and long at ≥50 ms. `frames_ge50ms` counts frames in long runs. `width_dB` is 20 log10 of the Side/Mid RMS ratio. The plot pools powers before computing width, placing zero Side at the left margin.
- **controls.csv** has 143 rows. Treat `mode_tx` and `mute_tx` as hex strings with leading zeros. These represent the last transmitted requests, decoded as `mode` and `sm`. `command_status` records acknowledgement of the initiating commands. None is a state readback.
- **Levels** in `mid`, `side` and `total` are RMS dBFS. `hf` and `side_hf` cover total and Side from 5 to <15 kHz. `width` is Side/Mid in dB. `short` and `long` count exact runs. `short8` counts short runs allowing up to eight PCM16 counts of difference. `long_pct`, `equal_pct` and `near_pct` are percentages of frames in long exact runs, exactly equal, or within eight counts.
- **Telemetry** includes stereo event counts (`events`), fraction of 10 ms samples with held tune/event state high (`ui`), station stereo fraction (`stereo`), and means of signed receiver readings (`rmssi`, `sinr`). `debug_n` counts debug replies. `blend`, `soft`, `inf_blend`, `inf_soft` and `pilot` average [raw fields](../fm/signal-metrics.md#station-debug) 0 through 4 respectively.
- **lifecycle.csv** has 36 rows. `same` and `back` mean same-channel retune and away/back. Take suffix `Cycle` includes a receiver restart. `untouched` follows receiver restart and `fresh` follows helper restart. Only new stereo and mute requests are listed. Blank TX fields indicate no such request during that block. `wide_pct` is the percentage of 100 ms bins with Side RMS greater than 0.1 times Mid RMS.
- **firmware.csv** has 52 FM sections. `active-vayu` identifies files collected from the phone, `linux` the public Linux revision, and other device names the cited Xiaomi packages. SHA-256 identifies image, file and FM body excluding section header. Hex offsets are relative to the file start. Tag offsets point to payloads. Lengths are bytes. Empty offsets indicate absent records. `matchesGET` compares tag 44 with the Poco response. Tag 76 lists decimal little-endian words excluding `0xFFFFFFFF`.

The repository excludes broadcast recordings, private logs, raw firmware and proprietary binaries. Keep new observations tied to a device, revision, route and reproducible method.
