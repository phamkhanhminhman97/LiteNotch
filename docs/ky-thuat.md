# LiteNotch, phần kỹ thuật

Cách cài và cách dùng nằm ở [README](../README.md).

## Số đo so với OneNotch

Đo ngày 25/12/2026 trên MacBook Pro 16″ M1 Pro, macOS 27.3. Mỗi app được đo một lượt 60 giây bằng `examples/usage.rs` trong lúc notch đóng, clipboard đang được ghi và có 3 phiên Codex đang chạy.

| | OneNotch 2.2.1 | LiteNotch 0.1.0 |
|---|---|---|
| CPU | 3,71% một lõi (app 3,62%, hai tiến trình perl 0,09%) | 0,125% một lõi |
| Số lần đánh thức | 20,4 lần mỗi giây | 2,0 lần mỗi giây |
| Bộ nhớ (physical footprint) | 93,2 MB (82,5 + 5,8 + 4,9) | 17,4 MB khi chưa mở panel, khoảng 30 MB sau lần mở đầu |
| Tiến trình phụ chạy thường trực | 2 | 0 |
| Dung lượng app | 75 MB | 1,5 MB (1,1 MB trước khi có icon) |

- Lúc đo cả hai app đều đang hiện chỉ báo phiên AI. OneNotch chạy hoạt ảnh liên tục cho chỉ báo đó, LiteNotch vẽ một biểu tượng tĩnh kèm số phiên. Phần lớn chênh lệch CPU đến từ điểm này.
- Một lượt đo khác của OneNotch bằng `top` (30 mẫu cách nhau 2 giây, ngay sau khi mở app) cho trung bình 6,2% CPU và 107 MB.
- Mỗi con số là một lượt đo, chưa lặp lại nhiều lần. Phần CPU của LiteNotch chủ yếu là việc đọc file phiên Codex mỗi 4 giây, nên nó đổi theo lượng chữ các phiên đang ghi. Ba lượt ngắn hơn (10 tới 20 giây) trên cùng bản build cho 0,08% tới 0,19%.

Đo lại bằng lệnh sau.

```sh
cargo run --release --example usage -- 60 $(pgrep -f 'LiteNotch.app/Contents/MacOS')
```

## Quyền macOS

| Quyền | Dùng cho | Hiện trạng trên máy này |
|---|---|---|
| Accessibility | Gửi phím ⌘V sau khi bấm thẻ | Chưa cấp. Chọn Paste on Click trong menu để macOS hỏi, rồi bật LiteNotch ở System Settings › Privacy & Security › Accessibility. App ký ad-hoc nên sau mỗi lần build lại macOS có thể đòi cấp lại. |
| Paste from Other Apps | Đọc clipboard của app khác | macOS trả về mức "always allow" cho app, không cần làm gì. Nếu mức này bị đổi sang Ask hay Deny, app ngừng đọc và trang clipboard hiện hướng dẫn. |

Phím tắt ⌘⇧V và chỉ báo Caps Lock không cần quyền nào.

## Đổi phím tắt và giới hạn lịch sử

Đổi phím tắt bằng `defaults write local.minhman.litenotch hotkey.keyCode -int <mã phím>` và `hotkey.modifiers -int <tổng>` (Command 256, Shift 512, Option 2048, Control 4096), rồi mở lại app. Hai khoá `history.maxItems` và `history.retentionDays` đổi giới hạn lịch sử theo cùng cách.

## Lệnh điều khiển

`/Applications/LiteNotch.app/Contents/MacOS/lite-notch ctl <lệnh>` gửi lệnh tới app đang chạy.

| Lệnh | Tác dụng |
|---|---|
| `toggle`, `open`, `peek`, `close` | Như phím tắt, mở có lấy bàn phím, mở không lấy bàn phím, đóng |
| `page clipboard\|agents\|media` | Mở panel ở trang đó |
| `pause`, `resume` | Tạm dừng và ghi tiếp clipboard |
| `reload` | Dựng lại các cửa sổ notch, như sau khi đổi màn hình |
| `activate` | Làm như phím Return, tức dán hoặc chép thẻ đang chọn |
| `status <file>` | Ghi hiện trạng ra file, gồm quyền, số mục, số phiên AI và pin. Dùng đường dẫn tuyệt đối |
| `snapshot <file.png> [trang]` | Vẽ panel ra ảnh PNG mà không hiện lên màn hình |
| `demo copy\|caps\|battery\|low\|done\|waiting\|music` | Hiện thử một chỉ báo trong 4 giây |
| `quit` | Thoát app |

## Dữ liệu

Lịch sử nằm ở thư mục `~/Library/Application Support/LiteNotch/`, gồm `history.sqlite`, ảnh gốc trong `images/` và ảnh thu nhỏ trong `thumbs/`. Dữ liệu không mã hoá và không rời khỏi máy. App không gọi mạng. Đặt biến môi trường `LITENOTCH_DIR` để chạy thử trên một thư mục dữ liệu riêng.

## Cấu trúc mã

| File | Vai trò |
|---|---|
| `src/main.rs` | Điểm vào, lệnh `ctl` |
| `src/app.rs` | Trạng thái chung của app, khởi động, xử lý lệnh `ctl` |
| `src/notch.rs` | Cửa sổ notch, gồm hình dạng, mở và đóng, thanh trên, chỉ báo lúc đóng |
| `src/clipboard.rs` | Theo dõi pasteboard, ghi mục mới, chép lại, gửi phím dán |
| `src/clip_page.rs` | Trang clipboard với chip lọc, dải thẻ, menu của thẻ |
| `src/store.rs` | Lưu trữ SQLite cho việc thêm, tìm, ghim, dọn |
| `src/classify.rs` | Hàm thuần để nhận dạng link và màu, phân tích câu tìm, tạo chuỗi hiển thị |
| `src/activity.rs`, `src/power.rs` | Chỉ báo trên notch đóng, Caps Lock, pin |
| `src/agents.rs` | Quét phiên AI theo chu kỳ và trang AI |
| `src/media.rs` | Trạng thái nhạc và trang nhạc |
| `src/hotkey.rs`, `src/status.rs`, `src/menu.rs`, `src/settings.rs` | Phím tắt, biểu tượng thanh menu, menu, cài đặt |
| `src/objc.rs`, `src/draw.rs`, `src/images.rs` | Ba lớp Objective-C của app, hàm vẽ, ảnh thu nhỏ và biểu tượng |
| `crates/agent-sessions` | Đọc phiên Codex (`~/.codex/sessions`) và Claude Code (`~/.claude/projects`), chỉ đọc phần đuôi mới ghi |
| `crates/now-playing`, `crates/now-playing-helper` | Hỏi bài đang phát và gửi lệnh phát nhạc |

Ba điều đã đo trên máy này và quyết định thiết kế.

- Từ macOS 15.4, MediaRemote chỉ trả thông tin bài hát cho tiến trình của Apple. Gọi thẳng từ app nhận về rỗng. `now-playing-helper` là một thư viện nhỏ được nạp vào `/usr/bin/perl` mỗi lần cần hỏi (khoảng 30 ms) rồi thoát. Lệnh phát, dừng, tới, lùi thì gọi thẳng từ app được.
- Codex giữ file phiên luôn mở trong lúc ghi, và FSEvents chỉ báo khi file được đóng. Vì vậy app đọc lại file phiên theo chu kỳ: 2 giây khi trang AI đang mở, 4 giây khi chỉ có chỉ báo trên notch, và không đọc khi chỉ báo AI bị tắt.
- NSPasteboard không có thông báo thay đổi, nên app đọc bộ đếm thay đổi mỗi 0,5 giây. Khi tạm dừng ghi thì bộ hẹn giờ này dừng hẳn.

## Đóng gói và icon

| File | Vai trò |
|---|---|
| `scripts/install.sh` | Build, đóng gói vào `/Applications` rồi mở app |
| `scripts/bundle.sh [đường dẫn]` | Build và đóng gói, mặc định ra `dist/LiteNotch.app` |
| `scripts/dev/icon.swift` | Vẽ icon app, ghi ra `packaging/AppIcon.icns` và `docs/icon.png` |
| `src/status.rs`, hàm `menu_bar_icon` | Vẽ biểu tượng trên thanh menu |

Ảnh `docs/panel.png` chụp bằng `ctl snapshot` trên một thư mục dữ liệu mẫu.

## Kiểm tra trước khi báo xong

```sh
cargo test --workspace                      # 45 test
cargo clippy --workspace --all-targets      # không còn cảnh báo
cargo fmt --all --check
sh scripts/bundle.sh
```

Thư mục build nằm ngoài workspace, ở `~/Library/Caches/lite-notch/target`, để bộ đánh chỉ mục codebase-memory không quét file build. Đường dẫn trong `.cargo/config.toml` là đường dẫn tương đối và chỉ đúng khi repo nằm trong `minhman-workspace/personal`. Hai script trong `scripts/` tự đặt `CARGO_TARGET_DIR` nên chạy được ở mọi chỗ. Khi gọi `cargo` trực tiếp trong một bản clone khác thì chạy `export CARGO_TARGET_DIR=target` trước.

## Đã kiểm và chưa kiểm

Kiểm ngày 25/12/2026 trên bản bundle và bản debug.

| Phần | Cách kiểm | Kết quả |
|---|---|---|
| Ghi text, link, màu, ảnh, file, rich text | Đưa nội dung thử vào clipboard rồi đọc SQLite | Đúng loại, đúng nội dung |
| Bỏ qua nội dung riêng tư | Ghi một chuỗi kèm kiểu `org.nspasteboard.ConcealedType` | Không được ghi |
| Tìm không dấu, bộ lọc @ | Test tự động, và gõ `@image` vào panel | Đúng |
| Bấm notch để mở, bấm thẻ, Return, mũi tên, Esc xoá ô tìm, chuột phải rồi Pin, đổi trang, mở menu cài đặt | Thao tác qua công cụ điều khiển máy | Đúng |
| Rê chuột để mở và đóng | Đưa con trỏ thật lên notch rồi đưa về | Mở rồi tự đóng |
| ⌘⇧V | Gửi phím giả lập ở mức hệ thống | Mở và đóng panel |
| Dán sau khi bấm thẻ | Bắt phím ⌘V do app gửi bằng một event tap, không cho tới app nào | Phím được gửi lúc app của người dùng đang ở trước, panel đã đóng |
| Chỉ báo Caps Lock | Gửi sự kiện đổi cờ Caps Lock giả lập | Hiện ON rồi OFF, không cần quyền Accessibility |
| Trang AI | So với danh sách `cargo run -p agent-sessions --example list` in ra từ các phiên Codex thật | Khớp số phiên và trạng thái |
| Trang nhạc, lệnh phát nhạc | Một tiến trình thử đăng ký làm trình phát, không phát ra tiếng | Đúng tên bài, ảnh bìa, tiến độ, nhận đủ bốn lệnh |
| Chỉ báo bài hát mới | Gửi thông báo theo định dạng của Spotify | Hiện tên bài |

Chưa kiểm được.

- Dán vào một app thật. Phím ⌘V đã bị chặn lại có chủ ý trong lúc thử, và bản bundle chưa có quyền Accessibility.
- Cắm và rút sạc thật, pin yếu thật. Phần đọc pin trả về đúng hiện trạng và phần chọn chỉ báo có test tự động, nhưng chưa thấy lần nào macOS báo đổi nguồn điện trong lúc thử. Sau một lần rút sạc, dòng `battery` của `ctl status` phải ghi số lần báo lớn hơn 0.
- Nhạc từ Spotify, Apple Music, YouTube thật. Máy không phát gì trong lúc thử.
- Phiên Claude Code đang chạy và trạng thái chờ duyệt quyền. Trong 24 giờ trước lúc thử máy không có phiên Claude Code nào.
- Chỉ báo phiên AI vừa xong và phiên đang chờ trả lời. Hai chỉ báo này mới được xem qua lệnh `ctl demo`.
- Bấm một dòng ở trang AI, Esc để đóng panel khi ô tìm trống, mục Delete, Clear History và Launch at Login.
- Cắm và rút màn hình ngoài trong lúc app chạy, giao diện hướng dẫn khi macOS chặn đọc clipboard.
- Sao chép ảnh từ Safari. App coi "ảnh kèm một địa chỉ" là ảnh, đây là suy đoán về cách Safari ghi clipboard.

## Chưa làm so với OneNotch

Copy Stack, nhiều board, xem trước link, tô màu code, sửa text, đồng bộ iCloud và iPhone, HUD âm lượng và độ sáng, lời bài hát, sóng nhạc, lịch, to do, Pomodoro, giữ máy thức, chụp và quay màn hình, chia cửa sổ, dịch, duyệt quyền cho agent ngay trên notch, hạn mức AI, Clipboard MCP.
