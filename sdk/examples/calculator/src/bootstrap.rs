//! The six existing granted handles. Startup integers describe grants; only
//! the kernel and service ingress actually confer or validate authority.
use nieuw_os_sdk_runtime::{Handle, ReceiveEndpoint, SendEndpoint};
#[derive(Clone, Copy, Debug)]
pub struct Bootstrap {
    pub registry: SendEndpoint,
    pub control: ReceiveEndpoint,
    pub surface_send: SendEndpoint,
    pub surface_receive: ReceiveEndpoint,
    pub input_send: SendEndpoint,
    pub input_receive: ReceiveEndpoint,
    pub self_pid: u64,
    pub init_pid: u64,
    pub compositor_pid: u64,
    pub policy_pid: u64,
    pub surface_epoch: u64,
    pub input_epoch: u64,
    pub input_client: u64,
    pub scale: u32,
}
impl Bootstrap {
    /// Before GO no typed owner has been constructed. Close every app-service
    /// leaf even if one close fails; registry/control remain for DONE/cleanup.
    pub fn close_unstarted(
        &self,
        mut close: impl FnMut(Handle) -> Result<(), nieuw_os_sdk_runtime::Error>,
    ) -> Result<(), nieuw_os_sdk_runtime::Error> {
        let mut error = None;
        for handle in [
            self.input_send.handle(),
            self.input_receive.handle(),
            self.surface_send.handle(),
            self.surface_receive.handle(),
        ] {
            if let Err(failure) = close(handle) {
                error.get_or_insert(failure);
            }
        }
        error.map_or(Ok(()), Err)
    }

    pub fn read(word: impl Fn(u64) -> u64) -> Option<Self> {
        let raw = [
            word(88),
            word(96),
            word(544),
            word(552),
            word(576),
            word(584),
        ];
        for (i, h) in raw.iter().enumerate() {
            Handle::from_raw(*h).ok()?;
            if raw[..i].contains(h) {
                return None;
            }
        }
        let pids = [word(176), word(184), word(560), word(592)];
        for (i, pid) in pids.iter().enumerate() {
            if *pid == 0
                || (pids[..i].contains(pid) && !(word(656) == 1 && i == 3 && *pid == pids[2]))
            {
                return None;
            }
        }
        // This app has no volume/document/key channel. Reject accidental legacy
        // document grants in this bootstrap rather than silently retaining them.
        if [word(48), word(56), word(64), word(72), word(80), word(168)]
            .iter()
            .any(|n| *n != 0)
            || word(656) > 1
            || word(568) == 0
            || word(600) == 0
            || word(608) == 0
            || !matches!(word(616), 1 | 2)
        {
            return None;
        }
        let send = |i| Some(SendEndpoint::from_handle(Handle::from_raw(raw[i]).ok()?));
        let recv = |i| Some(ReceiveEndpoint::from_handle(Handle::from_raw(raw[i]).ok()?));
        Some(Self {
            registry: send(0)?,
            control: recv(1)?,
            surface_send: send(2)?,
            surface_receive: recv(3)?,
            input_send: send(4)?,
            input_receive: recv(5)?,
            self_pid: pids[0],
            init_pid: pids[1],
            compositor_pid: pids[2],
            policy_pid: pids[3],
            surface_epoch: word(568),
            input_epoch: word(600),
            input_client: word(608),
            scale: word(616) as u32,
        })
    }

    /// Called only on an authenticated resume following retirement of both
    /// channels. The replacement cannot change the app or replay an old leaf.
    pub fn accepts_replacement(&self, next: &Self) -> bool {
        let old = [
            self.surface_send.handle(),
            self.surface_receive.handle(),
            self.input_send.handle(),
            self.input_receive.handle(),
        ];
        !(next.registry != self.registry
            || next.control != self.control
            || next.self_pid != self.self_pid
            || next.init_pid != self.init_pid
            || next.input_client != self.input_client
            || next.scale != self.scale
            || next.compositor_pid == self.compositor_pid
            || next.policy_pid == self.policy_pid
            || next.surface_epoch == self.surface_epoch
            || next.input_epoch == self.input_epoch
            || [
                next.surface_send.handle(),
                next.surface_receive.handle(),
                next.input_send.handle(),
                next.input_receive.handle(),
            ]
            .iter()
            .any(|handle| old.contains(handle)))
    }
}

/// A timed-out RPC does not imply peer death. Match the init recovery
/// budget and fail closed if a living peer never triggers a replacement.
#[derive(Default)]
pub struct RecoveryWait(Option<u64>);

impl RecoveryWait {
    pub fn expired(&mut self, now: u64) -> bool {
        let start = *self.0.get_or_insert(now);
        now < start || now - start > 6000
    }
}

/// Failures shared by the table, viewer and diagnostics presenters.
/// Rebinding keeps 60..62 for retirement and replacement validation
/// and 66..67 for application rebind and its deadline.
#[cfg(any(test, all(target_arch = "x86_64", target_os = "none")))]
#[derive(Clone, Copy)]
#[repr(u64)]
pub enum OpenStep {
    Surface = 5,
    Geometry = 6,
    Input = 7,
    Retained = 12,
}

#[cfg(any(test, all(target_arch = "x86_64", target_os = "none")))]
impl OpenStep {
    pub fn reopen_code(self) -> u64 {
        58 + self as u64
    }
}

#[cfg(test)]
mod tests {
    use super::{OpenStep, RecoveryWait};

    #[test]
    fn opening_and_rebinding_have_distinct_stage_codes() {
        let steps = [
            OpenStep::Surface,
            OpenStep::Geometry,
            OpenStep::Input,
            OpenStep::Retained,
        ];
        assert_eq!(steps.map(|step| step as u64), [5, 6, 7, 12]);
        assert_eq!(steps.map(OpenStep::reopen_code), [63, 64, 65, 70]);
    }

    #[test]
    fn slow_live_peer_cannot_extend_the_replacement_wait() {
        let mut wait = RecoveryWait::default();
        for tick in [50, 51, 6050] {
            assert!(!wait.expired(tick));
        }
        assert!(wait.expired(6051));
        assert!(wait.expired(0));
        let mut next = RecoveryWait::default();
        assert!(!next.expired(6052));
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub mod presentation {
    use super::{Bootstrap, OpenStep};
    use nieuw_os_input_client::{Binding, NativeTransport, Session as Input};
    use nieuw_os_sdk_runtime::{native, supports_ipc_wait, Error, ReceiveEndpoint, WaitCondition};
    use nieuw_os_surface_protocol::{client::Session as Surface, Geometry, RESIZE_EPOCH};

    pub struct Channels {
        pub input: Input<NativeTransport>,
        pub surface: Surface<NativeTransport>,
        pub geometry: Geometry,
    }

    /// The caller owns a fresh bootstrap. INFO authenticates the geometry
    /// before the input session can use its dimensions.
    pub fn open(config: &Bootstrap, retained: bool, polls: usize) -> Result<Channels, OpenStep> {
        let mut surface = Surface::new(
            NativeTransport,
            config.compositor_pid,
            config.surface_epoch,
            config.surface_send,
            config.surface_receive,
            polls,
        )
        .map_err(|_| OpenStep::Surface)?;
        let geometry = surface.geometry().map_err(|_| OpenStep::Geometry)?;
        if retained {
            surface.enable_retained().map_err(|_| OpenStep::Retained)?;
        }
        let input = Input::new(
            NativeTransport,
            Binding {
                epoch: config.input_epoch,
                service_pid: config.policy_pid,
                client_id: config.input_client,
                width: geometry.width,
                height: geometry.height,
                send: config.input_send,
                receive: config.input_receive,
            },
            polls,
        )
        .map_err(|_| OpenStep::Input)?;
        // Only the window compositor knows the base colour and the language.
        let input = if retained {
            input.with_window_theme()
        } else {
            input
        };
        Ok(Channels {
            input,
            surface,
            geometry,
        })
    }

    /// Only retained window sessions receive resize controls. Standalone sessions
    /// keep their original binding. Reuse the display and endpoints at a later epoch. `None`
    /// when a session was closed or the display ended meanwhile.
    #[allow(dead_code)] // Shared with fixed-size apps.
    pub fn resize(
        config: &mut Bootstrap,
        input: &mut Input<NativeTransport>,
        surface: &mut Surface<NativeTransport>,
        polls: usize,
    ) -> Option<Channels> {
        let next = Bootstrap {
            surface_epoch: config.surface_epoch.checked_add(RESIZE_EPOCH)?,
            input_epoch: config.input_epoch.checked_add(RESIZE_EPOCH)?,
            ..*config
        };
        // Reopening reuses the same endpoints. After release the old owners cannot
        // resume, even on failure. Only an authenticated replacement may recover.
        if !(input.release() & surface.release()) {
            return None;
        }
        let channels = open(&next, true, polls).ok()?;
        *config = next;
        Some(channels)
    }

    /// Between two turns of an app without work. Input wakes it, so this is only how long a
    /// lost message can hold up the app.
    const SLEEP_TICKS: u64 = 100;

    /// Like `end_turn`, but a quiet app sleeps until init speaks or the window compositor
    /// has input for it. `shown` is the keyboard focus the app draws, if it draws it.
    #[allow(dead_code)] // Shared with apps that still ask at every tick.
    pub fn end_turn_until_input(
        quiet: bool,
        control: ReceiveEndpoint,
        input: &mut Input<NativeTransport>,
        shown: Option<bool>,
    ) -> Result<(), Error> {
        // A session that broke here shows it again at the next peek.
        if !quiet
            || !supports_ipc_wait(native::abi_info()?)
            || !input.wake_me(shown).unwrap_or(false)
        {
            return end_turn(quiet, control);
        }
        sleep_until_input(control, input.binding().receive)
    }

    /// Only after the compositor took the request of `Session::wake_me`.
    pub fn sleep_until_input(
        control: ReceiveEndpoint,
        input: ReceiveEndpoint,
    ) -> Result<(), Error> {
        let until = native::monotonic_ticks()?
            .checked_add(SLEEP_TICKS)
            .ok_or(Error::InvalidReturn)?;
        let conditions = [control, input].map(WaitCondition::receive);
        match native::ipc_wait(&conditions, until) {
            Ok(_) => Ok(()),
            // The system took the channels of a display that ended. The next peek shows it.
            Err(_) => native::yield_now(),
        }
    }

    /// End one turn of a format app. A `quiet` turn found no input and has a
    /// complete frame on screen: it sleeps until init speaks or the next clock
    /// tick, because it did not ask the compositor to wake it (see `idle.rs`).
    pub fn end_turn(quiet: bool, control: ReceiveEndpoint) -> Result<(), Error> {
        if !quiet || !supports_ipc_wait(native::abi_info()?) {
            return native::yield_now();
        }
        let next = native::monotonic_ticks()?
            .checked_add(1)
            .ok_or(Error::InvalidReturn)?;
        native::ipc_wait(&[WaitCondition::receive(control)], next).map(drop)
    }
}
