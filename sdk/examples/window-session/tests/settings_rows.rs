//! Every row of Settings changes something. One of them changes the language, which all tests
//! of a process share, so this test has a file of its own.
use nieuw_os_window_session::{
    settings,
    shell::{Command, Page, Shell},
};

const D: (u32, u32, u32) = (1280, 720, 1);

fn labels(shell: &Shell) -> Vec<String> {
    let controls = shell.controls(D.0, D.1, D.2);
    controls.iter().flatten().map(|c| c.label.into()).collect()
}
fn click(shell: &mut Shell, row: usize) -> Command {
    let b = shell.controls(D.0, D.1, D.2).into_iter().flatten().nth(row);
    let b = b.unwrap().bounds;
    let p = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    shell.mouse(p, true, true, D.0, D.1, D.2);
    shell.mouse(p, false, false, D.0, D.1, D.2).command
}

/// A row that only answers with a message is not a setting.
#[test]
fn every_row_of_settings_does_something() {
    let mut rows = 0;
    // The last page is About.
    for page in 0..=settings::CATEGORIES {
        let open = || {
            let mut shell = Shell::new(false);
            shell.open(Page::Settings);
            click(&mut shell, 1 + page);
            shell
        };
        for row in 2 + settings::CATEGORIES..labels(&open()).len() - 1 {
            let mut shell = open();
            let before = labels(&shell);
            let command = click(&mut shell, row);
            assert!(
                command != Command::None
                    || shell.page() != Page::Settings
                    || labels(&shell) != before,
                "{} on page {page}",
                before[row]
            );
            rows += 1;
        }
    }
    assert!(rows > 10, "{rows}");
}
