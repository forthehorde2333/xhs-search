# AGENTS.md

xhs-search 是小红书搜索的 Rust 单文件 exe（Windows x64，不依赖 Python/Node/Spider_XHS）（Windows x64，不依赖 Python/Node/Spider_XHS），支持 search / fetch / check / --selftest / login send / login verify。

## 结构
- `src/`：`cli.rs`、`config.rs`、`http.rs`、`headers.rs`、`session.rs`、`ds.rs`、`login.rs`、`profile.rs`、`websectiga.rs`、`state.rs`、`signcfg.rs`、`output.rs`；`sign/`（mns、xs、xs_common、b1、rap、aes、deflate、state）；`crypto/`（a1、des、ssk）；`api/`（search / feed / comment / user）
- `assets/`：签名常量与指纹模板（数据来源 Spider_XHS，MIT）；`tests/`：离线测试与 golden fixtures
- `Cargo.toml`：bin 名 `xhs-search`，edition 2024；`XHS_HOME` 缺省 `~/.xhs-search`

## 构建环境
- `cargo build --release`，产物 `target/release/xhs-search.exe` 或 `target/x86_64-pc-windows-msvc/release/xhs-search.exe`；`wreq` / `btls-sys` 需要 libclang、nasm、cmake
- 通用：设 `LIBCLANG_PATH` 指向 LLVM 的 libclang 目录，确保 `nasm`、`cmake` 在 `PATH`（安装 LLVM/NASM，或用 `cargo install cmake` 等）

## 测试与验收
- 测试：`cargo test`（离线，不联网）
- 联网验收只用临时 `XHS_HOME` 副本，不写 `$XHS_HOME` 真实 cookies

## 提交纪律
- 不提交 `target/`、`cookies.json`、`.pending_login.json`、个人路径
- 敏感串 0 命中：个人用户名、私有盘路径前缀、私钥标识、内网 IP、考试类词（清单以任务/计划约束为准）
- 提交身份：`forthehorde2333`
