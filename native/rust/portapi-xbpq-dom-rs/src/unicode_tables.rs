//! Go unicode 包 ToLower 简单映射表：#[path] 复用 portapi-merge-rs 的
//! 机械生成表（LOWER_MAP 数据与 to_lower 函数逐字一致，已核对）。
//! 该表内的 IsPunct 部分本 crate 不用，dead_code 由模块级 allow 压制。

#[allow(dead_code)]
#[path = "../../portapi-merge-rs/src/unicode_tables.rs"]
mod merge_tables;

pub use merge_tables::to_lower;
