# xhs-cli

[![Release](https://img.shields.io/github/v/release/forthehorde2333/xhs-cli)](https://github.com/forthehorde2333/xhs-cli/releases) [![CI](https://github.com/forthehorde2333/xhs-cli/actions/workflows/ci.yml/badge.svg)](https://github.com/forthehorde2333/xhs-cli/actions/workflows/ci.yml) · [English](README_EN.md)

> **一个单文件 Rust exe，读懂盒外的人间经验——小红书搜索、评论、互动与图文发帖。**

`xhs-cli`（原名 `xhs-search`）是小红书社区的 Rust 命令行工具：不依赖 Python / Node.js 运行时，单文件 `xhs-cli.exe` 即可搜索笔记、抓取详情与全部评论（含楼中楼）并下载内容大图；在你本人账号登录的前提下，还支持发评论、回复评论、删评、点赞、收藏、图床上传、发图文笔记与手机 App 扫码人工解风控。

> **⚠️ 风险与免责声明（使用前必读）**
>
> 本项目是个人学习与技术研究工具，通过非官方接口访问小红书。此类模拟客户端签名与自动化调用方式不符合《小红书用户协议》中关于第三方脚本/工具访问平台的相关约定，存在触发平台风控（HTTP 461/471）、弹验证码、内容限流或影子折叠、账号禁言甚至封禁的风险，使用者须自行承担全部后果。
>
> **仅限本人账号个人低频自用。** 严禁用于批量营销铺量、刷量控评、评论引流（站外导流）、多账号矩阵、虚假测评或商业代发代评（上述行为可能触及《反不正当竞争法》及平台社区规范的严厉处罚）。写操作（评论、点赞、收藏、发帖等）会对真实账号产生公开影响，请务必先预览（不加 `--yes`）确认内容后再执行。接口字段与签名规则可能随平台调整而随时失效。
>
> **原地改稿专项提醒**：`edit` 仅限低频修改本人账号自己的笔记（建议同一账号每天 ≤3 次），严禁批量改稿铺量或营销矩阵。非官方私有接口自动化访问不符合平台《用户协议》，存在账号限流、影子折叠、功能限制甚至封禁风险，使用风险由使用者自行承担。

## 为什么值得用

- **单文件 exe，零运行时依赖**：签名（mns / x-s / x-s-common / RAP）、浏览器 TLS 指纹（wreq + BoringSSL）、评论分页、ROS 对象存储上传全部在 Rust 内完成。
- **数据目录与 Python 前身兼容**：`XHS_HOME` 默认仍是 **`~/.xhs-search`**，cookie 放在 `bin/cookies.json`，搜索落盘文件名保持 `feeds.json` / `feeds-index.txt` 不变——从旧版升级无需重新登录。
- **最严写操作安全闸**：互动/发帖写命令不加 `--yes` 零网络预览；`edit` 不加 `--yes` 仅只读拉取本人原稿做改前改后预览（均以退出码 0 结束）；已发出的写请求**绝不自动重试**，防止网络抖动发出重复评论。
- **风控熔断与显式人工验证**：遇 HTTP 461/471 或风控业务码立即以专用退出码 **5** 停止，绝不自动模拟滑块轨迹过验证码；提供显式的 `risk-verify` 命令让你用手机小红书 App 扫码确认。

## 安全护栏（所有写操作与 AI 接入的统一底线）

- **`--yes` 写操作安全闸**：`comment` / `like` / `fav` / `post` / `edit` 等写命令不加 `--yes` 一律只输出预览并以退出码 `0` 结束，绝不修改线上数据（其中 `edit` 会只读拉取本人原稿做改前改后对比，但绝不上传图或发 PUT；互动/发帖 dry-run 更是零网络请求）。
- **写请求绝不自动重试**：PUT/POST 写请求只发一次。`edit` 遇到网络超时、响应非 JSON 或网关 5xx 时返回 `uncertain:true`，绝不替你重发——请先用只读命令 `edit-status` 核对线上状态。
- **`edit` 原地改稿保留笔记 ID**：只改本人笔记的原地更新（改标题/正文/话题/配图/可见范围），不新发笔记；未指定修改的字段一律保留原值，非本人笔记直接拒绝。低频自用即可，不要频繁改稿。
- **风控熔断，永不模拟滑块**：HTTP `461`/`471` 或业务码 `300012`/`300015` 一律以退出码 **`5`** 停止（保留 `verify_type`/`verify_uuid` 供 `risk-verify` 使用）；`code=-100` 登录失效以退出码 **`3`** 停止。本工具**永不自动模拟滑块轨迹或自动破解验证码**，`risk-verify` 仅在用户显式运行时用手机 App 扫码人工确认。
- **MCP 只读 + 服务端强制限速/预算/熔断**：MCP 模式只开放 `search_notes` 与 `read_note_basic` 两个只读工具，写工具一律拒绝；进程内串行、最小间隔 **3 秒**、单会话预算默认 **100** 次（硬上限 500），一遇风控立即熔断，后续调用全部在本地拒绝。
- **导流词风险提醒**：评论、发帖与 `edit` 预览会检测微信/手机号/扫码加群等站外导流特征并给出 `warning` 提醒（仅提醒不阻断），请勿在内容中发布站外联系方式。
- **`doctor` 绝不泄露 cookie**：体检只输出布尔值、计数与固定文案警告，绝不输出 cookie 值；默认零网络。

## 下载与安装

### 方式一：下载预编译包（推荐，无需 Rust/Python 环境）

1. 前往 [GitHub Releases](https://github.com/forthehorde2333/xhs-cli/releases) 下载最新 `xhs-cli-*-windows-x64.zip`。
2. 解压得到 `xhs-cli.exe` 与 `README-安装.txt`，把 `xhs-cli.exe` 放到任意目录或加入系统 `PATH`。
3. 完整性校验：下载页面同附 `SHA256SUMS.txt`（记录 zip 包的 SHA-256 哈希），可用 PowerShell 核对：

   ```powershell
   (Get-FileHash .\xhs-cli-*-windows-x64.zip -Algorithm SHA256).Hash.ToLower()
   # 与 SHA256SUMS.txt 中对应文件名前的哈希字符串比对，完全一致即说明下载未损坏
   ```

4. 自检与体检：运行 `xhs-cli.exe --selftest`（纯函数自检）和 `xhs-cli.exe doctor`（只读环境/登录态体检）。

### 方式二：从源码构建

需要 Rust 工具链与 MSVC 编译环境（另需 `cmake`、`libclang` 与 `nasm` 供 BoringSSL 编译）：

```bash
cargo build --release
```

产物位于 `target/release/xhs-cli.exe`。也可执行 `cargo install --path .` 安装到 cargo bin 目录。

## 登录态（Cookie）

- 数据目录：`XHS_HOME`（未设时默认 `~/.xhs-search`），登录态保存在 `$XHS_HOME/bin/cookies.json`。
- 手机验证码登录：

  ```bash
  xhs-cli login send <手机号>           # 发送验证码
  xhs-cli login verify <手机号> <验证码> # 提交验证码并写回 cookies.json
  xhs-cli login import-cookie "a1=...; web_session=..." # 导入已有 cookie 字符串（也可管道从 stdin 读入）
  ```

- 注意：小红书的 HttpOnly `web_session` 无法通过 `document.cookie` 直接读取；同一账号多处网页端登录可能互相踢下线。
- **不要把 `cookies.json` 的内容发给他人或粘贴到对话/日志里。**

## 命令一览

### 搜索与浏览（只读）

```bash
xhs-cli search "<关键词>" [条数]               # 搜索并落盘（默认 20 条），零结果退出码 4；同时自动把 xsec_token 记入本地索引
xhs-cli fetch <落盘目录> --picks 1,3,5          # 抓笔记详情 + 全部评论 + 大图 + 生成 Markdown
xhs-cli fetch --note <URL或note_id> [--token T] [--comments] [--images] [--out 目录]  # 单篇直读（纯 ID 自动查本地 token 索引）
xhs-cli doctor [--check-network] [--json]      # 只读体检：默认纯本地零网络，绝不泄露 cookie；加 --check-network 才发 1 次只读探针
xhs-cli check                                   # 本地自检（不联网）
xhs-cli --selftest                              # 纯函数自检（不联网）
```

### 评论与互动（写操作，默认预览）

```bash
xhs-cli comment <note_id> --text "内容" [--reply <comment_id>] [--yes] [--json]
xhs-cli delete-comment <note_id> <comment_id> [--yes] [--json]     # 删除自己的评论
xhs-cli like <note_id> [--undo] [--yes] [--json]
xhs-cli fav <note_id> [--undo] [--yes] [--json]
xhs-cli like-comment <note_id> <comment_id> [--undo] [--yes] [--json]
```

- **不加 `--yes`**：输出 `{"ok":true,"dry_run":true,"preview":...}`，退出码 0，不发任何网络请求。
- **导流风险提示**：若评论或笔记文案包含微信/手机号/扫码加群等疑似站外导流特征，预览与实发结果会附带 `warning` 字段提醒限流风险（仅提醒，不阻断）。
- **加 `--yes`**：执行一次真实请求。成功后返回 `ok:true` 表示服务端已受理，但**平台可能进行机器审核或影子折叠**，请稍后人工确认是否公开可见。

### 原地编辑本人笔记（`edit` 与 `edit-status`）

`edit` 直接修改已发布笔记的标题、正文、话题、配图或可见范围，**保留原笔记 ID 与原链接**，不会新发一条笔记。仅限当前登录账号本人的笔记（拉取后台原稿时会硬校验归属 ID）。

```bash
# 1. dry-run 改前改后预览（默认）：只读拉取本人原稿与话题绑定，绝不上传图、绝不修改
xhs-cli edit <笔记链接或note_id> --title "手冲咖啡入门避坑" --topic 咖啡 --json

# 2. 确认预览无误后加 --yes 原地更新：
xhs-cli edit <笔记链接或note_id> --title "手冲咖啡入门避坑" --topic 咖啡 --yes --json

# 3. 只读查看当前线上原稿状态（无需 --yes）：
xhs-cli edit-status <笔记链接或note_id> --json
```

- **dry-run 输出说明**：stdout 为单行紧凑 JSON，字段含 `{"ok":true,"dry_run":true,"action":"edit","note_id":...,"method":"PUT","endpoint":...,"changes":[...],"before":{原标题/正文摘要/图片数/隐私},"after_preview":{完整合并后提交预览},"warning":导流风险提示或null,"warnings":[...],"msg":...}`。未指定的字段保持原值；传 `--img` 时预览里图片 `file_id` 为占位提示，`--yes` 时才实际上传替换。
- **`--yes` 结果判读**：
  - `ok:true, verified:true`：平台已受理更新，延时只读回读已确认生效。
  - `ok:true, verified:false`：更新已提交，但回读尚未刷新（可能仍在审核中），提示「请勿重复提交」。
  - `ok:false, uncertain:true`（退出码 1）：网络中断、返回非 JSON 或网关 5xx，请求可能已生效。**请直接运行 `xhs-cli edit-status <笔记ID>` 核对，不要盲目重跑 `edit`。**
- 修改配图、`--private`/`--public` 等参数可自由组合，但至少传一个修改项。平台对频繁修改有限制，建议同一账号每天原地修改 ≤3 次。

### MCP 接入（只读 + 限速熔断）

`xhs-cli` 内置零外部依赖的 stdio MCP 服务器（stdout 只输出协议帧），适合接入 Claude Desktop、Cursor 等 AI 客户端做**只读**资料检索：

```bash
xhs-cli mcp                    # 默认预算 100 次/会话、最小间隔 3 秒
xhs-cli mcp --max-requests 50  # 调小预算（硬上限 500，传更大也会被钳到 500）
```

- **仅开放两个工具**：`search_notes(keyword, count)` 与 `read_note_basic(url_or_id, xsec_token?)`。写工具（评论、点赞、发帖、编辑等）一律拒绝。
- **`read_note_basic` 约束**：只返回 `note_id`、标题、正文（最多 4000 字符）、互动计数（点赞/收藏/评论）与图片链接列表，不挖评论、不下图、不落盘；纯 `note_id` 缺 `xsec_token` 时直接返回错误提示补链接/token，不发网络请求。
- **强制限速与熔断**：同一 MCP 进程内两次工具调用至少间隔 3 秒；一旦遇到风控（461/471/300012/300015）立即熔断，本会话后续所有工具调用均被本地拒绝，需停止操作并人工检查账号。

MCP 客户端配置示例（Claude Desktop / Cursor 使用 `mcpServers` JSON；DSH 等自定义 MCP 客户端同样按 `command` + `args` 配置，把路径换成你的 `xhs-cli.exe` 实际位置）：

```json
{
  "mcpServers": {
    "xhs-cli": {
      "command": "C:\\path\\to\\xhs-cli.exe",
      "args": ["mcp"]
    }
  }
}
```

> 注：`edit` 与 `edit-status` 的 stdout 恒为单行 JSON（`--json` 为兼容写法，可省略）。

### 终端演示截图

> 示意截图：使用虚构示例数据，终端输出为便于阅读做了多行美化，真实 `--json` 输出为单行紧凑 JSON；`doctor` 的 home 路径为占位。

![xhs-cli 演示](docs/assets/xhs-cli-demo.png)

### 图片上传与图文发帖（写操作）

```bash
xhs-cli upload <图片路径>... [--yes] [--json]
xhs-cli post --title "标题" --text "正文" --img 本地图 [--img 本地图2] [--topic 话题关键词]... [--private] [--yes]
```

- `post` 本地硬校验：标题非空且 ≤20 字、正文非空且 ≤1000 字（按 Unicode 字符计）、至少 1 张图片；不满足直接返回退出码 2。
- `post` 加 `--yes` 后严格按 **话题查询 → 图片上传 → 发布** 顺序执行：任一张图片上传失败、超限或触发风控立即中止，**绝不带着残缺图片去调发布接口**；发布请求本身绝不重试。
- 上传到小红书的图片进入平台图床，工具不提供删图接口。

### 风控验证辅助（仅在用户显式触发时运行）

```bash
xhs-cli risk-verify [--verify-uuid <uuid>] [--verify-type <type>] [--verify-biz 461] [--timeout 120]
```

- 重跑安全引导（websectiga → activate → webprofile），生成 App 扫码验证链接并轮询结果。
- 触发 HTTP 461/471 报错时退出码为 **5** 且报错中带 `verify_type` / `verify_uuid`；如果不手动传 `--verify-uuid`，`risk-verify` 会先发一次只读 `user/me` 探针尝试自动读取这两个响应头（若当前未触发风控会直接告知无需解封并退出 0）。
- **本工具永不自动模拟滑块轨迹破解验证码。**

## 退出码说明

| 退出码 | 含义 |
|---|---|
| 0 | 成功（包括所有写命令未加 `--yes` 的 dry-run 预览） |
| 1 | 一般业务或网络错误（含图片上传失败等；`login` 子命令按 JSON 的 `ok` 字段判断） |
| 2 | 命令参数错误（缺参数、标题/正文超长、无配图等） |
| 3 | 登录过期 / 未登录（`code = -100`） |
| 4 | 搜索零结果；或 `risk-verify` 扫码超时 / 取消 / 二维码过期 |
| 5 | 风控拦截（HTTP 461 / 471，或业务 `code = 300012` IP 限制、`300015` 签名/环境异常） |

## 落盘结构

每次搜索在 `$XHS_HOME/<关键词>-<YYYYMMDD-HHMMSS>/` 下生成：
- `feeds.json` / `feeds-index.txt`：搜索索引与精简清单
- `图/`：下载的笔记大图（小于 60 KB 的封面小图默认跳过）
- `笔记-<目录名>.md`：详情、全部评论与图片路径汇总

## 合规与使用边界

- 本工具仅限用户本人账号个人学习与低频自用，严禁用于批量营销、刷好评、评论引流、虚假商业测评或任何干扰平台正常运营的活动。
- 对商业推广内容请遵守《互联网广告管理办法》如实标注广告，勿在评论或简介中发布微信号、二维码等违规导流信息（存在限流和行政处罚风险）。

## 致谢

- 感谢 [cv-cat/Spider_XHS](https://github.com/cv-cat/Spider_XHS)（MIT License）与 [ReaJason/xhs](https://github.com/ReaJason/xhs) 提供的小红书 Web/创作者接口、签名与风控机制研究参考。发布 RAP 的 436B 指纹模板来自 `Spider_XHS`（MIT License）。
