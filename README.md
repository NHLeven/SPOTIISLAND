# SpotiIsland — Dynamic Island cho Spotify trên Windows

**SpotiIsland** là ứng dụng native Windows viết hoàn toàn bằng **Rust (`SpotiIsland.exe`)** sử dụng **Win32 + Direct2D / DirectWrite** — siêu nhẹ, khởi động tức thì, đóng gói thành **1 file `.exe` duy nhất** không cần cài `.NET` hay runtime phụ thuộc. Ứng dụng tạo thanh **Dynamic Island** kiểu iPhone nổi ở cạnh trên màn hình, tự động đồng bộ hoàn toàn với **Spotify Desktop** và hiển thị sóng âm + quét lời theo giọng hát thời gian thực qua **WASAPI Loopback FFT**.

## Tính năng nổi bật

- **Native Rust siêu nhẹ (`SpotiIsland.exe`)**: Không còn phụ thuộc `.NET` hay WPF — khởi động tức thì, render mượt 60fps bằng **Direct2D / DirectWrite** trên cửa sổ trong suốt từng pixel (`UpdateLayeredWindow`), bấm xuyên vùng ngoài không cản thao tác.
- **Tự động đồng bộ hoàn toàn khi bật/tắt Spotify**:
  - Kết hợp đồng thời **Windows SMTC** + **WASAPI per-app volume** (nhận ngay bài hát, ảnh bìa, tiến trình, điều khiển phát nhạc & chỉnh âm lượng riêng của Spotify ngay khi Spotify mở mà không cần thao tác thủ công) và **Spicetify Bridge** (đồng bộ sâu lời bài hát chuẩn Spotify, trạng thái Yêu thích và tự kết nối lại siêu nhanh `<1 giây`).
  - **Tự sửa kết nối Spicetify ngầm**: Khi Spotify đang chạy nhưng Bridge chưa kết nối (ví dụ sau khi Spotify tự cập nhật), SpotiIsland tự triển khai lại `spoti-island-bridge.js` nhúng sẵn và tự kích hoạt ngầm trong nền mà không cần bấm thủ công.
- **Tự động tắt app khi Spotify tắt & tự động mở lại khi Spotify mở**:
  - Đi kèm chế độ theo dõi **`--watch`** nền siêu nhẹ (không cửa sổ, không dùng GPU, chỉ ~1–2 MB RAM): tự động mở giao diện Dynamic Island ngay khi bạn mở Spotify và tự động đóng giao diện gọn gàng sau vài giây khi Spotify tắt.
  - Có sẵn tùy chọn bật/tắt **`Tự bật/tắt theo Spotify`** trong menu chuột phải / khay hệ thống (khi bật **Khởi động cùng Windows**, ứng dụng tự đăng ký chế độ `--watch` để luôn chờ sẵn Spotify một cách êm ái) và nút **`Thoát hoàn toàn`** để dừng cả giao diện lẫn tiến trình theo dõi `--watch`.
- **Thanh thu gọn tối giản với dải light bar 16 băng tần**: Khi thu gọn ở cạnh trên màn hình, thanh Dynamic Island không hiện chữ hay lyrics gây rối mắt — chỉ hiển thị ảnh bìa bo tròn và **dải light bar 16 băng tần** nhảy theo đúng dải tần âm thanh phát ra (bắt trực tiếp qua Windows WASAPI FFT).
- **Nhấn 1 lần để mở rộng & khung tự co giãn vừa khít**: Hiệu ứng kính mờ (**Frosted Adaptive Glass**) hòa sắc nhẹ với nền phía sau và **tự nới rộng đủ khoảng trống khi bật Dịch** để thanh tua, cụm nút điều khiển và thanh âm lượng luôn hiển thị đầy đủ:
  - **Khung lời 3 dòng căn giữa & quét chữ theo giọng hát thời gian thực**: Luôn giữ **1 câu đã qua ở trên, câu đang hát ở giữa và 1 câu sắp tới ở dưới**. Bộ phân tích giọng hát tự xây dựng (`VocalActivityDetector` + `VocalKaraokeTracker`) tách dải formant giọng hát ở kênh giữa khỏi bass và nhạc nền stereo, đồng thời bắt điểm nhấn âm tiết theo thời gian thực để **vệt sáng trắng quét ngang qua từng chữ** đúng nhịp ca sĩ đang cất giọng (và tận dụng trực tiếp mốc âm tiết `SYLLABLE_SYNCED` khi Spotify cung cấp, có dự phòng lời từ LRCLIB). Giữ chuột kéo hoặc cuộn để xem trước/sau; **bấm trực tiếp vào bất kỳ câu lời nào** để tua tới đúng câu đó.
  - **Dịch lời bài hát theo thời gian thực**: Bấm nút **Dịch** (`A/文`) bên trái hàng điều khiển để bật/tắt bản dịch tiếng Việt hiển thị ngay dưới từng câu lời gốc, khung tự mở rộng thêm không gian và quét chữ đồng bộ theo giọng hát chính.
  - **Thanh tua đoạn nhạc & Cụm điều khiển chuẩn Spotify**: Kéo hoặc bấm thẳng lên thanh tiến trình; gồm nút **Dịch**, nút **Trộn bài** uốn lượn chữ S mềm mại kiểu Spotify, Bài trước, Phát/Tạm dừng, Bài tiếp và **Lặp lại** (có chấm xanh lá Spotify bên dưới khi kích hoạt).
  - **Thanh trượt âm lượng hiển thị trực tiếp ngay giao diện mặc định**: Nằm sẵn ở hàng dưới cùng với **dấu `−` bên trái, thanh trượt có nút loa chạy ở giữa và dấu `+` bên phải** — kéo/bấm ngay trên thanh không cần thêm thao tác mở, bấm/giữ `−` hoặc `+` để giảm/tăng từng nấc, bấm trực tiếp vào nút loa để tắt/bật tiếng, hoặc cuộn chuột để chỉnh `±5%`.
- **Double-click chuyển cảnh vào Spotify & tự ẩn thông minh**: Nhấp đúp lên Dynamic Island để phóng mượt chuyển cảnh thẳng vào app Spotify; khi Spotify đang hiện rõ trên màn hình, Dynamic Island tự ẩn gọn.
- **Tự ẩn thông minh khi mở ứng dụng toàn màn hình & hỗ trợ đa màn hình khác DPI**: Khi chơi game, xem phim hoặc mở trình duyệt F11 toàn màn hình, Dynamic Island tự giấu gọn lên trên; chỉ cần **di chuột lên mép trên cùng ở vị trí giữa** là thanh Island tự trồi xuống. Tự căn giữa chính xác theo pixel vật lý trên hệ thống nhiều màn hình khác tỷ lệ DPI.

---

## Cấu trúc dự án

```text
SpotiIsland/
├── Cargo.toml                     # Cargo workspace root
├── .github/workflows/
│   └── build-windows.yml          # CI test Rust + Node.js, build & tự phát hành GitHub Release khi push tag v*
├── crates/
│   ├── spotiisland-core/          # FFT 16 băng tần, tách giọng hát, đồng bộ & dịch lời, WebSocket server, SyncArbiter
│   └── spotiisland-app/           # Ứng dụng native Win32/Direct2D/DirectWrite, SMTC, WASAPI, Spicetify auto-repair, chế độ --watch
├── scripts/
│   ├── build-windows.ps1          # Biên dịch & đóng gói SpotiIsland.exe (win-x64)
│   ├── install-spicetify-bridge.ps1
│   └── uninstall-spicetify-bridge.ps1
├── spicetify-extension/
│   └── spoti-island-bridge.js     # WebSocket bridge kết nối nhanh Spotify Desktop <-> SpotiIsland
└── tests/
    └── extension/                 # Node.js test runner cho Spicetify Bridge
```

---

## Yêu cầu

1. Windows 10 (2004+) hoặc Windows 11 (64-bit).
2. **Spotify Desktop** (khuyên dùng bản cài từ [spotify.com/download](https://www.spotify.com/download) nếu muốn dùng thêm Spicetify; nếu chưa cài Spicetify, SpotiIsland vẫn tự đồng bộ ngay qua Windows SMTC + WASAPI + LRCLIB).
3. **Spicetify CLI** *(tùy chọn, khuyên dùng để lấy lời bài hát trực tiếp từ Spotify & nút Yêu thích)*.
4. Nếu build từ mã nguồn: **Rust stable toolchain** ([rustup.rs](https://rustup.rs) kèm MSVC Build Tools trên Windows).

---

## Hướng dẫn cài đặt & sử dụng

> **Nếu bạn đang chạy bản `SpotiIsland.exe` cũ**, hãy bấm **Chuột phải vào Dynamic Island hoặc biểu tượng SpotiIsland ở khay hệ thống (góc dưới phải) → Thoát hoàn toàn** trước khi chạy hoặc build bản mới.

### Cách 1: Tải sẵn 1 file `SpotiIsland.exe` từ GitHub Releases (Khuyên dùng)
1. Tải trực tiếp file chạy độc lập mới nhất tại: [**SpotiIsland.exe (Releases Latest)**](https://github.com/NHLeven/SPOTIISLAND/releases/latest/download/SpotiIsland.exe) (hoặc vào mục [**Releases**](https://github.com/NHLeven/SPOTIISLAND/releases) để tải kèm `SpotiIsland-win-x64.zip` và `SHA256SUMS.txt`).
2. Chạy thẳng `SpotiIsland.exe` — **không cần cài `.NET` hay giải nén**.
   - *Lưu ý Windows SmartScreen:* Vì `.exe` mã nguồn mở chưa ký chứng chỉ trả phí, lần đầu mở Windows có thể hiện cảnh báo xanh; bấm **More info → Run anyway** (bạn có thể đối chiếu mã SHA-256 trong `SHA256SUMS.txt`).
3. **Tự động đồng bộ & tự bật/tắt theo Spotify:**
   - Ngay khi chạy, SpotiIsland tự đồng bộ với Spotify qua **Windows SMTC + WASAPI** và đồng thời tự kiểm tra/cài ngầm **Spicetify Bridge** (được nhúng sẵn trong `SpotiIsland.exe`) nếu máy đã có Spicetify CLI.
   - Chế độ **`Tự bật/tắt theo Spotify`** bật sẵn mặc định: tiến trình nền `--watch` sẽ tự mở lại SpotiIsland mỗi khi bạn mở Spotify và tự tắt thanh Island khi bạn đóng Spotify.
   - Nếu muốn cài/sửa Spicetify thủ công hoặc máy chưa có Spicetify CLI, bấm **Chuột phải** vào Dynamic Island (hoặc biểu tượng ở khay hệ thống) → **Cài / Sửa kết nối Spotify (Spicetify)**.

### Cách 2: Build từ mã nguồn (Rust)
```powershell
# Chạy toàn bộ unit test (Rust + Spicetify Bridge)
cargo test --workspace
node --test tests/extension/bridge.test.mjs

# Build nhanh bản release bằng Cargo
cargo build --release -p spotiisland-app

# Hoặc đóng gói đầy đủ vào dist\SpotiIsland-win-x64\ kèm script hỗ trợ
powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1
.\dist\SpotiIsland-win-x64\SpotiIsland.exe
```

*(Tùy chọn)* Nếu muốn chạy riêng tiến trình theo dõi nền không mở giao diện ngay:
```powershell
.\dist\SpotiIsland-win-x64\SpotiIsland.exe --watch
```

---

## GitHub Actions & Tự động phát hành Release

Workflow [`.github/workflows/build-windows.yml`](.github/workflows/build-windows.yml) tự động:
- Chạy `cargo test --workspace` (Rust stable) và `node --test tests/extension/bridge.test.mjs` (Node.js 22) khi push/PR vào `main`/`master`.
- Biên dịch `SpotiIsland.exe` native release bằng `./scripts/build-windows.ps1`, đóng gói `SpotiIsland.exe`, `SpotiIsland-win-x64.zip` và `SHA256SUMS.txt` thành build artifact.
- **Tự động tạo GitHub Release** đính kèm trực tiếp `SpotiIsland.exe`, `SpotiIsland-win-x64.zip` và `SHA256SUMS.txt` khi bạn đẩy tag phiên bản dạng `v*`:
  ```powershell
  git tag v2.0.0
  git push origin v2.0.0
  ```
- Hoặc tạo Release trực tiếp trên web GitHub: vào tab **Actions** → **Build & Release SpotiIsland (Windows)** → **Run workflow** → nhập tag (ví dụ `v2.0.0`).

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
| **Chuột phải** vào Island hoặc khay hệ thống | Cài / Sửa kết nối Spotify (Spicetify), bật/tắt **Tự bật/tắt theo Spotify**, dịch lời tiếng Việt, tự ẩn khi mở Spotify / fullscreen, khởi động cùng Windows, **Thoát hoàn toàn** |

---

## Giấy phép

Phát hành theo giấy phép [MIT](LICENSE).
