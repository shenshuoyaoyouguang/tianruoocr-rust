# 应用图标资源规范

天若 OCR 的专属图标资源位于 `apps/desktop/assets/icon/`，托盘图标位于
`apps/desktop/assets/tray/`。所有文件均由 `tools/icon/build_icon.py` 从同一份
1024 px 母版确定性导出，请勿单独手工修改某个尺寸。

## 视觉母版

- 参考图特征：深色展示底上的白色大圆角方形立体底板，叠加一块天蓝色圆角文档色块；蓝色色块右下角斜切开角，露出白色底板，切口保留带高光的厚倒角；蓝色底部为多层亮暗相间的厚唇边，并在白色底板上投下中性灰柔和阴影。
- 构图沿用参考图：白色底板约占画幅 82%，蓝色色块约占底板宽度 90%，整体略偏左上；开角朝右下，四周保留内置透明安全边距。
- 主色：蓝色面 `#29A4FB` → `#45BEFF` 径向渐变，切口倒角 `#1D8EE6`，高光 `#9BD8FF` / `#D8F2FF`，底板 `#FFFFFF` → `#F7F7F7`，阴影为中性灰 `#2E2F33`。
- 背景：透明（Alpha 0），仅保留图标本体；不包含参考图中的深色展示底。

## 输出尺寸与格式

| 用途 | 文件 | 尺寸 | 格式 |
| --- | --- | --- | --- |
| 母版 / 高清展示 | `assets/icon/tianruo-ocr-1024.png`、`tianruo-ocr-512.png` | 1024×1024、512×512 | PNG，8-bit RGBA，sRGB，直通 Alpha |
| 窗口图标 | `assets/icon/tianruo-ocr-256.png` | 256×256 | PNG，8-bit RGBA；运行时解码为 `egui::IconData` |
| 系统托盘 | `assets/tray/tray-16.png`、`tray-20.png`、`tray-24.png`、`tray-32.png`、`tray-48.png` | 16/20/24/32/48 px | PNG，8-bit RGBA，四角 Alpha=0，按 100%–300% DPI 逐级内嵌 |
| Windows 图标 | `assets/icon/tianruo-ocr.ico` | 16/20/24/32/40/48/64/96/128/256 px 多帧 | ICO，32-bit，含 Alpha；全部帧为 PNG 压缩 |
| 兼容旧路径 | `apps/desktop/tray.png` | 32×32 | PNG，8-bit RGBA，与 `tray-32.png` 同步 |
| 辅助尺寸 | `assets/icon/tianruo-ocr-{40,48,64,96,128}.png` | 40–128 px | PNG，8-bit RGBA |

## 适配要求

1. **透明安全边距**：图标本体已按参考图留出约 9% 的透明边距，放置到任务栏、窗口标题栏或快捷方式时直接使用原始画幅，不再额外裁切或放大到贴边。
2. **不拉伸、不改比例**：仅接受等比缩放；若目标尺寸不在上表内，应从 1024 px 母版用 Lanczos 重采样生成，不要用 16 px 托盘图放大。
3. **小尺寸专用帧**：16/20/24/32/48 px 使用已为各 DPI 单独下采样的文件，不要由一个 48 px 文件在运行时统一缩小，否则高光与折角会发糊。
4. **深浅背景**：资源本身透明，同时适配深色与浅色任务栏；浅色背景下依靠底板投影与蓝色对比识别，不要另行添加白底或描边。
5. **不重绘内部元素**：交付或打包过程中不得拆开底板、添加文字/字母、改变开角方向或替换蓝色渐变。
6. **消耗位置**：
   - 托盘：`apps/desktop/src/shell.rs` 的 `icon_size` / `icon_bytes` 按系统 DPI 选择对应 PNG，单元测试 `embedded_icons_have_matching_dimensions_and_transparent_corners` 校验尺寸、透明角与白色像素。
   - 窗口：`apps/desktop/src/app/init.rs` 的 `window_icon` 读取 256 px PNG 并设置 `ViewportBuilder::with_icon`。
   - 安装器：`installer/TianruoOCR.nsi` 把 `tianruo-ocr.ico` 用于 MUI 安装/卸载界面图标，随安装目录释放；默认在桌面与开始菜单程序根目录创建“天若 OCR”快捷方式，开始菜单同时提供卸载入口，卸载时清理新旧快捷方式。
7. **可执行文件外部图标**：`apps/desktop/build.rs` 通过 `winresource` 将 `tianruo-ocr.ico` 写入 `tianruo-desktop.exe` 的 PE 图标资源，并写入“天若 OCR”产品名称、文件描述、原始文件名和简体中文语言元数据。因此资源管理器中的 exe 本体、开始菜单快捷方式、窗口与托盘均使用同一专属图标。

## 重新生成

```powershell
python tools/icon/build_icon.py
```

脚本依赖 Pillow 与 NumPy，不读取参考图原始文件，直接按内置几何与配色参数重绘母版并覆盖导出全部 PNG/ICO 与托盘文件。
