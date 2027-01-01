# Baryon OS system sounds 2.0.0

93 sounds on one pulse. Each event has its own rhythm, its material says what it is about, and its ending says how it went. The set replaces the sounds of 1.3.0. All 59 identifiers of 1.3.0 are kept and 34 are added for calls, proposals, alarms, watching, speech input and security keys.

**State.** This is an asset and source package. The product image has no audio yet, and `services/system-sound` still binds 1.3.0. Nothing here plays in the operating system.

## How the sounds are built

| Part | Rule |
|---|---|
| Time | One unit is 80 ms; a sixteenth is two units. Every hit lies on that grid. |
| Pitch | Octaves and fourths on C. There are no chords and no cadence. Only a clash adds D flat. |
| Material | Drum: system and people. Metal: devices. Wood: access. Glass and tick: time. Ping: watching and lines. |
| Ending | A landing: finished. A rising tone that stays open: a proposal or a question. A clash: it failed or needs attention now. The reverse order: the opposite event. |
| People | Messages and calls share one rhythm, 3 + 2 units. |

## Rules for playback

- Meaning never depends on sound. Each event names its visible and accessible equivalent in `equivalent`.
- Play only after the result is certain. Never queue or replay; drop a cue after `expiry_ms`.
- Play at most one cue at a time. A higher `priority` may interrupt.
- `default` is the state before a person chooses. Of 93 cues, 17 start on; `background` means on only when the task runs out of sight.
- Silent plays nothing. Reduced plays only events with `reduced`, at half gain. Focus passes only events with `focus` set to `allow`, and a person can remove each of those.
- An alarm that a person set and a lost device that a person rings may pass Silent. This needs its own decision in the audio service; the present crate does not do it.
- Events with `loop_ms` hold one round of 2,560 ms and repeat until answered or stopped. Start an alarm at a quarter of its level and reach full level after eight rounds. The present crate cannot repeat.
- A public warning from the authorities is not in this set. It follows the rules of each country and must not resemble a house sound.

## Sounds that start on

| Event | When | Level | Length |
|---|---|---|---|
| `startup` | The desktop is ready after a cold start. | -21.6 | 2220 ms |
| `message` | A permitted message arrived. | -29 | 890 ms |
| `reminder` | A scheduled reminder is due. | -26 | 1580 ms |
| `timer` | A user timer expired. | -23 | 2470 ms |
| `urgent` | The system confirmed a time-sensitive hazard. | -22 | 1810 ms |
| `security` | A trusted security warning requires review. | -23 | 1250 ms |
| `battery.low` | Charge crossed the configured low threshold. | -26 | 1530 ms |
| `battery.critical` | Power reached the critical threshold. | -22.5 | 1730 ms |
| `file.failed` | A file operation failed or completed only partly. | -28 | 930 ms |
| `call.incoming` | Somebody is calling. | -22 | repeats |
| `call.waiting` | Somebody else calls during a call. | -31 | 820 ms |
| `call.recording` | A call is being recorded or transcribed. | -26 | 1100 ms |
| `watch.started` | Something starts to record or share screen, voice or image. | -25 | 940 ms |
| `watch.stopped` | Recording or sharing has ended. | -27 | 1310 ms |
| `listen.started` | Speech input has started. | -28 | 930 ms |
| `alarm.clock` | The alarm clock goes off. | -23 | repeats |
| `device.find` | A lost device makes itself heard. | -19 | repeats |

Level is the loudest 100 ms with K-weighting, in LUFS. The other sounds are in [events.json](events.json).

## Start animation

The start sound begins with its first hit. Hits fall at 0, 0.48, 0.96 and 1.28 s. In the proposed animation the red, blue and green ball land on the first three and the triangle closes on the last. The sound then starts 0.44 s after the animation. With reduced motion each part only fades in on its own hit.

## Files

`pcm/` holds 48 kHz signed 16-bit little-endian stereo in periods of 480 frames; the last period is padded with silence. `src/puls.py` makes every file from `src/events.source.json` and 20 recorded hits. Those recordings come from the Versilian Community Sample Library under CC0 1.0; [sources.json](src/samples/sources.json) lists each path and hash. Everything else is synthesis.

```bash
cd src
python3 -B puls.py    # NumPy, SciPy and FFmpeg
python3 -B check.py   # files, hashes and timing
```

Other versions of NumPy or SciPy can change the last bit of a sample, and with it the hashes.

## Limits

The checks measure timing, level and spectrum. They do not show that people like, recognise or can tell apart these sounds. There are no tests yet with participants, hearing aids, small speakers or real hardware.
