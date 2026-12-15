// P02: contention before admission is different from an uncertain completion.
use nieuw_os_nas_core::Error;
use nieuw_os_nas_probe::request_entropy_ticket;
use nieuw_os_sdk_runtime::Error as Runtime;

const BUSY: Runtime = Runtime::Kernel(-8);

#[test]
fn busy_then_admitted_once() {
    let mut replies = [Err(BUSY), Err(BUSY), Ok(42)].into_iter();
    let mut yields = 0;
    let result = request_entropy_ticket(
        4,
        || replies.next().unwrap(),
        || {
            yields += 1;
            Ok(())
        },
    );
    assert_eq!(result, Ok(42));
    assert_eq!(yields, 2);
}

#[test]
fn no_retry_after_refusal_or_failed_yield() {
    for (error, expected) in [
        (Runtime::InvalidRights, 0),
        (Runtime::Kernel(-2), 0),
        (BUSY, 1),
    ] {
        let (mut requests, mut yields) = (0, 0);
        let result = request_entropy_ticket(
            3,
            || {
                requests += 1;
                Err(error)
            },
            || {
                yields += 1;
                Err(Runtime::InvalidReturn)
            },
        );
        assert_eq!(result, Err(Error::Entropy));
        assert_eq!((requests, yields), (1, expected));
    }
}

#[test]
fn continuous_contention_is_bounded() {
    for limit in [0usize, 1, 3] {
        let (mut requests, mut yields) = (0, 0);
        let result = request_entropy_ticket(
            limit,
            || {
                requests += 1;
                Err(BUSY)
            },
            || {
                yields += 1;
                Ok(())
            },
        );
        assert_eq!(result, Err(Error::Entropy));
        assert_eq!((requests, yields), (limit, limit.saturating_sub(1)));
    }
}
