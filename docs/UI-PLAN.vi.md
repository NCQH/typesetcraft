# Kế hoạch UI TypesetCraft

**Cập nhật:** 2026-12-10. **Phạm vi:** giao diện, hiệu năng giao diện và workflow project
(Preview 3, §1.1; Preview 4 backlog, §1.2). Phần lifecycle có thể cần thay đổi nhỏ ở engine/registry cùng regression test;
không đổi kiến trúc compiler, không bundle TeX/Typst, không tự mở rộng sang cloud/AI.

**Mục tiêu:** một phong cách **hiện đại, thống nhất** trên mọi màn hình — nhìn một góc bất kỳ cũng
nhận ra cùng một sản phẩm — và **nhanh**: không tốn CPU khi đứng yên, gõ không trễ với file lớn.

File này mô tả *đích đến* và *thứ tự làm*. Phần nào làm xong thì chuyển vào
[DESIGN-SYSTEM.vi.md](DESIGN-SYSTEM.vi.md) (nơi mô tả cái đang có).

---

## 1. Trạng thái (2026-11-29)

| Phần | Trạng thái |
|---|---|
| P0–P7: đo, kit, toolbar, menu, rào chắn, snapshot | Xong; rào chắn ở §8 chạy trong `scripts/ui-check.sh` |
| P2b: editor nhanh | `TextEdit` gõ ~3,5 ms (5.000 dòng); editor riêng (`line_editor.rs`) ~1,5 ms, dùng cho Visual, chưa mặc định cho Code |
| P8: sửa theo review | Xong cả 9 bước; Codex 7,5/10 (`reviews/2026-11-29-p8-codex.md`) |
| Phase V: Visual | V1–V5 xong, sửa theo review Codex; vẫn là lựa chọn, Code là mặc định |
| Sau P8 | Tìm trong log, skeleton trang PDF, ảnh thu nhỏ dashboard, palette cuộn, PDF đọc/chọn bằng bàn phím và trình đọc màn hình, phím tắt theo Overleaf, chữ "Compile" thống nhất |

**Còn lại:**

- Thử tay: gõ tiếng Việt bằng bộ gõ thật trong Visual (vào/ra khối gập), Ctrl+K thật (vòng
  focus), Orca/NVDA (cần bật trợ năng của desktop).
- agy review Visual và gallery khi có hạn mức; chạy CI thật lần đầu.
- Quyết định: editor riêng làm mặc định cho Code; font có chân cho Visual (cần tải).
- MCP và danh mục lệnh (`crates/mcp`, chưa có).

Diễn biến chi tiết từng phase, số đo và lỗi đã gặp ở §10.

## 1.1. Preview 3 — kế hoạch tích hợp review 07/12/2026

### Baseline và bằng chứng đã xác thực

- Baseline thực thi: `bf2998b16e7581e17b35a409057b516ac07a5390`, tag
  [`v0.1.0-preview.2`](https://github.com/NCQH/typesetcraft/releases/tag/v0.1.0-preview.2).
  **Đã publish**, không còn “đang packaging/chưa publish” như snapshot trong báo cáo đầu vào.
- [Release run 47686045502](https://github.com/NCQH/typesetcraft/actions/runs/47686045502):
  Ubuntu 24.04, Windows 2022, macOS 15 và publish đều thành công, dùng Rust 1.98.0.
  Asset: Linux amd64 `.deb`, Windows x64 `.zip`, macOS **arm64** `.zip` cùng SHA-256;
  macOS ad-hoc signed, chưa notarized, **không** có universal/Intel package.
- [CI 47686045491](https://github.com/NCQH/typesetcraft/actions/runs/47686045491) xanh tại cùng
  commit: `scripts/ui-check.sh` chạy fmt, clippy, workspace tests và snapshot Linux với
  `REQUIRE_SNAPSHOTS=1`. Release native chạy test **engine/project/bib** và package/CLI smoke;
  không suy diễn thành đã chạy UI snapshot hoặc thử GUI thủ công trên Windows/macOS.
- `main` tại baseline lập kế hoạch 07/12 ở `c6cee12`; baseline review hiện tại của §1.2 là
  `e300e5f`. `packaging/linux-deb` khi đó 4 ahead / 1 behind. Commit chỉ phía main là
  merge PR #6; cần đối chiếu diff, không tự kết luận có một tính năng bị thiếu từ số commit.
  `origin/ci/cache-and-dedupe` có thay đổi riêng ở workflow CI (cache, chống chạy trùng,
  concurrency, giảm debug info), chưa nằm trong release branch.
- Đã có implementation và regression test cho conflict/staging New Project, Dashboard giữ
  dirty session, Open File nội bộ thành tab, explicit-main registry, visible-only selection,
  bỏ double-click toàn row và import warning. Không làm lại các mục này thành feature mới.
- Giữ các rào chắn Preview 2: mutation đã commit không rollback bằng unlink pathname;
  no-clobber, recovery path reservation/checkpoint, explicit build approval, AI off mặc định,
  Visual giữ source nguyên vẹn và budget 128 MiB chỉ tính RGBA payload.

### Cách đọc trạng thái

Kế hoạch này tổng hợp ba review 05/12 và review cập nhật 07/12 do người dùng cung cấp,
đối chiếu source tại baseline và GitHub Actions. Báo cáo gốc ở root hiện chưa track; phần này
là bản backlog tự đủ nội dung, không phụ thuộc việc các file cá nhân đó được commit.
Điểm 8.2/10, “bảo mật 9.0” và số nhóm đã sửa là nhận định reviewer, **không** phải phép đo,
chứng nhận bảo mật hay release gate. Smoke GUI máy sạch, IME/screen reader và stress Visual
vẫn chưa được xác nhận độc lập. Lượt cập nhật kế hoạch không build/test/GUI lại và không
merge, commit, push hay phát hành.

### Findings còn lại đã đối chiếu source

| Mục | Bằng chứng tại `bf2998b` | Phân loại / việc cần làm |
|---|---|---|
| Click active project reopen | `dashboard.rs:670`, `app_dialogs.rs:35–38`, `lib.rs:918–977`: route Open, không short-circuit same identity, reset trust/editor state | Bug lifecycle: Resume trước dirty guard nếu root + effective main không đổi |
| Autosave khi Dashboard | `shell.rs:754–758` return trước `autosave_tick()` ở `849–852` | Autosave bị trì hoãn, chưa chứng minh mất dữ liệu; đưa tick ra lifecycle chung, test clock on/off |
| Remembered explicit main | `lib.rs:920–925`, `project/src/lib.rs:183–189`: remembered đi qua explicit trước config; project vẫn validate đầy đủ sau UI existence/root check | Chính sách hiện hữu cần hiển thị và Reset, không gọi là thiếu validation toàn bộ |
| Enter / Missing | `dashboard.rs:386–388` mở một kết quả mà chưa kiểm missing; title hỗ trợ Enter ở `551–553` | Sửa predicate, không nói chưa có Enter; row navigation nhiều kết quả là polish |
| Archive / Trash | `dashboard.rs:602–618,677–710`: có archive/trash/restore/bulk và chỉ đổi metadata | Đã có tính năng; còn thống nhất Open/Restore/predicate, không triển khai lại |
| Templates | `dashboard.rs:335–360`: gallery 6 cột cố định, shared search chưa lọc template; `dialogs.rs:302–317` có Cancel | Search/preview/responsive là feature gap; Cancel đã có, cần giữ draft khi native picker bị đóng |
| Sample trong package | `scripts/package-linux.sh`, `package-windows.ps1`, `package-macos.sh` không copy sample; `sample_dir()` trong UI dựa checkout/CWD, release notes ghi rõ limitation | Packaging gap có bằng chứng source; test bản cài thật vẫn chưa chạy |

### Thứ tự và gate triển khai

1. **P0 — Integration và bằng chứng phát hành.** Đối chiếu `main`/release/CI branch, tích hợp
   thay đổi cần thiết qua PR theo yêu cầu riêng; không tự merge hoặc retag Preview 2. Chạy
   full UI check tại commit tích hợp; native regression/package trên ba OS; chạy
   `python3 -I scripts/check-msrv.py` và xác minh build bằng MSRV 1.98.
   Smoke thủ công trên máy sạch: install/launch → new/open → edit/save → trust/compile với
   compiler đã cài → PDF → quit/reopen. Ghi rõ OS/CPU/package/toolchain và kết quả thật;
   runner CI không thay thế thử cài desktop. Block phát hành nếu mất dữ liệu, overwrite,
   không cài/launch được hoặc native test fail; không bỏ qua test để đủ asset.
2. **P1a — Sửa navigation hiện hữu trước thêm màn hình.** Same-project Resume, autosave
   trên Dashboard, điều kiện Open thống nhất cho Missing/Archive/Trash và main override
   validation. Không gộp wizard hoặc persistence rộng vào bản sửa này.
3. **P1b — Tối thiểu hóa Create/Open workflow.** Dùng chung entry point New từ Dashboard,
   Editor, palette và Templates; dialog owned state theo `AppDialog`. Form tối thiểu: tên,
   location, LaTeX/Typst và template; preview đường dẫn, mặc định thư mục con mới. Compiler
   là lựa chọn có thể bỏ qua, không cài/download/build tự động. Folder có main: conflict;
   folder không trống: xác nhận rõ, không sửa file có sẵn. Cancel không tạo file; stage chỉ
   publish no-clobber sau validate; nếu đã publish nhưng open lỗi phải giữ file và báo vị trí.
   Resolver chỉ hiện khi main ambiguous, giữ session cũ nếu cancel/lỗi; tái dùng candidate
   detection hiện có, không viết parser/detection thứ hai.
4. **P1c — Main selector và persistence có giới hạn.** Set Main / Reset to Project Default,
   hiển thị nguồn lựa chọn (explicit/remembered/config/detection), validate extension và
   confinement; không âm thầm ghi `typesetcraft.toml`. Sau đó mới restore tab/active/caret/
   scroll/layout/PDF page+zoom với schema version, validate file mất/đổi và checkpoint bounded.
   Không persist trust, AI keys hoặc settings tạm. Recovery draft vẫn là lớp riêng; không
   ghi đè nguồn khi restore workspace và không thay thế xử lý external conflict.
5. **P2 — Polish có acceptance rõ.** Gallery search/filter/responsive và preview read-only;
   đóng native picker không làm mất template draft. Sample đóng gói resource hoặc embed dữ
   liệu original, mở bản sao writable không sửa sample gốc. Shortcut/menu/palette dùng chung
   handler và enable predicate trước khi cân nhắc command-registry refactor. Đặt lại ý nghĩa
   Workspace/All và Archive/Trash theo mô hình navigation đã chốt.
6. **P2 có thiết kế riêng — Cached PDF.** Hiện engine cố ý không adopt PDF trên đĩa khi open,
   nhưng `load_pdf` của UI vẫn fallback sang `main.pdf` có sẵn; UI chưa phân biệt PDF của session
   với PDF cũ. Thiết kế đề xuất (chưa triển khai):
   - `PdfSource::SessionBuilt { build_revision }` chỉ sau build thành công trong phiên; mọi nguồn
     khác là `PdfSource::OnDisk { modified, source_fingerprint }`.
   - Snapshot workspace lưu nguồn và fingerprint (đường dẫn + size/mtime của main); khi restore,
     PDF chỉ hiện kèm nhãn “last built”/“stale” và không tự bật Export/SyncTeX bằng nguồn cũ.
   - SyncTeX inverse chỉ bật khi `SessionBuilt` hoặc `OnDisk` có fingerprint khớp. Export PDF
     vẫn cho phép xuất bản cũ nhưng stale/unverified phải cảnh báo và cần xác nhận rõ; lệch
     fingerprint thì pane chỉ xem read-only với banner stale.
   - Không đổi guard trong engine; đây là feature UI + metadata, không phải bỏ kiểm tra.

### Tiến độ triển khai local (2026-12-07)

- P0: đã đối chiếu commit riêng của main (merge PR #6), port thay đổi cache/dedupe/concurrency
  của CI vào working tree, ghim Rust 1.98.0 và thêm metadata MSRV check. Chưa merge nhánh/PR,
  chưa push nên chưa có CI cho diff mới; smoke GUI máy sạch ba OS vẫn mở.
- P1a: working tree có same-project Resume trước dirty guard, autosave tick trước early return
  Dashboard, predicate Open chung (không missing/trashed), validation extension remembered main.
  Có regression test mới cho giữ dirty/tabs/trust, explicit main khác đi dirty guard,
  Dashboard autosave on/off và predicate các trạng thái.
- Sau khi người dùng cho phép test: P1a có 355 test pass, 5 ignored; clippy và UI check với
  `REQUIRE_SNAPSHOTS=1` pass. Metadata MSRV/fmt/diff check pass.
- P1b: owned New Project dialog (tên, parent, template LaTeX/Typst, preview path, thư mục con
  mới), cùng entry point cho Templates; ambiguous-main picker tái dùng scanner. Wizard draft
  được giữ sau dirty-guard Cancel/Save lỗi và creation lỗi; owned dialog dùng craft controls,
  initial focus, AccessKit labels và Escape. Regression cancel/create Typst, conflict sentinel,
  draft retry, ambiguous dirty-session guard, accessible controls/Escape đã pass headless.
  Cài compiler/build không tự động; form tối thiểu luôn dùng thư mục con mới, chưa cho reuse folder.
- P1c đã bắt đầu: Project menu → Main document, Set Main và Reset to project default;
  hiển thị config/detection/remembered source, reset chỉ clear registry sau chuyển thành công
  hoặc resume cùng main; Cancel giữ override/dirty buffer. Có regression reset/cancel/trust.
  Workspace persistence bản đầu đã có: per-user JSON v1 theo root+main, tối đa 64 tab/256 KiB,
  atomic write, checkpoint tối đa mỗi 2 giây khi state đổi và trước switch/dashboard/quit.
  Restore tab/active/caret/scroll, pane preset/show-left/editor mode, PDF page/zoom khi PDF sẵn;
  bỏ file mất/outside-root, đọc lại nguồn hiện tại, không lưu text/trust/keys. Recovery vẫn độc lập.
  Có test roundtrip/version/size/path rejection và reopen file mất/external change/trust reset.
  Đã bổ sung tab-order/closed-main, per-tab activation, active >64 vẫn được giữ, splitter schema,
  restore sau recovery với caret theo draft, PDF clear-on-transition/read failure và idle checkpoint.
  Có regression mới cho những nhóm này; GUI/native chưa thử. **P1c chưa hoàn tất review.**
  Đã sửa 8 findings review: close active tab reactivate; explicit line navigation xóa restored cursor/
  scroll; pending splitter độc lập mỗi pane; Escape confirm dùng cùng Cancel handler; Resume resolve
  effective main/config; wizard create-dir exclusive; project workspace không ghi layout vào global
  defaults; caret capture dùng giá trị current-frame. Có 7 regression test bổ sung cover các nhóm này.
  Đã sửa tiếp 5 findings: Escape thật không lấy mất pending trước Cancel; workspace rỗng được lưu;
  Save lỗi disarm Main Reset; wizard retry thư mục unfinished chỉ khi cùng identity và còn rỗng;
  wizard error dùng theme error + AccessKit live region. Có 5 regression mới, gồm Escape qua frame.
  Đã sửa tiếp 6 findings review cuối: caret draft không bị frame recovery ghi đè; restore tab dùng
  thẳng saved viewport trong một frame và navigation tường minh thắng; chọn explicit main trùng main
  hiện tại vẫn ghi override; PDF chỉ defer số trang, giữ zoom/fit người dùng đổi trước lần load;
  Cancel/Escape wizard trả lại draft đang sửa; Reset main ambiguous đi qua resolver, chỉ clear
  registry sau chuyển thành công. Có regression headless cho cả sáu nhóm.
  Review kế tiếp sửa 1 important + 8 nit: “Later” chỉ chặn persistence trong lúc chờ quyết định
  recovery thay vì cả phiên; manual restore không nhảy tab workspace cũ; chỉ lưu splitter khi
  người dùng kéo; tab active mất vẫn khôi phục caret tab hiện tại; lỗi lưu workspace không lặp
  toast mỗi 2 giây; Main selector scan lại file; Resume khi hết tab mở lại project; Cancel wizard
  xoá lỗi validation cũ; lỗi snapshot qua i18n; chặn tên thiết bị Windows. Có regression bổ sung.
  Vòng review thứ ba sửa 3 important + 9 nit: main/reset khi hết tab không bị short-circuit;
  template của entry point thắng draft wizard cũ; prompt recovery lỗi vẫn mở lại persistence;
  Open main đang active chọn tab; snapshot lỗi được đổi tên `.invalid` thay vì ghi đè; đóng tab
  hàng loạt một lệnh; hẹn repaint settle thay vì wake mỗi 2 giây; bỏ qua tab thiếu chỉ báo thường;
  draft không còn dùng được sau publish-open lỗi được xoá; source main stale không gắn nhãn
  remembered; căn lại zoom PDF; lưu splitter cả khi resize bằng AccessKit.
  Các vòng sau sửa tiếp: resume refresh file/config và giữ main hiện tại khi detection mới bị
  ambiguous; close_all giữ draft đúng discard và không mất recovery; snapshot không đọc được
  không bị ghi đè; quarantine `.invalid` cũng được prune; diagnostic không xoá Go To line;
  wizard trả draft/không để lại thư mục mồ côi; selector dùng scan mới và nhãn source đúng.
  Vòng review cuối: **không còn lỗi must-fix**.
  P2 đã bắt đầu: Dashboard Templates lọc theo tìm kiếm (label/mô tả/engine), số cột responsive
  theo bề rộng, empty state; wizard có preview template read-only. Sample giờ được seed thành bản
  sao writable trong thư mục người dùng bằng atomic no-clobber, nên package không cần copy sample
  và không sửa `sample/hello` trong checkout. Templates có query riêng (project search không lọc
  mẫu), grid tính cột theo kích thước card/gap thật và lọc cả mô tả đã dịch; card archived có
  badge trong All; “All projects” = thư viện trừ Trash, Archive là tập con. Main selector có ô
  lọc source; mọi entry point zoom PDF dùng cùng predicate có-PDF; bản sao sample đặt theo hash
  nội dung (`samples/<hash>/hello`) nên sửa sample tới được bản cài cũ, fallback temp khi thư mục
  trạng thái không ghi được. `sample/hello/main.tex` bị lặp 14
  lần từ commit gốc đã sửa còn một section; test PDF dùng sample checkout khi có bản build thay
  vì âm thầm skip. Cached PDF đã có thiết kế ở mục 6 nhưng chưa triển khai; shortcut registry
  đầy đủ vẫn để sau. Review riêng diff P2 đã sạch (không must-fix); P2 đã commit `67971b5`
  và đẩy vào PR #7.
  Crash smoke bằng package X11: Restore và Later→manual Restore giữ text, không ghi source.
  Theo review sau đó, workspace lưu vị trí draft riêng (`drafts`) qua Later/đóng-mở, autosave
  loại các draft vừa restore tới khi Save tường minh nhưng vẫn lưu tab khác, restore làm mới
  label/bibliography từ buffer, wizard có nhãn nhìn thấy và giới hạn chiều rộng.
  P1c đã review sạch và commit `2eee85a`; GUI/native vẫn chưa nghiệm thu thủ công.
- UI check mới nhất: **410 test pass, 5 ignored**, fmt/clippy/ratchet/required snapshots pass.
  Một lượt trước bị setup fixture `Text file busy`, retry pass; không bỏ test khỏi gate.
  Chưa thử GUI/IME thật hoặc native ba OS/máy sạch cho diff này; không coi headless là smoke install.

### Acceptance và kiểm chứng

- [ ] Integration: diff main/release được review; CI trên commit tích hợp xanh; không mất thay
  đổi riêng; cache/dedupe không làm PR hoặc main mất kiểm tra.
- [ ] Same identity: canonical root + effective main giống nhau thì Resume giữ dirty buffers,
  tabs, undo, caret, PDF và trust hiện tại. Explicit main khác vẫn là switch có dirty guard;
  không cấp trust cho session mới hoặc sau restart.
- [ ] Autosave on/off tuân thủ ở cả Dashboard/Editor, không tự build khi thiếu trust; save lỗi
  giữ dirty buffer và thông báo; recovery checkpoint không bị coi là autosave nguồn.
- [ ] Create/Open: mọi entry point giữ draft khi cancel/failure; main sentinel không bị đổi;
  invalid config/permission/scan limit không báo success giả; hậu publish báo path được giữ.
- [ ] Ambiguous TeX/Typst: picker chọn đúng main; cancel giữ session cũ; remembered override
  invalid hoặc missing có hướng reset, không bypass validation.
- [ ] Main selector: test explicit → remembered → reset → config đã đổi; rename/delete không
  làm config cũ mất khả năng mở lại; registry backcompat và không persist trust.
- [ ] Missing project: title/menu/Enter dùng cùng enable predicate; Trash cần Restore rõ ràng;
  Archive/Trash/Remove chỉ metadata, không xóa dữ liệu trên đĩa.
- [ ] Selection visible-only tiếp tục đúng qua tag/search/section; checkbox/menu không mở project.
- [ ] Workspace restore: restart không mất dirty draft, không overwrite external edit, file mất
  có trạng thái recoverable; không tự launch compiler/network hoặc tin cậy project.
- [ ] UI mới qua i18n Anh/Việt, craft-ui/theme, keyboard/focus/AccessKit/live-region/contrast;
  test cả sáng/tối, viewport nhỏ và native IME, không chỉ screenshot.
- [ ] Packaged sample có ở cả ba gói và editable trong user directory; test không có checkout/CWD.
- [ ] Stress Visual: scroll nhanh, edit formula/macros, thay figure, lỗi/retry và switch project;
  đo CPU/RAM/texture bytes/median+p95 trên fixture, kiểm stale worker không publish vào session
  khác; không dùng budget payload để tuyên bố VRAM toàn ứng dụng bị chặn ở 128 MiB.

### Ngoài đợt Preview 3

Chưa triển khai Table/Equation Designer, semantic completion, Git, plugin/MCP hay AI mới chỉ vì
bảng roadmap của reviewer đề xuất. Đây là backlog cần chốt phạm vi riêng; không rewrite stack,
không self-built typesetting engine, không mở rộng cloud/collaboration và không cam kết mốc v0.2.

## 1.2. Preview 4 — backlog đã xác minh (2026-12-10)

Đối chiếu báo cáo review cập nhật ngày 10/12 do người dùng cung cấp (bản cá nhân, không kèm
trong repo) với source tại `e300e5f`. Điểm số/roadmap trong review là nhận định định tính. Chỉ **F01–F07** dưới đây đã được xác nhận
trong code và cần regression khi sửa; QA-01/02/03, ED-01 và các nhóm WIZ/DASH/TPL/ARCH/ED-02 là
backlog/manual QA, không phải finding đã tái hiện. Một backlog duy nhất, ưu tiên rủi ro dữ liệu
trước polish:

1. **P0 — QA-01/02 (release gate).** Smoke cài đặt ba OS trên máy sạch + recovery/autosave qua
   crash thật, gồm `v0.1.0-preview.3` đã publish. IME/accessibility là **QA-03 riêng (P1)**,
   không gộp vào gate cài đặt.
2. **P1 — F01 PDF freshness.** Theo đúng thiết kế ở §1.1 mục 6 (không phải mục 6 của tài liệu):
   `SessionBuilt { build_revision }` và `OnDisk { modified, source_fingerprint }`; nhãn
   Up-to-date/Outdated/Unverified; giữ last-good PDF khi build lỗi; Export PDF cũ vẫn được phép
   nhưng có cảnh báo/xác nhận; SyncTeX chỉ dùng khi khớp fingerprint.
3. **P1 — F04 Trash active session.** Chặn Trash project đang mở hoặc đi qua close guard;
   Cancel hoặc Save lỗi không đổi metadata; Archive vẫn làm việc nếu giải thích rõ; mọi thao
   tác metadata-only.
   **Implementation local (2026-12-10):** chọn policy chặn Trash khi project còn mở, áp dụng
   row và bulk trước mọi mutation; Archive vẫn được phép. Back to editor không hiện cho
   record missing/trashed. Có regression guard và AccessKit bulk/error live-region, kiểm
   registry trên đĩa/source không đổi; chưa xác nhận native QA ba OS. Close-and-trash tự động
   chưa triển khai, không thêm dialog hoặc save/build ngầm. Checks local đạt: workspace
   tests, clippy `-D warnings`, fmt, `REQUIRE_SNAPSHOTS=1 sh scripts/ui-check.sh` (snapshots
   thực sự chạy), LaTeX sample build + diagnose không diagnostics. Typst smoke bỏ qua vì
   không có compiler; GUI/manual QA chưa chạy. F02/ED-01/Rope/retex chưa được triển khai ở bước này.
4. **P1 — F02 Resume vs Back to editor.** Một `OpenProject`/`ReturnToEditor` có semantics rõ,
   refresh scan và empty-tab policy thống nhất; giữ buffer khi Cancel hoặc Save lỗi.
   **Implementation local (2026-12-10):** Back to editor dùng `return_to_editor`, refresh scan
   và mở lại main tab nếu đã đóng hết tab; refresh/config/main-file lỗi không chặn truy cập
   buffer và không reopen/reset session theo main mới. Explicit Open giữ flow chọn main/close
   guard riêng. Regression kiểm UI action, external file addition, invalid/changed config,
   missing main, dirty text/revision/cursor/trust; review sửa hai lifecycle regressions và
   review lại không finding. Workspace tests/clippy/fmt/UI snapshots bắt buộc đều đạt;
   native manual QA còn mở.
5. **P1 — ED-01 external changes.** Phát hiện file đổi ngoài editor, không silent overwrite;
   reload/merge policy và recovery tương tác đúng.
   **Baseline đã kiểm (2026-12-10):** engine Save đã so nội dung disk với `original`/buffer,
   từ chối external edit và deletion thay vì overwrite/recreate; thêm regression kiểm dirty
   text/revision và disk giữ nguyên. Đây chưa phải ED-01 hoàn chỉnh: background detection,
   compare/keep mine/take theirs/save copy UI và save-race guarantees còn mở.
   **Engine clean reload:** thêm `reload_clean_document(index)`; nội dung không đổi là no-op,
   thay đổi cập nhật original/text/revision và indexes; dirty/deleted/unreadable giữ buffer.
   Regression Unicode/dirty/deletion, workspace tests/clippy/fmt đạt, diff review không finding.
   **Explicit UI reload:** File → Reload clean file from disk, disabled cho dirty/pending draft;
   dùng command `file.reload_clean`, reset Source/line/Visual undo và stale Find match khi đổi
   nội dung, deferred Source undo reset nếu editor chưa render. Không tự polling mỗi frame.
   Đã sửa findings stale Find/PDF-only undo và test path canonicalization; review lại sạch,
   workspace/clippy/fmt/UI snapshots bắt buộc đạt. Detection nền và dirty conflict UI còn mở.
   Ngoài ra đã sửa Replace/Replace All tăng revision để autosave không bỏ sót edit, có regression.
   **Read-only compare:** `file.compare_disk` trả base/ours/theirs nhưng không mutate; File →
   Compare file with disk mở `AppDialog::FileComparison`, `source_snapshot` trong component kit
   cho phép Tab tới vùng, cuộn Arrow/PageUp/PageDown, AccessKit role Group. Khi buffer sạch,
   dialog chỉ đọc; detection nền chưa tự động.
   **Conflict v1 (dirty):** dialog compare hiện ba lựa chọn rõ: `Use disk version`
   (`file.take_disk`, discard buffer), `Keep my version` (`file.keep_mine`, ghi đè disk),
   `Save my version as copy` (`file.save_conflict_copy`, tạo sibling `*.conflict.*` với
   `create_new`, không đụng cả hai file). Cả take/keep nhận đúng `theirs` đã xem và trả
   `SourceChanged` nếu disk đổi tiếp; take/keep reset undo/Search như reload. Có regression
   stale-snapshot và bảo toàn hai phía ở engine.
   **Detection nền:** `file.external_status` so text buffer với disk cho mọi tab; app poll
   bounded mỗi 2 giây khi ở Editor và không có dialog/pending (không I/O mỗi frame). Clean tab
   tự `file.reload_clean` (kể cả tab ẩn, reset undo tương ứng); dirty/deleted chỉ toast một lần
   cho mỗi đường dẫn, không tự ghi/không tự đổi buffer. Load lỗi/quá lớn hoặc path đổi loại
   được báo `unreadable`, không bị coi là deleted.
   **Three-way merge v2 (2026-12-12):** dialog compare (khi dirty) thêm `Merge…`; engine
   `file.merge_preview` merge `original` (base) + buffer (ours) + disk (theirs) bằng `diffy`
   (MIT/Apache-2.0), trả text hợp nhất, cờ conflict và token hash của cả ba; dialog xem trước,
   chỉ bật Apply khi sạch, conflict hiện nguyên marker `<<<<<<<` và không áp dụng. `file.merge_apply`
   từ chối token stale hoặc buffer/disk đổi sau preview, áp dụng qua transaction nên undo một
   bước; disk chỉ đổi khi Save. Có regression engine và UI. Vẫn còn race đọc-disk-giữa-apply
   (token được tính lại từ nội dung vừa đọc, không phải atomic compare-and-swap với filesystem).
6. **P1 — QA-03 IME/accessibility.** fcitx5/IBus Telex, Orca/NVDA/VoiceOver, HiDPI và
   multi-monitor trên package thật.
7. **P2 — F06 command registry.** Một bảng lệnh cho palette/menu/shortcut/toolbar với enable
   predicate và handler; shortcut Dashboard/Editor nhất quán, không xuyên dialog.
   **Increment local (2026-12-10):** palette catalog hiện là nguồn chung cho enabled predicate
   và handler; shortcut Save/Save all/Find/Find+replace/Find in project/Compile/Open project/
   Zoom/Show PDF/Show log gọi `run_command` và chỉ chạy khi `command_enabled`, nên không còn
   path shortcut bỏ qua predicate (ví dụ zoom khi chưa có PDF). Chưa thống nhất toolbar/menu
   entries với catalog, chưa typed ID/JSON adapter, chưa có test bàn phím end-to-end cho mọi
   mục; dialog vẫn chặn shortcut qua `open_dialogs().is_empty()`.
8. **P2 — F07 bounded PDF load.** Regular-file/identity check, bounded hoặc worker load, hủy và
   stale-result guard; đo CPU/RAM trước khi đặt budget.
   **Increment local (2026-12-10):** `read_regular_pdf` từ chối non-regular (FIFO/device), giới
   hạn 256 MiB, đọc qua handle và kiểm đúng số byte; thumbnail cũng chỉ nhận regular file.
   Residual: path có thể bị thay giữa metadata check và open (đã ghi chú trong code); parser
   vẫn chạy UI thread và chưa đo CPU/RAM, chưa có worker/cancel.
   **F01 freshness follow-up:** dirty buffer giờ làm PDF `Outdated` (không chỉ so file trên
   đĩa), Export cảnh báo đúng; SyncTeX hai chiều kiểm freshness tại thời điểm bấm thay vì dùng
   state cache. Có regression cho cả hai. Việc phát hiện file nguồn mới thêm ngoài app trong
   fingerprint vẫn mở.
   **Fingerprint fresh scan (2026-12-11):** `pdf_fingerprint` scan lại root (`scan_root`) thay
   vì dùng danh sách cached, nên file thêm ngoài app làm PDF `Outdated`/Export cảnh báo; fallback
   cached khi scan lỗi/ScanLimit. Có regression. Chi phí: một scan mỗi lần tính fingerprint
   (debounce 1 s sau edit, check 5 s, build/export), ~0,8 ms/100 file và ~30 ms/3.900 file đo
   ở F03 — UI thread; chưa chuyển worker và chưa đo p95.
9. **P2 — F03 scan performance.** Đo 100/1.000/4.000 file và I/O chậm; chỉ tối ưu sau khi có số.
   **Đo local (2026-12-10, release, 1 lần, tempdir local):** `Project::open` 100 file
   ~0,82 ms, 1.000 file ~7,9 ms, 3.900 file ~30,5 ms; `refresh_files` tương ứng ~0,13 / 1,2 /
   5,2 ms. **4.000 file bị từ chối** (`ScanLimit`, hard cap tại `files.len() >= 4000`) chứ không
   chậm — project lớn hơn cap không mở được, đây là quyết định sản phẩm cần chốt trước khi tối
   ưu tốc độ. Chưa đo p95/IO chậm/FS ngoài tmpfs; chưa thay đổi code path scan.
10. **P2 — F05 bulk actions.** Archive/Unarchive/Trash/Restore/Remove theo section và trạng thái
    record; mixed selection có chính sách; đổi filter không tác động item ẩn.
    **Increment local (2026-12-10):** nút bulk theo section — Archive/Unarchive/Trash ở
    All/Workspace, Unarchive ở Archive, Restore ở Trash; mixed selection chỉ đổi record mà action
    áp dụng, count báo đúng số đổi; guard active-project chỉ chạy trên danh sách áp dụng. Có
    unit test cho policy. Bulk Remove và hành vi trên tab bị ẩn vẫn mở.
11. **P2 — Workspace identity + bibliography buffer.** Token nhận dạng project trong snapshot để
    không khôi phục nhầm project tạo lại cùng path; `\cite` thấy entry trong `.bib` đang mở.
    **Bibliography buffer (2026-12-10):** `Bibliography::load_with_buffers` (bib crate) nhận
    text buffer cho path đang mở; engine refresh/complete dùng buffer dirty thay disk, nên entry
    chưa lưu (kể cả draft phục hồi) hiện trong citation completion; có regression. Workspace
    identity token chưa làm.
    **Panel dùng buffer (2026-12-11):** `Session::live_bibliography()` công khai và panel
    Bibliography/citation window đọc nó thay cache, nên sửa `.bib` chưa lưu hiện ngay trong
    panel; entry editor/source jump vẫn dựa trên key đó. Có regression ở engine.
    **Workspace identity (2026-12-10):** snapshot v2 mang `identity` = hash(canonical root +
    creation time); project tạo lại cùng path không khôi phục layout/caret của bản cũ. Có
    regression (bỏ qua khi filesystem không có creation time). Snapshot v1 bị coi là invalid
    nên người dùng hiện tại mất một lần restore layout — chỉ layout/caret, không mất source;
    đã ghi giới hạn fallback trong code.
12. **P2 — Linux packaging CI.** Build/extract `.deb`, `typesetcraft-cli --version`,
    `desktop-file-validate`; nâng action Node 24 (checkout/upload-artifact/cache).
    **Increment local (2026-12-10):** `ci.yml` thêm job `package-linux` build `.deb` bằng
    script hiện có, extract rồi chạy binary `typesetcraft-cli --version`, validate desktop
    entry từ gói và upload artifact; workflow dùng `actions/checkout@v7`,
    `actions/upload-artifact@v7` (major mới nhất tra registry), `Swatinem/rust-cache@v2`.
    YAML parse đạt; **chưa chạy trên GitHub Actions** vì chưa push, cần CI thật xác nhận action
    major và package build.
13. **P3 — WIZ/DASH/TPL/ARCH/ED-02.** Inline wizard validation, Recent/Favorites, template nhiều
    file/rendered preview có license, tách application lifecycle theo trách nhiệm, Equation/Table
    Designer. Đây là chỗ §1.2 **chủ động hạ** WIZ-01/DASH-01/ARCH-01 từ P2 của review xuống P3
    để dồn vào dữ liệu/QA trước; không phải review xếp P3.
    **WIZ-01 (2026-12-10):** New Project dialog validate read-only ngay khi nhập tên, hiện lỗi
    inline (live region) và disable Create đến khi target hợp lệ; lỗi submit cũ vẫn hiện nếu
    chưa có lỗi inline. Có test AccessKit disabled.
    **DASH-01 Favorites (2026-12-10):** record có cờ `favorite` (serde default, chỉ metadata,
    `set_favorite`); dashboard thêm section Favorites (icon bookmark), menu row Add/Remove,
    filter ẩn trash; có test roundtrip registry và filter. Recent đã có qua sort Modified;
    chưa thêm bảng Recent riêng. TPL/ARCH/ED-02 chưa làm.
    **ED-02 designer v1 (2026-12-11):** Insert → Table designer (1–8 hàng/cột, header,
    booktabs, caption, label, sửa từng ô; escape `& % $ # _ { } \ ~ ^`; booktabs chèn comment
    nhắc `\usepackage{booktabs}`) và Equation designer (formula, numbered, label). Chỉ **chèn
    mới** tại cursor qua `file.insert`; không sửa bảng/công thức có sẵn, không auto-apply.
    Có unit test source/escape/limit; Typst vẫn dùng snippet; chưa có live preview trong dialog
    và chưa edit cell của bảng đang có (cần TC06 roundtrip).
    **TC07 table cell v1 (2026-12-11):** View → Table cells… liệt kê cell của `tabular`/
`tabular*`/`tabularx`/`array` với byte range chính xác (tôn trọng `\&`, `$…$`, brace depth,
rule rows; bỏ qua bảng lồng nhau). Sửa một cell chỉ thay range đó qua transaction; chặn
newline/`&` chưa escape/brace lệch/stale; có test engine + UI. **Rows v1 (2026-12-12):** dialog
có “Insert row below”/“Delete row”; engine xác định dòng theo cell offset, chỉ chèn/xoá khi bảng
xuống dòng (bảng inline bị từ chối), hàng mới theo số cột, qua transaction/undo; xoá hàng cuối bị
chặn. **Columns v1 (2026-12-12):** “Insert column right”/“Delete column” áp dụng cho spec đơn
giản (chỉ chữ cái, ví dụ `ll`, `Xc`), thêm/bớt đúng một ký tự spec và một cell mỗi hàng, vẫn qua
transaction/undo; spec có `|`, `@`, `>`, `p{}`, `*{}` bị từ chối để sửa tay. Chưa alignment/
booktabs editor, chưa CSV/TSV paste, chưa Typst table.

**TC08 live preview v1 (2026-12-12):** dialog Equation designer hiện bản xem trước ngay dưới ô
công thức: debounce 400 ms, chạy nền qua `typesetcraft_build::render_math` trong thư mục tạm
(standalone + amsmath/amssymb/mathtools + macro một dòng lấy từ preamble của main file), huỷ lượt
cũ khi công thức đổi, không sửa source và không gọi TC05. Chỉ chạy khi project đã được duyệt
compile; chưa duyệt thì dialog hiện hint. Lỗi compile hiện nguyên văn. Hạn chế: package khác
trong preamble không có trong preview (chỉ macro một dòng), công thức dạng environment được đưa
nguyên vào, chưa preview Typst, chưa hiện số thứ tự/label trong hình.

**TC09 Figure designer (2026-12-11):** Insert → Figure designer… (LaTeX): chọn ảnh qua
    file picker và lưu path project-relative, caption/label, width full/half/natural;
    `\includegraphics{\detokenize{…}}` để tên có `_`/space vẫn đọc được. Path tuyệt đối/`..`
    bị chặn trong dialog; app kiểm ảnh tồn tại và nằm trong root (canonicalize) trước khi chèn.
    Có unit test + app regression; compile smoke bằng latexmk với ảnh PDF thật. Chưa hỗ trợ
    placement tuỳ biến ngoài `[htbp]`, chưa chỉnh figure có sẵn.
    **TPL multi-file v1 (2026-12-11):** template Report/Book có thêm `sections/*`/`chapters/*`,
    main `\input` chúng; dialog hiện danh sách file (`Template files: …`); tạo project ghi main
    + từng file phụ qua staged `persist_noclobber` trong thư mục mới, chặn path không
    project-relative, rollback các file đã ghi nếu một file lỗi. Có regression file phụ và
    compile smoke bằng latexmk (PDF tạo). Chưa có gallery offline/rendered preview,
    license/dependency metadata hay ZIP template import.
    **TPL provenance (2026-12-11):** dialog hiện provenance từng template
    ("Original TypesetCraft template · MIT OR Apache-2.0", có bản dịch Việt); không tuyên bố
    publisher hay asset bên thứ ba. Rendered preview/gallery và ZIP import vẫn mở.
    **ARCH-01 increment (2026-12-11):** release/quit flow (`request_release`,
    `request_main_reset`, `finish_release`, `finish_quit`) chuyển sang `lifecycle.rs`; điều kiện
    "đang chờ quyết định/đã duyệt quit" gom vào `lifecycle_blocked()`, dùng chung ở dashboard,
    build guard và phím tắt. Hành vi không đổi, toàn bộ lifecycle tests cũ vẫn chạy; chưa tách
    `AppDialog` host hay session/build ra khỏi app struct.

Bảng xác minh F01–F07 (đã đọc code, không chỉ đọc review):

| ID | Bằng chứng tại `e300e5f` |
|---|---|
| F01 | `pdf_pane.rs` dùng `last_good_pdf().or(main.pdf)`; Export gate `loaded_pdf`, không có provenance/stale |
| F02 | `DashboardAction::Resume` chỉ đổi `screen`; click project đi `resume_project` có refresh/empty-tab |
| F03 | `resume_project` gọi `Project::open_with_main` nhiều lần; mở project còn preflight + refresh |
| F04 | `can_open` chặn record trashed nhưng Back to editor bỏ qua policy session/record |
| F05 | Bulk Archive/Trash hiện ở mọi section, không theo trạng thái record |
| F06 | Dashboard return trước shortcut handler; menu/palette/shortcut chưa chung bảng lệnh |
| F07 | `std::fs::read` toàn bộ PDF, kể cả PDF adopt trên đĩa, không bound/identity |

Gate: `cargo test --workspace`, clippy `-D warnings`, fmt,
`REQUIRE_SNAPSHOTS=1 sh scripts/ui-check.sh`; mọi thay đổi PDF/recovery phải có regression.

## 1.3. Roadmap mở rộng — chọn lọc ý tưởng TeXCraft (2026-12-10)

Tích hợp đề xuất từ bản addendum TeXCraft theo yêu cầu; đây là **backlog đề xuất, không phải
feature đã làm, dependency đã duyệt hoặc cam kết release**. Mục này là nơi theo dõi chính,
không tạo ticket trùng §1.2. Tham chiếu TeXCraft tại revision
`210b1f195b3c2e889866ff8aff8dca33d5b8a5c3`: đã kiểm tra lại README, workspace/buffer
manifests, integration notes và testing docs. Không đọc implementation source ngoài, chạy
benchmark hoặc native QA; kết luận dưới đây phân biệt tài liệu upstream với kiểm chứng runtime.

Baseline local đối chiếu: `94a75e2b1c16750b4f704279293232a8a3e5d251` trên
`feat/pdf-freshness`. F01 đã có implementation, còn regression và acceptance/runtime khi
release; bảng bằng chứng tại `e300e5f` trong §1.2 là lịch sử, không dùng để kết luận F01 chưa
làm. Commit merge PR #10 `1d015df` có trong local object database nhưng không phải ancestor
của HEAD này; chưa xác minh trạng thái remote trong lần cập nhật.

### Thứ tự và ranh giới

- **Không đổi ưu tiên §1.2:** QA-01/02 P0; F04, F02, ED-01 và QA-03 P1 trước F06 P2.
  F07/F03/F05, workspace identity/bibliography buffer và packaging vẫn giữ trong backlog.
  WIZ/DASH/TPL/ARCH/ED-02 vẫn P3 của Preview 4; các nhãn TC không tự nâng ưu tiên đó.
- Local-first, LaTeX **và** Typst; Source là dữ liệu chuẩn, Visual chỉ là projection.
  Không ép hai ngôn ngữ dùng chung parser hoặc phát sinh LaTeX trong file Typst.
- **License gate trước đọc source/clone/build:** kiểm tra license/NOTICE và dependency closure
  tại revision cụ thể. Không đọc/link source GPL/LGPL/AGPL; không dùng TexLab. Chưa rõ license
  thì dừng ở metadata/tài liệu; chạy process ngoài không miễn trừ quy định này.
- Compiler vẫn là process ngoài; không bundle/link TeX distribution hoặc Typst. Không đổi
  pinned Craft/egui revision trong feature này; nâng revision là thay đổi riêng.
- UI mới dùng `craft-ui`/`craft-theme`, `AppDialog`, `i18n::t` + bản dịch Việt và checklist
  keyboard/focus/AccessKit/live-region/contrast. Asset mới phải có license và `ATTRIBUTION.md`.
- AI off-by-default; giữ exact request preview và explicit Send theo `AI-PLAN.vi.md`.
  Không có truyền manuscript, bật network, build hoặc cấp trust ngầm qua automation.

### Kết quả kiểm tra license retex (2026-12-10)

- `git ls-remote` xác định `main`/HEAD upstream là
  `50ab4fb6060cd8ff4d8d038413497653e9775b3b`.
  [LICENSE tại revision này](https://gitlab.com/severin-lemaignan/retex/-/raw/50ab4fb6060cd8ff4d8d038413497653e9775b3b/LICENSE)
  là **CC0 1.0 Universal**;
  [workspace manifest](https://gitlab.com/severin-lemaignan/retex/-/raw/50ab4fb6060cd8ff4d8d038413497653e9775b3b/Cargo.toml)
  khai báo `CC0-1.0`, và
  [manifest retex-engine](https://gitlab.com/severin-lemaignan/retex/-/raw/50ab4fb6060cd8ff4d8d038413497653e9775b3b/crates/retex-engine/Cargo.toml)
  kế thừa license workspace. **Không còn chặn TC05 vì chưa rõ license gốc**; CC0 không thuộc
  nhóm GPL/LGPL/AGPL bị repo loại trừ.
- Đã kiểm dependency/feature metadata và upstream lockfile trong mục bên dưới; kết quả là
  **registry license review**, chưa clearance provenance từng file, third-party notices,
  fixtures/fonts/packages hoặc graph feature/target cuối cùng. Không suy ra mọi dependency
  đều CC0; `retex-data` có license riêng và bị loại khỏi cấu hình POC.
- TC05 giữ **research có điều kiện**: bước tiếp theo là chốt graph feature/target, NOTICE và
  thiết kế external worker tối thiểu. Không link/bundle TeX distribution hoặc Typst; process
  ngoài không tự là sandbox. Chưa phê duyệt dependency mới, phân phối binary hoặc production.
- **TexLab khác retex:** [TexLab](https://github.com/latex-lsp/texlab) là language server LSP
  cho LaTeX/BibTeX, không phải compiler dựng PDF. Repo upstream ghi **GPL-3.0**; policy
  `CLAUDE.md` hiện vẫn loại TexLab, không thay đổi theo kết quả CC0 của retex.

### Dependency review retex 2.10.4 (2026-12-10)

**Phạm vi:** metadata crates.io cho release `2.10.4` và
[Cargo.lock upstream tại `50ab4fb`](https://gitlab.com/severin-lemaignan/retex/-/raw/50ab4fb6060cd8ff4d8d038413497653e9775b3b/Cargo.lock).
Lockfile chứa **242 packages: 215 registry + 27 workspace**, gồm cả dev/optional/WASM/Python
và nhiều target; không được coi toàn bộ là runtime closure của worker. SHA-256 lockfile:
`8a3f5d9fed756c430c855a342f908e5fe8bfb1194db68c71cd79cbc46a2da896`.
Chỉ đọc metadata, không tải implementation source, chạy build script hoặc compile.

**Kết quả quét 215 registry packages:** truy vấn từng `name/version` qua
`https://crates.io/api/v1/crates/{name}/{version}`; **215/215 có license declaration**, không
lỗi fetch, checksum registry khớp 215 checksum trong lockfile. Đây chỉ là đối chiếu metadata,
không xác minh nội dung archive. Không thấy declaration bắt buộc GPL/LGPL/AGPL trong tập này:
`r-efi 6.0.0` có `MIT OR Apache-2.0 OR LGPL-2.1-or-later` nên có thể chọn MIT/Apache thay vì
LGPL; không chặn chỉ vì chuỗi license có chữ LGPL. Các package workspace, đặc biệt
`retex-data`, **không nằm trong kết luận 215 registry packages này**.

Các nghĩa vụ không được bỏ qua khi tạo NOTICE cho artifact thực tế:

| Package/version trong lockfile | License declaration / việc cần làm |
|---|---|
| `jpeg-encoder 0.7.1` | `(MIT OR Apache-2.0) AND IJG`: chọn MIT/Apache **và** giữ nghĩa vụ IJG |
| `ring 0.17.14` | `Apache-2.0 AND ISC`: phải đáp ứng cả hai, không chọn một |
| `unicode-ident 1.0.27` | `(MIT OR Apache-2.0) AND Unicode-3.0`; giữ Unicode notice khi có trong artifact |
| `yoke 0.8.3`, `yoke-derive 0.8.4`, `zerofrom 0.1.8`, `zerofrom-derive 0.1.8` | `Unicode-3.0`; kiểm version cụ thể và notice trong graph cuối cùng |
| `webpki-roots 1.0.11` | `CDLA-Permissive-2.0`; dữ liệu trust roots có license riêng, không gọi chung là MIT |
| `target-lexicon 0.13.5` | `Apache-2.0 WITH LLVM-exception`; giữ license/exception text |
| `brotli-decompressor 5.0.3` và các declaration legacy có `/` | Không tự rewrite thành SPDX `AND`/`OR`; kiểm license text trước phân phối |

**Còn lại trước build/distribution:** graph OS/features đã resolve ở mục tiếp theo; cần kiểm
lại trong workspace tích hợp và native builds. Exact pin không khóa transitive versions nên
phải lưu lockfile POC riêng.
Rà license/NOTICE và provenance của files/native payload thực sự đóng gói, không chỉ trường
`license` registry. Chưa audit RustSec/CVE hoặc chứng minh sandbox an toàn. MSRV retex metadata
là Rust 1.88, thấp hơn `rust-version = "1.98"` của workspace hiện tại; native C toolchain vẫn
là yêu cầu cần kiểm riêng. Kết luận **không có blocker copyleft bắt buộc từ registry metadata
đã quét**, không phải approval production hay chứng nhận pháp lý đầy đủ.

| Nhánh / bằng chứng metadata | Kết luận cho POC |
|---|---|
| [retex dependencies](https://crates.io/api/v1/crates/retex/2.10.4/dependencies): engine/font/image/lua/pdf/bib/lsp/fragments/odf/pdfx/svg/synctex/texlive cùng nhiều dependency không optional | Umbrella crate rộng; `default-features = false` **không** loại hết engine/image/Lua hoặc biến nó thành language service nhỏ |
| [retex feature map](https://crates.io/api/v1/crates/retex/2.10.4): default = `download`, `jxl`; `download` bật archive + `retex-texlive/download`; `bundled` bật archive + `retex-data` | Cấu hình worker POC dự kiến `retex = { version = "=2.10.4", default-features = false }`, không `download`/`bundled`/`jxl` trước khi có nhu cầu. Đây là cấu hình đề xuất, **chưa thêm vào Cargo.toml**. Tắt feature download không thay thế network/trust enforcement ở process boundary |
| [retex-data 2026.1.0](https://crates.io/api/v1/crates/retex-data/2026.1.0) khai báo license `non-standard`, mô tả archive TeX Live bundle `core`; dependency optional của `retex`, xuất hiện trong workspace lockfile | **Không bật `bundled`, không phân phối retex-data**: license không được CC0 umbrella bao phủ, và bundle TeX distribution không phù hợp policy hiện tại. Lockfile có package không có nghĩa POC đã bật nó |
| [retex-lua dependencies](https://crates.io/api/v1/crates/retex-lua/2.10.4/dependencies): `mlua` với `lua53,vendored`; lock ghi `mlua 0.11.6` → `mlua-sys 0.10.0` → `lua-src 550.0.0`, `luajit-src 210.6.6+707c12b` | Có native vendored/build-tool dependency; cần compiler C và review NOTICE cho artifact thực tế. Metadata `vendored` kích hoạt cả hai source packages, **không đủ để kết luận LuaJIT được compile khi chọn lua53**. Không nhầm vendored Lua với bundled TeX distribution |
| `libmimalloc-sys 0.1.49` → `cc`; `landlock` chỉ Linux; `windows-sys` chỉ Windows | Không coi Rust-only hoặc sandbox ba OS tương đương; kiểm native toolchain, kill/cleanup và quyền từng OS. `unsafe_code = forbid` của workspace không chứng minh third-party native code không dùng unsafe |
| [retex-lsp 2.10.4 dependencies](https://crates.io/api/v1/crates/retex-lsp/2.10.4/dependencies): normal chỉ `retex-diag ^2.10.4` và `serde_json ^1.0`; `retex-diag` không có normal/build dependencies; package retex-lsp khai báo CC0-1.0 | **TC04 có đường đánh giá nhỏ, tách compiler**: chọn trực tiếp retex-lsp, không kéo umbrella retex chỉ để lấy completion/hover. API/capability vẫn cần POC xác minh; không suy diễn full TeX compatibility từ dependency nhỏ |

### Graph theo OS/features — resolver check (2026-12-10)

Đã chạy **20 lần `cargo metadata --filter-platform`**, trên project probe độc lập ngoài repo,
root dependency exact `=2.10.4`, một lockfile riêng mỗi profile; lần resolve đầu tạo lockfile,
các target tiếp theo dùng `--locked`. Đây là **fresh resolution từ registry hiện tại**, không
phải replay Cargo.lock upstream đã audit ở trên; transitive versions có thay đổi. Cargo tải
package archives để đọc manifest, không đọc implementation thủ công, không chạy build scripts,
`build`, `test` hoặc binary. Không sửa dependency/lockfile TypesetCraft.

Đếm package unique `name/version` reachable qua normal/build edges từ probe root sau target
filter, **bao gồm retex/retex-lsp nhưng không gồm probe root hoặc dev-only edges**:

| Profile | Linux x86_64 GNU | Windows x86_64 MSVC | macOS Intel | macOS ARM64 |
|---|---:|---:|---:|---:|
| `retex`, `default-features=false` | 131 | 130 | 128 | 128 |
| `retex`, mặc định (`download+jxl`) | 183 | 183 | 180 | 180 |
| `retex`, không defaults + `download` | 164 | 164 | 161 | 161 |
| `retex`, không defaults + `jxl` | 150 | 149 | 147 | 147 |
| `retex-lsp`, không defaults | 7 | 7 | 7 | 7 |

Targets lần lượt: `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`,
`x86_64-apple-darwin`, `aarch64-apple-darwin`. Counts là dependency/build surface, **không**
đại diện số package link vào artifact, thời gian compile hoặc binary size. Cross-target
metadata chạy trên Linux host không phải native cross-build; host/proc-macro/build-script
feature resolution và nhánh native thực sự compile còn cần kiểm bằng build trên từng OS.

**Nhánh đã xác minh trong resolve graph:**

- Minimal Linux thêm `landlock 0.4.8`, `enumflags2 0.7.12`, `enumflags2_derive 0.7.12`
  so với minimal macOS. Windows thay bằng `windows-sys 0.61.2`, `windows-link 0.2.1`.
  macOS Intel/ARM64 cùng package set/count ở lần resolve này; không chứng minh sandbox/runtime
  tương đương. Không có Landlock dependency trên macOS/Windows.
- Cả bốn minimal graph vẫn có `mlua 0.11.6` (`lua53,vendored`), `mlua-sys 0.10.0`,
  `lua-src 550.0.0`, `luajit-src 210.6.6+707c12b`, `libmimalloc-sys 0.1.49`, `cc 1.13.0`.
  LuaJIT source package reachable không chứng minh LuaJIT engine được compile; build script
  chưa chạy. Minimal không có `ureq`, `rustls`, `aws-lc-sys`, `jxl-oxide` hay `retex-data`.
- `download` thêm HTTP/TLS/archive: `ureq 3.6.0`, `rustls 0.23.48`, `ring 0.17.14`,
  **`aws-lc-rs 1.19.0`/`aws-lc-sys 0.47.0` và `cmake 0.1.58`**, cùng `tar`, `lzma-rust2`,
  `sha2`, trust roots. Không chỉ là một Rust HTTP dependency: native crypto/build-tool surface
  tăng. `aws-lc-sys` khai báo license compound nhiều `AND`; phải giữ đầy đủ third-party notices.
- `jxl` thêm 19 packages trên các target đã kiểm, gồm `jxl-oxide 0.12.6`, nhóm `jxl-*`,
  Brotli và tracing; không tự bật `download`. Default kết hợp cả hai nhánh.
- Standalone LSP chỉ 7 packages: `retex-lsp 2.10.4`, `retex-diag 2.10.4`,
  `serde_json 1.0.157`, `serde_core 1.0.230`, `itoa 1.0.19`, `memchr 2.8.4`, `zmij 1.0.23`.
  Không compiler/Lua/image/network/native C dependency trong graph này; vẫn phải kiểm API
  thực tế trước khi khẳng định cung cấp đủ semantic features cần dùng.
- `bundled` chỉ chạy **`cargo generate-lockfile` (index-only)**: resolve có
  `retex-data 2026.1.0`; không tải payload hoặc chạy full target graph cho profile bị loại này.
  Cạnh `bundled → retex-data` không target-gated trong manifest metadata; không cần build bốn
  OS để tái xác nhận lý do loại. Không báo counts target-filtered cho profile này.

Mọi package trong 20 graph có license metadata; không có declaration bắt buộc GPL/LGPL/AGPL.
Đây là kiểm metadata manifest từ registry, khác tập 215 package/version upstream và không
thay thế NOTICE/provenance audit. Không suy từ `default-features=false` rằng feature không
thể bật lại: nếu một dependency khác kéo cùng crate với `download`, Cargo sẽ unify features;
POC cần check graph **trong workspace tích hợp thực tế** và fail khi xuất hiện feature cấm.

**Tái lập:** probe tối thiểu có dependency `retex = { version = "=2.10.4",
default-features = false }`; đổi features/root crate theo bảng, chạy
`cargo metadata --format-version 1 --filter-platform <target> --locked`, duyệt
`resolve.nodes[].deps[].dep_kinds` normal/build từ `resolve.root`. Nếu chưa có lockfile,
resolve lần đầu không `--locked`; sau đó lưu lockfile, không so counts với fresh resolve tương lai.
SHA-256 lockfile probe minimal:
`b55b270a24b4ca54ba37011addf80f1cce76b0d3c542798bb6b56d8067760236`;
standalone LSP:
`f3bded4179821b6bac6d5116eae4e041cc6329355e81fb660db33fe46c926b87`.
Lockfiles probe hiện là dữ liệu nghiên cứu tạm, chưa được thêm vào repo; khi bắt đầu POC phải
lưu lockfile được duyệt và rerun các checks trên môi trường native, không dùng hash thay file.

**Quyết định:** chọn minimal external worker cho TC05 và standalone LSP cho TC04 để thử;
không default/download/bundled, JXL chỉ mở sau nhu cầu và benchmark. Graph gate đã kiểm cho
các cấu hình trên; còn native build/cleanup/sandbox, API/compatibility, NOTICE/provenance và
RustSec/CVE. Chưa cho phép production hoặc tự động download toolchain/packages.

### LICENSE/NOTICE review — archive thực tế (2026-12-10)

Đã inventory **186 package/version** trong union 20 graph ở trên, đọc **315 legal files**
(tên LICENSE/LICENCE/COPYING/COPYRIGHT/NOTICE/AUTHORS/PATENTS/THIRD-PARTY và biến thể), kể cả
legal files trong vendored directories; không đọc implementation/build scripts, không extract
hoặc chạy archive. Minimal + standalone LSP có **133 package/version**, tìm thấy 216 legal
files; 23 package không có file khớp naming pattern. Không tìm thấy file có basename NOTICE
trong phạm vi inventory này; **không có file tên NOTICE không đồng nghĩa không có nghĩa vụ
attribution**, hoặc không có legal notice trong README/header chưa kiểm.

| Nhóm | Bằng chứng thực tế và xử lý trước phân phối |
|---|---|
| 22 crate `retex* 2.10.4` trong minimal/LSP | Archive không kèm legal file riêng. `.cargo_vcs_info.json` của `retex` và `retex-lsp` trỏ `50ab4fb6060cd8ff4d8d038413497653e9775b3b`, khớp upstream LICENSE CC0 đã kiểm. Bổ sung bản CC0 có nguồn/revision vào bộ third-party license khi đóng gói; kiểm release provenance từng crate còn lại. Thiếu file license trong crate **không tự biến CC0 thành license cấm**, nhưng không báo package tự đủ legal materials |
| `mlua-sys 0.10.0` | Archive không kèm license file. VCS metadata trỏ `e7fa8d75bb3947648605562694d03c1ce4c82b20`, path `mlua-sys`; [LICENSE root đúng commit](https://raw.githubusercontent.com/mlua-rs/mlua/e7fa8d75bb3947648605562694d03c1ce4c82b20/LICENSE) là MIT, copyright A. Orlenko 2019–2021 và rlua 2017. Đưa nguyên license text này kèm provenance vào materials; đối chiếu scope của subcrate khi duyệt POC |
| `mlua 0.11.6`, `lua-src 550.0.0` | Có license text: mlua giữ cả Orlenko + rlua; lua-src LICENSE gồm wrapper Orlenko **và Lua.org/PUC-Rio**. Không chỉ ghi chung “Lua — MIT” hoặc bỏ copyright native Lua khi phân phối worker |
| `libmimalloc-sys 0.1.49` | Có wrapper `LICENSE.txt` (Octavian Oncescu) và `c_src/mimalloc/v2/LICENSE`, `v3/LICENSE` (Microsoft/Daan Leijen). Giữ license wrapper + native version thực tế dùng; graph chưa xác định version C nào được compile |
| `luajit-src 210.6.6+707c12b` | Có wrapper LICENSE và `luajit2/COPYRIGHT`, gồm Mike Pall, Lua.org/PUC-Rio và dlmalloc public-domain statement. Nếu phân phối source/cache phải giữ các material đó; graph reachable chưa chứng minh LuaJIT có trong worker binary. Không gán license cho artifact chỉ từ package presence |
| `jpeg-encoder 0.7.1` | Có MIT, Apache và `LICENSE-IJG`. IJG yêu cầu documentation khi phân phối executable ghi **“this software is based in part on the work of the Independent JPEG Group”**; source distribution giữ legal text và ghi rõ modifications. Tuy nhiên file IJG mở đầu tự mô tả là **“Chromium-local”**, nói upstream thiếu file: đây là cảnh báo provenance cần đối chiếu upstream/release archive trước khi chốt NOTICE, không tự sửa/bịa nguồn hoặc coi clearance hoàn tất |
| `unicode-ident 1.0.27`, `yoke/zerofrom` và derive crates | Có Unicode license text; giữ copyright/permission notice trong copies hoặc documentation. Với unicode-ident phải đáp ứng `(MIT OR Apache-2.0) AND Unicode-3.0`, không chọn MIT để bỏ Unicode notice |
| Nhóm MIT/BSD/ISC/Zlib còn lại | Giữ license/copyright/disclaimer đúng file và version được phân phối. BSD có binary redistribution condition và no-endorsement; một link SPDX đơn lẻ không thay thế notice text. Chọn permissive alternative cho `OR`, giữ mọi thành phần `AND` |
| Optional `download`: `ring 0.17.14` | Legal files có `LICENSE`, `LICENSE-BoringSSL`, `LICENSE-other-bits`, once_cell licenses và fiat LICENSE (file này dẫn chiếu AUTHORS, cần kiểm attribution bổ sung). Nếu bật lại, không chỉ chép license ISC top-level; giữ license material liên quan third-party code thực tế phân phối |
| Optional `download`: `aws-lc-rs 1.19.0`, `aws-lc-sys 0.47.0`, `webpki-roots 1.0.12` | AWS-LC có license texts lớn gồm third-party conditions; inventory không thay review từng phần native được build. CDLA-Permissive 2.0 của roots §2.1 yêu cầu cung cấp agreement text khi share Data; không áp vào mọi output PDF như thể PDF chứa trust-root dataset |
| Optional JXL: `brotli-decompressor 5.0.3`, `alloc-stdlib 0.2.4` | Brotli LICENSE thực tế là BSD-3-Clause với binary attribution + no-endorsement; không đoán `/` trong registry là `AND`/`OR`. alloc-stdlib không có legal file theo pattern; nếu bật JXL cần lấy license/provenance đúng release trước phân phối |

**Release acceptance bổ sung (chưa thực hiện):**

1. Lưu selected lockfile + package checksum, selected license branch, nguồn/path và nguyên
   legal text cho dependency/native/data **thực sự phân phối**, phân biệt runtime, build-only,
   source package và test fixture. Không đưa font/test asset vào app chỉ vì có trong crate.
2. Gói third-party license materials cùng installer/archive và cho mở offline từ About/Legal;
   thêm acknowledgement IJG nếu artifact có jpeg-encoder. Không gọi bộ tổng hợp này là file
   NOTICE bắt buộc chung cho mọi license; Apache NOTICE chỉ cần bảo toàn nếu upstream có
   notice liên quan theo license, ngoài nghĩa vụ LICENSE/copyright khác.
3. Resolve missing-package legal material cho retex/mlua-sys và cảnh báo provenance IJG;
   kiểm package checksum với registry và đối chiếu source release khi có bất thường trước
   distribution. Chưa kết luận malicious/tampered chỉ từ wording lạ.
4. Rerun theo artifact/native build của từng OS sau tích hợp, review RustSec/CVE và sandbox
   riêng. Lần này **chưa tạo NOTICE production hoặc thêm dependency**, chưa clearance binary;
   các điểm còn thiếu là gate phân phối, không mặc định cấm tiếp tục nghiên cứu local.

### Review kiến trúc TeXCraft và quyết định áp dụng

| Bằng chứng upstream tại `210b1f1` | Kết luận cho TypesetCraft |
|---|---|
| [README](https://github.com/skadge/texcraft/blob/210b1f1/README.md) nêu retex là typesetting engine và language server; [workspace manifest](https://github.com/skadge/texcraft/blob/210b1f1/Cargo.toml) khai báo `retex = "2.10.4"`, `retex-lsp = "2.9"`, không có TexLab | Không mô tả TexLab là thành phần của TeXCraft. Manifest/README được kiểm không chứng minh TexLab chưa từng được dùng ở mọi phiên bản; đây là kết luận cho baseline đang tham khảo |
| [Integration notes](https://github.com/skadge/texcraft/blob/210b1f1/docs/retex-changes.md) mô tả `retex_lsp::Server` **in-process**, `Server::handle` nhận JSON-RPC notifications và typed queries cho completion/hover/definition/code actions | TC04 không mặc định là LSP subprocess. Spike có thể chọn typed local API hoặc external LSP sau khi kiểm dependency; compiler-process rule không tự cấm language service in-process. Giữ API tối thiểu theo nhu cầu, không dựng framework provider trước |
| Cùng notes mô tả desktop dùng `retex::Worker` với preamble snapshot, progress qua channel; có **fallback in-process** nếu worker không start, CLI/tests cũng in-process; cancel giữ worker/snapshot | Chỉ học persistent worker/invalidation; **không sao chép fallback in-process** vào TC05. Build worker không start phải báo lỗi, không đổi backend hoặc trust ngầm. Không cam kết worker upstream hợp policy/sandbox của dự án khi chưa thử |
| Workspace license `MIT OR Apache-2.0`; `texcraft-buffer` kế thừa workspace license, khai báo `ropey`; workspace chọn `ropey = "1.6"`, no default features, `simd` | Có cơ sở cho spike TC03; không sao chép code, pin version/features hoặc nâng Craft theo upstream tự động. Metadata này không là benchmark hay clearance mọi dependency |
| [Testing docs](https://github.com/skadge/texcraft/blob/210b1f1/docs/testing.md) mô tả random model edits + window typing/composition/undo/redo + scripted writing sessions, seed/corpus và reduced reproducer | TC06 học phương pháp test; dùng test/fixture riêng của TypesetCraft, không coi số case hoặc kết quả upstream là acceptance dự án |

**Package metadata đã xác minh riêng:** [retex 2.10.4](https://crates.io/api/v1/crates/retex/2.10.4)
và [retex-lsp 2.9.0](https://crates.io/api/v1/crates/retex-lsp/2.9.0) khai báo **CC0-1.0**;
[ropey 1.6.1](https://crates.io/api/v1/crates/ropey/1.6.1) khai báo **MIT**. Đây là các
version cụ thể đã kiểm, **không phải xác nhận version thực tế trong lockfile TeXCraft**:
`"2.9"`/`"1.6"` là semver requirements, không exact pins. Chưa chọn dependency version cho
TypesetCraft hoặc kiểm hết closure. Không dùng license của retex `main` để suy ra mọi bản phát hành.
**Cập nhật 2026-12-12:** khi pin `retex = "=2.10.4"`, cargo chọn `retex-lsp 2.10.5` (không phải
2.9.0) vì umbrella yêu cầu `^2.10.4`; pin 2.9.0 cùng lúc sẽ xung đột.

**Tách mục tiêu:** TC03 là storage/transactions; TC04 là language services; TC05 là build
engine. TC04 không cần TC05 được đưa vào production, TC03 không cần retex. Hiện TypesetCraft
đã có completion/definition và bibliography import; TC04 mở rộng semantic coverage, không
thay thế các khả năng hiện có chỉ để giống TeXCraft. Kết nối DOI/Zotero/RIS/CSL-JSON giữ nguyên.

### Backlog và acceptance tối thiểu

Các nhóm dưới đây là thứ tự khám phá **sau reliability gate**, không thay thế priority §1.2.
Mỗi thay đổi source phải có revision check, undo/recovery và từ chối apply kết quả stale.

| ID | Phạm vi tối thiểu / mapping | Acceptance trước khi mở rộng |
|---|---|---|
| TC01 | **Mở rộng F06**, không ticket mới: catalog lệnh typed với ID, scope, enabled predicate, handler dùng chung menu/palette/shortcut/toolbar; JSON adapter để sau | Ctrl+O/New Project nhất quán Dashboard/Editor; không xuyên modal/text field; mọi entry point kiểm cùng predicate. Dùng dependency hiện có trước, không nâng Craft chỉ để có registry |
| TC02 | **Mở rộng ED-01**: nhận diện nội dung/base và file identity, coalesce event hoặc bounded polling; clean reload, dirty phải hỏi. v1 compare/keep mine/take theirs/save copy; three-way merge để v2 | External edit trước/trong Save, delete/rename/atomic replacement, path alias, recovered draft, Cancel và undo; không silent overwrite. Keep mine phải xác nhận ghi đè; take theirs giữ đường recovery. Ghi rõ race còn lại, không coi mtime check là atomic compare-and-swap |
| TC03 | **Rope Buffer & Transactions**: transaction API với revision, non-overlapping edits, inverse và selection; lên kế hoạch spike Rope (`ropey` là ứng viên) và tích hợp tăng dần sau benchmark/license gate, giữ buffer hiện tại làm baseline/rollback | Grouped typing/paste/format undo; UTF-8/UTF-16/grapheme đúng, Telex/IME, tab switch và crash recovery; không full-buffer conversion mỗi frame. So baseline 5k/50k/100k dòng trước quyết định migration |
| TC04 | Mở rộng completion/index hiện có, rồi provider adapters khi cần; `retex-lsp`/Tinymist chỉ là ứng viên chờ license review, **không TexLab** | Cross-file cite/label từ unsaved buffers; offsets đúng; revision/project-tag async result, cancel/stale invalidation; provider thiếu vẫn dùng fallback; quick fix chỉ apply khi chọn và có undo |
| TC05 | **Research có điều kiện**: license gốc CC0 và dependency metadata đã kiểm; POC `=2.10.4` không default features, không bundled/retex-data; chốt target graph/NOTICE và external-worker architecture trước build; chưa duyệt production | Compatibility matrix + benchmark tái lập, security review, cancel/kill/cleanup ba OS; preserve F01 provenance/last-good PDF; không fallback compiler ngầm, không hứa speedup. Gate fail thì dừng, giữ external toolchain hiện tại |
| TC06 | Structured edits trên scanner/model hiện có trước: source ranges và minimal transactions; không rewrite cả document | Không edit thì Source→Visual→Source không đổi; ngoài range sửa giữ byte-for-byte, unknown/ambiguous macro về Source. Random-edit/scripted-session tests có seed/reproducer, malformed input, Unicode/IME và undo/redo |
| TC07 | Table Editor, **cụ thể hóa ED-02**: `tabular` subset trước, cell/row/column/alignment/caption/label, CSV/TSV paste; Typst adapter riêng | Giữ comment, escaped ampersand, nested math và cell không sửa; unsupported structure về Source; mỗi thao tác một undo. `tabularx`/span chỉ thêm khi roundtrip an toàn |
| TC08 | Equation Editor, **cụ thể hóa ED-02**: palette/template, inline/block, label/numbering; preview qua pipeline hiện có, không phụ thuộc TC05 | Tôn trọng macros/preamble; lỗi/cancel không sửa source trước Apply; paste/undo đúng; renderer và syntax Typst riêng |
| TC09 | Figure/caption: picker/drop, relative path, width/options/caption/label qua safe file mutation pipeline hiện có | No-clobber/path containment, giới hạn ảnh, missing/replaced asset; giữ custom options và undo source. Hủy không để lại import dở; undo source không tự xóa asset người dùng |
| TC10 | `.bib` Source/Tabular trên bib service và unsaved buffer; search/sort, common fields, copy key/source jump; không tạo kho bibliography thứ hai | Chỉ sửa target field; giữ comment/macros/unknown fields/Unicode; incomplete entry giữ nguyên và báo lỗi; undo, không xóa cited entry ngầm; giữ Zotero/DOI/RIS/CSL-JSON hiện có |
| TC11 | DOI/arXiv lookup có consent, duplicate review, missing/unused citations; rename key đa file là giai đoạn sau TC03 cross-file coordination | Preview affected files; malformed/conflict/stale match phải chặn; Cancel trước Apply không thay đổi gì; apply lỗi có rollback/recovery rõ, không giả định filesystem atomic đa file. Không bịa reference hoặc tự xóa unused entry |
| TC12 | Snippets/tab stops, comments/folding và project replace preview; phần đơn giản có thể làm trước storage migration | Một undo/expansion, caret/tab/escaping/cancel đúng; replace bỏ unchecked files và từ chối stale matches; regex có resource budget; multi-cursor/Vim để sau core |
| TC13 | Multi-file/publisher templates, **cụ thể hóa TPL/WIZ**: offline gallery, provenance/license/dependency và tree/rendered preview | No-clobber, Cancel không ghi, ZIP path/size limits; license riêng từng template/font/asset; chỉ redistribute khi được phép; personal template để sau |
| TC14 | Beamer optional track: reuse PDF navigation, slide/overlay overview và presenter/fullscreen; editor riêng sau TC06 | Source/slide mapping không stale, overlay grouping đúng, keyboard accessible, hiện last-good PDF state; không nhận hỗ trợ mọi Beamer macro |
| TC15 | Local Git opt-in: detect/init/status/diff/commit/history, branch sau dirty-session guard; remote/OAuth để sau | User chọn file commit, không auto-init/upload/credentials; không destructive reset; checkout không ghi đè dirty session; recovery độc lập Git, phụ thuộc TC02 |
| TC16 | Local review comments/reply/resolve và accept/reject suggestion; metadata riêng, anchor theo transaction; Git optional | Rename/edit/undo anchor đúng, orphan/stale hiển thị; conflicting suggestion không ghi đè; export/share có consent. AI suggestion vẫn tuân thủ request boundary hiện tại |
| TC17 | MCP stdio local, read-only discovery/info/search/diagnostics trước; write/build chỉ opt-in qua semantics TC01 | Explicit roots và session identity, chặn traversal/symlink escape/disabled-command bypass; không shell/network/credential ngầm; write có diff/approval, cancel/recovery; audit log không chứa secret/source mặc định |
| TC18 | Source-aware spell/grammar, bỏ math/code/macros thích hợp; local trước, external optional theo AI/privacy boundary | Offsets và stale rejection, per-rule ignore, offline fallback; không tự apply hoặc gửi unpublished manuscript; không bịa citations/results |
| TC19 | Submission preflight reuse F01 + diagnostics: unresolved cite/ref, asset, overfull box, font/metadata/size khi backend hỗ trợ | Report warnings/errors/unknown, source links, rule/validator version và stale PDF state. PDF/UA/PDF/X chỉ khi validator thật xác nhận, không tin engine claim là compliance |

### TC03 — kế hoạch Rope Buffer & Transactions

Rope là hạng mục được lên kế hoạch, không chỉ là ghi chú tùy chọn; chưa cam kết bật mặc định
hoặc hứa tăng tốc trước khi đo. Không thêm abstraction/crate riêng nếu module hiện tại đủ dùng.

1. **Baseline và license:** chọn revision/version `ropey` sau kiểm license/dependency; đo
   storage edit riêng và toàn frame của editor hiện tại trên cùng fixture 5k/50k/100k dòng.
   Workload gồm chèn/xóa đầu–giữa–cuối, dòng dài, paste lớn, replace và undo/redo; ghi p50/p95,
   RAM và cấu hình máy/build/cache, không đánh đồng microbenchmark với tốc độ gõ thực tế.
2. **Spike end-to-end:** transaction API dùng được với storage hiện tại trước; nối Rope vào
   một đường editor thử nghiệm có feature flag. Dùng slice/chunk hoặc range cần thiết,
   không chuyển toàn buffer thành `String` mỗi frame; đo riêng chi phí bridge với widget.
   Highlight/layout chỉ invalidation phần bị ảnh hưởng khi khả thi; Rope không thay thế bước này.
3. **Migration tăng dần:** lần lượt nối search/completion, diagnostics và source mapping,
   Source/Visual, undo/selection, external changes, save/recovery. Save giữ nguyên bytes,
   Unicode và line endings ngoài edits; lỗi ghi không mất buffer/draft. Giữ backend cũ để
   rollback trong giai đoạn thử nghiệm, không duy trì hai bản canonical text độc lập.
4. **Regression và quyết định mặc định:** một test có seed đối chiếu chuỗi edit Rope với
   `String` làm oracle (nội dung, ranges và undo/redo); kiểm UTF-8/UTF-16/grapheme, Vietnamese
   Telex/IME preedit/commit, caret/selection, tab switch, stale async results và crash recovery.
   Chỉ bật mặc định khi có lợi ích đo được ở workload lớn, không regression 5k dòng, đạt gate
   frame gõ p95 ≤ 4 ms và native QA. Nếu bridge/layout ăn hết lợi ích thì giữ thử nghiệm,
   tối ưu bottleneck hoặc hoãn migration; công bố kết quả thay vì mặc định Rope nhanh hơn.

**TC03 transaction lite (2026-12-11):** `BufferEdit`/`Transaction` (revision + before/after) trong
engine; `apply_transaction` kiểm mọi `before` rồi mới đổi buffer, `undo_last_transaction` chỉ
revert khi revision chưa đổi và buffer vẫn đúng `after`; rename citation dùng transaction nên
có undo một bước và stale-guard. Có test engine. Chưa Rope, chưa origin tags/position marks,
UTF-16, external/AI origins hay undo chung với editor.

**TC03 storage spike (2026-12-12):** `crates/engine/tests/rope_bench.rs` thêm oracle 500 edit
ngẫu nhiên (String vs `ropey`) và báo cáo chi phí chèn+xoá giữa buffer. Release trên máy này:
50k dòng String **57.7 µs/op** vs Rope **6.1 µs/op**; 100k dòng **134.4** vs **5.1 µs/op**
(5k dev: 4.8 vs 0.7). Kết luận sơ bộ: storage Rope nhanh hơn rõ nhưng vẫn dưới xa gate 4 ms;
nút cổ chai là layout/highlight, nên chưa có cơ sở migrate editor chỉ vì storage. `ropey` mới
là dev-dependency của engine, chưa vào production.

**TC03 frame harness (2026-12-12):** test bỏ qua `editor_frame_timing` đo frame toàn app ở
5k/50k/100k dòng (đổi bằng `TYPESETCRAFT_PERF_LINES`), và `TYPESETCRAFT_PERF_GATE=1` fail khi
typing p95 > 4 ms. **Release, máy này (wrap bật):** 5k TextEdit typing p95 **3.54 ms** lần đầu,
**4.35 ms** lần sau (median 3.2–3.8) — sát/nhỉnh ngưỡng; line editor 2.31 ms. 50k: TextEdit
23.4 ms, line editor 8.5 ms; 100k: TextEdit 46.3 ms, line editor 18.4 ms; scrolling TextEdit
5k p95 5.2–5.3 ms, 100k 59 ms. Kết luận: gate 5k chỉ đạt không ổn định với TextEdit, đạt với
line editor; 50k/100k vượt xa ngưỡng và Rope storage không sửa được chi phí layout. Chưa tối ưu
frame hay chuyển mặc định.

**TC11 rename v1 (2026-12-11):** panel Bibliography có Rename… cho từng key; engine
`bib.rename.preview/apply` chỉ đổi token trong lệnh cite của **buffer đang mở** (bỏ comment,
giữ `\ref` và text khác), chặn key mới trùng hoặc chứa space/comma/brace, preview trước và
confirmation liệt kê file/count; apply đánh dấu buffer dirty, disk đổi khi Save; có test engine
và UI flow. Chưa quét/rename file chưa mở, chưa undo một bước (chờ TC03), chưa đổi entry key
trong `.bib` hay DOI/duplicate tooling.

**TC06 structured heading v1 (2026-12-11):** View → Headings… liệt kê heading LaTeX với byte
range chính xác của title (optional short title/nested braces/comment đều xử lý); rename chỉ
thay range đó qua transaction, giữ nguyên mọi byte khác, chặn range stale/brace lệch/newline;
có test engine + UI, disk chỉ đổi khi Save. Thêm regression 60 lượt rename giả lập kiểm mọi range sau mỗi edit, và fuzz 200 tài liệu ngẫu
nhiên cho heading/table/preflight (range luôn trong biên và đúng UTF-8). Chưa table/math/
graphic structured edit đầy đủ, chưa roundtrip Visual.

**TC12 snippets v1 (2026-12-11):** Insert → Snippets… quản lý snippet local trong
`snippets.json` ở thư mục recovery (bounded 256 KiB/200 mục, ghi atomic), chèn tại cursor với
`\n` thành xuống dòng; có test roundtrip storage. Chưa numbered tab stops, completion trigger,
per-project snippets; multi-cursor/Vim vẫn mở.

**TC10 usage v1 (2026-12-11):** panel Bibliography hiện “{count} cites” cho mỗi entry bằng
`bib.usage`, dùng cùng scanner với preflight (bỏ comment) trên các buffer đang mở và làm mới tối
đa mỗi giây sau khi revision đổi; không gọi mạng. Chưa tính file chưa mở, chưa sort theo usage,
chưa cập nhật ngay từng phím.

**TC12 replace v1 (2026-12-11):** Edit → Replace in open files… tìm/thay **literal** trong
buffer đang mở, preview file/count, confirmation rồi apply qua transaction (undo một bước);
Save mới ghi disk; chặn kết quả rỗng và giới hạn kích thước. **Regex v1:** checkbox “Use regular
expression”, `regex` crate có sẵn của workspace, compile budget 10 MiB, `$1` thay nhóm bắt,
pattern lỗi báo nguyên văn, kết quả vẫn kiểm giới hạn file; preview/confirmation/apply dùng
cùng transaction nên stale apply bị từ chối. Chưa file chưa mở, chưa per-match checkbox, chưa
cấu hình budget; custom snippets/multi-cursor/Vim vẫn mở.

**TC13 ZIP import v1 (2026-12-11):** File → Import project from ZIP… đọc archive bằng reader
nội bộ (stored/deflate, giới hạn entry/size, từ chối encrypted/ZIP64/unsafe name), tạo thư mục
đích mới, rollback thư mục nếu ghi lỗi, rồi mở project qua close guard. Có test roundtrip
writer→reader và import. **Rendered preview v1:** New Project → Render preview… hỏi xác nhận,
compile template một lần trong thư mục tạm bằng compiler ngoài rồi rasterize trang đầu và hiện
trong dialog; xoá thư mục tạm sau đó, không cài gì. Chạy đồng bộ (UI đứng ~1s với template nhỏ).
**Session cache (2026-12-12):** texture trang đầu được nhớ theo template trong phiên, lần xem lại
không compile lần nữa; chưa có gallery thumbnail/persistent cache, chưa đổi sang render nền.

**TC14 presenter lite (2026-12-11):** View → Present (khi PDF đã nạp) chuyển fullscreen +
PDF-only, giữ layout/tab cũ để Escape khôi phục; Arrow/Page/Space/Home/End điều hướng trang,
Escape thoát. Thumbnail page overview đã có sẵn trong PDF pane. **Notes v1:** khi present, dùng
SyncTeX inverse từ page đang xem để tìm frame chứa dòng nguồn và hiện các `\note{...}` của frame
đó ở dải trên cùng; không map được hoặc không có note thì ẩn. Chưa overlay grouping chính xác
hay presenter cửa sổ riêng.

**TC15 local Git v1 (2026-12-11):** File → Version control… chạy `git` CLI cục bộ
(status/init/commit) với `GIT_TERMINAL_PROMPT=0`; không push/pull/credential. Init chỉ khi bấm
nút và engine đòi `confirmed: true`; commit chỉ commit những gì user đã stage, không `git add`
tự động. **History v1:** dialog đọc thêm 10 commit gần nhất (`git log` read-only, `%h %ad %s`);
repo chưa có commit hiện “No commits yet”. **Diff v1 (2026-12-12):** dialog hiện unified diff
chưa stage (`git diff --no-color`, cắt ở 128 KiB) trong vùng cuộn riêng, chỉ đọc. Có engine test
tạo repo tạm (bỏ qua khi máy không có git). Chưa có branch UI, ignore build artifacts, staged
diff hay remote.

**TC17 diagnostics tool (2026-12-12):** thêm tool `diagnostics` đọc `main.log`/`.blg` của lần
build gần nhất và trả diagnostic đã parse; không tự build, không ghi gì. Có test MCP.
**TC17 MCP read-only v1 (2026-12-11):** crate `crates/mcp` + `typesetcraft-cli mcp <project>`
phục vụ JSON-RPC newline-delimited: `initialize`/`ping`/`tools/list`/`tools/call` với ba tool
read-only `project_info`, `list_files`, `search` (literal, 200 hit cap). Không tool ghi/shell/
network, không credential; unknown method/tool trả JSON-RPC error, notification không phản hồi.
Có test handler + smoke CLI. Chưa write/build tools, chưa permission roots/audit log, chưa
tích hợp GUI.

**TC04 retex-lsp adapter (2026-12-12):** `typesetcraft-tex` trả thêm `symbols` record khi build
(worker option `symbols`); engine giữ record của lần build retex thành công và dựng
`provider::Provider` (I/O-free server, initialize/didOpen/didChange full-text, feed record) theo
path + hash symbols. `semantic.hover` fallback sang provider khi index local trả null, trả
`kind: markdown`; `editor.completions` merge label của provider (bỏ dấu `\`, loại snippet
`begin`/`end`, giới hạn 12). External build không có symbols thì giữ index local như cũ. Có test
engine với symbols tổng hợp (completion `zzz`, hover markdown). Chưa dùng build record thật
trong test, chưa nối definition/references.

**TC04 retex-lsp spike (2026-12-12):** `retex-lsp 2.10.5` là server **I/O-free**
(`Server::handle(Input)` nhận LSP message và build record `symbols`/`diagnostic`, trả
Message/Build/Cancel; host tự chạy retex và nạp record; không thread, không đọc file). Pin
`retex-lsp = "=2.9.0"` **xung đột** với umbrella `retex = "=2.10.4"` (crate này yêu cầu
`retex-lsp ^2.10.4`) nên phải dùng 2.10.5 cùng lock. **Spike đã chạy:** integration test
`crates/engine/tests/retex_lsp_spike.rs` (dev-dependency) nạp một `symbols` record tổng hợp vào
server rồi gọi `textDocument/hover` và `textDocument/completion`: hover trả label
`sec:one`/title `One`, completion gợi ý `sec:one` sau `\ref{`; test pass, không cần TeX. Chưa nối
adapter vào completion/hover của UI/engine, chưa dùng build record thật từ retex, và dependency
mới chỉ ở test target.

**TC04 semantic v1 (2026-12-11):** dùng lại `nav::target` (LaTeX + Typst) và command
`semantic.hover`/`semantic.definition` trả kết quả revision-tagged từ bibliography live và label
index (citation → title/author/year/file/line, reference → defined); View → Symbol info hiển thị kết quả
theo caret. **Hover v1 (2026-12-12):** Code editor hiện card cạnh con trỏ khi rê chuột lên
citation/label, sau 120 ms đứng yên, dùng cùng engine lookup; card biến mất khi rời token hoặc
khi kéo chuột; Visual/line editor vẫn chỉ theo caret. Chưa hover cho macro khác, chưa provider
ngoài (`retex-lsp`/Tinymist đã được duyệt dependency nhưng chưa có POC).

**TC05 POC status (2026-12-11):** docs.rs `retex 2.10.4` xác nhận API `Retex::new().compile(&str)`
→ `Document::pdf()`/`errors()`, worker riêng qua `Worker`. POC isolated (`=2.10.4`,
`default-features=false`) resolve thật trên máy: **137 package active, 0 workspace, không có
`retex-data`**, native `cc/libmimalloc-sys/lua-src/luajit-src/mlua/mlua-sys`; lockfile SHA-256
`fcd05f0bd98318b4206bf17709665951f105076cd565e013cab20ab00ac06632`. Metadata license của cả 137
package: không lỗi, không thiếu license, **không có GPL/MPL/CDDL** (22 CC0, còn lại MIT/Apache/
BSD/Zlib/Unicode/IJG). **POC đã chạy (user cấp quyền):** compile fixture article + math trong `/tmp`, TeX Live
local 2023. Kết quả: **cold 54.7 s** (gồm build LuaLaTeX format một lần **52.2 s**), **lần hai
625.5 ms**, **0 diagnostics**, PDF **32,825 bytes**. retex pin `=2.10.4` nhưng semver kéo các
crate nội bộ **2.10.5**; lockfile vẫn
`fcd05f0bd98318b4206bf17709665951f105076cd565e013cab20ab00ac06632`. Quan sát: retex chấp nhận
TeX Live 2023 dù docs ghi 2025/2026 — đây là cấu hình **không được hỗ trợ**, không phải
compatibility claim. **Đo mở rộng (format đã cache):** cold-trong-process **1.05 s**, body lần
1/2 **896/884 ms**, đổi preamble **917 ms**; cả bốn 0 diagnostics, PDF 29,053 bytes, peak RSS
process **123.5 MB** (VmHWM tích lũy, không tách từng compile). Ở fixture nhỏ này body-only không
nhanh hơn và preamble-change không đắt hơn — chi phí cố định mỗi compile chi phối, cần corpus lớn
hơn mới kết luận. **Chưa đo:** worker persistent, cancellation/concurrency, template corpus,
memory tách từng compile.

**TC05 CLI slice (2026-12-12, Linux):** dependency `retex = "=2.10.4"` (no default features) đã
vào workspace qua `crates/tex`, và `typesetcraft-cli retex <project> --trust-project` chạy worker
process từ chính binary (`worker_entry` đầu `main`). Sandbox **Landlock full**, downloads
`Never`, shell-escape tắt, timeout/cancel qua `BuildHandle`; diagnostic retex map sang
`typesetcraft-log`. Đo trên `sample/hello` (TeX Live 2023): build **0.4–0.6 s**, PDF **143,826 B**,
`.synctex.gz` **3,501 B** (gzip hợp lệ), chỉ một warning TL 2023 ngoài danh sách hỗ trợ; PDF chỉ
ghi khi không có Error, log luôn ghi.

**TC05 corpus benchmark (2026-12-12, Linux):** corpus sinh tại `/tmp` gồm **150 section, 2.105
dòng, 220 KB** (TOC, equation, itemize, 150 label/ref) → **91 trang**. Lần đầu: **1,95 s** (wall
2,34 s), PDF **301.799 B**, `.synctex.gz` **545.739 B**, RSS tối đa **88.236 KB**, **1.243
diagnostic** (0 error, 52 warning, 1.191 info; phần lớn là overfull 2,5pt trong TOC). Lần hai khi
worker/snapshot còn: **751 ms** (wall 1,07 s), RSS **87.784 KB**. Sandbox `full`, downloads off.
Quan sát: retex tạo thư mục `.retex/` trong project (tự chứa `.gitignore`; project scanner đã bỏ
thư mục ẩn nên file tree/ZIP không thấy), và diagnostic có thể trỏ `.retex/worker-main/*.toc`.

**TC05 engine/UI opt-in (2026-12-12, Linux):** engine thêm `Backend::Retex` + `build.run`
`{"backend":"retex"}`, worker thường trú trong `Session` (huỷ khi mở project khác vì sandbox gắn
với root cũ), cancel qua watcher 50 ms, timeout riêng của retex, `BuildReport.timed_out`; PDF/
SyncTeX vẫn chỉ publish khi không có Error. UI có checkbox File → “Compile with retex
(experimental)”, mặc định tắt; không fallback. CLI `retex` nay chạy qua engine nên cùng một
đường với app. Kiểm trên bản copy `sample/hello`: **ok, sandbox full, 450 ms**, PDF 143,826 B,
synctex.gz hợp lệ; `--timeout 0.05` → exit 124, `timedOut: true`, không ghi PDF; SIGINT → exit
130, `cancelled: true`, PDF cũ giữ nguyên. **Progress:** engine chuyển các record Pass/Pages/
Step/File của retex thành một dòng trạng thái (`pass 2`, `running biber`, …) và status bar hiện
khi build đang chạy. **Chưa làm:** concurrency/large corpus/corpus template, security review
chính thức, Windows/macOS, và quyết định thay thế toolchain ngoài.

**TC18 writing check v1 (2026-12-11):** preflight thêm kiểm tra local cho từ lặp liền kề
trong prose (bỏ comment, `$…$`, tên lệnh); issue hiện trong dialog Check for submission với
line link, không gửi mạng, không auto-apply. Có test scanner + preflight. Chưa grammar/spell
đầy đủ, chưa per-rule ignore hay provider ngoài.

**TC16 comments v1 (2026-12-11):** View → Comments… lưu bình luận local theo project
(`comments-<hash>.json` trong thư mục recovery, bounded, ghi atomic), anchor theo char range +
quote; khi quote không còn khớp thì hiện “moved” thay vì áp nhầm; thêm từ selection, resolve/
reopen/delete, không gửi mạng. Chưa comment dời theo transaction marks, chưa jump tới anchor,
chưa export/import review qua Git.

**TC16 anchor relocation (2026-12-11):** sau rename/replace/heading/table-cell transaction,
app relocate comment anchor tới lần xuất hiện quote gần nhất (giữ range cũ nếu mất quote để
hiện “moved”); có test store. **Typing v1 (2026-12-12):** khi revision đổi, app chờ 1 giây rồi
relocate theo quote trên các buffer đang mở, nên gõ tay cũng dời anchor; không có transaction
marks/undo integration và có thể chạy lại sau mỗi burst gõ.

**TC19 preflight v1 (2026-12-11):** File → Check for submission… chạy
`project.preflight` trong engine: quét buffer mở/nguồn dự án, bỏ dòng comment, tìm `\cite*`
thiếu key trong bibliography live, `\ref/\eqref/\autoref/\pageref/\cref` thiếu label, và
`\includegraphics` (kể cả optional arg) thiếu file; mỗi issue có file:line bấm để mở. Dialog
thêm cảnh báo PDF chưa current từ F01. **Typeset warnings:** preflight cũng gộp Overfull/Underfull
từ diagnostics của lần build gần nhất (đã có file:line, cùng click để mở), vì đây là bằng chứng
duy nhất về tràn lề khi chưa có validator. Scanner là heuristic, câu chữ nói rõ không chứng minh
PDF sẵn sàng nộp; chưa kiểm font/PDF-UA/X, kích thước hay validator thật, và không tự build lại.

### Trạng thái triển khai §1.3 (2026-12-11)

Bảng này chỉ ghi phần **đã có mã + test** trong các phiên gần đây; không đánh dấu hoàn tất
toàn bộ acceptance hay native QA.

| ID | Trạng thái |
|---|---|
| TC01 | Increment: shortcut dùng chung `run_command`/predicate với palette (F06). Chưa typed ID/JSON adapter, toolbar/menu chưa chung catalog |
| TC02 | Engine Save chặn overwrite; UI ED-01 detect/compare/conflict/clean reload; three-way merge v2 (`diffy`) preview/apply, conflict/stale chặn. Còn race đọc disk khi apply |
| TC03 | Transaction lite + ropey oracle/cost + đo frame release 5k/50k/100k (5k TextEdit sát 4 ms, line editor đạt; 50k/100k vượt). Chưa Rope production, marks, UTF-16, tối ưu layout |
| TC04 | Cross-file completion/definition, semantic hover/definition, dialog Symbol info, hover-theo-chuột; adapter retex-lsp nối completion/hover sau build retex (symbols record, full-text sync); chưa record thật trong test, definition/references, hover Visual |
| TC05 | Linux: `crates/tex` + engine `Backend::Retex` + CLI/UI opt-in, sandbox full, timeout/cancel, corpus 150 section/91 trang 1,95 s rồi 751 ms, RSS ~88 MB; chưa Windows/macOS, security review, xử lý `.retex` trong project |
| TC06 | Heading/table-cell structured edits theo byte range + transaction, randomized range/fuzz test; chưa roundtrip Visual, math/graphic structured edit |
| TC07 | Table designer insert-only + sửa cell + chèn/xoá hàng và cột (spec đơn giản) theo byte range, transaction/undo; chưa alignment/booktabs editor, CSV/TSV, spec phức tạp |
| TC08 | Equation designer insert-only + live preview (debounce, background, chỉ khi project đã tin cậy); chưa preview Typst, chưa số thứ tự/label trong hình |
| TC09 | Figure designer insert-only, path/existence guard, compile smoke |
| TC10 | Panel live từ buffer, search/sort, copy key, source jump, số lần trích trong buffer mở; chưa tính file chưa mở hay sort theo usage |
| TC11 | Rename key preview/confirm/apply trong buffer mở, transaction + undo; chưa rename file chưa mở/`.bib` entry |
| TC12 | Line comment/folding/search, literal + regex replace có preview/transaction, custom snippets local; chưa multi-cursor/Vim, per-match chọn |
| TC13 | Multi-file Report/Book, provenance/license, ZIP import, rendered first-page preview có session cache; chưa gallery thumbnail/persistent cache, render nền |
| TC14 | Presenter fullscreen + page keys + notes theo SyncTeX frame, thumbnail overview; chưa overlay grouping/cửa sổ presenter riêng |
| TC15 | Local Git status/diff/init/commit + 10 commit gần nhất qua `git` CLI, opt-in, chặn repo cha; chưa branch/ignore/staged diff/remote |
| TC16 | Comment local + quote anchor/stale marker, resolve/delete, jump tới line, lưu JSON, anchor dời sau transaction và sau burst gõ tay; chưa marks/undo integration, export/share |
| TC17 | MCP read-only stdio (project_info/list_files/search/diagnostics từ log cũ) + CLI; chưa write/build, permission roots/audit, GUI |
| TC18 | Writing check local (từ lặp trong prose) trong preflight; spell local hiện có; chưa grammar/provider ngoài |
| TC19 | Preflight conservative (cite/ref/image) + stale-PDF row + Overfull/Underfull từ build gần nhất; chưa font/PDF-UA/X/validator thật |

Các mục “chưa làm” ở trên là việc lớn hoặc phụ thuộc quyết định dependency/policy; chúng không
được đánh dấu hoàn tất và không chặn reliability gate hiện tại.

### Sequencing và gate
1. **Preview 4:** hoàn tất reliability backlog theo §1.2; bổ sung TC02/TC01 vào ED-01/F06
   đúng priority, không biến 19 đề xuất thành scope release hiện tại.
2. **Foundation:** transaction API trên storage hiện tại + semantic index cơ bản; thực hiện
   spike Rope và migration có gate theo TC03 ở trên. Chọn một structured edit (heading hoặc
   table cell), thêm một runnable regression rồi mới mở rộng.
   Provider/license research có thể song song nếu không lấy nguồn lực release gate; TC05 đã
   xác minh license gốc CC0 và chạy POC minimal, còn worker/cancel/templates/security review
   trước mọi quyết định production.
3. **Academic productivity:** TC07/08/09/10/11; TC12/13 chia nhỏ theo nhu cầu, không bắt buộc
   hoàn tất Rope hoặc TC05. Rename đa file cần cross-file coordination riêng; stable review
   anchors cần transaction tracking, không cần Git.
4. **Optional tracks:** TC15/16/17/18; TC14 presentation riêng. TC19 có thể làm độc lập sau
   F01/diagnostics, không phải chờ Git/collaboration. Web/WASM, live collaboration, remote
   forge OAuth, mobile và rich export chưa vào scope.

Mỗi implementation phải có regression dữ liệu/undo/IME và rollback; source hot path đo
release build, cùng fixture/máy/cache, median/p95 và memory cho 5k/50k/100k dòng.
Giữ gate §4: **frame gõ 5.000 dòng p95 ≤ 4 ms**, không suy ra Rope tự nhanh hơn. Compile
spike nếu được duyệt đo cold/warm body edit/preamble invalidation, first/final artifact,
RSS, cancel và cả failure trên cùng input/settings; không suy tốc độ từ architecture/binary size.

Checks vẫn là workspace tests, clippy `-D warnings`, fmt và
`REQUIRE_SNAPSHOTS=1 sh scripts/ui-check.sh`; build LaTeX/Typst khi toolchain có sẵn và đã
được trust, native Linux/Windows/macOS clean install, crash recovery, Vietnamese IME,
accessibility/HiDPI trên package thật. Không đánh dấu manual gate hoàn tất từ CI đơn thuần.

## 2. Ngôn ngữ thiết kế đích

**Tinh thần:** công cụ chuyên nghiệp, yên tĩnh, gọn — kiểu editor hiện đại (phẳng, phân lớp bằng
màu, ít viền, một màu nhấn). Nội dung (code, PDF) sáng rõ nhất; khung app lùi về sau.

### 2.1. Bảy quy tắc

1. **Nội dung nổi, khung chìm.** Chữ trên khung (`frame`) dùng `text_secondary`; chỉ nội dung và
   mục đang chọn dùng `text_primary`.
2. **Một màu nhấn, bốn việc:** hành động chính, mục đang chọn, focus, link. Không dùng accent để
   trang trí. Màu trạng thái (`success`/`warning`/`error`) chỉ cho trạng thái.
3. **Độ sâu bằng lớp, không bằng viền.** Hai vùng khác lớp tự tách nhau bằng màu; chỉ vùng *cùng
   lớp* mới cần đường kẻ `separator`. Bóng đổ chỉ cho thứ nổi (`raised`).
4. **Hình học theo cỡ:** bán kính tăng theo kích thước vật (§2.3); vật lồng nhau thì bán kính trong
   = bán kính ngoài − khoảng đệm.
5. **Một nhịp:** mọi khoảng cách thuộc thang 4/8/12/16/24/32; mọi chiều cao control 24/28/32.
6. **Mọi thứ tương tác dùng một bộ trạng thái** (nghỉ → hover → nhấn → chọn → focus → tắt), cùng
   màu, cùng thời gian chuyển.
7. **Chữ ít cỡ, rõ vai:** bốn cỡ, ba độ đậm; câu viết hoa chữ đầu, nút bắt đầu bằng động từ.

### 2.2. Chữ

| Vai | Font | Cỡ / dòng | Đậm | Dùng cho |
|---|---|---|---|---|
| Heading | Inter | 24 / 32 | 600 | Tiêu đề trang ("All projects") |
| Title | Inter | 16 / 24 | 600 | Tiêu đề dialog, panel |
| Body | Inter | 13 / 20 | 400 | Chữ thường, mục danh sách |
| Label | Inter | 13 / 20 | 500 | Nút, tab, nhãn field, tiêu đề cột |
| Small | Inter | 12 / 16 | 400 | Gợi ý, đường dẫn, status bar, badge |
| Code | JetBrains Mono | 13 / 20 (10–22) | 400/700 | Editor, log thô, mã trong dialog |

Số đếm và thời gian dùng chữ số đều độ rộng (tabular) nếu font hỗ trợ.

### 2.3. Hình học và độ nổi

| Cỡ vật | Ví dụ | Bán kính | Viền | Bóng |
|---|---|---|---|---|
| Nhỏ | badge, checkbox, ô màu | 4 | `control_border` nếu là control | — |
| Control | field, tab, row, segmented (nút, badge, switch: viên thuốc của craft-ui) | 6 | field: `control_border`; nút phụ: `separator` | — |
| Vùng chứa | card, pane, bảng | 8 | `separator` khi cùng lớp với nền | — |
| Nổi | menu, popup, tooltip, toast | 8 | `separator` | bóng 1: y 4, blur 12 |
| Dialog | hộp thoại | 12 | `separator` | bóng 2: y 12, blur 32 + scrim |

### 2.4. Mật độ và kích thước

- Control: **28** (`Density::Regular`), **24** (`Density::Compact`, toolbar dày). craft-ui chỉ có hai cỡ, nên bỏ cỡ 32.
- Đệm ngang nút 12 (8 nếu có icon trước chữ); khoảng icon–chữ 6; icon 16 trong control, 20 ở rail.
- Thanh: top bar 32, tab 32, toolbar 36, status 24 (giữ như hiện nay).
- Dialog rộng cố định ba cỡ: 400 / 560 / 720; đệm 20; khoảng giữa các nhóm 16.

### 2.5. Chuyển động

- Hover/nhấn/chọn: 100 ms ease-out, chỉ đổi màu nền.
- Mở/đóng thư mục, menu, popup: 120 ms; panel ẩn/hiện: 160 ms.
- Tắt hết khi bật giảm chuyển động. Không lặp, không nảy; chuyển động không được gây repaint khi
  đã xong.

### 2.6. Icon và chữ trên UI

- Material Symbols Outlined, một độ đậm; 16 trong control, 20 ở rail. Icon màu `text_secondary`,
  đang chọn `accent_text`, nguy hiểm `error`.
- Icon-only luôn có tooltip + tên AccessKit. Không dùng icon để trang trí cạnh mọi nhãn.
- Câu viết hoa chữ đầu ("Open folder", không "Open Folder"); "…" chỉ khi mở dialog hỏi thêm.

## 3. Bộ component (đích)

Mọi màn hình chỉ được dùng các component này. Mỗi cái có test AccessKit + bàn phím và ảnh chụp
hai theme.

| Component | Biến thể | Ghi chú |
|---|---|---|
| `Button` | primary, secondary, ghost, danger; cỡ 24/28/32; có icon | Thay toàn bộ `ui.button`/`egui::Button` |
| `IconButton` | ghost, toggle | 28 (16 icon), rail 36 (20 icon) — đã có một phần |
| `SplitButton` | primary | Compile ▾ |
| `SegmentedControl` | 2–4 mục, có số đếm | Lọc lỗi, chọn chế độ |
| `Tabs` | editor (đóng được), panel | Một component cho tab file và tab Problems/Log |
| `Row` / `TreeRow` | icon, mô tả phụ, phần đuôi | Đã có; thêm dòng phụ và badge |
| `Field` | text, search, number, select | Nhãn trên, lỗi dưới, cao 28 |
| `Checkbox`, `Switch`, `Radio` | — | Switch cho bật/tắt cài đặt |
| `Menu` / `ContextMenu` | mục, phím tắt, phân nhóm, mục nguy hiểm | Thay menu egui mặc định: cao mục 28, lớp `raised` |
| `Tooltip` | chữ, chữ + phím tắt | — |
| `Card` | thường, chọn được | Bảng project, thẻ lỗi, template |
| `Table` | tiêu đề sắp xếp, hàng chọn | Dashboard |
| `Dialog` | 400/560/720, footer phải | Trên `DialogHost` (đã có) |
| `Toast` | info/success/warning/error, có hành động | Xếp chồng, tự ẩn |
| `Badge` | trung tính, trạng thái, số đếm | — |
| `EmptyState` | icon, câu, hành động | Không còn màn hình trống trơn |
| `Skeleton`, `Spinner`, `Progress` | — | Đang tải / đang build |
| `CommandPalette` | lệnh + file | Dùng `Row` + `KeyNav` |

craft-ui đã có gần hết bộ này; kit chỉ bọc lại để áp quy tắc §2. Các phase sau dùng tiếp component
craft-ui thay vì tự vẽ: `ToastStack`/`Notice` cho toast, `Menu`/`MenuItem` cho menu,
`FindingsList` cho Problems, `CommandSearch` cho command palette, `Table` cho dashboard,
`Popover`/tooltip cho lớp phủ. Chỉ tự vẽ khi craft-ui không có (card, empty state, skeleton, rail,
tab file, hàng cây đã có).

## 4. Đích từng màn hình

| Màn hình | Đích |
|---|---|
| Khung chung | Top bar, rail, status bar trên `frame`, chữ `text_secondary`; các pane là `surface` bo 8 cách nhau khe 4 |
| Dashboard | Sidebar `Row`; tiêu đề Heading; thanh công cụ (Field tìm kiếm, nút chính 32); `Table` trong `Card`; thumbnail trang 1; `EmptyState` cho Archive/Trash rỗng |
| Editor | `Tabs`; một toolbar 36 gồm nhóm định dạng · công tắc Code/Visual · breadcrumbs gộp vào bên phải; gutter mờ, dòng hiện tại nhạt; thanh tìm nổi trên `raised` |
| PDF | Toolbar 36: `SplitButton` Compile có tiến độ, trang `n / N`, zoom dạng `Menu`; trang trên `canvas` có bóng nhẹ; `Skeleton` khi render |
| Problems / Log | `Tabs` panel; `SegmentedControl` lọc có số; mỗi lỗi là `Card` (icon mức độ, file:dòng, thông điệp, Giải thích mở tại chỗ) |
| Settings | Dialog 720: nav trái `Row`, nội dung phải theo nhóm có tiêu đề; `Switch` cho bật/tắt |
| History | Danh sách snapshot `Row`; diff font code, cuộn ngang, tô từ thay đổi |
| Thông báo | Một kiểu `Toast` góc dưới trái; lỗi build mở được Problems từ toast |

## 5. Hiệu năng (điều kiện "xong" của mọi phase)

Build release, tài liệu mẫu 5.000 dòng sinh trong test.

| Chỉ số | Ngân sách |
|---|---|
| Đứng yên (không build, không toast) | 0 repaint/giây |
| Một frame khi gõ trong 5.000 dòng | ≤ 4 ms (p95) |
| Tô màu sau một phím | chỉ đoạn bị sửa |
| Cuộn PDF 3 trang ở 100% | không frame > 16 ms khi texture đã có |
| Dashboard 200 project | ≤ 50 ms tới frame đầu; thumbnail nạp nền, cache đĩa |
| Chuyển động | dừng repaint ngay khi xong |

Đo bằng HUD frame-time (`F12` khi build debug, chỉ đếm `unstable_dt` và số repaint); `puffin`
(MIT/Apache) chỉ khi cần khoanh vùng sâu hơn.

## 6. Cần duyệt trước (tải về / dependency)

| Mục | Đề xuất | Giấy phép |
|---|---|---|
| Font code | JetBrains Mono Regular + Bold — **đã thêm** | OFL-1.1 |
| Inter Medium | Inter 500 cho vai Label — **đã thêm** | OFL-1.1 |
| Snapshot test | spike `egui_kittest` (có trong fork egui) với wgpu/lavapipe | MIT/Apache |
| craft-libs | hợp nhất về một rev `39c7c75` (2026-11-29) | MIT/Apache |
| JPEG trong Visual | tính năng `jpeg` của `image` (zune-jpeg, đã có trong lockfile qua hayro) | MIT/Apache/Zlib |

Asset mới ghi vào `ATTRIBUTION.md`; không GPL/LGPL/AGPL.

## 7. Các phase

Mỗi phase xong khi: test, clippy, fmt xanh; không màu thô; ảnh chụp sáng + tối; checklist
DESIGN-SYSTEM §8; dòng tiếng Việt cho chuỗi mới; ngân sách §5 không xấu đi; DESIGN-SYSTEM cập nhật.

| Phase | Nội dung | Kết quả nhìn thấy |
|---|---|---|
| **P0 Đo và sửa nóng** | HUD frame-time; cache tô màu theo đoạn; bỏ repaint định kỳ khi không có việc | Gõ mượt với file lớn, CPU 0 khi đứng yên |
| **P1 Nền móng** | Token chữ (§2.2) thành `TextStyle` có tên; token bán kính, độ nổi, khoảng cách, thời gian chuyển động; font code + Inter Medium; nền editor = `surface`; một bóng chuẩn cho `raised` qua `install()` | Chữ, góc, bóng đều nhau ở mọi nơi |
| **P2b Editor nhanh** | Bỏ quét cả file mỗi frame; galley theo dòng dưới `TextEdit`; spike editor riêng `--line-editor` (gõ ~1,5 ms, p95 ~2 ms); đo bằng `editor_frame_timing`, `highlight_timing` và HUD. Còn lại: thử IME và trình đọc màn hình thật rồi mới bật mặc định | Gõ ≤ 4 ms với 5.000 dòng |
| **P2 Bộ component** | Làm đủ §3 trong `components.rs`/`widgets.rs`; một trang "gallery" ẩn (`--gallery`) hiện mọi component, mọi trạng thái, hai theme | Có chỗ duy nhất để nhìn và chụp cả bộ |
| **P3 Khung + Editor** | Áp §4 cho khung, tab, toolbar, breadcrumbs, gutter, thanh tìm | Màn hình chính thống nhất |
| **P4 PDF + Problems** | Toolbar PDF, skeleton; Problems/Log dạng thẻ, log thô cuộn ảo | — |
| **P5 Dashboard + Settings + History** | Bảng, thumbnail, empty state; Settings 720; diff cuộn ngang | Mọi màn hình cùng một ngôn ngữ |
| **P6 Lớp phủ** | Toast, menu, tooltip, command palette (`Ctrl+Shift+P`) | — |
| **P7 Khoá lại** | Rào chắn §8 thành lỗi CI; snapshot test nếu spike §6 chạy được | Không quay lại kiểu cũ |
| **V Trình soạn thảo Visual** | Công tắc Code \| Visual; Visual chạy trên `line_editor.rs`: sửa mã nguồn, dòng ngoài con trỏ vẽ đã định dạng; các bước ở mục V bên dưới | Soạn LaTeX như Overleaf Visual |
| **P8 Hoàn thiện theo review** | Review từng màn hình bởi agy (6/10) và Codex (7/10), 2026-11-28; các bước ở mục P8 bên dưới | Không còn chữ bị cắt, control lệch kit, hộp thoại mờ |

P0 và P1 làm trước; P3–P6 chạy song song được sau P2.

**P8 bước 1 và 2 xong (2026-11-28):** hộp thoại xác nhận vẽ với nút bình thường (chỉ phần nền
bị tắt; test `a_confirmation_keeps_its_own_buttons_enabled`). Mọi ô nhập, ô chọn, checkbox, slider
ngoài kit đã sang `field`/`select`/`check` của kit (dashboard, project search, bibliography,
palette, history, Settings, các hộp thoại DOI/đường dẫn/sửa mục bib/đổi tên/trích dẫn/chính tả,
tìm trong PDF). Project search: ô rộng hết panel, Enter để tìm, nút ở dòng dưới. Cỡ chữ editor là
danh sách "13 pt". Còn 3 ô thô có lý do: ô Find/Replace của thanh tìm (Shift+Enter, Escape trả
focus cho editor) và ô số trang PDF; rào chắn `raw_inputs` giữ con số này chỉ giảm. Palette đóng
bằng Escape qua `escape_mods` vì craft-ui giữ Escape của text field đang focus.

**Thanh Compile như Overleaf (2026-11-28):** `widgets::split_action` vẽ Compile thành thanh accent
thon 26 px, góc `radius::MD`, icon và chữ, vạch mảnh, phần mũi tên 24 px mở menu craft-ui; hover và
nhấn riêng từng phần. Sau Compile là vạch ngăn, rồi Log (icon trang có dòng, số lỗi đè ở góc) và
Export cùng cỡ. Bên phải: ô trang "1 / 3" cao bằng thanh Compile, vạch ngăn, zoom. Hai nút vuông
(thumbnail, đảo màu) và hai mũi tên chuyển trang chuyển vào menu zoom. Dashboard và History cũng
chỉ tắt phần nền khi có hộp thoại xác nhận. Review sau bước 1–2 (agy, Codex) ở `docs/reviews/`:
chưa xử lý là vòng focus của craft-ui chỉ hiện khi focus từ bàn phím (palette mở bằng cờ không có
vòng; Ctrl+K cần thử tay), nút Primary tắt ở theme tối hơi tối, viền field sáng hơi nhạt, Provider
và Model lệch mép trái, "71% ▾" còn dùng ký tự ▾ thay vì icon.

**Sau review (2026-11-28):** thanh định dạng xếp lại theo nhóm, lề và khoảng cách đều; công tắc
Code/Reading vẽ lại cao bằng các nút; tiêu đề File tree cùng độ cao với hàng tab và thẳng hàng với
cây; nút chính đang tắt vẽ như nút phụ; viền control của craft-ui ghim vào `control_border`; dòng
Settings có cột control cố định, Provider/Model chung mép, cảnh báo API key căn trái. Còn: mép phải
ô Model ngắn hơn select khoảng 4 px.

**P8 bước 5–8 xong (2026-11-29):** status bar thật sự cao 24 px (khung mặc định của panel ăn
9 px và cắt chữ). Toolbar PDF cao bằng hàng tab, nên ba đường kẻ đầu pane cùng một độ cao. Hộp
thoại dùng lề `roomy` của craft-ui. Settings: kẻ dưới tiêu đề và giữa cột điều hướng; mọi hàng là
tiêu đề + mô tả bên trái, control bên phải, công tắc kết thúc ở mép phải của ô chọn; hiện mặc định
thật ("Mặc định dự án (Latexmk)", "Mặc định (en_US)"); độ rộng không đổi giữa các tab. Token mới
`divider` (line.divider) cho đường kẻ trên lớp nổi, vì ở theme tối `separator` trùng màu
`raised`. Kit: `kbd` dạng phím; Danger đỏ đậm chữ trắng (ghim `StatusBadSolid*` và
`TextOnStatus`); viền badge trung tính dùng `separator`; logo vuông 24 px. Empty state cho
Bibliography (có "Nhập tệp .bib…") và cho tìm kiếm không có kết quả. History: "…/method.tex",
trạng thái là badge, diff luôn hiện thanh cuộn. Dashboard: ô chọn tất cả, tên và đường dẫn giữa
dòng. Gallery: công tắc Code | Visual.

**P8 bước 9 (2026-11-29):** chụp lại 28 màn hình; Codex chấm 7,5/10
(`docs/reviews/2026-11-29-p8-codex.md`), xác nhận các sửa ở bước 5–8. agy chưa review được (hết hạn
mức, cần gửi lại khi reset). Đã sửa thêm theo Codex: theme sáng lộ dải canvas 4 px trên đường kẻ
toolbar PDF (bỏ khe giữa toolbar và kẻ); trạng thái API key là câu đầy đủ chiều rộng dưới dòng thay
vì bị ép trong cột control; hộp thoại Trust đặt đường dẫn trên dòng riêng. Còn lại, chuyển sang
việc khác: Visual còn hiện mã preamble/`\input`/khoá nhãn thô (phase V2–V3, đã làm); chữ PDF hơi
mờ ở 71% (**đã sửa 2026-11-29:** trang được dựng ở `zoom × ppp` nhưng làm tròn xuống, ví dụ
435×563 px, rồi kéo giãn vào ô 436×564,2 px với lọc LINEAR nên mọi pixel bị nội suy lại; giờ vẽ
đúng kích thước pixel của texture từ một góc pixel, lọc NEAREST, test
`a_page_texture_is_drawn_one_texel_per_pixel`); chưa chụp tìm kiếm không có kết quả và menu đang mở để review.

**Phase V, Trình soạn thảo Visual (từ 2026-11-28, thay chế độ Reading chỉ đọc):**

- V1 (làm trước): Code \| Visual; Visual luôn dùng `line_editor.rs`. Dòng sau `\begin{document}` không
  chứa con trỏ vẽ đã định dạng: `\section`… thành tiêu đề cỡ lớn, `\textbf`/`\textit`/`\emph`/
  `\texttt`/`\underline`, `\item` thành dấu đầu dòng, `\label`/`\ref`/`\cite`/`\eqref` thành khoá màu
  nhấn, `$…$` in nghiêng màu math, `\%`/`\&`/`~` thành ký tự, comment mờ. Dòng có con trỏ hiện mã thô.
  Mỗi ký tự hiển thị nhớ vị trí byte nguồn, nên click, ↑/↓, chọn và trình đọc màn hình vẫn đúng chỗ.
  Typst: `=` tiêu đề, `*đậm*`, `_nghiêng_`, `-` đầu dòng.
  **V1 xong (2026-11-29):** `visual.rs` (định dạng một dòng, mỗi ký tự giữ byte nguồn) và
  `line_editor.rs` (`Options::visual`: dòng ngoài con trỏ đã định dạng, dòng con trỏ là nguồn, chiều
  cao dòng đo theo từng dòng, luôn ngắt dòng). Click, ↑/↓, vùng chọn, IME, undo, chính tả và trình
  đọc màn hình đi qua bảng byte nguồn. Code vẫn là `TextEdit` (hoặc line editor với `--line-editor`);
  Visual luôn là line editor. Chế độ Reading chỉ đọc đã bỏ. Chưa: công thức dạng ảnh, hình, bảng,
  danh sách lồng thụt cấp, `\maketitle` hiện khối tiêu đề, thử IME thật trong Visual.
- V2: công thức hiển thị bằng ảnh (dùng `math_preview` sau khi tin cậy project), `figure` hiện ảnh nhỏ.
- V3: bảng `tabular` dạng lưới chỉ xem; danh sách lồng nhau thụt theo cấp.
  **V2 và V3 xong (2026-11-29):** `visual::scan_latex` quét cả tài liệu (0,7 ms cho 5.000 dòng,
  chạy lại sau mỗi sửa) để biết độ sâu danh sách và các *khối gập*: preamble, công thức hiển thị
  (`equation`/`align`/… và `\[ \]`), `tabular`, dòng `\includegraphics`. Khi con trỏ ở ngoài, khối
  gập là một dòng; con trỏ đi vào thì cả khối mở thành mã nguồn (như Overleaf). Preamble thành dòng
  "› Phần mở đầu · N dòng"; `\maketitle` hiện tiêu đề và tác giả. Công thức là ảnh do TeX dựng (chỉ
  khi đã cho phép build; trước đó là chữ nghiêng màu toán); hình là ảnh nhỏ (PNG, hoặc trang đầu của
  PDF qua craft-pdf; JPEG đọc được từ 2026-11-29, decoder zune-jpeg đã có sẵn trong lockfile).
  `visual_assets.rs` làm từng việc một trên luồng riêng, chỉ đọc file trong thư mục dự án. Bảng vẽ
  thành lưới, hàng đầu đậm. Danh sách thụt theo cấp, dấu đổi theo cấp (• ◦ ▪), danh sách đánh số
  dùng 1. / a. / i.; dòng chỉ có lệnh cấu trúc (`\begin{itemize}`, `\centering`) không chiếm chỗ.
  `\ref`/`\cite` và `\label` là chip; `\input` là chip "→ đường dẫn". Ảnh xem lại:
  `cargo test -p typesetcraft-ui-egui visual_picture -- --ignored` với `VISUAL_PICTURE=…png`.
  Chưa: chú thích `figure` (caption) gắn với ảnh, bảng có `\multicolumn`, thử IME thật trong khối.
- V4: toolbar (B, I, H, …) trong Visual áp vào vùng chọn như Code; IME và undo như Code.
  **V4 xong (2026-11-29):** đã đúng sẵn qua đường lệnh chung (session → line editor nhận sửa đổi
  từ ngoài thành một bước undo); test `visual_mode_takes_format_commands_undo_and_typing` khoá
  lại: chọn chữ, Italic, một Undo/Redo lấy lại cả lệnh, gõ phím và IME tiếng Việt vào mã nguồn.
  Phím tắt theo Overleaf (2026-11-29, theo lựa chọn của người dùng): Ctrl/⌘ Enter compile,
  Ctrl/⌘ B in đậm, Ctrl/⌘ I in nghiêng (menu Format, palette, bảng phím tắt; test
  `overleaf_shortcuts_format_and_compile`).
- V5: chụp so với Overleaf, review agy/Codex, đặt Visual làm lựa chọn thường dùng.
  **V5 (2026-11-29):** so với Visual của Overleaf (chỉ xem): preamble gập thành thanh rộng
  "Hiện phần mở đầu ⌄" như Overleaf. Không theo: font có chân và nền trang trắng (cần font mới,
  tức là tải về; app giữ theme của mình). Lựa chọn Code | Visual được nhớ giữa các lần mở
  (`ui.json`, `editor_view`); mặc định vẫn là Code. Review Codex 6/10
  (`docs/reviews/2026-11-29-visual-codex.md`, agy hết hạn mức). Đã sửa theo review: khối chỉ gập
  khi đứng riêng trên dòng của nó (không nuốt chữ trước/sau, `\includegraphics…\caption` giữ
  nguồn, chữ sau `\begin{document}` ra khỏi preamble); `\verb` và `verbatim`/`lstlisting`/`minted`
  không bao giờ là cấu trúc; môi trường lồng nhau đóng đúng chỗ, khối chưa đóng giữ nguồn;
  danh sách đọc theo thứ tự trên dòng, `\item` ngoài danh sách giữ nguồn; `\href` chỉ hiện nhãn,
  `\url` gạch chân, lệnh lạ giữ cả nhóm ngoặc lồng; ngoặc thoát `\}` không đếm. Vùng chọn qua khối
  gập phủ cả khối. Ảnh công thức khoá theo macro của preamble (đổi `\newcommand` thì dựng lại, lỗi
  thì thử lại), hình xem lại thời điểm sửa file mỗi 2 giây, quá 256 texture thì làm lại từ đầu,
  trang PDF được giới hạn 2.048 px một cạnh trước khi dựng. Công thức là mặt nạ tô màu chữ (không
  còn thẻ trắng ở theme tối); bảng và hình căn lề trái như văn bản; chip tham chiếu tô nhạt màu
  nhấn; công thức chưa có ảnh ghi lý do ("Cho phép build để xem công thức đã dựng").
  Ba điểm còn lại của review đã sửa (2026-11-29): PageUp/PageDown đi theo khoảng cách hiển thị
  (khối gập tính bằng chiều cao của nó; test `page_down_moves_by_what_is_drawn_not_by_folded_source_lines`);
  thanh preamble là nút disclosure riêng (Tab tới được, Enter/Space/chuột/trình đọc màn hình mở
  preamble, role Button, `expanded = false`, vòng focus; test
  `the_folded_preamble_is_a_disclosure_button`); hình được mở trước rồi mới xác minh file đã mở
  nằm trong dự án (device + inode), đọc qua chính handle đó, PNG giải mã có giới hạn 8.192 px một
  cạnh và 256 MiB (test `a_figure_swapped_for_an_outside_file_is_not_read`). Còn: thử IME tiếng
  Việt thật bằng tay trong khối gập.
  **Thêm (2026-11-29):** môi trường tự định nghĩa giữ nguyên `\begin{…}{…}` như Overleaf; figure,
  table, center không hiện dấu và ẩn tuỳ chọn vị trí `[h]`; `\caption` hiện "Chú thích:" rồi chữ
  nghiêng; bảng hỗ trợ `\multicolumn` (ô gộp cột, không kẻ dọc bên trong).

**P8, thứ tự đề xuất** (cả hai reviewer cùng nêu, hoặc đã kiểm lại trên ảnh chụp):

1. Hộp thoại xác nhận bị mờ: `frame()` gọi `ui.disable()` lên cả cửa sổ trước `show_dialogs`, nên
   Cancel và "Trust and build" trông như bị tắt. Chỉ tắt phần nền.
2. Ô nhập và chọn ngoài kit: `TextEdit::singleline` (dashboard, project search, bibliography,
   palette, model AI), `ComboBox` (mọi trang Settings), `Checkbox` (dashboard), `Slider` (cỡ chữ).
   Dùng `search_field`, thêm `select` vào kit với độ rộng thống nhất; thêm hai mẫu này vào rào
   chắn §8. Ô nhập phải thấy viền ở cả hai theme (sáng: lẫn vào nền; tối: hộp đen).
3. Project search: nút bị cắt thành "Sea…"; ô nhập rộng hết panel, tìm bằng Enter.
4. ~~Reading~~: thay bằng Visual (phase V); các lỗi của Reading không còn áp dụng.
5. Hình học khung: status bar thấp hơn 24 px, pane PDF thiếu bo góc và có viền `surface` thừa,
   ba đường kẻ đầu pane ở ba độ cao, toolbar editor thiếu `PAD`, nút log dùng icon file (cần
   icon log/chẩn đoán vì Problems đã bỏ khỏi rail).
6. Hộp thoại: padding 20 px, kẻ dưới tiêu đề Settings và giữa cột điều hướng; nhịp dòng đều;
   "13 pt"; cảnh báo API key căn trái; hiện giá trị mặc định thực (engine, ngôn ngữ chính tả).
7. Kit: `kbd` có dạng phím, nút Danger, viền badge trung tính nhẹ hơn, brand mark vuông, empty
   state cho Search/Bibliography kèm hành động (thêm `.bib`, hướng dẫn API key). Mọi thay đổi
   gallery gửi agy và Codex review.
8. History và dashboard: cắt giữa tên file (`…/method.tex`), dấu hiệu cuộn ngang trong diff,
   padding dòng bảng, chọn tất cả.
9. Chụp lại mọi màn hình kèm trạng thái build, Problems/log thô, focus bàn phím; review lại.

Chưa thống nhất: palette (agy: ô nhập thô, heading lệch, giới hạn 12 dòng; Codex: ổn); pane PDF
(chỉ agy); status bar (chỉ Codex, ảnh chụp cho thấy chữ sát mép dưới).

## 8. Rào chắn để giữ thống nhất

**Đã bật** trong `scripts/ui-check.sh` (chạy trong CI), baseline ở `scripts/ui-baseline.txt`
(2026-11-28, sau P7: tất cả bằng 0). Mỗi số chỉ được
giảm; tăng thì script fail, giảm thì script nhắc hạ baseline. Mục tiêu về 0 ở P7.

| Kiểm tra | Cho phép ở |
|---|---|
| `ui.button(`, `egui::Button::new`, `selectable_label`, `CollapsingHeader`, `ui.separator()` | `components.rs`, `widgets.rs` |
| `corner_radius(<số>)`, `CornerRadius::same(<số>)` | `theme.rs`, `widgets.rs` |
| `Margin::same/symmetric(<số>)`, `add_space(<số>)` | `theme.rs`, `components.rs` |
| `.size(<số>)`, `.small()` trên `RichText` | `theme.rs`, `fonts.rs` |
| `TextEdit::singleline`, `ComboBox::`, `egui::Checkbox`, `egui::Slider` (`raw_inputs`, baseline 1) | `components.rs`, `widgets.rs` |
| `Color32::from_*` | `theme.rs` (đã có) |
| Dòng dịch không ai dùng: mọi khoá trong `i18n/vi/typesetcraft.tsv` phải có trong mã nguồn | toàn bộ (thêm 2026-11-29) |

## 9. Ngoài phạm vi

Trong scope triển khai UI/Preview 4 hiện tại: realtime/cloud, thay build pipeline, triển khai
LSP và theme do người dùng tự tạo (chỉ sáng/tối) vẫn ngoài phạm vi. §1.3 TC04/TC05 chỉ mở
roadmap/research riêng cho language services và backend; không tự đưa chúng vào scope release
hoặc thay quy định compiler/trust hiện có.

## 10. Nhật ký tiến độ

Ghi theo thời điểm, để biết vì sao code như hiện nay. Phần còn đúng đã chuyển vào
[DESIGN-SYSTEM.vi.md](DESIGN-SYSTEM.vi.md) và [ARCHITECTURE.vi.md](ARCHITECTURE.vi.md).

### 10.1. P0–P7 (2026-11-28)

Đã có: bốn lớp màu có contrast test, widget tự vẽ (rail, tab, row, toggle) dùng chung một bộ
trạng thái, phím mũi tên trong cây, lưới 4 px cho các thanh.

**P7 (2026-11-28):** ratchet về **0** cho cả bốn số đếm và khoá ở 0 — từ giờ CI fail nếu một màn
hình dùng lại nút egui thô (`ui.button`, `Button::new`, `selectable_label`, `CollapsingHeader`,
`ui.separator()`) hoặc khoảng cách/bán kính/cỡ chữ viết số ngoài `theme.rs`/`components.rs`. Các nút
dialog theo loại (Primary/Secondary/Ghost), danh sách trong dialog thành `row`/`menu_radio`, gợi ý lệnh
là `components::chip` (vẽ bằng egui vì cần chuyển focus thật theo id), logo và chip math/citation của
Reading view là component kit. **Snapshot test xong:** `egui_kittest` (feature `wgpu`, không dùng `snapshot`) render
gallery và editor ở hai theme bằng wgpu/lavapipe, so với PNG trong `crates/ui-egui/tests/snapshots/`
(`snapshots.rs`; ngưỡng ~25 pixel/1,28 M — đổi bán kính control từ 6 xuống 3 đã làm test fail; chạy
lại 3 lần không lệch pixel nào). Cập nhật bằng `UPDATE_SNAPSHOTS=1`; máy không có Vulkan thì bỏ qua,
trừ khi đặt `REQUIRE_SNAPSHOTS=1`. CI cài `mesa-vulkan-drivers` (lavapipe), đặt `REQUIRE_SNAPSHOTS=1` và
tải `*.new.png` lên artifact `changed-snapshots` khi fail (chưa chạy thật trên CI). Snapshot đã bắt được ba lỗi thật: (1) cache galley của editor
giữ layout cũ khi atlas font dựng lại → chữ rác (giờ khoá theo `atlas_generation`); (2) "▾" không có
trong Inter → JetBrains Mono làm font dự phòng; (3) editor không có tên AccessKit (giờ "Source of
<file>"). Test cần craft-ui nhận theme mỗi frame (`fonts::craft_input`) như `raw_input_hook` của app. Hiệu
năng: test cấu trúc `an_edit_recolours_only_what_it_can_affect` chạy trong CI; số đo thời gian là test
`highlight_timing` (`--ignored`, release).

**P2b xong phần đo được (2026-11-28), chưa đạt p95:** đo cả frame app (test
`editor_frame_timing`, `--ignored`, release, 5.000 dòng không dòng trống, 100 frame) thay vì chỉ
phần tô màu. Hoá ra phần lớn thời gian không nằm ở `TextEdit` mà ở những việc quét cả file mỗi
frame. Đã sửa, vẫn giữ `TextEdit` (IME, undo, chọn, AccessKit không đổi):

- tìm công thức dưới con trỏ chỉ trong đoạn (TeX dừng math ở dòng trống, tối đa 200 dòng mỗi
  phía) và bằng tìm byte (7 ms → ~0,1 ms);
- số dòng, cột, độ dài dòng dài nhất lấy từ `text_index.rs`, chỉ vá phần bị sửa;
- đếm từ ở status bar chờ 0,5 s sau phím cuối (5 ms mỗi phím);
- gợi ý lệnh tìm vị trí byte của con trỏ theo khối 64 byte (`completion::byte_offset`);
- gutter chỉ vẽ số dòng đang thấy;
- `highlight::Cache::line_galley`: mỗi dòng một galley, một phím chỉ layout lại các dòng đã đổi
  rồi ghép (`Galley::concat`), tách dòng đúng như cache của egui. Test
  `line_galleys_match_a_whole_layout_after_every_edit` so hàng, mesh và `is_empty()` với layout cả
  văn bản của egui. Trước đây, sau một frame đứng yên egui đã xoá cache đoạn nên phím kế tiếp
  layout lại cả 5.000 dòng.

| Frame (median / p95) | Trước | Sau |
|---|---|---|
| Đứng yên | 9,9 ms | 1,4 / 1,8–2,2 ms |
| Gõ một phím | 23 ms | 3,4–3,7 / 4,6–5,3 ms |
| Cuộn | 10,5 ms | 2,0–2,2 / 2,9–3,1 ms |

Median đã dưới 4 ms; p95 thì chưa. Phần còn lại cố định là của `TextEdit` trong fork egui: mỗi
phím nó chép cả buffer vài lần (`prev_text`, trạng thái undo, sự kiện `ValueChanged`), khoảng
1,3 ms ở 5.000 dòng. Để xuống thêm cần sửa fork egui (thay đổi ở upstream) hoặc làm widget soạn
thảo riêng. Spike widget riêng chưa làm: rủi ro chính là IME tiếng Việt. Chính tả vẫn đi đường
layout cả văn bản, nhưng gạch chân chỉ có khi văn bản chưa sửa sau lần kiểm tra.

**Spike editor riêng (2026-11-28, `--line-editor` hoặc `TYPESETCRAFT_LINE_EDITOR=1`):**
`line_editor.rs` thay `TextEdit` khi bật cờ. Nó layout một dòng khi cần lần đầu, chỉ vẽ các dòng
đang thấy, không chép cả buffer mỗi phím. Mặc định vẫn là `TextEdit`. Các phần giữ tương thích:

- con trỏ và vùng chọn nằm trong `TextEditState` cùng id, nên go-to-line, find, completion,
  format chạy không đổi;
- IME đi qua `egui::ime_context::ImeContextTracker` của fork: pre-edit nằm trong buffer, commit
  thay nó, surrounding text và ô con trỏ gửi cho nền tảng;
- undo là hiệu giữa hai frame, nên sửa từ menu Format, rewrite, replace all cũng thành một bước;
  ký tự gõ liền gộp một bước. Mỗi file giữ lịch sử undo riêng khi đổi tab; file bị sửa lúc vắng
  mặt (nạp lại, thay thế trong cả project) quay lại với thay đổi đó là thêm một bước.
- gạch chân chính tả như editor cũ (nét trong section của job), nhưng chỉ layout lại các dòng
  được thêm hoặc bỏ dấu; gõ một phím bỏ dấu ngay trong frame đó. Test so ảnh: 0 pixel khác
  `TextEdit` (`line_editor_underlines_spelling_like_text_edit`).
- trình đọc màn hình nhận text run như `TextEdit` (mỗi run một chiều bidi, tối đa 255 ký tự,
  xuống dòng nằm cuối run cuối của dòng), nhưng chỉ cho các dòng đang thấy cùng dòng của con trỏ
  và đầu kia vùng chọn; vùng chọn đặt trên node editor; nhận `SetTextSelection`,
  `ReplaceSelectedText`, `SetValue` (hoàn tác được). Cần thử với Orca/NVDA/VoiceOver thật: đọc
  cả tài liệu bằng phím trình đọc có thể dừng ở mép phần đang thấy.

Số đo cùng máy, cùng lúc (`editor_frame_timing` chạy cả hai, wrap bật, 5.000 dòng, 100 frame):

| Frame (median / p95) | `TextEdit` | `--line-editor` |
|---|---|---|
| Đứng yên | 1,3–1,5 / 1,4–1,9 ms | 1,1 / 1,2–1,3 ms |
| Gõ một phím | 3,1–3,2 / 3,7–4,1 ms | 1,4–1,5 / 2,0–2,2 ms |
| Cuộn | 1,9 / 2,0–2,9 ms | 1,6 / 1,8–2,1 ms |

(Máy lúc đo yên hơn lần đo P2b ở trên nên `TextEdit` cũng thấp hơn.)

Đã kiểm: snapshot editor sáng và tối của spike trùng ảnh của `TextEdit`
(`snapshot_line_editor_matches_text_edit`); test gõ, phím, chọn, clipboard, undo, sửa từ ngoài và
một lần gõ "chào" qua pre-edit (`line_editor::tests`); chạy trong cửa sổ thật với `--sample`.

Chưa có, cần trước khi bật mặc định:

1. Thử IME thật: ibus-bamboo, fcitx5-unikey trên Linux, Telex trên macOS và Windows; và trình
   đọc màn hình thật. Test chỉ bắn sự kiện egui giả lập.
2. Chi tiết: không nhấp nháy con trỏ (đứng yên = 0 repaint). Home chỉ về đầu dòng. Không tự cuộn
   khi kéo chọn ra ngoài mép. Ranh giới từ tự viết (chữ, số, `_`).

**P6 xong phần chính (2026-11-28):** mọi menu (top bar, File/Edit/View/Insert/Format, Layout, menu
cây file, menu ⋯ và File của dashboard, zoom) dùng hàng menu của kit (`components::menu_item`,
`menu_item_key` có cột phím tắt, `menu_check`, `menu_radio`, `menu_separator`, `menu_heading`); toast có
icon trạng thái, lỗi giữ 8 s; command palette `Ctrl+K` (`palette.rs`) tìm lệnh và file. Sửa lỗi:
Ctrl+K và Ctrl+W giờ tiêu thụ phím — trước đó editor egui cũng xoá phần còn lại của dòng / từ trước
con trỏ. Ratchet: 57 widget thô, 30 khoảng cách viết số. Chưa làm: P7 (snapshot test),
chuyển sang menu/command registry của craft-ui.

**P5 xong phần lớn (2026-11-28):**
- Dashboard: trạng thái rỗng bằng `components::empty_state_with` (nhiều nút, căn giữa), mỗi mục nói
  điều riêng (Archive, Trash, không khớp tìm kiếm); thanh chọn nhiều, form đổi tên/thêm tag và xác
  nhận gỡ khỏi danh sách dùng nút kit; khoảng cách theo thang.
- Settings: dialog rộng 720 (nav 200 + trang 500), tiêu đề trang, mỗi tuỳ chọn bật/tắt là `switch`
  của craft-ui với mô tả bên dưới; đường kẻ bằng `theme::rule`.
- History: thẻ snapshot dùng màu chọn chung + thanh nhấn; nút kit; diff chỉ layout dòng đang thấy,
  dòng dài cuộn ngang, cao một dòng code (P1 đặt control 28 px, `ui.horizontal` thừa hưởng chiều cao
  đó — nơi nào là dòng chữ chứ không phải control phải đặt lại `interact_size.y`).
- **Chưa làm:** thumbnail trang 1 trên dashboard (cần worker render nền + cache đĩa, để riêng);
  bảng dashboard vẫn vẽ tay (đã đúng token), menu ⋯ và menu File là P6; diff chưa tô từ thay đổi
  trong dòng.

**P4 xong (2026-11-28):** Compile là `SplitButton` của craft-ui (Compact) với menu là các entry
đánh dấu được (Auto compile, Draft mode, Stop on first error, engine LaTeX, Settings…); khi đang build
nút thành "Cancel build" kèm spinner; bỏ nút tự vẽ `primary_split`. Số lỗi/cảnh báo là `badge`.
Toolbar PDF: Copy text, spinner, menu zoom dùng kit; bỏ nút −/+ trùng với menu zoom để vừa pane 480 px.
Problems: `segmented` Problems/Raw log và bộ lọc mức độ có số đếm; mỗi lỗi là
`components::problem_card` (badge mức độ, file:dòng, thông điệp, chi tiết bằng font code), một nút
có tên AccessKit đầy đủ, đi bằng ↑/↓ (`KeyNav`); trạng thái rỗng bằng `empty_state`; Raw log chỉ layout
dòng đang thấy (`show_rows`) và có "Copy log". Chưa có: tìm trong raw log, skeleton cho trang PDF
(trang chưa render đã là khung trắng có chữ "Rendering preview…").

**P3 xong phần editor (2026-11-28):** toolbar editor một hàng (Undo/Redo · H/B/I/… · breadcrumbs ·
Code/Reading bằng `segmented` có track · cài đặt · tìm), bỏ hàng breadcrumbs riêng (chỉ hiện đường
dẫn cho file trong thư mục); thanh tìm nổi trên `raised` với icon button và nút kit; khe giữa pane
4 px; Settings nav dùng `row`. Chưa làm: menu của top bar (P6).

**Review của agy (2026-11-28)** cho kit — đã sửa: hàng bo 6 và thanh chọn không cắt góc, thanh tab
3 px, chevron 12 px cách icon thư mục, chấm chưa lưu 6 px, hover của hàng giữ khi con trỏ trên nút
⋯, ←/→ trong cây vẽ lại ngay, label thường dùng `text_primary`, segmented có track, bỏ wrapper trùng
trong `icons.rs` và `tag_chip`, bật ratchet §8. Còn lại, theo phase: `Kbd` chưa có viền phím, nút
Danger và badge trung tính/số đếm quá nổi (style của craft-ui), kit chưa trả `Response`/`enabled`
cho segmented/switch/field, chưa có token disabled, `raised` = `surface` ở theme sáng (cố ý, dựa vào
viền + bóng).

**Lỗi tìm thấy khi làm P3:**
- Đã sửa: kit và `icons::icon_button` trả `Response` của egui, mà `clicked()` của egui bỏ qua
  Enter/Space và AccessKit trên nút craft-ui. Giờ trả `ButtonOutput` (dùng quy tắc click của
  craft-ui); menu mở bằng `components::menu_for`. Test headless giờ cài runtime craft-ui như app.
- Đã sửa: khi runtime craft-ui chạy (như trong app), Escape lúc không có gì giữ focus, hoặc lúc một
  control craft-ui giữ focus, không còn là phím của egui mà thành intent `Cancel` của cửa sổ. History
  đọc phím thô nên Escape không huỷ nhãn đang sửa và không rời History; thanh tìm cũng không đóng sau
  khi bấm ↑/↓. `widgets::escape_pressed` đọc cả hai nguồn (qua `with_window_intents`) và tiêu thụ
  phím; History và thanh tìm dùng nó. Test cũ không thấy lỗi vì chạy không có runtime, và gửi Escape
  liên tiếp không nhả phím (runtime coi là giữ phím).

**P2 đã xong (2026-11-28):** kit trong `components.rs` bọc component craft-ui (Button, SplitButton,
Segmented, Switch, Checkbox, TextField, Badge, Progress, Spinner, Kbd) và vẽ card, empty state,
skeleton, section title; `--gallery` hiện toàn bộ. Màu hover/nhấn/chọn lấy từ craft-theme nên
widget tự vẽ và craft-ui giống nhau. Xem [DESIGN-SYSTEM.vi.md](DESIGN-SYSTEM.vi.md) §5.

**P0 và P1 đã xong (2026-11-28):** HUD `F9`; test đứng yên không repaint; toast thức một lần khi
hết hạn thay vì poll 250 ms; cache galley editor; token chữ/góc/bóng/chuyển động; JetBrains Mono
và Inter Medium; nền editor = `surface`; mọi cỡ chữ viết tay đã về thang. Tô màu theo đoạn:
mỗi dòng mang trạng thái (trong math/verbatim), một phím gõ chỉ tô lại từ dòng bị sửa tới dòng
đầu tiên khớp lại; các run cùng màu được gộp.

Số đo (release, 5.000 dòng, một dòng nhiều markup trên năm dòng; test `highlight_timing`):

| Việc | Trước | Sau |
|---|---|---|
| Frame không đổi chữ | ~4–8 ms (tô lại cả tài liệu) | 0,07 ms |
| Tô màu sau một phím | 4,4 ms | 0,48 ms |
| Cả frame một phím gõ | ~10 ms | 8,7 ms |

Phần còn lại của frame gõ phím từng là layout cả tài liệu trong `TextEdit` (5,2 ms) và một bản
sao job (3,1 ms). P2b thay bằng galley theo dòng, xem ghi chú P2b ở trên.

Đo trên code ngày 2026-11-28:

| Dấu hiệu | Số lượng | Hệ quả |
|---|---|---|
| Nút egui thô (`ui.button`, `egui::Button`) | ~150 | Nút mỗi chỗ một kiểu, không theo token |
| Nút craft-ui (`components::*_button`) | 7 | Hệ component có nhưng gần như chưa dùng |
| Bán kính góc viết số | 16 | Góc bo lệch nhau giữa card, menu, field |
| `Margin`/`add_space` số lẻ (5, 6, 7, 10, 44…) | ~45 | Nhịp khoảng cách không đều |
| Cỡ chữ viết tay (`size(..)`) | ~22 → 0 | Đã về thang (P1) |
| Bóng đổ tự đặt | 1 → 0 | Hai bóng chuẩn (P1) |
| `selectable_label`/`CollapsingHeader`/`ui.separator()` | ~53 | Hai ngôn ngữ thiết kế trong một màn hình |
| Font code mặc định của egui; nền editor lệch lớp `surface` | đã sửa | JetBrains Mono, nền `surface` (P1) |
| Tô màu cú pháp cả tài liệu mỗi frame | đã sửa | Cache galley + tô màu theo đoạn + galley theo dòng (P2b) |

**Nguyên nhân gốc:** token có, nhưng không có *bộ component đủ dùng* và không có *rào chắn* nên
mỗi màn hình tự dựng. Kế hoạch vì thế đi theo thứ tự: chốt ngôn ngữ → làm đủ bộ component → chuyển
từng màn hình → khoá lại bằng kiểm tra tự động.

### 10.2. Sau P8 (2026-11-29)

**Sau P8 (2026-11-29):** log thô có ô tìm (chỉ dòng khớp, tô phần khớp, đếm dòng); trang PDF đang
dựng là khung giả dòng chữ thay cho nhãn "Trang N"; dashboard có ảnh thu nhỏ trang 1 (luồng nền,
cache PNG trong thư mục trạng thái theo đường dẫn, cỡ và thời điểm của PDF); palette liệt kê mọi
kết quả và cuộn sau 12 dòng (dòng chọn bằng phím luôn trong tầm nhìn), tiêu đề nhóm thẳng lề chữ
của dòng; trang PDF có lớp chữ cho trình đọc màn hình (mỗi dòng là một Paragraph trong node trang,
có vị trí; test `pdf_pages_expose_their_text_lines_to_screen_readers`).

**Sau P8, đợt 2 (2026-11-29):** PDF đọc và chọn được bằng bàn phím: Tab tới trang (vòng focus),
mũi tên, Home/End di con trỏ đọc (qua trang), Shift chọn, Ctrl/⌘ A chọn cả trang, Ctrl/⌘ C chép;
mỗi dòng là một TextRun có vị trí từng ký tự, trang báo con trỏ và vùng chọn cho trình đọc màn
hình và nhận vùng chọn từ nó (test `pdf_text_is_read_and_selected_by_keyboard`). Chữ hiển thị
thống nhất "Compile"/"Biên dịch" thay cho "Build" (thông báo, hộp thoại, trạng thái, log); lệnh
CLI và tên trong mã giữ "build". Ảnh thu nhỏ dashboard tự làm lại khi PDF của dự án đổi lúc danh
sách đang mở (xem lại mỗi 2 giây; test `a_new_build_is_noticed_while_the_list_is_open`).

**Thử trên app thật (2026-11-29):** HiDPI 2× (`WINIT_X11_SCALE_FACTOR=2`): giao diện, chữ PDF và
Visual nét. Lần thử lộ một lỗi đã sửa: mở file ở Visual thì con trỏ ở dòng 1 nên preamble luôn mở;
giờ con trỏ xuống dòng đầu sau preamble khi file mở hoặc khi bật Visual (test
`a_file_opened_in_visual_starts_with_the_preamble_folded`). Chưa thử được, cần người: gõ tiếng
Việt bằng fcitx5 thật, Ctrl+K thật (máy không có công cụ giả lập phím; theo mã craft-ui, phím đi
qua `raw_input_hook` bật vòng focus, còn test `palette_picture` bỏ qua lớp đó), Orca (trợ năng của
desktop đang tắt nên AccessKit chưa lên AT-SPI). Thư mục dự án chưa là kho git.
