//! The TC03 storage spike: ropey against the current `String` buffer.
//!
//! The oracle test is a normal check; the cost report is ignored. Numbers only decide whether to
//! migrate — they are not a speed claim, and the ASCII fixtures keep byte and char indices equal
//! so the comparison isolates storage movement, not UTF-8 conversion.

use std::hint::black_box;

struct Lcg(u64);

impl Lcg {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % bound.max(1)
    }
}

#[test]
fn rope_edits_match_the_string_oracle() {
    let mut random = Lcg(0x5eed);
    let mut text = String::from("abc def ghi\n");
    let mut rope = ropey::Rope::from_str(&text);
    for step in 0..500 {
        let len = text.len();
        let at = random.below(len + 1);
        match random.below(3) {
            0 if len < 200 => {
                text.insert_str(at, "x");
                rope.insert(at, "x");
            }
            1 if len > 0 => {
                let at = at.min(len - 1);
                text.remove(at);
                rope.remove(at..at + 1);
            }
            _ if len > 0 => {
                let at = at.min(len - 1);
                text.replace_range(at..at + 1, "Z");
                rope.remove(at..at + 1);
                rope.insert(at, "Z");
            }
            _ => {}
        }
        assert_eq!(rope.to_string(), text, "step {step}");
        assert_eq!(rope.len_bytes(), text.len());
    }
}

/// `cargo test --release -p typesetcraft-engine --test rope_bench -- --ignored --nocapture`
#[test]
#[ignore = "timing report, not a check"]
fn rope_and_string_edit_cost() {
    let line = "This paragraph cites \\cite{knuth84} and keeps writing ordinary prose here.\n";
    let operations = 1_000;
    for lines in [5_000usize, 50_000, 100_000] {
        let text: String = line.repeat(lines);
        let middle = text.len() / 2;
        let string = elapsed(|| {
            let mut buffer = text.clone();
            for _ in 0..operations {
                buffer.insert(middle, 'x');
                buffer.remove(middle);
            }
            black_box(buffer.len());
        });
        let rope = elapsed(|| {
            let mut buffer = ropey::Rope::from_str(&text);
            for _ in 0..operations {
                buffer.insert(middle, "x");
                buffer.remove(middle..middle + 1);
            }
            black_box(buffer.len_bytes());
        });
        println!(
            "{lines} lines ({} KiB): insert+remove middle ×{operations} — String {:.1} µs/op, Rope {:.1} µs/op",
            text.len() / 1024,
            string.as_secs_f64() * 1e6 / operations as f64,
            rope.as_secs_f64() * 1e6 / operations as f64,
        );
    }
}

fn elapsed(run: impl FnOnce()) -> std::time::Duration {
    let started = std::time::Instant::now();
    run();
    started.elapsed()
}
