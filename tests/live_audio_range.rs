#[test]
#[ignore = "requires network access to the Blender Foundation reference"]
fn live_audio_range() {
    use std::io::{Read, Seek, SeekFrom};
    use veloce::providers::youtube::LeanProvider;
    let mut provider = LeanProvider::new().unwrap();
    let id = "wuRe9VnV1js";
    let recording = provider.recording(id, Default::default()).unwrap();
    eprintln!("Resolved native AAC at {} bps", recording.ticket.bitrate);
    let mut reader = recording.open_audio(Default::default()).unwrap();
    let before = provider.metrics();
    assert!(recording.same_audio(&provider.recording(id, Default::default()).unwrap()));
    assert_eq!(provider.metrics(), before);
    let mut bytes = [0; 12];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes[4..8], b"ftyp");
    reader.seek(SeekFrom::Start(1_048_576)).unwrap();
    reader.read_exact(&mut bytes).unwrap();
    reader.seek(SeekFrom::End(-12)).unwrap();
    reader.read_exact(&mut bytes).unwrap();
    reader.seek(SeekFrom::Start(0)).unwrap();
    let audio = rodio::Decoder::builder()
        .with_byte_len(reader.byte_len())
        .with_data(std::io::BufReader::new(reader))
        .with_hint("m4a")
        .build()
        .unwrap();
    let samples: Vec<_> = audio.take(480_000).collect();
    assert_eq!(samples.len(), 480_000);
    assert!(samples.iter().all(|s| s.is_finite()));
    assert!(samples.iter().any(|s| s.abs() > 0.0001));
}
