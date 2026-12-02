//! The Rust port of `core/portapi_cluster_a.go`（集群 A：元数据判断与首页缓存过期）。

#![forbid(unsafe_code)]

use chrono::{DateTime, FixedOffset};

/// Go: sourceHongguo / sourceHuangdou 常量。
const SOURCE_HONGGUO: &str = "hongguo";
const SOURCE_HUANGDOU: &str = "huangdou";

/// Go: nativeNeedsExtraMetadata —— 判断是否需要补拉元数据。
/// Go 逻辑：红果源且上线日期为空，或黄豆源且（热度为空或 VIP 字段缺失）。
pub fn port_native_needs_extra_metadata(
    source: String,
    online_date: String,
    heat: String,
    vip_set: bool,
    vip_value: bool,
) -> Result<bool, String> {
    let _ = vip_value;
    let is_hongguo = source == SOURCE_HONGGUO;
    let is_huangdou = source == SOURCE_HUANGDOU;
    // Go: drama.Source == sourceHongguo && drama.OnlineDate == "" ||
    //     drama.Source == sourceHuangdou && (drama.Heat == "" || drama.VIP == nil)
    // && 优先于 ||。
    Ok(is_hongguo && online_date.is_empty() || is_huangdou && (heat.is_empty() || !vip_set))
}

/// Go: dongpiandiHomeExpiryUnix —— 缓存 until +1 分钟后的毫秒时间戳；
/// until 为零值返回 0。包装层把 until 以 RFC3339 传入，空串表示零值。
/// Go 侧包装对解析失败按零值处理（返回 0），这里对齐。
pub fn port_dongpiandi_home_expiry_unix(until: String, _now_millis: i64) -> Result<i64, String> {
    if until.is_empty() {
        return Ok(0);
    }
    let Some(parsed) = parse_rfc3339(&until) else {
        return Ok(0);
    };
    // Go: until.Add(1 * time.Minute).UnixMilli()
    let millis = parsed
        .timestamp_millis()
        .checked_add(60_000)
        .ok_or_else(|| "overflow".to_string())?;
    Ok(millis)
}

/// Go time.Parse(time.RFC3339, s) 的近似实现（chrono 只认大写分隔符）。
fn parse_rfc3339(value: &str) -> Option<DateTime<FixedOffset>> {
    let mut out = value.to_string();
    if out.len() > 10 && out.as_bytes()[10] == b't' {
        out.replace_range(10..11, "T");
    }
    if out.ends_with('z') {
        let len = out.len();
        out.replace_range(len - 1..len, "Z");
    }
    DateTime::parse_from_rfc3339(&out).ok()
}
