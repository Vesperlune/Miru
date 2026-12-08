use crate::everything::current_generation;
use crate::everything::file_icon::resolve_file_icon_key;
use crate::everything::ipc_v14::{EverythingAvailability, EverythingQueryOutcome, FileSearchItem};
use crate::filesearch::arena::{
    hash_ext_bytes, NtfsIndex, FLAG_IN_USER_AREA, FLAG_IS_DELETED, FLAG_IS_DIR, FLAG_IS_NOISE,
};
use memchr::memmem;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFilter {
    Any,
    FolderOnly,
    FileOnly,
}

#[derive(Debug, Clone, Copy)]
pub enum SizeCmp {
    Gt(u64),
    Ge(u64),
    Lt(u64),
    Le(u64),
    Eq(u64),
}

impl SizeCmp {
    pub fn matches(&self, size: u64) -> bool {
        match *self {
            Self::Gt(v) => size > v,
            Self::Ge(v) => size >= v,
            Self::Lt(v) => size < v,
            Self::Le(v) => size <= v,
            Self::Eq(v) => size == v,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TextMatcher {
    pub pattern: String,
    pub is_glob: bool,
    pub is_path: bool,
    pub negated: bool,
}

#[derive(Debug, Clone)]
pub struct QueryBranch {
    pub positive_literals: Vec<String>,
    pub post_matchers: Vec<TextMatcher>,
    pub neg_matchers: Vec<TextMatcher>,
    pub exts: Vec<(String, u16)>, // (ext_lower, ext_hash)
    pub kind: KindFilter,
    pub dm_min_secs: Option<u64>,
    pub dm_max_secs: Option<u64>,
    pub size_cmp: Option<SizeCmp>,
}

impl QueryBranch {
    pub fn has_lazy_stat_filter(&self) -> bool {
        self.dm_min_secs.is_some() || self.dm_max_secs.is_some() || self.size_cmp.is_some()
    }

    pub fn has_path_matcher(&self) -> bool {
        self.post_matchers.iter().any(|m| m.is_path) || self.neg_matchers.iter().any(|m| m.is_path)
    }

    pub fn has_neg_matchers(&self) -> bool {
        !self.neg_matchers.is_empty()
    }

    pub fn is_simple_pinyin_candidate(&self) -> Option<&str> {
        if self.positive_literals.len() == 1
            && self.post_matchers.is_empty()
            && self.neg_matchers.is_empty()
            && self.kind == KindFilter::Any
        {
            let q = &self.positive_literals[0];
            if q.len() >= 2 && q.len() <= 24 && q.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Some(q.as_str());
            }
        }
        None
    }
}

#[derive(Debug, Clone)]
pub struct ParsedQuery {
    pub branches: Vec<QueryBranch>,
    pub raw_terms_lower: Vec<String>,
}

pub fn parse_query(raw: &str, now_epoch_secs: u64) -> ParsedQuery {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ParsedQuery {
            branches: Vec::new(),
            raw_terms_lower: Vec::new(),
        };
    }

    let mut raw_terms_lower = Vec::new();
    let mut branches = Vec::new();

    for branch_raw in trimmed.split('|') {
        let b_str = branch_raw.trim();
        if b_str.is_empty() {
            continue;
        }
        let tokens = tokenize_preserving_quotes(b_str);
        if tokens.is_empty() {
            continue;
        }

        let mut positive_literals = Vec::new();
        let mut post_matchers = Vec::new();
        let mut neg_matchers = Vec::new();
        let mut exts = Vec::new();
        let mut kind = KindFilter::Any;
        let mut dm_min_secs = None;
        let mut dm_max_secs = None;
        let mut size_cmp = None;

        for tok in tokens {
            let (negated, body) = if let Some(rest) = tok.strip_prefix('!') {
                (true, rest)
            } else {
                (false, tok.as_str())
            };
            if body.is_empty() {
                continue;
            }
            let lower = body.to_lowercase();

            if !negated {
                if let Some(ext_spec) = lower.strip_prefix("ext:") {
                    for part in ext_spec.split(';') {
                        let e = part.trim().trim_start_matches('.');
                        if !e.is_empty() {
                            exts.push((e.to_string(), hash_ext_bytes(e.as_bytes())));
                        }
                    }
                    continue;
                }
                if let Some(rest) = lower.strip_prefix("folder:") {
                    kind = KindFilter::FolderOnly;
                    if !rest.is_empty() {
                        push_term(
                            &mut raw_terms_lower,
                            &mut positive_literals,
                            &mut post_matchers,
                            &mut exts,
                            rest,
                        );
                    }
                    continue;
                }
                if let Some(rest) = lower.strip_prefix("file:") {
                    kind = KindFilter::FileOnly;
                    if !rest.is_empty() {
                        push_term(
                            &mut raw_terms_lower,
                            &mut positive_literals,
                            &mut post_matchers,
                            &mut exts,
                            rest,
                        );
                    }
                    continue;
                }
                if let Some(dm_spec) = lower.strip_prefix("dm:") {
                    apply_dm_filter(dm_spec, now_epoch_secs, &mut dm_min_secs, &mut dm_max_secs);
                    continue;
                }
                if let Some(sz_spec) = lower.strip_prefix("size:") {
                    if let Some(cmp) = parse_size_cmp(sz_spec) {
                        size_cmp = Some(cmp);
                        continue;
                    }
                }
            }

            if negated {
                let is_glob = lower.contains('*') || lower.contains('?');
                let is_path = lower.contains('\\') || lower.contains('/');
                neg_matchers.push(TextMatcher {
                    pattern: lower.replace('/', "\\"),
                    is_glob,
                    is_path,
                    negated: true,
                });
            } else {
                push_term(
                    &mut raw_terms_lower,
                    &mut positive_literals,
                    &mut post_matchers,
                    &mut exts,
                    &lower,
                );
            }
        }

        // Longest positive literal first gives faster SIMD pruning
        positive_literals.sort_by_key(|a| std::cmp::Reverse(a.len()));

        branches.push(QueryBranch {
            positive_literals,
            post_matchers,
            neg_matchers,
            exts,
            kind,
            dm_min_secs,
            dm_max_secs,
            size_cmp,
        });
    }

    ParsedQuery {
        branches,
        raw_terms_lower,
    }
}

fn push_term(
    raw_terms_lower: &mut Vec<String>,
    positive_literals: &mut Vec<String>,
    post_matchers: &mut Vec<TextMatcher>,
    exts: &mut Vec<(String, u16)>,
    lower: &str,
) {
    let is_glob = lower.contains('*') || lower.contains('?');
    let is_path = lower.contains('\\') || lower.contains('/');

    if is_glob && !is_path {
        // Check pure extension glob like `*.pdf`
        if let Some(ext_part) = lower.strip_prefix("*.") {
            if !ext_part.is_empty()
                && !ext_part.contains('*')
                && !ext_part.contains('?')
                && !ext_part.contains('.')
            {
                exts.push((ext_part.to_string(), hash_ext_bytes(ext_part.as_bytes())));
                return;
            }
        }
    }

    if !is_glob && !is_path {
        raw_terms_lower.push(lower.to_string());
        positive_literals.push(lower.to_string());
    } else {
        let norm = if is_path {
            lower.replace('/', "\\")
        } else {
            lower.to_string()
        };
        if !is_path {
            // Also extract longest literal segment from glob as SIMD prefilter!
            if let Some(longest) = norm
                .split(['*', '?'])
                .filter(|s| !s.is_empty())
                .max_by_key(|s| s.len())
            {
                positive_literals.push(longest.to_string());
            }
        }
        post_matchers.push(TextMatcher {
            pattern: norm,
            is_glob,
            is_path,
            negated: false,
        });
    }
}

fn tokenize_preserving_quotes(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in input.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch.is_whitespace() && !in_quotes {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn apply_dm_filter(
    spec: &str,
    now_secs: u64,
    min_out: &mut Option<u64>,
    max_out: &mut Option<u64>,
) {
    match spec {
        "today" => *min_out = Some(now_secs.saturating_sub(86_400)),
        "yesterday" => {
            *min_out = Some(now_secs.saturating_sub(2 * 86_400));
            *max_out = Some(now_secs.saturating_sub(86_400));
        }
        "week" | "thisweek" => *min_out = Some(now_secs.saturating_sub(7 * 86_400)),
        "lastweek" => {
            *min_out = Some(now_secs.saturating_sub(14 * 86_400));
            *max_out = Some(now_secs.saturating_sub(7 * 86_400));
        }
        "month" | "thismonth" => *min_out = Some(now_secs.saturating_sub(30 * 86_400)),
        "year" | "thisyear" => *min_out = Some(now_secs.saturating_sub(365 * 86_400)),
        _ => {}
    }
}

fn parse_size_cmp(spec: &str) -> Option<SizeCmp> {
    let s = spec.trim();
    if let Some(rest) = s.strip_prefix(">=") {
        parse_byte_size(rest).map(SizeCmp::Ge)
    } else if let Some(rest) = s.strip_prefix("<=") {
        parse_byte_size(rest).map(SizeCmp::Le)
    } else if let Some(rest) = s.strip_prefix('>') {
        parse_byte_size(rest).map(SizeCmp::Gt)
    } else if let Some(rest) = s.strip_prefix('<') {
        parse_byte_size(rest).map(SizeCmp::Lt)
    } else if let Some(rest) = s.strip_prefix('=') {
        parse_byte_size(rest).map(SizeCmp::Eq)
    } else {
        parse_byte_size(s).map(SizeCmp::Ge)
    }
}

fn parse_byte_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let split = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let num: u64 = s[..split].parse().ok()?;
    let unit = s[split..].trim();
    let mul = match unit {
        "" | "b" => 1,
        "k" | "kb" => 1024,
        "m" | "mb" => 1024 * 1024,
        "g" | "gb" => 1024 * 1024 * 1024,
        _ => return None,
    };
    Some(num.saturating_mul(mul))
}

#[inline]
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);

    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

#[derive(Clone, Copy)]
struct Candidate {
    score: i32,
    vol_idx: u16,
    node_idx: u32,
    branch_mask: u32,
    py_char_range: Option<(usize, usize)>,
}

fn insert_top_candidate(top: &mut Vec<Candidate>, cand: Candidate, cap: usize) {
    if top.len() < cap {
        top.push(cand);
        return;
    }
    let mut min_i = 0usize;
    let mut min_s = top[0].score;
    for (i, item) in top.iter().enumerate().skip(1) {
        if item.score < min_s {
            min_s = item.score;
            min_i = i;
        }
    }
    if cand.score > min_s {
        top[min_i] = cand;
    }
}

pub fn search_ntfs_index(
    index: &NtfsIndex,
    raw_query: &str,
    max_results: u32,
    gen_id: u64,
    demote_noise: bool,
    enable_pinyin: bool,
    file_frecency: &HashMap<String, u32>,
) -> Option<EverythingQueryOutcome> {
    let t0 = Instant::now();
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let parsed = parse_query(raw_query, now_secs);
    if parsed.branches.is_empty() {
        return Some(EverythingQueryOutcome {
            status: EverythingAvailability::Ready,
            total_items: 0,
            items: Vec::new(),
            elapsed_ms: 0,
            instance_kind: "Miru NTFS".into(),
            error_detail: None,
        });
    }

    let limit = (max_results as usize).clamp(1, 100);
    let any_lazy = parsed
        .branches
        .iter()
        .any(|b| b.has_lazy_stat_filter() || b.has_path_matcher() || b.has_neg_matchers());
    let candidate_cap = if any_lazy {
        (limit * 20).clamp(400, 2000)
    } else {
        (limit * 4).clamp(120, 400)
    };

    // Compile SIMD finders once per branch
    let branch_finders: Vec<Vec<memmem::Finder<'_>>> = parsed
        .branches
        .iter()
        .map(|b| {
            b.positive_literals
                .iter()
                .map(|lit| memmem::Finder::new(lit.as_bytes()))
                .collect()
        })
        .collect();

    let mut total_hits = 0usize;
    let mut merged: Vec<Candidate> = Vec::with_capacity(candidate_cap);

    for (v_idx, vol) in index.volumes.iter().enumerate() {
        if current_generation() != gen_id {
            return None;
        }

        let chunk_size = 32_768usize;
        let num_nodes = vol.nodes.len();
        let indices: Vec<usize> = (0..num_nodes).step_by(chunk_size).collect();

        let vol_res: Option<Vec<(usize, Vec<Candidate>)>> = indices
            .into_par_iter()
            .map(|start| {
                if current_generation() != gen_id {
                    return None;
                }
                let end = (start + chunk_size).min(num_nodes);
                let mut local_top: Vec<Candidate> = Vec::with_capacity(candidate_cap.min(64));
                let mut local_hits = 0usize;

                for ni in start..end {
                    let node = &vol.nodes[ni];
                    if (node.flags & FLAG_IS_DELETED) != 0 {
                        continue;
                    }
                    let lower_b = &vol.lower_arena[node.lower_offset as usize
                        ..node.lower_offset as usize + node.lower_len as usize];

                    let mut best_branch_score: Option<i32> = None;
                    let mut branch_mask: u32 = 0;

                    for (bi, branch) in parsed.branches.iter().enumerate().take(32) {
                        match branch.kind {
                            KindFilter::FolderOnly if (node.flags & FLAG_IS_DIR) == 0 => continue,
                            KindFilter::FileOnly if (node.flags & FLAG_IS_DIR) != 0 => continue,
                            _ => {}
                        }

                        if !branch.exts.is_empty() {
                            if (node.flags & FLAG_IS_DIR) != 0 || node.ext_hash == 0 {
                                continue;
                            }
                            if !branch.exts.iter().any(|(_, h)| *h == node.ext_hash) {
                                continue;
                            }
                            let lower_s = unsafe { std::str::from_utf8_unchecked(lower_b) };
                            let actual_ext =
                                lower_s.rfind('.').map(|p| &lower_s[p + 1..]).unwrap_or("");
                            if !branch.exts.iter().any(|(e, _)| e == actual_ext) {
                                continue;
                            }
                        }

                        // SIMD substring check across all positive literals
                        let mut lit_ok = true;
                        let mut primary_pos: Option<usize> = None;
                        for (fi, finder) in branch_finders[bi].iter().enumerate() {
                            if let Some(pos) = finder.find(lower_b) {
                                if fi == 0 {
                                    primary_pos = Some(pos);
                                }
                            } else {
                                lit_ok = false;
                                break;
                            }
                        }
                        if !lit_ok {
                            continue;
                        }

                        let lower_s = unsafe { std::str::from_utf8_unchecked(lower_b) };

                        // Filename-only globs
                        let mut fn_ok = true;
                        for m in &branch.post_matchers {
                            if !m.is_path && !glob_matches(&m.pattern, lower_s) {
                                fn_ok = false;
                                break;
                            }
                        }
                        if fn_ok {
                            for m in &branch.neg_matchers {
                                if !m.is_path {
                                    let hit = if m.is_glob {
                                        glob_matches(&m.pattern, lower_s)
                                    } else {
                                        lower_s.contains(&m.pattern)
                                    };
                                    if hit {
                                        fn_ok = false;
                                        break;
                                    }
                                }
                            }
                        }
                        if !fn_ok {
                            continue;
                        }

                        let sc = score_filename_hit(
                            node.flags,
                            lower_s,
                            branch.positive_literals.first().map(|s| s.as_str()),
                            primary_pos,
                            demote_noise,
                        );
                        branch_mask |= 1u32 << bi;
                        best_branch_score = Some(best_branch_score.map_or(sc, |old| old.max(sc)));
                    }

                    if let Some(sc) = best_branch_score {
                        local_hits += 1;
                        insert_top_candidate(
                            &mut local_top,
                            Candidate {
                                score: sc,
                                vol_idx: v_idx as u16,
                                node_idx: ni as u32,
                                branch_mask,
                                py_char_range: None,
                            },
                            candidate_cap.min(128),
                        );
                    }
                }

                Some((local_hits, local_top))
            })
            .collect();

        let vol_parts = vol_res?;
        for (h, loc) in vol_parts {
            total_hits += h;
            for c in loc {
                insert_top_candidate(&mut merged, c, candidate_cap);
            }
        }

        // Fast sparse Chinese pinyin initials scan when eligible
        if enable_pinyin {
            if let Some(py_q) = parsed
                .branches
                .first()
                .filter(|_| parsed.branches.len() == 1)
                .and_then(|b| b.is_simple_pinyin_candidate())
            {
                let finder = memmem::Finder::new(py_q.as_bytes());
                let py_matches: Vec<Candidate> = vol
                    .pinyin_entries
                    .par_iter()
                    .filter_map(|pe| {
                        let node = &vol.nodes[pe.node_idx as usize];
                        if (node.flags & FLAG_IS_DELETED) != 0 {
                            return None;
                        }
                        let slice = &vol.pinyin_arena
                            [pe.offset as usize..pe.offset as usize + pe.len as usize];
                        let pos = finder.find(slice)?;
                        let mut score = if pos == 0 { 115 } else { 55 };
                        score -= (pe.len as i32).min(48) / 2;
                        if (node.flags & FLAG_IN_USER_AREA) != 0 {
                            score += 65;
                        }
                        if demote_noise && (node.flags & FLAG_IS_NOISE) != 0 {
                            score -= 190;
                        }
                        if (node.flags & FLAG_IS_DIR) != 0 {
                            score += 12;
                        }
                        Some(Candidate {
                            score,
                            vol_idx: v_idx as u16,
                            node_idx: pe.node_idx,
                            branch_mask: 1,
                            py_char_range: Some((pos, pos + py_q.len())),
                        })
                    })
                    .collect();

                for c in py_matches {
                    total_hits += 1;
                    insert_top_candidate(&mut merged, c, candidate_cap);
                }
            }
        }
    }

    if current_generation() != gen_id {
        return None;
    }

    // Dedupe same (vol_idx, node_idx) favoring higher score (literal match beats pinyin)
    merged.sort_unstable_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.vol_idx.cmp(&b.vol_idx))
            .then_with(|| a.node_idx.cmp(&b.node_idx))
    });
    let mut seen: HashSet<(u16, u32)> = HashSet::with_capacity(merged.len());
    merged.retain(|c| seen.insert((c.vol_idx, c.node_idx)));

    let mut items = Vec::with_capacity(limit);
    let mut stat_budget = 600usize;

    for cand in merged {
        if current_generation() != gen_id {
            return None;
        }
        let vol = &index.volumes[cand.vol_idx as usize];
        let node = &vol.nodes[cand.node_idx as usize];
        let Some((dir_path, full_path)) = vol.resolve_path(cand.node_idx) else {
            continue;
        };

        let full_lower = full_path.to_lowercase();

        let mut size_opt: Option<u64> = None;
        let mut mtime_opt: Option<i64> = None;

        if any_lazy {
            let name_lower = vol.node_lower_str(cand.node_idx);
            let mut text_mask = 0u32;
            for (bi, b) in parsed.branches.iter().enumerate().take(32) {
                if (cand.branch_mask & (1u32 << bi)) != 0
                    && branch_matches_path_and_neg(b, &full_lower, name_lower)
                {
                    text_mask |= 1u32 << bi;
                }
            }
            if text_mask == 0 {
                continue;
            }

            let need_stat = parsed
                .branches
                .iter()
                .enumerate()
                .take(32)
                .any(|(bi, b)| (text_mask & (1u32 << bi)) != 0 && b.has_lazy_stat_filter());
            if need_stat {
                if stat_budget == 0 {
                    break;
                }
                stat_budget -= 1;
                if let Ok(md) = fs::metadata(&full_path) {
                    if !md.is_dir() {
                        size_opt = Some(md.len());
                    }
                    mtime_opt = md.modified().ok().and_then(|st| {
                        st.duration_since(UNIX_EPOCH)
                            .ok()
                            .map(|d| d.as_millis() as i64)
                    });
                }

                let ok_stat = parsed.branches.iter().enumerate().take(32).any(|(bi, b)| {
                    (text_mask & (1u32 << bi)) != 0 && branch_matches_stat(b, size_opt, mtime_opt)
                });
                if !ok_stat {
                    continue;
                }
            } else if let Ok(md) = fs::metadata(&full_path) {
                if !md.is_dir() {
                    size_opt = Some(md.len());
                }
                mtime_opt = md.modified().ok().and_then(|st| {
                    st.duration_since(UNIX_EPOCH)
                        .ok()
                        .map(|d| d.as_millis() as i64)
                });
            }
        } else if let Ok(md) = fs::metadata(&full_path) {
            if !md.is_dir() {
                size_opt = Some(md.len());
            }
            mtime_opt = md.modified().ok().and_then(|st| {
                st.duration_since(UNIX_EPOCH)
                    .ok()
                    .map(|d| d.as_millis() as i64)
            });
        }

        let name = vol.node_name(cand.node_idx).to_string();
        let is_dir = (node.flags & FLAG_IS_DIR) != 0;
        let ext = if is_dir {
            String::new()
        } else {
            name.rfind('.')
                .map(|p| name[p + 1..].to_ascii_lowercase())
                .unwrap_or_default()
        };
        let icon_key = resolve_file_icon_key(&ext, &full_path, is_dir);
        let match_ranges = if let Some(r) = cand.py_char_range {
            vec![r]
        } else {
            Vec::new()
        };

        let frec_bonus = file_frecency.get(&full_lower).copied().unwrap_or(0) as i32;
        items.push((
            cand.score + (frec_bonus * 28).min(140),
            FileSearchItem {
                name,
                path: dir_path,
                full_path,
                ext,
                size: size_opt,
                modified_ms: mtime_opt,
                is_dir,
                icon_key,
                match_ranges,
            },
        ));
        if items.len() >= limit {
            break;
        }
    }

    items.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
    let final_items: Vec<FileSearchItem> = items.into_iter().map(|(_, it)| it).collect();

    Some(EverythingQueryOutcome {
        status: EverythingAvailability::Ready,
        total_items: total_hits.min(u32::MAX as usize) as u32,
        items: final_items,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        instance_kind: "Miru NTFS".into(),
        error_detail: None,
    })
}

fn branch_matches_path_and_neg(branch: &QueryBranch, full_lower: &str, name_lower: &str) -> bool {
    for m in &branch.post_matchers {
        let target = if m.is_path { full_lower } else { name_lower };
        let matched = if m.is_glob {
            glob_matches(&m.pattern, target)
        } else {
            target.contains(&m.pattern)
        };
        if !matched {
            return false;
        }
    }
    for m in &branch.neg_matchers {
        let matched = if m.is_glob {
            glob_matches(&m.pattern, full_lower) || glob_matches(&m.pattern, name_lower)
        } else {
            full_lower.contains(&m.pattern)
        };
        if matched {
            return false;
        }
    }
    true
}

fn branch_matches_stat(
    branch: &QueryBranch,
    size_opt: Option<u64>,
    mtime_ms_opt: Option<i64>,
) -> bool {
    if let Some(cmp) = branch.size_cmp {
        let Some(sz) = size_opt else {
            return false;
        };
        if !cmp.matches(sz) {
            return false;
        }
    }
    if branch.dm_min_secs.is_some() || branch.dm_max_secs.is_some() {
        let Some(ms) = mtime_ms_opt else {
            return false;
        };
        let secs = (ms.max(0) as u64) / 1000;
        if let Some(min_s) = branch.dm_min_secs {
            if secs < min_s {
                return false;
            }
        }
        if let Some(max_s) = branch.dm_max_secs {
            if secs > max_s {
                return false;
            }
        }
    }
    true
}

#[inline]
fn score_filename_hit(
    flags: u16,
    name_lower: &str,
    primary_lit: Option<&str>,
    lit_pos: Option<usize>,
    demote_noise: bool,
) -> i32 {
    let mut score = 60i32;

    if let (Some(lit), Some(pos)) = (primary_lit, lit_pos) {
        let stem = name_lower
            .rfind('.')
            .map(|p| &name_lower[..p])
            .unwrap_or(name_lower);
        if stem == lit || name_lower == lit {
            score += 220;
        } else if pos == 0 {
            score += 130;
        } else if name_lower.as_bytes()[pos - 1].is_ascii_punctuation()
            || name_lower.as_bytes()[pos - 1] == b' '
        {
            score += 75;
        } else {
            score += 25;
        }
    }

    if (flags & FLAG_IN_USER_AREA) != 0 {
        score += 70;
    }
    if demote_noise && (flags & FLAG_IS_NOISE) != 0 {
        score -= 190;
    }
    if (flags & FLAG_IS_DIR) != 0 {
        score += 12;
    }

    score -= (name_lower.len() as i32).min(64) / 2;
    score
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesearch::arena::VolumeIndex;
    use crate::ntfs_service::protocol::RawRecord;

    fn sample_index() -> NtfsIndex {
        let raw = vec![
            RawRecord {
                frn: 100,
                parent_frn: 5,
                attrs: 0x10,
                name: "Desktop".into(),
            },
            RawRecord {
                frn: 101,
                parent_frn: 100,
                attrs: 0x20,
                name: "挑战杯计划书.docx".into(),
            },
            RawRecord {
                frn: 102,
                parent_frn: 100,
                attrs: 0x20,
                name: "挑战杯预算表.pdf".into(),
            },
            RawRecord {
                frn: 103,
                parent_frn: 5,
                attrs: 0x10,
                name: "node_modules".into(),
            },
            RawRecord {
                frn: 104,
                parent_frn: 103,
                attrs: 0x20,
                name: "挑战杯.pdf".into(),
            },
        ];
        let vol = VolumeIndex::build_from_raw('D', 1, 1, 5, raw);
        NtfsIndex {
            volumes: vec![vol],
            total_active: 5,
            dirty: false,
            built_epoch_ms: 0,
        }
    }

    #[test]
    fn everything_syntax_ext_exclusion_or_and_pinyin_ranking() {
        let idx = sample_index();
        let gen = crate::everything::next_generation();
        let frec = HashMap::new();

        // 1. Pinyin initials search + noise demotion + highlight range
        let py = search_ntfs_index(&idx, "tzb", 10, gen, true, true, &frec).unwrap();
        assert_eq!(py.items.len(), 3);
        // Desktop items must rank BEFORE node_modules item despite longer filenames!
        assert!(py.items[0].full_path.starts_with(r"D:\Desktop\"));
        assert!(py.items[1].full_path.starts_with(r"D:\Desktop\"));
        assert!(py.items[2].full_path.contains("node_modules"));
        assert_eq!(py.items[0].match_ranges, vec![(0, 3)]);

        // 2. Wildcard ext + exclusion
        let pdf =
            search_ntfs_index(&idx, "*.pdf !node_modules", 10, gen, true, true, &frec).unwrap();
        assert_eq!(pdf.items.len(), 1);
        assert_eq!(pdf.items[0].name, "挑战杯预算表.pdf");

        // 3. OR + ext: filter
        let or_q =
            search_ntfs_index(&idx, "ext:docx | folder:", 10, gen, true, true, &frec).unwrap();
        assert_eq!(or_q.items.len(), 3); // 1 docx + 2 dirs
    }
}
