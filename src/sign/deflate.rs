//! gzip 压缩/解压（flate2）。
//!
//! RAP 的 payload 先用 gzip 压缩再对齐、异或、AES 加密；服务端只校验解压结果，
//! 不要求与浏览器自研 deflate 逐字节一致。头部 mtime 写入给定值。

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::GzDecoder;

/// gzip 压缩，头部 mtime 写入 mtime。
pub fn gzip_compress(data: &[u8], mtime: u32) -> Vec<u8> {
    let mut enc = flate2::GzBuilder::new()
        .mtime(mtime)
        .write(Vec::new(), Compression::default());
    enc.write_all(data).expect("gzip write to Vec cannot fail");
    enc.finish().expect("gzip finish to Vec cannot fail")
}

/// gzip 解压；失败返回错误文本。
pub fn gzip_decompress(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut dec = GzDecoder::new(data);
    let mut out = Vec::new();
    dec.read_to_end(&mut out)
        .map_err(|e| format!("gzip 解压失败: {e}"))?;
    Ok(out)
}
