//! `core/portapi_jsmanifest.go` JS 模块清单与索引解析集群的 Rust 移植（第 70 单元）。
//!
//! 覆盖：js_module_manifest.go 的 JSModuleManifest 解码/normalize/validate、
//! js_module_install.go 的 parseJSModule/moduleInfoOf/jsModuleHostClaimed/parseModuleAddress、
//! js_module_index.go 的 parseModuleIndex/jsModulePrepend、js_module_host.go 的
//! preserveIntegers/jsModuleLaneOf、setJSModuleSourceURL 的纯推导部分。
//! 语义对齐要点（Go 1.27 encoding/json 沙箱实测）：
//! - 结构体字段错误带 "Go struct field Manifest.<key>" 前缀；切片元素错误无前缀
//!   （"Manifest.hosts.0"）；榜单元素字段恢复前缀；int 字段数字错型带原始字面量；
//! - adult *bool 错型报 "of type bool"（不带指针）；config 错型报
//!   "map[string]interface {}"；顶层错型报 "Go value of type core.JSModuleManifest"；
//! - Marshal 按字段声明序 + omitempty；nil 切片输出 null；config 键排序、
//!   数字经 float64 往返；HTML 转义与 Go 一致。
//!
//! 实现口径：解码只做「类型检查 + 提取少数被派生逻辑消费的字段」，其余字段保留
//! 原始节点，marshal 按声明序查表渲染——等价于 Go 的解码后重序列化，且省去
//! 30 字段结构体的逐字段搬运。

#![forbid(unsafe_code)]

use go_compat::gostruct::{
    decode_any, decode_bool, decode_int, decode_string, err_elem, err_field, err_top, marshal_any,
};
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::{equal_fold, go_to_lower, url_parse};

/// Go strings.TrimSpace 对齐（Unicode 空白）。
fn trim_space(s: &str) -> &str {
    s.trim()
}

// ---------- 常量（js_module_manifest.go / js_module_index.go） ----------

const JS_MODULE_API_VERSION: i64 = 1;
const JS_MODULE_RUNTIME_JS: &str = "js";
const JS_MODULE_MANIFEST_FILE: &str = "manifest.json";
const JS_MODULE_ENTRY_FILE: &str = "main.js";
const JS_MODULE_MANIFEST_BYTES: usize = 64 << 10;
const JS_MODULE_INDEX_FORMAT: i64 = 1;

// ---------- 正则等价判定（模式均为 ASCII 类，按字节判定等价） ----------

/// ^[a-z0-9][a-z0-9_-]{0,31}$
fn id_pattern_match(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 32 {
        return false;
    }
    let head = b[0].is_ascii_lowercase() || b[0].is_ascii_digit();
    head && b[1..]
        .iter()
        .all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-')
}

/// ^[A-Za-z0-9-]+/[A-Za-z0-9._-]+$
fn index_repo_match(s: &str) -> bool {
    let b = s.as_bytes();
    let Some(slash) = b.iter().position(|&c| c == b'/') else {
        return false;
    };
    let (owner, repo) = (&b[..slash], &b[slash + 1..]);
    !owner.is_empty()
        && owner.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'-')
        && !repo.is_empty()
        && repo
            .iter()
            .all(|&c| c.is_ascii_alphanumeric() || c == b'.' || c == b'_' || c == b'-')
}

/// ^v\d+\.\d+\.\d+$
fn index_tag_match(s: &str) -> bool {
    let parts: Vec<&[u8]> = s.as_bytes()[1..].split(|&c| c == b'.').collect();
    s.as_bytes().first() == Some(&b'v')
        && parts.len() == 3
        && parts.iter().all(|p| !p.is_empty() && p.iter().all(u8::is_ascii_digit))
}

/// ^[0-9a-f]{64}$
fn index_hash_match(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

// ---------- JSModuleManifest：解码检查 + 节点保留 ----------

/// JSON tag 名表（声明序；Go 字段匹配先精确后 EqualFold，tag 均 ASCII）。
const MANIFEST_TAGS: [&str; 30] = [
    "id",
    "name",
    "version",
    "description",
    "api",
    "runtime",
    "hosts",
    "hostSuffixes",
    "capabilities",
    "adult",
    "main",
    "category",
    "base",
    "baseUrl",
    "referer",
    "aliases",
    "group",
    "groupName",
    "entryName",
    "family",
    "skipVipPrompt",
    "rankings",
    "mediaAuthPaths",
    "browserFingerprint",
    "requiresAllSources",
    "disableSearch",
    "disablePaging",
    "allowEmptyCatalog",
    "implementation",
    "config",
];

/// 榜单条目的 JSON tag（JSModuleRanking）。
const RANKING_TAGS: [&str; 3] = ["id", "name", "description"];

/// Go 字段匹配：先精确、后 ASCII 大小写折叠。
fn resolve_field(tags: &[&str], key: &str) -> Option<usize> {
    if let Some(i) = tags.iter().position(|f| *f == key) {
        return Some(i);
    }
    tags.iter().position(|f| f.eq_ignore_ascii_case(key))
}

/// 清单的解码视图：派生逻辑消费的字段显式保存，其余按 (字段序号, 节点) 留存，
/// marshal 时取每个字段的最后一次出现（Go 重复键后者覆盖）。
#[derive(Default)]
struct Manifest {
    id: String,
    name: String,
    api: i64,
    runtime: String,
    adult: Option<bool>,
    fields: Vec<(usize, Node)>,
}

/// 按字段序号取最后一次出现的节点。
fn last_of(m: &Manifest, field: usize) -> Option<&Node> {
    m.fields.iter().rfind(|(f, _)| *f == field).map(|(_, v)| v)
}

/// []string 字段检查：元素 null/字符串均可，其他报元素错误（无前缀路径）。
fn check_string_slice(v: &Node, path: &str) -> Result<(), String> {
    match v.kind {
        Kind::Null | Kind::Array => v.arr.iter().enumerate().try_for_each(|(i, e)| match e.kind {
            Kind::Null | Kind::String => Ok(()),
            _ => Err(err_elem(e, &format!("{path}.{i}"), "string")),
        }),
        _ => Err(err_field(v, path, "[]string")),
    }
}

/// []JSModuleRanking 字段检查：元素 null/对象均可，其他报元素错误。
fn check_ranking_slice(v: &Node, path: &str) -> Result<(), String> {
    match v.kind {
        Kind::Null | Kind::Array => v.arr.iter().enumerate().try_for_each(|(i, e)| match e.kind {
            Kind::Null => Ok(()),
            Kind::Object => check_ranking(e, &format!("{path}.{i}")),
            _ => Err(err_elem(e, &format!("{path}.{i}"), "core.JSModuleRanking")),
        }),
        _ => Err(err_field(v, path, "[]core.JSModuleRanking")),
    }
}

/// 榜单条目字段检查（错误路径恢复 "Go struct field" 前缀）。
fn check_ranking(v: &Node, prefix: &str) -> Result<(), String> {
    v.obj
        .iter()
        .try_for_each(|(k, val)| match resolve_field(&RANKING_TAGS, k) {
            Some(_) => decode_string(val, &format!("{prefix}.{k}")).map(drop),
            None => Ok(()),
        })
}

/// map[string]any 字段检查：对象逐值查 float64 溢出，其他报字段错误。
fn check_config(v: &Node, path: &str) -> Result<(), String> {
    match v.kind {
        Kind::Null | Kind::Object => {
            for (k, val) in &v.obj {
                decode_any(val, &format!("{path}.{k}"))?;
            }
            Ok(())
        }
        _ => Err(err_field(v, path, "map[string]interface {}")),
    }
}

/// 单字段类型检查（错误文案即 Go UnmarshalTypeError）。
fn check_field(field: usize, v: &Node, path: &str) -> Result<(), String> {
    match field {
        4 => decode_int(v, path, "int").map(drop),
        9 | 20 | 23..=27 => decode_bool(v, path).map(drop),
        6 | 7 | 8 | 15 | 22 => check_string_slice(v, path),
        21 => check_ranking_slice(v, path),
        29 => check_config(v, path),
        _ => decode_string(v, path).map(drop),
    }
}

/// 解码 JSModuleManifest（Go save-and-continue：首错短路返回，结构体随即丢弃）。
fn decode_manifest(node: &Node) -> Result<Manifest, String> {
    match node.kind {
        Kind::Null => Ok(Manifest::default()),
        Kind::Object => {
            let mut m = Manifest::default();
            for (key, value) in &node.obj {
                let Some(field) = resolve_field(&MANIFEST_TAGS, key) else {
                    continue;
                };
                check_field(field, value, &format!("Manifest.{key}"))?;
                match field {
                    0 => m.id = value.str_val.clone(),
                    1 => m.name = value.str_val.clone(),
                    4 => m.api = value.lit.parse().unwrap_or(0),
                    5 => m.runtime = value.str_val.clone(),
                    // *bool：null → nil，其余（已通过 bool 检查）取值。
                    9 => m.adult = (value.kind != Kind::Null).then_some(value.bool_val),
                    _ => m.fields.push((field, value.clone())),
                }
            }
            Ok(m)
        }
        _ => Err(err_top(node, "core.JSModuleManifest")),
    }
}

/// 渲染 []string 节点：nil → null；元素 null → 空串。
fn render_string_slice(value: Option<&Node>) -> String {
    match value {
        None => "null".to_string(),
        Some(v) => format!(
            "[{}]",
            v.arr.iter().map(|e| go_quote(&e.str_val)).collect::<Vec<_>>().join(",")
        ),
    }
}

/// 渲染 []JSModuleRanking 节点：nil → null；元素 null → 零值条目。
fn render_ranking_slice(value: Option<&Node>) -> String {
    match value {
        None => "null".to_string(),
        Some(v) => format!("[{}]", v.arr.iter().map(render_ranking).collect::<Vec<_>>().join(",")),
    }
}

/// 渲染单个榜单条目（重复键取最后；缺失字段取零值）。
fn render_ranking(e: &Node) -> String {
    let get = |i: usize| {
        e.obj
            .iter()
            .rfind(|(k, _)| RANKING_TAGS[i] == k.as_str() || RANKING_TAGS[i].eq_ignore_ascii_case(k))
            .map(|(_, v)| v)
    };
    format!(
        "{{\"id\":{},\"name\":{},\"description\":{}}}",
        go_quote(get(0).map_or("", |v| v.str_val.as_str())),
        go_quote(get(1).map_or("", |v| v.str_val.as_str())),
        go_quote(get(2).map_or("", |v| v.str_val.as_str()))
    )
}

/// Marshal JSModuleManifest：字段声明序 + omitempty；nil 切片 → null。
fn marshal_manifest(m: &Manifest) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(30);
    for (i, name) in MANIFEST_TAGS.iter().enumerate() {
        let value = last_of(m, i);
        // omitempty：family / rankings / mediaAuthPaths / config（nil 或空均省略）。
        let empty = match i {
            19 => value.is_none_or(|v| v.str_val.is_empty()),
            21 | 22 => value.is_none_or(|v| v.arr.is_empty()),
            29 => value.is_none_or(|v| v.obj.is_empty()),
            _ => false,
        };
        if empty {
            continue;
        }
        let rendered = match i {
            0 => go_quote(&m.id),
            1 => go_quote(&m.name),
            4 => m.api.to_string(),
            5 => go_quote(&m.runtime),
            9 => match m.adult {
                None => "null".to_string(),
                Some(b) => b.to_string(),
            },
            6 | 7 | 8 | 15 | 22 => render_string_slice(value),
            21 => render_ranking_slice(value),
            29 => marshal_any(value.unwrap()),
            20 | 23..=27 => value.map_or("false".to_string(), |v| v.bool_val.to_string()),
            _ => go_quote(value.map_or("", |v| v.str_val.as_str())),
        };
        parts.push(format!("\"{name}\":{rendered}"));
    }
    format!("{{{}}}", parts.join(","))
}

/// displayName：Name 非空取 Name，否则 ID。
fn display_name(m: &Manifest) -> &str {
    if trim_space(&m.name).is_empty() { &m.id } else { &m.name }
}

/// adult：Adult != nil && *Adult。
fn manifest_adult(m: &Manifest) -> bool {
    m.adult == Some(true)
}

/// normalize 补齐派生字段（标识为空时以目录名兜底；本桥接恒传空串）。
fn normalize(m: &mut Manifest, id: &str) {
    m.id = trim_space(&m.id).to_string();
    if m.id.is_empty() {
        m.id = trim_space(id).to_string();
    }
    if m.api == 0 {
        m.api = JS_MODULE_API_VERSION;
    }
    if trim_space(&m.runtime).is_empty() {
        m.runtime = JS_MODULE_RUNTIME_JS.to_string();
    }
    if m.adult.is_none() {
        m.adult = Some(false);
    }
}

/// validate 校验清单（错误文案与 Go 逐字一致）。
fn validate(m: &Manifest) -> Result<(), String> {
    if !id_pattern_match(&m.id) {
        return Err("模块标识只能用小写字母、数字、下划线和连字符，最长 32 个字符".to_string());
    }
    if trim_space(&m.name).is_empty() {
        return Err("模块缺少名称".to_string());
    }
    if m.api != 0 && m.api != JS_MODULE_API_VERSION {
        return Err(format!(
            "模块接口版本为 {}，当前应用支持 {}",
            m.api, JS_MODULE_API_VERSION
        ));
    }
    let runtime = trim_space(&m.runtime);
    if !runtime.is_empty() && runtime != JS_MODULE_RUNTIME_JS {
        return Err(format!("不支持的模块运行时 {}", go_quote(runtime)));
    }
    Ok(())
}

/// Marshal nativeModuleInfo：字段声明序 + omitempty；Installed/Bundled 恒零值。
fn marshal_module_info(m: &Manifest) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(15);
    parts.push(format!("\"id\":{}", go_quote(&m.id)));
    parts.push(format!("\"name\":{}", go_quote(display_name(m))));
    parts.push(format!(
        "\"version\":{}",
        go_quote(last_of(m, 2).map_or("", |v| v.str_val.as_str()))
    ));
    parts.push(format!(
        "\"description\":{}",
        go_quote(last_of(m, 3).map_or("", |v| v.str_val.as_str()))
    ));
    // hosts / capabilities / rankings 均 omitempty（nil 或空省略）。
    for i in [6, 8] {
        if let Some(v) = last_of(m, i).filter(|v| !v.arr.is_empty()) {
            parts.push(format!("\"{}\":{}", MANIFEST_TAGS[i], render_string_slice(Some(v))));
        }
    }
    if let Some(v) = last_of(m, 21).filter(|v| !v.arr.is_empty()) {
        parts.push(format!("\"rankings\":{}", render_ranking_slice(Some(v))));
    }
    parts.push(format!("\"adult\":{}", manifest_adult(m)));
    let category = trim_space(last_of(m, 11).map_or("", |v| v.str_val.as_str()));
    if !category.is_empty() {
        parts.push(format!("\"category\":{}", go_quote(category)));
    }
    parts.push("\"installed\":false".to_string());
    format!("{{{}}}", parts.join(","))
}

// ---------- jsModuleHostClaimed / parseModuleAddress / lane ----------

/// jsModuleHostClaimed：Hosts 与 HostSuffixes 都是 EqualFold(TrimSpace, host) 精确比较。
fn js_module_host_claimed(m: &Manifest, host: &str) -> bool {
    let host = go_to_lower(trim_space(host));
    [6, 7]
        .iter()
        .any(|&i| last_of(m, i).is_some_and(|v| v.arr.iter().any(|e| equal_fold(trim_space(&e.str_val), &host))))
}

/// parseModuleAddress：url.Parse 失败或 Host 为空或 scheme 非 http/https → 无效。
fn parse_module_address(address: &str) -> Result<(), String> {
    match url_parse(address) {
        Ok(parsed) if !parsed.host.is_empty() && (parsed.scheme == "http" || parsed.scheme == "https") => Ok(()),
        _ => Err("模块地址无效".to_string()),
    }
}

/// jsModuleLaneOf：可解析且 Host 非空取 Host（含端口），否则原样（TrimSpace）。
fn js_module_lane_of(address: &str) -> String {
    let trimmed = trim_space(address);
    match url_parse(trimmed) {
        Ok(parsed) if !parsed.host.is_empty() => String::from_utf8_lossy(&parsed.host).into_owned(),
        _ => trimmed.to_string(),
    }
}

// ---------- moduleIndexEntry / parseModuleIndex ----------

/// 索引条目的解码视图（同 Manifest 口径：api 与 sha256 显式保存）。
#[derive(Default)]
struct IndexEntry {
    api: i64,
    sha: Option<Vec<(String, String)>>,
    fields: Vec<(usize, Node)>,
}

/// 索引条目的 JSON tag（moduleIndexEntry，声明序）。
const INDEX_TAGS: [&str; 11] = [
    "id",
    "name",
    "version",
    "description",
    "api",
    "adult",
    "category",
    "repo",
    "tag",
    "sha256",
    "bundled",
];

/// 解码索引条目（外层包装只关心成败，错误文案统一「索引格式无效」）。
fn decode_index_entry(node: &Node) -> Result<IndexEntry, String> {
    let mut e = IndexEntry::default();
    for (key, value) in &node.obj {
        let Some(field) = resolve_field(&INDEX_TAGS, key) else {
            continue;
        };
        match field {
            4 => e.api = decode_int(value, key, "int")?,
            9 => {
                // map[string]string：null → nil；值 null → 空串；重复键后者覆盖。
                match value.kind {
                    Kind::Null => e.sha = None,
                    Kind::Object => {
                        let mut entries: Vec<(String, String)> = Vec::with_capacity(value.obj.len());
                        for (k, v) in &value.obj {
                            let item = match v.kind {
                                Kind::Null => String::new(),
                                Kind::String => v.str_val.clone(),
                                _ => return Err("索引格式无效".to_string()),
                            };
                            if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                                existing.1 = item;
                            } else {
                                entries.push((k.clone(), item));
                            }
                        }
                        e.sha = Some(entries);
                    }
                    _ => return Err("索引格式无效".to_string()),
                }
            }
            _ => {
                match field {
                    5 | 10 => decode_bool(value, key).map(drop)?,
                    _ => decode_string(value, key).map(drop)?,
                };
                e.fields.push((field, value.clone()));
            }
        }
    }
    Ok(e)
}

/// 渲染 sha256 表：nil → null；键字节序排序。
fn render_sha(e: &IndexEntry) -> String {
    match &e.sha {
        None => "null".to_string(),
        Some(entries) => {
            let mut sorted = entries.clone();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            format!(
                "{{{}}}",
                sorted
                    .iter()
                    .map(|(k, v)| format!("{}:{}", go_quote(k), go_quote(v)))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
    }
}

/// Marshal moduleIndexEntry：字段声明序 + omitempty（category/bundled）。
fn marshal_index_entry(e: &IndexEntry) -> String {
    let get = |i: usize| e.fields.iter().rfind(|(f, _)| *f == i).map(|(_, v)| v);
    let mut parts: Vec<String> = Vec::with_capacity(11);
    for (i, name) in INDEX_TAGS.iter().enumerate() {
        let value = get(i);
        // omitempty：category 空串、bundled false 均省略。
        if i == 6 && value.is_none_or(|v| v.str_val.is_empty()) {
            continue;
        }
        if i == 10 && value.is_none_or(|v| !v.bool_val) {
            continue;
        }
        let rendered = match i {
            4 => e.api.to_string(),
            5 | 10 => value.map_or("false".to_string(), |v| v.bool_val.to_string()),
            9 => render_sha(e),
            _ => go_quote(value.map_or("", |v| v.str_val.as_str())),
        };
        parts.push(format!("\"{name}\":{rendered}"));
    }
    format!("{{{}}}", parts.join(","))
}

/// sha256 表查值：缺失 → 空串（重复键后者覆盖）。
fn sha_get<'a>(e: &'a IndexEntry, key: &str) -> &'a str {
    e.sha
        .as_ref()
        .and_then(|m| m.iter().rfind(|(k, _)| k == key))
        .map(|(_, v)| v.as_str())
        .unwrap_or("")
}

/// usable：接口版本匹配、标识合法、名称非空、仓库与 tag 合法、校验和齐全。
fn entry_usable(e: &IndexEntry) -> bool {
    let get = |i: usize| {
        e.fields
            .iter()
            .rfind(|(f, _)| *f == i)
            .map(|(_, v)| v.str_val.as_str())
            .unwrap_or("")
    };
    e.api == JS_MODULE_API_VERSION
        && id_pattern_match(get(0))
        && !trim_space(get(1)).is_empty()
        && index_repo_match(get(7))
        && index_tag_match(get(8))
        && index_hash_match(sha_get(e, JS_MODULE_MANIFEST_FILE))
        && index_hash_match(sha_get(e, JS_MODULE_ENTRY_FILE))
}

/// parseModuleIndex：外层 {format, modules}；解码失败 →「索引格式无效」；
/// format != 1 → 版本提示；条目按 usable 过滤（初始非 nil → 空表输出 []）。
fn parse_module_index(data: &[u8]) -> Result<Vec<IndexEntry>, String> {
    let invalid = || "索引格式无效".to_string();
    let node = parse(data).map_err(|_| invalid())?;
    let mut format: i64 = 0;
    let mut modules: Option<Vec<IndexEntry>> = None;
    match node.kind {
        Kind::Null => {}
        Kind::Object => {
            for (key, value) in &node.obj {
                match resolve_field(&["format", "modules"], key) {
                    Some(0) => format = decode_int(value, key, "int").map_err(|_| invalid())?,
                    Some(1) => match value.kind {
                        Kind::Null => {}
                        Kind::Array => {
                            modules = Some(
                                value
                                    .arr
                                    .iter()
                                    .map(|e| match e.kind {
                                        Kind::Null => Ok(IndexEntry::default()),
                                        Kind::Object => decode_index_entry(e),
                                        _ => Err(invalid()),
                                    })
                                    .collect::<Result<Vec<_>, _>>()?,
                            );
                        }
                        _ => return Err(invalid()),
                    },
                    _ => {}
                }
            }
        }
        _ => return Err(invalid()),
    }
    if format != JS_MODULE_INDEX_FORMAT {
        return Err(format!("索引格式为第 {format} 版，请更新应用"));
    }
    Ok(modules.unwrap_or_default().into_iter().filter(entry_usable).collect())
}

// ---------- jsModulePrepend / preserveIntegers ----------

/// jsModulePrepend：override 为空原样返回；否则置顶并去重。
pub fn js_module_prepend(base: Option<Vec<String>>, override_: &str) -> Option<Vec<String>> {
    match base {
        None if override_.is_empty() => None,
        None => Some(vec![override_.to_string()]),
        Some(items) if override_.is_empty() => Some(items),
        Some(items) => {
            let mut out = vec![override_.to_string()];
            out.extend(items.into_iter().filter(|addr| addr != override_));
            Some(out)
        }
    }
}

/// Marshal []string：nil → null；空表 → []。
fn marshal_opt_string_slice(value: Option<&[String]>) -> String {
    match value {
        None => "null".to_string(),
        Some(v) => format!("[{}]", v.iter().map(|s| go_quote(s)).collect::<Vec<_>>().join(",")),
    }
}

/// preserveIntegers：字符串外遇 '-' 或数字向后吞数值字符，超 2^53 的整数字面量加引号。
fn preserve_integers(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len() + 64);
    let (mut in_string, mut escaped) = (false, false);
    let mut index = 0;
    while index < bytes.len() {
        let char = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if char == b'\\' {
                escaped = true;
            } else if char == b'"' {
                in_string = false;
            }
        } else if char == b'"' {
            in_string = true;
        } else if char == b'-' || char.is_ascii_digit() {
            let mut end = index + 1;
            while end < bytes.len() && b"0123456789+-.eE".contains(&bytes[end]) {
                end += 1;
            }
            let token = &text[index..end];
            // 不含 .eE+ 才按整数判定：解析失败或超出 ±(2^53-1) 即加引号。
            let quote = !token.contains(['.', 'e', 'E', '+'])
                && match token.parse::<i64>() {
                    Ok(value) => !(-9007199254740991..=9007199254740991).contains(&value),
                    Err(_) => true,
                };
            if quote {
                out.push(b'"');
            }
            out.extend_from_slice(token.as_bytes());
            if quote {
                out.push(b'"');
            }
            index = end;
            continue;
        }
        out.push(char);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------- 桥接导出 ----------

/// Port of `PortParseJSModule` (`core/portapi_jsmanifest.go:37`).
pub fn port_parse_js_module(manifest: String) -> Result<String, String> {
    match parse_js_module(manifest.as_bytes()) {
        Ok(parsed) => Ok(format!("{{\"ok\":true,\"manifest\":{}}}", marshal_manifest(&parsed))),
        Err(e) => Ok(format!("{{\"ok\":false,\"error\":{}}}", go_quote(&e))),
    }
}

/// parseJSModule：体积上限 → 解码 → normalize("") → validate。
fn parse_js_module(data: &[u8]) -> Result<Manifest, String> {
    if data.len() > JS_MODULE_MANIFEST_BYTES {
        return Err(format!(
            "{JS_MODULE_MANIFEST_FILE} 超过 {} KB",
            JS_MODULE_MANIFEST_BYTES >> 10
        ));
    }
    let node = parse(data).map_err(|e| format!("{JS_MODULE_MANIFEST_FILE} 无法解析：{e}"))?;
    let mut parsed = decode_manifest(&node)?;
    normalize(&mut parsed, "");
    validate(&parsed)?;
    Ok(parsed)
}

/// 包装层口径：manifest 文本解码失败（生产不可达）统一按失败信封处理。
fn decode_manifest_text(text: &str) -> Result<Manifest, String> {
    let node = parse(text.as_bytes())?;
    decode_manifest(&node)
}

/// Port of `PortModuleInfoOf` (`core/portapi_jsmanifest.go:50`).
pub fn port_module_info_of(manifest: String) -> Result<String, String> {
    match decode_manifest_text(&manifest) {
        Ok(m) => Ok(format!("{{\"ok\":true,\"info\":{}}}", marshal_module_info(&m))),
        Err(_) => Ok("{\"ok\":false}".to_string()),
    }
}

/// Port of `PortJsModuleHostClaimed` (`core/portapi_jsmanifest.go:63`).
pub fn port_js_module_host_claimed(manifest: String, host: String) -> Result<String, String> {
    match decode_manifest_text(&manifest) {
        Ok(m) => {
            let claimed = js_module_host_claimed(&m, &host);
            Ok(format!("{{\"ok\":true,\"claimed\":{claimed}}}"))
        }
        Err(_) => Ok("{\"ok\":false}".to_string()),
    }
}

/// Port of `PortParseModuleAddress` (`core/portapi_jsmanifest.go:80`).
pub fn port_parse_module_address(address: String) -> Result<String, String> {
    match parse_module_address(&address) {
        Ok(()) => Ok(format!("{{\"ok\":true,\"address\":{}}}", go_quote(&address))),
        Err(e) => Ok(format!("{{\"ok\":false,\"error\":{}}}", go_quote(&e))),
    }
}

/// Port of `PortParseModuleIndex` (`core/portapi_jsmanifest.go:89`).
pub fn port_parse_module_index(raw: String) -> Result<String, String> {
    match parse_module_index(raw.as_bytes()) {
        Ok(entries) => {
            let rendered = entries.iter().map(marshal_index_entry).collect::<Vec<_>>().join(",");
            Ok(format!("{{\"ok\":true,\"entries\":[{rendered}]}}"))
        }
        Err(e) => Ok(format!("{{\"ok\":false,\"error\":{}}}", go_quote(&e))),
    }
}

/// Port of `PortJsModulePrepend` (`core/portapi_jsmanifest.go:102`).
pub fn port_js_module_prepend(base: String, override_: String) -> Result<String, String> {
    // base 解码失败 → "null"（包装层口径）。
    let addresses = (|| -> Option<Option<Vec<String>>> {
        let node = parse(base.as_bytes()).ok()?;
        match node.kind {
            Kind::Null => Some(None),
            Kind::Array => {
                let mut out = Vec::with_capacity(node.arr.len());
                for e in &node.arr {
                    match e.kind {
                        Kind::Null => out.push(String::new()),
                        Kind::String => out.push(e.str_val.clone()),
                        _ => return None,
                    }
                }
                Some(Some(out))
            }
            _ => None,
        }
    })();
    match addresses {
        None => Ok("null".to_string()),
        Some(list) => Ok(marshal_opt_string_slice(js_module_prepend(list, &override_).as_deref())),
    }
}

/// Port of `PortPreserveIntegers` (`core/portapi_jsmanifest.go:115`).
pub fn port_preserve_integers(text: String) -> Result<String, String> {
    Ok(go_quote(&preserve_integers(&text)))
}

/// Port of `PortJsModuleLaneOf` (`core/portapi_jsmanifest.go:120`).
pub fn port_js_module_lane_of(address: String) -> Result<String, String> {
    Ok(go_quote(&js_module_lane_of(&address)))
}

/// Port of `PortJsModuleSourceOverride` (`core/portapi_jsmanifest.go:126`).
pub fn port_js_module_source_override(raw: String) -> Result<String, String> {
    let text = trim_space(&raw);
    let (mut index_override, mut file_override) = (String::new(), String::new());
    if !text.is_empty()
        && let Ok(parsed) = url_parse(text)
        && (parsed.scheme == "http" || parsed.scheme == "https")
        && !parsed.host.is_empty()
    {
        let mut dir = String::from_utf8_lossy(&parsed.escaped_path()).into_owned();
        if dir.ends_with('/') {
            dir.truncate(dir.len() - 1);
        }
        if let Some(slash) = dir.rfind('/') {
            dir.truncate(slash);
        }
        index_override = text.to_string();
        file_override = format!(
            "{}://{}{}/%[2]s/%[3]s",
            parsed.scheme,
            String::from_utf8_lossy(&parsed.host),
            dir
        );
    }
    Ok(format!(
        "{{\"index\":{},\"file\":{}}}",
        go_quote(&index_override),
        go_quote(&file_override)
    ))
}

// ---------- 第 79 单元（jsmodule 运行时）复用助手 ----------

/// 第 79 单元复用：jsModuleLaneOf 原文形态（host 原语 reserve 需要）。
pub fn manifest_lane_of_raw(address: &str) -> String {
    js_module_lane_of(address)
}

/// 第 79 单元复用：preserveIntegers 原文形态（host 原语需要未加引号的字符串）。
pub fn manifest_preserve_integers_raw(text: &str) -> String {
    preserve_integers(text)
}

/// 第 79 单元消费的清单运行时视图：PortJsModuleNew 只做 Go json 解码
/// （不 normalize/validate），运行时消费 id/displayName/version/baseURL/
/// referer/category/adult/config。
pub struct ManifestRuntime {
    pub id: String,
    pub name: String,
    pub version: String,
    pub base: String,
    pub referer: String,
    pub category: String,
    pub adult: Option<bool>,
    /// config 节点（Go map[string]any 视图；空对象/缺失为 None）。
    pub config: Option<Node>,
}

/// 解码清单文本为运行时视图：错误文案即 Go json.Unmarshal 的逐字输出
/// （语法错误走 parse，字段错型走 decode_manifest）。
pub fn port_manifest_runtime_decode(text: &str) -> Result<ManifestRuntime, String> {
    let node = parse(text.as_bytes())?;
    let m = decode_manifest(&node)?;
    let field_str = |i: usize| last_of(&m, i).map(|n| n.str_val.clone()).unwrap_or_default();
    // baseURL()：TrimSpace(base) 非空取 base，否则 TrimSpace(baseUrl)。
    let base = field_str(12);
    let base_url = field_str(13);
    let base = if !trim_space(&base).is_empty() { base } else { trim_space(&base_url).to_string() };
    let config = last_of(&m, 29).filter(|n| !n.obj.is_empty()).cloned();
    Ok(ManifestRuntime {
        name: display_name(&m).to_string(),
        id: m.id.clone(),
        version: field_str(2),
        base,
        referer: field_str(14),
        category: field_str(11),
        adult: m.adult,
        config,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 回归（2026-11-25）：index_repo_match 的 repo 段字符类漏了连字符，
    /// 仓库名带 `-`（guoapp-modules）的索引条目全被 usable 误杀，在线商店空。
    #[test]
    fn repo_with_hyphen_is_usable() {
        let raw = br#"{"format":1,"modules":[{"id":"demo","name":"demo","version":"1.0.1","description":"x","api":1,"adult":false,"category":"video","repo":"guocheng1378/guoapp-modules","tag":"v2.0.0","sha256":{"manifest.json":"eea1cf71eee8f0548125a0a39c573b580b146307483746739dbc58409cc3983f","main.js":"f6b4a98edb898abb046c564e2eda23c4ef1e1fb16ad5fcf26c47f061b2d3fd7b"}}]}"#;
        let entries = parse_module_index(raw).expect("解析应成功");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].fields.iter().rfind(|(f, _)| *f == 0).map(|(_, v)| v.str_val.clone()).as_deref(), Some("demo"));
    }

    #[test]
    fn unusable_entries_are_filtered() {
        let raw = br#"{"format":1,"modules":[{"id":"BAD ID","name":"x","version":"1.0.1","description":"x","api":1,"adult":false,"repo":"owner/repo","tag":"v1.0.0","sha256":{"manifest.json":"eea1cf71eee8f0548125a0a39c573b580b146307483746739dbc58409cc3983f","main.js":"f6b4a98edb898abb046c564e2eda23c4ef1e1fb16ad5fcf26c47f061b2d3fd7b"}}]}"#;
        let entries = parse_module_index(raw).expect("解析应成功");
        assert!(entries.is_empty());
    }
}
