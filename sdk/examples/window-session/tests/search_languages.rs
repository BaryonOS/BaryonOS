//! Search results in every language. The language belongs to the whole process, so this
//! file holds one test. Host evidence only.
use nieuw_os_graphics::{probe, Rect};
use nieuw_os_settings_core::{Settings, Theme};
use nieuw_os_settings_volume_example::{encode, proto};
use nieuw_os_window_session::{
    scene::{Scene, MAX_PIXELS},
    shell::Page,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey, PhysicalKey::*};

#[test]
fn every_setting_stays_in_its_row_at_double_text_size() {
    let backing = vec![0; MAX_PIXELS];
    let mut scenes = [(800, 500, 1), (1600, 1000, 2)].map(|(w, h, s)| {
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        let shell = &mut scene.shell;
        shell.connect_settings(31, 1, 100, 0);
        let mut reply = shell.take_settings_request().unwrap();
        let value = encode(Settings::new(Theme::Dark, 200, false).unwrap());
        reply[6..8].copy_from_slice(&(proto::OP_GET | proto::REPLY).to_le_bytes());
        reply[24..32].copy_from_slice(&proto::COMMITTED.to_le_bytes());
        reply[32..40].copy_from_slice(&value.to_le_bytes());
        assert!(shell.settings_reply(31, 0, proto::TAG, &reply));
        scene
    });
    let queries: [&[PhysicalKey]; 5] = [
        &[L, O, C, K, Space, S, C, R, E, E, N],
        &[S, U, M, M, E, R],
        &[S, C, R, E, E, N, Space, O, F, F],
        &[S, T, I, C, K, Y],
        &[C, U, R, S, O, R],
    ];
    let mut wrong = Vec::new();
    let mut seen = 0;
    probe::in_every_language(|tag| {
        for scene in &mut scenes {
            let (w, h, s) = (scene.width, scene.height, scene.scale);
            for query in queries {
                scene.shell.open(Page::Search);
                for &key in query {
                    let event = KeyboardEvent {
                        key,
                        action: KeyAction::Press,
                        modifiers: KeyboardModifiers::default(),
                    };
                    scene.shell.key(event, w, h, s);
                    let action = KeyAction::Release;
                    scene.shell.key(KeyboardEvent { action, ..event }, w, h, s);
                }
                let mut frame = vec![0; (w * h) as usize];
                let texts = probe::record(|| {
                    let all = Rect::new(0, 0, w, h);
                    scene.render(all, &mut frame, &backing).unwrap();
                });
                for row in scene.shell.controls(w, h, s).iter().flatten().skip(1) {
                    seen += 1;
                    let mut inside: Vec<_> = texts
                        .iter()
                        .filter(|t| t.ink.intersects(row.bounds))
                        .collect();
                    inside.sort_by_key(|t| t.ink.x);
                    let end = |r: Rect| r.x + r.width as i32;
                    if inside.windows(2).any(|t| end(t[0].ink) > t[1].ink.x)
                        || inside.iter().any(|t| end(t.ink) > end(row.bounds))
                    {
                        wrong.push(format!("{tag} {w}@{s} {:?}", row.label));
                    }
                }
            }
        }
    });
    assert!(seen > 24 * 2 * 5);
    assert!(wrong.is_empty(), "{wrong:#?}");
}
