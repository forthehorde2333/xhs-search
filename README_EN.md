# xhs-cli — RedNote / Xiaohongshu CLI

[![Release](https://img.shields.io/github/v/release/forthehorde2333/xhs-cli)](https://github.com/forthehorde2333/xhs-cli/releases) [![CI](https://github.com/forthehorde2333/xhs-cli/actions/workflows/ci.yml/badge.svg)](https://github.com/forthehorde2333/xhs-cli/actions/workflows/ci.yml) · [中文 README](README.md)

> A single-file Rust CLI for RedNote (Xiaohongshu / xhs): search notes, read comments, like/favorite, upload images, publish image-text posts, edit your own notes in place, and run a rate-limited read-only MCP server.

> **Disclaimer & Risk Notice (Read First)**
> This project is a personal research tool that calls unofficial/private endpoints. Automated access violates the Xiaohongshu User Agreement and may trigger risk-control blocks (HTTP 461/471), CAPTCHAs, content shadow-banning / throttling, feature restrictions, or account suspension.
> **Personal, low-frequency use on your own account only.** Do NOT use it for bulk marketing, spam comments, off-platform traffic funnelling, multi-account farming, fake reviews, or commercial posting. All risks and consequences are borne by the user. Interface contracts and signatures may break at any time without notice.

## Features

- **Single native Windows `.exe`, zero runtime dependencies** — mns / `x-s` / `x-s-common` / RAP signing, browser TLS fingerprinting (wreq + BoringSSL), comment pagination with nested replies, and ROS object-storage upload are all built in. Unlike browser-driven scrapers (Playwright/Puppeteer driving Chrome), it needs no browser runtime, no extension, and no manual login-session extraction; every write command is gated behind an explicit `--yes` dry-run preview.
- **Read & archive**: `search` saves results to disk and caches `xsec_token` locally (`bin/xsec_index.json`, max 500 entries); `fetch` archives full threads and images; `fetch --note` reads a single note directly by URL or note ID.
- **Engagement & publishing (write)**: `comment`, `like`, `fav`, `upload`, and `post` (title <=20 chars, body <=1000 chars, topic search).
- **In-place note editing**: `edit` updates your own published note in place (title, text, topics, images, privacy) while **keeping the same note ID and URL**; `edit-status` reads back the current state.
- **Read-only MCP server**: `mcp` speaks stdio JSON-RPC 2.0 and exposes only `search_notes` and `read_note_basic`.
- **Local diagnostics**: `doctor` checks local cookie/fingerprint readiness without touching the network by default and **never prints cookie values**.

## Security Guardrails

- **Dry-run by default (`--yes` gate)**: Write commands never hit write endpoints without `--yes`. For engagement/post commands, preview mode makes **zero network requests**.
- **`edit` dry-run reads only**: Without `--yes`, `edit` fetches your own note draft and topic bindings via read-only GETs to show a before/after preview — it never requests upload permits, never uploads images, and never sends PUT.
- **Strict single-attempt writes**: Write requests are never auto-retried. If `edit --yes` encounters a network timeout, non-JSON response, or HTTP 5xx, it returns `uncertain:true` (exit code 1) and tells you to verify with `edit-status` first instead of re-sending.
- **Ownership and field preservation on `edit`**: Verifies the draft belongs to your logged-in account and matches the target ID, preserves unspecified fields (including private visibility, images, and topic bindings), and never silently resets privacy to public.
- **Risk circuit breaker — no CAPTCHA bypass**: HTTP 461/471 or business codes 300012/300015 immediately stop with exit code **5** (preserving `verify_type`/`verify_uuid`); `code=-100` exits **3**. The tool **never** simulates slider CAPTCHA trajectories or auto-solves challenges. `risk-verify` is an explicit, manual QR-code step run only by the user.
- **MCP server-side throttling & circuit breaker**: Only read-only tools exist in `tools/list`; write tool names are rejected before any backend call. Calls are serialized with a minimum **3-second** interval, a default budget of **100** calls (hard cap 500), and trip a circuit breaker on any risk-control response — rejecting all subsequent calls without network traffic.
- **Minimal `read_note_basic` footprint**: Never expands comments, never downloads images, never writes note files to disk, caps body text at 4000 characters, and resolves missing `xsec_token` locally with zero network requests on failure.

## Download & Install (Windows x64)

1. Download `xhs-cli-*-windows-x64.zip` from [GitHub Releases](https://github.com/forthehorde2333/xhs-cli/releases).
2. Download the attached `SHA256SUMS.txt` and compare the zip hash (`Get-FileHash` in PowerShell).
3. Extract `xhs-cli.exe` to a folder on your `PATH` (no Rust/Python needed).
4. Run `xhs-cli --selftest` and `xhs-cli doctor` to verify installation.

Or build from source (requires Rust, MSVC Build Tools, `cmake`, `libclang`, `nasm`):

```bash
cargo build --release   # produces target/release/xhs-cli.exe
```

## Quick Start

### 1. Login (stored under `$XHS_HOME` / `~/.xhs-search`)

```bash
xhs-cli login send <phone>             # Send SMS code
xhs-cli login verify <phone> <code>    # Verify and save cookies.json
xhs-cli login import-cookie "a1=...; web_session=..."  # Or import an existing cookie string
```

Never share or paste `cookies.json` into chat or logs.

### 2. Read

```bash
xhs-cli search "coffee brewing" 20
xhs-cli fetch --note "<note_url_with_xsec_token>" --comments --images
xhs-cli fetch <archive_dir> --picks 1,3
xhs-cli doctor --json
```

### 3. Write (preview first, then `--yes`)

```bash
xhs-cli like <note_id>                 # dry-run JSON preview, exit 0, no network
xhs-cli like <note_id> --yes           # actually send once
xhs-cli post --title "Title" --text "Body" --img photo.jpg            # preview
xhs-cli post --title "Title" --text "Body" --img photo.jpg --yes     # publish

# In-place edit your own note (keep note_id):
xhs-cli edit "<note_url_or_id>" --title "New Title" --topic coffee
xhs-cli edit "<note_url_or_id>" --title "New Title" --topic coffee --yes --json
xhs-cli edit-status "<note_url_or_id>" --json
```

### Exit Codes

| Code | Meaning |
|---|---|
| 0 | Success (including dry-run previews) |
| 1 | Business / network failure (or uncertain edit result — check with `edit-status`) |
| 2 | Invalid local arguments (caught before network) |
| 3 | Login expired / not logged in (`code=-100`) |
| 4 | Zero search results, or `risk-verify` timeout/cancelled |
| 5 | Risk control triggered (HTTP 461/471, code 300012/300015) — stop immediately |

## MCP Setup (Claude Desktop / Cursor)

Add to your client `mcpServers` configuration (replace with your actual path to `xhs-cli.exe`):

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

Optional flag `--max-requests <N>` lowers the session request budget (default 100, hard cap 500).

## Credits

Built with reference to open-source research by [cv-cat/Spider_XHS](https://github.com/cv-cat/Spider_XHS) (MIT) and [ReaJason/xhs](https://github.com/ReaJason/xhs). Provided as-is for personal learning and research.
