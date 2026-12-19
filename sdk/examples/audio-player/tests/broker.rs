//! Broker adapter against a fake broker that follows AUDIO-BROKER-WIRE.md.
use std::collections::HashMap;

use nieuw_os_audio_player::broker::{
    broker_slot, BrokerSink, CallFailed, Transport, DRAIN_BOUND_MS,
};
use nieuw_os_audio_player::wire::{self, MAX_PAYLOAD, PERIOD_BYTES};
use nieuw_os_audio_player::{Error, Format, PlayError, Player, Sink, BUSY_RETRIES};

const HANDLE: u32 = 0x1234_5678;
const WRITES_PER_PERIOD: usize = PERIOD_BYTES / wire::MAX_WRITE;

#[derive(Default)]
struct FakeBroker {
    requests: Vec<Vec<u8>>,
    open: bool,
    staged: Vec<u8>,
    queued: u8,
    played: Vec<Vec<u8>>,
    /// The device never consumes a period: COMMIT and DRAIN stay Busy.
    stalled: bool,
    /// Raw reply for the n-th request (0-based) instead of the broker's.
    overrides: HashMap<usize, Vec<u8>>,
    /// The kernel call fails from this request on (broker exit).
    dead_from: Option<usize>,
    yields: usize,
    /// Fake monotonic clock; each yield advances it by `tick_ms` (at least 1).
    clock_ms: u64,
    tick_ms: u64,
}

impl FakeBroker {
    fn count(&self, op: u8) -> usize {
        self.requests.iter().filter(|r| r[0] == op).count()
    }

    fn ops(&self) -> Vec<u8> {
        self.requests.iter().map(|r| r[0]).collect()
    }

    fn handle_ok(&self, req: &[u8]) -> bool {
        self.open && req.len() >= 5 && req[1..5] == HANDLE.to_le_bytes()
    }

    fn serve(&mut self, req: &[u8]) -> Vec<u8> {
        const INVALID: u8 = wire::STATUS_INVALID;
        match req[0] {
            wire::OP_OPEN if req == wire::open_request() => {
                if self.open {
                    return vec![wire::STATUS_BUSY];
                }
                self.open = true;
                let mut r = vec![0];
                r.extend_from_slice(&HANDLE.to_le_bytes());
                r.extend_from_slice(&480u16.to_le_bytes());
                r.extend_from_slice(&1920u16.to_le_bytes());
                r.push(4);
                r
            }
            wire::OP_WRITE if self.handle_ok(req) && req.len() >= 9 => {
                let offset = usize::from(u16::from_le_bytes([req[5], req[6]]));
                let len = usize::from(u16::from_le_bytes([req[7], req[8]]));
                if req.len() != 9 + len
                    || len == 0
                    || len > 240
                    || !len.is_multiple_of(4)
                    || offset != self.staged.len()
                    || offset + len > PERIOD_BYTES
                {
                    self.staged.clear();
                    return vec![INVALID];
                }
                self.staged.extend_from_slice(&req[9..]);
                vec![0]
            }
            wire::OP_COMMIT if self.handle_ok(req) && req.len() == 5 => {
                if self.staged.len() != PERIOD_BYTES {
                    self.staged.clear();
                    return vec![INVALID];
                }
                if self.queued == 4 {
                    return vec![wire::STATUS_BUSY];
                }
                self.played.push(std::mem::take(&mut self.staged));
                self.queued += 1;
                if !self.stalled && self.queued == 4 {
                    self.queued -= 1; // the device consumed one period
                }
                vec![0, self.queued]
            }
            wire::OP_DRAIN if self.handle_ok(req) && req.len() == 5 => {
                if self.queued == 0 {
                    return vec![0];
                }
                if !self.stalled {
                    self.queued -= 1;
                }
                vec![wire::STATUS_BUSY]
            }
            wire::OP_CLOSE if self.handle_ok(req) && req.len() == 5 => {
                self.open = false;
                self.queued = 0;
                vec![0]
            }
            wire::OP_STAT if self.handle_ok(req) && req.len() == 5 => {
                let mut r = vec![0, self.queued];
                r.extend_from_slice(&(self.played.len() as u32).to_le_bytes());
                r.extend_from_slice(&3u32.to_le_bytes());
                r
            }
            wire::OP_OPEN..=wire::OP_STAT => {
                if matches!(req[0], wire::OP_WRITE | wire::OP_COMMIT) {
                    self.staged.clear();
                }
                vec![INVALID]
            }
            _ => vec![wire::STATUS_NOSYS],
        }
    }
}

impl Transport for FakeBroker {
    fn call(&mut self, req: &[u8], reply: &mut [u8; MAX_PAYLOAD]) -> Result<usize, CallFailed> {
        assert!(req.len() <= MAX_PAYLOAD);
        let index = self.requests.len();
        self.requests.push(req.to_vec());
        if self.dead_from.is_some_and(|from| index >= from) {
            return Err(CallFailed);
        }
        let out = match self.overrides.remove(&index) {
            Some(raw) => {
                // A real broker discards staging on an Invalid WRITE/COMMIT.
                if raw == [wire::STATUS_INVALID]
                    && matches!(req[0], wire::OP_WRITE | wire::OP_COMMIT)
                {
                    self.staged.clear();
                }
                raw
            }
            None => self.serve(req),
        };
        reply[..out.len()].copy_from_slice(&out);
        Ok(out.len())
    }

    fn yield_now(&mut self) {
        self.yields += 1;
        self.clock_ms += self.tick_ms.max(1);
    }
    fn now_ms(&mut self) -> u64 {
        self.clock_ms
    }
}

impl Transport for &mut FakeBroker {
    fn call(&mut self, req: &[u8], reply: &mut [u8; MAX_PAYLOAD]) -> Result<usize, CallFailed> {
        (**self).call(req, reply)
    }
    fn yield_now(&mut self) {
        (**self).yield_now();
    }
    fn now_ms(&mut self) -> u64 {
        (**self).now_ms()
    }
}

/// Reports a reply length beyond the buffer.
struct Liar;

impl Transport for Liar {
    fn call(&mut self, _: &[u8], _: &mut [u8; MAX_PAYLOAD]) -> Result<usize, CallFailed> {
        Ok(MAX_PAYLOAD + 1)
    }
    fn yield_now(&mut self) {}
    fn now_ms(&mut self) -> u64 {
        0
    }
}

fn wav(rate: u32, channels: u16, bits: u16, data: &[u8]) -> Vec<u8> {
    let block = channels * bits / 8;
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&((36 + data.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    out.extend_from_slice(&block.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out
}

fn pcm(bytes: usize) -> Vec<u8> {
    (0..bytes).map(|i| (i % 251) as u8 + 1).collect()
}

fn play(mut broker: FakeBroker, data: &[u8]) -> (Result<(), PlayError>, FakeBroker) {
    let file = wav(48_000, 2, 16, data);
    let result = Player::new(BrokerSink::new(&mut broker), &file).and_then(|mut p| p.play());
    (result, broker)
}

#[test]
fn every_status_code_maps_and_unknown_is_io() {
    let cases = [
        (0, Ok(())),
        (1, Err(Error::Invalid)),
        (2, Err(Error::Busy)),
        (3, Err(Error::Denied)),
        (4, Err(Error::Revoked)),
        (5, Err(Error::Io)),
        (6, Err(Error::NoSys)),
        (7, Err(Error::Io)),
        (255, Err(Error::Io)),
    ];
    for (byte, expected) in cases {
        assert_eq!(wire::decode_empty(&[byte]), expected, "status {byte}");
        if let Err(error) = expected {
            let broker = FakeBroker {
                overrides: [(0, vec![byte])].into(),
                ..FakeBroker::default()
            };
            let file = wav(48_000, 2, 16, &pcm(16));
            let result = Player::new(BrokerSink::new(broker), &file).err();
            assert_eq!(result, Some(PlayError::Sink(error)), "open status {byte}");
        }
    }
}

#[test]
fn truncated_oversized_and_empty_replies_are_io() {
    let good = {
        let mut b = FakeBroker::default();
        b.serve(&wire::open_request())
    };
    assert_eq!(good.len(), 10);
    assert_eq!(wire::decode_open(&good).unwrap().handle, HANDLE);
    let mut long = good.clone();
    long.push(0);
    for reply in [vec![], good[..9].to_vec(), long, vec![2, 0]] {
        assert_eq!(wire::decode_open(&reply), Err(Error::Io), "{reply:?}");
    }
    assert_eq!(wire::decode_commit(&[0]), Err(Error::Io));
    assert_eq!(wire::decode_commit(&[0, 5]), Err(Error::Io));
    assert_eq!(wire::decode_empty(&[0, 0]), Err(Error::Io));
    assert_eq!(wire::decode_stat(&[0; 9]), Err(Error::Io));
    let mut sink = BrokerSink::new(Liar);
    assert_eq!(sink.open(Format::S16LeStereo48k), Err(Error::Io));
}

#[test]
fn open_reply_with_another_period_shape_is_io() {
    let mut reply = FakeBroker::default().serve(&wire::open_request());
    reply[5] = 0; // period_frames 480 -> 256
    assert_eq!(wire::decode_open(&reply), Err(Error::Io));
    let mut reply = FakeBroker::default().serve(&wire::open_request());
    reply[9] = 5; // queue_periods > 4
    assert_eq!(wire::decode_open(&reply), Err(Error::Io));
}

#[test]
fn write_encoder_refuses_lengths_the_broker_refuses() {
    let mut out = [0u8; MAX_PAYLOAD];
    assert_eq!(
        wire::write_request(1, 0, &[], &mut out),
        Err(Error::Invalid)
    );
    assert_eq!(
        wire::write_request(1, 0, &[0; 6], &mut out),
        Err(Error::Invalid)
    );
    assert_eq!(
        wire::write_request(1, 0, &[0; 244], &mut out),
        Err(Error::Invalid)
    );
    assert_eq!(
        wire::write_request(1, 1_760, &[0; 164], &mut out),
        Err(Error::Invalid)
    );
    assert_eq!(
        wire::write_request(1, usize::MAX, &[0; 4], &mut out),
        Err(Error::Invalid)
    );
    assert_eq!(wire::write_request(1, 1_680, &[9; 240], &mut out), Ok(249));
    assert_eq!(&out[..9], &[2, 1, 0, 0, 0, 0x90, 0x06, 240, 0]);
}

#[test]
fn plays_periods_as_eight_writes_and_one_commit_then_drains_and_closes() {
    let data = pcm(3 * PERIOD_BYTES);
    let (result, broker) = play(FakeBroker::default(), &data);
    result.unwrap();
    assert_eq!(broker.played.concat(), data);
    assert_eq!(broker.count(wire::OP_WRITE), 3 * WRITES_PER_PERIOD);
    assert_eq!(broker.count(wire::OP_COMMIT), 3);
    let ops = broker.ops();
    assert_eq!(ops[0], wire::OP_OPEN);
    assert_eq!(ops[ops.len() - 1], wire::OP_CLOSE);
    assert!(!broker.open);
}

#[test]
fn final_short_period_is_padded_with_silence() {
    let data = pcm(PERIOD_BYTES + 400);
    let (result, broker) = play(FakeBroker::default(), &data);
    result.unwrap();
    assert_eq!(broker.played.len(), 2);
    assert_eq!(broker.played[1][..400], data[PERIOD_BYTES..]);
    assert!(broker.played[1][400..].iter().all(|b| *b == 0));
}

#[test]
fn wrong_handle_is_invalid_after_one_restart() {
    let mut sink = BrokerSink::new(FakeBroker::default());
    let handle = sink.open(Format::S16LeStereo48k).unwrap();
    assert_eq!(
        sink.submit(handle ^ 1, &pcm(PERIOD_BYTES)),
        Err(Error::Invalid)
    );
    assert_eq!(sink.transport().count(wire::OP_WRITE), 2);
    assert_eq!(sink.close(handle ^ 1), Err(Error::Invalid));
    assert_eq!(sink.submit(handle, &pcm(PERIOD_BYTES)), Ok(()));
    assert_eq!(sink.submit(handle, &pcm(4)), Err(Error::Invalid));
}

#[test]
fn invalid_mid_period_restarts_at_offset_zero_once() {
    let data = pcm(2 * PERIOD_BYTES);
    // Request 0 is OPEN; request 3 is the third WRITE of period one.
    let broker = FakeBroker {
        overrides: [(3, vec![wire::STATUS_INVALID])].into(),
        ..FakeBroker::default()
    };
    let (result, broker) = play(broker, &data);
    result.unwrap();
    assert_eq!(broker.played.concat(), data);
    assert_eq!(broker.requests[4][5..7], [0, 0]); // restart at offset 0
    assert_eq!(broker.count(wire::OP_WRITE), 3 + 2 * WRITES_PER_PERIOD);

    // Invalid again on the restart: reported, stream closed.
    let broker = FakeBroker {
        overrides: [(3, vec![1]), (6, vec![1])].into(),
        ..FakeBroker::default()
    };
    let (result, broker) = play(broker, &data);
    assert_eq!(result, Err(PlayError::Sink(Error::Invalid)));
    assert!(broker.played.is_empty());
    assert_eq!(*broker.ops().last().unwrap(), wire::OP_CLOSE);
}

#[test]
fn invalid_commit_restarts_the_period() {
    let broker = FakeBroker {
        overrides: [(1 + WRITES_PER_PERIOD, vec![wire::STATUS_INVALID])].into(),
        ..FakeBroker::default()
    };
    let data = pcm(PERIOD_BYTES);
    let (result, broker) = play(broker, &data);
    result.unwrap();
    assert_eq!(broker.played, vec![data]);
    assert_eq!(broker.count(wire::OP_WRITE), 2 * WRITES_PER_PERIOD);
}

#[test]
fn busy_storm_retries_only_commit_up_to_the_bound() {
    let broker = FakeBroker {
        stalled: true,
        ..FakeBroker::default()
    };
    let (result, broker) = play(broker, &pcm(6 * PERIOD_BYTES));
    assert_eq!(result, Err(PlayError::Sink(Error::Busy)));
    assert_eq!(broker.played.len(), 4);
    // The fifth period is staged once; only its COMMIT is retried.
    assert_eq!(broker.count(wire::OP_WRITE), 5 * WRITES_PER_PERIOD);
    assert_eq!(broker.count(wire::OP_COMMIT), 4 + 1 + BUSY_RETRIES as usize);
    assert_eq!(broker.yields, 1 + BUSY_RETRIES as usize);
    assert_eq!(broker.count(wire::OP_DRAIN), 0);
    assert_eq!(*broker.ops().last().unwrap(), wire::OP_CLOSE);
}

#[test]
fn drain_busy_is_retried_with_yields_then_io() {
    let (result, broker) = play(FakeBroker::default(), &pcm(3 * PERIOD_BYTES));
    result.unwrap();
    assert_eq!(broker.count(wire::OP_DRAIN), 4); // 3 queued, then empty
    assert_eq!(broker.yields, 3);

    let broker = FakeBroker {
        stalled: true,
        ..FakeBroker::default()
    };
    let (result, broker) = play(broker, &pcm(2 * PERIOD_BYTES));
    assert_eq!(result, Err(PlayError::Sink(Error::Io)));
    // One DRAIN per 1 ms yield from t=0 up to and including t=160.
    assert_eq!(broker.count(wire::OP_DRAIN), 1 + DRAIN_BOUND_MS as usize);
    assert_eq!(*broker.ops().last().unwrap(), wire::OP_CLOSE);
}

#[test]
fn drain_bound_is_monotonic_time_not_a_try_count() {
    assert_eq!(DRAIN_BOUND_MS, 160);
    // A slow scheduler: 50 ms per yield. Tries at 0, 50, 100, 150 and 200 ms.
    let broker = FakeBroker {
        stalled: true,
        tick_ms: 50,
        ..FakeBroker::default()
    };
    let (result, broker) = play(broker, &pcm(2 * PERIOD_BYTES));
    assert_eq!(result, Err(PlayError::Sink(Error::Io)));
    assert_eq!(broker.count(wire::OP_DRAIN), 5);
    assert_eq!(broker.yields, 4);
    assert_eq!(*broker.ops().last().unwrap(), wire::OP_CLOSE);
}

#[test]
fn busy_write_is_a_protocol_error_and_stops_the_sink() {
    // Request 1 is the first WRITE of period one.
    let broker = FakeBroker {
        overrides: [(1, vec![wire::STATUS_BUSY])].into(),
        ..FakeBroker::default()
    };
    let (result, broker) = play(broker, &pcm(2 * PERIOD_BYTES));
    assert_eq!(result, Err(PlayError::Sink(Error::Io)));
    assert_eq!(broker.requests.len(), 2); // OPEN, WRITE; nothing after Io
    assert_eq!(broker.yields, 0);
    assert!(broker.played.is_empty());
}

#[test]
fn kernel_call_failure_is_io_and_stops_all_calls() {
    // Broker exit during period two: no further request, not even CLOSE.
    let broker = FakeBroker {
        dead_from: Some(1 + WRITES_PER_PERIOD + 1 + 2),
        ..FakeBroker::default()
    };
    let (result, broker) = play(broker, &pcm(3 * PERIOD_BYTES));
    assert_eq!(result, Err(PlayError::Sink(Error::Io)));
    assert_eq!(broker.requests.len(), 1 + WRITES_PER_PERIOD + 1 + 3);
    assert_eq!(broker.played.len(), 1);
}

#[test]
fn revoked_stops_without_any_further_request() {
    let broker = FakeBroker {
        overrides: [(1 + WRITES_PER_PERIOD, vec![wire::STATUS_REVOKED])].into(),
        ..FakeBroker::default()
    };
    let (result, broker) = play(broker, &pcm(2 * PERIOD_BYTES));
    assert_eq!(result, Err(PlayError::Sink(Error::Revoked)));
    assert_eq!(broker.requests.len(), 1 + WRITES_PER_PERIOD + 1);
}

#[test]
fn format_mismatch_is_refused_before_open() {
    for file in [
        wav(44_100, 2, 16, &pcm(16)),
        wav(48_000, 1, 16, &pcm(16)),
        wav(48_000, 2, 8, &pcm(16)),
        wav(48_000, 2, 24, &pcm(24)),
    ] {
        let mut broker = FakeBroker::default();
        let result = Player::new(BrokerSink::new(&mut broker), &file).err();
        assert_eq!(result, Some(PlayError::Unsupported));
        assert!(broker.requests.is_empty());
    }
}

#[test]
fn stat_reports_underruns() {
    let file = wav(48_000, 2, 16, &pcm(2 * PERIOD_BYTES));
    let mut player = Player::new(BrokerSink::new(FakeBroker::default()), &file).unwrap();
    assert_eq!(player.underruns(), Ok(3));
}

#[test]
fn explicit_stop_after_revoked_stat_cancels_the_pending_playback_error() {
    let file = wav(48_000, 2, 16, &pcm(PERIOD_BYTES));
    let mut broker = FakeBroker {
        overrides: [(1, vec![wire::STATUS_REVOKED])].into(),
        ..FakeBroker::default()
    };
    let mut player = Player::new(BrokerSink::new(&mut broker), &file).unwrap();
    assert_eq!(player.underruns(), Err(PlayError::Sink(Error::Revoked)));
    assert_eq!(player.stop(), Ok(()));
    assert_eq!(player.step(), Ok(false));
    assert_eq!(broker.ops(), [wire::OP_OPEN, wire::OP_STAT]);
}

#[test]
fn denied_and_revoked_from_stat_stop_the_player_without_further_requests() {
    for (status, expected) in [
        (wire::STATUS_DENIED, Error::Denied),
        (wire::STATUS_REVOKED, Error::Revoked),
    ] {
        let file = wav(48_000, 2, 16, &pcm(PERIOD_BYTES));
        let mut broker = FakeBroker {
            overrides: [(1, vec![status])].into(),
            ..Default::default()
        };
        let mut player = Player::new(BrokerSink::new(&mut broker), &file).unwrap();
        assert_eq!(
            player.underruns(),
            Err(PlayError::Sink(expected)),
            "status {status}"
        );
        assert_eq!(
            player.play(),
            Err(PlayError::Sink(expected)),
            "status {status}"
        );
        assert_eq!(player.step(), Ok(false), "status {status}");
        assert_eq!(player.stop(), Ok(()), "status {status}");
        assert_eq!(
            player.underruns(),
            Err(PlayError::Sink(Error::Invalid)),
            "status {status}"
        );
        assert_eq!(
            broker.ops(),
            [wire::OP_OPEN, wire::OP_STAT],
            "status {status}"
        );
    }
}

#[test]
fn bootstrap_slot_is_pending() {
    assert_eq!(broker_slot(), Err(Error::NoSys));
}

#[test]
fn volume_changes_use_only_pcm_writes_on_the_next_period() {
    let data = pcm(3 * PERIOD_BYTES);
    let file = wav(48_000, 2, 16, &data);
    let mut broker = FakeBroker::default();
    let mut p = Player::new(BrokerSink::new(&mut broker), &file).unwrap();
    assert!(p.step().unwrap());
    p.set_volume_percent(0).unwrap();
    assert!(p.step().unwrap());
    p.set_volume_percent(100).unwrap();
    assert!(!p.step().unwrap());
    assert_eq!(broker.played[0], data[..PERIOD_BYTES]);
    assert_eq!(broker.played[1], [0; PERIOD_BYTES]);
    assert_eq!(broker.played[2], data[2 * PERIOD_BYTES..]);
    assert_eq!(broker.count(wire::OP_WRITE), 3 * WRITES_PER_PERIOD);
    assert_eq!(broker.count(wire::OP_COMMIT), 3);
}
