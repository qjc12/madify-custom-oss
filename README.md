# Madify Custom | Madify 双语翻译定制版

基于 [madriztra/Madify-Source](https://github.com/madriztra/Madify-Source) 的独立开源定制版，保留原项目 MIT 许可与作者署名，包括翻译模块原贡献者 [PhamTriHien](https://github.com/PhamTriHien)。本项目并非 Madify 官方发行。

**[下载 Windows x64 便携版](https://github.com/qjc12/madify-custom-oss/releases/latest)**

## 定制功能

- 原生网页双语对照翻译：英文、日文等原始文本与简体中文译文并列，保留链接和原文，可恢复。
- 普通页面翻译：自动识别源语言，目标为简体中文。
- 自选翻译引擎：Google（默认无需 Key）、智谱 GLM-4.7-Flash、腾讯混元 MT-7B，兼容 OpenAI API 的自定义 HTTPS 模型，以及无需 Key 的 Hy-MT3 本地翻译。
- 划词快速翻译：选中本地 Hy-MT3 时划词亦使用本地模型；其他模式保留 Google 查词、音标（服务返回时）、词义、朗读和复制。
- 兼容紧凑网页卡片：长标题的译文在安全位置另起行；避免改变网站固定高度、网格、链接和按钮布局。复杂或无法安全插入的区域保留原文，可划词翻译。
- PDF 分栏翻译：保留原生阅读器，左右宽度可拖动，划选原文即在右栏分段翻译，采用原生选区避免文字偏移，支持连续选择及长段落；默认 Hy-MT3 本地，独立选择 Google、百度、智谱、混元或自定义 AI，支持关闭/复制；无需替换 PDF。在线引擎仅发送选区，百度需 APP ID 与密钥。纯扫描件需要可选文本层。
- 管理式升级：保留上游版本检查，不自动运行可能覆盖定制功能的官方安装包。

## 使用

1. 下载并解压 Release ZIP；运行 Madify.exe。Windows 10/11 x64，需 Microsoft WebView2 Runtime。
2. 在地址栏翻译图标中选择「翻译页面」或「双语对照翻译」。
3. 如需 AI 翻译，选择引擎，亲自在应用中保存对应服务的 API Key。自定义需先配置 HTTPS API 地址和模型名。Key 仅在本机通过 Windows DPAPI 加密保存，不包含在此仓库和安装包中。所选模型的费用及配额由服务商决定；不会自动切换至付费模型。
4. 选择 Hy-MT3 本地翻译时，请启动监听 127.0.0.1:8089 的 llama.cpp 服务（模型别名 Hy-MT3-1.8B）；无需 Key、直连本机，模型与服务独立安装，见维护说明。云端 AI 翻译会将文本发送至所选服务，请勿发送敏感内容。

## 构建与维护

当前正式基线为上游 v1.2.3（d87baa44dd11a4bcaab95943d0bc99648ca4093e），定制版 r7。

在 Windows 安装 Rust MSVC 工具链及 Node.js：

    npm ci --prefix tests --ignore-scripts
    node tests/menu.cjs
    node tests/bilingual.cjs
    cargo test -p madify --locked
    cargo build --release -p madify --locked

更多原始项目构建方式见 [上游 README](README.upstream.md)，维护方式见 [MAINTENANCE.md](MAINTENANCE.md)。欢迎提交针对定制功能的 Issue。

## 许可与致谢

源代码遵循 [MIT](LICENSE)，保留原作者 madriztra 及相关贡献者版权；广告过滤数据等第三方内容适用 [THIRD-PARTY.md](THIRD-PARTY.md) 中的许可证。Microsoft WebView2 组件受 Microsoft 相应条款约束。

感谢原作者和所有上游贡献者。
