# SpotiIsland — Dynamic Island cho Spotify trên Windows

**SpotiIsland** là ứng dụng native Windows (C# / WPF `.NET 8`) tạo thanh **Dynamic Island** kiểu iPhone nổi ở cạnh trên màn hình, kết nối trực tiếp với **Spotify Desktop** thông qua **Spicetify Bridge** và đồng bộ sóng âm + giọng hát thời gian thực qua **WASAPI Loopback FFT**.

## Tính năng nổi bật

- **Thanh thu gọn tối giản với dải light bar 16 băng tần**: Khi thu gọn ở cạnh trên màn hình, thanh Dynamic Island không hiện chữ hay lyrics gây rối mắt — chỉ hiển thị ảnh bìa bo tròn và **dải light bar 16 băng tần** nhảy theo đúng dải tần âm thanh phát ra (bắt trực tiếp qua Windows WASAPI FFT).
- **Nhấn 1 lần để mở rộng & khung tự co giãn vừa khít**: Hiệu ứng kính mờ (**Frosted Adaptive Glass**) hòa sắc nhẹ với nền phía sau và **tự nới rộng đủ khoảng trống khi bật Dịch** để thanh tua, cụm nút điều khiển và thanh âm lượng luôn hiển thị đầy đủ:
  - **Khung lời 3 dòng căn giữa & quét chữ theo giọng hát thời gian thực**: Luôn giữ **1 câu đã qua ở trên, câu đang hát ở giữa và 1 câu sắp tới ở dưới**. Bộ phân tích giọng hát tự xây dựng (`VocalActivityDetector` + `VocalKaraokeTracker`) tách dải formant giọng hát ở kênh giữa khỏi bass và nhạc nền stereo, đồng thời bắt điểm nhấn âm tiết theo thời gian thực để **vệt sáng trắng quét ngang qua từng chữ** đúng nhịp ca sĩ đang cất giọng (và tận dụng trực tiếp mốc âm tiết `SYLLABLE_SYNCED` khi Spotify cung cấp). Giữ chuột kéo hoặc cuộn để xem trước/sau; **bấm trực tiếp vào bất kỳ câu lời nào** để tua tới đúng câu đó.
  - **Dịch lời bài hát theo thời gian thực**: Bấm nút **Dịch** (`A/文`) bên trái hàng điều khiển để bật/tắt bản dịch tiếng Việt hiển thị ngay dưới từng câu lời gốc, khung tự mở rộng thêm không gian và quét chữ đồng bộ theo giọng hát chính.
  - **Thanh tua đoạn nhạc & Cụm điều khiển chuẩn Spotify**: Kéo hoặc bấm thẳng lên thanh tiến trình; gồm nút **Dịch**, nút **Trộn bài** uốn lượn chữ S mềm mại kiểu Spotify, Bài trước, Phát/Tạm dừng, Bài tiếp và **Lặp lại** (có chấm xanh lá Spotify bên dưới khi kích hoạt).
  - **Thanh trượt âm lượng hiển thị trực tiếp ngay giao diện mặc định**: Nằm sẵn ở hàng dưới cùng với **dấu `−` bên trái, thanh trượt có nút loa chạy ở giữa và dấu `+` bên phải** — kéo/bấm ngay trên thanh không cần thêm thao tác mở, bấm/giữ `−` hoặc `+` để giảm/tăng từng nấc, bấm trực tiếp vào nút loa để tắt/bật tiếng, hoặc cuộn chuột để chỉnh `±5%`.
- **Double-click chuyển cảnh vào Spotify & tự ẩn thông minh**: Nhấp đúp lên Dynamic Island để phóng mượt chuyển cảnh thẳng vào app Spotify; khi Spotify đang hiện rõ trên màn hình, Dynamic Island tự ẩn gọn.
- **Tự ẩn thông minh khi mở ứng dụng toàn màn hình**: Khi chơi game, xem phim hoặc mở trình duyệt F11 toàn màn hình, Dynamic Island tự giấu gọn lên trên; chỉ cần **di chuột lên mép trên cùng ở vị trí giữa** là thanh Island tự trồi xuống.

---

## Cấu trúc dự án

```text
SpotiIsland/
├── .github/workflows/
│   └── build-windows.yml         # CI build, test & tự động phát hành GitHub Release khi push tag v*
├── scripts/
│   ├── build-windows.ps1         # Đóng gói SpotiIsland.exe self-contained (win-x64)
│   ├── install-spicetify-bridge.ps1
│   └── uninstall-spicetify-bridge.ps1
├── spicetify-extension/
│   └── spoti-island-bridge.js    # WebSocket bridge kết nối Spotify Desktop <-> SpotiIsland
├── src/
│   ├── SpotiIsland.Core/         # FFT 16 băng tần, tách giọng hát, đồng bộ & dịch lời, WebSocket server
│   └── SpotiIsland.App/          # Giao diện WPF Dynamic Island, Win32 interop, WASAPI loopback
└── tests/
    ├── SpotiIsland.Core.Tests/   # xUnit unit tests (.NET 8)
    └── extension/                # Node.js test runner cho Spicetify Bridge
```

---

## Yêu cầu

1. Windows 10 (2004+) hoặc Windows 11 (64-bit).
2. **Spotify bản cài từ trang chủ** ([spotify.com/download](https://www.spotify.com/download) — bản Microsoft Store không hỗ trợ Spicetify ổn định).
3. **Spicetify CLI** đã cài đặt.
4. Nếu build từ mã nguồn: **.NET 8 SDK** (`winget install Microsoft.DotNet.SDK.8`).

---

## Hướng dẫn cài đặt & sử dụng

> **Nếu bạn đang chạy bản `SpotiIsland.exe` cũ**, hãy bấm **Chuột phải vào biểu tượng SpotiIsland ở khay hệ thống (góc dưới phải) → Thoát** trước khi build lại bản mới.

### Cách 1: Tải sẵn 1 file `SpotiIsland.exe` từ GitHub Releases (Khuyên dùng)
1. Tải trực tiếp file chạy độc lập mới nhất tại: [**SpotiIsland.exe (Releases Latest)**](https://github.com/NHLeven/SPOTIISLAND/releases/latest/download/SpotiIsland.exe) (hoặc vào mục [**Releases**](https://github.com/NHLeven/SPOTIISLAND/releases) để tải kèm `SpotiIsland-win-x64.zip` và `SHA256SUMS.txt`).
2. Chạy thẳng `SpotiIsland.exe` (không cần cài sẵn `.NET` hay giải nén).
   - *Lưu ý Windows SmartScreen:* Vì `.exe` mã nguồn mở chưa ký chứng chỉ trả phí, lần đầu mở Windows có thể hiện cảnh báo xanh; bấm **More info → Run anyway** (bạn có thể đối chiếu mã SHA-256 trong `SHA256SUMS.txt`).
3. **Kết nối Spotify Desktop (lần đầu hoặc sau khi Spotify tự cập nhật):**
   - Nhấn **Chuột phải** vào Dynamic Island (hoặc biểu tượng ở khay hệ thống góc dưới phải) → **Cài / Sửa kết nối Spotify (Spicetify)**.
   - Bridge `spoti-island-bridge.js` đã được **nhúng sẵn bên trong `SpotiIsland.exe`** nên app tự cài và kích hoạt cho Spotify (nếu máy chưa có Spicetify CLI, app sẽ gợi ý mở PowerShell cài nhanh giúp bạn).

### Cách 2: Build từ mã nguồn
```powershell
# Bước 1: Cài hoặc cập nhật Spicetify Bridge (nếu lần đầu Spicetify báo chưa backup, chạy thêm: spicetify backup apply)
powershell -ExecutionPolicy Bypass -File .\scripts\install-spicetify-bridge.ps1

# Bước 2: Build self-contained & Chạy ứng dụng
powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1
.\dist\SpotiIsland-win-x64\SpotiIsland.exe
```

---

## GitHub Actions & Tự động phát hành Release

Workflow [`.github/workflows/build-windows.yml`](.github/workflows/build-windows.yml) tự động:
- Build & chạy toàn bộ unit test `.NET 8` + `Node.js` khi push/PR vào `main`/`master`.
- Đóng gói `SpotiIsland.exe` (1 file độc lập đã nén), `SpotiIsland-win-x64.zip` và `SHA256SUMS.txt` thành build artifact.
- **Tự động tạo GitHub Release** đính kèm trực tiếp `SpotiIsland.exe`, `SpotiIsland-win-x64.zip` và `SHA256SUMS.txt` khi bạn đẩy tag phiên bản dạng `v*`:
  ```powershell
  git tag v1.0.0
  git push origin v1.0.0
  ```
- Hoặc tạo Release trực tiếp trên web GitHub: vào tab **Actions** → **Build & Release SpotiIsland (Windows)** → **Run workflow** → nhập tag (ví dụ `v1.0.0`).

---

## Bảng thao tác nhanh

| Thao tác | Kết quả |
| --- | --- |
| **Nhấn 1 lần** vào thanh Island | Mở rộng xem lời 3 dòng, cụm điều khiển & thanh âm lượng trực tiếp |
| **Double-click** vào thanh Island / phần đầu thẻ | Chuyển cảnh mở Spotify lên trước (Dynamic Island tự ẩn khi Spotify hiển thị) |
| **Nhấn nút Dịch (文A)** bên trái hàng điều khiển | Tự mở rộng khung thêm không gian & bật/tắt dịch lời tiếng Việt đồng bộ giọng hát |
| **Giữ & kéo** trong khung lời (hoặc cuộn chuột) | Xem trước/sau các câu hát |
| **Nhấn vào 1 câu lời** | Tua bài hát tới đúng câu đó |
| **Kéo / bấm trên thanh trượt âm lượng (`−` · loa · `+`)** | Chỉnh trực tiếp âm lượng Spotify ngay giao diện mở rộng; bấm nút loa để tắt/bật tiếng |
| **Rê chuột lên mép trên màn hình** (khi đang full screen) | Hiện lại Dynamic Island đang ẩn |
| **Chuột phải** vào Island hoặc khay hệ thống | Cài / Sửa kết nối Spotify (Spicetify), bật/tắt dịch lời tiếng Việt, tự ẩn khi mở Spotify / fullscreen, khởi động cùng Windows, thoát |

---

## Giấy phép

Phát hành theo giấy phép [MIT](LICENSE).
