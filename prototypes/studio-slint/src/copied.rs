// A pasted selection is an ordered list, never evidence of the source playlist's total.
use super::{MAX_PLAYLIST_TRACKS, Outcome, Row, Source, Track};

const FORMAT: &str = "Paste one Artist - Title per line.";
const LIMIT: &str = "Paste up to 10,000 tracks and 1 MiB of text at a time.";

pub(super) fn parse(text: &str, name: String) -> Outcome<Source> {
    if text.len() > 1024 * 1024 {
        return Err(LIMIT);
    }
    let text = text.trim();
    if text.is_empty() {
        return Err(FORMAT);
    }
    let mut items = Vec::new();
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if items.len() == MAX_PLAYLIST_TRACKS {
            return Err(LIMIT);
        }
        let (artist, title) = ["\t", " — ", " – ", " - "]
            .iter()
            .find_map(|sep| line.split_once(sep))
            .ok_or(FORMAT)?;
        let valid = |s: &str| {
            !s.trim().is_empty()
                && s.chars().count() <= 160
                && !s.chars().any(char::is_control)
                && !s.contains("://")
        };
        if !valid(artist) || !valid(title) {
            return Err(FORMAT);
        }
        items.push(Row {
            video: None,
            track: Some(Track {
                track_name: title.trim().into(),
                artist_name: artist.trim().into(),
                duration_ms: None,
                album_name: None,
            }),
        });
    }
    Ok(Source { name, items })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_handles_windows_newlines_tracking_and_repeated_positions() {
        let text = "Artist - Title";
        let list = parse(
            "Arijit Singh — Tum Hi Ho\r\nArtist - Title - Live",
            "mix".into(),
        )
        .unwrap();
        assert_eq!(list.items.len(), 2);
        assert_eq!(
            list.items[1].track.as_ref().unwrap().track_name,
            "Title - Live"
        );
        for bad in ["", "Artist - Title\ninvalid"] {
            assert!(parse(bad, "mix".into()).is_err());
        }
        let large = "Artist - Title\n".repeat(MAX_PLAYLIST_TRACKS);
        assert!(parse(&large, String::new()).is_ok());
        assert!(parse(&format!("{large}{text}"), String::new()).is_err());
    }
}
