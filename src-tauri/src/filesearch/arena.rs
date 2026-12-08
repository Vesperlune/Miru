use crate::ntfs_service::protocol::{DeltaRecord, RawRecord};
use pinyin::ToPinyin;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

pub const INVALID_NODE: u32 = u32::MAX;
pub const ROOT_PARENT: u32 = u32::MAX - 1;

pub const FLAG_IS_DIR: u16 = 1 << 0;
pub const FLAG_IS_HIDDEN: u16 = 1 << 1;
pub const FLAG_IS_SYSTEM: u16 = 1 << 2;
pub const FLAG_IS_DELETED: u16 = 1 << 3;
pub const FLAG_IS_NOISE: u16 = 1 << 4;
pub const FLAG_IN_USER_AREA: u16 = 1 << 5;

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;

const USN_REASON_FILE_CREATE: u32 = 0x0000_0100;
const USN_REASON_FILE_DELETE: u32 = 0x0000_0200;
const USN_REASON_RENAME_NEW_NAME: u32 = 0x0000_2000;

const MFT_DENSE_CAP: usize = 4_194_304;
const SNAPSHOT_MAGIC: &[u8; 8] = b"SLNTFS01";

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileNode {
    pub name_offset: u32,
    pub lower_offset: u32,
    pub name_len: u16,
    pub lower_len: u16,
    pub parent_node: u32,
    pub flags: u16,
    pub ext_hash: u16,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinyinEntry {
    pub node_idx: u32,
    pub offset: u32,
    pub len: u16,
    pub _pad: u16,
}

pub struct VolumeIndex {
    pub drive_letter: char,
    pub journal_id: u64,
    pub next_usn: i64,
    pub root_frn: u64,
    pub name_arena: Vec<u8>,
    pub lower_arena: Vec<u8>,
    pub nodes: Vec<FileNode>,
    pub mft_to_node: Vec<u32>,
    pub mft_overflow: HashMap<u64, u32>,
    pub free_list: Vec<u32>,
    pub pinyin_arena: Vec<u8>,
    pub pinyin_entries: Vec<PinyinEntry>,
}

pub struct NtfsIndex {
    pub volumes: Vec<VolumeIndex>,
    pub total_active: usize,
    pub dirty: bool,
    pub built_epoch_ms: u64,
}

impl NtfsIndex {
    pub fn recompute_total_active(&mut self) {
        self.total_active = self.volumes.iter().map(|v| v.active_count()).sum();
    }

    pub fn estimated_bytes(&self) -> usize {
        self.volumes.iter().map(|v| v.estimated_bytes()).sum()
    }
}

#[inline]
pub fn mft_slot(frn: u64) -> u64 {
    frn & 0x0000_FFFF_FFFF_FFFF
}

/// Fast 16-bit FNV-1a fingerprint of lowercase file extension (excluding dot), 0 when no extension.
#[inline]
pub fn ext_hash_of_lower(lower_name: &str) -> u16 {
    let Some(dot_pos) = lower_name.rfind('.') else {
        return 0;
    };
    let ext = &lower_name[dot_pos + 1..];
    if ext.is_empty() || ext.len() > 16 || ext.contains('/') || ext.contains('\\') {
        return 0;
    }
    hash_ext_bytes(ext.as_bytes())
}

#[inline]
pub fn hash_ext_bytes(ext_lower: &[u8]) -> u16 {
    if ext_lower.is_empty() {
        return 0;
    }
    let mut h: u32 = 0x811c_9dc5;
    for &b in ext_lower {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    let folded = ((h >> 16) ^ h) as u16;
    if folded == 0 {
        1
    } else {
        folded
    }
}

#[inline]
fn has_hanzi(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF))
}

/// Generates exact 1-byte-per-char pinyin initials for a UTF-8 filename containing CJK Hanzi.
/// Byte offset in returned Vec equals char offset in `name`, allowing zero-DP range highlights!
pub fn compile_char_aligned_pinyin_initials(name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.chars().count());
    for ch in name.chars() {
        if ch.is_ascii() {
            out.push(ch.to_ascii_lowercase() as u8);
        } else if let Some(py) = ch.to_pinyin() {
            let b = py.plain().as_bytes().first().copied().unwrap_or(b' ');
            out.push(b);
        } else {
            out.push(b' ');
        }
    }
    out
}

#[inline]
fn attrs_to_flags(attrs: u32) -> u16 {
    let mut flags = 0u16;
    if (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 {
        flags |= FLAG_IS_DIR;
    }
    if (attrs & FILE_ATTRIBUTE_HIDDEN) != 0 {
        flags |= FLAG_IS_HIDDEN;
    }
    if (attrs & FILE_ATTRIBUTE_SYSTEM) != 0 {
        flags |= FLAG_IS_SYSTEM;
    }
    flags
}

#[inline]
fn is_noise_dir_name(lower_name: &str) -> bool {
    matches!(
        lower_name,
        "winsxs"
            | "node_modules"
            | ".git"
            | "$recycle.bin"
            | "system volume information"
            | "temp"
            | "tmp"
            | "package cache"
            | "servicing"
            | "assembly"
            | "prefetch"
            | "code cache"
            | "gpucache"
            | "shadercache"
            | "crashdumps"
            | "caches"
            | "installer"
            | "windowsapps"
            | "recovery"
            | "perflogs"
            | "inetcache"
    )
}

#[inline]
fn is_user_area_dir_name(lower_name: &str) -> bool {
    matches!(
        lower_name,
        "desktop" | "documents" | "downloads" | "桌面" | "文档" | "下载"
    )
}

impl VolumeIndex {
    pub fn build_from_raw(
        drive_letter: char,
        journal_id: u64,
        next_usn: i64,
        root_frn: u64,
        records: Vec<RawRecord>,
    ) -> Self {
        let count = records.len();
        let mut name_arena = Vec::with_capacity(count * 24);
        let mut lower_arena = Vec::with_capacity(count * 24);
        let mut nodes = Vec::with_capacity(count);
        let mut parent_mfts = Vec::with_capacity(count);
        let mut pinyin_arena = Vec::with_capacity((count / 12) * 12);
        let mut pinyin_entries = Vec::with_capacity(count / 12);

        let mut max_dense_slot = mft_slot(root_frn).min((MFT_DENSE_CAP - 1) as u64) as usize;
        for rec in &records {
            let slot = mft_slot(rec.frn);
            if slot < MFT_DENSE_CAP as u64 && (slot as usize) > max_dense_slot {
                max_dense_slot = slot as usize;
            }
        }
        let mut mft_to_node = vec![INVALID_NODE; max_dense_slot + 1];
        let mut mft_overflow = HashMap::new();

        // Pass 1: allocate names, nodes, dense MFT table, and sparse CJK pinyin
        for rec in records {
            if rec.name.is_empty() || rec.name.len() > u16::MAX as usize {
                continue;
            }
            let slot = mft_slot(rec.frn);
            if rec.frn == root_frn {
                continue;
            }
            // If duplicate hardlink slot exists, keep first canonical entry
            let existing = if slot < mft_to_node.len() as u64 {
                mft_to_node[slot as usize]
            } else {
                mft_overflow.get(&slot).copied().unwrap_or(INVALID_NODE)
            };
            if existing != INVALID_NODE {
                continue;
            }

            let name_off = name_arena.len() as u32;
            name_arena.extend_from_slice(rec.name.as_bytes());
            let name_len = rec.name.len() as u16;

            let lower = rec.name.to_lowercase();
            let lower_bytes = lower.as_bytes();
            if lower_bytes.len() > u16::MAX as usize {
                name_arena.truncate(name_off as usize);
                continue;
            }
            let lower_off = lower_arena.len() as u32;
            lower_arena.extend_from_slice(lower_bytes);
            let lower_len = lower_bytes.len() as u16;

            let mut flags = attrs_to_flags(rec.attrs);
            if (flags & FLAG_IS_DIR) != 0 {
                if is_noise_dir_name(&lower) {
                    flags |= FLAG_IS_NOISE;
                } else if is_user_area_dir_name(&lower) {
                    flags |= FLAG_IN_USER_AREA;
                }
            }
            let ext_hash = if (flags & FLAG_IS_DIR) == 0 {
                ext_hash_of_lower(&lower)
            } else {
                0
            };

            let node_idx = nodes.len() as u32;
            nodes.push(FileNode {
                name_offset: name_off,
                lower_offset: lower_off,
                name_len,
                lower_len,
                parent_node: INVALID_NODE,
                flags,
                ext_hash,
            });
            parent_mfts.push(mft_slot(rec.parent_frn));

            if slot < mft_to_node.len() as u64 {
                mft_to_node[slot as usize] = node_idx;
            } else {
                mft_overflow.insert(slot, node_idx);
            }

            if has_hanzi(&rec.name) {
                let py = compile_char_aligned_pinyin_initials(&rec.name);
                if py.len() <= u16::MAX as usize {
                    let py_off = pinyin_arena.len() as u32;
                    pinyin_arena.extend_from_slice(&py);
                    pinyin_entries.push(PinyinEntry {
                        node_idx,
                        offset: py_off,
                        len: py.len() as u16,
                        _pad: 0,
                    });
                }
            }
        }

        let root_slot = mft_slot(root_frn);

        // Pass 2a: resolve parent_node indices
        for idx in 0..nodes.len() {
            let p_slot = parent_mfts[idx];
            if p_slot == root_slot {
                nodes[idx].parent_node = ROOT_PARENT;
            } else if p_slot < mft_to_node.len() as u64 {
                nodes[idx].parent_node = mft_to_node[p_slot as usize];
            } else {
                nodes[idx].parent_node = mft_overflow.get(&p_slot).copied().unwrap_or(INVALID_NODE);
            }
        }

        // Pass 2b: propagate FLAG_IS_NOISE and FLAG_IN_USER_AREA down ancestor chains iteratively
        let mut visit_state = vec![0u8; nodes.len()];
        let mut stack: Vec<u32> = Vec::with_capacity(32);
        for start in 0..nodes.len() {
            if visit_state[start] == 2 {
                continue;
            }
            stack.clear();
            let mut cur = start as u32;
            while (cur as usize) < nodes.len() {
                let ci = cur as usize;
                if visit_state[ci] != 0 {
                    break;
                }
                visit_state[ci] = 1;
                stack.push(cur);
                let p = nodes[ci].parent_node;
                if p == ROOT_PARENT || p == INVALID_NODE {
                    break;
                }
                cur = p;
            }

            while let Some(nid) = stack.pop() {
                let ni = nid as usize;
                let p = nodes[ni].parent_node;
                if (p as usize) < nodes.len() {
                    let p_flags = nodes[p as usize].flags;
                    if (p_flags & FLAG_IS_NOISE) != 0 {
                        nodes[ni].flags |= FLAG_IS_NOISE;
                        nodes[ni].flags &= !FLAG_IN_USER_AREA;
                    } else if (p_flags & FLAG_IN_USER_AREA) != 0
                        && (nodes[ni].flags & FLAG_IS_NOISE) == 0
                    {
                        nodes[ni].flags |= FLAG_IN_USER_AREA;
                    }
                }
                if (nodes[ni].flags & (FLAG_IS_HIDDEN | FLAG_IS_SYSTEM)) != 0 {
                    nodes[ni].flags |= FLAG_IS_NOISE;
                }
                visit_state[ni] = 2;
            }
        }

        Self {
            drive_letter: drive_letter.to_ascii_uppercase(),
            journal_id,
            next_usn,
            root_frn,
            name_arena,
            lower_arena,
            nodes,
            mft_to_node,
            mft_overflow,
            free_list: Vec::new(),
            pinyin_arena,
            pinyin_entries,
        }
    }

    pub fn active_count(&self) -> usize {
        self.nodes
            .iter()
            .filter(|n| (n.flags & FLAG_IS_DELETED) == 0)
            .count()
    }

    pub fn estimated_bytes(&self) -> usize {
        self.name_arena.capacity()
            + self.lower_arena.capacity()
            + self.nodes.capacity() * std::mem::size_of::<FileNode>()
            + self.mft_to_node.capacity() * std::mem::size_of::<u32>()
            + self.mft_overflow.len() * 24
            + self.free_list.capacity() * std::mem::size_of::<u32>()
            + self.pinyin_arena.capacity()
            + self.pinyin_entries.capacity() * std::mem::size_of::<PinyinEntry>()
    }

    #[inline]
    pub fn node_name(&self, node_idx: u32) -> &str {
        let n = &self.nodes[node_idx as usize];
        let start = n.name_offset as usize;
        let end = start + n.name_len as usize;
        unsafe { std::str::from_utf8_unchecked(&self.name_arena[start..end]) }
    }

    #[inline]
    pub fn node_lower_bytes(&self, node_idx: u32) -> &[u8] {
        let n = &self.nodes[node_idx as usize];
        let start = n.lower_offset as usize;
        let end = start + n.lower_len as usize;
        &self.lower_arena[start..end]
    }

    #[inline]
    pub fn node_lower_str(&self, node_idx: u32) -> &str {
        unsafe { std::str::from_utf8_unchecked(self.node_lower_bytes(node_idx)) }
    }

    #[inline]
    fn lookup_mft(&self, slot: u64) -> u32 {
        if slot < self.mft_to_node.len() as u64 {
            self.mft_to_node[slot as usize]
        } else {
            self.mft_overflow
                .get(&slot)
                .copied()
                .unwrap_or(INVALID_NODE)
        }
    }

    fn set_mft(&mut self, slot: u64, node_idx: u32) {
        if slot < MFT_DENSE_CAP as u64 {
            let idx = slot as usize;
            if idx >= self.mft_to_node.len() {
                self.mft_to_node.resize(idx + 1, INVALID_NODE);
            }
            self.mft_to_node[idx] = node_idx;
        } else if node_idx == INVALID_NODE {
            self.mft_overflow.remove(&slot);
        } else {
            self.mft_overflow.insert(slot, node_idx);
        }
    }

    /// Reconstructs `(parent_dir, full_path)` lazily for a single node.
    pub fn resolve_path(&self, node_idx: u32) -> Option<(String, String)> {
        if (node_idx as usize) >= self.nodes.len() {
            return None;
        }
        let n = &self.nodes[node_idx as usize];
        if (n.flags & FLAG_IS_DELETED) != 0 {
            return None;
        }

        let mut parts: [&str; 64] = [""; 64];
        let mut count = 0usize;
        let mut cur = n.parent_node;

        while cur != ROOT_PARENT {
            if cur == INVALID_NODE || (cur as usize) >= self.nodes.len() || count >= 64 {
                return None;
            }
            let pn = &self.nodes[cur as usize];
            if (pn.flags & FLAG_IS_DELETED) != 0 {
                return None;
            }
            parts[count] = self.node_name(cur);
            count += 1;
            cur = pn.parent_node;
        }

        let file_name = self.node_name(node_idx);
        let dir_cap = 3 + parts[..count].iter().map(|s| s.len() + 1).sum::<usize>();
        let mut dir = String::with_capacity(dir_cap);
        dir.push(self.drive_letter);
        dir.push(':');
        if count == 0 {
            dir.push('\\');
            let mut full = String::with_capacity(dir.len() + file_name.len());
            full.push_str(&dir);
            full.push_str(file_name);
            return Some((dir, full));
        }

        for part in parts[..count].iter().rev() {
            dir.push('\\');
            dir.push_str(part);
        }
        let mut full = String::with_capacity(dir.len() + 1 + file_name.len());
        full.push_str(&dir);
        full.push('\\');
        full.push_str(file_name);
        Some((dir, full))
    }

    pub fn apply_deltas(&mut self, next_usn: i64, deltas: Vec<DeltaRecord>) -> usize {
        self.next_usn = next_usn;
        let root_slot = mft_slot(self.root_frn);
        let mut applied = 0usize;

        for d in deltas {
            let slot = mft_slot(d.frn);
            if slot == root_slot || d.name.is_empty() {
                continue;
            }

            if (d.reason & USN_REASON_FILE_DELETE) != 0 {
                let nid = self.lookup_mft(slot);
                if nid != INVALID_NODE && (nid as usize) < self.nodes.len() {
                    if (self.nodes[nid as usize].flags & FLAG_IS_DELETED) == 0 {
                        self.nodes[nid as usize].flags |= FLAG_IS_DELETED;
                        self.free_list.push(nid);
                    }
                    self.set_mft(slot, INVALID_NODE);
                    applied += 1;
                }
                continue;
            }

            if (d.reason & (USN_REASON_FILE_CREATE | USN_REASON_RENAME_NEW_NAME)) == 0 {
                continue;
            }

            let p_slot = mft_slot(d.parent_frn);
            let parent_node = if p_slot == root_slot {
                ROOT_PARENT
            } else {
                self.lookup_mft(p_slot)
            };

            let name_off = self.name_arena.len() as u32;
            self.name_arena.extend_from_slice(d.name.as_bytes());
            let name_len = d.name.len().min(u16::MAX as usize) as u16;

            let lower = d.name.to_lowercase();
            let lb = lower.as_bytes();
            let lower_off = self.lower_arena.len() as u32;
            self.lower_arena.extend_from_slice(lb);
            let lower_len = lb.len().min(u16::MAX as usize) as u16;

            let mut flags = attrs_to_flags(d.attrs);
            if (flags & FLAG_IS_DIR) != 0 {
                if is_noise_dir_name(&lower) {
                    flags |= FLAG_IS_NOISE;
                } else if is_user_area_dir_name(&lower) {
                    flags |= FLAG_IN_USER_AREA;
                }
            }
            if (parent_node as usize) < self.nodes.len() {
                let pf = self.nodes[parent_node as usize].flags;
                if (pf & FLAG_IS_NOISE) != 0 {
                    flags |= FLAG_IS_NOISE;
                    flags &= !FLAG_IN_USER_AREA;
                } else if (pf & FLAG_IN_USER_AREA) != 0 && (flags & FLAG_IS_NOISE) == 0 {
                    flags |= FLAG_IN_USER_AREA;
                }
            }
            if (flags & (FLAG_IS_HIDDEN | FLAG_IS_SYSTEM)) != 0 {
                flags |= FLAG_IS_NOISE;
            }

            let ext_hash = if (flags & FLAG_IS_DIR) == 0 {
                ext_hash_of_lower(&lower)
            } else {
                0
            };

            let node = FileNode {
                name_offset: name_off,
                lower_offset: lower_off,
                name_len,
                lower_len,
                parent_node,
                flags,
                ext_hash,
            };

            let existing = self.lookup_mft(slot);
            let target_idx = if existing != INVALID_NODE && (existing as usize) < self.nodes.len() {
                self.nodes[existing as usize] = node;
                existing
            } else if let Some(reused) = self.free_list.pop() {
                self.nodes[reused as usize] = node;
                self.set_mft(slot, reused);
                reused
            } else {
                let idx = self.nodes.len() as u32;
                self.nodes.push(node);
                self.set_mft(slot, idx);
                idx
            };

            if has_hanzi(&d.name) {
                let py = compile_char_aligned_pinyin_initials(&d.name);
                if py.len() <= u16::MAX as usize {
                    let py_off = self.pinyin_arena.len() as u32;
                    self.pinyin_arena.extend_from_slice(&py);
                    self.pinyin_entries.push(PinyinEntry {
                        node_idx: target_idx,
                        offset: py_off,
                        len: py.len() as u16,
                        _pad: 0,
                    });
                }
            }

            applied += 1;
        }

        applied
    }

    fn write_to(&self, w: &mut dyn Write) -> std::io::Result<()> {
        w.write_all(&[self.drive_letter as u8])?;
        w.write_all(&self.journal_id.to_le_bytes())?;
        w.write_all(&self.next_usn.to_le_bytes())?;
        w.write_all(&self.root_frn.to_le_bytes())?;

        write_bytes_blob(w, &self.name_arena)?;
        write_bytes_blob(w, &self.lower_arena)?;

        w.write_all(&(self.nodes.len() as u64).to_le_bytes())?;
        let mut chunk = Vec::with_capacity(64 * 1024);
        for n in &self.nodes {
            chunk.extend_from_slice(&n.name_offset.to_le_bytes());
            chunk.extend_from_slice(&n.lower_offset.to_le_bytes());
            chunk.extend_from_slice(&n.name_len.to_le_bytes());
            chunk.extend_from_slice(&n.lower_len.to_le_bytes());
            chunk.extend_from_slice(&n.parent_node.to_le_bytes());
            chunk.extend_from_slice(&n.flags.to_le_bytes());
            chunk.extend_from_slice(&n.ext_hash.to_le_bytes());
            if chunk.len() >= 64 * 1000 {
                w.write_all(&chunk)?;
                chunk.clear();
            }
        }
        if !chunk.is_empty() {
            w.write_all(&chunk)?;
            chunk.clear();
        }

        w.write_all(&(self.mft_to_node.len() as u64).to_le_bytes())?;
        for &v in &self.mft_to_node {
            chunk.extend_from_slice(&v.to_le_bytes());
            if chunk.len() >= 64 * 1024 {
                w.write_all(&chunk)?;
                chunk.clear();
            }
        }
        if !chunk.is_empty() {
            w.write_all(&chunk)?;
            chunk.clear();
        }

        w.write_all(&(self.mft_overflow.len() as u32).to_le_bytes())?;
        for (&k, &v) in &self.mft_overflow {
            w.write_all(&k.to_le_bytes())?;
            w.write_all(&v.to_le_bytes())?;
        }

        w.write_all(&(self.free_list.len() as u32).to_le_bytes())?;
        for &idx in &self.free_list {
            w.write_all(&idx.to_le_bytes())?;
        }

        write_bytes_blob(w, &self.pinyin_arena)?;
        w.write_all(&(self.pinyin_entries.len() as u64).to_le_bytes())?;
        for pe in &self.pinyin_entries {
            chunk.extend_from_slice(&pe.node_idx.to_le_bytes());
            chunk.extend_from_slice(&pe.offset.to_le_bytes());
            chunk.extend_from_slice(&pe.len.to_le_bytes());
            if chunk.len() >= 64 * 1000 {
                w.write_all(&chunk)?;
                chunk.clear();
            }
        }
        if !chunk.is_empty() {
            w.write_all(&chunk)?;
        }

        Ok(())
    }

    fn read_from(r: &mut dyn Read) -> Result<Self, String> {
        let drive_b = read_u8_io(r)?;
        let journal_id = read_u64_io(r)?;
        let next_usn = read_i64_io(r)?;
        let root_frn = read_u64_io(r)?;

        let name_arena = read_bytes_blob(r)?;
        let lower_arena = read_bytes_blob(r)?;

        let node_cnt = read_u64_io(r)? as usize;
        if node_cnt > 50_000_000 {
            return Err("异常节点数量".to_string());
        }
        let mut node_bytes = vec![0u8; node_cnt * 20];
        r.read_exact(&mut node_bytes)
            .map_err(|e| format!("读取节点表失败: {e}"))?;
        let mut nodes = Vec::with_capacity(node_cnt);
        for chunk in node_bytes.as_chunks::<20>().0 {
            nodes.push(FileNode {
                name_offset: u32::from_le_bytes(chunk[0..4].try_into().unwrap()),
                lower_offset: u32::from_le_bytes(chunk[4..8].try_into().unwrap()),
                name_len: u16::from_le_bytes(chunk[8..10].try_into().unwrap()),
                lower_len: u16::from_le_bytes(chunk[10..12].try_into().unwrap()),
                parent_node: u32::from_le_bytes(chunk[12..16].try_into().unwrap()),
                flags: u16::from_le_bytes(chunk[16..18].try_into().unwrap()),
                ext_hash: u16::from_le_bytes(chunk[18..20].try_into().unwrap()),
            });
        }

        let mft_cnt = read_u64_io(r)? as usize;
        if mft_cnt > MFT_DENSE_CAP {
            return Err("异常 MFT 映射长度".to_string());
        }
        let mut mft_bytes = vec![0u8; mft_cnt * 4];
        r.read_exact(&mut mft_bytes)
            .map_err(|e| format!("读取 MFT 表失败: {e}"))?;
        let mut mft_to_node = Vec::with_capacity(mft_cnt);
        for chunk in mft_bytes.as_chunks::<4>().0 {
            mft_to_node.push(u32::from_le_bytes(*chunk));
        }

        let ov_cnt = read_u32_io(r)? as usize;
        let mut mft_overflow = HashMap::with_capacity(ov_cnt);
        for _ in 0..ov_cnt {
            let k = read_u64_io(r)?;
            let v = read_u32_io(r)?;
            mft_overflow.insert(k, v);
        }

        let free_cnt = read_u32_io(r)? as usize;
        let mut free_list = Vec::with_capacity(free_cnt);
        for _ in 0..free_cnt {
            free_list.push(read_u32_io(r)?);
        }

        let pinyin_arena = read_bytes_blob(r)?;
        let py_cnt = read_u64_io(r)? as usize;
        let mut py_bytes = vec![0u8; py_cnt * 10];
        r.read_exact(&mut py_bytes)
            .map_err(|e| format!("读取拼音索引失败: {e}"))?;
        let mut pinyin_entries = Vec::with_capacity(py_cnt);
        for chunk in py_bytes.as_chunks::<10>().0 {
            pinyin_entries.push(PinyinEntry {
                node_idx: u32::from_le_bytes(chunk[0..4].try_into().unwrap()),
                offset: u32::from_le_bytes(chunk[4..8].try_into().unwrap()),
                len: u16::from_le_bytes(chunk[8..10].try_into().unwrap()),
                _pad: 0,
            });
        }

        Ok(Self {
            drive_letter: (drive_b as char).to_ascii_uppercase(),
            journal_id,
            next_usn,
            root_frn,
            name_arena,
            lower_arena,
            nodes,
            mft_to_node,
            mft_overflow,
            free_list,
            pinyin_arena,
            pinyin_entries,
        })
    }
}

fn write_bytes_blob(w: &mut dyn Write, blob: &[u8]) -> std::io::Result<()> {
    w.write_all(&(blob.len() as u64).to_le_bytes())?;
    w.write_all(blob)
}

fn read_bytes_blob(r: &mut dyn Read) -> Result<Vec<u8>, String> {
    let len = read_u64_io(r)? as usize;
    if len > 512 * 1024 * 1024 {
        return Err(format!("异常快照字节块长度: {len}"));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)
        .map_err(|e| format!("读取快照字节块失败: {e}"))?;
    Ok(buf)
}

fn read_u8_io(r: &mut dyn Read) -> Result<u8, String> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(b[0])
}
fn read_u32_io(r: &mut dyn Read) -> Result<u32, String> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u32::from_le_bytes(b))
}
fn read_u64_io(r: &mut dyn Read) -> Result<u64, String> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u64::from_le_bytes(b))
}
fn read_i64_io(r: &mut dyn Read) -> Result<i64, String> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(i64::from_le_bytes(b))
}

pub fn save_snapshot(path: &Path, idx: &NtfsIndex) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建快照目录失败: {e}"))?;
    }
    let tmp = path.with_extension("bin.tmp");
    {
        let file = File::create(&tmp).map_err(|e| format!("创建临时快照失败: {e}"))?;
        let mut w = BufWriter::with_capacity(256 * 1024, file);
        w.write_all(SNAPSHOT_MAGIC).map_err(|e| e.to_string())?;
        w.write_all(&(idx.volumes.len() as u32).to_le_bytes())
            .map_err(|e| e.to_string())?;
        w.write_all(&idx.built_epoch_ms.to_le_bytes())
            .map_err(|e| e.to_string())?;
        for vol in &idx.volumes {
            vol.write_to(&mut w)
                .map_err(|e| format!("写入卷快照失败: {e}"))?;
        }
        w.flush().map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("提交快照文件失败: {e}"))?;
    Ok(())
}

pub fn load_snapshot(path: &Path) -> Result<NtfsIndex, String> {
    let file = File::open(path).map_err(|e| format!("打开快照失败: {e}"))?;
    let mut r = BufReader::with_capacity(256 * 1024, file);
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if &magic != SNAPSHOT_MAGIC {
        return Err("快照文件头不匹配".to_string());
    }
    let vol_cnt = read_u32_io(&mut r)? as usize;
    let built_epoch_ms = read_u64_io(&mut r)?;
    let mut volumes = Vec::with_capacity(vol_cnt.min(26));
    for _ in 0..vol_cnt {
        volumes.push(VolumeIndex::read_from(&mut r)?);
    }
    let mut idx = NtfsIndex {
        volumes,
        total_active: 0,
        dirty: false,
        built_epoch_ms,
    };
    idx.recompute_total_active();
    Ok(idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_tree_path_usn_deltas_pinyin_noise_and_snapshot() {
        let raw = vec![
            RawRecord {
                frn: 100,
                parent_frn: 5,
                attrs: FILE_ATTRIBUTE_DIRECTORY,
                name: "Desktop".to_string(),
            },
            RawRecord {
                frn: 101,
                parent_frn: 100,
                attrs: 0x20,
                name: "挑战杯2026计划书.docx".to_string(),
            },
            RawRecord {
                frn: 102,
                parent_frn: 5,
                attrs: FILE_ATTRIBUTE_DIRECTORY,
                name: "Windows".to_string(),
            },
            RawRecord {
                frn: 103,
                parent_frn: 102,
                attrs: FILE_ATTRIBUTE_DIRECTORY,
                name: "WinSxS".to_string(),
            },
            RawRecord {
                frn: 104,
                parent_frn: 103,
                attrs: 0x20,
                name: "计划书_legacy.dll".to_string(),
            },
        ];

        let mut vol = VolumeIndex::build_from_raw('C', 777, 1000, 5, raw);
        assert_eq!(vol.active_count(), 5);

        let n_doc = vol.lookup_mft(101);
        let n_noise = vol.lookup_mft(104);
        assert_ne!(vol.nodes[n_doc as usize].flags & FLAG_IN_USER_AREA, 0);
        assert_eq!(vol.nodes[n_doc as usize].flags & FLAG_IS_NOISE, 0);
        assert_ne!(vol.nodes[n_noise as usize].flags & FLAG_IS_NOISE, 0);

        let (dir, full) = vol.resolve_path(n_doc).unwrap();
        assert_eq!(dir, r"C:\Desktop");
        assert_eq!(full, r"C:\Desktop\挑战杯2026计划书.docx");

        // Pinyin alignment check
        assert_eq!(vol.pinyin_entries.len(), 2);
        let pe = vol.pinyin_entries[0];
        let py = std::str::from_utf8(
            &vol.pinyin_arena[pe.offset as usize..pe.offset as usize + pe.len as usize],
        )
        .unwrap();
        assert_eq!(py, "tzb2026jhs.docx");
        assert_eq!(py.len(), "挑战杯2026计划书.docx".chars().count());

        // Apply USN delta: rename 101 -> "挑战杯终稿.pdf", delete 104, create 105 reusing 104's free node slot
        let deltas = vec![
            DeltaRecord {
                frn: 101,
                parent_frn: 100,
                attrs: 0x20,
                reason: USN_REASON_RENAME_NEW_NAME,
                name: "挑战杯终稿.pdf".to_string(),
            },
            DeltaRecord {
                frn: 104,
                parent_frn: 103,
                attrs: 0x20,
                reason: USN_REASON_FILE_DELETE,
                name: "计划书_legacy.dll".to_string(),
            },
            DeltaRecord {
                frn: 105,
                parent_frn: 100,
                attrs: 0x20,
                reason: USN_REASON_FILE_CREATE,
                name: "fresh.txt".to_string(),
            },
        ];
        vol.apply_deltas(1200, deltas);
        assert_eq!(vol.next_usn, 1200);
        assert_eq!(vol.active_count(), 5);
        assert_eq!(vol.lookup_mft(104), INVALID_NODE);
        assert_eq!(vol.lookup_mft(105), n_noise); // reused free slot!
        assert_eq!(
            vol.resolve_path(n_doc).unwrap().1,
            r"C:\Desktop\挑战杯终稿.pdf"
        );
        assert_eq!(
            vol.resolve_path(vol.lookup_mft(105)).unwrap().1,
            r"C:\Desktop\fresh.txt"
        );

        // Snapshot round-trip
        let tmp_snap = std::env::temp_dir().join("miru_arena_unit_test.bin");
        let idx = NtfsIndex {
            volumes: vec![vol],
            total_active: 5,
            dirty: false,
            built_epoch_ms: 123456,
        };
        save_snapshot(&tmp_snap, &idx).unwrap();
        let loaded = load_snapshot(&tmp_snap).unwrap();
        let _ = fs::remove_file(&tmp_snap);
        assert_eq!(loaded.total_active, 5);
        assert_eq!(
            loaded.volumes[0]
                .resolve_path(loaded.volumes[0].lookup_mft(101))
                .unwrap()
                .1,
            r"C:\Desktop\挑战杯终稿.pdf"
        );
    }
}
