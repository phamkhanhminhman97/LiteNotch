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

| Trạng thái của LiteNotch 0.3.0 | CPU, phần trăm một lõi | Số lần đánh thức mỗi giây | Bộ nhớ | Thời gian đo |
|---|---|---|---|---|
| Bản đã cài, notch đóng, vừa khởi động | 0,095% | 2,0 | 17,1 MB | 60 giây |
| Notch đóng, chưa mở trang thông số máy | 0,108% | 2,0 | 17,1 MB | 60 giây |
| Notch đóng, đã mở trang thông số máy rồi đóng | 0,108% | 1,9 | 20,3 MB | 60 giây |
| Bản 0.2.1 đã chạy khoảng nửa giờ, để so | 0,110% | 2,0 | 38,1 MB | 60 giây |
| Trang thông số máy đang mở | 1,3% | 5,7 | 26 MB | một lượt ngắn |

Ba dòng giữa được đo cùng lúc.

| Trạng thái của LiteNotch 0.4.0 | CPU, phần trăm một lõi | Số lần đánh thức mỗi giây | Bộ nhớ | Thời gian đo |
|---|---|---|---|---|
| Bản đã cài, notch đóng, vừa khởi động | 0,111% | 2,0 | 17,4 MB | 60 giây |
| Bản thử của `weigh.sh` | 0,081% | 2,0 | 17,7 MB | 60 giây |
| Bản thử không có phiên AI, trước khi mở Settings | 0,087% | 2,0 | 15,0 MB | 1 giây |
| Cùng bản đó, Settings đang mở | 0,080% | 2,0 | 35,4 MB | 1 giây |
| Cùng bản đó, đã đóng Settings | 0,055% | 2,0 | 31,6 MB | 1 giây |

Mở rồi đóng Settings 12 lần liên tiếp thì bộ nhớ dừng ở 32,8 MB, nên phần tăng thêm là bộ đệm một lần của AppKit.

| Trạng thái của LiteNotch 0.4.1 | CPU, phần trăm một lõi | Số lần đánh thức mỗi giây | Bộ nhớ | Thời gian đo |
|---|---|---|---|---|
| Bản đã cài, notch đóng, vừa khởi động | 0,140% rồi 0,088% | 2,4 rồi 2,1 | 17,9 MB | hai lượt 60 giây |
| Bản thử của `weigh.sh` | 0,086% | 2,0 | 17,1 MB | 60 giây |
| Bản 0.4.0 sau 44 phút dùng thật, để so | chưa đo | chưa đo | 54 MB | một lần đọc |

| Trạng thái của LiteNotch 0.4.2 | CPU, phần trăm một lõi | Số lần đánh thức mỗi giây | Bộ nhớ | Thời gian đo |
|---|---|---|---|---|
| Bản đã cài, notch đóng, vừa khởi động | 0,093% | 2,1 | 17,4 MB | 60 giây |
| Bản thử của `weigh.sh` | 0,081% | 2,0 | 17,3 MB | 60 giây |
| Cùng bản đó, sau khi vẽ đủ sáu trang | chưa đo | chưa đo | 24,8 MB | một lần đọc |

| So với app khác, notch đóng, 60 giây | OneNotch 2.2.1 | Oyenza Studio 0.2.33 | LiteNotch 0.1.0 | LiteNotch 0.2.0 |
|---|---|---|---|---|
| CPU | 3,71% | 0,525% | 0,125% | 0,117% |
| Số lần đánh thức mỗi giây | 20,4 | 4,3 | 2,0 | 2,0 |
| Bộ nhớ (physical footprint) | 93,2 MB | 103,9 MB | 17,4 MB | 14,1 MB |
| Dung lượng app | 75 MB | chưa đo | 1,5 MB | 1,6 MB |

- Mỗi con số là một lượt đo. Phần CPU của LiteNotch chủ yếu đến từ hai việc. App hỏi clipboard mỗi 0,5 giây, và mỗi 4 giây hỏi macOS xem file phiên nào đã đổi. Việc thứ hai tăng theo số file và thư mục phiên. Đọc và phân tích phần mới ghi chỉ tốn khoảng 0,002% một lõi. Mỗi lượt quét mất 1 tới 3 ms.
- Các số thức mỗi giây tới bản 0.4.1 cộng hai bộ đếm của macOS, nên có thể đếm một lần hai lần. Từ bản 0.4.2 `usage.rs` chỉ lấy bộ đếm chung và in riêng phần đánh thức lúc máy nghỉ. Trên bản chạy yên hai cách lệch nhau 12 trên 3.014 lần.
- Bộ nhớ tăng khi app được dùng, vì các trang, cửa sổ Settings và bộ đệm đồ hoạ của macOS nạp dần. App đã cài lên 52 MB sau 15 phút và 54 MB sau 44 phút dùng thật, không tìm thấy rò rỉ. Một bản chạy yên còn tăng khoảng 1 MB trong 16 phút chưa rõ lý do. Chép một ảnh TIFF 33 MB làm bản thử tăng từ 18 lên 51 MB, và app có thể giữ phần đó tới lần chép sau.
- OneNotch và LiteNotch 0.1.0 được đo khi có 3 phiên Codex đang chạy. OneNotch chạy hoạt ảnh liên tục cho chỉ báo phiên AI, và phần lớn chênh lệch CPU đến từ đó.
- Oyenza Studio được đo cùng lúc với LiteNotch 0.2.0. Lúc đó nó đã chạy hơn một giờ và đã mở nhiều trang, nên phần bộ nhớ không so ngang được với một app vừa khởi động.

Đo app đang chạy bằng lệnh đầu. Lệnh thứ hai build một bản mới, chạy nó cạnh app thật trong hơn một phút, vẽ một lượt đủ sáu trang để đo bộ nhớ lần nữa, rồi so với trần trong `weight-budget.toml`. Vượt trần thì lệnh báo lỗi.

```sh
cargo run --release --example usage -- 60 $(pgrep -f 'LiteNotch.app/Contents/MacOS')
sh scripts/dev/weigh.sh
```

## Quyền macOS

| Quyền | Dùng cho | Hiện trạng trên máy này |
|---|---|---|
| Accessibility | Gửi phím ⌘V sau khi bấm thẻ | Chưa cấp. Bật Paste on click trong Settings › Clipboard để macOS hỏi, rồi bật LiteNotch ở System Settings › Privacy & Security › Accessibility. App ký ad-hoc nên sau mỗi lần build lại macOS có thể đòi cấp lại. |
| Paste from Other Apps | Đọc clipboard của app khác | macOS trả về mức "always allow" cho app, không cần làm gì. Nếu mức này bị đổi sang Ask hay Deny, app ngừng đọc và trang clipboard hiện hướng dẫn. |

Mọi phần còn lại chạy không cần quyền, gồm phím tắt ⌘⇧V, chỉ báo Caps Lock, âm lượng, tai nghe và độ sáng, thông số máy, kéo thả file, AirDrop và nhận biết app toàn màn hình.

## Đổi phím tắt và các giới hạn

Cửa sổ Settings đổi được mọi thứ trong bảng dưới, trừ `developer`. Muốn giá trị khác những gì cửa sổ đưa ra thì chạy `defaults write local.minhman.litenotch <khoá> -int <số>` rồi mở lại app.

| Khoá | Ý nghĩa | Mặc định |
|---|---|---|
| `hotkey.keyCode`, `hotkey.modifiers` | Phím tắt, gồm mã phím và tổng của Command 256, Shift 512, Option 2048, Control 4096 | 9 và 768 |
| `hover.milliseconds` | Thời gian con trỏ dừng trên notch trước khi panel mở, từ 50 tới 2000 | 220 |
| `history.maxItems` | Số mục clipboard tối đa | 500 |
| `history.retentionDays` | Số ngày giữ mục clipboard | 30 |
| `focus.minutes` | Độ dài một phiên tập trung, từ 5 tới 120 | 25 |
| `focus.shortBreak`, `focus.longBreak` | Độ dài nghỉ ngắn và nghỉ dài, từ 1 tới 60 phút | 5 và 15 |
| `focus.round` | Số phiên trước lần nghỉ dài, từ 2 tới 6 | 4 |
| `developer` | Cho phép ba lệnh `ctl` ghi file và gửi phím, xem mục sau | tắt |

Số mục nằm trong khoảng 20 tới 5000, số ngày trong khoảng 1 tới 3650. Đặt 0 thì app dùng mức cao nhất của khoảng đó.

Giảm giới hạn lịch sử không xoá gì ngay. App dọn các mục thừa sau mỗi 40 lần chép và lúc khởi động. Bấm dừng giữa lúc nghỉ dài, hoặc để hẹn giờ đứng yên quá 4 giờ, thì lần chạy sau bắt đầu vòng mới.

## Lệnh điều khiển

`/Applications/LiteNotch.app/Contents/MacOS/lite-notch ctl <lệnh>` gửi lệnh tới app đang chạy.

| Lệnh | Tác dụng |
|---|---|
| `toggle`, `open`, `peek`, `close` | Như phím tắt, mở có lấy bàn phím, mở không lấy bàn phím, đóng |
| `page clipboard\|shelf\|agents\|media\|focus\|system` | Mở panel ở trang đó |
| `shelf <đường dẫn>` | Thêm một file vào khay. Dùng đường dẫn tuyệt đối |
| `task <nội dung>` | Thêm một việc vào to do |
| `focus toggle\|stop\|skip` | Chạy hoặc tạm dừng hẹn giờ, dừng hẳn, sang pha kế |
| `pause`, `resume` | Tạm dừng và ghi tiếp clipboard |
| `reload` | Dựng lại các cửa sổ notch, như sau khi đổi màn hình |
| `rest` | Dừng các bộ hẹn giờ như khi khoá máy, tới khi panel được mở |
| `activate` | Làm như phím Return, tức dán hoặc chép thẻ đang chọn |
| `settings` | Mở cửa sổ Settings |
| `status <file>` | Ghi hiện trạng ra file. Dùng đường dẫn tuyệt đối |
| `snapshot <file.png> [trang]` | Vẽ panel ra ảnh PNG mà không hiện lên màn hình. Thay tên trang bằng `closed` để vẽ notch lúc đóng |
| `demo copy\|caps\|volume\|brightness\|headphones\|battery\|low\|done\|waiting\|break\|music` | Hiện thử một chỉ báo trong 4 giây |
| `quit` | Thoát app |

App nào trên máy cũng gửi được các lệnh này. Vì vậy `activate`, `status` và `snapshot` chỉ chạy ở bản thử mở với `LITENOTCH_DIR`, hoặc sau khi chạy `defaults write local.minhman.litenotch developer -bool true`.

Bản mở với `LITENOTCH_DIR` dùng cài đặt riêng ở file `settings.plist` trong thư mục đó, không đăng ký phím tắt, và chỉ nghe lệnh `ctl` được gọi với cùng thư mục. Nhiều bản thử chạy cùng lúc được. App thật không nhận các lệnh này.

## Dữ liệu

Mọi thứ nằm ở `~/Library/Application Support/LiteNotch/`. Dữ liệu không mã hoá và không rời khỏi máy. App không gọi mạng. Đặt biến môi trường `LITENOTCH_DIR` để chạy thử trên một thư mục riêng.

| Chỗ | Chứa gì |
|---|---|
| `history.sqlite` | Bảng `items` cho clipboard, `shelf` cho khay file, `tasks` cho to do. Khi xoá một mục, nội dung của nó cũng được ghi đè trong file |
| `images/`, `thumbs/` | Ảnh gốc và ảnh thu nhỏ của clipboard |
| `shelf/` | Bản sao của những file chỉ khay mới có, tức ảnh kéo thẳng từ app khác và file tạm mà macOS sắp xoá. Gỡ khỏi khay thì bản sao vào Thùng rác |
| `dragged/` | Bản sao của ảnh được kéo từ trang clipboard sang app khác. Sau 7 ngày app xoá những bản không ai sửa, bản đã sửa thì giữ lại |
| `damaged-<giờ>-…` | File SQLite hỏng cùng các thư mục ảnh và khay đi kèm, được để riêng khi app phải bắt đầu file mới |
| `lock` | Khoá để hai bản app không ghi chung một lịch sử |

Khay nhớ đường dẫn kèm một bookmark của macOS, nhờ đó tìm lại được file đã đổi tên hoặc chuyển chỗ. Trên ổ ExFAT và FAT32 bookmark không theo dấu được.

Khi không ghi được một lần chép, như lúc đĩa đầy, notch hiện "Not saved". Khi app không khởi động được hoặc mã Rust của nó sập, lý do được ghi vào `~/Library/Logs/LiteNotch.log`. Các kiểu sập khác, như ngoại lệ của AppKit, chỉ có trong báo cáo của macOS ở `~/Library/Logs/DiagnosticReports`.

Hạn mức AI đọc từ hai file đệm của OpenCodex là `~/.opencodex/codex-quota-cache.json` và `~/.opencodex/provider-account-quota-cache.json`. Không có OpenCodex, hoặc file đệm của nó cũ hơn số của Codex trên một giờ, thì app lấy trường `rate_limits` mà Codex ghi trong file phiên. App chỉ nhận bản định dạng 1 và ẩn cột hạn mức khi không đọc được. Nó không mở file đăng nhập nào.

## Cấu trúc mã

| File | Vai trò |
|---|---|
| `src/main.rs` | Điểm vào, lệnh `ctl`, khoá một bản chạy, ghi lý do sập |
| `src/app.rs` | Trạng thái chung của app, khởi động, xử lý lệnh `ctl` |
| `src/notch.rs` | Cửa sổ notch, gồm hình dạng, mở và đóng, thanh trên, nhận file kéo vào, chỉ báo lúc đóng |
| `src/card.rs` | Thông báo thả xuống dưới notch, gồm bố cục, nút bấm và việc nút làm |
| `src/clipboard.rs` | Theo dõi pasteboard, ghi mục mới, chép lại, gửi phím dán |
| `src/clip_page.rs` | Trang clipboard với chip lọc, dải thẻ, kéo thẻ ra, menu của thẻ |
| `src/shelf.rs` | Khay file gồm nhận file, theo dấu file, ảnh Quick Look, AirDrop, và trang của nó |
| `src/focus.rs` | Luật hẹn giờ, chỉ báo đếm ngược, trang hẹn giờ và to do |
| `src/agents.rs` | Quét phiên AI và hạn mức theo chu kỳ, trang phiên AI |
| `src/media.rs` | Trạng thái nhạc và trang nhạc |
| `src/presence.rs` | Biết khi máy khoá, màn hình tắt, đổi người dùng, tiết kiệm pin, và app toàn màn hình |
| `src/desk.rs` | Lối gọi chung tới con trỏ, bàn phím, clipboard và app phía trước. Lệnh `check` thay chúng bằng bản giả ở đây |
| `src/system.rs`, `src/stats.rs` | Trang thông số máy và chu kỳ đọc của nó, các hàm đọc số từ macOS |
| `src/sound.rs`, `src/brightness.rs` | Chỉ báo âm lượng, tai nghe và loa, độ sáng |
| `src/activity.rs`, `src/power.rs` | Chỉ báo trên notch đóng và thứ tự ưu tiên của chúng, Caps Lock, pin |
| `src/store.rs` | Lưu trữ SQLite cho clipboard, khay file và to do |
| `src/classify.rs` | Hàm thuần để nhận dạng link và màu, phân tích câu tìm, tạo chuỗi hiển thị |
| `src/hotkey.rs`, `src/status.rs`, `src/menu.rs`, `src/settings.rs` | Phím tắt, biểu tượng thanh menu, menu, cài đặt |
| `src/settings_window.rs` | Cửa sổ Settings. Mỗi mục là một dòng trong bảng ở đầu file |
| `src/sample.rs` | Dữ liệu mẫu và lệnh `render`, chỉ có khi build với `--features dev` |
| `src/check.rs` | Lệnh `check`, đi qua các việc người dùng làm với panel và cửa sổ Settings. Cũng chỉ có với `--features dev` |
| `src/objc.rs`, `src/draw.rs`, `src/images.rs` | Ba lớp Objective-C của app, hàm vẽ, ảnh thu nhỏ và biểu tượng |
| `crates/agent-sessions` | Đọc phiên Codex (`~/.codex/sessions`) và Claude Code (`~/.claude/projects`), chỉ đọc phần đuôi mới ghi. `limits.rs` đọc hạn mức và quyết định khi nào báo |
| `crates/now-playing`, `crates/now-playing-helper` | Hỏi bài đang phát và gửi lệnh phát nhạc |

## Hành vi của macOS đã đo và quyết định thiết kế

- Từ macOS 15.4, MediaRemote chỉ trả thông tin bài hát cho tiến trình của Apple. Gọi thẳng từ app nhận về rỗng. `now-playing-helper` là một thư viện nhỏ được nạp vào `/usr/bin/perl` mỗi lần cần hỏi (khoảng 30 ms) rồi thoát. Lệnh phát, dừng, tới, lùi thì gọi thẳng từ app được.
- Codex giữ file phiên luôn mở trong lúc ghi, và FSEvents chỉ báo khi file được đóng. Vì vậy app đọc lại file phiên theo chu kỳ, 2 giây khi trang phiên AI đang mở, 4 giây khi chỉ có chỉ báo trên notch, 15 giây khi bật Low Power Mode, 60 giây khi chỉ còn bật báo hạn mức, và không đọc khi cả hai bị tắt.
- NSPasteboard không có thông báo thay đổi, nên app đọc bộ đếm thay đổi mỗi 0,5 giây. Khi tạm dừng ghi thì bộ hẹn giờ này dừng hẳn.
- Giữ một file kéo yên trên cửa sổ khoảng 0,75 giây thì macOS cho cửa sổ đó nhận phím. Panel từ chối nhận phím trong lúc có file kéo qua, để bàn phím vẫn thuộc về app đang dùng.
- Con trỏ đẩy chạm mép trên cùng của màn hình bị tính là ngoài cửa sổ. Cửa sổ notch vì thế cao hơn mép màn hình 1 điểm.
- AppKit hỏi `needsPanelToBecomeKey` khi có cú bấm chuột, và mặc định trả lời theo `acceptsFirstResponder`. Các view tự vẽ trả lời không, nên chỉ ô chữ mới lấy bàn phím.
- Khi một panel đang giữ bàn phím rời màn hình, AppKit trao bàn phím cho cửa sổ từng giữ nó trước đó. Notch đang đóng vì thế từ chối nhận.
- Panel không viền chỉ nhả bàn phím khi rời màn hình. Panel đang giữ bàn phím vì thế đóng ngay, bỏ qua hoạt ảnh, để phím kế tiếp tới đúng app.
- `NSApplicationDidChangeScreenParametersNotification` cũng tới khi chỉ có dải sáng HDR của màn hình đổi. App so khung và vị trí cửa sổ, và chỉ dựng lại notch khi chúng lệch.
- macOS chỉ báo con trỏ rời đi nếu trước đó đã báo nó đi vào, và trong lúc kéo file thì không báo đi vào. Sau khi thả file, panel tự hỏi vị trí con trỏ mỗi giây tới khi có sự kiện chuột bình thường.
- `NSFilePromiseReceiver.fileNames` trả về nil trước khi nhận file, và gọi nó lúc đó làm app sập. Khay không hỏi tên trước.
- Đa số app lưu bằng cách đặt một file mới vào chỗ file cũ. Bookmark khi đó vẫn chỉ file cũ, và macOS báo nó lỗi thời. Khay tạo lại bookmark mỗi khi thấy vậy.
- OpenCodex xoá cửa sổ 5 giờ khỏi file đệm đúng lúc cửa sổ đó hết hạn. App tự nhớ giờ đặt lại để báo tài khoản dùng lại được.
- Phím ⌘A, ⌘C, ⌘V trong ô chữ đi qua menu chính, và menu chính không xử lý chúng khi app khác đang ở trước. Panel tự chuyển các phím này cho ô chữ.
- Làm ảnh thu nhỏ cho một ảnh chụp toàn màn hình (4112 × 2658) mất 82 ms trên luồng chính, ảnh TIFF cùng cỡ mất khoảng 0,3 giây. Việc này chỉ xảy ra một lần lúc chép nên được để nguyên.
- Core Audio báo mỗi lần âm lượng, danh sách thiết bị hoặc loa đang dùng thay đổi, nên app không phải hỏi lại theo chu kỳ. Khi nối tai nghe, danh sách có thể đổi vài lần liên tiếp, vì vậy app chờ 0,5 giây rồi mới so. Thiết bị Bluetooth không khai báo loại thì được coi là tai nghe, nên một loa Bluetooth như vậy sẽ hiện icon tai nghe.
- macOS không có hàm công khai để biết độ sáng thay đổi. App nạp framework riêng tư DisplayServices lúc chạy. Nếu một bản macOS sau này bỏ framework đó thì chỉ báo độ sáng im lặng, các phần khác không bị ảnh hưởng.
- Khi macOS tự chỉnh độ sáng theo ánh sáng phòng, app chỉ báo thay đổi từ 5% trở lên trong 0,3 giây, vì một lần bấm phím đổi 6,25%.
- Thanh âm lượng và độ sáng của macOS vẫn hiện song song. Apple không có cách công khai để ẩn nó. Các app khác thường chặn phím bằng quyền Accessibility hoặc can thiệp vào tiến trình của hệ thống, hai cách này chưa được thử ở đây.
- Trang thông số máy đọc lần đầu lúc mở trang, đọc lần hai sau 0,7 giây để có số so sánh, rồi đọc mỗi 2 giây. Việc đọc nằm ở luồng phụ. Lần đầu mất 47 ms, các lần sau 4 tới 15 ms. Đóng trang thì bộ hẹn giờ và mọi số đã đọc đều bị bỏ.
- Thông báo dưới notch có nút, nên lúc nó đang hiện thì rê chuột không mở panel. Con trỏ nằm trên thông báo thì giữ nó lại, lâu nhất 30 giây. App hỏi vị trí con trỏ mỗi giây trong lúc đó, vì macOS không phải lúc nào cũng báo con trỏ đã rời một cửa sổ vừa đổi cỡ.
- Khi một app đang toàn màn hình trên màn hình có notch thật, thông báo thu về nhãn ngắn hai bên notch để không đè lên video hay slide. App chỉ xem danh sách cửa sổ vào lúc có thông báo.
- Rê chuột chỉ đổi trang khi có tin mới hoặc phiên AI đang chờ. Hẹn giờ đang chạy thì rê chuột vẫn mở trang xem lần trước, còn bấm mới mở trang hẹn giờ.
- App chạy nền vẫn đưa được app khác ra trước bằng `activateWithOptions`. Đã thử từ bản đóng gói, với một app thứ ba đang đứng trước.
- ⌘W cần một menu chính. App chỉ đặt menu đó trong lúc cửa sổ Settings mở.
- App thường chỉ đọc được mức dùng của các tiến trình cùng người dùng. Danh sách trên trang thông số vì vậy tên là "Your apps" và không có tiến trình hệ thống như WindowServer. Số CPU ở vòng tròn thì tính cả máy.

## Học từ Oyenza Studio

Ngày 25/12/2026 toàn bộ repo [oyenza-studio](https://github.com/lucacadalora/oyenza-studio) ở commit `f923df3` được quét để chọn chức năng cho bản 0.2.0. Giấy phép MIT của nó nằm ở [THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md).

| Đã lấy ý và viết lại | Khác gì ở LiteNotch |
|---|---|
| Khay file | Thêm AirDrop, ảnh Quick Look, nhận file từ app chưa có sẵn file trên đĩa, chọn nhiều file, theo dấu file đổi tên |
| Hẹn giờ tập trung | Tính theo giờ thực nên vẫn đúng sau khi máy ngủ, chạy tiếp sau khi mở lại app, chỉ thức mỗi phút một lần khi notch đóng, riêng phút cuối thì mỗi giây |
| To do | Chung trang với hẹn giờ, dùng ô chữ của macOS nên gõ được tiếng Việt |
| Hạn mức AI | Đọc số có sẵn trên máy, không cần token và không gọi mạng |
| Ẩn khi có app toàn màn hình | Xét riêng từng màn hình, bất kể app nào đang ở trước |
| Nghỉ khi khoá máy hoặc tắt màn hình | Áp dụng cho mọi bộ hẹn giờ lặp lại |
| Thông báo hai dòng có nút, bấm vào thì mở đúng trang | Chỉ dùng cho phiên AI, hạn mức và hẹn giờ. Âm lượng, pin và các tin ngắn vẫn ở hai bên notch |
| Tên nút khi rê chuột, nút ghim | Khi ghim, dán và chép vẫn trả bàn phím về app đang dùng |
| Cửa sổ cài đặt | Nút và danh sách là của macOS, có nhãn cho VoiceOver. Oyenza tự vẽ các nút này |
| Xuất ảnh mọi trang bằng dữ liệu mẫu, trần mức dùng, ghi chú phiên bản | Lệnh xuất ảnh nằm sau một tuỳ chọn build để app cài đặt không nặng thêm |
| Chờ 0,22 giây trước khi mở panel | Đếm lại từ đầu nếu con trỏ còn di chuyển quá 4 điểm |
| Thông số máy | Chỉ đọc khi trang đang mở, thêm GPU, tốc độ mạng và danh sách app, gộp tiến trình phụ vào app của nó |
| Chỉ báo âm lượng, tai nghe | Thêm chỉ báo khi đổi loa và khi đổi độ sáng |

| Không lấy | Lý do |
|---|---|
| Lời bài hát | Phải gửi tên bài tới lrclib.net, trong khi LiteNotch không gọi mạng |
| Lịch | Oyenza lấy lịch từ máy chủ riêng. Làm bằng EventKit thì phải xin quyền Calendar, và app ký ad-hoc có thể bị hỏi lại sau mỗi lần build |
| Sóng nhạc, chủ đề, mèo Oyen | Vẽ liên tục khi notch đóng |
| Hạn mức qua token | Phải đọc file đăng nhập và gọi mạng |
| Gửi file từ điện thoại, ghi âm họp, tải video | Cần máy chủ trong mạng nội bộ, quyền micro hoặc công cụ ngoài |

## Đóng gói và icon

| File | Vai trò |
|---|---|
| `scripts/install.sh` | Build, đóng gói vào `/Applications` rồi mở app |
| `scripts/bundle.sh [đường dẫn]` | Build và đóng gói, mặc định ra `dist/LiteNotch.app`. Số phiên bản lấy từ `Cargo.toml` |
| `scripts/dev/icon.swift` | Vẽ icon app, ghi ra `packaging/AppIcon.icns` và `docs/icon.png` |
| `scripts/dev/screens.sh <thư mục> [thư mục cũ]` | Xuất ảnh mọi trang, thông báo và trang Settings. Có thư mục cũ thì in tên những ảnh đã đổi. `--docs` làm mới ảnh trong `docs/` |
| `scripts/dev/weigh.sh` | Đo một bản build mới và so với `weight-budget.toml` |
| `scripts/dev/dragtest.swift` | Kéo file vào và ra khỏi notch bằng con trỏ thật để thử khay file |
| `src/status.rs`, hàm `menu_bar_icon` | Vẽ biểu tượng trên thanh menu |

Ảnh trong `docs/`, trừ icon, làm bằng `sh scripts/dev/screens.sh --docs`. Dữ liệu mẫu nằm ở `src/sample.rs`, và giờ trong ảnh được giữ cố định nên hai lần chạy cùng một mã cho ra file giống hệt nhau.

## Kiểm tra trước khi báo xong

```sh
cargo test --workspace                      # 113 test
cargo run --features dev -- check           # 69 bước, khoảng 45 giây
cargo clippy --workspace --all-targets --all-features
cargo fmt --all --check
sh scripts/dev/weigh.sh
```

`check` chạy mã thật của app với con trỏ, bàn phím, clipboard và app phía trước giả, và không hiện cửa sổ nào. Vì vậy nó chạy được khi máy đang có người dùng, còn cách macOS thật sự trao bàn phím thì nó chỉ mô phỏng.

Thư mục build nằm ngoài workspace, ở `~/Library/Caches/lite-notch/target`, để bộ đánh chỉ mục codebase-memory không quét file build. Đường dẫn trong `.cargo/config.toml` là đường dẫn tương đối và chỉ đúng khi repo nằm trong `minhman-workspace/personal`. Hai script trong `scripts/` tự đặt `CARGO_TARGET_DIR` nên chạy được ở mọi chỗ. Khi gọi `cargo` trực tiếp trong một bản clone khác thì chạy `export CARGO_TARGET_DIR=target` trước.

## Đã kiểm và chưa kiểm

Các dòng đầu được kiểm trên bản 0.1.0, các dòng từ khay file trở đi trên bản 0.2.0, ba dòng từ bàn phím trở đi trên bản 0.2.1, ba dòng từ âm lượng trở đi trên bản 0.3.0, bốn dòng tiếp theo trên bản 0.4.0, dòng kế cuối trên bản 0.4.1, dòng cuối trên bản 0.4.2, cùng ngày 25/12/2026.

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
| Bàn phím | Chạy mã của app trong một khung không hiện cửa sổ, theo 9 kịch bản mà bản 0.2.0 làm sai. Bấm tab và bấm ô tìm thử thêm trên cửa sổ thật | Bấm tab không lấy bàn phím, bấm ô tìm thì có. Esc và Return trả nó lại ngay. Notch đang đóng ở màn hình kia không nhận. Panel còn nguyên khi chỉ độ sáng đổi |
| Giữ ảnh khi SQLite hỏng, bản sao ảnh kéo ra, xoá hẳn nội dung, luật báo hạn mức, vòng hẹn giờ, theo dấu file đã lưu lại | Test tự động | Đúng |
| Mức nghỉ so với bản 0.2.0 | Hai bản chạy cùng lúc trong khung không hiện cửa sổ, đo 60 giây | Đều 2,0 lần thức mỗi giây, CPU 0,048% và 0,050% |
| Chỉ báo âm lượng, độ sáng, Caps Lock | Đổi thật trên máy rồi trả về mức cũ, đọc `ctl status` của bản thử | Hiện đúng phần trăm, Caps Lock hiện ON rồi OFF |
| Trang thông số máy | Test tự động đọc máy thật, và ảnh chụp trang | Có đủ số. Một chương trình thử chiếm trọn một nhân hiện đúng tên và mức dùng |
| Trang thông số máy dừng khi đóng | Bản đã mở rồi đóng trang và bản chưa mở, đo cùng lúc 60 giây | CPU đều 0,108%, 1,9 và 2,0 lần thức mỗi giây |
| Thông báo dưới notch, mở đúng trang, tên nút, ghim | `lite-notch check` | Đúng cả |
| Cửa sổ Settings, đổi phím tắt, ⌘W | `lite-notch check` | Đúng cả |
| Bàn phím khi panel đã ghim | Cửa sổ thật nhận bàn phím rồi trả lại | Panel ở lại, bàn phím về app đang dùng, ⌘⇧V lấy lại được |
| Nút Open của thông báo AI | Bản đóng gói gọi trong lúc Calculator đứng trước | Codex ra trước |
| Tám lỗi sửa ở bản 0.4.1 | Bảy lỗi được tái hiện bằng `check`, một test tự động và hai bản thử chạy song song, rồi chạy lại sau khi sửa. Điểm thứ tám là chính lệnh `check` | Trước khi sửa 10 bước hỏng, sau khi sửa không còn |
| Các lỗi nhỏ sửa ở bản 0.4.2 | Ba test tự động và bảy bước mới của `check`, chạy trước và sau khi sửa | Trước khi sửa đều hỏng, sau khi sửa đều qua |

Chưa kiểm được.

- App dùng gần nhất trở lại phía trước sau khi đóng Settings, Clear History và AirDrop trên cửa sổ thật ở bản 0.4.1. Việc ghi nhớ app đó đã thử trên bản đóng gói trong lúc người dùng chuyển app, còn việc trả lại mới chạy trong `check` cho Settings.
- Thông báo từ một phiên AI thật đang chờ trả lời. Luật chọn tin có test tự động, còn hình và nút được thử bằng dữ liệu mẫu.
- Thông báo thu về nhãn ngắn khi có app toàn màn hình trên màn hình MacBook. Phần thu lại đã thử, còn việc nhận ra app toàn màn hình ở màn hình có notch thật thì chưa.
- Settings bằng VoiceOver, và công tắc Launch at login trên bản đã cài.

- Tai nghe và loa thật được nối, ngắt hay đổi. Luật chọn thông báo có test tự động. Lúc làm máy đang phát tiếng nên không đổi loa để thử.
- Độ sáng khi macOS tự chỉnh theo ánh sáng phòng. Máy này đang tắt tính năng đó. Cũng chưa biết chỉ báo có hiện khi màn hình tự mờ lúc để yên hay không.
- Độ sáng của màn hình ngoài. Màn hình HDMI đang cắm không cho macOS đổi độ sáng nên app bỏ qua nó.
- Dán vào một app thật. Bản đóng gói chưa có quyền Accessibility.
- Tắt màn hình, chuyển người dùng và bật Low Power Mode thật. Khoá máy thật thì đã đo ở bản 0.4.0, app nghỉ với 0,002% một lõi và 0,3 lần thức mỗi giây.
- Trả bàn phím khi nhấn Esc, và giữa hai màn hình, trên cửa sổ thật. Khung thử chỉ mô phỏng cách AppKit chọn cửa sổ nhận phím.
- Hai app chia đôi một màn hình ngoài ở chế độ toàn màn hình, và cửa sổ phóng to khi thanh menu tự ẩn. Theo mã hiện tại, notch có thể vẫn hiện ở trường hợp đầu và ẩn nhầm ở trường hợp sau.
- Kéo ảnh từ Safari, Photos, Mail và ảnh chụp màn hình nổi ở góc. Mới thử bằng một app mẫu phát ra cùng kiểu dữ liệu.
- Gửi AirDrop tới một máy khác.
- Báo hạn mức chạm 80%, dùng hết và được đặt lại. Luật báo có test tự động, chưa gặp lần nào ngoài đời.
- Hạn mức đọc từ file phiên Codex. Trên máy này Codex đi qua OpenCodex nên trường đó rỗng. Bộ đọc được thử bằng một dòng log thật của ngày 07/11/2026.
- Một app thật huỷ giữa chừng khi giao file đã kéo vào khay. `check` chỉ thử phần app xử lý sau khi nhận lỗi.
- Tiếng chuông hết giờ. Trong lúc thử chuông được tắt.
- File trong khay nằm trên ổ mạng bị ngắt. Việc tìm file đã chuyển sang luồng phụ, còn icon của file thì vẫn lấy trên luồng chính.
- Cắm và rút sạc thật, pin yếu thật. Sau một lần rút sạc, dòng `battery` của `ctl status` phải ghi số lần báo lớn hơn 0.
- Nhạc từ Spotify, Apple Music, YouTube thật. Bản 0.2.0 yêu cầu macOS giao thông báo của Spotify và Apple Music ngay, vì macOS giữ lại thông báo loại này cho app không ở phía trước.
- Phiên Claude Code đang chạy và trạng thái chờ duyệt quyền.
- Bấm một dòng ở trang phiên AI. Hàm đưa app ra trước mà nó gọi thì đã kiểm.
- Mục Delete của clipboard và Clear History.
- Sao chép ảnh từ Safari. App coi "ảnh kèm một địa chỉ" là ảnh, đây là suy đoán về cách Safari ghi clipboard.

## Chưa làm so với OneNotch

Copy Stack, nhiều board, xem trước link, tô màu code, sửa text, đồng bộ iCloud và iPhone, thay hẳn thanh âm lượng và độ sáng của macOS, lời bài hát, sóng nhạc, lịch, giữ máy thức, chụp và quay màn hình, chia cửa sổ, dịch, duyệt quyền cho agent ngay trên notch, Clipboard MCP.
