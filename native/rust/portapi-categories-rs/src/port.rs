#![forbid(unsafe_code)]

use go_compat::gostruct::{decode_string, err_elem, err_top};
use go_compat::json::{Kind, Node, go_quote, parse};
use portapi_duanju_rs::port::{port_is_duanju_provider_source, port_valid_duanju_category};
use serde_json::{Value, json};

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
/// TrimSpace 原值（保留大小写，第 50 单元实测语义）。
fn canonical(source: &str) -> String {
    let trimmed = go_trim(source);
    let key = trimmed.to_lowercase();
    match ALIAS_TABLE.iter().find(|(a, _)| *a == key) {
        Some((_, c)) => c.to_string(),
        None => trimmed.to_string(),
    }
}

// ---------- PortNormalizeNativeSort ----------

/// normalizeNativeSort：归一化客户端排序枚举名（heat/views/date）。
/// 仅白名单内的值参与缓存键与服务端请求，空串与其他值一律视为源站顺序。
fn normalize_native_sort(sort: &str) -> String {
    match go_trim(sort).to_lowercase().as_str() {
        "heat" | "views" | "date" => go_trim(sort).to_lowercase(),
        _ => String::new(),
    }
}

// ---------- PortNativeCatalogKey ----------

/// nativeCatalogKey：canonical(源) + 可选分类 + 可选排序拼缓存键。
/// sort 为原始入参（调用方负责先归一化），非空即追加 sort: 段。
fn native_catalog_key(source: &str, category: &str, sort: &str) -> String {
    let source = canonical(source);
    let mut key = source;
    let category = go_trim(category);
    if !category.is_empty() {
        key.push('|');
        key.push_str(category);
    }
    if !sort.is_empty() {
        key.push_str("|sort:");
        key.push_str(sort);
    }
    key
}

// ---------- PortValidNativeCategory ----------

/// moduleDeclaresCapability：录制进程无 JS 模块注册，恒 false
/// （与 Go 录制环境一致；模块接管分支因此不可达，仍保持忠实实现）。
fn module_declares_capability(_source: &str, _capability: &str) -> bool {
    false
}

/// huangdouModuleCategoryPattern：`^f\|[0-9]{1,10}\|[a-z:._-]{0,32}\|[a-z0-9:._-]{0,32}$`
/// 手写字节级扫描对齐 Go regexp（ASCII 字符类，无 Unicode 语义差异）。
fn huangdou_module_category_pattern(s: &str) -> bool {
    let b = s.as_bytes();
    // "f|"
    if b.len() < 2 || b[0] != b'f' || b[1] != b'|' {
        return false;
    }
    let mut i = 2;
    // [0-9]{1,10}
    let start = i;
    while i < b.len() && b[i].is_ascii_digit() && i - start < 10 {
        i += 1;
    }
    if i == start || i - start > 10 {
        return false;
    }
    // 两位 `|` 分隔段：[a-z:._-]{0,32} 与 [a-z0-9:._-]{0,32}，逐段解析
    for seg_index in 0..2 {
        if seg_index == 0 {
            if i >= b.len() || b[i] != b'|' {
                return false;
            }
            i += 1;
            let start = i;
            while i < b.len()
                && (b[i].is_ascii_lowercase() || matches!(b[i], b':' | b'.' | b'_' | b'-'))
                && i - start < 32
            {
                i += 1;
            }
            if i - start > 32 {
                return false;
            }
        } else {
            if i >= b.len() || b[i] != b'|' {
                return false;
            }
            i += 1;
            let start = i;
            while i < b.len()
                && (b[i].is_ascii_lowercase()
                    || b[i].is_ascii_digit()
                    || matches!(b[i], b':' | b'.' | b'_' | b'-'))
                && i - start < 32
            {
                i += 1;
            }
            if i - start > 32 {
                return false;
            }
        }
    }
    i == b.len()
}

/// validNativeCategory：分类 id 通用校验。黄豆模块接管分支在录制环境
/// 不可达（module_declares_capability 恒 false），保持忠实实现；
/// cloudfront 拒绝带首尾空白的分类；短剧族源走 core.validDuanjuCategory
/// （复用第 39 单元移植，module_catalog=false 即其通用路径）。
fn valid_native_category(source: &str, category: &str) -> bool {
    if category.is_empty() {
        return true;
    }
    if source == "huangdou" && module_declares_capability(source, "catalog") {
        return category == "@new"
            || category == "@hot"
            || huangdou_module_category_pattern(category);
    }
    // Go len(category) 按字节计
    if category.len() > 128 || category.contains(['|', '/', '\\', '\0', '\r', '\n']) {
        return false;
    }
    if source == "cloudfront" {
        return go_trim(category) == category;
    }
    if port_is_duanju_provider_source(source.to_string()).unwrap_or(false) {
        // core.validDuanjuCategory（source_constants.go 版）：内部 canonical 后
        // 按源分派；module_catalog=false 与录制环境一致。
        return port_valid_duanju_category(source.to_string(), category.to_string(), false)
            .unwrap_or(false);
    }
    false
}

// ---------- PortFilterDuanjuCategories ----------

/// CatalogCategory 的解码视图（provider.CatalogCategory，标准 Unmarshal）。
#[derive(Default)]
struct CatalogCategoryView {
    id: String,
    name: String,
}

/// 解码单个 CatalogCategory（切片元素内）：字段错误路径带前导点与元素
/// 下标（"Go struct field .0.id"，第 44/47 单元实测规则）；元素非对象报
/// ".{i} of type provider.CatalogCategory"；null 元素零值不报错。
/// 字段匹配按 Go json 逐键规则：每个键先精确匹配（tag id/name），未命中
/// 再大小写折叠；键按文档序处理，后键覆盖前键（实测 {"id":"a","ID":"b"} → b）。
fn decode_catalog_category(node: &Node, index: usize) -> Result<CatalogCategoryView, String> {
    let mut c = CatalogCategoryView::default();
    match node.kind {
        Kind::Null => Ok(c),
        Kind::Object => {
            let id_path = format!(".{index}.id");
            let name_path = format!(".{index}.name");
            for (k, v) in &node.obj {
                if k == "id" || k.eq_ignore_ascii_case("id") {
                    c.id = decode_string(v, &id_path)?;
                } else if k == "name" || k.eq_ignore_ascii_case("name") {
                    c.name = decode_string(v, &name_path)?;
                }
            }
            Ok(c)
        }
        _ => Err(err_elem(
            node,
            &format!(".{index}"),
            "provider.CatalogCategory",
        )),
    }
}

/// 解码 []CatalogCategory：顶层 null → nil；非数组报错；元素错误首错返回
/// （Go saveError 继续解码但包装层只看错误）。
fn decode_categories(node: &Node) -> Result<Vec<CatalogCategoryView>, String> {
    match node.kind {
        Kind::Null => Ok(Vec::new()),
        Kind::Array => {
            let mut out = Vec::with_capacity(node.arr.len());
            for (i, v) in node.arr.iter().enumerate() {
                out.push(decode_catalog_category(v, i)?);
            }
            Ok(out)
        }
        _ => Err(err_top(node, "[]provider.CatalogCategory")),
    }
}

/// filterDuanjuCategories：去掉与预置「全部」重复（空 id）及自身重复的
/// 分类项；名称缺失退回 id。filtered 恒 make(...) 非 nil → 空表输出 "[]"。
fn filter_duanju_categories(categories: &[CatalogCategoryView]) -> Vec<CatalogCategoryView> {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    seen.insert(String::new());
    let mut filtered = Vec::with_capacity(categories.len());
    for category in categories {
        let id = go_trim(&category.id).to_string();
        if id.is_empty() || seen.contains(&id) {
            continue;
        }
        seen.insert(id.clone());
        let mut name = go_trim(&category.name).to_string();
        if name.is_empty() {
            name = id.clone();
        }
        filtered.push(CatalogCategoryView { id, name });
    }
    filtered
}

/// json.Marshal([]CatalogCategory)：字段声明序（id,name）+ HTML 转义；
/// filtered 恒非 nil，输出至少 "[]"。
fn marshal_categories(filtered: &[CatalogCategoryView]) -> String {
    let mut s = String::from("[");
    for (i, c) in filtered.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str("{\"id\":");
        s.push_str(&go_quote(&c.id));
        s.push_str(",\"name\":");
        s.push_str(&go_quote(&c.name));
        s.push('}');
    }
    s.push(']');
    s
}

// ---------- 端口函数 ----------

/// PortNormalizeNativeSort：排序枚举归一化。
pub fn port_normalize_native_sort(sort: String) -> Result<Value, String> {
    Ok(json!(normalize_native_sort(&sort)))
}

/// PortNativeCatalogKey：目录缓存键拼接。
pub fn port_native_catalog_key(
    source: String,
    category: String,
    sort: String,
) -> Result<Value, String> {
    Ok(json!(native_catalog_key(&source, &category, &sort)))
}

/// PortValidNativeCategory：分类 id 校验。
pub fn port_valid_native_category(source: String, category: String) -> Result<Value, String> {
    Ok(json!(valid_native_category(&source, &category)))
}

/// PortFilterDuanjuCategories：分类列表 JSON → 过滤后 JSON；解码错误以
/// "ERR:"+msg 普通返回（与 Go 包装一致）。
pub fn port_filter_duanju_categories(categories_json: String) -> Result<Value, String> {
    let node = match parse(categories_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(json!(format!("ERR:{e}"))),
    };
    match decode_categories(&node) {
        Ok(categories) => Ok(json!(marshal_categories(&filter_duanju_categories(
            &categories
        )))),
        Err(e) => Ok(json!(format!("ERR:{e}"))),
    }
}
