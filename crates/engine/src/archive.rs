//! A small ZIP writer for "Download source (.zip)": deflated entries, UTF-8 names, no ZIP64.
//!
//! The project's own files are archived as they are on disk; build artifacts (PDF of the main
//! file, logs, aux files, SyncTeX) are left out, as Overleaf's source download does.

use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use flate2::{Compression, Crc, write::DeflateEncoder};

/// Archives larger than this are refused instead of needing ZIP64.
const MAX_TOTAL: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 60_000;

/// Extensions of files a TeX or Typst build writes, never sources.
const BUILD_ARTIFACTS: [&str; 14] = ["aux", "log", "blg", "fls", "fdb_latexmk", "out", "toc", "lof", "lot", "nav", "snm", "xdv", "run.xml", "bcf"];

/// Whether `relative` (a project-relative path) is a build artifact of the main file `main_stem`.
pub fn is_build_artifact(relative: &str, main_stem: &str) -> bool {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    if name.ends_with(".synctex.gz") || name.starts_with(".typesetcraft-build-") {
        return true;
    }
    if name == format!("{main_stem}.pdf") && !relative.contains('/') {
        return true;
    }
    BUILD_ARTIFACTS.iter().any(|extension| name.ends_with(&format!(".{extension}")))
}

struct Central {
    name: Vec<u8>,
    crc: u32,
    compressed: u32,
    size: u32,
    offset: u32,
    time: u16,
    date: u16,
}

/// Writes `files` (archive name, file on disk) into a ZIP at `dest`, atomically.
pub fn write_zip(dest: &Path, files: &[(String, std::path::PathBuf)]) -> io::Result<usize> {
    if files.len() > MAX_ENTRIES {
        return Err(io::Error::other("too many files for a ZIP archive"));
    }
    let parent = dest.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let mut offset: u64 = 0;
    let mut central = Vec::new();
    for (name, path) in files {
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            continue;
        }
        let data = fs::read(path)?;
        let mut crc = Crc::new();
        crc.update(&data);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&data)?;
        let compressed = encoder.finish()?;
        let (time, date) = dos_time(meta.modified().ok());
        let entry = Central {
            name: name.replace('\\', "/").into_bytes(),
            crc: crc.sum(),
            compressed: small(compressed.len() as u64)?,
            size: small(data.len() as u64)?,
            offset: small(offset)?,
            time,
            date,
        };
        let mut header = Vec::with_capacity(30 + entry.name.len());
        header.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        header.extend_from_slice(&20_u16.to_le_bytes()); // version needed
        header.extend_from_slice(&0x0800_u16.to_le_bytes()); // UTF-8 names
        header.extend_from_slice(&8_u16.to_le_bytes()); // deflate
        header.extend_from_slice(&entry.time.to_le_bytes());
        header.extend_from_slice(&entry.date.to_le_bytes());
        header.extend_from_slice(&entry.crc.to_le_bytes());
        header.extend_from_slice(&entry.compressed.to_le_bytes());
        header.extend_from_slice(&entry.size.to_le_bytes());
        header.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        header.extend_from_slice(&0_u16.to_le_bytes());
        header.extend_from_slice(&entry.name);
        temp.write_all(&header)?;
        temp.write_all(&compressed)?;
        offset += (header.len() + compressed.len()) as u64;
        if offset > MAX_TOTAL {
            return Err(io::Error::other("the project is too large for a ZIP archive"));
        }
        central.push(entry);
    }
    let start = small(offset)?;
    let mut directory = Vec::new();
    for entry in &central {
        directory.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        directory.extend_from_slice(&20_u16.to_le_bytes()); // version made by
        directory.extend_from_slice(&20_u16.to_le_bytes()); // version needed
        directory.extend_from_slice(&0x0800_u16.to_le_bytes());
        directory.extend_from_slice(&8_u16.to_le_bytes());
        directory.extend_from_slice(&entry.time.to_le_bytes());
        directory.extend_from_slice(&entry.date.to_le_bytes());
        directory.extend_from_slice(&entry.crc.to_le_bytes());
        directory.extend_from_slice(&entry.compressed.to_le_bytes());
        directory.extend_from_slice(&entry.size.to_le_bytes());
        directory.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        directory.extend_from_slice(&[0; 12]); // extra, comment, disk, internal and external attributes
        directory.extend_from_slice(&entry.offset.to_le_bytes());
        directory.extend_from_slice(&entry.name);
    }
    temp.write_all(&directory)?;
    let count = central.len() as u16;
    let mut end = Vec::with_capacity(22);
    end.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    end.extend_from_slice(&[0; 4]); // disk numbers
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&count.to_le_bytes());
    end.extend_from_slice(&small(directory.len() as u64)?.to_le_bytes());
    end.extend_from_slice(&start.to_le_bytes());
    end.extend_from_slice(&0_u16.to_le_bytes());
    temp.write_all(&end)?;
    temp.as_file().sync_all()?;
    temp.persist(dest).map_err(|error| error.error)?;
    Ok(central.len())
}

fn small(value: u64) -> io::Result<u32> {
    u32::try_from(value).map_err(|_| io::Error::other("the project is too large for a ZIP archive"))
}

/// MS-DOS time and date of `time` (UTC), clamped to the format's 1980–2107 range.
fn dos_time(time: Option<std::time::SystemTime>) -> (u16, u16) {
    let seconds = time.and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(315_532_800, |duration| duration.as_secs());
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let year = year.clamp(1980, 2107);
    let time = (((rest / 3600) << 11) | ((rest % 3600 / 60) << 5) | ((rest % 60) / 2)) as u16;
    let date = (((year - 1980) << 9) | (month << 5) | day) as u16;
    (time, date)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::DeflateDecoder;
    use std::io::Read;

    fn u16_at(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    }

    #[test]
    fn writes_a_readable_archive() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.tex"), "Xin chào\n").unwrap();
        fs::create_dir(dir.path().join("sections")).unwrap();
        fs::write(dir.path().join("sections/a.tex"), "a".repeat(1000)).unwrap();
        let dest = dir.path().join("out.zip");
        let files = vec![("main.tex".to_string(), dir.path().join("main.tex")), ("sections/a.tex".to_string(), dir.path().join("sections/a.tex"))];
        assert_eq!(write_zip(&dest, &files).unwrap(), 2);
        let bytes = fs::read(&dest).unwrap();
        let end = bytes.len() - 22;
        assert_eq!(u32_at(&bytes, end), 0x0605_4b50);
        assert_eq!(u16_at(&bytes, end + 10), 2);
        // The first local entry decompresses to the file and matches its CRC.
        assert_eq!(u32_at(&bytes, 0), 0x0403_4b50);
        let size = u32_at(&bytes, 18) as usize;
        let name_len = u16_at(&bytes, 26) as usize;
        assert_eq!(&bytes[30..30 + name_len], b"main.tex");
        let mut text = String::new();
        DeflateDecoder::new(&bytes[30 + name_len..30 + name_len + size]).read_to_string(&mut text).unwrap();
        assert_eq!(text, "Xin chào\n");
        let mut crc = Crc::new();
        crc.update(text.as_bytes());
        assert_eq!(u32_at(&bytes, 14), crc.sum());
    }

    #[test]
    fn skips_build_artifacts_only() {
        for artifact in ["main.pdf", "main.log", "main.aux", "main.synctex.gz", "sub/chapter.aux", "main.fdb_latexmk"] {
            assert!(is_build_artifact(artifact, "main"), "{artifact}");
        }
        for source in ["main.tex", "figures/plot.pdf", "refs.bib", "other.pdf", "logo.png"] {
            assert!(!is_build_artifact(source, "main"), "{source}");
        }
    }

    #[test]
    fn dos_dates_round_to_the_format() {
        let (time, date) = dos_time(Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_764_288_000 + 3_661)));
        // 2025-11-28 01:01:01 UTC.
        assert_eq!(date >> 9, 2025 - 1980);
        assert_eq!((date >> 5) & 0xf, 11);
        assert_eq!(date & 0x1f, 28);
        assert_eq!(time >> 11, 1);
        assert_eq!((time >> 5) & 0x3f, 1);
    }
}
