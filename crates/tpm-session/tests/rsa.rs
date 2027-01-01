//! What becomes of an RSA-2048 endorsement key in a TPM without P-384: where it is kept, what
//! is never removed, and which key is refused. The TPM here only knows the few commands for
//! that; `examples/exchange.rs` and `services/auth/examples/sign_in_swtpm.rs` use the key in
//! sessions with swtpm.
use nieuw_os_tpm_crb::codec::{EkKind, EkPublic, MAX_RESPONSE};
use tpm_session::{ek_kind, ek_name, enrol, identify, takes_minutes, EkName, Error, ENTROPY};

const COMMON: u32 = 0x8101_0001;
const OWN: u32 = 0x8101_b320;
/// Any object that is no endorsement key.
const FOREIGN: &[u8] = &[0; 90];

/// The public area with one of the moduli of `rsa.txt`.
fn area(line: usize) -> Vec<u8> {
    let hex = |text: &str| -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
            .collect()
    };
    let head = "0001000b000300b20020837197674484b3f81a90cc8d46a5d724fd52d76e06520b64\
                f2a1da1b331469aa00060080004300100800000000000100";
    let modulus = include_str!("rsa.txt").lines().nth(line).unwrap();
    [hex(head), hex(modulus)].concat()
}
fn name(area: &[u8]) -> EkName {
    ek_name(&EkPublic::new(area).unwrap())
}

struct Tpm {
    /// What it makes from the template.
    makes: Vec<u8>,
    p384: u32,
    /// What it makes from the template of P-384 with SHA-256.
    sha256: Option<Vec<u8>>,
    places: Vec<(u32, Vec<u8>)>,
    codes: Vec<u32>,
    /// How often the screen has to ask for patience.
    patience: usize,
}
impl Tpm {
    fn new(places: &[(u32, &[u8])]) -> Self {
        Self {
            makes: area(0),
            p384: 0x2e6, // TPM_RC_CURVE for the template
            sha256: None,
            places: places
                .iter()
                .map(|(at, area)| (*at, area.to_vec()))
                .collect(),
            codes: Vec::new(),
            patience: 0,
        }
    }
    fn submit(&mut self, command: &[u8], out: &mut [u8; MAX_RESPONSE]) -> Result<usize, ()> {
        let number = |at: usize| u32::from_be_bytes(command[at..at + 4].try_into().unwrap());
        let sized = |b: &[u8]| [&(b.len() as u16).to_be_bytes()[..], b].concat();
        let code = number(6);
        self.codes.push(code);
        self.patience += usize::from(takes_minutes(command));
        let (tag, rc, body) = match code {
            0x131 if command[36] == 0x23 && (command[38] == 0x0c || self.sha256.is_none()) => {
                (1, self.p384, vec![])
            }
            0x131 => {
                let made = match &self.sha256 {
                    Some(area) if command[36] == 0x23 => area,
                    _ => &self.makes,
                };
                let creation = [&[0x80, 0x21, 0x40, 0, 0, 0x0b][..], &sized(&[1; 32])].concat();
                let parts = [
                    sized(made),
                    sized(&[]),
                    sized(&[2; 32]),
                    creation,
                    sized(&[3; 34]),
                ];
                let parameters = parts.concat();
                let size = (parameters.len() as u32).to_be_bytes();
                (
                    2,
                    0,
                    [&[0x80, 0, 0, 1], &size[..], &parameters, &[0, 0, 1, 0, 0]].concat(),
                )
            }
            0x173 => match self.places.iter().find(|(at, _)| *at == number(10)) {
                Some((_, area)) => (
                    1,
                    0,
                    [sized(area), sized(&[4; 34]), sized(&[5; 34])].concat(),
                ),
                None => (1, 0x18b, vec![]),
            },
            0x120 => {
                let place = number(command.len() - 4);
                if number(14) == place {
                    assert_eq!(place, OWN, "never takes a key of another system");
                    self.places.retain(|(at, _)| *at != place);
                    return self.answer(2, 0, &[0, 0, 0, 0, 0, 0, 1, 0, 0], out);
                }
                assert!(
                    self.places.iter().all(|(at, _)| *at != place),
                    "never replaces"
                );
                self.places.push((place, self.makes.clone()));
                (2, 0, vec![0, 0, 0, 0, 0, 0, 1, 0, 0])
            }
            0x165 => (1, 0, vec![]),
            // The session: the choice of the key is over.
            _ => return Err(()),
        };
        self.answer(tag, rc, &body, out)
    }
    fn answer(
        &self,
        tag: u8,
        rc: u32,
        body: &[u8],
        out: &mut [u8; MAX_RESPONSE],
    ) -> Result<usize, ()> {
        let size = 10 + body.len();
        out[..2].copy_from_slice(&[0x80, tag]);
        out[2..6].copy_from_slice(&(size as u32).to_be_bytes());
        out[6..10].copy_from_slice(&rc.to_be_bytes());
        out[10..size].copy_from_slice(body);
        Ok(size)
    }
    fn enrol(&mut self) -> Result<EkName, Error<()>> {
        enrol(&mut |command: &[u8], out: &mut _| self.submit(command, out))
    }
    /// Whether the TPM was asked for a session with the key.
    fn starts(&mut self, name: &EkName) -> Result<(), Error<()>> {
        let mut submit = |command: &[u8], out: &mut _| self.submit(command, out);
        match identify(&mut submit, &mut [0x42; ENTROPY], name, 13, |_| Ok(())) {
            Err(Error::Transport(())) if self.codes.last() == Some(&0x176) => Ok(()),
            result => result.map(drop),
        }
    }
    fn at(&self) -> Vec<(u32, bool)> {
        let made = |area: &Vec<u8>| *area == self.makes;
        self.places
            .iter()
            .map(|(at, area)| (*at, made(area)))
            .collect()
    }
}

#[test]
fn the_key_is_made_once_and_kept_where_nothing_else_is() {
    let (own, other) = (area(0), area(1));
    // A trial never adds a key at the place of other systems.
    let first = if cfg!(feature = "own-place") {
        OWN
    } else {
        COMMON
    };
    for (before, after) in [
        (vec![], vec![(first, true)]),
        (vec![(COMMON, &own[..])], vec![(COMMON, true)]),
        (vec![(OWN, &own[..])], vec![(OWN, true)]),
        (vec![(COMMON, FOREIGN)], vec![(COMMON, false), (OWN, true)]),
        (
            vec![(COMMON, &other[..])],
            vec![(COMMON, false), (OWN, true)],
        ),
    ] {
        let mut tpm = Tpm::new(&before);
        let name = tpm.enrol().unwrap();
        assert_eq!(name, self::name(&own));
        assert_eq!(ek_kind(&name), Some(EkKind::Rsa2048));
        assert_eq!(tpm.at(), after);
        assert_eq!(tpm.codes.last(), Some(&0x165), "flushed");
        assert_eq!(tpm.patience, 1);
        // A later start only reads it.
        tpm.codes.clear();
        assert_eq!(tpm.starts(&name), Ok(()));
        assert!(!tpm.codes.contains(&0x131) && !tpm.codes.contains(&0x120));
        assert_eq!(tpm.patience, 1);
        // When it is gone the TPM makes the same one again.
        tpm.places.retain(|(_, area)| *area != own);
        assert_eq!(tpm.starts(&name), Ok(()));
        assert!(tpm.at().iter().any(|(_, made)| *made));
        assert_eq!(tpm.patience, 2);
    }
}

#[test]
fn only_the_key_with_this_name_at_our_own_place_is_removed() {
    let (own, other) = (area(0), area(1));
    let remove = |before: &[(u32, &[u8])], after: &[(u32, bool)]| {
        let mut tpm = Tpm::new(before);
        let submit = &mut |command: &[u8], out: &mut _| tpm.submit(command, out);
        let ours = before.contains(&(OWN, &own));
        assert_eq!(tpm_session::kept(submit, &name(&own)), Ok(ours));
        assert_eq!(tpm_session::remove(submit, &name(&own)), Ok(()));
        assert_eq!(tpm.at(), after);
        assert!(!tpm.codes.contains(&0x131), "makes nothing");
    };
    remove(&[], &[]);
    remove(&[(OWN, &own)], &[]);
    remove(&[(COMMON, &own), (OWN, &own)], &[(COMMON, true)]);
    remove(&[(COMMON, &own)], &[(COMMON, true)]);
    remove(&[(OWN, &other)], &[(OWN, false)]);
    remove(&[(OWN, FOREIGN)], &[(OWN, false)]);
}

#[test]
fn nothing_is_stored_for_a_key_that_is_refused() {
    let own = area(0);
    // Both places belong to somebody else.
    let mut tpm = Tpm::new(&[(COMMON, FOREIGN), (OWN, FOREIGN)]);
    assert_eq!(tpm.enrol(), Err(Error::Full));
    // A key of the faulty generator.
    let mut weak = Tpm::new(&[]);
    weak.makes = area(2);
    assert_eq!(weak.enrol(), Err(Error::Weak));
    // Another TPM than the enrolled one.
    let mut other = Tpm::new(&[]);
    other.makes = area(1);
    assert_eq!(other.starts(&name(&own)), Err(Error::OtherKey));
    for tpm in [tpm, weak, other] {
        assert!(!tpm.codes.contains(&0x120));
        assert_eq!(tpm.codes.last(), Some(&0x165), "flushed");
    }
}

#[test]
fn only_a_tpm_that_cannot_make_p384_gets_an_rsa_key() {
    // A failure or a wrong endorsement password is no reason to choose the other key.
    for rc in [0x101, 0x922, 0x9a2] {
        let mut tpm = Tpm::new(&[]);
        tpm.p384 = rc;
        assert!(matches!(tpm.enrol(), Err(Error::Tpm(_))));
        assert_eq!(tpm.codes, [0x131]);
    }
    // Nor does a computer with a P-384 key ever use another one.
    let mut enrolled = [7; 50];
    enrolled[..2].copy_from_slice(&[0, 0x0c]);
    let mut tpm = Tpm::new(&[(COMMON, &area(0))]);
    assert_eq!(tpm.starts(&enrolled), Err(Error::NoTemplate));
    assert_eq!((&tpm.codes[..], tpm.patience), (&[0x131][..], 0));
    // A Name with anything behind the 32 bytes of SHA-256 is none.
    let mut long = name(&area(0));
    long[49] = 1;
    assert_eq!(tpm.starts(&long), Err(Error::OtherKey));
}

#[test]
fn p384_without_sha384_comes_before_rsa_and_has_its_own_name() {
    let head = [
        &area(0)[..42],
        &[0, 6, 0, 0x80, 0, 0x43, 0, 0x10, 0, 4, 0, 0x10],
    ]
    .concat();
    let coordinate = [&[0, 48][..], &[7; 48]].concat();
    let mut curve = [&head[..], &coordinate, &coordinate].concat();
    curve[1] = 0x23;
    let mut tpm = Tpm::new(&[]);
    tpm.p384 = 0x2c3; // TPM_RC_HASH for the template
    tpm.sha256 = Some(curve.clone());
    let name = tpm.enrol().unwrap();
    assert_eq!(name, self::name(&curve));
    assert_eq!(ek_kind(&name), Some(EkKind::P384Sha256));
    assert_eq!((name[34], &name[35..]), (1, &[0; 15][..]));
    for at in 35..50 {
        let mut other = name;
        other[at] = 1;
        assert_eq!(ek_kind(&other), None);
    }
    assert_eq!(tpm.codes, [0x131, 0x131, 0x165]);
    assert!(tpm.at().is_empty(), "made at each start");
    // The mark says which kind it is, so a TPM that lost its curve gets no RSA session.
    tpm.sha256 = None;
    assert_eq!(tpm.starts(&name), Err(Error::NoTemplate));
    for mark in [0, 2] {
        let mut other = name;
        other[34] = mark;
        assert_ne!(ek_kind(&other), Some(EkKind::P384Sha256));
    }
}
