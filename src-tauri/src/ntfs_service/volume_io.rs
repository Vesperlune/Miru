use crate::ntfs_service::protocol::{DeltaRecord, DeltaResponse, JournalInfo, RawRecord};

#[cfg(target_os = "windows")]
mod win_vol {
    use super::*;
    use std::ffi::c_void;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_HANDLE_EOF, ERROR_INVALID_PARAMETER,
        ERROR_JOURNAL_DELETE_IN_PROGRESS, ERROR_JOURNAL_ENTRY_DELETED, ERROR_JOURNAL_NOT_ACTIVE,
        HANDLE,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, GetDriveTypeW, GetFileInformationByHandle, GetLogicalDrives,
        GetVolumeInformationW, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_NORMAL,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Ioctl::{
        CREATE_USN_JOURNAL_DATA, FSCTL_CREATE_USN_JOURNAL, FSCTL_ENUM_USN_DATA,
        FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, MFT_ENUM_DATA_V0,
        READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0, USN_REASON_CLOSE, USN_REASON_FILE_CREATE,
        USN_REASON_FILE_DELETE, USN_REASON_RENAME_NEW_NAME, USN_REASON_RENAME_OLD_NAME,
    };
    use windows::Win32::System::IO::DeviceIoControl;

    const DRIVE_FIXED: u32 = 3;

    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    pub fn list_fixed_ntfs_drives() -> Vec<char> {
        let mut drives = Vec::new();
        let mask = unsafe { GetLogicalDrives() };
        for bit in 0..26u32 {
            if (mask & (1u32 << bit)) == 0 {
                continue;
            }
            let ch = (b'A' + bit as u8) as char;
            let root = HSTRING::from(format!(r"{ch}:\"));
            let dtype = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
            if dtype != DRIVE_FIXED {
                continue;
            }
            let mut fs_name = [0u16; 32];
            let ok = unsafe {
                GetVolumeInformationW(
                    PCWSTR(root.as_ptr()),
                    None,
                    None,
                    None,
                    None,
                    Some(&mut fs_name),
                )
                .is_ok()
            };
            if ok {
                let end = fs_name
                    .iter()
                    .position(|&u| u == 0)
                    .unwrap_or(fs_name.len());
                let fs = String::from_utf16_lossy(&fs_name[..end]);
                if fs.eq_ignore_ascii_case("NTFS") {
                    drives.push(ch);
                }
            }
        }
        drives
    }

    fn open_volume_handle(drive: char) -> Result<OwnedHandle, String> {
        let path = HSTRING::from(format!(r"\\.\{}:", drive.to_ascii_uppercase()));
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let h = unsafe {
            CreateFileW(
                PCWSTR(path.as_ptr()),
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                share,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        };
        match h {
            Ok(handle) if !handle.is_invalid() => Ok(OwnedHandle(handle)),
            _ => {
                let h_ro = unsafe {
                    CreateFileW(
                        PCWSTR(path.as_ptr()),
                        FILE_GENERIC_READ.0,
                        share,
                        None,
                        OPEN_EXISTING,
                        FILE_ATTRIBUTE_NORMAL,
                        None,
                    )
                }
                .map_err(|e| format!("打开卷 {}:\\ 失败（需要服务或管理员权限）: {e}", drive))?;
                Ok(OwnedHandle(h_ro))
            }
        }
    }

    pub fn get_root_frn(drive: char) -> u64 {
        let root = HSTRING::from(format!(r"{}:\", drive.to_ascii_uppercase()));
        let h = unsafe {
            CreateFileW(
                PCWSTR(root.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        };
        let Ok(handle) = h else {
            return 5;
        };
        let _guard = OwnedHandle(handle);
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(handle, &mut info).is_ok() } {
            let frn = ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64);
            if frn != 0 {
                return frn;
            }
        }
        5
    }

    fn query_or_create_journal(handle: HANDLE, drive: char) -> Result<USN_JOURNAL_DATA_V0, String> {
        let mut data = USN_JOURNAL_DATA_V0::default();
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_QUERY_USN_JOURNAL,
                None,
                0,
                Some((&mut data as *mut USN_JOURNAL_DATA_V0).cast::<c_void>()),
                std::mem::size_of::<USN_JOURNAL_DATA_V0>() as u32,
                Some(&mut returned),
                None,
            )
            .is_ok()
        };
        if ok {
            return Ok(data);
        }

        let err = unsafe { GetLastError() };
        if err != ERROR_JOURNAL_NOT_ACTIVE {
            return Err(format!("查询 {} 盘 USN 日志失败: err={}", drive, err.0));
        }

        let init_data = CREATE_USN_JOURNAL_DATA {
            MaximumSize: 32 * 1024 * 1024,
            AllocationDelta: 8 * 1024 * 1024,
        };
        let mut created_bytes = 0u32;
        unsafe {
            DeviceIoControl(
                handle,
                FSCTL_CREATE_USN_JOURNAL,
                Some((&init_data as *const CREATE_USN_JOURNAL_DATA).cast::<c_void>()),
                std::mem::size_of::<CREATE_USN_JOURNAL_DATA>() as u32,
                None,
                0,
                Some(&mut created_bytes),
                None,
            )
            .map_err(|e| format!("初始化 {} 盘 USN 日志失败: {e}", drive))?;
        }

        unsafe {
            DeviceIoControl(
                handle,
                FSCTL_QUERY_USN_JOURNAL,
                None,
                0,
                Some((&mut data as *mut USN_JOURNAL_DATA_V0).cast::<c_void>()),
                std::mem::size_of::<USN_JOURNAL_DATA_V0>() as u32,
                Some(&mut returned),
                None,
            )
            .map_err(|e| format!("创建后查询 {} 盘 USN 日志失败: {e}", drive))?;
        }
        Ok(data)
    }

    pub fn query_journal_info(drive: char) -> Result<JournalInfo, String> {
        let vol = open_volume_handle(drive)?;
        let j = query_or_create_journal(vol.0, drive)?;
        let root_frn = get_root_frn(drive);
        Ok(JournalInfo {
            drive: drive.to_ascii_uppercase(),
            journal_id: j.UsnJournalID,
            first_usn: j.FirstUsn,
            next_usn: j.NextUsn,
            root_frn,
        })
    }

    #[inline]
    fn read_u16_le(slice: &[u8], off: usize) -> u16 {
        u16::from_le_bytes([slice[off], slice[off + 1]])
    }

    #[inline]
    fn read_u32_le(slice: &[u8], off: usize) -> u32 {
        u32::from_le_bytes([slice[off], slice[off + 1], slice[off + 2], slice[off + 3]])
    }

    #[inline]
    fn read_u64_le(slice: &[u8], off: usize) -> u64 {
        u64::from_le_bytes([
            slice[off],
            slice[off + 1],
            slice[off + 2],
            slice[off + 3],
            slice[off + 4],
            slice[off + 5],
            slice[off + 6],
            slice[off + 7],
        ])
    }

    /// Parse USN_RECORD_V2 slice starting at byte offset 8 inside `FSCTL_ENUM_USN_DATA` / `FSCTL_READ_USN_JOURNAL`.
    unsafe fn decode_usn_records_v2<F: FnMut(u64, u64, u32, u32, String)>(
        buf: &[u8],
        valid_len: usize,
        mut push: F,
    ) {
        let limit = valid_len.min(buf.len());
        let mut offset = 8usize;
        while offset + 60 <= limit {
            let rec_len = read_u32_le(buf, offset) as usize;
            if rec_len < 60 || offset + rec_len > limit {
                break;
            }
            let major = read_u16_le(buf, offset + 4);
            if major == 2 {
                let frn = read_u64_le(buf, offset + 8);
                let parent_frn = read_u64_le(buf, offset + 16);
                let reason = read_u32_le(buf, offset + 40);
                let attrs = read_u32_le(buf, offset + 52);
                let fname_len = read_u16_le(buf, offset + 56) as usize;
                let fname_off = read_u16_le(buf, offset + 58) as usize;
                if fname_off >= 60 && fname_off + fname_len <= rec_len && fname_len >= 2 {
                    let name_start = offset + fname_off;
                    let u16_count = fname_len / 2;
                    let mut u16_buf = Vec::with_capacity(u16_count);
                    for i in 0..u16_count {
                        u16_buf.push(read_u16_le(buf, name_start + i * 2));
                    }
                    let name = String::from_utf16_lossy(&u16_buf);
                    if !name.is_empty() && name != "." && name != ".." {
                        push(frn, parent_frn, attrs, reason, name);
                    }
                }
            }
            offset += rec_len;
        }
    }

    pub fn enum_volume_records<F>(drive: char, mut on_batch: F) -> Result<JournalInfo, String>
    where
        F: FnMut(&[RawRecord]) -> Result<(), String>,
    {
        let vol = open_volume_handle(drive)?;
        let j = query_or_create_journal(vol.0, drive)?;
        let root_frn = get_root_frn(drive);
        let journal_info = JournalInfo {
            drive: drive.to_ascii_uppercase(),
            journal_id: j.UsnJournalID,
            first_usn: j.FirstUsn,
            next_usn: j.NextUsn,
            root_frn,
        };

        let mut med = MFT_ENUM_DATA_V0 {
            StartFileReferenceNumber: 0,
            LowUsn: 0,
            HighUsn: j.NextUsn,
        };

        // 8-byte aligned 64 KB buffer
        let mut aligned = vec![0u64; 8192];
        let buf_len = (aligned.len() * 8) as u32;
        let mut batch = Vec::with_capacity(2048);

        loop {
            let mut returned = 0u32;
            let res = unsafe {
                DeviceIoControl(
                    vol.0,
                    FSCTL_ENUM_USN_DATA,
                    Some((&med as *const MFT_ENUM_DATA_V0).cast::<c_void>()),
                    std::mem::size_of::<MFT_ENUM_DATA_V0>() as u32,
                    Some(aligned.as_mut_ptr().cast::<c_void>()),
                    buf_len,
                    Some(&mut returned),
                    None,
                )
            };

            if res.is_err() {
                let err = unsafe { GetLastError() };
                if err == ERROR_HANDLE_EOF {
                    break;
                }
                return Err(format!("枚举 {} 盘 MFT 失败: err={}", drive, err.0));
            }

            if returned <= 8 {
                break;
            }

            let raw_bytes: &[u8] = unsafe {
                std::slice::from_raw_parts(aligned.as_ptr().cast::<u8>(), returned as usize)
            };
            let next_frn = read_u64_le(raw_bytes, 0);

            unsafe {
                decode_usn_records_v2(
                    raw_bytes,
                    returned as usize,
                    |frn, parent_frn, attrs, _, name| {
                        let slot = frn & 0x0000_FFFF_FFFF_FFFF;
                        // Skip NTFS reserved metadata files (< 16, except root handled via root_frn)
                        if slot < 16 && frn != root_frn {
                            return;
                        }
                        batch.push(RawRecord {
                            frn,
                            parent_frn,
                            attrs,
                            name,
                        });
                    },
                );
            }

            if batch.len() >= 1500 {
                on_batch(&batch)?;
                batch.clear();
            }

            if next_frn <= med.StartFileReferenceNumber {
                break;
            }
            med.StartFileReferenceNumber = next_frn;
        }

        if !batch.is_empty() {
            on_batch(&batch)?;
        }

        Ok(journal_info)
    }

    pub fn read_usn_delta(
        drive: char,
        journal_id: u64,
        start_usn: i64,
    ) -> Result<DeltaResponse, String> {
        let vol = open_volume_handle(drive)?;
        let current_j = query_or_create_journal(vol.0, drive)?;
        if current_j.UsnJournalID != journal_id {
            return Ok(DeltaResponse::JournalInvalidated);
        }

        let mut read_data = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: start_usn,
            ReasonMask: USN_REASON_FILE_CREATE
                | USN_REASON_FILE_DELETE
                | USN_REASON_RENAME_OLD_NAME
                | USN_REASON_RENAME_NEW_NAME
                | USN_REASON_CLOSE,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: 0,
            UsnJournalID: journal_id,
        };

        let mut aligned = vec![0u64; 8192];
        let buf_len = (aligned.len() * 8) as u32;
        let mut records = Vec::new();
        let mut cur_usn = start_usn;

        loop {
            read_data.StartUsn = cur_usn;
            let mut returned = 0u32;
            let res = unsafe {
                DeviceIoControl(
                    vol.0,
                    FSCTL_READ_USN_JOURNAL,
                    Some((&read_data as *const READ_USN_JOURNAL_DATA_V0).cast::<c_void>()),
                    std::mem::size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
                    Some(aligned.as_mut_ptr().cast::<c_void>()),
                    buf_len,
                    Some(&mut returned),
                    None,
                )
            };

            if res.is_err() {
                let err = unsafe { GetLastError() };
                if err == ERROR_JOURNAL_ENTRY_DELETED
                    || err == ERROR_JOURNAL_NOT_ACTIVE
                    || err == ERROR_JOURNAL_DELETE_IN_PROGRESS
                    || err == ERROR_INVALID_PARAMETER
                {
                    return Ok(DeltaResponse::JournalInvalidated);
                }
                return Err(format!("读取 {} 盘 USN 增量失败: err={}", drive, err.0));
            }

            if returned < 8 {
                break;
            }
            let raw_bytes: &[u8] = unsafe {
                std::slice::from_raw_parts(aligned.as_ptr().cast::<u8>(), returned as usize)
            };
            let next_usn = i64::from_le_bytes(raw_bytes[0..8].try_into().unwrap());
            let prev_len = records.len();

            if returned > 8 {
                unsafe {
                    decode_usn_records_v2(
                        raw_bytes,
                        returned as usize,
                        |frn, parent_frn, attrs, reason, name| {
                            records.push(DeltaRecord {
                                frn,
                                parent_frn,
                                attrs,
                                reason,
                                name,
                            });
                        },
                    );
                }
            }

            let got_any = records.len() > prev_len;
            cur_usn = next_usn;
            if returned <= 8 || !got_any || records.len() >= 150_000 {
                break;
            }
        }

        Ok(DeltaResponse::Ok {
            next_usn: cur_usn,
            records,
        })
    }
}

#[cfg(not(target_os = "windows"))]
mod win_vol {
    use super::*;

    pub fn list_fixed_ntfs_drives() -> Vec<char> {
        Vec::new()
    }
    pub fn query_journal_info(_drive: char) -> Result<JournalInfo, String> {
        Err("Only supported on Windows".to_string())
    }
    pub fn enum_volume_records<F>(_drive: char, _on_batch: F) -> Result<JournalInfo, String>
    where
        F: FnMut(&[RawRecord]) -> Result<(), String>,
    {
        Err("Only supported on Windows".to_string())
    }
    pub fn read_usn_delta(
        _drive: char,
        _journal_id: u64,
        _start_usn: i64,
    ) -> Result<DeltaResponse, String> {
        Err("Only supported on Windows".to_string())
    }
}

pub use win_vol::{
    enum_volume_records, list_fixed_ntfs_drives, query_journal_info, read_usn_delta,
};
