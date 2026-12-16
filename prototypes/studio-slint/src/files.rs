// Local playlist metadata only. Never open paths or fetch URLs found in exports.
use super::{MAX_PLAYLIST_TRACKS, Outcome, Row, Source, Track, copied};
const CSV: &str =
    "Invalid CSV. Use UTF-8 CSV with track and artist names with one record per line.";
fn fields(line: &str) -> Outcome<Vec<String>> {
    if line.len() > 32768 {
        return Err(CSV);
    }
    let mut result = Vec::new();
    let mut chars = line.chars().peekable();
    loop {
        if result.len() >= 128 {
            return Err(CSV);
        }
        let mut field = String::new();
        if chars.next_if_eq(&'"').is_some() {
            loop {
                match chars.next() {
                    Some('"') if chars.next_if_eq(&'"').is_none() => break,
                    Some(c) => field.push(c),
                    None => return Err(CSV),
                }
            }
        } else {
            while let Some(c) = chars.next_if(|c| *c != ',') {
                if c == '"' {
                    return Err(CSV);
                }
                field.push(c);
            }
        }
        result.push(field);
        match chars.next() {
            Some(',') => {}
            None => break,
            _ => return Err(CSV),
        }
    }
    Ok(result)
}

pub(super) fn playlist_csv(text: &str, name: &str) -> Outcome<Source> {
    let mut lines = text.lines();
    let header = fields(lines.next().ok_or(CSV)?)?;
    let position = |key: &str| header.iter().position(|s| s == key);
    let title = position("Track Name")
        .or_else(|| position("Title"))
        .ok_or(CSV)?;
    let artist = position("Artist Name(s)")
        .or_else(|| position("Artist"))
        .ok_or(CSV)?;
    let album = position("Album Name");
    let duration = position("Track Duration (ms)").or_else(|| position("Duration (ms)"));
    let mut items = Vec::new();
    for line in lines {
        if items.len() >= MAX_PLAYLIST_TRACKS {
            return Err("Playlist exceeds 10,000 rows.");
        }
        let cols = fields(line)?;
        if cols.len() != header.len() {
            return Err(CSV);
        }
        let valid = |s: &str| {
            !s.trim().is_empty()
                && s.len() <= 640
                && !s.chars().any(char::is_control)
                && !s.contains("://")
        };
        let duration_ms = duration
            .map(|i| cols[i].trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<u64>().map_err(|_| CSV))
            .transpose()?;
        let track = (valid(&cols[title]) && valid(&cols[artist])).then(|| Track {
            track_name: cols[title].clone(),
            artist_name: cols[artist].replace(';', ", "),
            album_name: album.filter(|&i| valid(&cols[i])).map(|i| cols[i].clone()),
            duration_ms,
        });
        items.push(Row { video: None, track });
    }
    Ok(Source {
        name: name.into(),
        items,
    })
}

pub(super) fn m3u(text: &str, name: String) -> Outcome<Source> {
    let mut songs = String::new();
    let mut pending = None;
    let invalid = "Use extended M3U with one Artist - Title EXTINF label per recording.";
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(label) = line.strip_prefix("#EXTINF:") {
            if pending.is_some() {
                return Err(invalid);
            }
            pending = Some(label.split_once(',').ok_or(invalid)?.1.trim());
        } else if !line.starts_with('#') {
            let label = pending.take().filter(|s| !s.is_empty()).ok_or(invalid)?;
            songs.push_str(label);
            songs.push('\n');
        }
    }
    if pending.is_some() {
        return Err(invalid);
    }
    copied::parse(&songs, name)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_only_and_strict_csv() {
        let rows = playlist_csv(
            "Track Name,Artist Name(s),Track Duration (ms)\n\"A, \"\"B\"\"\",Artist,40000\n,,",
            "List",
        )
        .unwrap();
        assert_eq!(rows.items.len(), 2);
        assert_eq!(rows.items[0].track.as_ref().unwrap().track_name, "A, \"B\"");
        assert!(rows.items[1].track.is_none());
        assert!(fields("\"broken").is_err());
        assert_eq!(
            playlist_csv("Title,Artist\nA,B\nA,B", "CSV")
                .unwrap()
                .items
                .len(),
            2
        );
        assert!(m3u("https://example.org", "test".into()).is_err());
        assert_eq!(
            m3u(
                "#EXTM3U\n#EXTINF:5,Artist - Title\n../../ignored",
                "test".into()
            )
            .unwrap()
            .items
            .len(),
            1
        );
    }
}
