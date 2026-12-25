# Các phiên bản

Mỗi phiên bản ghi những gì người dùng thấy khác đi, và chi phí lúc để yên nếu nó đổi.

## 0.4.2, 25/12/2026

Bản này sửa các lỗi nhỏ còn lại sau lượt soát mã.

- Panel đã ghim vẫn mở sau khi khoá máy hoặc tắt màn hình. Trong lúc đó nó không đọc gì.
- Chữ "Copied" trên thẻ tự hết sau 2,5 giây. Trước đây nó ở lại tới khi panel đóng.
- Đổi độ dài phiên tập trung trên panel thì Settings đang mở hiện đúng số mới, và chọn số nào thì lưu đúng số đó.
- Tạm dừng một phiên rồi rút ngắn độ dài thì thời gian còn lại hiện đúng ngay, không đợi tới lúc bấm Resume.
- Khi app khác không giao được file đã kéo vào khay, notch hiện "Not saved" và khay không để lại thư mục rỗng.
- Một file đã xoá không còn làm các file cùng loại hiện icon giấy trắng.
- App ít hỏi các thư mục phiên Codex cũ hơn, nên CPU lúc để yên không tăng dần theo số ngày dùng Codex. Đổi lại, một phiên cũ được mở lại có thể hiện trễ tới một phút.
- Cần Rust 1.89 trở lên để build. Bản Rust cũ hơn nhận thông báo rõ ràng.

## 0.4.1, 25/12/2026

Bản này chỉ sửa lỗi.

- Nhấn Return dán đúng thẻ đang chọn, kể cả khi có mục mới tới giữa chừng. Dải thẻ cũng không còn nhảy về đầu khi có mục mới, khi ghim hay xoá thẻ.
- Panel tự đóng lại theo con trỏ sau khi bỏ ghim.
- Thông báo quan trọng luôn hiện ít nhất 3 giây sau khi panel đóng. Panel ghim ở một màn hình không còn làm thông báo treo ở màn hình kia.
- **Open Clipboard** trong menu luôn mở trang clipboard. Trước đây nó đóng panel nếu panel đang mở.
- Đóng Settings, Clear History hay AirDrop thì app dùng gần nhất trở lại phía trước. Nếu bạn đã chuyển sang app khác thì app đó giữ nguyên chỗ.
- Phiên Codex đang chờ trả lời không còn bị báo là đã xong khi nó ghi một lượng lớn dữ liệu, như ảnh chụp màn hình, ngay sau câu hỏi.
- Mỗi bản thử có cài đặt và lệnh điều khiển riêng theo thư mục của nó.

## 0.4.0, 25/12/2026

- Thông báo về phiên AI, hạn mức và hẹn giờ thả xuống dưới notch, có tên dự án và nút bấm như **Open**, **Start**, **Skip Break**. Tắt được trong Settings › Notices.
- Bấm vào thông báo thì mở đúng trang liên quan. Trước đây luôn mở trang xem lần trước.
- Rê chuột lên một nút trên thanh đầu panel thì hiện tên nút.
- Nút ghim giữ panel mở. Khi đã ghim, dán hay chép một thẻ không làm panel đóng.
- Cửa sổ Settings thay cho các công tắc trong menu. Có thêm phần đổi phím tắt, thời gian chờ mở panel, giới hạn lịch sử, độ dài các phiên tập trung và nghỉ.
- Bản thử có cài đặt và lệnh điều khiển riêng, không còn dùng chung với app thật.

## 0.3.0, 25/12/2026

- Chỉ báo âm lượng, độ sáng, tai nghe vừa nối hoặc ngắt, và loa vừa đổi.
- Trang thông số máy. App chỉ đọc số khi trang đang mở.

## 0.2.1, 25/12/2026

- Bấm tab hay nút trên panel không còn lấy bàn phím. Esc và Return trả bàn phím lại ngay.
- Ảnh trong lịch sử không bị xoá khi file SQLite hỏng hoặc đọc dở.
- Thông báo hạn mức tới đúng lúc, và nhiều tin tới cùng lúc thì hiện lần lượt.
- Nội dung đã xoá khỏi lịch sử cũng bị ghi đè trong file.

## 0.2.0, 25/12/2026

- Khay file, hẹn giờ tập trung, to do, hạn mức AI.
- Tự ẩn khi có app toàn màn hình, nghỉ khi khoá máy hoặc tắt màn hình.

## 0.1.0, 25/12/2026

- Lịch sử clipboard, phiên AI, nhạc, chỉ báo Caps Lock, pin và vừa chép.
