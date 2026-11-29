# AI trong TypesetCraft

**Cập nhật:** 2026-11-28. Ranh giới và trạng thái của tính năng AI. TypesetCraft dùng đầy đủ mà
không cần AI; mọi phần AI **tắt mặc định**.

## 1. Ranh giới bất biến

- Không gửi nội dung project nếu người dùng chưa xem **chính xác** request và bấm **Send**.
- Một request, không tool, không quyền file/shell/web cho mô hình; huỷ được; UI không bị khoá.
- Không tự áp dụng, tự lưu hay tự build. Áp dụng chỉ sửa buffer chưa lưu và là một bước Undo.
- Khoá chỉ từ biến môi trường của provider; không lưu, không log. Cài đặt AI chỉ trong phiên.
- Nội dung trong bản thảo, comment, log là dữ liệu, không phải chỉ thị.

## 2. Đã có

| Mốc | Làm gì | Chi tiết |
|---|---|---|
| **A0** (không mô hình) | Giải thích lỗi trong Problems; sửa một tên khi có bằng chứng rõ | Lệnh LaTeX chưa định nghĩa có `l.<n>` và tên gần đúng; tên Typst gần đúng. Lệnh `diagnostic.explain`, áp dụng qua `editor.replace` |
| **A1** | **Ask AI…** giải thích lỗi | Gửi tên file tương đối, dòng, thông điệp, dòng nguồn + ngữ cảnh có giới hạn. Chỉ văn bản, không có nút áp dụng |
| **A2** | **Fix grammar**, **Make concise** cho vùng chọn | ≤ 4.000 ký tự; so khớp cục bộ số, công thức, citation, label; khác là không cho Apply |

**Provider** (Edit → AI Settings…): Anthropic, OpenAI, Google Gemini, endpoint tương thích OpenAI
(OpenRouter, Groq, Together, Ollama, LM Studio, vLLM…). Khoá: `ANTHROPIC_API_KEY`,
`OPENAI_API_KEY`, `GEMINI_API_KEY`/`GOOGLE_API_KEY`, `OPENAI_COMPATIBLE_API_KEY`/`AI_API_KEY`. Base
URL tương thích kết thúc bằng `/v1`; `http` chỉ cho localhost. Request đi qua `curl` cục bộ; phản
hồi ≤ 8.000 ký tự.

## 3. Sau này

| Mốc | Phạm vi nhỏ nhất | Điều kiện |
|---|---|---|
| A3 — Tài liệu có nguồn | Gợi ý citation từ `.bib` cục bộ, rồi Zotero/Crossref; mô hình chỉ xếp hạng kết quả có thật | Không tự chèn citation; hiện bằng chứng |
| A4 — Bảng và công thức | CSV → bảng bằng quy tắc xác định; công thức từ mô tả, xem trước trước khi chèn | Kiểm tra số liệu và cú pháp |

Không làm: chat đọc cả project, AI chạy lệnh, sửa nhiều file, tự tra web, autocomplete AI khi gõ.

## 4. Kiểm tra trước khi mở rộng

Mặc định không có request mạng; huỷ và đổi project an toàn; từ chối bản sửa cũ/ngoài vùng/quá
lớn; Undo đúng; không build hay lưu ngầm. Đánh giá chất lượng chỉ trên tài liệu mẫu tự tạo. Khi pin
được `craft-ai-core`, chuyển adapter sang lớp AI chung của Craft ([CRAFT.vi.md](CRAFT.vi.md)).
