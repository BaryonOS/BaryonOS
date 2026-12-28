//! Every text of the window is whole and readable, in every language, size and theme.
use nieuw_os_diagnostics_help::{
    help::TOPICS, severity_label, subsystem_label, App, Entry, Severity, Subsystem,
};
use nieuw_os_graphics::probe;
use nieuw_os_input_core::Event;
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use std::collections::BTreeSet;
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

/// Display and text size.
const SCALES: [(u16, u16); 5] = [(1, 100), (2, 100), (1, 125), (1, 150), (2, 150)];

fn press(app: &mut App, key: PhysicalKey) {
    app.input(Event::Key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    }))
    .unwrap();
}

#[test]
fn every_text_is_whole_and_readable() {
    use Severity::*;
    use Subsystem::*;
    let areas = [
        Kernel, Process, Capability, Storage, Network, Runtime, Security, Update,
    ];
    let page: Vec<Entry> = areas
        .into_iter()
        .zip([Debug, Info, Warning, Error, Critical].into_iter().cycle())
        .enumerate()
        .map(|(at, (subsystem, severity))| Entry {
            sequence: at as u64 + 990,
            severity,
            subsystem,
            redacted: at % 2 == 0,
        })
        .collect();
    let mut wrong = BTreeSet::new();
    probe::in_every_language(|tag| {
        // Language is process-wide. Join every worker before changing it.
        // Each worker owns its apps and the probe records per thread.
        let mut cases: Vec<_> = SCALES
            .into_iter()
            .filter(|&(scale, percent)| {
                percent == 100 || (scale, percent) == (1, 150) || ["en", "de"].contains(&tag)
            })
            .flat_map(|s| [(s, 260), (s, 183)])
            .collect();
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4);
        let check = |((scale, percent), high): ((u16, u16), u16)| {
            let mut wrong = BTreeSet::new();
            let grown = |length: u16| (length * scale * (percent / 25)).div_ceil(4);
            let (width, height) = (grown(320), grown(high));
            let geometry = Geometry {
                width: width.into(),
                height: height.into(),
                assigned: Rectangle {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
                epoch: 1,
            };
            // The colours do not depend on the language.
            for (high_contrast, light) in
                [(false, false), (false, true), (true, false), (true, true)]
                    .into_iter()
                    .take(if tag == "en" { 4 } else { 1 })
            {
                let new = || {
                    let mut app = App::new_with_abi(geometry, scale.into(), Some((1, 60))).unwrap();
                    app.input_with_theme(Event::Appearance { high_contrast }, light)
                        .unwrap();

                    app.set_text_percent(percent).unwrap();
                    app
                };
                // From the first line to the last, a page at a time.
                let mut look = |name: &str, app: &mut App| {
                    for down in 0..99 {
                        let drawn = probe::record(|| {
                            for index in 0..geometry.tiles() {
                                app.render_tile(index, &mut [0; 256]).unwrap();
                            }
                        });
                        let mut faults = probe::faults(&drawn);
                        faults.extend(probe::overlaps(&drawn));
                        for text in faults {
                            wrong.insert(format!(
                                "{tag} {high}@{scale}x{percent} {high_contrast} {light} {name} {down}: {text}"

                            ));
                        }
                        // The lines of a topic break by width, so its first and last page
                        // are enough in the other languages.
                        let ends = tag != "en" && name.starts_with("topic ");
                        let shown = app.generation();
                        press(
                            app,
                            if ends {
                                PhysicalKey::End
                            } else {
                                PhysicalKey::PageDown
                            },
                        );
                        if app.generation() == shown {
                            return;
                        }
                    }
                    panic!("{name} does not end");
                };
                look("topics", &mut new());
                for topic in 0..TOPICS.len() {
                    let mut app = new();
                    for _ in 0..topic {
                        press(&mut app, PhysicalKey::Down);
                    }
                    press(&mut app, PhysicalKey::Enter);
                    assert!(app.semantics().open);
                    look(&format!("topic {topic}"), &mut app);
                }
                for source in ["none", "denied", "empty", "page", "overwritten"] {
                    let mut app = new();
                    match source {
                        "none" => {}
                        "denied" => app.deny().unwrap(),
                        "empty" => app.load(&[], false).unwrap(),
                        _ => app.load(&page, source == "overwritten").unwrap(),
                    }
                    press(&mut app, PhysicalKey::Tab);
                    look(source, &mut app);
                    // A word without room is left out, not cut off.
                    if source == "page" {
                        press(&mut app, PhysicalKey::Home);
                        let texts = probe::record(|| {
                            for index in 0..geometry.tiles() {
                                app.render_tile(index, &mut [0; 256]).unwrap();
                            }
                        });
                        // The lowest window shows one line at a time.
                        for entry in &page[..if high == 260 { 2 } else { 1 }] {
                            for word in [
                                &*entry.sequence.to_string(),
                                severity_label(entry.severity),
                                subsystem_label(entry.subsystem),
                            ] {
                                assert!(texts.iter().any(|t| t.text == word), "{tag}: {word}");
                            }
                        }
                    }
                }
                let mut app = new();
                press(&mut app, PhysicalKey::Tab);
                press(&mut app, PhysicalKey::Tab);
                look("system", &mut app);
            }
            wrong
        };
        // Start larger frames first, then take the next case as workers finish.
        cases.sort_by_key(|&((scale, percent), high)| {
            std::cmp::Reverse(u32::from(scale * percent).pow(2) * u32::from(high))
        });
        let pending = std::sync::Mutex::new(cases.into_iter());
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for _ in 0..workers {
                handles.push(scope.spawn(|| {
                    std::iter::from_fn(|| pending.lock().unwrap().next())
                        .flat_map(check)
                        .collect::<BTreeSet<_>>()
                }));
            }
            for handle in handles {
                wrong.extend(handle.join().unwrap());
            }
        });
    });
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}
