//! Snapshot tests: screens rendered with wgpu (lavapipe on a machine without a GPU) and compared
//! with the PNGs in `crates/ui-egui/tests/snapshots/`. They catch visual regressions the AccessKit
//! tests cannot see: a colour, a radius, a gap that drifted.
//!
//! - A pixel counts as changed when a channel moved by more than [`CHANNEL`]; a snapshot fails when
//!   more than [`SHARE`] of its pixels changed. Identical runs change 0 pixels; turning the control
//!   radius from 6 to 3 changed 74–92 of 1.28 M, so the limit (~25) catches that and still allows a
//!   few pixels of driver noise.
//! - On a failure the new picture is written next to the old one as `<name>.new.png`.
//! - `UPDATE_SNAPSHOTS=1 cargo test -p typesetcraft-ui-egui snapshot` writes new baselines; review
//!   them like code.
//! - Without a Vulkan driver the render fails and the test is skipped with a message, unless
//!   `REQUIRE_SNAPSHOTS=1` (set in CI, which installs lavapipe) makes that an error.

use std::path::PathBuf;

/// The largest change of one channel (0–255) that still counts as the same pixel.
const CHANNEL: u8 = 40;
/// The share of pixels allowed to change.
const SHARE: f64 = 0.00002;

/// A context set up exactly as the app sets up its own: runtime, fonts, theme, icons.
pub(crate) fn context() -> egui::Context {
    crate::icons::install();
    let ctx = crate::fonts::test_context();
    crate::theme::install(&ctx);
    ctx
}

/// Held for the whole life of every wgpu test harness, so only one renders at a time. Several at
/// once on lavapipe (CI's software Vulkan) now and then crashed the test process with SIGSEGV,
/// failing a whole `cargo test` run with no test at fault. Declare it before the harness, so it is
/// released after the harness is dropped. A test that panicked while holding it does not block
/// the others.
pub(crate) fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());
    GPU.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Renders the harness's last frame, or `None` when this machine cannot render (no Vulkan).
pub(crate) fn render<State>(harness: &mut egui_kittest::Harness<'_, State>) -> Option<image::RgbaImage> {
    match harness.render() {
        Ok(image) => Some(image),
        Err(error) if std::env::var_os("REQUIRE_SNAPSHOTS").is_none() => {
            eprintln!("snapshot skipped, no renderer: {error}");
            None
        }
        Err(error) => panic!("snapshot renderer unavailable: {error}"),
    }
}

/// Compares `image` with the stored snapshot `name`, or stores it when asked to.
pub(crate) fn compare(name: &str, image: &image::RgbaImage) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots");
    let path = dir.join(format!("{name}.png"));
    let fresh = dir.join(format!("{name}.new.png"));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::create_dir_all(&dir).expect("snapshot directory");
        // Two tests store `editor-dark` (TextEdit and the line editor must match), and the test
        // runner runs them at once: writing in place interleaved their bytes into a PNG with a bad
        // CRC. Each writes a file of its own and renames it over the snapshot, which is atomic.
        let temp = dir.join(format!("{name}.{:?}.tmp.png", std::thread::current().id()).replace(['(', ')'], ""));
        image.save(&temp).expect("write snapshot");
        std::fs::rename(&temp, &path).expect("replace snapshot");
        let _ = std::fs::remove_file(&fresh);
        return;
    }
    let Ok(expected) = image::open(&path) else {
        image.save(&fresh).expect("write new snapshot");
        panic!("no snapshot {name}; review {} and run with UPDATE_SNAPSHOTS=1 to accept it", fresh.display());
    };
    let expected = expected.to_rgba8();
    let changed = if expected.dimensions() == image.dimensions() {
        expected.pixels().zip(image.pixels()).filter(|(a, b)| a.0.iter().zip(b.0.iter()).any(|(x, y)| x.abs_diff(*y) > CHANNEL)).count()
    } else {
        usize::MAX
    };
    let total = (image.width() * image.height()) as usize;
    if changed > (total as f64 * SHARE) as usize {
        image.save(&fresh).expect("write new snapshot");
        panic!(
            "snapshot {name} changed ({} of {total} pixels; sizes {:?} → {:?}); compare {} with {}, then run with UPDATE_SNAPSHOTS=1 if the change is intended",
            if changed == usize::MAX { "all".to_owned() } else { changed.to_string() },
            expected.dimensions(),
            image.dimensions(),
            path.display(),
            fresh.display()
        );
    }
    let _ = std::fs::remove_file(&fresh);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gallery(theme: egui::Theme, name: &str) {
        let _gpu = gpu_lock();
        let mut gallery = crate::gallery::Gallery::default();
        let mut harness = egui_kittest::Harness::builder()
            .with_context(context())
            .with_size(egui::vec2(1280.0, 1000.0))
            .with_theme(theme)
            .wgpu()
            .build_ui(|ui| gallery.show(ui));
        // craft-ui reads the theme from its per-frame input, as the app's `raw_input_hook` gives
        // it; without this its controls draw in the light style whatever the egui theme.
        for _ in 0..6 {
            crate::fonts::craft_input(&harness.ctx);
            // Fixed steps: the spinner and progress bar animate, deterministically.
            harness.step();
        }
        if let Some(image) = render(&mut harness) {
            compare(name, &image);
        }
    }

    #[test]
    fn snapshot_gallery_dark() {
        gallery(egui::Theme::Dark, "gallery-dark");
    }

    #[test]
    fn snapshot_gallery_light() {
        gallery(egui::Theme::Light, "gallery-light");
    }
}
