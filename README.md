# Promogram

**Promogram** is a lightweight native desktop client built in Rust with [GPUI](https://gpui.rs/) (`gpui-kit`) that unifies public Telegram promotion groups into a single deduplicated feed.

## Features

- **Unified Deal Feed**: Fetches public Telegram channel previews (`https://t.me/s/<channel>`) with no Telegram API credentials or phone login required, rendered in a Telegram group-chat-inspired layout.
- **Referral Stripping & Redirect Resolution**: Unwraps affiliate shorteners (`cutt.ly`, `meli.la`, `ofertou.ai`, `awin1.com`, `go.*`, etc.), preserves target URLs even when retailers return WAF 403s, and strips referral tags/tracking parameters (`tag=`, `smid=`, `matt_*`, `utm_*`, `partner_id`, `awc`, etc.) into canonical product URLs (Amazon, Mercado Livre, Magalu, KaBuM!, Shopee, AliExpress, Steam, Epic Games, and generic URLs).
- **First-Poster Attribution**: When multiple groups post the same item, the deal is credited to the **first group that posted it**, while later groups are attached as timed repost badges (e.g. `@nerdofertas (+4m)`).
- **Group Originality Analytics**: Ranks tracked groups by original discoveries vs. reposts and average repost lag.
- **Favorites Feed**: Star deals to keep them in a dedicated Favorites view (preserved locally in SQLite even if you pause a group).
- **Keyword Alerts**: Configure case-insensitive, accent-insensitive, and hyphen-tolerant alert keywords (e.g. `osciloscopio` matches `Osciloscópio`, `microondas` matches `Micro-ondas`). Matching deals are routed into the **Alerts** feed and trigger in-app notifications on arrival.
- **Settings**: Add/remove/toggle public Telegram channels (`t.me/promotom`, `https://t.me/nerdofertas`, `@handle`), manage keyword alerts, configure auto-refresh cadence, toggle redirect resolution, and switch dark/light themes.

## Supported Public Channel Formats

- `t.me/promotom`
- `https://t.me/promotom`
- `https://t.me/s/nerdofertas`
- `@promotom`
- `promotom`

> Private invite links (`t.me/+...` or `t.me/joinchat/...`) are rejected because Telegram does not expose public web previews for private chats.

## Build Prerequisites

Requires **Rust 1.100+** (`rustup update stable`), as `gpui-pre` uses `std::mem::DropGuard` (stabilized in Rust 1.100.0).

### Linux (Ubuntu / Debian)
```bash
sudo apt-get update && sudo apt-get install -y \
  gcc g++ clang pkg-config libfontconfig-dev libfreetype-dev \
  libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev libssl-dev libzstd-dev \
  libasound2-dev libvulkan-dev vulkan-validationlayers
```

### macOS / Windows
Install or update to **Rust 1.100+** (`rustup update stable`). GPUI uses Metal on macOS and DirectX/Vulkan on Windows.

## Running & Testing

```bash
# Launch the desktop application
cargo run

# Run a live terminal sync preview (without opening a window)
cargo run -- --sync-preview promotom,nerdofertas

# Run all unit, pipeline, and headless GPUI UI integration tests
cargo test

# Run strict lints
cargo clippy --all-targets -- -D warnings
```
