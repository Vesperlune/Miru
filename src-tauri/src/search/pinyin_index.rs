use pinyin::ToPinyinMulti;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinyinToken {
    pub text: String,
    pub char_start: usize,
    pub char_end: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinyinForm {
    pub tokens: Vec<PinyinToken>,
    pub full: String,
    pub initials: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchKeys {
    pub name_lower: String,
    pub exe_stem: String,
    pub aliases: Vec<String>,
    pub word_initials: String,
    pub pinyin_forms: Vec<PinyinForm>,
}

impl SearchKeys {
    pub fn merge_aliases(&mut self, extra: &[String]) {
        let mut seen: HashSet<String> = self.aliases.iter().cloned().collect();
        seen.insert(self.name_lower.clone());
        for raw in extra {
            let norm = raw.trim().to_lowercase();
            if !norm.is_empty() && seen.insert(norm.clone()) {
                self.aliases.push(norm);
            }
        }
    }
}

pub fn compile_search_keys(name: &str, exe_stem: &str, aliases: &[String]) -> SearchKeys {
    let name_lower = name.trim().to_lowercase();
    let exe_lower = exe_stem.trim().to_lowercase();
    let word_initials = extract_word_initials(name);

    let mut clean_aliases = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(name_lower.clone());
    for a in aliases {
        let al = a.trim().to_lowercase();
        if !al.is_empty() && seen.insert(al.clone()) {
            clean_aliases.push(al);
        }
    }

    let pinyin_forms = build_pinyin_forms(name);

    SearchKeys {
        name_lower,
        exe_stem: exe_lower,
        aliases: clean_aliases,
        word_initials,
        pinyin_forms,
    }
}

fn extract_word_initials(name: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = true;
    let mut prev_lower = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if prev_sep || (ch.is_ascii_uppercase() && prev_lower) {
                out.push(ch.to_ascii_lowercase());
            }
            prev_sep = false;
            prev_lower = ch.is_ascii_lowercase();
        } else {
            prev_sep = true;
            prev_lower = false;
        }
    }
    out
}

fn build_pinyin_forms(name: &str) -> Vec<PinyinForm> {
    // Tokenize name into Hanzi chars (with heteronym options) and ASCII word segments
    enum Seg {
        Hanzi(usize, Vec<&'static str>),
        Word(usize, usize, String),
    }

    let mut segs: Vec<Seg> = Vec::new();
    let chars: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_ascii_alphanumeric() {
            let start = i;
            let mut word = String::new();
            while i < chars.len() && chars[i].is_ascii_alphanumeric() {
                word.push(chars[i].to_ascii_lowercase());
                i += 1;
            }
            segs.push(Seg::Word(start, i, word));
        } else {
            let single: String = ch.into();
            if let Some(multi) = single.as_str().to_pinyin_multi().next().flatten() {
                let mut opts: Vec<&'static str> = Vec::new();
                for py in multi {
                    let plain = py.plain();
                    if !opts.contains(&plain) {
                        opts.push(plain);
                    }
                    if opts.len() >= 3 {
                        break;
                    }
                }
                if !opts.is_empty() {
                    segs.push(Seg::Hanzi(i, opts));
                }
            }
            i += 1;
        }
    }

    if segs.is_empty() {
        return Vec::new();
    }

    // Pruned Cartesian expansion (max 4 variants to prevent combinatorial blowup)
    let mut variants: Vec<Vec<PinyinToken>> = vec![Vec::with_capacity(segs.len())];
    for seg in segs {
        match seg {
            Seg::Word(s, e, w) => {
                for v in &mut variants {
                    v.push(PinyinToken {
                        text: w.clone(),
                        char_start: s,
                        char_end: e,
                    });
                }
            }
            Seg::Hanzi(idx, opts) => {
                if opts.len() == 1 || variants.len() >= 4 {
                    let chosen = opts[0];
                    for v in &mut variants {
                        v.push(PinyinToken {
                            text: chosen.to_string(),
                            char_start: idx,
                            char_end: idx + 1,
                        });
                    }
                } else {
                    let mut next = Vec::with_capacity(4);
                    for v in variants {
                        for &opt in &opts {
                            if next.len() >= 4 {
                                break;
                            }
                            let mut cloned = v.clone();
                            cloned.push(PinyinToken {
                                text: opt.to_string(),
                                char_start: idx,
                                char_end: idx + 1,
                            });
                            next.push(cloned);
                        }
                    }
                    variants = next;
                }
            }
        }
    }

    variants
        .into_iter()
        .map(|tokens| {
            let mut full = String::new();
            let mut initials = String::new();
            for t in &tokens {
                full.push_str(&t.text);
                if let Some(c) = t.text.chars().next() {
                    initials.push(c);
                }
            }
            PinyinForm {
                tokens,
                full,
                initials,
            }
        })
        .collect()
}

/// Match query against a `PinyinForm` using syllable/token boundary DP.
/// Returns `(score, char_highlight_ranges)`.
///
/// Tier semantics:
/// - Start at token 0 + initials only -> ~780 (L3)
/// - Start at token 0 + mixed syllable prefixes -> ~680 (L4 prefix)
/// - Start at token > 0 or with small skips -> ~560..630 (L4/L5)
pub fn match_pinyin_form(form: &PinyinForm, q: &str) -> Option<(f64, Vec<(usize, usize)>)> {
    if q.is_empty() || form.tokens.is_empty() || !q.is_ascii() {
        return None;
    }
    let qb = q.as_bytes();
    let n_tok = form.tokens.len();

    // Try contiguous token matching starting from each token t0 first (fast, zero-skip)
    for t0 in 0..n_tok {
        if let Some((all_single, matched_ranges)) = match_contiguous(&form.tokens[t0..], qb) {
            let base = if t0 == 0 && all_single {
                780.0
            } else if t0 == 0 {
                690.0
            } else if all_single {
                640.0 - (t0 as f64) * 8.0
            } else {
                610.0 - (t0 as f64) * 8.0
            };
            return Some((base, merge_ranges(matched_ranges)));
        }
    }

    // Fallback: allow skipping non-adjacent tokens only for 3+ char queries (e.g., "wxzs" -> "微信文件传输助手")
    // Keeping <= 2 char queries contiguous prevents cross-word false positives like "wx" matching "Windows ... x64".
    if qb.len() >= 3 {
        let mut best_ranges = Vec::new();
        if match_with_skips(&form.tokens, 0, qb, 0, &mut best_ranges) {
            return Some((580.0, merge_ranges(best_ranges)));
        }
    }

    None
}

fn match_contiguous(tokens: &[PinyinToken], qb: &[u8]) -> Option<(bool, Vec<(usize, usize)>)> {
    // Memoized DFS over (token_idx, q_idx)
    fn dfs(
        tokens: &[PinyinToken],
        ti: usize,
        qb: &[u8],
        qi: usize,
        out: &mut Vec<(usize, usize)>,
    ) -> Option<bool> {
        if qi == qb.len() {
            return Some(true);
        }
        if ti >= tokens.len() {
            return None;
        }
        let tok = tokens[ti].text.as_bytes();
        let max_k = tok.len().min(qb.len() - qi);
        // Prefer consuming longer syllable prefix first (more specific), fallback down to 1
        for k in (1..=max_k).rev() {
            if tok[..k] == qb[qi..qi + k] {
                out.push((tokens[ti].char_start, tokens[ti].char_end));
                if let Some(rest_single) = dfs(tokens, ti + 1, qb, qi + k, out) {
                    return Some(rest_single && k == 1);
                }
                out.pop();
            }
        }
        None
    }

    let mut out = Vec::new();
    let all_single = dfs(tokens, 0, qb, 0, &mut out)?;
    Some((all_single, out))
}

fn match_with_skips(
    tokens: &[PinyinToken],
    ti: usize,
    qb: &[u8],
    qi: usize,
    out: &mut Vec<(usize, usize)>,
) -> bool {
    if qi == qb.len() {
        return true;
    }
    if ti >= tokens.len() {
        return false;
    }

    // Try matching current token starting at boundary
    let tok = tokens[ti].text.as_bytes();
    let max_k = tok.len().min(qb.len() - qi);
    for k in (1..=max_k).rev() {
        if tok[..k] == qb[qi..qi + k] {
            out.push((tokens[ti].char_start, tokens[ti].char_end));
            if match_with_skips(tokens, ti + 1, qb, qi + k, out) {
                return true;
            }
            out.pop();
        }
    }

    // Or skip current token
    match_with_skips(tokens, ti + 1, qb, qi, out)
}

pub fn merge_ranges(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if ranges.is_empty() {
        return ranges;
    }
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (s, e) in ranges {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}
