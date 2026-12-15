// One recording at a time. Keep the original and alternate on separate clocks.
#[derive(Default)]
pub struct Timeline {
    pub lines: Vec<(i64, String)>,
    pub synced: bool,
    other: Vec<(i64, String)>,
    pub alternate: bool,
    pub english: bool,
    offset: i64,
    words: std::collections::BTreeMap<i64, Vec<Word>>,
    breaks: std::collections::BTreeSet<usize>,
}

struct Word {
    at: i64,
    end: Option<i64>,
    first: usize,
    last: usize,
}

// Enhanced LRC uses absolute cue times. Store only true UTF-8 boundaries.
fn enhanced(raw: &str) -> Option<(String, Vec<Word>)> {
    let mut body = String::new();
    let mut words = Vec::<Word>::new();
    let mut rest = raw;
    let mut last = None;
    while let Some((before, after)) = rest.split_once('<') {
        body.push_str(before);
        let (stamp, next) = after.split_once('>')?;
        let at = timestamp(stamp)?;
        if last.is_some_and(|t| t >= at) {
            return None;
        }
        last = Some(at);
        let (part, tail) = next.split_at(next.find('<').unwrap_or(next.len()));
        let first = body.len();
        body.push_str(part);
        if let Some(w) = words.last_mut() {
            w.end = Some(at)
        }
        if !part.trim().is_empty() {
            words.push(Word {
                at,
                end: None,
                first,
                last: body.len(),
            })
        }
        rest = tail;
    }
    (!words.is_empty()).then_some((body, words))
}

fn timestamp(tag: &str) -> Option<i64> {
    let (m, rest) = tag.split_once(':')?;
    let (s, f) = rest.split_once('.').unwrap_or((rest, ""));
    if m.is_empty()
        || m.len() > 4
        || s.len() != 2
        || f.len() > 3
        || ![m, s, f]
            .iter()
            .all(|v| v.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    let seconds = s.parse::<i64>().ok()?;
    if seconds >= 60 {
        return None;
    }
    Some(
        m.parse::<i64>().ok()? * 60000
            + seconds * 1000
            + f.parse::<i64>().unwrap_or(0) * 10_i64.pow(3 - f.len() as u32),
    )
}

impl Timeline {
    pub fn parse(input: &str) -> Self {
        let mut timed = Vec::new();
        let mut plain = Vec::new();
        let mut offset = 0;
        let mut continuation = None;
        let mut pairs = Vec::new();
        let mut breaks = std::collections::BTreeSet::new();
        let mut stanza = false;
        for line in input.trim_start_matches('\u{feff}').lines().take(4096) {
            let mut rest = line.trim();
            let mut times = Vec::new();
            while let Some((tag, body)) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
                if let Some(time) = timestamp(tag) {
                    times.push(time);
                } else if let Some(ms) = tag.strip_prefix("offset:") {
                    offset = ms.parse::<i64>().unwrap_or(0).clamp(-60000, 60000);
                } else if !tag.contains(':') {
                    break;
                }
                rest = body.trim_start();
                if times.len() >= 16 {
                    break;
                }
            }
            if rest.is_empty() {
                if line.trim().is_empty() || !times.is_empty() {
                    stanza = true;
                }
                continue;
            }
            if stanza && !plain.is_empty() {
                breaks.insert(plain.len());
            }
            stanza = false;
            let text: String = rest.chars().take(512).collect();
            if times.is_empty() {
                if let Some(time) = continuation.take() {
                    pairs.push((time, text.clone()));
                }
                plain.push((0, text));
            } else {
                continuation = times.last().copied();
                for t in times {
                    timed.push((t, text.clone()));
                }
            }
            if timed.len() >= 2048 || plain.len() >= 2048 {
                break;
            }
        }
        if timed.is_empty() {
            let mut sheet = Self {
                lines: plain,
                breaks,
                ..Self::default()
            };
            sheet.split_inline();
            return sheet;
        }
        // Some LRC files put untimed translations just below every timed cue.
        if pairs.len() >= 2 && pairs.len() * 2 >= timed.len() {
            timed.extend(pairs);
        }
        Self::from_cues(timed, offset)
    }

    pub fn from_cues(mut timed: Vec<(i64, String)>, offset: i64) -> Self {
        timed.sort_by_key(|r| r.0);
        let mut sheet = Self {
            synced: true,
            offset,
            ..Self::default()
        };
        for (time, text) in timed {
            if let Some((last, previous)) = sheet.lines.last()
                && *last == time
            {
                if *previous != text && sheet.other.last().is_none_or(|row| row.0 != time) {
                    sheet.other.push((time, text));
                }
            } else {
                sheet.lines.push((time, text));
            }
        }
        if sheet.other.is_empty() {
            sheet.split_inline();
        }
        for (at, text) in &mut sheet.lines {
            if let Some((body, words)) = enhanced(text) {
                *text = body;
                if words[0].at >= *at {
                    sheet.words.insert(*at, words);
                }
            }
        }
        sheet
    }

    pub fn stanza(&self, i: usize) -> bool {
        if i == 0 || self.alternate {
            return false;
        }
        if !self.synced {
            return self.breaks.contains(&i);
        }
        self.lines
            .get(i)
            .is_some_and(|(time, _)| *time - self.lines[i - 1].0 >= 7000)
    }

    pub fn word(&self, index: i32, ms: u64, adjustment: i32) -> Option<(&str, &str, &str)> {
        if self.alternate {
            return None;
        }
        let (at, line) = self.lines.get(usize::try_from(index).ok()?)?;
        let cues = self.words.get(at)?;
        let now =
            (ms.min(i64::MAX as u64) as i64).saturating_add(self.offset + i64::from(adjustment));
        let cue = cues.get(cues.partition_point(|c| c.at <= now).checked_sub(1)?)?;
        if cue.end.is_some_and(|end| now >= end) {
            return None;
        }
        Some((
            &line[..cue.first],
            &line[cue.first..cue.last],
            &line[cue.last..],
        ))
    }

    // Canonical Lyricsfile 1.0 block subset. Only accept words when they
    // reconstruct the corresponding line exactly. Never expand YAML aliases.
    pub fn attach_word_times(&mut self, document: &str) {
        let mut in_words = false;
        let mut indent = 0;
        let mut parts = Vec::<(String, i64, i64)>::new();
        let mut title = None;
        let mut start = None;
        for line in document.lines().take(16384).chain(["end"]) {
            let t = line.trim();
            if t.is_empty() {
                continue;
            }
            let n = line.len() - line.trim_start().len();
            if in_words && (n < indent || (n == indent && !t.starts_with("- text:"))) {
                in_words = false;
                self.attach_group(&parts);
                parts.clear();
            }
            if t == "words:" {
                in_words = true;
                indent = n;
                title = None;
                start = None;
            } else if in_words && let Some(text) = t.strip_prefix("- text: ") {
                title = Some(text.trim_matches(['\'', '"']).to_owned());
                start = None;
            } else if in_words && let Some(s) = t.strip_prefix("start_ms: ") {
                start = s.parse().ok();
            } else if in_words
                && let Some(s) = t.strip_prefix("end_ms: ")
                && let (Some(word), Some(at), Ok(end)) =
                    (title.take(), start.take(), s.parse::<i64>())
                && at < end
                && parts.len() < 512
            {
                parts.push((word, at, end))
            }
        }
    }

    fn attach_group(&mut self, parts: &[(String, i64, i64)]) {
        let Some((_, at, _)) = parts.first() else {
            return;
        };
        let Ok(i) = self.lines.binary_search_by_key(at, |l| l.0) else {
            return;
        };
        let text = &self.lines[i].1;
        let mut pos = 0;
        let mut words = Vec::new();
        let mut previous = 0;
        for (word, t, end) in parts {
            if *t < previous || !text[pos..].starts_with(word) {
                return;
            }
            words.push(Word {
                at: *t,
                end: Some(*end),
                first: pos,
                last: pos + word.len(),
            });
            pos += word.len();
            previous = *end;
        }
        if pos == text.len() {
            self.words.insert(*at, words);
        }
    }

    fn split_inline(&mut self) {
        // Require a recurring bilingual layout. Ignore isolated slashes,
        // parenthetical ad-libs, artist names such as AC/DC and section tags.
        fn pair(text: &str) -> Option<(&str, &str)> {
            ["^", " / ", " | ", " // ", "\n"]
                .iter()
                .find_map(|sep| text.split_once(sep))
                .map(|(a, b)| (a.trim(), b.trim()))
                .filter(|(a, b)| !a.is_empty() && !b.is_empty())
        }
        let count = self.lines.iter().filter(|(_, s)| pair(s).is_some()).count();
        if count < 2 || count * 3 < self.lines.len() {
            return;
        }
        // "original^translation" is common in bilingual LRCLIB files.
        // Label the second view English only with repeated language evidence.
        self.english = self
            .lines
            .iter()
            .filter_map(|(_, s)| pair(s))
            .filter(|(_, b)| {
                b.split_whitespace().any(|w| {
                    [
                        "the", "you", "your", "my", "with", "this", "that", "and", "i",
                    ]
                    .iter()
                    .any(|word| w.eq_ignore_ascii_case(word))
                })
            })
            .take(3)
            .count()
            == 3;
        for (time, text) in &mut self.lines {
            if let Some((first, second)) = pair(text) {
                self.other.push((*time, second.to_owned()));
                *text = first.to_owned();
            }
        }
    }

    pub fn has_alternate(&self) -> bool {
        !self.other.is_empty()
    }

    pub fn toggle(&mut self) {
        if self.has_alternate() {
            std::mem::swap(&mut self.lines, &mut self.other);
            self.alternate = !self.alternate;
        }
    }

    pub fn active(&self, ms: u64, adjustment: i32) -> i32 {
        if !self.synced {
            return -1;
        }
        let now = ms.min(i64::MAX as u64) as i64;
        self.lines
            .partition_point(|r| r.0 <= now.saturating_add(self.offset + i64::from(adjustment)))
            as i32
            - 1
    }
    pub fn seek(&self, index: i32, adjustment: i32) -> Option<u64> {
        let (time, _) = self.lines.get(usize::try_from(index).ok()?)?;
        self.synced
            .then_some((*time - self.offset - i64::from(adjustment)).max(0) as u64)
    }
}

pub fn matches(a: &str, b: &str) -> bool {
    fn canonical(value: &str) -> String {
        value
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    }
    !a.trim().is_empty() && canonical(a) == canonical(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enhanced_timing_uses_real_words_and_offsets() {
        let t = Timeline::parse("[00:01]<00:01>আলো <00:02>আসে<00:03>\n[00:09]नमस्ते");
        assert_eq!(t.lines[0].1, "আলো আসে");
        assert_eq!(t.word(0, 1899, 100).unwrap().1, "আলো ");
        assert_eq!(t.word(0, 1900, 100).unwrap().1, "আসে");
        assert!(t.word(0, 3000, 0).is_none());
        assert!(t.word(1, 9000, 0).is_none());
        assert!(t.stanza(1));
        assert!(Timeline::parse("One\n\nTwo").stanza(1));
    }
    #[test]
    fn lyricsfile_word_alignment_requires_exact_text() {
        let doc = "    words:\n      - text: 'One '\n        start_ms: 1000\n        end_ms: 1300\n      - text: 'two'\n        start_ms: 1400\n        end_ms: 2000";
        let mut t = Timeline::parse("[00:01]One two");
        t.attach_word_times(&doc.replace("two", "three"));
        assert!(t.word(0, 1500, 0).is_none());
        t.attach_word_times(doc);
        assert!(t.word(0, 1350, 0).is_none());
        assert_eq!(t.word(0, 1400, 0).unwrap().1, "two");
    }
    #[test]
    fn seek_and_reverse() {
        let mut t = Timeline::parse(
            "\u{feff}[00:02.5][00:05.12]আলো\n[00:01.008]नमस्ते\n[offset:+100]\n[00:02.500]light",
        );
        assert_eq!(t.lines[1].1, "আলো");
        t.toggle();
        assert_eq!(t.lines, [(2500, String::from("light"))]);
        assert_eq!(t.seek(0, -200), Some(2600));
        t.toggle();
        assert_eq!(t.active(907, 0), -1);
        assert_eq!(t.active(908, 0), 0);
        assert_eq!(t.active(5020, 0), 2);
        assert_eq!(t.active(2400, 0), 1);
        assert_eq!(t.seek(1, -200), Some(2600));
        assert_eq!(t.seek(-1, 0), None);
    }
    #[test]
    fn alternate_is_optional_and_can_have_a_different_length() {
        for s in [
            "Hola / Hello\nDía / Day",
            "[00:01]Hola\nHello\n[00:02]Día\nDay",
            "[00:01]Hola | Hello\n[00:02]Día | Day",
        ] {
            let mut t = Timeline::parse(s);
            assert_eq!(t.lines[0].1, "Hola");
            t.toggle();
            assert_eq!(t.lines[1].1, "Day");
            t.toggle();
            assert_eq!(t.lines[1].1, "Día");
        }
        let mut t = Timeline::parse("[00:01]AC/DC (oh)\n[00:02]A / B\n[00:02]A / B");
        t.toggle();
        assert!(!t.alternate);
        assert_eq!(t.lines[1].1, "A / B");
    }
    #[test]
    fn caret_translation_preserves_matching_refrains_and_times() {
        let mut sheet = Timeline::parse(
            "[00:06.42]La^La \n[00:11.43]Luz^The light\n[00:16.74]Sol^The sun\n[00:19.75]Día^The day\n[00:25.21] ",
        );
        assert!(sheet.english);
        assert_eq!(sheet.lines[0].1, "La");
        assert_eq!(sheet.lines[2].1, "Sol");
        assert_eq!(sheet.active(16740, 0), 2);
        sheet.toggle();
        assert_eq!(sheet.lines[0].1, "La");
        assert_eq!(sheet.lines[2].1, "The sun");
        assert_eq!(sheet.active(16740, 0), 2);
        assert_eq!(sheet.seek(3, 0), Some(19750));
        sheet.toggle();
        assert_eq!(sheet.lines[1].1, "Luz");
    }
    #[test]
    fn plain_and_malformed() {
        let t = Timeline::parse("[ar:Artist]\n[00:61.2]bad time\nএক\nदो");
        assert!(!t.synced);
        assert_eq!(t.seek(0, 0), None);
        assert_eq!(t.active(99999, 0), -1);
        assert!(!matches("Hello", "Hello (live)"));
        assert!(matches("ALO   আলো", "alo আলো"));
        assert!(!matches("", ""));
    }
}
