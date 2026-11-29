//! A frame-time overlay for debug builds (`F9`): CPU time of the last frame, p95 and worst of the
//! last 120 frames, and how many frames ran in the last second. It never requests a repaint itself,
//! so an idle window shows 0 frames per second.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const SAMPLES: usize = 120;

#[derive(Default)]
pub(crate) struct PerfHud {
    visible: bool,
    /// CPU time of recent frames, in milliseconds.
    times: VecDeque<f32>,
    /// When recent frames started.
    starts: VecDeque<Instant>,
}

impl PerfHud {
    /// Records one frame that started at `start` and took until now.
    pub(crate) fn record(&mut self, start: Instant) {
        let now = Instant::now();
        self.times.push_back((now - start).as_secs_f32() * 1000.0);
        self.starts.push_back(start);
        while self.times.len() > SAMPLES {
            self.times.pop_front();
        }
        while self.starts.front().is_some_and(|first| now - *first > Duration::from_secs(1)) {
            self.starts.pop_front();
        }
    }

    /// (last, p95, worst) in milliseconds, and frames in the last second.
    pub(crate) fn stats(&self) -> (f32, f32, f32, usize) {
        let last = self.times.back().copied().unwrap_or_default();
        let mut sorted: Vec<f32> = self.times.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let p95 = sorted.get((sorted.len() * 95 / 100).min(sorted.len().saturating_sub(1))).copied().unwrap_or_default();
        let worst = sorted.last().copied().unwrap_or_default();
        (last, p95, worst, self.starts.len())
    }

    /// Toggles with `F9` in debug builds and draws the overlay when shown.
    pub(crate) fn show(&mut self, ctx: &egui::Context) {
        if !cfg!(debug_assertions) {
            return;
        }
        if ctx.input(|input| input.key_pressed(egui::Key::F9)) {
            self.visible = !self.visible;
        }
        if !self.visible {
            return;
        }
        let (last, p95, worst, fps) = self.stats();
        // Debug-only overlay: plain text, not translated.
        let text = format!("frame {last:.2} ms · p95 {p95:.2} · max {worst:.2} · {fps} fps");
        egui::Area::new(egui::Id::unique("typesetcraft-perf"))
            .order(egui::Order::Debug)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-8.0, 40.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(egui::RichText::new(text).text_style(crate::fonts::code_small())));
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_report_last_p95_and_worst() {
        let mut hud = PerfHud::default();
        for ms in 1..=100 {
            hud.times.push_back(ms as f32);
        }
        let (last, p95, worst, _) = hud.stats();
        assert_eq!((last, p95, worst), (100.0, 96.0, 100.0));
        // Only the last 120 samples are kept.
        for _ in 0..200 {
            hud.record(Instant::now());
        }
        assert_eq!(hud.times.len(), SAMPLES);
    }
}
