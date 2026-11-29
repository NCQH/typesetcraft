# Design system TypesetCraft

**Cập nhật:** 2026-11-29. Quy tắc bắt buộc cho mọi UI: màu, kích thước, chữ, icon, widget, bàn
phím và accessibility. Việc sẽ làm ở [UI-PLAN.vi.md](UI-PLAN.vi.md).

## 1. Nguyên tắc

1. **Một nguồn màu:** chỉ `crates/ui-egui/src/theme.rs` tạo `Color32`; `scripts/ui-check.sh` chặn
   màu thô ở nơi khác.
2. **Semantic:** dùng `theme::tokens(ui)` theo vai trò (lớp, chữ, trạng thái), không theo tên màu.
3. **Một bộ widget:** nút, badge, dialog từ `craft-ui` (qua `components.rs`/`icons.rs`); rail,
   tab, row, toggle tự vẽ trong `widgets.rs`. Màn hình không tự dựng widget riêng.
4. **Bàn phím và AccessKit** cho mọi control: focus, Enter/Space, tên, role, trạng thái.
5. **Hai theme** sáng/tối luôn được kiểm tra cùng nhau.
6. **Không sao chép** code, logo, màu hay asset của Overleaf/TexCraft; chỉ học bố cục.
7. **Chuỗi** đi qua `i18n::t`/`i18n::tf`; thêm dòng tiếng Việt vào
   `crates/ui-egui/i18n/vi/typesetcraft.tsv`, thiếu thì hiện tiếng Anh.

## 2. Màu (`theme::Tokens`)

Lấy từ `craft-theme` (theme mặc định của suite, Compact, chữ Small). Chỉ `theme.rs` biết giá trị.

### 2.1. Bốn lớp nền

| Lớp | Dùng cho | Dark | Light |
|---|---|---|---|
| `frame` | Nền cửa sổ, top bar, rail, status bar, khe giữa pane, tab đang mở | `surface.background` | `surface.panel` |
| `surface` | Side panel, editor, toolbar, card, bảng dashboard, sidebar dashboard | `surface.canvas` | `surface.sunken` (trắng) |
| `canvas` | Nền sau trang PDF | `surface.canvas` | `surface.canvas` |
| `raised` | Menu, popup, dialog, toast, xem trước công thức | `surface.raised` | `surface.sunken` + viền + bóng |

### 2.2. Đường kẻ, chữ, trạng thái

| Token | Dùng cho | Nguồn |
|---|---|---|
| `separator` | Đường kẻ giữa vùng, viền card/menu | dark `surface.panel`, light `line.border` |
| `divider` | Đường kẻ trên lớp nổi: dưới tiêu đề và giữa cột của hộp thoại, vạch ngăn menu (ở theme tối `separator` trùng màu `raised`) | `line.divider` |
| `control_border` | Viền field, checkbox, stroke khi hover | dark `text.muted`, light `text.faint` |
| `text_primary` / `text_secondary` / `text_muted` | Chữ chính / phụ và gợi ý / mờ | `text.normal` / `muted` / `faint` |
| `accent`, `on_accent` | Nút chính và chữ trên nó | `accent.strong`, `text.on_strong` |
| `accent_text` | Icon chọn, thanh chọn, link | `accent.text` |
| `hover`, `pressed`, `selected` | Trạng thái item (mờ, dùng được trên mọi lớp) | `text.normal`/`accent.strong` pha alpha |
| `success`, `warning`, `error` | Build, diagnostic, toast | `status.*.fg` |
| `focus_ring` | Vòng focus 2 px | `line.focus` |

Màu chuyên dụng có hàm riêng trong `theme.rs`: palette cú pháp, trang PDF, highlight tìm kiếm PDF,
selection/SyncTeX, dòng hiện tại và gutter của editor.

### 2.3. Contrast (test `tokens_meet_contrast_on_every_layer`, cả hai theme)

- `text_primary`, `text_secondary` ≥ 4.5:1 trên bốn lớp; `control_border` ≥ 3:1 trên bốn lớp.
- Chữ ≥ 4.5:1 và `accent_text` ≥ 3:1 trên nền `selected`/`pressed` phủ lên `frame` và `surface`.
- `success`/`warning`/`error` ≥ 4.5:1 trên `raised`; `on_accent` ≥ 4.5:1 trên `accent`.
- `separator` ≥ 1.15:1 trên `frame`/`surface`; `surface`, `raised`, `selected` tách khỏi nền ≥ 1.1:1.
- Palette cú pháp có test riêng. Thêm màu mới thì thêm assertion.

## 3. Kích thước, khoảng cách, chữ

Mọi kích thước là bội của **lưới 4 px** (`theme::size::UNIT`). Thanh giữ chiều cao cố định.

| `theme::size` | Giá trị | Dùng cho |
|---|---|---|
| `TOP_BAR` / `TAB_BAR` | 32 / 32 | Menu + tên project; hàng tab |
| `TOOLBAR` | 36 | Toolbar editor và toolbar PDF (bằng nhau) |
| `STATUS_BAR` | 24 | Status bar |
| `RAIL` / `RAIL_BUTTON` | 48 / 36 | Rail trái và ô mỗi nút (vùng bấm ≥ 24) |
| `ROW` | 28 | Hàng cây file, outline, danh sách |
| `SIDE_PANEL` / `PDF_PANE` | 248 / 480 | Chiều rộng mặc định, kéo được |
| `PAD` | 8 | Đệm ngang trong panel/toolbar |

- **Spacing** (`theme::spacing`): 2, 4, 8, 12, 16, 24. Item spacing mặc định (8, 6).
- **Radius** (`theme::radius`): `SM 4` vật nhỏ, `MD 6` control, `CONTAINER 8` pane/card/bảng,
  `FLOATING 8` menu/popup/toast, `DIALOG 12`. Góc của widget egui (nút, menu, cửa sổ) đặt trong
  `theme::install`.
- **Độ nổi** (`theme::elevation`): chỉ hai bóng — `floating` (y 4, blur 12) cho menu/popup/toast,
  `dialog` (y 12, blur 32). Card và pane không có bóng.
- **Chuyển động** (`theme::motion`): `FAST 0.1 s` hover/nhấn, `MEDIUM 0.12 s` mở menu/thư mục
  (`animation_time` của egui), `PANEL 0.16 s`. Hover của widget tự vẽ mờ dần bằng `FAST`.
- **Chữ** (`fonts.rs`, cỡ từ `theme::text`):

  | `TextStyle` | Font | Cỡ |
  |---|---|---|
  | `Heading` (`fonts::HEADING`) | Inter SemiBold | 24 |
  | `fonts::title()` | Inter SemiBold | 16 |
  | `Body` | Inter Regular | 13 |
  | `fonts::label()`, `Button` | Inter Medium | 13 |
  | `Small` | Inter Regular | 12 |
  | `Monospace` | JetBrains Mono | 13 (editor chỉnh 10–22) |
  | `fonts::code_small()` | JetBrains Mono | 12 |

  `theme::text::MICRO 10` chỉ cho số trong badge và số trang dưới thumbnail. Không gọi
  `.size(..)` ở màn hình; dùng `.text_style(..)`, `.small()`, `fonts::semibold(..)`.
- **Control** cao `size::CONTROL 28` (`interact_size`); thanh cuộn ẩn khi nghỉ, mờ 35% gần con trỏ.
  `ui.horizontal` lấy chiều cao này làm tối thiểu: vùng là dòng chữ (diff, log) đặt lại
  `interact_size.y` bằng chiều cao dòng.
- Đường phân cách là kẻ mảnh 1 px (`theme::rule`, `theme::bottom_rule`), không dùng
  `ui.separator()`.

## 4. Icon

- **Material Symbols Outlined** (Apache-2.0), 44 SVG trong `crates/ui-egui/icons/material/`, đăng ký
  thành app icon set của craft-ui với tiền tố `ms_` (`icons::install`). Nguồn ghi ở `ATTRIBUTION.md`.
- `icons.rs` đặt tên theo nghĩa (`FILE`, `FOLDER`, `BUILD`, `SEARCH`…); test
  `every_icon_exists_in_the_craft_ui_set` chặn tên sai.
- `icons::icon_button` 24×24, bắt buộc label (tooltip + AccessKit, mô tả hành động).
- Widget tự vẽ dùng `widgets::paint_symbol` (qua `craft_ui::primitives::paint_icon`), cỡ tuỳ ý:
  rail 20, row 16, đóng tab 14.

## 5. Widget

Bộ component ("kit") ở `components.rs`; mọi màn hình chỉ dùng kit và các widget điều hướng ở
`widgets.rs`. Xem tất cả, mọi trạng thái, ở cả hai theme: `cargo run -p typesetcraft -- --gallery`
(`gallery.rs`, màn hình dành cho developer, không dịch).

| Kit (`components::`) | Nguồn | Dùng cho |
|---|---|---|
| `button`, `button_with` (`Kind::Primary/Secondary/Ghost/Danger`, `Density::Compact/Regular`, icon, enabled) | craft-ui `Button` | Mọi nút có chữ; `primary_button`/`secondary_button`/`danger_button` gọi qua đây |
| `split_button`, `split_button_icon` | craft-ui `SplitButton` | Compile ▾ (entry đánh dấu được, heading, separator) |
| `segmented` | craft-ui `Segmented` | Bộ lọc mức độ trong Problems |
| `switch` / `checkbox` | craft-ui `Switch` / `Checkbox` | Cài đặt áp dụng ngay / chọn trong form, danh sách |
| `check` | craft-ui `Checkbox` không chữ | Ô chọn của một dòng bảng; tên đọc cho trình đọc màn hình do nơi gọi đưa |
| `text_field` | craft-ui `TextField` | Ô nhập đơn giản; ô tìm kiếm là `field` với `search: true` |
| `field` + `FieldOptions` | craft-ui `TextField` | Mọi ô nhập khác: placeholder, rộng hết hàng (`fill`) hoặc rộng cố định (`width`), lấy focus, chữ đơn cách (`mono`); trả về `submitted` (Enter) và `changed` |
| `select` | craft-ui `Select` | Mọi danh sách thả xuống (Settings, ngôn ngữ chính tả); rộng bằng mục dài nhất và ít nhất một độ dài field, nên các ô trong một cột thẳng hàng |
| `widgets::split_action` | vẽ tay theo token | Nút Compile: viên thuốc accent cao `size::SLIM` (24), icon + chữ, vạch kẻ hết chiều cao, phần mũi tên 26 px mở menu craft-ui; hover và nhấn riêng từng phần |
| `widgets::count_over` | vẽ tay | Số lỗi/cảnh báo đè lên góc nút log |
| `menu_button` | craft-ui `Button` + `trailing_icon` | Nút yên mở menu (zoom, mức heading): chữ rồi icon mũi tên, không dùng ký tự ▾; `room_for` giữ độ rộng |
| `widgets::toolbar_switch` | vẽ tay | Công tắc 2–4 lựa chọn trong thanh công cụ (Code/Visual): rãnh viên thuốc cao `size::SWITCH`, tự đo chữ nên không bị cắt, mỗi ô là radio cho AccessKit |
| `select_with(.., fill)` | craft-ui `Select` | Select lấp đầy cột control của một dòng Settings, để select và field chung hai mép |
| `badge` (`Tone`), `count_badge` | craft-ui `Badge` | Trạng thái, tag, số đếm (`99+`) |
| `progress`, `spinner` | craft-ui | Tiến độ, đang chạy |
| `kbd` | tự vẽ từ token | Phím tắt dạng phím: nền `frame`, viền control nhạt, cạnh dưới đậm hơn |
| `switch_named` | craft-ui `Switch` | Công tắc không chữ trong một dòng Settings; tên đọc bằng trình đọc màn hình là tiêu đề dòng |
| `dialog_footer`, `dialogs::AppDialog` | craft-ui `Button`, `DialogHost` | Dialog |
| `section_title`, `card`, `empty_state`, `empty_state_with`, `skeleton` | tự vẽ từ token | Tiêu đề nhóm, vùng chứa, trạng thái rỗng (một hoặc nhiều hành động), đang tải |
| `problem_card` | `card` + `badge` | Một lỗi build: mức độ, file:dòng, thông điệp, chi tiết; cả thẻ là một nút |
| `chip` | tự vẽ (egui) | Gợi ý lệnh khi gõ; focus theo id egui |
| `brand_mark` | tự vẽ từ token | Logo "T", ô vuông 24 px |
| `menu_item`, `menu_item_key`, `menu_check`, `menu_radio`, `menu_separator`, `menu_heading`, `chord` | tự vẽ từ token | Mọi hàng trong menu: nhãn, cột dấu tick/chấm, phím tắt theo nền tảng (`chord("S")` = Ctrl+S / ⌘S); role MenuItem/MenuItemCheckBox/MenuItemRadio |

| Điều hướng (`widgets::`) | Dùng cho |
|---|---|
| `rail_tab` / `rail_button` | Rail: đổi side panel (Tab) / mở view khác (Button) |
| `editor_tab` | Tab file; nút đóng riêng; chấm = chưa lưu |
| `row` / `row_with_role` / `disclosure_row` / `persisted_disclosure` | Cây file (TreeItem), outline, nav dashboard, file History |
| `toggle_icon` | Bật/tắt trên toolbar PDF |
| `KeyNav` | Phím mũi tên cho danh sách/cây |
| `icons::icon_button` | Nút chỉ có icon (craft-ui `IconButton`) |

**Trạng thái chung:** hover, nhấn, chọn lấy từ `state.hover/pressed/selected` của craft-theme —
cùng màu với control của craft-ui, nên hàng đang chọn và đoạn đang chọn của segmented trông như
nhau (xám trung tính). Màu nhấn chỉ xuất hiện ở thanh chọn 3 px (`accent_text`: cạnh trái cho
rail/row, cạnh dưới cho tab) và icon đang chọn. Chữ của item sáng lên `text_primary` khi chọn hoặc
có con trỏ. Focus = vòng `focus_ring` 2 px. AccessKit báo chọn bằng `selected`.

**Click:** nút của kit và `icons::icon_button` trả `ButtonOutput` của craft-ui; gọi `.clicked()`
trên nó (tính cả Enter, Space, AccessKit), không gọi trên `.response`. Menu mở từ nút kit dùng
`components::menu_for(&button)`. Escape cấp cửa sổ đọc bằng `widgets::escape_pressed`.

**Toolbar:** nhóm cách nhau bằng `theme::vrule`; nhóm cần giữ thứ tự trong layout phải-sang-trái
dùng `widgets::fitted`.

**Hình dạng (theo Overleaf, đo từ CSS của họ 2026-11-28):** nút có chữ là viên thuốc (Primary,
Secondary, Danger, Ghost, thanh Compile 24 px với phần mũi tên 26 px và vạch kẻ hết chiều cao); công
tắc toolbar (Code | Visual) là rãnh viên thuốc 26 px, phần chọn màu nhấn. Mọi thứ khác bo
`radius::MD` = 4 px: field, select, nút icon (vùng hover của craft-ui theo bán kính nút), tab, row,
ô số trang. Badge trạng thái (main, LaTeX, Built, số lỗi trên nút log) và rãnh switch là viên thuốc
(`radius::PILL`). Card/pane `CONTAINER 8` (Overleaf để phẳng; ở
đây bo theo yêu cầu kiểu VS Code); menu/toast `FLOATING 8`; dialog `DIALOG 12`. craft-ui nhận quy
tắc qua `theme::root_env` (`RadiusOffset` +1 cho control 3 → 4 px).

**`KeyNav`:** đăng ký từng hàng theo thứ tự hiển thị, rồi `finish`. ↑/↓ từng hàng, Home/End
đầu/cuối, → mở thư mục hoặc vào con đầu, ← đóng thư mục hoặc về cha; hàng nhận focus tự cuộn vào
tầm nhìn.

**Không còn widget egui thô trong màn hình:** ratchet ở `scripts/ui-check.sh` khoá ở 0.

### 5.1. Quy tắc theo loại

- **Nút:** disabled vẫn đọc được; hành động phá huỷ dùng `danger_button` và luôn xác nhận.
- **Field:** label luôn hiện phía trên; placeholder chỉ là ví dụ; lỗi = chữ `error` + live region.
- **Dialog:** tiêu đề nhìn thấy; focus vào control đầu; Tab giữ trong dialog; Esc đóng nếu không
  mất dữ liệu; không chồng dialog.

## 6. Bố cục

### 6.1. Dashboard

Menu File/Edit/Help. Sidebar (`surface`): All projects, Templates, Workspace, Archive, Trash, tag;
Open folder… và Open sample ở đáy. Nội dung trên `frame`: tiêu đề `HEADING`, ô tìm kiếm, nút
New project, bảng project dạng card `surface` (chọn, tên + đường dẫn, sửa lần cuối, menu ⋯).

### 6.2. Editor

```text
┌ top bar: File Edit View Insert Format Help │ tên project ▾ │ History  Layout ┐
│rail│ side panel        │ tab │ toolbar          │ Compile ▾ … trang  zoom │
│    │ cây file          │ editor Code / Visual  │ PDF trên canvas          │
│    │ ▸ File outline    │                       │                          │
└ status bar: trạng thái biên dịch │ Ln, Col │ số từ │ engine ┘
```

- Thanh công cụ: lề hai bên `size::PAD`, 4 px giữa các nút trong một nhóm, `theme::vrule` giữa
  các nhóm; mọi control cao bằng nhau (nút icon 24, thanh Compile và công tắc 26). Thanh định dạng:
  [Undo Redo] | [H⌄] | [B I …] … [Code Visual] | [Find Settings].
- Thanh PDF (theo Overleaf): [Compile ▾] | [Log] [Export] … [Đảo màu] [↑ ↓] [ô trang / N] [− +]
  [zoom ⌄]. Ô trang luôn hiện; các nhóm khác hiện theo thứ tự −/+, ↑/↓, đảo màu khi còn chỗ, và
  luôn có trong menu zoom cho pane hẹp. Nút icon 24 px, 4 px trong nhóm, 8 px giữa nhóm.
- Hàng tiêu đề panel trái cao đúng bằng hàng tab của editor để hai đường kẻ gặp nhau; chữ tiêu đề
  thẳng hàng với mũi tên của các dòng cây.
- Nút Primary hoặc Danger đang tắt được vẽ như nút Secondary tắt (`button_with`).
- Danger: đỏ đậm `#C5362C` chữ trắng ở cả hai theme (ghim `StatusBadSolid*`, `TextOnStatus` trong
  `theme::root_env`), như Primary là xanh đậm chữ trắng.
- Hộp thoại: lề `roomy` của craft-ui; Settings rộng cố định 720, mọi dòng là tiêu đề + mô tả bên
  trái và control bên phải (select, field, công tắc chung mép phải); ô chọn có giá trị mặc định ghi
  rõ mặc định thật, ví dụ "Mặc định dự án (Latexmk)".
- Danh sách rỗng dùng `empty_state` (icon, tiêu đề, một câu, hành động lấp đầy nếu có), không thêm
  dòng đếm "0 mục".
- Viền field, select, checkbox của craft-ui ghim vào `text.faint` (sáng) / `text.muted` (tối) qua
  `theme::root_env`, cùng màu `control_border`, đạt 3:1; viền gốc của theme chỉ 1,9:1 và 2,7:1.
- Ba khối nội dung (cây file, editor, PDF) là ba card `surface` bo đủ bốn góc `radius::CONTAINER`,
  cách nhau và cách status bar một khe `size::UNIT` màu `frame`; không có vạch ngăn trong khe.
  Nền code bo theo góc dưới của card. Card PDF lấy `canvas` làm nền, dải toolbar `surface` bo hai
  góc trên, trang và log lùi vào nửa bán kính để không lộ góc vuông.
- Rail (`frame`): File tree, Project search, Bibliography; Settings, Help ở đáy. Problems không có trên rail: mở bằng nút log cạnh Compile.
- Side panel và editor là `surface` bo góc `PANEL`, cách nhau khe `frame` 3 px.
- Toolbar editor: Undo/Redo, heading ▾, B, I, ⋯; Code/Visual; cài đặt editor; tìm.
- Toolbar PDF: Compile (split, chọn engine), log, tải PDF, thumbnails, đảo màu, trang ↑↓ + ô số,
  zoom − + và menu %.
- Layout: Split, chỉ editor, chỉ PDF (menu Layout).

## 7. Bàn phím

| Phím | Việc |
|---|---|
| `Ctrl/Cmd+S` (`+Shift` = lưu tất cả) | Lưu |
| `Ctrl/Cmd+Enter` | Biên dịch (như Overleaf) |
| `Ctrl/Cmd+B` / `Ctrl/Cmd+I` | In đậm / in nghiêng vùng chọn |
| `Ctrl/Cmd+F` / `Ctrl/Cmd+Shift+F` | Tìm / tìm và thay trong file; `F3`, `Shift+F3` đi tiếp/lùi |
| `Ctrl/Cmd+Shift+G` | Tìm trong project |
| `Ctrl/Cmd+O` | Mở project |
| `Ctrl/Cmd+W`, `Ctrl/Cmd+Tab`, `Ctrl/Cmd+1…9` | Đóng tab, đổi tab, tới tab n |
| `Ctrl/Cmd+=`/`-`/`0` | Zoom PDF vào/ra/vừa chiều rộng |
| `Ctrl/Cmd+Shift+L` / `Ctrl/Cmd+Shift+P` | Log / PDF |
| `F9` (chỉ bản debug) | Bật/tắt HUD thời gian frame (`perf.rs`) |
| `Ctrl/Cmd+K` | Bảng lệnh (`palette.rs`): tìm lệnh và file; ↑/↓, Enter, Esc |
| `F12` | Đi tới định nghĩa |
| Tab tới trang PDF, mũi tên, `Home`/`End` (`+Shift`), `Ctrl/Cmd+A`, `Ctrl/Cmd+C` | Con trỏ đọc và chọn chữ trong PDF |
| `PageUp`/`PageDown` | Lên/xuống một trang theo chiều cao hiển thị (khối gập của Visual tính bằng chiều cao của nó) |
| `Tab`, ↑/↓, `Enter`, `Esc` | Gợi ý: chèn, chọn, xác nhận, đóng |

Phím tắt trùng với phím soạn thảo của egui (`Ctrl+K` xoá đến cuối dòng, `Ctrl+W` xoá từ, `Ctrl+U`,
`Ctrl+H`) phải được tiêu thụ (`consume_key`) trước khi editor vẽ, không chỉ đọc `key_pressed`.
Không chiếm focus khi build nền xong; không giữ focus ngoài modal.

## 8. Checklist trước khi coi một UI là xong

- [ ] Chỉ dùng kit (`components::`) và `widgets::`; component mới thêm vào kit và `--gallery`.
- [ ] Màu, kích thước, bán kính, cỡ chữ lấy từ `theme`, không số rời.
- [ ] Chuỗi qua `i18n::t`, có dòng tiếng Việt.
- [ ] Đủ trạng thái hover/pressed/selected/focus/disabled; vùng bấm ≥ 24×24.
- [ ] AccessKit: tên, role, trạng thái; live region cho kết quả bất đồng bộ.
- [ ] Đọc tốt ở cả hai theme; có contrast test nếu thêm màu.
- [ ] Đi hết luồng bằng bàn phím; Esc/Enter đúng.
- [ ] Có trạng thái rỗng/đang tải/lỗi.
- [ ] Test headless cho luồng chính; snapshot (`snapshots.rs`) xanh — đổi giao diện có chủ đích thì
  chạy `UPDATE_SNAPSHOTS=1` và xem lại PNG như xem code.
- [ ] Thêm gì vào `--gallery` thì gửi Codex và agy review.
- [ ] Không vượt ngân sách hiệu năng ở UI-PLAN §5.
- [ ] `scripts/ui-check.sh` xanh (gồm ratchet: không tăng số widget thô, khoảng cách/bán kính/cỡ chữ
  viết số).
