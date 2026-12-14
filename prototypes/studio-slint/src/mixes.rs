use super::{
    Entry, Group, Item, State, catalog, discovery,
    ranking::{self, Lens, Signal},
};
use std::collections::{HashMap, HashSet};

fn day() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86400
}
#[derive(Default)]
pub(super) struct Taste {
    pub stats: HashMap<String, [u64; 4]>,
    pub hidden: HashSet<String>,
    current: Option<String>,
    last: u64,
    heard: u64,
    counted: bool,
    complete: bool,
}
impl Taste {
    pub fn observe(&mut self, item: Option<&Item>, position: u64, duration: u64, skip: bool) {
        let Some(Item {
            entry: Entry::External(id),
            ..
        }) = item
        else {
            self.current = None;
            return;
        };
        if self.current.as_ref() != Some(id)
            || (self.complete && position < 1000 && self.last > 2000)
        {
            self.current = Some(id.clone());
            self.last = 0;
            self.heard = 0;
            self.counted = false;
            self.complete = false;
        }
        let delta = position.saturating_sub(self.last);
        self.last = position;
        if delta < 2000 {
            self.heard += delta;
        }
        let finish = duration > 0 && self.heard >= duration * 9 / 10;
        let count = !self.counted && (self.heard >= 30000 || finish);
        let skipped = skip && !self.counted && self.heard > 500;
        if !count && (!finish || self.complete) && !skipped {
            return;
        }
        if self.stats.len() >= 2048
            && !self.stats.contains_key(id)
            && let Some(key) = self
                .stats
                .iter()
                .min_by_key(|(_, v)| v[3])
                .map(|(k, _)| k.clone())
        {
            self.stats.remove(&key);
        }
        let stats = self.stats.entry(id.clone()).or_default();
        for (field, add) in stats
            .iter_mut()
            .zip([count, finish && !self.complete, skipped])
        {
            *field = field.saturating_add(u64::from(add));
        }
        stats[3] = day();
        self.counted |= count;
        self.complete |= finish;
    }
    pub fn allows(&self, item: &Item) -> bool {
        !matches!(&item.entry,Entry::External(id) if self.hidden.contains(id))
    }
}

pub(super) fn shelf(s: &State) -> Vec<Group> {
    let likes: HashSet<_> = s.likes.iter().take(512).map(|i| &i.entry).collect();
    let lists: Vec<_> = s
        .playlists
        .iter()
        .flat_map(|p| &p.items)
        .take(512)
        .collect();
    let saved: HashSet<_> = lists.iter().map(|i| &i.entry).collect();
    let followed: HashSet<_> = s
        .saved_collections
        .iter()
        .filter(|r| r.is_artist())
        .map(|r| r.title.as_str())
        .collect();
    let albums: HashMap<_, _> = s
        .known
        .iter()
        .map(|r| (&r.item.entry, r.album.as_str()))
        .collect();
    let mut seen = HashSet::new();
    let items: Vec<_> = s
        .list
        .history
        .iter()
        .chain(s.known.iter().map(|r| &r.item))
        .chain(s.likes.iter().take(512))
        .chain(lists)
        .filter(|i| matches!(i.entry, Entry::External(_)) && seen.insert(&i.entry))
        .collect();
    if items.is_empty()
        || (likes.is_empty()
            && saved.is_empty()
            && followed.is_empty()
            && s.list.history.is_empty()
            && s.taste.stats.is_empty())
    {
        return discovery::open_music()
            .ok()
            .filter(|i| !i.is_empty())
            .map(|items| Group {
                name: "Open sessions".into(),
                subtitle: "From the open catalogue".into(),
                items,
                saved: None,
                remote: None,
            })
            .into_iter()
            .collect();
    }
    let today = day();
    let signals: Vec<_> = items
        .iter()
        .map(|i| {
            let stats = match &i.entry {
                Entry::External(id) => s.taste.stats.get(id).copied().unwrap_or_default(),
                _ => [0; 4],
            };
            Signal {
                artist: &i.subtitle,
                album: albums.get(&i.entry).copied().unwrap_or_default(),
                liked: likes.contains(&i.entry),
                playlist: saved.contains(&i.entry),
                followed: followed.contains(i.subtitle.as_str()),
                recent: s.list.history.iter().position(|h| h.entry == i.entry),
                plays: stats[0],
                finishes: stats[1],
                skips: stats[2],
                age_days: if stats[3] == 0 {
                    0
                } else {
                    today.saturating_sub(stats[3])
                },
                hidden: !s.taste.allows(i),
            }
        })
        .collect();
    let seed = s
        .list
        .current
        .as_ref()
        .or_else(|| s.likes.first())
        .map_or("", |i| i.subtitle.as_str());
    let mut groups = Vec::new();
    let mut emitted = HashSet::new();
    for (lens, name, subtitle) in [
        (Lens::Daily, "Daylight", "Your daily selection"),
        (Lens::Unheard, "Side streets", "New to you this week"),
        (Lens::Returns, "Heavy rotation", "Recent repeat plays"),
        (Lens::Archive, "Time capsule", "Away for a month"),
        (Lens::Radio, "Artist thread", seed),
    ] {
        let picks = ranking::rank(&signals, lens, seed, today);
        let mut key = picks.clone();
        key.sort_unstable();
        if picks.is_empty() || !emitted.insert(key) {
            continue;
        }
        let tracks = picks.into_iter().map(|i| items[i].clone()).collect();
        groups.push(Group {
            name: name.into(),
            subtitle: subtitle.into(),
            items: tracks,
            saved: None,
            remote: None,
        });
    }
    let mut album_ids = HashSet::new();
    for (_, _, _, bytes) in s
        .remote_cache
        .iter()
        .rev()
        .filter(|(m, _, _, _)| m == "albums" || m == "song-album")
    {
        if let Ok(rows) = catalog::decode_collections(bytes) {
            for album in rows {
                if album.album
                    && !album.artist.is_empty()
                    && signals.iter().any(|r| {
                        !r.hidden
                            && (r.liked || r.followed || r.finishes > 0)
                            && r.artist.eq_ignore_ascii_case(&album.artist)
                    })
                    && album_ids.insert(album.id.clone())
                {
                    groups.insert(1.min(groups.len()), State::remote_group(&album));
                    if album_ids.len() == 2 {
                        return groups;
                    }
                }
            }
        }
    }
    groups
}
