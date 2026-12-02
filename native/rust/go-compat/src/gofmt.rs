//! Go fmt.Sprint 的 any 渲染对齐（UseNumber 解码世界）：
//! nil→"<nil>"、bool、json.Number→字面量、string、float64→'g' 最短
//! （exp<-4 或 exp>=6 用 e、指数至少两位）、slice→"[a b c]"、map→"map[k:v]"（键字节序）。

use crate::json::{Kind, Node, go_quote};

/// strconv.FormatFloat(f, 'g', -1, 64) 的最短 'g'（Go fmt %v 的 float64 形态）：
/// 十进制最短往返；exp<-4 或 exp>=6 时用 e 记法，指数至少两位。
pub fn go_g_format(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_string();
    }
    if f.is_infinite() {
        return if f > 0.0 { "+Inf" } else { "-Inf" }.to_string();
    }
    // Rust Display 与 Go 最短十进制数字串一致（均无指数记法）。
    let shortest = format!("{f}");
    let (sign, digits) = split_sign(&shortest);
    let (exp, first) = decimal_exponent(&digits);
    if exp < -4 || exp >= 6 {
        let mantissa = mantissa_digits(&digits, first);
        let sign_e = if exp < 0 { '-' } else { '+' };
        format!("{sign}{mantissa}e{sign_e}{:02}", exp.abs())
    } else {
        shortest
    }
}

/// 十进制数字串（无符号、无指数）→ (十进制指数, 首个有效数字下标)。
/// 值 = d.ddd × 10^exp；全零时 exp=0。
fn decimal_exponent(digits: &str) -> (i32, usize) {
    let (int_part, frac_part) = match digits.split_once('.') {
        Some((i, f)) => (i, f),
        None => (digits, ""),
    };
    let all = format!("{int_part}{frac_part}");
    let dp = int_part.len() as i32; // 小数点相对数字串起点的位置
    match all.bytes().position(|b| b != b'0') {
        Some(first) => (dp - 1 - first as i32, first),
        None => (0, all.len()),
    }
}

fn split_sign(s: &str) -> (String, String) {
    if let Some(rest) = s.strip_prefix('-') {
        ("-".to_string(), rest.to_string())
    } else if let Some(rest) = s.strip_prefix('+') {
        (String::new(), rest.to_string())
    } else {
        (String::new(), s.to_string())
    }
}

/// 'e' 形态的尾数：d.ddd（从首个有效数字起取最短往返数字，去尾零）。
fn mantissa_digits(digits: &str, first: usize) -> String {
    let (int_part, frac_part) = match digits.split_once('.') {
        Some((i, f)) => (i, f),
        None => (digits, ""),
    };
    let all = format!("{int_part}{frac_part}");
    let sig = all[first..].trim_end_matches('0');
    let sig = if sig.is_empty() { "0" } else { sig };
    if sig.len() == 1 {
        sig.to_string()
    } else {
        format!("{}.{}", &sig[..1], &sig[1..])
    }
}

/// Go fmt.Sprint(any)（UseNumber 世界）：数字按 json.Number 字面量输出。
pub fn sprint_any(node: &Node) -> String {
    match node.kind {
        Kind::Null => "<nil>".to_string(),
        Kind::Bool => {
            if node.bool_val {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Kind::Number => node.lit.clone(),
        Kind::String => node.str_val.clone(),
        Kind::Array => {
            let items: Vec<String> = node.arr.iter().map(sprint_any).collect();
            format!("[{}]", items.join(" "))
        }
        Kind::Object => {
            // Go map 渲染按键字节序排序；重复键后者覆盖。
            let mut entries: Vec<(String, String)> = Vec::new();
            for (k, v) in &node.obj {
                let rendered = sprint_any(v);
                if let Some(existing) = entries.iter_mut().find(|(ek, _)| ek == k) {
                    existing.1 = rendered;
                } else {
                    entries.push((k.clone(), rendered));
                }
            }
            entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            let parts: Vec<String> = entries
                .into_iter()
                .map(|(k, v)| format!("{}:{}", go_quote(&k), v))
                .collect();
            format!("map[{}]", parts.join(" "))
        }
    }
}
