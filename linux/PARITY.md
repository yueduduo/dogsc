# Ubuntu 20.04 与 macOS 版对照

基准为 [DogSC v0.4.3](../README.md) 的 Swift 源码、两张上游演示图和[视频中的页面与交互](docs/video/README.md)。Linux 客户端使用 Rust、GPUI、X11、GStreamer 和 FFmpeg。以下结果限于 Ubuntu 20.04 x86-64 的自动化测试。尚未用同一份素材在两台实机逐帧比对。

## 界面与代码

- [布局](Sources/DogSCApp/Editor/Shell/GpuiPanelLayout.rs)支持左右和上下拖动、双击恢复、独立的界面缩放和高分屏图标。已在虚拟显示器测试 1280 × 720、1920 × 1080、2560 × 1440、3840 × 2160 和不同缩放比例。极小桌面会自动缩小界面。多显示器热插拔及不同 DPI 显示器之间的移动未在实机验证。
- 素材库由 [GpuiLibrary.rs](Sources/DogSCApp/Editor/Library/GpuiLibrary.rs) 管理，字幕和标题分别对应 [GpuiSubtitleInspector.rs](Sources/DogSCApp/Editor/Inspector/GpuiSubtitleInspector.rs) 与 [GpuiTitleInspector.rs](Sources/DogSCApp/Editor/Inspector/GpuiTitleInspector.rs)。
- 左下角可切换录制条，或从[最近项目](Sources/DogSCApp/Editor/Library/GpuiRecentProjects.rs)打开独立工程、将原片导入素材库。项目卡片目前显示静态缩略图。后台导出时关闭工程会先询问是否停止导出。
- [XIM 输入适配](Support/xim-ctext/lib.rs)用于接收 IBus 的 GB2312 预编辑和上屏数据。实测工程改名、拼音输入、全角标点和助手输入。未涵盖全部输入法、字符集和候选面板。

- 在浏览器打开[本地截图对照](docs/compare.html)。左侧取自上游 2340 × 1530 截图，右侧取自 Ubuntu 上实际运行的 GPUI 窗口。两边按 1170 × 765 的逻辑尺寸显示。项目时长、播放头和字幕选中位置一致，视频内容不同。离线对照页依赖仓库里的两张图。
- [GPUI 窗口测试](Tools/GpuiCheck.rs)在独立桌面打开实际程序，使用 X11 事件点击字幕、助手、应用、撤销和外观设置。[图标报告](docs/icons.html)从 2340 × 1530 两倍截图测量 59 个区域的实际笔画尺寸、中心偏移和灰度轮廓相似度。报告只覆盖这些区域。主程序从 [GpuiWorkspace.rs](Sources/DogSCApp/Editor/GpuiWorkspace.rs) 启动，旧 GTK 代码留作回归测试与共享的媒体处理实现。
- `linux/Sources` 复用五个上游模块名和全部子目录。[目录检查](Tests/RecorderCoreTests/ProjectTests.rs) 会核对每个目录中的实现。职责相近的 Swift 文件合并为 Rust 模块。图标、字体及授权、英文词表和交互音效共用原版资源。GPUI 界面当前以中文为主。未移植 Sparkle 更新。

## 录制

| 模块 | 已实现和验证的行为 | 已知区别 |
| --- | --- | --- |
| [录制条](Sources/DogSCApp/Capture/GpuiRecorder.rs) | 屏幕、窗口、区域、设备及相机模式。可选倒计时及 30/60 帧，支持暂停、继续、标记、收起和深浅色。测试检查菜单、区域选择和从录制进入编辑器。可用 Esc 关闭选项。 | 可填写文字标记、暂停续录、回看片段和撤销回收。录制条的动态过渡、浮层定位和实机音量显示仍需逐一对照。 |
| [窗口和指针](Sources/DogSCApp/Capture) | Xorg 用 XComposite 隔离窗口。测试移动目标窗口再覆盖其他窗口，检查解码后的成片。指针轨迹和点击可分别关闭，可调光标大小、静止隐藏和点击反馈。 | 无 Wayland 门户。整屏及区域会录入范围内的可见浮层。未实现通用按键轨道、打字音效和全部光标主题。 |
| [录音和相机](Sources/DogSCApp/Capture/CameraBeauty.rs) | PulseAudio 监听源、麦克风和 V4L2。预览与录制共用镜像开关。各录制模式支持提词器，可调字号、滚速和透明度。支持基础磨皮、美白。 | 设备必须提供 Linux 视频输入。没有苹果移动设备原生直连、按应用隔离音频、ProRes 录制或 Vision 人脸处理。启用美颜后效果会写入相机素材。测试用了私有音频设备和合成视频。 |
| [恢复](Sources/DogSCApp/Persistence/RecordingRecoveryJournal.rs) | 暂停结束当前片段，继续录制写入独立素材目录。恢复命令根据日志合并可读片段并找回标记，重复恢复不会追加两遍。 | 未落盘的编辑和损坏视频中的丢失帧无法恢复。 |

## 剪辑与导出

| 模块 | 已实现和验证的行为 | 已知区别 |
| --- | --- | --- |
| [主轨](Sources/RecorderCore/ProjectTimelineEditing.rs)与[时间线](Sources/DogSCApp/Editor/Timeline) | 分割、修剪、重排、变速、定格、复制粘贴、标记、锁定、撤销和重做。支持片段右键菜单、主轨波形、音频分离和 720p 临时预渲染。测试覆盖 100 次剪切、关联轨道联动和跨批次保持时长。 | 未覆盖原版全部多选、范围标记和逐片段场景。 |
| [画布与叠加](Sources/DogSCApp/Editor/Canvas) | 画幅、裁切、边距、图片、图案、圆角、阴影、外框和可存取的场景预设。相机支持多种外形、全屏、镜像及对焦裁切。图片及静音视频可叠加。测试检查视频独立时钟、透明度及裁切。 | 不支持画中画视频音轨分离。柔化和聚光会随画面变化。柔化不保证隐私信息完全不可辨认，分享前请复核导出文件。 |
| [运镜](Sources/RecorderCore/AutoZoomPlanner.rs)和[景深](Sources/DogSCApp/Export/ScreenOpticsRenderer.rs) | 点击自动取景会保留手动镜头。支持 3D 旋转、透视和推进，景深、暗角及多种镜头质感。测试检查转场、复位、音画时间、取消时清理临时文件。 | Rust CPU 渲染近似原版效果。没有全部自定义曲线及 3D 自动跟随。部分效果导出使用 FFV1 无损临时轨，会额外占用磁盘。 |
| [标题和动效](Sources/DogSCApp/MediaEngine/HTMLMotion.rs) | 文字、色彩、四种排版，贴图支持淡化、弹出、八向滑动和三种曲线。可读入带 `dogsc-params` 的单标题 HTML，转换为可编辑标题。[示例](Tests/DogSCAppTests/HTMLMotionTests.rs)覆盖参数、修改、撤销和重开。 | 解析器只读约定格式的数据，拒绝执行脚本、外部资源及任意 CSS。没有完整网页动效和全部贴图衔接。 |
| [字幕](Sources/DogSCApp/Editor/Inspector/GpuiSubtitleInspector.rs) | 双语 SRT 导入、编辑、拆分、导出与烧录。左右面板同步，支持字号、颜色、底框、位置及五个入场选项。Pango 负责预览和导出排版。 | 样式全片共用。尚未实现语音强制对齐。实际字体随系统变化。 |
| [声音](Sources/RecorderCore/ProjectTimeline.rs) | 全片和片段可分别调节系统声和麦克风音量、静音。支持音乐、音效、旁白、变速和淡入淡出。追加工程保留原片段音量与静音状态，目标静音优先。 | 只复用了部分原版点击和运镜音色。 |
| [导出](Sources/DogSCApp/Export/VideoExporter.rs) | H.264 或 HEVC 视频、M4A 音频和 SRT。可导出整片或当前片段。短样片在 3840 × 2160、60 fps 下导出并逐帧解码 15 帧。 | 未验证长时间 4K 录制或导出吞吐量。没有移植全部后台预渲染和跨导出缓存。 |

## 工程与助手

- [工程格式](Sources/DogSCApp/Persistence/ProjectStore.rs)支持第 23–28 版中的一部分字段。Linux 新建工程使用版本 28 和 `dogscLinux` 扩展。对 Mac 工程的修改写入 `linux.json`，保留原始 `project.json`。再次打开优先读 Linux 副本，Mac 后续编辑不会自动合并。请在副本上检查声音、遮罩及裁切。
- 多来源工程支持导入工程内部媒体。相机、麦克风和指针可根据时间偏移、速率和锚点校正。测试使用手写清单及合成素材。主轨插入媒体、独立场景、部分裁切及相机动画等会被拒绝，未在 Mac 实机完成往返验收。
- [本地转写](Sources/DogSCApp/MediaEngine/Transcription.rs)需要 whisper.cpp 的 `whisper-cli` 和模型。包内不含模型。测试用替身程序验证音频、参数、取消和字幕写入，不衡量识别质量。
- [剪辑助手](Sources/DogSCApp/Agent/GpuiAssistant.rs)以内嵌侧栏展示对话、操作记录、变更摘要和撤销，支持本地建议和通过 Codex 或 Claude Code 客户端生成计划，确认后修改时间线。Antigravity 仅提供手动 JSON 交换。测试未调用在线账号，未覆盖全部视听分析和多轮工作过程。
- [MCP](Sources/DogSCMCP/main.rs)提供部分上游工具，实际名单以 `tools/list` 为准。独立会话锁定工程并即时保存。连接已打开的剪辑台时通过本机 Unix 套接字进入编辑器的撤销历史，提交时自动保存。

## 验收

构建与命令见[运行说明](README.md#验证)。像素对照只覆盖原版 C 与 Rust 的位平面重排、差分及透明度判断。安装包在临时目录解包，以虚拟桌面执行录制、导出、解码、打开工程及实时 MCP 查询。实机多屏、真实麦克风、摄像头与采集卡、长片同步、真实语音模型和 Mac 工程往返仍需单独验收。
