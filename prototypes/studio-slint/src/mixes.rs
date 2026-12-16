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
    pub fresh: Vec<super::Record>,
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
    // Rotate up to two independent seeds per refresh. Leaving Home drops the second.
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
            self.request_remote("discover", &artist);
            return;
        }
        self.taste.album_checked = Some(Instant::now());
        let mut artists = Vec::<(&str, u32)>::new();
        for i in self
            .list
            .history
            .iter()
            .take(12)
            .chain(self.likes.iter().take(12))
            .chain(self.playlists.iter().rev().flat_map(|p| &p.items).take(24))
        {
            let Entry::External(id) = &i.entry else {
                continue;
            };
            if !self.taste.allows(i) || self.taste.stats.get(id).is_some_and(|s| s[2] > s[1]) {
                continue;
            }
            if !self.likes.iter().take(512).any(|l| l.entry == i.entry)
                && self.taste.stats.get(id).is_none_or(|r| r[0] == 0)
                && !self
                    .playlists
                    .iter()
                    .rev()
                    .flat_map(|p| &p.items)
                    .take(24)
                    .any(|t| t.entry == i.entry)
            {
                continue;
            }
            let name = i.subtitle.split(", ").next().unwrap_or_default().trim();
            if catalog::valid_query(name) && !name.contains("://") {
                let completed = self.taste.stats.get(id).map_or(0, |s| s[1].min(4) as u32);
                let liked = self.likes.iter().take(512).any(|v| v.entry == i.entry);
                let score = 1 + completed * 2 + u32::from(liked) * 3;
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
            let mut seeds = artists
                .iter()
                .take(5)
                .cycle()
                .skip(day() as usize % artists.len().min(3) + 1);
            self.taste.playlist_seed = seeds
                .next()
                .filter(|(name, _)| *name != artist)
                .map(|(name, _)| (*name).to_owned());
            self.taste.album_due = Some(Instant::now() + Duration::from_millis(1200));
            self.request_remote("discover", &artist);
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
        .chain(&s.taste.fresh)
        .map(|r| (&r.item.entry, r.album.as_str()))
        .collect();
    let mut seen = HashSet::new();
    let items: Vec<_> = s
        .list
        .history
        .iter()
        .chain(&s.taste.hits)
        .chain(s.taste.fresh.iter().map(|r| &r.item))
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
                name: "Open catalogue".into(),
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
            let (family, style) = ranking::family(&i.subtitle, &i.title);
            Signal {
                family,
                style,
                topics: tags.get(&i.entry).copied().unwrap_or(0)
                    | ranking::topics(album)
                    | ranking::topics(&i.title),
                artist: ranking::primary(&i.subtitle),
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
        .or_else(|| s.likes.first())
        .or_else(|| s.playlists.last()?.items.first())
        .map_or("", |i| ranking::primary(&i.subtitle));
    let mut groups = Vec::new();
    let mut emitted = Vec::new();
    for (lens, name, subtitle) in [
        (Lens::Daily, "Daylight", "Your daily selection"),
        (Lens::Unheard, "Side streets", "New to you this week"),
        (Lens::Returns, "Heavy rotation", "Recent repeat plays"),
        (Lens::Archive, "Time capsule", "Away for a month"),
        (Lens::Deep, "Deep cuts", "Less-played artist picks"),
        (Lens::Radio, "Artist radio", seed),
    ] {
        let picks = ranking::rank(&signals, lens, seed, today);
        if picks.len() < 2 || !ranking::distinct_mix(&emitted, &picks, &signals) {
            continue;
        }
        let tracks = picks.iter().map(|&i| items[i].clone()).collect();
        emitted.push(picks);
        groups.push(Group {
            name: name.into(),
            subtitle: subtitle.into(),
            items: tracks,
            saved: None,
            remote: None,
        });
    }
    groups
}
