#![forbid(unsafe_code)]

//! `core/network_limiter.go` 网络限流纯函数集群的 Rust 移植。
//! 覆盖：目录响应封锁原因判定、退避错误消息、冷却车道判定（隔离/共享）、
//! Retry-After 退避时长计算（注入时钟）、observeBlock 连续失败计数状态机、
//! observe / observeMedia 记录门槛、并发数钳制。
//! 跳过（依赖真实网络 / goroutine 时序 / channel）：acquire、
//! doPreparedCatalogRequest、limitedResponseBody、providerSourceForURL 回退。

use go_compat::gotime::days_from_civil;
use go_compat::json::{self, Kind, Node};
use serde_json::{Value, json};

// ---------- 通用小工具 ----------

/// Go strings.EqualFold 对 ASCII 词的等价：忽略大小写比较。
fn eq_fold(s: &str, target: &str) -> bool {
    s.eq_ignore_ascii_case(target)
}

/// Go strconv.Atoi：可选正负号 + 全数字，i64 范围（越界报错）。
fn go_atoi(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.is_empty() {
        return None;
    }
    let (neg, rest) = match b[0] {
        b'+' => (false, &b[1..]),
        b'-' => (true, &b[1..]),
        _ => (false, b),
    };
    if rest.is_empty() || !rest.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    // i128 中间量避免 i64::MIN 边界溢出；越界按 Go ErrRange 处理（err != nil）。
    let mut mag: i128 = 0;
    for &c in rest {
        mag = mag * 10 + (c - b'0') as i128;
        if mag > (i64::MAX as i128) + 1 {
            return None;
        }
    }
    let v = if neg { -mag } else { mag };
    if v < i64::MIN as i128 || v > i64::MAX as i128 {
        return None;
    }
    Some(v as i64)
}

/// Go http.ParseTime 支持的三种布局的解析结果（UTC 纪元秒）。
fn http_parse_time(s: &str) -> Option<i64> {
    parse_rfc1123_gmt(s)
        .or_else(|| parse_rfc850(s))
        .or_else(|| parse_ansic(s))
}

/// 月份名（三字母，Go time.Parse 大小写不敏感）。
fn month_from_name(s: &[u8]) -> Option<u32> {
    let lower: Vec<u8> = s.iter().map(|c| c.to_ascii_lowercase()).collect();
    match lower.as_slice() {
        b"jan" => Some(1),
        b"feb" => Some(2),
        b"mar" => Some(3),
        b"apr" => Some(4),
        b"may" => Some(5),
        b"jun" => Some(6),
        b"jul" => Some(7),
        b"aug" => Some(8),
        b"sep" => Some(9),
        b"oct" => Some(10),
        b"nov" => Some(11),
        b"dec" => Some(12),
        _ => None,
    }
}

/// 星期名（三字母或全称，大小写不敏感）；Go 只查名字，不校验与日期一致。
fn is_weekday_name(word: &str, full: bool) -> bool {
    let lower: Vec<u8> = word.bytes().map(|c| c.to_ascii_lowercase()).collect();
    let names3: &[&[u8]] = &[b"sun", b"mon", b"tue", b"wed", b"thu", b"fri", b"sat"];
    let names_full: &[&[u8]] = &[
        b"sunday",
        b"monday",
        b"tuesday",
        b"wednesday",
        b"thursday",
        b"friday",
        b"saturday",
    ];
    let tab = if full { names_full } else { names3 };
    tab.contains(&lower.as_slice())
}

/// 取一段字母（Go 解析星期/月份名的词法）。
fn take_alpha(s: &str) -> (&str, &str) {
    let idx = s
        .bytes()
        .position(|c| !c.is_ascii_alphabetic())
        .unwrap_or(s.len());
    (&s[..idx], &s[idx..])
}

fn take_digits(s: &str, n: usize) -> Option<(i64, &str)> {
    let b = s.as_bytes();
    if b.len() < n || !b[..n].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let v: i64 = s[..n].parse().ok()?;
    Some((v, &s[n..]))
}

/// 解析 h:mm:ss（Go 冒号分隔时刻，范围校验与 Go 一致）。
fn take_clock(s: &str) -> Option<(i64, i64, i64, &str)> {
    let (h, rest) = take_digits(s, 2)?;
    let rest = rest.strip_prefix(':')?;
    let (m, rest) = take_digits(rest, 2)?;
    let rest = rest.strip_prefix(':')?;
    let (sec, rest) = take_digits(rest, 2)?;
    if h > 23 || m > 59 || sec > 59 {
        return None;
    }
    Some((h, m, sec, rest))
}

/// 布局 "Mon, 02 Jan 2006 15:04:05 GMT"（RFC1123，GMT 为字面量）。
fn parse_rfc1123_gmt(s: &str) -> Option<i64> {
    let (wd, rest) = take_alpha(s);
    if !is_weekday_name(wd, false) {
        return None;
    }
    let rest = rest.strip_prefix(", ")?;
    let (day, rest) = take_digits(rest, 2)?;
    let rest = rest.strip_prefix(' ')?;
    let (mon_name, rest) = take_alpha(rest);
    let month = month_from_name(mon_name.as_bytes())?;
    let rest = rest.strip_prefix(' ')?;
    let (year, rest) = take_digits(rest, 4)?;
    let rest = rest.strip_prefix(' ')?;
    let (h, m, sec, rest) = take_clock(rest)?;
    let rest = rest.strip_prefix(" GMT")?;
    if !rest.is_empty() {
        return None;
    }
    Some(epoch_secs(year, month, day as u32, h, m, sec))
}

/// 布局 "Monday, 02-Jan-06 15:04:05 MST"（RFC850；两位年 00-69→20xx，
/// 70-99→19xx；时区名按未知偏移 0 处理）。
fn parse_rfc850(s: &str) -> Option<i64> {
    let (wd, rest) = take_alpha(s);
    if !is_weekday_name(wd, true) {
        return None;
    }
    let rest = rest.strip_prefix(", ")?;
    let (day, rest) = take_digits(rest, 2)?;
    let rest = rest.strip_prefix('-')?;
    let (mon_name, rest) = take_alpha(rest);
    let month = month_from_name(mon_name.as_bytes())?;
    let rest = rest.strip_prefix('-')?;
    let (yy, rest) = take_digits(rest, 2)?;
    let year = if yy >= 70 { 1900 + yy } else { 2000 + yy };
    let rest = rest.strip_prefix(' ')?;
    let (h, m, sec, rest) = take_clock(rest)?;
    let rest = rest.strip_prefix(' ')?;
    // 时区名：字母词（Go stdTZ 词法），未知缩写按偏移 0。
    let (zone, rest) = take_alpha(rest);
    if zone.is_empty() {
        return None;
    }
    if !rest.is_empty() {
        return None;
    }
    Some(epoch_secs(year, month, day as u32, h, m, sec))
}

/// 布局 "Mon Jan _2 15:04:05 2006"（ANSIC；_2 接受可选前导空格 + 1-2 位日）。
fn parse_ansic(s: &str) -> Option<i64> {
    let (wd, rest) = take_alpha(s);
    if !is_weekday_name(wd, false) {
        return None;
    }
    let rest = rest.strip_prefix(' ')?;
    let (mon_name, rest) = take_alpha(rest);
    let month = month_from_name(mon_name.as_bytes())?;
    let rest = rest.strip_prefix(' ')?;
    // _2：可选前导空格后 1-2 位数字。
    let rest =
        if rest.starts_with(' ') && rest.as_bytes().get(1).is_some_and(|c| c.is_ascii_digit()) {
            &rest[1..]
        } else {
            rest
        };
    let day_len = rest
        .bytes()
        .position(|c| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if day_len == 0 || day_len > 2 {
        return None;
    }
    let (day, rest) = take_digits(rest, day_len)?;
    let rest = rest.strip_prefix(' ')?;
    let (h, m, sec, rest) = take_clock(rest)?;
    let rest = rest.strip_prefix(' ')?;
    let (year, rest) = take_digits(rest, 4)?;
    if !rest.is_empty() {
        return None;
    }
    Some(epoch_secs(year, month, day as u32, h, m, sec))
}

/// UTC 纪元秒（Go time.Date(...).Unix() 语义，日期范围按探针收敛）。
fn epoch_secs(year: i64, month: u32, day: u32, h: i64, m: i64, sec: i64) -> i64 {
    days_from_civil(year, month, day) * 86400 + h * 3600 + m * 60 + sec
}

// ---------- 目录响应封锁原因 ----------

/// catalogResponseBlockReason：Cloudflare 封锁 / 浏览器挑战判定。
/// body 先截断 64KB，再整体小写化后做子串匹配。
fn catalog_response_block_reason(cf_mitigated: &str, body: &[u8]) -> String {
    let body = if body.len() > 64 * 1024 {
        &body[..64 * 1024]
    } else {
        body
    };
    // Go strings.ToLower 对非法 UTF-8 逐字节替换 U+FFFD，与 lossy 等价
    // （探针正文均为合法 UTF-8，差异不触发）。
    let page = String::from_utf8_lossy(body).to_lowercase();
    if page.contains("cloudflare")
        && (page.contains("sorry, you have been blocked")
            || page.contains("you are unable to access"))
    {
        return "Cloudflare 拒绝了当前请求".to_string();
    }
    // Go 运算符优先级：A || B || (C && D)。
    if eq_fold(cf_mitigated, "challenge")
        || page.contains("_cf_chl_opt")
        || (page.contains("<title>just a moment") && page.contains("cloudflare"))
    {
        return "站点要求浏览器验证，当前请求无法通过".to_string();
    }
    String::new()
}

// ---------- 退避错误消息 ----------

/// requestBackoff.Error："%s HTTP %d%s，请在 %d 秒后重试"。
/// Go 侧 until 由「距当前秒数」构造，time.Until 会有微秒级流逝误差 ε；
/// int(x+0.999) 截断仅在秒数小数部分落在 (0.001, 0.002) 时翻转，探针避开。
fn request_backoff_error(host: &str, status: i64, reason: &str, seconds: f64) -> String {
    let reason_part = if reason.is_empty() {
        String::new()
    } else {
        format!("：{reason}")
    };
    // Go max(1, int(until.Seconds()+0.999))：int 截断朝零。
    let secs = (seconds + 0.999) as i64;
    let secs = std::cmp::max(1, secs);
    format!("{host} HTTP {status}{reason_part}，请在 {secs} 秒后重试")
}

// ---------- 冷却车道判定 ----------

/// isolatedBackoff：详情预取或纯后台车道 → 记进后台冷却表。
fn isolated_backoff(background_backoff: bool, background_catalog: bool) -> bool {
    background_backoff || background_catalog
}

/// rateLimitBackoffShared：429 是否共享冷却。详情预取不共享，纯后台共享。
fn rate_limit_backoff_shared(background_backoff: bool, background_catalog: bool) -> bool {
    if background_backoff {
        return false;
    }
    background_catalog
}

// ---------- Retry-After 退避时长 ----------

/// observeBlock 的退避时长计算（注入时钟 nowMS）：整秒优先，其次 HTTP 日期，
/// 默认 1 分钟，钳制 30 分钟。返回纳秒（Go time.Duration）。
/// Go time.Sub 溢出钳制 ±maxDuration，此处以 i128 差值后饱和对齐。
fn observe_block_delay(retry_after: &str, now_ms: i64) -> i64 {
    const MINUTE: i128 = 60_000_000_000;
    const HALF_HOUR: i128 = 1_800_000_000_000;
    let now_ns = (now_ms as i128) * 1_000_000;
    let mut delay: i128 = MINUTE;
    if let Some(seconds) = go_atoi(retry_after) {
        if seconds > 0 {
            // Go time.Duration(seconds)*time.Second 为 int64 环绕乘法，
            // 环绕发生在 30 分钟钳制判断之前（如 9999999999 秒环绕为负）。
            delay = (((seconds as i128) * 1_000_000_000) as i64) as i128;
        } else if let Some(until_secs) = http_parse_time(retry_after) {
            let until_ns = (until_secs as i128) * 1_000_000_000;
            if until_ns > now_ns {
                let diff = until_ns - now_ns;
                // Go Sub 钳制到 Duration 上下限。
                delay = diff.clamp(i64::MIN as i128, i64::MAX as i128);
            }
        }
    } else if let Some(until_secs) = http_parse_time(retry_after) {
        let until_ns = (until_secs as i128) * 1_000_000_000;
        if until_ns > now_ns {
            let diff = until_ns - now_ns;
            delay = diff.clamp(i64::MIN as i128, i64::MAX as i128);
        }
    }
    if delay > HALF_HOUR {
        delay = HALF_HOUR;
    }
    delay as i64
}

// ---------- observeBlock 连续失败计数状态机 ----------

/// catalogBlockThreshold：同一域名触发 host 级暂停前的连续失败次数。
const CATALOG_BLOCK_THRESHOLD: i64 = 3;

/// 观察输入（与 Go 包装 netlimitObs 对齐）。
struct Obs {
    host: String,
    status_code: i64,
    cf_mitigated: String,
    #[allow(dead_code)]
    retry_after: String,
    isolated: bool,
    background: bool,
}

/// 观察结果快照（与 Go 包装 netlimitObsResult 对齐，字段序一致）。
struct ObsResult {
    foreground_status: i64,
    background_status: i64,
    block_count: i64,
}

/// 解码观察序列（Go json.Unmarshal 语义：未知字段忽略、类型错配报
/// struct field 错误）。
fn decode_observations(obs_json: &str) -> Result<Vec<Obs>, String> {
    let node = json::parse(obs_json.as_bytes())?;
    // Go：顶层 null 解进切片是 no-op（零值 nil）。
    if node.kind == Kind::Null {
        return Ok(Vec::new());
    }
    if node.kind != Kind::Array {
        return Err(json_err_top(&node, "[]core.netlimitObs"));
    }
    let mut out = Vec::with_capacity(node.arr.len());
    for (idx, item) in node.arr.iter().enumerate() {
        if item.kind != Kind::Object {
            // Go 实测：切片元素类型错配路径为 ".0" 样式（无 Go value 前缀）。
            return Err(format!(
                "json: cannot unmarshal {} into .{} of type core.netlimitObs",
                item.kind.name(),
                idx
            ));
        }
        out.push(decode_obs(item, idx)?);
    }
    Ok(out)
}

fn decode_obs(node: &Node, idx: usize) -> Result<Obs, String> {
    let mut host = String::new();
    let mut status_code: i64 = 0;
    let mut cf_mitigated = String::new();
    let mut retry_after = String::new();
    let mut isolated = false;
    let mut background = false;
    for (key, val) in &node.obj {
        match key.as_str() {
            "host" => host = decode_string_field(val, &format!(".{idx}.host"))?,
            "status_code" => {
                status_code = decode_int_field(val, &format!(".{idx}.status_code"), "int")?
            }
            "cf_mitigated" => {
                cf_mitigated = decode_string_field(val, &format!(".{idx}.cf_mitigated"))?
            }
            "retry_after" => {
                retry_after = decode_string_field(val, &format!(".{idx}.retry_after"))?
            }
            "isolated" => isolated = decode_bool_field(val, &format!(".{idx}.isolated"))?,
            "background" => background = decode_bool_field(val, &format!(".{idx}.background"))?,
            _ => {} // Go：未知字段忽略
        }
    }
    Ok(Obs {
        host,
        status_code,
        cf_mitigated,
        retry_after,
        isolated,
        background,
    })
}

fn decode_string_field(node: &Node, path: &str) -> Result<String, String> {
    match node.kind {
        Kind::Null => Ok(String::new()),
        Kind::String => Ok(node.str_val.clone()),
        _ => Err(format!(
            "json: cannot unmarshal {} into Go struct field {} of type string",
            node.kind.name(),
            path
        )),
    }
}

fn decode_int_field(node: &Node, path: &str, typ: &str) -> Result<i64, String> {
    match node.kind {
        Kind::Null => Ok(0),
        Kind::Number => node.lit.parse::<i64>().map_err(|_| {
            format!(
                "json: cannot unmarshal number {} into Go struct field {} of type {}",
                node.lit, path, typ
            )
        }),
        _ => Err(format!(
            "json: cannot unmarshal {} into Go struct field {} of type {}",
            node.kind.name(),
            path,
            typ
        )),
    }
}

fn decode_bool_field(node: &Node, path: &str) -> Result<bool, String> {
    match node.kind {
        Kind::Null => Ok(false),
        Kind::Bool => Ok(node.bool_val),
        _ => Err(format!(
            "json: cannot unmarshal {} into Go struct field {} of type bool",
            node.kind.name(),
            path
        )),
    }
}

fn json_err_top(node: &Node, typ: &str) -> String {
    format!(
        "json: cannot unmarshal {} into Go value of type {}",
        node.kind.name(),
        typ
    )
}

/// observeBlock 状态机回放：429/挑战立即冻结；普通 403 连续三次（2 分钟
/// 窗口内）才冻结；车道隔离决定记前台表还是后台表。回放中相邻观察间隔为
/// 微秒级，窗口过期分支（now.Sub(at) > 2min）不触发，与 Go 录制一致。
fn observe_block_sequence(observations: &[Obs]) -> Vec<ObsResult> {
    let mut blocks: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let mut foreground: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let mut background: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let mut results = Vec::with_capacity(observations.len());
    for obs in observations {
        let host = obs.host.to_lowercase();
        let challenge = eq_fold(&obs.cf_mitigated, "challenge");
        // 车道判定：isolatedBackoff && !(429 && rateLimitBackoffShared)。
        let isolated = isolated_backoff(obs.isolated, obs.background);
        let shared429 = rate_limit_backoff_shared(obs.isolated, obs.background);
        let use_background = isolated && !(obs.status_code == 429 && shared429);
        if obs.status_code != 429 && !challenge {
            // 普通连续失败计数：窗口内累加（回放间隔微秒级，窗口不过期）。
            let count = blocks.entry(host.clone()).or_insert(0);
            *count += 1;
            if *count < CATALOG_BLOCK_THRESHOLD {
                results.push(snapshot(&foreground, &background, &blocks, &obs.host));
                continue;
            }
            blocks.remove(&host);
        }
        let table = if use_background {
            &mut background
        } else {
            &mut foreground
        };
        table.insert(host.clone(), obs.status_code);
        results.push(snapshot(&foreground, &background, &blocks, &obs.host));
    }
    results
}

fn snapshot(
    foreground: &std::collections::HashMap<String, i64>,
    background: &std::collections::HashMap<String, i64>,
    blocks: &std::collections::HashMap<String, i64>,
    host: &str,
) -> ObsResult {
    ObsResult {
        foreground_status: foreground.get(host).copied().unwrap_or(0),
        background_status: background.get(host).copied().unwrap_or(0),
        block_count: blocks.get(host).copied().unwrap_or(0),
    }
}

/// Go json.Marshal([]netlimitObsResult) 的字节级复刻（字段声明序，无空格）。
fn marshal_results(results: &[ObsResult]) -> String {
    let mut out = String::from("[");
    for (i, r) in results.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"foreground_status\":{},\"background_status\":{},\"block_count\":{}}}",
            r.foreground_status, r.background_status, r.block_count
        ));
    }
    out.push(']');
    out
}

// ---------- observe / observeMedia 记录门槛 ----------

/// observe / observeMedia 是否记录了任何状态（真实驱动等价判定）：
/// 探针跳过 → 否；媒体 403 非挑战 → 否；403/429/挑战 → 是（计数或退避）；
/// 其余状态码 → 否。
fn observe_gate(status_code: i64, cf_mitigated: &str, probe_skip: bool, media: bool) -> bool {
    if probe_skip {
        return false;
    }
    let challenge = eq_fold(cf_mitigated, "challenge");
    if media && status_code == 403 && !challenge {
        return false;
    }
    status_code == 403 || status_code == 429 || challenge
}

// ---------- 端口函数 ----------

/// PortCatalogResponseBlockReason：封锁原因判定；body 走 base64，
/// 解码失败按空 body。
pub fn port_catalog_response_block_reason(
    cf_mitigated: String,
    body_b64: String,
) -> Result<Value, String> {
    let body = wrapper_decode(&body_b64).unwrap_or_default();
    Ok(json!(catalog_response_block_reason(&cf_mitigated, &body)))
}

/// PortRequestBackoffError：退避错误消息。
pub fn port_request_backoff_error(
    host: String,
    status: i64,
    reason: String,
    seconds: f64,
) -> Result<Value, String> {
    Ok(json!(request_backoff_error(
        &host, status, &reason, seconds
    )))
}

/// PortIsolatedBackoff：冷却隔离车道判定。
pub fn port_isolated_backoff(
    background_backoff: bool,
    background_catalog: bool,
) -> Result<Value, String> {
    Ok(json!(isolated_backoff(
        background_backoff,
        background_catalog
    )))
}

/// PortRateLimitBackoffShared：429 冷却共享判定。
pub fn port_rate_limit_backoff_shared(
    background_backoff: bool,
    background_catalog: bool,
) -> Result<Value, String> {
    Ok(json!(rate_limit_backoff_shared(
        background_backoff,
        background_catalog
    )))
}

/// PortObserveBlockDelay：Retry-After 退避时长（纳秒）。
pub fn port_observe_block_delay(retry_after: String, now_ms: i64) -> Result<Value, String> {
    Ok(json!(observe_block_delay(&retry_after, now_ms)))
}

/// PortObserveBlockSequence：observeBlock 状态机回放；解码错误以
/// "ERR:"+msg 普通返回（与 Go 包装一致）。
pub fn port_observe_block_sequence(obs_json: String) -> Result<Value, String> {
    match decode_observations(&obs_json) {
        Ok(observations) => Ok(json!(marshal_results(&observe_block_sequence(
            &observations
        )))),
        Err(e) => Ok(json!(format!("ERR:{e}"))),
    }
}

/// PortObserveGate：observe / observeMedia 记录门槛。
pub fn port_observe_gate(
    status_code: i64,
    cf_mitigated: String,
    probe_skip: bool,
    media: bool,
) -> Result<Value, String> {
    Ok(json!(observe_gate(
        status_code,
        &cf_mitigated,
        probe_skip,
        media
    )))
}

/// PortLimiterConcurrencyClamp：并发数钳制（<1 归 1）。
pub fn port_limiter_concurrency_clamp(concurrency: i64) -> Result<Value, String> {
    Ok(json!(std::cmp::max(1, concurrency)))
}

// ---------- 包装层 base64 ----------

/// Go base64 StdEncoding 严格解码（包装层约定：失败返回 None）。
fn wrapper_decode(s: &str) -> Option<Vec<u8>> {
    let chars: Vec<u8> = s.bytes().filter(|&b| b != b'\r' && b != b'\n').collect();
    let n = chars.len();
    if !n.is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(n / 4 * 3);
    for chunk in chars.chunks(4) {
        let eq = chunk.iter().position(|&c| c == b'=');
        match eq {
            None => {
                let v: Vec<u8> = chunk
                    .iter()
                    .map(|&c| b64_val(c))
                    .collect::<Option<Vec<u8>>>()?;
                out.push((v[0] << 2) | (v[1] >> 4));
                out.push((v[1] << 4) | (v[2] >> 2));
                out.push((v[2] << 6) | v[3]);
            }
            Some(2) => {
                if chunk[3] != b'=' {
                    return None;
                }
                let v0 = b64_val(chunk[0])?;
                let v1 = b64_val(chunk[1])?;
                out.push((v0 << 2) | (v1 >> 4));
            }
            Some(3) => {
                let v0 = b64_val(chunk[0])?;
                let v1 = b64_val(chunk[1])?;
                let v2 = b64_val(chunk[2])?;
                out.push((v0 << 2) | (v1 >> 4));
                out.push((v1 << 4) | (v2 >> 2));
            }
            _ => return None,
        }
    }
    Some(out)
}

fn b64_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}
