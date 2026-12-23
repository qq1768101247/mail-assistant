# 邮件取件助手 · Mail Assistant

[English](README.md) | **简体中文**

![Rust](https://img.shields.io/badge/Rust-1.92%2B-orange?logo=rust)
![egui](https://img.shields.io/badge/egui-0.35-blue)
![License](https://img.shields.io/badge/license-MIT-green)

一款用 **Rust + egui**（eframe / egui 0.35）编写的本地桌面邮箱管理软件和邮件取件工具。
界面与使用流程参考 [email.nloop.cc](https://email.nloop.cc/)，账号数据全部保存在本地，支持三类能力：

- **微软邮箱**（Outlook / Hotmail / Live / MSN / 自定义域名）：通过 OAuth2 刷新令牌（refresh token）
  调用 Microsoft Graph 或 Outlook REST 接口取件。
- **iCloud 隐藏邮箱（Hide My Email）**：通过分享链接调用公开的 `/api/messages` 接口取件
  （接口文档：[icloud.mida.vip/docs](https://icloud.mida.vip/docs)）。
- **2FA / TOTP 验证码**（RFC 6238）：支持为每个账号单独配置密钥，也支持临时输入 Base32 密钥或
  `otpauth://` URI 实时生成验证码。

![浅色主题](docs/screenshot-light.png)

## 目录

- [功能特性](#功能特性)
- [界面截图](#界面截图)
- [快速开始](#快速开始)
- [使用说明](#使用说明)
- [接口说明](#接口说明)
- [2FA 验证码（TOTP）](#2fa-验证码totp)
- [环境变量](#环境变量)
- [项目结构](#项目结构)
- [测试](#测试)
- [数据与安全](#数据与安全)
- [常见问题 / 排错](#常见问题--排错)
- [已知限制](#已知限制)
- [开源协议](#开源协议)

## 功能特性

### 账号导入与持久化

- **微软邮箱格式**：每行 6 个字段，用 `----` 分隔：

  ```text
  email----password----client_id----refresh_token----recovery_email----recovery_password
  ```

  同时兼容 4 字段（`email----password----client_id----refresh_token`）和 5 字段格式。若
  refresh_token 本身包含 `----`，解析器会以 token 之后的第一个邮箱格式字段作为辅助邮箱来定位边界。
- **iCloud 格式**：每行以下任意一种写法均可：

  ```text
  email----https://icloud.mida.vip/messages/<email>?token=<token>
  email----<token>
  https://icloud.mida.vip/messages/<email>?token=<token>
  ```

  粘贴卡密内容时常见的装饰行（`=== 卡密内容 ===`、`-----`、`【…】`）会自动跳过。
- 将文本粘贴到 **邮箱数据** 输入框，点击 **解析并导入**（或按 `Ctrl+Enter`）；也可以点击
  **导入文件** 选择 `.txt` / `.csv` / `.log` 文件。
- **智能合并**：新邮箱直接新增；已存在的邮箱（不区分大小写）仅在字段有变化时更新；完全相同的行计为
  「未变化」。同一邮箱以另一种服务类型重新导入时会切换账号类型。无效行会列出原因（缺少分隔符、
  邮箱格式无效、client_id 为空、refresh_token 为空、分享链接无效）。
- **持久化**：账号和界面设置会立即以原子写入方式（临时文件 + 重命名）保存到本地 JSON 文件：
  - Windows：`%APPDATA%\MailAssistant\store.json`
  - 可通过 `MAIL_ASSISTANT_DATA_DIR` 环境变量修改数据目录。
- 取件过程中若微软返回了新的 `refresh_token`（令牌轮换），程序会自动写回账号并保存。
- 数据文件损坏时会备份为 `store.json.corrupt` 并弹出提示，而不是静默丢弃。
- 重新导入账号不会覆盖该账号已配置的 2FA 密钥。

### 账号管理

- 左侧分组栏：全部邮箱 / Outlook / Hotmail / Live / MSN / iCloud / 其他，实时显示数量。
- 邮箱搜索；按导入顺序（默认）或邮箱地址排序。
- 账号右键菜单：查看 / 编辑、复制邮箱、复制密码、复制分享链接（iCloud）、复制 2FA 验证码（已配置
  2FA 密钥时）、复制完整行、复制辅助邮箱、复制辅助邮箱密码。
- 底部 **复制选中** / **复制全部** 按钮按同样的 `----` 格式导出账号（iCloud 账号导出为
  `email----分享链接`），可直接再次导入。
- **账号详情窗口**：查看并编辑所有字段：
  - 微软邮箱：邮箱、密码、client_id、refresh_token、辅助邮箱、辅助邮箱密码。
  - iCloud：邮箱、分享链接。
  - 所有账号：可选的 2FA 密钥。
  - 密码、令牌、分享链接和 2FA 密钥默认以掩码显示，提供显示 / 隐藏和复制按钮。窗口同时显示创建
    时间、更新时间、最近取件时间和最近一次错误及其原始详情。删除账号需要二次确认。

### 邮件取件

- 文件夹标签：全部邮件（收件箱 + 垃圾箱合并去重）、收件箱、垃圾箱。iCloud 账号只有一个收件箱，
  程序会自动隐藏文件夹标签。
- 取件模式：**最新一封** 或 **全部邮件**，数量上限 20 / 50 / 100 封。
- 取件在后台线程执行，界面不会卡顿。
- 邮件列表支持搜索，以及 **全部 / 验证码** 筛选（只显示识别到验证码的邮件）。
- 邮件卡片显示发件人、时间、主题、摘要、文件夹标签、验证码标记以及 **最新** 标记。
- 邮件详情：主题、发件人、收件人、时间；**验证码卡片**支持一键复制（正文中也会高亮验证码）；
  正文文本可选中复制。
- HTML 正文会被安全地转换为纯文本——不执行脚本、不加载远程资源（避免跟踪像素）——同时保留段落、
  列表、表格和链接文字。
- 取件完成后，服务返回的提示（例如 iCloud 分享已过期）会以 Toast 通知显示。

### 验证码提取

- 识别常见中英文模板，例如：`验证码：123456`、`您的验证码为…`、`123456 是您的验证码`、
  `G-482913 is your Google verification code`、`Security code: 123456`、`Use the code 123456`、
  `Login code: 4821`、`Steam Guard code: ABC12`，以及 GitHub 8 位启动验证码
  （`entering the code below: 92674488`）。
- 处理零宽字符、HTML 实体和全角数字；排除邮编、促销码、电话号码、年份和过长的订单号。
- iCloud 邮件优先使用接口返回的 `verificationCode` 字段，为空时再对主题和正文执行本地提取。

### 界面

- **两个主页面**（顶部栏切换）：**📧 邮箱**（邮箱与邮件管理）和 **🔐 2FA 管理**（类似 Ente Auth 的 2FA 管理器，见下文）；当前页面会在重启后保留。
- 简体中文 / English 一键切换；浅色 / 深色主题。
- 自动加载系统中文字体（Windows 使用微软雅黑，macOS 使用苹方，Linux 使用 Noto / 文泉驿）；emoji
  使用 egui 内置的 emoji 字体渲染。
- 右下角 Toast 通知；程序化绘制的窗口 / 任务栏图标。
- 账号列表显示服务商头像 + 标记以及取件状态（最近取件时间或最近失败）。

## 界面截图

| 浅色主题 —— 邮件列表、2FA 卡片与邮件详情 | 深色主题 —— 账号详情（含 2FA 密钥） |
| --- | --- |
| ![浅色主题](docs/screenshot-light.png) | ![深色主题](docs/screenshot-dark.png) |
| **2FA 管理页 —— 浅色主题** | **2FA 管理页 —— 深色主题（English）** |
| ![2FA 浅色](docs/screenshot-2fa.png) | ![2FA 深色](docs/screenshot-2fa-dark.png) |

## 快速开始

### 环境要求

- **Rust 1.92 或更高版本**（在 Windows 11 MSVC 上使用 Rust 1.94 开发与测试）。
- Windows：MSVC 构建工具（安装带 C++ 工作负载的 Visual Studio Build Tools）。
- macOS：Xcode Command Line Tools。
- Linux：C 工具链，以及 `eframe`（X11 或 Wayland）和 `native-tls`（OpenSSL）所需的常见桌面 / TLS
  开发包，例如 `pkg-config`、`libssl-dev`、`libxkbcommon-dev` 以及 X11 / Wayland 客户端库。

### 构建与运行

```powershell
# 从源码运行（debug 构建）
cargo run

# Release 构建：target\release\mail-assistant.exe
cargo build --release
```

构建完成后可直接运行 release 可执行文件：

```powershell
.\target\release\mail-assistant.exe
```

### 首次使用

1. 将账号文本粘贴到 **邮箱数据** 输入框，点击 **解析并导入**。
2. 在左侧列表选中账号，点击 **取件**。
3. 在中间列表点击邮件查看正文并复制验证码。
4. 点击顶部栏的 **🔐 2FA** 打开独立 2FA 窗口，可输入任意 Base32 密钥或 `otpauth://` URI 生成验证码。

### 命令行辅助工具

仓库自带几个复用同一套库代码和数据文件的小工具：

```powershell
# 从环境变量 SEED_TEXT 导入账号到默认数据文件
$env:SEED_TEXT = "email----password----client_id----refresh_token----recovery----recovery_pw"
cargo run --example seed

# 诊断微软账号：依次尝试所有 scope 配置并取 10 封邮件（不打印任何密钥）
$env:TEST_EMAIL = "..."; $env:TEST_CLIENT_ID = "..."; $env:TEST_REFRESH_TOKEN = "..."
cargo run --example probe

# 对数据文件中所有 iCloud 账号取件并输出不含敏感信息的摘要
cargo run --example icloud_check

# 根据 Base32 密钥或 otpauth URI 输出当前 TOTP 验证码
cargo run --example totp -- JBSWY3DPEHPK3PXP
```

## 使用说明

### 邮箱数据输入框

```text
# 微软邮箱（6 字段；4 或 5 字段也支持）
alice@outlook.com----P@ssw0rd!----11111111-2222-3333-4444-555555555555----M.C514_BAY.0.U.-Ctoken----backup@example.com----BackupPass#1

# iCloud 隐藏邮箱（分享链接、仅 token 或裸链接）
sample-alias@icloud.com----https://icloud.mida.vip/messages/sample-alias%40icloud.com?token=<64位十六进制token>
another-alias@icloud.com----<64位十六进制token>
```

- 以 `#` 开头的行是注释；空行以及 `=== 卡密内容 ===` 这类卡密标题行会被忽略。
- iCloud 的 `email----token` 写法默认使用 `https://icloud.mida.vip` 作为主机。
- 无效行会在输入框下方按行号列出原因。

### 邮件列表工具栏

- **文件夹标签**（仅微软邮箱）：全部邮件 / 收件箱 / 垃圾箱。
- **取件模式**：最新一封（取 1 封）或全部邮件；上限 20 / 50 / 100 封。
- **搜索**：匹配主题、发件人、收件人、摘要、验证码和正文。
- **筛选**：全部 / 验证码。
- **2FA 卡片**（选中的账号配置了有效的 2FA 密钥时显示）：实时验证码、剩余秒数、倒计时进度条和
  复制验证码按钮。最后 5 秒倒计时会变红。

## 接口说明

### 微软 OAuth2（Outlook / Hotmail / Live / MSN / 自定义域名）

- 使用 `client_id` + `refresh_token` 向微软身份平台令牌端点
  （`https://login.microsoftonline.com/common/oauth2/v2.0/token`）换取 access token，再调用邮件接口。
- 按顺序尝试多个 **scope 配置**，直到成功为止，并记住每个账号实际可用的配置：

  | 配置 | 接口 | Scope |
  | --- | --- | --- |
  | `graph-rw` | Microsoft Graph | `Mail.ReadWrite` + `Mail.Send` + `offline_access` |
  | `graph-ro` | Microsoft Graph | `Mail.Read` + `offline_access` |
  | `graph-default` | Microsoft Graph | `.default` |
  | `outlook-rw` | Outlook REST v2 | `Mail.ReadWrite` + `Mail.Send` |
  | `outlook-ro` | Outlook REST v2 | `Mail.Read` |
  | `outlook-default` | Outlook REST v2 | `.default` |
  | `no-scope` | 根据 JWT 的 `aud` 声明决定 | 不传 `scope`，沿用令牌原有权限 |

- 错误分类：刷新令牌过期 / 被吊销、需要交互式同意或 MFA（继续尝试下一个更窄的配置）、client_id
  无效、网络 / 代理错误、邮件接口错误或返回结构异常。取件失败的账号会标记为 **⚠ 最近取件失败**，
  详细原因可在账号窗口中查看。
- 接口端点：
  - Graph：`GET {graph}/me/mailFolders/{inbox|junkemail}/messages?$top=…&$select=…&$orderby=receivedDateTime desc`
    （若邮箱以 HTTP 400 拒绝 `$orderby`，会自动去掉该参数重试）。
  - Outlook REST：`GET {outlook}/api/v2.0/me/MailFolders('Inbox'|'JunkEmail')/Messages`。
- HTTP 客户端使用系统证书库和系统代理，同时支持 `HTTPS_PROXY` / `HTTP_PROXY` 环境变量。

### iCloud 隐藏邮箱（`icloud.mida.vip`）

接口文档：<https://icloud.mida.vip/docs>（公开分享收件箱 `GET /api/messages`）。

- 每个 iCloud 别名通过分享链接 `https://<host>/messages/<alias_email>?token=<token>` 访问。程序从链接
  中提取 origin、别名和 token，然后请求：

  ```text
  GET {origin}/api/messages?alias_email=<email>&token=<token>&range=all
  ```

- 该接口没有分页，因此程序请求 `range=all`，在本地按 `receivedAt` 倒序排序后保留最新的
  1 / 20 / 50 / 100 封邮件。
- 字段映射：`fromName` / `fromAddress` → 发件人，`toAddress` → 收件人，`receivedAt`（缺失时回退到
  `createdAt`）→ 时间。正文优先使用 `textContent`，为空时把 `htmlContent` 转为纯文本。用于预读
  填充的不可见格式字符（例如 GitHub 营销邮件的 preheader）会被清除。
- 验证码：接口返回了 `verificationCode` 时直接使用，否则对主题和正文执行本地提取。
- 响应中的 `notices`（例如「分享已过期，仅保留历史邮件」或「收件受限」）会在取件后以 Toast 提示。
  HTTP 401 / `UNAUTHORIZED` 会被识别为 **iCloud 分享链接无效或已失效**。分享过期时接口仍可能返回
  HTTP 200，附带历史邮件和过期提示。
- 所有 iCloud 邮件都归入收件箱文件夹。

## 2FA 验证码（TOTP）

- 实现 **TOTP（RFC 6238）** 和 **HOTP（RFC 4226）**，支持 HMAC-SHA1 / SHA256 / SHA512、4–10 位
  数字和自定义周期（默认：6 位数字、30 秒、SHA1）。
- 支持的密钥格式：
  - 原始 Base32（不区分大小写，忽略空格、`-` 和 `=` 填充），例如 `JBSWY3DPEHPK3PXP`。
  - `otpauth://totp/Issuer:account?secret=…&issuer=…&digits=6&period=30&algorithm=SHA1`
    （`hotp://` 会被拒绝并给出明确提示）。
- **2FA 管理页（类似 Ente Auth）**：点击顶部栏的 **🔐 2FA 管理** 进入：
  - 可添加、编辑、删除任意数量的 2FA 条目。每个条目包含 **名称 / 服务**、可选 **账号**、
    **密钥**（Base32 或 `otpauth://` URI）以及自定义 **备注**。输入 `otpauth://` 链接时会自动解析
    签发方、账号、算法、位数和周期，并在名称 / 账号为空时自动填充。
  - 所有已保存条目的**验证码同时实时显示**在自适应卡片网格中：头像外圈倒计时环、进度条、剩余秒数
    （最后 5 秒变红）、算法 / 位数 / 周期元信息、备注和一键 **复制**（仅复制纯数字）。密钥无效的条目
    会显示具体错误提示。
  - 支持按名称 / 账号 / 备注搜索、按名称或添加时间排序，以及 **从邮箱导入**（把邮箱账号和临时
    验证码工具中已有的密钥导入管理器）。
  - 条目持久化在 `store.json` 的 `totp_entries` 中，重启后仍在；旧版数据文件没有该字段也能正常加载。
- **按账号配置**：在账号详情窗口填写 **2FA 密钥** 并保存，邮件列表会为该账号显示实时 2FA 卡片
  （验证码、剩余秒数、进度条、一键复制；最后 5 秒变红）。账号右键菜单也提供 **复制 2FA 验证码**。
- **临时验证码工具**：在 2FA 管理页点击 **临时验证码**，输入任意 Base32 密钥或 `otpauth://` URI
  即可查看实时验证码、倒计时、算法 / 位数 / 周期 / 签发方 / 账号等信息，支持显示 / 隐藏和复制。
  上次输入会保存在本地设置中。
- 验证码每个周期自动刷新（界面每 250 ms 重绘倒计时）；复制时只复制纯数字。
- 示例（示例密钥 `JBSWY3DPEHPK3PXP`，SHA1 / 6 位 / 30 秒）：

  | Unix 时间 | 验证码 | 剩余 |
  | --- | --- | --- |
  | 59 | `996554` | 1 秒 |
  | 1111111109 | `071271` | 1 秒 |
  | 1111111111 | `358462` | 29 秒 |
  | 1234567890 | `742275` | 30 秒 |
  | 1700000000 | `324550` | 10 秒 |

  这些数值以及 RFC 6238 官方 SHA1 / SHA256 / SHA512 测试向量均已写入单元测试。

## 环境变量

| 变量 | 说明 |
| --- | --- |
| `MAIL_ASSISTANT_DATA_DIR` | `store.json` 所在的数据目录（Windows 默认 `%APPDATA%\MailAssistant`） |
| `MAIL_ASSISTANT_DEMO` | 演示模式：逗号分隔的标志，例如 `1`、`editor`、`icloud`、`2fa`、`totp_editor`、`dark`、`en`。`2fa` 会写入示例 2FA 条目并打开 2FA 管理页；`totp_editor` 会打开添加 / 编辑对话框。演示账号只会写入空数据文件——请把 `MAIL_ASSISTANT_DATA_DIR` 指向临时目录 |
| `MAIL_ASSISTANT_AUTO_FETCH` | 设为 `1` 时启动后自动对选中的账号取件（演示 / 测试用） |
| `MAIL_ASSISTANT_OPEN_2FA` | 设为 `1` 时启动后自动打开 2FA 管理页（演示 / 测试用） |
| `MAIL_ASSISTANT_TOKEN_URL` | 覆盖微软令牌端点（默认 `https://login.microsoftonline.com/common/oauth2/v2.0/token`） |
| `MAIL_ASSISTANT_GRAPH_BASE` | 覆盖 Graph 基础地址（默认 `https://graph.microsoft.com/v1.0`） |
| `MAIL_ASSISTANT_OUTLOOK_BASE` | 覆盖 Outlook REST 基础地址（默认 `https://outlook.office.com`） |

## 项目结构

```text
src/
  main.rs      程序入口、窗口配置与程序化绘制的应用图标
  lib.rs       库入口
  models.rs    数据模型：Account、Mail、分组、Service、Provider、ErrorKind、设置枚举
  parser.rs    `----` 账号行解析器与 iCloud 分享链接解析器
  store.rs     JSON 持久化、合并 / 更新逻辑、损坏文件备份
  htmltext.rs  安全的 HTML → 纯文本转换与 HTML 实体解码
  code.rs      从主题和正文提取验证码
  api.rs       微软 OAuth2 刷新令牌流程（scope 回退）+ Graph / Outlook REST
  icloud.rs    iCloud 隐藏邮箱取件（GET /api/messages）
  totp.rs      2FA 验证码生成（TOTP / HOTP、Base32、otpauth URI、HMAC-SHA1/256/512）
  demo.rs      MAIL_ASSISTANT_DEMO 演示数据
  i18n.rs      简体中文 / English 文案与时间格式化
  theme.rs     浅色 / 深色配色、中文字体加载、egui 样式
  widgets.rs   自绘按钮、徽标、文本截断、验证码高亮
  app.rs       egui 应用：布局、交互、编辑窗口、2FA 窗口、Toast
examples/
  probe.rs        诊断工具：用真实微软账号逐个测试 scope 配置并取件
  seed.rs         从环境变量 SEED_TEXT 导入账号到数据文件
  icloud_check.rs 对数据文件中所有 iCloud 账号取件并输出不含敏感信息的摘要
  totp.rs         根据密钥 / otpauth URI 输出当前 TOTP 验证码
tests/
  mock_api.rs     基于本地 mock HTTP 服务器的端到端接口测试
docs/
  screenshot-light.png、screenshot-dark.png、screenshot-2fa.png、screenshot-2fa-dark.png
```

## 测试

```powershell
cargo test
cargo clippy --all-targets
```

- `src/` 内的单元测试：导入解析（含 iCloud 分享链接与卡密标题行跳过）、持久化（含旧数据兼容与 2FA
  密钥保留）、HTML → 文本、验证码提取、OAuth 错误分类、邮件转换、iCloud 响应解析与错误分类、TOTP
  （Base32 解码、RFC 6238 SHA1 / SHA256 / SHA512 向量、`otpauth://` 解析、`JBSWY3DPEHPK3PXP` 已知向量）。
- `tests/mock_api.rs`：基于本地 mock HTTP 服务器的端到端测试，覆盖令牌刷新、scope 回退、
  `refresh_token` 轮换、Graph / Outlook REST 取件、排序 / 数量限制、错误分类，以及 iCloud
  `/api/messages` 取件（排序、数量限制、notices、401 / 400 / 解析错误）。不需要真实账号或联网。
- 当前状态：**77 个单元测试 + 18 个集成测试全部通过**，`cargo clippy --all-targets` 无警告。

## 数据与安全

- `store.json` 以**明文**保存密码、`refresh_token`、iCloud 分享链接（链接中自带读取令牌）、2FA 密钥
  和辅助邮箱信息，仅存放在本机。请勿分享该文件、上传到网盘或提交到代码仓库。
- **复制完整行**、**复制全部** 以及账号窗口中的复制按钮会把敏感字段（包括 iCloud 分享链接和 2FA
  密钥）写入剪贴板——使用后请记得清空剪贴板。
- 错误详情中可能包含微软或 iCloud 返回的请求 / 追踪 ID，但不会包含密码、令牌或分享链接。
- 请仅用于你本人拥有或已获授权管理的邮箱，并遵守对应邮箱服务商的条款。

## 常见问题 / 排错

- **提示「刷新令牌已过期或已被吊销」**：refresh_token 已失效，请用新的 refresh_token 重新导入账号。
- **提示「应用需要交互式登录或 MFA」**：该 `client_id` 对应的应用需要交互式登录或额外授权，无法仅凭
  refresh_token 使用。
- **提示「iCloud 分享链接无效或已失效」**：分享链接已被撤销、过期，或 token 与别名不匹配（HTTP 401）。
  请在账号详情窗口粘贴新的分享链接。若分享已过期但接口仍返回 200，历史邮件仍可查看，并会弹出
  「分享已过期」提示。
- **提示「网络错误」**：检查网络连接；如果访问微软或 iCloud 需要代理，请配置系统代理或设置
  `HTTPS_PROXY` 环境变量。
- **提示「2FA 密钥无效」**：请确认填写的是合法的 Base32（例如 `JBSWY3DPEHPK3PXP`，仅包含 `A–Z`、`2–7`），
  或完整的 `otpauth://totp/…?secret=…` URI，且 `digits` 在 4–10、`period` 在 1–3600 秒、
  `algorithm` 为 SHA1 / SHA256 / SHA512。
- **账号显示「⚠ 最近取件失败」**：右键 → 查看 / 编辑，可查看错误分类和原始详情。
- **Windows 上 `cargo build --release` 报 `LNK1104: cannot open file …`**：通常是项目路径超过 260 个字符
  导致。请把项目移动到较短的路径（如 `C:\mail-assistant`），或使用较短的临时构建目录：
  `cargo build --release --target-dir C:\ma-target`。
- **数据存在哪里？如何备份？**：全部保存在 `%APPDATA%\MailAssistant\store.json`（或
  `MAIL_ASSISTANT_DATA_DIR` 指定目录）。复制这一个文件即可备份或迁移；在软件中删除账号（或删除该文件）
  即可清空数据。

## 已知限制

- 微软邮箱要求 `client_id` + `refresh_token` 支持刷新令牌流程；需要交互式同意或 MFA 的账号无法无头取件。
- iCloud 接口没有分页，也不返回附件文件——程序会拉取全部邮件并在本地保留最新 N 封，附件只以标记显示。
- 2FA 模块只支持 TOTP；HOTP（基于计数器）URI 会被拒绝。
- 取件为手动触发（点击 **取件**），没有后台定时轮询。
- 本地存储为明文 JSON，不提供主密码加密。

## 开源协议

[MIT](LICENSE) © 2026 qq1768101247

作者与维护者：[@qq1768101247](https://github.com/qq1768101247)

第三方 crate 遵循其各自的开源协议。iCloud 集成使用 [icloud.mida.vip/docs](https://icloud.mida.vip/docs)
公开文档描述的分享链接接口；界面参考 [email.nloop.cc](https://email.nloop.cc/)。
