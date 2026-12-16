use std::collections::{HashMap, HashSet};

pub fn primary(artist: &str) -> &str {
    artist
        .split(", ")
        .next()
        .unwrap_or(artist)
        .split(" feat. ")
        .next()
        .unwrap_or(artist)
        .trim()
}

// Only group explicitly marked suffixes, in recommendations. Search, saved
// recordings and playlist positions continue to use their full identities.
pub fn family(artist: &str, title: &str) -> (String, &'static str) {
    let artist = primary(artist).to_lowercase();
    if artist.is_empty() {
        return (String::new(), "");
    }
    let title = title.to_lowercase();
    let mut base = title.trim();
    let mut style = "";
    for _ in 0..3 {
        let Some((index, delimiter)) = base.match_indices(['(', '[', '–', '—', '-']).next_back()
        else {
            break;
        };
        if delimiter == "-" && !base[..index].ends_with(' ') {
            break;
        }
        let suffix = base[index + delimiter.len()..]
            .trim()
            .trim_end_matches([')', ']'])
            .trim();
        let kind = [
            "slowed",
            "sped up",
            "nightcore",
            "reverb",
            "instrumental",
            "karaoke",
            "bass boosted",
            "extended",
            "loop",
            "remix",
            "live",
            "remastered",
            "remaster",
            "official music video",
            "official video",
            "official audio",
            "lyrics",
            "lyric video",
        ]
        .into_iter()
        .find(|k| {
            suffix == *k
                || suffix
                    .strip_prefix(k)
                    .is_some_and(|s| s.starts_with([' ', '+']))
                || (*k == "remix" && suffix.ends_with(" remix"))
        });
        let Some(kind) = kind else {
            break;
        };
        if base[..index].trim().is_empty() {
            break;
        }
        if !matches!(
            kind,
            "official video" | "official audio" | "lyrics" | "lyric video"
        ) {
            style = kind;
        }
        base = base[..index].trim();
    }
    let normalized = base
        .trim_end_matches(['!', '?'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (format!("{artist}\u{1f}{normalized}"), style)
}

pub fn distinct_mix(existing: &[Vec<usize>], next: &[usize], rows: &[Signal<'_>]) -> bool {
    if next.is_empty() {
        return false;
    }
    let keys: HashSet<_> = next
        .iter()
        .map(|&i| {
            (
                &rows[i].family,
                if rows[i].family.is_empty() { i } else { 0 },
            )
        })
        .collect();
    existing.iter().all(|prior| {
        let common = prior
            .iter()
            .filter(|&&i| {
                keys.contains(&(
                    &rows[i].family,
                    if rows[i].family.is_empty() { i } else { 0 },
                ))
            })
            .count();
        common * 2 <= prior.len().min(next.len())
    })
}

#[derive(Default, Clone)]
pub struct Signal<'a> {
    pub family: String,
    pub style: &'static str,
    pub topics: u64,
    pub artist: &'a str,
    pub album: &'a str,
    pub liked: bool,
    pub playlist: bool,
    pub search: Option<usize>,
    pub followed: bool,
    pub recent: Option<usize>,
    pub plays: u64,
    pub finishes: u64,
    pub skips: u64,
    pub age_days: u64,
    pub hidden: bool,
    pub related: u8,
}

#[derive(Clone, Copy)]
pub enum Lens {
    Daily,
    Unheard,
    Returns,
    Archive,
    Radio,
    Deep,
}

// Only explicit catalogue and playlist labels supply topics. Never infer
// language from an artist's name or the user's locale.
const TOPICS: [&str; 42] = [
    "jazz",
    "rock",
    "pop",
    "metal",
    "classical",
    "edm",
    "electronic",
    "blues",
    "indie",
    "folk",
    "soul",
    "ambient",
    "house",
    "rap",
    "hiphop",
    "lofi",
    "reggae",
    "country",
    "techno",
    "punk",
    "rnb",
    "dance",
    "hindi",
    "bengali",
    "punjabi",
    "tamil",
    "telugu",
    "malayalam",
    "kannada",
    "marathi",
    "english",
    "spanish",
    "french",
    "japanese",
    "korean",
    "urdu",
    "german",
    "arabic",
    "portuguese",
    "gujarati",
    "bangla",
    "instrumental",
];
pub fn topics(s: &str) -> u64 {
    let mut bits = 0;
    for word in s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() >= 3)
    {
        if let Some(i) = TOPICS.iter().position(|tag| tag.eq_ignore_ascii_case(word)) {
            bits |= 1 << i;
        }
    }
    bits
}

pub fn add_affinity(rows: &[Signal<'_>]) -> Vec<i32> {
    let mut weights = [0_i32; 64];
    for row in rows {
        let evidence = if row.hidden {
            -4
        } else {
            3 * i32::from(row.liked) + i32::from(row.playlist) + 2 * row.finishes.min(4) as i32
                - 4 * row.skips.min(4) as i32
        };
        let mut bits = row.topics;
        while bits != 0 {
            weights[bits.trailing_zeros() as usize] += evidence;
            bits &= bits - 1;
        }
    }
    rows.iter()
        .map(|row| {
            let mut bits = row.topics;
            let mut points = 0;
            while bits != 0 {
                points += weights[bits.trailing_zeros() as usize].clamp(-6, 8);
                bits &= bits - 1;
            }
            points.clamp(-10, 14)
        })
        .collect()
}

pub fn rank(rows: &[Signal<'_>], lens: Lens, seed: &str, day: u64) -> Vec<usize> {
    let mut artists = HashMap::new();
    let affinities = add_affinity(rows);
    let mut albums = HashMap::new();
    let mut scores = Vec::with_capacity(rows.len());
    let mut styles = HashMap::new();
    let mut heard = HashSet::new();
    let mut blocked = HashSet::new();
    for s in rows {
        if !s.family.is_empty() {
            if s.hidden || s.skips > s.finishes.saturating_add(1) {
                blocked.insert(&s.family);
            }
            if s.recent.is_some() || s.plays > 0 || s.finishes > 0 || s.liked || s.playlist {
                heard.insert(&s.family);
            }
        }
        if !s.hidden && !s.style.is_empty() && s.skips <= s.finishes {
            *styles.entry(s.style).or_insert(0u64) += s.finishes.min(5) + u64::from(s.liked);
        }
        let behavior =
            3 * s.plays.min(8) as i32 + 5 * s.finishes.min(8) as i32 - 14 * s.skips.min(8) as i32;
        let decay = 1 + (s.age_days / 60).min(5) as i32;
        let base = 24 * i32::from(s.liked)
            + 10 * i32::from(s.playlist)
            + 16 * i32::from(s.followed)
            + behavior / decay;
        let points = if s.hidden { -12 } else { base.clamp(-16, 40) };
        if !s.artist.is_empty() {
            *artists.entry(s.artist).or_insert(0_i32) += points;
        }
        if !s.album.is_empty() {
            *albums.entry((s.artist, s.album)).or_insert(0_i32) += points;
        }
        scores.push(base);
    }
    let seed_topics = rows
        .iter()
        .filter(|s| s.artist == seed && !s.hidden)
        .fold(0, |bits, s| bits | s.topics);
    let mut pool = Vec::new();
    for (i, s) in rows.iter().enumerate() {
        if s.hidden || blocked.contains(&s.family) || s.skips > s.finishes.saturating_add(1) {
            continue;
        }
        let artist = artists.get(s.artist).copied().unwrap_or(0).clamp(-40, 64);
        let album = albums
            .get(&(s.artist, s.album))
            .copied()
            .unwrap_or(0)
            .clamp(-20, 48);
        let mut score = scores[i] + artist / 2 + album / 3 + affinities[i];
        if s.skips == 0 && artist >= 0 {
            score += i32::from(s.related);
        }
        if !s.style.is_empty()
            && !s.liked
            && s.finishes == 0
            && styles.get(s.style).copied().unwrap_or(0) < 2
        {
            score -= 8;
        }
        if s.search.is_some() && score > 0 {
            score += 1;
        }
        match lens {
            Lens::Daily if score > 0 => {
                if s.recent.is_some_and(|n| n < 3) {
                    score -= 36;
                } else if s.plays == 0 && !s.liked && !s.playlist {
                    score += 10;
                }
            }
            Lens::Unheard
                if !heard.contains(&s.family)
                    && s.plays == 0
                    && s.finishes == 0
                    && s.recent.is_none()
                    && !s.liked
                    && !s.playlist
                    && score > 0
                    && s.skips == 0 =>
            {
                score += i32::from(artist == 0) * 18;
            }
            Lens::Returns if s.plays >= 2 && s.age_days <= 30 => {
                score += s.finishes.min(20) as i32 * 4;
            }
            Lens::Archive
                if (s.liked || s.finishes >= 2) && s.recent.is_none() && s.age_days >= 30 => {}
            Lens::Deep
                if score > 0 && artist > 0 && s.recent.is_none() && s.plays <= 1 && !s.liked =>
            {
                score += album / 2;
            }
            Lens::Radio
                if !seed.is_empty()
                    && (s.artist == seed
                        || (score > 0 && (s.topics & seed_topics != 0 || s.related > 0))) =>
            {
                score += i32::from(s.artist == seed) * 12;
            }
            _ => continue,
        }
        let period = if matches!(lens, Lens::Unheard) {
            day / 7
        } else {
            day
        };
        let shift = (i as u64 ^ period.wrapping_mul(0x9e3779b9)).wrapping_mul(0x517cc1b727220a95);
        pool.push((score, shift, i));
    }
    pool.sort_unstable_by(|a, b| b.cmp(a));
    let mut picks = Vec::new();
    let mut count = HashMap::new();
    let mut families = HashSet::new();
    for (_, _, i) in pool {
        let n = count.entry(rows[i].artist).or_insert(0);
        let cap = match lens {
            Lens::Radio | Lens::Returns => 4,
            Lens::Unheard => 1,
            _ => 2,
        };
        if *n >= cap || (!rows[i].family.is_empty() && !families.insert(&rows[i].family)) {
            continue;
        }
        *n += 1;
        picks.push(i);
        if picks.len() == 20 {
            break;
        }
    }
    for at in 1..picks.len() {
        if rows[picks[at]].artist == rows[picks[at - 1]].artist
            && let Some(pos) =
                (at + 1..picks.len()).find(|&j| rows[picks[j]].artist != rows[picks[at - 1]].artist)
        {
            picks.swap(at, pos);
        }
    }
    picks
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_topics_connect_new_artists_only_with_positive_history() {
        let mut seed = Signal {
            artist: "A",
            topics: topics("Late jazz · Hindi"),
            finishes: 3,
            ..Default::default()
        };
        let candidate = Signal {
            artist: "B",
            topics: topics("HINDI Jazz"),
            ..Default::default()
        };
        assert_eq!(
            rank(&[seed.clone(), candidate.clone()], Lens::Unheard, "", 0),
            [1]
        );
        seed.skips = 5;
        assert!(rank(&[seed, candidate], Lens::Unheard, "", 0).is_empty());
        assert_eq!(topics("rocking countryside"), 0);
    }

    #[test]
    fn a_search_result_alone_is_not_affinity() {
        let rows = [Signal {
            artist: "Unheard",
            ..Default::default()
        }];
        assert!(rank(&rows, Lens::Daily, "", 1).is_empty());
        assert!(rank(&rows, Lens::Unheard, "", 1).is_empty());
    }
    #[test]
    fn search_is_weaker_than_listening_and_excludes_negative_feedback() {
        let q = Signal {
            search: Some(0),
            artist: "A",
            ..Default::default()
        };
        let rows = [
            q.clone(),
            Signal {
                skips: 1,
                ..q.clone()
            },
            Signal { hidden: true, ..q },
            Signal {
                artist: "B",
                plays: 4,
                finishes: 4,
                ..Default::default()
            },
        ];
        assert_eq!(rank(&rows, Lens::Daily, "", 1), [3]);
        assert_eq!(rank(&rows, Lens::Daily, "", 1)[0], 3);
    }
    #[test]
    fn family_variants_and_feedback_are_recommendation_only() {
        let (key, _) = family("Artist, Guest", "X-COOL!");
        for suffix in [
            "Slowed + Reverb",
            "Instrumental",
            "Live at Goa",
            "DJ Remix",
            "Sped Up",
            "Nightcore",
            "Karaoke",
            "Bass Boosted",
        ] {
            assert_eq!(family("Artist", &format!("X-COOL! ({suffix})")).0, key);
        }
        assert_ne!(family("Other", "X-COOL!").0, key);
        assert_ne!(family("Artist", "X-COOL! Live Forever").0, key);
        let seed = Signal {
            artist: "Artist",
            family: key,
            plays: 20,
            finishes: 18,
            liked: true,
            ..Default::default()
        };
        let version = Signal {
            artist: "Artist",
            family: seed.family.clone(),
            style: "slowed",
            ..Default::default()
        };
        let rows = [seed.clone(), version.clone()];
        assert_eq!(rank(&rows, Lens::Daily, "", 1), [0]);
        assert!(rank(&rows, Lens::Unheard, "", 1).is_empty());
        assert!(
            rank(
                &[
                    Signal {
                        hidden: true,
                        ..seed
                    },
                    version
                ],
                Lens::Daily,
                "",
                1
            )
            .is_empty()
        );
        assert!(rows[0].liked);
    }
    #[test]
    fn negative_feedback_and_recent_taste_outweigh_old_habits() {
        let old = Signal {
            artist: "Old",
            finishes: 6,
            plays: 6,
            age_days: 365,
            ..Default::default()
        };
        let recent = Signal {
            artist: "New",
            finishes: 3,
            plays: 3,
            ..Default::default()
        };
        let skipped = Signal {
            artist: "Old",
            skips: 5,
            ..Default::default()
        };
        let rows = [old, recent, skipped];
        assert_eq!(rank(&rows, Lens::Daily, "", 1)[0], 1);
        assert!(distinct_mix(&[vec![0, 1]], &[1, 2], &rows));
        assert!(!distinct_mix(&[vec![0, 1, 2]], &[1, 2], &rows));
    }
    #[test]
    fn affinity_and_diversity() {
        let a = Signal {
            artist: "A",
            album: "I",
            ..Default::default()
        };
        let rows = [
            Signal {
                liked: true,
                plays: 3,
                finishes: 3,
                ..a.clone()
            },
            a.clone(),
            a.clone(),
            Signal {
                artist: "B",
                playlist: true,
                ..Default::default()
            },
            Signal {
                hidden: true,
                ..a.clone()
            },
            Signal { skips: 3, ..a },
        ];
        let r = rank(&rows, Lens::Daily, "", 4);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0], 0);
        assert!(r.contains(&3));
        let unheard = rank(&rows, Lens::Unheard, "", 4);
        assert_eq!(unheard.len(), 1);
        assert!(unheard.iter().all(|i| matches!(i, 1 | 2)));
        assert_eq!(rank(&rows, Lens::Returns, "", 4), [0]);
        assert_eq!(rank(&rows, Lens::Radio, "A", 4).len(), 3);
        assert!(rank(&rows, Lens::Archive, "", 4).is_empty());
    }
}
