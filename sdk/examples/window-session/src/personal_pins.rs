//! Personal quick controls write only allowlisted action IDs, never values,
//! arguments or capabilities. Unsupported records stay untouched until this UI
//! understands their full contents; filtering unknown IDs would lose future pins.
use crate::settings::{PinState, Settings, DEFAULT_PINS, PINNABLE};
use nieuw_os_sdk_runtime::preferences::{Binding, Client, Poll, Transport};
use zeroize::Zeroize;

const PREFIX: &[u8; 4] = b"PIN1";
type Pins = [u8; PINNABLE.len()];

pub struct PersonalPins<T: Transport> {
    client: Client<T>,
    binding: Option<Binding>,
    revision: u64,
    busy: bool,
    sent: Pins,
}

impl<T: Transport> PersonalPins<T> {
    pub fn new(transport: T) -> Self {
        Self {
            client: Client::new(transport),
            binding: None,
            revision: 0,
            busy: false,
            sent: [0; PINNABLE.len()],
        }
    }

    /// The caller checks the current authenticated principal each turn.
    /// Starting an operation and sending it always happen in different turns.
    pub(crate) fn turn(&mut self, settings: &mut Settings, binding: Option<Binding>) -> bool {
        if binding != self.binding {
            self.client.cancel();
            self.sent.zeroize();
            self.binding = binding;
            self.busy = false;
            self.revision = 0;
            settings.reset_personal(if binding.is_some() {
                PinState::Loading
            } else {
                PinState::Local
            });
            return true;
        }
        if binding.is_none() {
            return false;
        }
        if self.busy {
            match self.client.poll() {
                Ok(Poll::Pending) => return false,
                Ok(Poll::Read { .. }) => {
                    if let Some((revision, pins)) = self.loaded() {
                        self.revision = revision;
                        settings.pins = pins;
                        settings.pin_state = PinState::Ready;
                        self.busy = false;
                        return true;
                    }
                }
                Ok(Poll::Written { revision }) => {
                    self.revision = revision;
                    self.busy = false;
                    // More choices may have been made during the commit.
                    if settings.pins == self.sent {
                        settings.pin_state = PinState::Ready;
                    }
                    self.sent.zeroize();
                    return true;
                }
                Err(_) => {}
            }
        } else {
            let start = match settings.pin_state {
                PinState::Loading => self.client.read(),
                PinState::Saving => {
                    self.sent = settings.pins;
                    let mut data = [0; PREFIX.len() + PINNABLE.len()];
                    data[..PREFIX.len()].copy_from_slice(PREFIX);
                    data[PREFIX.len()..].copy_from_slice(&self.sent);
                    let result = self
                        .client
                        .write(self.revision, &data[..PREFIX.len() + settings.pins().len()]);
                    data.zeroize();
                    result
                }
                _ => return false,
            };
            if start.is_ok() {
                self.busy = true;
                return false;
            }
        }
        // Never repeat an uncertain commit or treat unreadable data as empty.
        self.client.cancel();
        self.sent.zeroize();
        self.busy = false;
        settings.reset_personal(PinState::Failed);
        true
    }

    fn loaded(&mut self) -> Option<(u64, Pins)> {
        let mut data = zeroize::Zeroizing::new([0; PREFIX.len() + PINNABLE.len()]);
        let (revision, length) = self.client.take_read(&mut data[..]).ok()?;
        let mut pins = [0; PINNABLE.len()];
        if revision == 0 && length == 0 {
            // Nothing was ever chosen. Without a single pin the record has its prefix.
            return Some((0, DEFAULT_PINS));
        }
        let ids = data[..length].strip_prefix(PREFIX)?;
        for (i, &id) in ids.iter().enumerate() {
            if ids[..i].contains(&id) || !PINNABLE.iter().any(|target| target.action() == id) {
                return None;
            }
        }
        pins[..ids.len()].copy_from_slice(ids);
        Some((revision, pins))
    }
}
#[cfg(test)]
mod tests;
