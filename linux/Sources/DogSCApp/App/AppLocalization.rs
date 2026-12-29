//! GPUI strings and live GTK localization. Only presentation properties change. The model,
//! project names, editable content, device identifiers and filenames stay intact.
use gtk::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
    time::Duration,
};

static ENGLISH: AtomicBool = AtomicBool::new(false);
static STRINGS: OnceLock<HashMap<String, String>> = OnceLock::new();

fn catalog() -> &'static HashMap<String, String> {
    STRINGS.get_or_init(|| {
        let mut map = HashMap::new();
        for line in include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../Resources/en.lproj/Localizable.strings"
        ))
        .lines()
        {
            let Some((key, value)) = line.trim().trim_end_matches(';').split_once(" = ") else {
                continue;
            };
            // Quoted strings in the bundled Apple catalog use JSON escapes.
            if let (Ok(key), Ok(value)) = (
                serde_json::from_str::<String>(key),
                serde_json::from_str::<String>(value),
            ) {
                map.insert(key, value);
            }
        }
        for (k, v) in LINUX.lines().filter_map(|line| line.split_once('=')) {
            map.insert(k.into(), v.into());
        }
        map
    })
}

fn translate(s: &str) -> String {
    translate_part(s, 0)
}

fn translate_part(s: &str, depth: u8) -> String {
    if depth >= 8 || s.is_ascii() || s.starts_with('/') {
        return s.to_owned();
    }
    let translate = |part: &str| translate_part(part, depth + 1);
    if let Some(value) = catalog().get(s) {
        return value.clone();
    }
    if let Some(rest) = s.strip_prefix("<span ") {
        if let Some((style, key)) = rest.strip_suffix("</span>").and_then(|s| s.split_once('>')) {
            if let Some(v) = catalog().get(key) {
                return format!("<span {style}>{}</span>", glib::markup_escape_text(v));
            }
        }
        return s.into();
    }
    if s.contains('\n') {
        return s.split('\n').map(translate).collect::<Vec<_>>().join("\n");
    }
    for sep in [" · ", "  "] {
        if s.contains(sep) {
            return s.split(sep).map(translate).collect::<Vec<_>>().join(sep);
        }
    }
    let trimmed = s.trim();
    if s != trimmed && !trimmed.is_empty() {
        return s.replacen(trimmed, &translate(trimmed), 1);
    }
    if let Some(t) = s
        .strip_prefix("剪掉 ")
        .and_then(|v| v.strip_suffix(" 之前"))
    {
        return format!("Trim before {t}");
    }
    if let Some(t) = s
        .strip_prefix("在 ")
        .and_then(|v| v.strip_suffix(" 秒添加标记"))
    {
        return format!("Add marker at {t} s");
    }
    if let Some(t) = s.strip_prefix("第 ").and_then(|v| v.strip_suffix(" 项")) {
        return format!("Edit {t}");
    }
    for prefix in [
        "＋ ",
        "■ ",
        "● ",
        "选择 ",
        "删除",
        "添加本地",
        "本地",
        "发送给 ",
        "系统默认",
        "跟随录制条",
        "标记 ",
        "准备 ",
        "已连接 Xorg 桌面 ",
        "剪掉 ",
        "缩放 ",
        "聚光 ",
        "柔化 ",
        "成片 ",
        "贴图 ",
    ] {
        if let Some(rest) = s.strip_prefix(prefix).filter(|r| !r.is_empty()) {
            let key = prefix.trim_end();
            let label = catalog().get(key).map_or(key, String::as_str);
            return format!("{label} {}", translate(rest));
        }
    }
    for (suffix, en) in [
        (" (秒)", " (s)"),
        (" (%)", " (%)"),
        (" (px)", " (px)"),
        (" 秒", " s"),
        (" 段镜头", " zooms"),
        (" 条字幕", " captions"),
        (" 条", " cues"),
        (" 之前", " and earlier"),
        ("（未安装）", " (not installed)"),
    ] {
        if let Some(rest) = s.strip_suffix(suffix) {
            return format!("{}{en}", translate(rest));
        }
    }
    if let Some(t) = s.strip_prefix("第 ").and_then(|v| v.strip_suffix(" 段")) {
        return format!("Clip {t}");
    }
    s.to_owned()
}

/// Use at drawing time for text drawn directly on Cairo surfaces.
pub fn text(key: &str) -> String {
    if ENGLISH.load(Ordering::Relaxed) {
        translate(key)
    } else {
        key.to_owned()
    }
}

#[derive(Default)]
struct Binding {
    original: String,
    displayed: String,
}

impl Binding {
    fn update(&mut self, value: &str, tooltip: bool) -> Option<String> {
        if self.displayed != value {
            self.original = value.to_owned();
        }
        self.displayed = text(&self.original);
        if tooltip {
            self.displayed = crate::editor::shortcuts::hint(&self.displayed);
        }
        (self.displayed != value).then(|| self.displayed.clone())
    }
}

type Property = (&'static str, RefCell<Binding>);
struct Watch {
    widget: glib::WeakRef<gtk::Widget>,
    properties: Vec<Property>,
}

impl Watch {
    fn update(&self, w: &gtk::Widget) {
        for (key, binding) in &self.properties {
            let value = w.property::<Option<String>>(key).unwrap_or_default();
            let change = binding.borrow_mut().update(&value, *key == "tooltip-text");
            if let Some(new) = change {
                w.set_property(key, new);
            }
        }
    }
}

thread_local! {
    static WATCHES: RefCell<HashMap<usize,Rc<Watch>>> = RefCell::new(HashMap::new());
    static INSTALLED: Cell<bool> = const {Cell::new(false)};
}

fn watch(w: &gtk::Widget) {
    let id = w.as_ptr() as usize;
    let known = WATCHES.with(|all| {
        all.borrow()
            .get(&id)
            .and_then(|s| s.widget.upgrade())
            .is_some()
    });
    if known {
        return;
    }
    let mut keys = vec!["tooltip-text"];
    if w.is::<gtk::Window>() {
        keys.push("title");
    } else if w.is::<gtk::Button>()
        || (w.is::<gtk::Label>() && !w.style_context().has_class("project-title"))
    {
        keys.push("label");
    } else if w.is::<gtk::Entry>() {
        keys.push("placeholder-text");
    } else if w.is::<gtk::ProgressBar>() {
        keys.push("text");
    } else if let Some(combo) = w.downcast_ref::<gtk::ComboBoxText>() {
        // Localize the cell, not the backing store: IDs and active_text()
        // remain suitable for device selection, numeric parsing and settings.
        for cell in combo.cells() {
            if cell.is::<gtk::CellRendererText>() {
                combo.set_cell_data_func(
                    &cell,
                    Some(Box::new(|_, cell, model, row| {
                        if let Ok(label) = model.value(row, 0).get::<String>() {
                            cell.set_property("text", text(&label));
                        }
                    })),
                );
            }
        }
        combo.queue_resize();
    }
    let state = Rc::new(Watch {
        widget: w.downgrade(),
        properties: keys
            .into_iter()
            .map(|key| (key, RefCell::default()))
            .collect(),
    });
    for &(key, _) in &state.properties {
        let weak = Rc::downgrade(&state);
        w.connect_notify_local(Some(key), move |w, _| {
            if let Some(state) = weak.upgrade() {
                state.update(w);
            }
        });
    }
    WATCHES.with(|all| all.borrow_mut().insert(id, state.clone()));
    state.update(w);
}

fn visit(w: &gtk::Widget) {
    if w.is::<gtk::FileChooserWidget>()
        || w.is::<gtk::FileChooserButton>()
        || w.is::<gtk::TextView>()
    {
        return;
    }
    // Custom media rows also hold literal subtitle text and marker names.
    // Only their generated main-track labels use the clip-number format.
    if let Some(b) = w.downcast_ref::<gtk::Button>() {
        if (b.style_context().has_class("item") || b.style_context().has_class("selected"))
            && b.label().is_some_and(|s| s.is_empty())
            && !b
                .tooltip_text()
                .is_some_and(|t| t.contains("    第 ") && t.contains(" 段   "))
        {
            return;
        }
    }
    watch(w);
    if w.is::<gtk::ComboBoxText>()
        || w.downcast_ref::<gtk::Button>()
            .is_some_and(|b| b.label().is_some_and(|s| !s.is_empty()))
    {
        return;
    }
    if let Some(c) = w.downcast_ref::<gtk::Container>() {
        c.forall(visit);
    }
}

fn discover() {
    WATCHES.with(|all| {
        all.borrow_mut()
            .retain(|_, entry| entry.widget.upgrade().is_some())
    });
    for window in gtk::Window::list_toplevels() {
        visit(&window);
    }
}

/// 0 follows the system, 1 forces Simplified Chinese, 2 forces English.
/// GPUI repaints views itself and never needs to discover GTK widgets.
pub fn set_language(index: u32) {
    let english = match index {
        1 => false,
        2 => true,
        _ => !glib::language_names()
            .first()
            .is_some_and(|l| l.starts_with("zh")),
    };
    ENGLISH.store(english, Ordering::Relaxed);
}

pub fn apply(index: u32) {
    set_language(index);
    refresh();
}

pub(crate) fn refresh() {
    discover();
    let watches = WATCHES.with(|all| all.borrow().values().cloned().collect::<Vec<_>>());
    for state in watches {
        if let Some(w) = state.widget.upgrade() {
            state.update(&w);
            if w.is::<gtk::ComboBoxText>() {
                w.queue_resize();
            }
            if w.is::<gtk::DrawingArea>() {
                w.queue_draw();
            }
        }
    }
}

/// GTK has no app-wide signal for new popovers, internal or packed children.
/// Discover only new widgets periodically. Existing bindings update on notify.
pub fn install(index: u32) {
    apply(index);
    if !INSTALLED.with(|v| v.replace(true)) {
        glib::idle_add_local_once(discover);
        glib::timeout_add_local(Duration::from_millis(180), || {
            discover();
            glib::ControlFlow::Continue
        });
    }
}

// Linux-specific wording and shortcuts take precedence over Mac labels.
const LINUX: &str = r#"
关于 DogSC=About DogSC
部分编辑器和录制条文字仍为简体中文。=Some editor and recorder labels are still in Simplified Chinese.
点击文件夹名称可输入路径。留空可恢复默认位置或取消关联素材库。=Click the folder name to edit its path. Clear it to reset or unlink.
请输入绝对路径=Enter an absolute path
无法打开文件夹=Could not open folder
项目目录需要写入权限=The projects folder must allow writing
素材库目录需要读取权限=The library folder must allow reading
无法保存素材库位置=Could not save the library location
文件选择器不可用，请点击文件夹名称输入路径=File picker unavailable. Click the folder name to enter a path.
选择…=Choose…
更新记录=Release Notes
上游版本信息，Linux 版需手动更新=Upstream releases. Update Linux builds manually.
查看=View
查看上游使用指南=Read the upstream guide
录制编码=Recording Encoder
个输入=inputs
FFmpeg 缺少 x11grab=FFmpeg lacks x11grab
FFmpeg 缺少 PulseAudio=FFmpeg lacks PulseAudio
FFmpeg 缺少 V4L2=FFmpeg lacks V4L2
请检查 FFmpeg、编码器与 setpriv=Check FFmpeg, the encoder and setpriv
请使用 Xorg 会话并检查 X11 授权=Use an Xorg session with X11 access
可用=Available
不可用=Unavailable
重新检查=Check Again
检查本机录制接口和设备访问权限，不启动摄像头或麦克风。=Checks capture interfaces and permissions without activating your camera or microphone.
导入 HTML 标题…=Import HTML Title…
预览标题=Preview Title
仅支持单个纯文本标题和 dogsc-params 数据。无法导入脚本、样式表或外部资源。=One plain-text title and dogsc-params only. Scripts, stylesheets and external resources are unsupported.
请选择不超过 64 KiB 的 .html 或 .dmhtml 本地文件=Choose a local .html or .dmhtml file up to 64 KiB.
HTML 标题需为 64 KiB 以内的 UTF-8 文件=HTML titles must use UTF-8 and fit within 64 KiB.
data-param 未匹配到标题参数=No title parameter matches data-param.
请将 dogsc-duration 设为 0.05 到 3600 秒=Set dogsc-duration between 0.05 and 3600 seconds.
标题动画时长不能超过 60 秒=Title transitions cannot exceed 60 seconds.
全片设置=Project Settings
图层=Layers
返回素材=Back to Media
收起面板=Collapse Panel
贴图和标题=Stickers and Titles
3D 运镜=3D Motion
视频叠加=Video Overlay
拖动时间线=Pan Timeline
分割工具=Blade Tool
主轨画面=Main Video
配乐轨道=Music Track
按帧吸附=Snap to Frames
显示全部轨道=Show All Tracks
添加运镜=Add Motion
最小化=Minimize
最大化或还原=Maximize or Restore
画面=Video
定格 (秒)=Hold (s)
定格一帧=Freeze Frame
正在生成定格画面=Creating freeze frame
合并离播放头最近的切口，需同一素材连续且倍速相同=Join the nearest cut when both clips are continuous and have the same speed.
单个窗口=Window
整块屏幕=Entire Screen
自选区域=Selected Area
摄像头已断开=Camera disconnected
等待摄像头画面超时=Camera timed out
编辑摄像头样式…=Camera Style…
水平镜像=Mirror
光圈 (倍)=Aperture
白框=White Border
棱镜=Prism
微距=Macro
角度 (°)=Angle (°)
样式=Style
鼠标指针=Pointer
鼠标点击=Clicks
显示指针=Show Pointer
点击时按下指针=Press pointer on click
大小 (倍)=Size (×)
圆角白箭头=Round White Arrow
圆角黑箭头=Round Black Arrow
张开手掌=Open Hand
抓取手势=Closed Hand
文本光标=Text Cursor
应用鼠标样式=Apply Pointer
还原默认指针=Reset Pointer
此项目没有独立鼠标轨迹=This project has no separate pointer track
点击效果=Click Effect
点击音色=Click Sound
请选择点击音色=Select a click sound
清脆按键=Crisp
轻柔按键=Soft
试听点击=Preview Click
试听运镜=Preview Motion
应用操作音效=Apply Sounds
在播放头添加标题，已有标题可在贴图中编辑=Insert a title at the playhead. Edit existing titles under Stickers.
已显示全部轨道=All tracks visible
已解锁全部轨道=All tracks unlocked
已解除轨道锁定=Track unlocked
已锁定轨道，关联剪辑也会保留此轨道内容=Track locked. Linked edits will preserve this track.
已隐藏轨道，成片内容保留。点击顶部眼睛图标显示全部。=Track hidden in the editor. Click the eye icon to show all tracks.
点击锁保护轨道，点击顶部锁全部解锁。拖动标尺定位，双击标记，右键移除标记。拖动片段两端修剪，Shift+拖动画面片段调整顺序。Ctrl+滚轮缩放。=Lock individual tracks or use the top lock to unlock all. Drag to seek, double-click to mark, right-click to remove. Drag edges to trim, Shift+drag to reorder and Ctrl+scroll to zoom.
已复制片段及关联轨道 · Ctrl+V 粘贴到当前片段后=Clip and linked tracks copied · Ctrl+V pastes after this clip
已复制所选内容 · 移动播放头后按 Ctrl+V 粘贴=Selection copied · Move the playhead and press Ctrl+V to paste
松开应用，Esc 取消=Release to apply, Esc to cancel
Ctrl+回车应用当前字幕=Ctrl+Enter applies this caption
回车应用当前字幕=Enter applies this caption
字幕开始时间需要早于结束时间。=The caption must start before it ends.
已保存画布、画中画、背景、鼠标样式与录音音量预设。=Canvas, overlay, background, cursor and audio preset saved.
依据本地点击重新生成自动缩放，保留手动缩放=Rebuild automatic zooms from local clicks. Keep manual zooms.
全部替换字幕=Replace All Subtitles
当前是示例计划。点击预览即可检查变更，取消将保留原工程。=This is a sample plan. Preview changes or cancel to keep the original project.
计划已更改，请重新预览。=Plan changed. Preview it again before applying.
请先填写剪辑要求=Enter your editing request first.
计划超过 256 KiB，请分次编辑=Plan exceeds 256 KiB. Split your edits into batches.
计划需要 1–64 项编辑=A plan needs 1 to 64 edits.
计划只允许编辑操作=Only editing operations are allowed.
编辑计划格式有误=Invalid edit plan
未发现独立语气词或相邻重复句。可先识别或导入字幕=No isolated fillers or repeated lines found. Try transcribing or importing subtitles.
没有可应用的变化。自动缩放需有可用的点击数据=No changes. Auto zoom requires recorded clicks.
正在本地检查…=Checking locally…
正在等待客户端返回计划… 可取消并关闭。=Waiting for a plan. Cancel to stop and close.
生成计划意外中断=Plan generation interrupted
请求已复制。请将助手返回的 JSON 粘贴到计划框，再点击预览。=Request copied. Paste the returned JSON into the plan box and click Preview.
项目已更改，请重新打开 AI 剪辑。=The project changed. Reopen AI Editing.
剪切范围超出时间线、过短或重叠=Cut ranges overlap, are too short or extend beyond the timeline.
不能删除最后一段视频=You must keep at least one clip.
AI 请求超时=AI request timed out
AI 客户端没有返回有效的文本计划=The client returned an invalid or empty plan.
快捷键冲突=Shortcut in use
点击快捷键，再按新的组合。Esc 取消录入。=Click a shortcut and press a new combination. Esc cancels.
请按新的快捷键，Esc 取消录入。=Press a new shortcut. Esc cancels.
点击应用保存快捷键。=Click Apply to save your shortcuts.
已取消=Cancelled
上一个标记=Previous Marker
下一个标记=Next Marker
全览=Overview
DogSC · 剪辑台=DogSC · Editor
DogSC · 录制条=DogSC · Recorder
DogSC · 提词器=DogSC · Teleprompter
语言=Language
语言 · Language=Language
简体中文=简体中文
跟随系统=System
跟随系统默认设备=Use System Default
设备=Device
相机=Camera
镜像预览=Mirror Preview
镜像录制画面=Mirror Recording
录入系统鼠标指针=Include System Pointer
记录区域内的鼠标点击并自动运镜=Record clicks and zoom automatically
记录鼠标轨迹，剪辑时可调整指针=Track pointer for editing
开始时最小化录制条（避免录入画面）=Minimize recorder when recording starts
Ctrl + Alt + S   停止录制       Ctrl + Alt + M   添加标记=Ctrl+Alt+S   Stop         Ctrl+Alt+M   Add marker
Ctrl+Alt+S 停止 · Ctrl+Alt+M 标记=Ctrl+Alt+S Stop · Ctrl+Alt+M Mark
全局快捷键已被占用，请用录制条操作=Global shortcuts in use. Use the recording bar.
未检测到可用设备，请连接后重试。=Connect a device and try again.
未找到可录制的目标，请先打开窗口再重试=Open a window to record and try again.
仅采集所选窗口的内容。录制时请保持窗口打开。=Recording this window only. Keep it open during capture.
选择=Select
选择显示器=Select Display
选择录制范围 · 设备模式使用 V4L2 视频采集卡=Recording area · Device mode uses a V4L2 capture card
仅摄像头=Camera Only
摄像头预览=Camera Preview
摄像头画中画=Camera Overlay
提词稿（仅单独录摄像头时显示，留空关闭）=Teleprompter script for camera mode. Leave blank to disable.
视频采集设备=Capture Device
录制设置、打开工程和导入视频=Recording settings, open project or import video
打开工程=Open Project
导入视频=Import Video
打开工程目录=Show Projects Folder
打开工程文件夹=Show Project Folder
恢复中断的录制=Recover Interrupted Recording
恢复 .dogscproject 录制=Recover .dogscproject Recording
打开 .dogscproject 工程目录=Open .dogscproject Folder
导入视频或打开 project.json=Import Video or Open project.json
保存工程到=Save Projects To
工程目录=Project Folder
30 帧 / 秒=30 fps
60 帧 / 秒=60 fps
无倒计时=None
开始录制=Record
停止录制=Stop Recording
标记=Mark
添加标记=Add Marker
最小化录制条=Minimize Recorder
可用快捷键或从任务栏恢复=Restore from the taskbar or with a shortcut
退出 DogSC=Quit DogSC
继续=Resume
准备=Ready
启动中…=Starting…
正在保存…=Saving…
找到摄像头=Camera ready
新手引导=Getting Started
欢迎使用 DogSC=Welcome to DogSC
跳过=Skip
开始使用=Get Started
已连接 Xorg 桌面=Xorg display connected
选择屏幕、窗口或区域，按 Ctrl+R 录制。需要人声、系统声音或摄像头时，分别点亮对应的设备按钮。=Choose a screen, window or area and press Ctrl+R. Turn on the microphone, system audio or camera with their buttons.
录错了也不用停=Keep recording after a mistake
按 Ctrl+Alt+M 留下标记，重新讲一遍。点击会生成自动运镜，可以在录制设置中关闭。按 Ctrl+Alt+S 停止录制。=Press Ctrl+Alt+M to mark a retake. Clicks create automatic zooms, which you can turn off in Recording Settings. Press Ctrl+Alt+S to stop.
剪掉重复的部分=Remove retakes
用空格播放，方向键逐帧检查。移动播放头，在口误开始和结束处各按一次 S，选中中间一段按 D 删除。Ctrl+Z 可以撤销。=Use Space to play and arrow keys to step through frames. Press S at each end of a mistake, select the clip and press D to remove it. Ctrl+Z undoes the cut.
保留工程，导出成片=Save your project and export
按 Ctrl+E 导出成片。工程目录保留原始录制和剪辑记录。分享前请检查画面和音轨，发送导出的视频即可。=Press Ctrl+E to export. The project folder keeps your original recording and edits. Review the picture and sound before sharing the exported file.
确定=OK
修改工程名称=Rename Project
名称不能为空，也不能包含路径。=Enter a name without a path.
删除=Delete
放弃修改=Discard Changes
保存对工程的修改？=Save changes to this project?
导出=Export
导出片段=Export Clip
导出整条时间线=Export Timeline
仅导出当前视频片段=Export Current Clip Only
单独导出此片段=Export This Clip
保存工程=Save Project
深色外观=Dark Mode
播放 / 暂停=Play / Pause
空格=Space
监听音量，仅影响预览=Monitor volume for preview only
静音 / 恢复监听=Mute / Unmute Preview
显示或隐藏左侧面板=Toggle Left Panel
显示或隐藏右侧属性=Toggle Inspector
三分构图参考线，仅在预览显示=Show rule of thirds in preview
展开 / 还原预览区=Expand / Restore Preview
预览播放速度，仅影响监听和预览=Playback speed for preview only
分割=Split
修剪至播放头=Trim Start to Playhead
修剪播放头后=Trim End to Playhead
撤销=Undo
重做=Redo
复制片段=Copy Clip
粘贴片段=Paste Clip
补录旁白=Record Voiceover
显示全部=Fit Timeline
放大时间线=Zoom In
缩小时间线=Zoom Out
时间线缩放=Timeline Zoom
Ctrl+滚轮=Ctrl+Scroll
缩放运镜=Add Zoom
上一处 [=Previous [
下一处 ]=Next ]
左移=Move Left
右移=Move Right
回到开头=Go to Start
此方向没有更多标记。=No more markers in this direction.
单击画面设置运镜焦点 · 画布面板可拖动画中画或 Shift+拖动裁切=Click the preview to set zoom focus. In Canvas, drag the camera overlay or Shift+drag to crop.
拖动标尺定位，双击标记，右键移除标记。拖动片段两端修剪，Shift+拖动画面片段调整顺序。Ctrl+滚轮缩放。=Drag the ruler to seek. Double-click to add a marker or right-click to remove. Drag clip edges to trim, Shift+drag to reorder, Ctrl+scroll to zoom.
空格播放或暂停 · 拖动时间线定位 · ← / → 逐帧检查 · Ctrl+S 保存=Space to play or pause · Drag to seek · ← / → to step · Ctrl+S to save
已应用修改 · Ctrl+Z 撤销 · Ctrl+S 保存=Changes applied · Ctrl+Z to undo · Ctrl+S to save
已应用 MCP 修改 · Ctrl+Z 撤销 · Ctrl+S 保存=MCP changes applied · Ctrl+Z to undo · Ctrl+S to save
已框选区域 · 点击右侧的应用按钮预览效果=Selection ready. Click Apply in the inspector to preview.
已设置焦点 · 点击「应用运镜」保存=Focus selected. Click Apply Zoom to save.
已复制片段与关联的贴图、字幕、标记、运镜及遮罩 · Ctrl+V 粘贴到当前片段后=Clip copied with stickers, subtitles, markers, motion and masks. Ctrl+V pastes after this clip.
请先用 Ctrl+C 复制片段。=Copy a clip with Ctrl+C first.
删除此片段=Delete Clip
应用片段=Apply Clip
导入工程片段=Import Project Clip
选择要导入的 .dogscproject 工程目录=Choose a .dogscproject Folder
添加视频或工程 project.json 到片尾=Append Video or Project Manifest
已保存字幕=Subtitles saved
工程已保存=Project saved
应用裁切=Apply Crop
应用贴图=Apply Sticker
应用运镜=Apply Zoom
应用遮罩=Apply Mask
应用音量=Apply Volume
应用音频片段=Apply Audio Clip
按点击记录生成运镜=Zoom from Clicks
素材没有点击记录，请手动添加运镜。=No clicks recorded. Add motion manually.
遮罩=Mask
倍率=Zoom
倍速=Speed
焦点 X=Focus X
焦点 Y=Focus Y
中心 X=Center X
中心 Y=Center Y
不透明度=Opacity
垂直=Vertical
水平=Horizontal
上=Top
左=Left
宽=Width
高=Height
宽度=Width
速度 (倍)=Speed (×)
缩放=Zoom
强度=Intensity
阴影=Shadow
边距=Padding
边框=Border
边框颜色=Border Color
圆角=Corner Radius
原始帧率=Source Frame Rate
原始画布=Original Canvas
原始画面=Original
画面高度=Height
画布比例应为宽:高，范围 1:10 至 10:1=Enter a width:height ratio from 1:10 to 10:1.
输入画布比例，例如 21:9=Enter an aspect ratio like 21:9
自定义比例…=Custom Ratio…
选择背景图=Choose Background
选择 PNG 或 JPEG 背景图=Choose PNG or JPEG Background
选择 PNG 或 JPEG 图片=Choose PNG or JPEG Image
背景图案=Pattern
图案颜色=Pattern Color
圆点=Dots
渐变=Gradient
浅色网格=Light Grid
蓝色渐变=Blue Gradient
竖屏演示=Portrait Demo
裁切 · Shift + 拖动选区=Crop · Shift+drag to select
屏幕外框=Screen Frame
外框=Frame
浅色窗口=Light Window
深色窗口=Dark Window
浅色浏览器=Light Browser
深色浏览器=Dark Browser
手机=Phone
平板=Tablet
网址=URL
添加 PNG / JPEG=Add PNG / JPEG
添加图片或选择左侧已有贴图=Add an image or select an existing sticker.
拖动贴图移动，拖动空白处框选=Drag a sticker to move it or drag a blank area to select.
拖动画面框选柔化或聚光区域=Drag on the preview to blur or spotlight an area.
聚光 · 压暗选区外部=Spotlight · Dim outside selection
点击预览画面设置焦点=Click to set zoom focus
拖动画面调整区域和位置=Drag on the preview to adjust the area
在预览中拖动调整位置=Drag in the preview to reposition
从播放头添加=Add at Playhead
复制到播放头=Copy to Playhead
全部字幕的样式=Subtitle Style
编辑标题与动画=Edit Title and Animation
编辑贴图动画=Edit Sticker Animation
动画曲线=Easing
入场时长（秒）=In Duration (s)
退场时长（秒）=Out Duration (s)
动画总时长超过片段长度时会按比例缩短。=Animation times scale down to fit the clip.
轻柔=Gentle
迅捷=Fast
淡化=Fade
字形=Font
在播放头添加=Add at Playhead
存为场景预设=Save Scene Preset
删除此预设=Delete Preset
已保存画布、画中画、背景与录音音量预设。=Canvas, overlay, background and audio preset saved.
开始=Start
结束=End
起点=Start
终点=End
时长=Duration
淡入=Fade In
淡出=Fade Out
文件偏移=Source Offset
音量=Volume
系统=System
本地=Local
添加本地=Add Local
跟随录制条=Recorder
系统默认=System Default
独立音轨=Separate Track
删除音频片段=Delete Audio Clip
从片段开头试听混音=Preview Mix from Clip Start
还没有配乐、音效或旁白=No music, effects or voiceovers
开始录音=Record
停止并添加=Stop and Insert
没有可用的麦克风。=No microphone available.
未收到麦克风数据。=No microphone data received.
麦克风已断开。=Microphone disconnected.
请重新选择可用的麦克风。=Select an available microphone.
请先选择片段=Select a clip first
请选择轨道片段=Select a timeline clip
请先选择左侧贴图。=Select a sticker on the left.
请填写字幕文字，或使用删除字幕。=Enter subtitle text or click Delete Subtitle.
输入字幕文字=Enter subtitle
本地语音识别…=Transcribe Locally…
语音语言=Speech Language
本地识别需安装 whisper.cpp 的 whisper-cli，并准备本地模型文件。=Install whisper-cli from whisper.cpp and choose a local model file.
选择 whisper.cpp 本地模型文件=Choose a Local whisper.cpp Model
识别成功后替换已有字幕，可撤销=Replace existing subtitles on success. You can undo this.
自动检测=Detect Automatically
自动匹配=Automatic
中文=Chinese
英语=English
日语=Japanese
韩语=Korean
德语=German
法语=French
西班牙语=Spanish
开始识别=Transcribe
当前时间线没有字幕。=This timeline has no subtitles.
导入 SRT · 替换已有字幕=Import SRT · Replace Subtitles
选择保存位置…=Save As…
另存为新文件=Save As
导出完成=Exported
仅音频=Audio Only
CRF · 越小越清晰=CRF · Lower is sharper
正在取消…=Cancelling…
正在添加视频=Adding video…
正在本地识别语音=Transcribing locally…
AI 剪辑=AI Editing
剪辑要求=Editing Request
例如，移除口误和重复片段，给演示操作加自动缩放=For example, cut retakes and zoom in on each demo.
复制请求=Copy Request
手动 · Antigravity 等=Manual · Antigravity and others
发送给=Send to
附字幕文字和时间=Include subtitles
附点击和自动焦点=Include clicks and focus
发送后，所选客户端可能将要求、时间线和勾选的数据交给在线服务。DogSC 不附带素材文件或路径。返回的计划需确认后才应用。=Your client may send the request, timeline and selected data to an online service. DogSC excludes source files and paths. Review the plan before applying.
可将要求、时间线和勾选的数据复制到剪贴板，自行提交给 Antigravity 等助手。把返回的 JSON 粘贴到下方预览。=Copy the request, timeline and selected data to your clipboard. Send it to an assistant such as Antigravity and paste the returned JSON below.
离线生成计划=Offline suggestions
剪掉=Cut
移除口误=Remove Retakes
自动缩放=Auto Zoom
根据字幕建议剪掉独立的语气词与相邻重复句的前一次录制=Use subtitle timings to remove isolated fillers and repeated takes.
编辑计划 · 可粘贴 JSON 或修改后再预览=Plan · Paste JSON or edit before previewing
变更预览 · 应用后可按 Ctrl+Z 整体撤销=Changes · Ctrl+Z undoes the whole plan
预览计划=Preview Plan
应用计划=Apply Plan
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Command, thread, time::Instant};

    #[test]
    fn mac_catalog_and_linux_shortcuts() {
        assert!(catalog().len() > 4000);
        assert_eq!(translate("保存"), "Save");
        assert_eq!(translate("↗  导出"), "↗  Export");
        assert_eq!(translate("DogSC · AI 剪辑"), "DogSC · AI Editing");
        assert_eq!(
            translate("已连接 Xorg 桌面  1280 × 720"),
            "Xorg display connected  1280 × 720"
        );
        assert_eq!(translate("标记 7"), "Mark 7");
        assert_eq!(translate("开始 (秒)"), "Start (s)");
        assert_eq!(
            translate("工程已保存 · /tmp/保存"),
            "Project saved · /tmp/保存"
        );
        assert_eq!(
            translate("<span size=\"large\">选择录制范围</span>"),
            "<span size=\"large\">Choose what to record</span>"
        );
    }

    #[test]
    fn gtk_switch_keeps_user_data_and_tracks_new_widgets() {
        if env::var_os("DOGSC_LANGUAGE_XVFB").is_none() {
            assert!(Command::new("xvfb-run")
                .arg("-a")
                .arg(format!("/proc/{}/exe", std::process::id()))
                .arg("--exact")
                .arg(thread::current().name().unwrap())
                .arg("--nocapture")
                .env("DOGSC_LANGUAGE_XVFB", "1")
                .env("GDK_BACKEND", "x11")
                .env("NO_AT_BRIDGE", "1")
                .env("GIO_USE_VFS", "local")
                .env("G_DEBUG", "fatal-warnings")
                .status()
                .unwrap()
                .success());
            return;
        }
        gtk::init().unwrap();
        install(1);
        let win = gtk::Window::new(gtk::WindowType::Toplevel);
        win.set_title("DogSC · 录制条");
        let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
        win.add(&row);
        let button = gtk::Button::with_label("暂停");
        button.set_tooltip_text(Some("添加标记 · Ctrl+Alt+M"));
        row.add(&button);
        let title = gtk::Label::new(Some("保存"));
        title.style_context().add_class("project-title");
        row.add(&title);
        let entry = gtk::Entry::new();
        entry.set_text("保存");
        entry.set_placeholder_text(Some("输入字幕文字"));
        row.add(&entry);
        let menu = gtk::ComboBoxText::new();
        menu.append(Some("Screen-1"), "屏幕");
        menu.set_active(Some(0));
        row.add(&menu);
        win.show_all();
        apply(2);
        assert_eq!(win.title().as_deref(), Some("DogSC · Recorder"));
        assert_eq!(button.label().as_deref(), Some("Pause"));
        assert_eq!(
            button.tooltip_text().as_deref(),
            Some("Add Marker · Ctrl+Alt+M")
        );
        assert_eq!(entry.text(), "保存");
        assert_eq!(title.text(), "保存");
        assert_eq!(entry.placeholder_text().as_deref(), Some("Enter subtitle"));
        assert_eq!(menu.active_id().as_deref(), Some("Screen-1"));
        assert_eq!(menu.active_text().as_deref(), Some("屏幕"));
        button.set_label("继续");
        assert_eq!(button.label().as_deref(), Some("Resume"));
        let late = gtk::Label::new(Some("标记 2"));
        row.pack_start(&late, false, false, 0);
        late.show();
        let start = Instant::now();
        while late.text() != "Mark 2" {
            gtk::main_iteration_do(false);
            assert!(start.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(4));
        }
        late.set_text("标记 3");
        assert_eq!(late.text(), "Mark 3");
        apply(1);
        assert_eq!(button.label().as_deref(), Some("继续"));
        assert_eq!(late.text(), "标记 3");
        assert_eq!(win.title().as_deref(), Some("DogSC · 录制条"));
        assert_eq!(entry.placeholder_text().as_deref(), Some("输入字幕文字"));
        assert_eq!(entry.text(), "保存");
        win.close();
    }
}
