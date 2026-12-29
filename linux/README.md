# DogSC for Ubuntu 20.04

这是 [DogSC](https://github.com/laogou717/dogsc) 的 `ubuntu20` 分支。上游基线为 `v0.4.3`（`f57b469`）。原版 [Swift 工程](../Package.swift) 和资源保留在仓库根目录。Linux 客户端使用 Rust、GPUI 0.2.2、GStreamer 和 FFmpeg。录制条、剪辑台、助手和导出面板都由 GPUI 绘制。详见[功能对照和测试边界](PARITY.md)。

打开 [36 组高清窗口实拍](docs/preview.html) 查看助手、单段裁切、专注预览和导出设置。点击图片可按原始像素查看。本机备有高清画面轨时，15 组实拍可点「对照演示帧」，例如[按键提示](docs/preview.html?compare=1#keyboard)、[体验设置](docs/preview.html?compare=1#experience)、[助手](docs/preview.html?compare=1#assistant)、[行内标记](docs/preview.html?compare=1#rename)和[导出](docs/preview.html?compare=1#export)。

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
- 在录制条的[文件与画质](docs/images/quality.png)中选择录制编码、分辨率上限、30 或 60 帧、倒计时和工程目录。全新配置默认使用 H.264、原始分辨率、60 帧和关闭倒计时。HEVC 与 ProRes 422 会先检查编码器。麦克风、系统声音和摄像头可单独选择。开启麦克风后，设备面板会显示实时波形，录制条的四根音量柱显示输入电平。默认工程目录是系统视频目录下的 `DogSC/项目`。
- Ctrl+R 启动录制。Ctrl+Alt+M 留标记，Ctrl+Alt+S 结束。在控制条上也能暂停、继续。窗口模式用 XComposite 隔离画面。整屏和区域模式会录入范围内的可见内容。系统声音来自 PulseAudio 的输出监听源。
- 在[录制选项](docs/preview.html#filters)中可开启「记录键盘提示」。默认关闭。只标记被录制的 DogSC 编辑器内的输入活动和常用快捷操作，事件轨只写操作类别与时间，不保存输入文字和键码。录屏画面本身仍会包含屏幕上显示的文字。
- 打开带按键活动的工程，在播放时点击画布右上角的[「正在输入」](docs/preview.html?compare=1#keyboard)或快捷键即可展开按键轨道。也可从剪辑台设置打开「按键提示」。逐条隐藏只影响画面，静音只影响打字声。可分割、调整范围、删除或按 Ctrl+Z 撤销。查看[实际导出的 9 秒样片](docs/images/keyboard.mp4)，演示采用模拟活动，分辨率 1920 × 1080，每秒 60 帧。
- 整屏及区域录制可开启「隐藏桌面图标」或「隐藏程序坞」，命令行对应 `--hide-desktop` 和 `--hide-dock`。开启任一选项后用纯色覆盖桌面图标及壁纸、标准 X11 程序坞和录制条，实际桌面不受影响；全部关闭时使用 `x11grab`（恢复录制条可能入镜）。非标准浮层可能仍可见，录制敏感内容前请先检查范围。
- 剪辑台用空格播放和暂停，左右方向键逐帧检查，按住 Shift 一次移动 5 帧，上下方向键跳到上一处或下一处剪接点。S 分割，Q / W 修剪，D 删除，Ctrl+Z 撤销。成功应用的修改会自动写入工程，也可以用 Ctrl+S 手动保存，Ctrl+E 导出，Alt+X 导出选中片段。
- 在体验设置中开启「悬停扫视」后，暂停时悬停时间线可查看画面，播放头保持原位。Ctrl+C 复制，Ctrl+V 粘贴片段，Ctrl+Shift+V 只粘贴同类片段的可用属性。主轨粘贴属性会保留片段已有裁切。Ctrl+/ 打开快捷键列表。
- 按住 Ctrl 逐个选取片段，按住 Shift 连选，或从轨道空白处框选。Ctrl+A 选择可编辑的可见片段。多选后可复制、剪切、制作副本、移动和删除。主轨多段粘贴按原顺序紧排，跨轨复制保留相对时间。Ctrl+Z 一次撤销整组修改。剪贴板限当前工程会话。
- 时间线底部全览条的两端可以拖动缩放，中段可以平移。双击恢复全览。右侧时间线滑块最多放大 4096 倍。这项缩放独立于编辑器界面的缩放。
- 悬停最近项目可静音预览原片。素材卡片上可横移浏览视频，拖动两端手柄选择插入范围。按住 Alt 微调，双击恢复完整片段。
- 点预览栏的[裁切](docs/preview.html#crop)，拖动任意角或边，按住 Alt 拖动重画。方向键每次移动 1 个原片像素，按住 Shift 移动 10 个像素。右侧可设置比例和像素边距。重复使用同一素材时可选「整份录制」或「仅这一段」。空格预览选区，Enter 确认，Esc 取消。确认前不写入工程。
- 预览栏右端可暂时收起两侧面板。Ctrl+Shift+F 切换[专注预览](docs/preview.html#focus)。按 Esc 退回此前的布局。专注预览使用深色背景，退出后恢复编辑器外观。
- 双击时间尺或按 M 添加标记。按住 Shift 拖出[区间](docs/preview.html#markers)，拖动两端改变范围。双击标记可[行内改名](docs/preview.html#rename)，右键可循环播放或单独预渲染。重复使用同一段素材时，标记会跟随每次出现的位置，改名和删除会联动。
- 选择[主轨插入素材](docs/preview.html#insert)，可单独调整录屏外框、圆角、边框和阴影。字幕面板有[对齐语音](docs/preview.html#align)与[导入预览](docs/preview.html#srt)。点击条目可以检查修改位置，再整体应用或取消。
- 在顶部[导出偏好](docs/preview.html#prefs)中选择原始、1080p、1440p 或 4K，帧率 30 或 60，编码 H.264 或 HEVC，画质可选三档。参数随工程保存。「设为新项目默认」会单独写入 `~/.config/dogsc/export-defaults.json`。
- 启用[后台准备](docs/preview.html#prepared)后，至少 10 秒的视频可分段预渲染。视频片段缓存在 XDG 缓存目录下的 `dogsc/PreparedVideo`，默认上限 32 GB，可在[导出缓存](docs/preview.html#cache)中调整或清理其他项目的缓存。剩余空间不足 8 GiB 时会走普通导出。音频按本次设置重新生成。
- Ctrl+K 在左侧打开剪辑助手。输入「帮我智能剪辑这个项目」可按已有字幕检查独立语气词和相邻重复录制，再按点击记录生成运镜。可[展开操作记录](docs/preview.html#workflow)逐条跳转，确认后应用并预览，或整轮撤销。没有字幕时可选择本机 whisper.cpp 模型转写。主动调用外部 CLI 前请检查将发送的上下文及服务商的数据处理方式。录制、编辑和导出都不需要模型账号。
- 只分享导出的成片。工程内保留原始素材、指针轨迹和音频，遮罩、静音和裁切均可撤销。

## 体验设置

剪辑台和录制条共用一个[设置窗口](docs/preview.html#experience)。按 `Ctrl+,` 打开，按 Esc 从详情返回概览，再按一次关闭。也可在编辑器顶栏的快捷菜单中选择「体验设置…」。修改后自动保存。

- [通用](docs/preview.html#general)可更改界面语言、选择浅色或深色、设置工程目录、关联素材库。素材库仅读取选定文件夹的第一层，手动导入的素材保留在项目内。
- [录制](docs/preview.html#recording)设置下一次录制的帧率、倒计时、声音、相机预览和结束后的去向。窗口录制与仅相机模式可以打开摄像头悬浮窗，整屏和区域模式下自动收起。
- [编辑与导出](docs/preview.html#editSettings)可选择预览画质、时间线吸附、悬停扫视、导出目录与提示音。打开「声音响度自适应」后，录制音轨按 −16 LUFS 目标进行调整。初次后台分析完成前以原音量试听，另加的音效和配乐使用自定音量。
- 在剪辑台按 `Ctrl+/` 打开[快捷键](docs/preview.html#keys)。搜索命令，点击右侧键位后按新组合，按 Esc 取消。32 个操作可改键，录制时的全局组合键和系统保留键固定。
- [AI](docs/preview.html#aiSettings)可指定剪辑方式、模型和请求内容。MCP 配置由用户复制给外部工具。复制配置不会写入其他应用，也不会发出 AI 请求。
- [权限](docs/preview.html#permissions)检查本机录制接口与设备。检查不会启动摄像头或麦克风。[关于](docs/preview.html#about)提供上游发布记录和使用指南。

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

相同工程名会自动加序号。命令行在标准输出中返回实际路径。导出不会覆盖已有文件。录制时可用 `--codec h264|hevc|prores` 和 `--resolution native|1080p|4k` 指定编码与分辨率上限。单窗口 HEVC 支持 `--compact-window`。另可选 `--mic`、`--system`、`--camera /dev/video0`，可分别以 `--no-clicks` 和 `--no-cursor` 关闭点击和移动轨迹。使用 `dogsc record --help` 查看完整选项。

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

GPUI 验收在独立的 Xvfb 和窗口管理器中打开真实客户端，在 1、1.25、1.5 和 2 倍显示缩放下拖选并录制 320 × 240 像素，检查回看画面。在 1 倍和 2 倍下核对窗口最小尺寸，并测试收起面板、专注预览、原片裁切、按片段应用与撤销。还会在私有桌面测试启用键盘提示、实际录制和重新打开工程，以及从画布选中、隐藏、静音、移除和撤销。另有面板快速拖动、键盘缩放、提示框黑边、深浅菜单和助手的应用及撤销测试。2 倍截图测量 59 个图标的笔画尺寸、中心和轮廓，要求宽高和中心均无偏差，轮廓相似度至少为 0.95。截图位于 `dist/gpui/`。其他测试使用私有 PulseAudio 设备和合成素材。像素测试使用 Clang 编译上游 C 实现，逐字节核对 Rust 结果。安装包测试会解包运行，包括录屏、导出、解码、打开剪辑台和实时 MCP 连接。

只测试体验设置可执行 `DOGSC_TEST_SETTINGS=1 DOGSC_SCALES="1 2" ./Tools/check-gpui.sh`。测试依次打开七个详情页，检查窗口相对剪辑台的位置、边角颜色、滚动、主题和紧凑布局，再重新启动程序，核对已保存的开关。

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
