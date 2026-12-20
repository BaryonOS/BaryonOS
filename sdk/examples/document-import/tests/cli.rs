#![cfg(feature = "host-cli")]

use std::process::Command;

#[test]
fn refusals_localize_the_loss_warning_and_keep_stdout_empty() {
    let dutch = cfg!(feature = "locale-nl");
    for (args, reason) in [
        (
            &[][..],
            if dutch {
                "verliest opmaak"
            } else {
                "Formatting is lost"
            },
        ),
        (
            &["--plain-text"][..],
            if dutch {
                "import geweigerd"
            } else {
                "Import refused"
            },
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_docx-text"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let message = std::str::from_utf8(&output.stderr).unwrap();
        assert!(
            message.starts_with("docx-text: ") && message.contains(reason),
            "{message}"
        );
    }
}
