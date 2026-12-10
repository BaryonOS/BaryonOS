//! FR-L04: launcher start request for a windowless job (`Launch::Job`).
//! Host evidence only; init's receiver lands with #1009.
use nieuw_os_window_session::apps::{Busy, Jobs, Launch, APP_SLOTS, QSIM_SLOT};

#[test]
fn one_job_at_a_time_and_only_its_own_finish_counts() {
    let mut jobs = Jobs::default();
    assert_eq!(jobs.start("kwantumsimulator"), Ok(()));
    assert_eq!(jobs.start("kwantumsimulator"), Err(Busy));
    assert_eq!(jobs.start("other"), Err(Busy));
    assert!(!jobs.finish("other"));
    assert_eq!(jobs.running(), Some("kwantumsimulator"));
    assert!(jobs.finish("kwantumsimulator"));
    assert_eq!(jobs.running(), None);
    assert!(!jobs.finish("kwantumsimulator"));
    assert_eq!(jobs.start("kwantumsimulator"), Ok(()));
}

#[test]
fn qsim_slot_says_simulatie_everywhere() {
    let Launch::Job { id, started, busy } = QSIM_SLOT.launch else {
        panic!("qsim slot must be a job");
    };
    assert_eq!(id, QSIM_SLOT.id);
    for text in [QSIM_SLOT.label, QSIM_SLOT.row(), started, busy] {
        assert!(text.contains("simulatie"), "{text}");
        assert!(!text.contains("QPU"), "{text}");
    }
    assert_eq!(started, "Kwantumsimulator gestart (simulatie)");
}

#[cfg(not(feature = "qsim-job"))]
#[test]
fn default_images_have_no_job_rows() {
    assert!(APP_SLOTS
        .iter()
        .all(|s| !matches!(s.launch, Launch::Job { .. })));
}

#[cfg(feature = "qsim-job")]
mod with_slot {
    use super::*;
    use nieuw_os_window_session::{
        scene::{sem1, Scene},
        shell::{Command, Page, Shell},
    };
    use ui_core::semantics::{Live, Node, Role};
    use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

    fn press(shell: &mut Shell, key: PhysicalKey) -> Command {
        let e = shell.key(
            KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers::default(),
            },
            1280,
            720,
            1,
        );
        assert!(e.consumed);
        e.command
    }
    fn select_qsim(shell: &mut Shell) {
        let row = APP_SLOTS.iter().position(|s| s.id == QSIM_SLOT.id).unwrap();
        shell.open(Page::Launcher);
        for _ in 0..row {
            press(shell, PhysicalKey::Tab);
        }
    }

    #[test]
    fn start_is_a_request_without_window_or_focus_change() {
        let mut shell = Shell::new(false);
        let hidden = shell.hidden;
        select_qsim(&mut shell);
        assert_eq!(
            press(&mut shell, PhysicalKey::Enter),
            Command::StartJob("kwantumsimulator")
        );
        assert_eq!(shell.page(), Page::Launcher);
        assert_eq!(shell.hidden, hidden);
        assert_eq!(shell.notice(), "Kwantumsimulator gestart (simulatie)");
        // A second start while it runs is refused visibly, never queued.
        assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::None);
        assert_eq!(shell.notice(), "Kwantumsimulator loopt al (simulatie)");
        assert_eq!(shell.jobs().running(), Some("kwantumsimulator"));
        // Only the running job's outcome is shown; then a new start works.
        assert!(!shell.job_finished("other", "x"));
        assert!(shell.job_finished("kwantumsimulator", "Bell-toestand: 00 en 11 (simulatie)"));
        assert_eq!(shell.notice(), "Bell-toestand: 00 en 11 (simulatie)");
        assert_eq!(
            press(&mut shell, PhysicalKey::Enter),
            Command::StartJob("kwantumsimulator")
        );
    }

    #[test]
    fn row_is_a_button_and_the_status_is_polite() {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        select_qsim(&mut scene.shell);
        let row = APP_SLOTS.iter().position(|s| s.id == QSIM_SLOT.id).unwrap();
        {
            let mut out = [Node::default(); sem1::MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut out).unwrap();
            let button = out[..count]
                .iter()
                .find(|n| n.id == sem1::CONTROL + row as u32)
                .unwrap();
            assert_eq!(
                (button.role, button.label),
                (Role::Button, "Kwantumsimulator (simulatie)")
            );
        }
        press(&mut scene.shell, PhysicalKey::Enter);
        let mut out = [Node::default(); sem1::MAX_SHELL_NODES];
        let count = scene.sem1_nodes(&mut out).unwrap();
        let status = out[..count]
            .iter()
            .find(|n| n.role == Role::Status)
            .unwrap();
        assert_eq!(
            (status.label, status.live),
            ("Kwantumsimulator gestart (simulatie)", Live::Polite)
        );
    }
}
