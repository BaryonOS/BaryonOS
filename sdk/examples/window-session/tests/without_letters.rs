//! The desktop without good letters in the language file: it goes on in English with its
//! emergency set, and every page stays readable. This holds for the whole program, so this
//! file has one test.
use nieuw_os_graphics::{
    probe,
    text::labels::{languages, open_languages, set_language, UI},
    Rect,
};
use nieuw_os_window_session::{
    places::drawn,
    scene::{Scene, MAX_PIXELS},
    shell::Page,
};

fn language_file() -> Vec<u8> {
    let out = std::env::temp_dir().join(format!("without-{}.bnlr", std::process::id()));
    let tool = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/language_resource.py"
    );
    let packed = std::process::Command::new("python3")
        .args(["-B", tool])
        .arg(&out)
        .status();
    assert!(packed.unwrap().success());
    let file = std::fs::read(&out).unwrap();
    std::fs::remove_file(out).unwrap();
    file
}

#[test]
fn every_page_stays_readable_with_the_emergency_letters() {
    probe::without_letters();
    let good = language_file();
    let part = b"BNLS";
    let sets: Vec<_> = (0..good.len() - 4)
        .filter(|&at| good[at..at + 4] == *part)
        .collect();
    let latin = sets
        .into_iter()
        .find(|at| good[at + 20..].starts_with(b"latin\0"));
    // A damaged table, and one damaged letter of `latin`.
    for at in [20, latin.unwrap() + 200_000] {
        let mut file = good.clone();
        file[at] ^= 1;
        assert!(open_languages(file.leak()).is_err(), "{at}");
        assert_eq!(languages().collect::<Vec<_>>(), ["en"]);
        for tag in ["nl", "de", "bg"] {
            assert!(!set_language(Some(tag)));
            assert_eq!(UI.language_tag(), "en");
        }
    }
    let backing = vec![0; MAX_PIXELS];
    for (w, h, scale) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)] {
        let mut frame = vec![0; (w * h) as usize];
        let mut check = |scene: &Scene, what: &str| {
            let texts = probe::record(|| {
                let all = Rect::new(0, 0, w, h);
                scene.render(all, &mut frame, &backing).unwrap();
            });
            let bad = probe::faults(&texts);
            assert!(bad.is_empty(), "{what} {w}x{h}@{scale}: {bad:?}");
        };
        let mut scene = Scene::new(w, h, scale, [1, 2]).unwrap();
        for page in [
            Page::Lock,
            Page::Users,
            Page::Auth,
            Page::Desktop,
            Page::Launcher,
            Page::Search,
            Page::Settings,
            Page::Place,
            Page::Time,
        ] {
            scene.shell.open(page);
            check(&scene, &format!("{page:?}"));
        }
        // A name of a place loses only its accents.
        assert_eq!(
            "Chișinău".chars().map(drawn).collect::<String>(),
            "Chisinau"
        );
        let mut scene = Scene::new(w, h, scale, [1, 2]).unwrap();
        scene.shell.hold();
        scene.shell.connect_installer(w, h, scale);
        check(&scene, "installer");
    }
}
