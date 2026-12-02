//! Rust port of `core/provider_dongpiandi.go` / `core/provider_dongpiandi_calendar.go`
//! 纯函数集群（dongpiandi 站源的结构转换、评分、分集、线路与周表逻辑）。
//!
//! 桥接口径（与 core/portapi_dongpiandi.go 包装一致）：
//! - any 入参按 Go json.Unmarshal 解码语义：数字一律视为 float64（int 与
//!   json.Number 分支是生产不可达的防御代码，语料不覆盖）。
//! - dongpiandiLine.Official 的 JSON tag 是 "-"，桥接用影子结构显式携带
//!   official 字段（字段序 id..preference_weight, official）。
//! - dongpiandiKeepOfficialOnly 的 officialOnly 原子状态由入参注入。
//! - Drama 返回值经 go-compat marshal_drama 序列化（Go 字段序 + omitempty）。
//! - providerMedia / dongpiandiCalendarDay 无 json tag，键为 Go 字段名。
//! - 结构体入参按 Go json.Unmarshal 严格性解码：类型不匹配报错（包装层
//!   返回零值），null 置零不报错，未知字段忽略。

#![forbid(unsafe_code)]

use go_compat::gostruct::{Drama, marshal_drama};
use go_compat::gotime::{days_from_civil, parse_go_date};
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::{go_f64_to_i64, go_parse_f64};
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

// ---------- 基础辅助 ----------

/// Go strings.TrimSpace（Unicode 空白）。
fn go_trim(s: &str) -> &str {
    s.trim()
}

/// Go strconv.FormatFloat(n, 'f', 1, 64)：定点一位小数；NaN/+Inf/-Inf 按
/// Go 特例输出（JSON 解码不会产生，但字符串入参 ParseFloat 可能）。
fn format_f1(n: f64) -> String {
    if n.is_nan() {
        "NaN".to_string()
    } else if n.is_infinite() {
        if n > 0.0 {
            "+Inf".to_string()
        } else {
            "-Inf".to_string()
        }
    } else {
        format!("{n:.1}")
    }
}

/// Go strings.EqualFold：逐 rune SimpleFold 比较。Rust to_lowercase 是全
/// 映射（İ → i̇ 两字符），Go 是简单映射（İ 自身成轨），逐字符比较恰好
/// 对齐；另补 Go 轨道里与 ASCII 互通的常见异体字符。
fn fold_norm(c: char) -> char {
    match c {
        'ſ' => 's',                            // LONG S ↔ s
        '\u{212A}' => 'k',                     // KELVIN SIGN ↔ k
        '\u{212B}' => '\u{00E5}',              // ANGSTROM SIGN ↔ å
        '\u{00B5}' | '\u{039C}' => '\u{03BC}', // MICRO SIGN / CAPITAL MU ↔ μ
        other => other,
    }
}

fn go_equal_fold(a: &str, b: &str) -> bool {
    let mut ai = a.chars();
    let mut bi = b.chars();
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return true,
            (Some(ca), Some(cb)) => {
                if ca == cb {
                    continue;
                }
                let (fa, fb) = (fold_norm(ca), fold_norm(cb));
                if fa == fb {
                    continue;
                }
                let la: String = fa.to_lowercase().collect();
                let lb: String = fb.to_lowercase().collect();
                if la.chars().count() == 1 && lb.chars().count() == 1 && la == lb {
                    continue;
                }
                return false;
            }
            _ => return false,
        }
    }
}

/// Go: provider.Truncate —— TrimSpace 后按 rune 截断，超出补「...」。
fn truncate_str(s: &str, n: i64) -> String {
    let s = go_trim(s);
    let chars: Vec<char> = s.chars().collect();
    if chars.len() as i64 <= n {
        return s.to_string();
    }
    let mut out: String = chars[..n as usize].iter().collect();
    out.push_str("...");
    out
}

/// Go: provider.DramaID —— source 不裁剪，sourceID TrimSpace。
fn drama_id(source: &str, source_id: &str) -> String {
    format!("{}:{}", source, go_trim(source_id))
}

fn null_node() -> Node {
    Node {
        kind: Kind::Null,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: String::new(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

/// Go: provider.NativeText —— 从任意解码值提取文本（数字按 Go any 解码
/// 语义视为 float64 后截断为 int）。
fn native_text(value: &Node) -> String {
    match value.kind {
        Kind::String => go_trim(&value.str_val).to_string(),
        Kind::Object => {
            for key in ["url", "src", "cover", "image", "pic"] {
                if let Some((_, v)) = value.obj.iter().find(|(k, _)| k == key) {
                    let text = native_text(v);
                    if !text.is_empty() {
                        return text;
                    }
                }
            }
            String::new()
        }
        Kind::Array => {
            for entry in &value.arr {
                let text = native_text(entry);
                if !text.is_empty() {
                    return text;
                }
            }
            String::new()
        }
        Kind::Number => go_f64_to_i64(value.num).to_string(),
        _ => String::new(),
    }
}

fn string_node(s: &str) -> Node {
    Node {
        kind: Kind::String,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: s.to_string(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

fn number_node(f: f64) -> Node {
    Node {
        kind: Kind::Number,
        start: 0,
        end: 0,
        bool_val: false,
        num: f,
        lit: String::new(),
        str_val: String::new(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

// ---------- 正则（Go \d/\s 为 ASCII 类，Rust 侧用 (?-u:) 对齐） ----------

/// Go: dongpiandiRangePattern = `(\d{1,5})\s*[-~至]\s*(\d{1,5})`
fn range_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"((?-u:\d{1,5}))(?-u:\s)*[-~至](?-u:\s)*((?-u:\d{1,5}))").expect("valid regex")
    })
}

/// Go: `第\s*(\d{1,4})\s*[集期]`
fn cal_ep_first() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"第(?-u:\s)*((?-u:\d{1,4}))(?-u:\s)*[集期]").expect("valid regex")
    })
}

/// Go: `(?:全|更新至)\s*(\d{1,4})\s*集`
fn cal_ep_second() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:全|更新至)(?-u:\s)*((?-u:\d{1,4}))(?-u:\s)*集").expect("valid regex")
    })
}

/// Go: finishedEpisodeRemark = `(?:全\s*\d+\s*集|\d+\s*集全|已完结|大结局)`
fn finished_episode_remark() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:全(?-u:\s)*(?-u:\d)+(?-u:\s)*集|(?-u:\d)+(?-u:\s)*集全|已完结|大结局)")
            .expect("valid regex")
    })
}

// ---------- Go json 严格解码辅助（类型不匹配 → Err，null/缺失 → 零值） ----------

fn v_get<'a>(v: &'a Node, key: &str) -> Option<&'a Node> {
    v.obj.iter().find(|(k, _)| k == key).map(|(_, n)| n)
}

fn dec_str(v: &Node, key: &str) -> Result<String, ()> {
    match v_get(v, key) {
        None => Ok(String::new()),
        Some(n) => match n.kind {
            Kind::Null => Ok(String::new()),
            Kind::String => Ok(n.str_val.clone()),
            _ => Err(()),
        },
    }
}

fn dec_bool(v: &Node, key: &str) -> Result<bool, ()> {
    match v_get(v, key) {
        None => Ok(false),
        Some(n) => match n.kind {
            Kind::Null => Ok(false),
            Kind::Bool => Ok(n.bool_val),
            _ => Err(()),
        },
    }
}

/// Go int 字段：JSON 数字字面量必须是整数（小数/指数形式报错，与 Go
/// ParseInt 字面量语义一致），null/缺失置零。
fn dec_int(v: &Node, key: &str) -> Result<i64, ()> {
    match v_get(v, key) {
        None => Ok(0),
        Some(n) => match n.kind {
            Kind::Null => Ok(0),
            Kind::Number => {
                let lit = if n.lit.is_empty() {
                    format!("{}", n.num)
                } else {
                    n.lit.clone()
                };
                if lit.is_empty() || lit.contains('.') || lit.contains('e') || lit.contains('E') {
                    return Err(());
                }
                lit.parse::<i64>().map_err(|_| ())
            }
            _ => Err(()),
        },
    }
}

/// Go float64 字段：任意 JSON 数字（null/缺失置零），其余类型报错。
fn dec_f64(v: &Node, key: &str) -> Result<f64, ()> {
    match v_get(v, key) {
        None => Ok(0.0),
        Some(n) => match n.kind {
            Kind::Null => Ok(0.0),
            Kind::Number => Ok(n.num),
            _ => Err(()),
        },
    }
}

/// Go []string 字段：null/缺失 → None（nil），数组元素必须全为字符串。
fn dec_str_vec(v: &Node, key: &str) -> Result<Option<Vec<String>>, ()> {
    match v_get(v, key) {
        None => Ok(None),
        Some(n) => match n.kind {
            Kind::Null => Ok(None),
            Kind::Array => {
                let mut out = Vec::with_capacity(n.arr.len());
                for it in &n.arr {
                    // Go 解码 []string 时跳过 null 元素（不追加、不报错）。
                    if it.kind == Kind::Null {
                        continue;
                    }
                    if it.kind != Kind::String {
                        return Err(());
                    }
                    out.push(it.str_val.clone());
                }
                Ok(Some(out))
            }
            _ => Err(()),
        },
    }
}

/// Go any 字段：原样保留（数字在 Go 侧解码为 float64，Node::Number 一致）。
fn dec_any(v: &Node, key: &str) -> Option<Node> {
    v_get(v, key).cloned()
}

// ---------- 线路影子结构（official 显式序列化） ----------

#[derive(Default, Clone)]
struct GoLine {
    id: String,
    provider_id: String,
    provider_name: String,
    play_from: String,
    label: String,
    url: String,
    url_kind: String,
    token_scenario: String,
    resolved: bool,
    resolve_mode: String,
    resolve_required: bool,
    default_priority: bool,
    selected: bool,
    preference_weight: i64,
    official: bool,
}

fn decode_line(v: &Node) -> Result<GoLine, ()> {
    // Go json.Unmarshal 对 null 是无操作：结构体保持零值且不报错。
    if v.kind == Kind::Null {
        return Ok(GoLine::default());
    }
    if v.kind != Kind::Object {
        return Err(());
    }
    Ok(GoLine {
        id: dec_str(v, "id")?,
        provider_id: dec_str(v, "provider_id")?,
        provider_name: dec_str(v, "provider_name")?,
        play_from: dec_str(v, "play_from")?,
        label: dec_str(v, "label")?,
        url: dec_str(v, "url")?,
        url_kind: dec_str(v, "url_kind")?,
        token_scenario: dec_str(v, "token_scenario")?,
        resolved: dec_bool(v, "resolved")?,
        resolve_mode: dec_str(v, "resolve_mode")?,
        resolve_required: dec_bool(v, "resolve_required")?,
        default_priority: dec_bool(v, "default_priority")?,
        selected: dec_bool(v, "selected")?,
        preference_weight: dec_int(v, "preference_weight")?,
        official: dec_bool(v, "official")?,
    })
}

fn decode_lines(v: &Node) -> Result<Vec<GoLine>, ()> {
    match v.kind {
        Kind::Null => Ok(Vec::new()),
        Kind::Array => v.arr.iter().map(decode_line).collect(),
        _ => Err(()),
    }
}

/// 影子结构序列化：字段序与 portDongpiandiLine 一致，official 显式输出。
fn marshal_line(l: &GoLine) -> String {
    let parts = [
        ("id", go_quote(&l.id)),
        ("provider_id", go_quote(&l.provider_id)),
        ("provider_name", go_quote(&l.provider_name)),
        ("play_from", go_quote(&l.play_from)),
        ("label", go_quote(&l.label)),
        ("url", go_quote(&l.url)),
        ("url_kind", go_quote(&l.url_kind)),
        ("token_scenario", go_quote(&l.token_scenario)),
        ("resolved", l.resolved.to_string()),
        ("resolve_mode", go_quote(&l.resolve_mode)),
        ("resolve_required", l.resolve_required.to_string()),
        ("default_priority", l.default_priority.to_string()),
        ("selected", l.selected.to_string()),
        ("preference_weight", l.preference_weight.to_string()),
        ("official", l.official.to_string()),
    ];
    let body: Vec<String> = parts.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
    format!("{{{}}}", body.join(","))
}

fn marshal_lines(lines: &[GoLine]) -> String {
    let items: Vec<String> = lines.iter().map(marshal_line).collect();
    format!("[{}]", items.join(","))
}

// ---------- dongpiandi 纯函数移植 ----------

/// Go: dongpiandiKeepOfficialOnly —— officialOnly 为运行时原子状态注入值。
fn dongpiandi_keep_official_only(mut lines: Vec<GoLine>, official_only: bool) -> Vec<GoLine> {
    if !official_only || lines.is_empty() {
        return lines;
    }
    lines.retain(|l| l.official);
    lines
}

/// Go: dongpiandiLineScore —— 官方线恒压过任何三方线。
fn dongpiandi_line_score(l: &GoLine) -> i64 {
    let mut score = l.preference_weight;
    if l.resolved {
        score += 10000;
    }
    if l.official {
        score += 30000;
    }
    if l.selected {
        score += 5000;
    }
    if l.default_priority {
        score += 2000;
    }
    if l.url_kind == "m3u8" || l.url_kind == "mp4" {
        score += 1000;
    }
    score
}

/// Go: dongpiandiPickM3U8 —— 权重最高（并列取先）的已解析直链。
fn dongpiandi_pick_m3u8(lines: &[GoLine]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut best = &lines[0];
    let mut best_score = dongpiandi_line_score(best);
    for l in &lines[1..] {
        let s = dongpiandi_line_score(l);
        if s > best_score {
            best = l;
            best_score = s;
        }
    }
    if !best.resolved || best.url.is_empty() {
        return String::new();
    }
    let lower = best.url.to_lowercase();
    if !lower.ends_with(".m3u8") && !lower.ends_with(".mp4") && !best.url.starts_with("http") {
        return String::new();
    }
    best.url.clone()
}

/// Go: dongpiandiDirectMediaLine —— 直链判定（resolve:// 票据与 page 排除）。
fn dongpiandi_direct_media_line(l: &GoLine) -> bool {
    if l.url.is_empty() || l.url.starts_with("resolve://") {
        return false;
    }
    if l.url_kind == "m3u8" || l.url_kind == "mp4" {
        return true;
    }
    if l.url_kind == "page" {
        return false;
    }
    let lower = l.url.to_lowercase();
    if lower.contains(".m3u8") || lower.contains(".mp4") {
        return true;
    }
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Go: dongpiandiLineQuality —— 从标签解析清晰度（字节级扫描，144~4320）。
fn dongpiandi_line_quality(label: &str) -> i64 {
    let bytes = label.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] != b'p' && bytes[i] != b'P' {
            continue;
        }
        let mut j = i as i64 - 1;
        while j >= 0 && bytes[j as usize].is_ascii_digit() {
            j -= 1;
        }
        let digits = &bytes[(j + 1) as usize..i];
        if digits.len() < 3 || digits.len() > 4 {
            continue;
        }
        if let Ok(text) = std::str::from_utf8(digits)
            && let Ok(value) = text.parse::<i64>()
            && (144..=4320).contains(&value)
        {
            return value;
        }
    }
    0
}

/// Go: dongpiandiSpeedKey —— ID + "|" + 去查询串地址。
fn dongpiandi_speed_key(l: &GoLine) -> String {
    let mut address = l.url.as_str();
    if let Some(idx) = address.find('?') {
        address = &address[..idx];
    }
    format!("{}|{}", l.id, address)
}

/// Go: dongpiandiLineMedia —— 线路转 providerMedia（标签三级回退）。
/// 序列化为 Go providerMedia 字段序（无 json tag，键为字段名；
/// credentials 未导出跳过，Duration 零值 0，nil 切片 null）。
fn dongpiandi_line_media(l: &GoLine) -> String {
    let mut label = go_trim(&l.label).to_string();
    if label.is_empty() {
        label = go_trim(&l.provider_name).to_string();
    }
    if label.is_empty() {
        label = go_trim(&l.play_from).to_string();
    }
    let quality = dongpiandi_line_quality(&label);
    format!(
        "{{\"URL\":{},\"Label\":{},\"Referer\":\"\",\"Duration\":0,\"Playlist\":\"\",\"HLSKey\":null,\"CENCKey\":null,\"Quality\":{},\"Variants\":null,\"Official\":{}}}",
        go_quote(&l.url),
        go_quote(&label),
        quality,
        l.official
    )
}

/// Go: dongpiandiCalendarEpisode —— 只认「第N集/期」与「全/更新至N集」。
fn dongpiandi_calendar_episode(label: &str) -> i64 {
    for re in [cal_ep_first(), cal_ep_second()] {
        if let Some(m) = re.captures(label)
            && let Some(g) = m.get(1)
            && let Ok(n) = g.as_str().parse::<i64>()
            && n > 0
        {
            return n;
        }
    }
    0
}

/// Go: dongpiandiCardEpisodes —— 卡片集数校正（彩蛋撑大 vs 批次打包）。
fn dongpiandi_card_episodes(kind: &str, group_episodes: i64, remark: &str) -> i64 {
    let label = dongpiandi_calendar_episode(remark);
    if label <= 0 {
        return group_episodes;
    }
    if group_episodes <= 0 || label > group_episodes {
        return label;
    }
    if label == group_episodes {
        return group_episodes;
    }
    if go_equal_fold(go_trim(kind), "short_drama") && group_episodes >= label * 2 {
        return group_episodes;
    }
    label
}

/// Go: dongpiandiScore —— float64 一位小数（0<n<=10），字符串原样。
fn dongpiandi_score(v: Option<&Node>) -> String {
    let Some(v) = v else {
        return String::new();
    };
    match v.kind {
        Kind::Number => {
            let n = v.num;
            if n > 0.0 && n <= 10.0 {
                return format_f1(n);
            }
        }
        Kind::String if !v.str_val.is_empty() => {
            return v.str_val.clone();
        }
        _ => {}
    }
    String::new()
}

/// Go: dongpiandiHeat —— 数字/字符串格式化为「X万/亿热度」。
fn dongpiandi_heat(v: Option<&Node>) -> String {
    let Some(v) = v else {
        return String::new();
    };
    let n = match v.kind {
        Kind::Number => v.num,
        Kind::String => match go_parse_f64(go_trim(&v.str_val)) {
            Ok(n) => n,
            Err(_) => return String::new(),
        },
        _ => return String::new(),
    };
    if n <= 0.0 {
        return String::new();
    }
    if n >= 1e8 {
        return format!("{}亿热度", format_f1(n / 1e8));
    }
    if n >= 1e4 {
        return format!("{}万热度", format_f1(n / 1e4));
    }
    format!("{}热度", go_f64_to_i64(n))
}

/// Go: dongpiandiEpisodeNumber —— float64 截断（0<n<1e7），字符串 Atoi。
fn dongpiandi_episode_number(v: Option<&Node>, fallback: i64) -> i64 {
    let Some(v) = v else {
        return fallback;
    };
    match v.kind {
        Kind::Number => {
            let n = v.num;
            if n > 0.0 && n < 1e7 {
                return go_f64_to_i64(n);
            }
        }
        Kind::String => {
            if let Ok(i) = go_trim(&v.str_val).parse::<i64>()
                && i > 0
            {
                return i;
            }
        }
        _ => {}
    }
    fallback
}

#[derive(Default, Clone)]
struct GoEpisode {
    key: String,
    title: String,
    episode_track: Option<Node>,
}

fn decode_episode(v: &Node) -> Result<GoEpisode, ()> {
    if v.kind != Kind::Object {
        return Err(());
    }
    Ok(GoEpisode {
        key: dec_str(v, "key")?,
        title: dec_str(v, "title")?,
        episode_track: dec_any(v, "episode_track"),
    })
}

fn decode_episodes(v: &Node) -> Result<Vec<GoEpisode>, ()> {
    match v.kind {
        Kind::Null => Ok(Vec::new()),
        Kind::Array => v.arr.iter().map(decode_episode).collect(),
        _ => Err(()),
    }
}

/// Go: dongpiandiEpisodeIsExtra —— episode_track 优先，key/title 形态兜底。
fn dongpiandi_episode_is_extra(ep: &GoEpisode) -> bool {
    let track = go_trim(&native_text(
        ep.episode_track.as_ref().unwrap_or(&null_node()),
    ))
    .to_lowercase();
    match track.as_str() {
        "main" => return false,
        "extras" => return true,
        _ => {}
    }
    let key = go_trim(&ep.key).to_lowercase();
    key.starts_with("special-") || key.starts_with("part-") || ep.title.contains("彩蛋")
}

/// Go: dongpiandiExtraEpisodeCount —— 非正片条数。
fn dongpiandi_extra_episode_count(episodes: &[GoEpisode]) -> i64 {
    episodes
        .iter()
        .filter(|e| dongpiandi_episode_is_extra(e))
        .count() as i64
}

/// Go: dongpiandiTrimExtras —— 扣彩蛋但不低于正片条数、不高于原 total。
fn dongpiandi_trim_extras(total: i64, episodes: &[GoEpisode]) -> i64 {
    let extra = dongpiandi_extra_episode_count(episodes);
    if extra <= 0 || (episodes.len() as i64) < total || total <= extra {
        return total;
    }
    let mut trimmed = total - extra;
    let main = episodes.len() as i64 - extra;
    if trimmed < main {
        trimmed = main;
    }
    if trimmed > total {
        trimmed = total;
    }
    trimmed
}

/// Go: dongpiandiDisplayEpisodes —— 批次型用全集，连载中用已更新数。
fn dongpiandi_display_episodes(batch: i64, total: i64, ep_count: i64, status: &str) -> i64 {
    if batch > 0 {
        return total;
    }
    if status == "ongoing" && ep_count > 0 {
        return ep_count;
    }
    total
}

/// Go: ui_tasks.go releaseStatusFromRemark —— 进度文案推导连载状态。
fn release_status_from_remark(remark: &str) -> String {
    if remark.contains("未完结") || remark.contains("更新至") || remark.contains("连载") {
        return "ongoing".to_string();
    }
    if finished_episode_remark().is_match(remark) || remark.contains("完结") {
        return "finished".to_string();
    }
    "unknown".to_string()
}

/// Go: dongpiandiReleaseStatus —— update_status / is_completed 优先，文案兜底。
fn dongpiandi_release_status(status: &str, completed: bool, progress: &str) -> String {
    match go_trim(status).to_lowercase().as_str() {
        "completed" | "finished" | "over" | "ended" => return "finished".to_string(),
        "ongoing" | "serializing" | "updating" | "airing" => return "ongoing".to_string(),
        _ => {}
    }
    if completed {
        return "finished".to_string();
    }
    let s = release_status_from_remark(progress);
    if s == "ongoing" || s == "finished" {
        return s;
    }
    "unknown".to_string()
}

/// Go: dongpiandiKindLabel —— 站点 kind 转展示分类。
fn dongpiandi_kind_label(kind: &str) -> String {
    match kind {
        "short_drama" => "短剧",
        "series" => "电视剧",
        "movie" => "电影",
        "anime" => "动画",
        "variety" => "综艺",
        _ => "影视",
    }
    .to_string()
}

/// Go: dongpiandiContentKind —— 站点 kind 归一为 Dart contentKind。
fn dongpiandi_content_kind(kind: &str) -> String {
    match go_trim(kind).to_lowercase().as_str() {
        "short_drama" => "short",
        "series" | "movie" | "anime" | "variety" => "long",
        _ => "",
    }
    .to_string()
}

/// Go: dongpiandiBatchTotal —— 批次覆盖的最大集号（纯单集返回 0）。
fn dongpiandi_batch_total(episodes: &[GoEpisode]) -> i64 {
    let mut max_number = 0i64;
    for ep in episodes {
        for text in [&ep.key, &ep.title] {
            let Some(m) = range_pattern().captures(text) else {
                continue;
            };
            let (Some(g1), Some(g2)) = (m.get(1), m.get(2)) else {
                continue;
            };
            let (Ok(start), Ok(end)) = (g1.as_str().parse::<i64>(), g2.as_str().parse::<i64>())
            else {
                continue;
            };
            if end < start || end > 10000 {
                continue;
            }
            if end > max_number {
                max_number = end;
            }
        }
    }
    max_number
}

// ---------- 卡片 / 周表条目 → Drama ----------

#[derive(Default, Clone)]
struct GoPlaybackGroup {
    episode_count: i64,
}

#[derive(Default, Clone)]
#[allow(dead_code)] // 字段仅为对齐 Go 结构体的严格解码类型检查，逻辑本身不读
struct GoCard {
    id: String,
    title: String,
    normalized_title: String,
    content_kind: String,
    year: i64,
    area: String,
    language: String,
    genres: Option<Vec<String>>,
    actors: Option<Vec<String>>,
    directors: Option<Vec<String>>,
    poster_url: String,
    score: Option<Node>,
    remarks: String,
    playback_entry: Option<Node>,
    playback_count: i64,
    playback_groups: Vec<GoPlaybackGroup>,
    heat_value: Option<Node>,
}

fn decode_card(v: &Node) -> Result<GoCard, ()> {
    // Go json.Unmarshal 对 null 是无操作：卡片保持零值且不报错。
    if v.kind == Kind::Null {
        return Ok(GoCard::default());
    }
    if v.kind != Kind::Object {
        return Err(());
    }
    let mut card = GoCard {
        id: dec_str(v, "id")?,
        title: dec_str(v, "title")?,
        normalized_title: dec_str(v, "normalized_title")?,
        content_kind: dec_str(v, "content_kind")?,
        year: dec_int(v, "year")?,
        area: dec_str(v, "area")?,
        language: dec_str(v, "language")?,
        genres: dec_str_vec(v, "genres")?,
        actors: dec_str_vec(v, "actors")?,
        directors: dec_str_vec(v, "directors")?,
        poster_url: dec_str(v, "poster_url")?,
        score: dec_any(v, "score"),
        remarks: dec_str(v, "remarks")?,
        playback_entry: dec_any(v, "playback_entry"),
        playback_count: dec_int(v, "playback_count")?,
        playback_groups: Vec::new(),
        heat_value: dec_any(v, "heat_value"),
    };
    match v_get(v, "playback_groups") {
        None => {}
        Some(n) if n.kind == Kind::Null => {}
        Some(n) if n.kind == Kind::Array => {
            for g in &n.arr {
                if g.kind != Kind::Object {
                    return Err(());
                }
                card.playback_groups.push(GoPlaybackGroup {
                    episode_count: dec_int(g, "episode_count")?,
                });
            }
        }
        Some(_) => return Err(()),
    }
    Ok(card)
}

/// Go: dongpiandiDramaFromCard —— 目录卡片归一化为 Drama。
fn dongpiandi_drama_from_card(card: &GoCard) -> Drama {
    let mut tags: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    fn add_tag(s: &str, tags: &mut Vec<String>, seen: &mut Vec<String>) {
        let s = go_trim(s);
        if s.is_empty() || seen.iter().any(|x| x == s) || s.chars().count() > 48 {
            return;
        }
        seen.push(s.to_string());
        tags.push(s.to_string());
    }
    if let Some(genres) = &card.genres {
        for g in genres {
            add_tag(g, &mut tags, &mut seen);
        }
    }
    if !card.area.is_empty() {
        add_tag(&card.area, &mut tags, &mut seen);
    }
    if card.year > 0 {
        add_tag(&format!("{}年", card.year), &mut tags, &mut seen);
    }
    if !card.remarks.is_empty() {
        add_tag(&card.remarks, &mut tags, &mut seen);
    }
    let score = dongpiandi_score(card.score.as_ref());
    if !score.is_empty() {
        add_tag(&format!("评分 {score}"), &mut tags, &mut seen);
    }

    // 集数取 playback_groups[].episode_count 最大值；无播放组回落 0。
    let mut group_episodes = 0i64;
    for group in &card.playback_groups {
        if group.episode_count > group_episodes {
            group_episodes = group.episode_count;
        }
    }
    let ep_count = dongpiandi_card_episodes(&card.content_kind, group_episodes, &card.remarks);
    let heat = dongpiandi_heat(card.heat_value.as_ref());
    if tags.is_empty() {
        add_tag("短剧", &mut tags, &mut seen);
    }

    let title = truncate_str(&card.title, 256);
    let poster = string_node(&card.poster_url);
    let cover = Some(poster.clone());
    let count = Some(number_node(ep_count as f64));
    Drama {
        vip: None,
        id: drama_id("dongpiandi", &card.id),
        source: "dongpiandi".to_string(),
        source_id: card.id.clone(),
        title: title.clone(),
        name: title,
        desc: String::new(),
        intro: String::new(),
        cover: cover.clone(),
        cover_url: cover.clone(),
        cover_url_snake: None,
        image: cover.clone(),
        image_url: None,
        image_url_snake: None,
        img: None,
        pic: cover.clone(),
        picture: None,
        poster: Some(poster),
        thumb: None,
        thumbnail: None,
        total_episode: count.clone(),
        total_episode_snake: None,
        chapter_count: None,
        chapter_count_snake: None,
        episode_count: count,
        episode_count_snake: None,
        total: None,
        episodes: None,
        duration: None,
        channel_name: "真果·鉴".to_string(),
        category: dongpiandi_kind_label(&card.content_kind),
        category_name: String::new(),
        category_name_snake: String::new(),
        type_name: String::new(),
        type_name_snake: String::new(),
        sort_name: String::new(),
        sort_name_snake: String::new(),
        remark: card.remarks.clone(),
        score,
        views: String::new(),
        heat,
        online_date: String::new(),
        area: String::new(),
        year: String::new(),
        tags: Some(tags),
        actors: card.actors.clone(),
        release_status: dongpiandi_release_status("", false, &card.remarks),
        content_kind: dongpiandi_content_kind(&card.content_kind),
        sort_metadata: None,
    }
}

#[derive(Default, Clone)]
struct GoCalendarItem {
    id: String,
    variant_id: String,
    title: String,
    poster_url: String,
    latest_episode_label: String,
    season_label: String,
    content_kind: String,
    heat_score: Option<Node>,
    forecast_label: String,
}

fn decode_calendar_item(v: &Node) -> Result<GoCalendarItem, ()> {
    // Go json.Unmarshal 对 null 是无操作：条目保持零值且不报错。
    if v.kind == Kind::Null {
        return Ok(GoCalendarItem::default());
    }
    if v.kind != Kind::Object {
        return Err(());
    }
    let mut item = GoCalendarItem {
        id: dec_str(v, "id")?,
        variant_id: dec_str(v, "variant_id")?,
        title: dec_str(v, "title")?,
        poster_url: dec_str(v, "poster_url")?,
        latest_episode_label: dec_str(v, "latest_episode_label")?,
        season_label: dec_str(v, "season_label")?,
        content_kind: dec_str(v, "content_kind")?,
        heat_score: dec_any(v, "heat_score"),
        forecast_label: String::new(),
    };
    // forecast 为嵌套结构体：null/缺失置零，类型不匹配报错。
    match v_get(v, "forecast") {
        None => {}
        Some(f) if f.kind == Kind::Null => {}
        Some(f) if f.kind == Kind::Object => {
            item.forecast_label = dec_str(f, "label")?;
        }
        Some(_) => return Err(()),
    }
    Ok(item)
}

/// Go: dongpiandiDramaFromCalendarItem —— 周表条目转剧目。
fn dongpiandi_drama_from_calendar_item(item: &GoCalendarItem, kind_label: &str) -> Drama {
    let kind_label = if kind_label.is_empty() {
        dongpiandi_kind_label(&item.content_kind)
    } else {
        kind_label.to_string()
    };
    let progress = go_trim(&item.latest_episode_label).to_string();

    let mut tags: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    fn add_tag(s: &str, tags: &mut Vec<String>, seen: &mut Vec<String>) {
        let value = go_trim(s);
        if value.is_empty() || seen.iter().any(|x| x == value) || value.chars().count() > 48 {
            return;
        }
        seen.push(value.to_string());
        tags.push(value.to_string());
    }
    add_tag(&kind_label, &mut tags, &mut seen);
    add_tag(&item.season_label, &mut tags, &mut seen);
    if !item.forecast_label.is_empty() {
        add_tag(&item.forecast_label, &mut tags, &mut seen);
    }
    add_tag(&progress, &mut tags, &mut seen);

    let mut id = go_trim(&item.id).to_string();
    if id.is_empty() {
        id = go_trim(&item.variant_id).to_string();
    }
    let title = truncate_str(go_trim(&item.title), 256);
    let poster = go_trim(&item.poster_url).to_string();

    let mut drama = Drama {
        vip: None,
        id: drama_id("dongpiandi", &id),
        source: "dongpiandi".to_string(),
        source_id: id,
        title: title.clone(),
        name: title,
        desc: String::new(),
        intro: String::new(),
        cover: Some(string_node(&poster)),
        cover_url: Some(string_node(&poster)),
        cover_url_snake: None,
        image: Some(string_node(&poster)),
        image_url: None,
        image_url_snake: None,
        img: None,
        pic: Some(string_node(&poster)),
        picture: None,
        poster: Some(string_node(&poster)),
        thumb: None,
        thumbnail: None,
        total_episode: None,
        total_episode_snake: None,
        chapter_count: None,
        chapter_count_snake: None,
        episode_count: None,
        episode_count_snake: None,
        total: None,
        episodes: None,
        duration: None,
        channel_name: "真果·鉴".to_string(),
        category: kind_label.clone(),
        category_name: kind_label,
        category_name_snake: String::new(),
        type_name: String::new(),
        type_name_snake: String::new(),
        sort_name: String::new(),
        sort_name_snake: String::new(),
        remark: progress.clone(),
        score: String::new(),
        views: String::new(),
        heat: dongpiandi_heat(item.heat_score.as_ref()),
        online_date: String::new(),
        area: String::new(),
        year: String::new(),
        tags: Some(tags),
        actors: None,
        release_status: dongpiandi_release_status("", false, &progress),
        content_kind: String::new(),
        sort_metadata: None,
    };
    // 集数写 json.Number（marshal 输出数字字面量）。
    let episodes = dongpiandi_calendar_episode(&progress);
    if episodes > 0 {
        let node = Some(number_node(episodes as f64));
        drama.episode_count = node.clone();
        drama.total_episode = node;
    }
    drama
}

// ---------- 周表 ----------

#[derive(Default, Clone)]
struct GoCalendarGroup {
    preview: Vec<GoCalendarItem>,
}

#[derive(Default, Clone)]
struct GoCalendarResp {
    categories: Vec<(String, String)>,
    days: Vec<(String, HashMap<String, GoCalendarGroup>)>,
}

fn decode_calendar_resp(v: &Node) -> Result<GoCalendarResp, ()> {
    if v.kind != Kind::Object {
        return Err(());
    }
    let mut resp = GoCalendarResp::default();
    match v_get(v, "categories") {
        None => {}
        Some(n) if n.kind == Kind::Null => {}
        Some(n) if n.kind == Kind::Array => {
            for c in &n.arr {
                if c.kind != Kind::Object {
                    return Err(());
                }
                resp.categories
                    .push((dec_str(c, "key")?, dec_str(c, "label")?));
            }
        }
        Some(_) => return Err(()),
    }
    match v_get(v, "days") {
        None => {}
        Some(n) if n.kind == Kind::Null => {}
        Some(n) if n.kind == Kind::Array => {
            for d in &n.arr {
                if d.kind != Kind::Object {
                    return Err(());
                }
                let date = dec_str(d, "date")?;
                let mut groups = HashMap::new();
                match v_get(d, "groups") {
                    None => {}
                    Some(g) if g.kind == Kind::Null => {}
                    Some(g) if g.kind == Kind::Object => {
                        for (key, gv) in &g.obj {
                            if gv.kind != Kind::Object {
                                return Err(());
                            }
                            let mut group = GoCalendarGroup::default();
                            match v_get(gv, "preview") {
                                None => {}
                                Some(p) if p.kind == Kind::Null => {}
                                Some(p) if p.kind == Kind::Array => {
                                    for it in &p.arr {
                                        group.preview.push(decode_calendar_item(it)?);
                                    }
                                }
                                Some(_) => return Err(()),
                            }
                            groups.insert(key.clone(), group);
                        }
                    }
                    Some(_) => return Err(()),
                }
                resp.days.push((date, groups));
            }
        }
        Some(_) => return Err(()),
    }
    Ok(resp)
}

/// Go: dongpiandiWeekdayLabel —— 日期转星期标签（解析失败返回空）。
fn dongpiandi_weekday_label(date: &str) -> String {
    let Ok((y, m, d)) = parse_go_date(go_trim(date)) else {
        return String::new();
    };
    // 1970-01-01 为周四；Go Weekday 以周日=0 计（0001-01-01 距 epoch
    // 719162 天且为周一，故 (days+719163) mod 7 即周日=0 的星期数）。
    let days = days_from_civil(y, m, d);
    match (days + 719163).rem_euclid(7) {
        1 => "周一",
        2 => "周二",
        3 => "周三",
        4 => "周四",
        5 => "周五",
        6 => "周六",
        _ => "周日",
    }
    .to_string()
}

/// Go: dongpiandiCalendarDays —— 周表归一（组按站点分类序，条目去重，
/// 日期升序）。序列化为 Go dongpiandiCalendarDay 字段序（无 json tag）。
fn dongpiandi_calendar_days(resp: &GoCalendarResp) -> String {
    let mut kind_labels: HashMap<String, String> = HashMap::new();
    let mut kind_order: HashMap<String, usize> = HashMap::new();
    for (index, category) in resp.categories.iter().enumerate() {
        if category.0.is_empty() {
            continue;
        }
        kind_labels.insert(category.0.clone(), category.1.clone());
        kind_order.insert(category.0.clone(), index);
    }

    let mut days: Vec<(String, String, Vec<Drama>)> = Vec::new();
    for (date_raw, groups) in &resp.days {
        let date = go_trim(date_raw);
        if date.is_empty() {
            continue;
        }
        // map 遍历顺序不稳定：按站点 categories 顺序排，未知分类排最后。
        let mut group_keys: Vec<&String> = groups.keys().collect();
        group_keys.sort_by(|a, b| {
            let left = kind_order.get(*a);
            let right = kind_order.get(*b);
            match (left, right) {
                (Some(l), Some(r)) => {
                    if l != r {
                        l.cmp(r)
                    } else {
                        a.cmp(b)
                    }
                }
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.cmp(b),
            }
        });

        let mut items: Vec<Drama> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for key in group_keys {
            let group = groups.get(key.as_str()).expect("key from map");
            for item in &group.preview {
                let mut id = go_trim(&item.id).to_string();
                if id.is_empty() {
                    id = go_trim(&item.variant_id).to_string();
                }
                if id.is_empty() || go_trim(&item.title).is_empty() || seen.contains(&id) {
                    continue;
                }
                seen.push(id);
                let kind_label = kind_labels.get(key.as_str()).cloned().unwrap_or_default();
                items.push(dongpiandi_drama_from_calendar_item(item, &kind_label));
            }
        }
        if items.is_empty() {
            continue;
        }
        let label = dongpiandi_weekday_label(date);
        days.push((date.to_string(), label, items));
    }
    // Go sort.SliceStable：按日期字符串升序，稳定排序。
    days.sort_by(|a, b| a.0.cmp(&b.0));

    let rendered: Vec<String> = days
        .iter()
        .map(|(date, label, items)| {
            let list: Vec<String> = items.iter().map(marshal_drama).collect();
            format!(
                "{{\"Date\":{},\"Label\":{},\"Items\":[{}]}}",
                go_quote(date),
                go_quote(label),
                list.join(",")
            )
        })
        .collect();
    format!("[{}]", rendered.join(","))
}

// ---------- 导出包装 ----------

fn parse_node(s: &str) -> Option<Node> {
    parse(s.as_bytes()).ok()
}

/// Port of `PortDongpiandiKeepOfficialOnly` (`core/portapi_dongpiandi.go:109`).
pub fn port_dongpiandi_keep_official_only(
    lines_json: String,
    official_only: bool,
) -> Result<String, String> {
    let Some(node) = parse_node(&lines_json) else {
        return Ok("[]".to_string());
    };
    match decode_lines(&node) {
        Ok(lines) => Ok(marshal_lines(&dongpiandi_keep_official_only(
            lines,
            official_only,
        ))),
        Err(()) => Ok("[]".to_string()),
    }
}

/// Port of `PortDongpiandiDramaFromCard` (`core/portapi_dongpiandi.go:119`).
pub fn port_dongpiandi_drama_from_card(card_json: String) -> Result<String, String> {
    let Some(node) = parse_node(&card_json) else {
        return Ok("{}".to_string());
    };
    match decode_card(&node) {
        Ok(card) => Ok(marshal_drama(&dongpiandi_drama_from_card(&card))),
        Err(()) => Ok("{}".to_string()),
    }
}

/// Port of `PortDongpiandiCardEpisodes` (`core/portapi_dongpiandi.go:132`).
pub fn port_dongpiandi_card_episodes(
    kind: String,
    group_episodes: i64,
    remark: String,
) -> Result<i64, String> {
    Ok(dongpiandi_card_episodes(&kind, group_episodes, &remark))
}

/// Port of `PortDongpiandiScore` (`core/portapi_dongpiandi.go:137`).
pub fn port_dongpiandi_score(value_json: String) -> Result<String, String> {
    let Some(node) = parse_node(&value_json) else {
        return Ok(String::new());
    };
    Ok(dongpiandi_score(Some(&node)))
}

/// Port of `PortDongpiandiHeat` (`core/portapi_dongpiandi.go:146`).
pub fn port_dongpiandi_heat(value_json: String) -> Result<String, String> {
    let Some(node) = parse_node(&value_json) else {
        return Ok(String::new());
    };
    Ok(dongpiandi_heat(Some(&node)))
}

/// Port of `PortDongpiandiKindLabel` (`core/portapi_dongpiandi.go:155`).
pub fn port_dongpiandi_kind_label(kind: String) -> Result<String, String> {
    Ok(dongpiandi_kind_label(&kind))
}

/// Port of `PortDongpiandiContentKind` (`core/portapi_dongpiandi.go:158`).
pub fn port_dongpiandi_content_kind(kind: String) -> Result<String, String> {
    Ok(dongpiandi_content_kind(&kind))
}

/// Port of `PortDongpiandiEpisodeIsExtra` (`core/portapi_dongpiandi.go:161`).
pub fn port_dongpiandi_episode_is_extra(ep_json: String) -> Result<bool, String> {
    let Some(node) = parse_node(&ep_json) else {
        return Ok(false);
    };
    match decode_episode(&node) {
        Ok(ep) => Ok(dongpiandi_episode_is_extra(&ep)),
        Err(()) => Ok(false),
    }
}

/// Port of `PortDongpiandiExtraEpisodeCount` (`core/portapi_dongpiandi.go:186`).
pub fn port_dongpiandi_extra_episode_count(episodes_json: String) -> Result<i64, String> {
    let Some(node) = parse_node(&episodes_json) else {
        return Ok(0);
    };
    match decode_episodes(&node) {
        Ok(episodes) => Ok(dongpiandi_extra_episode_count(&episodes)),
        Err(()) => Ok(0),
    }
}

/// Port of `PortDongpiandiTrimExtras` (`core/portapi_dongpiandi.go:200`).
pub fn port_dongpiandi_trim_extras(total: i64, episodes_json: String) -> Result<i64, String> {
    let Some(node) = parse_node(&episodes_json) else {
        return Ok(total);
    };
    match decode_episodes(&node) {
        Ok(episodes) => Ok(dongpiandi_trim_extras(total, &episodes)),
        Err(()) => Ok(total),
    }
}

/// Port of `PortDongpiandiDisplayEpisodes` (`core/portapi_dongpiandi.go:222`).
pub fn port_dongpiandi_display_episodes(
    batch: i64,
    total: i64,
    ep_count: i64,
    status: String,
) -> Result<i64, String> {
    Ok(dongpiandi_display_episodes(batch, total, ep_count, &status))
}

/// Port of `PortDongpiandiReleaseStatus` (`core/portapi_dongpiandi.go:229`).
pub fn port_dongpiandi_release_status(
    status: String,
    completed: bool,
    progress: String,
) -> Result<String, String> {
    Ok(dongpiandi_release_status(&status, completed, &progress))
}

/// Port of `PortDongpiandiPickM3U8` (`core/portapi_dongpiandi.go:242`).
pub fn port_dongpiandi_pick_m3_u8(lines_json: String) -> Result<String, String> {
    let Some(node) = parse_node(&lines_json) else {
        return Ok(String::new());
    };
    match decode_lines(&node) {
        Ok(lines) => Ok(dongpiandi_pick_m3u8(&lines)),
        Err(()) => Ok(String::new()),
    }
}

/// Port of `PortDongpiandiLineScore` (`core/portapi_dongpiandi.go:262`).
pub fn port_dongpiandi_line_score(line_json: String) -> Result<i64, String> {
    let Some(node) = parse_node(&line_json) else {
        return Ok(0);
    };
    match decode_line(&node) {
        Ok(line) => Ok(dongpiandi_line_score(&line)),
        Err(()) => Ok(0),
    }
}

/// Port of `PortDongpiandiEpisodeNumber` (`core/portapi_dongpiandi.go:284`).
pub fn port_dongpiandi_episode_number(value_json: String, fallback: i64) -> Result<i64, String> {
    let Some(node) = parse_node(&value_json) else {
        return Ok(fallback);
    };
    Ok(dongpiandi_episode_number(Some(&node), fallback))
}

/// Port of `PortDongpiandiBatchTotal` (`core/portapi_dongpiandi.go:305`).
pub fn port_dongpiandi_batch_total(episodes_json: String) -> Result<i64, String> {
    let Some(node) = parse_node(&episodes_json) else {
        return Ok(0);
    };
    match decode_episodes(&node) {
        Ok(episodes) => Ok(dongpiandi_batch_total(&episodes)),
        Err(()) => Ok(0),
    }
}

/// Port of `PortDongpiandiDirectMediaLine` (`core/portapi_dongpiandi.go:331`).
pub fn port_dongpiandi_direct_media_line(line_json: String) -> Result<bool, String> {
    let Some(node) = parse_node(&line_json) else {
        return Ok(false);
    };
    match decode_line(&node) {
        Ok(line) => Ok(dongpiandi_direct_media_line(&line)),
        Err(()) => Ok(false),
    }
}

/// Port of `PortDongpiandiLineMedia` (`core/portapi_dongpiandi.go:350`).
pub fn port_dongpiandi_line_media(line_json: String) -> Result<String, String> {
    let Some(node) = parse_node(&line_json) else {
        return Ok("{}".to_string());
    };
    match decode_line(&node) {
        Ok(line) => Ok(dongpiandi_line_media(&line)),
        Err(()) => Ok("{}".to_string()),
    }
}

/// Port of `PortDongpiandiLineQuality` (`core/portapi_dongpiandi.go:373`).
pub fn port_dongpiandi_line_quality(label: String) -> Result<i64, String> {
    Ok(dongpiandi_line_quality(&label))
}

/// Port of `PortDongpiandiSpeedKey` (`core/portapi_dongpiandi.go:395`).
pub fn port_dongpiandi_speed_key(line_json: String) -> Result<String, String> {
    let Some(node) = parse_node(&line_json) else {
        return Ok("|".to_string());
    };
    match decode_line(&node) {
        Ok(line) => Ok(dongpiandi_speed_key(&line)),
        Err(()) => Ok("|".to_string()),
    }
}

/// Port of `PortDongpiandiSkipPresetValid` (`core/portapi_dongpiandi.go:404`).
pub fn port_dongpiandi_skip_preset_valid(preset_json: String) -> Result<bool, String> {
    let Some(node) = parse_node(&preset_json) else {
        return Ok(false);
    };
    if node.kind != Kind::Object {
        return Ok(false);
    }
    // Go: valid 只要有一段给出正数秒数就值得下发。
    let intro = match dec_f64(&node, "intro_end_seconds") {
        Ok(v) => v,
        Err(()) => return Ok(false),
    };
    let outro = match dec_f64(&node, "outro_from_end_seconds") {
        Ok(v) => v,
        Err(()) => return Ok(false),
    };
    Ok(intro > 0.0 || outro > 0.0)
}

/// Port of `PortDongpiandiCalendarEpisode` (`core/portapi_dongpiandi.go:278`).
pub fn port_dongpiandi_calendar_episode(label: String) -> Result<i64, String> {
    Ok(dongpiandi_calendar_episode(&label))
}

/// Port of `PortDongpiandiWeekdayLabel` (`core/portapi_dongpiandi.go:281`).
pub fn port_dongpiandi_weekday_label(date: String) -> Result<String, String> {
    Ok(dongpiandi_weekday_label(&date))
}

/// Port of `PortDongpiandiDramaFromCalendarItem` (`core/portapi_dongpiandi.go:285`).
pub fn port_dongpiandi_drama_from_calendar_item(
    item_json: String,
    kind_label: String,
) -> Result<String, String> {
    let Some(node) = parse_node(&item_json) else {
        return Ok("{}".to_string());
    };
    match decode_calendar_item(&node) {
        Ok(item) => Ok(marshal_drama(&dongpiandi_drama_from_calendar_item(
            &item,
            &kind_label,
        ))),
        Err(()) => Ok("{}".to_string()),
    }
}

/// Port of `PortDongpiandiCalendarDays` (`core/portapi_dongpiandi.go:299`).
pub fn port_dongpiandi_calendar_days(resp_json: String) -> Result<String, String> {
    let Some(node) = parse_node(&resp_json) else {
        return Ok("[]".to_string());
    };
    match decode_calendar_resp(&node) {
        Ok(resp) => Ok(dongpiandi_calendar_days(&resp)),
        Err(()) => Ok("[]".to_string()),
    }
}
