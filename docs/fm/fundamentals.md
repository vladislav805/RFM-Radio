# FM reception for a software engineer

[Engineering index](../README.md) · [Controls](stereo-blend.md) · [Metrics](signal-metrics.md)

## The tuned carrier and the decoded audio

A broadcast FM transmitter varies the instantaneous frequency of a radio-frequency carrier around its assigned center. A receiver selects a band around that center, [translates it](frequency-conversion.md) to a frequency convenient for processing and demodulates the frequency excursions. The result can be a composite baseband signal called the multiplex (MPX).

A mono receiver uses the audio-band sum. A stereo-compatible broadcast can also carry a pilot and a modulated difference signal. The simplified spectrum below follows [ITU-R BS.450-4, section 2.2](https://www.itu.int/dms_pubrec/itu-r/rec/bs/R-REC-BS.450-4-201910-I%21%21PDF-E.pdf#page=5) for pilot-tone stereo and the [NRSC G300-C RDS description](https://www.nrscstandards.org/standards-and-guidelines/documents/guidelines/g300-c.pdf#page=10) for the main data stream.

| MPX frequency | Purpose |
|---|---|
| Up to about 15 kHz | Sum of left and right, audible on mono receivers |
| 19 kHz | Pilot supplying a frequency and phase reference |
| Roughly 23–53 kHz | Difference on a double-sideband suppressed 38 kHz subcarrier. Recovering it requires a coherent reference, often derived by doubling the pilot frequency. |
| Around 57 kHz | RDS digital subcarrier carrying identifiers, programme text and other data |

The sum (L+R) carries the common programme. Suppressing the 38 kHz carrier saves transmitting a strong reference at that frequency. The receiver can track the 19 kHz pilot, regenerate a phase-aligned 38 kHz reference and recover L−R from the surrounding bands. Adding and subtracting the recovered components separates left and right.

The transmitter emphasizes higher audio frequencies to improve the noise margin. The receiver applies matching de-emphasis. A mismatched 50 or 75 µs setting can change the treble balance, so preserve the regional configuration throughout a comparison. The receiver filters and reconstructs the channels. `AudioRecord` from the FM input normally exposes decoded audio. A 48 kHz stream cannot even represent a 38 or 57 kHz component directly. Residual energy at 19 kHz after decoding and filtering is a poor proxy for raw pilot strength. RDS lock can come and go independently of audible width.

## Why the same broadcast can narrow

Define two amplitude signals and a simple model for receiver output.

```text
Mid   = (L + R) / 2
Side  = (L - R) / 2
L_out = Mid + k × Side
R_out = Mid - k × Side
```

For `k = 1` the reconstruction returns L and R. At zero both outputs are Mid. A receiver can reduce the difference progressively as quality falls. This is *stereo blending*. The coefficient is illustrative. Firmware could apply different gains by frequency, thresholds, ramps and decision delays. [Soft mute](soft-mute.md) can reduce both outputs together even with no Side.

At intermediate values of `k`, a sound confined to one side leaks into the other. Positions become less distinct and the image contracts toward the center. A centered voice can stay steady while wide instruments lose level, so a listener may hear a loudness change even with constant Mid. In this model the average channel power is the mean of `Mid² + k² × Side²`. A higher Side/Mid ratio can reflect noise as well as useful separation.

After FM demodulation higher baseband frequencies are especially vulnerable to noise. The difference band can add conspicuous hiss while the sum is still quite usable. Reflections also reach the antenna at different delays. The resulting **multipath** can distort the demodulated waveform despite a high signal-strength reading. Reducing the input level at channel center and tuning 100 kHz off-center are different tests. The latter can cut one side of the modulated signal, move it away from the useful demodulator range and admit adjacent-channel energy.

## Six questions behind one stereo badge

1. Did the broadcaster transmit different programme content on L and R? A stereo service can transmit centered speech.
2. Is there a pilot and has the receiver locked to it?
3. Is the difference decoder available and enabled by the requested mode?
4. What do the current tune, event and station observations report?
5. How different are the two PCM channels after processing? Noise or a tiny channel bias can create differences.
6. Which observation did the application last display?

**Separation** is measured with a known stimulus, for example a tone sent only to L and the ratio of wanted L level to leakage in R. A live Side/Mid ratio instead measures output width including noise. A wide noisy recording can have poor separation. See [the reception comparisons](../research/qualcomm-stereo-behavior.md#center-and-offset-comparison).
