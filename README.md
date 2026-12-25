<p align="center">
  <img src="docs/icon.png" width="128" alt="Icon LiteNotch">
</p>

<h1 align="center">LiteNotch</h1>

LiteNotch biến phần notch của MacBook thành chỗ xem lịch sử clipboard, phiên AI đang chạy và bài hát đang phát. App viết bằng Rust, nặng 1,5 MB và gần như không dùng CPU khi để yên.

![Trang clipboard của LiteNotch với dữ liệu mẫu](docs/panel.png)

## Cài đặt

Mở Terminal và chạy lệnh sau.

```sh
git clone https://github.com/phamkhanhminhman97/LiteNotch.git && sh LiteNotch/scripts/install.sh
```

Script build app, chép vào thư mục Applications rồi mở lên. Lần build đầu mất khoảng 40 giây trên M1 Pro, chưa tính thời gian tải thư viện.

Máy cần có macOS 15.4 trở lên, Command Line Tools (`xcode-select --install`) và Rust (`brew install rust`). Thiếu công cụ nào thì script dừng và in lệnh cài. App mới được chạy thử trên MacBook Pro M1 Pro với macOS 27.3.

**Bật dán khi bấm.** Bấm biểu tượng LiteNotch trên thanh menu, chọn **Paste on Click**, rồi bật LiteNotch trong System Settings › Privacy & Security › Accessibility. Nếu bỏ qua bước này, bấm vào thẻ chỉ chép nội dung và bạn tự nhấn ⌘V.

**Cập nhật.** Chạy lệnh sau trong thư mục LiteNotch.

```sh
git pull && sh scripts/install.sh
```

Sau khi cập nhật, macOS có thể đòi cấp lại quyền Accessibility. Khi đó hãy xoá LiteNotch khỏi danh sách và thêm lại.

**Gỡ.** Tắt **Launch at Login** nếu đã bật, chọn **Quit LiteNotch** trong menu, rồi kéo LiteNotch từ Applications vào Thùng rác. Muốn xoá cả lịch sử thì xoá thêm thư mục `~/Library/Application Support/LiteNotch`.

## Cách dùng

| Việc | Cách làm |
|---|---|
| Mở panel | Rê chuột lên notch, bấm vào notch, hoặc nhấn ⌘⇧V |
| Dán một mục | Bấm vào thẻ, hoặc chọn bằng phím mũi tên rồi nhấn Return |
| Tìm | Nhấn ⌘⇧V rồi gõ, có dấu hay không dấu đều được |
| Lọc | Bấm hàng nút phía trên, hoặc gõ `@link`, `@image`, `@chrome` |
| Ghim, xoá, mở link | Chuột phải vào thẻ |
| Xem phiên AI hoặc nhạc | Hai nút cạnh nút clipboard ở góc trái panel |
| Cài đặt | Nút ba chấm trên panel, hoặc biểu tượng trên thanh menu |
| Đóng panel | Đưa chuột ra ngoài hoặc nhấn Esc |

Nếu không thấy biểu tượng trên thanh menu, có thể thanh menu đã hết chỗ. Trên macOS 27 biểu tượng khi đó nằm trong nút «. Nút ba chấm trên panel mở cùng một menu.

## Chức năng

- **Clipboard** lưu text, link, màu, ảnh và file, giữ cả định dạng. Mặc định app giữ 500 mục trong 30 ngày, mục đã ghim thì giữ mãi.
- **Phiên AI** liệt kê các phiên Codex và Claude Code trong 24 giờ gần nhất, kèm việc đang làm.
- **Nhạc** hiện bài đang phát, ảnh bìa, tiến độ và các nút điều khiển.
- **Chỉ báo trên notch** cho Caps Lock, sạc và pin, vừa chép, phiên AI và bài hát mới. Tắt từng loại trong menu **Live Activities**.
- **Nhiều màn hình** đều có notch, kể cả màn hình không có notch thật.

## Riêng tư

Lịch sử chỉ nằm trên máy và app không gọi mạng. Dữ liệu không được mã hoá. App bỏ qua nội dung mà trình quản lý mật khẩu đánh dấu là riêng tư, và có nút tạm dừng ghi trên panel.

## Mức dùng tài nguyên

Đo trong 60 giây lúc notch đóng, trên cùng một máy.

| | OneNotch 2.2.1 | LiteNotch 0.1.0 |
|---|---|---|
| CPU | 3,71% một lõi | 0,125% một lõi |
| Bộ nhớ | 93,2 MB | 17,4 MB, khoảng 30 MB sau khi mở panel |

Đây là kết quả của một lượt đo. Cách đo, cấu trúc mã, lệnh điều khiển và danh sách phần chưa kiểm nằm ở [docs/ky-thuat.md](docs/ky-thuat.md).
