// A pasted selection is an ordered list, never evidence of the source playlist's total.
use super::{MAX_PLAYLIST_TRACKS, Outcome, Row, Source, Track, providers};

const FORMAT: &str = "Paste Spotify track links together, or one Artist - Title per line.";
const LIMIT: &str = "Paste up to 10,000 tracks and 1 MiB of text at a time.";

pub(super) enum Selection {
    Links(Vec<String>),
    Songs(Source),
}

pub(super) fn parse(text: &str, name: String) -> Outcome<Selection> {
    if text.len() > 1024 * 1024 {
        return Err(LIMIT);
    }
    let text = text.trim();
    if text.is_empty() {
        return Err(FORMAT);
    }
    if text.starts_with("https://") || text.starts_with("spotify:") {
        let mut ids = Vec::new();
        for input in text.split_whitespace() {
            if ids.len() == MAX_PLAYLIST_TRACKS {
                return Err(LIMIT);
            }
            let Some(providers::Address::Direct(link)) = providers::address(input) else {
                return Err(FORMAT);
            };
            ids.push(link.track_id().ok_or("Select the songs, then copy them together. A playlist link alone contains no track list.")?);
        }
        return Ok(Selection::Links(ids));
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
    Ok(Selection::Songs(Source { name, items }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_handles_windows_newlines_tracking_and_repeated_positions() {
        let id = "7lQ8MOhq6IN2w8EYcFNSUk";
        let text =
            format!("https://open.spotify.com/intl-in/track/{id}?si=abc\r\nspotify:track:{id}\n");
        let Selection::Links(ids) = parse(&text, "mix".into()).unwrap() else {
            panic!()
        };
        assert_eq!(ids, [id, id]);
        let Selection::Songs(list) = parse(
            "Arijit Singh — Tum Hi Ho\r\nArtist - Title - Live",
            "mix".into(),
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(list.items.len(), 2);
        assert_eq!(
            list.items[1].track.as_ref().unwrap().track_name,
            "Title - Live"
        );
        for bad in [
            "",
            "Artist - Title\ninvalid",
            "https://open.spotify.com/playlist/0Wt4z780nkT52z0DDwexp0",
            "spotify:track:7lQ8MOhq6IN2w8EYcFNSUk https://wrong.invalid/",
        ] {
            assert!(parse(bad, "mix".into()).is_err());
        }
        let large = "spotify:track:7lQ8MOhq6IN2w8EYcFNSUk\n".repeat(MAX_PLAYLIST_TRACKS);
        assert!(parse(&large, String::new()).is_ok());
        assert!(parse(&format!("{large}{text}"), String::new()).is_err());
    }
}
