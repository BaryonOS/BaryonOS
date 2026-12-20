use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=generate.py");
    for path in ["native/events.json", "masters", "native/pcm"] {
        println!("cargo:rerun-if-changed=../../ui/sounds/1.3.0/{path}");
    }
    let status = Command::new("python3")
        .args(["-I", "-B", "generate.py"])
        .status()
        .expect("use Python 3 to validate the sound release");
    assert!(status.success(), "invalid system sound release");
}
