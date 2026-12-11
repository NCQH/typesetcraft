# Kiến trúc TypesetCraft

**Cập nhật:** 2026-11-29. Crate, luồng dữ liệu, lưu trữ, bảo mật và các quyết định kiến trúc.
Phạm vi sản phẩm ở [PRODUCT.vi.md](PRODUCT.vi.md); quy tắc giao diện ở
[DESIGN-SYSTEM.vi.md](DESIGN-SYSTEM.vi.md); thư viện Craft ở [CRAFT.vi.md](CRAFT.vi.md).

## 1. Nguyên tắc

1. **Local-first:** project là thư mục trên đĩa; không cần tài khoản.
2. **Toolchain ngoài:** `latexmk`/pdfLaTeX/XeLaTeX/LuaLaTeX và `typst` chạy như process riêng;
   không bundle hay link TeX Live, MiKTeX, MacTeX, Typst.
3. **Không `unsafe`:** `unsafe_code = "forbid"` cho cả workspace.
4. **Không tự xoá dữ liệu:** archive/trash là metadata; xoá file luôn là hành động riêng có xác nhận.
5. **Không lưu bí mật:** API key chỉ đọc từ biến môi trường, không ghi, không log.
6. **Không GPL/LGPL/AGPL** trong mã đọc hay link; không dùng TexLab.

## 2. Crate

```text
apps/
  typesetcraft/        vỏ eframe; gọi typesetcraft-ui-egui
  typesetcraft-cli/    build | diagnose | bib | setup, --json, --trust-project, --timeout; Ctrl+C dừng build
crates/
  project/   thư mục project, tìm main, quét file, typesetcraft.toml, ProjectStore (projects.json)
  build/     dò toolchain, BuildPlan, staging → publish, chạy process, huỷ
  setup/     tải Typst/TinyTeX/biber khi máy thiếu: manifest ghim SHA-256, curl, giải nén an toàn
  log/       log TeX/BibTeX/Typst → Diagnostic, chồng file đang mở
  bib/       phân tích BibTeX/BibLaTeX, kiểm tra
  synctex/   phân tích SyncTeX, truy vấn xuôi/ngược (LaTeX)
  tex/       backend retex thử nghiệm: worker process, sandbox (Landlock trên Linux), không tải
             package, map diagnostic; CLI gọi qua lệnh `retex`, engine/UI chưa dùng
  mcp/       MCP read-only qua stdio: project_info, list_files, search, diagnostics (log cũ)
  engine/    Session, document, lệnh, lịch build, recovery, history, outline, tìm kiếm,
             gợi ý, chính tả, AI, nhập DOI/Zotero/RIS/CSL, nén zip
  ui-egui/   lib.rs (trạng thái app) + shell, editor, line_editor, visual, visual_assets, pdf_pane, pdf,
             app_dialogs, ai_flow, thumbnails,
             bibliography, tree, dashboard, dialogs, theme/icon/widget/components, i18n
```

Phụ thuộc một chiều: `ui-egui → engine → {project, build, setup, log, bib, synctex}`, `setup → build`;
`mcp → project`; `typesetcraft-tex → log + retex`. `engine` không biết gì về UI; CLI dùng chung
`engine` và là nơi duy nhất gọi `typesetcraft-tex` hiện nay.

## 3. Luồng chính

### 3.1. Mở project

Dashboard hoặc CLI → `Project::open` (tìm main, đọc `typesetcraft.toml`) → `Session::open_project`
→ mở file main, nạp outline/label/bibliography → `ProjectStore` cập nhật metadata.

Thứ tự tìm main: `typesetcraft.toml` → `--main` → `main.tex`/`main.typ` → file nguồn duy nhất.
Khoá trong `typesetcraft.toml`: `main`, `engine`, `output-dir`, `extra-args`, `shell-escape`.

### 3.2. Soạn và lưu

Buffer `TextEdit` thuộc `Session`. Lưu khi `Ctrl+S` hoặc autosave (1,5 s sau phím cuối): ghi file
tạm cùng thư mục rồi rename; sau đó checkpoint recovery và chụp snapshot history. `Ctrl+S` và Save
All luôn chụp (Save All chụp một lần cho mọi file); autosave chỉ chụp khi đã qua
`AUTOSAVE_HISTORY_INTERVAL` (5 phút) từ lần chụp trước, để snapshot không đẩy nhau ra khỏi lịch sử.
Nếu file trên đĩa đã đổi kể từ khi mở, lưu bị từ chối (`SourceChanged`).

### 3.3. Build

`Session::build` → `BuildPlan` → (xác nhận tin cậy) → process ngoài ghi vào thư mục staging
`.typesetcraft-build-*` → publish PDF/log/SyncTeX tốt → phân tích log thành diagnostic.

- Chạy nền; build mới huỷ build đang chạy. PDF lỗi không thay bản tốt gần nhất.
- Staging bị bỏ lại (app bị kill) và cũ hơn 24 giờ được dọn trước build sau.
- `-shell-escape` chỉ khi project tin cậy và tự bật trong `typesetcraft.toml`.
- **retex (thử nghiệm, Linux trước):** `typesetcraft-cli retex` spawn worker process từ chính
  binary (gọi `worker_entry` đầu `main`), sandbox dự án, `Downloads::Never`, shell-escape tắt,
  timeout/cancel qua BuildHandle. Engine giữ worker trong `Session` để preamble snapshot sống
  giữa các build; đổi project thì worker bị bỏ vì sandbox gắn với root cũ. Chỉ ghi PDF/.synctex.gz
  khi không có diagnostic Error; log luôn ghi. UI bật bằng File → “Compile with retex
  (experimental)”; mặc định vẫn là toolchain ngoài và không có fallback ngầm.

### 3.4. PDF

Bytes PDF tốt nhất → worker `craft-pdf` (render + trích chữ hayro) → texture trang (trần 24),
thumbnail (trần 160) → canvas, tìm, chọn chữ, highlight SyncTeX.

### 3.5. Lệnh

UI và CLI gọi `Session::execute(id, params)` cho thao tác project/file/build/bib/history/AI. Các id
hiện có theo nhóm: `project.*` (open, info, file, outline, search, export_zip), `file.*` (open,
save, save_all, close, insert, autosave), `editor.*` (find, replace, replace_all, replace_range,
complete, completions, definition, rewrite), `build.*` (run, cancel, log), `diagnostic.*` (explain,
ai), `bib.*`, `history.*`, `recovery.*`, `spell.*`, `view.sync_forward|sync_inverse`,
`document.stats`, `ai.*`. Gõ phím vào buffer chưa đi qua lệnh.

## 4. Lưu trữ

| Dữ liệu | Vị trí | Ghi chú |
|---|---|---|
| Nguồn | thư mục project | không bao giờ tự xoá |
| Cấu hình project | `typesetcraft.toml` | xem §3.1 |
| Registry dashboard | `<state>/typesetcraft/projects.json` | 0600, có khoá, ≤ 2 MiB |
| Bản nháp khôi phục | `<state>/typesetcraft/recovery/<hash>/` | 0700, mỗi bản ≤ 64 MiB |
| Lịch sử | `<state>/typesetcraft/history/<hash>/` | ≤ 50 snapshot, ≤ 64 MiB |
| Từ điển chính tả | `<state>/typesetcraft/spell-ignore.txt` | 0600 |
| Cài đặt UI | `<state>/typesetcraft/ui.json` | theme, ngôn ngữ, layout, autosave, font… |
| Cài đặt/khoá AI | chỉ trong bộ nhớ | khoá từ env |
| Output build | thư mục project (hoặc `output-dir`) | app bỏ qua khi quét |

`<state>` là thư mục state theo người dùng của hệ điều hành. Không đọc dữ liệu dưới id cũ.

## 5. Bảo mật

- Mở project không cấp quyền build; build cần xác nhận (desktop) hoặc `--trust-project` (CLI).
  Xác nhận không phải sandbox: TeX/Typst vẫn đọc/ghi file và Typst có thể dùng mạng.
- Mọi đường dẫn thao tác file được kiểm tra nằm trong root; nhập file chặn thoát thư mục và ghi đè.
- Mạng chỉ khi người dùng yêu cầu: DOI (Crossref), Zotero (localhost), AI, cài trình biên dịch
  ([TOOLCHAIN-SETUP.vi.md](TOOLCHAIN-SETUP.vi.md)); luôn hiện request trước.
- Giới hạn kích thước khi đọc file (8 MiB/file), tìm kiếm, PDF, phản hồi AI.

## 6. Kiểm thử

- `cargo test --workspace` — đơn vị, UI headless (AccessKit tree, phím, click) và snapshot render
  bằng wgpu (`crates/ui-egui/tests/snapshots/`; bỏ qua nếu máy không có Vulkan).
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`.
- `scripts/ui-check.sh` — chặn màu thô ngoài `theme.rs`, rồi fmt/clippy/test (chạy trong CI).
- Build mẫu với TeX/Typst cục bộ: xem lệnh trong `CLAUDE.md`.

## 7. Quyết định

| ID | Quyết định | Lý do |
|---|---|---|
| A1 | TeX/Typst là process ngoài | Tương thích tối đa, không đóng gói engine |
| A2 | `ProjectStore` chỉ giữ metadata | Archive/trash an toàn |
| A3 | Lịch sử là snapshot cục bộ | Đơn giản, không cần git/cloud |
| A4 | UI trên egui fork + `craft-ui`; editor và canvas PDF tự vẽ | craft-ui không có editor LaTeX hay canvas PDF |
| A5 | PDF bằng `craft-pdf`/hayro | Cùng hệ Craft; trích chữ không cần công cụ ngoài |
| A6 | AI opt-in qua `curl`, adapter trong app | Không gửi mặc định; chuyển sang Craft AI khi pin được |
| A8 | Tải Typst/TinyTeX bản chính thức theo yêu cầu, SHA-256 ghim trong mã | Máy thiếu trình biên dịch vẫn build được mà không đóng gói chúng |
| A7 | Không cloud/realtime; Visual là mã nguồn được trang trí, không phải mô hình tài liệu riêng | Phạm vi chốt 2026-11-27, Visual thêm 2026-11-28 |

## 8. Nợ kỹ thuật

- `ui-egui/src/lib.rs` còn ~1.570 dòng (trạng thái app, vòng đời project, lệnh). Đã tách, không
  đổi hành vi: `shell.rs`, `editor.rs`, `pdf_pane.rs`, `bibliography.rs`, `tree.rs`, `tests.rs`,
  `app_dialogs.rs` (xác nhận, máy chủ hộp thoại, Settings) và `ai_flow.rs` (viết lại vùng chọn, giải
  thích lỗi). `thumbnails.rs` làm ảnh trang 1 cho dashboard.
- Editor là một `TextEdit` egui trên galley ghép từ từng dòng (`highlight::Cache::line_galley`):
  một phím chỉ tô màu và layout lại dòng bị sửa. Frame gõ với 5.000 dòng: median ~3,5 ms, p95
  ~5 ms; phần còn lại là `TextEdit` chép cả buffer mỗi phím (UI-PLAN P2b). Spike
  `line_editor.rs` (`--line-editor`) bỏ phần đó (gõ ~1,5 ms) nhưng chưa là mặc định cho Code; chế
  độ Visual luôn chạy trên nó, với `visual.rs` định dạng các dòng ngoài con trỏ và gập khối
  (preamble, công thức, bảng, hình); `visual_assets.rs` dựng ảnh công thức (TeX, sau khi cho phép
  build) và hình (PNG/PDF trong thư mục dự án) trên luồng riêng.
- craft-libs: mọi crate (UI, host, window, `craft-pdf` và các patch hayro/vello) ở một rev
  `39c7c75` từ 2026-11-29 (trước đó `craft-pdf` ở `33be356`; cùng phiên bản hayro/vello, không cần
  tải thêm).
- Chính tả phụ thuộc `aspell`; chưa có command catalog/MCP. Lớp chữ PDF cho trình đọc màn hình là
  từng dòng (Paragraph) có vị trí, chưa có chọn chữ hay con trỏ đọc trong trang.
