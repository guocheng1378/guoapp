#![forbid(unsafe_code)]

use portapi_rankings_core_rs::port::port_find_ranking_board;
use serde_json::{Value, json};

/// 生成数据表：别名表 + 注册表（机械提取自 provider/specs.go）。
#[path = "../tables/spec_tables.rs"]
mod spec_tables;

use spec_tables::{ALIAS_TABLE, REGISTRY_TABLE};

/// Go strings.TrimSpace（Unicode 空白）。
fn go_trim(s: &str) -> &str {
    s.trim()
}

// ---------- 源别名表（provider/specs.go sourceEntries，43 条 150 别名） ----------

// ---------- 注册表（provider/specs.go sourceEntries，43 条静态 Spec） ----------

/// Go provider.Canonical：ToLower(TrimSpace) 查别名表，未命中返回
/// TrimSpace 原值（保留大小写，第 50 单元实测语义）。
fn canonical(source: &str) -> String {
    let trimmed = go_trim(source);
    let key = trimmed.to_lowercase();
    match ALIAS_TABLE.iter().find(|(a, _)| *a == key) {
        Some((_, c)) => c.to_string(),
        None => trimmed.to_string(),
    }
}

/// Go provider.KnownSource：规范化后命中注册表（静态表）即已知。
fn known_source(source: &str) -> bool {
    let c = canonical(source);
    REGISTRY_TABLE.iter().any(|id| *id == c)
}

/// Go provider.Available：注册表命中即可用（红果鉴单源变体已删除，
/// 不再有 RequiresAllSources 门控）。canonicalLocked 与 Canonical 同一别名表。
fn provider_available(source: &str) -> bool {
    let c = canonical(source);
    REGISTRY_TABLE.iter().any(|id| *id == c)
}

/// Go provider.SplitDramaID：TrimSpace → Cut(":") → Canonical →
/// sourceID 非空且 KnownSource 才 ok。
fn split_provider_drama_id(id: &str) -> Option<(String, String)> {
    let trimmed = go_trim(id);
    let (before, after, found) = match trimmed.find(':') {
        Some(pos) => (&trimmed[..pos], &trimmed[pos + 1..], true),
        None => (trimmed, "", false),
    };
    let source = canonical(before);
    if !found || go_trim(after).is_empty() || !known_source(&source) {
        return None;
    }
    Some((source, go_trim(after).to_string()))
}

/// Go provider.SourceFromDramaID：SplitDramaID 成功取 source，否则空串。
fn source_from_drama_id(id: &str) -> String {
    split_provider_drama_id(id)
        .map(|(source, _)| source)
        .unwrap_or_default()
}

// ---------- PortNativeSourceAvailable ----------

/// nativeSourceAvailable：豆瓣是榜单专用源（不注册 provider）恒可用；
/// 其余按注册表判断。
fn native_source_available(source: &str) -> bool {
    if source == "douban" {
        return true;
    }
    provider_available(source)
}

// ---------- PortNativeDramaAvailable ----------

/// nativeDramaAvailable：ID 反解成功且源可用且（Source 为空或与反解一致）；
/// 反解失败但显式 Source 可用且非注册表已知源（榜单专用源如豆瓣）按
/// 显式 Source 采信（同 nativeNormalize 语义）。
fn native_drama_available(drama_id: &str, drama_source: &str) -> bool {
    let split = split_provider_drama_id(drama_id);
    let valid = split.is_some();
    let source = split.map(|(s, _)| s).unwrap_or_default();
    if !valid && native_source_available(drama_source) && !known_source(drama_source) {
        return true;
    }
    valid
        && native_source_available(&source)
        && (drama_source.is_empty() || canonical(drama_source) == source)
}

// ---------- PortNativeChapterAvailable ----------

/// nativeChapterAvailable：剧集须可用；分集显式 Source（canonical 后）须与
/// 剧集反解源一致；分集 ID 可反解时其源也须一致。
fn native_chapter_available(
    drama_id: &str,
    drama_source: &str,
    chapter_id: &str,
    chapter_source: &str,
) -> bool {
    if !native_drama_available(drama_id, drama_source) {
        return false;
    }
    let source = split_provider_drama_id(drama_id)
        .map(|(s, _)| s)
        .unwrap_or_default();
    if !chapter_source.is_empty() && canonical(chapter_source) != source {
        return false;
    }
    if let Some((chapter_source_c, _)) = split_provider_drama_id(chapter_id) {
        // Some(...) 即 valid（SplitDramaID 语义）
        if chapter_source_c != source {
            return false;
        }
    }
    true
}

// ---------- PortNativeAuthorizeInput ----------

/// errNativeBuildSource 文案。
const ERR_BUILD_SOURCE: &str = "当前版本不包含此站源";

/// nativeAuthorizeInput：按 action 校验请求的站源/条目在当前构建变体下
/// 可用；不可用返回错误文案，放行返回 "OK"。
fn native_authorize_input(
    action: &str,
    board: &str,
    source: &str,
    drama_id: &str,
    drama_source: &str,
    chapter_id: &str,
    chapter_source: &str,
) -> String {
    match action {
        "recommendations" | "cachedRecommendations" | "suggestions" | "danmaku" => {
            if !native_source_available("hongguo") {
                return ERR_BUILD_SOURCE.to_string();
            }
        }
        "rankings" => {
            // findRankingBoard：按 ID 查静态榜单表；复用第 41 单元移植。
            let board_json = port_find_ranking_board(board.to_string()).unwrap_or_default();
            let board_source = if board_json == "null" {
                None
            } else {
                serde_json::from_str::<Value>(&board_json)
                    .ok()
                    .and_then(|v| v.get("source").and_then(Value::as_str).map(String::from))
            };
            match board_source {
                Some(src) => {
                    if !native_source_available(&src) {
                        return ERR_BUILD_SOURCE.to_string();
                    }
                }
                None => return ERR_BUILD_SOURCE.to_string(),
            }
        }
        // 首页板块取自远端主页：requested source 必须可用。
        "homeFeed" | "homeSection" | "homeCalendar" => {
            if !native_source_available(source) {
                return ERR_BUILD_SOURCE.to_string();
            }
        }
        "catalog" | "cached" | "categories" | "sourceStatus" | "sourceJob" | "cancelSourceJob" => {
            if !native_source_available(source) {
                return ERR_BUILD_SOURCE.to_string();
            }
            if action == "sourceJob"
                && !drama_id.is_empty()
                && (!native_drama_available(drama_id, drama_source)
                    || source_from_drama_id(drama_id) != canonical(source))
            {
                return ERR_BUILD_SOURCE.to_string();
            }
        }
        "cover" | "prepareCover" | "detail" | "metadata" | "resolve" | "preload"
        | "prepareHandoff" | "enqueueDownloads" | "localPlayback" => {
            if !native_drama_available(drama_id, drama_source) {
                return ERR_BUILD_SOURCE.to_string();
            }
            if (action == "resolve" || action == "preload" || action == "prepareHandoff")
                && !native_chapter_available(drama_id, drama_source, chapter_id, chapter_source)
            {
                return ERR_BUILD_SOURCE.to_string();
            }
        }
        _ => {}
    }
    "OK".to_string()
}

// ---------- 端口函数 ----------

/// PortNativeSourceAvailable：站源在当前构建变体下是否可用。
pub fn port_native_source_available(source: String) -> Result<Value, String> {
    Ok(json!(native_source_available(&source)))
}

/// PortNativeDramaAvailable：剧集条目在当前构建变体下是否可用。
pub fn port_native_drama_available(
    drama_id: String,
    drama_source: String,
) -> Result<Value, String> {
    Ok(json!(native_drama_available(&drama_id, &drama_source)))
}

/// PortNativeChapterAvailable：分集条目在当前构建变体下是否可用。
pub fn port_native_chapter_available(
    drama_id: String,
    drama_source: String,
    chapter_id: String,
    chapter_source: String,
) -> Result<Value, String> {
    Ok(json!(native_chapter_available(
        &drama_id,
        &drama_source,
        &chapter_id,
        &chapter_source
    )))
}

/// PortNativeAuthorizeInput：请求授权校验，"OK" 或错误文案。
#[allow(clippy::too_many_arguments)]
pub fn port_native_authorize_input(
    action: String,
    board: String,
    source: String,
    drama_id: String,
    drama_source: String,
    chapter_id: String,
    chapter_source: String,
) -> Result<Value, String> {
    Ok(json!(native_authorize_input(
        &action,
        &board,
        &source,
        &drama_id,
        &drama_source,
        &chapter_id,
        &chapter_source
    )))
}
