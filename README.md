# WinPulse

Ứng dụng desktop cho Windows để theo dõi và tối ưu CPU, RAM, GPU của chính máy đang chạy nó.

- **Chủ động:** dashboard liệt kê ứng dụng/tiến trình đang chiếm tài nguyên, giải thích từng tiến trình là gì, hậu quả nếu kết thúc (An toàn → Nghiêm trọng), và cho phép kết thúc, chuyển chế độ tiết kiệm, thu hồi RAM, tạm dừng.
- **Chạy nền:** nằm ở khay hệ thống, xử lý theo các luật do bạn cấu hình, với các giới hạn an toàn không tắt được.
- **Ổ đĩa:** quét một ổ khi bạn yêu cầu, rồi kết luận từng phần là dọn được, chuyển sang ổ khác được, thu nhỏ được, phải giữ nguyên hay do bạn tự quyết; quét được cả ổ hoặc riêng một thư mục ở bất kỳ cấp nào; kèm cây thư mục kiểu TreeSize, danh sách tệp lớn nhất và phương án xử lý xếp theo dung lượng thu hồi.

## Chạy và build

Yêu cầu: Node 20+, pnpm, Rust (MSVC toolchain), WebView2 (có sẵn trên Windows 11).

```
pnpm install
pnpm tauri dev      # chạy thử
pnpm tauri build    # tạo bộ cài (src-tauri/target/release/bundle/nsis)
```

Tham số `--background` khởi động thẳng vào khay hệ thống, không mở cửa sổ.

Cài thành app desktop trên máy đang build (lối tắt ở Desktop và Start Menu):

```
pnpm desktop:build      # = tauri build
pnpm desktop:install    # copy vào %LOCALAPPDATA%\Programs\WinPulse và tạo lối tắt
pnpm desktop:uninstall  # gỡ, giữ lại cấu hình
```

## Kiến trúc

| Phần | Vị trí | Vai trò |
|---|---|---|
| Lõi giám sát | `src-tauri/src/sampler.rs`, `gpu.rs` | Lấy mẫu toàn bộ tiến trình bằng một lệnh gọi `NtQuerySystemInformation`; GPU qua bộ đếm hiệu năng "GPU Engine" |
| Phân loại rủi ro | `src-tauri/src/risk.rs`, `kb.txt` | Cơ sở tri thức tiến trình + cờ critical của Windows + vị trí tệp |
| Hành động | `src-tauri/src/actions.rs` | Kết thúc, EcoQoS, trim, suspend; mọi hành động đi qua `guard()` |
| Tự động hoá | `src-tauri/src/engine.rs` | Đánh giá luật mỗi chu kỳ lấy mẫu |
| Phân tích ổ đĩa | `src-tauri/src/disk.rs`, `diskkb.txt` | Duyệt ổ đa luồng, phân loại theo cơ sở tri thức đường dẫn, xoá có kiểm soát |
| Giao diện | `src/` | Preact + TypeScript, không dùng thư viện biểu đồ |

## Vì sao nhẹ

- Đóng cửa sổ là huỷ hẳn WebView: chỉ còn tiến trình lõi Rust ở khay hệ thống.
- Khi không có cửa sổ và tắt tự động tối ưu, ứng dụng không quét tiến trình, chỉ đọc tổng CPU/RAM.
- Bộ đếm GPU chỉ mở khi có cửa sổ hoặc có luật dùng GPU.
- Handle tiến trình chỉ mở một lần khi tiến trình xuất hiện; thông tin tệp và chữ ký số chỉ đọc khi bạn mở chi tiết.
- Phân tích ổ đĩa không chạy nền: chỉ quét khi bấm nút, dùng tối đa nửa số nhân ở mức ưu tiên thấp. Bộ nhớ chỉ giữ thư mục từ 256 KB và tệp từ 50 MB, và được giải phóng khi đóng cửa sổ.

## Giới hạn an toàn

- Tiến trình mức **Nghiêm trọng** (csrss, lsass, tiến trình Windows đánh dấu critical…) bị chặn ở cả giao diện lẫn backend.
- Luật nền không bao giờ đụng tới tiến trình mức Cao, phần mềm bảo mật, ứng dụng đang ở phía trước, hay chính ứng dụng này.
- Tự động kết thúc chỉ áp dụng cho tiến trình được nêu tên trong luật, tối đa 3 lần/phút.

### Dọn ổ đĩa

- Ứng dụng chỉ tự xoá những mục mà `diskkb.txt` ghi là `clean` với cách làm `delete` hoặc `recycle`. Backend tự đối chiếu lại từng đường dẫn, không tin danh sách giao diện gửi xuống.
- Không bao giờ đi theo junction hay symlink: chỉ gỡ liên kết, không đụng dữ liệu phía sau.
- Tệp tạm chỉ xoá khi cũ hơn 24 giờ; tệp đang bị khoá được bỏ qua.
- Luật cho thư mục project (`node_modules`, `target`) không áp dụng bên trong Windows, Program Files, ProgramData, AppData hay thư mục bắt đầu bằng dấu chấm.
- Nhóm "chuyển được" và "thu nhỏ được" hiện chỉ có hướng dẫn và lệnh; ứng dụng chưa tự thực hiện.

### Trợ lý AI (dọn tệp rác trong thư mục của bạn)

- Chỉ đọc trong các thư mục đã được cấp quyền qua hộp chọn thư mục. Ổ đĩa gốc, `Windows`, `Program Files`, `ProgramData` và `AppData` không cấp quyền được.
- Bước quét chạy hoàn toàn trên máy, không cần AI: tệp trùng hoàn toàn, ảnh gần giống nhau, ảnh đen/trắng/một màu, ảnh hỏng, tệp rỗng. Ảnh được giải mã bằng bộ giải mã có sẵn của Windows (WIC).
- Claude là tuỳ chọn và chạy qua **Claude Code đã cài trên máy** (`claude -p`), dùng đăng nhập sẵn có của nó. Ứng dụng không lưu khoá API hay token nào. Claude chỉ được cấp công cụ đọc (Read, Glob, Grep).
- Claude nhận danh sách tệp (tên, kích thước, ngày) và, nếu bật, ảnh thu nhỏ 512px. Mở nội dung tài liệu là một tuỳ chọn riêng, mặc định tắt.
- Claude chỉ đề xuất (xoá, chuyển, giữ) kèm lý do. Mọi thao tác do bạn tick và xác nhận, và phần lõi kiểm tra lại từng tệp: phải nằm trong thư mục đã quét, không đổi từ lúc quét, và mỗi nhóm tệp trùng/ảnh giống nhau luôn còn ít nhất một bản.
- Xoá nghĩa là đưa vào Thùng rác của Windows, khôi phục được. Chuyển tệp không bao giờ ghi đè: tên trùng sẽ được đánh số.
