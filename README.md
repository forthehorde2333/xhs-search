# xhs-cli

> **一个单文件 Rust exe，读懂盒外的人间经验——小红书搜索、评论、互动与图文发帖。**

`xhs-cli`（原名 `xhs-search`）是小红书社区的 Rust 命令行工具：不依赖 Python / Node.js 运行时，单文件 `xhs-cli.exe` 即可搜索笔记、抓取详情与全部评论（含楼中楼）并下载内容大图；在你本人账号登录的前提下，还支持发评论、回复评论、删评、点赞、收藏、图床上传、发图文笔记与手机 App 扫码人工解风控。

> **⚠️ 风险与免责声明（使用前必读）**
>
> 本项目是个人学习与技术研究工具，通过非官方接口访问小红书。此类模拟客户端签名与自动化调用方式不符合《小红书用户协议》中关于第三方脚本/工具访问平台的相关约定，存在触发平台风控（HTTP 461/471）、弹验证码、内容限流或影子折叠、账号禁言甚至封禁的风险，使用者须自行承担全部后果。
>
> **仅限本人账号个人低频自用。** 严禁用于批量营销铺量、刷量控评、评论引流（站外导流）、多账号矩阵、虚假测评或商业代发代评（上述行为可能触及《反不正当竞争法》及平台社区规范的严厉处罚）。写操作（评论、点赞、收藏、发帖等）会对真实账号产生公开影响，请务必先预览（不加 `--yes`）确认内容后再执行。接口字段与签名规则可能随平台调整而随时失效。

## 为什么值得用

- **单文件 exe，零运行时依赖**：签名（mns / x-s / x-s-common / RAP）、浏览器 TLS 指纹（wreq + BoringSSL）、评论分页、ROS 对象存储上传全部在 Rust 内完成。
- **数据目录与 Python 前身兼容**：`XHS_HOME` 默认仍是 **`~/.xhs-search`**，cookie 放在 `bin/cookies.json`，搜索落盘文件名保持 `feeds.json` / `feeds-index.txt` 不变——从旧版升级无需重新登录。
- **最严写操作安全闸**：所有写命令不加 `--yes` 一律 dry-run 预览（零网络请求、退出码 0）；已发出的写请求**绝不自动重试**，防止网络抖动发出重复评论。
- **风控熔断与显式人工验证**：遇 HTTP 461/471 或风控业务码立即以专用退出码 **5** 停止，绝不自动模拟滑块轨迹过验证码；提供显式的 `risk-verify` 命令让你用手机小红书 App 扫码确认。

## 安装与构建

1. **下载预编译 `xhs-cli.exe`**（GitHub Releases）：放到 `PATH` 目录中，运行 `xhs-cli.exe --selftest` 自检。
2. **从源码构建**（需要 Rust 工具链与 MSVC 编译环境）：

   依赖 `wreq` / `btls-sys` 需要本机具备 `cmake`、`libclang`（LLVM）与 `nasm`（或系统已有的 Visual Studio 构建组件）：

   ```bash
   cargo build --release
   ```

   产物位于 `target/release/xhs-cli.exe`。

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
xhs-cli search "<关键词>" [条数]               # 搜索并落盘（默认 20 条），零结果退出码 4
xhs-cli fetch <落盘目录> --picks 1,3,5          # 抓笔记详情 + 全部评论 + 大图 + 生成 Markdown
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
xhs-cli edit <笔记链接或ID> [--title ...] [--text ...] [--topic ...] [--img ...] [--private|--public]
xhs-cli edit-status <笔记链接或ID>                         # 只读查看编辑状态与原稿摘要
```

- **不加 `--yes`**：输出 `{"ok":true,"dry_run":true,"preview":...}`，退出码 0，不发任何网络请求。
- **导流风险提示**：若评论或笔记文案包含微信/手机号/扫码加群等疑似站外导流特征，预览与实发结果会附带 `warning` 字段提醒限流风险（仅提醒，不阻断）。
- **加 `--yes`**：执行一次真实请求。成功后返回 `ok:true` 表示服务端已受理，但**平台可能进行机器审核或影子折叠**，请稍后人工确认是否公开可见。
- `edit` 默认只读拉原稿预览（dry-run，绝不上传图或修改），确认预览后加 `--yes` 原地更新；若返回 `uncertain:true`（响应不确定）绝不盲目重发，先跑 `edit-status` 核对。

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
