//! A synthetic recording written to disk reads back identically, through
//! the reader and through the replay source.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use codebrix_hmd_record::format::{
    Digest, FILE_HEADER_SIZE, ImageMode, RECORD_HEADER_SIZE, decode_record_header, encode_payload, kind,
};
use codebrix_hmd_record::synthetic::{SyntheticConfig, generate};
use codebrix_hmd_record::{
    ImageEncoding, LossKind, Poll, Recording, RecordingWriter, Replay, ReplayPace, SensorEvent,
    SensorSource, TimeOrdered, WriterOptions,
};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// Every field, and the pixels, of an event.
fn fingerprint(event: &SensorEvent) -> (u64, Vec<u8>, Vec<u8>) {
    let mut payload = Vec::new();
    encode_payload(event, ImageMode::CrcOnly, &mut payload).unwrap();
    let pixels = match event {
        SensorEvent::Frames(set) => set.combined().unwrap().0.to_vec(),
        _ => Vec::new(),
    };
    (event.host_ns(), payload, pixels)
}

fn write(dir: &Path, encoding: ImageEncoding, queue_depth: usize) -> (Vec<SensorEvent>, codebrix_hmd_record::WriterStats) {
    let synthetic = generate(&SyntheticConfig {
        seconds: 1.5,
        image_size: [160, 120],
        ..SyntheticConfig::default()
    });
    let mut writer = RecordingWriter::create(
        dir,
        &synthetic.info,
        &synthetic.calibration_json,
        &WriterOptions {
            encoding,
            queue_depth,
            ..WriterOptions::default()
        },
    )
    .unwrap();
    let mut kept = Vec::new();
    for event in &synthetic.events {
        if writer.push(event.clone()).unwrap() {
            kept.push(event.clone());
        }
    }
    let stats = writer.finish(serde_json::json!({ "test": true })).unwrap();
    (kept, stats)
}

#[test]
fn a_recording_reads_back_identically() {
    for encoding in [ImageEncoding::Rice1, ImageEncoding::Raw] {
        let dir = scratch(&format!("round-trip-{}", encoding.name()));
        let (written, stats) = write(&dir, encoding, 100_000);
        assert_eq!(stats.frames_dropped + stats.events_dropped, 0);
        assert_eq!(stats.events_written as usize, written.len());
        if encoding == ImageEncoding::Rice1 {
            assert!(stats.compression_ratio() > 1.5, "ratio {}", stats.compression_ratio());
        } else {
            assert_eq!(stats.image_bytes_raw, stats.image_bytes_stored);
        }

        // The format name every recording made so far carries (also those made before the
        // crate got its codebrix- prefix): renaming it would make them all unreadable.
        let header: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("header.json")).unwrap()).unwrap();
        assert_eq!(header["format"], "hmd-record");
        let recording = Recording::open(&dir, None).unwrap();
        assert_eq!(recording.header.image_encoding, encoding);
        assert_eq!(recording.header.source.frame_rate, 30);
        assert_eq!(recording.calibration.cameras.len(), 2);
        let summary = recording.summary.as_ref().unwrap();
        assert_eq!(summary["complete"], true);
        let mut reader = recording.events().unwrap();
        let mut count = 0;
        let mut digest = Digest::default();
        for (original, read) in written.iter().zip(&mut reader) {
            let read = read.unwrap();
            assert_eq!(fingerprint(original), fingerprint(&read));
            digest.update(original).unwrap();
            count += 1;
        }
        assert_eq!(count, written.len());
        assert!(reader.next().is_none());
        let read_stats = reader.stats();
        assert_eq!(read_stats.intact(), Some(true), "{read_stats:?}");
        assert_eq!(read_stats.digest, stats.digest);
        assert_eq!(digest.value(), stats.digest);

        // The replay source delivers the same, and then ends.
        let mut replay = Replay::open(&dir, ReplayPace::AsFastAsPossible, None).unwrap();
        assert_eq!(replay.info().cameras.len(), 2);
        let mut replayed = 0;
        loop {
            match replay.poll(Duration::ZERO).unwrap() {
                Poll::Event(event) => {
                    assert_eq!(fingerprint(&event), fingerprint(&written[replayed]));
                    replayed += 1;
                }
                Poll::Idle => panic!("a recording is never idle when played as fast as possible"),
                Poll::End => break,
            }
        }
        assert_eq!(replayed, written.len());
        assert_eq!(replay.read_stats().intact(), Some(true));
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn real_time_replay_keeps_the_recorded_pace() {
    let dir = scratch("real-time");
    let (written, _) = write(&dir, ImageEncoding::Rice1, 100_000);
    let span_ns = written.last().unwrap().host_ns() - written[0].host_ns();
    let mut replay = Replay::open(&dir, ReplayPace::RealTime { speed: 4.0 }, None).unwrap();
    let started = std::time::Instant::now();
    let mut n = 0;
    let mut idle = 0;
    loop {
        match replay.poll(Duration::from_micros(100)).unwrap() {
            Poll::Event(_) => n += 1,
            Poll::Idle => idle += 1,
            Poll::End => break,
        }
    }
    let wall = started.elapsed().as_secs_f64();
    let expected = span_ns as f64 * 1e-9 / 4.0;
    assert_eq!(n, written.len());
    assert!(idle > 0);
    assert!(wall >= expected * 0.98 && wall < expected + 0.3, "{wall} s, expected {expected} s");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn time_ordering_puts_frames_among_their_motion_samples() {
    let dir = scratch("ordered");
    write(&dir, ImageEncoding::Rice1, 100_000);
    let replay = Replay::open(&dir, ReplayPace::AsFastAsPossible, None).unwrap();
    let mut ordered = TimeOrdered::new(replay, Duration::from_millis(60));
    let mut last = 0;
    let mut frames = 0;
    loop {
        match ordered.poll(Duration::ZERO).unwrap() {
            Poll::Event(event) => {
                if let Some(t) = event.sensor_ns() {
                    assert!(t >= last, "{t} after {last}");
                    last = t;
                }
                frames += matches!(event, SensorEvent::Frames(_)) as usize;
            }
            Poll::Idle => {}
            Poll::End => break,
        }
    }
    assert!(frames > 30);
    assert_eq!(ordered.late(), 0);
    fs::remove_dir_all(&dir).unwrap();
}

/// The offset of the middle byte of the first payload (of a record other than the end
/// record) that reaches past the middle of `stream`.
///
/// Why not simply the stream's middle byte: a record's CRC covers its PAYLOAD only. Of the
/// 24-byte record header, a damaged magic, kind or length is noticed (the stream is then
/// reported as truncated, or the record as undecodable), a damaged host time only through
/// the end record's digest, and the three reserved bytes not at all. Flipping the byte at
/// `stream.len() / 2` instead made the test fail now and then (measured: 6 of 40 runs
/// with every CPU core kept busy, 1 of 40 runs of this test binary on a lightly loaded
/// machine): when the machine is busy the writer, with its queue of one, keeps only a
/// handful of events (failing runs had 5 records in 2114 bytes and 11 in 4238), and the
/// middle byte then often lies in a record header instead of a frame payload (in the
/// failing run that was examined: byte 12 of a loss record's header, the host time). The
/// reader was right; the test's choice of byte was not.
fn middle_of_a_payload(stream: &[u8]) -> usize {
    let middle = stream.len() / 2;
    let mut at = FILE_HEADER_SIZE;
    let mut last = None;
    while at + RECORD_HEADER_SIZE <= stream.len() {
        let header: &[u8; RECORD_HEADER_SIZE] = stream[at..at + RECORD_HEADER_SIZE].try_into().unwrap();
        let record = decode_record_header(header).unwrap();
        let payload = at + RECORD_HEADER_SIZE;
        if record.kind != kind::END && record.length > 0 {
            last = Some(payload + record.length / 2);
            if payload + record.length > middle {
                break;
            }
        }
        at = payload + record.length;
    }
    last.expect("the recording holds at least one record with a payload")
}

#[test]
fn drops_are_counted_in_the_stream_and_a_cut_recording_is_detected() {
    let dir = scratch("drops");
    // A queue of one cannot keep up with events pushed as fast as possible.
    let (written, stats) = write(&dir, ImageEncoding::Rice1, 1);
    assert!(stats.frames_dropped + stats.events_dropped > 0);
    let recording = Recording::open(&dir, None).unwrap();
    let summary = recording.summary.clone().unwrap();
    let unreported = summary["unreported_drops_at_end"]["frames"].as_u64().unwrap()
        + summary["unreported_drops_at_end"]["events"].as_u64().unwrap();
    let mut reported = 0;
    let mut events = 0;
    for event in recording.events().unwrap() {
        match event.unwrap() {
            SensorEvent::Loss(loss) => {
                assert!(matches!(
                    loss.kind,
                    LossKind::WriterFramesDropped | LossKind::WriterEventsDropped
                ));
                reported += loss.count;
            }
            _ => events += 1,
        }
    }
    assert_eq!(events, written.len());
    assert_eq!(reported + unreported, stats.frames_dropped + stats.events_dropped);

    // Cut the stream in the middle of a record: the reader notices.
    let stream = dir.join("stream.bin");
    let bytes = fs::read(&stream).unwrap();
    fs::write(&stream, &bytes[..bytes.len() * 2 / 3]).unwrap();
    let mut reader = Recording::open(&dir, None).unwrap().events().unwrap();
    for event in &mut reader {
        event.unwrap();
    }
    let read = reader.stats();
    assert!(read.truncated);
    assert_eq!(read.intact(), None);
    // Damage one byte inside a record's payload: counted, the rest still read.
    let mut damaged = bytes.clone();
    let at = middle_of_a_payload(&bytes);
    damaged[at] ^= 0x40;
    fs::write(&stream, &damaged).unwrap();
    let mut reader = Recording::open(&dir, None).unwrap().events().unwrap();
    for event in &mut reader {
        event.unwrap();
    }
    let read = reader.stats();
    assert_eq!(read.bad_records + read.image_mismatches, 1, "{read:?}");
    assert_eq!(read.intact(), Some(false));
    fs::remove_dir_all(&dir).unwrap();
}

/// A lean recording keeps one room frame set in N (and says so in a note at the start);
/// motion sensor reports are all kept; with a time limit, camera frames end with a note.
#[test]
fn a_lean_recording_keeps_one_room_frame_set_in_n() {
    let synthetic = generate(&SyntheticConfig { seconds: 1.5, image_size: [160, 120], ..SyntheticConfig::default() });
    let frames = synthetic.events.iter().filter(|e| matches!(e, SensorEvent::Frames(_))).count();
    let imu = synthetic.events.iter().filter(|e| matches!(e, SensorEvent::Imu(_))).count();
    for (every, limit) in [(3u32, None), (0, None), (1, Some(0.0))] {
        let dir = scratch(&format!("round-trip-lean-{every}-{}", limit.is_some()));
        let mut writer = RecordingWriter::create(
            &dir,
            &synthetic.info,
            &synthetic.calibration_json,
            &WriterOptions { queue_depth: 100_000, room_frames_every: every, max_frame_seconds: limit, ..WriterOptions::default() },
        )
        .unwrap();
        for event in &synthetic.events {
            assert!(writer.push(event.clone()).unwrap());
        }
        let stats = writer.finish(serde_json::json!({})).unwrap();
        let events: Vec<SensorEvent> = Recording::open(&dir, None).unwrap().events().unwrap().map(Result::unwrap).collect();
        let kept = events.iter().filter(|e| matches!(e, SensorEvent::Frames(_))).count();
        let notes: Vec<&str> = events.iter().filter_map(|e| if let SensorEvent::Note(n) = e { Some(n.text.as_str()) } else { None }).collect();
        let expected = match (every, limit) {
            (_, Some(_)) => 0,
            (0, _) => 0,
            (n, _) => frames.div_ceil(n as usize),
        };
        assert_eq!(kept, expected, "every {every}, limit {limit:?}");
        assert_eq!(stats.frames_left_out as usize, frames - kept);
        assert_eq!(events.iter().filter(|e| matches!(e, SensorEvent::Imu(_))).count(), imu);
        assert!(notes[0].starts_with(codebrix_hmd_record::LEAN_NOTE), "{notes:?}");
        if limit.is_some() {
            assert!(notes.iter().any(|n| n.starts_with(codebrix_hmd_record::CAMERA_FRAMES_END_NOTE)), "{notes:?}");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
