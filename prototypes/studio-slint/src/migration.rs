// The browser owns sign-in. Store only the draft name and canonical destination IDs.
use super::super::storage::Document;
use super::{MAX_PLAYLIST_TRACKS, Outcome, catalog, clean, external, playlist_id};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) const GUIDE: &str = "Connect Spotify and YouTube Music to the service. Check missing songs there. Paste unlisted or public playlist links in order.";
pub(super) fn parts(input: &str) -> Outcome<Vec<String>> {
    if input.len() > 65536 {
        return Err("Too much text. Paste up to 32 YouTube playlists.");
    }
    let mut ids = Vec::new();
    for link in input.split_whitespace() {
        if ids.len() == 32 {
            return Err("Review up to 32 playlist parts at a time.");
        }
        let id = playlist_id(link)
            .ok_or("Use public or unlisted YouTube playlist links, one per line.")?;
        if ids.contains(&id) {
            return Err("Repeated playlist link. Remove the duplicate part first.");
        }
        ids.push(id);
    }
    if ids.is_empty() {
        return Err("Paste the destination playlist link first.");
    }
    Ok(ids)
}

pub(super) fn save(path: Option<&Path>, name: &str, ids: &[String]) -> bool {
    let draft = serde_json::json!({"version":1,"name":clean(name,48),"parts":ids});
    path.is_some_and(|p| {
        Document::Transfer
            .save(p, draft.to_string().as_bytes())
            .is_ok()
    })
}
pub(super) fn restore(path: &Path) -> Option<(String, String)> {
    let v = Document::Transfer.load(path, false).ok()??;
    let name = clean(v["name"].as_str()?, 48);
    if name.is_empty() {
        return None;
    }
    let mut urls = Vec::new();
    for part in v["parts"].as_array()? {
        let id = part.as_str()?;
        if urls.len() >= 32
            || !catalog::collection_id(id, false)
            || catalog::artist_id(id)
            || id.len() < 10
        {
            return None;
        }
        urls.push(format!("https://music.youtube.com/playlist?list={id}"));
    }
    Some((name, urls.join("\n")))
}

pub(super) fn read(
    ids: Vec<String>,
    stop: &AtomicBool,
    fixture: bool,
) -> Outcome<catalog::CatalogReport> {
    merge(&ids, |id| {
        if stop.load(Ordering::Relaxed) {
            return Err("Transfer cancelled.");
        }
        external::collection_request("playlist-tracks", id, fixture)
            .and_then(|b| catalog::decode_collection_tracks(&b))
            .map_err(|_| "Could not read every part. Check visibility and links. Nothing saved.")
    })
}

fn merge(
    ids: &[String],
    mut fetch: impl FnMut(&str) -> Outcome<catalog::CatalogReport>,
) -> Outcome<catalog::CatalogReport> {
    let mut merged: Option<catalog::CatalogReport> = None;
    let mut expected = Some(0_u64);
    let mut complete = true;
    for id in ids {
        let mut next = fetch(id)?;
        if next.songs.is_empty() || !next.collection.is_object() {
            return Err("An empty or inaccessible part was found. Check the links.");
        }
        let total = next.collection["total"].as_u64();
        complete &= next.collection["complete"] == true
            && total.is_none_or(|n| n == next.songs.len() as u64);
        expected = expected.zip(total).and_then(|(a, b)| a.checked_add(b));
        if merged.as_ref().map_or(0, |r| r.songs.len()) + next.songs.len() > MAX_PLAYLIST_TRACKS {
            return Err("Over 10,000 tracks. Import these playlists separately.");
        }
        if let Some(first) = &mut merged {
            first.songs.append(&mut next.songs);
        } else {
            merged = Some(next);
        }
    }
    let mut report = merged.ok_or("Missing playlist.")?;
    report.collection["complete"] = complete.into();
    report.collection["total"] = expected.into();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_and_parts_are_ordered_and_scoped() {
        let input = "https://music.youtube.com/playlist?list=PL1234567890&si=private\nhttps://youtu.be/test?list=PL0987654321";
        let ids = parts(input).unwrap();
        assert_eq!(ids, ["PL1234567890", "PL0987654321"]);
        assert!(parts(&format!("{input}\n{input}")).is_err());
        assert!(parts("https://example.com/?list=PL1234567890").is_err());
        let path = std::env::temp_dir().join(format!("draft-{}.json", std::process::id()));
        assert!(save(Some(&path), "Test", &ids));
        let (name, links) = restore(&path).unwrap();
        assert_eq!(name, "Test");
        assert!(!links.contains("private"));
        assert_eq!(parts(&links).unwrap(), ids);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn merge_preserves_duplicates_and_propagates_incomplete_parts() {
        let ids = ["PL1234567890".into(), "PL0987654321".into()];
        let report=merge(&ids,|id|{
            let video=if id==ids[0]{"aaaaaaaaaaa"}else{"bbbbbbbbbbb"};
            let row=serde_json::json!({"kind":"song","id":video,"title":"Test","artist":"Performer","duration_ms":120000,"album":"Test"});
            let data=serde_json::json!({"version":1,"collection":{"total":if id==ids[0]{2}else{3},"complete":true},"songs":[row,row]});
            catalog::decode_collection_tracks(data.to_string().as_bytes()).map_err(|_|"fixture")
        }).unwrap();
        assert_eq!(report.collection["total"], 5);
        assert_eq!(report.collection["complete"], false);
        assert_eq!(
            report
                .songs
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>(),
            ["aaaaaaaaaaa", "aaaaaaaaaaa", "bbbbbbbbbbb", "bbbbbbbbbbb"]
        );
    }
}
