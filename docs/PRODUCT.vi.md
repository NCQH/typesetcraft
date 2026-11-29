# Sản phẩm TypesetCraft

**Cập nhật:** 2026-11-29. **Trạng thái:** prototype cá nhân, chạy được, có test. File này nói
TypesetCraft *là gì*, *làm được gì hôm nay* và *cố ý không làm gì*. Kế hoạch giao diện ở
[UI-PLAN.vi.md](UI-PLAN.vi.md); kiến trúc ở [ARCHITECTURE.vi.md](ARCHITECTURE.vi.md).

## 1. Định vị

Trình soạn LaTeX và Typst **chạy trên máy, một người dùng**, trải nghiệm gần Overleaf nhưng:

- project là một thư mục trên đĩa; không cần tài khoản, không upload;
- build bằng TeX Live / MiKTeX / MacTeX hoặc `typst` **đã cài sẵn**, chạy như process ngoài; máy
  thiếu thì **Help → Install compilers…** (hoặc `typesetcraft-cli setup`) tải Typst hoặc TinyTeX
  chính thức vào thư mục người dùng sau khi xác nhận ([TOOLCHAIN-SETUP.vi.md](TOOLCHAIN-SETUP.vi.md));
- app Rust native (egui fork + `craft-ui`), giao diện theo hệ Craft.

**Ngoài phạm vi (đã chốt):** cộng tác realtime, cloud/lịch sử dùng chung, comment/track changes,
đóng gói hay link trình biên dịch TeX/Typst, TexLab.

**Trong phạm vi từ 2026-11-28:** chế độ **Visual** như Overleaf (công tắc Code | Visual). Visual sửa
chính mã nguồn: dòng không có con trỏ vẽ đã định dạng, dòng đang sửa hiện mã thô. Không có mô hình
tài liệu riêng, không dựng trang như TeX (xem UI-PLAN, phase V).

## 2. Hai màn hình

1. **Dashboard** — danh sách project (tìm, sắp xếp, tag), Templates, Workspace, Archive, Trash;
   tạo project LaTeX/Typst, mở thư mục, mở sample. Registry chỉ là metadata: archive/trash/xoá
   khỏi danh sách không bao giờ xoá file.
2. **Editor** — rail trái, side panel (cây file + outline, tìm trong project, bibliography), tab
   file, toolbar định dạng, editor Code hoặc Visual, pane PDF, status bar.

## 3. Tính năng đã có

| Nhóm | Có gì | Giới hạn đã biết |
|---|---|---|
| Project | Phát hiện file main (`typesetcraft.toml` → `--main` → `main.tex`/`main.typ` → duy nhất); tạo/đổi tên/xoá/nhập file; kéo thả file vào; đổi tên project; tải mã nguồn `.zip` (bỏ output build) | Một instance app (registry có khoá) |
| Soạn thảo | Tô màu LaTeX/Typst, số dòng, tab, outline toàn project, breadcrumbs, đi tới định nghĩa (`F12`), gợi ý lệnh/môi trường/citation/label/file, xem trước công thức khi rê chuột, snippet Insert, bảng ký hiệu toán, toolbar định dạng (`Ctrl+B`, `Ctrl+I`), bảng lệnh `Ctrl+K`, chế độ Visual: sửa nguồn tại chỗ, tiêu đề/danh sách/tham chiếu định dạng, preamble/công thức/bảng/hình gập thành khối (công thức dựng bằng TeX sau khi cho phép biên dịch; hình PNG/JPEG/PDF) | File 5.000 dòng: gõ ~3,5 ms/frame (median), p95 ~5 ms, chưa đạt ngân sách 4 ms (UI-PLAN P2b) |
| Tìm kiếm | Find/Replace trong file (`Ctrl+F`, `Ctrl+Shift+F`), tìm trong project (`Ctrl+Shift+G`) dùng cả buffer chưa lưu | Chữ thường, phân biệt hoa thường, ≤ 500 kết quả / 64 MiB; không regex, không replace toàn project |
| Lưu và an toàn dữ liệu | Autosave 1,5 s (tắt được), ghi atomic, từ chối ghi đè khi file trên đĩa đã đổi, bản nháp khôi phục sau crash, lịch sử snapshot (≤ 50/project) có nhãn, diff và khôi phục | Sửa sau checkpoint cuối không khôi phục được |
| Biên dịch | `Ctrl+Enter`; `latexmk`/pdfLaTeX/XeLaTeX/LuaLaTeX, `typst` ≥ 0.8; chạy nền, dừng được; giữ PDF tốt gần nhất; biên dịch khi lưu (tuỳ chọn); phải xác nhận tin cậy project trước lần biên dịch đầu; `-shell-escape` tắt trừ khi project tin cậy và bật; log thô tìm được | Typst có thể tải package qua mạng |
| Problems | Log TeX/BibTeX/Typst thành lỗi/cảnh báo bấm được; giải thích cục bộ, sửa một dòng khi chắc chắn | Phân tích log theo heuristics |
| PDF | Render bằng `craft-pdf`/hayro, nét 1:1 pixel; zoom, fit width, trang, thumbnails, đảo màu, tìm chữ, chọn chữ qua nhiều trang bằng chuột hoặc bàn phím và copy, xuất bản sao; SyncTeX xuôi/ngược (LaTeX); chữ từng dòng cho trình đọc màn hình | PDF không có lớp chữ thì không tìm hay đọc được |
| Bibliography | Đọc `.bib`, kiểm tra trùng/thiếu trường, sửa title/author/year/venue, chèn `\cite`; nhập DOI (Crossref), Zotero (localhost), RIS/CSL-JSON | Không API arXiv/Mendeley trực tiếp |
| Chính tả | Qua `aspell` cục bộ (tuỳ chọn), từ điển người dùng | Không kiểm tra ngữ pháp; ≤ 1 MiB |
| AI (tắt mặc định) | Giải thích lỗi; sửa ngữ pháp/viết gọn vùng chọn; luôn xem trước request và bấm Send | Xem [AI-PLAN.vi.md](AI-PLAN.vi.md) |
| Khác | Đếm từ, cài đặt (Editor, Compiler, Appearance, Spelling, AI), sáng/tối, tiếng Anh + tiếng Việt | Chuỗi chưa dịch hiện tiếng Anh |
| CLI | `typesetcraft-cli build|diagnose|bib … [--json]` dùng chung engine; Ctrl+C dừng build cùng tiến trình TeX (mã 130), `--timeout SECONDS` (mã 124) | — |

## 4. Chưa có (có thể làm sau)

- Danh mục lệnh đầy đủ (catalog), MCP/automation.
- Template gallery lớn.
- Chính tả bằng `craft-proof` thay `aspell`; AI qua lớp Craft AI dùng chung.
- Git, in ấn.

## 5. Tiêu chí chất lượng

- Không mất dữ liệu: mọi thao tác ghi đều atomic; không thao tác UI nào xoá file người dùng mà
  không xác nhận.
- Mọi control dùng được bằng bàn phím và có tên AccessKit; hai theme đạt contrast (test).
- Không gửi gì ra mạng nếu người dùng chưa xem và bấm gửi.
- Hiệu năng theo ngân sách ở [UI-PLAN.vi.md](UI-PLAN.vi.md) §5.
