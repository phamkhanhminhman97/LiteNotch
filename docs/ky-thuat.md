# LiteNotch, phần kỹ thuật

Cách cài và cách dùng nằm ở [README](../README.md).

## Số đo

Đo ngày 25/12/2026 trên MacBook Pro 16″ M1 Pro, macOS 27.3, bằng `examples/usage.rs`.

| Trạng thái của LiteNotch 0.2.0 | CPU, phần trăm một lõi | Số lần đánh thức mỗi giây | Bộ nhớ | Thời gian đo |
|---|---|---|---|---|
| Notch đóng, chưa mở panel lần nào | 0,117% | 2,0 | 14,1 MB | 60 giây |
| Notch đóng, hẹn giờ đang chạy | 0,110% | 2,1 | 16,1 MB | 40 giây |
| Notch đóng, đã mở qua cả năm trang | 0,116% | 2,1 | 25,5 MB | 25 giây |
| Nghỉ, như khi khoá máy (`ctl rest`) | 0,002% | 0,1 | 14,2 MB | 15 giây |
| Trang phiên AI đang mở | 0,569% | 2,4 | 31,0 MB | 12 giây |

| So với app khác, notch đóng, 60 giây | OneNotch 2.2.1 | Oyenza Studio 0.2.33 | LiteNotch 0.1.0 | LiteNotch 0.2.0 |
|---|---|---|---|---|
| CPU | 3,71% | 0,525% | 0,125% | 0,117% |
| Số lần đánh thức mỗi giây | 20,4 | 4,3 | 2,0 | 2,0 |
| Bộ nhớ (physical footprint) | 93,2 MB | 103,9 MB | 17,4 MB | 14,1 MB |
| Dung lượng app | 75 MB | chưa đo | 1,5 MB | 1,6 MB |

- Mỗi con số là một lượt đo. Phần CPU của LiteNotch chủ yếu là việc đọc file phiên Codex mỗi 4 giây, nên nó đổi theo lượng chữ các phiên đang ghi. Mỗi lượt quét mất 1 tới 3 ms.
- OneNotch và LiteNotch 0.1.0 được đo khi có 3 phiên Codex đang chạy. OneNotch chạy hoạt ảnh liên tục cho chỉ báo phiên AI, và phần lớn chênh lệch CPU đến từ đó.
- Oyenza Studio được đo cùng lúc với LiteNotch 0.2.0. Lúc đó nó đã chạy hơn một giờ và đã mở nhiều trang, nên phần bộ nhớ không so ngang được với một app vừa khởi động.

Đo lại bằng lệnh sau.

```sh
cargo run --release --example usage -- 60 $(pgrep -f 'LiteNotch.app/Contents/MacOS')
```

## Quyền macOS

| Quyền | Dùng cho | Hiện trạng trên máy này |
|---|---|---|
| Accessibility | Gửi phím ⌘V sau khi bấm thẻ | Chưa cấp. Chọn Paste on Click trong menu để macOS hỏi, rồi bật LiteNotch ở System Settings › Privacy & Security › Accessibility. App ký ad-hoc nên sau mỗi lần build lại macOS có thể đòi cấp lại. |
| Paste from Other Apps | Đọc clipboard của app khác | macOS trả về mức "always allow" cho app, không cần làm gì. Nếu mức này bị đổi sang Ask hay Deny, app ngừng đọc và trang clipboard hiện hướng dẫn. |

Mọi phần còn lại chạy không cần quyền, gồm phím tắt ⌘⇧V, chỉ báo Caps Lock, kéo thả file, AirDrop và nhận biết app toàn màn hình.

## Đổi phím tắt và các giới hạn

Đổi phím tắt bằng `defaults write local.minhman.litenotch hotkey.keyCode -int <mã phím>` và `hotkey.modifiers -int <tổng>` (Command 256, Shift 512, Option 2048, Control 4096), rồi mở lại app. Các khoá sau đổi theo cùng cách.

| Khoá | Ý nghĩa | Mặc định |
|---|---|---|
| `history.maxItems` | Số mục clipboard tối đa | 500 |
| `history.retentionDays` | Số ngày giữ mục clipboard | 30 |
| `focus.minutes` | Độ dài một phiên tập trung, từ 5 tới 120 | 25 |

Nghỉ ngắn 5 phút, nghỉ dài 15 phút và vòng 4 phiên là hằng số ở đầu `src/focus.rs`.

## Lệnh điều khiển

`/Applications/LiteNotch.app/Contents/MacOS/lite-notch ctl <lệnh>` gửi lệnh tới app đang chạy.

| Lệnh | Tác dụng |
|---|---|
| `toggle`, `open`, `peek`, `close` | Như phím tắt, mở có lấy bàn phím, mở không lấy bàn phím, đóng |
| `page clipboard\|shelf\|agents\|media\|focus` | Mở panel ở trang đó |
| `shelf <đường dẫn>` | Thêm một file vào khay. Dùng đường dẫn tuyệt đối |
| `task <nội dung>` | Thêm một việc vào to do |
| `focus toggle\|stop\|skip` | Chạy hoặc tạm dừng hẹn giờ, dừng hẳn, sang pha kế |
| `pause`, `resume` | Tạm dừng và ghi tiếp clipboard |
| `reload` | Dựng lại các cửa sổ notch, như sau khi đổi màn hình |
| `rest` | Dừng các bộ hẹn giờ như khi khoá máy, tới khi panel được mở |
| `activate` | Làm như phím Return, tức dán hoặc chép thẻ đang chọn |
| `status <file>` | Ghi hiện trạng ra file. Dùng đường dẫn tuyệt đối |
| `snapshot <file.png> [trang]` | Vẽ panel ra ảnh PNG mà không hiện lên màn hình |
| `demo copy\|caps\|battery\|low\|done\|waiting\|music` | Hiện thử một chỉ báo trong 4 giây |
| `quit` | Thoát app |

## Dữ liệu

Mọi thứ nằm ở `~/Library/Application Support/LiteNotch/`. Dữ liệu không mã hoá và không rời khỏi máy. App không gọi mạng. Đặt biến môi trường `LITENOTCH_DIR` để chạy thử trên một thư mục riêng.

| Chỗ | Chứa gì |
|---|---|
| `history.sqlite` | Bảng `items` cho clipboard, `shelf` cho khay file, `tasks` cho to do. File hỏng được đổi tên thành `damaged-<giờ>-history.sqlite` và app bắt đầu file mới |
| `images/`, `thumbs/` | Ảnh gốc và ảnh thu nhỏ của clipboard |
| `shelf/` | Bản sao của những file chỉ khay mới có, tức ảnh kéo thẳng từ app khác và file tạm mà macOS sắp xoá. Gỡ khỏi khay thì bản sao vào Thùng rác |
| `lock` | Khoá để hai bản app không ghi chung một lịch sử |

Khay nhớ đường dẫn kèm một bookmark của macOS, nhờ đó tìm lại được file đã đổi tên hoặc chuyển chỗ. Khi app sập, lý do được ghi vào `~/Library/Logs/LiteNotch.log`.

Hạn mức AI đọc từ hai file đệm của OpenCodex là `~/.opencodex/codex-quota-cache.json` và `~/.opencodex/provider-account-quota-cache.json`. Không có OpenCodex thì app lấy trường `rate_limits` mà Codex ghi trong file phiên. App chỉ nhận bản định dạng 1 và ẩn cột hạn mức khi không đọc được. Nó không mở file đăng nhập nào.

## Cấu trúc mã

| File | Vai trò |
|---|---|
| `src/main.rs` | Điểm vào, lệnh `ctl`, khoá một bản chạy, ghi lý do sập |
| `src/app.rs` | Trạng thái chung của app, khởi động, xử lý lệnh `ctl` |
| `src/notch.rs` | Cửa sổ notch, gồm hình dạng, mở và đóng, thanh trên, nhận file kéo vào, chỉ báo lúc đóng |
| `src/clipboard.rs` | Theo dõi pasteboard, ghi mục mới, chép lại, gửi phím dán |
| `src/clip_page.rs` | Trang clipboard với chip lọc, dải thẻ, kéo thẻ ra, menu của thẻ |
| `src/shelf.rs` | Khay file gồm nhận file, theo dấu file, ảnh Quick Look, AirDrop, và trang của nó |
| `src/focus.rs` | Luật hẹn giờ, chỉ báo đếm ngược, trang hẹn giờ và to do |
| `src/agents.rs` | Quét phiên AI và hạn mức theo chu kỳ, trang phiên AI |
| `src/media.rs` | Trạng thái nhạc và trang nhạc |
| `src/presence.rs` | Biết khi máy khoá, màn hình tắt, đổi người dùng, tiết kiệm pin, và app toàn màn hình |
| `src/activity.rs`, `src/power.rs` | Chỉ báo trên notch đóng và thứ tự ưu tiên của chúng, Caps Lock, pin |
| `src/store.rs` | Lưu trữ SQLite cho clipboard, khay file và to do |
| `src/classify.rs` | Hàm thuần để nhận dạng link và màu, phân tích câu tìm, tạo chuỗi hiển thị |
| `src/hotkey.rs`, `src/status.rs`, `src/menu.rs`, `src/settings.rs` | Phím tắt, biểu tượng thanh menu, menu, cài đặt |
| `src/objc.rs`, `src/draw.rs`, `src/images.rs` | Ba lớp Objective-C của app, hàm vẽ, ảnh thu nhỏ và biểu tượng |
| `crates/agent-sessions` | Đọc phiên Codex (`~/.codex/sessions`) và Claude Code (`~/.claude/projects`), chỉ đọc phần đuôi mới ghi. `limits.rs` đọc hạn mức và quyết định khi nào báo |
| `crates/now-playing`, `crates/now-playing-helper` | Hỏi bài đang phát và gửi lệnh phát nhạc |

## Hành vi của macOS đã đo và quyết định thiết kế

- Từ macOS 15.4, MediaRemote chỉ trả thông tin bài hát cho tiến trình của Apple. Gọi thẳng từ app nhận về rỗng. `now-playing-helper` là một thư viện nhỏ được nạp vào `/usr/bin/perl` mỗi lần cần hỏi (khoảng 30 ms) rồi thoát. Lệnh phát, dừng, tới, lùi thì gọi thẳng từ app được.
- Codex giữ file phiên luôn mở trong lúc ghi, và FSEvents chỉ báo khi file được đóng. Vì vậy app đọc lại file phiên theo chu kỳ, 2 giây khi trang phiên AI đang mở, 4 giây khi chỉ có chỉ báo trên notch, 15 giây khi bật Low Power Mode, và không đọc khi chỉ báo AI bị tắt.
- NSPasteboard không có thông báo thay đổi, nên app đọc bộ đếm thay đổi mỗi 0,5 giây. Khi tạm dừng ghi thì bộ hẹn giờ này dừng hẳn.
- Giữ một file kéo yên trên cửa sổ khoảng 0,75 giây thì macOS cho cửa sổ đó nhận phím. Panel từ chối nhận phím trong lúc có file kéo qua, để bàn phím vẫn thuộc về app đang dùng.
- Con trỏ đẩy chạm mép trên cùng của màn hình bị tính là ngoài cửa sổ. Cửa sổ notch vì thế cao hơn mép màn hình 1 điểm.
- macOS chỉ báo con trỏ rời đi nếu trước đó đã báo nó đi vào, và trong lúc kéo file thì không báo đi vào. Sau khi thả file, panel tự hỏi vị trí con trỏ mỗi giây tới khi có sự kiện chuột bình thường.
- `NSFilePromiseReceiver.fileNames` trả về nil trước khi nhận file, và gọi nó lúc đó làm app sập. Khay không hỏi tên trước.
- Phím ⌘A, ⌘C, ⌘V trong ô chữ đi qua menu chính, và menu chính không xử lý chúng khi app khác đang ở trước. Panel tự chuyển các phím này cho ô chữ.
- Làm ảnh thu nhỏ cho một ảnh chụp toàn màn hình (4112 × 2658) mất 82 ms trên luồng chính, ảnh TIFF cùng cỡ mất khoảng 0,2 giây. Việc này chỉ xảy ra một lần lúc chép nên được để nguyên.

## Học từ Oyenza Studio

Ngày 25/12/2026 toàn bộ repo [oyenza-studio](https://github.com/lucacadalora/oyenza-studio) ở commit `f923df3` được quét để chọn chức năng cho bản 0.2.0. Giấy phép MIT của nó nằm ở [THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md).

| Đã lấy ý và viết lại | Khác gì ở LiteNotch |
|---|---|
| Khay file | Thêm AirDrop, ảnh Quick Look, nhận file từ app chưa có sẵn file trên đĩa, chọn nhiều file, theo dấu file đổi tên |
| Hẹn giờ tập trung | Tính theo giờ thực nên vẫn đúng sau khi máy ngủ, chạy tiếp sau khi mở lại app, chỉ thức mỗi phút một lần khi notch đóng |
| To do | Chung trang với hẹn giờ, dùng ô chữ của macOS nên gõ được tiếng Việt |
| Hạn mức AI | Đọc số có sẵn trên máy, không cần token và không gọi mạng |
| Ẩn khi có app toàn màn hình | Xét riêng từng màn hình, bất kể app nào đang ở trước |
| Nghỉ khi khoá máy hoặc tắt màn hình | Áp dụng cho mọi bộ hẹn giờ lặp lại |
| Chờ 0,22 giây trước khi mở panel | Đếm lại từ đầu nếu con trỏ còn di chuyển quá 4 điểm |

| Không lấy | Lý do |
|---|---|
| Lời bài hát | Phải gửi tên bài tới lrclib.net, trong khi LiteNotch không gọi mạng |
| Thông số máy | Chưa làm. Có thể thêm mà không tốn gì lúc nghỉ, nếu chỉ đọc khi trang đang mở |
| Chỉ báo âm lượng, tai nghe | macOS đã tự hiện |
| Lịch | Oyenza lấy lịch từ máy chủ riêng. Làm bằng EventKit thì phải xin quyền Calendar, và app ký ad-hoc có thể bị hỏi lại sau mỗi lần build |
| Sóng nhạc, chủ đề, mèo Oyen | Vẽ liên tục khi notch đóng |
| Hạn mức qua token | Phải đọc file đăng nhập và gọi mạng |
| Gửi file từ điện thoại, ghi âm họp, tải video | Cần máy chủ trong mạng nội bộ, quyền micro hoặc công cụ ngoài |

## Đóng gói và icon

| File | Vai trò |
|---|---|
| `scripts/install.sh` | Build, đóng gói vào `/Applications` rồi mở app |
| `scripts/bundle.sh [đường dẫn]` | Build và đóng gói, mặc định ra `dist/LiteNotch.app` |
| `scripts/dev/icon.swift` | Vẽ icon app, ghi ra `packaging/AppIcon.icns` và `docs/icon.png` |
| `scripts/dev/dragtest.swift` | Kéo file vào và ra khỏi notch bằng con trỏ thật để thử khay file |
| `src/status.rs`, hàm `menu_bar_icon` | Vẽ biểu tượng trên thanh menu |

Bốn ảnh trang trong `docs/` chụp bằng `ctl snapshot` trên dữ liệu mẫu. Chạy app với `LITENOTCH_DIR` và `HOME` trỏ tới thư mục mẫu để ảnh không chứa phiên AI hay hạn mức thật.

## Kiểm tra trước khi báo xong

```sh
cargo test --workspace                      # 68 test
cargo clippy --workspace --all-targets      # không còn cảnh báo
cargo fmt --all --check
sh scripts/bundle.sh
```

Thư mục build nằm ngoài workspace, ở `~/Library/Caches/lite-notch/target`, để bộ đánh chỉ mục codebase-memory không quét file build. Đường dẫn trong `.cargo/config.toml` là đường dẫn tương đối và chỉ đúng khi repo nằm trong `minhman-workspace/personal`. Hai script trong `scripts/` tự đặt `CARGO_TARGET_DIR` nên chạy được ở mọi chỗ. Khi gọi `cargo` trực tiếp trong một bản clone khác thì chạy `export CARGO_TARGET_DIR=target` trước.

## Đã kiểm và chưa kiểm

Các dòng đầu được kiểm trên bản 0.1.0, các dòng từ khay file trở đi trên bản 0.2.0, cùng ngày 25/12/2026.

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
| Kéo file, file dạng lời hứa và dữ liệu ảnh vào notch | `scripts/dev/dragtest.swift` bằng con trỏ thật, cả khi panel đóng và đang mở sẵn | Vào khay đúng tên, panel tự đóng sau khi con trỏ rời đi |
| Kéo file và thẻ clipboard ra, kéo hai file cùng lúc | Thả vào một cửa sổ thử | Nhận đủ đường dẫn và chữ |
| Gỡ, Undo, đổi tên file, xoá file trong khay | Bấm bằng con trỏ thật, đọc SQLite và ảnh chụp | Đúng |
| AirDrop | Mở cửa sổ chọn người nhận rồi bấm Cancel, chưa gửi file nào | Thấy máy gần đó, app trước đó lấy lại vị trí |
| Hẹn giờ | Chạy tới hết giờ, khởi động lại giữa chừng, hết giờ lúc panel mở và lúc nghỉ | Chuyển pha đúng giây, chỉ báo chờ tới khi nhìn thấy được |
| To do | Gõ tiếng Việt, đánh dấu, xoá, Undo, ⌘A và ⌘V | Đúng |
| Hạn mức AI | So với hai file đệm thật của OpenCodex, 4 tài khoản | Đúng số |
| Hai màn hình, ẩn khi toàn màn hình | Một màn hình ảo 1920 × 1080 và một cửa sổ toàn màn hình trên đó | Notch vẽ thêm biến mất rồi quay lại, trang đang mở ở màn hình chính vẫn cập nhật |
| Nghỉ khi vắng người | `ctl rest` | Ngừng quét, chạy lại khi panel mở |

Chưa kiểm được.

- Dán vào một app thật. Bản đóng gói chưa có quyền Accessibility.
- Khoá máy, tắt màn hình, chuyển người dùng và bật Low Power Mode thật. Phần nghỉ mới được thử bằng `ctl rest`, còn việc macOS gửi thông báo thì chưa thấy tận mắt.
- Kéo ảnh từ Safari, Photos, Mail và ảnh chụp màn hình nổi ở góc. Mới thử bằng một app mẫu phát ra cùng kiểu dữ liệu.
- Gửi AirDrop tới một máy khác.
- Báo hạn mức chạm 80%, dùng hết và được đặt lại. Luật báo có test tự động, chưa gặp lần nào ngoài đời.
- Hạn mức đọc từ file phiên Codex. Trên máy này Codex đi qua OpenCodex nên trường đó rỗng. Bộ đọc được thử bằng một dòng log thật của ngày 07/11/2026.
- Tiếng chuông hết giờ. Trong lúc thử chuông được tắt.
- File trong khay nằm trên ổ mạng bị ngắt. Việc tìm file đã chuyển sang luồng phụ, còn icon của file thì vẫn lấy trên luồng chính.
- Cắm và rút sạc thật, pin yếu thật. Sau một lần rút sạc, dòng `battery` của `ctl status` phải ghi số lần báo lớn hơn 0.
- Nhạc từ Spotify, Apple Music, YouTube thật. Bản 0.2.0 yêu cầu macOS giao thông báo của Spotify và Apple Music ngay, vì macOS giữ lại thông báo loại này cho app không ở phía trước.
- Phiên Claude Code đang chạy và trạng thái chờ duyệt quyền.
- Bấm một dòng ở trang phiên AI, mục Delete của clipboard, Clear History và Launch at Login.
- Sao chép ảnh từ Safari. App coi "ảnh kèm một địa chỉ" là ảnh, đây là suy đoán về cách Safari ghi clipboard.

## Chưa làm so với OneNotch

Copy Stack, nhiều board, xem trước link, tô màu code, sửa text, đồng bộ iCloud và iPhone, HUD âm lượng và độ sáng, lời bài hát, sóng nhạc, lịch, giữ máy thức, chụp và quay màn hình, chia cửa sổ, dịch, duyệt quyền cho agent ngay trên notch, Clipboard MCP.
