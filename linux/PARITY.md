# Ubuntu 20.04 与 macOS 版对照

基准为 [DogSC v0.4.3](../README.md) 的 Swift 源码、两张上游演示图和[视频中的页面与交互](docs/video/README.md)。Linux 客户端使用 Rust、GPUI、X11、GStreamer 和 FFmpeg。以下结果限于 Ubuntu 20.04 x86-64 的自动化测试。尚未用同一份素材在两台实机逐帧比对。

## 界面与代码

- [布局](Sources/DogSCApp/Editor/Shell/GpuiPanelLayout.rs)支持左右和上下拖动、双击恢复、独立的界面缩放和高分屏图标。已在虚拟显示器测试 1280 × 720、1920 × 1080、2560 × 1440、3840 × 2160 和不同缩放比例。极小桌面会自动缩小界面。以 XRandR 在同一个 3200 × 1080 虚拟桌面验证了左右两屏、屏幕交界和顶部面板的布局计算。多显示器热插拔及不同 DPI 显示器之间的移动未在实机验证。
- 素材库由 [GpuiLibrary.rs](Sources/DogSCApp/Editor/Library/GpuiLibrary.rs) 管理，字幕和标题分别对应 [GpuiSubtitleInspector.rs](Sources/DogSCApp/Editor/Inspector/GpuiSubtitleInspector.rs) 与 [GpuiTitleInspector.rs](Sources/DogSCApp/Editor/Inspector/GpuiTitleInspector.rs)。
- 左下角可切换录制条，或从[最近项目](Sources/DogSCApp/Editor/Library/GpuiRecentProjects.rs)打开独立工程、将原片导入素材库。最近项目卡片可按每秒 10 帧静音预览。素材卡按 40 个位置抽帧浏览，支持双手柄调整插入范围。后台导出时关闭工程会先询问是否停止导出。
- [XIM 输入适配](Support/xim-ctext/lib.rs)用于接收 IBus 的 GB2312 预编辑和上屏数据。实测工程改名、拼音输入、全角标点和助手输入。未涵盖全部输入法、字符集和候选面板。

- 可在[实拍页](docs/preview.html)查看 36 组窗口状态。在浏览器打开[本地截图对照](docs/compare.html)。左侧取自上游 2340 × 1530 截图，右侧取自 Ubuntu 上实际运行的 GPUI 窗口。两边按 1170 × 765 的逻辑尺寸显示。项目时长、播放头和字幕选中位置一致，视频内容不同。离线对照页依赖仓库里的两张图。
- [GPUI 窗口测试](Tools/GpuiCheck.rs)在独立桌面打开实际程序，使用 X11 事件点击字幕、助手、应用、撤销和外观设置。[图标报告](docs/icons.html)从 2340 × 1530 两倍截图测量 59 个区域的实际笔画尺寸、中心偏移和灰度轮廓相似度。2 倍窗口实测 59 个图标的宽高和笔画中心均相同，灰度余弦相似度最低为 0.955。报告只覆盖这些区域。主程序从 [GpuiWorkspace.rs](Sources/DogSCApp/Editor/GpuiWorkspace.rs) 启动，旧 GTK 代码留作回归测试与共享的媒体处理实现。
- `linux/Sources` 复用五个上游模块名和全部子目录。[目录检查](Tests/RecorderCoreTests/ProjectTests.rs) 会核对每个目录中的实现。职责相近的 Swift 文件合并为 Rust 模块。图标、字体及授权、英文词表和交互音效共用原版资源。GPUI 界面当前以中文为主。未移植 Sparkle 更新。

## 体验设置

[标志](Sources/DogSCApp/DesignSystem/DogArtwork.rs)按原版逻辑区分尺寸。25 点以内使用单色轮廓和放大的眼睛，较大标志使用渐变插画，超过 40 点再增加耳朵、鼻子和项圈细节。

- [设置窗口](Sources/DogSCApp/App/AppSettingsWindowController.rs)与 [Mac 原版](../Sources/DogSCApp/App/AppSettingsWindowController.swift)使用相同的 490 × 490 首选尺寸、462 × 396 最小尺寸和可见区域居中规则。概览、录制、编辑与导出、快捷键、通用、AI、权限和关于的滚动位置独立保存。关闭 X11 合成时使用不透明直角矩形，避免透明区域露黑。部分录制条和编辑器文字仍为中文。
- [设置回归](Tests/DogSCAppTests/AppSettingsProbe.rs)在隔离的 1× 和 2× 桌面验证七个详情入口、窗口中心、四角像素、编辑器背景、外观同步、偏好写入和冷启动恢复。[快捷键](Sources/DogSCApp/Editor/Shell/EditorShortcutMap.rs)支持 32 个自定义操作，保留冲突检查，GPUI 键位单独存入 `editor-bindings.json`。
- [权限页](Sources/DogSCApp/App/GeneralSettings.rs)检查 X11、输入设备和编解码支持。尚无应用内安装更新。Linux 使用手动安装的 Debian 包，内含 `16`–`512` 九档 `hicolor` 图标、`pixmaps/dogsc.png` 和 `StartupWMClass=dogsc`；所有 GPUI 窗口统一 `app_id="dogsc"` 并写入 `_NET_WM_ICON`。窗口录制与仅相机录制支持[相机悬浮窗](Sources/DogSCApp/Capture/GpuiCameraBubble.rs)，整屏和区域模式隐藏浮窗。
- [响度自适应](Sources/DogSCApp/MediaEngine/AudioLoudnessAnalyzer.rs)对原始录制轨进行测量，预览与导出共享增益。初次分析完成前预览使用原音量。后加音乐与音效保持用户设置的音量。提示音由 Rust 合成，验证使用虚拟声卡。

## 录制

| 模块 | 已实现和验证的行为 | 已知区别 |
| --- | --- | --- |
| [录制条](Sources/DogSCApp/Capture/GpuiRecorder.rs) | 屏幕、窗口、区域、设备及相机模式。支持 H.264、HEVC 与 ProRes 422 主视频，原始、最高 4K 或最高 1080p，可选倒计时及 30/60 帧，支持暂停、继续、标记、收起和深浅色。测试检查菜单、区域选择和从录制进入编辑器。可用 Esc 关闭选项。 | 可填写文字标记、暂停续录、回看片段和撤销回收。设备选择器有 44 列波形，录制条有四柱电平。私有 PulseAudio 测试覆盖静音、切换、拔除和释放。动态过渡、浮层定位和真实设备增益仍需核对。 |
| [窗口和指针](Sources/DogSCApp/Capture) | Xorg 用 XComposite 隔离窗口。测试移动目标窗口再覆盖其他窗口，检查解码后的成片。指针轨迹和点击可分别关闭，可调光标大小、静止隐藏和点击反馈。 | 无 Wayland 门户。未覆盖全部光标主题。 |
| [桌面过滤](Sources/DogSCApp/Capture/CaptureSurfaceFilter.rs) | 对整屏、区域录制，仅在开启隐藏桌面图标或程序坞时按 X11 窗口层叠关系和轮廓用纯色遮住桌面、程序坞及录制条；全部关闭时走 `x11grab`。校验录制条、前景应用、切换工作区、最小化及成片像素。 | 隐藏桌面图标也会隐藏壁纸。遮住的区域不会还原下方窗口，未声明的面板及透明区域可能仍有内容；关闭两个选项后若手动恢复录制条可能入镜。 |
| [键盘提示](Sources/DogSCApp/Capture/RecordingKeyboardHints.rs) | 默认关闭。可在被录入的 DogSC 编辑器内标记输入、复制、粘贴、保存等活动。支持读取已有 Mac 工程中的活动。 | 不跟踪外部应用或系统输入，不能自动在视频演示的 DogMD 等第三方应用中生成提示。输入活动按上屏时间记录，输入法一次提交多个字时只生成一次。 |
| [录音和相机](Sources/DogSCApp/Capture/CameraBeauty.rs) | PulseAudio 监听源、麦克风和 V4L2。预览与录制共用镜像开关。各录制模式支持提词器，可调字号、滚速和透明度。支持基础磨皮、美白。 | 设备必须提供 Linux 视频输入。没有苹果移动设备原生直连、按应用隔离音频或 Vision 人脸处理。启用美颜后效果会写入相机素材。测试用了私有音频设备和合成视频。 |
| [恢复](Sources/DogSCApp/Persistence/RecordingRecoveryJournal.rs) | 暂停结束当前片段，继续录制写入独立素材目录。恢复命令根据日志合并可读片段并找回标记，重复恢复不会追加两遍。 | 未落盘的编辑和损坏视频中的丢失帧无法恢复。 |

## 剪辑与导出

| 模块 | 已实现和验证的行为 | 已知区别 |
| --- | --- | --- |
| [主轨](Sources/RecorderCore/ProjectTimelineEditing.rs)与[时间线](Sources/DogSCApp/Editor/Timeline) | 分割、修剪、重排、变速、定格、标记和锁定。Ctrl 或 Shift 多选、空白框选、时间尺选区、成组复制粘贴、移动、删除及撤销。支持片段右键菜单、主轨波形、音频分离和 720p 临时预渲染。区间标记支持循环、磁吸与跨剪点预览。普通视频和有占位视频的图片可作为主轨插入素材，保留独立时钟和卡片外观。测试覆盖 100 次剪切、关联轨道联动和跨批次保持时长。 | 多选剪贴板只保留在当前工程会话内。暂未支持任意 HTML 主轨片段和全部逐段场景。 |
| [画布与叠加](Sources/DogSCApp/Editor/Canvas) | 原片八点裁切、六种比例、边距、单段或整份录制、图片、图案、圆角、阴影、外框和场景预设。自适应画布随主素材裁切变化，边距在画布内部。另有收起两侧与专注预览两种布局。相机支持多种外形、全屏、镜像及对焦裁切。图片及静音视频可叠加。测试检查视频独立时钟、透明度及裁切。 | 不支持画中画视频音轨分离。柔化和聚光会随画面变化。柔化不保证隐私信息完全不可辨认，分享前请复核导出文件。 |
| [运镜](Sources/RecorderCore/AutoZoomPlanner.rs)和[景深](Sources/DogSCApp/Export/ScreenOpticsRenderer.rs) | 点击自动取景会保留手动镜头。支持 3D 旋转、透视和推进，景深、暗角及多种镜头质感。测试检查转场、复位、音画时间、取消时清理临时文件。 | Rust CPU 渲染近似原版效果。没有全部自定义曲线及 3D 自动跟随。部分效果导出使用 FFV1 无损临时轨，会额外占用磁盘。 |
| [标题和动效](Sources/DogSCApp/MediaEngine/HTMLMotion.rs) | 文字、色彩、四种排版，贴图支持淡化、弹出、八向滑动和三种曲线。可读入带 `dogsc-params` 的单标题 HTML，转换为可编辑标题。[示例](Tests/DogSCAppTests/HTMLMotionTests.rs)覆盖参数、修改、撤销和重开。 | 解析器只读约定格式的数据，拒绝执行脚本、外部资源及任意 CSS。没有完整网页动效和全部贴图衔接。 |
| [按键](Sources/RecorderCore/KeyboardHints.rs) | 从画布点选后展开按键轨。可调整大小、透明度、分割和修剪范围，独立控制可见性、打字声和四种音色。预览和导出均支持提示淡入淡出及避让字幕。[测试样片](docs/images/keyboard.mp4)采用模拟活动。 | 字体由 Pango 渲染，毛玻璃效果由本地模糊实现。提示按上游样式保留 ⌘ 符号，Linux 实际使用 Ctrl。 |
| [字幕](Sources/DogSCApp/Editor/Inspector/GpuiSubtitleInspector.rs) | 双语 SRT 导入、编辑、拆分、导出与烧录。左右面板同步，支持字号、颜色、底框、位置及五个入场选项。Pango 负责预览和导出排版。 | 样式全片共用。支持按成片音频的声学活动区间校时、整理、自动分行与应用前预览。未逐词匹配语音内容。实际字体随系统变化。 |
| [声音](Sources/RecorderCore/ProjectTimeline.rs) | 全片和片段可分别调节系统声和麦克风音量、静音。支持音乐、音效、旁白、变速和淡入淡出。追加工程保留原片段音量与静音状态，目标静音优先。 | 只复用了部分原版点击和运镜音色。 |
| [导出](Sources/DogSCApp/Export/VideoExporter.rs) | 导出设置可保存到工程或设为新项目默认。支持 H.264 或 HEVC 视频、M4A 音频和 SRT。可导出整片或当前片段。短样片在 3840 × 2160、60 fps 下导出并逐帧解码 15 帧。 | 未验证长时间 4K 录制或导出吞吐量。可选空闲时每 10 秒分段预渲染，缓存只存视频，音频独立合成。磁盘可用空间不足 8 GiB 时回退到普通导出。 |

## 工程与助手

- [工程格式](Sources/DogSCApp/Persistence/ProjectStore.rs)支持第 23–28 版中的一部分字段。Linux 新建工程使用版本 28 和 `dogscLinux` 扩展。对 Mac 工程的修改写入 `linux.json`，保留原始 `project.json`。再次打开优先读 Linux 副本，Mac 后续编辑不会自动合并。请在副本上检查声音、遮罩及裁切。
- 多来源工程支持导入工程内部媒体。相机、麦克风和指针可根据时间偏移、速率和锚点校正。测试使用手写清单及合成素材。支持主素材、额外素材及片段独立裁切。双色素材保存重开后解码 30 帧，分别核对两段画面。Mac 主轨插入媒体、独立场景、自定义相机内容裁切及部分相机动画仍有不支持的字段。未在 Mac 实机完成往返验收。
- [本地转写](Sources/DogSCApp/MediaEngine/Transcription.rs)需要 whisper.cpp 的 `whisper-cli` 和模型。包内不含模型。测试用替身程序验证音频、参数、取消和字幕写入，不衡量识别质量。
- [剪辑助手](Sources/DogSCApp/Agent/GpuiAssistant.rs)以内嵌侧栏展示对话、操作记录、变更摘要和撤销，本机可结合字幕中的独立语气词、相邻重录和录制点击生成组合建议，支持逐条定位和整轮预览。没有进行语义口误或无声停顿推断。也可通过 Codex 或 Claude Code 客户端生成计划，确认后修改时间线。[AI 设置](Sources/DogSCApp/Agent/AppSettingsAIPage.rs)支持模型选择和上下文开关。Antigravity 和 OpenCode 可以复制 MCP 配置，不直接修改外部工具。测试未调用在线账号，未覆盖全部视听分析和多轮工作过程。
- [MCP](Sources/DogSCMCP/main.rs)提供部分上游工具，实际名单以 `tools/list` 为准。标记可返回区间和重复出现的位置。同一帧的相同请求可重试，不改动撤销历史。独立会话锁定工程并即时保存。连接已打开的剪辑台时通过本机 Unix 套接字进入编辑器的撤销历史，提交时自动保存。

## 验收

构建与命令见[运行说明](README.md#验证)。像素对照只覆盖原版 C 与 Rust 的位平面重排、差分及透明度判断。安装包在临时目录解包，以虚拟桌面执行录制、导出、解码、打开工程及实时 MCP 查询。实机多屏、真实麦克风、摄像头与采集卡、长片同步、真实语音模型和 Mac 工程往返仍需单独验收。
