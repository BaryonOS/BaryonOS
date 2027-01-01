//! Host tool for B03 (ADR-049): generate labelled signing keys, sign kernel
//! images into `BOSMAN01` manifests, pack a `BOSSLOT2` slot store and verify
//! bundles. Every byte comes from `update-core`, so what this tool writes is
//! exactly what the UEFI loader and the ring-3 update service check. Keys
//! under `tools/update-keys/TEST-*` are test anchors for the gate; release
//! signing is a separate offline procedure and never runs in CI.
#![forbid(unsafe_code)]
use std::{
    collections::BTreeMap,
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use update_core::enroll::{Enrollment, EK_NAME_LEN};
use update_core::{
    image_sector, manifest_for, manifest_sector, recovery_image_sector, recovery_manifest_sector,
    verify_image, verify_role, Header, Manifest, SigningKeys, TrustAnchors, ED25519_PUBLIC,
    HEADER_COPY_SECTOR, HEADER_SECTOR, INBOX_IMAGE, INBOX_MANIFEST, MANIFEST_LEN, MAX_IMAGE_LEN,
    MLDSA65_PUBLIC, RECOVERY_INBOX_IMAGE, RECOVERY_INBOX_MANIFEST, SECTOR, STORE_SECTORS,
    TARGET_INSTALLER, TARGET_KERNEL, TARGET_MEDIUM, TARGET_RECOVERY,
};

type Options = BTreeMap<String, String>;

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("update-tool: {error}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "usage:
  update-tool keygen --dir DIR --label LABEL
  update-tool sign --keys DIR --label LABEL --image FILE --version N [--min-version M]
       [--role release|recovery|installer|medium] --out FILE
  update-tool verify --keys DIR --label LABEL --manifest FILE [--image FILE]
       [--role release|recovery|installer|medium]
  update-tool verify-pinned --manifest FILE [--image FILE] [--role release|recovery|installer|medium]
  update-tool pack --out FILE --active A|B [--generation N]
       [--slot-a-manifest FILE --slot-a-image FILE] [--slot-b-manifest FILE --slot-b-image FILE]
       [--inbox-manifest FILE --inbox-image FILE]
       [--recovery-inbox-manifest FILE --recovery-inbox-image FILE]
       [--recovery-0-manifest FILE --recovery-0-image FILE]
       [--recovery-1-manifest FILE --recovery-1-image FILE]
  update-tool header --active A|B [--generation N]
  update-tool inspect --manifest FILE
  update-tool policy-test --keys DIR --signers LABEL[:revoked],... --version N
       [--min-image M] [--predecessor POLICY] --out FILE
  update-tool binding-test --keys DIR --label LABEL --policy POLICY --manifest FILE --out FILE
  update-tool enroll --keys DIR --label LABEL --ek-name HEX --serial N --min-floor N --out FILE";

fn run(args: Vec<String>) -> Result<(), String> {
    let Some(command) = args.first() else {
        return Err(USAGE.to_string());
    };
    let options = parse(&args[1..])?;
    match command.as_str() {
        "keygen" => keygen(&options),
        "sign" => sign(&options),
        "verify" => verify(&options),
        "verify-pinned" => verify_pinned(&options),
        "pack" => pack(&options),
        "header" => header(&options),
        "inspect" => inspect(&options),
        "policy-test" => policy_test(&options),
        "binding-test" => binding_test(&options),
        "enroll" => enroll(&options),
        other => Err(format!("unknown command {other}\n{USAGE}")),
    }
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::new();
    let mut index = 0;
    while index < args.len() {
        let key = args[index]
            .strip_prefix("--")
            .ok_or_else(|| format!("expected --option, found {}", args[index]))?;
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("--{key} needs a value"))?;
        if options.insert(key.to_string(), value.clone()).is_some() {
            return Err(format!("--{key} given twice"));
        }
        index += 2;
    }
    Ok(options)
}

fn required<'a>(options: &'a Options, key: &str) -> Result<&'a str, String> {
    options
        .get(key)
        .map(String::as_str)
        .ok_or_else(|| format!("missing --{key}\n{USAGE}"))
}

fn number(options: &Options, key: &str, default: Option<u64>) -> Result<u64, String> {
    match (options.get(key), default) {
        (Some(text), _) => text
            .parse::<u64>()
            .map_err(|_| format!("--{key} must be a decimal number")),
        (None, Some(value)) => Ok(value),
        (None, None) => Err(format!("missing --{key}")),
    }
}

fn slot(options: &Options) -> Result<u8, String> {
    match required(options, "active")? {
        "A" | "a" | "0" => Ok(0),
        "B" | "b" | "1" => Ok(1),
        other => Err(format!("--active must be A or B, found {other}")),
    }
}

fn role(options: &Options) -> Result<u32, String> {
    match options.get("role").map(String::as_str) {
        None | Some("release") => Ok(TARGET_KERNEL),
        Some("recovery") => Ok(TARGET_RECOVERY),
        Some("installer") => Ok(TARGET_INSTALLER),
        Some("medium") => Ok(TARGET_MEDIUM),
        Some(other) => Err(format!(
            "--role must be release, recovery, installer or medium, found {other}"
        )),
    }
}

fn read_exact(path: &Path, length: usize) -> Result<Vec<u8>, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() != length {
        return Err(format!(
            "{}: expected {length} bytes, found {}",
            path.display(),
            bytes.len()
        ));
    }
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn write_new(path: &Path, bytes: &[u8], private: bool) -> Result<(), String> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    if private {
        // Restrict access at creation, before any seed bytes are written.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(not(unix))]
        return Err("private key creation requires Unix file permissions".to_string());
    }
    // Atomic refusal also covers dangling symlinks and entries created after
    // keygen's early collision check. Directory ancestors must be trusted.
    options
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn key_paths(dir: &Path, label: &str) -> [PathBuf; 5] {
    [
        dir.join(format!("{label}-ed25519.seed")),
        dir.join(format!("{label}-mldsa65.seed")),
        dir.join(format!("{label}-ed25519.pub")),
        dir.join(format!("{label}-mldsa65.pub")),
        dir.join(format!("{label}-anchors.json")),
    ]
}

fn keygen(options: &Options) -> Result<(), String> {
    let dir = PathBuf::from(required(options, "dir")?);
    let label = required(options, "label")?;
    if label.is_empty() || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("--label must be ASCII letters, digits or dashes".to_string());
    }
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let paths = key_paths(&dir, label);
    if let Some(existing) = paths.iter().find(|p| p.exists()) {
        return Err(format!(
            "{} exists; choose another label",
            existing.display()
        ));
    }
    let mut seeds = [0u8; 64];
    fs::File::open("/dev/urandom")
        .and_then(|mut source| source.read_exact(&mut seeds))
        .map_err(|e| format!("reading /dev/urandom: {e}"))?;
    let (ed_seed, pq_seed): (&[u8; 32], &[u8; 32]) = (
        seeds[..32].try_into().unwrap(),
        seeds[32..].try_into().unwrap(),
    );
    let keys = SigningKeys::from_seeds(ed_seed, pq_seed);
    let anchors = keys.anchors();
    write_new(&paths[0], ed_seed, true)?;
    write_new(&paths[1], pq_seed, true)?;
    write_new(&paths[2], &anchors.ed25519, false)?;
    write_new(&paths[3], &anchors.mldsa65, false)?;
    let json = format!(
        "{{\n  \"label\": \"{label}\",\n  \"purpose\": \"{purpose}\",\n  \"ed25519_public\": \"{ed}\",\n  \"ed25519_key_id\": \"{edid}\",\n  \"mldsa65_public_sha256\": \"{pqhash}\",\n  \"mldsa_key_id\": \"{pqid}\"\n}}\n",
        purpose = if label.starts_with("TEST") {
            "test anchors for the B03 gate; never a release key"
        } else {
            "signing anchors"
        },
        ed = hex(&anchors.ed25519),
        edid = hex(&anchors.ed25519_key_id()),
        pqhash = hex(&update_core::sha256(&anchors.mldsa65)),
        pqid = hex(&anchors.mldsa_key_id()),
    );
    write_new(&paths[4], json.as_bytes(), false)?;
    println!("generated {label} keys in {}", dir.display());
    Ok(())
}

fn load_keys(options: &Options) -> Result<SigningKeys, String> {
    let dir = PathBuf::from(required(options, "keys")?);
    let label = required(options, "label")?;
    let paths = key_paths(&dir, label);
    let ed = read_exact(&paths[0], 32)?;
    let pq = read_exact(&paths[1], 32)?;
    let keys = SigningKeys::from_seeds(
        ed.as_slice().try_into().unwrap(),
        pq.as_slice().try_into().unwrap(),
    );
    // The published anchors must be the ones these seeds derive.
    let anchors = keys.anchors();
    if read_exact(&paths[2], ED25519_PUBLIC)? != anchors.ed25519
        || read_exact(&paths[3], MLDSA65_PUBLIC)? != anchors.mldsa65
    {
        return Err(format!("{label}: public anchors do not match the seeds"));
    }
    Ok(keys)
}

fn load_anchors(options: &Options) -> Result<TrustAnchors, String> {
    let dir = PathBuf::from(required(options, "keys")?);
    let label = required(options, "label")?;
    let paths = key_paths(&dir, label);
    let mut anchors = TrustAnchors {
        ed25519: [0; ED25519_PUBLIC],
        mldsa65: [0; MLDSA65_PUBLIC],
    };
    anchors
        .ed25519
        .copy_from_slice(&read_exact(&paths[2], ED25519_PUBLIC)?);
    anchors
        .mldsa65
        .copy_from_slice(&read_exact(&paths[3], MLDSA65_PUBLIC)?);
    Ok(anchors)
}

fn sign(options: &Options) -> Result<(), String> {
    let keys = load_keys(options)?;
    let image_path = PathBuf::from(required(options, "image")?);
    let image = fs::read(&image_path).map_err(|e| format!("{}: {e}", image_path.display()))?;
    let version = number(options, "version", None)?;
    let min_version = number(options, "min-version", Some(0))?;
    let anchors = keys.anchors();
    let mut manifest = manifest_for(&image, version, min_version, &anchors).map_err(|r| {
        format!(
            "manifest rejected: {r:?} (image {} bytes, max {MAX_IMAGE_LEN})",
            image.len()
        )
    })?;
    manifest.target = role(options)?;
    let bytes = keys
        .sign(&manifest)
        .map_err(|r| format!("signing failed: {r:?}"))?;
    // Self-check with the verifier path the loader uses.
    verify_role(&bytes, &anchors, manifest.target)
        .map_err(|r| format!("self-check failed: {r:?}"))?;
    verify_image(&manifest, &image).map_err(|r| format!("self-check failed: {r:?}"))?;
    let out = PathBuf::from(required(options, "out")?);
    fs::write(&out, bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "signed {} as version {version} (min {min_version}, {} bytes, sha256 {}) -> {}",
        image_path.display(),
        image.len(),
        hex(&manifest.image_sha256),
        out.display()
    );
    Ok(())
}

/// Sign an `ENROLL` record for the TPM whose EK has this Name (50 bytes, hex).
fn enroll(options: &Options) -> Result<(), String> {
    let text = required(options, "ek-name")?;
    let mut ek_name = [0; EK_NAME_LEN];
    if text.len() != 2 * EK_NAME_LEN || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("--ek-name takes {} hex digits", 2 * EK_NAME_LEN));
    }
    for (byte, at) in ek_name.iter_mut().zip((0..).step_by(2)) {
        *byte = u8::from_str_radix(&text[at..at + 2], 16).map_err(|e| e.to_string())?;
    }
    let record = Enrollment {
        serial: u32::try_from(number(options, "serial", None)?).map_err(|e| e.to_string())?,
        min_floor: number(options, "min-floor", None)?,
        ek_name,
        ed25519_key_id: [0; 8],
        mldsa_key_id: [0; 8],
    };
    let file = load_keys(options)?
        .sign_enrollment(record)
        .map_err(|r| format!("enrollment rejected: {r:?}"))?;
    let out = PathBuf::from(required(options, "out")?);
    fs::write(&out, file).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("enrolled serial {} -> {}", record.serial, out.display());
    Ok(())
}

fn verify(options: &Options) -> Result<(), String> {
    let anchors = load_anchors(options)?;
    let manifest_path = PathBuf::from(required(options, "manifest")?);
    let bytes = read_exact(&manifest_path, MANIFEST_LEN)?;
    let manifest = verify_role(
        bytes.as_slice().try_into().unwrap(),
        &anchors,
        role(options)?,
    )
    .map_err(|r| format!("REJECTED:{}", reject_name(r)))?;
    verify_bundle(options, manifest)
}

fn verify_pinned(options: &Options) -> Result<(), String> {
    let path = PathBuf::from(required(options, "manifest")?);
    let bytes = read_exact(&path, MANIFEST_LEN)?;
    let bytes = bytes.as_slice().try_into().unwrap();
    let manifest = match role(options)? {
        TARGET_RECOVERY => update_core::test_policy::verify_recovery(bytes),
        TARGET_INSTALLER => update_core::test_policy::verify_installer(bytes),
        TARGET_MEDIUM => update_core::test_policy::verify_medium(bytes),
        _ => update_core::test_policy::verify_manifest(bytes),
    }
    .map_err(|r| format!("REJECTED:{}", reject_name(r)))?;
    verify_bundle(options, manifest)
}

fn verify_bundle(options: &Options, manifest: Manifest) -> Result<(), String> {
    if let Some(image_path) = options.get("image") {
        let image = fs::read(image_path).map_err(|e| format!("{image_path}: {e}"))?;
        verify_image(&manifest, &image).map_err(|r| format!("REJECTED:{}", reject_name(r)))?;
    }
    println!(
        "OK version={} min_version={} image_length={}",
        manifest.version, manifest.min_version, manifest.image_length
    );
    Ok(())
}

pub fn reject_name(reject: update_core::Reject) -> &'static str {
    use update_core::Reject::*;
    match reject {
        Format => "FORMAT",
        UnknownKey => "UNKNOWN_KEY",
        Signature => "SIGNATURE",
        Digest => "DIGEST",
        Downgrade => "DOWNGRADE",
        Read => "READ",
        KeyRevoked => "KEY_REVOKED",
        KeyExpired => "KEY_EXPIRED",
        KeyNotYetValid => "KEY_NOT_YET_VALID",
        KeyPolicy => "KEY_POLICY",
    }
}

fn place(store: &mut [u8], sector: u32, bytes: &[u8]) {
    let start = sector as usize * SECTOR;
    store[start..start + bytes.len()].copy_from_slice(bytes);
}

fn pack(options: &Options) -> Result<(), String> {
    let header = Header {
        active: slot(options)?,
        generation: number(options, "generation", Some(1))?,
    };
    let mut store = vec![0u8; STORE_SECTORS as usize * SECTOR];
    place(&mut store, HEADER_SECTOR, &header.encode());
    place(&mut store, HEADER_COPY_SECTOR, &header.encode());
    for (name, manifest_at, image_at, target) in [
        ("slot-a", manifest_sector(0), image_sector(0), TARGET_KERNEL),
        ("slot-b", manifest_sector(1), image_sector(1), TARGET_KERNEL),
        ("inbox", INBOX_MANIFEST, INBOX_IMAGE, TARGET_KERNEL),
        (
            "recovery-inbox",
            RECOVERY_INBOX_MANIFEST,
            RECOVERY_INBOX_IMAGE,
            TARGET_RECOVERY,
        ),
        (
            "recovery-0",
            recovery_manifest_sector(0),
            recovery_image_sector(0),
            TARGET_RECOVERY,
        ),
        (
            "recovery-1",
            recovery_manifest_sector(1),
            recovery_image_sector(1),
            TARGET_RECOVERY,
        ),
    ] {
        let manifest_path = options.get(&format!("{name}-manifest"));
        let image_path = options.get(&format!("{name}-image"));
        match (manifest_path, image_path) {
            (None, None) => continue,
            (Some(manifest_path), Some(image_path)) => {
                let manifest_bytes = read_exact(Path::new(manifest_path), MANIFEST_LEN)?;
                let manifest =
                    Manifest::decode_role(manifest_bytes.as_slice().try_into().unwrap(), target)
                        .map_err(|r| format!("{name}: manifest {}", reject_name(r)))?;
                let image = fs::read(image_path).map_err(|e| format!("{image_path}: {e}"))?;
                verify_image(&manifest, &image)
                    .map_err(|r| format!("{name}: image {}", reject_name(r)))?;
                place(&mut store, manifest_at, &manifest_bytes);
                place(&mut store, image_at, &image);
            }
            _ => return Err(format!("--{name}-manifest and --{name}-image go together")),
        }
    }
    let out = PathBuf::from(required(options, "out")?);
    fs::write(&out, &store).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "packed {} sectors (active {}, generation {}) -> {}",
        STORE_SECTORS,
        if header.active == 0 { "A" } else { "B" },
        header.generation,
        out.display()
    );
    Ok(())
}

fn header(options: &Options) -> Result<(), String> {
    let header = Header {
        active: slot(options)?,
        generation: number(options, "generation", Some(1))?,
    };
    println!("{}", hex(&header.encode()));
    Ok(())
}

fn inspect(options: &Options) -> Result<(), String> {
    let path = PathBuf::from(required(options, "manifest")?);
    let bytes = read_exact(&path, MANIFEST_LEN)?;
    let manifest = Manifest::decode(bytes.as_slice().try_into().unwrap())
        .map_err(|r| format!("REJECTED:{}", reject_name(r)))?;
    println!(
        "target={} image_length={} version={} min_version={} image_sha256={} ed25519_key_id={} mldsa_key_id={}",
        manifest.target,
        manifest.image_length,
        manifest.version,
        manifest.min_version,
        hex(&manifest.image_sha256),
        hex(&manifest.ed25519_key_id),
        hex(&manifest.mldsa_key_id)
    );
    Ok(())
}

/// B04: a policy envelope signed by the public synthetic TEST root that the
/// `policy-ingress-test` loader pins. Every signer window is [1, u64::MAX].
fn policy_test(options: &Options) -> Result<(), String> {
    use update_core::policy::Signer;
    use update_core::policy_envelope::{fixtures, verify_policy, MAX_POLICY_ENVELOPE_LEN};
    let dir = required(options, "keys")?;
    let mut signers = Vec::new();
    for item in required(options, "signers")?.split(',') {
        let (label, revoked) = match item.strip_suffix(":revoked") {
            Some(label) => (label, true),
            None => (item, false),
        };
        let keys = load_keys(&Options::from([
            ("keys".to_string(), dir.to_string()),
            ("label".to_string(), label.to_string()),
        ]))?;
        signers.push(Signer {
            anchors: keys.anchors(),
            first_version: 1,
            last_version: u64::MAX,
            revoked,
        });
    }
    // The envelope requires a strictly ascending table of complete pairs.
    signers.sort_by(|a, b| {
        (a.anchors.ed25519, a.anchors.mldsa65).cmp(&(b.anchors.ed25519, b.anchors.mldsa65))
    });
    let version = number(options, "version", None)?;
    let min_image = number(options, "min-image", Some(1))?;
    let root = fixtures::test_root();
    // The predecessor is named by its authenticated body digest, never by a raw value.
    let predecessor = match options.get("predecessor") {
        Some(path) => verified_policy_digest(Path::new(path))?,
        None => [0; 32],
    };
    let mut bytes = vec![0u8; MAX_POLICY_ENVELOPE_LEN];
    let length = fixtures::encode_policy(
        version,
        min_image,
        &predecessor,
        &signers,
        &root,
        &mut bytes,
    )
    .map_err(|r| format!("policy rejected: {r:?}"))?;
    bytes.truncate(length);
    verify_policy(&bytes, &root.anchors()).map_err(|r| format!("self-check failed: {r:?}"))?;
    let out = PathBuf::from(required(options, "out")?);
    fs::write(&out, &bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "policy version {version} ({} signers, {length} bytes) -> {}",
        signers.len(),
        out.display()
    );
    Ok(())
}

/// Body digest of a policy envelope authenticated by the B04 TEST root.
fn verified_policy_digest(path: &Path) -> Result<[u8; 32], String> {
    use update_core::policy_envelope::{fixtures, verify_policy};
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let policy = verify_policy(&bytes, &fixtures::test_root().anchors())
        .map_err(|r| format!("{}: policy rejected: {r:?}", path.display()))?;
    Ok(policy.digest())
}

/// B04: bind one signed manifest to one TEST policy with the manifest's own
/// release pair (`policy_envelope::fixtures::sign_binding`).
fn binding_test(options: &Options) -> Result<(), String> {
    use update_core::policy_envelope::fixtures;
    let keys = load_keys(options)?;
    let digest = verified_policy_digest(Path::new(required(options, "policy")?))?;
    let manifest: [u8; MANIFEST_LEN] =
        read_exact(Path::new(required(options, "manifest")?), MANIFEST_LEN)?
            .try_into()
            .unwrap();
    let binding = fixtures::sign_binding(&digest, &manifest, &keys)
        .map_err(|r| format!("binding rejected: {r:?}"))?;
    let out = PathBuf::from(required(options, "out")?);
    fs::write(&out, binding).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("binding ({} bytes) -> {}", binding.len(), out.display());
    Ok(())
}
