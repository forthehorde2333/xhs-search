# code-review 两轴复查与 xhs-cli 改名报告

日期：2026-12-24
固定点：`059a8fc`（远端 main 起点）；分支：`feat/xhs-cli-write`。

## 双轴复查结论（只读子代理 Standards + Spec）

- **Standards 硬违反**
  - Critical：写前 `session::bootstrap` 走字符串错误返回，遇 461/471 退出码 1 而非 5 → 已改为带类型 `get_api_typed`，风控返回 5 并附带 `verify_type`/`verify_uuid`。
  - Important：`login` 错误提示英文 → 已改中文；`AGENTS.md` 残留旧名 `xhs-search` → 已更新为 `xhs-cli`；ADR 0001 含目标文件名实施细节 → 已移除。
- **Spec 部分缺失/实现偏差**
  - `risk-verify` 之前用空 cookie 新建匿名会话重跑安全引导，会把 `web_session` 覆盖成访客态导致解错会话 → 已改为读取当前 `cookies.json` 已登录会话重跑 `websectiga`/`webprofile`，保留原 `web_session` 登录身份。
  - 创作者 `permit`/`search_topic`/`post_note` 的 `Referer`/`Origin` 默认带成主站 `www.xiaohongshu.com` → 已统一覆盖为 `https://creator.xiaohongshu.com/`，`post_note` 与 `search_topic` 合并服务端返回的 `Set-Cookie`。
  - 补充 `login import-cookie`（支持命令行参数或 stdin 导入含 `a1` 的 cookie 串）与 `comment`/`post` 的疑似站外导流特征 `warning` 字段（仅警告不阻断）。
- **有意保留（Ruling，不改）**
  - 上游发布接口 `code=-1` 重试 3 次被我们**故意拒绝**（防重复发帖安全铁律优先），绝不为提高成功率而重试写请求。
  - 单独的扫码登录创作者后台子命令未扩展为完整独立协议实现；现有创作者会话通过已登录 cookie 或 `login import-cookie` 提供，已在文档中说明。
  - Fowler 判断级 smell（`upload` 与 `post` 会话准备代码相似、五元组图片信息传递等）：为保持代码精简可读未做大改重构。

## 验证

- 全量 `cargo test` 全部测试套件通过（含 `tests/review_fixes_test.rs` 风控分类与导流警告回归测试）。
- 真机只读验证：`xhs-cli search "咖啡入门" 2` 成功命中并落盘到 `~/.xhs-search/`，签名与数据目录兼容性正常。
