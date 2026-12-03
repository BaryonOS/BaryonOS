use nieuw_os_nas_core::Error;
use nieuw_os_nas_probe::{session_admin, session_recheck, user_principal, LocalBinding};

const ACTIVE: u64 = 1;
const LOCKED: u64 = 2;

fn denied(record: [u64; 5]) -> bool {
    matches!(session_admin(&record), Err(Error::Denied))
}

#[test]
fn active_session_names_the_user_not_the_key() {
    let first = session_admin(&[1 | 1 << 32, 7, ACTIVE, 0, 0]).ok().unwrap();
    assert_eq!(&first.0[..8], b"NOSUSER1");
    assert_eq!(&first.0[8..16], &7u64.to_le_bytes());
    assert!(first.0[16..].iter().all(|&b| b == 0));
    // A new boot or session (other key, epochs) of the same user is the same admin.
    let again = session_admin(&[2 << 32, 7, ACTIVE, 3, 1]).ok().unwrap();
    assert!(first == again);
    let other = session_admin(&[1 | 1 << 32, 8, ACTIVE, 0, 0]).ok().unwrap();
    assert!(first != other);
    // Separate namespace from the PID-based guest principal.
    assert!(first != LocalBinding::principal(7));
}

#[test]
fn only_a_bound_active_session_with_a_user_counts() {
    assert!(denied([1 << 32, 7, LOCKED, 0, 0]));
    for state in [0, 3, 4, u64::MAX] {
        assert!(denied([1 << 32, 7, state, 0, 0]));
    }
    assert!(denied([0, 7, ACTIVE, 0, 0]));
    assert!(denied([1 << 32, 0, ACTIVE, 0, 0]));
}

#[test]
fn user_zero_is_never_an_administrator() {
    assert!(matches!(user_principal(0), Err(Error::Denied)));
    let admin = user_principal(7).ok().unwrap();
    assert!(admin == session_admin(&[1 << 32, 7, ACTIVE, 0, 0]).ok().unwrap());
    // An Active session of another user is not the manifest administrator.
    assert!(admin != session_admin(&[1 << 32, 9, ACTIVE, 0, 0]).ok().unwrap());
}

#[test]
fn recheck_requires_the_ingress_key_and_user() {
    let ingress = [1 | 1 << 32, 7, ACTIVE, 0, 0];
    // Same-user lock and unlock in between: epochs moved, still the same session.
    assert!(session_recheck(&ingress, &[1 | 1 << 32, 7, ACTIVE, 1, 0]).is_ok());
    // Active, but a different key (a new session of the same user).
    assert!(matches!(
        session_recheck(&ingress, &[2 << 32, 7, ACTIVE, 0, 0]),
        Err(Error::Denied)
    ));
    assert!(matches!(
        session_recheck(&ingress, &[1 | 1 << 32, 8, ACTIVE, 0, 0]),
        Err(Error::Denied)
    ));
    assert!(matches!(
        session_recheck(&ingress, &[1 | 1 << 32, 7, LOCKED, 0, 0]),
        Err(Error::Denied)
    ));
}
