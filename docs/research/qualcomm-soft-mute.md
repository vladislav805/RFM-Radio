# Qualcomm soft mute and measured gain

[Engineering guide](../fm/soft-mute.md) · [Test environment](qualcomm-stereo-behavior.md#test-environment) · [Measurement procedure](methodology.md) · [Block evidence](controls.csv)

## Common attenuation

A stationary Poco X3 Pro recorded continuous 48 kHz stereo PCM16 from FM_TUNER with 17 ms reads. Each take used a fixed stereo request, either automatic (A, `00 01 00 00`) or forced mono (M, `01 01 00 00`). Only the second byte of `SET_MUTE_MODE` varied between `00 01` (ON) and `00 00` (OFF). The comparison started 3.5 s after each command and ended 0.5 s before the next nominal boundary. Except for the unpolled control, station and debug requests targeted 10 Hz each.

Each take used four continuous 16 s slots, yielding two usable 12 s windows per state after settling. Order alternated between ON/OFF/OFF/ON and its reverse. Each row gives the mean of two block RMS levels in dBFS per state. The final column is the fraction of debug observations with `soft_mute = 1` during ON.

| MHz and mode | ON | OFF | OFF − ON, dB | Debug active |
|---|---:|---:|---:|---:|
|99.6 A|−25.13|−7.56|17.57|100%|
|100.0 A|−24.29|−6.78|17.51|100%|
|99.6 M|−25.11|−7.57|17.54|100%|
|99.6 A, no polling|−25.05|−7.47|17.59|—|
|92.3 A|−14.78|−13.39|1.38|43%|
|92.0 A|−16.06|−16.00|0.06|0%|
|92.4 A|−11.77|−12.01|−0.24|0%|
|90.6 A|−10.86|−10.65|0.20|0%|

## Reversals and signal matching

The two noise channels lacked service, stereo, RDS and pilot indications in survey dwells. Force mono or remove polling and the large change remains. Matching the same RMSSI and SINR cells gave 17.58 and 17.53 dB for the first two rows. All eight noise reversal contrasts exceeded 17.3 dB. This is strong evidence for common gain control on this phone. Small differences in live music without debug engagement do not establish an always-on gain offset.

## Timing of the debug response

The debug bit was zero during the polled OFF windows. In the [stereo comparison](qualcomm-stereo-behavior.md#stereo-status-and-pcm-agreement) soft mute was requested throughout but the bit was high in only 16 of 7279 analyzed polls. Treat it as a candidate activity indicator. For the six polled noise reversals, the last old sample preceded the command by about 40–47 ms and the first new sample followed by 96–106 ms. The 10 ms PCM envelope crossed halfway between median levels 14–51 ms after TX. These intervals cannot resolve whether the internal state changed before audio.

## Candidate gain laws

A roughly 18 dB range agrees with an amplitude interpretation of the Poco [NV tag 46](qualcomm-nv.md#tag-46) variant starting its candidate curve at `0x20`. The `0x03` variant would span about 38.42 dB under the same assumption. Over the first 160 ms of eight reversals, a smooth dB ramp predicted alternating held-out 10 ms bins with 2.43 dB RMS error versus 2.63, 2.73, 2.70 and 2.76 dB for nominal steps of 1.5, 2.25, 3 and 4.5 dB. Endpoints were fixed to block medians, with delay and duration fitted per transition. These noisy bins cannot identify discrete firmware steps.

## Playback risk

OFF increased the fraction of samples with magnitude ≥32760 by about 1.55 and 2.46 percentage points on the two A noise channels. Near-rail limiting can occur without an exact digital endpoint. Use silent capture for comparisons and keep ordinary soft mute enabled by default.

## Receiver lifecycle

The isolated lifecycle path omitted automatic stereo and mute requests on enable and ordinary mode restoration during a deliberate handoff. Verify absence of `0x4C05` and `0x4C06` in the trace before attributing behavior to persistence. Each comparison here used a 4 s steady window. Same means another explicit tune to the original channel. Back means visiting 90.6 MHz for 2 s and returning. The receiver cycle involved disable and enable in the same process, followed by capture before reapplying either setting.

| 99.6 MHz seed | Explicit, dBFS | Same | Back | After receiver cycle |
|---|---:|---:|---:|---:|
| A, soft ON | −25.41 | −25.25 | −25.18 | −7.59 |
| A, soft OFF | −7.59 | −7.70 | −7.70 | −7.78 |

The debug soft byte tracked the request in the first three columns and was low in both cycle windows. A fresh helper after an explicit ON seed measured −7.71 dBFS before the next control request. The attenuation associated with ON persisted through these ordinary tunes and disappeared after receiver shutdown. Reapply the requested soft setting on enable. This conclusion is behavioral. A power-cycle default identical to OFF cannot demonstrate retention of an OFF bit.

One final noise session was interrupted by host termination and excluded. In the repeated handoff after soft OFF, the last explicit block before shutdown measured −9.01 dBFS. The new helper's untouched first block measured −9.02 dBFS, then explicit ON/OFF/ON gave −26.64 / −8.96 / −26.51 dBFS with debug 1 / 0 / 1. The absolute noise level shifted between takes. This is why the within-take control matters.

Separate [debug-only comparisons](qualcomm-stereo-behavior.md#search-and-configuration-changes) covered seek, spacing, reapplying EU and native scanning. Scan explicitly sent the soft byte on both hard-mute transitions. No gain measurement accompanied these checks. AF remains untested.

The [lifecycle blocks](lifecycle.csv) identify each explicit request. In a separate [factorial test](qualcomm-stereo-behavior.md#interaction-with-soft-mute) the gain indication never engaged, leaving simultaneous interaction with signal blending unresolved.
