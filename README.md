# AI Team Hub

Ứng dụng Windows cho nhiều AI làm chung một việc: bạn nhập đề bài, chọn quy trình, app giao từng bước cho Claude, Gemini, ChatGPT, Muse, Suno... rồi chuyển kết quả bước trước sang bước sau.

> *A Windows desktop app that runs multi-step workflows across several AI tools, using their official CLIs or isolated web sessions. The interface is in Vietnamese.*

Ví dụ: Claude nghĩ ý tưởng → Claude viết bài → Muse vẽ hình → Claude duyệt hình và lưu vào thư mục bài.

## Làm được gì

- **Chạy quy trình nhiều bước.** Mỗi bước có AI chính, lời nhắc và file kết quả riêng. Các bước không phụ thuộc nhau có thể chạy song song, tối đa 3 tiến trình CLI cùng lúc.
- **Dùng nhiều tài khoản.** Mỗi tài khoản có hồ sơ và cookie riêng. Khi một tài khoản báo lỗi hoặc hết lượt, app chuyển bước đó sang tài khoản dự phòng phù hợp.
- **Hai cách kết nối:** chạy ngầm qua CLI chính hãng, hoặc mở trang web của AI trong một ngăn riêng. App tự dán lời nhắc và gửi.
- **Hẹn lịch chạy:** một lần, theo giờ, theo ngày, hoặc nhiều giờ cố định mỗi ngày.
- **Chạy tiếp từ bước lỗi,** giữ nguyên các bước đã xong.
- **Chế độ diễn tập** để xem luồng chạy mà chưa cần đăng nhập tài khoản nào.
- **Tự thiết kế quy trình** ngay trong app.

## AI được hỗ trợ

| Nền tảng | Chạy qua CLI | Chạy qua ngăn web |
|---|---|---|
| Claude | `claude` | Có |
| Gemini | `gemini` | Có |
| ChatGPT | `codex` | Có |
| Antigravity | `agy` | Có |
| DeepSeek | Không | Có |
| Muse | Không | Có |
| Suno | Không | Có |

Bạn cần tài khoản riêng ở từng dịch vụ muốn dùng. App không kèm tài khoản hay lượt dùng nào.

## Cài đặt

Cần Windows 10 hoặc 11. Bộ cài sẽ tự tải WebView2 nếu máy chưa có.

1. Đăng nhập GitHub, mở tab [Actions](https://github.com/thiennguyen2711/ai-team-hub/actions) và chọn lần chạy mới nhất có dấu ✓ xanh.
2. Kéo xuống mục **Artifacts**, tải **AI-Team-Hub-Windows-Installer** rồi giải nén.
3. Chạy file cài `.exe` trong thư mục `bundle\nsis`, hoặc file `.msi` trong thư mục `bundle\msi`.

Bộ cài chưa có chữ ký số nên Windows có thể hiện cảnh báo. GitHub chỉ giữ Artifacts trong một thời gian; không còn thì xem phần tự build bên dưới.

## Bắt đầu nhanh

1. **Xem thử:** ở tab **Bảng Điều Phối & Kanban**, tick **Chế độ Diễn Tập Nhanh** rồi bấm **▶ Chạy Diễn Tập Đội Ngũ AI**.
2. **Thêm tài khoản:** ở tab **Tủ Hồ Sơ Đa Tài Khoản**, chọn nền tảng và hình thức kết nối, bấm **+ Thêm Thẻ**, sau đó bấm **🔑 Mở đăng nhập riêng** để đăng nhập.
3. **Giao việc thật:** nhập đề bài, chọn quy trình và thư mục dự án, bỏ tick diễn tập rồi bấm **🚀 Giao Việc Thực Tế Ngay**.

App có sẵn ba quy trình mẫu: sản xuất nhạc và dựng web phát nhạc, lập trình và kiểm thử, nghiên cứu và biên tập nội dung. Trong tab **Thiết Kế Quy Trình** bạn có thể sửa hoặc tạo quy trình mới. Viết `{{GOAL}}` trong lời nhắc ở chỗ muốn chèn đề bài.

Muốn lịch hẹn chạy đúng giờ thì máy phải bật và app phải đang mở.

## Lưu ý an toàn

- **Bước được phép chạy lệnh:** với Claude, app gọi CLI kèm `--dangerously-skip-permissions`, nghĩa là AI tự chạy lệnh trên máy mà không hỏi lại. Chỉ bật cho quy trình bạn tin tưởng, và nên dùng một thư mục dự án riêng.
- **Giới hạn thư mục:** app chỉ ghi file kết quả trong thư mục dự án. Giới hạn này không ngăn được lệnh do AI tự chạy ở mục trên.
- **Dữ liệu trên máy:** quy trình, lịch sử chạy và phiên đăng nhập nằm trong `%LOCALAPPDATA%\AITeamHub`. Đừng chia sẻ thư mục này vì nó chứa phiên đăng nhập của bạn.
- **Nội dung gửi đi:** đề bài và kết quả các bước được gửi tới dịch vụ AI mà bạn chọn.
- **Điều khoản dịch vụ:** hãy tự kiểm tra quy định của từng nền tảng về nhiều tài khoản và tự động hoá trước khi dùng.

## Hạn chế hiện tại

- Chỉ chạy trên Windows.
- Ngăn web phụ thuộc giao diện của từng trang, nên có thể ngừng hoạt động khi trang đó thay đổi. Hiện app chưa tự lấy được ảnh từ giao diện mới của Gemini (12/2026).

## Tự build

Cần [Node.js 22](https://nodejs.org), [Rust](https://rustup.rs) bản stable và Microsoft C++ Build Tools.

```powershell
npm install
npx tauri dev
```

Tạo bộ cài (kết quả nằm trong `src-tauri/target/release/bundle`):

```powershell
npx tauri build
```

Chạy kiểm thử:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
```

Công nghệ: Tauri 2, Rust, Preact, TypeScript và SQLite.

| Thư mục, file | Nội dung |
|---|---|
| `src/` | Giao diện |
| `src-tauri/src/orchestrator.rs` | Điều phối các bước, nhận file tải về |
| `src-tauri/src/router.rs` | Chọn tài khoản và chuyển sang dự phòng |
| `src-tauri/src/cli_runner.rs` | Gọi các CLI |
| `src-tauri/src/webview_hub.rs` | Ngăn web, tự dán lời nhắc |
| `src-tauri/src/handoff.rs` | Bàn giao kết quả giữa các bước |
| `src-tauri/src/db.rs` | Lưu dữ liệu và quy trình mẫu |

## Giấy phép

Repo chưa có giấy phép mã nguồn mở. Bạn có thể xem code, nhưng cần hỏi tác giả trước khi sử dụng lại hoặc phát hành.
