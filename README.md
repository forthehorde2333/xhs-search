# xhs-search-rs

> **一个单文件 exe，把小红书当默认信息源之一，查人的真实经验。**

`xhs-search-rs` 是 `xhs-search` 的 Rust 重写版：一个不依赖 Python、Node.js 或 Spider_XHS 源码的 Windows x64 命令行工具。下载一个 `xhs-search.exe` 就能搜索小红书笔记、抓取详情与全部评论（含楼中楼）、下载内容大图，并把结果落成可追溯的文件夹与 Markdown；也可用手机验证码登录刷新 cookies。

适合场景：攻略、测评、避坑、消费决策、考试考证、生活技巧、真实报价——凡是答案主要在「别人的经验」里的问题。代码/API/官方规范/法律条文/医疗诊断这类必须权威出处的话题，它明确不做。

## 为什么值得用

- **单文件 exe，零运行时依赖**：不需要安装 Python、Node.js，也不需要克隆 Spider_XHS 或维护 venv。签名、HTTP 客户端、评论分页、落盘逻辑全部用 Rust 实现，exe 独立运行。
- **快**：实测（同一账号）`search` 返回 5 条约 **1.9 秒**；`fetch` 1 条约 **7.5 秒**（详情 + 全部评论 + 大图下载 + Markdown）。
- **与 xhs-search 兼容**：沿用同一个 `XHS_HOME`（缺省 `~/.xhs-search`）与 `bin/cookies.json`，子命令、输出文本与落盘文件结构对齐 `xhs-fetch.cjs`。
- **评论取全**：抓取完整评论列表，含楼中楼；单条失败不中断整批，汇总失败项继续跑。
- **落盘可追溯**：每次搜索一个独立文件夹，索引、精简清单、下载的大图、整理好的 Markdown 都在，交付时路径给得出。

## 安装

两种方式任选其一：

1. **下载预编译的 `xhs-search.exe`**（Releases 页）：放到任意目录，并加入 `PATH`（Windows 示例：`setx PATH "%PATH%;<安装目录>"` 后重开终端，或系统环境变量界面添加）。安装后运行 `xhs-search.exe check` 自检依赖与 cookies、`xhs-search.exe --selftest` 自检纯函数（不联网）。
2. **从源码构建**（需要 Rust 工具链）：

```bash
cargo build --release
```

产物位于 `target/release/xhs-search.exe`；如果指定了 MSVC 目标，则在 `target/x86_64-pc-windows-msvc/release/xhs-search.exe`。

构建提示：`wreq` / `btls-sys` 需要 `libclang`、`nasm` 与 `cmake`。设置 `LIBCLANG_PATH` 指向 LLVM 的 libclang 目录，并确保 `nasm`、`cmake` 在 `PATH` 中（可安装 LLVM 与 NASM，或用 `cargo install cmake` 等替代）。

## 快速开始

### 1. 设置 `XHS_HOME`（可选）

所有数据通过环境变量 `XHS_HOME` 定位，**未设置时默认为 `~/.xhs-search`**：

```
$XHS_HOME/
├── bin/cookies.json        # 登录态（至少含 a1、web_session、gid）
├── bin/.pending_login.json # login send 后暂存的待验证会话（verify 成功/失败后清除）
├── spider/                 # 仅 check 会检查；search/fetch 不读取
└── <关键词>-<时间戳>/       # 每次搜索的落盘目录
```

换位置只需设一个环境变量：

```powershell
$env:XHS_HOME = "<你的数据目录>"
```

### 2. 准备 `$XHS_HOME/bin/cookies.json`

文件里是登录后的 cookie 列表，至少包含 `a1`、`web_session` 与 `gid`（`web_session` 是 HttpOnly，浏览器 `document.cookie` 读不到）。`gid` 是内容接口 `mns0301` 所需的环境指纹；缺 `gid` 时搜索会退到 `0101` 档位并报错「首版只支持 mns0301」：

```json
{ "cookies": [ { "name": "a1", "value": "..." }, { "name": "web_session", "value": "..." }, { "name": "gid", "value": "..." } ] }
```

三种准备方式：

- **从 xhs-search（Node + Python 版）复制**：如果本机已有 `~/.xhs-search/bin/cookies.json`，直接复制到本工具的 `XHS_HOME/bin/cookies.json` 即可，两个版本可以共用同一份登录态。
- **用 `login` 子命令手机验证码登录**：先 `login send <手机号>` 发送验证码，再 `login verify <手机号> <验证码>` 完成登录，成功后自动写回 `$XHS_HOME/bin/cookies.json`（详见下方「用法」）。
- **手工准备**：按上面的 JSON 格式写入 `a1`、`web_session` 与 `gid`。

> 验证码登录仅在本人账号使用。登录链路需要真实网络访问小红书接口，并用内嵌的 rquickjs 执行平台下发的 websectiga 脚本（不需要 Node.js / Python）；`login send` 与 `login verify` 均返回 JSON（`ok` / `msg` 等字段），退出码为 0，请以 `ok` 判断成败。

> `$XHS_HOME/spider` **仅 `check` 需要**：`check` 会顺带检查 `spider/apis/xhs_pc_apis.py` 是否存在（沿用旧版目录结构的兼容检查）。`search` 与 `fetch` 不读取它；不跑 `check` 时可以不建 `spider/`。

### 3. 自检

```powershell
.\xhs-search.exe --selftest
.\xhs-search.exe check
```

`--selftest` 是纯函数自检，不联网；`check` 检查依赖与 cookies 是否就位（缺件也会退出 0，只打印缺什么）。

## 用法

```powershell
# 搜索：落盘 + 打印带互动数的精简清单（条数默认 20）
.\xhs-search.exe search "跑步配速" 15

# 取详情：逐条取详情 + 全部评论（含楼中楼）+ 下载大图 + 输出 Markdown
.\xhs-search.exe fetch "$env:XHS_HOME\跑步配速-20261219-120000" --picks 1,3,5

# 依赖自检（不联网）
.\xhs-search.exe check

# 纯函数自检
.\xhs-search.exe --selftest

# 手机验证码登录（仅本人账号）：先发送验证码，再提交验证码
.\xhs-search.exe login send <手机号>
.\xhs-search.exe login verify <手机号> <验证码>
```

提示：`fetch` 会逐条抓取，单条失败不会中断；长任务请放后台跑，再取输出。

`login` 流程说明：

1. `login send <手机号>` 发送验证码，返回 `{"ok":true,"msg":"验证码已发送"}`（或 `ok:false` + 原因），并把待验证会话暂存到 `$XHS_HOME/bin/.pending_login.json`。
2. `login verify <手机号> <验证码>` 校验验证码并完成登录，成功后写回 `$XHS_HOME/bin/cookies.json` 并清除 pending 文件，返回 `{"ok":true,"msg":"登录成功","user":...,"red_id":...,"cookie_count":...}`。
3. 仅支持 +86 手机号；`verify` 失败（验证码错误、接口异常、正式会话校验失败等）会清除 pending 会话，需要重新 `send`。`verify` 业务失败或正式会话校验不通过时返回 `{"ok":false,"msg":"验证失败: ..."}` 等；传输异常返回 `{"ok":false,"msg":"Error: ..."}`。

退出码：

| 场景 | 退出码 |
|---|---|
| 成功 | 0 |
| 缺 cookies、bootstrap 失败、读写失败等 | 1 |
| `--picks` 为空或越界 | 2 |
| 搜索零结果 | 4 |
| `fetch` 全部失败 | 1 |
| `login send` / `login verify` | 始终 0（成败看输出 JSON 的 `ok`） |

## 输出结构

每次搜索在 `$XHS_HOME` 下建独立文件夹 `<关键词>-<YYYYMMDD-HHMMSS>/`：

```
<关键词>-<时间戳>/
├── feeds.json           # 搜索结果（id / share / title / user / type / liked / collected / comments / images）
├── feeds-index.txt      # 精简清单（编号 + 收藏/赞/评/图 + 标题）
├── 图/<id>-NN.webp       # 内容大图（小于 60000 字节的图跳过不下载）
└── 笔记-<目录名>.md      # 详情 + 全部评论（含楼中楼）+ 已下载大图清单
```

- `feeds.json` 保留搜索结果字段；`share` 是 `xsec_token`，`fetch` 用 `id` + `share` 拼笔记 URL。
- `feeds-index.txt` 每行一条，格式为 `[编号] 收藏 N · 赞 N · 评 N · 图 N | 标题`。
- 图片按原图字节数过滤：小于 60000 字节的多为封面/装饰图，不下载；内容长图才保存。
- `笔记-<目录名>.md` 是交付主体，含标题、作者、互动数、正文、评论（含楼中楼）与已下载大图路径。

## 已知边界

- **需要有效 cookies**：至少包含 `a1`、`web_session` 与 `gid`（`gid` 是内容接口 `mns0301` 所需；缺 `gid` 时搜索退到 `0101` 档位并报「首版只支持 mns0301」，退出 1）。登录过期时命令会报错退出（非 0），需要重新准备 cookies。
- **风控与限流**：小号被限流是常态，别高频搜；搜索接口偶发卡到超时，换词或过一会儿再试。`-104` 表示账号本身没有搜索接口权限，换号，不是签名或 cookie 问题。
- **视频笔记未覆盖**：本工具不处理视频（含字幕）。
- **手机验证码登录**：`login send <手机号>` / `login verify <手机号> <验证码>` 走真实网络，依赖内嵌 rquickjs 执行平台下发的 websectiga 脚本，需要用户本人在自己手机上接收验证码，仅支持 +86 手机号。`send` 成功后待验证会话写入 `$XHS_HOME/bin/.pending_login.json`；`verify` 成功才写回 `$XHS_HOME/bin/cookies.json` 并清除 pending。`verify` 失败会清除 pending 会话，需要重新 `send`；失败不会改动已有 cookies.json。
- **评论接口偶发异常**：单条笔记失败会记入失败汇总并继续；全部失败才退出 1。
- **关键词选择**：过长尾或零结果的关键词可能等到超时；用能搜到东西的短词，拿到列表后再筛。
- **范围限制**：不做发布/点赞/收藏/关注，不做批量并发抓取，不做二维码登录。

## 与 xhs-search（Node + Python 版）的关系

- **同源同接口**：本仓库是 `xhs-search` 的 Rust 重写版，CLI 语义（`search` / `fetch` / `check` / `--selftest` / `login send` / `login verify`）、输出文本与落盘结构对齐公开版 `xhs-fetch.cjs`。
- **共用数据目录**：两边都读 `XHS_HOME`（缺省 `~/.xhs-search`）下的 `bin/cookies.json`，格式一致，可以直接共用登录态与落盘目录。
- **独立运行**：本版不需要 Python、Node.js、`spider-venv` 或 Spider_XHS 源码；`check` 对 `spider/apis/xhs_pc_apis.py` 的检查只是兼容旧目录，`search`/`fetch` 不读取它。
- **数据来源**：`assets/` 中的签名常量与指纹模板参考自公开的 Spider_XHS 项目（MIT）与公开接口行为，仅用于兼容既有 xhs-search 的签名流程；本项目不打包 Spider_XHS 源码。
- **迁移**：把原 `~/.xhs-search/bin/cookies.json` 复制到新位置即可；也可直接用 `login send` / `login verify` 在工具内刷新 cookies。

## 免责声明

本项目只做技术分享：抓取到的数据如何使用、是否符合平台规则，由使用者自行负责。请遵守平台条款与当地法律法规，不鼓励批量抓取、公开转发或任何绕过风控限流的手段；本项目不提供也不支持此类用法。

## License

MIT License，见 [LICENSE](./LICENSE)。
