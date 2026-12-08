use std::io::{self, Read, Write};

pub const PIPE_NAME: &str = r"\\.\pipe\MiruNtfsV1";
pub const SERVICE_NAME: &str = "MiruIndexSvc";
pub const SERVICE_DISPLAY_NAME: &str = "Miru NTFS 极速索引服务";

pub const OP_PING: u8 = 1;
pub const OP_LIST_VOLUMES: u8 = 2;
pub const OP_QUERY_JOURNAL: u8 = 3;
pub const OP_ENUM_VOLUME: u8 = 4;
pub const OP_READ_DELTA: u8 = 5;

pub const STATUS_OK: u8 = 0;
pub const STATUS_ERR: u8 = 1;
pub const STATUS_JOURNAL_INVALID: u8 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalInfo {
    pub drive: char,
    pub journal_id: u64,
    pub first_usn: i64,
    pub next_usn: i64,
    pub root_frn: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRecord {
    pub frn: u64,
    pub parent_frn: u64,
    pub attrs: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaRecord {
    pub frn: u64,
    pub parent_frn: u64,
    pub attrs: u32,
    pub reason: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeltaResponse {
    Ok {
        next_usn: i64,
        records: Vec<DeltaRecord>,
    },
    JournalInvalidated,
}

pub fn write_u8(w: &mut dyn Write, v: u8) -> io::Result<()> {
    w.write_all(&[v])
}

pub fn read_u8(r: &mut dyn Read) -> io::Result<u8> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)?;
    Ok(b[0])
}

pub fn write_u16(w: &mut dyn Write, v: u16) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

pub fn write_u32(w: &mut dyn Write, v: u32) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

pub fn write_u64(w: &mut dyn Write, v: u64) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

pub fn write_i64(w: &mut dyn Write, v: i64) -> io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

pub fn read_u32(r: &mut dyn Read) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

pub fn read_u64(r: &mut dyn Read) -> io::Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

pub fn read_i64(r: &mut dyn Read) -> io::Result<i64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(i64::from_le_bytes(b))
}

pub fn write_err_frame(w: &mut dyn Write, msg: &str) -> io::Result<()> {
    let bytes = msg.as_bytes();
    let len = bytes.len().min(u16::MAX as usize) as u16;
    write_u8(w, STATUS_ERR)?;
    write_u16(w, len)?;
    w.write_all(&bytes[..len as usize])?;
    w.flush()
}

pub fn read_err_message(r: &mut dyn Read) -> io::Result<String> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)?;
    let len = u16::from_le_bytes(b) as usize;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub fn expect_ok_status(r: &mut dyn Read) -> Result<(), String> {
    let st = read_u8(r).map_err(|e| format!("读取管道状态失败: {e}"))?;
    match st {
        STATUS_OK => Ok(()),
        STATUS_ERR => {
            let msg = read_err_message(r).unwrap_or_else(|_| "未知服务错误".to_string());
            Err(msg)
        }
        other => Err(format!("未知服务响应状态码: {other}")),
    }
}

pub fn encode_raw_chunk(records: &[RawRecord]) -> Vec<u8> {
    let approx = records.len() * 44;
    let mut payload = Vec::with_capacity(approx);
    for rec in records {
        let nb = rec.name.as_bytes();
        let nlen = nb.len().min(u16::MAX as usize) as u16;
        payload.extend_from_slice(&rec.frn.to_le_bytes());
        payload.extend_from_slice(&rec.parent_frn.to_le_bytes());
        payload.extend_from_slice(&rec.attrs.to_le_bytes());
        payload.extend_from_slice(&nlen.to_le_bytes());
        payload.extend_from_slice(&nb[..nlen as usize]);
    }
    payload
}

pub fn write_raw_chunk(w: &mut dyn Write, records: &[RawRecord]) -> io::Result<()> {
    if records.is_empty() {
        return Ok(());
    }
    let payload = encode_raw_chunk(records);
    write_u32(w, payload.len() as u32)?;
    w.write_all(&payload)
}

pub fn write_raw_stream_end(w: &mut dyn Write) -> io::Result<()> {
    write_u32(w, 0)?;
    w.flush()
}

pub fn decode_raw_chunk(payload: &[u8]) -> Result<Vec<RawRecord>, String> {
    let mut out = Vec::with_capacity((payload.len() / 42).max(1));
    let mut off = 0usize;
    while off < payload.len() {
        if off + 22 > payload.len() {
            return Err("NTFS 记录块头截断".to_string());
        }
        let frn = u64::from_le_bytes(payload[off..off + 8].try_into().unwrap());
        let parent_frn = u64::from_le_bytes(payload[off + 8..off + 16].try_into().unwrap());
        let attrs = u32::from_le_bytes(payload[off + 16..off + 20].try_into().unwrap());
        let nlen = u16::from_le_bytes(payload[off + 20..off + 22].try_into().unwrap()) as usize;
        off += 22;
        if off + nlen > payload.len() {
            return Err("NTFS 记录名称越界".to_string());
        }
        let name = String::from_utf8_lossy(&payload[off..off + nlen]).into_owned();
        off += nlen;
        out.push(RawRecord {
            frn,
            parent_frn,
            attrs,
            name,
        });
    }
    Ok(out)
}

pub fn read_raw_chunk(r: &mut dyn Read) -> Result<Option<Vec<RawRecord>>, String> {
    let chunk_len = read_u32(r).map_err(|e| format!("读取记录块长度失败: {e}"))? as usize;
    if chunk_len == 0 {
        return Ok(None);
    }
    if chunk_len > 16 * 1024 * 1024 {
        return Err(format!("异常记录块大小: {chunk_len}"));
    }
    let mut buf = vec![0u8; chunk_len];
    r.read_exact(&mut buf)
        .map_err(|e| format!("读取记录块数据失败: {e}"))?;
    decode_raw_chunk(&buf).map(Some)
}

pub fn write_delta_response(w: &mut dyn Write, resp: &DeltaResponse) -> io::Result<()> {
    match resp {
        DeltaResponse::JournalInvalidated => {
            write_u8(w, STATUS_JOURNAL_INVALID)?;
            w.flush()
        }
        DeltaResponse::Ok { next_usn, records } => {
            write_u8(w, STATUS_OK)?;
            write_i64(w, *next_usn)?;
            write_u32(w, records.len() as u32)?;
            let mut payload = Vec::with_capacity(records.len() * 48);
            for rec in records {
                let nb = rec.name.as_bytes();
                let nlen = nb.len().min(u16::MAX as usize) as u16;
                payload.extend_from_slice(&rec.frn.to_le_bytes());
                payload.extend_from_slice(&rec.parent_frn.to_le_bytes());
                payload.extend_from_slice(&rec.attrs.to_le_bytes());
                payload.extend_from_slice(&rec.reason.to_le_bytes());
                payload.extend_from_slice(&nlen.to_le_bytes());
                payload.extend_from_slice(&nb[..nlen as usize]);
            }
            write_u32(w, payload.len() as u32)?;
            w.write_all(&payload)?;
            w.flush()
        }
    }
}

pub fn read_delta_response(r: &mut dyn Read) -> Result<DeltaResponse, String> {
    let st = read_u8(r).map_err(|e| format!("读取 USN 响应状态失败: {e}"))?;
    match st {
        STATUS_JOURNAL_INVALID => Ok(DeltaResponse::JournalInvalidated),
        STATUS_ERR => {
            let msg = read_err_message(r).unwrap_or_else(|_| "读取 USN 增量错误".to_string());
            Err(msg)
        }
        STATUS_OK => {
            let next_usn = read_i64(r).map_err(|e| format!("读取 NextUsn 失败: {e}"))?;
            let count = read_u32(r).map_err(|e| format!("读取增量记录数失败: {e}"))? as usize;
            let payload_len =
                read_u32(r).map_err(|e| format!("读取增量数据长度失败: {e}"))? as usize;
            if payload_len > 32 * 1024 * 1024 {
                return Err(format!("异常 USN 增量包大小: {payload_len}"));
            }
            let mut payload = vec![0u8; payload_len];
            r.read_exact(&mut payload)
                .map_err(|e| format!("读取 USN 增量包失败: {e}"))?;
            let mut records = Vec::with_capacity(count.min(payload_len / 26 + 1));
            let mut off = 0usize;
            while off < payload.len() {
                if off + 26 > payload.len() {
                    return Err("USN 增量记录头截断".to_string());
                }
                let frn = u64::from_le_bytes(payload[off..off + 8].try_into().unwrap());
                let parent_frn = u64::from_le_bytes(payload[off + 8..off + 16].try_into().unwrap());
                let attrs = u32::from_le_bytes(payload[off + 16..off + 20].try_into().unwrap());
                let reason = u32::from_le_bytes(payload[off + 20..off + 24].try_into().unwrap());
                let nlen =
                    u16::from_le_bytes(payload[off + 24..off + 26].try_into().unwrap()) as usize;
                off += 26;
                if off + nlen > payload.len() {
                    return Err("USN 增量名称越界".to_string());
                }
                let name = String::from_utf8_lossy(&payload[off..off + nlen]).into_owned();
                off += nlen;
                records.push(DeltaRecord {
                    frn,
                    parent_frn,
                    attrs,
                    reason,
                    name,
                });
            }
            Ok(DeltaResponse::Ok { next_usn, records })
        }
        other => Err(format!("未知 USN 响应状态码: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn raw_chunk_and_delta_round_trip_and_bounds() {
        let raw = vec![
            RawRecord {
                frn: 1001,
                parent_frn: 5,
                attrs: 0x10,
                name: "Projects".to_string(),
            },
            RawRecord {
                frn: 1002,
                parent_frn: 1001,
                attrs: 0x20,
                name: "挑战杯计划书.docx".to_string(),
            },
        ];

        let mut wire = Vec::new();
        write_raw_chunk(&mut wire, &raw).unwrap();
        write_raw_stream_end(&mut wire).unwrap();

        let mut cur = Cursor::new(&wire);
        let c1 = read_raw_chunk(&mut cur).unwrap().unwrap();
        let c2 = read_raw_chunk(&mut cur).unwrap();
        assert_eq!(c1, raw);
        assert!(c2.is_none());

        // Truncated payload guard
        let bad = &encode_raw_chunk(&raw)[..18];
        assert!(decode_raw_chunk(bad).is_err());

        // Delta response round-trip
        let delta = DeltaResponse::Ok {
            next_usn: 987654321,
            records: vec![DeltaRecord {
                frn: 1002,
                parent_frn: 1001,
                attrs: 0x20,
                reason: 0x0000_0100,
                name: "挑战杯计划书.docx".to_string(),
            }],
        };
        let mut dwire = Vec::new();
        write_delta_response(&mut dwire, &delta).unwrap();
        let mut dcur = Cursor::new(&dwire);
        assert_eq!(read_delta_response(&mut dcur).unwrap(), delta);

        let mut inv_wire = Vec::new();
        write_delta_response(&mut inv_wire, &DeltaResponse::JournalInvalidated).unwrap();
        let mut icur = Cursor::new(&inv_wire);
        assert_eq!(
            read_delta_response(&mut icur).unwrap(),
            DeltaResponse::JournalInvalidated
        );
    }
}
