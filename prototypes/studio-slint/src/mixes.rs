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
    pub hits: Vec<Item>,
    pub album_due: Option<std::time::Instant>,
    album_checked: Option<std::time::Instant>,
    playlist_seed: Option<String>,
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

// Use only top results that actually contain the requested terms. Results
// lower down the catalogue page are candidates, never positive evidence.
fn relevant(query: &str, item: &Item) -> bool {
    let query = query.to_lowercase().replace(" by ", " ");
    let words = |c: char| c.is_whitespace() || c.is_ascii_punctuation();
    let haystack = format!("{} {}", item.title, item.subtitle).to_lowercase();
    query.chars().filter(|c| !words(*c)).count() >= 2
        && query
            .split(words)
            .filter(|w| !w.is_empty())
            .all(|term| haystack.split(words).any(|word| word == term))
}

impl State {
    pub(super) fn remember_results(&mut self, query: &str) {
        for r in self
            .results
            .iter()
            .take(5)
            .filter(|r| relevant(query, &r.item))
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            self.taste.hits.retain(|i| i.entry != r.item.entry);
            self.taste.hits.insert(0, r.item.clone());
        }
        self.taste.hits.truncate(40);
    }
    // One album lookup and one playlist lookup per refresh, serialized on the
    // existing collection gate. Navigation cancels the second lookup.
    pub(super) fn poll_albums(&mut self, ui: &super::Studio) {
        use super::{Duration, Instant, PlaybackPhase};
        let Some(due) = self.taste.album_due else {
            return;
        };
        if self.fixture || ui.get_page() != 0 {
            self.taste.playlist_seed = None;
            self.taste.album_due = None;
            return;
        }
        if self.taste.playlist_seed.is_none()
            && self
                .taste
                .album_checked
                .is_some_and(|t| t.elapsed() < Duration::from_secs(300))
        {
            self.taste.album_due = None;
            return;
        }
        if due > Instant::now()
            || self.remote_job.is_some()
            || self.search.is_some()
            || self.suggest_job.is_some()
            || ui.get_playlist_form() != 0
            || matches!(
                self.snapshot.as_ref().map(|s| &s.phase),
                Some(PlaybackPhase::Opening | PlaybackPhase::Recovering)
            )
        {
            return;
        }
        self.taste.album_due = None;
        if let Some(artist) = self.taste.playlist_seed.take() {
            self.request_remote("playlists", &artist);
            return;
        }
        let mut artists = Vec::<(&str, u32)>::new();
        for i in self
            .list
            .history
            .iter()
            .take(12)
            .chain(self.taste.hits.iter().take(8))
            .chain(self.likes.iter().take(12))
            .chain(self.playlists.iter().rev().flat_map(|p| &p.items).take(24))
        {
            let Entry::External(id) = &i.entry else {
                continue;
            };
            if !self.taste.allows(i) || self.taste.stats.get(id).is_some_and(|s| s[2] > s[1]) {
                continue;
            }
            let name = i.subtitle.split(", ").next().unwrap_or_default().trim();
            if catalog::valid_query(name) && !name.contains("://") {
                let completed = self.taste.stats.get(id).map_or(0, |s| s[1].min(4) as u32);
                let liked = self.likes.iter().take(512).any(|v| v.entry == i.entry);
                let score = 1
                    + completed * 2
                    + u32::from(liked) * 3
                    + u32::from(
                        self.taste
                            .hits
                            .iter()
                            .take(4)
                            .any(|hit| hit.entry == i.entry),
                    ) * 3;
                if let Some((_, total)) = artists
                    .iter_mut()
                    .find(|(artist, _)| artist.eq_ignore_ascii_case(name))
                {
                    *total += score
                } else {
                    artists.push((name, score))
                }
            }
        }
        if !artists.is_empty() {
            artists.sort_by_key(|(_, score)| std::cmp::Reverse(*score));
            let artist = artists[day() as usize % artists.len().min(3)].0.to_owned();
            self.taste.playlist_seed = Some(artist.clone());
            self.taste.album_due = Some(Instant::now() + Duration::from_millis(1200));
            self.taste.album_checked = Some(Instant::now());
            self.request_remote("albums", &artist);
        }
    }
}

pub(super) fn shelf(s: &State) -> Vec<Group> {
    let likes: HashSet<_> = s.likes.iter().take(512).map(|i| &i.entry).collect();
    let mut tags = HashMap::new();
    let lists: Vec<_> = s
        .playlists
        .iter()
        .rev()
        .flat_map(|p| {
            let bits = ranking::topics(&p.name);
            p.items.iter().take(128).map(move |i| (i, bits))
        })
        .take(512)
        .map(|(i, bits)| {
            if bits != 0 {
                *tags.entry(&i.entry).or_insert(0_u64) |= bits;
            }
            i
        })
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
        .chain(&s.taste.hits)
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
            && s.taste.hits.is_empty()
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
            let album = albums.get(&i.entry).copied().unwrap_or_default();
            Signal {
                topics: tags.get(&i.entry).copied().unwrap_or(0)
                    | ranking::topics(album)
                    | ranking::topics(&i.title),
                artist: &i.subtitle,
                album,
                liked: likes.contains(&i.entry),
                playlist: saved.contains(&i.entry),
                search: s.taste.hits.iter().position(|r| r.entry == i.entry),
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
        .or_else(|| s.taste.hits.first())
        .or_else(|| s.likes.first())
        .or_else(|| s.playlists.last()?.items.first())
        .map_or("", |i| i.subtitle.as_str());
    let mut groups = Vec::new();
    let mut emitted = HashSet::new();
    for (lens, name, subtitle) in [
        (Lens::Daily, "Daylight", "Your daily selection"),
        (Lens::Trail, "Search trail", "From your recent searches"),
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
    // Only promote catalogue playlists tied to an artist with positive evidence.
    for (mode, seed, _, bytes) in s.remote_cache.iter().rev() {
        if mode != "playlists"
            || seed.is_empty()
            || !signals.iter().any(|r| {
                !r.hidden
                    && r.skips <= r.finishes
                    && (r.playlist || r.liked || r.search.is_some() || r.recent.is_some())
                    && r.artist.split(", ").any(|a| a.eq_ignore_ascii_case(seed))
            })
        {
            continue;
        }
        if let Ok(rows) = catalog::decode_collections(bytes)
            && let Some(row) = rows.into_iter().find(|r| {
                !r.album && !r.is_artist() && r.title.to_lowercase().contains(&seed.to_lowercase())
            })
        {
            let mut group = State::remote_group(&row);
            group.subtitle = format!("Because you like {seed}");
            groups.insert(1.min(groups.len()), group);
            break;
        }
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
                            && r.skips <= r.finishes
                            && (r.liked
                                || r.followed
                                || r.playlist
                                || r.finishes > 0
                                || r.recent.is_some()
                                || r.search.is_some())
                            && r.artist.split(", ").any(|name| {
                                !name.is_empty()
                                    && album
                                        .artist
                                        .split(", ")
                                        .any(|a| name.eq_ignore_ascii_case(a))
                            })
                    })
                    && album_ids.insert(album.id.clone())
                {
                    let mut group = State::remote_group(&album);
                    group.subtitle.clone_from(&album.artist);
                    groups.insert(1.min(groups.len()), group);
                    if album_ids.len() == 2 {
                        return groups;
                    }
                }
            }
        }
    }
    groups
}
