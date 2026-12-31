//! The whole screen when no keyboard or mouse works (#1854). It has no button, because
//! nobody can press one, and closes by itself when input works. When only USB is off, Settings
//! gives the same reason.
use crate::shell::Chrome;
use nieuw_os_graphics::{
    text::{labels::UI, Font, Size, Weight},
    Canvas, Rect,
};
use ui_core::semantics::{Live, Node, Rect as Bounds, Role, States};

/// Word of the startup page, written by the kernel (kernel/src/m2/m3/window_input.rs): zero, or
/// [`MISSING`] or [`USB_OFF`] with the number of the reason.
pub const FACT: u64 = 952;
/// Report word: what this screen shows, in the same form. The kernel prints it.
pub const REPORT: u64 = 960;
pub const MISSING: u64 = 1 << 8;
/// USB is off, but this screen is not needed for it.
pub const USB_OFF: u64 = 1 << 9;
/// USB works, but nothing usable is connected. The other numbers are the codes U0 to U11.
pub const NOTHING_CONNECTED: u8 = 12;
/// A keyboard at a USB port is found a moment after the older kind turned out to be absent.
const PATIENCE_TICKS: u64 = 300;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoInput {
    /// What the kernel says, and since when input is missing.
    fact: Option<(u8, u64)>,
    shown: Option<u8>,
    /// An installation writes to a drive, so the computer has to stay on.
    writing: bool,
}
impl NoInput {
    /// Follows the word of the kernel. Returns whether the picture changes.
    pub fn follow(&mut self, word: u64, now: u64, writing: bool) -> bool {
        let reason = (word & !0xff == MISSING).then_some(word as u8);
        let since = self.fact.map_or(now, |(_, since)| since);
        self.fact = reason.map(|reason| (reason, since));
        let shown = reason.filter(|_| now.saturating_sub(since) >= PATIENCE_TICKS);
        let before = (self.shown, self.writing);
        (self.shown, self.writing) = (shown, writing && shown.is_some());
        before != (self.shown, self.writing)
    }
    pub fn shown(&self) -> Option<u8> {
        self.shown
    }
    pub fn report(&self) -> u64 {
        self.shown.map_or(0, |reason| MISSING | u64::from(reason))
    }
}

/// The number of the reason when USB is off, whatever else gives input.
pub fn usb_off(word: u64) -> Option<u8> {
    let off = matches!(word & !0xff, MISSING | USB_OFF);
    Some(word as u8).filter(|reason| off && *reason < NOTHING_CONNECTED)
}

/// Where U10 has only this cause: a trial installation, and the try desktop, which has no disk.
const KEPT_OFF: bool = crate::shell::TRIAL || crate::shell::TRY;

/// Why USB gives no input: the rule behind it, the reason, what to do, and the code.
pub(crate) fn usb(reason: u8) -> [&'static str; 4] {
    let later = UI.usb_later();
    let (why, what, code) = match reason {
        1 => (UI.usb_u1_why(), UI.usb_u1_do(), "U1"),
        2 => (UI.usb_u2_why(), later, "U2"),
        3 => (UI.usb_u3_why(), later, "U3"),
        4 => (UI.usb_u4_why(), later, "U4"),
        5 => (UI.usb_u5_why(), later, "U5"),
        6 => (UI.usb_u6_why(), later, "U6"),
        7 => (UI.usb_u7_why(), UI.ins_off_and_on(), "U7"),
        8 => (UI.usb_u8_why(), later, "U8"),
        9 => (UI.usb_u9_why(), later, "U9"),
        10 if KEPT_OFF => (UI.usb_trial_why(), later, "U10"),
        10 => (UI.usb_u10_why(), later, "U10"),
        11 => (UI.usb_u11_why(), later, "U11"),
        NOTHING_CONNECTED => (UI.no_input_found(), UI.no_input_connect(), ""),
        _ => (UI.usb_u0_why(), UI.ins_off_and_on(), "U0"),
    };
    // Not where the protection has nothing to do with it, or nobody knows.
    let rule = match reason {
        10 if KEPT_OFF => "",
        1..=6 | 10 => UI.usb_rule(),
        _ => "",
    };
    [rule, why, what, code]
}

/// The title, why, what to do, how to turn the computer off, and the code.
fn paragraphs(NoInput { shown, writing, .. }: NoInput) -> [&'static str; 6] {
    let reason = shown.unwrap_or(0);
    let off = if writing {
        UI.ins_leave_on()
    } else {
        UI.no_input_off()
    };
    let [rule, why, what, code] = usb(reason);
    // Each step for USB needs a restart, which would break off the installation.
    let what = if writing && reason != NOTHING_CONNECTED {
        ""
    } else {
        what
    };
    [UI.no_input(), rule, why, what, off, code]
}

const MARGIN: u32 = 40;
/// A longer line is hard to read.
const WIDEST: u32 = 640;

/// Each line of the screen as large as fits: its paragraph, place, text and font.
fn lines(
    page: NoInput,
    (width, height, scale): (u32, u32, u32),
    out: &mut dyn FnMut(usize, Rect, &'static str, Font),
) {
    let texts = paragraphs(page);
    for percent in [200, 175, 150, 125, 100] {
        let title = Font::new(Size::Title, Weight::Semibold, scale == 2).percent(percent);
        let body = Font::new(Size::Body, Weight::Regular, scale == 2).percent(percent);
        let bold = Font::new(Size::Body, Weight::Semibold, scale == 2).percent(percent);
        let font = |n| match n {
            0 => title,
            5 => bold,
            _ => body,
        };
        let room = width.saturating_sub(2 * MARGIN * scale);
        let column = room.min(WIDEST * scale * u32::from(percent) / 100);
        let place = |top: i32, each: &mut dyn FnMut(usize, Rect, &'static str, Font)| {
            let (mut y, mut fits) = (top, true);
            for (n, text) in texts.into_iter().enumerate().filter(|(_, t)| !t.is_empty()) {
                let font = font(n);
                crate::install::render::wrap(font, text, column, |line| {
                    let ink = font.measure(line);
                    fits &= ink <= column;
                    let x = (width - column) as i32 / 2;
                    each(n, Rect::new(x, y, ink, font.height()), line, font);
                    y += font.height() as i32;
                });
                y += body.height() as i32 / 2;
            }
            (y - body.height() as i32 / 2, fits)
        };
        let (used, fits) = place(0, &mut |_, _, _, _| {});
        let top = (height as i32 - used) / 2;
        if percent > 100 && (!fits || top < (MARGIN * scale) as i32) {
            continue;
        }
        place(top.max(0), out);
        return;
    }
}

pub fn draw(page: NoInput, c: &mut Canvas<'_>, screen: (u32, u32, u32), k: Chrome) {
    c.fill_rect(Rect::new(0, 0, screen.0, screen.1), k.palette.background);
    lines(page, screen, &mut |_, at, text, font| {
        c.text(at.x, at.y, text, font, k.palette.text);
    });
}

/// The same screen for assistive technology: an alert, and one node for each paragraph.
pub fn semantics(page: NoInput, screen: (u32, u32, u32)) -> ([Node<'static>; 7], usize) {
    let texts = paragraphs(page);
    let mut nodes = [Node::default(); 7];
    nodes[0] = Node {
        id: 1,
        role: Role::Window,
        states: States::ENABLED,
        label: texts[0],
        bounds: Bounds {
            x: 0,
            y: 0,
            width: screen.0,
            height: screen.1,
        },
        ..Node::default()
    };
    let mut count = 1;
    let mut last = None;
    lines(page, screen, &mut |n, at, _, _| {
        let (x, y) = (at.x.max(0) as u32, at.y.max(0) as u32);
        if last == Some(n) {
            let bounds = &mut nodes[count - 1].bounds;
            bounds.width = bounds.width.max(at.width);
            bounds.height = y + at.height - bounds.y;
            return;
        }
        last = Some(n);
        nodes[count] = Node {
            id: 2 + n as u32,
            parent: 1,
            role: if n == 0 { Role::Heading } else { Role::Text },
            level: (n == 0).then_some(1),
            live: if n == 0 { Live::Assertive } else { Live::Off },
            label: texts[n],
            bounds: Bounds {
                x,
                y,
                width: at.width,
                height: at.height,
            },
            ..Node::default()
        };
        count += 1;
    });
    (nodes, count)
}
