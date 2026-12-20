# The Symphony of Matter · Sonic Design System 1.3.0

## What defines the sound

The reference is the owner-selected 3.820 s [continuous score](../reference/01-08.wav). [Arrangement 01](../reference/01.wav) fixes the instrumental character. A struck note acquires a second life as another player takes over. The listener can follow one line while the harmony below it changes. This is the working idea of emergence. Listening without the conceptual explanation should still make musical sense.

| Time | Lead | Musical function |
|---|---|---|
| 0, 146 ms | F♯4, A4 | A minor third. Two light hammer contacts reinforced by harp. Start moving immediately. |
| 308 ms | E5 | A rising fifth. The clear high note lasts longer than both pickups together. The viola enters on it. The cello enters on F♯3 ten milliseconds later. |
| 840, 1026, 1186 ms | C♯5, B4, A4 | Down a minor third and two whole steps. Piano leaves B to the viola. The inner A3 arrives at 1101 ms. |
| 1490 ms | E4 | Down a fourth. The unbroken bow makes space for an answer. |
| 1982, 2014, 2022 ms | D3, F♯4, A4 | Cello, then a whole step up to the original melody note, then the harp. F♯ becomes the third of D. |
| 3360–3820 ms | Release | The bow has left. The other bodies and short reflections lose energy. |

The full contour in semitones is +3, +7, −3, −2, −2, −5, +2. The opening suggests F♯ minor with a seventh. D in the low register reinterprets the common F♯ and A as a warmer arrival. E delays the answer. Arrangement 01 gave us the two-note pickup, the high E and the low D. Its own melody settles on A. The combined score uses the earlier 08 ending raised by a semitone. The turn back to F♯ is specific to the selected score. The earlier edit is held only as a comparison.

## Instruments and space

| Code | Sound and function | Placement, percent |
|---|---|---|
| P, F | The piano carries the melody. The same key has a stable unison and hammer signature. The felt variant reduces excitation and rolls off above 1.85 kHz. | −7 |
| H | Paired slightly split plucked strings, pitch-dependent modes, short air contact. Supplies lift without a second full piano stroke. | −28 |
| V | Alto string with a shaped bow onset and audible body. The opening uses a continuous phase line across finger changes. Single feedback strokes use the 01 model. | +14 |
| C, S | Low bowed anchor and a quieter layer of three detuned players. Bring the listener home only when the state warrants it. | −10, +3 |
| K, X, Z | Damped felt, stopped harp and a lower pluck with bowed-body response. Useful for contact, withdrawal and interruption. | −4, −14, −9 |

The virtual grand uses up to 35 dispersive partials, a key-specific strike point, damper loss, hammer texture and a 63-mode board excitation. Harp modes decay faster as their order increases. String players have distinct body responses and slightly different pitch, pressure and timing. Finger motion on the reference uses 7 or 18 ms transitions, an approximately 5.28 Hz vibrato and shared bow pressure. These are synthesis models, without recordings of players.

The startup has its own exact placements including harp at −27 and viola at +12. The reference harp in 01 sits at −31. The common room starts after about 17 ms. Early returns at approximately 18, 27, 34, 46 and 66 ms in the first channel are offset by about 3 ms in the second. Directional dry signal stays present. Shorter gestures use less room. Ordinary stereo separation is optional and mono must retain every distinction.

## Measured centre of gravity

| Recording | Centroid | Power from 250 to below 700 Hz | Above 4 kHz | K80 | Stereo correlation |
|---|---:|---:|---:|---:|---:|
| Arrangement 01 | 640 Hz | 71.4% | 0.043% | −20.6 | 0.794 |
| Selected startup | 515 Hz | 78.8% | 0.032% | −21.6 | 0.841 |

These are power-weighted measurements of the whole passage using the same Welch estimate as [measure.py](../src/measure.py), with mono averaging for spectrum. They describe the two references. They are unsuitable as mandatory EQ curves for every gesture. Soft, clearly pitched middles are more important than a hard attack or deep bass. K80 is the highest 80 ms K-weighted channel energy in dB using the lab convention. It is a relative design measure. No speaker sound pressure level is inferred.

## Composing the family

- **Contact.** One touch with a second body inside its attack. For selection, capture and drop use 122–246 ms and restrained levels. Play only on explicit preference. Avoid a trail during direct manipulation.
- **Small actions.** Confirm opens from felt E4 to a short stopped B4. The drop is a stopped high B followed by a low F♯ body and a faint inner E within 48 ms. Keep it one contact. An unavailable action answers C♯5 with a stopped F♯ and a short B below.
- **Binding.** For a device, let piano B meet viola D, then open into E and F♯. On separation those two notes touch first. The body shortens as D and B divide. Lock folds an inner E and C♯ into low B. Unlock moves E down to B and then opens a D and F♯ sonority. The timing of this second opening is part of the signature.
- **New voice.** A notice is a single blended arrival. Bowed B3 begins the sound, harp D5 and felt F♯4 enter within 61 ms. A message answers F♯ with A 116 ms later. A reminder leaves a 437 ms space between principal attacks. A user timer states a longer repeated figure. Each event sounds once. For important events the high D and bowed A fall inward to a muted F♯ before the B and E answer. Keep the two handovers distinct.
- **Refusal.** Shorten the ringing body and repeat a stopped centre for denial. Keep the question of a permission prompt open. A sound neither establishes trust nor communicates the scope of a request.
- **Repair.** Error and recovery start on B and A. The first stops on a low open E/B. Recovery holds E on viola. A low F♯ enters just before a high D on piano. The harp fills the A in between, completing the same D harmony in first inversion. Installation has a separate D–E question. Success gives it a third note, failure fragments the answer. The recovery menu has its own open question. The line rises from E to D above, then settles on B over F♯. Only confirmed recovery may play the longer resolution.
- **Caution.** Low power descends B–A–E. Critical power states B–A twice. The first call falls to a short plucked D. The second exchanges piano and damped felt and ends with a lower B over bowed E. F♯ binds the two calls. The two calls belong to one file. A general urgent alert uses separated A–E pairs and a final B. A security warning encloses repeated B contacts with low E. Do not rely on pitch, loudness or colour alone.
- **Joining the network.** The felt E starts under a high sustained C♯. A low harp A gives the chord weight after the initial contact. Charging has a separate low B foundation followed by E and C♯. Unplugging shortens the upper voices and leaves a low stopped A.
- **Assistance off.** The focus locator places the high C♯ over a quiet A and E. Enabling opens from C♯ to a warmer E and a harp B. Disabling starts with a stopped B, keeps E as a middle voice and closes on a lower C♯. Directional hearing is unnecessary.
- **Rest.** Leaving Focus releases the upper voice. Entering it withdraws into the ensemble. Both are optional. An uninterrupted desk, idle state, search, typing and progress are silent.

For a new event first describe its verified state, affected user and reason for sound. Try silence. Write a singable movement or a tactile contact without extra parts. Compare it with the closest conflicting meaning at matched short-window energy. Add a body only if the handover or state is clearer. Check it in context at quiet level, in mono and with competing tasks. Reserve the complete eight-note arc for startup.

## Editing the score

Each [manuscript](../src/scores.txt) row contains an ID, K80 value, total duration, then two separately written scores. Each note gives onset in ms, instrument letter plus concert pitch, audible duration in ms and gain relative to other parts in dB. Pitches use equal temperament at A4 = 440 Hz. [Decisions](../src/choices.py) select B or replace a row with C or D. [Rendered score](../records/score.json) stores onset, instrument, pitch, duration, gain and pan. The startup retains its original schema with explicit touch, bow and part data. Edit in a new version. Never overwrite the two approved source references.
