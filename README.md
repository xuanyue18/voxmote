<div align="center">

# VoxMote

**将 Google Chromecast 语音遥控器（G9N9N）变为 Linux 无线语音麦克风与前台应用感知快捷面板**

*Turn a Google Chromecast G9N9N Bluetooth Voice Remote into a native Linux (Wayland / Niri + PipeWire) wireless voice-input mic & app-aware shortcut deck.*

[![CI](https://github.com/xuanyue18/voxmote/actions/workflows/ci.yml/badge.svg)](https://github.com/xuanyue18/voxmote/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Linux-Wayland%20%2F%20Niri%20%2B%20PipeWire-20b2aa.svg?logo=linux)](https://pipewire.org/)

</div>

---

## 界面预览

![VoxMote 主控台 — 1:1 G9N9N 新拟物遥控器与语音输入控制中心](docs/screenshot-main.png)

<details>
<summary>点击查看：按键速查对照表浮层（零记忆一键填入快捷键 / Niri 窗口动作 / 宏模板）</summary>

![VoxMote 按键速查对照表](docs/screenshot-reference.png)

</details>

---

## 核心亮点

- **原生 ATVV v0.4 / v1.0 蓝牙语音桥 + 防吞字虚拟麦**
  - 通过 BlueZ D-Bus 直连 Android TV Voice over BLE (ATVV) GATT 服务，支持 IMA ADPCM 8 kHz / 16 kHz 解码与 G9N9N `HoldToTalk` 握手防卡键。
  - 自动在 PipeWire 中创建独立 16 kHz 虚拟麦克风 **`VoxMote Remote Mic`**（`voxmote-remote-mic`），不抢占系统默认麦克风。
  - 内置 **220 ms 环形预录音缓冲（Pre-roll Buffer）**、5 ms 淡入去爆音与 `pw-play` 预热管线，大幅缓解按住语音键首字吞音问题。
- **深度联动微信输入法（[fcitx5-wetypex](https://github.com/panxuc/fcitx5-wetypex)）**
  - Web 控制台一键绑定 / 恢复 `wetypex.json` 语音麦克风（自动备份原值到 `~/.config/voxmote/backups/`）。
  - 支持 **按住说话（Hold）** 与 **点击切换（Toggle）** 两种触发模式、软件增益滑杆、实时电平表与 **3 秒测麦回放**。
- **Niri 前台应用感知自动切 Profile**
  - 纯事件流监听 `niri msg -j event-stream`，根据当前聚焦窗口的 `app_id` / `title` 自动切换按键方案（内置「全局 / 终端 / 浏览器」预设，支持正则或子串规则自定义方案）。
  - 支持短按、长按、`/dev/uinput` 分帧防粘连组合键、多步宏、`niri msg action` 窗口动作与异步 Shell 命令。
- **1:1 G9N9N 新拟物派本地 Web 控制台（零外部 CDN）**
  - 单二进制 Rust 守护进程内嵌全部前端静态资源，默认监听 `http://127.0.0.1:18920`。
  - 完整还原 G9N9N 机身比例、圆形方向盘、侧边物理音量摇杆、底部 LED 与电量显示，真机按键实时同步凹陷反馈，支持一键捕获重绑键码。
- **零记忆录键 & 中文速查对照表**
  - 支持直接按键盘录制组合键、内置分类中文速查对照表（常用编辑 / 浏览器 / 终端 AI / 媒体音量 / Niri 窗口 / 宏与 Shell / 键名语法）与中文 Niri 动作选择器。
- **极致低开销实测数据**
  - 纯事件驱动（BlueZ D-Bus + evdev epoll + Niri IPC）叠加独立 TTL 状态缓存层（权限 60s / WeTypeX 15s），`/api/status` 与 SSE **零子进程 fork**。
  - 实测待机开销：**`~0.4 ms` 处理延迟 · `0.007%` 空闲 CPU · `~18 MB` 常驻内存**。

---

## 系统架构

```text
                Google Chromecast Voice Remote (G9N9N, BLE HID 18d1:9450)
                        │                                    │
         BLE GATT (ATVV v0.4 / v1.0)                 BLE HID (/dev/input/event*)
                        ▼                                    ▼
             ┌────────────────────┐               ┌─────────────────────┐
             │  src/atvv/ (BlueZ) │               │  src/input_engine   │
             │  IMA ADPCM Decode  │               │  Debounce / Hold    │
             └─────────┬──────────┘               └──────────┬──────────┘
                       │ 16kHz PCM + Gain                    │ Logical Button
                       ▼                                     ▼
             ┌────────────────────┐               ┌─────────────────────┐
             │    src/audio.rs    │               │   src/actions.rs    │◄── Niri IPC
             │ 220ms Pre-roll Ring│               │  App-Aware Profile  │   (event-stream)
             │ PipeWire Null Sink │               └──┬───────┬───────┬──┘
             └─────────┬──────────┘                  │       │       │
                       │                             ▼       ▼       ▼
                       ▼                         /dev/uinput Niri   Shell
          PipeWire Virtual Mic                   (Shortcuts  Action  Cmd
        ("VoxMote Remote Mic")                    & Macros)
                       │                             │
                       └──────► fcitx5-wetypex ◄─────┘
                               (语音上屏联动)

             ┌──────────────────────────────────────────────────────────┐
             │   src/web.rs + web/ (Axum REST & SSE, 127.0.0.1:18920)   │
             │   1:1 G9N9N 控制台 · 零 fork TTL 状态缓存 · 蓝牙配对浮层    │
             └──────────────────────────────────────────────────────────┘
```

---

## 快速安装

### 1. 系统依赖

确保系统已安装并运行 **BlueZ**、**PipeWire**（含 `pipewire-pulse` / `pactl` / `pw-play` / `pw-record`），以及 Rust 编译工具链与 D-Bus 开发库：

**Arch Linux：**

```bash
sudo pacman -S --needed rust pkgconf dbus bluez pipewire pipewire-pulse
```

**Debian / Ubuntu：**

```bash
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libdbus-1-dev bluez pipewire pipewire-pulse
# 若尚未安装 Rust，可通过 https://rustup.rs/ 安装稳定版工具链
```

**Fedora：**

```bash
sudo dnf install -y rust cargo pkgconf-pkg-config dbus-devel bluez pipewire pipewire-pulseaudio
```

> [!NOTE]
> 应用感知自动切换与 Niri 窗口动作需要 [Niri](https://github.com/YaLTeR/niri) 合成器；在其他 Wayland/X11 桌面环境下，ATVV 蓝牙虚拟麦、`/dev/uinput` 快捷键与 Shell 动作同样可以独立工作。

### 2. 编译部署（systemd 用户服务）

```bash
git clone https://github.com/xuanyue18/voxmote.git
cd voxmote
chmod +x scripts/*.sh

./scripts/install.sh          # 编译 release 并部署到 ~/.local/bin/voxmote 与 systemd 用户服务
./scripts/install.sh --clean  # 清理构建产物后全量重新编译部署
```

### 3. 配置 `/dev/uinput` 与 `input` 组权限

如果运行 `~/.local/bin/voxmote --check` 提示 `/dev/uinput` 或 `input` 组权限不足，执行一次权限脚本：

```bash
sudo ./scripts/setup-system-permissions.sh
```

> 若当前用户是首次加入 `input` 组，请注销并重新登录后生效。

### 4. 干净卸载

```bash
./scripts/uninstall.sh          # 停止服务并移除二进制与 unit（保留 ~/.config/voxmote）
./scripts/uninstall.sh --purge  # 同时清理配置与 WeTypeX 麦克风备份目录
```

---

## 遥控器配对与微信输入法联动指南

### 配对 Google Chromecast G9N9N 遥控器

1. 启动服务后在浏览器打开 **`http://127.0.0.1:18920`**，点击左上角 **蓝牙图标** 打开配对浮层。
2. 同时按住 G9N9N 遥控器的 **返回键 + 主页键** 约 3 秒，直到机身底部白色 LED 快速闪烁。
3. 在浮层中点击 **扫描 20s**，找到 `Chromecast Remote`（或对应蓝牙设备）并点击 **配对**。
4. 配对成功后左上角状态点变绿并显示电量，遥控器即刻接管语音与快捷键。

> 如需手动锁定特定遥控器，也可在配置中填写蓝牙 MAC 地址（例如 `AA:BB:CC:DD:EE:FF`）；留空则自动探测 ATVV 遥控器。

### 联动微信输入法（[fcitx5-wetypex](https://github.com/panxuc/fcitx5-wetypex)）

1. 确保系统已安装并启用 [panxuc/fcitx5-wetypex](https://github.com/panxuc/fcitx5-wetypex)，并在微信输入法设置中开启语音输入快捷键（VoxMote 会自动读取 `wetypex.json` 中的配置）。
2. 在 VoxMote 右侧 **语音输入** 卡片中开启 **绑定微信输入法麦克风**：
   - VoxMote 会先自动备份原有的 `wetypex.json` 麦克风配置至 `~/.config/voxmote/backups/`；
   - 再将其语音输入源精准指向 `voxmote-remote-mic`，不影响浏览器、会议软件等其他应用的系统默认麦克风。
3. 选择触发模式（默认 **按住说话**，也可设为 **点击切换**），调节麦克风增益，点击 **测麦 3s** 即可边按语音键边录音回放验收音质。
4. 关闭绑定开关即可一键恢复备份的原麦克风设置。

---

## 常用维护命令

```bash
systemctl --user status voxmote.service   # 查看服务状态、CPU 与内存占用
journalctl --user -u voxmote.service -f   # 查看实时运行日志
~/.local/bin/voxmote --check              # 运行环境、uinput、PipeWire 与 BlueZ 自检
```

- 配置文件：`~/.config/voxmote/config.json`
- 示例配置备份：[examples/config.example.json](examples/config.example.json)（已清空蓝牙 MAC 脱敏，可直接复制到 `~/.config/voxmote/config.json` 恢复整套键位方案）
- WeTypeX 麦克风自动备份：`~/.config/voxmote/backups/`

---

## 扩展开发与贡献

欢迎提交 Issue 与 Pull Request！项目在核心边界上做了清晰的 Trait 解耦，便于扩展新硬件与新执行后端：

### 目录结构

```text
src/
├── main.rs            # 守护进程编排、CLI 参数（--check）与优雅退出
├── remote_model.rs    # 遥控器硬件模型抽象 (RemoteModel / G9n9nModel)
├── actions.rs         # 动作执行后端抽象 (ActionRunner / DesktopActionRunner)
├── status_cache.rs    # 零 fork TTL 状态缓存层（权限 60s / WeTypeX 15s）
├── atvv/              # BlueZ D-Bus ATVV v0.4/v1.0 协议状态机与 IMA ADPCM 解码器
├── audio.rs           # PipeWire 虚拟麦管理 + 220ms PreRollRingBuffer + 测麦回放
├── input_engine.rs    # evdev 热插拔监听、BLE 防抖与短按/长按状态机
├── uinput_emitter.rs  # /dev/uinput 分帧虚拟键盘发射器
├── niri.rs            # Niri IPC event-stream 监听与动作执行
├── wetypex.rs         # fcitx5-wetypex 配置联动与防卡键语音协调器
├── keymap.rs          # Linux evdev 键码与快捷键语法解析
├── config.rs          # 配置模型、预设方案与原子持久化
└── web.rs             # Axum REST & SSE 服务（编译期 include_str! 内嵌 web/ 资源）
web/
├── index.html         # 单页新拟物控制台结构与浮层
├── style.css          # Neumorphism Light 样式与 1:1 G9N9N 视觉建模
└── app.js             # 原生零依赖前端逻辑、SSE 状态同步、录键器与速查对照表
```

### 扩展新遥控器型号（`RemoteModel`）

在 [`src/remote_model.rs`](src/remote_model.rs) 中实现 `RemoteModel` trait，定义硬件 VID/PID 与逻辑按键列表（含默认 Linux evdev 键码）：

```rust
pub trait RemoteModel: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn vendor_product(&self) -> Option<(u16, u16)>;
    fn buttons(&self) -> Vec<ButtonDef>;
}
```

### 扩展新动作后端（`ActionRunner`）

在 [`src/actions.rs`](src/actions.rs) 中实现 `ActionRunner` trait，可替换或扩展快捷键、宏、窗口合成器动作、Shell 与语音触发逻辑（也方便编写纯内存单元测试）：

```rust
pub trait ActionRunner: Send + Sync {
    fn run_shortcut<'a>(&'a self, keys: &'a str) -> BoxFuture<'a, Result<()>>;
    fn run_macro<'a>(&'a self, steps: &'a [MacroStep]) -> BoxFuture<'a, Result<()>>;
    fn run_niri<'a>(&'a self, command: &'a str) -> BoxFuture<'a, Result<()>>;
    fn run_shell<'a>(&'a self, command: &'a str) -> BoxFuture<'a, Result<()>>;
    fn trigger_voice<'a>(&'a self, mode: Option<VoiceMode>) -> BoxFuture<'a, Result<()>>;
}
```

### 本地开发与检查

```bash
cargo test
cargo clippy --all-targets -- -D warnings
node --check web/app.js
```

---

## 致谢与相关项目（Related Projects & Credits）

VoxMote 的设计与实现离不开以下优秀的开源项目与社区基础设施：

- **[panxuc/fcitx5-wetypex](https://github.com/panxuc/fcitx5-wetypex)**：Linux Fcitx5 微信输入法（提供原生流式语音输入与独立麦克风配置）
- **[b0o/ATVVoice](https://github.com/b0o/ATVVoice)**：Android TV Voice over BLE (ATVV) 协议在 Linux / PipeWire 上的先驱参考实现
- **[YaLTeR/niri](https://github.com/YaLTeR/niri)**：可滚动平铺 Wayland 合成器（提供事件流与窗口动作 IPC）
- **[fcitx/fcitx5](https://github.com/fcitx/fcitx5)** / **[PipeWire](https://pipewire.org/)** / **[BlueZ](https://www.bluez.org/)**：Linux 现代输入法、音频路由与蓝牙协议栈基石

---

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。
