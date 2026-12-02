//! The Rust port of `provider/portapi_models.go`（数据模型集群）。
//!
//! 语义对齐说明（按 go1.27 源码 + 沙箱真实 Go 运行逐项验证）：
//! - JSON 入参按 Go encoding/json 解码：语法错误消息逐字节一致
//!   （对齐层在共享 crate go-compat::json）；
//! - 结构体解码按 Drama/Chapter/SortMetadataState 的 json 标签做类型检查，
//!   类型错误消息与 Go 一致（对齐层在共享 crate go-compat::gostruct）。
//!   models.go 的 UnmarshalJSON 走 aux 匿名结构体，错误里的字段路径以「.」
//!   开头（如 `.vip`）；[]Chapter 元素路径形如 `.0.vip`；
//! - Go 包装的错误路径：PortDisplayTitle / PortChapterEpisodeString 解码失败
//!   返回零值（空串 / fallback），PortUnmarshalDrama / PortSortChapters 把
//!   Go 错误消息原样返回；
//! - 返回 JSON 按 Go json.Marshal：字段按结构体声明序、omitempty、any 字段
//!   数字经 float64 往返、对象键排序、HTML 转义（go-compat::json）；
//! - EpisodeString 的数字语义（实测）：纯整数字面量走 int 路径；其余数字走
//!   float64 路径（1e2→"100" 实际经 float 路径；int64 字段收 1e2 反而报错）；
//!   float 溢出（1e400）解码失败 → fallback。

#![forbid(unsafe_code)]

use go_compat::gostruct::{
    Chapter, decode_chapter, decode_drama, episode_string, err_top, marshal_chapter, marshal_drama,
};
use go_compat::json::{Kind, parse};
use go_compat::stdlib::{collapse_spaces, unescape_html};
use regex::Regex;
use std::sync::OnceLock;

// ---------- 端口函数 ----------

fn sanitize_html_tags() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<[^>]+>").expect("valid regex"))
}

/// Go: SanitizeText —— 剥 HTML 标签 + 解实体 + U+00A0 归一 + 折叠空白。
pub fn port_sanitize_text(s: String) -> Result<String, String> {
    if s.is_empty() {
        return Ok(s);
    }
    let s = sanitize_html_tags().replace_all(&s, "").into_owned();
    let s = unescape_html(&s);
    let s = s.replace('\u{00a0}', " ");
    Ok(collapse_spaces(&s))
}

/// PortDisplayTitle：解码失败按 Go 包装返回空串。
pub fn port_display_title(drama_json: String) -> Result<String, String> {
    let node = match parse(drama_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok(String::new()),
    };
    let (d, err) = decode_drama(&node, "");
    if err.is_some() {
        return Ok(String::new());
    }
    if !d.title.trim().is_empty() {
        return Ok(d.title);
    }
    if !d.name.trim().is_empty() {
        return Ok(d.name);
    }
    Ok("短剧".to_string())
}

/// PortUnmarshalDrama：解码错误原样返回 Go 消息；成功输出 Marshal 结果。
pub fn port_unmarshal_drama(data: String) -> Result<String, String> {
    let node = parse(data.as_bytes())?;
    let (d, err) = decode_drama(&node, "");
    if let Some(e) = err {
        return Err(e);
    }
    Ok(marshal_drama(&d))
}

/// PortChapterEpisodeString：解码失败按 Go 包装返回空串。
pub fn port_chapter_episode_string(chapter_json: String, fallback: i64) -> Result<String, String> {
    let node = match parse(chapter_json.as_bytes()) {
        Ok(n) => n,
        Err(_) => return Ok(String::new()),
    };
    let c = match decode_chapter(&node, chapter_json.as_bytes(), "Chapter") {
        Ok(c) => c,
        Err(_) => return Ok(String::new()),
    };
    Ok(episode_string(&c, fallback))
}

/// Go: ChapterID —— source 不裁剪，其余两段 TrimSpace。
fn chapter_id(source: &str, source_id: &str, chapter_key: &str) -> String {
    format!("{}:{}:{}", source, source_id.trim(), chapter_key.trim())
}

/// Go: Truncate —— TrimSpace 后按 rune 截断，超长补「...」。
fn truncate(s: &str, n: usize) -> String {
    let s = s.trim();
    let runes: Vec<char> = s.chars().collect();
    if runes.len() <= n {
        return s.to_string();
    }
    let cut: String = runes[..n].iter().collect();
    format!("{cut}...")
}

/// PortNewChapter：组装章节并输出 Marshal JSON（无错误路径）。
pub fn port_new_chapter(
    source: String,
    source_id: String,
    number: i64,
    title: String,
    video_url: String,
    page_url: String,
    referer: String,
) -> Result<String, String> {
    let number = if number <= 0 { 1 } else { number };
    let mut title = title;
    if title.trim().is_empty() {
        title = format!("第{number}集");
    }
    let c = Chapter {
        vip: false,
        id: chapter_id(&source, &source_id, &number.to_string()),
        source,
        title: truncate(&title, 256),
        video_url,
        current_episode: None,
        current_episode_raw: number.to_string(),
        media_size: 0,
        page_url,
        referer,
        vertical: None,
    };
    Ok(marshal_chapter(&c))
}

/// PortSortChapters：解码 []Chapter → 稳定排序 → Marshal 数组。
pub fn port_sort_chapters(chapters_json: String) -> Result<String, String> {
    let node = parse(chapters_json.as_bytes())?;
    let chapters: Vec<Chapter> = match node.kind {
        Kind::Null => Vec::new(),
        Kind::Array => {
            let mut out = Vec::with_capacity(node.arr.len());
            for (i, e) in node.arr.iter().enumerate() {
                // Go 实测：切片元素的类型错误路径为 ".0.vip"（结构体名为空）
                out.push(decode_chapter(
                    e,
                    chapters_json.as_bytes(),
                    &format!(".{i}"),
                )?);
            }
            out
        }
        _ => return Err(err_top(&node, "[]provider.Chapter")),
    };
    // sort.SliceStable：键 = Atoi(EpisodeString(i+1))，解析失败按 0
    let mut indexed: Vec<(usize, &Chapter)> = chapters.iter().enumerate().collect();
    indexed.sort_by_key(|(i, c)| {
        let key = episode_string(c, (*i + 1) as i64);
        key.parse::<i64>().unwrap_or(0)
    });
    let parts: Vec<String> = indexed.iter().map(|(_, c)| marshal_chapter(c)).collect();
    Ok(format!("[{}]", parts.join(",")))
}

/// PortRawEpisode：n ≤ 0 归一为 1，输出数字字面量。
pub fn port_raw_episode(n: i64) -> Result<String, String> {
    let n = if n <= 0 { 1 } else { n };
    Ok(n.to_string())
}
