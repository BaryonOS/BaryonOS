use crate::apps::MAX_APPS;
use nieuw_os_display_client::DisplaySource;
use nieuw_os_sdk_runtime::{peer::Peer, Handle, Outgoing, ReceiveEndpoint, SendEndpoint};
use nieuw_os_settings_core::Language;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Invalid;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppEnd {
    Clean,
    Abnormal,
}
#[derive(Clone, Copy)]
pub struct App {
    pub pid: u64,
    /// Ended manifest slots retain identity but carry no presentation authority.
    pub surface_reply: Option<SendEndpoint>,
    pub input_reply: Option<SendEndpoint>,
    pub ended: Option<AppEnd>,
    pub surface_epoch: u64,
    pub input_epoch: u64,
    pub client: u64,
}
/// Settings-service link, boot-page bytes 672..704 (right after the eight app
/// records, so independent of the app count). For the kernel (part D): either
/// all four words are zero (no service; local-only settings) or all are set.
///  - 672: send handle to the settings service (SET1 requests, tag `proto::TAG`)
///  - 680: receive handle for its replies (a separate endpoint, like `input_reply`)
///  - 688: settings-service PID; only its replies are accepted
///  - 696: request epoch, non-zero, echoed in every reply
#[derive(Clone, Copy)]
pub struct SettingsLink {
    pub send: SendEndpoint,
    pub reply: ReceiveEndpoint,
    pub pid: u64,
    pub epoch: u64,
}
const SETTINGS_AT: usize = 160 + MAX_APPS * 64;
/// U04 S3 TEST leaf (#1309), boot-page bytes 704..720, right after the
/// settings link. Decoded only with `assist-link`; then either both words
/// are zero (no broker) or both are set. Otherwise `assist` is always `None`.
/// With `sign-in`, 704 is `observe` and 712 is [`READER_AT`].
///  - 704: this compositor's `SESSION_OBSERVE` handle (raw; only `0xD5` uses it)
///  - 712: the assistive broker's PID. Never logged or forwarded (ADR C5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssistLink {
    pub observe: u64,
    pub broker: u64,
}
const ASSIST_AT: usize = SETTINGS_AT + 32;
/// With `sign-in`: the send handle to the process that reads the screen, or 0. The kernel
/// writes it while the compositor runs. The process itself is never named here: who asks
/// for the view is the sender that the kernel names (`view`).
pub const READER_AT: usize = ASSIST_AT + 8;
/// With `sign-in`: the receive handle of the endpoint on which only that process sends.
const ASKED_AT: usize = 968;
/// Link with the project service. Boot-page word 728 is the receive handle of this
/// compositor's one endpoint for service messages. With a settings service, word 680
/// is another handle of the same endpoint; a repeated handle is refused. Zero: no service in this image, so no questions.
///
/// The service ends at a lock and another starts at the unlock. Bytes 1000..1024
/// say who it is now (`Peer`): only its questions are accepted, and only it gets
/// answers (`byuf_client::wire`, only ANSWER).
#[derive(Clone, Copy)]
pub struct ProjectsLink {
    pub reply: ReceiveEndpoint,
    pub service: Peer,
}
/// Link with the service that writes in a start that installs, from words 720..744.
#[derive(Clone, Copy)]
pub struct InstallerLink {
    pub send: SendEndpoint,
    pub reply: ReceiveEndpoint,
    pub pid: u64,
}
const INSTALLER_AT: usize = ASSIST_AT + 16;
const PROJECTS_AT: usize = INSTALLER_AT + 8;
/// Boot-page word 744, written only by the kernel. 0: word 728 belongs to the
/// project service. 1: this start installs, there is no project service, and words
/// 720..744 are send, receive and PID of the service that writes (`install`).
const INSTALLS_AT: usize = INSTALLER_AT + 24;
/// Boot-page bytes 896..920, right after the network record; with `sign-in` only: who the authentication service is now
/// (`Peer`). Its answers come on the endpoint of the settings service.
pub const AUTH_AT: usize = 896;
// The kernel writes both while the compositor runs; quantum results start at 920.
const _: () = assert!(AUTH_AT >= crate::network::OFFSET as usize + 64 && AUTH_AT + 24 <= 920);
const SIGN_IN: core::ops::Range<usize> =
    AUTH_AT / 8..AUTH_AT / 8 + if cfg!(feature = "sign-in") { 3 } else { 0 };
/// Length of the language file, or 0. `support::open_language_file` reads it, so it need
/// not be zero, as the word after it here.
const LANGUAGE_FILE_AT: usize = 992;
/// The language of the computer's firmware: two or three small letters in the low bytes, or
/// 0. Not a choice of the user, only what the first start may propose.
const FIRMWARE_LANGUAGE_AT: usize = 984;
/// A started app, bytes 752..816, zero at the start. The kernel fills it before init
/// answers: the first six words of an app record, zero, and its slot plus one. The
/// compositor clears it, and until then the kernel starts no other app. The records
/// above are no place for this: the compositor reports its counters there.
pub const STARTED_AT: usize = INSTALLS_AT + 8;
/// First word after the settings link that must be zero: without `assist-link` and
/// `sign-in` that is also the first word of the assist link.
const TAIL: usize = ASSIST_AT / 8
    + if cfg!(any(feature = "assist-link", feature = "sign-in")) {
        2
    } else {
        0
    };
/// The first word of `Peer`.
const PEER: usize = 1000 / 8;
#[derive(Clone, Copy)]
pub struct Bootstrap {
    pub generation: u64,
    pub display: DisplaySource,
    pub ingress: ReceiveEndpoint,
    pub focus: SendEndpoint,
    pub focus_reply: ReceiveEndpoint,
    pub policy_pid: u64,
    pub policy_epoch: u64,
    pub input: SendEndpoint,
    pub input_reply: ReceiveEndpoint,
    pub registry: SendEndpoint,
    pub init_pid: u64,
    pub self_pid: u64,
    pub scale: u32,
    /// The size of the screen, which does not answer before it is the turn of the desktop.
    #[cfg(feature = "console")]
    pub screen: [u32; 2],
    /// Only the first `app_count` records belong to this boot manifest.
    pub apps: [App; MAX_APPS],
    pub app_count: usize,
    pub settings: Option<SettingsLink>,
    pub assist: Option<AssistLink>,
    /// This compositor's `SESSION_OBSERVE` handle (raw; only `0xD5` uses it), or 0.
    pub observe: u64,
    /// Where the process that reads the screen asks for the view.
    #[cfg(feature = "sign-in")]
    pub asked: ReceiveEndpoint,
    pub projects: Option<ProjectsLink>,
    pub installer: Option<InstallerLink>,
    /// None when the firmware names no language that the system has.
    pub firmware_language: Option<Language>,
}
pub const READY: u64 = u64::from_le_bytes(*b"IPDREAD1");
pub const CONTROL: u64 = 0x5359_5354_454d_0001;
fn handle(n: u64) -> Result<Handle, Invalid> {
    Handle::from_raw(n).map_err(|_| Invalid)
}
fn firmware_language(word: u64) -> Option<Language> {
    let bytes = word.to_le_bytes();
    Language::from_code(core::str::from_utf8(&bytes).ok()?.trim_end_matches('\0'))
}
impl Bootstrap {
    pub fn active_apps(&self) -> &[App] {
        &self.apps[..self.app_count]
    }

    pub fn ready(&self, native_epoch: u64) -> Result<Outgoing, Invalid> {
        if native_epoch == 0 {
            return Err(Invalid);
        }
        let mut b = [0u8; 32];
        b[..4].copy_from_slice(b"IPD1");
        b[4..6].copy_from_slice(&1u16.to_le_bytes());
        b[6..8].copy_from_slice(&3u16.to_le_bytes());
        b[8..16].copy_from_slice(&self.apps[0].surface_epoch.to_le_bytes());
        b[16..24].copy_from_slice(&self.generation.to_le_bytes());
        b[24..].copy_from_slice(&native_epoch.to_le_bytes());
        Outgoing::new(READY, &b).map_err(|_| Invalid)
    }
    pub fn decode(words: &[u64; 128]) -> Result<Self, Invalid> {
        let w = |at: usize| words[at / 8];
        // Zero preserves the original two-app startup page. An explicit count
        // describes contiguous 64-byte records; unused bytes must stay zero.
        let app_count = match w(144) {
            0 => 2,
            n if (2..=MAX_APPS as u64).contains(&n) => n as usize,
            _ => return Err(Invalid),
        };
        if w(32) != u64::from_le_bytes(*b"WINCOMP1")
            || w(40) == 0
            || w(88) == 0
            || !matches!(w(136), 1 | 2)
            || (w(152) == 0) == cfg!(feature = "console")
            || (0..app_count).any(|i| w(160 + i * 64 + 56) != 0)
            || words[(160 + app_count * 64) / 8..SETTINGS_AT / 8]
                .iter()
                .any(|v| *v != 0)
            || words[TAIL..INSTALLER_AT / 8].iter().any(|v| *v != 0)
            || (INSTALLS_AT / 8 + 1..PEER).any(|i| {
                words[i] != 0
                    && ![LANGUAGE_FILE_AT / 8, FIRMWARE_LANGUAGE_AT / 8].contains(&i)
                    && !SIGN_IN.contains(&i)
                    && !(cfg!(feature = "sign-in") && i == ASKED_AT / 8)
            })
            || (w(PROJECTS_AT) == 0 || w(INSTALLS_AT) != 0) && words[PEER..].iter().any(|v| *v != 0)
        {
            return Err(Invalid);
        }
        let app = |at| {
            let ended = match w(at + 48) {
                0 => None,
                1 if w(40) > 1 => Some(AppEnd::Clean),
                2 if w(40) > 1 => Some(AppEnd::Abnormal),
                _ => return Err(Invalid),
            };
            let (surface_reply, input_reply) = if ended.is_none() {
                (
                    Some(SendEndpoint::from_handle(handle(w(at + 8))?)),
                    Some(SendEndpoint::from_handle(handle(w(at + 16))?)),
                )
            } else if w(at + 8) == 0 && w(at + 16) == 0 {
                (None, None)
            } else {
                return Err(Invalid);
            };
            Ok(App {
                pid: w(at),
                surface_reply,
                input_reply,
                ended,
                surface_epoch: w(at + 24),
                input_epoch: w(at + 32),
                client: w(at + 40),
            })
        };
        // Inactive array capacity is never published through active_apps().
        // Repeating a validated record avoids inventing an invalid Handle.
        let mut apps = [app(160)?; MAX_APPS];
        for (index, record) in apps[..app_count].iter_mut().enumerate() {
            *record = app(160 + index * 64)?;
        }
        let settings = match [
            w(SETTINGS_AT),
            w(SETTINGS_AT + 8),
            w(SETTINGS_AT + 16),
            w(SETTINGS_AT + 24),
        ] {
            [0, 0, 0, 0] => None,
            [send, reply, pid, epoch] if pid != 0 && epoch != 0 => Some(SettingsLink {
                send: SendEndpoint::from_handle(handle(send)?),
                reply: ReceiveEndpoint::from_handle(handle(reply)?),
                pid,
                epoch,
            }),
            _ => return Err(Invalid),
        };
        #[cfg(feature = "assist-link")]
        let assist = match [w(ASSIST_AT), w(ASSIST_AT + 8)] {
            [0, 0] => None,
            [observe, broker] if observe != 0 && broker != 0 => {
                Some(AssistLink { observe, broker })
            }
            _ => return Err(Invalid),
        };
        #[cfg(not(feature = "assist-link"))]
        let assist = None;
        #[cfg(feature = "sign-in")]
        let asked = ReceiveEndpoint::from_handle(handle(w(ASKED_AT))?);
        let observe = w(ASSIST_AT);
        if observe != 0 {
            handle(observe)?;
        }
        let words = [INSTALLER_AT, PROJECTS_AT, INSTALLER_AT + 16].map(w);
        let (projects, installer) = match (w(INSTALLS_AT), words) {
            (0, [0, 0, 0]) => (None, None),
            (0, [0, reply, 0]) => {
                let link = ProjectsLink {
                    reply: ReceiveEndpoint::from_handle(handle(reply)?),
                    service: Peer::read(|at| w(at as usize)),
                };
                (Some(link), None)
            }
            (1, [send, reply, pid]) if pid != 0 => {
                let link = InstallerLink {
                    send: SendEndpoint::from_handle(handle(send)?),
                    reply: ReceiveEndpoint::from_handle(handle(reply)?),
                    pid,
                };
                (None, Some(link))
            }
            _ => return Err(Invalid),
        };
        let b = Self {
            generation: w(40),
            display: DisplaySource::from_handle(handle(w(48))?),
            ingress: ReceiveEndpoint::from_handle(handle(w(56))?),
            focus: SendEndpoint::from_handle(handle(w(64))?),
            focus_reply: ReceiveEndpoint::from_handle(handle(w(72))?),
            policy_pid: w(80),
            policy_epoch: w(88),
            input: SendEndpoint::from_handle(handle(w(96))?),
            input_reply: ReceiveEndpoint::from_handle(handle(w(104))?),
            registry: SendEndpoint::from_handle(handle(w(112))?),
            init_pid: w(120),
            self_pid: w(128),
            scale: w(136) as u32,
            #[cfg(feature = "console")]
            screen: [(w(152) >> 32) as u32, w(152) as u32],
            apps,
            app_count,
            settings,
            assist,
            observe,
            #[cfg(feature = "sign-in")]
            asked,
            projects,
            installer,
            firmware_language: firmware_language(w(FIRMWARE_LANGUAGE_AT)),
        };
        let mut pids = [0; 6 + MAX_APPS];
        pids[..3].copy_from_slice(&[b.policy_pid, b.init_pid, b.self_pid]);
        for (index, app) in b.active_apps().iter().enumerate() {
            pids[index + 3] = app.pid;
        }
        let mut extra = 3 + app_count;
        for pid in [
            b.settings.map(|link| link.pid),
            b.assist.map(|link| link.broker),
            (b.projects.map(|link| link.service.pid())).filter(|pid| *pid != 0),
            b.installer.map(|link| link.pid),
        ]
        .into_iter()
        .flatten()
        {
            pids[extra] = pid;
            extra += 1;
        }
        let pids = &pids[..extra];
        if pids.contains(&0)
            || pids.iter().enumerate().any(|(i, p)| pids[..i].contains(p))
            || b.active_apps()
                .iter()
                .any(|a| a.surface_epoch == 0 || a.input_epoch == 0 || a.client == 0)
            || b.active_apps().iter().enumerate().any(|(i, app)| {
                b.apps[..i]
                    .iter()
                    .any(|previous| previous.client == app.client)
            })
        {
            return Err(Invalid);
        }
        let mut handles = [0; 13 + 2 * MAX_APPS];
        handles[..13].copy_from_slice(&[
            w(48),
            w(56),
            w(64),
            w(72),
            w(96),
            w(104),
            w(112),
            w(SETTINGS_AT),
            w(SETTINGS_AT + 8),
            w(ASSIST_AT),
            (b.projects.and_then(|link| link.service.send()))
                .or(b.installer.map(|link| link.send))
                .map_or(0, |to| to.handle().raw()),
            w(PROJECTS_AT),
            w(ASKED_AT),
        ]);
        for index in 0..app_count {
            handles[13 + 2 * index] = w(168 + index * 64);
            handles[14 + 2 * index] = w(176 + index * 64);
        }
        let handles = &handles[..13 + 2 * app_count];
        if handles
            .iter()
            .enumerate()
            .any(|(i, h)| *h != 0 && handles[..i].contains(h))
        {
            return Err(Invalid);
        }
        Ok(b)
    }
    /// Take a new process for one slot, after the same checks as at the start. `words`
    /// is the start page as this compositor knows it, not what stands there now.
    #[inline(never)]
    pub fn take_started(
        &mut self,
        words: &mut [u64; 128],
        index: usize,
        started: [u64; 8],
    ) -> Result<(), Invalid> {
        if index >= self.app_count || started[7] != index as u64 + 1 || started[6] != 0 {
            return Err(Invalid);
        }
        let at = (160 + index * 64) / 8;
        let old: [u64; 7] = words[at..at + 7].try_into().map_err(|_| Invalid)?;
        // The upper half of an epoch counts window sizes. Only the lower half is new.
        let same = |a: u64, b: u64| a as u32 == b as u32;
        if started[0] == old[0] || same(started[3], old[3]) || same(started[4], old[4]) {
            return Err(Invalid);
        }
        words[at..at + 7].copy_from_slice(&started[..7]);
        match Self::decode(words) {
            Ok(next) => {
                self.apps[index] = next.apps[index];
                Ok(())
            }
            Err(error) => {
                words[at..at + 7].copy_from_slice(&old);
                Err(error)
            }
        }
    }
}

#[cfg(all(test, feature = "sign-in", not(feature = "assist-link")))]
mod tests {
    use super::*;

    #[test]
    fn the_right_to_ask_who_reads_the_screen_is_a_handle_of_its_own_or_nothing() {
        let h = |n: u64| 1 << 32 | n;
        let mut words = [0; 128];
        words[4..18].copy_from_slice(&[
            u64::from_le_bytes(*b"WINCOMP1"),
            1,
            h(1),
            h(2),
            h(3),
            h(4),
            2,
            3,
            h(5),
            h(6),
            h(7),
            4,
            5,
            1,
        ]);
        for index in 0..2 {
            let at = 20 + 8 * index as usize;
            words[at..at + 6].copy_from_slice(&[
                index + 10,
                h(8 + 2 * index),
                h(9 + 2 * index),
                index + 20,
                index + 30,
                index + 1,
            ]);
        }
        #[cfg(feature = "sign-in")]
        {
            words[ASKED_AT / 8] = h(41);
            for (asked, valid) in [(h(41), true), (0, false), (h(7), false)] {
                let mut words = words;
                words[ASKED_AT / 8] = asked;
                assert_eq!(Bootstrap::decode(&words).is_ok(), valid, "{asked}");
            }
        }
        let with = |observe, reader| {
            let mut words = words;
            words[ASSIST_AT / 8] = observe;
            words[READER_AT / 8] = reader;
            Bootstrap::decode(&words).map(|boot| boot.observe)
        };
        // The kernel can already have started a reader when a new screen starts.
        for reader in [0, h(40), 9] {
            assert_eq!(with(0, reader), Ok(0));
            assert_eq!(with(h(20), reader), Ok(h(20)));
            assert_eq!(with(h(1), reader), Err(Invalid), "the display");
            assert_eq!(with(20, reader), Err(Invalid), "no handle");
        }
    }
}
