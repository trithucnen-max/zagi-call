# DESIGN.md — Zagi Call Design System

> Chuẩn thiết kế giao diện cho **Zagi Call** (Pure Rust + GPUI · macOS · Windows · Linux), xây dựng dựa trên **Apple Human Interface Guidelines (`dickwu/apple-design-skill`)**.

---

## 1. Tuyên ngôn sản phẩm (Design Thesis)

- **Công việc duy nhất của màn hình chính:** Đọc và phản hồi hội thoại Zalo nhanh, gọi 1:1/nhóm ổn định, và nắm bắt ngay ai/nhóm nào cần ưu tiên nhờ lớp **Tổng quan AI**.
- **Điểm nhấn đặc trưng (Signature Element):** Lớp **Tổng quan AI** sử dụng tông **Indigo ngữ nghĩa (`ai_accent`)** tách biệt hoàn toàn với xanh thương hiệu (`accent`) của nội dung Zalo thật — người dùng nhìn lướt qua là phân biệt được nội dung gốc và nội dung do AI tổng hợp (`generative-ai.md › Transparency`).
- **Quy tắc nền tảng:** Điều hướng, menu bar và các control giữ đúng quy ước hệ điều hành (`Familiarity`, `Simplicity`). Màu thương hiệu chỉ dùng có chủ đích cho hành động chính và trạng thái đang chọn (`branding.md › Best practices`).

---

## 2. Bảng màu ngữ nghĩa (Semantic Color Tokens)

Mọi cặp chữ/nền dưới đây đã được kiểm định bằng `scripts/contrast.mjs` và unit test WCAG trong `src/ui/theme.rs` (**≥ 4,5:1** cho chữ thường, **≥ 3,0:1** cho chữ lớn/UI).

### Light Mode

| Token | Hex / Alpha | Vai trò | Tương phản đo được |
|---|---|---|---|
| `bg` | `#f4f4f2` | Nền cửa sổ gốc | — |
| `bg2` | `#ffffff` | Nền sidebar & panel nội dung | — |
| `chat_bg` | `#eeedea` | Nền vùng hội thoại | — |
| `surface` / `surface2` / `surface3` | `#ffffff` / `#f4f4f2` / `#e8e8e5` | Thẻ nổi, khối phụ, trạng thái nhấn | — |
| `text` | `#111827` | Chữ chính | **17,74:1** trên `bg2` |
| `text2` | `#374151` | Chữ phụ / nội dung mô tả | **10,31:1** trên `bg2` |
| `muted` | `#4b5563` | Preview tin nhắn, tiêu đề phụ | **7,56:1** trên `bg2`, **6,46:1** trên `chat_bg` |
| `faint` | `#5b6472` | Dấu thời gian, chú thích nhỏ | **5,98:1** trên `bg2`, **5,11:1** trên `chat_bg` |
| `accent` / `accent_ink` | `#0058d6` / `#ffffff` | Nút hành động chính | **6,24:1** |
| `accent_fg` | `#0055d4` | Liên kết, nhãn đang chọn | **6,46:1** trên `bg2` |
| `badge` / `danger` | `#c81e1e` | Số tin chưa đọc, hành động nguy hiểm | **5,74:1** với `#ffffff` |
| `ai_accent` / `ai_ink` | `#5b3fd9` / `#ffffff` | Nhãn ✦ AI, nút tạo tóm tắt | **6,65:1** |
| `ai_fg` / `ai_soft` | `#5b3fd9` / `#f1edfd` | Chữ & nền thẻ tóm tắt AI | **5,79:1** |

### Dark Mode (Obsidian Dark)

| Token | Hex / Alpha | Vai trò | Tương phản đo được |
|---|---|---|---|
| `bg` / `bg2` / `chat_bg` | `#070a10` / `#0b0f17` / `#080c13` | Nền phân tầng tối | — |
| `surface` / `surface2` / `surface3` | `#111622` / `#161d2b` / `#1e283b` | Thẻ nổi & nhóm thông tin | — |
| `text` / `text2` | `#eef3fb` / `#bcc7d9` | Chữ chính & phụ | **17,21:1** / **11,24:1** trên `bg2` |
| `muted` / `faint` | `#95a3b8` / `#8391a8` | Preview & timestamp | **7,50:1** trên `bg2` / **5,66:1** trên `surface` |
| `accent` / `accent_ink` | `#1a6ce8` / `#ffffff` | Nút hành động chính | **4,82:1** |
| `accent_fg` | `#7cb9ff` | Liên kết, trạng thái chọn | **9,35:1** trên `bg2` |
| `badge` | `#c81e1e` | Số tin chưa đọc | **5,74:1** với `#ffffff` |
| `danger` | `#f87171` | Cảnh báo & xoá | **6,54:1** trên `surface` |
| `ai_accent` / `ai_ink` | `#6344e6` / `#ffffff` | Nút & nhãn ✦ AI | **6,00:1** |
| `ai_fg` / `ai_soft` | `#b4a5ff` / `rgba(124,92,255,0.16)` | Chữ & nền thẻ AI | **8,41:1** trên `surface` |

---

## 3. Thang chữ (Typography Scale — `TypeScale`)

- **Phông chữ:** Phông bản địa theo OS (`.AppleSystemUIFont` / SF Pro trên macOS, `Segoe UI` trên Windows, `Inter` trên Linux), không dùng weight Light/Thin cho chữ nhỏ (`typography.md › Ensuring legibility`).
- **Ngưỡng sàn bắt buộc:** **Không có văn bản nào nhỏ hơn `11.0 px`** (macOS minimum 10 pt, khuyến nghị ≥ 11 pt cho badge/timestamp).

| Token | Cỡ (px) | Ứng dụng |
|---|---|---|
| `CAPTION2` | `11.0` | Badge đếm, timestamp nhỏ, nhãn phụ trên thẻ |
| `CAPTION` | `12.0` | Preview tin nhắn phụ, chú thích form |
| `BODY` | `13.0` | Văn bản UI mặc định desktop, danh sách hội thoại |
| `MESSAGE` | `14.0` | Nội dung tin nhắn mặc định (cấu hình 13 / 14 / 16 px) |
| `SUBHEAD` | `15.0` | Tên hội thoại trên header, tiêu đề nhóm trong panel |
| `TITLE` | `18.0` | Tiêu đề màn hình Tổng quan AI, Cài đặt |
| `DISPLAY` | `22.0` | Tiêu đề lớn ở màn hình trống / lời chào |

---

## 4. Khoảng cách & Bo góc (`Space` & `Radius`)

- **Lưới 4 px (`Space`):** `XS = 4`, `SM = 8`, `MD = 12`, `LG = 16`, `XL = 24`.
- **Bo góc (`Radius`):** `SM = 6` (input, nút nhỏ), `MD = 10` (thẻ, dòng danh sách), `LG = 14` (bong bóng chat, thẻ AI), `XL = 18` (modal/sheet).
- **Vùng bấm tối thiểu (Desktop HIG):** `28 × 28 px` mặc định, không nhỏ hơn `20 × 20 px`.

---

## 5. Bố cục cửa sổ mục tiêu (Phase D2–D3)

### Rộng (Regular ≥ 1080 px)
```
┌───────────────┬──────────────────────┬────────────────────────────────┬──────────────────┐
│ Navigation    │ Danh sách hội thoại  │ Header: Tên · Gọi · Video · ✦  │ Inspector (⌘I)   │
│               │ [Tìm kiếm ⌘K]        ├────────────────────────────────┤                  │
│ • Tin nhắn    │ Ưu tiên | Khác       │                                │ ✦ Tóm tắt AI     │
│ • Tổng quan ✦ │                      │      Khung hội thoại           │   [Hôm nay|7N]   │
│ • Danh bạ     │  [Hội thoại 1]       │                                │   • Điểm chính   │
│ • Thông báo   │  [Hội thoại 2]       ├────────────────────────────────┤   • Cam kết      │
│               │                      │ [Nhập tin nhắn…]               │                  │
└───────────────┴──────────────────────┴────────────────────────────────┴──────────────────┘
```

### Hẹp (Compact < 900 px)
- Sidebar điều hướng thu gọn chỉ còn icon kèm tooltip (ẩn/hiện bằng `⌘⌥S`).
- Panel Inspector (`⌘I`) đóng mặc định, mở dạng overlay/drawer khi bấm.
