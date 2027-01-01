# 天若 OCR 桌面端 · UI 设计规范 v1.0

| 项目 | 内容 |
|---|---|
| 适用产品 | 天若 OCR（Rust 重写版，`apps/desktop`） |
| 技术栈 | Windows 10/11 · eframe / egui 0.38.1 · Per-Monitor V2 DPI |
| 配套视觉稿 | [`preview.html`](./preview.html)（1:1 逻辑像素高保真稿 + 令牌 + 组件库） |
| 设计目标 | 统一视觉体系、理顺主任务路径、补齐状态与反馈、给出可落地的 egui 实现方式 |
| 版本 / 日期 | v1.0 · 2027-01-01 |
| 约束 | 不改变 OCR 业务逻辑与线程模型；不删除现有 `egui_kittest` 测试覆盖的行为；界面按逻辑像素设计 |

> 阅读方式：先看 §1 了解「为什么改」，§2 了解「改成什么样」，§3–§5 是实现依据，§7 是开发落地与分批计划。

---

## 1. 现状评审

### 1.1 界面盘点

| # | 界面 / 区域 | 当前实现 | 代码位置 | 说明 |
|---|---|---|---|---|
| 1 | 主窗口 | `egui::CentralPanel`，客户区 620×420，最小 340×200 | `main.rs:30-35`、`main.rs:480-557` | 工具栏 + 状态行 + 警告/错误 + 编辑区 |
| 2 | 顶部工具栏 | 单行 `horizontal_wrapped`，8 个控件 | `main.rs:485-518` | 截图、复制全部、合并复制、合并断行、查找替换、历史、设置、导入旧版参数 |
| 3 | 状态 / 错误区 | 普通 `ui.label` / `colored_label` | `main.rs:519-552` | 模型加载、识别中、DPI 警告、托盘/热键警告、错误 |
| 4 | 查找替换栏 | 2 个 120px 输入框 + 3 按钮 + 「未找到匹配项」 | `editor.rs:80-111` | 内嵌在编辑区上方 |
| 5 | 文本编辑区 | `TextEdit::multiline`，占满剩余空间，hint「在此粘贴或编辑文字」 | `editor.rs:113-140` | 无字数统计、无空状态设计 |
| 6 | 设置窗口 | `egui::Window`，默认宽 380，可滚动 | `main.rs:356-360`、`settings.rs:169-205` | 模型档位、线程 Slider 0..=256、模型目录、自动复制、追行、合并断行、历史条数、保存 |
| 7 | 导入旧版参数窗口 | `egui::Window`，默认宽 420 | `main.rs:362-415` | 手输路径 → 读取并预览 → 应用到当前会话 |
| 8 | 识别历史窗口 | `egui::Window`，默认宽 380 | `main.rs:416-436` | 每条 = 分隔线 + 复制按钮 + 文本 |
| 9 | 全屏框选浮层 | 原生 Win32 弹出窗口，GDI BitBlt + 1px 黑白 `FrameRect` | `crates/windows-platform/src/selection.rs:208-249` | 无压暗、无尺寸标签、无提示；Esc / 右键取消 |
| 10 | 托盘图标与菜单 | 16×16 `tray.png`；菜单「显示 / 隐藏 / 退出」 | `shell.rs:72-87` | 双击托盘 = 截图识别；tooltip「天若 OCR」 |
| 11 | 窗口标题栏 | 原生标题栏「天若 OCR」 | `main.rs:38` | 无品牌图、无版本、无状态 |

源码中 **没有任何** `set_visuals` / `set_style` / `FontDefinitions` 调用；全部界面由 25 处原生 egui 控件调用直接拼装。

### 1.2 问题清单

| 编号 | 级别 | 维度 | 问题 | 证据 | 改进方向 |
|---|---|---|---|---|---|
| 1 | P0 | 视觉体系 | 无主题令牌，使用 egui 默认暗色 `Visuals`；托盘 16×16 像素图标与界面无品牌关联 | `main.rs` 无样式设置；`shell.rs:73`、`tray.png` | 建立 `theme.rs` 令牌（浅色为主），主色 #2563EB，重绘多尺寸托盘图标 |
| 2 | P0 | 信息层级 | 工具栏 8 个控件同一视觉权重平铺：主操作、结果操作、面板开关、低频配置混在一起；`horizontal_wrapped` 在 340px 下折成 3 行 | `main.rs:485-518` | 拆为「主 CTA + 结果操作组 + 面板开关」；低频「导入旧版参数」移入设置；窄窗收进「更多 ⋯」 |
| 3 | P0 | 状态反馈 | 状态只是普通文字 `"PP-OCRv6 {:?} · {status}"`；错误/警告是孤立 `colored_label`，无容器、无操作按钮；模型缺失的多行路径直接撑开布局 | `main.rs:519-552` | 状态胶囊 + 语义 AlertBanner（图标/标题/说明/操作/关闭），路径放入等宽滚动框 |
| 4 | P0 | 交互反馈 | 识别中只有一行字且无法取消；复制全部、合并复制、历史复制、保存设置均无成功提示；拖入文件悬停无落点高亮 | `main.rs:497-513`、`main.rs:430`、`settings.rs:196-201` | 进度条 + 可取消状态胶囊 + 全局 Toast；拖拽悬停整窗高亮 |
| 5 | P0 | 品牌一致性 | 托盘图标为低分辨率蓝色像素风；界面无任何品牌色与图标体系；默认 egui 组件无圆角规范 | `apps/desktop/tray.png` | 重绘 16/20/24/32/48 ICO（蓝底圆角 + 白色扫描框），与 #2563EB 主色统一 |
| 6 | P1 | 层级管理 | 三个 `egui::Window` 浮动小窗可同时打开、互相遮挡并压住编辑区；无模态遮罩、无互斥 | `main.rs:355-437` | 设置/导入改为居中模态（480px，互斥）；历史改为右侧 288px 停靠抽屉 |
| 7 | P1 | 设置可用性 | 380px 内容一锅排：无分组；线程 `Slider 0..=256` 过长；「重启生效」只是一句长文本；无字段级帮助、无脏检查、无取消/恢复默认 | `settings.rs:169-205` | 480px 模态、三段分组、标签 108px 定宽；线程滑杆 0–16 + 精确数字框；字段就近帮助 + 「需重启」标注；底栏 恢复默认/取消/保存 + 脏状态提示 |
| 8 | P1 | 历史可用性 | 每条为「分隔线 → 复制按钮 → 文本」，按钮在文本上方；无时间/字数/耗时；长文本不截断；清空无确认；空状态仅一句灰字 | `main.rs:416-436` | 抽屉卡片：2 行预览 + 元信息（时间·字数·耗时）+ 悬停操作（复制/载入编辑）；清空二次确认；设计空状态 |
| 9 | P1 | 编辑器 | 空状态仅一个 hint；无字数/行数；无清空按钮；查找无结果仅灰字、无计数、无上一处 | `editor.rs:80-140` | 空状态（图标 + 标题 + 说明 + 主次按钮）；卡片头部「N 字 · N 行」；查找栏带 `2 / 3` 计数、上下处、关闭 |
| 10 | P1 | 框选浮层 | 选区外不压暗，只有 1px 黑白边框；无尺寸读数；无操作提示；用户不知道 Esc/右键可取消 | `selection.rs:208-249` | 选区外 55% 压暗、2px 品牌描边 + 外白环、实时尺寸标签、顶部提示条 |
| 11 | P1 | 状态覆盖 | 模型加载中 / 队列等待图片 / 读取图片 / 识别中 共用一个状态位；`queued_drop` 只显示路径文字 | `main.rs:519-533`、`main.rs:195-207` | 明确 6 个状态（见 §5.1）；队列等待并入忙碌态并在胶囊中体现 |
| 12 | P1 | 可访问性 | 未校验对比度；warn/error 用默认 egui 色；无统一焦点环；若历史/设置改图标按钮，需保留 accesskit 名称 | `main.rs:540-552`、`shell.rs:72-87` | 全部文字对比度 ≥4.5:1；2px 焦点环；图标按钮强制 tooltip + `widget_info` 名称（见 §7.4） |
| 13 | P2 | 旧版导入 | 占据主工具栏；路径需手输无「浏览」；无字段级 diff 高亮；状态文本无样式 | `main.rs:362-415`、`legacy_config.rs:99-148` | 移入设置「高级」；路径 + 浏览…（需 `rfd`）或保留输入；解析结果用 key-value 对比卡，变更值高亮 |
| 14 | P2 | 文案一致性 | 模型名 `{:?}` 输出 `Small`，设置里是 `tiny/small/medium`；「模型未加载」与「初始化失败」并存；中英文无空格规范 | `main.rs:527`、`settings.rs:173-175` | 统一「轻量 tiny / 均衡 small / 精准 medium」；文案表见 §5.4 |
| 15 | P2 | 窗口适配 | 默认 620×420 偏小；最小 340×200 过窄；关闭到托盘无首次提示 | `main.rs:33-34`、`shell.rs:167-179` | 默认 720×520、最小 420×360；三断点适配；首次关闭到托盘提示一次 |
| 16 | P2 | 搜索细节 | 「未找到匹配项」无颜色语义；无「上一处」；无 Ctrl+F / F3 / Esc 快捷键 | `editor.rs:80-111` | 无结果转 warning 描边 + 「未找到」；补齐上一处与快捷键（见 §5.3） |

### 1.3 改进原则

1. **扫描即所得**：从触发到看到文本，路径上只保留必要的 UI；主窗口是「发射台 + 结果面板」，不是配置中心。
2. **一个主 CTA**：任一视图只有 1 个主色按钮；其余操作按「结果操作 / 面板开关 / 低频设置」递减权重。
3. **状态三要素**：任何异步过程都有「进行中（可取消）/ 成功（可感知）/ 失败（可恢复）」，不允许静默。
4. **同级互斥**：主窗口之上同一时刻只存在一个次级层（抽屉 / 模态 / 浮层）。
5. **令牌先行**：颜色、字号、间距、圆角只在 `theme.rs` 定义一次；组件不写魔法数。

---

## 2. 信息架构与布局

### 2.1 假设

- **假设：** 目标用户是需要在 Windows 上高频「截图 / 图片取字 → 复制 / 简单编辑」的办公用户（未提供用户画像与业务数据）。
- **假设：** 核心任务顺序为「触发截图 → 框选 → 识别 → 复制 / 编辑」，其余功能均为支撑。
- **假设：** v1 仅发布浅色主题，深色令牌预留但不提供切换开关。

### 2.2 层级结构

```text
主窗口（720×520 默认，420×360 最小）
├─ 标题栏（原生，保留系统窗口行为）
├─ 头部栏 AppHeader（48px，白底）
│   ├─ 品牌标 + 「天若 OCR」
│   ├─ 状态胶囊 StatusPill（就绪 / 忙碌 / 加载 / 失败 / 不可用）
│   └─ 运行信息（本地 CPU · N 线程）
├─ 操作栏 ActionBar（56px）
│   ├─ 主 CTA：截图识别 + kbd 快捷键
│   ├─ 分隔线
│   ├─ 结果操作组：复制全部 · 合并断行 ▾ · 查找替换（toggle）
│   ├─ 弹性空白
│   └─ 面板开关：历史（图标按钮）· 设置（图标按钮）
├─ 反馈区 Feed（按需）
│   ├─ 2px 不确定进度条（识别中）
│   └─ AlertBanner 栈（最多同时 2 条，其余折叠为「还有 N 条」）
├─ 工作区 Workspace（自适应）
│   ├─ 编辑卡片 EditorCard（flex）
│   │   ├─ 卡片头：标题「识别结果」| N 字 · N 行 · 耗时 | 清空
│   │   ├─ 查找栏 SearchBar（按需，Ctrl+F）
│   │   └─ 正文 / 空状态 / 识别中遮罩 / Toast 落点
│   └─ 历史抽屉 HistoryDrawer（288px，按需，右侧并排）
└─ 次级层（互斥）
    ├─ 设置模态 SettingsModal（480px）
    ├─ 旧版参数导入模态 LegacyImportModal（480px）
    ├─ 框选浮层 SelectionOverlay（全虚拟桌面，独立原生窗口）
    └─ 托盘菜单（系统原生）
```

### 2.3 主窗口布局规格

| 区域 | 尺寸（逻辑 px） | 关键规范 |
|---|---|---|
| 窗口 | 默认 720×520；最小 420×360 | 启动时按当前 DPI 缩放换算初始尺寸；标题「天若 OCR」 |
| 头部栏 | 高 48；左右内边距 16；底边 1px `#E2E8F0`；背景 `#FFFFFF` | 品牌标 22×22 + 13/600 文字；状态胶囊高 26；右侧运行信息 11.5px 等宽 `#94A3B8` |
| 操作栏 | 高 56（上下 12 + 控件 32/36）；左右 16；元素间距 8 | 主 CTA 高 36；分组间隔 8；分隔线 1×20 `#E2E8F0`；面板图标按钮 32×32 |
| 反馈区 | 进度条高 2；Alert 内边距 10/12，间距 8 | Alert 与编辑卡片之间间距 10；最多 2 条可见 |
| 工作区 | 左右 16、底 16；编辑卡片与抽屉间距 12 | 编辑卡片 `radius 8`、`border 1px #E2E8F0`、`shadow card`、白底 |
| 编辑卡片头 | 高 40；左内边距 16、右 8 | 标题 12/600 `#475569`；meta 12px 右对齐；清空按钮 28×28 |
| 查找栏 | 高 44（上下 7 + 控件 28）；内边距 10/12；背景 `#F8FAFC`；底边 1px `#EEF2F7` | 输入框 140×28；计数等宽；按钮高 26/28 |
| 正文区 | 内边距 16×20；字号 15/26 | 空状态居中；识别中保留旧文并覆盖白色渐变 + 居中提示胶囊 |
| 历史抽屉 | 宽 288；圆角 8；白底；与编辑卡片同高 | 头部 40；列表内边距 6；条目圆角 6；底部说明 11px |
| Toast | 高 36；底部居中，距底 26；圆角 8；`#0F172A` | 图标 14 + 文案 12.5/500；停留 1.8s；同刻最多 1 条 |
| 模态对话框 | 宽 480；圆角 12；`shadow dialog`；遮罩 `rgba(15,23,42,.32)` | 标题行 17/600；表单标签列 108 定宽；底栏 `#F8FAFC`，上边框 1px |
| 框选浮层 | 覆盖整个虚拟桌面（物理像素） | 见 §2.4.3 |

### 2.4 次级层布局

#### 2.4.1 历史抽屉（HistoryDrawer）

- 位置：工作区内右侧并排，不覆盖编辑区；`< 720px` 时改为覆盖式浮层（宽 `min(288, 窗口宽 − 32)`），带 8px 左阴影。
- 头部：「识别历史」+ 条数胶囊（等宽 10.5px）+ 右侧「清空」（ghost danger，仅在非空时可用）。
- 条目：最多 2 行预览（12.5/19，`-webkit-line-clamp` 等价实现为 `TextWrapMode::Truncate` + 手动 2 行裁剪），元信息行「时间 · N 字 · 0.72 s」；悬停或当前项显示「复制」「载入编辑」两个 24px 小按钮。
- 交互：单击条目 = 载入编辑（等价旧 `text = ...`）；「复制」只复制不切换；清空 → 行内确认条「清空全部 20 条记录？[取消][清空]」，3 秒无操作自动收起。
- 空状态：40px 圆形图标 + 「还没有识别记录」+「完成一次截图或拖入图片后会出现在这里」。
- 底部：「仅本次会话保留」+ 链接「调整条数」（打开设置）。

#### 2.4.2 设置模态（SettingsModal）

- 结构：标题行（「设置」+ 关闭 ×）→ 副标题（12px）→ 滚动区（三段分组）→ 固定底栏。
- 分组与字段：

| 分组 | 字段 | 控件 | 说明 / 帮助文案 |
|---|---|---|---|
| 识别引擎 | 模型档位 | 三段分段控件：轻量 tiny / 均衡 small / 精准 medium | 帮助：「均衡：速度与精度折中，推荐日常使用。轻量更快，精准更适合小字与复杂排版。」 |
| | 模型目录 | 输入框 + 「浏览…」按钮 | 占位「默认：程序旁的 models 文件夹」；帮助说明 `models/` 与环境变量 `TIANRUO_PADDLE_MODELS` 优先级 |
| | CPU 线程数 | 滑杆（0–16）+ 数字框（0–256） | 帮助：「0 表示自动（按物理核心数分配）…」 |
| | — | Info Callout | 「模型档位、模型目录与线程数的修改需重启应用后生效；其余设置保存后立即生效。」 |
| 输出 | 识别成功后自动复制 | Switch | — |
| | 自动复制时在末尾追加换行 | Switch（自动复制关闭时禁用） | 视觉缩进 48px 表示从属关系 |
| | 识别后自动合并断行 | Switch | — |
| 数据 | 历史保留条数 | 数字框（1–1000）+ 滑杆 | 帮助：「仅保留本次会话的识别记录，退出后清空。」 |
| 高级 | 从旧版天若 OCR 导入检测参数… | 整行按钮（36px，右箭头） | 打开 LegacyImportModal；不占用主工具栏 |

- 底栏：左侧状态区（`已保存，重启后生效` 带 ✓，成功色）；右侧 `恢复默认`（ghost）`取消`（secondary）`保存设置`（primary）。
- 脏状态：任一字段与已保存值不同 → 标题旁显示 6px 琥珀点，底栏左侧显示「有未保存的更改」（warning 色）；点「取消」或 × 若存在未保存更改 → 确认「放弃未保存的更改？[继续编辑][放弃]」。
- 保存校验：线程数 0–256、历史 1–1000、模型目录不含换行（沿用现有 `settings.rs` 校验），失败时在对应字段下方显示 danger 文案，不关闭窗口。

#### 2.4.3 旧版参数导入模态（LegacyImportModal）

- 结构：标题行 → 说明 → 路径输入组（输入框等宽 + 浏览… + 读取并预览）→ 解析结果卡 → Info 提示 → 固定底栏 `取消 / 应用到当前会话`。
- 解析结果卡：头部「已解析 N 项检测参数」+ OCR2 标签；逐行 key-value；发生调整的值用琥珀底高亮（例：「检测边长：~~0~~ → 4000 已调整为上限」）。
- 状态：读取中按钮显示 spinner + 「读取中…」；读取失败 → 输入框 danger 描边 + 下方原因（如「找不到该文件」）；成功 → 绿色卡头；应用后 → Toast「旧版参数已应用到当前会话」并关闭模态（或保留成功态，二选一保持与实现一致）。
- 无「浏览…」依赖时：保留路径输入 + 「读取并预览」主操作，去掉浏览按钮（见 §7.6）。

#### 2.4.4 框选浮层（SelectionOverlay）

- 层级：全虚拟桌面顶层窗口（`WS_EX_TOPMOST | WS_EX_TOOLWINDOW`，现有实现保持不变）。
- 视觉：
  - 选区外：`rgba(15,24,42,.55)` 压暗；选区内保持原始亮度。
  - 选区边框：外环 1px `rgba(255,255,255,.9)`（外扩 2px），主描边 2px `#2563EB`，圆角 2px；四角 6×6 白色方形手柄（仅标示边界，v1 不支持二次调整）。
  - 尺寸标签：选区左上角外侧 32px，黑底 `#0F172A` 圆角 5，等宽 11px 白字「380 × 92 px」+ 5px 蓝点；坐标不足时自动翻转到选区下方/右侧。
  - 提示条：屏幕顶部居中 16px，高 34 胶囊，`rgba(15,23,42,.82)` + 8px 背景模糊；内容「拖动鼠标框选要识别的文字 · 松开识别 · Esc 或 右键 取消」，图标 `#93C5FD`。
- 交互：按下左键开始；拖动实时刷新边框与尺寸；`< 4×4 px` 的点击视为取消（不发起 OCR）；松开即裁剪识别；Esc / 右键 / 托盘隐藏均取消并恢复主窗口（沿用现状）。
- 实现提示：在现有 `paint_selection` 基础上，先对全屏填充半透明遮罩再回贴选区位图（或使用分层窗口 + `AlphaBlend`），尺寸标签与提示条可用 GDI 文本绘制或 `UpdateLayeredWindow`。

#### 2.4.5 托盘菜单与图标

- 菜单项（自上而下）：`截图识别  Ctrl+Shift+F4`（加粗主色）→ `显示主窗口` → `隐藏到托盘` → 分隔线 → `退出`；触屏/键盘可达由系统原生菜单保证。
- 图标：16 / 20 / 24 / 32 / 48 多尺寸 ICO，蓝底 `#2563EB` 圆角 6/24 比例，白色 1.8px 扫描框 + 中横线；16px 下保证最小笔画 1.5px，不做细节文字。
- Tooltip：`天若 OCR · 就绪`（随状态更新为「正在识别… / 模型未加载」）。
- 首次关闭到托盘：托盘气泡或主窗口内 Toast 提示一次「天若 OCR 仍在托盘运行，右键托盘图标可退出」。

---

## 3. 设计令牌

> 所有令牌落地为 `apps/desktop/src/theme.rs` 中的 `const` / 枚举，界面代码只引用令牌。

### 3.1 色彩（浅色主题，默认）

**品牌与交互色**

| 令牌 | 色值 | 用途 | 对比度校验 |
|---|---|---|---|
| primary-50 | `#EFF6FF` | 选中底、空状态图标底、信息提示底 | — |
| primary-100 | `#DBEAFE` | 选中边框、进度条底 | — |
| primary-200 | `#BFDBFE` | 浅描边、选中条目边框 | — |
| primary-300 | `#93C5FD` | 焦点外环、框选外发光 | — |
| primary-400 | `#60A5FA` | 深色主题链接文字 / 图标 | — |
| primary-500 | `#3B82F6` | 图标点缀、开关 / 焦点内线 | 图形 ≥3:1（对白 3.68:1） |
| primary-600 | `#2563EB` | **主色**：主按钮底、链接、框选描边、开关开启 | 白字 **5.2:1** ✅ |
| primary-700 | `#1D4ED8` | 主按钮悬停、选中文字 | 白字 6.3:1 ✅ |
| primary-800 | `#1E40AF` | 主按钮按下、信息提示文字 | 白字 8.6:1 ✅ |

**中性色**

| 令牌 | 色值 | 用途 | 对比度（对白） |
|---|---|---|---|
| n-0 / surface | `#FFFFFF` | 卡片、输入框、头部栏、模态底 | — |
| n-25 | `#F8FAFC` | 弹层底栏、查找栏底、抽屉底栏 | — |
| n-50 / canvas | `#F5F7FA` | 主窗口背景 | — |
| n-100 | `#F1F5F9` | 弱底、悬停底、轨道底、标签底 | — |
| n-200 / border | `#E2E8F0` | 卡片描边、分割线 | — |
| n-300 / border-strong | `#CBD5E1` | 输入框描边、次要按钮描边 | — |
| n-400 / text-disabled | `#94A3B8` | 禁用文字、占位符 | 仅禁用态 |
| n-500 / text-tertiary | `#64748B` | 辅助说明、元信息、图标默认 | 4.76:1 ✅ |
| n-600 / text-secondary | `#475569` | 次要文字、ghost 按钮 | 7.58:1 ✅ |
| n-900 / text-primary | `#0F172A` | 正文、标题、Toast 底 | 17.9:1 ✅ |

**语义色**

| 语义 | 前景 | 底色 | 边框 | 实心 | 典型用途 |
|---|---|---|---|---|---|
| success | `#15803D` | `#F0FDF4` | `#BBF7D0` | `#16A34A` | 就绪胶囊、保存成功、成功 Alert |
| warning | `#B45309` | `#FFFBEB` | `#FDE68A` | `#D97706` | 加载中、未识别到文字、字段校验、未保存点 |
| danger | `#B91C1C`（说明文字 `#991B1B`、`#7F1D1D`） | `#FEF2F2` | `#FECACA` | `#DC2626` | 模型/识别/读取失败、危险操作、无匹配描边 |
| info | `#1E40AF` | `#EFF6FF` | `#BFDBFE` | `#2563EB` | 信息提示、开关/快捷键说明 |
| 遮罩 | — | `rgba(15,23,42,.55)` | — | — | 框选浮层压暗 |
| 模态遮罩 | — | `rgba(15,23,42,.32)` | — | — | 对话框背景 |
| 查找命中 | — | `#FDE68A` | 当前命中 `#FCD34D` + 1px `#F59E0B` 内描边 | — | SearchBar 匹配高亮 |

**深色主题（可选，v1 不启用）**：canvas `#0B1120` · surface `#111827` · surface-2 `#1A2333` · border `#263244` · border-strong `#334155` · 正文 `#F1F5F9` · 次要 `#94A3B8` · 主按钮仍 `#2563EB` 白字 · 链接与强调文字 `#60A5FA` · 选中底 `rgba(59,130,246,.18)`。所有取色通过 `Theme` 结构体方法，不写死。

### 3.2 字体

| 用途 | 字体栈 | 回退策略 |
|---|---|---|
| UI 与正文 | `Microsoft YaHei UI` → `Microsoft YaHei` → `Segoe UI` → 系统发现的中文字体 | eframe 已启用 `system_fonts`，由 `SystemFontProvider` 自动补字形；若要求跨机器度量完全一致，可自带 Noto Sans SC 子集（OFL，仅 400/500/600） |
| 等宽（路径、计数、快捷键） | `Cascadia Mono` → `Consolas` → `monospace` | 缺失时回退系统等宽 |

| 文本样式 | 字号 / 行高 | 字重 | 用途 |
|---|---|---|---|
| Display | 20 / 28 | 600 | 对话框标题（本稿实际用 17/24，20 留给更大的设置首页） |
| Title | 16 / 24 | 600 | 空状态标题 |
| Section | 13 / 20 | 600 + 0.02em | 设置分组、卡片小标题（12px 场景见下） |
| Body | 13 / 20 | 400 | 标签、说明、输入 |
| Body Strong | 13 / 20 | 500 | 按钮文字、开关标题 |
| Editor | 15 / 26 | 400 | OCR 正文（`TextStyle::Name("Editor")`） |
| Caption | 12 / 18 | 400 | 帮助文案、状态、元信息（`#64748B`） |
| Micro | 11 / 16 | 500 + 0.02em | 徽标、kbd、抽屉计数（等宽） |

规则：数字使用 `tabular-nums` 等宽数字（字数、耗时、尺寸标签）；中英文之间不手动加空格，由文案本身决定（如「PP-OCRv6 Small」整体作为一个 token）；不在控件内使用斜体。

### 3.3 间距 · 圆角 · 描边 · 阴影 · 动效

**间距（4pt 栅格，px）**

| 令牌 | 值 | 典型场景 |
|---|---|---|
| space-1 | 4 | 图标与文字（小尺寸内） |
| space-2 | 8 | 控件之间、按钮组内、图标与文字 |
| space-3 | 12 | 工具栏内边距、卡片与抽屉间距、表单行内 |
| space-4 | 16 | 窗口左右/底部内边距、卡片内边距、分组间距 |
| space-5 | 20 | 编辑正文左右内边距、区块之间 |
| space-6 | 24 | 模态左右内边距、大区块 |
| space-8 | 32 | 页面级留白 |

**圆角（CornerRadius，px）**：`xs 4`（kbd、徽标、Toast 内小元素）· `sm 6`（按钮、输入框、分段控件）· `md 8`（卡片、Alert、Toast、抽屉）· `lg 12`（模态）· `full 999`（胶囊、开关、圆形图标底）。

**描边**：默认 1px；焦点 2px `#93C5FD` 外环（offset 1，或输入框 3px `rgba(37,99,235,.16)` 光晕）；分割线 1px `#EEF2F7`（卡片内）/ `#E2E8F0`（区块间）。

**阴影（egui `Shadow { offset, blur, spread, color }`）**

| 令牌 | 值 | 用途 |
|---|---|---|
| shadow-card | `offset [0,1], blur 2, spread 0, black 4%` | 编辑卡片、抽屉 |
| shadow-toast | `offset [0,10], blur 30, spread 0, black 22%` | Toast、尺寸标签 |
| shadow-dialog | `offset [0,28], blur 64, spread 0, black 30%` + `[0,10], blur 24, black 16%`（可用 egui 单层 `[0,12], blur 32, black 18%` 近似） | 模态、主窗口（OS 绘制） |

**动效**

| 场景 | 时长 | 曲线 |
|---|---|---|
| 按钮 / 开关 / 标签切换 | 120–150ms | ease-out |
| 抽屉 / 模态出现 | 160ms（可选；egui 即时显示也可接受） | ease-out |
| Toast | 进 120ms，停留 1800ms，淡出 200ms | linear |
| Spinner | 800ms / 圈 | linear 无限 |
| 进度条不确定动画 | 1150ms / 周期 | ease-in-out 无限 |
| 焦点环 / 悬停 | 即时（≤ 80ms） | — |

所有动效只作用于颜色、透明度与位置，不做弹跳/缩放装饰。

### 3.4 尺寸常量汇总

| 元素 | 尺寸（px） |
|---|---|
| 主按钮 / 默认按钮 / 小按钮 | 高 36 / 32 / 28（小按钮 24 仅用于条目操作） |
| 图标按钮 | 32×32（小号 28×28，条目 24×24） |
| 输入框 | 高 32（查找栏内 28）；圆角 6 |
| 开关 Switch | 36×20，圆点 16，行程 16 |
| 分段控件 | 高 32（轨道 28 + 2×2 内边距） |
| 滑杆 | 轨道高 4，滑块 16×16，最小命中高 32 |
| 状态胶囊 | 高 26，左右内边距 10，圆点 6 |
| kbd 键帽 | 高 20（主按钮内）/ 16（正文内联），等宽 10.5–11 |
| 图标 | 16（默认）/ 14（小按钮内）/ 12（胶囊与条目内）/ 18–20（强调） |

---

## 4. 组件规范

> 组件建议位于 `apps/desktop/src/widgets/`，按文件拆分；每个组件只接收语义参数，不暴露颜色参数。共 14 个组件：

| 组件 | 变体 / 尺寸 | 状态 | 关键规则 |
|---|---|---|---|
| `AppHeader` | 单一 | — | 高 48；品牌标 22；状态胶囊紧随；右侧运行信息可隐藏（<720） |
| `StatusPill` | ready / busy / loading / error / neutral | 可含 spinner、取消按钮 | 高 26；圆点 6 / spinner 11；busy 文本含耗时（等宽）；点击取消按钮仅取消当前识别 |
| `Button` | primary / secondary / ghost / danger；lg / md / sm | default / hover / active / disabled / loading | 主色仅主 CTA、模态主操作、保存；加载中保留原宽度避免跳动；禁用透明度 42%（或令牌 `weak` 色） |
| `IconButton` | 32 / 28 / 24 | 含 active（toggle 选中 = primary-50 底 + primary-700 图标） | 必须传 accessible name 与 tooltip；tooltip 延迟 400ms |
| `SplitMenuButton` | 合并断行 ▾ | hover / open | 主点击 = 合并当前文本；下拉两项：「合并当前文本」「合并并复制」（后者等价旧「合并复制」） |
| `SegmentedControl` | 3 项，项内可带等宽小字 | selected | 选中：白底 + primary-700 + 600；轨道 `#F1F5F9` |
| `FormRow` | 标签左 108 / 控件右 | — | 行内垂直间距 5；帮助文案 11.5/17；<560 改为标签在上 |
| `Switch` | on / off / disabled | — | 36×20；开启 primary-600；从属项左缩进 48 |
| `TextInput` | 默认 / 带前缀图标 / 带后缀按钮 | default / focus / error / disabled | 焦点：primary-600 描边 + 3px 16% 光晕；错误：danger-solid 描边 + 下方 12px 原因 |
| `NumberSlider` | 滑杆 + 数字框 | — | 滑杆范围与数字框范围可不同（线程 0–16 / 0–256）；数字框宽 52–84 等宽居中 |
| `AlertBanner` | danger / warning / info / success | 可带标题、正文、路径框、2 个以内操作、关闭 | 左侧 16 图标与首行文字基线对齐；路径框等宽 11/1.7，白底 72%，最多 4 行后内部滚动 |
| `EditorCard` | 空 / 正文 / 识别中 / 查找中 / 错误缩窄 | — | 见 §5.1、§5.2；空状态隐藏 meta 的清空按钮（禁用）；识别中保留旧文（38% 透明）+ 白色渐变 + 居中提示胶囊 + 顶部 2px 进度条 |
| `SearchBar` | 单行（≥720）/ 两行（<720） | 有匹配 / 无匹配 / 空查询（按钮禁用） | 计数 `2 / 3`；无匹配时输入框 warning 描边 + 「未找到」；Esc 关闭并还原焦点到编辑区 |
| `HistoryDrawer` | 列表 / 空 / 清空确认 | 条目：默认 / hover / active（当前） | 条目高约 54–66；操作按钮仅 hover/active 显示；确认条替代头部 3 秒 |
| `Toast` | info / success | 显示 / 隐藏 | 底部居中；最多 1 条，新提示替换旧提示并重置计时 |
| `SelectionOverlay` | idle / dragging / releasing | — | 见 §2.4.4；`< 4×4 px` 视为取消 |

**Toast 触发点清单**

| 事件 | 文案 | 语义 |
|---|---|---|
| 复制全部 / 合并复制 / 历史条目复制 | `已复制 N 个字符` | success |
| 自动复制触发 | `识别完成 · 已复制 N 个字符` | success |
| 合并断行（有变化） | `已合并断行` | success |
| 合并断行（无变化） | `没有需要合并的断行` | info |
| 保存设置 | `已保存，重启后生效`（底栏内联同时显示） | success |
| 应用到当前会话 | `旧版参数已应用到当前会话` | success |
| 清空历史 | `已清空识别历史` | info |
| 清空编辑区 | `已清空编辑区` | info |
| 首次关闭到托盘 | `天若 OCR 仍在托盘运行，右键托盘图标可退出` | info，仅一次 |

---

## 5. 关键状态与交互

### 5.1 全局状态矩阵

**引擎状态 × 可用性**

| 引擎状态 | 状态胶囊 | 截图 CTA | 拖入图片 | 复制 / 合并 / 查找 | 编辑区 |
|---|---|---|---|---|---|
| 加载中 Loading | warning：spinner「正在加载模型…」 | 禁用（tooltip「模型加载中」） | 接受并排队（`queued_drop`，仅保留最后一张） | 按文本有无 | 空状态 / 可编辑已有文本；排队时显示「模型加载完成后自动识别：<文件名>」 |
| 就绪 Ready | success：「PP-OCRv6 Small \| 就绪」 | 可用（label 带快捷键） | 立即解码识别 | 按文本有无 | 空 / 正文 / 识别中 |
| 失败 Failed | danger：「模型未加载」 | 禁用（tooltip「模型加载完成后可用」） | 忽略 | 按文本有无 | 顶部 danger Alert（含路径、重试、检查目录/设置） |
| DPI 不可用 | 附加 warning Alert：「当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用」 | 禁用 | 正常 | 正常 | — |

**任务状态 × 界面反馈**

| 任务状态 | 状态胶囊 | 进度 | 编辑区表现 | 可取消 |
|---|---|---|---|---|
| Idle | 就绪 | 无 | 保持现有文本或空状态 | — |
| 读取图片（解码中） | busy：spinner「正在读取图片…」 | 2px 不确定条 | 保留旧文 38% + 「正在读取图片，请稍候…」 | 可（取消按钮） |
| 识别中 | busy：spinner「正在识别… 0.6 s」+ `Small` + × | 2px 不确定条 | 同上，文案「正在识别新图片，请稍候…」 | 可（Esc / ×） |
| 识别成功 | 回到就绪 | 消失 | 替换文本；光标置末尾；清空重置撤销栈；若自动复制 → Toast | — |
| 空结果 | 就绪 | 消失 | 保留旧文；warning Alert「未识别到文字」 | — |
| 识别失败 | 就绪 | 消失 | 保留旧文；danger Alert「识别失败」+ 详情 + 重试（用同一张图） | — |
| 读取失败 | 就绪 | 消失 | 保留旧文；danger Alert「无法读取图片」+ 原因 | — |

**关键不变式（与现有测试一致，不得破坏）**

- 过期 generation 的结果 / 错误一律丢弃，不覆盖新请求与手工编辑。
- 编辑、合并、查找替换会清除 `pending` 并取消排队中的解码。
- 成功结果进入历史（受 `history_limit` 裁剪）；空结果、失败、过期结果不进历史。
- 自动复制每次结果只触发一次，不修改编辑区文本。

### 5.2 关键流程

**流程 A：截图识别（主路径，热键 Ctrl+Shift+F4 或主 CTA）**

1. 触发 → 主窗口隐藏（现有 `Capture::start`）→ 虚拟桌面出现框选浮层：55% 压暗 + 顶部提示条；鼠标为十字光标。
2. 按下左键 → 绘制选区：亮区 + 2px 蓝边 + 四角手柄 + 尺寸标签实时更新。
3. 松开 → 裁剪并返回 → 主窗口恢复并聚焦 → 进入「识别中」态（胶囊 spinner + 进度条 + 编辑区遮罩 + 取消按钮）。
4. 成功 → 替换编辑区文本 + Toast（`识别完成 · 0.72 s`，若自动复制则 `识别完成 · 已复制 96 个字符`）；空结果 → warning Alert；失败 → danger Alert + 重试。
5. 取消（Esc / 右键 / 点击 × / 托盘隐藏）→ 不发起 OCR，恢复主窗口（托盘隐藏则保持隐藏），无残留浮层。

**流程 B：拖入图片**

1. 拖入悬停（`hovered_files` 非空）→ 整窗覆盖 2px primary-600 虚线内描边 + 中央胶囊「松开鼠标开始识别」；遮罩 `rgba(239,246,255,.72)`。
2. 松开 → 仅取最后一个文件（保持现状）→ 读取/识别流程同上。
3. 多文件同时拖入 → 只识别最后一个，并在 Toast 提示「已识别最后拖入的 1 张，其余已忽略」。
4. 非图片 / 损坏文件 → danger Alert「无法读取图片：<原因>」，保留已有文本，可关闭。

**流程 C：编辑 / 合并 / 复制**

- 编辑区支持系统 IME、Ctrl+C/V/X/A/Z（egui 原生）；任意手动输入 → `pending = None`，遮罩立刻消失。
- 「合并断行 ▾」：主按钮 → 原地合并；菜单「合并并复制」→ 复制合并结果但不改原文（沿用现有语义差异）。
- 「复制全部」→ `ctx.copy_text` + Toast「已复制 N 个字符」。
- 清空（卡片头垃圾桶）→ 文本为空时禁用；点击后立即清空并 Toast（不弹确认，可 Ctrl+Z 撤销除外——若无法撤销则改为行内确认；见 §7.6）。

**流程 D：查找替换（Ctrl+F）**

- 打开 → 焦点在查找框，全选已有查询；输入实时更新 `n / total`（使用现有 `Search::next/find` 扩展计数）。
- Enter = 下一处，Shift+Enter = 上一处，Esc = 关闭并把焦点还给编辑区；「全部替换」执行后 Toast「已替换 N 处」。
- 无匹配：输入框 warning 描边 + 右侧「未找到」；查询为空时替换类按钮禁用。
- 替换命中后光标跳到下一处（保持现有行为）。

**流程 E：历史抽屉**

- 点击条目 / 「载入编辑」→ 编辑区替换为该条文本（`pending` 清除、查找状态重置、Toast 不弹）；「复制」→ 剪贴板 + Toast。
- 「清空」→ 头部变为确认条「清空全部 N 条记录？[取消][清空]」；确认后清空 + Toast + 空状态；3 秒无操作自动收起确认。
- 切换开关：历史按钮 active 态；再次点击关闭；窗口宽度不足时改为覆盖式抽屉，点击外部关闭。

**流程 F：设置保存**

- 打开 → 读取已保存值作为基线；修改 → 脏点出现；「保存设置」→ 校验 → 失败字段就地报错；成功 → 底栏绿字「已保存，重启后生效」+ Toast；模型/线程类字段保持脏标记「重启后生效」直到重启（仅提示，不自动重启）。
- 环境变量优先时（`TIANRUO_OCR_MODEL` / `TIANRUO_PADDLE_MODELS` 已设置）：对应字段显示禁用态 + 帮助文案「当前由环境变量覆盖」。

**流程 G：旧版参数导入**

见 §2.4.3；路径为空时「读取并预览」禁用；读取中 spinner；成功显示对比卡；应用后回主窗口（若旧版导入模态来自设置，则关闭两层或回到设置，二选一）。

### 5.3 快捷键

| 快捷键 | 作用域 | 行为 |
|---|---|---|
| `Ctrl+Shift+F4`（可配置） | 全局 | 截图识别（现有） |
| `Esc` | 框选浮层 | 取消框选 |
| 右键 | 框选浮层 | 取消框选 |
| `Esc` | 模态 / 抽屉 / 查找栏 | 关闭最上层；有未保存更改时弹确认 |
| `Ctrl+F` | 主窗口 | 打开查找替换并聚焦 |
| `Enter` / `Shift+Enter` | 查找框 | 下一处 / 上一处 |
| `F3` / `Shift+F3` | 查找栏打开时 | 下一处 / 上一处 |
| `Ctrl+,` | 主窗口 | 打开设置 |
| `Ctrl+H` | 主窗口 | 切换历史抽屉（可选，不与系统冲突） |
| `Enter` | 模态 | 触发主操作（保存 / 应用） |
| `Ctrl+A/C/V/X/Z` | 编辑区 | 保持 egui 原生行为 |

> 全局热键 `Ctrl+Shift+F4` 与 `Esc` 的保留规则沿用现状（`Esc` 不可单独设为截图快捷键）；应用内快捷键在 `logic` 中通过 `ctx.input` 处理，输入框聚焦时让位给文本编辑。

### 5.4 文案规范

| 场景 | 旧文案 | 新文案 |
|---|---|---|
| 就绪状态 | `PP-OCRv6 Small · 拖入 PNG 或 JPEG 图片识别` | 胶囊 `PP-OCRv6 Small | 就绪`；空状态标题「拖入图片，或框选屏幕文字」 |
| 加载中 | `PP-OCRv6 · 正在加载模型…` | `PP-OCRv6 · 正在加载模型…`（胶囊内） |
| 加载失败 | `PP-OCRv6 · 模型未加载` + `初始化失败：<err>` | 胶囊 `模型未加载`；Alert 标题「模型文件缺失，无法开始识别」，正文原因 + 路径框 |
| 识别中 | `正在识别…` | `正在识别… 0.6 s`（可取消） |
| 空结果 | `未识别到文字` | Alert 标题「未识别到文字」+ 说明「选区中可能没有清晰文字，或文字过小。请调整选区后重试。」 |
| 读取失败 | `无法读取图片：<err>` | Alert 标题「无法读取图片」+ 原因 |
| DPI 警告 | `当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用` | 同左（warning Alert） |
| 模型档位 | `tiny / small / medium` | 界面显示「轻量 tiny / 均衡 small / 精准 medium」，环境变量值不变 |
| 编辑区占位 | `在此粘贴或编辑文字` | 空状态说明；已有文本清空后再显示占位「在此粘贴或编辑文字」 |
| 无匹配 | `未找到匹配项` | `未找到`（查找栏内，warning 色） |

原则：错误文案 = 发生了什么 + 当前数据是否安全 + 下一步动作（按钮）；不用感叹号；中文用全角标点，路径与命令用等宽；按钮用动宾结构（「保存设置」「读取并预览」）。

---

## 6. 响应式与窗口适配

**断点（按窗口逻辑宽度）**

| 区间 | 头部栏 | 操作栏 | 查找栏 | 历史抽屉 | 模态 | 空状态 |
|---|---|---|---|---|---|---|
| ≥ 720（默认 720×520） | 品牌 + 完整胶囊 + 运行信息 | 单行：CTA + 复制全部 + 合并断行 ▾ + 查找替换 + 历史 + 设置 | 单行 | 右侧 288 并排；编辑区最小 340 | 480 居中 | 图标 58 + 横向双按钮 |
| 560–719 | 品牌 + 胶囊（仅圆点 + 状态词，模型名进 tooltip） | 两行：第一行 CTA + 复制全部 + ⋯；第二行 查找替换 + 合并断行 ▾ + 历史 + 设置；或 CTA 之外的 4 项收进 ⋯ | 两行：第一行 查找/替换为… + 计数；第二行 上/下 + 替换 + 全部替换 + × | 覆盖式浮层，宽 `min(288, w−32)` | 宽 `min(480, w−24)` 居中 | 纵向堆叠 |
| 420–559（最小 420×360） | 品牌（可只留图标 + 名称）+ 胶囊只留状态 | 两行：第一行 CTA（去 kbd）+ ⋯；第二行 复制全部 + 历史 + 设置；合并断行/查找替换/导入进 ⋯ | 两行紧凑，字段弹性伸缩 | 全高覆盖浮层（左留 32px 可点外部关闭） | 宽 `w−24`，表单行标签在上、控件在下 | 纵向堆叠，说明最多 2 行 |

**窗口尺寸**

- 默认客户区 `720×520`（旧 620×420）；最小 `420×360`（旧 340×200）。
- 启动时以 100% 缩放为基准，按 `ctx.pixels_per_point()` 换算初始尺寸，避免 150% 屏上窗口显得过小（例如 150% 下起始 `1080×780` 物理像素）。
- 设置窗口高度超过可用高度时，仅中间滚动区滚动，标题与底栏固定。

**DPI 与多屏**

- 所有颜色、字号、尺寸均为逻辑像素，由 egui 统一乘 `pixels_per_point`；不写死物理像素。
- 框选浮层继续按物理像素工作（`selection.rs` 现有坐标），尺寸标签换算为逻辑像素显示并附 `px`：`逻辑宽 = round(物理宽 / scale)`，保证 100% 与 150% 下读数语义一致。
- Per-Monitor V2 设置失败时保持现有行为：截图按钮禁用 + 顶部 warning Alert。

---

## 7. 开发落地（egui 0.38.1）

### 7.1 建议模块划分

```text
apps/desktop/src/
├─ main.rs            # App 状态、流程编排、面板装配（保留现有逻辑与测试）
├─ theme.rs           # 新增：令牌常量、Theme 结构、apply(ctx) 全局样式
├─ widgets/
│   ├─ mod.rs
│   ├─ button.rs      # primary / secondary / ghost / danger / icon / split
│   ├─ pill.rs        # StatusPill
│   ├─ banner.rs      # AlertBanner
│   ├─ toast.rs       # ToastState + 绘制
│   ├─ form.rs        # FormRow / Switch / Segmented / NumberSlider / TextInput
│   ├─ alert_state.rs # 错误/警告队列 → AlertBanner 数据（可测试）
│   └─ icons.rs       # 矢量/位图图标（可用 egui 内置图标或自带 SVG 转 PNG）
├─ panels/
│   ├─ header.rs
│   ├─ action_bar.rs
│   ├─ editor_card.rs # 含 EmptyState / SearchBar
│   ├─ history_drawer.rs
│   ├─ settings_modal.rs
│   └─ legacy_modal.rs
├─ editor.rs / settings.rs / capture.rs / shell.rs / legacy_config.rs / image_load.rs（保留）
└─ （Windows 侧）crates/windows-platform/src/selection.rs：增强绘制
```

### 7.2 `theme.rs` 参考实现

> 以下为按 egui 0.38.1 API 编写的参考骨架，字段名已对照源码核对；落地时按实际编译结果微调。

```rust
//! 设计令牌与全局样式。界面代码禁止直接写颜色 / 字号字面量。
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Vec2,
};

// ---------- 品牌色 ----------
pub const PRIMARY_50: Color32 = Color32::from_rgb(0xEF, 0xF6, 0xFF);
pub const PRIMARY_100: Color32 = Color32::from_rgb(0xDB, 0xEA, 0xFE);
pub const PRIMARY_200: Color32 = Color32::from_rgb(0xBF, 0xDB, 0xFE);
pub const PRIMARY_300: Color32 = Color32::from_rgb(0x93, 0xC5, 0xFD);
pub const PRIMARY_500: Color32 = Color32::from_rgb(0x3B, 0x82, 0xF6);
pub const PRIMARY_600: Color32 = Color32::from_rgb(0x25, 0x63, 0xEB);
pub const PRIMARY_700: Color32 = Color32::from_rgb(0x1D, 0x4E, 0xD8);
pub const PRIMARY_800: Color32 = Color32::from_rgb(0x1E, 0x40, 0xAF);

// ---------- 中性色 ----------
pub const SURFACE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const N25: Color32 = Color32::from_rgb(0xF8, 0xFA, 0xFC);
pub const CANVAS: Color32 = Color32::from_rgb(0xF5, 0xF7, 0xFA);
pub const N100: Color32 = Color32::from_rgb(0xF1, 0xF5, 0xF9);
pub const BORDER: Color32 = Color32::from_rgb(0xE2, 0xE8, 0xF0);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xCB, 0xD5, 0xE1);
pub const TEXT_DISABLED: Color32 = Color32::from_rgb(0x94, 0xA3, 0xB8);
pub const TEXT_TERTIARY: Color32 = Color32::from_rgb(0x64, 0x74, 0x8B);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x47, 0x55, 0x69);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0x0F, 0x17, 0x2A);

// ---------- 语义色 ----------
pub const SUCCESS_FG: Color32 = Color32::from_rgb(0x15, 0x80, 0x3D);
pub const SUCCESS_BG: Color32 = Color32::from_rgb(0xF0, 0xFD, 0xF4);
pub const SUCCESS_BD: Color32 = Color32::from_rgb(0xBB, 0xF7, 0xD0);
pub const SUCCESS_SOLID: Color32 = Color32::from_rgb(0x16, 0xA3, 0x4A);
pub const WARN_FG: Color32 = Color32::from_rgb(0xB4, 0x53, 0x09);
pub const WARN_BG: Color32 = Color32::from_rgb(0xFF, 0xFB, 0xEB);
pub const WARN_BD: Color32 = Color32::from_rgb(0xFD, 0xE6, 0x8A);
pub const WARN_SOLID: Color32 = Color32::from_rgb(0xD9, 0x77, 0x06);
pub const DANGER_FG: Color32 = Color32::from_rgb(0xB9, 0x1B, 0x1C);
pub const DANGER_BG: Color32 = Color32::from_rgb(0xFE, 0xF2, 0xF2);
pub const DANGER_BD: Color32 = Color32::from_rgb(0xFE, 0xCA, 0xCA);
pub const DANGER_SOLID: Color32 = Color32::from_rgb(0xDC, 0x26, 0x26);

// ---------- 圆角 / 阴影 / 间距 ----------
pub const R_XS: u8 = 4;
pub const R_SM: u8 = 6;
pub const R_MD: u8 = 8;
pub const R_LG: u8 = 12;

pub const SHADOW_CARD: Shadow = Shadow { offset: [0, 1], blur: 2, spread: 0, color: Color32::from_black_alpha(10) };
pub const SHADOW_TOAST: Shadow = Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(56) };
pub const SHADOW_DIALOG: Shadow = Shadow { offset: [0, 12], blur: 32, spread: 0, color: Color32::from_black_alpha(46) };

pub const WINDOW_DEFAULT: [f32; 2] = [720.0, 520.0];
pub const WINDOW_MIN: [f32; 2] = [420.0, 360.0];
pub const MODAL_WIDTH: f32 = 480.0;
pub const DRAWER_WIDTH: f32 = 288.0;
pub const HEADER_H: f32 = 48.0;
pub const EDITOR_LINE_H: f32 = 26.0;

/// 自定义文本样式：识别正文 15/26，模态标题 17/24
pub fn style_editor() -> TextStyle { TextStyle::Name("Editor".into()) }
pub fn style_dialog_title() -> TextStyle { TextStyle::Name("DialogTitle".into()) }

/// 在 App 启动时调用一次（`Desktop::start` 内）。
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light); // v1 锁定浅色；深色切换时改为按设置传 Theme

    let mut v = egui::Visuals::light();
    v.panel_fill = CANVAS;
    v.window_fill = SURFACE;
    v.extreme_bg_color = SURFACE;      // TextEdit 背景
    v.faint_bg_color = N25;            // 弱底 / 斑马纹
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_corner_radius = CornerRadius::same(R_LG);
    v.window_shadow = SHADOW_DIALOG;
    v.popup_shadow = SHADOW_TOAST;
    v.menu_corner_radius = CornerRadius::same(R_MD);
    v.selection.bg_fill = PRIMARY_100;
    v.selection.stroke = Stroke::new(1.0, PRIMARY_600);
    v.hyperlink_color = PRIMARY_600;
    v.warn_fg_color = WARN_FG;
    v.error_fg_color = DANGER_FG;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = SURFACE;
    w.noninteractive.weak_bg_fill = SURFACE;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    w.noninteractive.corner_radius = CornerRadius::same(R_SM);

    w.inactive.bg_fill = N100;
    w.inactive.weak_bg_fill = SURFACE;
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    w.inactive.fg_stroke = Stroke::new(1.5, TEXT_PRIMARY);
    w.inactive.corner_radius = CornerRadius::same(R_SM);
    w.inactive.expansion = 0.0;

    w.hovered.bg_fill = N100;
    w.hovered.weak_bg_fill = N25;
    w.hovered.bg_stroke = Stroke::new(1.0, TEXT_DISABLED);
    w.hovered.fg_stroke = Stroke::new(1.5, TEXT_PRIMARY);
    w.hovered.corner_radius = CornerRadius::same(R_SM);
    w.hovered.expansion = 0.0;

    w.active.bg_fill = N100;
    w.active.weak_bg_fill = N100;
    w.active.bg_stroke = Stroke::new(1.0, PRIMARY_600);
    w.active.fg_stroke = Stroke::new(1.5, TEXT_PRIMARY);
    w.active.corner_radius = CornerRadius::same(R_SM);
    w.active.expansion = 0.0;

    w.open.bg_fill = PRIMARY_50;
    w.open.weak_bg_fill = PRIMARY_50;
    w.open.bg_stroke = Stroke::new(1.0, PRIMARY_200);
    w.open.fg_stroke = Stroke::new(1.5, PRIMARY_700);
    w.open.corner_radius = CornerRadius::same(R_SM);
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
        s.spacing.interact_size = Vec2::new(32.0, 32.0);
        s.spacing.window_margin = Margin::same(16);
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.slider_width = 180.0;
        s.spacing.tooltip_width = 280.0;
        s.text_styles = [
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(17.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
            (style_editor(), FontId::new(15.0, FontFamily::Proportional)),
            (style_dialog_title(), FontId::new(17.0, FontFamily::Proportional)),
        ]
        .into();
    });
}
```

**关键点**

- `eframe` 已开启 `default_fonts` 与 `system_fonts`：中文由 `SystemFontProvider` 自动补字形，无需内置字体文件；若产品要求跨机器排版完全一致，再评估内置 Noto Sans SC 子集（OFL 许可，注意包体）。
- `egui_kittest` 只加载默认字体，现有用例已用 `.allow_missing_glyphs()` 规避豆腐块，新增用例沿用即可。
- 主窗口尺寸在 `NativeOptions` 设置 `with_inner_size(WINDOW_DEFAULT)`、`with_min_inner_size(WINDOW_MIN)`；如需按 DPI 换算，在创建 `NativeOptions` 前读取主显示器缩放或依赖 egui 的逻辑像素（egui 的 `inner_size` 本身就是逻辑点，通常无需额外换算，**以实机验收为准**）。

### 7.3 组件 API 约定（示例）

统一通过语义函数构造控件，避免散落颜色字面量：

```rust
// widgets/button.rs
#[derive(Clone, Copy)]
pub enum ButtonKind { Primary, Secondary, Ghost, Danger }
#[derive(Clone, Copy)]
pub enum ButtonSize { Lg, Md, Sm }

pub fn button(ui: &mut egui::Ui, label: &str, kind: ButtonKind, size: ButtonSize) -> egui::Response {
    let (h, pad, font) = match size {
        ButtonSize::Lg => (36.0, 14.0, 13.0),
        ButtonSize::Md => (32.0, 12.0, 13.0),
        ButtonSize::Sm => (28.0, 10.0, 12.0),
    };
    let (fill, stroke, fg) = match kind {
        ButtonKind::Primary => (PRIMARY_600, Stroke::NONE, Color32::WHITE),
        ButtonKind::Secondary => (SURFACE, Stroke::new(1.0, BORDER_STRONG), TEXT_PRIMARY),
        ButtonKind::Ghost => (Color32::TRANSPARENT, Stroke::NONE, TEXT_SECONDARY),
        ButtonKind::Danger => (SURFACE, Stroke::new(1.0, DANGER_BD), DANGER_FG),
    };
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(font).color(fg).strong())
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(R_SM))
            .min_size(Vec2::new(0.0, h)),
    )
}
```

> 悬停/按下色：egui `Button::fill` 不区分状态时，可用 `ui.interact(rect, id, Sense::click())` 自绘，或根据 `response.hovered() / is_pointer_button_down_on()` 选择 `PRIMARY_700 / PRIMARY_800`。推荐在 `widgets/button.rs` 内封装为 `primary_button(ui, label)` 等快捷函数，对外只暴露语义。

**状态胶囊（自绘，约 40 行）要点**

```rust
pub enum PillState { Ready, Busy, Loading, Error, Neutral }
// 1) 用 ui.allocate_exact_size(vec2(估算宽, 26.0), Sense::hover()) 预留空间；
// 2) painter.rect_filled(rect, CornerRadius::same(13), bg) + rect_stroke(rect, radius, Stroke::new(1.0, bd), StrokeKind::Inside)；
// 3) 圆点：painter.circle_filled；spinner：ui.put(小 rect, Spinner::new().size(11.0).color(fg))；
// 4) 文案用 fg 色 12px；耗时/计数用 FontFamily::Monospace；
// 5) 取消按钮：ui.interact(小 rect, id, Sense::click())；
// 6) 无障碍：resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, legacy_text))。
```

**AlertBanner**：`Frame::new().fill(bg).stroke(Stroke::new(1.0, bd)).corner_radius(R_MD).inner_margin(Margin::same(10)).show(ui, |ui| { ui.horizontal(|ui| ...) })`；路径框用 `Frame::new().fill(Color32::from_white_alpha(184)).stroke(...).corner_radius(R_XS)` + `ScrollArea::vertical().max_height(88.0)`。

**模态**：`egui::Modal::new(Id::new("settings_modal")).frame(Frame::new().fill(SURFACE).corner_radius(R_LG).inner_margin(Margin::same(0)).shadow(SHADOW_DIALOG)).backdrop_color(Color32::from_black_alpha(82)).show(ctx, |ui| { ... })`；宽度固定 480，标题/底栏固定、中间 `ScrollArea::vertical().max_height(...)`。

**Toast**：`ToastState { text: Option<(String, Instant, ToastKind)> }` 在 `Desktop` 中保存；`logic()` 每帧检查过期并 `ctx.request_repaint_after(剩余时间)`；`ui()` 末尾用 `egui::Area::new(Id::new("toast")).anchor(Align2::CENTER_BOTTOM, [0.0, -26.0]).order(Order::Foreground)` 绘制。

**拖拽悬停**：`ctx.input(|i| !i.raw.hovered_files.is_empty())` 为真时，在 `CentralPanel` 之上用 `Area` + `Order::Foreground` 画整窗浅蓝遮罩与虚线内描边，并显示「松开鼠标开始识别」。

**抽屉**：`egui::SidePanel::right("history").resizable(false).exact_width(DRAWER_WIDTH)` 仅在工作区 `ui.horizontal` 内使用（`ui.allocate_ui_with_layout` 或嵌套 `Panel` 需按 eframe 0.38 实际嵌套能力调整；最稳妥做法是工作区自绘两栏 `ui.horizontal(|ui| { editor; drawer })`，窄窗时 drawer 以 `Area` 覆盖）。

### 7.4 与现有测试 / 无障碍的兼容

现有 `egui_kittest` 用例通过**可见或无障碍标签**查找控件。改造时二选一：保留相同 accessible name，或在同一 PR 中同步更新用例。必须保留的文案：

| 现有测试标签 | 新界面中的承载方式 |
|---|---|
| `PP-OCRv6 Small · 拖入 PNG 或 JPEG 图片识别` | 状态胶囊复合控件通过 `widget_info` 暴露兼容标签；或更新用例为「PP-OCRv6 Small」+「就绪」+ 空状态标题 |
| `PP-OCRv6 · 正在加载模型…` / `PP-OCRv6 · 模型未加载` | 胶囊 `widget_info` 兼容标签（或更新用例） |
| `初始化失败：模型文件缺失` / `识别失败` / `未识别到文字` / `无法读取图片…` | AlertBanner 正文保留完整错误字符串（标题可另起），测试用 `get_by_label_contains` 仍可命中 |
| `截图识别` / `截图识别（仅 Windows）` / `截图识别 (Ctrl+Shift+F4)` | 主 CTA 按钮标签保持 `截图识别`，快捷键用独立 `kbd` 文本渲染为兄弟元素（不拼进按钮名）；`capture_label()` 同步调整 |
| `复制全部` `合并复制` `合并断行` `查找替换` `历史` `设置` `导入旧版参数` `重试加载模型` `清空历史` `复制` `查找下一处` `替换` `全部替换` `保存设置` `读取并预览` `应用到当前会话` `恢复默认` | 保持为对应按钮的 `Button::new("…")` 文本或 `widget_info` 名称；「合并复制」调整为菜单项「合并并复制」时需更新对应用例 |
| `当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用` | warning Alert 正文原样保留 |
| `检测边长：旧版 0，已调整为上限 4000` | 对比卡保留该字符串（可加粗/高亮，不改字） |
| `模型目录` 输入框标签、`未找到匹配项` | 输入框 `labelled_by` 保留；无匹配文案改为「未找到」时更新用例 |

无障碍补充要求：图标按钮必须有 `widget_info` 名称 + `on_hover_text`；状态胶囊文本、Alert 标题、Toast 文案均通过标准 `Label` 或 `widget_info` 暴露；焦点顺序遵循「头部 → 操作栏 → 编辑区 → 抽屉/模态」；模态打开后 `Modal` 自带焦点陷阱，关闭后焦点回到触发按钮。

### 7.5 分阶段实施与验收

| 阶段 | 内容 | 验收标准 |
|---|---|---|
| **P0 · 视觉基座**（1） | 新增 `theme.rs` 并在 `Desktop::start` 应用；`apply(ctx)`、主窗口尺寸 720×520 / 最小 420×360；按钮、输入框、Switch、Segmented 基础样式 | 全局无默认暗色残留；所有文字对比度达标；`cargo test --workspace` 通过 |
| **P0 · 主窗口重构**（2） | AppHeader + StatusPill + ActionBar（主 CTA / 结果操作 / 面板开关 / ⋯）；AlertBanner 替换裸文字；Toast 系统；拖拽悬停遮罩；空状态；卡片头（字数/行数/清空）；查找栏计数与上一处 | 空 / 就绪 / 识别中 / 成功 / 空结果 / 各类失败 6 种状态与设计稿一致；复制、自动复制、保存均有 Toast；窄窗 420 不折行错位；新交互有 `egui_kittest` 用例 |
| **P1 · 次级层**（3） | 历史改为右侧抽屉（含清空确认、空状态、载入编辑）；设置改模态（分组、字段帮助、脏状态、取消/恢复默认、重启提示）；旧版导入改模态（对比卡、错误态）；次级层互斥 | 同刻仅一个次级层；设置校验失败不丢已保存文件（沿用现有测试）；窄窗下抽屉/模态覆盖正确 |
| **P1 · 框选浮层**（4） | 压暗、2px 描边 + 外白环 + 四角手柄、尺寸标签、顶部提示条、`<4×4 px` 取消 | 单屏 100%/150%、混合 DPI 多屏实机通过 HANDOFF #24 表格；Esc/右键/托盘取消无残留 |
| **P2 · 品牌与打磨**（5） | 多尺寸托盘 ICO、菜单加「截图识别」、tooltip 随状态、首次关闭到托盘提示；Ctrl+F / Ctrl+, / F3 快捷键；文案统一 | 托盘图标在 100%/150%/200% 清晰；快捷键表全部可用且不与输入框冲突 |
| **P2 · 可选能力**（6） | `rfd` 文件/目录选择（选择图片…、浏览…）；「重启应用」按钮；主题切换 | 需产品确认依赖与范围（见 §7.6） |

### 7.6 风险与待确认

1. **新增依赖**：「浏览…」「选择图片…」需要文件对话框。egui 本身不提供原生对话框，建议引入 `rfd`（MIT/Apache-2.0）。若不接受新依赖，去掉这两个按钮，保留路径输入与拖拽。
2. **egui 自绘控件**：`StatusPill`、`Switch`、`SegmentedControl` 若要完全还原设计稿，需要自绘交互与键盘焦点支持；工作量约 0.5–1 人日/个。可先复用 `Button::selectable` 与 `Slider` 默认样式并套令牌色，再迭代。
3. **框选浮层压暗与文字绘制**：GDI 下需要 `AlphaBlend` 或分层窗口实现半透明遮罩，并处理多屏负坐标；必须在 Windows 实机按 HANDOFF #24 用例回归。
4. **清空编辑区的撤销**：egui `TextEdit` 支持 Ctrl+Z（若启用了 undoer 特性/默认行为），需实测确认；若撤销不可用，清空动作改为行内二次确认。
5. **与现有测试的取舍**：保留全部旧标签会使部分文案（如 `PP-OCRv6 Small · 拖入 PNG 或 JPEG 图片识别`）与新视觉并存略显冗余；建议在实现 PR 中一次性更新 `egui_kittest` 断言到新文案，并用 `widget_info` 仅兜底关键状态。
6. **托盘 tooltip 随状态更新**：`tray-icon` 支持 `set_tooltip`，需在引擎状态变化处调用；图标多尺寸打包进 ICO 资源。
7. **历史时间戳 / 耗时字段**：当前 `history: VecDeque<String>` 不含元信息；需改为 `HistoryEntry { text, at, chars, elapsed }`，并同步修改 `trim_history` 与接收逻辑（不影响过期结果过滤语义）。

---

## 8. 假设与待补充

| 项 | 内容 |
|---|---|
| 假设：用户 | 高频「截图取字」的 Windows 办公用户；未提供真实画像与使用数据 |
| 假设：主题 | v1 仅浅色；深色令牌就绪不启用 |
| 假设：依赖 | 允许新增 `rfd` 用于文件/目录选择；不允许则移除「浏览…」「选择图片…」按钮 |
| 假设：框选阈值 | 拖动小于 4×4 逻辑像素视为点按取消；需与 `ScreenBounds::read_drag` 现有行为核对后统一 |
| 假设：历史数据 | 仅保留在内存，退出清空（与现状一致）；新增时间/字数/耗时字段 |
| 假设：自动重启 | 「需重启生效」仅提示，不提供自动重启 |
| 待补充：品牌资产 | 正式 Logo、产品名中英文写法、托盘图标源文件（当前按「天若 OCR」+ 扫描框图形设计） |
| 待补充：业务数据 | 未编造任何转化率、用户量、性能目标；耗时示例（0.72 s / 0.6 s）仅为占位示意，实际数值取自运行时 |
| 待验证：Windows 实机 | 自绘控件的中文渲染、混合 DPI、浮层遮罩、托盘中尺寸、模态焦点与 IME |

---

*本内容由 AI 生成，请核实后使用。*
