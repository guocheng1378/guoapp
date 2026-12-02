//! Rust port of `core/app_runtime.go` 纯函数集群第三批：
//! sanitizeProviderHosts（远程下发源域名覆盖表清洗）与
//! nativeResolveCacheKey（解析缓存键）。
//!
//! 桥接口径：PortSanitizeProviderHosts 以 JSON 串入参（Go 包装用普通
//! Unmarshal 解码进 map[string]any，顶层错型报 "map[string]interface {}"；
//! 出参为 map[string]string 的 json.Marshal 结果——键按字节序排序、HTML
//! 转义，失败时 "null"），解码/包装错误以 "ERR:"+msg 普通返回（非 Rust
//! error）。PortNativeResolveCacheKey 以 Task JSON 串 + quality 平铺入参
//! （第 45 单元先例），解码错误以 "ERR:"+msg 普通返回。依赖：源别名表
//! （provider/specs.go 静态 sourceEntries，43 条 150 别名，录制时 Go 进程
//! 无 JS 模块注册即全集；huangdou/dongpiandi 不在表中）、validSourceBaseURL
//! （自 runtime crate 复制）。

#![forbid(unsafe_code)]

use go_compat::gostruct::{Chapter, decode_chapter, decode_int, decode_string, err_field, err_top};
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::url_parse;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Go strings.TrimSpace（Unicode 空白）。
fn go_trim(s: &str) -> &str {
    s.trim()
}

// ---------- 源别名表（provider/specs.go sourceEntries，43 条 150 别名） ----------

/// aliasIndex：键 = ToLower(TrimSpace(alias))，值 = 规范源 ID。
static ALIAS_TABLE: &[(&str, &str)] = &[
    ("hongguo", "hongguo"),
    ("hongguoduanju.com", "hongguo"),
    ("huangju", "huangju"),
    ("huangju.net", "huangju"),
    ("api.huangju.net", "huangju"),
    ("huangguo", "huangguoai"),
    ("huangguoai", "huangguoai"),
    ("huangguoai.com", "huangguoai"),
    ("huangguoai.io", "huangguoai"),
    ("heitao", "heitao"),
    ("heitaodj.com", "heitao"),
    ("www.heitaodj.com", "heitao"),
    ("hanxiaoquan", "hanxiaoquan"),
    ("韩小圈", "hanxiaoquan"),
    ("jennyhow.com", "hanxiaoquan"),
    ("www.jennyhow.com", "hanxiaoquan"),
    ("jinguoduanju", "jinguoduanju"),
    ("禁果短剧", "jinguoduanju"),
    ("jinguoduanju.app", "jinguoduanju"),
    ("jgdj.app", "jinguoduanju"),
    ("beabox", "beabox"),
    ("笔盒", "beabox"),
    ("beabox.cc", "beabox"),
    ("www.beabox.cc", "beabox"),
    ("beabox.live", "beabox"),
    ("bihe198.com", "beabox"),
    ("beabox.net", "beabox"),
    ("www.beabox.net", "beabox"),
    ("cloudfront", "cloudfront"),
    ("yeguo", "yeguo"),
    ("ygdj7.com", "yeguo"),
    ("www.ygdj7.com", "yeguo"),
    ("attract.vgbyziuz.cc", "yeguo"),
    ("as.vgbyziuz.cc", "yeguo"),
    ("anyway.vgbyziuz.cc", "yeguo"),
    ("analyze.buxefaex.cc", "yeguo"),
    ("delta.ygrwdsgt.cc", "yeguo"),
    ("yeguodj.com", "yeguo"),
    ("www.yeguodj.com", "yeguo"),
    ("ocdjlxow.cc", "yeguo"),
    ("www.ocdjlxow.cc", "yeguo"),
    ("awlaxemk.cc", "yeguo"),
    ("vuenadqi.cc", "yeguo"),
    ("yaguo", "yaguo"),
    ("xingya", "yaguo"),
    ("星芽", "yaguo"),
    ("app.whjzjx.cn", "yaguo"),
    ("maoguo", "maoguo"),
    ("qimao", "maoguo"),
    ("七猫", "maoguo"),
    ("api-store.qmplaylet.com", "maoguo"),
    ("fanguo", "fanguo"),
    ("xifan", "fanguo"),
    ("西饭", "fanguo"),
    ("xifan-api-cn.youlishipin.com", "fanguo"),
    ("heguo", "heguo"),
    ("hema", "heguo"),
    ("河马", "heguo"),
    ("www.kuaikaw.cn", "heguo"),
    ("kuaikaw.cn", "heguo"),
    ("xingguo", "xingguo"),
    ("xingxing", "xingguo"),
    ("星星", "xingguo"),
    ("read.api.duodutek.com", "xingguo"),
    ("huaguo", "huaguo"),
    ("huasheng", "huaguo"),
    ("花生", "huaguo"),
    ("www.zywest263.com", "huaguo"),
    ("wangguo", "wangguo"),
    ("duanjuwangzhan", "wangguo"),
    ("短剧网站", "wangguo"),
    ("www.duanju2.com", "wangguo"),
    ("faguo", "faguo"),
    ("168", "faguo"),
    ("xzyx168", "faguo"),
    ("www.xzyx168.com", "faguo"),
    ("wuguo", "wuguo"),
    ("wuwu", "wuguo"),
    ("五五", "wuguo"),
    ("www.duanju55.com", "wuguo"),
    ("yingshigongchang", "yingshigongchang"),
    ("影视工厂", "yingshigongchang"),
    ("cj.lziapi.com", "yingshigongchang"),
    ("360zy", "360zy"),
    ("360", "360zy"),
    ("360zy.com", "360zy"),
    ("modu", "modu"),
    ("魔都", "modu"),
    ("moduapi.cc", "modu"),
    ("caiji.moduapi.cc", "modu"),
    ("dytt", "dytt"),
    ("电影天堂", "dytt"),
    ("dyttzyapi.com", "dytt"),
    ("caiji.dyttzyapi.com", "dytt"),
    ("shandian", "shandian"),
    ("闪电", "shandian"),
    ("sdzyapi.com", "shandian"),
    ("hongniu", "hongniu"),
    ("红牛", "hongniu"),
    ("hongniuzy2.com", "hongniu"),
    ("niuniuzy", "niuniuzy"),
    ("niuniuzy.me", "niuniuzy"),
    ("api.niuniuzy.me", "niuniuzy"),
    ("wsyzy", "wsyzy"),
    ("无水印", "wsyzy"),
    ("wsyzy.net", "wsyzy"),
    ("api.wsyzy.net", "wsyzy"),
    ("yunzhui", "yunzhui"),
    ("云追", "yunzhui"),
    ("u.gslock.com", "yunzhui"),
    ("zy155", "zy155"),
    ("155", "zy155"),
    ("155api.com", "zy155"),
    ("155zy2.com", "zy155"),
    ("yutu", "yutu"),
    ("apiyutu.com", "yutu"),
    ("fanhao", "fanhao"),
    ("fhapi9.com", "fanhao"),
    ("lsbzy", "lsbzy"),
    ("apilsbzy1.com", "lsbzy"),
    ("hsck", "hsck"),
    ("hsckzy.xyz", "hsck"),
    ("danaizi", "danaizi"),
    ("apidanaizi.com", "danaizi"),
    ("jkun", "jkun"),
    ("jkunzyapi.com", "jkun"),
    ("lebo", "lebo"),
    ("lbapi9.com", "lebo"),
    ("senlin", "senlin"),
    ("slapibf.com", "senlin"),
    ("beiyong.slapibf.com", "senlin"),
    ("doudou", "doudou"),
    ("doudouzy.com", "doudou"),
    ("api.douapi.cc", "doudou"),
    ("didi", "didi"),
    ("didizy.com", "didi"),
    ("api.ddapi.cc", "didi"),
    ("heiliao", "heiliao"),
    ("heiliaozy.cc", "heiliao"),
    ("heiliaozyapi.com", "heiliao"),
    ("taohua", "taohua"),
    ("thzy1.me", "taohua"),
    ("thzy8.me", "taohua"),
    ("souav", "souav"),
    ("souavzyw.com", "souav"),
    ("api.souavzyw.net", "souav"),
    ("ckzy", "ckzy"),
    ("ckzy.me", "ckzy"),
    ("aosika", "aosika"),
    ("aosikazy.com", "aosika"),
];

/// Go provider.Canonical：ToLower(TrimSpace) 查别名表，未命中返回
/// TrimSpace 原值。
fn canonical(source: &str) -> String {
    // Go Canonical：TrimSpace 后查别名表；未命中保留原大小写（不是小写键）。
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
    ALIAS_TABLE.iter().any(|(_, known)| *known == c)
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

/// validSourceBaseURL：url.Parse(TrimSpace(text)) 成功且 scheme 为
/// http/https 且 host 非空（Go net/url.Parse 语义，scheme 小写归一）。
fn valid_source_base_url(text: &str) -> bool {
    match url_parse(go_trim(text)) {
        Ok(u) => (u.scheme == "http" || u.scheme == "https") && !u.host.is_empty(),
        Err(()) => false,
    }
}

// ---------- PortSanitizeProviderHosts ----------

/// sanitizeProviderHosts：值必须为 string；TrimSpace + 去一个尾斜杠后过
/// validSourceBaseURL；键 Canonical 后须已知（huangdou 豁免）且非 yeguo；
/// 上限 32。out 为 make(...) 的非 nil map（空输入 → "{}"）。
fn sanitize_provider_hosts(table: &Node) -> (Option<BTreeMap<String, String>>, bool) {
    let mut out = BTreeMap::new();
    for (key, raw) in &table.obj {
        // Go: raw.(string) 断言，非 string（含 null）整表失败
        if raw.kind != Kind::String {
            return (None, false);
        }
        let mut text = go_trim(&raw.str_val).to_string();
        // Go strings.TrimSuffix(text, "/")：只去一个尾斜杠
        if text.ends_with('/') {
            text.truncate(text.len() - 1);
        }
        if !valid_source_base_url(&text) {
            return (None, false);
        }
        let source = canonical(key);
        // 黄豆（huangdou）不在注册表但封面/元数据回退仍消费其覆盖域；
        // yeguo 的域名池自发现，拒收远程覆盖。
        if source.is_empty()
            || (!known_source(&source) && source != "huangdou")
            || source == "yeguo"
        {
            return (None, false);
        }
        out.insert(source, text);
    }
    if out.len() > 32 {
        return (None, false);
    }
    (Some(out), true)
}

/// Go json.Marshal(map[string]string)：键按字节序排序，HTML 转义。
fn marshal_host_map(out: Option<BTreeMap<String, String>>) -> String {
    let Some(map) = out else {
        return "null".to_string();
    };
    let mut s = String::from("{");
    for (i, (k, v)) in map.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&go_quote(k));
        s.push(':');
        s.push_str(&go_quote(v));
    }
    s.push('}');
    s
}

// ---------- PortNativeResolveCacheKey ----------

/// Task 的解码视图（provider.Task，标准 Unmarshal 无自定义逻辑）。
#[derive(Default)]
struct TaskView {
    drama_id: String,
    drama_title: String,
    chapter: Chapter,
    index: i64,
    total: i64,
    out_path: String,
    release_status: String,
    download_quality: i64,
}

/// 解码 Task（标准结构体解码，无 save-and-continue 产出差异——包装层
/// 出错即返回 ERR，解码值不再使用）。嵌套 chapter 的错误路径按 Go
/// errorContext 规则：内层结构体名 + 从根起完整字段路径
/// （"Chapter.chapter.vip"）；chapter 字段本身的错型在 Task 层报
/// （"Task.chapter"）。
fn decode_task(node: &Node, data: &[u8]) -> Result<TaskView, String> {
    let mut t = TaskView::default();
    match node.kind {
        Kind::Null => Ok(t),
        Kind::Object => {
            for (k, v) in &node.obj {
                match k.as_str() {
                    "dramaId" => t.drama_id = decode_string(v, "Task.dramaId")?,
                    "dramaTitle" => t.drama_title = decode_string(v, "Task.dramaTitle")?,
                    "chapter" => {
                        t.chapter = match v.kind {
                            Kind::Null => Chapter::default(),
                            // Go 嵌套结构体错误路径首段是外层结构体名 Task，即 "Task.chapter.xxx"。
                            Kind::Object => decode_chapter(v, data, "Task.chapter")?,
                            _ => {
                                return Err(err_field(v, "Task.chapter", "provider.Chapter"));
                            }
                        }
                    }
                    "index" => t.index = decode_int(v, "Task.index", "int")?,
                    "total" => t.total = decode_int(v, "Task.total", "int")?,
                    "outPath" => t.out_path = decode_string(v, "Task.outPath")?,
                    "releaseStatus" => t.release_status = decode_string(v, "Task.releaseStatus")?,
                    "downloadQuality" => {
                        t.download_quality = decode_int(v, "Task.downloadQuality", "int")?
                    }
                    _ => {}
                }
            }
            Ok(t)
        }
        _ => Err(err_top(node, "provider.Task")),
    }
}

/// nativeResolveCacheKey：默认用分集 VideoURL；云追分集用分集 ID 作稳定
/// 标识（dongpiandi 不在注册表，SplitDramaID 恒失败，分支实际不可达但
/// 保持忠实）；reference 为空返回空串（不缓存）。
fn native_resolve_cache_key(task: &TaskView, quality: i64) -> String {
    let mut reference = task.chapter.video_url.clone();
    if let Some((src, _)) = split_provider_drama_id(&task.chapter.id)
        && (src == "dongpiandi" || src == "yunzhui")
    {
        reference = task.chapter.id.clone();
    }
    if reference.is_empty() {
        return String::new();
    }
    format!("{}|{}|{}|{}", task.drama_id, reference, task.index, quality)
}

// ---------- 端口函数 ----------

/// PortSanitizeProviderHosts：覆盖表 JSON → (marshal, ok)；解码错误以
/// "ERR:"+msg 普通返回（与 Go 包装一致）。
pub fn port_sanitize_provider_hosts(table_json: String) -> Result<Value, String> {
    let node = match parse(table_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(json!([format!("ERR:{e}"), false])),
    };
    // 顶层错型：null 解进 map 是 no-op（保持 nil，不报错）
    if node.kind != Kind::Object && node.kind != Kind::Null {
        return Ok(json!([
            format!("ERR:{}", err_top(&node, "map[string]interface {}")),
            false
        ]));
    }
    let (out, ok) = sanitize_provider_hosts(&node);
    Ok(json!([marshal_host_map(out), ok]))
}

/// PortNativeResolveCacheKey：Task JSON + quality → 缓存键；解码错误以
/// "ERR:"+msg 普通返回。
pub fn port_native_resolve_cache_key(task_json: String, quality: i64) -> Result<Value, String> {
    let node = match parse(task_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(json!(format!("ERR:{e}"))),
    };
    match decode_task(&node, task_json.as_bytes()) {
        Ok(task) => Ok(json!(native_resolve_cache_key(&task, quality))),
        Err(e) => Ok(json!(format!("ERR:{e}"))),
    }
}
