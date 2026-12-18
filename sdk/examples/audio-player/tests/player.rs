use std::collections::VecDeque;

use nieuw_os_audio_clip::Error as WavError;
use nieuw_os_audio_player::{Error, Format, PlayError, Player, Sink, BUSY_RETRIES, DRAIN_RETRIES};

const PERIOD: usize = 480;

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Open(Format),
    Submit(Vec<u8>),
    Drain,
    Close,
    Stat,
}

#[derive(Default)]
struct Mock {
    forbid_open: bool,
    denied: bool,
    calls: Vec<Call>,
    submits: VecDeque<Result<(), Error>>,
    drains: VecDeque<Result<(), Error>>,
}

impl Sink for Mock {
    type Stream = u32;
    fn open(&mut self, format: Format) -> Result<u32, Error> {
        assert!(!self.forbid_open);
        self.calls.push(Call::Open(format));
        if self.denied {
            return Err(Error::Denied);
        }
        Ok(7)
    }
    fn period_frames(&self) -> usize {
        PERIOD
    }
    fn submit(&mut self, stream: u32, period: &[u8]) -> Result<(), Error> {
        assert_eq!(stream, 7);
        self.calls.push(Call::Submit(period.to_vec()));
        self.submits.pop_front().unwrap_or(Ok(()))
    }
    fn drain(&mut self, _: u32) -> Result<(), Error> {
        self.calls.push(Call::Drain);
        self.drains.pop_front().unwrap_or(Ok(()))
    }
    fn close(&mut self, _: u32) -> Result<(), Error> {
        self.calls.push(Call::Close);
        Ok(())
    }
    fn stat(&mut self, _: u32) -> Result<u64, Error> {
        self.calls.push(Call::Stat);
        Ok(3)
    }
}

impl Mock {
    fn submits(&self) -> Vec<&Vec<u8>> {
        self.calls
            .iter()
            .filter_map(|call| match call {
                Call::Submit(bytes) => Some(bytes),
                _ => None,
            })
            .collect()
    }
}

fn wav(rate: u32, channels: u16, bits: u16, data: &[u8]) -> Vec<u8> {
    let block = channels * bits / 8;
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&channels.to_le_bytes());
    fmt.extend_from_slice(&rate.to_le_bytes());
    fmt.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    fmt.extend_from_slice(&block.to_le_bytes());
    fmt.extend_from_slice(&bits.to_le_bytes());
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&((4 + 8 + 16 + 8 + data.len() + (data.len() & 1)) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&fmt);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() & 1 != 0 {
        out.push(0);
    }
    out
}

/// `frames` stereo frames with a nonzero, position-dependent pattern.
fn pcm(frames: usize) -> Vec<u8> {
    (0..frames * 4).map(|i| (i % 251) as u8 + 1).collect()
}

fn ok_wav(data: &[u8]) -> Vec<u8> {
    wav(48_000, 2, 16, data)
}

#[test]
fn exact_period_count_and_zero_padded_last_period() {
    let data = pcm(2 * PERIOD + 100);
    let file = ok_wav(&data);
    let mut p = Player::new(Mock::default(), &file).unwrap();
    p.play().unwrap();
    let mock = p.sink();
    let submits = mock.submits();
    assert_eq!(submits.len(), 3);
    assert!(submits.iter().all(|s| s.len() == PERIOD * 4));
    assert_eq!(submits[0][..], data[..PERIOD * 4]);
    assert_eq!(submits[1][..], data[PERIOD * 4..2 * PERIOD * 4]);
    assert_eq!(submits[2][..400], data[2 * PERIOD * 4..]);
    assert!(submits[2][400..].iter().all(|b| *b == 0));
    assert_eq!(
        mock.calls.first(),
        Some(&Call::Open(Format::S16LeStereo48k))
    );
    assert_eq!(
        &mock.calls[mock.calls.len() - 2..],
        &[Call::Drain, Call::Close]
    );
}

#[test]
fn exact_multiple_is_not_padded() {
    let data = pcm(2 * PERIOD);
    let file = ok_wav(&data);
    let mut p = Player::new(Mock::default(), &file).unwrap();
    p.play().unwrap();
    assert_eq!(p.sink().submits().len(), 2);
}

#[test]
fn unsupported_rate_channels_and_bit_depth() {
    for file in [
        wav(44_100, 2, 16, &pcm(4)),
        wav(48_000, 1, 16, &pcm(4)),
        wav(48_000, 2, 24, &[0; 24]),
    ] {
        let result = Player::new(Mock::default(), &file).err();
        assert_eq!(result, Some(PlayError::Unsupported));
    }
}

#[test]
fn truncated_and_corrupt_wav_report_audio_clip_errors() {
    let file = wav(48_000, 2, 16, &pcm(4));
    let short = &file[..file.len() - 3];
    assert!(matches!(
        Player::new(Mock::default(), short).err(),
        Some(PlayError::Wav(WavError::InvalidRiff))
    ));
    assert_eq!(
        Player::new(Mock::default(), &file[..8]).err(),
        Some(PlayError::Wav(WavError::Truncated))
    );
    let mut corrupt = file.clone();
    corrupt[0] = b'X';
    assert_eq!(
        Player::new(Mock::default(), &corrupt).err(),
        Some(PlayError::Wav(WavError::InvalidRiff))
    );
    let odd = wav(48_000, 2, 16, &[1, 2, 3]);
    assert_eq!(
        Player::new(Mock::default(), &odd).err(),
        Some(PlayError::Wav(WavError::IncompleteFrame))
    );
}

#[test]
fn busy_then_success_resubmits_the_same_period() {
    let data = pcm(PERIOD);
    let mock = Mock {
        submits: [Err(Error::Busy), Err(Error::Busy), Ok(())].into(),
        ..Mock::default()
    };
    let file = ok_wav(&data);
    let mut p = Player::new(mock, &file).unwrap();
    p.play().unwrap();
    let submits = p.sink().submits();
    assert_eq!(submits.len(), 3);
    assert!(submits.iter().all(|s| s[..] == data[..]));
}

#[test]
fn busy_until_bound_is_reported_and_stream_closed() {
    let data = pcm(2 * PERIOD);
    let mock = Mock {
        submits: (0..100).map(|_| Err(Error::Busy)).collect(),
        ..Mock::default()
    };
    let file = ok_wav(&data);
    let mut p = Player::new(mock, &file).unwrap();
    assert_eq!(p.play(), Err(PlayError::Sink(Error::Busy)));
    let mock = p.sink();
    assert_eq!(mock.submits().len(), 1 + BUSY_RETRIES as usize);
    assert_eq!(mock.calls.last(), Some(&Call::Close));
    assert!(!mock.calls.contains(&Call::Drain));
    assert_eq!(p.step(), Ok(false));
}

#[test]
fn revoked_mid_stream_stops_without_any_further_call() {
    for error in [Error::Revoked, Error::Denied] {
        let data = pcm(5 * PERIOD);
        let mock = Mock {
            submits: [Ok(()), Err(error)].into(),
            ..Mock::default()
        };
        let file = ok_wav(&data);
        let mut p = Player::new(mock, &file).unwrap();
        assert_eq!(p.play(), Err(PlayError::Sink(error)));
        assert_eq!(p.step(), Ok(false));
        assert_eq!(p.stop(), Ok(()));
        let mock = p.sink();
        assert_eq!(mock.calls.len(), 3); // open, submit, failing submit
        assert!(matches!(mock.calls.last(), Some(Call::Submit(_))));
    }
}

#[test]
fn io_is_propagated() {
    let data = pcm(3 * PERIOD);
    let mock = Mock {
        submits: [Ok(()), Err(Error::Io)].into(),
        ..Mock::default()
    };
    let file = ok_wav(&data);
    let mut p = Player::new(mock, &file).unwrap();
    assert_eq!(p.play(), Err(PlayError::Sink(Error::Io)));
    assert_eq!(p.sink().submits().len(), 2);
    assert_eq!(p.sink().calls.last(), Some(&Call::Close));
}

#[test]
fn drain_busy_is_retried_then_succeeds() {
    let mock = Mock {
        drains: [Err(Error::Busy), Err(Error::Busy), Ok(())].into(),
        ..Mock::default()
    };
    let file = ok_wav(&pcm(PERIOD));
    let mut p = Player::new(mock, &file).unwrap();
    p.play().unwrap();
    let drains = p.sink().calls.iter().filter(|c| **c == Call::Drain).count();
    assert_eq!(drains, 3);
    assert_eq!(p.sink().calls.last(), Some(&Call::Close));
}

#[test]
fn drain_busy_past_bound_is_io_not_success() {
    let mock = Mock {
        drains: (0..1000).map(|_| Err(Error::Busy)).collect(),
        ..Mock::default()
    };
    let file = ok_wav(&pcm(PERIOD));
    let mut p = Player::new(mock, &file).unwrap();
    assert_eq!(p.play(), Err(PlayError::Sink(Error::Io)));
    let drains = p.sink().calls.iter().filter(|c| **c == Call::Drain).count();
    assert_eq!(drains, 1 + DRAIN_RETRIES as usize);
    assert_eq!(p.sink().calls.last(), Some(&Call::Close));
}

#[test]
fn stop_at_period_boundary_closes_without_drain() {
    let data = pcm(4 * PERIOD);
    let file = ok_wav(&data);
    let mut p = Player::new(Mock::default(), &file).unwrap();
    assert_eq!(p.step(), Ok(true));
    assert_eq!(p.step(), Ok(true));
    assert_eq!(p.underruns(), Ok(3));
    p.stop().unwrap();
    assert_eq!(p.step(), Ok(false));
    assert_eq!(p.underruns(), Err(PlayError::Sink(Error::Invalid)));
    let mock = p.sink();
    assert_eq!(mock.submits().len(), 2);
    assert!(!mock.calls.contains(&Call::Drain));
    assert_eq!(mock.calls.last(), Some(&Call::Close));
}

#[test]
fn empty_data_chunk_submits_nothing_then_drains_and_closes() {
    let file = ok_wav(&[]);
    let mut p = Player::new(Mock::default(), &file).unwrap();
    p.play().unwrap();
    assert_eq!(
        p.sink().calls,
        [Call::Open(Format::S16LeStereo48k), Call::Drain, Call::Close]
    );
}

#[test]
fn start_frame_submits_only_the_selected_tail_and_final_padding() {
    let frames = 2 * PERIOD + 100;
    let data = pcm(frames);
    let file = ok_wav(&data);
    for start in [0, PERIOD + 3, frames - 1] {
        let mut p = Player::new_at_frame(Mock::default(), &file, start).unwrap();
        p.play().unwrap();
        let mut expected = data[start * Format::FRAME_BYTES..].to_vec();
        let period = PERIOD * Format::FRAME_BYTES;
        expected.resize(expected.len().next_multiple_of(period), 0);
        let submits = p.sink().submits();
        assert_eq!(submits.len(), expected.len() / period);
        for (samples, chunk) in submits.iter().zip(expected.chunks_exact(period)) {
            assert_eq!(samples.as_slice(), chunk);
        }
    }
}

#[test]
fn start_frame_at_exact_eof_drains_and_closes_without_submit() {
    let data = pcm(3 * PERIOD);
    let file = ok_wav(&data);
    let mut p = Player::new_at_frame(Mock::default(), &file, 3 * PERIOD).unwrap();
    p.play().unwrap();
    assert_eq!(
        p.sink().calls,
        [Call::Open(Format::S16LeStereo48k), Call::Drain, Call::Close]
    );
}

#[test]
fn start_frame_past_eof_never_opens_the_stream() {
    let file = ok_wav(&pcm(PERIOD));
    for frame in [PERIOD + 1, usize::MAX] {
        let sink = Mock {
            forbid_open: true,
            ..Mock::default()
        };
        assert_eq!(
            Player::new_at_frame(sink, &file, frame).err(),
            Some(PlayError::Sink(Error::Invalid))
        );
    }
}

#[test]
fn starting_inside_the_clip_still_requires_open_authority() {
    let file = ok_wav(&pcm(PERIOD));
    let sink = Mock {
        denied: true,
        ..Mock::default()
    };
    assert_eq!(
        Player::new_at_frame(sink, &file, 1).err(),
        Some(PlayError::Sink(Error::Denied))
    );
}

#[test]
fn volume_preserves_signed_extremes_on_retries_and_pads_after_attenuation() {
    let mock = Mock {
        submits: [Err(Error::Busy), Ok(())].into(),
        ..Mock::default()
    };
    let samples = [1i16, -1, i16::MIN, i16::MAX, -3, 3];
    let file = ok_wav(&samples.map(i16::to_le_bytes).concat());
    let mut p = Player::new_at_frame(mock, &file, 1).unwrap();
    p.set_volume_percent(50).unwrap();
    let invalid = Err(PlayError::Sink(Error::Invalid));
    assert_eq!(p.set_volume_percent(101), invalid);
    p.play().unwrap();
    assert_eq!(p.set_volume_percent(0), invalid);
    let mut expected = [-16384i16, 16383, -1, 1].map(i16::to_le_bytes).concat();
    expected.resize(PERIOD * Format::FRAME_BYTES, 0);
    let periods = p.sink().submits();
    assert_eq!(periods.len(), 2);
    for period in periods {
        assert_eq!(period.as_slice(), expected);
    }
}
