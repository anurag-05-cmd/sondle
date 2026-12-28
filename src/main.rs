// The production player is a native Windows GUI. Keep the engine CLI and
// Rust test harness on the console subsystem for automation and diagnostics.
#![cfg_attr(
    all(windows, studio_frontend, not(test)),
    windows_subsystem = "windows"
)]

#[cfg(all(windows, not(studio_frontend), feature = "legacy-gui"))]
mod gui;
#[cfg(all(windows, studio_frontend))]
mod studio {
    include!("../prototypes/studio-slint/src/live.rs");
}
#[cfg(windows)]
mod media;
#[cfg(windows)]
mod playlist;
mod queue;
mod range;
#[cfg(windows)]
mod session;
#[cfg(windows)]
mod streaming;
#[cfg(any(windows, test))]
mod youtube_input;

use std::error::Error;
use std::ffi::OsStr;
use veloce::providers::{MusicProvider, StreamResolver, direct::DirectProvider};
#[cfg(windows)]
mod windows;

fn main() -> std::process::ExitCode {
    let result = run();
    veloce::diagnostics::finish();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sondle: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let usage = concat!(
        "Sondle ",
        env!("CARGO_PKG_VERSION"),
        "\nUsage: sondle gui [file|authorized-https-url|yt:authorized-id ...]\n       sondle play <WAV or M4A path or HTTPS URL>\n       sondle play-queue <input1> [input2 ... input32]\n       sondle profile-queue <input1> [input2 ... input32]\n       sondle profile <input> [cycles]\n       sondle resilient-play <authorized-https-url>\n       sondle resilient-profile <authorized-https-url>\n       sondle transport-probe <authorized-https-url>\n       sondle device-smoke\n       sondle catalog-search <manifest.json> <query>\n       sondle play-catalog <manifest.json> <track-id> [track-id ...]\n       sondle profile-catalog <manifest.json> <track-id> [track-id ...]\n       sondle music-search <query>\n       sondle music-play <track-id> [track-id ...]\n       sondle music-profile <track-id> [track-id ...]\n       sondle yt-search <query>\n       sondle resolver-version\n       sondle songs-search <query>\n       sondle yt-resolve <video-id>\n       sondle yt-play <video-id-or-url> [video-id-or-url ...]\n       sondle yt-profile <video-id-or-url> [video-id-or-url ...]\n       sondle yt-bench <authorized-video-id-or-url> [more ...]\n       sondle yt-bench-headless <authorized-video-id-or-url> [more ...]\n       sondle engine <file|authorized-https-url|yt:authorized-id> [more ...]\n       sondle engine-headless <file|authorized-https-url|yt:authorized-id> [more ...]\n       sondle yt-session <authorized-video-id-or-url> [more ...]\n       sondle yt-session-headless <authorized-video-id-or-url> [more ...]\n       sondle yt-direct-play <video-id-or-url> [more ...]\n       sondle yt-direct-profile <video-id-or-url> [more ...]\n       sondle yt-search-play <query> <result-number>\n       sondle yt-search-profile <query> <result-number>"
    );
    let command = args.next();
    let desktop = command.is_none() || command.as_deref() == Some(OsStr::new("gui"));
    veloce::diagnostics::init(env!("CARGO_PKG_VERSION"), desktop);
    #[cfg(windows)]
    if let Some(mode @ ("queue-probe" | "queue-device-probe")) =
        command.as_deref().and_then(OsStr::to_str)
    {
        let script = args.next().ok_or("expected probe script")?;
        let entries = args
            .take(33)
            .map(media::Entry::parse)
            .collect::<Result<Vec<_>>>()?;
        if entries.is_empty() || entries.len() > 32 {
            return Err("expected 1-32 sources".into());
        }
        return session::queue_probe(
            entries,
            script.to_str().ok_or("invalid script")?,
            mode == "queue-probe",
        );
    }
    #[cfg(windows)]
    if command.as_deref() == Some(OsStr::new("resolver-bench")) {
        let input = args.next().ok_or("expected video ID")?;
        let id = youtube_input::video_id(input.to_str().ok_or("invalid video ID")?)?;
        for pass in ["cold", "warm"] {
            let start = std::time::Instant::now();
            let result = media::recording(&id, Default::default()).map(|item| item.ticket);
            let error = result.as_ref().err().map(|e| {
                e.downcast_ref::<veloce::providers::ProviderError>()
                    .map_or("unavailable".into(), |e| e.to_string())
            });
            println!(
                "{}",
                serde_json::json!({"provider":"innertube","pass":pass,"ms":start.elapsed().as_secs_f64()*1000.0,"ok":result.is_ok(),"error":error,"bitrate":result.as_ref().ok().map(|t|t.bitrate)})
            );
            result?;
        }
        return Ok(());
    }
    #[cfg(all(windows, any(studio_frontend, feature = "legacy-gui")))]
    if command.is_none() || command.as_deref() == Some(OsStr::new("gui")) {
        let entries = args
            .take(33)
            .map(media::Entry::parse)
            .collect::<Result<Vec<_>>>()?;
        if entries.len() > 32 {
            return Err("GUI supports at most 32 queued sources".into());
        }
        #[cfg(studio_frontend)]
        return studio::run(entries);
        #[cfg(not(studio_frontend))]
        return gui::run(entries, false);
    }
    #[cfg(windows)]
    if command.as_deref() == Some(OsStr::new("indexed-seek-smoke")) {
        let path = args.next().ok_or("missing fragmented audio fixture")?;
        return session::indexed_seek_smoke(&path);
    }
    #[cfg(all(windows, studio_frontend))]
    if command.as_deref() == Some(OsStr::new("studio-offline-probe")) {
        let port = args
            .next()
            .and_then(|arg| arg.to_str()?.parse::<u16>().ok())
            .ok_or("missing fixture port")?;
        return studio::downloads::offline_probe(port);
    }
    #[cfg(all(windows, studio_frontend))]
    if command.as_deref() == Some(OsStr::new("studio-snapshots")) {
        return studio::snapshots(args.next().ok_or("missing new snapshot folder")?);
    }
    #[cfg(all(windows, studio_frontend))]
    if command.as_deref() == Some(OsStr::new("studio-keyboard-probe")) {
        let audio = args.next().ok_or("missing keyboard audio fixture")?;
        let report = args.next().ok_or("missing keyboard report path")?;
        return studio::keyboard_probe(audio, report);
    }
    #[cfg(all(windows, studio_frontend))]
    if command.as_deref() == Some(OsStr::new("studio-drag-probe")) {
        let path = args.next().ok_or("missing probe library path")?;
        return studio::drag_probe(path);
    }
    #[cfg(all(windows, studio_frontend))]
    if command.as_deref() == Some(OsStr::new("studio-feature-probe")) {
        return studio::feature_probe(
            args.next().ok_or("missing local audio fixture")?,
            args.next().as_deref() == Some(OsStr::new("import")),
        );
    }
    #[cfg(all(windows, studio_frontend))]
    if command.as_deref() == Some(OsStr::new("studio-transition-device")) {
        let path = args.next().ok_or("missing local audio fixture")?;
        return studio::transition_smoke(path, false);
    }
    #[cfg(all(windows, studio_frontend))]
    if command.as_deref() == Some(OsStr::new("studio-smoke")) {
        let path = args.next().ok_or("missing local audio fixture")?;
        return studio::smoke(path);
    }
    #[cfg(all(windows, not(studio_frontend), feature = "legacy-gui"))]
    if command.as_deref() == Some(OsStr::new("gui-legacy")) {
        let entries = args
            .take(32)
            .map(media::Entry::parse)
            .collect::<Result<Vec<_>>>()?;
        return gui::run(entries, false);
    }
    #[cfg(all(windows, not(studio_frontend), feature = "legacy-gui"))]
    if command.as_deref() == Some(OsStr::new("gui-smoke")) {
        return gui::run(Vec::new(), true);
    }
    #[cfg(all(windows, not(studio_frontend), feature = "legacy-gui"))]
    if command.as_deref() == Some(OsStr::new("gui-live-queue-smoke")) {
        let entries = args
            .take(3)
            .map(media::Entry::parse)
            .collect::<Result<Vec<_>>>()?;
        return gui::live_queue_smoke(entries);
    }
    #[cfg(all(windows, not(studio_frontend), feature = "legacy-gui"))]
    if command.as_deref() == Some(OsStr::new("gui-engine-smoke")) {
        let entries = args
            .take(33)
            .map(media::Entry::parse)
            .collect::<Result<Vec<_>>>()?;
        return gui::engine_smoke(entries);
    }
    #[cfg(windows)]
    if let Some(mode @ ("engine" | "engine-headless" | "fixture-fast")) =
        command.as_deref().and_then(OsStr::to_str)
    {
        let entries = args
            .take(33)
            .map(media::Entry::parse)
            .collect::<Result<Vec<_>>>()?;
        if entries.is_empty() || entries.len() > 32 {
            return Err("engine requires 1-32 media sources".into());
        }
        if mode == "fixture-fast" {
            return session::run_fixture(&entries);
        }
        return session::run_entries(&entries, mode == "engine-headless", true);
    }
    if let Some(mode @ ("resilient-play" | "resilient-profile" | "transport-probe")) =
        command.as_deref().and_then(OsStr::to_str)
    {
        let url = args.next().ok_or(usage)?;
        let url = url.to_str().ok_or("invalid media URL")?;
        if args.next().is_some() {
            return Err(usage.into());
        }
        let mut reader = veloce::transport::ResumableReader::open(
            url,
            veloce::transport::Cancellation::default(),
        )?;
        if mode == "transport-probe" {
            let bytes = std::io::copy(&mut reader, &mut std::io::stdout().lock())?;
            eprintln!(
                "transport_complete bytes={bytes} metrics={:?}",
                reader.metrics()
            );
        } else {
            let failure = reader.failure.clone();
            let result = process(reader, mode == "resilient-profile");
            if let Some(kind) = failure.get() {
                return Err(format!("resumable media read failed ({kind})").into());
            }
            result?;
        }
        return Ok(());
    }
    #[cfg(windows)]
    if let Some(worker @ ("collection-worker" | "collection-worker-fixture")) =
        command.as_deref().and_then(OsStr::to_str)
    {
        use veloce::providers::catalog;
        let mode = args.next().ok_or("missing collection mode")?;
        let value = args.next().ok_or("missing collection value")?;
        let value = value.to_str().ok_or("invalid collection value")?;
        if args.next().is_some() {
            return Err("expected exactly one collection value".into());
        }
        let fixture = worker == "collection-worker-fixture";
        match mode.to_str() {
            Some("albums" | "playlists") => {
                let album = mode == "albums";
                let result = if fixture {
                    Ok(catalog::collection_fixture(album))
                } else {
                    catalog::search_collections(value, album)
                };
                println!("{}", catalog::encode_collections(result));
            }
            Some("artists") => {
                let result = if fixture {
                    Ok(catalog::artist_fixture())
                } else {
                    catalog::search_artists(value)
                };
                println!("{}", catalog::encode_collections(result));
            }
            Some("song-album") => {
                let result = if fixture {
                    Ok(catalog::collection_fixture(true))
                } else {
                    catalog::song_album(value)
                };
                println!("{}", catalog::encode_collections(result));
            }
            Some("suggestions") => {
                let result = if fixture {
                    Ok(vec![format!("{value} music")])
                } else {
                    catalog::suggestions(value)
                };
                println!("{}", catalog::encode_suggestions(result));
            }
            Some(kind @ ("radio" | "discover")) => {
                let result = if fixture {
                    catalog::fixture()
                } else if kind == "radio" {
                    catalog::radio(value)
                } else {
                    catalog::search(value)
                };
                println!("{}", catalog::encode_collection_tracks(result));
            }
            Some("song-search") => {
                let result = if fixture {
                    catalog::fixture()
                } else {
                    catalog::search_more(value)
                };
                println!("{}", catalog::encode_collection_tracks(result));
            }
            Some("playlist-tracks") if fixture && value == "PLsondle2500" => {
                let tracks = (0..2500)
                    .map(|i| catalog::Song {
                        id: format!("{:011}", i % 2000),
                        title: format!("Recording {i}"),
                        artist: format!("Artist {}", i % 100),
                        album: None,
                        duration_ms: Some(180_000),
                        artwork: None,
                    })
                    .collect();
                println!(
                    "{}",
                    catalog::encode_details(
                        Ok(tracks),
                        serde_json::json!({"title":"Large import","complete":true,"total":2500})
                    )
                );
            }
            Some("album-tracks" | "playlist-tracks" | "artist-tracks") => {
                let result = if fixture {
                    catalog::fixture()
                } else {
                    match catalog::collection_details(value, mode == "album-tracks") {
                        Ok((songs, details)) => {
                            println!("{}", catalog::encode_details(Ok(songs), details));
                            return Ok(());
                        }
                        Err(error) => Err(error),
                    }
                };
                println!("{}", catalog::encode_collection_tracks(result));
            }
            _ => return Err("invalid collection mode".into()),
        }
        return Ok(());
    }
    #[cfg(windows)]
    if let Some(
        mode @ ("catalog-worker"
        | "catalog-worker-fixture"
        | "songs-search"
        | "songs-search-fixture"),
    ) = command.as_deref().and_then(OsStr::to_str)
    {
        let query = args.next().ok_or("missing query")?;
        let query = query.to_str().ok_or("invalid query")?;
        if args.next().is_some() {
            return Err("expected exactly one query".into());
        }
        if mode.starts_with("catalog-worker") {
            let started = std::time::Instant::now();
            let result = if mode == "catalog-worker-fixture" {
                veloce::providers::catalog::fixture()
            } else {
                veloce::providers::catalog::search(query)
            };
            let peak = windows::snapshot()
                .ok()
                .and_then(|s| s["peak_working_set_bytes"].as_u64());
            println!(
                "{}",
                veloce::providers::catalog::encode(result, peak, started.elapsed().as_millis())
            );
        } else {
            let report =
                veloce::providers::external::search_music(query, mode == "songs-search-fixture")?;
            for song in report.songs {
                println!(
                    "{} | {} | {} | {} | {}s | cover={}",
                    song.id,
                    song.title,
                    song.artist,
                    song.album.as_deref().unwrap_or("-"),
                    song.duration_ms.unwrap_or(0) / 1000,
                    song.artwork.is_some()
                );
            }
        }
        return Ok(());
    }
    #[cfg(windows)]
    if command.as_deref() == Some(OsStr::new("resolver-version")) {
        if args.next().is_some() {
            return Err("resolver-version takes no arguments".into());
        }
        println!("InnerTube (native)");
        return Ok(());
    }
    if command.as_deref().and_then(OsStr::to_str) == Some("yt-search") {
        let query = args.next().ok_or("missing query")?;
        if args.next().is_some() {
            return Err("yt-search expects one query".into());
        }
        let mut catalog = veloce::providers::youtube::LeanProvider::new()?;
        for track in catalog.search(query.to_str().ok_or("invalid query")?)? {
            println!("{} | {} | {}", track.id, track.title, track.artist);
        }
        return Ok(());
    }
    #[cfg(windows)]
    if let Some(mode @ ("yt-search-play" | "yt-search-profile")) =
        command.as_deref().and_then(OsStr::to_str)
    {
        let query = args.next().ok_or("missing query")?;
        let selection = args.next().ok_or("missing result number (1-20)")?;
        let selection: usize = selection.to_str().ok_or("invalid result number")?.parse()?;
        if args.next().is_some() || !(1..=20).contains(&selection) {
            return Err("expected a query and result number (1-20)".into());
        }
        let mut catalog = veloce::providers::youtube::LeanProvider::new()?;
        let tracks = catalog.search(query.to_str().ok_or("invalid query")?)?;
        let track = tracks.get(selection - 1).ok_or("result not found")?;
        let id = youtube_input::video_id(&track.id)?;
        println!("selected_video_id={id}");
        drop(tracks);
        drop(catalog);
        return session::run(&[id], mode == "yt-search-profile");
    }
    #[cfg(windows)]
    if let Some(
        mode @ ("yt-resolve"
        | "yt-play"
        | "yt-profile"
        | "yt-direct-play"
        | "yt-direct-profile"
        | "yt-bench"
        | "yt-bench-headless"
        | "yt-session"
        | "yt-session-headless"),
    ) = command.as_deref().and_then(OsStr::to_str)
    {
        let ids: Vec<_> = args
            .take(33)
            .map(|arg| youtube_input::video_id(arg.to_str().unwrap_or_default()))
            .collect::<std::result::Result<_, _>>()?;
        if ids.is_empty() || ids.len() > 32 || (mode == "yt-resolve" && ids.len() != 1) {
            return Err("resolver requires 1-32 videos (one for yt-resolve)".into());
        }
        if mode == "yt-resolve" {
            let item = media::recording(&ids[0], Default::default())?;
            println!("provider=innertube bitrate={}", item.ticket.bitrate);
            return Ok(());
        }
        return session::run(
            &ids,
            mode.ends_with("-profile") || mode.ends_with("-headless"),
        );
    }
    if let Some(
        mode @ ("catalog-search" | "play-catalog" | "profile-catalog" | "music-search"
        | "music-play" | "music-profile"),
    ) = command.as_deref().and_then(OsStr::to_str)
    {
        let mut provider = if mode.starts_with("music-") {
            DirectProvider::open_music()?
        } else {
            let manifest = args.next().ok_or("missing catalog manifest path")?;
            DirectProvider::open(manifest)?
        };
        if matches!(mode, "catalog-search" | "music-search") {
            let query = args.next().ok_or("missing catalog query")?;
            let query = query.to_str().ok_or("query must be Unicode")?;
            if args.next().is_some() {
                return Err("catalog-search expects one query".into());
            }
            for track in provider.search(query)? {
                println!("{} | {} | {}", track.id, track.title, track.artist);
            }
            return Ok(());
        }
        let ids: Vec<_> = args.take(33).collect();
        if ids.is_empty() || ids.len() > 32 {
            return Err("catalog playback requires 1-32 track IDs".into());
        }
        let profile = matches!(mode, "profile-catalog" | "music-profile");
        #[cfg(windows)]
        if profile {
            windows::sqlite_probe()?;
        }
        // Resolve only when needed, so an explicitly expiring ticket is
        // validated immediately before opening its audio stream.
        for (index, id) in ids.iter().enumerate() {
            let id = id.to_str().ok_or("invalid track ID")?;
            let ticket = provider.resolve(id)?;
            let block = if mode.starts_with("music-") {
                1024 * 1024
            } else {
                64 * 1024
            };
            play_ticket(ticket, block, profile)?;
            println!("catalog_track={}", index + 1);
            #[cfg(windows)]
            if profile {
                windows::memory()?;
            }
        }
        return Ok(());
    }
    if let Some("play-queue" | "profile-queue") = command.as_deref().and_then(OsStr::to_str) {
        let profile = command.as_deref().and_then(OsStr::to_str) == Some("profile-queue");
        let entries = queue::parse_entries(args)?;
        #[cfg(windows)]
        if profile {
            windows::sqlite_probe()?;
        }
        queue::play_queue(entries, |prepared| {
            let failure = prepared.failure.clone();
            let result = process(prepared.input, profile);
            if let Some(kind) = failure.as_ref().and_then(|flag| flag.get()) {
                return Err(format!("queued media read failed ({kind})").into());
            }
            result?;
            if profile {
                #[cfg(windows)]
                windows::memory()?;
            }
            Ok(())
        })?;
        return Ok(());
    }
    let profile = match command.as_deref().and_then(OsStr::to_str) {
        None | Some("--help" | "-h") => {
            println!("{usage}");
            return Ok(());
        }
        Some("--version" | "-V") => {
            println!("sondle {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("device-smoke") => {
            if args.next().is_some() {
                return Err(usage.into());
            }
            #[cfg(windows)]
            windows::device_smoke()?;
            #[cfg(not(windows))]
            return Err("device-smoke requires Windows".into());
            return Ok(());
        }
        Some("play") => false,
        Some("profile") => true,
        _ => return Err(usage.into()),
    };
    let input = args.next().ok_or(usage)?;
    let cycles = if profile {
        args.next()
            .map(|n| n.to_string_lossy().parse::<u32>())
            .transpose()?
            .unwrap_or(1)
    } else {
        1
    };
    if args.next().is_some() || !(1..=1000).contains(&cycles) {
        return Err(usage.into());
    }
    #[cfg(windows)]
    if profile {
        windows::sqlite_probe()?;
    }
    for cycle in 1..=cycles {
        if let Some(url) = input
            .to_str()
            .filter(|arg| arg.starts_with("https://") || arg.starts_with("http://"))
        {
            let reader = range::RangeReader::open(url)?;
            let failure = reader.failure.clone();
            let result = process(reader, profile);
            if let Some(kind) = failure.get() {
                return Err(format!("media read failed ({kind})").into());
            }
            result?;
        } else {
            process(std::fs::File::open(&input)?, profile)?;
        }
        if profile {
            println!("cycle={cycle}");
            #[cfg(windows)]
            windows::memory()?;
        }
    }
    Ok(())
}

fn play_ticket(ticket: veloce::providers::StreamTicket, block: u64, profile: bool) -> Result<()> {
    play_ticket_with_duration(ticket, block, profile, None)
}

fn play_ticket_with_duration(
    ticket: veloce::providers::StreamTicket,
    block: u64,
    profile: bool,
    expected_duration: Option<f64>,
) -> Result<()> {
    ticket.ensure_fresh()?;
    let reader = range::RangeReader::open_with_headers(&ticket.url, block, ticket.headers)
        .map_err(|error| {
            std::io::Error::new(
                error.kind(),
                format!("could not open authorized catalog audio ({error})"),
            )
        })?;
    let failure = reader.failure.clone();
    let result = process_with_duration(reader, profile, expected_duration);
    if let Some(kind) = failure.get() {
        return Err(format!("catalog media read failed ({kind})").into());
    }
    result
}

fn process(
    input: impl std::io::Read + std::io::Seek + Send + Sync + 'static,
    profile: bool,
) -> Result<()> {
    process_with_duration(input, profile, None)
}

fn process_with_duration(
    input: impl std::io::Read + std::io::Seek + Send + Sync + 'static,
    profile: bool,
    expected_duration: Option<f64>,
) -> Result<()> {
    let source = rodio::Decoder::try_from(std::io::BufReader::new(input))?;
    let decoded = render_source(source, profile, false, || {})?;
    if let Some(expected) = expected_duration {
        println!("decoded_audio_seconds={decoded:.3}");
        validate_duration(expected, decoded)?;
    }
    Ok(())
}

fn render_source(
    mut source: impl rodio::Source,
    profile: bool,
    stop_after_first: bool,
    first_pcm: impl FnOnce(),
) -> Result<f64> {
    let mut first = Some(first_pcm);
    let channels = source.channels();
    let rate = source.sample_rate();
    if !(1..=8).contains(&channels) || !(8000..=192000).contains(&rate) {
        return Err("unsupported PCM layout".into());
    }
    #[cfg(windows)]
    let mut device = if profile {
        None
    } else {
        Some(session::output::Output::new(
            Default::default(),
            false,
            "",
            Default::default(),
        )?)
    };
    #[cfg(not(windows))]
    if !profile {
        return Err("audio output requires Windows".into());
    }
    #[cfg(windows)]
    let (mut convert, mut stereo) = (session::output::Resampler::default(), Vec::new());
    let mut input = Vec::with_capacity(512 * channels as usize);
    let mut count = 0u64;
    let mut peak = 0f32;
    loop {
        input.clear();
        input.extend(source.by_ref().take(512 * channels as usize));
        if input.is_empty() {
            break;
        }
        for &x in &input {
            if !x.is_finite() {
                return Err("invalid PCM".into());
            }
            peak = peak.max(x.abs())
        }
        #[cfg(windows)]
        if let Some(out) = &mut device {
            use session::pcm::{Block, FRAMES};
            convert.convert(
                &input,
                channels as usize,
                rate as f64 / out.rate as f64,
                1.,
                &mut stereo,
            );
            for chunk in stereo.chunks(FRAMES) {
                while out.depth() >= 20 {
                    out.check()?;
                    std::thread::sleep(std::time::Duration::from_millis(4))
                }
                let mut block = Block::new(0, 0);
                block.len = chunk.len();
                block.data[..chunk.len()].copy_from_slice(chunk);
                out.push(block);
            }
        }
        count += input.len() as u64;
        if let Some(f) = first.take() {
            f()
        }
        if stop_after_first {
            break;
        }
    }
    if count == 0 {
        return Err("no audio decoded".into());
    }
    if profile {
        println!("rate={rate} channels={channels} samples={count} peak={peak:.6}");
    }
    #[cfg(windows)]
    if let Some(out) = device {
        while out.depth() > 0 {
            out.check()?;
            std::thread::sleep(std::time::Duration::from_millis(4))
        }
    }
    Ok(count as f64 / (rate as f64 * channels as f64))
}

fn validate_duration(expected: f64, decoded: f64) -> Result<()> {
    // Small AAC encoder padding and rounded catalog durations are normal.
    let tolerance = (expected * 0.01).clamp(0.1, 2.0);
    if !decoded.is_finite() || (expected - decoded).abs() > tolerance {
        return Err("decoded duration differs from expected recording duration".into());
    }
    Ok(())
}

#[cfg(test)]
mod duration_tests {
    use super::validate_duration;

    #[test]
    fn rejects_a_minute_of_a_longer_recording() {
        assert!(validate_duration(596.0, 64.64).is_err());
        assert!(validate_duration(596.0, 595.5).is_ok());
        assert!(validate_duration(120.0, 126.0).is_err());
        assert!(validate_duration(0.5, 0.1).is_err());
        assert!(validate_duration(120.0, f64::NAN).is_err());
    }
}
