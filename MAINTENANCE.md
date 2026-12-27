# Madify Custom 维护说明

本仓库是 Madify 的非官方定制版，保留上游 MIT 许可和翻译模块原贡献者署名。当前上游基线 v1.2.3 / d87baa44dd11a4bcaab95943d0bc99648ca4093e，定制版 r3。

## 更新

- 从 [Madify 正式发行](https://github.com/madriztra/Madify/releases/latest) 确认稳定版本及对应的 [Madify-Source](https://github.com/madriztra/Madify-Source) 提交。
- 保留双语/普通页面翻译、固定中文目标、AI 引擎接口、划词功能和管理式更新功能。
- 先在独立候选分支合并并审查冲突，再执行 README 中的测试及 portable 编译；在隔离配置中验证启动、翻译、原文恢复及旧配置兼容。
- 发布包仅包含便携 EXE、必要的 WebView2 Loader、许可证和校验值；不包含任何浏览数据、个人文档、密码、OAuth 或 API Key。
- 应用仍检查上游版本，但不会自动用官方安装程序覆盖定制功能。更新时正常退出，保留数据目录，并备份原 EXE。

## AI 翻译

Google 默认，无需 Key；AI 可选择智谱、腾讯混元、自定义 HTTPS 兼容接口，用户自行配置各自的密钥。私密配置文件使用 Windows DPAPI 加密，不参与云同步。AI 调用只在主动点击页面翻译后发起，由受限网页会话控制，导航与恢复原文撤销会话。不自动重试或静默切换付费接口。使用第三方服务可能产生费用，具体价格以各平台为准。

划词独立使用 Google，以保留词典和快速查词。r3 修复了划词请求页面标识、超时和过期结果覆盖；双语译文采用安全块内换行或紧随被截断标题的方式，不修改网站原样式，对紧凑且无法安全插入的界面保持原文。

## 规范

向上游贡献时遵守上游项目要求。定制版采用 MIT 许可，不含私有维护记录及用户密钥。

## Hy-MT3 本地翻译（r4）
- 选择地址栏翻译图标 → 引擎 → Hy-MT3 本地翻译。需先运行本机 llama.cpp 兼容服务，模型别名 Hy-MT3-1.8B，监听 127.0.0.1:8089；固定接口 http://127.0.0.1:8089/v1/chat/completions，服务关闭时明确报错，无静默回退。
- 本地引擎支持原生划词、普通整页与双语翻译。普通/双语目标为简体中文，划词支持中→英自动切换或手动选择目标语言；本地模型不提供 Google 结构化词典/音标。云端引擎及其划词 Google 行为保留。
- 本地请求单段、直连且禁用代理与重定向，不发送任何 API Key 或远程地址。原自定义 AI 仍强制 HTTPS；本地引擎不改变远程凭据/隐私设置。
- Hy-MT3 Q4_K_M 官方权重另行下载：https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF 。推荐 llama.cpp，4096 上下文、单并发、按需启动、空闲休眠。模型与服务不包含在浏览器 ZIP。
- 测试：79 Rust 单元测试，DOM、菜单回归，以及 Windows 隔离配置真实 Hy-MT3 英/日双语、划词、恢复原文均通过。

## 原生 PDF 双栏翻译（r5）
- 打开 PDF → 地址栏翻译图标 → 开启 PDF 分栏翻译；也可在原生 PDF 右键菜单开启。左侧保留 WebView2 原生 PDF，右侧原生可滚动译文栏；拖动中间分隔线改变宽度，右上角 × 完全关闭并恢复全宽，复制按钮仅显式点击时写入剪贴板。切换页面/关闭栏时结束选区监听。
- 实时模式仅使用 Hy-MT3 本地服务（127.0.0.1:8089，无云端回退），松开鼠标后读取当前 PDF 可访问文本选区，不截屏、不读剪贴板、不注入受保护 PDF 内部；监听仅在栏打开时运行，前台窗口限定，去重、合并最新选区，并在关栏后停止发新段落请求。扫描 PDF 无可选文本层时需 OCR。
- 保留右键「翻译所选文字」：栏打开时送入本地右栏，栏关闭时使用已选择的翻译引擎并显示原生可滚动译文浮窗。网页原有全部翻译功能不变；本地服务关闭时明确提示启动。
- 测试：81 Rust 单元测试（含本地连接失败禁止云端回退、PDF 路径与限额）；DOM/菜单回归通过；实际 Windows 原生 PDF 两列合成文档选一句和三句自动输出、拖分隔线、关闭恢复全宽；纯扫描图像 PDF 无文本层时不发请求。

## PDF 分栏独立引擎（r6）
- 右栏标题下方点击当前引擎，可选 Hy-MT3、Google、百度、GLM、混元 MT-7B、自定义 HTTPS AI；每次打开以本地为默认，独立于网页引擎。显式切换会重新翻译当前选区，在线服务只发送选中文字，可能产生费用；没有自动云端回退。隐私窗口仅本地。
- 百度使用官方通用文本翻译 API：https://fanyi-api.baidu.com/product/11 ，需 APP ID 和密钥，DPAPI 本机加密；无需上传全文，按标准版限额分段并至少间隔 1.05 秒。用户需自行开通、填写并核对额度。其他 AI 复用现有配置。旧引擎任务在切换/关闭时取消后续段落并丢弃过时结果。
- 82 Rust 测试通过（百度官方签名例、响应解析、模拟 AI、本地接口），菜单/DOM 回归通过；实际 Windows 原生 PDF Google→Hy-MT3 切换、翻译当前选区、关闭恢复全宽通过。百度及付费/配额 API 未使用真实 Key 实测。

## PDF 长选区准确捕获（r7）
- 用户报告原生 PDF 第 27 行选区被 UIA 偏移到 28 行。改为真实原生 WebView2 ContextMenuTarget.SelectionText，UIA 仅用于判断选区变化，不把 UIA 字符串交给翻译。仅前台 PDF 分栏开启时监听鼠标选区、快速拖选等信号；限定原生 WebView 子 HWND 发起键盘菜单事件，必要时使用原生鼠标菜单事件；程序匹配当前 PDF tab、探测序号、时间与 DPI，不展示自动探测菜单、不执行命令、不访问系统剪贴板。关闭栏/切页停止监听，无跨应用钩子。
- 打开分栏留空，已有选区的 PDF 右键入口直接触发翻译。长选区上限 16000 UTF-16 单元；按完整句优先分批，边译边显示，标题栏显示段数；换选区取消未发送分段并拒绝旧结果，保留已完成译文和错误提示。六引擎及本地默认保留。
- 测试：实际 36 行合成 PDF 中第 27 行准确输出，连续14句选区到末尾、滚动后第30行及第27行、反向拖选、翻译期间重新选择、关闭恢复全宽通过。85 Rust 单测及 DOM、菜单回归；仅使用合成测试文档。PDF 扫描无文本层仍需 OCR。

## r8 Web bilingual rendering
Original text and translated text are checked against actual browser line geometry. A safe normal-flow sibling is used where needed; if no safe location exists, the corresponding translation is skipped instead of overlapping or appearing above the original. The r8 Chromium regression runs against synthetic HTML using a mocked translation response: `node tests/bilingual-layout.cjs`. No browsing profile, credentials or research data are included.

## r9 PDF toolbar and engine order
A native translation toggle occupies a measured free slot in the PDF viewer toolbar; the address-bar entry and context menu remain as fallbacks when the window is too narrow. Only accessible toolbar geometry is queried after layout changes, never the document contents. Per-profile PDF engine ordering, selected engine and sidebar width persist locally; Google is the normal default, online translation sends only an explicitly selected passage, local mode remains available and private windows use only the local provider.

## 单词发音与欧路生词本（r10）
- 英文单词网页划词卡显示发音和星标，右键选择单词也可发音或收藏；PDF 分栏选择单词后出现发音/收藏。网页浮层收藏经本机确认，防止网页代替用户提交；隐私窗口不允许收藏。
- 使用同目录 WordTools.exe，按需调用 Windows SAPI 英语语音；不启动常驻语音服务。NativeSearch 和 Madify 共用同一份欧路授权：从翻译引擎菜单进入“欧路生词本授权”，在本机窗口粘贴官方完整 NIS 授权值，验证后 DPAPI 加密保存。仅向欧路发送明确选择的单词，不提交句子或浏览历史；默认英语生词本，手机使用同一账号同步。真实收藏需用户授权后验证。
- 构建另执行 `wordtools/Build-WordTools.ps1 -Zig C:\path\zig.exe -Output C:\path\WordTools.exe`（Zig 0.15.2）。将 WordTools.exe 与 Madify.exe、WebView2Loader.dll 同目录；升级时保留此组件。88 Rust 测试、DOM 快速查词/星标合成点击保护、双语排版及菜单测试通过。
