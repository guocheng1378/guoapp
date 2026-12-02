//! Go 标准库方言的 Rust 对齐层（共享 crate）。
//!
//! 为什么存在：迁移单元的 Go 源码大量依赖 Go 标准库（strconv、net/url、regexp、
//! encoding/json），这些库有大量与 RFC 3986 / Rust 生态不一致的方言行为（下划线
//! 数字规则、hex 浮点、ErrRange、OmitHost、`///` 非权威解析、IPv6 字面量校验、
//! Go 转义表、Go 正则语义、json 错误消息与 Marshal 输出格式）。
//! 逐字节对齐 Go 行为只能按 go1.27 源码手写，无法用现成 crate 替代。
//!
//! 各迁移单元（portapi-*-rs）通过路径依赖共享本 crate，避免每个单元重复实现；
//! 单元自身的 diff / gate / fuzz 用例会端到端覆盖本 crate 的代码路径。

// 对齐层刻意返回 Result<_, ()>：Go 原函数只返回一个无变体的 error，
// 语义上没有错误分类，镜像 Go 签名比引入自定义 Error 类型更贴近原实现。
#![allow(clippy::result_unit_err)]

pub mod entity_table;
pub mod gocover;
pub mod gob64;
pub mod gocrypto;
pub mod gofmt;
pub mod gohtml;
pub mod gohttp;
pub mod gomap;
pub mod gonetip;
pub mod gostruct;
pub mod goscan;
pub mod gotime;
pub mod htmlent;
pub mod json;
pub mod regexscan;
pub mod stdlib;

pub use gocover::*;
pub use gofmt::*;
pub use gohtml::*;
pub use gomap::*;
pub use gostruct::*;
pub use gotime::*;
pub use regexscan::*;
pub use stdlib::*;
