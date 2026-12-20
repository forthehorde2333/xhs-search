//! 签名算法模块。
//!
//! 当前实现 mns0301、xs 信封、x-s-common、b1 与 RAP（x-rap-param）生成。

pub mod aes;
pub mod b1;
pub mod deflate;
pub mod mns;
pub mod rap;
pub mod state;
pub mod xs;
pub mod xs_common;
