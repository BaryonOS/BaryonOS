#![cfg(feature = "host-cli")]

use std::process::Command;

#[test]
fn crop_requires_explicit_metadata_and_colour_choices_in_either_locale() {
    let output = Command::new(env!("CARGO_BIN_EXE_image-crop"))
        .args(["--x", "0", "--y", "0", "--width", "1", "--height", "1"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let message = String::from_utf8(output.stderr).unwrap();
    let prefix = if cfg!(feature = "locale-nl") {
        "image-crop: vereist"
    } else {
        "image-crop: required"
    };
    assert!(message.starts_with(prefix), "{message}");
    for option in ["--drop-metadata", "--unmanaged-colour"] {
        assert!(message.contains(option), "{message}");
    }
}
