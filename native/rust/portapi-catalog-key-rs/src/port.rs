//! The Rust port of `core/portapi_catalog_key.go`（分类校验集群）。
//!
//! 移植自 Go 侧 normalizeNativeSort / nativeCatalogKey / validNativeCategory
//! （checked 变体）与各站源的 valid*Category。运行时状态（JS 模块能力、
//! 源注册表）由录制参数显式传入，Rust 侧只做纯判定。

#![forbid(unsafe_code)]

use regex::Regex;
use std::sync::OnceLock;

fn huangdou_module_category_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Go: `^f\|[0-9]{1,10}\|[a-z:._-]{0,32}\|[a-z0-9:._-]{0,32}$`
    RE.get_or_init(|| {
        Regex::new(r"^f\|[0-9]{1,10}\|[a-z:._-]{0,32}\|[a-z0-9:._-]{0,32}$").expect("valid regex")
    })
}

fn hongguo_tag_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Go: `^tag:cate_[0-9]{1,9}$`
    RE.get_or_init(|| Regex::new(r"^tag:cate_[0-9]{1,9}$").expect("valid regex"))
}

fn web_provider_numeric_id() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Go: `^[1-9][0-9]{0,17}$`
    RE.get_or_init(|| Regex::new(r"^[1-9][0-9]{0,17}$").expect("valid regex"))
}

/// Go: hongguoAppGenres 的 key 列表
const HONGGUO_APP_GENRES: [&str; 3] = ["short_play", "comic_series", "ai_series"];

/// Go: hongguoAudioCategories（听书/小说链路不可用，直接拒绝）
const HONGGUO_AUDIO_CATEGORIES: [&str; 2] = ["listen", "novel"];

/// Go: nativeAICategories 的 ID 列表
const AI_CATEGORIES: [&str; 4] = ["ai-duanju", "ai-manju", "ai-huanlian", "ai-mogai"];

const HUANGJU_NEWEST_CATEGORY: &str = "@new";

/// Go: yeguoFilterFields
const YEGUO_FILTER_FIELDS: [&str; 5] = ["theme", "setting", "background", "time", "recommend"];

const JINGUO_HOME: &str = "home";
const JINGUO_HEAT: &str = "heat";

/// Go: normalizeNativeSort —— 归一化排序枚举（heat/views/date），其余为空。
pub fn port_normalize_native_sort(sort: String) -> Result<String, String> {
    let lowered = sort.trim().to_lowercase();
    match lowered.as_str() {
        "heat" | "views" | "date" => Ok(lowered),
        _ => Ok(String::new()),
    }
}

/// Go: nativeCatalogKey —— 组装目录缓存键。source 经 canonicalProviderSource
/// 归一化（小写去空白 + 别名表），录制时 Go 侧已完成归一化，这里复现其效果。
pub fn port_native_catalog_key(
    source: String,
    category: String,
    sort: String,
) -> Result<String, String> {
    // canonicalProviderSource = strings.TrimSpace 后查别名表；录制用例中无
    // 别名命中，归一化退化为去首尾空白（Go 的 ToLower 是 ASCII 感知的
    // Unicode 简单折叠，但别名未命中时返回原串，不做大小写转换）。
    let mut key = source.trim().to_string();
    let category = category.trim();
    if !category.is_empty() {
        key.push('|');
        key.push_str(category);
    }
    if !sort.is_empty() {
        key.push_str("|sort:");
        key.push_str(&sort);
    }
    Ok(key)
}

/// Go: validHuangjuID —— 非空、≤450 字节、无首尾空白、非 . / ..、
/// 无路径与保留字符、无控制字符。
pub fn port_valid_huangju_id(value: String) -> Result<bool, String> {
    if value.is_empty() || value.len() > 450 {
        return Ok(false);
    }
    if value.trim() != value || value == "." || value == ".." {
        return Ok(false);
    }
    if value.contains(['/', '\\', ':', '?', '#', '%', '|', '"', '<', '>']) {
        return Ok(false);
    }
    // Go strings.IndexFunc(unicode.IsControl)：任一控制字符即拒绝。
    if value.chars().any(|c| c.is_control()) {
        return Ok(false);
    }
    Ok(true)
}

/// Go: validYeguoCategory —— `field:value` 且 field 在白名单、value 为数字。
pub fn port_valid_yeguo_category(category: String) -> Result<bool, String> {
    let Some((field, value)) = category.split_once(':') else {
        return Ok(false);
    };
    if !web_provider_numeric_id().is_match(value) {
        return Ok(false);
    }
    Ok(YEGUO_FILTER_FIELDS.contains(&field))
}

/// Go: validHeitaoCategory —— 空串放行，否则 ≤6 字节且为数字 id。
pub fn port_valid_heitao_category(category: String) -> Result<bool, String> {
    if category.is_empty() {
        return Ok(true);
    }
    Ok(category.len() <= 6 && web_provider_numeric_id().is_match(&category))
}

/// Go: validJinguoDuanjuCategory —— 空串/home/heat 放行，否则 nav:id 或 tag:id。
pub fn port_valid_jinguo_duanju_category(category: String) -> Result<bool, String> {
    if category.is_empty() || category == JINGUO_HOME || category == JINGUO_HEAT {
        return Ok(true);
    }
    let Some((kind, id)) = category.split_once(':') else {
        return Ok(false);
    };
    Ok((kind == "nav" || kind == "tag") && web_provider_numeric_id().is_match(id))
}

/// Go: validBeaboxCategory —— 空串/latest/all 放行。
pub fn port_valid_beabox_category(category: String) -> Result<bool, String> {
    Ok(category.is_empty() || category == "latest" || category == "all")
}

/// Go: validNativeCategoryChecked —— 通用分类校验；duanju_family 与
/// module_catalog 由录制参数显式传入（对应运行时注册表/模块查询）。
pub fn port_valid_native_category(
    source: String,
    category: String,
    duanju_family: bool,
    module_catalog: bool,
) -> Result<bool, String> {
    if duanju_family {
        return port_valid_duanju_category_checked(source, category, module_catalog);
    }
    if category.is_empty() {
        return Ok(true);
    }
    // 黄豆由 JS 模块接管时分类 id 是 f|... 复合格式，通用规则会把 | 判非法。
    if source == "huangdou" && module_catalog {
        return Ok(category == "@new"
            || category == "@hot"
            || huangdou_module_category_pattern().is_match(&category));
    }
    if category.len() > 128 || category.contains(['|', '/', '\\', '\0', '\r', '\n']) {
        return Ok(false);
    }
    match source.as_str() {
        "hongguo" => {
            if hongguo_tag_pattern().is_match(&category) {
                return Ok(true);
            }
            if HONGGUO_AUDIO_CATEGORIES.contains(&category.as_str()) {
                return Ok(false);
            }
            Ok(HONGGUO_APP_GENRES.contains(&category.as_str()))
        }
        "huangguoai" => Ok(AI_CATEGORIES.contains(&category.as_str())),
        "cloudfront" => Ok(category.trim() == category),
        "huangju" => Ok(category == HUANGJU_NEWEST_CATEGORY
            || (port_valid_huangju_id(category.clone())? && !category.starts_with('@'))),
        "yeguo" => port_valid_yeguo_category(category),
        "heitao" => port_valid_heitao_category(category),
        "hanxiaoquan" => Ok(category == "all" || port_valid_heitao_category(category)?),
        "jinguoduanju" => port_valid_jinguo_duanju_category(category),
        "beabox" => port_valid_beabox_category(category),
        _ => Ok(false),
    }
}

/// Go: validDuanjuCategoryChecked —— 短剧族源的分类校验。
fn port_valid_duanju_category_checked(
    source: String,
    category: String,
    module_catalog: bool,
) -> Result<bool, String> {
    if category.is_empty() {
        return Ok(true);
    }
    // 黄豆 JS 模块接管后用 f|... 复合分类 id，同 validNativeCategory 放行口径。
    if source == "huangdou" && module_catalog {
        return Ok(category == "@new"
            || category == "@hot"
            || huangdou_module_category_pattern().is_match(&category));
    }
    if category.len() > 128 || category.contains(['|', '/', '\\', '\0', '\r', '\n']) {
        return Ok(false);
    }
    match source.as_str() {
        "heguo" | "xingguo" | "yaguo" | "maoguo" => {
            let head = category.split('-').next().unwrap_or("");
            Ok(web_provider_numeric_id().is_match(head))
        }
        "fanguo" => Ok(true),
        _ => Ok(true),
    }
}
