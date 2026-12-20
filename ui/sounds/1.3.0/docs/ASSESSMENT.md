# Assessment · 19 December 2026 UTC

## What changed in 1.3.0

This edition preserves 46 master and PCM pairs from 1.2.0, including the approved startup. Thirteen events were rescored. The 133 historical studies are separate from the 128 additional takes for this revision. The scores required for the selected takes are part of the reproducible source.

The AI reviewer processed 16 kHz mono excerpts of all 59 recordings and compared each with a ranked system reference. Selected related events were also compared directly and in both orders. Pitch and time checks were used to distinguish sonically close gestures from shared colour alone. The comparison was informed by earlier work. It was neither an independent blind study nor a measurement of human recognition.

Unlock now changes direction before its arrival. Device attachment and removal form and dismantle a chord instead of signalling opposite jumps of a fifth. Important notifications and the recovery menu have new contours. Brief actions have less exposed repeated plucks. These choices express artistic judgement. They cannot establish uniqueness. In a user trial, compare attachment with network connection and verify that the focus locator remains distinct from enabling an assistive feature.

### Residual similarity

A comparison of all 59 cues against 1,159 reference entries included alternative formats and duplicate recordings. The screen required consecutive pitch intervals and a shared time scale of 0.85, 1 or 1.15, allowing a transposition of up to one octave and 50 ms timing error from the first onset. Of 68,381 pairs, 144 contained a run of three matching onsets across 24 cues. None reached four. None of the thirteen revised cues reached three. The method cannot evaluate a gesture with fewer than three onsets. A detected pitch can also belong to a chord or reverberation.

The opening rise and the timer's two calls merit an independent recognition study. Eleven revised cues had a lower maximum whole-sound spectral similarity in the system subset. The maxima for device removal and disabling assistance rose from 0.526 to 0.537 and from 0.547 to 0.604 respectively, against different nearest examples. The AI reviewer retained them based on the chord changes and articulation. Similarity scores are not probabilities of confusion. The published sources regenerate the music and the acoustic measurements. The external comparison needs a separately sourced reference corpus.

## Signal checks

The [measurements](../records/measurements.csv) cover 59 48 kHz stereo packed PCM24 masters and 59 raw PCM16 counterparts. Durations range from 122 to 3820 ms. Every WAV passed header and independent decode checks. The unpadded raw samples stay within 1.5 quantisation steps of the masters. All padded frames are silent. No clipping was detected.

| Measure over masters | Result |
|---|---|
| Highest estimated intersample peak, 4× interpolation | −14.18 dBTP |
| Worst two distinct coincident peaks, conservative sum | −8.21 dBTP |
| Worst identical duplicate | −8.16 dBTP |
| Maximum 80 ms K-weighted energy | −35.0 to −21.6 dB, median −28.0 |
| Fold-down RMS change | −0.55 to −0.03 dB |
| Lowest channel correlation | 0.764 |
| Largest small-speaker proxy loss, 350–5200 Hz | 3.16 dB |
| Largest low-pass proxy loss, 1700 Hz | 0.54 dB |
| Highest power fraction above 4 kHz | 0.242% |
| Maximum absolute mean / largest outer 12 samples | 0.00000608 / −108.93 dBFS |
| Maximum adjacent step / second difference as fraction of peak | 0.172 / 0.055 |

Edge, step and second-difference tests screen for discontinuities. They cannot exclude every audible click. K80 was chosen to retain brief contact energy. Integrated FFmpeg values are omitted for very short or ungated cues. The full opening measures −25.0 integrated LUFS. No broadcast normalisation was applied to the family. The 246 ms drop has the largest small-speaker proxy loss. Keep its visual confirmation and check it on a small device. Spectral estimates and filter proxies are diagnostics, with no transfer function for a real speaker or hearing aid.

All [1,711 unordered pairs](../records/pairs.csv) were compared using the cosine between 20 spectral-band amplitude histories in absolute time, sampled every 40 ms. Compare notice with message, error with verified recovery, and device removal with power removal at low listening level. These metrics do not estimate confusion rates.

## Verification level

The isolated rebuild reproduced 269 generated files, including all 59 pairs, the four startup parts, audition material and standalone HTML. The sum of the four rendered stems was checked against the exact startup within eight 24-bit steps after separate dithering. A Rust host probe validated both channels and rejected malformed examples. Muted, offline Chrome through Playwright decoded all 154 embedded recordings, compared every event WAV byte for byte, and exercised keyboard, mono, spectrum, reduced motion, reduced audio, silent mode, priority and timing. The test checks all 58 alternate collections for at least two distinct playable choices.

This is host evidence. There is no production playback, microphone capture, physical speaker calibration, independent human listening study, screen-reader certification, long-term fatigue measurement or legal release sign-off. The music remains deliberately close to the timbre of 01. The synthetic string model is most exposed in long solo releases. More literal realism, a particular sense of warmth and immediate semantic recognition are open human questions. No playback preference or authority should be inferred from this report.
