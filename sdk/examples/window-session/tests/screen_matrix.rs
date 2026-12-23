//! Every page of the shell in every theme and size: each text is drawn whole and
//! can be read. Host evidence: no image is built and nobody judges the design.
use byuf_client::wire::{ask, op, Header, TAG};
use nieuw_os_graphics::{probe, text::labels::UI, Rect};
use nieuw_os_window_session::{
    network::{NetworkStatus, State},
    scene::{Scene, MAX_PIXELS},
    settings::{self, Theme},
    shell::{Page, Shell},
};

const SIZES: [(u32, u32, u32); 5] = [
    (800, 500, 1),
    (1280, 720, 1),
    (1920, 1080, 1),
    (1600, 1000, 2),
    (1920, 1080, 2),
];
const PAGES: [Page; 15] = [
    Page::Launcher,
    Page::Lock,
    Page::Users,
    Page::Auth,
    Page::Unlocking,
    Page::Search,
    Page::Session,
    Page::Capability,
    Page::Desktop,
    Page::Welcome,
    Page::Language,
    Page::ProfileName,
    Page::Password,
    Page::Storage,
    Page::Summary,
];

/// Presses the first of `labels` that is on the page.
fn click(scene: &mut Scene, labels: &[&str]) {
    let (w, h, s) = (scene.width, scene.height, scene.scale);
    let controls = scene.shell.controls(w, h, s);
    let found = |label| controls.iter().flatten().find(|c| c.label == label);
    let b = labels
        .iter()
        .find_map(|l| found(*l))
        .expect(labels[0])
        .bounds;
    let p = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    scene.shell.mouse(p, true, true, w, h, s);
    scene.shell.mouse(p, false, false, w, h, s);
}

#[test]
fn every_text_is_whole_and_readable() {
    let backing = vec![0; MAX_PIXELS];
    let mut wrong = std::collections::BTreeMap::<String, Vec<String>>::new();
    for (w, h, s) in SIZES {
        for theme in [Theme::Dark, Theme::Light, Theme::Contrast] {
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            // Only the preview shell opens the setup pages.
            scene.shell = Shell::new(true);
            scene.shell.open(Page::Settings);
            click(&mut scene, &[settings::categories(&UI)[8].0]);
            // A small page has one button that goes to the next theme.
            for next in [UI.light, UI.contrast] {
                if scene.shell.settings().theme() != theme {
                    click(&mut scene, &[next, UI.dark, UI.light]);
                }
            }
            assert_eq!(scene.shell.settings().theme(), theme);
            let mut frame = vec![0; (w * h) as usize];
            let mut look = |scene: &Scene, name: &str| {
                let texts = probe::record(|| {
                    let all = Rect::new(0, 0, w, h);
                    scene.render(all, &mut frame, &backing).unwrap();
                });
                assert!(!texts.is_empty(), "{name} draws no text");
                for t in texts {
                    if t.lost > 0 || t.contrast < 450 {
                        let what = format!(
                            "{name}: {:?} lost {} contrast {}",
                            t.text, t.lost, t.contrast
                        );
                        wrong
                            .entry(what)
                            .or_default()
                            .push(format!("{w}x{h}@{s} {theme:?}"));
                    }
                }
            };
            for (label, _) in settings::categories(&UI) {
                scene.shell.open(Page::Settings);
                click(&mut scene, &[label]);
                look(&scene, label);
            }
            scene.shell.open(Page::Settings);
            click(&mut scene, &[UI.internet]);
            for state in [
                State::Starting,
                State::Stopped,
                State::NoAdapter,
                State::NoCable,
                State::Waiting,
                State::Connected,
            ] {
                // The widest numbers of a connection.
                let widest = NetworkStatus {
                    state,
                    ipv4: u32::MAX,
                    prefix: 32,
                    gateway: u32::MAX,
                    name_server: u32::MAX,
                    minutes: 49_710 * 24 * 60,
                };
                assert!(scene.shell.set_network_status(widest));
                look(&scene, &format!("Network {state:?}"));
            }
            scene.shell.set_network_status(NetworkStatus::default());
            for page in PAGES {
                scene.shell.open(page);
                assert_eq!(scene.shell.page(), page);
                look(&scene, &format!("{page:?}"));
            }
            // Only a message of the project service opens the question.
            scene.shell.connect_projects(77);
            for kind in [ask::RESTORE, ask::RECOVER, ask::EXPORT] {
                let question = Header {
                    op: op::QUESTION,
                    part: kind,
                    total: u32::from(kind) + 1,
                    offset: 1,
                    ..Header::default()
                };
                let message = [&question.encode()[..], &[b'W'; 32]].concat();
                scene.shell.open(Page::Desktop);
                assert!(scene.shell.project_message(77, 0, TAG, &message, true));
                assert_eq!(scene.shell.page(), Page::Question);
                look(&scene, &format!("Question {kind}"));
            }
        }
    }
    for (what, places) in &wrong {
        println!("{what} | {} | {}", places.len(), places[0]);
    }
    assert!(wrong.is_empty(), "{} texts", wrong.len());
}
