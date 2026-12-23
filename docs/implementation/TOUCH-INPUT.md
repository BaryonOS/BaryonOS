# Touch input contract

Shared contract for touch on every device with a touchscreen, including laptops
and desktops ([case 344](PRODUCT-TASKS.md#touch-pointer-and-file-selection)).
The code is in `services/input-core`: `touch.rs` (contacts and who may see them)
and `gesture.rs` (tap, long press, scroll, edge swipe).

**State:** library with host tests. No driver, service or session uses it yet, so
touch does not work in the operating system. The connection below is a proposal
to the owners of those parts.

## Rules

| Rule | Behaviour |
|---|---|
| Limit | Ten contacts. An eleventh is a protocol error, not a lost finger |
| Owner | Decided when the finger lands. It never moves to another recipient |
| Cover | While the lock, sign-in or an overlay blocks apps, every contact belongs to the shell. The router needs the present answer for each touch |
| Change of cover | Ends every contact, also of the shell. The finger that unlocks presses nothing underneath, and a finger from an app presses no digit |
| Leaving an app | When the finger leaves the body, or the body moves or changes size, the app gets a cancellation without a position. All its contacts end |
| One app | A second finger in another app has no owner while the first app holds one |
| Edges | A contact that lands in the edge band belongs to the shell. No app can turn this off |
| What an app sees | Positions within its own body, and its own contact numbers. It cannot count fingers elsewhere |
| Fault | An impossible stream stops everything until the source synchronises. Fingers that the source still reports as moving stay without an owner until they lift |
| Time | Milliseconds since synchronisation, so apps do not learn the time since boot |

A swallowed contact stays swallowed until the finger lifts.

## Gestures

Each recipient runs its own `Recognizer`; only the shell gives it edges.

- A second finger never completes a tap, long press or swipe. Pinch and other
  gestures with more fingers are not recognised here; an app reads the touches.
- An edge swipe reports its distance while the finger moves, so the shell can show
  the result before the release. Moving back cancels it. A quick flick can
  complete without an earlier report.
- Movement beyond the slop is a scroll or swipe, never a long press, also when it
  arrives late.
- The hold time is a setting, because some people need a longer one
  ([case 326](PRODUCT-TASKS.md)). Filtering of repeated touches is not included.
- Every gesture needs a control for one pointer or the keyboard (case 327).

Starting values for design and tests, not measured on a device: 8 logical pixels
of slop, 500 ms hold, an edge band of 20 logical pixels. Multiply pixels by the
display scale.

## Encoding

`Touch::encode` gives two little-endian 64-bit words: x and y (32 bits each), then
contact (8 bits), phase (8 bits: down 1, move 2, up 3, cancel 4) and time (48 bits).
A cancel has position zero. Decoding refuses everything else.

Proposed INP1 numbers, not accepted by the service today:

| Use | Number | Place |
|---|---|---|
| Source operation `Touch`, only in the HID profile | 6 | words in `arg0` and `arg1` |
| `HidDetach` mask for the touchscreen | 4 | existing `arg0` |
| Event kind for apps | 6 | words at bytes 64 and 72 |

## Connection for the owners

1. **Driver.** Report completed contacts in display pixels, with a clock that
   starts at `Sync`. Never clamp a position outside the display. Report a finger
   that is still down after `Sync` as `Move`, never as a new `Down`: the router
   cannot see the difference with a new press.
2. **Input service.** Accept operation 6, keep the existing sender, epoch and
   sequence checks, and forward to the focused session. The decoder must accept
   detach masks 1 to 7. To save queue space, only a `Move` may be replaced, only
   by a `Move` of the same contact, and only when it is the last entry and was not
   offered yet; anything else breaks the time order or an acknowledgement. A new
   `Event` variant breaks exhaustive matches in the window session and apps, so
   it belongs in one change with those owners.
3. **Window session.** Own one `Router`.
   - First apply the session steps that the pointer passes in
     `Scene::accept_acknowledged_input`: lock an idle session, absorb the press
     that wakes a dark screen, and record activity. When the session drops a touch
     for one of these steps, or because the offer was superseded, cancel the shell
     and all queues and call `synchronize`. Otherwise the router misses a `Down` or
     `Up` and the next touch of that finger is a fault.
   - Then call `route(touch, covered, hit)`. `covered` is
     `shell.blocks_apps() || overlay_is_open() || switcher_is_open()`, because
     `blocks_apps` alone does not include the overlays. `Scene::mouse` is not
     usable as `hit`, because it selects windows and starts drags. This needs a new
     test without side effects that returns the topmost thing at a point, including
     overlays, rounded corners and closed apps. `generation` is
     `Queue::generation()`.
   - Apply the cancellations before the delivery. A delivered `Down` selects the
     window, as a pointer press does.
   - Every `Event::Cancel` from the input service and every error of `route` mean:
     cancel the shell and all queues, then call `synchronize`. The session cannot
     ask the source for this; without the call, touch stays off.
   - Call `set_covered` with the same `covered` when it changes. When one cover
     replaces another, such as the lock over an open overlay, `covered` stays true:
     then cancel the shell and call `synchronize`.
   - Call `cancel_app` and cancel its queue when an app loses focus or closes, and
     at once when its body or the workspace mode changes under a still finger. The
     router sees that only at the next touch, and the hold timer of the app could
     fire first. Also call it when the queue was cancelled for another reason.
   - Call `resize` when the size or rotation of the display changes. Apply the
     cancellations that `set_covered`, `resize` and `synchronize` return.
4. **Shell.** Feed its touches to a `Recognizer` with the edges of the display.
   Use `deadline` for the timer, and feed waiting touches before `tick`. Overlays
   that own the pointer return `Target::Shell`.
5. **Apps.** Until an app reads touch, the session may translate a tap into a
   pointer press inside the same body. It must not do this for a cancelled touch.

Consequence of the edge rule: controls of an app in the outer band do not react to
touch. The pointer still reaches them.

Open question for the connection: a queue holds 64 events and overflow cancels
everything. Two fingers that move in turn cannot be combined, so a slow app may lose
a pinch. Measure this when touch is connected.

## Checks

```sh
cargo +1.100.0 test --locked --manifest-path services/input-core/Cargo.toml --test touch
```

The tests include generated streams with faults, moving windows and changing covers,
and gestures with extreme positions and times. They prove no touchscreen, driver,
session or person's use.
