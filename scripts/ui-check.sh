#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
src=crates/ui-egui/src

# Colours must live in the token file, not in feature code.
matches=$(grep -rnE 'Color32::from_[a-z_]+\(' "$src" --include='*.rs' | grep -v "^$src/theme.rs:" || true)
if [ -n "$matches" ]; then
  printf '%s\n' "$matches"
  echo 'raw colour outside crates/ui-egui/src/theme.rs' >&2
  exit 1
fi

# Ratchet (docs/UI-PLAN.vi.md §8): screens move onto the kit, so each count may only fall. A rise
# fails; a fall asks for the baseline in scripts/ui-baseline.txt to be lowered to match.
count() { # pattern, files allowed to use it (basenames, space separated)
  pattern=$1
  allowed=$2
  grep -rnE "$pattern" "$src" --include='*.rs' | while IFS=: read -r file _; do
    name=$(basename "$file")
    case " $allowed " in *" $name "*) ;; *) echo "$file" ;; esac
  done | wc -l | tr -d ' '
}
failed=0
while read -r name allowed pattern; do
  case "$name" in '' | '#'*) continue ;; esac
  allowed=$(echo "$allowed" | tr ',' ' ')
  now=$(count "$pattern" "$allowed")
  limit=$(grep -E "^$name=" scripts/ui-baseline.txt | cut -d= -f2)
  if [ "$now" -gt "$limit" ]; then
    echo "ui ratchet: $name rose to $now (baseline $limit); use the kit instead" >&2
    failed=1
  elif [ "$now" -lt "$limit" ]; then
    echo "ui ratchet: $name fell to $now; lower $name in scripts/ui-baseline.txt" >&2
  fi
done <<'RULES'
# name             files that may use it         pattern
raw_widgets        components.rs,widgets.rs      ui\.(small_)?button\(|\bButton::new\(|selectable_label|CollapsingHeader|ui\.separator\(\)
radius_literals    theme.rs,widgets.rs           corner_radius\([0-9]|CornerRadius::same\([0-9]
spacing_literals   theme.rs,components.rs        Margin::(same|symmetric)\([0-9]|add_space\([0-9]
font_sizes         theme.rs,fonts.rs             \.size\([0-9]
raw_inputs         components.rs,widgets.rs      TextEdit::singleline|ComboBox::|egui::Checkbox|Checkbox::without_text|egui::Slider|Slider::new\(
RULES
# Translations nobody asks for: every key of the Vietnamese catalogue must appear in the source
# (as written, or with its backslashes and quotes escaped in a Rust string).
catalogue=crates/ui-egui/i18n/vi/typesetcraft.tsv
unused=$(grep -v '^@' "$catalogue" | cut -f2 | while IFS= read -r key; do
  [ -z "$key" ] && continue
  escaped=$(printf '%s' "$key" | sed 's/\\/\\\\/g; s/"/\\"/g')
  grep -rqF -- "$key" crates/*/src apps/*/src || grep -rqF -- "$escaped" crates/*/src apps/*/src || printf '  %s\n' "$key"
done)
if [ -n "$unused" ]; then
  printf 'unused translation rows in %s:\n%s\n' "$catalogue" "$unused" >&2
  failed=1
fi
[ "$failed" -eq 0 ] || exit 1

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
