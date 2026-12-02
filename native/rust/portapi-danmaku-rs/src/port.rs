//! The Rust port of `core/portapi_danmaku.go`（弹幕表情替换与安全截断）。

#![forbid(unsafe_code)]

use regex::Regex;
use std::sync::OnceLock;

/// Go: danmakuEmoji 映射表（55 条，与 Go 源逐一对应）。
fn danmaku_emoji() -> &'static [(&'static str, &'static str)] {
    static MAP: OnceLock<Vec<(&'static str, &'static str)>> = OnceLock::new();
    MAP.get_or_init(|| {
        vec![
            ("[笑哭]", "😂"),
            ("[大笑]", "😆"),
            ("[微笑]", "🙂"),
            ("[呲牙]", "😁"),
            ("[偷笑]", "🤭"),
            ("[捂脸]", "🤦"),
            ("[害羞]", "😊"),
            ("[调皮]", "😜"),
            ("[爱慕]", "😍"),
            ("[色]", "😍"),
            ("[酷]", "😎"),
            ("[白眼]", "🙄"),
            ("[抠鼻]", "🤨"),
            ("[鄙视]", "😒"),
            ("[思考]", "🤔"),
            ("[什么]", "🤔"),
            ("[惊讶]", "😲"),
            ("[尴尬]", "😅"),
            ("[汗]", "😅"),
            ("[闭嘴]", "🤐"),
            ("[嘘]", "🤫"),
            ("[困]", "😴"),
            ("[睡]", "😴"),
            ("[哈欠]", "🥱"),
            ("[流泪]", "😢"),
            ("[大哭]", "😭"),
            ("[委屈]", "🥺"),
            ("[可怜]", "🥺"),
            ("[没看够]", "🥺"),
            ("[抓狂]", "😫"),
            ("[发怒]", "😡"),
            ("[吐]", "🤮"),
            ("[打脸]", "🤦"),
            ("[灵光一闪]", "💡"),
            ("[赞]", "👍"),
            ("[强]", "👍"),
            ("[给力]", "👍"),
            ("[弱]", "👎"),
            ("[鼓掌]", "👏"),
            ("[ok]", "👌"),
            ("[胜利]", "✌️"),
            ("[耶]", "✌️"),
            ("[奋斗]", "💪"),
            ("[加油]", "💪"),
            ("[威武]", "💪"),
            ("[抱抱]", "🤗"),
            ("[比心]", "🫰"),
            ("[心]", "❤️"),
            ("[爱心]", "❤️"),
            ("[送花]", "🌹"),
            ("[玫瑰]", "🌹"),
            ("[鲜花]", "💐"),
            ("[钱]", "💰"),
            ("[狗头]", "🐶"),
            ("[doge]", "🐶"),
        ]
    })
}

/// Go: danmakuShortcode = `\[[^\[\]\s]{1,10}\]`
fn danmaku_shortcode() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[[^\[\]\s]{1,10}\]").expect("valid regex"))
}

fn danmaku_emoji_modifier(r: char) -> bool {
    r == '\u{fe0f}' || r == '\u{fe0e}'
}

fn danmaku_emoji_joiner(r: char) -> bool {
    r == '\u{200d}'
}

/// Go: expandDanmakuEmoji —— 把 [xx] 短代码替换为表情，未命中原样保留。
pub fn port_expand_danmaku_emoji(text: String) -> Result<String, String> {
    if !text.contains('[') {
        return Ok(text);
    }
    let map = danmaku_emoji();
    Ok(danmaku_shortcode()
        .replace_all(&text, |caps: &regex::Captures| {
            let token = caps.get(0).map(|m| m.as_str()).unwrap_or("");
            let lowered = token.to_lowercase();
            map.iter()
                .find(|(k, _)| *k == lowered.as_str())
                .map(|(_, v)| v.to_string())
                .unwrap_or_else(|| token.to_string())
        })
        .into_owned())
}

/// Go: trimDanmakuText —— 按字符数截断，回退表情修饰符与连接符避免截半。
/// Go 侧 limit 为负或越界切片会 panic，这里同样返回 Err。
pub fn port_trim_danmaku_text(text: String, limit: i64) -> Result<String, String> {
    let runes: Vec<char> = text.chars().collect();
    if runes.len() as i64 <= limit {
        return Ok(text);
    }
    if limit < 0 || limit > runes.len() as i64 {
        return Err("out of range".to_string());
    }
    let mut cut = limit as usize;
    while cut > 0 {
        let mut retreat = false;
        if cut < runes.len() && danmaku_emoji_modifier(runes[cut]) {
            cut -= 1;
            retreat = true;
        }
        if cut > 0 && danmaku_emoji_joiner(runes[cut - 1]) {
            cut -= 1;
            retreat = true;
        }
        if !retreat {
            break;
        }
    }
    Ok(runes[..cut].iter().collect())
}
