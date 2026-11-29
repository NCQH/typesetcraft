//! A small, tolerant SyncTeX reader.
//!
//! Implemented from the public SyncTeX file description. It intentionally supports the subset a
//! viewer needs: source file/line to PDF point, and PDF point to source line. It does not try to
//! reproduce every box in the file.
//!
//! Coordinates are in PDF points (1/72 inch) from the top-left of the page, with Y increasing down.

#![forbid(unsafe_code)]

use std::{
    collections::HashMap,
    io::Read,
    path::{Component, Path, PathBuf},
};

const MAX_INPUT_BYTES: usize = 128 * 1024 * 1024;
const MAX_RECORDS: usize = 2_000_000;

#[derive(Debug, thiserror::Error)]
pub enum SyncTexError {
    #[error("SyncTeX input is larger than {MAX_INPUT_BYTES} bytes")]
    TooLarge,
    #[error("SyncTeX gzip stream is invalid: {0}")]
    Gzip(String),
    #[error("SyncTeX input is not UTF-8")]
    Utf8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Record {
    pub page: u32,
    pub tag: u32,
    pub line: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub kind: char,
}

impl Record {
    fn center(&self) -> (f32, f32) {
        (self.x + self.width * 0.5, self.y + self.height * 0.5)
    }
}

#[derive(Clone, Debug, Default)]
pub struct SyncIndex {
    inputs: HashMap<u32, String>,
    records: Vec<Record>,
    pages: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ForwardPoint {
    pub page: u32,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InversePoint {
    pub file: PathBuf,
    pub line: u32,
}

impl SyncIndex {
    /// Parse a `.synctex` or `.synctex.gz` file. Gzip is detected from the magic bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, SyncTexError> {
        if bytes.len() > MAX_INPUT_BYTES {
            return Err(SyncTexError::TooLarge);
        }
        if bytes.starts_with(&[0x1f, 0x8b]) {
            let mut decoder = flate2::read::GzDecoder::new(bytes);
            let mut text = String::new();
            decoder.read_to_string(&mut text).map_err(|error| SyncTexError::Gzip(error.to_string()))?;
            Self::parse_text(&text)
        } else {
            let text = std::str::from_utf8(bytes).map_err(|_| SyncTexError::Utf8)?;
            Self::parse_text(text)
        }
    }

    pub fn parse_text(text: &str) -> Result<Self, SyncTexError> {
        let mut index = Self::default();
        let mut unit = 1.0_f64;
        let mut magnification = 1000.0_f64;
        let mut x_offset = 0.0_f64;
        let mut y_offset = 0.0_f64;
        let mut in_content = false;
        let mut current_page = 0_u32;

        for line in text.lines() {
            if !in_content {
                if let Some(rest) = line.strip_prefix("Input:") {
                    if let Some((tag, path)) = rest.split_once(':')
                        && let Ok(tag) = tag.parse::<u32>()
                    {
                        let path: PathBuf = Path::new(path).components().collect();
                        index.inputs.insert(tag, path.to_string_lossy().into_owned());
                    }
                } else if let Some(rest) = line.strip_prefix("Unit:") {
                    unit = rest.trim().parse().unwrap_or(1.0);
                } else if let Some(rest) = line.strip_prefix("Magnification:") {
                    magnification = rest.trim().parse().unwrap_or(1000.0);
                } else if let Some(rest) = line.strip_prefix("X Offset:") {
                    x_offset = rest.trim().parse().unwrap_or(0.0);
                } else if let Some(rest) = line.strip_prefix("Y Offset:") {
                    y_offset = rest.trim().parse().unwrap_or(0.0);
                } else if line.trim() == "Content:" {
                    in_content = true;
                }
                continue;
            }

            if line.starts_with('!') || line.is_empty() {
                continue;
            }
            if let Some(rest) = line.strip_prefix('{') {
                current_page = rest.trim().parse().unwrap_or(0);
                index.pages = index.pages.max(current_page);
                continue;
            }
            if line.starts_with('}') {
                current_page = 0;
                continue;
            }
            if current_page == 0 {
                continue;
            }
            let Some(kind) = line.chars().next() else { continue };
            if !matches!(kind, 'h' | 'v' | 'g' | 'x' | 'k' | '$' | '[' | '(') {
                continue;
            }
            if let Some(record) = parse_record(kind, &line[kind.len_utf8()..], current_page, unit, magnification, x_offset, y_offset)
                && index.records.len() < MAX_RECORDS
            {
                index.records.push(record);
            }
        }

        Ok(index)
    }

    pub fn page_count(&self) -> u32 {
        self.pages
    }

    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    pub fn inputs(&self) -> &HashMap<u32, String> {
        &self.inputs
    }

    /// Resolve input paths against the compiler's working directory before querying with full paths.
    pub fn resolve_inputs(&mut self, build_dir: &Path) {
        let absolute = std::path::absolute(build_dir).ok();
        let build_dir = absolute.as_deref().unwrap_or(build_dir);
        for path in self.inputs.values_mut() {
            *path = canonical_key(&build_dir.join(path.as_str()));
        }
    }

    /// Find the first PDF point associated with `file` and `line`.
    pub fn forward(&self, file: &Path, line: u32) -> Option<ForwardPoint> {
        let wanted = canonical_key(file);
        let tags: Vec<u32> = self.inputs.iter().filter(|(_, path)| **path == wanted).map(|(tag, _)| *tag).collect();
        if tags.is_empty() {
            return None;
        }

        let mut best: Option<&Record> = None;
        let mut best_distance = u32::MAX;
        for record in &self.records {
            if !tags.contains(&record.tag) {
                continue;
            }
            let distance = record.line.abs_diff(line);
            if distance < best_distance || (distance == best_distance && best.is_none_or(|b| record.page < b.page)) {
                best = Some(record);
                best_distance = distance;
            }
            if distance == 0 {
                break;
            }
        }
        best.map(|record| ForwardPoint { page: record.page, x: record.x, y: record.y })
    }

    /// Find the source line nearest to a PDF point on `page` (1-based).
    pub fn inverse(&self, page: u32, x: f32, y: f32) -> Option<InversePoint> {
        let mut best: Option<(&Record, f32)> = None;
        for record in &self.records {
            if record.page != page {
                continue;
            }
            let (cx, cy) = record.center();
            let distance = (cx - x).powi(2) + (cy - y).powi(2);
            if best.is_none_or(|(_, best_distance)| distance < best_distance) {
                best = Some((record, distance));
            }
        }
        let (record, _) = best?;
        let file = self.inputs.get(&record.tag)?;
        Some(InversePoint { file: PathBuf::from(file), line: record.line })
    }
}

fn parse_record(kind: char, body: &str, page: u32, unit: f64, magnification: f64, x_offset: f64, y_offset: f64) -> Option<Record> {
    let (head, rest) = body.split_once(':')?;
    let (tag, line) = head.split_once(',')?;
    let tag = tag.trim().parse::<u32>().ok()?;
    let line = line.trim().parse::<u32>().ok()?;
    let mut parts = rest.split(':');
    let coordinates = parts.next()?;
    let (x, y) = coordinates.split_once(',')?;
    let x = x.trim().parse::<f64>().ok()?;
    let y = y.trim().parse::<f64>().ok()?;
    let dimensions = parts.next().unwrap_or_default();
    let mut dims = dimensions.split(',');
    let width = dims.next().and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
    let height = dims.next().and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);

    // SyncTeX stores scaled points; convert to PDF points (1/72 inch).
    let factor = unit * magnification / 1000.0 / 65_536.0 * 72.0 / 72.27;
    Some(Record {
        page,
        tag,
        line,
        x: ((x + x_offset) * factor) as f32,
        y: ((y + y_offset) * factor) as f32,
        width: (width * factor) as f32,
        height: (height * factor) as f32,
        kind,
    })
}

fn canonical_key(path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| {
        // ponytail: lexical fallback for missing inputs; resolve symlinks only when the whole path exists.
        let mut normalized = PathBuf::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => match normalized.components().next_back() {
                    Some(Component::Normal(_)) => {
                        normalized.pop();
                    }
                    Some(Component::RootDir) => {}
                    _ => normalized.push(component),
                },
                _ => normalized.push(component),
            }
        }
        normalized
    });
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"SyncTeX Version:1
Input:1:/project/main.tex
Input:2:/project/sections/method.tex
Output:pdf
Magnification:1000
Unit:1
X Offset:0
Y Offset:0
Content:
!100
{1
[1,5:1000000,2000000:500000,400000,0
(1,5:1000000,2000000:500000,400000,0
h1,6:1200000,2100000:300000,100000,0
g1,6:1200000,2100000
x1,6:1300000,2100000
)
]
[2,12:1500000,3000000:600000,500000,0
h2,12:1500000,3000000:600000,500000,0
]
}1
Postamble:
"#;

    #[test]
    fn reads_inputs_and_pages() {
        let index = SyncIndex::parse_text(SAMPLE).unwrap();
        assert_eq!(index.page_count(), 1);
        assert!(index.record_count() >= 4);
        assert_eq!(index.inputs().len(), 2);
    }

    #[test]
    fn forward_finds_the_matching_line() {
        let index = SyncIndex::parse_text(SAMPLE).unwrap();
        let point = index.forward(Path::new("/project/main.tex"), 6).unwrap();
        assert_eq!(point.page, 1);
        assert!(point.x > 0.0 && point.y > 0.0);
    }

    #[test]
    fn forward_falls_back_to_the_nearest_line() {
        let index = SyncIndex::parse_text(SAMPLE).unwrap();
        let point = index.forward(Path::new("/project/main.tex"), 7).unwrap();
        assert_eq!(point.page, 1);
    }

    #[test]
    fn resolves_full_paths_without_guessing_from_the_basename() {
        // Original example: two inputs have the same basename, and neither needs to exist.
        let text = "Input:1:./first/generated/../chapter.tex\nInput:2:second/chapter.tex\nContent:\n{1\nh1,5:0,0\n}1\n{2\nh2,5:0,0\n}2\n";
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut index = SyncIndex::parse_text(text).unwrap();
        index.resolve_inputs(root);
        let first = root.join("first/chapter.tex");
        let second = root.join("second/chapter.tex");
        let first_point = index.forward(&first, 5).unwrap();
        let second_point = index.forward(&second, 5).unwrap();
        assert_ne!(first_point.page, second_point.page);
        assert_eq!(index.inverse(first_point.page, first_point.x, first_point.y).unwrap().file, first);
        assert_eq!(index.inverse(second_point.page, second_point.x, second_point.y).unwrap().file, second);
        assert!(index.forward(&root.join("other/chapter.tex"), 5).is_none());
    }

    #[test]
    fn inverse_finds_a_source_line() {
        let index = SyncIndex::parse_text(SAMPLE).unwrap();
        // Around the first record's center.
        let point = index.inverse(1, 19.0, 33.0).unwrap();
        assert_eq!(point.file, PathBuf::from("/project/main.tex"));
        assert_eq!(point.line, 5);
    }

    #[test]
    fn accepts_gzip() {
        use flate2::{Compression, write::GzEncoder};
        use std::io::Write;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(SAMPLE.as_bytes()).unwrap();
        let bytes = encoder.finish().unwrap();
        let index = SyncIndex::parse(&bytes).unwrap();
        assert_eq!(index.page_count(), 1);
    }
}
