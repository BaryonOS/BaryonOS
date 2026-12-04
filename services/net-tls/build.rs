use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var_os("CARGO_FEATURE_B1_PROVIDER").is_none()
        || env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("x86_64")
        || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("none")
    {
        return;
    }

    // Cargo joins multiple values into one string. Require one exact
    // value because Dalek may select SIMD for an unrecognized combination.
    for (flag, required) in [
        ("CURVE25519_DALEK_BACKEND", "serial"),
        ("SHA2_BACKEND", "soft"),
        ("AES_BACKEND", "soft"),
        ("POLYVAL_BACKEND", "soft"),
    ] {
        assert!(
            env::var(format!("CARGO_CFG_{flag}")).as_deref() == Ok(required),
            "bare-metal B1 requires {flag}={required}. Use services/net-tls/.cargo/config.toml"
        );
    }
}
