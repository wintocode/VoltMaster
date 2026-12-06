# Offline pitch detector study

**2 December 2026.** Both single-window methods accepted a pitch one octave high in all 28 clean signals where the fundamental had one tenth the amplitude of the second harmonic. With a 436.7084 Hz fundamental, the YIN estimate was 873.7964 Hz and the McLeod estimate was 873.4375 Hz. Their periodicity scores were both 0.980. Repeating the same decision or asking the two methods to agree would accept this error.

## Measurements

Each count shows accepted estimates within ±2 cents divided by all pitched cases in the row. The last two columns give the largest absolute error among accepted estimates, in cents. Both methods accepted all 236 pitched cases.

| Signal | YIN within ±2 cents | McLeod within ±2 cents | YIN worst | McLeod worst |
| --- | ---: | ---: | ---: | ---: |
| Sine | 28/28 | 28/28 | 0.11 | 0.10 |
| Triangle | 28/28 | 28/28 | 0.34 | 0.35 |
| Saw | 26/28 | 26/28 | 3.61 | 3.53 |
| Square | 26/28 | 26/28 | 3.02 | 2.98 |
| 12.5% pulse | 26/28 | 26/28 | 2.52 | 2.51 |
| Weak fundamental plus dominant second harmonic | 0/28 | 0/28 | 1,202.50 | 1,202.44 |
| Second and third harmonics, fundamental component absent | 28/28 | 28/28 | 0.64 | 0.64 |
| Second and fourth harmonics only | 28/28 | 28/28 | 1.38 | 1.37 |
| High sine, MIDI keys 108, 120 and 127 | 4/12 | 4/12 | 19.91 | 19.94 |

Both methods rejected silence, a constant DC input and all 16 seeded white-noise frames. The second-plus-third signal repeats at the original fundamental. For the second-plus-fourth signal the shortest repeating period corresponds to twice the source frequency, so the reference is twice the source frequency. This pair tests a detector's ability to preserve a genuine upper-octave result.

## Checking the octave on fresh audio

For each weak-fundamental and even-only trial, the study measured two sinusoidal components in the next 4,096 samples. It used the pitch reported by McLeod and exactly half that frequency, with a Hann window. The lower component measured **9.80–10.11%** of the upper component in all 28 weak-fundamental cases. It stayed **below 0.20%** in all 28 genuine upper-octave controls. This disjoint interval contained enough information to distinguish the paired signals. The test used clean synthetic tones. A usable decision threshold still needs trials with noise, drift and other harmonic structures.

## Conditions and method

The 254 single-window trials were generated and analysed at 48 kHz. Each frame contained 4,096 samples (85.33 ms). The main set used MIDI keys 36, 48, 60, 69, 72, 84 and 96, with −13 and +17 cents of detuning and two starting phases. The high-sine row used the same detunings and phases. Harmonic sums stopped at 32 partials or 0.45 times the sample rate, whichever came first. Every tone had a peak amplitude of 0.6. Only the scorer received the label.

The YIN variant used a 2,048-sample difference window, cumulative mean normalisation, the first interpolated minimum below 0.10, and refinement at the corresponding raw-difference minimum. It rejected a frame when no dip passed. The McLeod variant used the complete frame's overlap-normalised correlation, picked the highest peak in each positive lobe after the zero-lag lobe, and selected the first above both 0.80 and 93% of the largest peak. Both searched integer lags 2 through 1,200 and interpolated with three samples. These settings describe this comparison. The scores describe periodicity and do not provide calibrated probabilities. [YIN, de Cheveigné and Kawahara](https://www.ee.columbia.edu/~dpwe/e6820/papers/deChevK02-yin.pdf) · [McLeod and Wyvill, ICMC proceedings](https://quod.lib.umich.edu/cgi/p/pod/dod-idx/smarter-way-to-find-pitch.pdf?c=icmc%3Bidno%3Dbbp2372.2005.107%3Bformat%3Dpdf)

The study supports two tests for VoltMaster. A detector needs independent evidence to distinguish the octave candidates when the second harmonic dominates. Once it has found the correct octave, its frequency refinement must also meet the cents budget on bright waveforms. This trial covered steady synthetic frames at one sample rate. The usable note range, settling time, stability thresholds and performance on recorded oscillators are still open.

## Reproduce

Run from the project root with a C++17 compiler. The program uses the standard library and writes one CSV row per trial. A zero estimated frequency denotes rejection. The reference frequency is zero for the unpitched controls. Score a pitched estimate with `1200 × log2(estimated Hz / reference Hz)`. [Study source](m2-period-study.cpp)

```sh
mkdir -p target/m2-study
c++ -std=c++17 -O3 -Wall -Wextra -Werror -pedantic docs/validation/m2-period-study.cpp -o target/m2-study/period-study
target/m2-study/period-study > target/m2-study/periods.csv
```
