//! Page-1 thumbnails for the dashboard's project list. A project's PDF (the newest `.pdf` beside a
//! `.tex` or `.typ` of the same name at its root) is rendered small on a worker thread, one at a
//! time, and kept as PNG in the user's state folder, keyed by the PDF's path, size and time, so a
//! later start shows it without rendering again.

use std::{
    collections::{HashMap, VecDeque},
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::{Duration, Instant, SystemTime},
};

use egui::{ColorImage, TextureHandle, TextureOptions};

/// The thumbnail's width in pixels (it is drawn at 28 points; twice that for sharp HiDPI).
const WIDTH: f32 = 56.0;

/// Which PDF a thumbnail was made from, and when that file last changed.
type Stamp = Option<(PathBuf, SystemTime)>;

enum State {
    Waiting,
    Ready(TextureHandle, Stamp),
    /// No PDF, or it could not be read.
    Missing(Stamp),
}

/// What a worker sends back: the thumbnail (none without a PDF) and the PDF it was made from.
type Made = (Option<ColorImage>, Stamp);

/// How often the listed projects' PDFs are looked at for a new build.
const LOOK_EVERY: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Thumbnails {
    states: HashMap<PathBuf, State>,
    queue: VecDeque<PathBuf>,
    job: Option<(PathBuf, Receiver<Made>)>,
    /// Where rendered thumbnails are kept between runs.
    pub cache: Option<PathBuf>,
    /// When the PDFs were last looked at.
    looked: Option<Instant>,
}

impl Thumbnails {
    /// The thumbnail of the project at `root`, asking for it the first time.
    pub(crate) fn get(&mut self, root: &Path) -> Option<&TextureHandle> {
        if !self.states.contains_key(root) {
            self.states.insert(root.to_path_buf(), State::Waiting);
            self.queue.push_back(root.to_path_buf());
        }
        match self.states.get(root) {
            Some(State::Ready(texture, _)) => Some(texture),
            _ => None,
        }
    }

    /// Whether the thumbnail of `root` is still being made.
    pub(crate) fn waiting(&self, root: &Path) -> bool {
        matches!(self.states.get(root), Some(State::Waiting))
    }

    /// Forgets every thumbnail (the list was refreshed: PDFs may have changed).
    pub(crate) fn refresh(&mut self) {
        self.states.clear();
        self.queue.clear();
    }

    /// Collects a finished thumbnail and starts the next.
    pub(crate) fn update(&mut self, ctx: &egui::Context) {
        if let Some((root, rx)) = &self.job {
            match rx.try_recv() {
                Ok((image, stamp)) => {
                    let state = match image {
                        Some(image) => State::Ready(ctx.load_texture("typesetcraft-thumbnail", image, TextureOptions::LINEAR), stamp),
                        None => State::Missing(stamp),
                    };
                    self.states.insert(root.clone(), state);
                    self.job = None;
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
                Err(TryRecvError::Disconnected) => self.job = None,
            }
        }
        self.look_for_new_builds(ctx);
        let Some(root) = self.queue.pop_front() else { return };
        let (tx, rx) = channel();
        let (cache, repaint) = (self.cache.clone(), ctx.clone());
        let worker_root = root.clone();
        std::thread::spawn(move || {
            let stamp = stamp_of(&worker_root);
            let _ = tx.send((make(&worker_root, cache.as_deref()), stamp));
            repaint.request_repaint();
        });
        self.job = Some((root, rx));
    }
}

impl Thumbnails {
    /// Every few seconds, a project whose PDF changed (built again, or built for the first time)
    /// gets a new thumbnail; the old one stays until the new one is ready.
    fn look_for_new_builds(&mut self, ctx: &egui::Context) {
        if self.looked.is_some_and(|looked| looked.elapsed() < LOOK_EVERY) {
            ctx.request_repaint_after(LOOK_EVERY);
            return;
        }
        self.looked = Some(Instant::now());
        ctx.request_repaint_after(LOOK_EVERY);
        let changed: Vec<PathBuf> = self
            .states
            .iter()
            .filter(|(root, state)| match state {
                State::Ready(_, stamp) | State::Missing(stamp) => stamp_of(root) != *stamp,
                State::Waiting => false,
            })
            .map(|(root, _)| root.clone())
            .collect();
        for root in changed {
            if let Some(State::Missing(_)) = self.states.get(&root) {
                self.states.insert(root.clone(), State::Waiting);
            } else if let Some(State::Ready(_, stamp)) = self.states.get_mut(&root) {
                // Keep showing the old picture; mark it current so it is not asked for twice.
                *stamp = stamp_of(&root);
            }
            if !self.queue.contains(&root) {
                self.queue.push_back(root);
            }
        }
    }
}

/// Which PDF `root` builds and when it last changed.
fn stamp_of(root: &Path) -> Stamp {
    let pdf = output_pdf(root)?;
    let modified = std::fs::metadata(&pdf).and_then(|metadata| metadata.modified()).ok()?;
    Some((pdf, modified))
}

/// The PDF a project builds: the newest `.pdf` at its root whose name a `.tex` or `.typ` shares.
pub(crate) fn output_pdf(root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pdf")))
        .filter(|pdf| ["tex", "typ"].iter().any(|source| pdf.with_extension(source).is_file()))
        .max_by_key(|pdf| std::fs::metadata(pdf).and_then(|metadata| metadata.modified()).ok())
}

/// The thumbnail of `root`'s PDF: from the cache when it is there, else rendered and cached.
fn make(root: &Path, cache: Option<&Path>) -> Option<ColorImage> {
    // A PDF larger than this gets no thumbnail; the list stays quick.
    const LIMIT: u64 = 64 * 1024 * 1024;
    let pdf = output_pdf(root)?;
    let metadata = std::fs::metadata(&pdf).ok()?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (&pdf, metadata.len(), metadata.modified().ok()).hash(&mut hasher);
    let cached = cache.map(|cache| cache.join(format!("{:016x}.png", hasher.finish())));
    if let Some(file) = &cached
        && let Ok(image) = image::open(file)
    {
        let image = image.to_rgba8();
        return Some(ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw()));
    }
    let bytes = std::fs::read(&pdf).ok()?;
    let image = crate::math_preview::rasterize_width(&bytes, WIDTH).ok()?;
    if let Some(file) = &cached {
        let _ = std::fs::create_dir_all(file.parent()?);
        let pixels: Vec<u8> = image.pixels.iter().flat_map(|pixel| pixel.to_array()).collect();
        if let Some(png) = image::RgbaImage::from_raw(image.size[0] as u32, image.size[1] as u32, pixels) {
            let _ = png.save(file);
        }
    }
    Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_pdf_is_the_one_a_source_names() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.tex"), "x").unwrap();
        std::fs::write(dir.path().join("main.pdf"), "x").unwrap();
        std::fs::write(dir.path().join("figure.pdf"), "x").unwrap();
        assert_eq!(output_pdf(dir.path()).unwrap().file_name().unwrap(), "main.pdf");
        assert!(output_pdf(&dir.path().join("missing")).is_none());
    }

    /// The checkout's built sample; the per-user sample copy has no PDF, and CI has none either.
    fn checkout_sample() -> Option<std::path::PathBuf> {
        let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sample/hello");
        output_pdf(&sample).map(|_| sample)
    }

    /// End to end with the sample's PDF when a build has made one: rendered, then read from the
    /// cache.
    #[test]
    fn a_thumbnail_is_rendered_once_and_then_read_from_the_cache() {
        let Some(root) = checkout_sample() else { return };
        let cache = tempfile::tempdir().unwrap();
        let first = make(&root, Some(cache.path())).unwrap();
        assert_eq!(first.size[0], WIDTH as usize);
        assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 1);
        let again = make(&root, Some(cache.path())).unwrap();
        assert_eq!(again.size, first.size);
    }

    /// A PDF built while the list is open gets a thumbnail without leaving the list.
    #[test]
    fn a_new_build_is_noticed_while_the_list_is_open() {
        let Some(sample) = checkout_sample() else { return };
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.tex"), "x").unwrap();
        let ctx = egui::Context::default();
        let mut thumbnails = Thumbnails::default();
        let wait = |thumbnails: &mut Thumbnails| {
            for _ in 0..200 {
                thumbnails.update(&ctx);
                if thumbnails.job.is_none() && thumbnails.queue.is_empty() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        assert!(thumbnails.get(dir.path()).is_none());
        wait(&mut thumbnails);
        assert!(matches!(thumbnails.states.get(dir.path()), Some(State::Missing(None))));
        // The project is built: its PDF appears; the next look finds it.
        std::fs::copy(output_pdf(&sample).unwrap(), dir.path().join("main.pdf")).unwrap();
        thumbnails.looked = None;
        wait(&mut thumbnails);
        assert!(thumbnails.get(dir.path()).is_some());
    }
}
