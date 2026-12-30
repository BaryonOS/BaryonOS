//! Host protocol fixtures, not native owner/revocation or scanout evidence.
use nieuw_os_display_client::{
    wire::*, DisplayClient, DisplaySource, Error, FrameTransport, InputSource, Transport,
};
use nieuw_os_sdk_runtime::{Error as RuntimeError, Handle};
use std::{cell::RefCell, rc::Rc};
fn geometry() -> Geometry {
    Geometry {
        width: 67,
        height: 10,
        epoch: 7,
    }
}
fn edge() -> Rectangle {
    Rectangle {
        x: 64,
        y: 8,
        width: 3,
        height: 2,
    }
}
fn whole() -> Rectangle {
    Rectangle {
        x: 0,
        y: 0,
        width: 32,
        height: 8,
    }
}
#[test]
fn frame_record_has_exact_little_endian_layout() {
    let t = FrameTile {
        epoch: 7,
        token: 0x1122334455667788,
        rectangle: edge(),
    };
    let b = t.encode().unwrap();
    assert_eq!(&b[..8], &7u64.to_le_bytes());
    assert_eq!(&b[8..16], &0x1122334455667788u64.to_le_bytes());
    assert_eq!(&b[16..24], &[64, 0, 0, 0, 8, 0, 0, 0]);
    assert_eq!(&b[24..32], &[3, 0, 2, 0, 24, 0, 0, 0]);
    assert_eq!(FrameTile::decode(&b), Ok(t));
    assert_eq!(t.validate(geometry(), 24), Ok(()));
    for (offset, value) in [
        (0, 0),
        (8, 0),
        (16, 65),
        (20, 9),
        (24, 0),
        (24, 33),
        (26, 9),
        (28, 23),
        (31, 1),
    ] {
        let mut bad = b;
        if offset == 8 {
            bad[8..16].fill(0);
        } else {
            bad[offset] = value;
        }
        assert!(FrameTile::decode(&bad).is_err(), "offset {offset}");
    }
}
#[test]
fn only_exact_grid_tiles_and_edge_extents_are_valid() {
    let t = FrameTile {
        epoch: 7,
        token: 1,
        rectangle: whole(),
    };
    for r in [
        Rectangle {
            width: 31,
            ..whole()
        },
        Rectangle {
            height: 7,
            ..whole()
        },
        Rectangle { x: 1, ..whole() },
        Rectangle { y: 1, ..whole() },
        Rectangle {
            x: u32::MAX - 31,
            ..whole()
        },
        Rectangle {
            y: u32::MAX - 7,
            ..whole()
        },
        Rectangle { width: 2, ..edge() },
        Rectangle {
            height: 1,
            ..edge()
        },
    ] {
        assert!(FrameTile { rectangle: r, ..t }
            .validate(geometry(), usize::from(r.width) * usize::from(r.height) * 4)
            .is_err());
    }
    for n in [0, 23, 25, 1024] {
        assert!(FrameTile {
            rectangle: edge(),
            ..t
        }
        .validate(geometry(), n)
        .is_err());
    }
    assert!(FrameTile { epoch: 8, ..t }
        .validate(geometry(), 1024)
        .is_err());
    assert!(FrameTile { token: 0, ..t }
        .validate(geometry(), 1024)
        .is_err());
    assert!(t
        .validate(
            Geometry {
                width: 0,
                ..geometry()
            },
            1024
        )
        .is_err());
}
struct State {
    g: Geometry,
    next: u64,
    active: Option<u64>,
    staged: bool,
    calls: Vec<&'static str>,
    answer: Option<(&'static str, Result<u64, RuntimeError>)>,
    abort_epochs: Vec<u64>,
}
impl State {
    fn answer(
        &mut self,
        op: &'static str,
        normal: Result<u64, RuntimeError>,
    ) -> Result<u64, RuntimeError> {
        self.calls.push(op);
        if self.answer.as_ref().is_some_and(|(name, _)| *name == op) {
            self.answer.take().unwrap().1
        } else {
            normal
        }
    }
}
#[derive(Clone)]
struct Mock(Rc<RefCell<State>>);
impl Transport for Mock {
    fn display_info(
        &mut self,
        _: DisplaySource,
        out: &mut [u8; SIZE],
    ) -> Result<u64, RuntimeError> {
        *out = self.0.borrow().g.encode().unwrap();
        Ok(32)
    }
    fn display_blit(
        &mut self,
        _: DisplaySource,
        _: &[u8; SIZE],
        p: &[u8],
    ) -> Result<u64, RuntimeError> {
        Ok((p.len() / 4) as u64)
    }
    fn input_reset_begin(&mut self, _: InputSource) -> Result<u64, RuntimeError> {
        unreachable!()
    }
    fn input_reset_poll(
        &mut self,
        _: InputSource,
        _: u64,
        _: &mut [u8; SIZE],
    ) -> Result<u64, RuntimeError> {
        unreachable!()
    }
    fn input_read(&mut self, _: InputSource, _: &mut [u8; SIZE]) -> Result<u64, RuntimeError> {
        unreachable!()
    }
    fn input_change(&mut self, _: InputSource, _: &mut [u8; 4]) -> Result<u64, RuntimeError> {
        unreachable!()
    }
}
impl FrameTransport for Mock {
    fn display_begin_frame(&mut self, _: DisplaySource, epoch: u64) -> Result<u64, RuntimeError> {
        let mut s = self.0.borrow_mut();
        assert_eq!(epoch, s.g.epoch);
        s.next += 1;
        let token = s.next;
        s.active = Some(token);
        s.staged = false;
        s.answer("begin", Ok(token))
    }
    fn display_stage_tile(
        &mut self,
        _: DisplaySource,
        d: &[u8; SIZE],
        p: &[u8],
    ) -> Result<u64, RuntimeError> {
        let mut s = self.0.borrow_mut();
        let t = FrameTile::decode(d).unwrap();
        t.validate(s.g, p.len()).unwrap();
        validate_pixels(p).unwrap();
        let result = if s.active == Some(t.token) {
            s.staged = true;
            Ok((p.len() / 4) as u64)
        } else {
            Err(RuntimeError::Kernel(-5))
        };
        s.answer("stage", result)
    }
    fn display_present_frame(
        &mut self,
        _: DisplaySource,
        epoch: u64,
        token: u64,
    ) -> Result<u64, RuntimeError> {
        let mut s = self.0.borrow_mut();
        assert_eq!(epoch, s.g.epoch);
        let result = if s.active == Some(token) && s.staged {
            s.active = None;
            Ok(0)
        } else {
            Err(RuntimeError::Kernel(-5))
        };
        s.answer("present", result)
    }
    fn display_abort_frame(&mut self, _: DisplaySource, epoch: u64) -> Result<u64, RuntimeError> {
        let mut s = self.0.borrow_mut();
        s.abort_epochs.push(epoch);
        s.active = None;
        s.answer("abort", Ok(0))
    }
}
fn client() -> (DisplayClient<Mock>, Rc<RefCell<State>>) {
    let state = Rc::new(RefCell::new(State {
        g: geometry(),
        next: 0,
        active: None,
        staged: false,
        calls: vec![],
        answer: None,
        abort_epochs: vec![],
    }));
    (
        DisplayClient::new(
            Mock(state.clone()),
            DisplaySource::from_handle(Handle::from_raw((1 << 32) | 1).unwrap()),
        ),
        state,
    )
}
#[test]
fn geometry_is_required_without_any_frame_io() {
    let (mut c, s) = client();
    assert!(matches!(c.begin_frame(), Err(Error::NotReady)));
    assert_eq!(c.abort_frame(), Err(Error::NotReady));
    assert!(s.borrow().calls.is_empty());
}
#[test]
fn complete_frame_repeated_tiles_edges_and_idempotent_cleanup() {
    let (mut c, s) = client();
    c.geometry().unwrap();
    let token = c.begin_frame().unwrap();
    c.stage_tile(&token, whole(), &[0; 1024]).unwrap();
    let mut changed = [0; 1024];
    changed[0] = 255;
    c.stage_tile(&token, whole(), &changed).unwrap();
    c.stage_tile(&token, edge(), &[0; 24]).unwrap();
    c.present_frame(token).unwrap();
    c.abort_frame().unwrap();
    c.abort_frame().unwrap();
    assert_eq!(
        s.borrow().calls,
        ["begin", "stage", "stage", "stage", "present", "abort", "abort"]
    );
    assert_eq!(s.borrow().abort_epochs, [7, 7]);
    // Existing direct transport still compiles and behaves independently.
    c.blit(
        Rectangle {
            width: 1,
            height: 1,
            ..whole()
        },
        &[0; 4],
    )
    .unwrap();
}
#[test]
fn stale_same_epoch_receipt_is_rejected_by_transport_without_retry() {
    let (mut c, s) = client();
    c.geometry().unwrap();
    let old = c.begin_frame().unwrap();
    let new = c.begin_frame().unwrap();
    assert_eq!(
        c.stage_tile(&old, whole(), &[0; 1024]),
        Err(Error::Runtime(RuntimeError::Kernel(-5)))
    );
    c.stage_tile(&new, edge(), &[0; 24]).unwrap();
    c.present_frame(new).unwrap();
    assert_eq!(s.borrow().calls.len(), 5);
}
#[test]
fn wrong_epoch_partial_pixels_and_color_fail_before_transport() {
    let (mut c, s) = client();
    c.geometry().unwrap();
    let token = c.begin_frame().unwrap();
    let calls = s.borrow().calls.len();
    let mut bad = [0; 1024];
    bad[3] = 1;
    for (r, p) in [
        (whole(), &bad[..]),
        (whole(), &bad[..1023]),
        (
            Rectangle {
                width: 31,
                ..whole()
            },
            &bad[..992],
        ),
        (edge(), &bad[..20]),
    ] {
        assert_eq!(c.stage_tile(&token, r, p), Err(Error::InvalidInput));
    }
    assert_eq!(s.borrow().calls.len(), calls);
    let (mut other, state) = client();
    state.borrow_mut().g.epoch = 8;
    other.geometry().unwrap();
    let alien = other.begin_frame().unwrap();
    assert_eq!(
        c.stage_tile(&alien, whole(), &[0; 1024]),
        Err(Error::InvalidInput)
    );
    assert_eq!(c.present_frame(alien), Err(Error::InvalidInput));
    assert_eq!(s.borrow().calls.len(), calls);
}
#[test]
fn invalid_returns_poison_but_abort_can_always_clean_up() {
    for (op, reply) in [
        ("begin", Ok(0)),
        ("stage", Ok(255)),
        ("present", Ok(1)),
        ("abort", Ok(1)),
        ("stage", Err(RuntimeError::InvalidReturn)),
        ("begin", Err(RuntimeError::InvalidReturn)),
        ("present", Err(RuntimeError::InvalidReturn)),
        ("abort", Err(RuntimeError::InvalidReturn)),
    ] {
        let (mut c, s) = client();
        c.geometry().unwrap();
        s.borrow_mut().answer = Some((op, reply));
        if op == "begin" {
            assert!(matches!(c.begin_frame(), Err(Error::Protocol)));
        } else {
            let token = c.begin_frame().unwrap();
            match op {
                "stage" => assert_eq!(
                    c.stage_tile(&token, whole(), &[0; 1024]),
                    Err(Error::Protocol)
                ),
                "present" => {
                    c.stage_tile(&token, whole(), &[0; 1024]).unwrap();
                    assert_eq!(c.present_frame(token), Err(Error::Protocol));
                }
                "abort" => assert_eq!(c.abort_frame(), Err(Error::Protocol)),
                _ => unreachable!(),
            }
        }
        assert!(matches!(c.begin_frame(), Err(Error::Poisoned)));
        c.abort_frame().unwrap();
        c.abort_frame().unwrap();
        assert!(matches!(c.geometry(), Err(Error::Poisoned)));
        assert!(matches!(c.begin_frame(), Err(Error::Poisoned)));
    }
}
#[test]
fn runtime_refusal_is_preserved_and_never_automatically_retried() {
    let (mut c, s) = client();
    c.geometry().unwrap();
    s.borrow_mut().answer = Some(("begin", Err(RuntimeError::Kernel(-8))));
    assert!(matches!(
        c.begin_frame(),
        Err(Error::Runtime(RuntimeError::Kernel(-8)))
    ));
    assert_eq!(s.borrow().calls, ["begin"]);
    let frame = c.begin_frame().unwrap();
    assert_eq!(
        c.present_frame(frame),
        Err(Error::Runtime(RuntimeError::Kernel(-5)))
    );
    c.abort_frame().unwrap();
}

#[test]
fn changed_geometry_poisons_access_but_retains_old_epoch_for_cleanup() {
    let (mut c, s) = client();
    c.geometry().unwrap();
    let token = c.begin_frame().unwrap();
    s.borrow_mut().g.epoch = 8;
    assert!(matches!(c.geometry(), Err(Error::Protocol)));
    assert_eq!(
        c.stage_tile(&token, whole(), &[0; 1024]),
        Err(Error::Poisoned)
    );
    assert_eq!(c.present_frame(token), Err(Error::Poisoned));
    c.abort_frame().unwrap();
    assert_eq!(s.borrow().abort_epochs, [7]);
    assert!(matches!(c.begin_frame(), Err(Error::Poisoned)));
}
