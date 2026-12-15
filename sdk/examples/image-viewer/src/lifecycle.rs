//! App-local stop and existing init [7]/[8] presentation protocol.
//! Bootstrap integers correlate grants; only their native owners confer rights.
use crate::bootstrap::Bootstrap;
use nieuw_os_image_viewer::Viewer;
use nieuw_os_input_client::{Binding, Session as Input, Transport};
use nieuw_os_sdk_runtime::Error as RuntimeError;
use nieuw_os_surface_protocol::{client::Session as Surface, Geometry};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Binding,
    InputCleanup(RuntimeError),
    SurfaceCleanup(RuntimeError),
    Viewer(nieuw_os_image_viewer::Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Supervisor,
    Window,
}
impl Stop {
    /// Decode only after the native control reader authenticates init, tag,
    /// capability count and the exact message shape.
    pub fn from_control(payload: &[u8]) -> Option<Self> {
        match payload {
            [5] => Some(Self::Supervisor),
            [12] => Some(Self::Window),
            _ => None,
        }
    }

    pub const fn notify_supervisor(self) -> bool {
        matches!(self, Self::Supervisor)
    }
}

/// Close every owner even if one cleanup fails. This also handles a viewer
/// already closed by Escape or channels retired by an authenticated pause.
pub fn stop<T: Transport>(
    viewer: &mut Viewer<'_>,
    input: &mut Input<T>,
    surface: &mut Surface<T>,
) -> Result<(), Error> {
    let input = input.close();
    let surface = surface.close();
    let view = viewer.close();
    input.map_err(Error::InputCleanup)?;
    surface.map_err(Error::SurfaceCleanup)?;
    view.map_err(Error::Viewer)
}

/// Only call after authenticated init [7]. Both retired owners are attempted,
/// including when the kernel has already retired either exact old leaf.
pub fn pause<T: Transport>(
    viewer: &mut Viewer<'_>,
    input: &mut Input<T>,
    surface: &mut Surface<T>,
) -> Result<(), Error> {
    let view = viewer.detach_presentation();
    let input = input.retire();
    let surface = surface.retire();
    view.map_err(Error::Viewer)?;
    input.map_err(Error::InputCleanup)?;
    surface.map_err(Error::SurfaceCleanup)
}

/// Replacement publication cannot change this app's identity, controller,
/// client slot or scale. No old presentation leaf or epoch can be replayed.
pub fn replacement(previous: &Bootstrap, next: &Bootstrap) -> Result<(), Error> {
    let old = [
        previous.surface_send.handle(),
        previous.surface_receive.handle(),
        previous.input_send.handle(),
        previous.input_receive.handle(),
    ];
    if next.registry != previous.registry
        || next.control != previous.control
        || next.self_pid != previous.self_pid
        || next.init_pid != previous.init_pid
        || next.input_client != previous.input_client
        || next.scale != previous.scale
        || next.compositor_pid == previous.compositor_pid
        || next.policy_pid == previous.policy_pid
        || next.surface_epoch == previous.surface_epoch
        || next.input_epoch == previous.input_epoch
        || [
            next.surface_send.handle(),
            next.surface_receive.handle(),
            next.input_send.handle(),
            next.input_receive.handle(),
        ]
        .iter()
        .any(|handle| old.contains(handle))
    {
        return Err(Error::Binding);
    }
    Ok(())
}

/// INFO was authenticated by the new SUR1 session and INP1 owns this exact
/// binding. The viewer itself refuses resume without detach or after close.
pub fn resume(
    viewer: &mut Viewer<'_>,
    config: &Bootstrap,
    geometry: Geometry,
    input: Binding,
) -> Result<(), Error> {
    if geometry.epoch != config.surface_epoch
        || input.epoch != config.input_epoch
        || input.service_pid != config.policy_pid
        || input.client_id != config.input_client
        || input.width != geometry.width
        || input.height != geometry.height
        || input.send != config.input_send
        || input.receive != config.input_receive
    {
        return Err(Error::Binding);
    }
    viewer.rebind_presentation(geometry).map_err(Error::Viewer)
}
