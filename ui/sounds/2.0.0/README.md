# Baryon OS system sounds 2.0.0

39 sounds for 96 events. Each sound is one gesture that resembles what it reports: a timer ticks and runs off, an empty battery stalls, a recorder starts to turn. The set replaces the sounds of 1.3.0, which remain in the Git history. All 59 identifiers of 1.3.0 are kept and 37 are added for calls, proposals, alarms, watching, speech input and security keys.

**State.** This is an asset and source package. `services/system-sound` holds these sounds as data, but the product image has no audio yet. A product build holds only the 12 sounds of `PRODUCT` in its `generate.py`. Nothing here plays in the operating system. The project owner approved the 19 sounds of the first table on 1 January 2027; the 20 of the second follow the same rules and start off.

## Rules for the design

- One notification is one sound. Only something that waits for an answer or lasts may be longer: a call, an alarm, a timer, danger or a lost device.
- A person must recognise the sound from another room, without the screen. Every sound therefore has its own source, not only its own rhythm.
- Calm is the norm. Only danger is rough, and it never resembles the alarm clock.
- Rare events share the sound of their kind: most failures sound the same. `sound` in [events.json](events.json) names it.
- One pulse of 80 ms, one tonal root and short rooms keep the set together. Calls share a low purr.

## Rules for playback

- Meaning never depends on sound. Each event names its visible and accessible equivalent in `equivalent`.
- Play only after the result is certain. Never queue or replay; drop a cue after `expiry_ms`.
- Play at most one cue at a time. A higher `priority` replaces it after a fade of 10 ms, so danger (5) is heard over a call (3) or an alarm (4). A replaced call or alarm resumes only when its owner asks again.
- `default` is the state before a person chooses. Of 96 events, 20 start on; `background` means on only when the task runs out of sight.
- Silent plays nothing. Reduced plays only events with `reduced`, at half gain. Focus passes only events with `focus` set to `allow`, and a person can remove each of those.
- On a locked screen only events with `locked` set to `allow` play: alarms, reminders, calls, messages, danger, the battery, a lost device, signs of watching or listening, and the session itself (start, lock, sleep, shutdown). They tell nothing about content. The sign-in page itself stays silent, also for a wrong password or a security key. Anything else fades out when the screen locks.
- An alarm that a person set and a lost device that a person rings may pass Silent. This needs its own decision in the audio service; the present crate does not do it.
- Events with `loop_ms` hold one round and repeat until answered or stopped. Their owner renews them every second. Without that a call or a lost device fades out after three seconds (`unattended_s`). An alarm clock rings on for ten minutes, because silence would let a person sleep on when a program hangs. The part that owns alarms must keep them outside the desktop process, offer a way to dismiss them after a restart and while the desktop hangs, and show that an alarm was missed. To go on to `alarm.clock.more` it stops `alarm.clock` first and repeats the request until it plays. A lost device has the same priority as an alarm; which of the two wins is not decided yet. Danger and a timer are single sounds: they have no such limit and play to their end. A danger sound replaces an alarm for good, so the owner of the alarm must ask again afterwards. The alarm clock starts with `alarm.clock` and continues with `alarm.clock.more` when nobody responds.
- A public warning from the authorities is not in this set. It follows the rules of each country and must not resemble a house sound.

## Rules for the parts that ask for a sound

No part of the operating system asks for a sound yet. These rules apply when one does.

- Update the screen and the accessibility tree first. Never move the focus for a sound.
- One task gives at most one sound, from the part that knows the result. Use the specific event before a general one, and never add an app sound to a system sound.
- Never give a success sound for work that is pending, partial, cancelled or rolled back, or for a result that another one has overtaken. `cancel` plays only when the cancellation is confirmed.
- Stay silent for typing (except `key.press` on the on-screen keyboard), pointer movement, scrolling, app launch, autosave, progress, routine synchronisation, model work and internal maintenance. Never sound for security internals or the content of a password.
- Join messages of one conversation for at least ten seconds, and play at most three ordinary notifications in thirty seconds. Update the count on the screen at once. Never log a conversation or a file name for this.
- Warn again about the battery or storage only after the level has clearly recovered. Skip `battery.low` when `battery.critical` is due.
- Hold optional sounds during a call, dictation or a presentation, and while a screen reader speaks.
- When an output disappears, stop. Never move a sound from headphones to a speaker.
- Stop when a permission is withdrawn. Report a device or a network only once its state is stable, not at each reconnection or during start-up.
- Apps cannot ask for these sounds or set a priority. A sound never proves that a message is real.
- Never start audio before sign-in or in recovery only to play a sound.

## Sounds that start on

| Sound | Gesture | Events | Level | Length |
|---|---|---|---|---|
| `startup` | Three drum hits and a landing | `startup` | -21.6 | 2200 ms |
| `message` | One drop, upwards | `notice`, `message`, `important`, `mail` | -29 | 440 ms |
| `reminder` | One touch of glass | `reminder`, `break.due`, `child.time` | -26 | 1800 ms |
| `timer` | Tick, tock, and the spring runs off | `timer` | -23 | 2610 ms |
| `security` | A rough horn that sinks | `urgent`, `security`, `phishing`, `boot.blocked` | -19 | 3220 ms |
| `file.failed` | Something falls and stays down | `error`, `file.failed`, `install.failed`, `update.failed`, `backup.failed`, `sos.retrying` | -28 | 340 ms |
| `battery.low` | One tone that sags | `battery.low` | -26 | 830 ms |
| `battery.critical` | A motor that stalls | `battery.critical` | -22.5 | 1780 ms |
| `call.incoming` | Somebody calls from a distance, twice, then a long rest | `call.incoming`, `call.unknown` | -24 | repeats |
| `call.outgoing` | A low purr, then a rest | `call.outgoing` | -31 | repeats |
| `call.waiting` | One short purr | `call.waiting` | -31 | 540 ms |
| `call.joined` | One tone that opens | `call.joined` | -30 | 640 ms |
| `call.recording` | A key goes down and a recorder comes up to speed | `call.recording` | -26 | 1010 ms |
| `watch.started` | A lens turns open | `watch.started`, `helper.joined`, `helper.control`, `screen.shared` | -25 | 600 ms |
| `watch.stopped` | A lens turns shut | `watch.stopped` | -27 | 610 ms |
| `listen.started` | A breath in | `listen.started` | -28 | 580 ms |
| `alarm.clock` | A calm figure that climbs and rests | `alarm.clock` | -29 | repeats |
| `alarm.clock.more` | The same figure, fuller | `alarm.clock.more` | -22 | repeats |
| `device.find` | Whistles that shoot up | `device.find` | -19 | repeats |

Some events in this table start off; `default` in `events.json` decides for each event. Six events that started on in 1.3.0 now start off: `welcome`, `notice`, `important`, `recovered`, `device.connected` and `device.disconnected`.

## Sounds that start off

| Sound | Gesture | Events | Level | Length |
|---|---|---|---|---|
| `shutdown` | A large fan runs down | `shutdown`, `suspend` | -26 | 1490 ms |
| `unlock` | A bolt springs back | `welcome`, `signin`, `unlock`, `wake`, `focus.off`, `activity.resumed` | -28 | 490 ms |
| `lock` | A bolt slides home | `lock`, `focus.on` | -29 | 390 ms |
| `confirm` | A light wooden tick | `confirm` | -31 | 210 ms |
| `cancel` | A short brush | `cancel` | -33 | 230 ms |
| `select` | A dry tick | `select`, `access.anchor` | -35 | 150 ms |
| `toggle.on` | A small switch, up | `toggle.on`, `access.on` | -33 | 200 ms |
| `toggle.off` | A small switch, down | `toggle.off`, `access.off` | -33 | 210 ms |
| `drop` | A soft thud | `drop` | -32 | 170 ms |
| `done` | A box that shuts softly | `complete`, `recovered`, `file.done`, `backup.done`, `update.done`, `install.done`, `sync.restored`, `device.safe`, `activity.finished` | -29 | 860 ms |
| `refused` | A handle that does not give | `unavailable`, `denied`, `auth.failed`, `key.timeout`, `key.blocked` | -29 | 290 ms |
| `question` | A plucked string that keeps hanging | `permission`, `autopilot`, `install.ready`, `recovery.ready`, `storage.low`, `sync.conflict`, `proposal.stale`, `child.request`, `share.incoming`, `key.touch` | -28 | 1090 ms |
| `connected` | A plug clicks in | `device.connected`, `network.connected`, `charge.started`, `pair.done` | -30 | 430 ms |
| `disconnected` | A plug is pulled | `device.disconnected`, `network.disconnected`, `charge.stopped`, `app.removed`, `permission.revoked` | -30 | 410 ms |
| `photo` | A shutter | `capture`, `photo` | -31 | 230 ms |
| `call.ended` | The purr sinks | `call.ended`, `call.dropped` | -31 | 540 ms |
| `mic.muted` | A hand over the microphone | `mic.muted` | -32 | 220 ms |
| `listen.stopped` | A breath out | `listen.stopped` | -30 | 470 ms |
| `name.heard` | A whispered vowel that opens | `name.heard` | -29 | 540 ms |
| `key.press` | A very short tap | `key.press` | -36 | 130 ms |

Level is the loudest 100 ms with K-weighting, in LUFS.

## Start animation

The start sound begins with its first hit. Hits fall at 0, 0.48, 0.96 and 1.28 s. The red, blue and green ball land on the first three and the triangle closes on the last. The sound starts 0.44 s after the animation. With reduced motion each part only fades in on its own hit.

## Files

`pcm/` holds 48 kHz signed 16-bit little-endian stereo in periods of 480 frames; the last period is padded with silence. `src/sounds.py` makes every file from `src/events.source.json` and 20 recorded hits. Those recordings come from the Versilian Community Sample Library under CC0 1.0; [sources.json](src/samples/sources.json) lists each path and hash. Everything else is synthesis.

```bash
cd src
python3 -B sounds.py   # NumPy, SciPy and FFmpeg
python3 -B check.py    # files, samples, hashes, levels and the hits of the start sound
```

Other versions of NumPy or SciPy can change the last bit of a sample, and with it the hashes.

## Limits

The checks measure files, level and timing. They do not show that people like, recognise or can tell apart these sounds. There are no tests yet with participants, hearing aids, small speakers or real hardware.
