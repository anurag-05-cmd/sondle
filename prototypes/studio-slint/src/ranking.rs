use std::collections::HashMap;

#[derive(Default, Clone)]
pub struct Signal<'a> {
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
}

#[derive(Clone, Copy)]
pub enum Lens {
    Daily,
    Unheard,
    Returns,
    Archive,
    Radio,
    Trail,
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
    for s in rows {
        let recency = s
            .recent
            .map_or(0, |n| 12_i32.saturating_sub(n.min(12) as i32));
        let base = 24 * i32::from(s.liked)
            + 10 * i32::from(s.playlist)
            + 16 * i32::from(s.followed)
            + recency
            + s.search.map_or(0, |i| 7 - (i.min(36) / 6) as i32)
            + 3 * s.plays.min(8) as i32
            + 5 * s.finishes.min(8) as i32
            - 14 * s.skips.min(8) as i32;
        let points = if s.hidden { -8 } else { base.max(-12) };
        if !s.artist.is_empty() {
            *artists.entry(s.artist).or_insert(0_i32) += points;
        }
        if !s.album.is_empty() {
            *albums.entry((s.artist, s.album)).or_insert(0_i32) += points;
        }
        scores.push(base);
    }
    let mut pool = Vec::new();
    for (i, s) in rows.iter().enumerate() {
        if s.hidden || s.skips > s.finishes.saturating_add(1) {
            continue;
        }
        let artist = artists.get(s.artist).copied().unwrap_or(0).clamp(-40, 64);
        let album = albums
            .get(&(s.artist, s.album))
            .copied()
            .unwrap_or(0)
            .clamp(-20, 48);
        let mut score = scores[i] + artist / 2 + album / 3 + affinities[i];
        match lens {
            Lens::Daily if score > 0 => {
                if s.recent.is_some_and(|n| n < 3) {
                    score -= 24;
                }
            }
            Lens::Unheard
                if s.plays == 0
                    && s.finishes == 0
                    && s.recent.is_none()
                    && !s.liked
                    && !s.playlist
                    && score > 0 => {}
            Lens::Returns if s.plays >= 2 && s.age_days <= 30 => {
                score += s.finishes.min(20) as i32 * 4;
            }
            Lens::Archive
                if (s.liked || s.finishes >= 2) && s.recent.is_none() && s.age_days >= 30 => {}
            Lens::Trail if s.search.is_some() && score > 0 && s.skips == 0 => {
                score += 40 - s.search.unwrap_or_default().min(40) as i32;
            }
            Lens::Radio if !seed.is_empty() && s.artist == seed => {}
            _ => continue,
        }
        let period = if matches!(lens, Lens::Unheard) {
            day / 7
        } else {
            day
        };
        let shift = ((period.wrapping_mul(7) + i as u64) % rows.len() as u64) as usize;
        pool.push((score, shift, i));
    }
    pool.sort_unstable_by(|a, b| b.cmp(a));
    let mut picks = Vec::new();
    let mut count = HashMap::new();
    for (_, _, i) in pool {
        let n = count.entry(rows[i].artist).or_insert(0);
        if *n >= 2 && !matches!(lens, Lens::Radio) {
            continue;
        }
        *n += 1;
        picks.push(i);
        if picks.len() == 20 {
            break;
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
        assert_eq!(rank(&rows, Lens::Trail, "", 1), [0]);
        assert_eq!(rank(&rows, Lens::Daily, "", 1)[0], 3);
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
        assert_eq!(unheard.len(), 2);
        assert!(unheard.iter().all(|i| matches!(i, 1 | 2)));
        assert_eq!(rank(&rows, Lens::Returns, "", 4), [0]);
        assert_eq!(rank(&rows, Lens::Radio, "A", 4).len(), 3);
        assert!(rank(&rows, Lens::Archive, "", 4).is_empty());
    }
}
