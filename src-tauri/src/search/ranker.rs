use crate::apps::AppEntry;
use crate::search::frecency::{now_secs, FrecencyStore};
use crate::search::pinyin_index::{match_pinyin_form, merge_ranges};
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct AppSearchResult {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub icon_key: String,
    pub exe_path: Option<String>,
    pub is_uwp: bool,
    pub match_ranges: Vec<(usize, usize)>,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppSearchResponse {
    pub items: Vec<AppSearchResult>,
    pub elapsed_us: u64,
}

pub struct AppRanker {
    matcher: Matcher,
    utf32_buf: Vec<char>,
}

impl Default for AppRanker {
    fn default() -> Self {
        Self::new()
    }
}

impl AppRanker {
    pub fn new() -> Self {
        Self {
            matcher: Matcher::new(Config::DEFAULT),
            utf32_buf: Vec::with_capacity(128),
        }
    }

    pub fn recent_apps(
        &self,
        entries: &[AppEntry],
        frecency: &FrecencyStore,
        limit: usize,
    ) -> Vec<AppSearchResult> {
        let now = now_secs();
        let mut ranked: Vec<(f64, &AppEntry)> = entries
            .iter()
            .filter_map(|e| {
                let score = frecency.global_bonus(&e.id, now);
                if score > 0.0 {
                    Some((score, e))
                } else {
                    None
                }
            })
            .collect();
        ranked.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.name.cmp(&b.1.name))
        });
        ranked
            .into_iter()
            .take(limit)
            .map(|(score, e)| to_result(e, Vec::new(), score))
            .collect()
    }

    pub fn search(
        &mut self,
        entries: &[AppEntry],
        frecency: &FrecencyStore,
        raw_query: &str,
        limit: usize,
    ) -> AppSearchResponse {
        let start = std::time::Instant::now();
        let q = raw_query.trim().to_lowercase();
        if q.is_empty() {
            return AppSearchResponse {
                items: self.recent_apps(entries, frecency, limit.min(6)),
                elapsed_us: start.elapsed().as_micros() as u64,
            };
        }

        let now = now_secs();
        let pattern = Pattern::new(
            &q,
            CaseMatching::Ignore,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );

        struct ScoredCandidate {
            score: f64,
            idx: usize,
            ranges: Vec<(usize, usize)>,
        }

        let mut scored: Vec<ScoredCandidate> = Vec::with_capacity(64);
        for (idx, entry) in entries.iter().enumerate() {
            if let Some((base_score, ranges)) = self.score_entry(entry, &q, &pattern) {
                let name_len = entry.name.chars().count();
                let length_bonus = 60.0 / (name_len as f64 + 1.0);
                let freq_bonus = frecency.global_bonus(&entry.id, now);
                let aff_bonus = frecency.query_bonus(&entry.id, &q);
                let final_score = base_score + length_bonus + freq_bonus + aff_bonus;
                scored.push(ScoredCandidate {
                    score: final_score,
                    idx,
                    ranges,
                });
            }
        }

        scored.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| entries[a.idx].name.cmp(&entries[b.idx].name))
        });

        let items = scored
            .into_iter()
            .take(limit)
            .map(|c| to_result(&entries[c.idx], c.ranges, c.score))
            .collect();

        AppSearchResponse {
            items,
            elapsed_us: start.elapsed().as_micros() as u64,
        }
    }

    fn score_entry(
        &mut self,
        entry: &AppEntry,
        q: &str,
        pattern: &Pattern,
    ) -> Option<(f64, Vec<(usize, usize)>)> {
        let keys = &entry.search_keys;
        let mut best_score = 0.0_f64;
        let mut best_ranges: Vec<(usize, usize)> = Vec::new();

        let update = |score: f64,
                      ranges: Vec<(usize, usize)>,
                      best_s: &mut f64,
                      best_r: &mut Vec<(usize, usize)>| {
            if score > *best_s {
                *best_s = score;
                *best_r = ranges;
            }
        };

        // L1: Exact match
        if keys.name_lower == q {
            let len = keys.name_lower.chars().count();
            return Some((1000.0, vec![(0, len)]));
        }
        if keys.exe_stem == q || keys.aliases.iter().any(|a| a == q) {
            let len = entry.name.chars().count();
            update(980.0, vec![(0, len)], &mut best_score, &mut best_ranges);
        }

        // L2: Direct prefix match on name / exe / alias
        if let Some(byte_idx) = keys.name_lower.find(q) {
            let start_char = keys.name_lower[..byte_idx].chars().count();
            let q_chars = q.chars().count();
            if byte_idx == 0 {
                update(860.0, vec![(0, q_chars)], &mut best_score, &mut best_ranges);
            } else {
                let pos_penalty = (start_char as f64 * 4.0).min(80.0);
                update(
                    560.0 - pos_penalty,
                    vec![(start_char, start_char + q_chars)],
                    &mut best_score,
                    &mut best_ranges,
                );
            }
        }
        if keys.exe_stem.starts_with(q) {
            update(830.0, Vec::new(), &mut best_score, &mut best_ranges);
        }
        if keys.aliases.iter().any(|a| a.starts_with(q)) {
            update(810.0, Vec::new(), &mut best_score, &mut best_ranges);
        }

        // L3: English word-initials (e.g. "vsc" -> "Visual Studio Code")
        if q.is_ascii() && !keys.word_initials.is_empty() && keys.word_initials.starts_with(q) {
            let ranges = highlight_word_initials(&entry.name, q.len());
            update(770.0, ranges, &mut best_score, &mut best_ranges);
        }

        // L3 & L4: Pinyin multi-pronunciation boundary DP
        if q.is_ascii() {
            for form in &keys.pinyin_forms {
                if let Some((py_score, py_ranges)) = match_pinyin_form(form, q) {
                    if !py_ranges.is_empty() && (py_score >= best_score || best_ranges.is_empty()) {
                        best_ranges = py_ranges.clone();
                    }
                    if py_score > best_score {
                        best_score = py_score;
                    }
                }
                if q.len() >= 3 {
                    if let Some(pos) = form.full.find(q) {
                        let s = 520.0 - (pos as f64 * 2.0).min(60.0);
                        update(s, Vec::new(), &mut best_score, &mut best_ranges);
                    }
                }
            }
        }

        // L5: Substring in exe_stem or aliases
        if keys.exe_stem.contains(q) {
            update(500.0, Vec::new(), &mut best_score, &mut best_ranges);
        } else if keys.aliases.iter().any(|a| a.contains(q)) {
            update(480.0, Vec::new(), &mut best_score, &mut best_ranges);
        }

        // L6: Nucleo fuzzy subsequence fallback (disabled for ultra-short <=2 char queries to keep results clean)
        if best_score < 300.0 && q.chars().count() >= 3 {
            self.utf32_buf.clear();
            let hay = Utf32Str::new(&keys.name_lower, &mut self.utf32_buf);
            let mut indices = Vec::new();
            if let Some(raw_score) = pattern.indices(hay, &mut self.matcher, &mut indices) {
                let norm = 300.0 + (raw_score as f64 * 0.25).min(120.0);
                let ranges = merge_ranges(
                    indices
                        .into_iter()
                        .map(|i| (i as usize, i as usize + 1))
                        .collect(),
                );
                update(norm, ranges, &mut best_score, &mut best_ranges);
            } else {
                // Check aliases & pinyin.full via nucleo without indices
                for form in &keys.pinyin_forms {
                    self.utf32_buf.clear();
                    let hay = Utf32Str::new(&form.full, &mut self.utf32_buf);
                    if let Some(raw_score) = pattern.score(hay, &mut self.matcher) {
                        let norm = 260.0 + (raw_score as f64 * 0.2).min(100.0);
                        update(norm, Vec::new(), &mut best_score, &mut best_ranges);
                    }
                }
                for al in &keys.aliases {
                    self.utf32_buf.clear();
                    let hay = Utf32Str::new(al, &mut self.utf32_buf);
                    if let Some(raw_score) = pattern.score(hay, &mut self.matcher) {
                        let norm = 250.0 + (raw_score as f64 * 0.2).min(100.0);
                        update(norm, Vec::new(), &mut best_score, &mut best_ranges);
                    }
                }
            }
        }

        if best_score > 0.0 {
            Some((best_score, best_ranges))
        } else {
            None
        }
    }
}

fn highlight_word_initials(name: &str, count: usize) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut prev_sep = true;
    let mut prev_lower = false;
    for (idx, ch) in name.chars().enumerate() {
        if ch.is_ascii_alphanumeric() {
            if prev_sep || (ch.is_ascii_uppercase() && prev_lower) {
                ranges.push((idx, idx + 1));
                if ranges.len() >= count {
                    break;
                }
            }
            prev_sep = false;
            prev_lower = ch.is_ascii_lowercase();
        } else {
            prev_sep = true;
            prev_lower = false;
        }
    }
    merge_ranges(ranges)
}

fn to_result(entry: &AppEntry, match_ranges: Vec<(usize, usize)>, score: f64) -> AppSearchResult {
    let is_uwp = matches!(entry.launch_target, crate::apps::LaunchTarget::Uwp { .. });
    AppSearchResult {
        id: entry.id.clone(),
        name: entry.name.clone(),
        subtitle: entry.subtitle.clone(),
        icon_key: entry.icon_key.clone(),
        exe_path: entry.launch_target.display_path().map(ToString::to_string),
        is_uwp,
        match_ranges,
        score,
    }
}
