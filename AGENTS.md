<!-- workspace:start -->
> Repo này nằm trong `minhman-workspace`. Trước khi làm việc, đọc [`../../AGENTS.md`](../../AGENTS.md):
> quy tắc chung cho Claude Code, Codex, Antigravity và bộ nhớ chung ở `../../ai/`.
> Về git, an toàn và công cụ, file đó thắng nếu file này nói khác.
<!-- workspace:end -->

# LiteNotch, chỉ dẫn cho agent

Đọc [`docs/ky-thuat.md`](docs/ky-thuat.md) trước. Nó có bản đồ mã, số đo, phần đã kiểm và chưa kiểm. [`README.md`](README.md) dành cho người dùng nên giữ ngắn.

## Mục tiêu không được đánh đổi

App phải nhẹ. Mỗi thay đổi giữ các điều sau.

- Không có hoạt ảnh chạy liên tục lúc notch đóng. Chỉ báo vẽ tĩnh, hoạt ảnh chỉ chạy khi hình dạng notch đổi.
- Không thêm bộ hẹn giờ chạy mãi. Bộ hẹn giờ mới phải dừng được khi thứ nó phục vụ không hiện trên màn hình, và khi `app().is_away()` đúng.
- Không có tiến trình phụ chạy thường trực.
- Sau thay đổi liên quan tới hẹn giờ, vẽ hay quét file, chạy `sh scripts/dev/weigh.sh`. Lệnh báo lỗi khi vượt `weight-budget.toml`. Sửa bảng số đo trong README và `docs/ky-thuat.md` nếu con số đổi.
- Mỗi phiên bản thêm một mục vào `CHANGELOG.md`, viết cho người dùng, kèm chi phí lúc để yên nếu nó đổi.

## Lệnh kiểm tra trước khi báo xong

```sh
cargo test --workspace
cargo run --features dev -- check
cargo clippy --workspace --all-targets --all-features
cargo fmt --all --check
sh scripts/dev/weigh.sh
```

Sửa cách panel mở, đóng, nhận bàn phím hay hiện thông báo thì thêm bước vào `src/check.rs`, và chạy nó trước khi sửa để thấy bước đó hỏng. Mã trong `src/` hỏi con trỏ, bàn phím, clipboard và app phía trước qua `src/desk.rs` để `check` thay được chúng.

Sửa giao diện thì chạy thêm `sh scripts/dev/screens.sh <thư mục>` trước và sau khi sửa. Lần sau đưa thư mục trước làm tham số thứ hai để biết ảnh nào đổi, rồi xem các ảnh đó. Trang hay thông báo mới cần dữ liệu mẫu trong `src/sample.rs`.

## Thử trên máy đang có người dùng

- Chạy bản thử với `LITENOTCH_DIR=/tmp/<thư mục>` để không đụng lịch sử và cài đặt thật. Gọi `lite-notch ctl` với cùng biến đó thì lệnh tới bản thử, và `ctl pause` khi không cần ghi. Bản thử vẫn ghi mọi thứ người dùng chép trong lúc nó chạy, nên xoá thư mục thử khi xong.
- Xem giao diện bằng `scripts/dev/screens.sh`, hoặc `ctl snapshot <file.png> [trang]` khi cần dữ liệu của bản thử đang chạy. Cả hai không hiện gì lên màn hình. `ctl open` lấy bàn phím của người dùng, chỉ dùng khi cần.
- `ctl snapshot`, `status` và `activate` chỉ chạy ở bản thử có `LITENOTCH_DIR`. Bản đã cài bỏ qua chúng, trừ khi bật khoá `developer`.
- Bản debug chạy từ shell của agent thừa hưởng quyền Accessibility của app agent. Khi đó `ctl activate` gửi ⌘V thật vào app người dùng đang dùng. Tắt `pasteOnClick` hoặc chặn phím trước khi thử.
- Không gửi phím giả lập ở mức hệ thống. Phím đó rơi vào app đang ở trước nếu panel không giữ bàn phím. Dùng `CGEvent.postToPid` để phím chỉ tới tiến trình LiteNotch.
- Trước khi bấm hay kéo bằng con trỏ thật, kiểm rằng cửa sổ dưới con trỏ thuộc LiteNotch, như `scripts/dev/dragtest.swift` đang làm. Ngày 25/12/2026 bản thử đã tắt mà script vẫn kéo, và con trỏ kéo trúng một dấu trang trên Chrome của người dùng.
- Không dùng `pbcopy` để thử, vì nó ghi đè clipboard của người dùng. Thêm mục thử thẳng vào `history.sqlite` của thư mục thử.
- `scripts/dev/tapguard.swift` chặn và ghi lại phím ⌘V do một tiến trình gửi, để thử đường dán mà không có gì rơi vào app của người dùng. `scripts/dev/npfixture.swift` đăng ký làm trình phát nhạc mà không phát tiếng, để thử trang nhạc.
- Tiến trình chạy nền do `exec` của Codex sinh ra bị dừng khi lệnh kết thúc. Mở bundle bằng `open --env LITENOTCH_DIR=<thư mục>` để app sống qua các lệnh. Bản debug chạy từ shell chiếm vị trí app phía trước lúc khởi động, bản mở bằng `open` thì không.
- Thử nhiều màn hình bằng một màn hình ảo qua lớp `CGVirtualDisplay` của CoreGraphics, lớp này không có trong tài liệu của Apple. Màn hình ảo biến mất khi tiến trình tạo ra nó thoát.

## Ghi chú kỹ thuật

- Mã gọi AppKit qua `objc2` 0.6. Ba lớp Objective-C của app nằm ở `src/objc.rs`. Mọi thứ chạy trên luồng chính, trừ lần hỏi bài hát, lần đọc pasteboard để xin quyền, lần tìm file của khay, lần đọc thông số máy, callback báo độ sáng của DisplayServices và hai callback của AppKit (Quick Look, nhận file lời hứa). `app()` chỉ dùng được trên luồng chính, nên callback phải quay về bằng `DispatchQueue::main()` trước.
- Hàm do `objc2` sinh ra panic khi AppKit trả nil ở chỗ tiêu đề ghi là không nil, và bản phát hành sập luôn vì `panic = "abort"`. Lý do nằm ở `~/Library/Logs/LiteNotch.log`.
- Trạng thái dùng `Cell` và `RefCell`. Menu và hộp thoại chạy vòng lặp sự kiện lồng nhau, nên không giữ một `borrow` qua lời gọi mở menu.
- `cargo build --examples` không build lại `now-playing-helper`. Dùng `cargo build --workspace` sau khi sửa crate đó.
- Ký ad-hoc đổi theo từng bản build. Quyền Accessibility đã cấp cho bản cũ có thể mất sau khi build lại.
