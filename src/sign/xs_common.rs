//! x-s-common：`custom_b64_xs(utf8(JSON({s0..x12})))` 与变体 CRC32 `gens9`。
//!
//! 对齐 `xhs_core/js/xs_common.js`。`xt` / `xs` 是调用方签名上下文的一部分，
//! 但 xs_common.js 的 `d` 对象里不含这两个字段，因此不进入输出。

use crate::sign::xs::custom_b64_xs;

/// `xs_common` 的可选输入。
#[derive(Debug, Clone, Default)]
pub struct XsCommonOptions {
    /// x0：缺省或空串时用 `"1"`。
    pub b1b1: Option<String>,
    /// x1：缺省或空串时用 `"4.4.3"`。
    pub sign_version: Option<String>,
    /// x2：缺省或空串时用 `"Windows"`。
    pub platform: Option<String>,
    /// x3：缺省或空串时用 `"xhs-pc-web"`。
    pub app_id: Option<String>,
    /// x4：缺省或空串时用 `"6.47.2"`。
    pub web_build: Option<String>,
    /// x10：缺省 0。
    pub sign_count: Option<u32>,
}

/// 变体 CRC32（对应 xs_common.js 的 `gens9`）。返回有符号 int32 的十进制字符串。
pub fn gens9(s: &str) -> String {
    const POLY: u32 = 0xedb8_8320;
    let mut table = [0u32; 256];
    for (d, slot) in table.iter_mut().enumerate() {
        let mut r = d as u32;
        for _ in 0..8 {
            r = if r & 1 != 0 { (r >> 1) ^ POLY } else { r >> 1 };
        }
        *slot = r;
    }
    let mut c: u32 = 0xffff_ffff;
    for unit in s.encode_utf16() {
        let idx = (((c & 0xff) ^ unit as u32) & 0xff) as usize;
        c = table[idx] ^ (c >> 8);
    }
    let v = (0xffff_ffffu32 ^ c ^ POLY) as i32;
    v.to_string()
}

fn non_empty_or(v: &Option<String>, fallback: &str) -> String {
    match v {
        Some(s) if !s.is_empty() => s.clone(),
        _ => fallback.to_string(),
    }
}

/// 构造 x-s-common。键序固定：s0,s1,x0,x1,x2,x3,x4,x5,x6,x7,x8,x9,x10,x11,x12。
/// `b1` 为空串表示冷启动：x8 为 JSON null，x9 为 `gens9("null")`。
pub fn xs_common(
    a1: &str,
    _xt: &str,
    _xs: &str,
    dsl_pair: &str,
    b1: &str,
    opts: &XsCommonOptions,
) -> String {
    let x0 = non_empty_or(&opts.b1b1, "1");
    let x1 = non_empty_or(&opts.sign_version, "4.4.3");
    let x2 = non_empty_or(&opts.platform, "Windows");
    let x3 = non_empty_or(&opts.app_id, "xhs-pc-web");
    let x4 = non_empty_or(&opts.web_build, "6.47.2");
    let cold = b1.is_empty();
    let x8 = if cold {
        "null".to_string()
    } else {
        serde_json::to_string(b1).expect("json b1")
    };
    let x9 = gens9(if cold { "null" } else { b1 });
    let x10 = opts.sign_count.unwrap_or(0);
    let s = |v: &str| serde_json::to_string(v).expect("json string");
    let json = format!(
        concat!(
            "{{\"s0\":5,\"s1\":\"\",\"x0\":{},\"x1\":{},\"x2\":{},\"x3\":{},\"x4\":{},",
            "\"x5\":{},\"x6\":\"\",\"x7\":\"\",\"x8\":{},\"x9\":{},",
            "\"x10\":{},\"x11\":\"normal\",\"x12\":{}}}"
        ),
        s(&x0),
        s(&x1),
        s(&x2),
        s(&x3),
        s(&x4),
        s(a1),
        x8,
        x9,
        x10,
        s(dsl_pair),
    );
    custom_b64_xs(json.as_bytes())
}
