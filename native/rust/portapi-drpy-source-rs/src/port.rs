//! Port of `core/provider_drpy_source.go`：drpy 自定义源的纯函数集群。
//!
//! 覆盖：脚本规范化（base64 / base64+gzip 打包形态）、gzip 解压（带脚本特征
//! 校验与 2MB 上限）、函数风格判定（手写扫描对齐 Go regexp）、TVBox 列表条目
//! 转 Drama、播放串转章节。依赖 goja 运行时与网络的方法按范围跳过。
//!
//! Go 侧语义要点（均经 Go 1.27 实测核对）：
//! - `json.Unmarshal` 错误文案走 v2 解码器：切片元素字段路径为 `.{i}.{key}`
//!   （Struct 为空、下标在前），单对象为 `drpyVod.{key}`；错误用原始 JSON 键
//!   文本；首错保存后继续解码。
//! - 对象键大小写不敏感匹配（`VOD_ID` 命中 `vod_id`），文档序后者覆盖前者。
//! - `io.ReadAll(io.LimitReader(gzip, 2<<20))`：输出到限即停，不校验尾部
//!   CRC/ISIZE；未达上限才校验，且多成员续读要求剩余 ≥10 字节且 magic 匹配。

#![forbid(unsafe_code)]

// 复用 merge crate 的机械生成别名表（数据与 provider/specs.go 逐字一致）。
#[allow(dead_code)]
#[path = "../../portapi-merge-rs/src/alias_table.rs"]
mod alias_table;

use alias_table::ALIAS_INDEX;
use go_compat::gostruct::{Chapter, Drama, marshal_chapter, marshal_drama};
use go_compat::json::{Kind, Node, go_quote, parse};
use go_compat::stdlib::{GoUrl, resolve_reference, url_parse};

// ---------- Go 基础语义 ----------

/// Go strings.TrimSpace。
fn go_trim(s: &str) -> &str {
    s.trim()
}

/// Go strings.ToLower：按 rune 简单映射（取展开首字符）。
fn go_to_lower(s: &str) -> String {
    s.chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect()
}

/// Go: provider.Canonical —— 别名表命中返回 ID，否则 TrimSpace 原文。
fn provider_canonical(source: &str) -> String {
    let key = go_to_lower(source.trim());
    for (alias, id) in ALIAS_INDEX {
        if *alias == key {
            return id.to_string();
        }
    }
    source.trim().to_string()
}

/// 站源名称表（provider/specs.go sourceEntries，ID → Name，共 43 条；
/// huangdou / dongpiandi 未注册进 registry，SpecOf 不命中）。
const SPEC_NAMES: &[(&str, &str)] = &[
    ("hongguo", "红果"),
    ("huangju", "剧果"),
    ("huangguoai", "黄果 AI"),
    ("heitao", "黑桃"),
    ("hanxiaoquan", "韩小圈"),
    ("jinguoduanju", "禁果短剧"),
    ("beabox", "笔盒"),
    ("cloudfront", "黄果旧版"),
    ("yeguo", "野果"),
    ("yaguo", "芽果"),
    ("maoguo", "猫果"),
    ("fanguo", "饭果"),
    ("heguo", "河果"),
    ("xingguo", "星果"),
    ("huaguo", "花生"),
    ("wangguo", "短剧网站"),
    ("faguo", "168 影院"),
    ("wuguo", "五五"),
    ("yingshigongchang", "影视工厂"),
    ("360zy", "360"),
    ("modu", "魔都"),
    ("dytt", "电影天堂"),
    ("shandian", "闪电"),
    ("hongniu", "红牛"),
    ("niuniuzy", "牛牛"),
    ("wsyzy", "无水印"),
    ("yunzhui", "云追"),
    ("zy155", "155"),
    ("yutu", "玉兔"),
    ("fanhao", "番号"),
    ("lsbzy", "老色逼"),
    ("hsck", "黄色仓库"),
    ("danaizi", "大奶子"),
    ("jkun", "jkun"),
    ("lebo", "乐播"),
    ("senlin", "森林"),
    ("doudou", "豆豆"),
    ("didi", "滴滴"),
    ("heiliao", "黑料"),
    ("taohua", "桃花"),
    ("souav", "souav"),
    ("ckzy", "CK"),
    ("aosika", "奥斯卡"),
];

/// Go: duanjuSourceName —— SpecOf 命中且 Name 非空取 Name，否则 Canonical。
fn duanju_source_name(source: &str) -> String {
    let canonical = provider_canonical(source);
    for (id, name) in SPEC_NAMES {
        if *id == canonical {
            return name.to_string();
        }
    }
    canonical
}

/// Go: provider.Truncate —— TrimSpace 后按 rune 截 n 字符，截断追加 "..."。
fn go_truncate(s: &str, n: usize) -> String {
    let s = s.trim();
    for (count, (end, _)) in s.char_indices().enumerate() {
        if count == n {
            return format!("{}...", &s[..end]);
        }
    }
    s.to_string()
}

/// Go: provider.DramaID —— source + ":" + TrimSpace(sourceID)。
fn provider_drama_id(source: &str, source_id: &str) -> String {
    format!("{}:{}", source, source_id.trim())
}

/// Go: provider.ChapterID —— source + ":" + TrimSpace(sourceID) + ":" + TrimSpace(key)。
fn provider_chapter_id(source: &str, source_id: &str, key: &str) -> String {
    format!("{}:{}:{}", source, source_id.trim(), key.trim())
}

// ---------- 脚本特征判定（Go regexp 手写扫描） ----------

/// Go regexp `\s` = [\t\n\f\r ]。
fn is_go_space(c: u8) -> bool {
    matches!(c, b'\t' | b'\n' | 0x0C | b'\r' | b' ')
}

/// 从 from 起查找 needle 首次出现位置。
fn find_from(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= hay.len() {
        return None;
    }
    hay[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// Go: drpyRuleDeclPattern —— `var\s+rule\s*=` 的手写扫描。
/// 无效 UTF-8 字节（≥0x80）不可能匹配 ASCII 模式字符或 \s 类，逐字节扫描等价。
fn is_rule_style(script: &str) -> bool {
    let b = script.as_bytes();
    let mut i = 0usize;
    while let Some(pos) = find_from(b, i, b"var") {
        let mut p = pos + 3;
        let mut spaces = 0usize;
        while p < b.len() && is_go_space(b[p]) {
            p += 1;
            spaces += 1;
        }
        // \s+ 要求至少一个空白
        if spaces >= 1 && b[p..].starts_with(b"rule") {
            let mut q = p + 4;
            while q < b.len() && is_go_space(b[q]) {
                q += 1;
            }
            if q < b.len() && b[q] == b'=' {
                return true;
            }
        }
        i = pos + 1;
    }
    false
}

/// Go: drpyFuncPhasePattern —— `function\s+(home|category|search|detail|play|init)\s*\(`。
/// 六个环节名互不为前缀，逐名尝试即可。
fn is_func_style(script: &str) -> bool {
    const PHASES: [&[u8]; 6] = [b"home", b"category", b"search", b"detail", b"play", b"init"];
    let b = script.as_bytes();
    let mut i = 0usize;
    while let Some(pos) = find_from(b, i, b"function") {
        let mut p = pos + 8;
        let mut spaces = 0usize;
        while p < b.len() && is_go_space(b[p]) {
            p += 1;
            spaces += 1;
        }
        if spaces >= 1 {
            for name in PHASES {
                if b[p..].starts_with(name) {
                    let mut q = p + name.len();
                    while q < b.len() && is_go_space(b[q]) {
                        q += 1;
                    }
                    if q < b.len() && b[q] == b'(' {
                        return true;
                    }
                }
            }
        }
        i = pos + 1;
    }
    false
}

// ---------- base64（Go StdEncoding 严格语义） ----------

fn b64_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Go base64.StdEncoding.DecodeString：decodeQuantum 逐行移植。
/// Err 携带 CorruptInputError 的原始偏移；换行在量子内跳过但偏移按原位累计。
/// 填充量子之后若还有非换行字节（含再一个 '='），按 trailing garbage 报错。
fn b64_decode_strict(src: &[u8]) -> Result<Vec<u8>, usize> {
    let mut out: Vec<u8> = Vec::with_capacity(src.len() / 4 * 3 + 3);
    if src.is_empty() {
        return Ok(out);
    }
    let mut si = 0usize;
    while si < src.len() {
        // decodeQuantum
        let mut dbuf = [0u8; 4];
        let mut dlen = 4usize;
        let mut j = 0usize;
        let mut trailing: Option<usize> = None;
        while j < 4 {
            if src.len() == si {
                if j == 0 {
                    return Ok(out); // 不可达：外层保证 si < len
                }
                // StdEncoding padChar != NoPadding：中途截断即错
                return Err(si - j);
            }
            let in_byte = src[si];
            si += 1;
            if let Some(v) = b64_val(in_byte) {
                dbuf[j] = v;
                j += 1;
                continue;
            }
            if in_byte == b'\n' || in_byte == b'\r' {
                continue; // Go 的 j-- 与循环 j++ 相消
            }
            if in_byte != b'=' {
                return Err(si - 1);
            }
            // 已到填充段
            match j {
                0 | 1 => return Err(si - 1), // incorrect padding
                2 => {
                    // "==" 预期，第一个 = 已消费；跳过换行
                    while si < src.len() && (src[si] == b'\n' || src[si] == b'\r') {
                        si += 1;
                    }
                    if si == src.len() {
                        return Err(src.len()); // not enough padding
                    }
                    if src[si] != b'=' {
                        return Err(si - 1);
                    }
                    si += 1;
                }
                _ => {}
            }
            while si < src.len() && (src[si] == b'\n' || src[si] == b'\r') {
                si += 1;
            }
            if si < src.len() {
                trailing = Some(si); // trailing garbage
            }
            dlen = j;
            break;
        }
        // 4x 6bit → 3 bytes
        let val = (dbuf[0] as u32) << 18
            | (dbuf[1] as u32) << 12
            | (dbuf[2] as u32) << 6
            | dbuf[3] as u32;
        let bytes = [(val >> 16) as u8, (val >> 8) as u8, val as u8];
        out.extend_from_slice(&bytes[..dlen - 1]);
        if let Some(offset) = trailing {
            return Err(offset);
        }
    }
    Ok(out)
}

// ---------- CRC32 / DEFLATE / gzip（自 portapi-huangdou-rs 复制改造） ----------

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for i in 0..256u32 {
        let mut c = i;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB88320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        table[i as usize] = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

/// Huffman 码表（zlib puff 算法的规范码构建）。
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

struct BitReader<'a> {
    src: &'a [u8],
    bitpos: usize,
    total_bits: usize,
}

impl<'a> BitReader<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            bitpos: 0,
            total_bits: src.len() * 8,
        }
    }
    fn bits(&mut self, n: u32) -> Result<u32, ()> {
        let mut v = 0u32;
        for i in 0..n {
            let bp = self.bitpos + i as usize;
            if bp >= self.total_bits {
                return Err(());
            }
            v |= (((self.src[bp / 8] >> (bp % 8)) & 1) as u32) << i;
        }
        self.bitpos += n as usize;
        Ok(v)
    }
    fn decode(&mut self, h: &Huffman) -> Result<u16, ()> {
        // puff：逐位走规范码
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..=15usize {
            code |= self.bits(1)? as i32;
            let count = h.counts[len] as i32;
            if code - first < count {
                return Ok(h.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(())
    }
}

fn build_huffman(lengths: &[u8]) -> Huffman {
    let mut counts = [0u16; 16];
    for &l in lengths {
        counts[l as usize] += 1;
    }
    counts[0] = 0;
    let mut offs = [0u16; 16];
    for len in 1..15 {
        offs[len + 1] = offs[len] + counts[len];
    }
    let mut symbols = vec![0u16; lengths.len()];
    for (sym, &l) in lengths.iter().enumerate() {
        if l != 0 {
            symbols[offs[l as usize] as usize] = sym as u16;
            offs[l as usize] += 1;
        }
    }
    Huffman { counts, symbols }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// DEFLATE 解码（RFC 1951），输出上限 max_out 字节（到限即停，不校验余下）。
fn inflate(src: &[u8], max_out: usize) -> Result<(Vec<u8>, usize), ()> {
    let mut br = BitReader::new(src);
    let mut out: Vec<u8> = Vec::new();
    loop {
        let final_block = br.bits(1)? == 1;
        let btype = br.bits(2)?;
        match btype {
            0 => {
                // stored：对齐字节边界后 LEN/NLEN + 原文
                br.bitpos += (8 - br.bitpos % 8) % 8;
                let bp = br.bitpos;
                if bp + 32 > br.total_bits {
                    return Err(());
                }
                let len = u16::from_le_bytes([src[bp / 8], src[bp / 8 + 1]]) as usize;
                let nlen = u16::from_le_bytes([src[bp / 8 + 2], src[bp / 8 + 3]]);
                if len != !nlen as usize {
                    return Err(());
                }
                br.bitpos = bp + 32;
                // 数据在 LEN/NLEN 之后（字节边界已对齐到 bp+32）
                let data_start = (bp + 32) / 8;
                if data_start + len > src.len() {
                    return Err(());
                }
                out.extend_from_slice(&src[data_start..data_start + len]);
                br.bitpos += len * 8;
            }
            1 | 2 => {
                let (lit, dist) = if btype == 1 {
                    // 固定 Huffman
                    let mut lit_lengths = [0u8; 288];
                    for (i, l) in lit_lengths.iter_mut().enumerate() {
                        *l = match i {
                            0..=143 => 8,
                            144..=255 => 9,
                            256..=279 => 7,
                            _ => 8,
                        };
                    }
                    (build_huffman(&lit_lengths), build_huffman(&[5u8; 30]))
                } else {
                    read_dynamic_tables(&mut br)?
                };
                loop {
                    if out.len() >= max_out {
                        return Ok((out, br.bitpos.div_ceil(8)));
                    }
                    let sym = br.decode(&lit)?;
                    match sym {
                        0..=255 => out.push(sym as u8),
                        256 => break,
                        257..=285 => {
                            let idx = (sym - 257) as usize;
                            let length =
                                LEN_BASE[idx] as usize + br.bits(LEN_EXTRA[idx] as u32)? as usize;
                            let dsym = br.decode(&dist)? as usize;
                            if dsym >= 30 {
                                return Err(());
                            }
                            let distance = DIST_BASE[dsym] as usize
                                + br.bits(DIST_EXTRA[dsym] as u32)? as usize;
                            if distance > out.len() {
                                return Err(());
                            }
                            for _ in 0..length {
                                if out.len() >= max_out {
                                    return Ok((out, br.bitpos.div_ceil(8)));
                                }
                                let b = out[out.len() - distance];
                                out.push(b);
                            }
                        }
                        _ => return Err(()),
                    }
                }
            }
            _ => return Err(()),
        }
        if final_block {
            break;
        }
        if out.len() >= max_out {
            break;
        }
    }
    Ok((out, br.bitpos.div_ceil(8)))
}

/// 动态 Huffman 表读取（HLIT/HDIST/HCLEN + 码长序列）。
fn read_dynamic_tables(br: &mut BitReader) -> Result<(Huffman, Huffman), ()> {
    let hlit = br.bits(5)? as usize + 257;
    let hdist = br.bits(5)? as usize + 1;
    // RFC 1951：HCLEN 4 位，码长数 = HCLEN + 4（上限 19，超出按 Go corrupt 处理）
    let hclen = br.bits(4)? as usize + 4;
    if hclen > 19 {
        return Err(());
    }
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let mut cl_lengths = [0u8; 19];
    for i in 0..hclen {
        cl_lengths[ORDER[i]] = br.bits(3)? as u8;
    }
    let cl_table = build_huffman(&cl_lengths);
    let mut lengths = vec![0u8; hlit + hdist];
    let mut i = 0;
    while i < lengths.len() {
        let sym = br.decode(&cl_table)?;
        match sym {
            0..=15 => {
                lengths[i] = sym as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return Err(());
                }
                let prev = lengths[i - 1];
                let rep = 3 + br.bits(2)? as usize;
                for _ in 0..rep {
                    if i >= lengths.len() {
                        return Err(());
                    }
                    lengths[i] = prev;
                    i += 1;
                }
            }
            17 => {
                let rep = 3 + br.bits(3)? as usize;
                i += rep;
                if i > lengths.len() {
                    return Err(());
                }
            }
            18 => {
                let rep = 11 + br.bits(7)? as usize;
                i += rep;
                if i > lengths.len() {
                    return Err(());
                }
            }
            _ => return Err(()),
        }
    }
    Ok((
        build_huffman(&lengths[..hlit]),
        build_huffman(&lengths[hlit..]),
    ))
}

/// gzip 解码（RFC 1952）：drpyGunzipScript 的 io.ReadAll(LimitReader) 语义。
/// 与 huangdou 版的差异：错误只区分成败（调用方一律 None）；输出到限即停不校验
/// 尾部；多成员续读要求剩余 ≥10 字节且 magic（1f 8b 08）匹配（Go readHeader）。
fn gzip_decode_drpy(input: &[u8], max_out: usize) -> Option<Vec<u8>> {
    // gzip.NewReader：不足 10 字节（io.EOF / ErrUnexpectedEOF）或 magic 不符即失败
    if input.len() < 10 || input[0] != 0x1f || input[1] != 0x8b || input[2] != 8 {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    let mut pos = 0usize;
    loop {
        // 成员头：magic + CM 已校验
        pos += 3;
        if pos >= input.len() {
            return None; // unexpected EOF
        }
        let flg = input[pos];
        pos += 1;
        // mtime(4) + xfl(1) + os(1)
        if pos + 6 > input.len() {
            return None;
        }
        pos += 6;
        if flg & 0x04 != 0 {
            // FEXTRA
            if pos + 2 > input.len() {
                return None;
            }
            let xlen = u16::from_le_bytes([input[pos], input[pos + 1]]) as usize;
            pos += 2;
            if pos + xlen > input.len() {
                return None;
            }
            pos += xlen;
        }
        if flg & 0x08 != 0 {
            // FNAME：null 结尾
            loop {
                if pos >= input.len() {
                    return None;
                }
                let c = input[pos];
                pos += 1;
                if c == 0 {
                    break;
                }
            }
        }
        if flg & 0x10 != 0 {
            // FCOMMENT：null 结尾
            loop {
                if pos >= input.len() {
                    return None;
                }
                let c = input[pos];
                pos += 1;
                if c == 0 {
                    break;
                }
            }
        }
        if flg & 0x02 != 0 {
            // FHCRC：header CRC16（crc32 低 16 位）
            if pos + 2 > input.len() {
                return None;
            }
            let sum = crc32(&input[..pos]) as u16;
            let stored = u16::from_le_bytes([input[pos], input[pos + 1]]);
            pos += 2;
            if sum != stored {
                return None;
            }
        }
        // deflate 主体
        let (member_out, end_pos) = inflate(&input[pos..], max_out - out.len()).ok()?;
        out.extend_from_slice(&member_out);
        pos += end_pos;
        // LimitReader 已到上限：Go 不再读取，跳过尾部校验与多成员续读
        if out.len() >= max_out {
            return Some(out);
        }
        // footer：CRC32 + ISIZE（流在限内结束才会走到这里）
        if pos + 8 > input.len() {
            return None; // unexpected EOF
        }
        let crc_stored = u32::from_le_bytes(input[pos..pos + 4].try_into().unwrap());
        let isize_stored = u32::from_le_bytes(input[pos + 4..pos + 8].try_into().unwrap());
        pos += 8;
        if crc32(&member_out) != crc_stored || (member_out.len() as u32) != isize_stored {
            return None; // ErrChecksum
        }
        // 多成员：干净结束成功；剩余 1-9 字节 unexpected EOF；magic 不符 ErrHeader
        if pos >= input.len() {
            return Some(out);
        }
        if input.len() - pos < 10 {
            return None;
        }
        if input[pos] != 0x1f || input[pos + 1] != 0x8b || input[pos + 2] != 8 {
            return None;
        }
    }
}

/// Go: drpyGunzipScript —— 解压 + 脚本特征校验，上限 2MB。
/// 文本按 Go string(decoded) 口径转 lossy（无效字节 → U+FFFD，与 JSON 序列化一致）。
fn drpy_gunzip_script(data: &[u8]) -> Option<String> {
    let out = gzip_decode_drpy(data, 2 << 20)?;
    let text = String::from_utf8_lossy(&out).into_owned();
    if is_rule_style(&text) || is_func_style(&text) {
        return Some(text);
    }
    None
}

// ---------- hex（Go encoding/hex 错误文案） ----------

fn hex_val(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => c - b'A' + 10,
    }
}

fn hex_invalid_byte_msg(b: u8) -> String {
    let mut s = format!("encoding/hex: invalid byte: U+{:04X}", b);
    let printable =
        (0x20..=0x7E).contains(&b) || (0xA1..=0xAC).contains(&b) || (0xAE..=0xFF).contains(&b);
    if printable {
        s.push_str(" '");
        match b {
            b'"' => s.push_str("\\\""),
            b'\\' => s.push_str("\\\\"),
            _ => s.push(b as char),
        }
        s.push('\'');
    }
    s
}

/// Go hex.DecodeString：先扫非法字节（报首字节），再查奇数长度。
fn hex_decode_go(s: &str) -> Result<Vec<u8>, String> {
    let b = s.as_bytes();
    for &c in b {
        if !c.is_ascii_hexdigit() {
            return Err(hex_invalid_byte_msg(c));
        }
    }
    if b.len() % 2 == 1 {
        return Err("encoding/hex: odd length hex string".to_string());
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i + 1 < b.len() {
        let a = hex_val(b[i]);
        let c = hex_val(b[i + 1]);
        out.push((a << 4) | c);
        i += 2;
    }
    Ok(out)
}

// ---------- drpyVod 解码（Go json.Unmarshal 语义） ----------

/// drpyVod 的 Rust 侧形态（七个字段全为 string）。
#[derive(Default)]
struct DrpyVod {
    vod_id: String,
    vod_name: String,
    vod_pic: String,
    vod_remarks: String,
    vod_content: String,
    vod_play_from: String,
    vod_play_url: String,
}

/// Go UnmarshalTypeError 的 Value 词（裸类型名，Go 1.27 实测不带数字字面量）。
fn kind_word(node: &Node) -> &'static str {
    match node.kind {
        Kind::Number => "number",
        Kind::String => "string",
        Kind::Bool => "bool",
        Kind::Array => "array",
        Kind::Object => "object",
        Kind::Null => "null",
    }
}

/// 字段错型文案：Go 1.27 v2 解码器，Struct+Field 拼接（最后一段非纯数字 →
/// "Go struct field " 前缀）。slice_and_field 形如 ".0.vod_id" / "drpyVod.vod_id"。
fn field_err(node: &Node, slice_and_field: &str) -> String {
    format!(
        "json: cannot unmarshal {} into Go struct field {} of type string",
        kind_word(node),
        slice_and_field
    )
}

/// JSON 键 → drpyVod 字段（Go 大小写不敏感匹配：仅大小写折叠，不忽略下划线）。
fn match_vod_field(key: &str) -> Option<u8> {
    const FIELDS: [&str; 7] = [
        "vod_id",
        "vod_name",
        "vod_pic",
        "vod_remarks",
        "vod_content",
        "vod_play_from",
        "vod_play_url",
    ];
    for (i, name) in FIELDS.iter().enumerate() {
        if key.eq_ignore_ascii_case(name) {
            return Some(i as u8);
        }
    }
    None
}

/// 单字段写入（字符串或 null；错型报错）。key 用原始 JSON 键文本拼错误路径。
/// path_prefix：[]drpyVod 元素为 ".{i}."，单对象为 "drpyVod."。
fn decode_vod_field(
    vod: &mut DrpyVod,
    key: &str,
    value: &Node,
    path_prefix: &str,
) -> Result<(), String> {
    let slot = match match_vod_field(key) {
        Some(i) => i,
        None => return Ok(()), // 未知字段忽略
    };
    let dest = match slot {
        0 => &mut vod.vod_id,
        1 => &mut vod.vod_name,
        2 => &mut vod.vod_pic,
        3 => &mut vod.vod_remarks,
        4 => &mut vod.vod_content,
        5 => &mut vod.vod_play_from,
        _ => &mut vod.vod_play_url,
    };
    match value.kind {
        Kind::String => {
            *dest = value.str_val.clone();
            Ok(())
        }
        Kind::Null => Ok(()),
        _ => Err(field_err(value, &format!("{path_prefix}{key}"))),
    }
}

/// 单个 drpyVod 对象解码（save-and-continue，返回首个字段错误）。
/// path_prefix：[]drpyVod 元素为 ".{i}."，单对象为 "drpyVod."。
fn decode_vod_object(obj: &Node, path_prefix: &str) -> Result<DrpyVod, String> {
    let mut vod = DrpyVod::default();
    let mut first_err: Option<String> = None;
    for (key, value) in &obj.obj {
        if let Err(e) = decode_vod_field(&mut vod, key, value, path_prefix)
            && first_err.is_none()
        {
            first_err = Some(e);
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(vod),
    }
}

/// Go json.Unmarshal([]byte, &[]drpyVod)：null → 空切片；元素 null → 零值；
/// 首错保存后继续解码，最终返回首错。
fn decode_vods(json_text: &str) -> Result<Vec<DrpyVod>, String> {
    let node = parse(json_text.as_bytes())?;
    if node.kind == Kind::Null {
        return Ok(Vec::new());
    }
    if node.kind != Kind::Array {
        return Err(format!(
            "json: cannot unmarshal {} into Go value of type []core.drpyVod",
            kind_word(&node)
        ));
    }
    let mut out = Vec::with_capacity(node.arr.len());
    let mut first_err: Option<String> = None;
    for (i, elem) in node.arr.iter().enumerate() {
        match elem.kind {
            Kind::Null => out.push(DrpyVod::default()),
            Kind::Object => match decode_vod_object(elem, &format!(".{i}.")) {
                Ok(v) => out.push(v),
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                    out.push(DrpyVod::default());
                }
            },
            _ => {
                let e = format!(
                    "json: cannot unmarshal {} into .{i} of type core.drpyVod",
                    kind_word(elem)
                );
                if first_err.is_none() {
                    first_err = Some(e);
                }
                out.push(DrpyVod::default());
            }
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

/// Go json.Unmarshal([]byte, &drpyVod)：null → 零值；非对象报顶层错型。
fn decode_single_vod(json_text: &str) -> Result<DrpyVod, String> {
    let node = parse(json_text.as_bytes())?;
    match node.kind {
        Kind::Null => Ok(DrpyVod::default()),
        Kind::Object => decode_vod_object(&node, "drpyVod."),
        _ => Err(format!(
            "json: cannot unmarshal {} into Go value of type core.drpyVod",
            kind_word(&node)
        )),
    }
}

// ---------- 业务映射 ----------

fn string_node(s: &str) -> Node {
    Node {
        kind: Kind::String,
        start: 0,
        end: 0,
        bool_val: false,
        num: 0.0,
        lit: String::new(),
        str_val: s.to_string(),
        arr: Vec::new(),
        obj: Vec::new(),
    }
}

/// Go: drpyVodsToDramas —— TVBox 列表条目映射成本地 Drama。
fn drpy_vods_to_dramas(source: &str, vods: &[DrpyVod]) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(vods.len());
    for vod in vods {
        let vod_id = vod.vod_id.trim();
        let title = vod.vod_name.trim();
        if vod_id.is_empty() || title.is_empty() {
            continue;
        }
        let d = Drama {
            id: provider_drama_id(source, vod_id),
            source: source.to_string(),
            source_id: vod_id.to_string(),
            title: title.to_string(),
            cover: Some(string_node(&vod.vod_pic)),
            remark: vod.vod_remarks.clone(),
            channel_name: duanju_source_name(source),
            ..Drama::default()
        };
        parts.push(marshal_drama(&d));
    }
    format!("[{}]", parts.join(","))
}

/// Go: provider.Absolute —— 相对链接按站点根补全。
fn duanju_absolute(base: &str, reference: &str) -> String {
    let reference = reference.trim();
    if reference.is_empty() {
        return String::new();
    }
    if reference.starts_with("//") {
        return format!("https:{reference}");
    }
    let address: GoUrl = match url_parse(reference) {
        Ok(a) => a,
        Err(()) => return String::new(),
    };
    if address.is_abs() {
        return address.to_url_string();
    }
    let origin = match url_parse(&format!("{}/", base.trim_end_matches('/'))) {
        Ok(o) => o,
        Err(()) => return String::new(),
    };
    resolve_reference(&origin, &address).to_url_string()
}

/// Go: duanjuChapter —— 章节构造（Truncate 256 / rawEpisode 数字字面量）。
fn duanju_chapter(
    source: &str,
    source_id: &str,
    number: i64,
    title: &str,
    video_url: &str,
    page_url: &str,
    referer: &str,
) -> Chapter {
    let mut number = number;
    if number <= 0 {
        number = 1;
    }
    let mut title = title.trim().to_string();
    if title.is_empty() {
        title = format!("第{number}集");
    }
    Chapter {
        vip: false,
        id: provider_chapter_id(source, source_id, &number.to_string()),
        source: source.to_string(),
        title: go_truncate(&title, 256),
        // currentEpisode 是数字字面量（rawEpisode），marshal 走 current_episode_raw
        current_episode: None,
        current_episode_raw: number.to_string(),
        media_size: 0,
        video_url: video_url.trim().to_string(),
        page_url: page_url.trim().to_string(),
        referer: referer.trim().to_string(),
        vertical: None,
    }
}

/// Go: drpyChapters —— 播放串解析：$$$ 分线路（取 $ 最多的线路）、# 分集、
/// 标题$链接；相对地址按站点根补全；referer 为 base+"/"。
fn drpy_chapters(
    source: &str,
    base: &str,
    source_id: &str,
    vod: &DrpyVod,
) -> Result<String, String> {
    let play_text = vod.vod_play_url.trim();
    if play_text.is_empty() {
        return Err("drpy 源未返回播放串".to_string());
    }
    // 选 $ 最多的线路（严格大于，先到先得）
    let mut best = "";
    for line in play_text.split("$$$") {
        let line = line.trim();
        if line.matches('$').count() > best.matches('$').count() {
            best = line;
        }
    }
    if best.is_empty() {
        best = play_text;
    }
    let mut chapters: Vec<Chapter> = Vec::new();
    let mut number: i64 = 0;
    for episode in best.split('#') {
        let trimmed = episode.trim();
        // SplitN "$" 2：按首个 $ 切两段
        let Some(dollar) = trimmed.find('$') else {
            continue;
        };
        let title = trimmed[..dollar].trim();
        let link_raw = trimmed[dollar + 1..].trim();
        if link_raw.is_empty() {
            continue;
        }
        number += 1;
        // 播放链接可能是相对地址，按站点根补全
        let link = if link_raw.starts_with("http://") || link_raw.starts_with("https://") {
            link_raw.to_string()
        } else {
            duanju_absolute(base, link_raw)
        };
        chapters.push(duanju_chapter(
            source,
            source_id,
            number,
            title,
            &link,
            &link,
            &format!("{base}/"),
        ));
    }
    if chapters.is_empty() {
        return Err("drpy 源播放串未解析到分集".to_string());
    }
    let parts: Vec<String> = chapters.iter().map(marshal_chapter).collect();
    Ok(format!("[{}]", parts.join(",")))
}

// ---------- 脚本规范化 ----------

/// Go: drpyNormalizeScript —— 单行 base64（可再套 gzip）且能解出脚本特征时
/// 返回解码文本，否则原样返回。
fn drpy_normalize_script(script: &str) -> String {
    let trimmed = go_trim(script);
    if trimmed.len() < 16 || trimmed.contains('\n') {
        return script.to_string();
    }
    // base64 字符白名单（按 rune 遍历，非 ASCII 直接判非法）
    for r in trimmed.chars() {
        let valid = r.is_ascii_uppercase()
            || r.is_ascii_lowercase()
            || r.is_ascii_digit()
            || r == '+'
            || r == '/'
            || r == '=';
        if !valid {
            return script.to_string();
        }
    }
    let decoded = match b64_decode_strict(trimmed.as_bytes()) {
        Ok(d) => d,
        Err(_) => return script.to_string(),
    };
    // base64(gzip(脚本))：官方 drpy2 运行时支持的常见打包形态
    if decoded.len() > 2
        && decoded[0] == 0x1f
        && decoded[1] == 0x8b
        && let Some(text) = drpy_gunzip_script(&decoded)
    {
        return text;
    }
    let text = String::from_utf8_lossy(&decoded).into_owned();
    if is_rule_style(&text) || is_func_style(&text) {
        return text;
    }
    script.to_string()
}

// ---------- 端口函数 ----------

/// Port of `PortDrpySourceNormalizeScript` (`core/portapi_drpy_source.go:18`).
pub fn port_drpy_source_normalize_script(script: String) -> Result<String, String> {
    Ok(drpy_normalize_script(&script))
}

/// Port of `PortDrpySourceGunzipScript` (`core/portapi_drpy_source.go:24`).
pub fn port_drpy_source_gunzip_script(data_hex: String) -> Result<String, String> {
    let data = match hex_decode_go(&data_hex) {
        Ok(v) => v,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let (text, ok) = match drpy_gunzip_script(&data) {
        Some(t) => (t, true),
        None => (String::new(), false),
    };
    // Go json.Marshal(struct{OK bool; Text string})：字段序 ok → text
    Ok(format!("{{\"ok\":{},\"text\":{}}}", ok, go_quote(&text)))
}

/// Port of `PortDrpySourceIsFuncStyleScript` (`core/portapi_drpy_source.go:41`).
pub fn port_drpy_source_is_func_style_script(script: String) -> Result<bool, String> {
    Ok(is_func_style(&script))
}

/// Port of `PortDrpySourceVodsToDramas` (`core/portapi_drpy_source.go:48`).
pub fn port_drpy_source_vods_to_dramas(
    source: String,
    vods_json: String,
) -> Result<String, String> {
    let vods = match decode_vods(&vods_json) {
        Ok(v) => v,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    Ok(drpy_vods_to_dramas(&source, &vods))
}

/// Port of `PortDrpySourceChapters` (`core/portapi_drpy_source.go:62`).
pub fn port_drpy_source_chapters(
    source: String,
    base: String,
    source_id: String,
    vod_json: String,
) -> Result<String, String> {
    let vod = match decode_single_vod(&vod_json) {
        Ok(v) => v,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    match drpy_chapters(&source, &base, &source_id, &vod) {
        Ok(s) => Ok(s),
        Err(e) => Ok(format!("ERR:{e}")),
    }
}

#[cfg(test)]
mod zz_probe_tests {
    use super::*;

    #[test]
    fn probe_gzip() {
        let plain = b"var rule = {title:'\xe6\xa0\xb7\xe6\x9c\xac', host:'https://example.test'};";
        let hexdata = "1f8b08000000000000ff003900c6ff7661722072756c65203d207b7469746c653a27e6a0b7e69cac272c20686f73743a2768747470733a2f2f6578616d706c652e74657374277d3b03002aed3fac39000000";
        let data = hex_decode_go(hexdata).unwrap();
        let decoded = gzip_decode_drpy(&data, 2 << 20);
        println!("gzip_decode: {:?}", decoded.as_ref().map(|v| String::from_utf8_lossy(v).to_string()));
        let text = String::from_utf8_lossy(&decoded.unwrap()).into_owned();
        println!("is_rule_style={}", is_rule_style(&text));
        println!("gunzip={:?}", drpy_gunzip_script(&data));
    }
}
