// Specific states in the 60 fps picture track. The app uses no video frames
// as interface assets. The preview seeks the local file only on request.
const comparisons = {
  editor:   [19574, '双语字幕预览', '对照字幕列表与双行预览。演示片下方的大字是讲解字幕。'],
  assistant:[31710, '本轮修改已应用', '对照左侧会话、操作记录、修改摘要和预览入口。两端的工程和剪辑指令不同。'],
  workflow: [31160, '操作记录', '演示片展示助手分析阶段，右侧记录本机计划从预览到撤销的过程。'],
  insert:   [16566, '主轨插入预览', '视频显示拖放位置，Ubuntu 实拍显示插入后选中素材的外框设置。'],
  motion:   [18276, '选中动效片段', '查看动效在时间线中的位置。Ubuntu 样例使用可解析的单标题动效。'],
  markers:  [11964, '范围标记', '对照标记带、两端手柄和时间尺。Ubuntu 实拍还打开了右键菜单。'],
  rename:   [12092, '行内编辑标记', '对照文字在标记带上的位置。双击编辑，按 Enter 保存或按 Esc 取消。'],
  prefs:    [36526, '导出偏好', '对照缩略图进度和预渲染开关。Ubuntu 短工程不足 10 秒。'],
  prepared: [36526, '成片已准备', '两侧都显示预渲染已经完成，Ubuntu 片长为 12 秒。'],
  export:   [37382, '导出设置', '对照左侧预览与右侧的视频、声音、尺寸、帧率、编码和文件夹。']
};
