//! Go time.Time（RFC3339）的最小对齐层。
//!
//! Go 的 time.Time JSON 解码/输出有方言细节：错误消息按布局元素逐段报告、
//! Marshal 输出 RFC3339 纳秒（小数去尾零）、UTC 打 Z、零值为
//! "0001-01-01T00:00:00Z"。这里只对齐迁移单元用到的路径。

/// 解析 RFC3339 时间戳 → (epoch 秒, 纳秒, 偏移秒)。失败给 Go 风格错误。
pub fn parse_rfc3339(s: &str) -> Result<(i64, u32, i32), String> {
    let bad = |rest: &str, elem: &str| {
        format!(
            "parsing time \"{s}\" as \"2006-01-02T15:04:05Z07:00\": cannot parse \"{rest}\" as \"{elem}\""
        )
    };
    let b = s.as_bytes();
    let digits = |slice: &[u8]| slice.iter().all(|c| c.is_ascii_digit());
    if b.len() < 20
        || !digits(&b[0..4])
        || b[4] != b'-'
        || !digits(&b[5..7])
        || b[7] != b'-'
        || !digits(&b[8..10])
        || (b[10] != b'T' && b[10] != b't')
        || !digits(&b[11..13])
        || b[13] != b':'
        || !digits(&b[14..16])
        || b[16] != b':'
        || !digits(&b[17..19])
    {
        // 尽力定位第一个不合段的元素（Go 的错误元素名随位置变化）
        if b.len() < 4 || !digits(&b[0..4]) {
            return Err(bad(s, "2006"));
        }
        if b.len() < 10 || !digits(&b[5..7]) || b[4] != b'-' {
            return Err(bad(&s[4.min(s.len())..], "01"));
        }
        return Err(bad(&s[8.min(s.len())..], "15"));
    }
    let year: i64 = s[0..4].parse().unwrap_or(0);
    let month: u32 = s[5..7].parse().unwrap_or(0);
    let day: u32 = s[8..10].parse().unwrap_or(0);
    let hour: u32 = s[11..13].parse().unwrap_or(0);
    let min: u32 = s[14..16].parse().unwrap_or(0);
    let sec: u32 = s[17..19].parse().unwrap_or(0);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 59 {
        return Err(bad(s, "2006"));
    }
    let mut idx = 19;
    let mut nanos: u32 = 0;
    if idx < b.len() && b[idx] == b'.' {
        let frac_start = idx + 1;
        let mut j = frac_start;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j == frac_start {
            return Err(bad(&s[idx..], "0"));
        }
        let digits_str = &s[frac_start..j.min(frac_start + 9)];
        let mut val: u32 = digits_str.parse().unwrap_or(0);
        let mut scale = 9 - digits_str.len();
        while scale > 0 {
            val *= 10;
            scale -= 1;
        }
        nanos = val;
        idx = j;
    }
    // 时区：Z 或 ±HH:MM（RFC3339 必须带时区）
    let offset: i32 = if idx < b.len() && (b[idx] == b'Z' || b[idx] == b'z') {
        idx += 1;
        0
    } else if idx + 6 <= b.len()
        && (b[idx] == b'+' || b[idx] == b'-')
        && digits(&b[idx + 1..idx + 3])
        && b[idx + 3] == b':'
        && digits(&b[idx + 4..idx + 6])
    {
        let sign = if b[idx] == b'-' { -1 } else { 1 };
        let oh: i32 = s[idx + 1..idx + 3].parse().unwrap_or(0);
        let om: i32 = s[idx + 4..idx + 6].parse().unwrap_or(0);
        idx += 6;
        sign * (oh * 3600 + om * 60)
    } else {
        return Err(bad(&s[idx.min(s.len())..], "Z07:00"));
    };
    if idx != b.len() {
        return Err(bad(&s[idx..], "Z07:00"));
    }
    // 平凡日期 → epoch 秒（仅用于归一化输出；Go time 内部同样换算）
    let days = days_from_civil(year, month, day);
    let secs = days * 86400 + (hour as i64) * 3600 + (min as i64) * 60 + sec as i64 - offset as i64;
    Ok((secs, nanos, offset))
}

/// 天数换算（Howard Hinnant 算法）。
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = ((m + 9) % 12) as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

/// epoch 秒 → (y, m, d)（Howard Hinnant 逆变换）。
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// time.Time 的 Marshal 输出：RFC3339 纳秒（小数去尾零），UTC 打 Z。
pub fn format_rfc3339(secs: i64, nanos: u32, offset: i32) -> String {
    let local = secs + offset as i64;
    let days = local.div_euclid(86400);
    let rem = local.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let mut out = format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}");
    if nanos > 0 {
        let mut frac = format!("{nanos:09}");
        while frac.ends_with('0') {
            frac.pop();
        }
        out.push('.');
        out.push_str(&frac);
    }
    if offset == 0 {
        out.push('Z');
    } else {
        let sign = if offset < 0 { '-' } else { '+' };
        let abs = offset.abs();
        out.push_str(&format!("{sign}{:02}:{:02}", abs / 3600, (abs % 3600) / 60));
    }
    out
}

/// Go time.Parse("2006-01-02", s)：严格 4-2-2 位数字，月 1-12、日按当月
/// 天数（含闰年）校验；仅成败判定处使用。
pub fn parse_go_date(s: &str) -> Result<(i64, u32, u32), String> {
    let b = s.as_bytes();
    if b.len() != 10
        || !b[0..4].iter().all(|c| c.is_ascii_digit())
        || b[4] != b'-'
        || !b[5..7].iter().all(|c| c.is_ascii_digit())
        || b[7] != b'-'
        || !b[8..10].iter().all(|c| c.is_ascii_digit())
    {
        return Err(format!(
            "parsing time \"{s}\" as \"2006-01-02\": cannot parse"
        ));
    }
    let year: i64 = s[0..4].parse().unwrap_or(0);
    let month: u32 = s[5..7].parse().unwrap_or(0);
    let day: u32 = s[8..10].parse().unwrap_or(0);
    if !(1..=12).contains(&month) {
        return Err(format!(
            "parsing time \"{s}\" as \"2006-01-02\": month out of range"
        ));
    }
    if day < 1 || day > days_in(month, year) {
        return Err(format!(
            "parsing time \"{s}\" as \"2006-01-02\": day out of range"
        ));
    }
    Ok((year, month, day))
}

fn days_in(m: u32, y: i64) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

// ---------- net/http.ParseTime（time/format.go 通用布局解析子集） ----------

const SHORT_DAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const LONG_DAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const SHORT_MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Go getnum：1–2 位数字；fixed 时必须两位。
fn getnum(value: &str, fixed: bool) -> Option<(i64, &str)> {
    let b = value.as_bytes();
    if b.is_empty() || !b[0].is_ascii_digit() {
        return None;
    }
    if b.len() < 2 || !b[1].is_ascii_digit() {
        if fixed {
            return None;
        }
        return Some(((b[0] - b'0') as i64, &value[1..]));
    }
    Some((((b[0] - b'0') * 10 + (b[1] - b'0')) as i64, &value[2..]))
}

/// Go stdLongYear：恰好 4 位数字。
fn getnum4(value: &str) -> Option<(i64, &str)> {
    let b = value.as_bytes();
    if b.len() < 4 || !b[..4].iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n: i64 = b[..4]
        .iter()
        .map(|c| (c - b'0') as i64)
        .fold(0, |acc, d| acc * 10 + d);
    Some((n, &value[4..]))
}

/// 秒后的小数特例：'.' 或 ',' 后跟数字则整段吞掉（布局无小数秒也接受）。
fn skip_frac_second(rest: &str) -> Option<&str> {
    let b = rest.as_bytes();
    if b.len() >= 2 && (b[0] == b'.' || b[0] == b',') && b[1].is_ascii_digit() {
        let mut n = 2;
        while n < b.len() && b[n].is_ascii_digit() {
            n += 1;
        }
        return Some(&rest[n..]);
    }
    Some(rest)
}

/// 字段范围与日期合法性（Go Parse 的 rangeErrString + day out of range）。
fn validate_tm(day: i64, month: i64, year: i64, hour: i64, min: i64, sec: i64) -> Option<()> {
    if hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    if day < 1 || day > days_in(month as u32, year) as i64 {
        return None;
    }
    Some(())
}

/// Go match（time/format.go）：ASCII 字母大小写不敏感的逐字节比较。
fn match_ci(a: &[u8], b: &[u8]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| {
        *x == *y || {
            let lx = x | 0x20;
            let ly = y | 0x20;
            lx == ly && lx.is_ascii_lowercase()
        }
    })
}

/// Go lookup：前缀命中首个名字（大小写不敏感），返回索引与剩余部分。
fn lookup_idx<'a>(names: &[&'a str], value: &'a str) -> Option<(usize, &'a str)> {
    for (i, n) in names.iter().enumerate() {
        let vb = value.as_bytes();
        if vb.len() >= n.len() && match_ci(n.as_bytes(), &vb[..n.len()]) {
            return Some((i, &value[n.len()..]));
        }
    }
    None
}

/// Go cutspace：剥掉前导空格串。
fn cutspace(s: &str) -> &str {
    s.trim_start_matches(' ')
}

/// Go skip：字面量前缀匹配，空格串等价处理（布局空格要求值至少一个空格，
/// 随后双方各吞掉整段空格串）；其余字节精确匹配。
fn skip_literal<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    let mut value = value;
    let mut prefix = prefix;
    loop {
        if prefix.is_empty() {
            return Some(value);
        }
        if prefix.starts_with(' ') {
            if !value.starts_with(' ') {
                return None;
            }
            prefix = cutspace(prefix);
            value = cutspace(value);
            continue;
        }
        let pb = prefix.as_bytes()[0];
        match value.as_bytes().first() {
            Some(&vb) if vb == pb => {}
            _ => return None,
        }
        prefix = &prefix[1..];
        value = &value[1..];
    }
}

/// RFC1123："Mon, 02 Jan 2006 15:04:05 GMT"（GMT 为字面量，星期不校验）。
fn parse_rfc1123(value: &str) -> Option<()> {
    let (_, rest) = lookup_idx(&SHORT_DAY_NAMES, value)?;
    let rest = skip_literal(rest, ", ")?;
    let (day, rest) = getnum(rest, true)?;
    let rest = skip_literal(rest, " ")?;
    let (m, rest) = lookup_idx(&SHORT_MONTH_NAMES, rest)?;
    let rest = skip_literal(rest, " ")?;
    let (year, rest) = getnum4(rest)?;
    let rest = skip_literal(rest, " ")?;
    let (hour, rest) = getnum(rest, false)?;
    let rest = skip_literal(rest, ":")?;
    let (min, rest) = getnum(rest, true)?;
    let rest = skip_literal(rest, ":")?;
    let (sec, rest) = getnum(rest, true)?;
    let rest = skip_frac_second(rest)?;
    let rest = skip_literal(rest, " GMT")?;
    if !rest.is_empty() {
        return None;
    }
    validate_tm(day, m as i64 + 1, year, hour, min, sec)
}

/// RFC850："Monday, 02-Jan-06 15:04:05 GMT"（两位年 69/70 分界映射 19xx/20xx）。
fn parse_rfc850(value: &str) -> Option<()> {
    let (_, rest) = lookup_idx(&LONG_DAY_NAMES, value)?;
    let rest = skip_literal(rest, ", ")?;
    let (day, rest) = getnum(rest, true)?;
    let rest = skip_literal(rest, "-")?;
    let (m, rest) = lookup_idx(&SHORT_MONTH_NAMES, rest)?;
    let rest = skip_literal(rest, "-")?;
    let (year2, rest) = getnum(rest, true)?;
    let year = if year2 >= 69 { 1900 + year2 } else { 2000 + year2 };
    let rest = skip_literal(rest, " ")?;
    let (hour, rest) = getnum(rest, false)?;
    let rest = skip_literal(rest, ":")?;
    let (min, rest) = getnum(rest, true)?;
    let rest = skip_literal(rest, ":")?;
    let (sec, rest) = getnum(rest, true)?;
    let rest = skip_frac_second(rest)?;
    let rest = skip_literal(rest, " GMT")?;
    if !rest.is_empty() {
        return None;
    }
    validate_tm(day, m as i64 + 1, year, hour, min, sec)
}

/// ANSIC："Mon Jan _2 15:04:05 2006"（日可 1–2 位、可带前导空格）。
fn parse_ansic(value: &str) -> Option<()> {
    let (_, rest) = lookup_idx(&SHORT_DAY_NAMES, value)?;
    let rest = skip_literal(rest, " ")?;
    let (m, rest) = lookup_idx(&SHORT_MONTH_NAMES, rest)?;
    let rest = skip_literal(rest, " ")?;
    let rest = rest.strip_prefix(' ').unwrap_or(rest);
    let (day, rest) = getnum(rest, false)?;
    let rest = skip_literal(rest, " ")?;
    let (hour, rest) = getnum(rest, false)?;
    let rest = skip_literal(rest, ":")?;
    let (min, rest) = getnum(rest, true)?;
    let rest = skip_literal(rest, ":")?;
    let (sec, rest) = getnum(rest, true)?;
    let rest = skip_frac_second(rest)?;
    let rest = skip_literal(rest, " ")?;
    let (year, rest) = getnum4(rest)?;
    if !rest.is_empty() {
        return None;
    }
    validate_tm(day, m as i64 + 1, year, hour, min, sec)
}

/// http.ParseTime：依次尝试 RFC1123 / RFC850 / ANSIC，任一成功即可。
pub fn parse_http_time(value: &str) -> bool {
    parse_rfc1123(value).is_some() || parse_rfc850(value).is_some() || parse_ansic(value).is_some()
}
