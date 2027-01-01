#![cfg_attr(not(feature = "every-sound"), allow(unused_imports))]
use nieuw_os_audio_player::wire;
use nieuw_os_system_sound::{Message, Output, Period, Profile, Session, SoundId, ALL, LEASE_MS};
use nieuw_os_virtio_snd::{pcm, queue};
use std::path::Path;

fn full() -> Output {
    Output {
        profile: Profile::Full,
        master: 100,
        system: 100,
        notifications: 100,
        interaction: 100,
        mono: false,
        focus: false,
        locked: false,
        focus_exceptions: [true; ALL.len()],
        enabled: [None; ALL.len()],
    }
}

const REPEATS: [SoundId; 6] = [
    SoundId::CallIncoming,
    SoundId::CallUnknown,
    SoundId::CallOutgoing,
    SoundId::AlarmClock,
    SoundId::AlarmClockMore,
    SoundId::DeviceFind,
];

/// The file an event uses, read from the release and not from the crate.
fn sound(id: SoundId) -> String {
    let table = include_str!("../../../ui/sounds/2.0.0/events.json");
    let (_, event) = table
        .split_once(&format!("\"id\": \"{}\"", id.name()))
        .unwrap();
    let (_, name) = event.split_once("\"sound\": \"").unwrap();
    name.split_once('"').unwrap().0.into()
}

fn asset(id: SoundId) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/sounds/2.0.0/pcm");
    std::fs::read(dir.join(format!("{}.s16le", sound(id)))).unwrap()
}

/// One period of a file as it must sound while it fades to silence.
fn faded(pcm: &[u8], index: usize) -> Vec<u8> {
    pcm[index * wire::PERIOD_BYTES..][..wire::PERIOD_BYTES]
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .flat_map(|(i, was)| {
            let left = 479 - (i / 2) as i32;
            ((i32::from(i16::from_le_bytes(*was)) * left / 480) as i16).to_le_bytes()
        })
        .collect()
}

#[cfg(feature = "every-sound")]
#[test]
fn every_period_matches_the_release_and_fits_the_sdk_and_driver() {
    assert_eq!(ALL.len(), 96);
    let mut out = full();
    out.enabled.fill(Some(true));
    let mut period: Period = [0; wire::PERIOD_BYTES];
    assert_eq!(period.len(), queue::FIXTURE_PERIOD_BYTES as usize);
    let mut count = 0;
    for id in ALL {
        let original = asset(id);
        let mut session = Session::default();
        let mut playing = session.start(id, false, 0, 0, Some(&out), &mut period);
        for expected in original.chunks(wire::PERIOD_BYTES) {
            assert!(playing, "{id:?}");
            assert_eq!(period.as_slice(), expected);
            pcm::submit_window(0, period.len() as u64, queue::FIXTURE_PERIOD_BYTES).unwrap();
            let mut request = [0; wire::MAX_PAYLOAD];
            for (index, chunk) in period.chunks(wire::MAX_WRITE).enumerate() {
                let offset = index * wire::MAX_WRITE;
                let n = wire::write_request(1, offset, chunk, &mut request).unwrap();
                assert_eq!(&request[9..n], &expected[offset..offset + 240]);
            }
            count += 1;
            playing = session.next_period(0, Some(&out), &mut period);
        }
        assert_eq!(playing, REPEATS.contains(&id), "{id:?}");
        if playing {
            assert_eq!(period.as_slice(), &original[..wire::PERIOD_BYTES]);
            session.stop();
            playing = session.next_period(0, Some(&out), &mut period);
        }
        assert!(!playing);
        assert!(period.iter().all(|&b| b == 0));
    }
    assert_eq!(count, 9687);
}

fn eligible(out: &Output, background: bool) -> Vec<SoundId> {
    ALL.into_iter()
        .filter(|&id| {
            let mut period = [0xff; wire::PERIOD_BYTES];
            let play = Session::default().start(id, background, 0, 0, Some(out), &mut period);
            if !play {
                assert!(period.iter().all(|&b| b == 0));
            }
            play
        })
        .collect()
}

#[test]
fn defaults_focus_and_reduction_only_narrow_enabled_cues() {
    use SoundId::*;
    let mut out = full();
    let mut defaults = vec![
        Startup,
        Message,
        Reminder,
        Timer,
        Urgent,
        Security,
        BatteryLow,
        BatteryCritical,
        CallIncoming,
        CallOutgoing,
        CallWaiting,
        CallJoined,
        CallRecording,
        WatchStarted,
        WatchStopped,
        ListenStarted,
        AlarmClock,
        AlarmClockMore,
        DeviceFind,
    ];
    assert_eq!(eligible(&out, false), defaults);
    defaults.insert(8, FileFailed);
    assert_eq!(eligible(&out, true), defaults);
    out.profile = Profile::Reduced;
    out.enabled.fill(Some(true));
    let mut reduced = vec![
        Timer,
        Urgent,
        Security,
        BatteryLow,
        BatteryCritical,
        CallIncoming,
        CallUnknown,
        CallOutgoing,
        CallWaiting,
        CallJoined,
        CallRecording,
        WatchStarted,
        WatchStopped,
        HelperJoined,
        HelperControl,
        ScreenShared,
        AlarmClock,
        AlarmClockMore,
        DeviceFind,
        BootBlocked,
        SosRetrying,
    ];
    assert_eq!(eligible(&out, true), reduced);
    out.focus = true;
    reduced.retain(|&id| id != BatteryLow);
    assert_eq!(eligible(&out, true), reduced);
    out.profile = Profile::Full;
    out.focus_exceptions[Timer as usize] = false;
    out.enabled[Urgent as usize] = Some(false);
    let mut full_focus = eligible(&out, true);
    assert!(!full_focus.contains(&Timer) && !full_focus.contains(&Urgent));
    full_focus.retain(|id| !reduced.contains(id));
    assert!(full_focus.is_empty());
    out.profile = Profile::Silent;
    assert!(eligible(&out, true).is_empty());
}

#[test]
fn stop_route_loss_and_zero_gain_drop_the_remainder_and_erase_staging() {
    let mut period = [0xff; wire::PERIOD_BYTES];
    let mut out = full();
    let mut session = Session::default();
    let id = SoundId::Security;
    assert!(!session.start(id, false, 0, 0, None, &mut period));
    assert_eq!(period, [0; wire::PERIOD_BYTES]);
    for (i, lost) in [false, true].into_iter().enumerate() {
        let now = i as u64 * 30_000;
        assert!(session.start(id, false, now, now, Some(&out), &mut period));
        if lost {
            assert!(!session.next_period(0, None, &mut period));
        } else {
            session.stop();
        }
        assert!(!session.next_period(0, Some(&out), &mut period));
        assert_eq!(period, [0; wire::PERIOD_BYTES]);
    }
    assert!(session.start(id, false, 60_000, 60_000, Some(&out), &mut period));
    out.system = 0;
    assert!(!session.next_period(0, Some(&out), &mut period));
    assert_eq!(period, [0; wire::PERIOD_BYTES]);
    out.system = 100;
    assert!(!session.next_period(0, Some(&out), &mut period));
    assert!(session.start(id, false, 90_000, 90_000, Some(&out), &mut period));
    assert!(!session.start(SoundId::Notice, false, 90_001, 90_001, None, &mut period));
    assert!(!session.next_period(0, Some(&out), &mut period));
    assert_eq!(period, [0; wire::PERIOD_BYTES]);
    for master in [0, 101, 255] {
        out.master = master;
        assert!(eligible(&out, false).is_empty());
    }
}

#[test]
fn stale_future_busy_and_rate_limited_cues_never_queue() {
    use SoundId::*;
    let mut out = full();
    for id in [Select, ToggleOn, Notice, Important] {
        out.enabled[id as usize] = Some(true);
    }
    let mut session = Session::default();
    let mut p = [0; wire::PERIOD_BYTES];
    for (id, age) in [(Select, 300), (Notice, 750), (Security, 1500)] {
        assert!(!session.start(id, false, 0, age, Some(&out), &mut p));
    }
    assert!(!session.start(Select, false, 1501, 1500, Some(&out), &mut p));
    assert!(session.start(Select, false, 1500, 1500, Some(&out), &mut p));
    assert!(!session.start(ToggleOn, false, 1500, 1500, Some(&out), &mut p));
    session.stop();
    assert!(!session.start(Select, false, 1749, 1749, Some(&out), &mut p));
    assert!(session.start(Select, false, 1750, 1750, Some(&out), &mut p));
    session.stop();
    for (id, now) in [(Notice, 2000), (Message, 5000), (Reminder, 8000)] {
        assert!(session.start(id, false, now, now, Some(&out), &mut p));
        session.stop();
    }
    assert!(!session.start(Important, false, 9000, 9000, Some(&out), &mut p));
    assert!(session.start(Timer, false, 9000, 9000, Some(&out), &mut p));
    session.stop();
    assert!(!session.start(Important, false, 31_999, 31_999, Some(&out), &mut p));
    assert!(session.start(Important, false, 32_000, 32_000, Some(&out), &mut p));
}

#[test]
fn reduced_mono_uses_only_the_chosen_category_and_never_boosts() {
    let mut out = full();
    out.profile = Profile::Reduced;
    out.mono = true;
    out.master = 50;
    out.notifications = 25;
    out.system = 0;
    out.interaction = 0;
    let mut session = Session::default();
    let mut period = [0; wire::PERIOD_BYTES];
    let mut playing = session.start(SoundId::Timer, false, 0, 0, Some(&out), &mut period);
    for source in asset(SoundId::Timer).chunks(wire::PERIOD_BYTES) {
        assert!(playing);
        for (frame, dest) in source
            .as_chunks::<4>()
            .0
            .iter()
            .zip(period.as_chunks::<4>().0)
        {
            let left = i32::from(i16::from_le_bytes([frame[0], frame[1]]));
            let right = i32::from(i16::from_le_bytes([frame[2], frame[3]]));
            let mono = ((left + right) / 32) as i16;
            assert_eq!(&dest[..2], &mono.to_le_bytes());
            assert_eq!(&dest[2..], &mono.to_le_bytes());
        }
        playing = session.next_period(0, Some(&out), &mut period);
    }
    assert!(!playing);
}

#[test]
fn danger_replaces_a_ringing_call_with_a_short_fade_and_nothing_lower_does() {
    use SoundId::*;
    let mut out = full();
    let mut session = Session::default();
    let mut p = [0; wire::PERIOD_BYTES];
    assert!(session.start(CallIncoming, false, 0, 0, Some(&out), &mut p));
    for id in [Message, Timer, CallWaiting] {
        assert!(!session.start(id, false, 10, 10, Some(&out), &mut p));
    }
    // A cue that is switched off or stale leaves the call alone.
    out.enabled[Urgent as usize] = Some(false);
    assert!(!session.start(Urgent, false, 10, 10, Some(&out), &mut p));
    assert!(!session.start(Security, false, 0, 1500, Some(&out), &mut p));
    let call = asset(CallIncoming);
    assert!(session.next_period(0, Some(&out), &mut p));
    assert_eq!(p, call[wire::PERIOD_BYTES..2 * wire::PERIOD_BYTES]);

    for _ in 0..40 {
        assert!(session.next_period(0, Some(&out), &mut p));
    }
    assert!(session.start(Security, false, 500, 500, Some(&out), &mut p));
    assert_eq!(p[..], faded(&call, 42));
    let old = &call[42 * wire::PERIOD_BYTES..43 * wire::PERIOD_BYTES];
    assert!(old.iter().any(|&b| b != 0));
    for expected in asset(Security).chunks(wire::PERIOD_BYTES) {
        assert!(!session.start(AlarmClock, false, 600, 600, Some(&out), &mut p));
        assert!(session.next_period(0, Some(&out), &mut p));
        assert_eq!(p, expected);
    }
    assert!(!session.next_period(0, Some(&out), &mut p));
}

#[test]
fn a_silenced_call_does_not_hold_back_a_danger_cue() {
    use SoundId::*;
    let mut out = full();
    let mut session = Session::default();
    let mut p = [0; wire::PERIOD_BYTES];
    assert!(session.start(CallIncoming, false, 0, 0, Some(&out), &mut p));
    out.enabled[CallIncoming as usize] = Some(false);
    assert!(session.start(Security, false, 10, 10, Some(&out), &mut p));
    assert_eq!(p, asset(Security)[..wire::PERIOD_BYTES]);
}

#[test]
fn a_repeating_cue_fades_out_when_its_lease_ends_and_a_single_one_has_none() {
    use SoundId::*;
    let out = full();
    let mut p = [0; wire::PERIOD_BYTES];
    const T: u64 = 50_000;
    for id in REPEATS {
        let mut out = full();
        out.enabled.fill(Some(true));
        let pcm = asset(id);
        let alone = match id {
            AlarmClock | AlarmClockMore => 600_000,
            _ => LEASE_MS,
        };
        let mut session = Session::default();
        assert!(!session.renew(id, false, T));
        assert!(session.start(id, false, T, T, Some(&out), &mut p));
        assert!(session.next_period(T + alone - 1, Some(&out), &mut p));
        assert!(session.renew(id, false, T + alone - 1));
        for index in 2..12 {
            assert!(session.next_period(T + alone, Some(&out), &mut p));
            assert_eq!(p, pcm[index * wire::PERIOD_BYTES..][..wire::PERIOD_BYTES]);
        }
        let end = T + alone + LEASE_MS - 1;
        assert!(session.next_period(end, Some(&out), &mut p));
        assert_eq!(p[..], faded(&pcm, 12));
        assert!(!session.renew(id, false, end));
        assert!(!session.next_period(end, Some(&out), &mut p));
    }
    // An early renewal never shortens the time that an alarm rings by itself.
    let mut session = Session::default();
    assert!(session.start(AlarmClock, false, 0, 0, Some(&out), &mut p));
    assert!(session.renew(AlarmClock, false, 1_000));
    assert!(session.next_period(599_999, Some(&out), &mut p));
    assert!(session.next_period(599_999, Some(&out), &mut p));
    // The lease of one cue is not kept by another, and danger plays to its end.
    let mut session = Session::default();
    assert!(session.start(Security, false, 0, 0, Some(&out), &mut p));
    assert!(!session.renew(Security, false, 0) && !session.renew(AlarmClock, false, 0));
    for expected in asset(Security).chunks(wire::PERIOD_BYTES).skip(1) {
        assert!(session.next_period(u64::MAX, Some(&out), &mut p));
        assert_eq!(p, expected);
    }
    assert!(!session.next_period(u64::MAX, Some(&out), &mut p));
}

#[test]
fn a_locked_screen_passes_only_the_listed_events_and_fades_the_rest() {
    use SoundId::*;
    let mut out = full();
    out.enabled.fill(Some(true));
    out.locked = true;
    let passed = eligible(&out, false);
    for id in [
        Lock,
        SoundId::Message,
        Timer,
        AlarmClock,
        CallIncoming,
        DeviceFind,
        Security,
    ] {
        assert!(passed.contains(&id), "{id:?}");
    }
    for id in [
        Confirm, FileDone, Permission, AuthFailed, KeyPress, KeyTouch,
    ] {
        assert!(!passed.contains(&id), "{id:?}");
    }
    // Locking fades a cue that may not go on, and the lock sound follows it.
    for lock_cue in [false, true] {
        let mut session = Session::default();
        let mut p = [0; wire::PERIOD_BYTES];
        out.locked = false;
        assert!(session.start(Permission, false, 0, 0, Some(&out), &mut p));
        for _ in 0..3 {
            assert!(session.next_period(0, Some(&out), &mut p));
        }
        out.locked = true;
        if lock_cue {
            assert!(!session.start(Confirm, false, 1, 1, Some(&out), &mut p));
            assert!(session.start(Lock, false, 1, 1, Some(&out), &mut p));
        } else {
            assert!(session.next_period(1, Some(&out), &mut p));
        }
        assert!(p.iter().any(|&b| b != 0));
        assert_eq!(p[wire::PERIOD_BYTES - 4..], [0; 4]);
        assert_eq!(session.next_period(1, Some(&out), &mut p), lock_cue);
        if lock_cue {
            assert_eq!(p, asset(Lock)[..wire::PERIOD_BYTES]);
        }
    }
}

#[test]
fn messages_survive_the_trip_and_anything_unexpected_is_refused() {
    let mut policy = full();
    policy.profile = Profile::Reduced;
    policy.master = 1;
    policy.system = 2;
    policy.notifications = 3;
    policy.interaction = 0;
    policy.locked = true;
    for (index, choice) in policy.enabled.iter_mut().enumerate() {
        *choice = [None, Some(false), Some(true)][index % 3];
        policy.focus_exceptions[index] = index % 5 == 0;
    }
    let last = ALL[ALL.len() - 1];
    for message in [
        Message::Cue {
            id: last,
            background: true,
            committed_ms: 0x0102_0304_0506_0708,
        },
        Message::Stop(last),
        Message::Policy(policy),
    ] {
        let (bytes, length) = message.encode();
        assert_eq!(Message::decode(&bytes[..length]), Some(message));
        let mut longer = bytes.to_vec();
        longer.push(0);
        for wrong in (0..=longer.len()).filter(|&n| n != length) {
            assert_eq!(Message::decode(&longer[..wrong]), None, "{wrong}");
        }
        // Every value of every byte is either refused or means exactly itself.
        for at in 0..length {
            for value in 0..=u8::MAX {
                let mut changed = bytes;
                changed[at] = value;
                if let Some(message) = Message::decode(&changed[..length]) {
                    assert_eq!(message.encode(), (changed, length));
                }
            }
        }
    }
    let mut loud = full();
    loud.master = 101;
    let (bytes, length) = Message::Policy(loud).encode();
    assert!(
        matches!(Message::decode(&bytes[..length]), Some(Message::Policy(out)) if out.master == 0)
    );
    let (bytes, length) = Message::Policy(full()).encode();
    for (at, value) in [(1, 3), (2, 101), (5, 255), (6, 8), (7, 3), (102, 8)] {
        let mut changed = bytes;
        changed[at] = value;
        assert_eq!(Message::decode(&changed[..length]), None, "byte {at}");
    }
    assert_eq!(Message::decode(&[0x12, ALL.len() as u8]), None);
    assert_eq!(Message::decode(&[0x14, 0]), None);
    // Another version of the same message is refused, also when it fits.
    assert!(Message::decode(&[0x12, 0]).is_some());
    for version in (0..16).filter(|&version| version != 1) {
        assert_eq!(Message::decode(&[version << 4 | 2, 0]), None, "{version}");
    }
}

#[cfg(not(feature = "every-sound"))]
#[test]
fn a_product_build_plays_only_what_it_holds() {
    let mut out = full();
    out.enabled.fill(Some(true));
    let played: std::collections::BTreeSet<_> =
        eligible(&out, false).into_iter().map(sound).collect();
    assert_eq!(played.len(), 12, "{played:?}");
    assert!(REPEATS.iter().all(|&id| !played.contains(&sound(id))));
}

#[test]
fn finish_fades_its_own_cue_and_leaves_another_alone() {
    use SoundId::*;
    let out = full();
    let alarm = asset(AlarmClock);
    let mut p = [0; wire::PERIOD_BYTES];
    for next in [None, Some(AlarmClockMore)] {
        let mut session = Session::default();
        assert!(session.start(AlarmClock, false, 0, 0, Some(&out), &mut p));
        for _ in 1..20 {
            assert!(session.next_period(0, Some(&out), &mut p));
        }
        session.finish(CallIncoming);
        assert!(session.renew(AlarmClock, false, 0));
        session.finish(AlarmClock);
        assert!(!session.renew(AlarmClock, false, 0));
        if let Some(next) = next {
            assert!(session.start(next, false, 0, 0, Some(&out), &mut p));
        } else {
            assert!(session.next_period(0, Some(&out), &mut p));
        }
        assert!(p.iter().any(|&b| b != 0));
        assert_eq!(p[..], faded(&alarm, 20));
        assert_eq!(session.next_period(0, Some(&out), &mut p), next.is_some());
    }
}
