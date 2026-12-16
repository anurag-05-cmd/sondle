//! Build from the repository root after exporting the 0.1.1 ranking.rs to
//! target/baseline_ranking.rs. Only this offline probe includes the old code.
#[path = "../../prototypes/studio-slint/src/ranking.rs"]
mod after;
#[path = "../../target/baseline_ranking.rs"]
mod before;
use std::collections::HashSet;
use std::time::Instant;

fn main() {
    let names: Vec<_> = (0..16).map(|n| format!("Artist {n}")).collect();
    let mut old = Vec::new();
    let mut new = Vec::new();
    for (n, name) in names.iter().enumerate() {
        for slot in 0..32 {
            let title = match slot {
                0 => "X-COOL!".to_owned(),
                1 => "X-COOL! (Slowed)".to_owned(),
                2 => "X-COOL! (Instrumental)".to_owned(),
                3 => "X-COOL! (Live)".to_owned(),
                _ => format!("Recording {slot}"),
            };
            let (family, style) = after::family(name, &title);
            let plays = if slot == 0 {
                if n == 0 { 28 } else { 5 }
            } else {
                0
            };
            let recent = (slot == 0).then_some(n);
            let search = (1..=3).contains(&slot).then_some(slot);
            let topics = after::topics(["Jazz", "Hindi", "Electronic", "Rock"][n % 4]);
            assert_eq!(
                topics,
                before::topics(["Jazz", "Hindi", "Electronic", "Rock"][n % 4])
            );
            let hidden = n == 15 && slot == 0;
            let skips = if slot == 5 { 4 } else { 0 };
            let age_days = if n % 3 == 0 { 60 } else { 2 };
            old.push(before::Signal {
                artist: name,
                liked: slot == 0,
                plays,
                finishes: plays,
                recent,
                search,
                topics,
                hidden,
                skips,
                age_days,
                ..Default::default()
            });
            new.push(after::Signal {
                artist: name,
                liked: slot == 0,
                plays,
                finishes: plays,
                recent,
                search,
                topics,
                hidden,
                skips,
                age_days,
                family,
                style,
                ..Default::default()
            });
        }
    }
    let measure = |label: &str, f: &dyn Fn() -> Vec<Vec<usize>>| {
        let start = Instant::now();
        for _ in 0..200 {
            std::hint::black_box(f());
        }
        let mean = start.elapsed().as_micros() / 200;
        let mixes = f();
        let keys = |ids: &[usize]| ids.iter().map(|&i| &new[i].family).collect::<HashSet<_>>();
        let mut overlap = 0;
        for (index, ids) in mixes.iter().enumerate() {
            let artists = ids.iter().map(|&i| new[i].artist).collect::<HashSet<_>>();
            let novel = ids.iter().filter(|&&i| i % 32 >= 4).count();
            let blocked = ids.iter().filter(|&&i| i / 32 == 15 && i % 32 < 4).count();
            println!(
                "{label} {index} entries={} families={} artists={} unheard={} hidden_family={}",
                ids.len(),
                keys(ids).len(),
                artists.len(),
                novel,
                blocked
            );
            for prior in &mixes[..index] {
                let common = keys(ids).intersection(&keys(prior)).count();
                overlap = overlap.max(100 * common / ids.len().min(prior.len()));
            }
        }
        println!("{label} max_overlap={overlap}% mean_us={mean}");
    };
    measure("0.1.1", &|| {
        use before::Lens::*;
        let mut seen = HashSet::new();
        [Daily, Trail, Unheard, Returns, Archive, Radio]
            .into_iter()
            .map(|lens| before::rank(&old, lens, &names[0], 42))
            .filter(|picks| {
                let mut key = picks.clone();
                key.sort_unstable();
                !key.is_empty() && seen.insert(key)
            })
            .collect()
    });
    measure("0.1.2", &|| {
        use after::Lens::*;
        let mut groups = Vec::new();
        for lens in [Daily, Unheard, Returns, Archive, Deep, Radio] {
            let picks = after::rank(&new, lens, &names[0], 42);
            if picks.len() >= 2 && after::distinct_mix(&groups, &picks, &new) {
                groups.push(picks);
            }
        }
        groups
    });
}
