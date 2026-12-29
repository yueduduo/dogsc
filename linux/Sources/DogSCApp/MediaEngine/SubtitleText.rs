//! Caption cleanup and readable line breaks. SRT provides cue times, not
//! word timings. A generated internal split therefore uses the share of
//! characters and always keeps the original outer endpoints.
use super::*;

fn cleaned(text: &str) -> String {
    const FILLERS: &str = "啊呃嗯哦噢唉诶欸";
    let mut value = String::new();
    let mut chars = text.chars().peekable();
    let mut previous_digit = false;
    while let Some(c) = chars.next() {
        if matches!(c, ',' | '，')
            && !(previous_digit && chars.peek().is_some_and(char::is_ascii_digit))
        {
            value.push(' ');
        } else {
            value.push(c);
        }
        previous_digit = c.is_ascii_digit();
    }
    let value = value
        .trim()
        .trim_end_matches(|c| "。！？!?；;：:….".contains(c))
        .trim();
    value
        .trim_matches(|c| FILLERS.contains(c))
        .split_whitespace()
        .filter(|s| !s.chars().all(|c| FILLERS.contains(c)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn bilingual(main: &str, secondary: &str) -> String {
    if secondary.is_empty() {
        main.into()
    } else {
        format!("{main}\n{secondary}")
    }
}

/// As on macOS, text cleanup is an explicit operation and never retimes
/// speech. Do not silently remove words from transcriptions or imported SRT.
pub(super) fn normalized(cues: &[Cue]) -> Vec<Cue> {
    cues.iter()
        .filter_map(|cue| {
            let (main, secondary) = cue.text.split_once('\n').unwrap_or((&cue.text, ""));
            let main = cleaned(main);
            (!main.is_empty()).then(|| Cue {
                text: bilingual(&main, &cleaned(secondary)),
                ..cue.clone()
            })
        })
        .collect()
}

const LIMIT: usize = 32; // Half-width units, i.e. sixteen Chinese characters.

fn wide(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}' | '\u{20000}'..='\u{3134f}')
}

fn break_quality(left: char, right: char) -> u8 {
    if right.is_whitespace()
        || "，。！？、；：,.!?:;…）》】」”".contains(right)
        || "（《【「“".contains(left)
    {
        return 0;
    }
    if "，。！？、；：".contains(left) {
        return 3;
    }
    if left.is_whitespace() {
        return 2;
    }
    if wide(left) || wide(right) {
        return 1;
    }
    0
}

// Never split a decimal, an identifier or a Latin word. An indivisible
// long word may exceed the display target, but must remain intact.
fn breaks(chars: &[char]) -> Vec<usize> {
    let mut lengths = vec![0usize];
    for c in chars {
        lengths.push(lengths.last().unwrap() + if c.is_ascii() { 1 } else { 2 });
    }
    let mut from = 0;
    let mut result = Vec::new();
    while lengths[chars.len()] - lengths[from] > LIMIT {
        let remaining = lengths[chars.len()] - lengths[from];
        let target = remaining.div_ceil(remaining.div_ceil(LIMIT));
        let mut best = None;
        for i in from + 1..chars.len() {
            let span = lengths[i] - lengths[from];
            if span > LIMIT && best.is_some() {
                break;
            }
            let quality = break_quality(chars[i - 1], chars[i]);
            if quality == 0 {
                continue;
            }
            if span > LIMIT {
                best = Some((0, i));
                break;
            }
            let score = target.abs_diff(span) + (3 - quality) as usize * 3;
            if best.is_none_or(|(cost, _)| score < cost) {
                best = Some((score, i));
            }
        }
        let Some((_, next)) = best else {
            break;
        };
        result.push(next);
        from = next;
    }
    result
}

fn split(cue: &Cue) -> Vec<Cue> {
    let (main, secondary) = cue.text.split_once('\n').unwrap_or((&cue.text, ""));
    let chars: Vec<_> = main.trim().chars().collect();
    let mut stops = breaks(&chars);
    let duration = cue.end - cue.start;
    if stops.is_empty() || duration < (stops.len() + 1) as f64 * 0.15 {
        return vec![cue.clone()];
    }
    let second: Vec<_> = secondary.chars().collect();
    let boundaries: Vec<_> = (1..second.len())
        .filter(|&i| break_quality(second[i - 1], second[i]) > 0)
        .collect();
    stops.push(chars.len());
    let mut result = Vec::new();
    let mut at = cue.start;
    let mut from = 0;
    let mut translated = 0;
    for (index, &stop) in stops.iter().enumerate() {
        let share = stop as f64 / chars.len() as f64;
        let last = stop == chars.len();
        let end = if last {
            cue.end
        } else {
            let limit = cue.end - (stops.len() - 1 - index) as f64 * 0.15;
            (cue.start + share * duration).max(at + 0.15).min(limit)
        };
        let target = (share * second.len() as f64).round() as usize;
        let next = if last {
            second.len()
        } else {
            let tail = &boundaries[boundaries.partition_point(|&i| i <= translated)..];
            let idx = tail.partition_point(|&i| i < target);
            let nearest = tail
                .get(idx.saturating_sub(1))
                .into_iter()
                .chain(tail.get(idx))
                .min_by_key(|i| i.abs_diff(target))
                .copied();
            nearest.unwrap_or(second.len())
        };
        let main = chars[from..stop].iter().collect::<String>();
        let other = second[translated..next].iter().collect::<String>();
        if main.trim().is_empty() {
            return vec![cue.clone()];
        }
        result.push(Cue {
            start: at,
            end,
            text: bilingual(main.trim(), other.trim()),
        });
        translated = next;
        from = stop;
        at = end;
    }
    result
}

pub(super) fn lines(cues: &[Cue]) -> Vec<Cue> {
    cues.iter().flat_map(split).collect()
}
