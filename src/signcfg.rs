//! 编译进二进制的签名资产（assets/ 下 4 个 JSON）。
//!
//! `ASSETS_DIR` 指仓库内 assets 目录；四个常量通过 `include_str!` 内嵌，
//! 运行时无需读取外部文件。

pub const ASSETS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

pub const REFERENCE_PROFILE_JSON: &str = include_str!("../assets/reference_profile.json");
pub const MNS_KEYSTREAMS_JSON: &str = include_str!("../assets/mns_keystreams.json");
pub const MNS_0101_KEYSTREAM_JSON: &str = include_str!("../assets/mns_0101_keystream.json");
pub const RAP_FINGERPRINT_TEMPLATE_JSON: &str =
    include_str!("../assets/rap_fingerprint_template.json");
