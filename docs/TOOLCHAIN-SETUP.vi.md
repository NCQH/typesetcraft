# Cài trình biên dịch còn thiếu (Typst, TinyTeX, biber)

**Cập nhật:** 2026-11-29. **Trạng thái:** đã làm cho Linux (x86_64, aarch64), đã thử cài thật trên
Linux x86_64; macOS có dòng manifest nhưng chưa thử; Windows chưa làm. Khi máy không có `typst`
hoặc không có TeX, TypesetCraft có thể tải bản phát hành chính thức về thư mục của người dùng, sau
khi người dùng xem và xác nhận. Code: `crates/setup`, lệnh `toolchain.setup.*` trong `crates/engine`,
dialog **Install compilers** trong `crates/ui-egui/src/setup_view.rs`, `typesetcraft-cli setup`.

## 1. Ranh giới bất biến

- TeX và Typst vẫn là **chương trình ngoài**: tải bản chính thức về thư mục người dùng và chạy như
  tiến trình riêng. Không đóng gói, không link, không đọc mã nguồn GPL của chúng.
- **Không tải gì** khi chưa có màn hình xác nhận ghi rõ: thành phần, phiên bản, URL, dung lượng tải,
  dung lượng ước lượng sau khi cài, SHA-256, thư mục cài, giấy phép. Mỗi lần xác nhận chỉ cho một
  thành phần. Engine từ chối `toolchain.setup.install` thiếu `"confirmed": true`; CLI hỏi `[y/N]`
  hoặc cần `--yes`.
- Mọi tệp tải về được **kiểm SHA-256 trước khi giải nén hay chạy**. Sai checksum hoặc sai kích thước
  thì xoá, báo lỗi, không thử lại ngầm.
- Không chạy script tải từ mạng (`curl … | sh`, `install-unix.sh`). Chỉ tải archive và giải nén bằng
  Rust.
- Cài theo từng người dùng, **không sudo/admin**, không sửa `PATH`, shell rc hay registry.
- Không ghi đè cài đặt có sẵn: thư mục đích đã tồn tại mà không do TypesetCraft cài thì từ chối.
- Không tự build sau khi cài; build vẫn cần xác nhận như cũ. Không build khi đang cài.

## 2. Thành phần

| Thành phần | Nguồn | Tệp (Linux x86_64) | Tải | Sau khi cài (đo) | Thời gian (đo) | Cho |
|---|---|---|---|---|---|---|
| **Typst 0.15.1** | `github.com/typst/typst/releases` | `typst-x86_64-unknown-linux-musl.tar.xz` | 17,5 MB | 56 MB | 29 s | tài liệu `.typ` |
| **TinyTeX-1 v2026.11** | `github.com/rstudio/tinytex-releases/releases` | `TinyTeX-1-linux-x86_64-v2026.11.tar.xz` | 53,6 MB | 208 MB | 114 s | pdfLaTeX, XeLaTeX, LuaLaTeX, latexmk, BibTeX, `tlmgr` |
| **biber + biblatex** (sau TinyTeX) | CTAN qua `tlmgr` của TinyTeX | gói TeX Live | ≈ 33 MB | +33 MB | 28 s | tài liệu dùng BibLaTeX |

Thời gian đo trên máy này ngày 2026-11-29, phần lớn là tải; mạng nhanh hơn thì ngắn hơn.

- **Typst** là một tệp nhị phân (bản musl chạy trên mọi Linux). Giấy phép Apache-2.0.
- **TinyTeX-1** là TeX Live thu gọn, khoảng 95 gói thông dụng, gồm `latexmk`, `xetex`, `luatex`,
  `fontspec`, `unicode-math`, `hyperref`, `bibtex`. Không có `biber` và `biblatex`.
- **biber** chạy `tlmgr` của TinyTeX ba bước, đều hiện trên màn hình xác nhận:
  `tlmgr option repository https://mirror.ctan.org/systems/texlive/tlnet` (TinyTeX mặc định dùng
  mirror riêng `tlnet.yihui.org`; TypesetCraft chuyển sang bộ chuyển hướng CTAN chính thức),
  `tlmgr update --self` (TinyTeX cũ hơn `tlmgr` hiện hành thì từ chối cài gói nếu chưa tự cập nhật),
  rồi `tlmgr install biber biblatex`. `tlmgr` tự kiểm checksum từng gói theo `texlive.tlpdb` (và chữ
  ký GPG của tlpdb khi máy có `gpg`). `tlmgr` cần `perl`.
- TinyTeX chỉ được đề xuất khi **không tìm thấy engine TeX nào**; biber chỉ khi TeX đang dùng chính
  là TinyTeX trong `~/.TinyTeX`. Máy có TeX Live hệ thống mà thiếu biber: hướng dẫn dùng trình quản lý
  gói của họ, không trộn hai bản phân phối.
- Không đề xuất **TinyTeX-0** (chỉ hạ tầng, phải cài gói trước khi build được) hay **TinyTeX** đầy đủ
  (152 MB tải).

## 3. Checksum

Typst và TinyTeX không công bố tệp checksum hay chữ ký riêng; GitHub công bố SHA-256 (`digest`) cho
từng tệp release. Phiên bản, URL, kích thước và SHA-256 được **ghim trong mã**
(`crates/setup/src/manifest.rs`), nên một release bị thay sau khi review vẫn bị phát hiện. Đổi phiên
bản là một thay đổi riêng: `scripts/toolchain-manifest.sh [TYPST_TAG] [TINYTEX_TAG]` in kích thước
và `digest` từ GitHub để người review so. Không có chế độ “bản mới nhất” đọc checksum lúc chạy.

## 4. Nơi cài và cách tìm lại

| | Typst | TinyTeX |
|---|---|---|
| Linux | `$XDG_DATA_HOME/typesetcraft/tools/typst/` (mặc định `~/.local/share/…`) | `~/.TinyTeX` |
| macOS | `~/Library/Application Support/typesetcraft/tools/typst/` | `~/.TinyTeX` |
| Windows (chưa làm) | `%LOCALAPPDATA%\typesetcraft\tools\typst\` | `%LOCALAPPDATA%\typesetcraft\tools\TinyTeX` |

- `find_program` (`crates/build`) tìm theo thứ tự: `PATH`, thư mục hệ thống, rồi thư mục Typst ở
  trên và `~/.TinyTeX/bin/<nền tảng>`. Bản người dùng tự cài luôn thắng bản TypesetCraft tải.
- Khi build LaTeX, thư mục của chương trình được chọn đứng đầu `PATH` của tiến trình con, để
  `latexmk` gọi pdfLaTeX/biber của **cùng** bản phân phối, kể cả khi bản đó không nằm trên `PATH`.
- Cài **nguyên tử**: tải và giải nén vào `.typesetcraft-setup-*` cạnh thư mục đích rồi `rename`.
  Huỷ hay lỗi thì xoá thư mục tạm; đích không bao giờ dở dang. Kiểm tra sau cài thất bại thì xoá bản
  mới và trả lại bản cũ.
- Mỗi lần cài ghi `typesetcraft-install.json` (thành phần, phiên bản, URL, SHA-256, thời điểm). Chỉ
  thư mục có tệp này mới được cài đè. Gỡ: xoá thư mục.

## 5. Tải và giải nén an toàn

- Tải bằng `curl -q --fail --location --proto =https --proto-redir =https --tlsv1.2 --max-filesize
  <size> …` (`-q` để bỏ qua `~/.curlrc`). `http` chỉ cho `127.0.0.1`/`localhost` (máy chủ test).
  `curl` chạy trong process group riêng; **Cancel** giết cả nhóm.
- Tiến độ: kích thước tệp đang tải so với manifest; giải nén so với dung lượng ước lượng.
- Mất mạng (mã thoát curl 6, 7, 28, 35, 56) → “could not connect to github.com…”. Không có `curl` →
  báo cần `curl`. HTTP lỗi → thông điệp của curl.
- SHA-256 bằng crate `sha2`, trước bất kỳ bước giải nén nào.
- `.tar.xz` giải nén từng mục bằng `tar` + `lzma-rust2` (không dùng `unpack` của `tar`), bỏ thư mục
  gốc của archive:
  - từ chối đường dẫn tuyệt đối, `..`;
  - symlink phải tương đối, chỉ được `..` ở đầu và không vượt khỏi thư mục cài (tính từ thư mục thật
    chứa nó); hardlink chỉ tới tệp thường đã giải nén; thiết bị, FIFO bị từ chối; thư mục đi qua
    symlink phải vẫn nằm trong thư mục cài;
  - bỏ setuid/setgid/sticky: tệp là `0o755` nếu có quyền chạy, còn lại `0o644`;
  - giới hạn 4 × dung lượng ước lượng và 200 000 mục.
- Sau khi cài chạy `--version` của chương trình vừa cài (`typst` phải in đúng phiên bản; `pdflatex`
  phải in `pdfTeX`; `biber` phải in `biber`) rồi mới báo xong.

## 6. Giao diện và CLI

**App** — dialog **Install compilers** (`dialogs::AppDialog::Setup`, `craft-ui`, chuỗi qua `i18n::t`):

- Lối vào: **Help → Install compilers…** (ở màn hình chính và trong editor). Build lỗi vì thiếu Typst
  (`NoTypst`) hay thiếu TeX (`NoEngine`) mở thẳng màn hình xác nhận của thành phần đó.
- Danh sách: Typst / TeX / biber với nhãn **Installed** hoặc **Missing**, đường dẫn hoặc phiên bản và
  dung lượng tải, hoặc lý do không đề xuất. **Close** nhận focus.
- Xác nhận: Nguồn, dung lượng tải, dung lượng sau cài, SHA-256, thư mục cài, giấy phép (chọn và sao
  chép được). **Back** nhận focus; **Download and install** là nút chính.
- Đang cài: bước (Downloading, Checking SHA-256, Unpacking, Running tlmgr, Checking the installed
  program) và MB qua live region, thanh tiến độ, **Cancel**. Đóng dialog (Esc, ×) cũng huỷ việc cài.
- Xong: toolchain được dò lại, thông báo phiên bản; lỗi hiện trong dialog (live region).
- Test: `install_compilers_lists_then_confirms_with_the_exact_download`,
  `install_progress_is_announced`, snapshot `setup-list-dark`, `setup-confirm-light`.

**CLI** `typesetcraft-cli setup`:

- `setup` — Typst / TeX / biber: đã cài ở đâu, hoặc lệnh để cài, hoặc lý do. Không tải.
- `setup typst|tinytex|biber` — in thông tin xác nhận rồi hỏi `[y/N]`; `--yes` để bỏ câu hỏi; không có
  terminal và không có `--yes` thì từ chối. `--json` in kế hoạch và kết quả. Ctrl+C huỷ sạch (mã 130).

## 7. Kiểm thử

- Không cần mạng (`cargo test -p typesetcraft-setup`): máy chủ HTTP trên `127.0.0.1`; cài thành công
  và cài đè bản của mình; từ chối thư mục lạ; sai checksum (không giải nén gì); thiếu/thừa byte; huỷ
  giữa lúc tải (dừng < 3 s, không để lại gì); cổng đóng → offline; 404; URL `http` lạ; kiểm tra sau
  cài thất bại; archive độc (`..`, tuyệt đối, symlink ra ngoài, symlink `a/..`, hardlink ra ngoài,
  FIFO); symlink và hardlink nội bộ kiểu TinyTeX; vượt giới hạn dung lượng; `plan` cho từng tình huống.
- Thật (chạy tay, cần mạng ≈ 100 MB):
  `TYPESETCRAFT_SETUP_DIR=<thư mục trống> cargo test -p typesetcraft-setup --test real_install -- --ignored --nocapture`
  cài TinyTeX-1 vào `<thư mục>/.TinyTeX`, build `sample/hello` và `sample/bibliography`, thêm biber
  rồi build một tài liệu BibLaTeX — chỉ bằng TinyTeX. Đã qua ngày 2026-11-29. Typst đã cài thật bằng
  `typesetcraft-cli setup typst --yes` và build được `sample/typst`.

## 8. Nền tảng

- **Linux** (x86_64, aarch64): xong.
- **macOS**: manifest có Typst `*-apple-darwin` và `TinyTeX-1-darwin`; chưa thử trên máy thật.
  `curl` không gắn cờ quarantine nên Gatekeeper không chặn.
- **Windows**: chưa làm. Typst là `.zip` (cần crate `zip`); TinyTeX-1 cho Windows là `.exe` tự giải
  nén — chạy nó là chạy tệp tải về, cần quyết định riêng; huỷ cả cây tiến trình cần Job Object.
