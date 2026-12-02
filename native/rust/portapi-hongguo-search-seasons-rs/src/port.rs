//! Port of `core/provider_hongguo_search_seasons.go` 红果搜索季聚合纯函数集群。
//!
//! 依赖说明：hongguoSearchText / hongguoTitleSearchRank 已在第 32 单元 merge
//! crate 导出，此处 path 依赖直接调用（不重复实现）；NFKC 与 Go unicode.IsPunct
//! 表自 merge crate 复制（其符号为 pub(crate) 不可跨 crate 使用）。

use go_compat::json::{Kind, Node, parse};
use portapi_merge_rs::port::{port_hongguo_search_text, port_hongguo_title_search_rank};
use unicode_normalization::UnicodeNormalization;

/// Go norm.NFKC.String（golang.org/x/text v0.43，Unicode 15.0 表）。
/// 全码点对拍唯一差异 U+A7F1：Go 表有兼容分解 "S" 而 unicode-normalization
/// 无——归一化前单点替换等价（自 merge crate 复制，其符号为 pub(crate)）。
fn go_nfkc(s: &str) -> String {
    if s.contains('\u{A7F1}') {
        return s.replace('\u{A7F1}', "S").nfkc().collect();
    }
    s.nfkc().collect()
}

/// Go unicode.IsPunct 范围表（自 merge crate 机械生成表复制，内联避免外部文件依赖）。
mod punct_table {
    const PUNCT_RANGES: [(u32, u32); 199] = [
    (33, 35),
    (37, 42),
    (44, 47),
    (58, 59),
    (63, 64),
    (91, 93),
    (95, 95),
    (123, 123),
    (125, 125),
    (161, 161),
    (167, 167),
    (171, 171),
    (182, 183),
    (187, 187),
    (191, 191),
    (894, 894),
    (903, 903),
    (1370, 1375),
    (1417, 1418),
    (1470, 1470),
    (1472, 1472),
    (1475, 1475),
    (1478, 1478),
    (1523, 1524),
    (1545, 1546),
    (1548, 1549),
    (1563, 1563),
    (1565, 1567),
    (1642, 1645),
    (1748, 1748),
    (1792, 1805),
    (2039, 2041),
    (2096, 2110),
    (2142, 2142),
    (2404, 2405),
    (2416, 2416),
    (2557, 2557),
    (2678, 2678),
    (2800, 2800),
    (3191, 3191),
    (3204, 3204),
    (3572, 3572),
    (3663, 3663),
    (3674, 3675),
    (3844, 3858),
    (3860, 3860),
    (3898, 3901),
    (3973, 3973),
    (4048, 4052),
    (4057, 4058),
    (4170, 4175),
    (4347, 4347),
    (4960, 4968),
    (5120, 5120),
    (5742, 5742),
    (5787, 5788),
    (5867, 5869),
    (5941, 5942),
    (6100, 6102),
    (6104, 6106),
    (6144, 6154),
    (6468, 6469),
    (6686, 6687),
    (6816, 6822),
    (6824, 6829),
    (6990, 6991),
    (7002, 7008),
    (7037, 7039),
    (7164, 7167),
    (7227, 7231),
    (7294, 7295),
    (7360, 7367),
    (7379, 7379),
    (8208, 8231),
    (8240, 8259),
    (8261, 8273),
    (8275, 8286),
    (8317, 8318),
    (8333, 8334),
    (8968, 8971),
    (9001, 9002),
    (10088, 10101),
    (10181, 10182),
    (10214, 10223),
    (10627, 10648),
    (10712, 10715),
    (10748, 10749),
    (11513, 11516),
    (11518, 11519),
    (11632, 11632),
    (11776, 11822),
    (11824, 11855),
    (11858, 11869),
    (12289, 12291),
    (12296, 12305),
    (12308, 12319),
    (12336, 12336),
    (12349, 12349),
    (12448, 12448),
    (12539, 12539),
    (42238, 42239),
    (42509, 42511),
    (42611, 42611),
    (42622, 42622),
    (42738, 42743),
    (43124, 43127),
    (43214, 43215),
    (43256, 43258),
    (43260, 43260),
    (43310, 43311),
    (43359, 43359),
    (43457, 43469),
    (43486, 43487),
    (43612, 43615),
    (43742, 43743),
    (43760, 43761),
    (44011, 44011),
    (64830, 64831),
    (65040, 65049),
    (65072, 65106),
    (65108, 65121),
    (65123, 65123),
    (65128, 65128),
    (65130, 65131),
    (65281, 65283),
    (65285, 65290),
    (65292, 65295),
    (65306, 65307),
    (65311, 65312),
    (65339, 65341),
    (65343, 65343),
    (65371, 65371),
    (65373, 65373),
    (65375, 65381),
    (65792, 65794),
    (66463, 66463),
    (66512, 66512),
    (66927, 66927),
    (67671, 67671),
    (67871, 67871),
    (67903, 67903),
    (68176, 68184),
    (68223, 68223),
    (68336, 68342),
    (68409, 68415),
    (68505, 68508),
    (68974, 68974),
    (69293, 69293),
    (69328, 69328),
    (69461, 69465),
    (69510, 69513),
    (69703, 69709),
    (69819, 69820),
    (69822, 69825),
    (69952, 69955),
    (70004, 70005),
    (70085, 70088),
    (70093, 70093),
    (70107, 70107),
    (70109, 70111),
    (70200, 70205),
    (70313, 70313),
    (70612, 70613),
    (70615, 70616),
    (70731, 70735),
    (70746, 70747),
    (70749, 70749),
    (70854, 70854),
    (71105, 71127),
    (71233, 71235),
    (71264, 71276),
    (71353, 71353),
    (71484, 71486),
    (71739, 71739),
    (72004, 72006),
    (72162, 72162),
    (72255, 72262),
    (72346, 72348),
    (72350, 72354),
    (72448, 72457),
    (72673, 72673),
    (72769, 72773),
    (72816, 72817),
    (73463, 73464),
    (73539, 73551),
    (73727, 73727),
    (74864, 74868),
    (77809, 77810),
    (92782, 92783),
    (92917, 92917),
    (92983, 92987),
    (92996, 92996),
    (93549, 93551),
    (93847, 93850),
    (94178, 94178),
    (113823, 113823),
    (121479, 121483),
    (124415, 124415),
    (125278, 125279),
];

    pub fn is_punct(c: char) -> bool {
        let cp = c as u32;
        PUNCT_RANGES
            .binary_search_by(|&(lo, hi)| {
                if cp < lo {
                    std::cmp::Ordering::Greater
                } else if cp > hi {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
    }
}

/// Go strings.TrimSpace。
fn trim_space(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

/// hongguoSearchSeasonLimit = 200。
const SEASON_LIMIT: i64 = 200;

/// Go regexp：`第\s*([0-9零〇一二两兩三四五六七八九十百]+)\s*([季部])[\p{P}\s]*$`。
/// Go \s = [\t\n\f\r ]（RE2 展开），按第 30 单元先例改写字符类。
fn season_suffix_re() -> regex::Regex {
    regex::Regex::new(
        r"第[\t\n\f\r ]*([0-9零〇一二两兩三四五六七八九十百]+)[\t\n\f\r ]*([季部])[\p{P}\t\n\f\r ]*$",
    )
    .unwrap()
}

/// 未命中季号的四元组（Go 包装层 strconv.Itoa(0) → "0"）。
fn no_match() -> Vec<String> {
    vec![String::new(), "0".to_string(), String::new(), String::new()]
}

/// Port of `PortHongguoSearchSeason`：返回 [base, number, unit, label]，
/// 未命中季号时 number="0" 且其余为空串。
pub fn port_hongguo_search_season(title: String) -> Result<Vec<String>, String> {
    let title = go_nfkc(trim_space(&title));
    let re = season_suffix_re();
    let Some(caps) = re.captures(&title) else {
        return Ok(no_match());
    };
    let whole = caps.get(0).unwrap();
    let g1 = caps.get(1).unwrap();
    let g2 = caps.get(2).unwrap();
    let base = trim_right_space_punct(&title[..whole.start()]);
    let label = g1.as_str().to_string();
    let unit = g2.as_str().to_string();
    // Go strconv.Atoi：ASCII 数字串解析；溢出/非数字 err != nil 走中文数字路径
    let number = match go_atoi(&label) {
        Some(n) => n,
        None => match parse_chinese_label(&label) {
            Some(n) => n,
            None => return Ok(no_match()),
        },
    };
    if base.is_empty() || !(1..=SEASON_LIMIT).contains(&number) {
        return Ok(no_match());
    }
    Ok(vec![base, number.to_string(), unit, label])
}

/// Go strconv.Atoi（字符集限定为 ASCII 数字；溢出与 Go 一致返回 ErrRange →
/// 调用方走中文数字路径）。
fn go_atoi(s: &str) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    s.parse::<i64>().ok()
}

/// Go hongguoSearchSeason 的中文数字分支（label 非 ASCII 数字或含 十/百）。
fn parse_chinese_label(label: &str) -> Option<i64> {
    if !label.contains('十') && !label.contains('百') {
        let mut number: i64 = 0;
        for r in label.chars() {
            let value = match r {
                '零' | '〇' => 0,
                '一' => 1,
                '二' | '两' | '兩' => 2,
                '三' => 3,
                '四' => 4,
                '五' => 5,
                '六' => 6,
                '七' => 7,
                '八' => 8,
                '九' => 9,
                _ => return None,
            };
            number = number * 10 + value;
            if number > SEASON_LIMIT {
                return None;
            }
        }
        return Some(number);
    }
    // 含 十/百：位值制解析，digit/previous 状态机
    let mut digit: i64 = 0;
    let mut previous: i64 = 1000;
    let mut number: i64 = 0;
    for r in label.chars() {
        let value = match r {
            '零' | '〇' => 0,
            '一' => 1,
            '二' | '两' | '兩' => 2,
            '三' => 3,
            '四' => 4,
            '五' => 5,
            '六' => 6,
            '七' => 7,
            '八' => 8,
            '九' => 9,
            _ => {
                // 十 或 百：位值
                let value = if r == '百' { 100 } else { 10 };
                if value >= previous || digit > 9 {
                    return None;
                }
                number += digit.max(1) * value;
                digit = 0;
                previous = value;
                continue;
            }
        };
        digit = digit * 10 + value;
    }
    number += digit;
    Some(number)
}

/// Go strings.TrimRightFunc(title, unicode.IsSpace || unicode.IsPunct)。
fn trim_right_space_punct(s: &str) -> String {
    s.trim_end_matches(|c: char| c.is_whitespace() || punct_table::is_punct(c))
        .to_string()
}

/// Port of `PortHongguoSearchChineseSeason`：数字转中文季数。
/// 越界索引对齐 Go panic 文案（负索引无长度后缀；正索引带 " with length 10"）。
pub fn port_hongguo_search_chinese_season(number: i64) -> Result<String, String> {
    let digits = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    if number < 0 {
        return Err(format!("runtime error: index out of range [{number}]"));
    }
    if number < 10 {
        return Ok(digits[number as usize].to_string());
    }
    if number >= 100 {
        // Go: string(digits[number/100]) —— number/100 越界即 panic
        let idx = number / 100;
        if idx >= 10 {
            return Err(format!(
                "runtime error: index out of range [{idx}] with length 10"
            ));
        }
        let prefix = format!("{}百", digits[idx as usize]);
        let rest = number % 100;
        if rest == 0 {
            return Ok(prefix);
        }
        let mid = if rest < 10 {
            "零"
        } else if rest < 20 {
            "一"
        } else {
            ""
        };
        let tail = port_hongguo_search_chinese_season(rest)?;
        return Ok(format!("{prefix}{mid}{tail}"));
    }
    // 10..=99
    let mut prefix = String::new();
    if number >= 20 {
        prefix.push(digits[(number / 10) as usize]);
    }
    prefix.push('十');
    if number % 10 != 0 {
        prefix.push(digits[(number % 10) as usize]);
    }
    Ok(prefix)
}

/// Drama 解码所需字段（Go encoding/json 标准结构体解码，仅取参与逻辑的字段）。
#[derive(Default, Debug)]
struct DramaLite {
    title: String,
    name: String,
}

impl DramaLite {
    /// Go Drama.DisplayTitle()。
    fn display_title(&self) -> &str {
        if !trim_space(&self.title).is_empty() {
            return &self.title;
        }
        if !trim_space(&self.name).is_empty() {
            return &self.name;
        }
        "短剧"
    }
}

/// JSON 值的类型词（Go 错误文案用）。
fn kind_word(n: &Node) -> &'static str {
    match n.kind {
        Kind::Null => "null",
        Kind::Bool => "bool",
        Kind::Number => "number",
        Kind::String => "string",
        Kind::Array => "array",
        Kind::Object => "object",
    }
}

/// Drama 的 string 字段（声明序，供大小写折叠匹配取第一个）。
const DRAMA_STRING_FIELDS: [&str; 27] = [
    "id",
    "source",
    "sourceId",
    "title",
    "name",
    "desc",
    "intro",
    "channelName",
    "category",
    "categoryName",
    "category_name",
    "typeName",
    "type_name",
    "sortName",
    "sort_name",
    "remark",
    "score",
    "views",
    "heat",
    "onlineDate",
    "area",
    "year",
    "releaseStatus",
    "contentKind",
    // 以下 any 字段不会错型，但折叠匹配需要名字
    "cover",
    "coverUrl",
    "cover_url",
];

/// Go json.Unmarshal([]byte(json), &dramas)（[]Drama，自定义 UnmarshalJSON）。
/// 错误文案对齐 Go 1.27：语法错误逐字（go-compat parse）；元素非对象报匿名
/// aux 结构体类型；字段错型报 `Go struct field .<json 名> of type <类型>`
/// （自定义 UnmarshalJSON 重置错误路径，无切片下标前缀）。
/// Go 包装层把所有解码错误统一转 "ERR:"+err 普通返回（无 panic 路径），
/// 因此 Err 直接携带完整的 "ERR:..." 文案，由调用点转 Ok 返回。
fn decode_dramas(json_text: &str) -> Result<Vec<DramaLite>, String> {
    let node = parse(json_text.as_bytes()).map_err(|e| format!("ERR:{e}"))?;
    // Go：JSON null 解进切片保持零值（nil 切片），不报错
    if node.kind == Kind::Null {
        return Ok(Vec::new());
    }
    if node.kind != Kind::Array {
        return Err(format!(
            "ERR:json: cannot unmarshal {} into Go value of type []provider.Drama",
            kind_word(&node)
        ));
    }
    let mut out = Vec::new();
    for elem in &node.arr {
        // Go：元素 null 解进结构体保持零值，不报错
        if elem.kind == Kind::Null {
            out.push(DramaLite::default());
            continue;
        }
        if elem.kind != Kind::Object {
            return Err(format!(
                "ERR:json: cannot unmarshal {} into Go value of type struct {{ Actors jsontext.Value \"json:\\\"actors\\\"\"; *provider.alias }}",
                kind_word(elem)
            ));
        }
        match decode_drama(elem) {
            Ok(d) => out.push(d),
            Err(e) => return Err(format!("ERR:{e}")),
        }
    }
    Ok(out)
}

/// 单个 Drama 对象解码（save-and-continue，返回首个字段错误）。
fn decode_drama(obj: &Node) -> Result<DramaLite, String> {
    let mut drama = DramaLite::default();
    let mut first_err: Option<String> = None;
    for (key, value) in &obj.obj {
        let res: Result<(), String> = match key.as_str() {
            "vip" => decode_vip(value),
            "title" => decode_string_field(value, "title", "string").map(|v| drama.title = v),
            "name" => decode_string_field(value, "name", "string").map(|v| drama.name = v),
            "tags" => decode_tags(value),
            "sortMetadata" => decode_sort_metadata(value),
            // actors 自定义解码吞错；any 字段与未知字段无错误
            "actors" | "cover" | "coverUrl" | "cover_url" | "image" | "imageUrl" | "image_url"
            | "img" | "pic" | "picture" | "poster" | "thumb" | "thumbnail" | "totalEpisode"
            | "total_episode" | "chapterCount" | "chapter_count" | "episodeCount"
            | "episode_count" | "total" | "episodes" | "duration" => Ok(()),
            other => {
                // 精确命中其余 string 字段，或大小写折叠命中任一已知字段
                if DRAMA_STRING_FIELDS.contains(&other) {
                    decode_string_field(value, other, "string").map(|_| ())
                } else if let Some(canonical) = fold_match(other) {
                    match canonical {
                        "vip" => decode_vip(value),
                        "tags" => decode_tags(value),
                        "sortMetadata" => decode_sort_metadata(value),
                        _ => decode_string_field(value, canonical, "string").map(|_| ()),
                    }
                } else {
                    Ok(())
                }
            }
        };
        if let Err(e) = res
            && first_err.is_none()
        {
            first_err = Some(e);
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(drama),
    }
}

/// Go json 大小写折叠匹配：忽略 `-`/`_` 后按 Unicode 简单折叠比较，
/// 返回 Drama 字段声明序中第一个命中的 JSON 名。
fn fold_match(key: &str) -> Option<&'static str> {
    let all = [
        "vip",
        "id",
        "source",
        "sourceId",
        "title",
        "name",
        "desc",
        "intro",
        "cover",
        "coverUrl",
        "cover_url",
        "image",
        "imageUrl",
        "image_url",
        "img",
        "pic",
        "picture",
        "poster",
        "thumb",
        "thumbnail",
        "totalEpisode",
        "total_episode",
        "chapterCount",
        "chapter_count",
        "episodeCount",
        "episode_count",
        "total",
        "episodes",
        "duration",
        "channelName",
        "category",
        "categoryName",
        "category_name",
        "typeName",
        "type_name",
        "sortName",
        "sort_name",
        "remark",
        "score",
        "views",
        "heat",
        "onlineDate",
        "area",
        "year",
        "tags",
        "actors",
        "releaseStatus",
        "contentKind",
        "sortMetadata",
    ];
    all.into_iter().find(|field| fold_eq(field, key))
}

/// Go encoding/json 的字段名折叠：去下划线/连字符后逐字节小写比较。
fn fold_eq(a: &str, b: &str) -> bool {
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| *c != '_' && *c != '-')
            .flat_map(|c| c.to_lowercase())
            .collect()
    };
    norm(a) == norm(b)
}

fn decode_string_field(value: &Node, field: &str, ty: &str) -> Result<String, String> {
    match value.kind {
        Kind::String => Ok(value.str_val.clone()),
        Kind::Null => Ok(String::new()),
        _ => Err(format!(
            "json: cannot unmarshal {} into Go struct field .{field} of type {ty}",
            kind_word(value)
        )),
    }
}

fn decode_vip(value: &Node) -> Result<(), String> {
    match value.kind {
        Kind::Bool | Kind::Null => Ok(()),
        _ => Err(format!(
            "json: cannot unmarshal {} into Go struct field .vip of type bool",
            kind_word(value)
        )),
    }
}

fn decode_tags(value: &Node) -> Result<(), String> {
    match value.kind {
        Kind::Null => Ok(()),
        Kind::Array => {
            for (i, elem) in value.arr.iter().enumerate() {
                if elem.kind != Kind::String && elem.kind != Kind::Null {
                    return Err(format!(
                        "json: cannot unmarshal {} into .tags.{i} of type string",
                        kind_word(elem)
                    ));
                }
            }
            Ok(())
        }
        _ => Err(format!(
            "json: cannot unmarshal {} into Go struct field .tags of type []string",
            kind_word(value)
        )),
    }
}

fn decode_sort_metadata(value: &Node) -> Result<(), String> {
    match value.kind {
        Kind::Null => Ok(()),
        Kind::Object => {
            for (key, field) in &value.obj {
                let ok = match key.as_str() {
                    "vipChecked" | "pending" | "coverChecked" => {
                        matches!(field.kind, Kind::Bool | Kind::Null)
                    }
                    "version" => matches!(field.kind, Kind::Number | Kind::Null),
                    // checkedAt 是 time.Time：字符串合法即可，非字符串报错
                    "checkedAt" => matches!(field.kind, Kind::String | Kind::Null),
                    _ => true,
                };
                if !ok {
                    let ty = if key == "version" { "int" } else { "bool" };
                    return Err(format!(
                        "json: cannot unmarshal {} into Go struct field .sortMetadata.{key} of type {ty}",
                        kind_word(field)
                    ));
                }
            }
            Ok(())
        }
        _ => Err(format!(
            "json: cannot unmarshal {} into Go struct field .sortMetadata of type core.SortMetadataState",
            kind_word(value)
        )),
    }
}

/// hongguoSearchSeries 的 Rust 侧形态。
struct SeriesGroup {
    title: String,
    key: String,
    unit: String,
    maximum: i64,
    known: Vec<i64>,
    labels: Vec<(i64, String)>,
}

impl SeriesGroup {
    fn new(title: String, key: String, unit: String) -> Self {
        Self {
            title,
            key,
            unit,
            maximum: 0,
            known: Vec::new(),
            labels: Vec::new(),
        }
    }

    /// Go (*hongguoSearchSeries).add。
    fn add(&mut self, drama: &DramaLite) -> bool {
        let display = drama.display_title().to_string();
        let quad = port_hongguo_search_season(display.clone()).unwrap_or_default();
        let base = quad[0].clone();
        let mut season: i64 = quad[1].parse().unwrap_or(0);
        let unit = quad[2].clone();
        let label = quad[3].clone();
        if season == 0
            && port_hongguo_search_text(drama.display_title().to_string()).unwrap_or_default()
                == self.key
        {
            season = 1;
        } else if season == 0
            || unit != self.unit
            || port_hongguo_search_text(base).unwrap_or_default() != self.key
        {
            return false;
        }
        if !self.known.contains(&season) {
            self.known.push(season);
        }
        self.maximum = self.maximum.max(season);
        if !label.is_empty() {
            if let Some(slot) = self.labels.iter_mut().find(|(s, _)| *s == season) {
                slot.1 = label.clone();
            } else {
                self.labels.push((season, label));
            }
        }
        true
    }
}

/// Go fmt %v 对 []int 的输出：[1 2 3]。
fn go_int_slice(v: &[i64]) -> String {
    format!(
        "[{}]",
        v.iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    )
}

/// Go fmt %v 对 []string 的输出：[a b c]。
fn go_str_slice(v: &[String]) -> String {
    format!("[{}]", v.join(" "))
}

/// Port of `PortHongguoSearchSeriesGroups`：返回不完整季组的序列化结果
/// （每行 title|key|unit|known|labels|maximum，与包装层 fmt 口径一致）。
pub fn port_hongguo_search_series_groups(
    keyword: String,
    dramas_json: String,
) -> Result<String, String> {
    // Go 包装层把解码错误转 "ERR:"+err 普通返回（非 panic），这里转 Ok
    let dramas = match decode_dramas(&dramas_json) {
        Ok(d) => d,
        Err(message) => return Ok(message),
    };
    // 关键词本身带季号 → 不聚合
    let kw_quad = port_hongguo_search_season(keyword.clone())?;
    if kw_quad[1].parse::<i64>().unwrap_or(0) > 0 {
        return Ok(String::new());
    }
    let query = port_hongguo_search_text(keyword)?;
    let mut groups: Vec<SeriesGroup> = Vec::new();
    let mut by_key: Vec<String> = Vec::new();
    for drama in &dramas {
        let display = drama.display_title().to_string();
        let quad = port_hongguo_search_season(display)?;
        let base = quad[0].clone();
        let season: i64 = quad[1].parse().unwrap_or(0);
        let unit = quad[2].clone();
        let key = port_hongguo_search_text(base.clone())?;
        if season == 0 || !key.contains(&query) {
            continue;
        }
        let group_key = format!("{key}:{unit}");
        if !by_key.contains(&group_key) {
            by_key.push(group_key);
            groups.push(SeriesGroup::new(base, key, unit));
        }
    }
    for group in groups.iter_mut() {
        for drama in &dramas {
            group.add(drama);
        }
    }
    let mut incomplete: Vec<&SeriesGroup> = groups
        .iter()
        .filter(|g| g.known.len() >= 2 && (g.known.len() as i64) < g.maximum)
        .collect();
    // sort.SliceStable：rank 升序，再按已知季数降序
    incomplete.sort_by(|l, r| {
        let lr = port_hongguo_title_search_rank(l.title.clone(), query.clone()).unwrap_or(0);
        let rr = port_hongguo_title_search_rank(r.title.clone(), query.clone()).unwrap_or(0);
        if lr != rr {
            return lr.cmp(&rr);
        }
        r.known.len().cmp(&l.known.len())
    });
    let mut out = Vec::new();
    for g in incomplete {
        let mut known = g.known.clone();
        known.sort_unstable();
        let mut labels: Vec<String> = g.labels.iter().map(|(s, l)| format!("{s}={l}")).collect();
        labels.sort();
        out.push(format!(
            "{}|{}|{}|{}|{}|{}",
            g.title,
            g.key,
            g.unit,
            go_int_slice(&known),
            go_str_slice(&labels),
            g.maximum
        ));
    }
    Ok(out.join("\n"))
}

/// Port of `PortHongguoSearchSeriesNextQuery`：Go 包装层把 seriesJSON 解进
/// hongguoSearchSeries——其字段全部未导出，encoding/json 静默跳过，series 恒为
/// 零值（maximum=0），循环不执行恒返回 ""。仅语法/顶层错型产生 ERR。
pub fn port_hongguo_search_series_next_query(
    series_json: String,
    attempted_json: String,
) -> Result<String, String> {
    // Go 包装层把解码错误统一转 "ERR:"+err 普通返回（非 panic）；解码顺序 series 在前。
    // JSON null 解进结构体/map 保持零值不报错。
    let node = match parse(series_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    if node.kind != Kind::Object && node.kind != Kind::Null {
        return Ok(format!(
            "ERR:json: cannot unmarshal {} into Go value of type core.hongguoSearchSeries",
            kind_word(&node)
        ));
    }
    // attempted 是 map[string]bool：语法/错型同样报错（解码顺序在 series 之后）
    let attempted = match parse(attempted_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    if attempted.kind != Kind::Object && attempted.kind != Kind::Null {
        return Ok(format!(
            "ERR:json: cannot unmarshal {} into Go value of type map[string]bool",
            kind_word(&attempted)
        ));
    }
    // map 值错型：Go 报 `Go struct field .<键> of type bool`（null 合法，保持零值）
    if attempted.kind == Kind::Object {
        for (key, value) in &attempted.obj {
            if !matches!(value.kind, Kind::Bool | Kind::Null) {
                return Ok(format!(
                    "ERR:json: cannot unmarshal {} into Go struct field .{key} of type bool",
                    kind_word(value)
                ));
            }
        }
    }
    Ok(String::new())
}
