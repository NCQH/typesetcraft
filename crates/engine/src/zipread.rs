//! A small, bounded ZIP reader for template imports: stored and deflated entries only, no
//! encryption, no ZIP64. Names are returned as written; the caller sanitizes them.

use std::io::Read as _;

const MAX_ENTRIES: usize = 4_000;
const MAX_TOTAL: u64 = 256 * 1024 * 1024;
const MAX_ENTRY: u64 = 64 * 1024 * 1024;

pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}
fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Read every file entry; directories and unsupported methods are skipped or refused.
pub fn read(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    if bytes.len() < 22 {
        return Err("the archive is too small".into());
    }
    let search = bytes.len().saturating_sub(65_557);
    let eocd = (search..=bytes.len() - 22).rev().find(|index| u32_at(bytes, *index) == Some(0x0605_4b50)).ok_or("no ZIP end record")?;
    let count = usize::from(u16_at(bytes, eocd + 10).ok_or("bad ZIP end record")?);
    if count > MAX_ENTRIES {
        return Err("the archive has too many entries".into());
    }
    let mut cursor = usize::try_from(u32_at(bytes, eocd + 16).ok_or("bad ZIP end record")?).map_err(|_| "bad ZIP offset")?;
    let mut entries = Vec::new();
    let mut total = 0u64;
    for _ in 0..count {
        if u32_at(bytes, cursor) != Some(0x0201_4b50) {
            return Err("bad ZIP central directory".into());
        }
        let flags = u16_at(bytes, cursor + 8).ok_or("bad ZIP entry")?;
        let method = u16_at(bytes, cursor + 10).ok_or("bad ZIP entry")?;
        let compressed = u64::from(u32_at(bytes, cursor + 20).ok_or("bad ZIP entry")?);
        let uncompressed = u64::from(u32_at(bytes, cursor + 24).ok_or("bad ZIP entry")?);
        let name_len = usize::from(u16_at(bytes, cursor + 28).ok_or("bad ZIP entry")?);
        let extra_len = usize::from(u16_at(bytes, cursor + 30).ok_or("bad ZIP entry")?);
        let comment_len = usize::from(u16_at(bytes, cursor + 32).ok_or("bad ZIP entry")?);
        let local = usize::try_from(u32_at(bytes, cursor + 42).ok_or("bad ZIP entry")?).map_err(|_| "bad ZIP offset")?;
        let name = bytes.get(cursor + 46..cursor + 46 + name_len).ok_or("bad ZIP name")?;
        let name = std::str::from_utf8(name).map_err(|_| "the archive has a non-UTF-8 name")?.to_owned();
        cursor += 46 + name_len + extra_len + comment_len;
        if name.ends_with('/') {
            continue;
        }
        if flags & 1 != 0 {
            return Err("encrypted ZIP entries are not supported".into());
        }
        if !matches!(method, 0 | 8) {
            return Err(format!("unsupported ZIP compression for {name}"));
        }
        if uncompressed > MAX_ENTRY || total.saturating_add(uncompressed) > MAX_TOTAL {
            return Err("the archive is larger than the import limit".into());
        }
        if u32_at(bytes, local) != Some(0x0403_4b50) {
            return Err("bad ZIP local header".into());
        }
        let local_name = usize::from(u16_at(bytes, local + 26).ok_or("bad ZIP local header")?);
        let local_extra = usize::from(u16_at(bytes, local + 28).ok_or("bad ZIP local header")?);
        let start = local + 30 + local_name + local_extra;
        let end = start.checked_add(usize::try_from(compressed).map_err(|_| "bad ZIP size")?).ok_or("bad ZIP size")?;
        let compressed = bytes.get(start..end).ok_or("truncated ZIP entry")?;
        let mut data = Vec::with_capacity(usize::try_from(uncompressed).map_err(|_| "bad ZIP size")?);
        match method {
            0 => data.extend_from_slice(compressed),
            _ => {
                flate2::read::DeflateDecoder::new(compressed)
                    .take(uncompressed + 1)
                    .read_to_end(&mut data)
                    .map_err(|error| format!("could not inflate {name}: {error}"))?;
            }
        }
        if data.len() as u64 != uncompressed {
            return Err(format!("{name} has the wrong size"));
        }
        total += uncompressed;
        entries.push(Entry { name, data });
    }
    Ok(entries)
}

/// A safe project-relative path for an archive entry, or `None` when it could escape.
pub fn relative_path(name: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    if name.is_empty()
        || name.starts_with('/')
        || name.contains(['\\', ':'])
        || name.split('/').any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    Some(PathBuf::from(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_paths_must_stay_project_relative() {
        for bad in ["../x", "/abs", "a/../../b", "C:\\x", "a\\b", "", "a/./b"] {
            assert!(relative_path(bad).is_none(), "{bad}");
        }
        assert_eq!(relative_path("sections/a.tex").unwrap(), std::path::PathBuf::from("sections/a.tex"));
    }

    #[test]
    fn reads_back_entries_written_by_the_project_archive() {
        let root = tempfile::tempdir().unwrap();
        let files = root.path().join("project");
        std::fs::create_dir_all(files.join("sections")).unwrap();
        std::fs::write(files.join("main.tex"), "% main\n").unwrap();
        std::fs::write(files.join("sections/one.tex"), "% section one\n").unwrap();
        let zip = root.path().join("out.zip");
        crate::archive::write_zip(
            &zip,
            &files,
            &[("main.tex".into(), files.join("main.tex")), ("sections/one.tex".into(), files.join("sections/one.tex"))],
        )
        .unwrap();
        let entries = read(&std::fs::read(&zip).unwrap()).unwrap();
        let mut names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, vec!["main.tex", "sections/one.tex"]);
        let main = entries.iter().find(|entry| entry.name == "main.tex").unwrap();
        assert_eq!(main.data, b"% main\n");
    }
}
