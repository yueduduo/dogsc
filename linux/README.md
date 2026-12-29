# DogSC for Ubuntu 20.04

这是 [DogSC](https://github.com/laogou717/dogsc) 的 `ubuntu20` 分支。上游基线为 `v0.4.3`（`f57b469`）。原版 [Swift 工程](../Package.swift) 和资源保留在仓库根目录。Linux 客户端使用 Rust、GPUI 0.2.2、GStreamer 和 FFmpeg。录制条、剪辑台、助手和导出面板都由 GPUI 绘制。详见[功能对照和测试边界](PARITY.md)。

在浏览器打开仓库里的[剪辑台对照页](docs/compare.html)，拖动分界线即可对照 macOS 和 Ubuntu 的窗口。两端素材不同，布局和时间标尺采用同一逻辑尺寸。还可以[放大对比 59 个图标](docs/icons.html)、[查看视频分镜和逐帧索引](docs/video/README.md)。

| [助手应用计划后](docs/images/assistant-applied.png) | [深色设置菜单](docs/images/settings-dark.png) |
| --- | --- |
| ![GPUI 助手](docs/images/assistant-applied.png) | ![GPUI 深色菜单](docs/images/settings-dark.png) |

![Ubuntu 20.04 的剪辑台，画面为虚拟桌面上录下的首次运行引导](docs/images/editor.png)

| 浅色录制条 | 深色录制条 |
| --- | --- |
| ![浅色](docs/images/recorder.png) | ![深色](docs/images/recorder-dark.png) |
| ![录制中](docs/images/recording.png) | ![收起后](docs/images/compact.png) |

## 运行

在 Ubuntu 20.04 x86-64 的 Xorg 会话中运行，图形界面需要支持 GPUI 的 Vulkan 驱动和窗口管理器。纯命令行录制和导出不需要启动 GPUI。以下命令从仓库根目录执行。已编译过的工作区可直接运行第一行。

```bash
./linux/target/release/dogsc
./linux/target/release/dogsc doctor
```

如已取得本地 Debian 包，可选择安装后从应用菜单启动。启动时仅在本进程注册 [上游 UI 字体](Resources/Fonts/README.md)。

```bash
sudo apt install ./linux/dist/dogsc_0.4.3-1_amd64.deb
dogsc
```

- 录制条可以选择屏幕、单个窗口、自选区域、外部视频设备或相机。设备模式要求系统提供 V4L2 视频输入。Wayland 用户需要在登录界面选择 Ubuntu on Xorg。
- 在录制条的[文件与画质](docs/images/quality.png)中选择 30 或 60 帧、倒计时和工程目录。麦克风、系统声音和摄像头可单独选择。默认工程目录是系统视频目录下的 `DogSC/项目`。
- Ctrl+R 启动录制。Ctrl+Alt+M 留标记，Ctrl+Alt+S 结束。在控制条上也能暂停、继续。窗口模式用 XComposite 隔离画面。整屏和区域模式会录入范围内的可见内容。系统声音来自 PulseAudio 的输出监听源。
- 剪辑台用空格播放和暂停，方向键逐帧检查。S 分割，Q / W 修剪，D 删除，Ctrl+Z 撤销。成功应用的修改会自动写入工程，也可以用 Ctrl+S 手动保存，Ctrl+E 导出，Alt+X 导出选中片段。
- 暂停时悬停时间线可查看画面，播放头保持原位。Ctrl+C 复制，Ctrl+V 粘贴片段，Ctrl+Shift+V 只粘贴同类片段的可用属性。主轨只转移片段单独设置的音量和静音。Ctrl+/ 打开快捷键列表。
- Ctrl+K 在左侧打开剪辑助手。本机剪辑可为口误、缩放和标记生成修改计划，确认后才能应用。主动调用外部 CLI 前请检查将发送的上下文及服务商的数据处理方式。录制、编辑和导出都不需要模型账号。
- 只分享导出的成片。工程内保留原始素材、指针轨迹和音频，遮罩、静音和裁切均可撤销。

## 调整剪辑台

- 拖动左右面板和画布之间的竖线可调宽度，拖动时间线上沿可调高度。双击分隔线重置该面板，在右上角设置中选择「还原面板布局」可一次恢复三处。助手和素材库分别记住宽度。
- 在设置的「界面缩放」行点击减号、百分比或加号。键盘可用 Ctrl 加减号和 Ctrl+0。常规范围为 70% 到 200%。小窗口会优先保证预览、播放栏和时间线可见，放大窗口后可继续放大界面。Ctrl+滚轮只改变时间线比例。
- 拖动轨道行的下边缘调整行高，双击还原。单条轨道的行高只在当前窗口有效。面板宽高和界面缩放写入 `~/.config/dogsc/editor-layout.json`，遵循 XDG_CONFIG_HOME。界面缩放不会改变导出分辨率。
- Xorg 的显示缩放和编辑器内缩放可以组合。要单独指定本次进程的显示比例，可运行 `GPUI_X11_SCALE_FACTOR=1.5 ./linux/target/release/dogsc`。
- 侧栏下方的圆形按钮可显示或隐藏录制条，图层形状的按钮打开最近项目。助手标题栏中的时钟可切换本窗口内的历史对话。

[900 × 605 小窗口](docs/images/layout-small.png) · [面板拖动后](docs/images/resized.png) · [4K 桌面，2 倍显示和 150% 界面缩放](docs/images/layout-4k.png) · [两倍像素实拍](docs/images/editor@2x.png)

## 命令行

安装后使用 `dogsc`。在源码目录可将下列命令中的 `dogsc` 换成 `./linux/target/release/dogsc`。

```bash
dogsc list
dogsc record --region 30,40,960,540 --fps 30 --seconds 5 --folder "$HOME/Videos" --name 教程
dogsc gui "$HOME/Videos/教程.dogscproject"
dogsc export "$HOME/Videos/教程.dogscproject" "$HOME/Videos/教程.mp4" --codec h264 --height 1080 --fps 30
```

相同工程名会自动加序号。命令行在标准输出中返回实际路径。导出不会覆盖已有文件。录制时可选 `--mic`、`--system`、`--camera /dev/video0`，可分别以 `--no-clicks` 和 `--no-cursor` 关闭点击和移动轨迹。使用 `dogsc record --help` 查看完整选项。

```bash
dogsc import ./demo.mp4
dogsc recover /path/to/录制.dogscproject
dogsc transcribe /path/to/录制.dogscproject --model /path/to/ggml-model.bin --language zh
dogsc-mcp /path/to/录制.dogscproject
```

语音转写需要本地 whisper.cpp 的 `whisper-cli` 和用户选择的模型。MCP 通过标准输入输出服务指定工程，本机打开的剪辑台会通过 Unix 套接字接收请求。离线 MCP 会话持有独占锁并直接保存修改。

## 从源码构建

建议使用当前稳定版 Rust 和 Cargo。Ubuntu 20.04 默认仓库中的早期 Rust 无法编译该项目。构建和测试所需的系统包如下。

```bash
sudo apt install build-essential pkg-config clang libfontconfig1-dev libgtk-3-dev libxkbcommon-dev libxkbcommon-x11-dev libvulkan1 \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev gstreamer1.0-plugins-base \
  gstreamer1.0-plugins-good gstreamer1.0-libav gstreamer1.0-pulseaudio \
  ffmpeg x11-xserver-utils x11-utils pulseaudio pulseaudio-utils util-linux \
  fonts-noto-cjk xdg-utils desktop-file-utils dbus xvfb xauth openbox
cd linux
./run.sh doctor
./run.sh
```

`./build-app.sh` 通过 Cargo.lock 构建两个发行程序并将 Debian 包放到 `dist/`。要支持 Ubuntu 20.04，请在 Focal 上构建。仓库中的 [Ubuntu CI](../.github/workflows/ubuntu20.yml) 使用 Focal 容器。

## 验证

```bash
cd linux
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
./Tools/check-pixels.sh
./Tools/check-gpui.sh
cargo test --locked --example index-video
dbus-run-session -- xvfb-run -a -s '-screen 0 1440x900x24' cargo test --locked -- --test-threads=1
./build-app.sh
./Tools/check-package.sh dist/dogsc_*.deb
./Tools/smoke-test.sh dist/dogsc_*.deb
```

GPUI 验收在独立的 Xvfb 和窗口管理器中打开真实客户端，在 1、1.25、1.5 和 2 倍显示缩放下拖选并录制 320 × 240 像素，检查回看画面。在 1 倍和 2 倍下核对窗口最小尺寸，并分别测试面板快速拖动、键盘缩放、提示框黑边、深浅菜单、助手的应用和撤销，以及 59 个图标的笔画尺寸、中心和轮廓。截图位于 `dist/gpui/`。其他测试使用私有 PulseAudio 设备和合成素材。像素测试使用 Clang 编译上游 C 实现，逐字节核对 Rust 结果。安装包测试会解包运行，包括录屏、导出、解码、打开剪辑台和实时 MCP 连接。

如已安装 IBus、ibus-pinyin 和简体中文语言环境，可用 `DOGSC_TEST_PINYIN=1 ./Tools/check-gpui.sh` 运行中文输入专项测试。此测试在单独的 Xvfb、D-Bus 和临时用户目录启动 IBus，输入 `nihao` 后按空格和回车，并重新读取工程名「你好」。测试关闭了候选面板，不检查候选窗的排版。

## 代码组织

`linux/Sources` 对齐上游 `Sources` 的五个模块和全部子目录。目录回归测试会逐个核对。Cargo 通过 [清单](Cargo.toml) 和 [模块入口](Sources/DogSCApp/lib.rs) 连接这些文件。

| 目录 | 职责 |
| --- | --- |
| [RecorderCore](Sources/RecorderCore) | 工程模型、时间映射、片段编辑、自动运镜和指针轨迹 |
| [DogSCApp](Sources/DogSCApp) | App、Capture、DesignSystem、Editor、Export、MediaEngine、Onboarding、Persistence 和 Agent |
| [Editor](Sources/DogSCApp/Editor) | Canvas、Inspector、Library、Playback、Shell 和 Timeline |
| [DogSCAgentProtocol](Sources/DogSCAgentProtocol) | MCP 工具定义和参数 |
| [DogSCMCP](Sources/DogSCMCP) | 独立标准输入输出服务入口 |
| [MotionPixels](Sources/MotionPixels) | 像素差分、透明度检测和位平面重排 |
| [Tests](Tests) 与 [Tools](Tools) | 组件、端到端测试及包验证 |
| [Resources](Resources) | 共享上游资源、语言文件、图标及字体授权 |

Linux 的多个职责相近的 Swift 文件在 Rust 中合并成模块。目录一致并不代表所有平台 API 或效果已完全等价。Mac 工程仅支持可解析的第 23–28 版子集，Linux 的修改保存在同目录 `linux.json`。原 Mac 清单保持不变。打开前建议保留备份。
