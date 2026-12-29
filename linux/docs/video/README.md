# DogSC 演示视频的逐帧索引

[神烦老狗的 B 站视频](https://www.bilibili.com/video/BV1xA2KztE8r/)时长约 11 分 06 秒。此目录保存 410 条页面与操作标注以及离线查看器源码。视频、解码结果与可直接打开的网页都在本地的 `linux/dist/reference`，不跟随 Git 或 Debian 包分发。

打开 [index.html](../../dist/reference/index.html) 后，可以用左右键前后逐帧检查、Shift 加左右键前后移 60 帧、空格播放或暂停。搜索框会同时匹配标题、描述、Linux 对照与时间。可在地址末尾添加 `#f31710` 定位助手结果卡。

在[实拍页](../preview.html?compare=1#assistant)点击「对照演示帧」，可并排检查 15 组相关状态。设置概览、录制、按键与桌面和 AI 四页默认放大到视频中的窗口边界，点「完整画面」可看原帧。点左侧视频可全屏，点帧号可跳回逐帧查看器。相关帧的时间取自画面轨显示时间戳。文件来自本地的 `dist/reference`，缺少视频仍能打开 Ubuntu 截图。两边的工程内容和演示镜头缩放不同，图标像素测量另见[原尺寸对照](../icons.html)。

| 演示内容 | 高清帧号，从 0 起 |
| --- | ---: |
| [时间尺上的区间标记](../../dist/reference/index.html#f11964) | 11964 |
| [选中标记名称](../../dist/reference/index.html#f12092) | 12092 |
| [本机助手与版本](../../dist/reference/index.html#f14170) | 14170 |
| [双语字幕预览](../../dist/reference/index.html#f19574) | 19574 |
| [体验设置概览](../../dist/reference/index.html#f26582) | 26582 |
| [录制偏好](../../dist/reference/index.html#f26612) | 26612 |
| [键盘提示的说明](../../dist/reference/index.html#f26660) | 26660 |
| [回放时的正在输入](../../dist/reference/index.html#f29022) | 29022 |
| [助手本轮修改已应用](../../dist/reference/index.html#f31710) | 31710 |
| [剪辑结果与波形全貌](../../dist/reference/index.html#f31830) | 31830 |
| [继续输入剪辑要求](../../dist/reference/index.html#f34522) | 34522 |
| [导出偏好与后台预渲染](../../dist/reference/index.html#f36526) | 36526 |
| [导出设置](../../dist/reference/index.html#f37382) | 37382 |

## 方法与边界

- FFmpeg 解码高清画面轨的全部 39,987 帧。Rust 按显示时间戳建立索引，在 960 × 540 的 YUV 图像上计算相邻帧的亮度、色度和 16 × 12 个区域的变化。逐帧表可用于检查短暂过渡和局部交互。
- 人工根据 30 帧版本的分镜与重点帧标注，再对照高清画面复查。标注包含同一页面内的悬停、展开、关闭、视角变化和视频包装。没有逐帧手工命名，动作起点与标注可能相差数帧。
- `00.json` 到 `05.json` 按两分钟分组。每条按顺序保存原始帧号、名称、可见变化和当时的 Linux 差异。部分差异已在 GPUI 迁移中解决，当前实现参见[功能对照](../../PARITY.md)。
- 查看器按实际时间定位。浏览器对暂停和视频寻址有解码误差，核对瞬时帧请使用原始 PTS。

## 重建

在有权使用这两个本地版本时，将 3836 × 2160、60 fps 的画面轨保存为 `BV1xA2KztE8r-2160p60.mp4`，将同版、19,994 帧的 30 fps 文件保存为 `BV1xA2KztE8r.mp4`，均放入 `linux/dist/reference`。在 `linux` 中运行以下命令。

```bash
rustc --edition=2021 -O Tools/ReviewFrames.rs -o dist/reference/review-frames
(cd dist/reference && ./review-frames BV1xA2KztE8r-2160p60.mp4)
cargo run --locked --example index-video
```

脚本会生成每帧数据、页面表、标注索引和离线查看器。使用支持 H.264 的浏览器打开，播放期间无需联网。
