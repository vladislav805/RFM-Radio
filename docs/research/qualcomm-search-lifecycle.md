# Qualcomm search completion and replacement

[HCI requests](../backends/hci_qcom.md#search-requests) · [Search results](qualcomm-search-behavior.md) · [Same-frequency metadata](qualcomm-channel-detector.md#same-frequency-metadata-reset)

## What completes an operation?

**RFM source.** [Search entry points](../../fmbin-rs/src/backend/hci_qcom/mod.rs#L402-L564) set local state and submit requests. Successful Command Status acknowledges acceptance. The receiver can still be searching. [Event handling](../../fmbin-rs/src/backend/hci_qcom/events.rs#L178-L369) decides when to publish.

| Active state | On tune status (01) | On search complete (12) |
|---|---|---|
| Seek | Publish the station patch and set the tune latch. Finish if completion is already latched. | Set the completion latch. Finish if the tune has arrived. |
| Scan setup | Only the requested upper edge unlocks scan setup. Suppress intermediate UI tunes. | No active scan result to finish yet. |
| Scan | Collect increasing in-band frequencies, publish progress for additions and request cancellation at wrap or capacity. | Sort the collected list, reset scan and RDS state, unmute and publish `search_done`. |
| Idle after cancel | An otherwise eligible tune can still update the station and clear metadata. | No active operation consumes the end. |

For a normal seek, either ordering works. A missing event leaves one latch unsatisfied. The [15 s seek expiry](../../fmbin-rs/src/backend/hci_qcom/state.rs#L196-L209) is checked during [metric requests](../../fmbin-rs/src/backend/hci_qcom/mod.rs#L831-L865). It releases local state without authenticating a subsequent event. Scan setup times out or fails on rejection before starting search. That setup deadline and the [Java request timeouts](../../app/src/main/java/com/vlad805/fmradio/service/fm/implementation/NativeTunerController.java#L328-L351) do not impose a deadline on a whole active scan.

`cancel_search` resets both operations **before** sending `4C11`, waits for the command response and requests unmute. The completion latch is distinct from this acknowledgment. If an old end arrives after a replacement starts, the handler sees the replacement's flags. Host operation IDs help correlate logs and reject stale host tasks. The incoming end has no corresponding token.

## Cancellation on the Poco

**Callback observations.** The headset was stationary, AF off and spacing 50 kHz. Each probe began at 99 MHz and waited for successful search Command Status. All four cancels succeeded. [Timing extract](search-cancellation.csv) uses the device monotonic clock. The first two times are relative to search TX. Remaining columns are relative to the successful cancel acknowledgment.

| Operation | Cancel TX ms | Ack ms | End ms | Tune 02 ms | Tune 04 ms |
|---|---:|---:|---:|---:|---:|
| Seek, earliest request |47.008|51.119|1.602|38.328|250.875|
| Scan |563.117|575.762|1.957|45.464|176.788|
| Seek, delayed request |88.913|92.683|2.156|47.601|260.927|
| Scan |1310.505|1317.327|1.670|47.153|180.876|

The two later tune notifications reported 99 MHz for seek and 108 MHz for scan. The last arrived roughly 177–261 ms after acknowledgment. The host waited 1.3 s before a follow-up direct tune. These are transport callback times. The user-facing cancellation latency and exposure to an immediate restart were not measured.

## Duplicate completion

All **18 completed scans** (ten baseline and eight sensitivity) delivered **two** `12 01 00` callbacks each, meaning event 0x12, length one, status byte 00. The [gaps](search-passes.csv) ranged from 1.578 to 3.105 ms. The three capture sessions containing these scans had **no host 0x4C11 transmission anywhere**, including before or between the ends. The separate cancellation probes above are excluded. Each baseline scan published one final list. Each of the 499 non-wrap ordinary stops had one completion.

The diagnostic patch timestamps RX in [process_event_cb](../../fmbin-rs/src/backend/hci_qcom/ffi.rs) after extracting the parameters and before dispatch through `with_active_handler`. Two callbacks therefore reached the native boundary. The log cannot locate the duplication inside the transport library, vendor service or controller.

The public [Helium dispatch](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L1062-L1067) routes ordinary and RDS search ends to [one handler](https://github.com/LineageOS/android_hardware_qcom_fm/blob/3253b05eba14f36a90058da25627013e354d4f76/helium/radio_helium_hal.c#L749-L757). For a non-null buffer it clears `search_on` and calls `seek_cmpl_cb` with the stored frequency without checking the previous flag. This identifies a consumer that could forward repeats. It provides no evidence that this code generated the pair on vayu.

## Replacement hazards

**Deterministic software reproduction.** Isolated tests attached the repository's fake transport to the actual seek and scan handlers. They injected the following orders, including timeouts synthesized by adjusting the seek start time. The hardware probes did not deliberately create these collisions.

```text
scan A → cancel A → scan B active → end A → search_done([]) for B
seek A → cancel A → seek B → end A → tune B → seek_done before end B
seek A → cancel A → end A → seek B → tune A → end B → done before tune B
```

The last case replayed the captured 99 MHz subtype 02 payload. A late end after the new tune also finished a seek. A duplicate after a completed seek could supply the next seek's completion latch. Expiring a seek and starting another before the old end produced the same failure. In controls, a late or duplicate end while idle emitted no extra result, both ordinary event orders completed once, and a direct tune survived an old end. A new search could finish from its own events even when the cancelled one sent no end.

**Potential impact.** [NativeEventParser](../../app/src/main/java/com/vlad805/fmradio/service/fm/communication/NativeEventParser.java#L91-L97) accepts an empty array. [NativeTunerController](../../app/src/main/java/com/vlad805/fmradio/service/fm/implementation/NativeTunerController.java#L693-L700) and [FMService](../../app/src/main/java/com/vlad805/fmradio/service/FMService.java#L790-L799) forward it to listeners. While a scan is active, [StationScanCoordinator](../../app/src/main/java/com/vlad805/fmradio/controller/StationScanCoordinator.java#L102-L124) builds a list and calls [replaceCurrentListStations](../../app/src/main/java/com/vlad805/fmradio/controller/FavoriteController.java#L151-L155) even when empty. [save](../../app/src/main/java/com/vlad805/fmradio/controller/FavoriteController.java#L388-L395) writes the active list. Retuning to the previous frequency does not undo that replacement. An obsolete end could therefore erase favorites. No user-visible loss was reproduced. The experiment ran a helper without the app.

## Design review

The [webOS implementation](https://github.com/webOS-ports/org.webosports.service.fmradio/blob/ac245fde7a4203e034338478f6846ded71f4b6cf/src/fm_helium.c#L530-L550) drains after cancellation for a bounded time. Its [tests](https://github.com/webOS-ports/org.webosports.service.fmradio/blob/ac245fde7a4203e034338478f6846ded71f4b6cf/tests/test_helium.c#L1022-L1056) model delayed and silent cancellation. The [README](https://github.com/webOS-ports/org.webosports.service.fmradio/blob/ac245fde7a4203e034338478f6846ded71f4b6cf/README.md#L22-L27) says the Helium path had not run on hardware at that revision.

Evaluate an explicit cancelling state, bounded draining or a verified synchronization boundary before admitting replacement work. Cover both late tunes and duplicate ends, with timeout recovery for silence. Independently validate result ownership and completeness before replacing favorites, including genuine empty bands. No observed delay establishes a safe fixed sleep across receivers.
