//! Pictures for Visual mode (UI-PLAN V2): display formulas compiled by the local TeX install, and
//! the figures `\includegraphics` names. One job runs at a time on its own thread; the editor
//! asks for what its folded blocks need and draws each picture once it is ready.
//!
//! A formula runs TeX, so it waits until the user has approved builds for the project; a figure is
//! only read (PNG, or the first page of a PDF) from inside the project folder.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError, channel},
    },
    time::{Duration, Instant, SystemTime},
};

use egui::{ColorImage, TextureHandle, TextureId, TextureOptions, Vec2};
use typesetcraft_build::Toolchain;

/// A picture a folded block can show.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Asset {
    /// Display math with its delimiters, as `math_preview` compiles it.
    Math(String),
    /// A path as `\includegraphics` writes it, relative to the main file's folder.
    Graphic(String),
}

/// The pictures that are ready, by asset, with their size in points.
#[derive(Default)]
pub(crate) struct Ready {
    pictures: HashMap<Asset, (TextureId, Vec2)>,
    /// Bumped whenever a picture arrives, so the editor lays its blocks out again.
    pub generation: u64,
}

impl Ready {
    pub(crate) fn get(&self, asset: &Asset) -> Option<(TextureId, Vec2)> {
        self.pictures.get(asset).copied()
    }
}

struct Job {
    asset: Asset,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<ColorImage, String>>,
}

#[derive(Default)]
pub(crate) struct Assets {
    ready: Ready,
    textures: Vec<TextureHandle>,
    /// Everything asked for: queued, running, ready or failed. Not asked twice.
    known: HashSet<Asset>,
    queue: VecDeque<Asset>,
    job: Option<Job>,
    /// The folder the current pictures belong to; a new project starts over.
    root: Option<PathBuf>,
    /// What formulas were compiled with (the preamble's macros): when it changes, formulas are
    /// made again and failed ones retried.
    math_key: u64,
    /// The modification time of each figure's file when it was read (`None`: not found), and when
    /// the files were last looked at.
    stamps: HashMap<Asset, Option<SystemTime>>,
    looked: Option<Instant>,
}

/// More textures than this and the cache starts over (the editor asks again for what it shows).
const MAX_TEXTURES: usize = 256;
/// How often figure files are looked at for changes.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// The figure files Visual reads: PNG, JPEG and the first page of a PDF.
const READABLE: [&str; 4] = ["png", "jpg", "jpeg", "pdf"];

impl Assets {
    pub(crate) fn ready(&self) -> &Ready {
        &self.ready
    }

    /// Forgets every formula when what they compile with changes (`key`), so they are made again.
    pub(crate) fn set_math_key(&mut self, key: u64) {
        if key == self.math_key {
            return;
        }
        self.math_key = key;
        let math = |asset: &Asset| matches!(asset, Asset::Math(_));
        self.known.retain(|asset| !math(asset));
        self.queue.retain(|asset| !math(asset));
        if self.ready.pictures.keys().any(math) {
            self.ready.pictures.retain(|asset, _| !math(asset));
            self.ready.generation += 1;
        }
        if let Some(job) = self.job.take_if(|job| math(&job.asset)) {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Forgets figures whose file changed, appeared or went since it was read; the editor asks
    /// for them again when it lays their blocks out again.
    fn look_at_figures(&mut self, folder: &Path) {
        if self.looked.is_some_and(|looked| looked.elapsed() < LOOK_EVERY) {
            return;
        }
        self.looked = Some(Instant::now());
        let changed: Vec<Asset> = self
            .stamps
            .iter()
            .filter(|(asset, stamp)| match asset {
                Asset::Graphic(path) => stamp_of(folder, path) != **stamp,
                Asset::Math(_) => false,
            })
            .map(|(asset, _)| asset.clone())
            .collect();
        for asset in changed {
            self.stamps.remove(&asset);
            self.known.remove(&asset);
            self.ready.pictures.remove(&asset);
            self.ready.generation += 1;
        }
    }

    /// Queues the assets not asked for before.
    pub(crate) fn request(&mut self, wanted: Vec<Asset>) {
        for asset in wanted {
            if self.known.insert(asset.clone()) {
                self.queue.push_back(asset);
            }
        }
    }

    /// Collects a finished job and starts the next one. `folder` is the main file's folder;
    /// formulas run only with `compile` (builds approved), `start` gives their toolchain and macros.
    pub(crate) fn update(&mut self, ctx: &egui::Context, folder: Option<&Path>, compile: bool, start: impl FnOnce() -> (Toolchain, String)) {
        if self.root.as_deref() != folder {
            if let Some(job) = self.job.take() {
                job.cancel.store(true, Ordering::Relaxed);
            }
            *self = Self {
                root: folder.map(Path::to_path_buf),
                ready: Ready { generation: self.ready.generation + 1, ..Ready::default() },
                ..Self::default()
            };
        }
        if self.textures.len() > MAX_TEXTURES {
            // Old formulas pile up while one is edited; start over and keep only what is shown.
            self.textures.clear();
            self.known.clear();
            self.stamps.clear();
            self.ready.pictures.clear();
            self.ready.generation += 1;
        }
        if let Some(folder) = folder {
            self.look_at_figures(folder);
        }
        if let Some(job) = &self.job {
            match job.rx.try_recv() {
                Ok(result) => {
                    let asset = job.asset.clone();
                    self.job = None;
                    if let Ok(image) = result {
                        let texture = ctx.load_texture("typesetcraft-visual", image, TextureOptions::LINEAR);
                        let size = texture.size_vec2() / ctx.pixels_per_point();
                        self.ready.pictures.insert(asset, (texture.id(), size));
                        self.textures.push(texture);
                        self.ready.generation += 1;
                    }
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
                Err(TryRecvError::Disconnected) => self.job = None,
            }
        }
        // The next job it may run: a figure always, a formula only with builds approved.
        let Some(index) = self.queue.iter().position(|asset| compile || matches!(asset, Asset::Graphic(_))) else { return };
        let Some(asset) = self.queue.remove(index) else { return };
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (flag, repaint, pixels) = (cancel.clone(), ctx.clone(), ctx.pixels_per_point());
        match &asset {
            Asset::Math(formula) => {
                let (toolchain, macros) = start();
                let formula = formula.clone();
                std::thread::spawn(move || {
                    let result = typesetcraft_build::render_math(&toolchain, &formula, &macros, &flag)
                        .map_err(|error| error.to_string())
                        .and_then(|pdf| pdf.ok_or_else(|| "cancelled".to_owned()))
                        .and_then(|bytes| crate::math_preview::rasterize_at(&bytes, 1.4 * pixels))
                        .map(mask);
                    let _ = tx.send(result);
                    repaint.request_repaint();
                });
            }
            Asset::Graphic(path) => {
                let file = folder.and_then(|folder| resolve(folder, path));
                let base = folder.and_then(|folder| folder.canonicalize().ok());
                self.stamps.insert(asset.clone(), folder.and_then(|folder| stamp_of(folder, path)));
                std::thread::spawn(move || {
                    if flag.load(Ordering::Relaxed) {
                        return;
                    }
                    let result =
                        file.zip(base).ok_or_else(|| "figure not found".to_owned()).and_then(|(file, base)| load_figure(&base, &file, pixels));
                    let _ = tx.send(result);
                    repaint.request_repaint();
                });
            }
        }
        self.job = Some(Job { asset, cancel, rx });
    }
}

/// The file `\includegraphics{path}` means: as written, or with a readable extension added; only
/// inside `folder`.
fn resolve(folder: &Path, path: &str) -> Option<PathBuf> {
    let base = folder.canonicalize().ok()?;
    let written = folder.join(path);
    let candidates = std::iter::once(written.clone()).chain(READABLE.iter().map(|extension| written.with_extension(extension)));
    candidates.filter_map(|candidate| candidate.canonicalize().ok()).find(|candidate| candidate.is_file() && candidate.starts_with(&base)).filter(
        |file| {
            file.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| READABLE.contains(&extension.to_ascii_lowercase().as_str()))
        },
    )
}

/// A formula typeset black on white as a mask: white where the ink is, clear elsewhere, so the
/// editor draws it in the theme's text colour (a tint), never as a white card on a dark editor.
fn mask(image: ColorImage) -> ColorImage {
    let pixels = image
        .pixels
        .iter()
        .map(|pixel| {
            let ink = 255 - pixel.r().min(pixel.g()).min(pixel.b());
            crate::theme::ink(ink)
        })
        .collect();
    ColorImage { pixels, ..image }
}

/// When the file a figure names was last changed; `None` when there is none.
fn stamp_of(folder: &Path, path: &str) -> Option<SystemTime> {
    resolve(folder, path).and_then(|file| std::fs::metadata(file).ok()).and_then(|metadata| metadata.modified().ok())
}

/// A figure as an image: a PNG as is, a PDF's first page at screen resolution.
///
/// `file` was checked to lie inside `base` before; a folder on its way could have been swapped for
/// a link since. So the file is opened first, read through that handle, and kept only if what was
/// opened is still the file at a path inside `base` (same device and inode).
fn load_figure(base: &Path, file: &Path, pixels_per_point: f32) -> Result<ColorImage, String> {
    use std::io::Read as _;
    // A figure larger than this is not read: Visual shows a thumbnail, not the file.
    const LIMIT: u64 = 32 * 1024 * 1024;
    let handle = std::fs::File::open(file).map_err(|error| error.to_string())?;
    let opened = handle.metadata().map_err(|error| error.to_string())?;
    let now = file.canonicalize().map_err(|error| error.to_string())?;
    if !now.starts_with(base) || !same_file(&opened, &std::fs::metadata(&now).map_err(|error| error.to_string())?) {
        return Err("figure is outside the project".to_owned());
    }
    if opened.len() > LIMIT {
        return Err("figure too large".to_owned());
    }
    let mut bytes = Vec::with_capacity(opened.len() as usize);
    handle.take(LIMIT + 1).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err("figure too large".to_owned());
    }
    let pdf = file.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
    if pdf {
        return crate::math_preview::rasterize_at(&bytes, pixels_per_point);
    }
    // A small file can claim a huge picture: decoding stops past 8,192 pixels a side or 256 MiB.
    let jpeg = file.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("jpg") || extension.eq_ignore_ascii_case("jpeg"));
    let format = if jpeg { image::ImageFormat::Jpeg } else { image::ImageFormat::Png };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|error| error.to_string())?.to_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw()))
}

/// Whether two metadata describe the same file.
#[cfg(unix)]
fn same_file(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    a.dev() == b.dev() && a.ino() == b.ino()
}

/// Whether two metadata describe the same file: without inode numbers, by size and change time.
#[cfg(not(unix))]
fn same_file(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    a.len() == b.len() && a.modified().ok() == b.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_resolves_inside_the_project_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join("figs")).unwrap();
        std::fs::write(root.join("figs/plot.png"), b"x").unwrap();
        std::fs::write(dir.path().join("outside.png"), b"x").unwrap();
        std::fs::write(root.join("photo.jpg"), b"x").unwrap();
        assert_eq!(resolve(&root, "figs/plot").unwrap().file_name().unwrap(), "plot.png");
        assert_eq!(resolve(&root, "figs/plot.png").unwrap().file_name().unwrap(), "plot.png");
        assert!(resolve(&root, "../outside").is_none());
        assert_eq!(resolve(&root, "photo").unwrap().file_name().unwrap(), "photo.jpg");
    }

    #[test]
    fn a_jpeg_figure_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let picture = image::RgbImage::from_pixel(8, 6, image::Rgb([200, 40, 40]));
        picture.save(dir.path().join("photo.jpg")).unwrap();
        let base = dir.path().canonicalize().unwrap();
        let file = resolve(dir.path(), "photo").unwrap();
        let image = load_figure(&base, &file, 1.0).unwrap();
        assert_eq!(image.size, [8, 6]);
    }

    /// A file swapped for a link to one outside the project after the check is not read.
    #[cfg(unix)]
    #[test]
    fn a_figure_swapped_for_an_outside_file_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join("figs")).unwrap();
        let picture = image::RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]));
        picture.save(root.join("figs/plot.png")).unwrap();
        picture.save(dir.path().join("secret.png")).unwrap();
        let base = root.canonicalize().unwrap();
        let file = resolve(&root, "figs/plot").unwrap();
        assert!(load_figure(&base, &file, 1.0).is_ok());
        // The folder is replaced by a link to the outside between the check and the read.
        std::fs::remove_dir_all(root.join("figs")).unwrap();
        std::fs::create_dir(dir.path().join("elsewhere")).unwrap();
        std::fs::rename(dir.path().join("secret.png"), dir.path().join("elsewhere/plot.png")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("elsewhere"), root.join("figs")).unwrap();
        assert!(load_figure(&base, &file, 1.0).is_err());
    }
}
