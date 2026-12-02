//! The Rust port of `core/ui_playback_danmaku.go`（红果弹幕页解析与播放身份提取）。

#![forbid(unsafe_code)]

use go_compat::json::{Kind, Node, go_quote, parse};

/// Go: sourceDongpiandi = provider.SourceDongpiandi。
const SOURCE_DONGPIANDI: &str = "dongpiandi";

/// Go: danmakuWindowMS = 30_000。
const DANMAKU_WINDOW_MS: i64 = 30_000;
/// Go: danmakuMaxDurationMS = 24 * 60 * 60 * 1000。
const DANMAKU_MAX_DURATION_MS: i64 = 24 * 60 * 60 * 1000;

// ---------- Go 辅助语义 ----------

/// Go strconv.ParseInt(s, 10, 64)：语法错/范围错都视为失败（两个调用点都先看 err，
/// Go 范围错返回的钳制值不会被使用，行为一致）。
fn go_parse_int(s: &str) -> Option<i64> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let (neg, rest) = match bytes[0] {
        b'+' => (false, &bytes[1..]),
        b'-' => (true, &bytes[1..]),
        _ => (false, bytes),
    };
    if rest.is_empty() {
        return None;
    }
    let mut acc: i128 = 0;
    for &c in rest {
        if !c.is_ascii_digit() {
            return None;
        }
        acc = acc * 10 + (c - b'0') as i128;
        if acc > u64::MAX as i128 {
            return None;
        }
    }
    let value = if neg { -acc } else { acc };
    if value < i64::MIN as i128 || value > i64::MAX as i128 {
        return None;
    }
    Some(value as i64)
}

/// Go strconv.FormatFloat(x, 'f', -1, 64)：最短十进制表示，不用指数记法。
fn format_float_f(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_string();
    }
    if f == f64::INFINITY {
        return "+Inf".to_string();
    }
    if f == f64::NEG_INFINITY {
        return "-Inf".to_string();
    }
    let s = format!("{f}");
    if s.contains(['e', 'E']) {
        // Rust 对极大/极小值输出指数记法，Go 'f' 格式展开为完整小数。
        let (mantissa, exp) = s.split_once(['e', 'E']).unwrap();
        let exp: i32 = exp.parse().unwrap_or(0);
        let neg = mantissa.starts_with('-');
        let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
        let nd = digits.len() as i32;
        let dp = nd + exp;
        let body = if dp <= 0 {
            format!("0.{}{}", "0".repeat((-dp) as usize), digits)
        } else if dp >= nd {
            format!("{}{}", digits, "0".repeat((dp - nd) as usize))
        } else {
            format!("{}.{}", &digits[..dp as usize], &digits[dp as usize..])
        };
        return if neg { format!("-{body}") } else { body };
    }
    s
}

/// Go mapString（source_constants.go）：首个命中键的非空文本；bool 转布尔字面量，
/// 数字按 float64 语义格式化（整数无小数点，其余最短 'f' 表示）。
/// 本单元调用方经 json.Unmarshal 解码，数字恒为 float64。
fn map_string(m: Option<&Node>, keys: &[&str]) -> String {
    let node = match m {
        Some(n) if n.kind == Kind::Object => n,
        _ => return String::new(),
    };
    for key in keys {
        let Some(v) = obj_get(node, key) else {
            continue;
        };
        match v.kind {
            Kind::String => {
                let text = v.str_val.trim();
                if !text.is_empty() {
                    return text.to_string();
                }
            }
            Kind::Bool => return if v.bool_val { "true" } else { "false" }.to_string(),
            Kind::Number => {
                let x = v.num;
                if x == (x as i64) as f64 && x.is_finite() {
                    return (x as i64).to_string();
                }
                return format_float_f(x);
            }
            _ => {}
        }
    }
    String::new()
}

/// Go nestedMap(v, keys...)：沿键链逐层取对象；任一层缺失/非对象返回 None。
fn nested_map<'a>(v: Option<&'a Node>, keys: &[&str]) -> Option<&'a Node> {
    let mut cur = v.filter(|n| n.kind == Kind::Object);
    for key in keys {
        cur = cur
            .and_then(|n| obj_get(n, key))
            .filter(|n| n.kind == Kind::Object);
    }
    cur
}

/// Go map 取键语义：文档序后键覆盖前键（重复键取最后一次出现）。
fn obj_get<'a>(node: &'a Node, key: &str) -> Option<&'a Node> {
    node.obj
        .iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

// ---------- 播放身份提取 ----------

/// Go: dongpiandiPlaybackIDs —— 从播放任务提取真果·鉴的弹幕身份。
/// variantID 来自剧目 ID，episodeID 来自分集 ID。
fn dongpiandi_playback_ids(
    drama_id: &str,
    chapter_source: &str,
    chapter_id: &str,
) -> (String, String, bool) {
    if chapter_source != SOURCE_DONGPIANDI {
        return (String::new(), String::new(), false);
    }
    let variant = split_drama_id(drama_id);
    let episode = split_drama_id(chapter_id);
    let (Some((_, variant_id)), Some((_, episode_id))) = (variant, episode) else {
        return (String::new(), String::new(), false);
    };
    if variant_id.is_empty()
        || episode_id.is_empty()
        || variant_id.len() > 256
        || episode_id.len() > 256
    {
        return (String::new(), String::new(), false);
    }
    (variant_id, episode_id, true)
}

/// Go: danmakuPlaybackIDs —— 按源分发弹幕身份提取。
/// 红果等内置实现已删，仅剩真果·鉴分支。
fn danmaku_playback_ids(
    drama_id: &str,
    chapter_source: &str,
    chapter_id: &str,
) -> (String, String, String, bool) {
    if chapter_source == SOURCE_DONGPIANDI {
        let (series, video, valid) = dongpiandi_playback_ids(drama_id, chapter_source, chapter_id);
        if valid {
            return (SOURCE_DONGPIANDI.to_string(), series, video, true);
        }
        return (String::new(), String::new(), String::new(), false);
    }
    (String::new(), String::new(), String::new(), false)
}

/// Go splitProviderDramaID（provider_duanju_dispatch.go）：复用第 42 单元 merge crate
/// 的导出（JSON 信封 {"source":...,"sourceID":...,"ok":...} 回解）。
fn split_drama_id(id: &str) -> Option<(String, String)> {
    let raw = portapi_merge_rs::port::port_provider_split_drama_id(id.to_string()).ok()?;
    let node = parse(raw.as_bytes()).ok()?;
    if node.kind != Kind::Object {
        return None;
    }
    let ok = obj_get(&node, "ok")
        .map(|v| v.kind == Kind::Bool && v.bool_val)
        .unwrap_or(false);
    if !ok {
        return None;
    }
    let source = obj_get(&node, "source")
        .map(|v| v.str_val.clone())
        .unwrap_or_default();
    let source_id = obj_get(&node, "sourceID")
        .map(|v| v.str_val.clone())
        .unwrap_or_default();
    Some((source, source_id))
}

// ---------- 红果弹幕页解析 ----------

/// Go: parseHongguoDanmaku —— 解析红果弹幕时间段响应。
/// result 经包装层 json.Unmarshal 解码（数字 float64）；错误统一 "ERR:" 前缀。
fn parse_hongguo_danmaku(
    result: Option<&Node>,
    video_id: &str,
    start: i64,
    duration: i64,
) -> String {
    const ERR_INVALID: &str = "ERR:红果弹幕时间段格式无效";

    let data = nested_map(result, &["data"]);
    let rows = match data.and_then(|d| obj_get(d, "data_list")) {
        Some(v) if v.kind == Kind::Array => &v.arr,
        _ => return ERR_INVALID.to_string(),
    };
    let next_raw = map_string(
        nested_map(data, &["extra"]),
        &["next_query_danmaku_list_time"],
    );
    let mut next = match go_parse_int(&next_raw) {
        Some(v) => v,
        None => return ERR_INVALID.to_string(),
    };
    if next > DANMAKU_MAX_DURATION_MS {
        return ERR_INVALID.to_string();
    }
    if next <= start {
        // 该 30s 窗口内确实没有弹幕时，站点会把 next 回成起点：这是正常业务态，
        // 不是格式错误。以前判错会让客户端进 15s 退避、反复重试同一段。
        next = start + DANMAKU_WINDOW_MS;
        if duration > 0 && next > duration {
            next = duration;
        }
        if next <= start {
            next = start + 1;
        }
    }
    let next_ms = if next < duration { next } else { duration };

    // cursor：common_list_info.cursor 里的 {"danmaku_count": N}，长度 ≤ 8192 才解析。
    let mut total: i64 = 0;
    let cursor_raw = map_string(nested_map(data, &["common_list_info"]), &["cursor"]);
    if cursor_raw.len() <= 8192 {
        // Go 侧还要求 cursor.Total >= 0，负值视为解析失败（Total 保持 0）。
        if let Some(v) = decode_danmaku_count(&cursor_raw).filter(|v| *v >= 0) {
            total = v;
        }
    }

    let mut items: Vec<(String, String, i64)> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for raw in rows {
        let row = if raw.kind == Kind::Object {
            Some(raw)
        } else {
            None
        };
        let comment = nested_map(row, &["comment"]);
        let common = nested_map(comment, &["common"]);
        if map_string(common, &["group_id"]) != video_id || map_string(common, &["status"]) != "1" {
            continue;
        }
        let position = match go_parse_int(&map_string(
            nested_map(comment, &["expand"]),
            &["offset_time"],
        )) {
            Some(v) => v,
            None => continue,
        };
        let text = expand_emoji(&map_string(nested_map(common, &["content"]), &["text"]));
        let text = replace_control_chars(text.trim());
        let id = map_string(comment, &["comment_id"]);
        if position < start
            || position >= next_ms
            || text.is_empty()
            || id.is_empty()
            || id.len() > 120
            || seen.contains(&id)
        {
            continue;
        }
        let text = if text.chars().count() > 180 {
            format!(
                "{}…",
                portapi_danmaku_rs::port::port_trim_danmaku_text(text.clone(), 180)
                    .unwrap_or_default()
            )
        } else {
            text
        };
        seen.insert(id.clone());
        items.push((id, text, position));
        if items.len() == 90 {
            break;
        }
    }
    // sort.SliceStable：按 TimeMS 稳定排序。
    items.sort_by_key(|a| a.2);

    // json.Marshal(hongguoDanmakuPage)：字段声明序，Items 恒非 nil 输出 []。
    let mut out = String::from("{\"episodeId\":");
    out.push_str(&go_quote(video_id));
    out.push_str(",\"items\":[");
    for (index, (id, text, time_ms)) in items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        out.push_str(&go_quote(id));
        out.push_str(",\"text\":");
        out.push_str(&go_quote(text));
        out.push_str(",\"timeMs\":");
        out.push_str(&time_ms.to_string());
        out.push('}');
    }
    out.push_str("],\"startMs\":");
    out.push_str(&start.to_string());
    out.push_str(",\"nextMs\":");
    out.push_str(&next_ms.to_string());
    out.push_str(",\"total\":");
    out.push_str(&total.to_string());
    out.push('}');
    out
}

/// Go: json.Unmarshal(cursorRaw, &struct{ Total int64 `json:"danmaku_count"` }) 的成功/失败判定：
/// null 或缺失是 no-op（成功，Total 保持 0）；整数字面量成功；其余（浮点字面量、
/// 字符串、bool、对象等）失败。失败时 Go 侧条件整体为 false，Total 保持 0。
fn decode_danmaku_count(raw: &str) -> Option<i64> {
    let node = parse(raw.as_bytes()).ok()?;
    if node.kind == Kind::Null {
        return Some(0);
    }
    if node.kind != Kind::Object {
        return None;
    }
    match obj_get(&node, "danmaku_count") {
        None => Some(0),
        Some(v) => match v.kind {
            Kind::Null => Some(0),
            Kind::Number if !v.lit.contains(['.', 'e', 'E']) => go_parse_int(&v.lit),
            _ => None,
        },
    }
}

/// Go strings.Map：控制字符（unicode.IsControl）与 U+2028/U+2029 替换为空格。
fn replace_control_chars(text: &str) -> String {
    text.chars()
        .map(|r| {
            if r.is_control() || r == '\u{2028}' || r == '\u{2029}' {
                ' '
            } else {
                r
            }
        })
        .collect()
}

/// Go: expandDanmakuEmoji —— 复用第 2 单元弹幕表情 crate。
fn expand_emoji(text: &str) -> String {
    portapi_danmaku_rs::port::port_expand_danmaku_emoji(text.to_string()).unwrap_or_default()
}

// ---------- 导出包装 ----------

/// Port of `PortDanmakuPlaybackIDs` (`core/portapi_danmaku_page.go:27`).
pub fn port_danmaku_playback_ids(
    drama_id: String,
    chapter_source: String,
    chapter_id: String,
) -> Result<String, String> {
    let (source, series, video, ok) = danmaku_playback_ids(&drama_id, &chapter_source, &chapter_id);
    Ok(format!(
        "{{\"source\":{},\"series\":{},\"video\":{},\"ok\":{}}}",
        go_quote(&source),
        go_quote(&series),
        go_quote(&video),
        ok
    ))
}

/// Port of `PortDongpiandiPlaybackIDs` (`core/portapi_danmaku_page.go:35`).
pub fn port_dongpiandi_playback_ids(
    drama_id: String,
    chapter_source: String,
    chapter_id: String,
) -> Result<String, String> {
    let (series, video, ok) = dongpiandi_playback_ids(&drama_id, &chapter_source, &chapter_id);
    Ok(format!(
        "{{\"series\":{},\"video\":{},\"ok\":{}}}",
        go_quote(&series),
        go_quote(&video),
        ok
    ))
}

/// Port of `PortParseHongguoDanmaku` (`core/portapi_danmaku_page.go:45`).
pub fn port_parse_hongguo_danmaku(
    result: String,
    video_id: String,
    start: i64,
    duration: i64,
) -> Result<String, String> {
    // 包装层 json.Unmarshal 失败（语法错）→ "ERR:"+消息；顶层非对象解进
    // map[string]any 的类型错由包装层断言吞掉（nil map 走业务错误路径）。
    let node = match parse(result.as_bytes()) {
        Ok(node) => Some(node),
        Err(msg) => return Ok(format!("ERR:{msg}")),
    };
    let mapped = node.as_ref().filter(|n| n.kind == Kind::Object);
    Ok(parse_hongguo_danmaku(mapped, &video_id, start, duration))
}
