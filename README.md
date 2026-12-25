<p align="center">
  <img src="docs/icon.png" width="128" alt="Icon LiteNotch">
</p>

<h1 align="center">LiteNotch</h1>

LiteNotch biến phần notch của MacBook thành chỗ xem lịch sử clipboard, giữ file tạm, theo dõi phiên AI, hẹn giờ tập trung, điều khiển nhạc và xem thông số máy. App viết bằng Rust, nặng 1,8 MB và gần như không dùng CPU khi để yên.

![Trang clipboard](docs/clipboard.png)

## Cài đặt

Mở Terminal và chạy lệnh sau.

```sh
git clone https://github.com/phamkhanhminhman97/LiteNotch.git && sh LiteNotch/scripts/install.sh
```

Script build app, chép vào thư mục Applications rồi mở lên. Lần build đầu mất khoảng 40 giây trên M1 Pro, chưa tính thời gian tải thư viện.

Máy cần có macOS 15.4 trở lên, Command Line Tools (`xcode-select --install`) và Rust 1.89 trở lên (`brew install rust`). Thiếu công cụ nào thì script dừng và in lệnh cài. App mới được chạy thử trên MacBook Pro M1 Pro với macOS 27.3.

**Bật dán khi bấm.** Bấm biểu tượng LiteNotch trên thanh menu, mở **Settings…** › **Clipboard**, bật **Paste on click**, rồi bật LiteNotch trong System Settings › Privacy & Security › Accessibility. Nếu bỏ qua bước này, chọn một thẻ chỉ chép nội dung và bạn tự nhấn ⌘V.

**Cập nhật.** Chạy lệnh sau trong thư mục LiteNotch.

```sh
git pull && sh scripts/install.sh
```

Sau khi cập nhật, macOS có thể đòi cấp lại quyền Accessibility. Khi đó hãy xoá LiteNotch khỏi danh sách và thêm lại.

Thay đổi của từng phiên bản nằm ở [CHANGELOG.md](CHANGELOG.md).

**Gỡ.** Tắt **Launch at login** trong Settings nếu đã bật, chọn **Quit LiteNotch** trong menu, rồi kéo LiteNotch từ Applications vào Thùng rác. Muốn xoá cả dữ liệu thì xoá thêm thư mục `~/Library/Application Support/LiteNotch`. File build nằm ở `~/Library/Caches/lite-notch`, khoảng 0,5 GB, xoá lúc nào cũng được.

## Cách dùng

| Việc | Cách làm |
|---|---|
| Mở panel | Dừng chuột trên notch, bấm vào notch, hoặc nhấn ⌘⇧V |
| Đổi trang | Sáu nút ở góc trái panel cho clipboard, khay file, phiên AI, nhạc, hẹn giờ và thông số máy. Rê chuột lên nút để xem tên |
| Giữ panel mở | Bấm nút ghim ở góc phải. Panel vẫn mở sau khi khoá máy. Bấm lại, nhấn Esc hoặc ⌘⇧V trong panel để thôi |
| Dán một mục | Bấm vào thẻ, hoặc chọn bằng phím mũi tên rồi nhấn Return |
| Tìm | Nhấn ⌘⇧V rồi gõ, có dấu hay không dấu đều được |
| Lọc | Bấm hàng nút phía trên, hoặc gõ `@link`, `@image`, `@chrome` |
| Giữ file tạm | Kéo file lên notch rồi thả |
| Lấy ra dùng | Kéo thẻ từ khay file hoặc từ trang clipboard sang app khác |
| Gửi file qua AirDrop | Bấm chọn thẻ trong khay file rồi bấm **AirDrop** |
| Ghim, xoá, mở, chép đường dẫn | Chuột phải vào thẻ |
| Cài đặt | Bấm nút ba chấm trên panel hoặc biểu tượng trên thanh menu, rồi chọn **Settings…** |
| Đóng panel | Đưa chuột ra ngoài nếu đã mở bằng chuột. Nhấn Esc nếu đã mở bằng ⌘⇧V hoặc đang gõ trong panel |

Nếu không thấy biểu tượng trên thanh menu, có thể thanh menu đã hết chỗ. Trên macOS 27 biểu tượng khi đó nằm trong nút «. Nút ba chấm trên panel mở cùng một menu.

## Chức năng

**Clipboard** lưu text, link, màu, ảnh và file, giữ cả định dạng. Mặc định app giữ 500 mục trong 30 ngày, mục đã ghim thì giữ mãi.

**Khay file** giữ tới 60 file hoặc thư mục và vẫn tìm ra file sau khi bạn đổi tên hay chuyển chỗ, trừ file trên ổ ExFAT và FAT32. Khay nhận cả ảnh kéo từ app không có sẵn file trên đĩa. Bấm nhầm **Clear** thì có **Undo**.

![Khay file](docs/shelf.png)

**Phiên AI** liệt kê các phiên Codex và Claude Code trong 24 giờ gần nhất, kèm việc đang làm. Nếu bạn dùng [OpenCodex](https://github.com/lidge-jun/opencodex), cột bên phải hiện hạn mức của từng tài khoản, và notch báo khi một hạn mức chạm 80%, dùng hết hoặc được đặt lại.

![Phiên AI và hạn mức](docs/agents.png)

**Hẹn giờ tập trung và to do** nằm chung một trang. Hẹn giờ chạy theo vòng 4 phiên, tự chuyển sang nghỉ ngắn hoặc nghỉ dài, và chạy tiếp sau khi mở lại app.

![Hẹn giờ và to do](docs/focus.png)

**Nhạc** hiện bài đang phát, ảnh bìa, tiến độ và các nút điều khiển.

**Thông số máy** gồm CPU, GPU, bộ nhớ, ổ đĩa, tốc độ mạng và năm app đang dùng nhiều nhất. Bấm **CPU** hoặc **Memory** ở đầu danh sách để đổi cách xếp. LiteNotch chỉ đọc các số này khi trang đang mở, và dừng khi bạn đóng trang.

![Thông số máy](docs/system.png)

**Thông báo dưới notch** hiện vài giây khi một phiên AI chờ bạn trả lời hoặc vừa xong, khi hết giờ tập trung, và khi hạn mức AI sắp hết. Bấm nút để mở app của phiên đó hoặc điều khiển hẹn giờ, bấm chỗ khác trên thông báo để mở trang liên quan. Khi có app toàn màn hình trên màn hình MacBook, thông báo thu về nhãn ngắn cạnh notch.

![Thông báo dưới notch](docs/notice.png)

**Chỉ báo hai bên notch** cho âm lượng, độ sáng, tai nghe vừa nối hoặc ngắt, loa vừa đổi, Caps Lock, sạc và pin, vừa chép, và bài hát mới. Thanh âm lượng và độ sáng của macOS vẫn hiện như cũ.

**Settings** có công tắc cho từng loại thông báo, phím tắt, giới hạn lịch sử clipboard, và độ dài các phiên tập trung.

![Cửa sổ Settings](docs/settings.png)

**Nhiều màn hình** đều có notch, kể cả màn hình không có notch thật. Notch vẽ thêm này tự ẩn khi có app toàn màn hình.

## Riêng tư

Dữ liệu chỉ nằm trên máy và app không gọi mạng. Dữ liệu không được mã hoá. App bỏ qua nội dung mà trình quản lý mật khẩu đánh dấu là riêng tư, và có nút tạm dừng ghi trên panel.

Khay file chỉ nhớ đường dẫn, file gốc vẫn ở chỗ cũ. Riêng ảnh hoặc file chưa có trên đĩa thì được lưu trong thư mục dữ liệu của app, và vào Thùng rác khi bạn gỡ chúng khỏi khay. Phần hạn mức chỉ đọc số phần trăm và giờ đặt lại mà OpenCodex hoặc Codex đã ghi sẵn.

## Mức dùng tài nguyên

Đo trong 60 giây lúc notch đóng, trên cùng một máy và trong cùng một ngày.

| | OneNotch 2.2.1 | Oyenza Studio 0.2.33 | LiteNotch 0.4.2 |
|---|---|---|---|
| CPU | 3,71% một lõi | 0,53% một lõi | 0,09% một lõi |
| Bộ nhớ | 93,2 MB | 103,9 MB | 17,4 MB khi vừa mở app, bản 0.4.0 lên 54 MB sau 44 phút dùng |

Đây là kết quả của một lượt đo cho mỗi app, và ba app không được đo cùng lúc với cùng khối lượng việc. Trang thông số máy tốn khoảng 1,3% một lõi trong lúc đang mở. Mở cửa sổ Settings lần đầu làm bộ nhớ tăng thêm khoảng 17 MB và app giữ phần đó tới khi mở lại. Khi khoá máy hoặc tắt màn hình, LiteNotch dừng mọi bộ hẹn giờ lặp lại.

Cách đo, cấu trúc mã, lệnh điều khiển và danh sách phần chưa kiểm nằm ở [docs/ky-thuat.md](docs/ky-thuat.md). LiteNotch học nhiều ý từ [Oyenza Studio](https://github.com/lucacadalora/oyenza-studio), xem [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
