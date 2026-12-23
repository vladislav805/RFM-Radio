# What evidence would change the design?

[Research index](README.md) · [Method](methodology.md)

## Software tests and implementation review

- [Search replacement](qualcomm-search-lifecycle.md#replacement-hazards) can consume old ends and tunes in deterministic tests. Which cancellation state and bounded recovery handle both delayed and absent notifications? Test genuine empty lists and obsolete results through Java persistence with a disposable store.
- [Same-frequency reset](qualcomm-channel-detector.md#same-frequency-metadata-reset) is confirmed at native output. Replay unchanged and changed PI, missing RDS and stale messages through Android consumers. Which fields can survive reacquisition without showing a previous programme? Check notification, UI and recording snapshots separately.
- [Sensitivity](../fm/channel-detection.md#sensitivity-presets) readback succeeded on the test device. Inject a failed secondary read or write and verify how to surface partial success. Test saved nondefault settings across helper reconstruction.

## Other devices and locations

- Repeat [balanced searches](qualcomm-search-behavior.md#balanced-ordinary-seek) on independent sites, regional grids and receivers. The perfect scan separation failed replication. Which soft scores retain weak stations at a fixed cost in unwanted returns? How do ordinary seek and full scan differ at matched reception?
- Measure late callbacks relative to cancel return and the earliest new request on other transports. The four observed delays do not define a safe retirement period. Check whether duplicates also appear on the original Redmi 9T and verify its actual backend before transferring any Poco result.

## Controlled RF and internal evidence

- What triggers tune subevent `0x04`? [Forced-side comparisons](qualcomm-channel-detector.md#matched-injection-policies) link it to automatic policy. Correlate measured oscillator changes with notifications, changing carrier identity and AFC under controlled conditions.
- Where do the [duplicate ends](qualcomm-search-lifecycle.md#duplicate-completion) originate? Compare synchronized controller, vendor service and transport traces. Identify which samples, averaging and rejection logic each search mode uses. Independent effects of level and SINR require separate evidence because presets vary both together.

## Other receiver and audio questions

| Question | Evidence so far | Next discriminating observation |
|---|---|---|
| Why does the [Redmi recording](qualcomm-stereo-behavior.md#related-field-report) narrow? | Two non-silent exact runs and a matching candidate FM section | Repeat the [Poco sequence](qualcomm-stereo-behavior.md#signal-dependent-stereo-blending) on the reporter's build, identify receiver and active NV, capture the same transport and route. |
| Which clock governs [adaptation](qualcomm-stereo-behavior.md#periodic-stereo-narrowing)? | Roughly 100.65–100.89 ms across recordings, including tests without polling and with a different read length | Compare multiple firmware families with a fixed RF level step and synchronized controller and audio clocks. |
| What causes short runs with signal blending disabled in both Helium and Iris configurations? | Similar rates on one offset, little association with pilot changes beyond chance | Separate pilot loss, multipath, adjacent interference and symmetric attenuation using controlled signals. Compare before and after the audio DSP where possible. |
| What activates interference blending and what does the switching byte select? | Accepted combinations, sparse diagnostic activity and no reliable quality improvement | Independently sweep desired and interfering carriers with reference content. Identify `intf_blend` and `most_switch` effects separately. |
| What do pilot_pil, io_verc and in_det_out measure? | [Detector observations](../fm/signal-metrics.md#detector-observations) show frequency sensitivity and quality associations. Physical units remain unknown. | Vary pilot injection independently of modulation, signal level and adjacent carriers. Obtain field units and polarity from controller documentation. |
| What persists? | Normal startup transmits both controls. [Soft mute attenuation](qualcomm-soft-mute.md#receiver-lifecycle) and [automatic narrowing](qualcomm-stereo-behavior.md#receiver-lifecycle) survived retunes but disappeared after receiver disable/enable. No dedicated mode readback was demonstrated. | [Debug evidence](qualcomm-stereo-behavior.md#search-and-configuration-changes) covers seek, spacing, EU and scan. Verify PCM across these operations and test AF and other controller generations. |
| Are BlendType 0 and 2 selectors? | Zero coexists with blending. The [firmware sample](qualcomm-nv.md) correlates type and tag 46. | Obtain a controller schema or compare hardware with known selected records under the same test signal. |
| Which algorithm consumes [tag 46](qualcomm-nv.md#tag-46)? | Only one of two variants fits the proposed 2.25 dB grid | Trace the consumer with vendor documentation. Measure gain of a constant injected tone over controlled level sweeps and compare devices with and without the tag. |
| Does tag 76 list spurs? | Frequency-like words and FF-filled alternatives | Find an authoritative reader or mapping to a command. Compare measured internal spur locations without writing tables. |
| What is byte 58 and the SET contract? | GET and NV agree. Public C array has 49 entries. | Seek a versioned controller interface or a passive trace of an existing authorized implementation. Do not send exploratory writes. |
| Does [AF list processing](qualcomm-nv.md#alternative-frequency-lists) lead to autonomous switching? | List codes and bounds match RDS. The switching path remains unknown. | Feed controlled AF lists, vary programme identity and signal strength, and correlate host requests with validation and actual retunes. |
| Can the [cellular transmitter](../fm/spur-mitigation.md#receiver-adaptations-in-published-qualcomm-designs) impair reception? | Published designs describe mixing products. No cause established on this phone. | Hold FM input fixed and synchronize spectrum and audio measurements with controlled uplink power and frequency changes. |
| What carries over between controller generations? | Iris and Helium share field names but select different defaults. | Compare versioned command specifications, active NV and matched RF responses from identified controller builds. |
| How does S610 interpret 3172? | The [kernel default differs](../backends/v4l2_exynos.md) and 104 MHz has special handling | Confirm the running A51 revision, control state and response curves against a known left-only source. |

An opt-in preference needs evidence on additional phones, conservative fallback and confirmation that users prefer the resulting audio under realistic noise. Keep the existing defaults until a separate implementation decision.
