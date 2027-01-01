//! Canonical INP1 application replies. No unsafe enum casts or hardware decode.
use super::{Binding, KeyText, Offer, ProtocolError, Reply, ServiceError};
use nieuw_os_input_core::{
    wire::{Look, Operation, MAX_DOCUMENTS, REPLY, SIZE, TAG, TEXT, VERSION, WAKE_TAG},
    CancelReason, Event,
};
use nieuw_os_sdk_runtime::Received;
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey};

fn u64at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}
fn u32at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
fn i16at(bytes: &[u8], at: usize) -> i16 {
    i16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}
fn zeros(bytes: &[u8]) -> bool {
    bytes.iter().all(|value| *value == 0)
}

// Explicit supported physical-key variants. Matching their public repr values
// is safe even if declaration order changes; unknown values never transmute.
const KEYS: &[PhysicalKey] = &[
    PhysicalKey::Escape,
    PhysicalKey::Digit1,
    PhysicalKey::Digit2,
    PhysicalKey::Digit3,
    PhysicalKey::Digit4,
    PhysicalKey::Digit5,
    PhysicalKey::Digit6,
    PhysicalKey::Digit7,
    PhysicalKey::Digit8,
    PhysicalKey::Digit9,
    PhysicalKey::Digit0,
    PhysicalKey::Minus,
    PhysicalKey::Equal,
    PhysicalKey::Backspace,
    PhysicalKey::Tab,
    PhysicalKey::Q,
    PhysicalKey::W,
    PhysicalKey::E,
    PhysicalKey::R,
    PhysicalKey::T,
    PhysicalKey::Y,
    PhysicalKey::U,
    PhysicalKey::I,
    PhysicalKey::O,
    PhysicalKey::P,
    PhysicalKey::LeftBracket,
    PhysicalKey::RightBracket,
    PhysicalKey::Enter,
    PhysicalKey::LeftControl,
    PhysicalKey::A,
    PhysicalKey::S,
    PhysicalKey::D,
    PhysicalKey::F,
    PhysicalKey::G,
    PhysicalKey::H,
    PhysicalKey::J,
    PhysicalKey::K,
    PhysicalKey::L,
    PhysicalKey::Semicolon,
    PhysicalKey::Quote,
    PhysicalKey::Backquote,
    PhysicalKey::LeftShift,
    PhysicalKey::Backslash,
    PhysicalKey::Z,
    PhysicalKey::X,
    PhysicalKey::C,
    PhysicalKey::V,
    PhysicalKey::B,
    PhysicalKey::N,
    PhysicalKey::M,
    PhysicalKey::Comma,
    PhysicalKey::Period,
    PhysicalKey::Slash,
    PhysicalKey::RightShift,
    PhysicalKey::KeypadMultiply,
    PhysicalKey::LeftAlt,
    PhysicalKey::Space,
    PhysicalKey::CapsLock,
    PhysicalKey::F1,
    PhysicalKey::F2,
    PhysicalKey::F3,
    PhysicalKey::F4,
    PhysicalKey::F5,
    PhysicalKey::F6,
    PhysicalKey::F7,
    PhysicalKey::F8,
    PhysicalKey::F9,
    PhysicalKey::F10,
    PhysicalKey::NumLock,
    PhysicalKey::ScrollLock,
    PhysicalKey::Keypad7,
    PhysicalKey::Keypad8,
    PhysicalKey::Keypad9,
    PhysicalKey::KeypadSubtract,
    PhysicalKey::Keypad4,
    PhysicalKey::Keypad5,
    PhysicalKey::Keypad6,
    PhysicalKey::KeypadAdd,
    PhysicalKey::Keypad1,
    PhysicalKey::Keypad2,
    PhysicalKey::Keypad3,
    PhysicalKey::Keypad0,
    PhysicalKey::KeypadDecimal,
    PhysicalKey::IsoBackslash,
    PhysicalKey::F11,
    PhysicalKey::F12,
    PhysicalKey::KeypadEnter,
    PhysicalKey::RightControl,
    PhysicalKey::KeypadDivide,
    PhysicalKey::PrintScreen,
    PhysicalKey::RightAlt,
    PhysicalKey::Home,
    PhysicalKey::Up,
    PhysicalKey::PageUp,
    PhysicalKey::Left,
    PhysicalKey::Right,
    PhysicalKey::End,
    PhysicalKey::Down,
    PhysicalKey::PageDown,
    PhysicalKey::Insert,
    PhysicalKey::Delete,
    PhysicalKey::LeftSuper,
    PhysicalKey::RightSuper,
    PhysicalKey::Pause,
    PhysicalKey::Break,
    PhysicalKey::SysRq,
    PhysicalKey::Menu,
];
fn text(bytes: &[u8]) -> Option<KeyText> {
    let text = KeyText(bytes[..6].try_into().ok()?);
    let length = text.as_str().len();
    let plain = !text.as_str().chars().any(char::is_control);
    (plain && zeros(&bytes[length..])).then_some(text)
}
fn key(value: u8) -> Result<PhysicalKey, ProtocolError> {
    KEYS.iter()
        .copied()
        .find(|key| *key as u8 == value)
        .ok_or(ProtocolError::Event)
}
fn status(value: u64) -> Option<ServiceError> {
    Some(match value {
        2 => ServiceError::Configuration,
        3 => ServiceError::Access,
        4 => ServiceError::UnexpectedCaps,
        5 => ServiceError::Malformed,
        6 => ServiceError::WrongEpoch,
        7 => ServiceError::WrongRole,
        8 => ServiceError::StaleRequest,
        9 => ServiceError::UnknownClient,
        10 => ServiceError::ActorDead,
        11 => ServiceError::NotSynchronized,
        12 => ServiceError::StreamLost,
        13 => ServiceError::ControllerFault,
        14 => ServiceError::DecodeFault,
        15 => ServiceError::QueueFull,
        16 => ServiceError::StaleAck,
        17 => ServiceError::CounterExhausted,
        18 => ServiceError::Halted,
        _ => return None,
    })
}
fn modifiers(bits: u16) -> KeyboardModifiers {
    KeyboardModifiers {
        left_shift: bits & 1 != 0,
        right_shift: bits & 2 != 0,
        left_control: bits & 4 != 0,
        right_control: bits & 8 != 0,
        left_alt: bits & 16 != 0,
        right_alt: bits & 32 != 0,
        left_super: bits & 64 != 0,
        right_super: bits & 128 != 0,
        caps_lock: bits & 256 != 0,
        num_lock: bits & 512 != 0,
        scroll_lock: bits & 1024 != 0,
    }
}

/// It may stand before the answer that the app now waits for, also after another window size.
pub(super) fn is_wake(message: &Received, binding: Binding) -> bool {
    message.tag() == WAKE_TAG && message.sender() == binding.service_pid && message.cap_count() == 0
}

/// Not inlined: that costs an app with a fixed code budget about 400 bytes.
#[inline(never)]
pub(super) fn decode(
    message: &Received,
    binding: Binding,
    operation: Operation,
    id: u64,
) -> Result<Reply, ProtocolError> {
    if message.sender() != binding.service_pid || message.tag() != TAG || message.cap_count() != 0 {
        return Err(ProtocolError::Envelope);
    }
    // The fixed length saves an app with a fixed code budget about 690 bytes of checks.
    let Ok(b) = <&[u8; SIZE]>::try_from(message.payload()) else {
        return Err(ProtocolError::Envelope);
    };
    if &b[..4] != b"INP1"
        || u16::from_le_bytes([b[4], b[5]]) != VERSION
        || u16::from_le_bytes([b[6], b[7]]) != operation as u16 | REPLY
        || u64at(b, 8) != id
        || u64at(b, 16) != binding.epoch
        || u64at(b, 32) != binding.client_id
    {
        return Err(ProtocolError::Header);
    }
    let result = u64at(b, 24);
    if result == 1 && matches!(operation, Operation::PeekLookFocus | Operation::PeekText) {
        if b[40] > 1 || !zeros(&b[41..]) {
            return Err(ProtocolError::Body);
        }
        return Ok(Reply::Empty(Some(b[40] == 1)));
    }
    if result != 0 {
        if !zeros(&b[40..]) {
            return Err(ProtocolError::Body);
        }
        return if result == 1 && operation.is_peek() {
            Ok(Reply::Empty(None))
        } else {
            status(result)
                .map(Reply::Failure)
                .ok_or(ProtocolError::Body)
        };
    }
    if operation == Operation::Ack {
        return if zeros(&b[40..]) {
            Ok(Reply::Acknowledged)
        } else {
            Err(ProtocolError::Body)
        };
    }
    let sequence = u64at(b, 48);
    let generation = u64at(b, 56);
    if sequence == 0 || generation == 0 || !zeros(&b[72..]) {
        return Err(ProtocolError::Body);
    }
    let mut look = Look::default();
    let mut typed = (operation == Operation::PeekText).then(KeyText::default);
    let event = match b[40] {
        1 => {
            if let Some(typed) = &mut typed {
                *typed = text(&b[TEXT]).ok_or(ProtocolError::Body)?;
            }
            if b[43] != 0
                || !zeros(&b[46..48])
                || !(typed.is_some() && matches!(b[41], 1 | 2) || zeros(&b[TEXT]))
            {
                return Err(ProtocolError::Body);
            }
            let action = match b[41] {
                1 => KeyAction::Press,
                2 => KeyAction::Repeat,
                3 => KeyAction::Release,
                4 => KeyAction::Pulse,
                _ => return Err(ProtocolError::Event),
            };
            let key = key(b[42])?;
            if (action == KeyAction::Pulse) != (key == PhysicalKey::Pause) {
                return Err(ProtocolError::Event);
            }
            let bits = u16::from_le_bytes([b[44], b[45]]);
            if bits & !0x07ff != 0 {
                return Err(ProtocolError::Event);
            }
            Event::Key(KeyboardEvent {
                key,
                action,
                modifiers: modifiers(bits),
            })
        }
        2 => {
            if b[41] & !3 != 0 {
                return Err(ProtocolError::Event);
            }
            let buttons = MouseButtons::checked(b[42]).ok_or(ProtocolError::Event)?;
            let changed = MouseButtons::checked(b[43]).ok_or(ProtocolError::Event)?;
            let dx = i16at(b, 44);
            let dy = i16at(b, 46);
            let x_overflow = b[41] & 1 != 0;
            let y_overflow = b[41] & 2 != 0;
            let x = u32at(b, 64);
            let y = u32at(b, 68);
            if !(-256..=255).contains(&dx)
                || !(-256..=255).contains(&dy)
                || (x_overflow && dx != 0)
                || (y_overflow && dy != 0)
                || x >= binding.width
                || y >= binding.height
            {
                return Err(ProtocolError::Event);
            }
            Event::Mouse {
                input: MouseEvent {
                    dx,
                    dy,
                    buttons,
                    changed,
                    x_overflow,
                    y_overflow,
                },
                x,
                y,
            }
        }
        3 => {
            if !zeros(&b[42..48]) || !zeros(&b[64..]) {
                return Err(ProtocolError::Body);
            }
            Event::Cancel(match b[41] {
                1 => CancelReason::FocusLost,
                2 => CancelReason::SourceLost,
                3 => CancelReason::QueueFull,
                4 => CancelReason::Resync,
                5 => CancelReason::SourceDead,
                6 => CancelReason::CompositorDead,
                _ => return Err(ProtocolError::Event),
            })
        }
        4 => {
            if !zeros(&b[41..48]) || !zeros(&b[64..]) {
                return Err(ProtocolError::Body);
            }
            Event::PointerLeave
        }
        5 => {
            if b[41] > 1 {
                return Err(ProtocolError::Body);
            }
            if matches!(
                operation,
                Operation::PeekLook | Operation::PeekLookFocus | Operation::PeekText
            ) {
                look = Look::decode(b[Look::AT].try_into().unwrap())
                    .map_err(|_| ProtocolError::Body)?;
                if !zeros(&b[42..48]) || (look.light && b[41] == 1) {
                    return Err(ProtocolError::Body);
                }
            } else {
                let themed = operation == Operation::PeekTheme;
                let language = &b[43..45];
                if b[42] > u8::from(themed && b[41] == 0)
                    || !(zeros(language) || themed && language.iter().all(u8::is_ascii_lowercase))
                    || !zeros(&b[45..48])
                    || !zeros(&b[64..])
                {
                    return Err(ProtocolError::Body);
                }
                look.light = b[42] == 1;
                look.language = [b[43], b[44]];
            }
            Event::Appearance {
                high_contrast: b[41] == 1,
            }
        }
        6 => {
            let list = u64at(b, 64);
            if list == 0 || b[41] > MAX_DOCUMENTS || !zeros(&b[42..48]) {
                return Err(ProtocolError::Body);
            }
            Event::Documents { list, line: b[41] }
        }
        _ => return Err(ProtocolError::Event),
    };
    Ok(Reply::Event(Offer {
        epoch: binding.epoch,
        sequence,
        generation,
        look,
        text: typed,
        event,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use capability_core::Message;
    use nieuw_os_input_core::wire::{self, Request};
    use nieuw_os_sdk_runtime::{Handle, ReceiveEndpoint, SendEndpoint};

    fn binding() -> Binding {
        Binding {
            epoch: 7,
            service_pid: 10,
            client_id: 4,
            width: 1280,
            height: 720,
            send: SendEndpoint::from_handle(Handle::from_raw((1 << 32) | 1).unwrap()),
            receive: ReceiveEndpoint::from_handle(Handle::from_raw((1 << 32) | 2).unwrap()),
        }
    }

    fn response() -> Message {
        let mut message = Message::new();
        message.sender_pid = 10;
        message.tag = TAG;
        message.len = SIZE as u32;
        message.data[..SIZE].copy_from_slice(&wire::response(
            Request {
                operation: Operation::Peek,
                id: 1,
                epoch: 7,
                arg0: 0,
                arg1: 0,
            },
            4,
            Some((2, 3, Event::PointerLeave)),
        ));
        message
    }

    fn parse(message: &Message) -> Result<Reply, ProtocolError> {
        decode(
            &Received::from_bytes(message.encode(), u64::from(message.len)).unwrap(),
            binding(),
            Operation::Peek,
            1,
        )
    }

    #[test]
    fn pointer_leave_has_no_coordinates_buttons_or_authority_payload() {
        let message = response();
        let Reply::Event(offer) = parse(&message).unwrap() else {
            panic!("Expected pointer-leave offer");
        };
        assert_eq!(offer.event(), Event::PointerLeave);
        assert_eq!((offer.sequence(), offer.generation()), (2, 3));
        for offset in (41..48).chain(64..SIZE) {
            let mut malformed = message;
            malformed.data[offset] = 1;
            assert!(parse(&malformed).is_err(), "Accepted payload byte {offset}");
        }
    }

    /// An appearance with this look, and how an app that asked for one reads it.
    fn dressed(contrast: u8, look: [u8; 8]) -> Message {
        let mut message = response();
        message.data[6..8].copy_from_slice(&(Operation::PeekLook as u16 | REPLY).to_le_bytes());
        message.data[40] = 5;
        message.data[41] = contrast;
        message.data[Look::AT].copy_from_slice(&look);
        message
    }
    fn seen(message: &Message) -> Result<Offer, ProtocolError> {
        let received = Received::from_bytes(message.encode(), u64::from(message.len)).unwrap();
        match decode(&received, binding(), Operation::PeekLook, 1)? {
            Reply::Event(offer) => Ok(offer),
            _ => panic!("Expected an appearance"),
        }
    }
    const DUTCH: Look = Look {
        light: true,
        reduced_motion: true,
        language: *b"nl",
        text_percent: 150,
    };
    #[test]
    fn focus_is_a_snapshot_not_an_offer_or_a_cached_property() {
        use crate::{Outgoing, Peek, RuntimeError, Session, Transport};

        struct Window(Option<Received>);
        impl Transport for Window {
            fn send(&mut self, _: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
                let sent = Message::decode(message.as_bytes()).unwrap();
                let request = Request::decode_window(&sent.data[..SIZE], binding().epoch).unwrap();
                assert_eq!(request.operation, Operation::PeekLookFocus);
                let mut reply = response();
                let event = (request.id == 2).then_some((1, 1, Event::PointerLeave));
                reply.data[..SIZE].copy_from_slice(&wire::response(
                    request,
                    binding().client_id,
                    event,
                ));
                if request.id == 1 {
                    reply.data[40] = 1;
                }
                self.0 = Some(Received::from_bytes(reply.encode(), SIZE as u64)?);
                Ok(())
            }
            fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
                Ok(self.0.take().unwrap())
            }
            fn yield_now(&mut self) -> Result<(), RuntimeError> {
                panic!("unexpected retry")
            }
            fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
                Ok(())
            }
        }

        let mut session = Session::new(Window(None), binding(), 2)
            .unwrap()
            .with_window_look_focus();
        assert_eq!(
            session.peek_with_focus().unwrap(),
            (Peek::Empty, Some(true))
        );
        assert!(matches!(
            session.peek_with_focus(),
            Ok((Peek::Offer(_), None))
        ));
        assert_eq!(
            session.peek_with_focus(),
            Err(crate::Error::OutstandingOffer)
        );
    }

    #[test]
    fn only_a_bound_empty_focus_reply_can_carry_a_focus_bit() {
        let read = |message: &Message, op| {
            let received = Received::from_bytes(message.encode(), u64::from(message.len)).unwrap();
            decode(&received, binding(), op, 1)
        };
        let empty = |op| {
            let mut message = response();
            message.data[6..8].copy_from_slice(&(op as u16 | REPLY).to_le_bytes());
            message.data[24] = 1;
            message.data[40..SIZE].fill(0);
            message
        };
        for op in [Operation::Peek, Operation::PeekTheme, Operation::PeekLook] {
            let mut message = empty(op);
            assert!(matches!(read(&message, op), Ok(Reply::Empty(None))));
            message.data[40] = 1;
            assert!(matches!(read(&message, op), Err(ProtocolError::Body)));
        }
        for op in [Operation::PeekLookFocus, Operation::PeekText] {
            let mut message = empty(op);
            for focus in [false, true] {
                message.data[40] = u8::from(focus);
                assert!(matches!(read(&message, op), Ok(Reply::Empty(Some(bit))) if bit == focus));
            }
            for offset in [6, 8, 16, 24, 32].into_iter().chain(40..SIZE) {
                let mut bad = message;
                bad.data[offset] += 1;
                assert!(read(&bad, op).is_err(), "accepted invalid byte {offset}");
            }
            let mut appearance = dressed(0, DUTCH.encode());
            appearance.data[6..8].copy_from_slice(&(op as u16 | REPLY).to_le_bytes());
            assert!(
                matches!(read(&appearance, op), Ok(Reply::Event(offer)) if offer.look == DUTCH)
            );
        }
    }

    #[test]
    fn a_key_has_only_whole_printable_text() {
        let read = |op: Operation, action: u8, text: &[u8]| -> Result<_, ProtocolError> {
            let mut message = response();
            message.data[6..8].copy_from_slice(&(op as u16 | REPLY).to_le_bytes());
            message.data[40..43].copy_from_slice(&[1, action, PhysicalKey::E as u8]);
            message.data[TEXT.start..][..text.len()].copy_from_slice(text);
            let received = Received::from_bytes(message.encode(), u64::from(message.len)).unwrap();
            match decode(&received, binding(), op, 1)? {
                Reply::Event(offer) => Ok(offer.text()),
                _ => panic!("Expected a key"),
            }
        };
        let op = Operation::PeekText;
        for text in ["", "e", "ê", "^e", "€", "€€"] {
            for action in [1, 2] {
                let offer = read(op, action, text.as_bytes());
                assert_eq!(offer.unwrap().as_str(), text);
            }
            assert_eq!(read(op, 3, text.as_bytes()).is_ok(), text.is_empty());
            let old = read(Operation::PeekLookFocus, 1, text.as_bytes());
            assert_eq!(old.is_ok(), text.is_empty());
        }
        for bad in [
            &b"\n"[..],
            b"\x7f",
            &[0xc3],
            &[0xff],
            b"a\0b",
            b"\0a",
            b"abcdefg",
            &[0, 0, 0, 0, 0, 0, 0, 1],
            &[0xc2, 0x85],
        ] {
            assert!(read(op, 1, bad).is_err(), "{bad:?}");
        }
        // A service without layouts: US English, and nothing at a release.
        assert_eq!(read(Operation::Peek, 1, b"").unwrap().as_str(), "e");
        assert_eq!(read(Operation::Peek, 3, b"").unwrap().as_str(), "");
    }

    #[test]
    fn a_look_reaches_only_an_app_that_asked_for_it() {
        let message = dressed(0, DUTCH.encode());
        assert!(parse(&message).is_err());
        let offer = seen(&message).unwrap();
        assert!(offer.light() && offer.reduced_motion());
        assert_eq!((offer.language(), offer.text_percent()), (Some("nl"), 150));
        // The same bytes in an answer to the plain request.
        let mut plain = message;
        plain.data[6..8].copy_from_slice(&(Operation::Peek as u16 | REPLY).to_le_bytes());
        assert!(parse(&plain).is_err());
        // Light beside contrast, unknown flags, the free byte, letters and other fields.
        for (at, value) in [
            (41, 1),
            (41, 2),
            (42, 1),
            (43, 1),
            (47, 1),
            (64, 0),
            (64, 2),
            (65, 7),
            (66, 4),
            (67, 1),
            (68, 0),
            (69, b'L'),
            (72, 1),
            (95, 1),
            (40, 4),
        ] {
            let mut bad = message;
            bad.data[at] = value;
            assert!(seen(&bad).is_err(), "byte {at} as {value}");
        }
    }
    #[test]
    fn unknown_text_size_is_100() {
        for percent in [0, 99, 101, 175, 300, u16::MAX] {
            let odd = Look {
                text_percent: percent,
                ..DUTCH
            };
            let offer = seen(&dressed(0, odd.encode())).unwrap();
            assert_eq!((offer.text_percent(), offer.language()), (100, Some("nl")));
        }
    }

    #[test]
    fn light_requires_a_matching_window_peek_and_standard_contrast() {
        let mut message = response();
        message.data[40] = 5;
        message.data[42] = 1;
        assert!(parse(&message).is_err());
        let themed = |m: &Message| {
            decode(
                &Received::from_bytes(m.encode(), u64::from(m.len)).unwrap(),
                binding(),
                Operation::PeekTheme,
                1,
            )
        };
        assert!(themed(&message).is_err());
        message.data[6..8].copy_from_slice(&(Operation::PeekTheme as u16 | REPLY).to_le_bytes());
        assert!(parse(&message).is_err());
        let Reply::Event(offer) = themed(&message).unwrap() else {
            panic!()
        };
        assert!(offer.light());
        assert_eq!(offer.language(), None);
        assert_eq!(
            offer.event(),
            Event::Appearance {
                high_contrast: false
            }
        );
        for (offset, value) in [(41, 1), (42, 2), (43, 1), (64, 1), (40, 4)] {
            let mut bad = message;
            bad.data[offset] = value;
            assert!(themed(&bad).is_err());
        }
    }
    #[test]
    fn a_language_requires_a_matching_window_peek_and_two_small_letters() {
        for contrast in [0, 1] {
            let mut message = response();
            message.data[40] = 5;
            message.data[41] = contrast;
            message.data[43..45].copy_from_slice(b"nl");
            assert!(parse(&message).is_err());
            message.data[6..8]
                .copy_from_slice(&(Operation::PeekTheme as u16 | REPLY).to_le_bytes());
            let themed = |m: &Message| {
                decode(
                    &Received::from_bytes(m.encode(), u64::from(m.len)).unwrap(),
                    binding(),
                    Operation::PeekTheme,
                    1,
                )
            };
            let Reply::Event(offer) = themed(&message).unwrap() else {
                panic!()
            };
            assert_eq!(offer.language(), Some("nl"));
            for (offset, value) in [(43, 0), (44, 0), (43, b'N'), (44, 0xff), (45, 1), (40, 4)] {
                let mut bad = message;
                bad.data[offset] = value;
                assert!(themed(&bad).is_err());
            }
        }
    }
    #[test]
    fn a_wake_message_is_skipped_and_never_taken_for_an_answer() {
        use crate::{Outgoing, Peek, RuntimeError, Session, Transport};
        extern crate alloc;
        use alloc::collections::VecDeque;

        /// Answers a peek with "empty", with this message in front of it.
        #[derive(Default)]
        struct Window {
            queue: VecDeque<Received>,
            front: Option<Received>,
            sent: VecDeque<Request>,
            full: bool,
        }
        impl Transport for Window {
            fn send(&mut self, _: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
                if self.full {
                    return Err(RuntimeError::Kernel(-8));
                }
                let sent = Message::decode(message.as_bytes()).unwrap();
                let request = Request::decode_window(&sent.data[..SIZE], binding().epoch).unwrap();
                self.sent.push_back(request);
                if request.operation.is_peek() {
                    self.queue.extend(self.front.take());
                    self.queue.push_back(message_of(request));
                }
                Ok(())
            }
            fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
                Ok(self.queue.pop_front().unwrap())
            }
            fn yield_now(&mut self) -> Result<(), RuntimeError> {
                panic!("unexpected retry")
            }
            fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
                Ok(())
            }
        }
        fn message_of(request: Request) -> Received {
            let mut reply = response();
            reply.data[..SIZE].copy_from_slice(&wire::response(request, 4, None));
            Received::from_bytes(reply.encode(), SIZE as u64).unwrap()
        }
        let wake = |sender| {
            let mut message = Message::new();
            message.sender_pid = sender;
            message.tag = WAKE_TAG;
            Received::from_bytes(message.encode(), 0).unwrap()
        };
        let session = |front: Option<Received>| {
            let window = Window {
                front,
                ..Window::default()
            };
            Session::new(window, binding(), 4)
                .unwrap()
                .with_window_look_focus()
        };

        let mut app = session(None);
        assert_eq!(app.peek(), Ok(Peek::Empty));
        assert_eq!(app.wake_me(Some(true)), Ok(true));
        assert_eq!(app.wake_me(None), Ok(true));
        app.transport.front = Some(wake(10));
        assert_eq!(app.peek(), Ok(Peek::Empty));
        let sent: alloc::vec::Vec<_> = app.transport.sent.iter().map(|r| (r.id, r.arg0)).collect();
        assert_eq!(sent, [(1, 0), (2, 1), (3, wire::ANY_FOCUS), (4, 0)]);
        app.transport.full = true;
        assert_eq!(app.wake_me(None), Ok(false));

        // Only the compositor wakes an app.
        let mut other = session(Some(wake(11)));
        assert!(other.peek().is_err());
        assert!(other.is_closed());
        // A session that peeks without the look has no compositor that would wake it.
        let mut plain = Session::new(Window::default(), binding(), 4).unwrap();
        assert_eq!(plain.wake_me(None), Ok(false));
        assert!(plain.transport.sent.is_empty());
        // The compositor is such a session, and asks the input service.
        assert_eq!(plain.wake_compositor(), Ok(true));
        assert_eq!(plain.transport.sent[0].arg0, wire::ANY_FOCUS);
    }
    #[test]
    fn a_question_about_documents_names_a_list_and_at_most_one_line() {
        let request = Request {
            operation: Operation::Peek,
            id: 1,
            epoch: 7,
            arg0: 0,
            arg1: 0,
        };
        for line in 0..=u8::MAX {
            let mut message = response();
            let event = Event::Documents { list: 9, line };
            let encoded = wire::response(request, 4, Some((2, 3, event)));
            message.data[..SIZE].copy_from_slice(&encoded);
            match parse(&message) {
                Ok(Reply::Event(offer)) => assert!(line <= 6 && offer.event() == event),
                _ => assert!(line > 6),
            }
            for offset in (42..48).chain(72..SIZE) {
                let mut malformed = message;
                malformed.data[offset] = 1;
                assert!(parse(&malformed).is_err(), "Accepted payload byte {offset}");
            }
            message.data[64..72].fill(0);
            assert!(parse(&message).is_err());
        }
    }
    #[test]
    fn appearance_carries_only_the_contrast_bit() {
        for high_contrast in [false, true] {
            let mut message = response();
            message.data[40] = 5;
            message.data[41] = u8::from(high_contrast);
            let request = Request {
                operation: Operation::Peek,
                id: 1,
                epoch: 7,
                arg0: 0,
                arg1: 0,
            };
            let encoded = wire::response(
                request,
                4,
                Some((2, 3, Event::Appearance { high_contrast })),
            );
            assert_eq!(&message.data[..SIZE], &encoded[..]);
            let Reply::Event(offer) = parse(&message).unwrap() else {
                panic!("Expected appearance offer");
            };
            assert_eq!(offer.event(), Event::Appearance { high_contrast });
            for offset in (42..48).chain(64..SIZE) {
                let mut malformed = message;
                malformed.data[offset] = 1;
                assert!(parse(&malformed).is_err(), "Accepted payload byte {offset}");
            }
        }
        let mut message = response();
        message.data[40] = 5;
        message.data[41] = 2;
        assert!(parse(&message).is_err());
    }

    #[test]
    fn pointer_leave_keeps_existing_sender_correlation_and_type_checks() {
        let mut message = response();
        message.sender_pid = 11;
        assert!(matches!(parse(&message), Err(ProtocolError::Envelope)));
        message = response();
        message.data[8] = 2;
        assert!(parse(&message).is_err());
        message = response();
        message.data[40] = 7;
        assert!(matches!(parse(&message), Err(ProtocolError::Event)));
    }
}
