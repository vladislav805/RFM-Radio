# RFM hardware engineering guide

| Topic | Engineering reference | Related evidence or implementation |
|---|---|---|
| Frequency conversion, IF and injection side | [Mixer introduction](fm/frequency-conversion.md) | [HLSI configuration](backends/hci_qcom.md#receiver-configuration) and [measured response](research/qualcomm-channel-detector.md) |
| Station validity and detector thresholds | [Channel detection](fm/channel-detection.md) and [detector fields](fm/signal-metrics.md#detector-observations) | [Hardware seek, scan and offline selection](research/qualcomm-search-behavior.md) |
| Search cancellation, duplicate events and favorite lists | [HCI search](backends/hci_qcom.md#search-requests) | [Lifecycle and replacement hazards](research/qualcomm-search-lifecycle.md) |
| Same-frequency tune and RDS | [Signal timing](fm/signal-metrics.md#repeated-tune-notifications) | [Metadata reset](research/qualcomm-channel-detector.md#same-frequency-metadata-reset) and [PI coverage](research/qualcomm-search-behavior.md#programme-identity-on-neighboring-channels) |
| Seek sensitivity | [Preset mappings](fm/channel-detection.md#sensitivity-presets) | [Matched sensitivity results](research/qualcomm-search-behavior.md#sensitivity-comparison) |
| FM reception, stereo multiplex and channel difference | [FM fundamentals](fm/fundamentals.md) | [Stereo measurements](research/qualcomm-stereo-behavior.md) |
| App, helper and receiver responsibilities | [Architecture](architecture.md) | [App internals](../app/ARCHITECTURE.md) and [native internals](../fmbin-rs/ARCHITECTURE.md) |
| Missing radio node or unexpected backend | [Detection](backends/README.md) | [Qualcomm HCI transport](backends/hci_qcom.md) |
| Seek, scan and RDS | [Iris and Richwave](backends/v4l2_qcom.md) | [Native command list](../fmbin-rs/README.md) |
| Samsung controls and unusual constants | [Exynos S610](backends/v4l2_exynos.md) | [Spurs and clock selection](fm/spur-mitigation.md) |
| Narrow stereo or changing indicator | [Stereo requests](fm/stereo-blend.md) and [metrics](fm/signal-metrics.md) | [Indicator agreement](research/qualcomm-stereo-behavior.md#stereo-status-and-pcm-agreement) |
| Loud static or recording differences | [Soft mute](fm/soft-mute.md) and [audio routing](fm/audio-routing.md) | [Gain measurements](research/qualcomm-soft-mute.md) |
| Receiver defaults or unexpected byte counts | [Qualcomm HCI](backends/hci_qcom.md) | [Firmware and NV](research/qualcomm-nv.md) |
| Reproducing a result | [Method](research/methodology.md) and [open questions](research/open-questions.md) | [Evidence and dataset keys](research/README.md) |

## How to read the claims

- **Verified on hardware** means a named device produced a repeatable observation under stated conditions. Identity of a chipset alone cannot extend it to another ROM.
- **Verified in source** means the linked revision contains that code. Build flags, device configuration and actual execution still need checking.
- **Observed in firmware** means an identified binary contains those bytes. Selection, units and runtime effect are separate questions.
- **Inferred** describes a plausible explanation with stated alternatives.
- **Unknown** marks an unanswered question. Preserve it until a new test can distinguish the alternatives.

See the [project README](../README.md) for builds and compatibility. Research-only commands and proposed preferences are outside the production interface.
