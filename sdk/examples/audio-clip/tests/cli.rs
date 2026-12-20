#![cfg(feature = "host-cli")]

#[test]
fn usage_follows_the_selected_language_on_stderr_only() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_wav-clip"))
        .arg("--unknown")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let prefix = if cfg!(feature = "locale-nl") {
        "Gebruik: wav-clip "
    } else {
        "Usage: wav-clip "
    };
    assert!(output.stderr.starts_with(prefix.as_bytes()));
}
