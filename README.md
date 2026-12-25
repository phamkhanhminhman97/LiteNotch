# LiteNotch

App notch cho macOS viết bằng Rust. Nó làm lại các chức năng chính của OneNotch (lịch sử clipboard, chỉ báo trên notch, phiên AI, nhạc đang phát) với mức dùng CPU và bộ nhớ thấp. App chỉ dùng trên máy này và ký ad-hoc.

## Số đo so với OneNotch

Đo ngày 25/12/2026 trên MacBook Pro 16″ M1 Pro, macOS 27.3. Mỗi app được đo một lượt 60 giây bằng `examples/usage.rs` trong lúc notch đóng, clipboard đang được ghi và có 3 phiên Codex đang chạy.

| | OneNotch 2.2.1 | LiteNotch 0.1.0 |
|---|---|---|
| CPU | 3,71% một lõi (app 3,62%, hai tiến trình perl 0,09%) | 0,125% một lõi |
| Số lần đánh thức | 20,4 lần mỗi giây | 2,0 lần mỗi giây |
| Bộ nhớ (physical footprint) | 93,2 MB (82,5 + 5,8 + 4,9) | 17,4 MB khi chưa mở panel, khoảng 30 MB sau lần mở đầu |
| Tiến trình phụ chạy thường trực | 2 | 0 |
| Dung lượng app | 75 MB | 1,1 MB |

- Lúc đo cả hai app đều đang hiện chỉ báo phiên AI. OneNotch chạy hoạt ảnh liên tục cho chỉ báo đó, LiteNotch vẽ một biểu tượng tĩnh kèm số phiên. Phần lớn chênh lệch CPU đến từ điểm này.
- Một lượt đo khác của OneNotch bằng `top` (30 mẫu cách nhau 2 giây, ngay sau khi mở app) cho trung bình 6,2% CPU và 107 MB.
- Mỗi con số là một lượt đo, chưa lặp lại nhiều lần. Phần CPU của LiteNotch chủ yếu là việc đọc file phiên Codex mỗi 4 giây, nên nó đổi theo lượng chữ các phiên đang ghi. Ba lượt ngắn hơn (10 tới 20 giây) trên cùng bản build cho 0,08% tới 0,19%.

Đo lại bằng lệnh sau.

```sh
cargo run --release --example usage -- 60 $(pgrep -f 'LiteNotch.app/Contents/MacOS')
```

## Chức năng

| Nhóm | Có gì |
|---|---|
| Vỏ notch | Mỗi màn hình một notch. Màn hình không có notch thật thì có một notch giả ở giữa cạnh trên. Mở bằng cách rê chuột lên notch, bấm vào notch, hoặc ⌘⇧V. |
| Clipboard | Ghi text, link, màu (hex, rgb, hsl), ảnh và file. Giữ kèm bản rich text và HTML để dán lại đúng định dạng. Chép lại một mục đã có thì mục đó được đưa lên đầu. |
| Tìm và lọc | Gõ để tìm, không phân biệt hoa thường và dấu tiếng Việt. Bộ lọc `@text`, `@link`, `@color`, `@image`, `@file`, `@pin`, hoặc `@tên-app` như `@chrome`. Hàng chip phía trên lọc theo loại. |
| Ghim | Chuột phải vào thẻ rồi chọn Pin. Mục đã ghim không bị dọn theo giới hạn số lượng hay số ngày. |
| Dán | Bấm thẻ hoặc nhấn Return để dán thẳng vào app đang dùng. Khi chưa cấp quyền Accessibility thì thẻ chỉ được chép vào clipboard và hiện chữ Copied. |
| Riêng tư | Bỏ qua nội dung mà trình quản lý mật khẩu đánh dấu riêng tư. Nút tạm dừng trên thanh panel. Mặc định giữ 500 mục trong 30 ngày. |
| Chỉ báo trên notch đóng | Caps Lock, cắm và rút sạc, pin yếu (20%, 10%, 5%), pin đầy, vừa chép, số phiên AI đang chạy, phiên AI vừa xong, phiên AI đang chờ trả lời, bài hát mới của Spotify và Apple Music. Mọi chỉ báo đều tĩnh. |
| Trang AI | Danh sách phiên Codex và Claude Code trong 24 giờ gần nhất, kèm dự án, tiêu đề và việc đang làm. Bấm một dòng để đưa app Codex hoặc Claude lên trước nếu app đó đang chạy. |
| Trang nhạc | Tên bài, nghệ sĩ, album, ảnh bìa, thanh tiến độ, app đang phát, ba nút lùi, phát hoặc dừng, tới. |

## Cài và chạy

```sh
sh scripts/bundle.sh          # build bản release thành dist/LiteNotch.app
open dist/LiteNotch.app
```

App mới chạy trên macOS 27.3 với Rust 1.99.1 của Homebrew. `Info.plist` đặt mức tối thiểu là macOS 15.4 vì app dùng `NSPasteboard.accessBehavior`. Thoát app bằng mục Quit LiteNotch trong menu ở thanh menu, hoặc `dist/LiteNotch.app/Contents/MacOS/lite-notch ctl quit`. Nên thoát OneNotch khi dùng LiteNotch vì cả hai cùng đăng ký ⌘⇧V.

### Quyền macOS

| Quyền | Dùng cho | Hiện trạng trên máy này |
|---|---|---|
| Accessibility | Gửi phím ⌘V sau khi bấm thẻ | Chưa cấp. Chọn Paste on Click trong menu để macOS hỏi, rồi bật LiteNotch ở System Settings › Privacy & Security › Accessibility. App ký ad-hoc nên sau mỗi lần build lại macOS có thể đòi cấp lại. |
| Paste from Other Apps | Đọc clipboard của app khác | macOS trả về mức "always allow" cho app, không cần làm gì. Nếu mức này bị đổi sang Ask hay Deny, app ngừng đọc và trang clipboard hiện hướng dẫn. |

Phím tắt ⌘⇧V và chỉ báo Caps Lock không cần quyền nào.

## Cách dùng

| Việc | Cách làm |
|---|---|
| Mở panel | Rê chuột lên notch, bấm vào notch, hoặc ⌘⇧V (mở trang clipboard và đặt con trỏ vào ô tìm) |
| Đóng panel | Đưa chuột ra ngoài, Esc, ⌘⇧V lần nữa, hoặc bấm sang app khác |
| Chọn thẻ bằng phím | Mũi tên trái phải hoặc Tab, Return để dán |
| Menu của thẻ | Chuột phải vào thẻ để có Paste, Copy, Pin, Open Link, Reveal in Finder, Delete |
| Đổi trang | Ba nút ở góc trái panel cho clipboard, AI và nhạc |
| Cài đặt | Nút ba chấm trên panel hoặc biểu tượng ở thanh menu. Menu có tạm dừng ghi, dán khi bấm, mở khi rê chuột, hiện trên mọi màn hình, bật tắt từng chỉ báo, xoá lịch sử, mở cùng máy |

Đổi phím tắt bằng `defaults write local.minhman.litenotch hotkey.keyCode -int <mã phím>` và `hotkey.modifiers -int <tổng>` (Command 256, Shift 512, Option 2048, Control 4096), rồi mở lại app. Hai khoá `history.maxItems` và `history.retentionDays` đổi giới hạn lịch sử theo cùng cách.

### Lệnh điều khiển

`lite-notch ctl <lệnh>` gửi lệnh tới app đang chạy.

| Lệnh | Tác dụng |
|---|---|
| `toggle`, `open`, `peek`, `close` | Như phím tắt, mở có lấy bàn phím, mở không lấy bàn phím, đóng |
| `page clipboard|agents|media` | Mở panel ở trang đó |
| `pause`, `resume` | Tạm dừng và ghi tiếp clipboard |
| `reload` | Dựng lại các cửa sổ notch, như sau khi đổi màn hình |
| `activate` | Làm như phím Return, tức dán hoặc chép thẻ đang chọn |
| `status <file>` | Ghi hiện trạng ra file, gồm quyền, số mục, số phiên AI và pin. Dùng đường dẫn tuyệt đối |
| `snapshot <file.png> [trang]` | Vẽ panel ra ảnh PNG mà không hiện lên màn hình |
| `demo copy|caps|battery|low|done|waiting|music` | Hiện thử một chỉ báo trong 4 giây |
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

## Kiểm tra trước khi báo xong

```sh
cargo test --workspace                      # 45 test
cargo clippy --workspace --all-targets      # không còn cảnh báo
cargo fmt --all --check
sh scripts/bundle.sh
```

Thư mục build nằm ngoài workspace, ở `~/Library/Caches/lite-notch/target`, để bộ đánh chỉ mục codebase-memory không quét file build. Đường dẫn trong `.cargo/config.toml` là đường dẫn tương đối, nên dời repo sang độ sâu thư mục khác thì phải sửa nó.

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

Copy Stack, nhiều board, xem trước link, tô màu code, sửa text, đồng bộ iCloud và iPhone, HUD âm lượng và độ sáng, lời bài hát, sóng nhạc, lịch, to do, Pomodoro, giữ máy thức, chụp và quay màn hình, chia cửa sổ, dịch, duyệt quyền cho agent ngay trên notch, hạn mức AI, Clipboard MCP. App cũng chưa có icon riêng.
