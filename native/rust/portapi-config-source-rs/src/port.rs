//! `core/app_config_source.go` 配置源覆盖集群的 Rust 移植（第 60 单元）。
//!
//! 覆盖：setAppConfigSourceURL / appConfigSourceURL（进程级全局状态，录制按
//! 「set 后读回」状态机展开）/ dongpiandiHomeExpiryUnix（恒 0）。
//! 范围说明：nativeHomeCalendar/nativeHomeFeed/nativeHomeSection 依赖模块能力
//! 注册表与网络，按范围跳过。
//!
//! 语义对齐要点：
//! - setAppConfigSourceURL：TrimSpace 后空串清空返回 true；url.Parse 校验
//!   scheme 须 http/https 且 Host 非空，失败返回 false；成功记录 TrimSuffix(text,"/")；
//! - url.Parse 的宽松语义由 go-compat url_parse 对齐（Go net/url 逐行移植）；
//! - 全局状态用 Rust 静态互斥锁对齐 Go sync.RWMutex（录制驱动按用例顺序回放）。

#![forbid(unsafe_code)]

use serde_json::{Value, json};

use go_compat::stdlib::url_parse;

// ---------- 全局状态（对齐 Go appConfigSourceHost + sync.RWMutex） ----------

static CONFIG_SOURCE_HOST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Go strings.TrimSpace：Unicode 空白裁剪（Rust trim 同为 White_Space 口径）。
fn go_trim_space(s: &str) -> &str {
    s.trim()
}

/// Go strings.TrimSuffix(s, "/")：仅去一个尾斜杠。
fn go_trim_suffix_slash(s: &str) -> &str {
    s.strip_suffix('/').unwrap_or(s)
}

/// setAppConfigSourceURL：校验并记录配置源地址；空串 = 清空（回落内置链）。
fn set_app_config_source_url(raw: &str) -> bool {
    let text = go_trim_space(raw);
    if text.is_empty() {
        *CONFIG_SOURCE_HOST.lock().unwrap() = Some(String::new());
        return true;
    }
    let parsed = match url_parse(text) {
        Ok(p) => p,
        Err(()) => return false,
    };
    if (parsed.scheme != "http" && parsed.scheme != "https") || parsed.host.is_empty() {
        return false;
    }
    *CONFIG_SOURCE_HOST.lock().unwrap() = Some(go_trim_suffix_slash(text).to_string());
    true
}

/// appConfigSourceURL：返回当前生效的配置源覆盖（空串 = 未配置）。
fn app_config_source_url() -> String {
    CONFIG_SOURCE_HOST
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_default()
}

// ---------- 端口函数（rust-anything 桥接入口） ----------

/// PortSetAppConfigSourceURL：set+get 复合探针（操作 JSON 见 Go 包装注释）。
pub fn port_set_app_config_source_url(op_json: String) -> Result<Value, String> {
    // Go json.Unmarshal 语义：语法/错型错误返回 "ERR:json"
    let node = match go_compat::json::parse(op_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok(json!("ERR:json")),
    };
    let obj = match node.kind {
        go_compat::json::Kind::Object => node.obj,
        _ => return Ok(json!("ERR:json")), // 顶层非对象报错
    };

    // 提取 set 字段（区分「未传」与「传空串」）与 get 字段
    let mut has_set = false;
    let mut set_val = String::new();
    let mut get = false;
    for (key, val) in &obj {
        match key.as_str() {
            "set" => match val.kind {
                go_compat::json::Kind::String => {
                    has_set = true;
                    set_val = val.str_val.clone();
                }
                go_compat::json::Kind::Null => {} // null → 不动零值（无 set 语义）
                _ => return Ok(json!("ERR:json")),
            },
            "get" => match val.kind {
                go_compat::json::Kind::Bool => get = val.bool_val,
                go_compat::json::Kind::Null => {}
                _ => return Ok(json!("ERR:json")),
            },
            _ => {} // 未知字段忽略
        }
    }

    if has_set && !set_app_config_source_url(&set_val) {
        // Go 包装不区分 set 失败——set 失败时状态不变，仍按 get 语义返回
    }
    if !get {
        return Ok(json!("OK"));
    }
    Ok(json!(app_config_source_url()))
}

/// PortDongpiandiHomeExpiryUnix：dongpiandiHomeExpiryUnix 录制包装（恒 0）。
pub fn port_dongpiandi_home_expiry_unix() -> Result<Value, String> {
    Ok(json!(0i64))
}
