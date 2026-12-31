//! Host execution of the native adapter's real owner and SUR1 paths. The
//! recorder observes protocol commits; it does not represent a guest display.
#[path = "../../calculator/src/bootstrap.rs"]
#[allow(dead_code)] // The shared pre-GO cleanup is covered by its owning crate.
mod bootstrap;
#[path = "../src/lifecycle.rs"]
mod lifecycle;

use bootstrap::Bootstrap;
use capability_core::{Engine, Message, SEND};
use nieuw_os_image_codec::{Cancellation, Limits, Pixels};
use nieuw_os_image_viewer::{Command, Error as ViewError, Selection, State, Viewer};
use nieuw_os_input_client::{Binding, Session as Input, Transport};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use nieuw_os_surface_protocol::{
    client::Session as Surface, Action, Geometry, Receiver, Rectangle,
};
use std::{cell::RefCell, rc::Rc};

const APP: u64 = 4;
const INIT: u64 = 3;
const PNG: &[u8] = include_bytes!("../../../../services/image-codec/fixtures/alpha.png");

fn receive(raw: u64) -> ReceiveEndpoint {
    ReceiveEndpoint::from_handle(Handle::from_raw(raw).unwrap())
}
fn send(raw: u64) -> SendEndpoint {
    SendEndpoint::from_handle(Handle::from_raw(raw).unwrap())
}

struct Host {
    engine: Box<Engine>,
    registry: u64,
    control: u64,
    pid: u64,
    surface_root: u64,
    surface_reply: u64,
    surface_send: u64,
    receiver: Option<Receiver>,
    closed: Vec<u64>,
    close_failure: Option<u64>,
    committed: Vec<Vec<u8>>,
    now: u64,
}
impl Host {
    fn new() -> Rc<RefCell<Self>> {
        let mut engine = Box::new(Engine::new());
        engine.register(INIT).unwrap();
        engine.register(APP).unwrap();
        let registry_root = engine.create_endpoint(INIT).unwrap();
        let registry = engine
            .bootstrap_delegate(INIT, registry_root, APP, SEND)
            .unwrap();
        let control = engine.create_endpoint(APP).unwrap();
        Rc::new(RefCell::new(Self {
            engine,
            registry,
            control,
            pid: 0,
            surface_root: 0,
            surface_reply: 0,
            surface_send: 0,
            receiver: None,
            closed: Vec::new(),
            close_failure: None,
            committed: Vec::new(),
            now: 0,
        }))
    }

    fn generation(&mut self, pid: u64, epoch: u64) -> (Bootstrap, Geometry) {
        self.engine.register(pid).unwrap();
        self.pid = pid;
        let surface_root = self.engine.create_endpoint(pid).unwrap();
        self.surface_root = surface_root;
        let surface_send = self
            .engine
            .bootstrap_delegate(pid, surface_root, APP, SEND)
            .unwrap();
        self.surface_send = surface_send;
        let surface_receive = self.engine.create_endpoint(APP).unwrap();
        self.surface_reply = self
            .engine
            .bootstrap_delegate(APP, surface_receive, pid, SEND)
            .unwrap();
        let input_root = self.engine.create_endpoint(pid).unwrap();
        let input_send = self
            .engine
            .bootstrap_delegate(pid, input_root, APP, SEND)
            .unwrap();
        let input_receive = self.engine.create_endpoint(APP).unwrap();
        let geometry = Geometry {
            width: 640,
            height: 400,
            epoch,
            assigned: Rectangle {
                x: 8,
                y: 24,
                width: 64,
                height: 48,
            },
        };
        self.receiver = Some(Receiver::new_retained(APP, geometry, 100).unwrap());
        self.committed.clear();
        // Use the same startup parser as the real native image; no fabricated
        // authenticated reply or extra document/volume channel is introduced.
        let config = Bootstrap::read(|at| match at {
            88 => self.registry,
            96 => self.control,
            176 => APP,
            184 => INIT,
            544 => surface_send,
            552 => surface_receive,
            560 | 592 => pid,
            568 => epoch,
            576 => input_send,
            584 => input_receive,
            600 => epoch + 100,
            608 => 101,
            616 | 656 => 1,
            _ => 0,
        })
        .unwrap();
        (config, geometry)
    }
}

struct Port(Rc<RefCell<Host>>);
impl Transport for Port {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        let mut host = self.0.borrow_mut();
        let request = Message::decode(message.as_bytes()).unwrap();
        host.engine
            .send(APP, endpoint.handle().raw(), &request)
            .map_err(|error| RuntimeError::Kernel(error.code() as i16))?;
        assert_eq!(
            endpoint.handle().raw(),
            host.surface_send,
            "only the real SUR1 receiver handles RPC here"
        );
        let pid = host.pid;
        let ingress = host.surface_root;
        let message = host.engine.receive(pid, ingress).unwrap();
        assert_eq!(message.tag, nieuw_os_surface_protocol::TAG);
        assert_eq!(message.cap_count, 0);
        host.now += 1;
        let now = host.now;
        let reply = match host
            .receiver
            .as_mut()
            .unwrap()
            .accept(
                message.sender_pid,
                now,
                &message.data[..message.len as usize],
            )
            .unwrap()
        {
            Action::Staged => None,
            Action::Info(reply) | Action::Retain(reply) | Action::Cursor(_, reply) => Some(reply),
            Action::Documents(..) | Action::DocumentOpened(..) => {
                unreachable!("no receiver here takes document names")
            }

            Action::Commit(token) => {
                let mut bytes = None;
                let reply = host
                    .receiver
                    .as_mut()
                    .unwrap()
                    .commit_with(token, now, |rectangle, pixels| {
                        assert!(rectangle.x >= 8 && rectangle.y >= 24);
                        bytes = Some(pixels.to_vec());
                        Ok::<(), ()>(())
                    })
                    .unwrap();
                host.committed.push(bytes.unwrap());
                Some(reply)
            }
        };
        if let Some(reply) = reply {
            let mut response = Message::new();
            response.tag = nieuw_os_surface_protocol::TAG;
            response.len = reply.bytes().len() as u32;
            response.data[..reply.bytes().len()].copy_from_slice(reply.bytes());
            let endpoint = host.surface_reply;
            host.engine.send(pid, endpoint, &response).unwrap();
        }
        Ok(())
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let message = self
            .0
            .borrow_mut()
            .engine
            .receive(APP, endpoint.handle().raw())
            .map_err(|error| RuntimeError::Kernel(error.code() as i16))?;
        Received::from_bytes(message.encode(), message.len as u64)
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        let mut host = self.0.borrow_mut();
        host.closed.push(handle.raw());
        if host.close_failure == Some(handle.raw()) {
            return Err(RuntimeError::Kernel(-5));
        }
        host.engine
            .close(APP, handle.raw())
            .map_err(|error| RuntimeError::Kernel(error.code() as i16))
    }
}

fn channels(host: &Rc<RefCell<Host>>, config: Bootstrap) -> (Input<Port>, Surface<Port>, Geometry) {
    let mut surface = Surface::new(
        Port(host.clone()),
        config.compositor_pid,
        config.surface_epoch,
        config.surface_send,
        config.surface_receive,
        4,
    )
    .unwrap();
    let geometry = surface.geometry().unwrap();
    surface.enable_retained().unwrap();
    let input = Input::new(Port(host.clone()), binding(config, geometry), 4).unwrap();
    (input, surface, geometry)
}
fn binding(config: Bootstrap, geometry: Geometry) -> Binding {
    Binding {
        epoch: config.input_epoch,
        service_pid: config.policy_pid,
        client_id: config.input_client,
        width: geometry.width,
        height: geometry.height,
        send: config.input_send,
        receive: config.input_receive,
    }
}
fn loaded(geometry: Geometry) -> Viewer<'static> {
    let mut viewer = Viewer::new(geometry, 1).unwrap();
    let selected = Selection {
        object: 31,
        revision: 17,
        byte_budget: 65536,
        pixel_budget: 65536,
    };
    let load = viewer.begin(selected).unwrap();
    viewer
        .decode(
            load,
            selected,
            PNG,
            Limits {
                input_bytes: 65536,
                width: 256,
                height: 256,
                pixels: 65536,
                work_bytes: 1 << 20,
                metadata_bytes: 4096,
                png_chunks: 1024,
                jpeg_scans: 100,
            },
            &Cancellation::default(),
        )
        .unwrap();
    viewer.command(Command::Actual).unwrap();
    viewer.command(Command::ZoomIn).unwrap();
    viewer.command(Command::Pan { x: 9, y: -3 }).unwrap();
    viewer
}
fn paint(viewer: &mut Viewer<'_>, surface: &mut Surface<Port>, geometry: Geometry) {
    for index in 0..geometry.tiles() {
        let mut pixels = [0; 256];
        let tile = viewer.render_tile(index, 0x202020, &mut pixels).unwrap();
        let rectangle = tile.rectangle();
        let bytes: Vec<u8> = pixels[..rectangle.bytes() / 4]
            .iter()
            .flat_map(|pixel| pixel.to_le_bytes())
            .collect();
        surface
            .blit(viewer.generation(), index, rectangle, &bytes)
            .unwrap();
        viewer.acknowledge(tile).unwrap();
    }
}
fn leaves(config: Bootstrap) -> [u64; 4] {
    [
        config.input_send.handle().raw(),
        config.input_receive.handle().raw(),
        config.surface_send.handle().raw(),
        config.surface_receive.handle().raw(),
    ]
}

fn retire_generation(host: &Rc<RefCell<Host>>, config: Bootstrap) {
    let mut host = host.borrow_mut();
    host.engine.exit(config.compositor_pid).unwrap();
    for handle in leaves(config) {
        assert!(matches!(
            host.engine.close(APP, handle),
            Ok(()) | Err(capability_core::Error::BadHandle)
        ));
    }
}

#[test]
fn actual_peer_exit_retirement_and_new_sur1_rebind_preserve_and_repaint_the_image() {
    let host = Host::new();
    let (old, _) = host.borrow_mut().generation(10, 7);
    let (mut input, mut surface, geometry) = channels(&host, old);
    let mut viewer = loaded(geometry);
    let selected = viewer.selection();
    let zoom = viewer.semantics().zoom;
    let pan = viewer.pan();
    let pixel_address = match &viewer.image().unwrap().pixels {
        Pixels::Rgba8(pixels) => pixels.as_ptr(),
        _ => unreachable!(),
    };
    paint(&mut viewer, &mut surface, geometry);
    assert!(viewer.semantics().presented);
    let old_pixels = host.borrow().committed.clone();
    let stale = viewer.render_tile(0, 0x202020, &mut [0; 256]).unwrap();
    host.borrow_mut().engine.exit(old.compositor_pid).unwrap();
    // The failed RPC is real Engine delivery failure, before init's [7].
    assert!(surface
        .blit(viewer.generation() + 1, 0, stale.rectangle(), &[0; 1024])
        .is_err());
    viewer.detach_presentation().unwrap();
    lifecycle::pause(&mut viewer, &mut input, &mut surface).unwrap();
    assert!(input.is_closed() && surface.is_closed());
    for leaf in leaves(old) {
        assert_eq!(
            host.borrow().engine.check_endpoint(APP, leaf, 0),
            Err(capability_core::Error::BadHandle)
        );
    }
    assert!(!viewer.semantics().presented);
    let (next, _) = host.borrow_mut().generation(11, 8);
    lifecycle::replacement(&old, &next).unwrap();
    let (next_input, mut next_surface, next_geometry) = channels(&host, next);
    lifecycle::resume(&mut viewer, &next, next_geometry, next_input.binding()).unwrap();
    assert_eq!(viewer.selection(), selected);
    assert_eq!(viewer.pan(), pan);
    assert_eq!(viewer.semantics().zoom, zoom);
    assert_eq!(viewer.image().unwrap().source.as_ptr(), PNG.as_ptr());
    match &viewer.image().unwrap().pixels {
        Pixels::Rgba8(pixels) => assert_eq!(pixels.as_ptr(), pixel_address),
        _ => unreachable!(),
    }
    assert_eq!(viewer.acknowledge(stale), Err(ViewError::ObsoleteFrame));
    assert!(!viewer.semantics().presented);
    paint(&mut viewer, &mut next_surface, next_geometry);
    assert!(viewer.semantics().presented);
    assert_eq!(host.borrow().committed, old_pixels);
    assert_eq!(next_input.binding().service_pid, 11);
    assert_eq!(next_input.binding().epoch, 108);
}

#[test]
fn replacement_rejects_identity_epoch_and_every_old_leaf_replay() {
    let host = Host::new();
    let (old, _) = host.borrow_mut().generation(10, 7);
    retire_generation(&host, old);
    let (next, _) = host.borrow_mut().generation(11, 8);
    lifecycle::replacement(&old, &next).unwrap();
    let changes: [fn(&mut Bootstrap, Bootstrap); 14] = [
        |v, old| v.registry = send(old.control.handle().raw()),
        |v, old| v.control = receive(old.registry.handle().raw()),
        |v, _| v.self_pid += 1,
        |v, _| v.init_pid += 1,
        |v, _| v.input_client += 1,
        |v, _| v.scale = 2,
        |v, old| v.compositor_pid = old.compositor_pid,
        |v, old| v.policy_pid = old.policy_pid,
        |v, old| v.surface_epoch = old.surface_epoch,
        |v, old| v.input_epoch = old.input_epoch,
        |v, old| v.surface_send = old.surface_send,
        |v, old| v.surface_receive = old.surface_receive,
        |v, old| v.input_send = old.input_send,
        |v, old| v.input_receive = old.input_receive,
    ];
    for change in changes {
        let mut invalid = next;
        change(&mut invalid, old);
        assert_eq!(
            lifecycle::replacement(&old, &invalid),
            Err(lifecycle::Error::Binding)
        );
    }
}

#[test]
fn resume_rejects_mismatched_info_input_binding_and_closed_viewer() {
    let host = Host::new();
    let (old, old_geometry) = host.borrow_mut().generation(10, 7);
    retire_generation(&host, old);
    let (next, geometry) = host.borrow_mut().generation(11, 8);
    let input = binding(next, geometry);
    let mut viewer = loaded(old_geometry);
    assert_eq!(
        lifecycle::resume(&mut viewer, &next, geometry, input),
        Err(lifecycle::Error::Viewer(ViewError::Configuration))
    );
    viewer.detach_presentation().unwrap();
    let generation = viewer.generation();
    assert_eq!(
        lifecycle::resume(&mut viewer, &next, old_geometry, input),
        Err(lifecycle::Error::Binding)
    );
    let changes: [fn(&mut Binding); 8] = [
        |v| v.epoch += 1,
        |v| v.service_pid += 1,
        |v| v.client_id += 1,
        |v| v.width -= 1,
        |v| v.height -= 1,
        |v| v.send = send(v.receive.handle().raw()),
        |v| v.receive = receive(v.send.handle().raw()),
        |v| v.epoch = 0,
    ];
    for change in changes {
        let mut invalid = input;
        change(&mut invalid);
        assert_eq!(
            lifecycle::resume(&mut viewer, &next, geometry, invalid),
            Err(lifecycle::Error::Binding)
        );
        assert_eq!(viewer.generation(), generation);
        assert!(viewer.image().is_some());
    }
    viewer.close().unwrap();
    assert_eq!(
        lifecycle::resume(&mut viewer, &next, geometry, input),
        Err(lifecycle::Error::Viewer(ViewError::Closed))
    );
    assert_eq!(viewer.state(), State::Closed);
    assert!(viewer.image().is_none());
}

#[test]
fn explicit_retirement_tolerates_only_badhandle_and_attempts_all_four_owners() {
    for failure in [None, Some(0), Some(2)] {
        let host = Host::new();
        let (config, _) = host.borrow_mut().generation(10, 7);
        let (mut input, mut surface, geometry) = channels(&host, config);
        let mut viewer = loaded(geometry);
        let old_leaves = leaves(config);
        if let Some(index) = failure {
            host.borrow_mut().close_failure = Some(old_leaves[index]);
        } else {
            // Exactly what manifest retirement does to these recorded owners.
            for handle in old_leaves {
                host.borrow_mut().engine.close(APP, handle).unwrap();
            }
        }
        let result = lifecycle::pause(&mut viewer, &mut input, &mut surface);
        assert_eq!(host.borrow().closed, old_leaves);
        assert!(input.is_closed() && surface.is_closed());
        assert!(viewer.image().is_some());
        assert!(!viewer.semantics().presented);
        match failure {
            None => assert_eq!(result, Ok(())),
            Some(0) => assert_eq!(
                result,
                Err(lifecycle::Error::InputCleanup(RuntimeError::Kernel(-5)))
            ),
            Some(2) => assert_eq!(
                result,
                Err(lifecycle::Error::SurfaceCleanup(RuntimeError::Kernel(-5)))
            ),
            _ => unreachable!(),
        }
    }
}

#[test]
fn shell_and_supervisor_stop_close_real_owners_with_distinct_completion() {
    for (opcode, notify_supervisor) in [(5, true), (12, false)] {
        let host = Host::new();
        let (config, _) = host.borrow_mut().generation(10, 7);
        let (mut input, mut surface, geometry) = channels(&host, config);
        let mut viewer = loaded(geometry);
        paint(&mut viewer, &mut surface, geometry);
        let stale = viewer.render_tile(0, 0x202020, &mut [0; 256]).unwrap();
        // Deliver through the real capability engine. The native control
        // reader remains responsible for sender/tag/cap/shape authentication.
        let mut message = Message::new();
        message.tag = 0x5359_5354_454d_0001;
        message.len = 1;
        message.data[0] = opcode;
        {
            let mut host = host.borrow_mut();
            let leaf = host
                .engine
                .bootstrap_delegate(APP, config.control.handle().raw(), INIT, SEND)
                .unwrap();
            host.engine.send(INIT, leaf, &message).unwrap();
        }
        let message = Port(host.clone()).receive(config.control).unwrap();
        assert_eq!(message.sender(), INIT);
        assert_eq!(message.tag(), 0x5359_5354_454d_0001);
        assert_eq!(message.cap_count(), 0);
        let stop = lifecycle::Stop::from_control(message.payload())
            .expect("an authenticated window close must use the clean stop route");
        lifecycle::stop(&mut viewer, &mut input, &mut surface).unwrap();
        assert_eq!(stop.notify_supervisor(), notify_supervisor);
        assert_eq!(host.borrow().closed, leaves(config));
        assert!(input.is_closed() && surface.is_closed());
        assert_eq!(viewer.state(), State::Closed);
        assert!(viewer.image().is_none() && viewer.selection().is_none());
        assert_eq!(viewer.acknowledge(stale), Err(ViewError::ObsoleteFrame));
        for handle in leaves(config) {
            assert_eq!(
                host.borrow().engine.check_endpoint(APP, handle, 0),
                Err(capability_core::Error::BadHandle)
            );
        }
        // Main still owns registry/control for optional DONE and final exit.
        for handle in [config.registry.handle(), config.control.handle()] {
            assert!(host
                .borrow()
                .engine
                .check_endpoint(APP, handle.raw(), 0)
                .is_ok());
        }
    }
}

#[test]
fn stop_after_pause_or_escape_stays_closed_and_never_recloses_retired_leaves() {
    for paused in [false, true] {
        let host = Host::new();
        let (config, _) = host.borrow_mut().generation(10, 7);
        let (mut input, mut surface, geometry) = channels(&host, config);
        let mut viewer = loaded(geometry);
        if paused {
            lifecycle::pause(&mut viewer, &mut input, &mut surface).unwrap();
        } else {
            // The acknowledged Escape path has already closed the model.
            viewer.close().unwrap();
        }
        lifecycle::stop(&mut viewer, &mut input, &mut surface).unwrap();
        lifecycle::stop(&mut viewer, &mut input, &mut surface).unwrap();
        assert_eq!(host.borrow().closed, leaves(config));
        assert!(input.is_closed() && surface.is_closed());
        assert_eq!(viewer.state(), State::Closed);
        assert!(viewer.image().is_none() && viewer.selection().is_none());
        assert_eq!(
            lifecycle::resume(&mut viewer, &config, geometry, binding(config, geometry)),
            Err(lifecycle::Error::Viewer(ViewError::Closed))
        );
    }
}

#[test]
fn stop_attempts_all_owners_and_drops_pixels_when_any_close_fails() {
    for failed in 0..4 {
        let host = Host::new();
        let (config, _) = host.borrow_mut().generation(10, 7);
        let (mut input, mut surface, geometry) = channels(&host, config);
        let mut viewer = loaded(geometry);
        let handles = leaves(config);
        host.borrow_mut().close_failure = Some(handles[failed]);
        let result = lifecycle::stop(&mut viewer, &mut input, &mut surface);
        let error = RuntimeError::Kernel(-5);
        assert_eq!(
            result,
            Err(if failed < 2 {
                lifecycle::Error::InputCleanup(error)
            } else {
                lifecycle::Error::SurfaceCleanup(error)
            })
        );
        assert_eq!(host.borrow().closed, handles);
        assert!(input.is_closed() && surface.is_closed());
        assert_eq!(viewer.state(), State::Closed);
        assert!(viewer.image().is_none() && viewer.selection().is_none());
        for (index, handle) in handles.into_iter().enumerate() {
            let live = host.borrow().engine.check_endpoint(APP, handle, 0).is_ok();
            assert_eq!(live, index == failed);
        }
    }
}

#[test]
fn other_control_operations_and_malformed_shapes_do_not_request_stop() {
    for payload in [&[][..], &[2], &[7], &[8], &[3], &[0], &[5, 0], &[12, 0]] {
        assert_eq!(lifecycle::Stop::from_control(payload), None);
    }
}
