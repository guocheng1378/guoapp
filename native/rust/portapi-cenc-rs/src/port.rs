//! Rust port of `core/media_cenc.go`: CENC 加密样本布局解析与 CTR 解密。
//!
//! 逐行对齐 Go 语义：mp4 盒解析（64 位扩展头、end 约束）、
//! stsd→sinf→schm(cenc)→tenc 链路、stsz/stsc/stco(co64)/senc 表驱动样本抽取、
//! moov 原位改写（格式还原 + free 盒）、AES-CTR keystream（128 位计数器、
//! 低 64 位预进位）。错误文案逐字保留。

use go_compat::gocrypto::{aes_encrypt_block, aes_expand_key, go_hex_decode, hex_encode};
use go_compat::json::{Kind, Node};
use std::collections::HashMap;

/// Go portCencLayoutJSON 的解码中间态（零值 = Unmarshal(null) 语义）。
#[derive(Default)]
struct PortLayoutJson {
    key: String,
    start: i64,
    total: i64,
    moov: String,
    samples: Vec<PortSampleJson>,
}

/// Go portCencSampleJSON 的解码中间态。
#[derive(Default)]
struct PortSampleJson {
    offset: i64,
    size: i64,
    iv: String,
    spans: Vec<u32>,
}

const ERR_LAYOUT: &str = "加密视频的文件结构无法识别";

#[derive(Clone, Default)]
struct Mp4Box {
    kind: [u8; 4],
    start: usize,
    body: usize,
    end: usize,
}

#[derive(Clone)]
struct CencSample {
    offset: i64,
    size: i64,
    iv: [u8; 16],
    spans: Vec<u32>,
}

struct CencLayout {
    round_keys: Vec<[u8; 16]>,
    start: i64,
    moov: Vec<u8>,
    #[allow(dead_code)]
    total: i64,
    samples: Vec<CencSample>,
}

/// Go mp4Boxes：在 [start,end) 内连续解析盒；size==1 走 64 位扩展头，size==0 取余下全部。
fn mp4_boxes(data: &[u8], mut start: usize, end: usize) -> Result<Vec<Mp4Box>, String> {
    let mut boxes = Vec::new();
    while start < end {
        if end - start < 8 {
            return Err(ERR_LAYOUT.into());
        }
        let mut size = u32::from_be_bytes(data[start..start + 4].try_into().unwrap()) as u64;
        let mut head = 8usize;
        if size == 1 {
            if end - start < 16 {
                return Err(ERR_LAYOUT.into());
            }
            size = u64::from_be_bytes(data[start + 8..start + 16].try_into().unwrap());
            head = 16;
        } else if size == 0 {
            size = (end - start) as u64;
        }
        if size < head as u64 || size > (end - start) as u64 {
            return Err(ERR_LAYOUT.into());
        }
        boxes.push(Mp4Box {
            kind: data[start + 4..start + 8].try_into().unwrap(),
            start,
            body: start + head,
            end: start + size as usize,
        });
        start += size as usize;
    }
    Ok(boxes)
}

/// Go mp4Child：首个匹配 kind 的子盒。
fn mp4_child(data: &[u8], start: usize, end: usize, kind: &[u8; 4]) -> Option<Mp4Box> {
    mp4_boxes(data, start, end)
        .ok()?
        .into_iter()
        .find(|b| b.kind == *kind)
}

/// Go mp4Table：skip 字节后取 u32 行数，其余为行数据；width>0 时校验行数上限。
fn mp4_table(
    data: &[u8],
    b: &Mp4Box,
    skip: usize,
    width: usize,
) -> Result<(Vec<u8>, usize), String> {
    if b.end < b.body + skip + 4 {
        return Err(ERR_LAYOUT.into());
    }
    let count =
        u32::from_be_bytes(data[b.body + skip..b.body + skip + 4].try_into().unwrap()) as usize;
    let rows = data[b.body + skip + 4..b.end].to_vec();
    if width > 0 && count > rows.len() / width {
        return Err(ERR_LAYOUT.into());
    }
    Ok((rows, count))
}

/// Go cencTrackSamples：单轨道加密样本抽取，末尾原位改写 moov（格式还原 + free 盒）。
fn cenc_track_samples(moov: &mut [u8], track: Mp4Box) -> Result<Vec<CencSample>, String> {
    let mut table = track;
    for kind in [b"mdia", b"minf", b"stbl"] {
        let child = mp4_child(moov, table.body, table.end, kind).ok_or(ERR_LAYOUT)?;
        table = child;
    }
    let description = mp4_child(moov, table.body, table.end, b"stsd").ok_or(ERR_LAYOUT)?;
    if description.end - description.body < 8 {
        return Err(ERR_LAYOUT.into());
    }
    let entries = mp4_boxes(moov, description.body + 8, description.end)?;
    if entries.is_empty() {
        return Err(ERR_LAYOUT.into());
    }
    let entry = entries[0].clone();
    let fixed: usize = match &entry.kind {
        b"encv" => 78,
        b"enca" => 28,
        _ => return Ok(Vec::new()),
    };
    if entries.len() != 1 || entry.end - entry.body < fixed {
        return Err(ERR_LAYOUT.into());
    }
    let protection = mp4_child(moov, entry.body + fixed, entry.end, b"sinf").ok_or(ERR_LAYOUT)?;
    let format = mp4_child(moov, protection.body, protection.end, b"frma").ok_or(ERR_LAYOUT)?;
    let scheme = mp4_child(moov, protection.body, protection.end, b"schm").ok_or(ERR_LAYOUT)?;
    let information =
        mp4_child(moov, protection.body, protection.end, b"schi").ok_or(ERR_LAYOUT)?;
    if format.end - format.body < 4 || scheme.end - scheme.body < 8 {
        return Err(ERR_LAYOUT.into());
    }
    let scheme_type = &moov[scheme.body + 4..scheme.body + 8];
    if scheme_type != b"cenc" {
        return Err(format!(
            "视频用了暂不支持的加密方式 {}",
            String::from_utf8_lossy(scheme_type)
        ));
    }
    let encryption =
        mp4_child(moov, information.body, information.end, b"tenc").ok_or(ERR_LAYOUT)?;
    if encryption.end - encryption.body < 24 {
        return Err(ERR_LAYOUT.into());
    }
    let vector = moov[encryption.body + 7] as usize;
    if vector != 8 && vector != 16 {
        return Err(ERR_LAYOUT.into());
    }
    let mut boxes: HashMap<[u8; 4], Mp4Box> = HashMap::new();
    for child in mp4_boxes(moov, table.body, table.end)? {
        boxes.insert(child.kind, child);
    }
    let sizes = boxes.get(b"stsz").ok_or(ERR_LAYOUT)?;
    let runs = boxes.get(b"stsc").ok_or(ERR_LAYOUT)?;
    let auxiliary = boxes.get(b"senc").ok_or(ERR_LAYOUT)?;
    if sizes.end - sizes.body < 12 || auxiliary.end - auxiliary.body < 8 {
        return Err(ERR_LAYOUT.into());
    }
    let uniform = u32::from_be_bytes(moov[sizes.body + 4..sizes.body + 8].try_into().unwrap());
    let (size_rows, count) = mp4_table(moov, sizes, 8, 0)?;
    if uniform == 0 && count > size_rows.len() / 4 {
        return Err(ERR_LAYOUT.into());
    }
    let (run_rows, run_count) = mp4_table(moov, runs, 4, 12)?;
    let (offsets, wide): (Mp4Box, usize) = match boxes.get(b"co64") {
        Some(large) => (large.clone(), 8),
        None => (boxes.get(b"stco").cloned().unwrap_or_default(), 4),
    };
    let (offset_rows, chunk_count) = mp4_table(moov, &offsets, 4, wide)?;
    if offsets.kind == [0; 4] {
        return Err(ERR_LAYOUT.into());
    }
    let subsamples = moov[auxiliary.body + 3] & 2 != 0;
    let (aux_rows, aux_count) = mp4_table(moov, auxiliary, 4, 0)?;
    if aux_count != count {
        return Err(ERR_LAYOUT.into());
    }
    let mut samples: Vec<CencSample> = Vec::with_capacity(count);
    let mut run = 0usize;
    let mut aux_pos = 0usize;
    let mut chunk = 0usize;
    while chunk < chunk_count && samples.len() < count {
        while run + 1 < run_count
            && u32::from_be_bytes(
                run_rows[(run + 1) * 12..(run + 1) * 12 + 4]
                    .try_into()
                    .unwrap(),
            ) as usize
                <= chunk + 1
        {
            run += 1;
        }
        if run_count == 0 {
            return Err(ERR_LAYOUT.into());
        }
        let mut offset = u32::from_be_bytes(
            offset_rows[chunk * wide..chunk * wide + 4]
                .try_into()
                .unwrap(),
        ) as i64;
        if wide == 8 {
            offset = u64::from_be_bytes(
                offset_rows[chunk * wide..chunk * wide + 8]
                    .try_into()
                    .unwrap(),
            ) as i64;
        }
        for _ in 0..u32::from_be_bytes(run_rows[run * 12 + 4..run * 12 + 8].try_into().unwrap()) {
            if samples.len() == count {
                break;
            }
            let mut size = uniform as i64;
            if uniform == 0 {
                size = u32::from_be_bytes(
                    size_rows[samples.len() * 4..samples.len() * 4 + 4]
                        .try_into()
                        .unwrap(),
                ) as i64;
            }
            if aux_rows.len() - aux_pos < vector {
                return Err(ERR_LAYOUT.into());
            }
            let mut iv = [0u8; 16];
            iv[..vector].copy_from_slice(&aux_rows[aux_pos..aux_pos + vector]);
            aux_pos += vector;
            let mut spans: Vec<u32> = Vec::new();
            if subsamples {
                if aux_rows.len() - aux_pos < 2 {
                    return Err(ERR_LAYOUT.into());
                }
                let span_count =
                    u16::from_be_bytes(aux_rows[aux_pos..aux_pos + 2].try_into().unwrap()) as usize;
                aux_pos += 2;
                if aux_rows.len() - aux_pos < span_count * 6 {
                    return Err(ERR_LAYOUT.into());
                }
                spans.reserve(span_count * 2);
                for _ in 0..span_count {
                    spans.push(u16::from_be_bytes(
                        aux_rows[aux_pos..aux_pos + 2].try_into().unwrap(),
                    ) as u32);
                    spans.push(u32::from_be_bytes(
                        aux_rows[aux_pos + 2..aux_pos + 6].try_into().unwrap(),
                    ));
                    aux_pos += 6;
                }
            } else {
                spans = vec![0, size as u32];
            }
            samples.push(CencSample {
                offset,
                size,
                iv,
                spans,
            });
            offset += size;
        }
        chunk += 1;
    }
    if samples.len() != count {
        return Err(ERR_LAYOUT.into());
    }
    let format_kind: [u8; 4] = moov[format.body..format.body + 4].try_into().unwrap();
    moov[entry.start + 4..entry.start + 8].copy_from_slice(&format_kind);
    for kind in [b"senc", b"saiz", b"saio"] {
        if let Some(b) = boxes.get(kind) {
            moov[b.start + 4..b.start + 8].copy_from_slice(b"free");
        }
    }
    moov[protection.start + 4..protection.start + 8].copy_from_slice(b"free");
    Ok(samples)
}

/// Go newCENCLayout：moov 顶层须为单个 moov 盒，逐 trak 抽样本后按 offset 排序。
fn new_cenc_layout(
    moov: &mut [u8],
    start: i64,
    total: i64,
    key: &[u8],
) -> Result<CencLayout, String> {
    if key.len() != 16 && key.len() != 24 && key.len() != 32 {
        return Err("视频解密密钥无效".into());
    }
    let top = mp4_boxes(moov, 0, moov.len())?;
    if top.len() != 1 || top[0].kind != *b"moov" {
        return Err(ERR_LAYOUT.into());
    }
    let tracks = mp4_boxes(moov, top[0].body, top[0].end)?;
    let mut layout = CencLayout {
        round_keys: aes_expand_key(key),
        start,
        moov: moov.to_vec(),
        total,
        samples: Vec::new(),
    };
    for track in tracks {
        if track.kind != *b"trak" {
            continue;
        }
        layout.samples.extend(cenc_track_samples(moov, track)?);
    }
    layout.moov = moov.to_vec();
    layout.samples.sort_by_key(|s| s.offset);
    Ok(layout)
}

impl CencLayout {
    /// Go keystream：样本 IV 低 64 位按块序号预进位，再走标准 128 位 CTR；
    /// 先消耗 position%16 的流内偏移，再对 data 逐字节异或。
    fn keystream(&self, sample: &CencSample, position: i64, data: &mut [u8]) {
        let mut counter = sample.iv;
        let low = u64::from_be_bytes(counter[8..16].try_into().unwrap());
        let blocks = (position / 16) as u64;
        let (new_low, carry) = low.overflowing_add(blocks);
        counter[8..16].copy_from_slice(&new_low.to_be_bytes());
        if carry {
            let high = u64::from_be_bytes(counter[0..8].try_into().unwrap());
            counter[0..8].copy_from_slice(&high.wrapping_add(1).to_be_bytes());
        }
        let skip = position.rem_euclid(16) as usize;
        let counter_val = u128::from_be_bytes(counter);
        let total = skip + data.len();
        let mut ks = Vec::with_capacity(total);
        for k in 0..total.div_ceil(16) {
            let mut block = (counter_val + k as u128).to_be_bytes();
            aes_encrypt_block(&self.round_keys, &mut block);
            ks.extend_from_slice(&block);
        }
        for (i, b) in data.iter_mut().enumerate() {
            *b ^= ks[skip + i];
        }
    }

    /// Go apply：先把 moov 区间拷回数据流，再对每个样本的加密 span 做 CTR 解密。
    fn apply(&self, offset: i64, data: &mut [u8]) {
        let end = offset + data.len() as i64;
        let low = offset.max(self.start);
        let high = end.min(self.start + self.moov.len() as i64);
        if low < high {
            data[(low - offset) as usize..(high - offset) as usize].copy_from_slice(
                &self.moov[(low - self.start) as usize..(high - self.start) as usize],
            );
        }
        let first = self
            .samples
            .partition_point(|s| s.offset + s.size <= offset);
        for sample in &self.samples[first..] {
            if sample.offset >= end {
                break;
            }
            let (mut position, mut protected) = (sample.offset, 0i64);
            let mut span = 0usize;
            while span + 1 < sample.spans.len() {
                position += sample.spans[span] as i64;
                let length = sample.spans[span + 1] as i64;
                let low = offset.max(position);
                let high = end.min(position + length);
                if low < high {
                    let mut chunk =
                        data[(low - offset) as usize..(high - offset) as usize].to_vec();
                    self.keystream(sample, protected + low - position, &mut chunk);
                    data[(low - offset) as usize..(high - offset) as usize].copy_from_slice(&chunk);
                }
                position += length;
                protected += length;
                span += 2;
            }
        }
    }
}

fn cenc_layout_json(l: &CencLayout, key: &[u8]) -> String {
    let samples: Vec<String> = l
        .samples
        .iter()
        .map(|s| {
            let spans: Vec<String> = s.spans.iter().map(|v| v.to_string()).collect();
            format!(
                "{{\"offset\":{},\"size\":{},\"iv\":\"{}\",\"spans\":[{}]}}",
                s.offset,
                s.size,
                hex_encode(&s.iv),
                spans.join(",")
            )
        })
        .collect();
    format!(
        "{{\"key\":\"{}\",\"start\":{},\"total\":{},\"moov\":\"{}\",\"samples\":[{}]}}",
        hex_encode(key),
        l.start,
        l.total,
        hex_encode(&l.moov),
        samples.join(",")
    )
}

/// Port of `PortCencLayout` (`core/portapi_cenc.go:30`).
pub fn port_cenc_layout(
    moov_hex: String,
    start: i64,
    total: i64,
    key_hex: String,
) -> Result<String, String> {
    let mut moov = go_hex_decode(moov_hex.as_bytes());
    let key = go_hex_decode(key_hex.as_bytes());
    let layout = new_cenc_layout(&mut moov, start, total, &key)?;
    Ok(cenc_layout_json(&layout, &key))
}

/// Go json.Unmarshal 的类型错误文案（顶层非对象）。
fn go_unmarshal_value_err(value: &str) -> String {
    format!("json: cannot unmarshal {value} into Go value of type core.portCencLayoutJSON")
}

/// Go json.Unmarshal 的类型错误文案（结构体字段路径）。
fn go_unmarshal_field_err(value: &str, struct_name: &str, field: &str, ty: &str) -> String {
    format!(
        "json: cannot unmarshal {value} into Go struct field {struct_name}.{field} of type {ty}"
    )
}

/// Go UnmarshalTypeError 的 Value 词：按节点类型给名字。
/// 顶层错型用裸类型名（"number"），字段转换失败才带数字字面量（见调用处）。
fn go_type_value(node: &Node) -> String {
    match node.kind {
        Kind::Number => "number".into(),
        Kind::String => "string".into(),
        Kind::Bool => "bool".into(),
        Kind::Array => "array".into(),
        Kind::Object => "object".into(),
        Kind::Null => "null".into(),
    }
}

/// 字段转换失败的 Value 词：数字带原文字面量（Go v1 decode.go 语义）。
fn go_field_value(node: &Node) -> String {
    if node.kind == Kind::Number {
        format!("number {}", node.lit)
    } else {
        go_type_value(node)
    }
}

/// Go strconv.ParseInt(lit, 10, 64) 语义：仅十进制整数，带范围校验。
fn go_parse_i64(lit: &str) -> Option<i64> {
    let body = lit.strip_prefix('+').unwrap_or(lit);
    let (sign, digits) = match body.strip_prefix('-') {
        Some(rest) => (-1i128, rest),
        None => (1i128, body),
    };
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut acc: i128 = 0;
    for c in digits.bytes() {
        acc = acc * 10 + (c - b'0') as i128;
        if acc > u64::MAX as i128 {
            return None;
        }
    }
    let v = sign * acc;
    if v < i64::MIN as i128 || v > i64::MAX as i128 {
        return None;
    }
    Some(v as i64)
}

/// Go strconv.ParseUint(lit, 10, 32) 语义。
fn go_parse_u32(lit: &str) -> Option<u32> {
    let digits = lit.strip_prefix('+').unwrap_or(lit);
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut acc: u64 = 0;
    for c in digits.bytes() {
        acc = acc * 10 + (c - b'0') as u64;
        if acc > u32::MAX as u64 {
            return None;
        }
    }
    Some(acc as u32)
}

/// Port of `PortCencApply` (`core/portapi_cenc.go:50`).
pub fn port_cenc_apply(
    layout_json: String,
    offset: i64,
    data_hex: String,
) -> Result<String, String> {
    // Go json.Unmarshal 语义：语法错误逐字对齐；null → 零值；非对象 → 类型错误；
    // 字段按 JSON 顺序解码，首个类型错误即返回；未知字段忽略。
    let node = go_compat::json::parse(layout_json.as_bytes())?;
    let layout = if node.kind == Kind::Null {
        // Unmarshal(null, &l) 无操作，字段全零
        PortLayoutJson::default()
    } else if node.kind == Kind::Object {
        let mut l = PortLayoutJson::default();
        for (name, value) in &node.obj {
            match name.as_str() {
                "key" | "moov" | "iv" => {
                    if value.kind != Kind::Null {
                        if value.kind != Kind::String {
                            return Err(go_unmarshal_field_err(
                                &go_field_value(value),
                                "portCencLayoutJSON",
                                name,
                                "string",
                            ));
                        }
                        if name == "key" {
                            l.key = value.str_val.clone();
                        } else if name == "moov" {
                            l.moov = value.str_val.clone();
                        }
                    }
                }
                "start" | "total" => {
                    if value.kind != Kind::Null {
                        let n = if value.kind == Kind::Number {
                            go_parse_i64(&value.lit)
                        } else {
                            None
                        };
                        match n {
                            Some(v) => {
                                if name == "start" {
                                    l.start = v;
                                } else {
                                    l.total = v;
                                }
                            }
                            None => {
                                return Err(go_unmarshal_field_err(
                                    &go_type_value(value),
                                    "portCencLayoutJSON",
                                    name,
                                    "int64",
                                ));
                            }
                        }
                    }
                }
                "samples" => {
                    if value.kind == Kind::Null {
                        continue;
                    }
                    if value.kind != Kind::Array {
                        return Err(go_unmarshal_field_err(
                            &go_field_value(value),
                            "portCencLayoutJSON",
                            "samples",
                            "[]core.portCencSampleJSON",
                        ));
                    }
                    {
                        for element in &value.arr {
                            if element.kind == Kind::Null {
                                continue;
                            }
                            if element.kind != Kind::Object {
                                return Err(go_unmarshal_field_err(
                                    &go_type_value(element),
                                    "portCencSampleJSON",
                                    "samples",
                                    "core.portCencSampleJSON",
                                ));
                            }
                            let mut sample = PortSampleJson::default();
                            for (sub, item) in &element.obj {
                                match sub.as_str() {
                                    "offset" | "size" => {
                                        if item.kind != Kind::Null {
                                            let n = if item.kind == Kind::Number {
                                                go_parse_i64(&item.lit)
                                            } else {
                                                None
                                            };
                                            match n {
                                                Some(v) => {
                                                    if sub == "offset" {
                                                        sample.offset = v;
                                                    } else {
                                                        sample.size = v;
                                                    }
                                                }
                                                None => {
                                                    return Err(go_unmarshal_field_err(
                                                        &go_field_value(item),
                                                        "portCencSampleJSON",
                                                        &format!("samples.{sub}"),
                                                        "int64",
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                    "iv" => {
                                        if item.kind != Kind::Null {
                                            if item.kind != Kind::String {
                                                return Err(go_unmarshal_field_err(
                                                    &go_field_value(item),
                                                    "portCencSampleJSON",
                                                    "samples.iv",
                                                    "string",
                                                ));
                                            }
                                            sample.iv = item.str_val.clone();
                                        }
                                    }
                                    "spans" => {
                                        if item.kind == Kind::Null {
                                            continue;
                                        }
                                        if item.kind != Kind::Array {
                                            return Err(go_unmarshal_field_err(
                                                &go_field_value(item),
                                                "portCencSampleJSON",
                                                "samples.spans",
                                                "[]uint32",
                                            ));
                                        }
                                        {
                                            for span in &item.arr {
                                                if span.kind == Kind::Null {
                                                    continue;
                                                }
                                                let n = if span.kind == Kind::Number {
                                                    go_parse_u32(&span.lit)
                                                } else {
                                                    None
                                                };
                                                match n {
                                                    Some(v) => sample.spans.push(v),
                                                    None => {
                                                        return Err(go_unmarshal_field_err(
                                                            &go_type_value(span),
                                                            "portCencSampleJSON",
                                                            "samples.spans",
                                                            "uint32",
                                                        ));
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            l.samples.push(sample);
                        }
                    }
                }
                _ => {}
            }
        }
        l
    } else {
        return Err(go_unmarshal_value_err(&go_type_value(&node)));
    };
    let key = go_hex_decode(layout.key.as_bytes());
    if key.len() != 16 && key.len() != 24 && key.len() != 32 {
        return Err("视频解密密钥无效".into());
    }
    let moov = go_hex_decode(layout.moov.as_bytes());
    let state = CencLayout {
        round_keys: aes_expand_key(&key),
        start: layout.start,
        moov,
        total: layout.total,
        samples: layout
            .samples
            .iter()
            .map(|s| {
                let iv_bytes = go_hex_decode(s.iv.as_bytes());
                let mut iv = [0u8; 16];
                iv.copy_from_slice(&iv_bytes[..16.min(iv_bytes.len())]);
                CencSample {
                    offset: s.offset,
                    size: s.size,
                    iv,
                    spans: s.spans.clone(),
                }
            })
            .collect(),
    };
    let mut data = go_hex_decode(data_hex.as_bytes());
    state.apply(offset, &mut data);
    Ok(hex_encode(&data))
}
