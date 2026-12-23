# v4l2_qcom and v4l2_rtc6226

[Backend guide](README.md) · [RFM implementation](../../fmbin-rs/src/backend/v4l2_qcom/mod.rs) · [Detailed invariants](../../fmbin-rs/AGENTS.md)

These are separate backend identities sharing the Rust Qualcomm V4L2 implementation. They use Linux tuner ioctls and vendor FIFOs. A Snapdragon SoC with a Richwave tuner still needs the RTC6226 variant.

[Startup](../../fmbin-rs/src/backend/v4l2_qcom/bootstrap.rs) selects direct open or the applicable legacy download path. Keep emphasis, spacing and antenna preparation ahead of RDS setup. Request `RDS_ON` **before** applying the band. Reordering has produced driver rejection. Then apply stereo, AF, soft mute, frequency and finally unmute. The stereo control sets V4L2 audio mode. RFM does not offer a portable `sig_blend` field through this path.

| Decision | Iris / Tavarua | RTC6226 |
|---|---|---|
| Device readiness | Legacy startup may involve `fm_dl` and RADIO_READY | Direct open, probe G_TUNER. Ignore premature RADIO_DISABLED before ready. Clear only O_NONBLOCK at open because nonblocking seek can return EWOULDBLOCK. |
| [Audio and measurements](../../fmbin-rs/src/backend/v4l2_qcom/tuner.rs) | SINR when supported. Use RMSSI on fallback or extended request. Respect post-tune settling. | Preserve range limits when changing audmode. Use G_TUNER stereo subchannel bit, ignore stereo/mono events. Signal threshold is in dBµV. |
| [Data path](../../fmbin-rs/src/backend/v4l2_qcom/events.rs) | Driver events and V4L2 dequeue | Prefer DQBUF including FIFO 0. Only ENOTTY triggers the indexed read fallback. The count argument selects a FIFO. Retain the restricted selectors and a full 256-byte staging buffer. |
| [RDS and lists](../../fmbin-rs/src/backend/v4l2_qcom/rds.rs) | Validate tuned frequency and declared lengths before publishing | Skip unsupported antenna, AF jump and Qualcomm ODA setup controls. Check little-endian PI and band for AF. Search entries are big-endian offsets in 50 kHz steps from the lower band edge. |

The [Iris validity control](../fm/channel-detection.md#historical-iris-validity-test) is a useful historical comparison. It cannot establish the selection rules of RTC6226 or the HCI controller.

A valid empty AF list clears stale data. A stale, truncated or overflowing list must leave valid data intact. The [current tests](../../fmbin-rs/src/backend/v4l2_qcom/tests.rs) document which cases are rejected. Recheck seek, scan, tuning at band edges, RDS after a rapid jump and the live stereo source on a matching phone before changing the shared implementation.
