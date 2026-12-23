# How a receiver moves a station to a common frequency

[FM basics](fundamentals.md) · [Channel detection](channel-detection.md) · [Qualcomm configuration](../backends/hci_qcom.md#receiver-configuration)

## From oscillation to tuning

An oscillation repeats a cycle. Its **period** is the time for one cycle. Its **frequency** is the number of cycles per second, measured in hertz (Hz). For a steady tone, period in seconds is `1 / frequency_Hz`. One kilohertz is 1,000 Hz and one megahertz is 1,000 kHz. A 100 MHz wave repeats every 10 nanoseconds. A 1 kHz audio tone repeats every millisecond.

The transmitter uses a fast radio-frequency (RF) wave called the **carrier**. Modulation changes a property of that wave to convey information. In FM its instantaneous frequency moves around the assigned center following the multiplex signal. The receiver must isolate that signal among other carriers, then recover the multiplex and decode audio. A 100 MHz tuning value and a 48 kHz audio sample rate describe different stages.

A **local oscillator** (LO) generates a second wave inside the receiver. Combining the input with this wave moves a selected slice of spectrum to a convenient **intermediate frequency** (IF). Changing the LO moves a different station into the same filter. One carefully designed filter can then reject neighboring channels across the band.

## Multiplication shifts frequencies

Imagine multiplying two waves sample by sample. When peaks line up, positive times positive and negative times negative both give positive results. As the waves drift half a cycle apart, their product tends to be negative. This slow change follows the difference in cycle rates. Faster oscillations remain within it. For pure cosines, the product splits exactly into two components.

```text
cos(a) cos(b) = (cos(a-b) + cos(a+b)) / 2
```

Substitute `a = 2π f_RF t` and `b = 2π f_LO t`. With unit-amplitude signals at 8 and 6 Hz, the result has 2 and 14 Hz components of amplitude 0.5 each. A filter that passes only the slower component leaves a 2 Hz cosine.

![Example of two sinusoids, their product, two spectral lines and the filtered difference](mixing.svg)

*Illustration with slowed-down inputs, no modulation and ideal filtering. The labels RF and LO mark the roles of the signals. No handset data are used.*

Run this example with Python 3. It projects one second of samples onto each cosine, doubling the mean to recover amplitude because a cosine squared averages to half a unit here.

```python
from math import cos, tau

n = 480
def tone(f, i):
    return cos(tau * f * i / n)

product = [tone(8, i) * tone(6, i) for i in range(n)]
for f in range(1, 21):
    amplitude = 2 * sum(v * tone(f, i) for i, v in enumerate(product)) / n
    if abs(amplitude) > 1e-9:
        print(f, round(amplitude, 3))  # 2 0.5 and 14 0.5
```

[Analog Devices, High Speed Design Techniques, section 3](https://www.analog.com/media/en/training-seminars/design-handbooks/High-Speed-Design-Techniques/Section3.pdf#page=33) describes real mixers and injection terminology.

## Intermediate frequency and injection side

A higher IF separates the wanted carrier from its image more widely. A low IF moves the channel close to zero, easing some filtering and sampling requirements while making nearby images important. A zero-IF receiver translates the center directly to zero. Two mixer paths with a quarter-cycle phase difference (I and Q) can preserve the distinction between positive and negative offsets. Practical radios may use multiple conversions. See [superheterodyne operation](https://www.analog.com/en/resources/glossary/superheterodyne_receiver.html) and [direct conversion architectures](https://www.analog.com/media/en/technical-documentation/technical-articles/3276639821628802619single_chip_realizes_conversion_rx.pdf#page=1).

Take a fixed 100.000 MHz carrier and an illustrative 10.700 MHz IF. Ignore modulation and internal corrections. **Offset is tuned minus nominal frequency**, so a positive value means the user tuned above the station. These equations use the magnitude of the real mixer's difference component.

```text
High side     f_LO = f_tuned + f_IF
Low side      f_LO = f_tuned - f_IF
f_mixer_difference = abs(f_received - f_LO)
IF deviation = f_mixer_difference - f_IF
```

| Offset kHz | Tune MHz | Low LO MHz | Low difference MHz | Low deviation kHz | High LO MHz | High difference MHz | High deviation kHz |
|---:|---:|---:|---:|---:|---:|---:|---:|
| −100 | 99.900 | 89.200 | 10.800 | +100 | 110.600 | 10.600 | −100 |
| −50 | 99.950 | 89.250 | 10.750 | +50 | 110.650 | 10.650 | −50 |
| 0 | 100.000 | 89.300 | 10.700 | 0 | 110.700 | 10.700 | 0 |
| +50 | 100.050 | 89.350 | 10.650 | −50 | 110.750 | 10.750 | +50 |
| +100 | 100.100 | 89.400 | 10.600 | −100 | 110.800 | 10.800 | +100 |

When the LO is below a fixed carrier, increasing the tune frequency brings the LO closer and decreases the difference. With the LO above, the same change moves it further away. For **spectral inversion**, hold the LO fixed instead. A higher received component produces a lower difference on the high side, reversing the ordering of components. A digital receiver can compensate by changing the sign of a quadrature channel or correcting demodulator polarity.

This example establishes neither the IF nor the architecture of the tested Qualcomm receiver. The [HLSI field](../backends/hci_qcom.md#receiver-configuration) gives the configured policy. Its automatic setting leaves the actual oscillator choice hidden. The [measured response](../research/qualcomm-channel-detector.md#injection-side-comparison) can reflect selection, filtering and internal corrections together.

## Images and other interference

With the LO at 89.300 MHz, both 100.000 and 78.600 MHz produce a 10.700 MHz difference. The second is the **image**. A filter after a single real mixer cannot distinguish two signals already superimposed there. Receivers can attenuate the image before mixing or reject it with quadrature processing. Switching injection side moves the image to the other side of the desired channel. See [image frequency](https://www.analog.com/en/resources/glossary/image_frequency.html).

LO leakage is internal oscillator energy reaching another part of the circuit. A harmonic is an integer multiple of one frequency. Mixing products combine different frequencies. Any of these can create an unwanted spur if it reaches the selected channel. A change of LO can move some products in or out of a filter. See [clock and spur mitigation](spur-mitigation.md) for separate, source-backed hardware examples.

## Frequency discrimination and automatic correction

A [frequency discriminator](https://www.electronics-notes.com/articles/radio/modulation/fm-frequency-demodulation-detection-discrimination.php) converts instantaneous frequency changes into a varying output. A steady tuning error can bias that output. [Automatic frequency control (AFC)](https://www.electronics-notes.com/articles/radio/modulation/fm-frequency-demodulation-foster-seeley-detector-discriminator.php) can estimate slow drift and adjust tuning while preserving faster programme modulation.

The capture range is the range of starting offsets over which the receiver can acquire the intended signal under given conditions. Outside it a reading can flatten, jump or follow a neighbor. Even within it, short averages can depend on modulation, noise, reflected paths and other carriers. Offset sensitivity alone cannot identify a discriminator or an AFC error output in a proprietary diagnostic stream.

A receiver can report the same RF frequency twice while its internal measurements change. In [matched policy comparisons](../research/qualcomm-channel-detector.md#matched-injection-policies) an automatic first reading resembled Low and a later one resembled High on selected channels. Fixing either side removed the second notification in that sample. This links behavior to the policy without revealing the oscillator trajectory. Retain the numeric subevent and the observation time. Neither AFC nor a physical side switch follows from the indicated RF frequency alone.
