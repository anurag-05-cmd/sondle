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
    pub episodes: HashMap<String, u64>,
    pub hits: Vec<Item>,
    pub album_due: Option<std::time::Instant>,
    album_checked: Option<std::time::Instant>,
    pending: std::collections::VecDeque<(String, String)>,
    pub rotation: u64,
    pub sources: HashMap<String, (String, u8)>,
    pub fresh: Vec<super::Record>,
    current: Option<String>,
    last: u64,
    heard: u64,
    counted: bool,
    complete: bool,
}
impl Taste {
    pub fn observe(&mut self, item: Option<&Item>, position: u64, duration: u64, skip: bool) {
        if item.is_some_and(|i| !self.music(i)) {
            self.current = None;
            return;
        }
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
    pub fn music(&self, item: &Item) -> bool {
        !matches!(&item.entry,Entry::External(id) if self.episodes.contains_key(id))
    }
    pub fn allows(&self, item: &Item) -> bool {
        self.music(item) && !matches!(&item.entry,Entry::External(id) if self.hidden.contains(id))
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
    // One page per seed, at most four serial workers. Leaving Home drops pending seeds.
    pub(super) fn poll_albums(&mut self, ui: &super::Studio) {
        use super::{Duration, Instant, PlaybackPhase};
        let Some(due) = self.taste.album_due else {
            return;
        };
        if self.fixture || ui.get_page() != 0 {
            self.taste.pending.clear();
            self.taste.album_due = None;
            return;
        }
        if self.taste.pending.is_empty()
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
                Some(PlaybackPhase::Opening | PlaybackPhase::Seeking | PlaybackPhase::Recovering)
            )
        {
            return;
        }
        self.taste.album_due = None;
        if self.taste.pending.is_empty() {
            self.taste.album_checked = Some(Instant::now());
            self.taste.pending = seeds(self, day());
        }
        if let Some((mode, value)) = self.taste.pending.pop_front() {
            if !self.taste.pending.is_empty() {
                self.taste.album_due = Some(Instant::now() + Duration::from_millis(1400));
            }
            self.request_remote(&mode, &value);
        }
    }

    pub(super) fn refresh_mixes(&mut self) {
        self.taste.rotation = self.taste.rotation.wrapping_add(1);
        if self
            .taste
            .album_checked
            .is_none_or(|t| t.elapsed().as_secs() >= 60)
        {
            self.taste.pending.clear();
            self.taste.album_checked = None;
            self.taste.album_due = Some(std::time::Instant::now());
        }
    }
}

fn seeds(s: &State, today: u64) -> std::collections::VecDeque<(String, String)> {
    let mut pool = Vec::new();
    let liked: HashSet<_> = s.likes.iter().take(256).map(|t| &t.entry).collect();
    let songs = s
        .playlists
        .iter()
        .rev()
        .take(8)
        .flat_map(|p| p.items.iter().take(16));
    for (i, saved) in s
        .list
        .history
        .iter()
        .take(32)
        .map(|i| (i, false))
        .chain(s.likes.iter().take(64).chain(songs).map(|i| (i, true)))
    {
        let Entry::External(id) = &i.entry else {
            continue;
        };
        let [plays, ends, skips, last] = s.taste.stats.get(id).copied().unwrap_or_default();
        let name = ranking::primary(&i.subtitle);
        if !catalog::valid_id(id)
            || !s.taste.allows(i)
            || skips > ends
            || (!saved && plays == 0)
            || !catalog::valid_query(name)
            || name.contains("://")
        {
            continue;
        }
        let weight = 1
            + u64::from(liked.contains(&i.entry)) * 4
            + (plays.min(5) + ends.min(5) * 3) / (1 + today.saturating_sub(last) / 30);
        pool.push((weight, name, id));
    }
    pool.sort_by_key(|r| std::cmp::Reverse(r.0));
    let mut seen = HashSet::new();
    pool.retain(|r| seen.insert(r.1.to_lowercase()));
    let mut q = std::collections::VecDeque::new();
    if !pool.is_empty() {
        pool.truncate(8);
        let offset = today.wrapping_add(s.taste.rotation) as usize % pool.len();
        pool.rotate_left(offset);
        for (_, _, id) in pool.iter().take(3) {
            q.push_back(("radio".into(), (*id).clone()));
        }
        if pool.len() < 3 || s.taste.fresh.len() < 24 {
            q.push_back(("discover".into(), pool[0].1.to_owned()));
        }
    } else if let Some(artist) = s
        .saved_collections
        .iter()
        .find(|c| c.is_artist() && catalog::valid_query(&c.title))
    {
        q.push_back(("discover".into(), artist.title.clone()));
    }
    q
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
        .filter(|i| {
            s.taste.music(i) && matches!(i.entry, Entry::External(_)) && seen.insert(&i.entry)
        })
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
                related: match &i.entry {
                    Entry::External(id) => s
                        .taste
                        .sources
                        .get(id)
                        .filter(|(seed, _)| {
                            !s.taste.hidden.contains(seed)
                                && s.taste.stats.get(seed).is_none_or(|v| v[2] <= v[1])
                        })
                        .map_or(0, |(_, score)| *score),
                    _ => 0,
                },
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
    let mut emitted: Vec<Vec<usize>> = Vec::new();
    let mut used = HashSet::new();
    let round = today;
    for (lens, name, subtitle) in [
        (
            Lens::Unheard,
            "New to you",
            "Unplayed tracks from your taste",
        ),
        (Lens::Daily, "Daylight", "Likes, listens and related songs"),
        (Lens::Returns, "Heavy rotation", "Recent repeat plays"),
        (Lens::Archive, "Time capsule", "Away for a month"),
        (Lens::Deep, "Deep cuts", "Less-played artist picks"),
        (Lens::Radio, "Artist radio", seed),
    ] {
        let mut picks = ranking::rank(&signals, lens, seed, round);
        // Rotate the leading discoveries within the relevant shortlist, including when
        // an explicit refresh falls inside the network cooldown.
        if matches!(lens, Lens::Unheard | Lens::Daily) && picks.len() > 3 {
            let offset = (s.taste.rotation as usize).wrapping_mul(3) % picks.len();
            picks.rotate_left(offset);
        }
        picks.sort_by_key(|&i| used.contains(&signals[i].family));
        if picks.len() > 10 {
            picks.truncate(10);
        }
        if !ranking::distinct_mix(&emitted, &picks, &signals) {
            picks.retain(|&i| !used.contains(&signals[i].family));
        }

        if picks.len() < 2 || !ranking::distinct_mix(&emitted, &picks, &signals) {
            continue;
        }
        let tracks = picks.iter().map(|&i| items[i].clone()).collect();
        used.extend(picks.iter().map(|&i| signals[i].family.clone()));
        let subtitle = if matches!(lens, Lens::Unheard) {
            picks
                .iter()
                .find_map(|&i| {
                    let Entry::External(id) = &items[i].entry else {
                        return None;
                    };
                    let (key, _) = s.taste.sources.get(id)?;
                    items
                        .iter()
                        .find(|t| matches!(&t.entry,Entry::External(v) if v==key))
                        .map(|t| format!("From {} radio", ranking::primary(&t.subtitle)))
                })
                .unwrap_or_else(|| subtitle.to_owned())
        } else {
            subtitle.to_owned()
        };
        emitted.push(picks);
        groups.push(Group {
            name: name.into(),
            subtitle,
            items: tracks,
            saved: None,
            remote: None,
        });
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track(n: u32, artist: u32) -> Item {
        Item {
            title: format!("Song {n}"),
            subtitle: format!("Artist {artist}"),
            entry: Entry::External(format!("{n:011}")),
            duration_ms: Some(180000),
            artwork: None,
        }
    }
    #[test]
    fn sparse_and_established_profiles() {
        for count in [1, 35] {
            let mut s = State::new(Vec::new(), true);
            for i in 0..count {
                s.likes.push(track(i, i % 7));
                s.taste.stats.insert(format!("{i:011}"), [3, 2, 0, day()]);
            }
            let plan = seeds(&s, day());
            assert_eq!(plan.len(), if count == 1 { 2 } else { 4 });
            for i in 100..144 {
                s.taste
                    .sources
                    .insert(format!("{i:011}"), (format!("{:011}", i % count), 12));
                s.taste.fresh.push(super::super::Record {
                    item: track(i, i % 22 + 10),
                    album: String::new(),
                });
            }
            s.taste.hidden.insert(format!("{:011}", 100));
            s.taste
                .stats
                .insert(format!("{:011}", 101), [0, 0, 3, day()]);
            let groups = shelf(&s);
            assert!(groups.len() >= 2);
            assert_eq!(groups[0].items.len(), 10);
            s.refresh_mixes();
            assert_ne!(groups[0].items[0].entry, shelf(&s)[0].items[0].entry);
            assert!(
                groups[0]
                    .items
                    .iter()
                    .all(|t| !s.likes.iter().any(|l| same(t, l)))
            );
            for (n, g) in groups.iter().enumerate() {
                assert!(
                    !g.items
                        .iter()
                        .any(|t| same(t, &track(100, 0)) || same(t, &track(101, 0)))
                );
                for prev in &groups[..n] {
                    let shared = g
                        .items
                        .iter()
                        .filter(|i| prev.items.iter().any(|t| same(i, t)))
                        .count();
                    assert!(shared * 2 <= g.items.len().min(prev.items.len()));
                }
            }
        }
    }
    fn same(a: &Item, b: &Item) -> bool {
        a.entry == b.entry
    }
}
