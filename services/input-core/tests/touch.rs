//! Host tests of the touch contract. They prove no device, driver or session.
use nieuw_os_input_core::{
    gesture::{Config, Edge, Edges, Gesture, Recognizer},
    touch::{Phase, Recipient, Routed, Router, Surface, Target, Touch, MAX_CONTACTS},
    Error,
};
use Phase::{Cancel, Down, Move, Up};

const WIDTH: u32 = 1080;
const HEIGHT: u32 = 2400;
const BAND: u32 = 20;
const BODY: Surface = Surface {
    client: 7,
    generation: 1,
    x: 100,
    y: 200,
    width: 600,
    height: 800,
};

fn touch(contact: u8, phase: Phase, x: u32, y: u32, time_ms: u64) -> Touch {
    Touch {
        contact,
        phase,
        x,
        y,
        time_ms,
    }
}
fn under(surface: Surface) -> impl Fn(u32, u32) -> Target + Copy {
    move |x, y| {
        let inside = x >= surface.x
            && y >= surface.y
            && x - surface.x < surface.width
            && y - surface.y < surface.height;
        if inside {
            Target::App(surface)
        } else {
            Target::Nothing
        }
    }
}
/// An open desktop on which no finger is down.
fn open_router() -> Router {
    let mut router = Router::new(WIDTH, HEIGHT, BAND).unwrap();
    assert_eq!(router.set_covered(false), Routed::default());
    router
}
fn app(routed: Routed) -> Option<(u64, Touch)> {
    match routed.delivery {
        Some((Recipient::App(client), touch)) => Some((client, touch)),
        _ => None,
    }
}
fn shell(routed: Routed) -> bool {
    matches!(routed.delivery, Some((Recipient::Shell, _)))
}

/// Deterministic, so a failure repeats.
struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, limit: u64) -> u64 {
        (self.next() >> 16) % limit
    }
    fn phase(&mut self) -> Phase {
        [Down, Move, Move, Up, Cancel][self.below(5) as usize]
    }
}

#[test]
fn encoding_is_canonical_and_refuses_everything_else() {
    let sent = touch(9, Up, u32::MAX, 3, (1 << 48) - 1);
    assert_eq!(Touch::decode(sent.encode().unwrap()), Ok(sent));
    for bad in [
        touch(10, Down, 0, 0, 0),
        touch(0, Down, 0, 0, 1 << 48),
        touch(0, Cancel, 1, 0, 0),
        touch(0, Cancel, 0, 1, 0),
    ] {
        assert_eq!(bad.encode(), Err(Error::Malformed));
    }
    let mut random = Random(0x1234_5678_9abc_def1);
    let mut accepted = 0;
    for _ in 0..200_000 {
        // Small contact and phase bytes, or every word would be refused.
        let detail = (random.next() << 16) | (random.below(7) << 8) | random.below(14);
        let position = random.next() * random.below(2);
        if let Ok(touch) = Touch::decode([position, detail]) {
            accepted += 1;
            assert_eq!(touch.encode(), Ok([position, detail]));
        }
    }
    assert!(accepted > 10_000);
}

#[test]
fn an_app_sees_its_own_body_and_nothing_outside_it() {
    let mut router = open_router();
    let hit = under(BODY);
    let down = router.route(touch(4, Down, 150, 260, 5), false, hit);
    // The finger is contact 4 for the source and contact 0 for the app.
    assert_eq!(app(down.unwrap()), Some((7, touch(0, Down, 50, 60, 5))));
    let second = router.route(touch(2, Down, 699, 999, 6), false, hit);
    assert_eq!(app(second.unwrap()), Some((7, touch(1, Down, 599, 799, 6))));
    let outside = router.route(touch(4, Move, 700, 260, 7), false, hit);
    assert_eq!(
        outside.unwrap(),
        Routed {
            cancelled_app: Some(7),
            ..Routed::default()
        }
    );
    // Both fingers lost their press, and coming back does not restore it.
    for contact in [4, 2] {
        let back = router.route(touch(contact, Move, 150, 260, 9), false, hit);
        assert_eq!(back.unwrap(), Routed::default());
        let up = router.route(touch(contact, Up, 150, 260, 9), false, hit);
        assert_eq!(up.unwrap(), Routed::default());
    }
    let again = router.route(touch(4, Down, 150, 260, 10), false, hit);
    assert_eq!(app(again.unwrap()), Some((7, touch(0, Down, 50, 60, 10))));
}

#[test]
fn a_covered_screen_never_reaches_an_app() {
    let mut router = Router::new(WIDTH, HEIGHT, BAND).unwrap();
    let hit = under(BODY);
    for (phase, time) in [(Down, 1), (Move, 2), (Up, 3)] {
        let routed = router.route(touch(0, phase, 300, 300, time), true, hit);
        assert!(shell(routed.unwrap()));
    }
    // The finger that unlocks does not press what appears under it.
    assert!(shell(
        router
            .route(touch(0, Down, 300, 300, 4), true, hit)
            .unwrap()
    ));
    let unlocked = router.route(touch(0, Move, 301, 300, 5), false, hit);
    assert_eq!(
        unlocked.unwrap(),
        Routed {
            cancelled_shell: true,
            ..Routed::default()
        }
    );
    let up = router.route(touch(0, Up, 301, 300, 6), false, hit);
    assert_eq!(up.unwrap(), Routed::default());
    // The finger that was in an app when the lock came presses no digit.
    assert!(app(router
        .route(touch(0, Down, 300, 300, 7), false, hit)
        .unwrap())
    .is_some());
    assert_eq!(router.set_covered(true).cancelled_app, Some(7));
    let up = router.route(touch(0, Up, 300, 300, 8), true, hit);
    assert_eq!(up.unwrap(), Routed::default());
}

#[test]
fn a_cover_seen_first_by_a_touch_still_cancels_the_app() {
    let mut router = open_router();
    let hit = under(BODY);
    router
        .route(touch(0, Down, 300, 300, 1), false, hit)
        .unwrap();
    let covered = router.route(touch(1, Down, 310, 300, 2), true, hit);
    let covered = covered.unwrap();
    assert_eq!(covered.cancelled_app, Some(7));
    assert!(shell(covered));
}

#[test]
fn every_edge_belongs_to_the_shell_even_over_an_app() {
    let whole = Surface {
        x: 0,
        y: 0,
        width: WIDTH,
        height: HEIGHT,
        ..BODY
    };
    let mut router = open_router();
    for (x, y, own) in [
        (BAND - 1, 900, false),
        (BAND, 900, true),
        (WIDTH - BAND, 900, false),
        (WIDTH - BAND - 1, 900, true),
        (500, BAND - 1, false),
        (500, BAND, true),
        (500, HEIGHT - BAND, false),
        (500, HEIGHT - BAND - 1, true),
    ] {
        let down = router.route(touch(0, Down, x, y, 0), false, under(whole));
        assert_eq!(app(down.unwrap()).is_some(), own, "{x},{y}");
        router
            .route(touch(0, Cancel, 0, 0, 0), false, under(whole))
            .unwrap();
    }
    for band in [0, WIDTH / 4 + 1] {
        assert!(Router::new(WIDTH, HEIGHT, band).is_err());
    }
}

#[test]
fn two_apps_never_hold_fingers_together() {
    let other = Surface {
        client: 8,
        x: 700,
        ..BODY
    };
    let hit = |x, y| match under(BODY)(x, y) {
        Target::Nothing => under(other)(x, y),
        target => target,
    };
    let mut router = open_router();
    assert!(app(router
        .route(touch(0, Down, 300, 300, 0), false, hit)
        .unwrap())
    .is_some());
    let second = router.route(touch(1, Down, 800, 300, 0), false, hit);
    assert_eq!(second.unwrap(), Routed::default());
    router.route(touch(0, Up, 300, 300, 0), false, hit).unwrap();
    // The second finger still does not become a press in the other app.
    let late = router.route(touch(1, Move, 801, 300, 0), false, hit);
    assert_eq!(late.unwrap(), Routed::default());
}

#[test]
fn a_new_input_generation_ends_the_old_press_without_a_second_cancel() {
    let next = Surface {
        generation: 2,
        ..BODY
    };
    let mut router = open_router();
    router
        .route(touch(0, Down, 300, 300, 0), false, under(BODY))
        .unwrap();
    let moved = router.route(touch(0, Move, 301, 300, 0), false, under(next));
    assert_eq!(moved.unwrap(), Routed::default());
    router
        .route(touch(1, Down, 300, 300, 0), false, under(BODY))
        .unwrap();
    // A fresh finger is the first contact of the new generation.
    let fresh = router.route(touch(2, Down, 310, 300, 0), false, under(next));
    assert_eq!(app(fresh.unwrap()).unwrap().1.contact, 0);
    let old = router.route(touch(1, Up, 300, 300, 0), false, under(next));
    assert_eq!(old.unwrap(), Routed::default());
    router.cancel_app(99);
    let kept = router.route(touch(2, Move, 311, 300, 0), false, under(next));
    assert!(app(kept.unwrap()).is_some());
    router.cancel_app(7);
    let gone = router.route(touch(2, Up, 311, 300, 0), false, under(next));
    assert_eq!(gone.unwrap(), Routed::default());
}

#[test]
fn an_impossible_stream_stops_until_the_source_synchronises() {
    let hit = under(BODY);
    for bad in [
        touch(0, Down, 300, 300, 5),
        touch(3, Down, WIDTH, 300, 5),
        touch(3, Down, 300, HEIGHT, 5),
        touch(10, Down, 300, 300, 5),
        touch(255, Down, 300, 300, 5),
        touch(0, Move, 300, 300, 3),
        touch(0, Cancel, 300, 300, 5),
        touch(1, Move, 300, 300, 5),
        touch(1, Up, 300, 300, 5),
    ] {
        let mut router = open_router();
        router
            .route(touch(1, Down, 300, 300, 4), false, hit)
            .unwrap();
        router.route(touch(1, Up, 300, 300, 4), false, hit).unwrap();
        router
            .route(touch(0, Down, 300, 300, 4), false, hit)
            .unwrap();
        assert_eq!(
            router.route(bad, false, hit),
            Err(Error::StreamLost),
            "{bad:?}"
        );
        let good = touch(5, Down, 300, 300, 9);
        assert_eq!(router.route(good, false, hit), Err(Error::NotSynchronized));
        router.synchronize();
        // The held finger is not a new press, and the clock starts again.
        let held = router.route(touch(0, Move, 300, 300, 0), false, hit);
        assert_eq!(held.unwrap(), Routed::default());
        router.route(touch(0, Up, 300, 300, 0), false, hit).unwrap();
        // A second `Down` for a finger that is known to be held is a fault.
        router
            .route(touch(0, Down, 300, 300, 0), false, hit)
            .unwrap();
        router.synchronize();
        router
            .route(touch(0, Move, 300, 300, 0), false, hit)
            .unwrap();
        assert!(router
            .route(touch(0, Down, 300, 300, 0), false, hit)
            .is_err());
        router.synchronize();
        router.route(touch(0, Up, 300, 300, 0), false, hit).unwrap();
        // So is a finger that landed while the stream was lost.
        let missed = router.route(touch(1, Move, 300, 300, 0), false, hit);
        assert_eq!(missed.unwrap(), Routed::default());
        assert!(app(router
            .route(touch(0, Down, 300, 300, 1), false, hit)
            .unwrap())
        .is_some());
    }
}

#[test]
fn synchronising_or_resizing_ends_every_press_and_says_so() {
    let hit = under(BODY);
    for resize in [false, true] {
        let mut router = Router::new(WIDTH, HEIGHT, BAND).unwrap();
        // A finger that was down before the router existed presses nothing.
        let early = router.route(touch(9, Move, 300, 300, 0), false, hit);
        assert_eq!(early.unwrap(), Routed::default());
        for (contact, x) in [(0, 300), (1, 0)] {
            router
                .route(touch(contact, Down, x, 300, 1), false, hit)
                .unwrap();
        }
        let ended = if resize {
            assert!(router.resize(HEIGHT, WIDTH, 0).is_err());
            router.resize(HEIGHT, WIDTH, BAND).unwrap()
        } else {
            router.synchronize()
        };
        let both = Routed {
            cancelled_app: Some(7),
            cancelled_shell: true,
            delivery: None,
        };
        assert_eq!(ended, both);
        let up = router.route(touch(0, Up, 300, 300, 1), false, hit);
        assert_eq!(up.unwrap(), Routed::default());
        let turned = router.route(touch(0, Down, HEIGHT - BAND - 1, 300, 2), false, hit);
        assert_eq!(turned.is_ok(), resize);
    }
}

#[test]
fn a_body_that_moves_under_a_still_finger_ends_the_press() {
    for moved in [Surface { x: 150, ..BODY }, Surface { width: 900, ..BODY }] {
        let mut router = open_router();
        router
            .route(touch(0, Down, 300, 300, 0), false, under(BODY))
            .unwrap();
        let still = router.route(touch(0, Move, 300, 300, 1), false, under(moved));
        assert_eq!(
            still.unwrap(),
            Routed {
                cancelled_app: Some(7),
                ..Routed::default()
            }
        );
    }
}

/// Any source and any changes of the desktop: each recipient must see complete
/// presses, and an app only what lies uncovered under its own body.
#[test]
fn random_streams_keep_every_recipient_consistent() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let (mut to_apps, mut faults, mut cancels) = (0u32, 0u32, 0u32);
    for _ in 0..400 {
        let mut router = Router::new(200, 300, 10).unwrap();
        let mut shell_down = [false; MAX_CONTACTS];
        let mut app_down = [[false; MAX_CONTACTS]; 2];
        let mut generation = [1u64; 2];
        let mut covered = true;
        let mut time = 0;
        let mut shift = 0;
        // Contacts as the source knows them, to make most streams valid.
        let mut held = [false; MAX_CONTACTS];
        for _ in 0..600 {
            if random.below(20) == 0 {
                covered = !covered;
            }
            if random.below(40) == 0 {
                let which = random.below(2) as usize;
                generation[which] += 1;
                app_down[which] = [false; MAX_CONTACTS];
                // The generation also covers a compositor that forgets this.
                if random.below(2) == 0 {
                    router.cancel_app(which as u64);
                }
            }
            if random.below(15) == 0 {
                shift = random.below(60) as u32;
            }
            let bodies = [0u32, 1].map(|n| Surface {
                client: u64::from(n),
                generation: generation[n as usize],
                x: 5 + n * 90 + shift / 4,
                y: 5 + shift,
                width: 80,
                height: 200,
            });
            let hit = |x: u32, y: u32| match under(bodies[1])(x, y) {
                Target::Nothing if y < 30 => Target::Shell,
                Target::Nothing => under(bodies[0])(x, y),
                target => target,
            };
            time += random.below(9);
            let contact = random.below(4) as u8;
            let mut phase = random.phase();
            if random.below(200) != 0 {
                phase = match (held[usize::from(contact)], phase) {
                    (false, _) => Down,
                    (true, Down) => Move,
                    (true, other) => other,
                };
            }
            let (x, y) = match phase {
                Cancel => (0, 0),
                _ => (random.below(200) as u32, random.below(300) as u32),
            };
            let sent = touch(contact, phase, x, y, time);
            let Ok(routed) = router.route(sent, covered, hit) else {
                faults += 1;
                shell_down = [false; MAX_CONTACTS];
                app_down = [[false; MAX_CONTACTS]; 2];
                held = [false; MAX_CONTACTS];
                time = 0;
                assert_eq!(router.synchronize(), Routed::default());
                continue;
            };
            held[usize::from(contact)] = matches!(phase, Down | Move);
            if let Some(client) = routed.cancelled_app {
                cancels += 1;
                app_down[client as usize] = [false; MAX_CONTACTS];
                generation[client as usize] += 1;
            }
            if routed.cancelled_shell {
                shell_down = [false; MAX_CONTACTS];
            }
            let Some((recipient, got)) = routed.delivery else {
                continue;
            };
            assert_eq!((got.phase, got.time_ms), (phase, time));
            let down = match recipient {
                Recipient::Shell => {
                    assert_eq!(got, sent);
                    &mut shell_down
                }
                Recipient::App(client) => {
                    to_apps += 1;
                    let n = client as usize;
                    assert!(!covered);
                    if phase != Cancel {
                        assert_eq!(hit(x, y), Target::App(bodies[n]));
                        assert_eq!((got.x + bodies[n].x, got.y + bodies[n].y), (x, y));
                    }
                    if phase == Down {
                        assert!((10..190).contains(&x) && (10..290).contains(&y));
                    }
                    assert!(!app_down[1 - n].contains(&true));
                    &mut app_down[n]
                }
            };
            let slot = &mut down[usize::from(got.contact)];
            if phase == Cancel && matches!(recipient, Recipient::App(_)) && !*slot {
                // An app that was already told may see one more cancel.
                continue;
            }
            assert_eq!(*slot, phase != Down, "a press starts once and ends once");
            *slot = matches!(phase, Down | Move);
        }
    }
    // The generator must reach the interesting cases.
    assert!(to_apps > 5_000 && faults > 100 && cancels > 1_000);
}

const PLAIN: Config = Config {
    slop: 8,
    hold_ms: 500,
    edges: None,
};
const SYSTEM: Config = Config {
    edges: Some(Edges {
        width: WIDTH,
        height: HEIGHT,
        band: BAND,
        commit: 80,
    }),
    ..PLAIN
};
fn play(config: Config, touches: &[Touch]) -> Vec<Gesture> {
    let mut recognizer = Recognizer::new(config).unwrap();
    touches.iter().filter_map(|t| recognizer.feed(*t)).collect()
}

#[test]
fn a_short_still_touch_is_a_tap() {
    let tap = [
        touch(0, Down, 50, 60, 0),
        touch(0, Move, 58, 52, 100),
        touch(0, Up, 55, 60, 499),
    ];
    assert_eq!(play(PLAIN, &tap), [Gesture::Tap { x: 50, y: 60 }]);
}

#[test]
fn a_long_press_fires_once_at_its_deadline_or_late() {
    let press = Gesture::LongPress { x: 50, y: 60 };
    let mut recognizer = Recognizer::new(PLAIN).unwrap();
    assert_eq!(recognizer.deadline(), None);
    recognizer.feed(touch(0, Down, 50, 60, 1000));
    assert_eq!(recognizer.deadline(), Some(1500));
    assert_eq!(recognizer.tick(1499), None);
    assert_eq!(recognizer.tick(1500), Some(press));
    assert_eq!(recognizer.tick(9000), None);
    assert_eq!(recognizer.feed(touch(0, Move, 400, 60, 9001)), None);
    assert_eq!(recognizer.feed(touch(0, Up, 400, 60, 9002)), None);
    // A drag whose first part is missing is a scroll, never a long press.
    let drag = [touch(0, Down, 50, 600, 0), touch(0, Move, 50, 100, 600)];
    assert_eq!(play(PLAIN, &drag), [Gesture::Scroll { dx: 0, dy: -500 }]);
    // Without a timer the release reports it, and never as a tap.
    let late = [touch(0, Down, 50, 60, 0), touch(0, Up, 50, 60, 500)];
    assert_eq!(play(PLAIN, &late), [press]);
}

#[test]
fn a_scroll_reports_the_whole_movement() {
    let scroll = [
        touch(0, Down, 50, 600, 0),
        touch(0, Move, 50, 592, 1),
        touch(0, Move, 50, 580, 2),
        touch(0, Move, 53, 590, 3),
        touch(0, Up, 53, 600, 4),
    ];
    assert_eq!(
        play(PLAIN, &scroll),
        [
            Gesture::Scroll { dx: 0, dy: -20 },
            Gesture::Scroll { dx: 3, dy: 10 },
            Gesture::ScrollEnd { dx: 0, dy: 10 },
        ]
    );
}

#[test]
fn extreme_movement_and_unknown_fingers_are_harmless() {
    let far = [
        touch(0, Down, 0, u32::MAX, 0),
        touch(0, Move, u32::MAX, 0, 1),
    ];
    let (dx, dy) = (i32::MAX, i32::MIN);
    assert_eq!(play(PLAIN, &far), [Gesture::Scroll { dx, dy }]);
    let stray = [touch(0, Down, 50, 60, 0), touch(1, Up, 50, 60, 1)];
    assert_eq!(play(PLAIN, &stray), []);
    // Moving out of the display from the band is no swipe.
    let outward = [touch(0, Down, 15, 900, 0), touch(0, Move, 0, 900, 1)];
    assert_eq!(play(SYSTEM, &outward), [Gesture::Scroll { dx: -15, dy: 0 }]);
}

#[test]
fn a_second_finger_presses_nothing() {
    let pinch = [
        touch(0, Down, 50, 60, 0),
        touch(1, Down, 90, 60, 10),
        touch(1, Up, 90, 60, 20),
        touch(0, Up, 50, 60, 30),
    ];
    assert_eq!(play(PLAIN, &pinch), []);
    let mut recognizer = Recognizer::new(SYSTEM).unwrap();
    recognizer.feed(touch(0, Down, 5, 900, 0));
    recognizer.feed(touch(0, Move, 200, 900, 1));
    assert_eq!(
        recognizer.feed(touch(1, Down, 500, 900, 2)),
        Some(Gesture::EdgeSwipeEnd {
            edge: Edge::Left,
            completed: false
        })
    );
    assert_eq!(recognizer.feed(touch(0, Up, 300, 900, 3)), None);
}

#[test]
fn edge_swipes_show_progress_and_can_be_taken_back() {
    let far = |edge| match edge {
        Edge::Left => ((0, 900), (80, 900)),
        Edge::Right => ((WIDTH - 1, 900), (WIDTH - 81, 900)),
        Edge::Top => ((500, 0), (500, 80)),
        Edge::Bottom => ((500, HEIGHT - 1), (500, HEIGHT - 81)),
    };
    for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
        let ((x, y), (to_x, to_y)) = far(edge);
        let progress = Gesture::EdgeSwipe { edge, travel: 80 };
        for (end, completed) in [((to_x, to_y), true), ((x, y), false)] {
            let swipe = [
                touch(0, Down, x, y, 0),
                touch(0, Move, to_x, to_y, 10),
                touch(0, Up, end.0, end.1, 20),
            ];
            assert_eq!(
                play(SYSTEM, &swipe),
                [progress, Gesture::EdgeSwipeEnd { edge, completed }]
            );
        }
        // The same movement is a scroll for an app, which has no edges.
        let swipe = [touch(0, Down, x, y, 0), touch(0, Up, to_x, to_y, 10)];
        assert!(matches!(
            play(PLAIN, &swipe)[..],
            [Gesture::ScrollEnd { .. }]
        ));
    }
    // Along the edge, or from outside the band, is a scroll.
    for (from, to) in [((5, 900), (20, 1100)), ((BAND, 900), (300, 900))] {
        let slide = [
            touch(0, Down, from.0, from.1, 0),
            touch(0, Move, to.0, to.1, 10),
        ];
        assert!(matches!(play(SYSTEM, &slide)[..], [Gesture::Scroll { .. }]));
    }
}

#[test]
fn cancellation_ends_what_was_shown_and_never_acts() {
    let down = touch(0, Down, 5, 900, 0);
    let mut recognizer = Recognizer::new(SYSTEM).unwrap();
    recognizer.feed(down);
    assert_eq!(recognizer.feed(touch(0, Cancel, 0, 0, 900)), None);
    recognizer.feed(down);
    assert_eq!(recognizer.cancel(), None);
    assert_eq!(recognizer.tick(u64::MAX), None);
    assert_eq!(recognizer.feed(touch(0, Up, 5, 900, 1)), None);
    recognizer.feed(down);
    recognizer.feed(touch(0, Move, 300, 900, 1));
    let end = Gesture::EdgeSwipeEnd {
        edge: Edge::Left,
        completed: false,
    };
    assert_eq!(recognizer.cancel(), Some(end));
}

#[test]
fn unusable_gesture_settings_are_refused() {
    let edges = SYSTEM.edges.unwrap();
    for config in [
        Config { slop: 0, ..PLAIN },
        Config {
            hold_ms: 0,
            ..PLAIN
        },
        Config {
            edges: Some(Edges { band: 0, ..edges }),
            ..PLAIN
        },
        Config {
            edges: Some(Edges { commit: 8, ..edges }),
            ..PLAIN
        },
        Config {
            edges: Some(Edges { width: 0, ..edges }),
            ..PLAIN
        },
    ] {
        assert!(Recognizer::new(config).is_err());
    }
}

/// Touches that no router would send, with extreme positions and times.
#[test]
fn hostile_touches_cannot_confuse_the_recognizer() {
    let mut random = Random(0xdead_beef_cafe_f00d);
    let mut seen = [0u32; 4];
    for round in 0..300 {
        let mut recognizer = Recognizer::new(SYSTEM).unwrap();
        let mut down = [false; MAX_CONTACTS];
        let (mut scrolling, mut swiping, mut fingers_were_many) = (false, false, false);
        for _ in 0..500 {
            let extreme = [0, 1, u32::MAX, u32::MAX - 1, WIDTH, HEIGHT];
            let mut place = |limit: u32| match random.below(if round % 2 == 0 { 9 } else { 2 }) {
                0 => extreme[random.below(6) as usize],
                _ => random.below(u64::from(limit)) as u32,
            };
            let (x, y) = (place(WIDTH), place(HEIGHT));
            let time = [random.below(2_000), random.next()][random.below(2) as usize];
            let sent = touch(random.below(12) as u8, random.phase(), x, y, time);
            let gesture = match random.below(20) {
                0 => recognizer.tick(time),
                1 => {
                    down = [false; MAX_CONTACTS];
                    recognizer.cancel()
                }
                _ => {
                    if let Some(slot) = down.get_mut(usize::from(sent.contact)) {
                        match sent.phase {
                            Down => *slot = true,
                            Up | Cancel => *slot = false,
                            Move => {}
                        }
                    }
                    recognizer.feed(sent)
                }
            };
            fingers_were_many |= down.iter().filter(|d| **d).count() > 1;
            match gesture {
                Some(Gesture::Tap { .. } | Gesture::LongPress { .. }) => {
                    assert!(!scrolling && !swiping && !fingers_were_many);
                    seen[0] += 1;
                }
                Some(Gesture::Scroll { .. }) => {
                    assert!(!swiping && !fingers_were_many);
                    scrolling = true;
                    seen[1] += 1;
                }
                Some(Gesture::EdgeSwipe { .. }) => {
                    assert!(!scrolling && !fingers_were_many);
                    swiping = true;
                    seen[2] += 1;
                }
                Some(Gesture::ScrollEnd { .. }) => {
                    assert!(!swiping);
                    scrolling = false;
                }
                Some(Gesture::EdgeSwipeEnd { completed, .. }) => {
                    assert!(!scrolling);
                    assert!(!(completed && fingers_were_many));
                    swiping = false;
                    seen[3] += 1;
                }
                None => {}
            }
            if !down.contains(&true) {
                assert!(!scrolling && !swiping, "a shown gesture always ends");
                fingers_were_many = false;
            }
        }
    }
    assert!(seen.iter().all(|count| *count > 100), "{seen:?}");
}
