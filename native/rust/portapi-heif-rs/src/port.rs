//! Rust port of `core/image_heif.go`: HEIC/HEVC 封面容器解析。
//!
//! 逐行对齐 Go 语义：heifReader 的粘滞错误、盒解析的 4096 上限、
//! pitm/iinf/ipma/iloc 的版本分支、hvcC/ispe/irot/imir 属性、
//! iloc 数据抽取与 hvcC → AnnexB 转换。错误文案逐字保留。

use go_compat::gocrypto::{go_hex_decode, hex_encode};

/// Go 侧 nativeCoverMaxBytes = 20 << 20。
const NATIVE_COVER_MAX_BYTES: i64 = 20 << 20;

type BoxKind = [u8; 4];

struct HeifBox {
    kind: BoxKind,
    data: Vec<u8>,
}

/// Go heifReader：data + 粘滞 err，任一步失败后后续 take/uint 全部空转。
struct HeifReader<'a> {
    data: &'a [u8],
    err: Option<&'static str>,
}

impl<'a> HeifReader<'a> {
    fn take(&mut self, size: i64) -> &'a [u8] {
        if self.err.is_some() || size < 0 || size > self.data.len() as i64 {
            self.err = Some("HEIC 数据不完整");
            return &[];
        }
        let (value, rest) = self.data.split_at(size as usize);
        self.data = rest;
        value
    }

    fn uint(&mut self, size: i64) -> u64 {
        if !(0..=8).contains(&size) {
            self.err = Some("HEIC 字段长度无效");
            return 0;
        }
        let mut value = 0u64;
        for &part in self.take(size) {
            value = value << 8 | part as u64;
        }
        value
    }
}

/// Go heifBoxes：连续盒解析；size==1 走 64 位扩展头，size==0 取余下全部。
fn heif_boxes(mut data: &[u8]) -> Result<Vec<HeifBox>, String> {
    let mut boxes = Vec::new();
    while !data.is_empty() {
        if data.len() < 8 || boxes.len() >= 4096 {
            return Err("HEIC 容器结构无效".into());
        }
        let mut size = u32::from_be_bytes(data[0..4].try_into().unwrap()) as u64;
        let mut header = 8usize;
        if size == 1 {
            if data.len() < 16 {
                return Err("HEIC 容器头不完整".into());
            }
            size = u64::from_be_bytes(data[8..16].try_into().unwrap());
            header = 16;
        } else if size == 0 {
            size = data.len() as u64;
        }
        if size < header as u64 || size > data.len() as u64 {
            return Err("HEIC 容器长度无效".into());
        }
        boxes.push(HeifBox {
            kind: data[4..8].try_into().unwrap(),
            data: data[header..size as usize].to_vec(),
        });
        data = &data[size as usize..];
    }
    Ok(boxes)
}

/// Go heifBoxData：首个匹配 kind 的盒数据，没有则空（Go nil）。
fn heif_box_data<'b>(boxes: &'b [HeifBox], kind: &BoxKind) -> &'b [u8] {
    for b in boxes {
        if b.kind == *kind {
            return &b.data;
        }
    }
    &[]
}

/// Go isHEICImage：ftyp 头 + 品牌表（跳过 offset 12）里出现 HEIC 家族即真。
fn is_heic_image(data: &[u8]) -> bool {
    if data.len() < 16 || &data[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes(data[0..4].try_into().unwrap()) as u64;
    if size < 16 || size > data.len() as u64 || size > 256 {
        return false;
    }
    let mut offset = 8usize;
    while offset + 4 <= size as usize {
        if offset == 12 {
            offset += 4;
            continue;
        }
        if matches!(
            &data[offset..offset + 4],
            b"heic" | b"heix" | b"hevc" | b"hevx"
        ) {
            return true;
        }
        offset += 4;
    }
    false
}

/// Go extractHEICImage：meta → pitm 主图 ID → iinf 校验 → iprp 属性 → iloc 数据 → AnnexB。
fn extract_heic_image(data: &[u8]) -> Result<(Vec<u8>, Vec<String>), String> {
    if data.len() as i64 > NATIVE_COVER_MAX_BYTES || !is_heic_image(data) {
        return Err("不是支持的 HEIC 封面".into());
    }
    let boxes = heif_boxes(data)?;
    let meta = heif_box_data(&boxes, b"meta");
    if meta.len() < 4 || meta[0] != 0 {
        return Err("HEIC 缺少图片元数据".into());
    }
    let children = heif_boxes(&meta[4..])?;
    let mut primary = HeifReader {
        data: heif_box_data(&children, b"pitm"),
        err: None,
    };
    let version = primary.uint(1);
    primary.take(3);
    let id_size = if version == 1 { 4 } else { 2 };
    let item_id = primary.uint(id_size);
    if primary.err.is_some() || version > 1 || item_id == 0 {
        return Err("HEIC 主图片标识无效".into());
    }
    validate_heic_item(heif_box_data(&children, b"iinf"), item_id)?;
    let (config, filters) = heif_item_properties(heif_box_data(&children, b"iprp"), item_id)?;
    let item = heif_item_data(
        heif_box_data(&children, b"iloc"),
        item_id,
        data,
        heif_box_data(&children, b"idat"),
    )?;
    Ok((heif_annex_b(&config, &item)?, filters))
}

/// Go validateHEICItem：iinf 里找 itemID，要求 infe v2/v3、未保护、hvc1 类型。
fn validate_heic_item(data: &[u8], item_id: u64) -> Result<(), String> {
    let mut reader = HeifReader { data, err: None };
    let version = reader.uint(1);
    reader.take(3);
    let count_size = if version == 1 { 4 } else { 2 };
    let count = reader.uint(count_size);
    if reader.err.is_some() || version > 1 {
        return Err("HEIC 图片信息无效".into());
    }
    let boxes = heif_boxes(reader.data).map_err(|_| "HEIC 图片信息不完整".to_string())?;
    if count != boxes.len() as u64 {
        return Err("HEIC 图片信息不完整".into());
    }
    for b in &boxes {
        if b.kind != *b"infe" {
            continue;
        }
        let mut item = HeifReader {
            data: &b.data,
            err: None,
        };
        let version = item.uint(1);
        item.take(3);
        let id_size = if version == 3 { 4 } else { 2 };
        let id = item.uint(id_size);
        let protected = item.uint(2);
        let kind = item.take(4);
        if id == item_id {
            if item.err.is_some()
                || (version != 2 && version != 3)
                || protected != 0
                || kind != b"hvc1"
            {
                return Err("HEIC 封面不是独立的 HEVC 图片".into());
            }
            return Ok(());
        }
    }
    Err("HEIC 主图片不存在".into())
}

/// Go heifItemProperties：ipma 关联表里收集 itemID 的 hvcC 配置与 irot/imir 滤镜，
/// ispe 给出宽高（≤4096 且非零）。
fn heif_item_properties(data: &[u8], item_id: u64) -> Result<(Vec<u8>, Vec<String>), String> {
    let boxes = heif_boxes(data)?;
    let properties = heif_boxes(heif_box_data(&boxes, b"ipco"))?;
    let mut reader = HeifReader {
        data: heif_box_data(&boxes, b"ipma"),
        err: None,
    };
    let version = reader.uint(1);
    let flags = reader.uint(3);
    let count = reader.uint(4);
    if version > 1 || count > 4096 || reader.err.is_some() {
        return Err("HEIC 图片属性无效".into());
    }
    let mut config: Vec<u8> = Vec::new();
    let mut filters: Vec<String> = Vec::new();
    let (mut width, mut height) = (0u64, 0u64);
    let mut entry = 0u64;
    while entry < count && reader.err.is_none() {
        let id_size = if version == 1 { 4 } else { 2 };
        let id = reader.uint(id_size);
        let associations = reader.uint(1);
        let mut association = 0u64;
        while association < associations && reader.err.is_none() {
            let mut index = reader.uint(1) & 127;
            if flags & 1 != 0 {
                index = index << 8 | reader.uint(1);
            }
            if id != item_id || index == 0 {
                association += 1;
                continue;
            }
            if index > properties.len() as u64 {
                return Err("HEIC 属性索引越界".into());
            }
            let property = &properties[index as usize - 1];
            if property.kind == *b"hvcC" {
                config = property.data.clone();
            } else if property.kind == *b"ispe" {
                if property.data.len() != 12 {
                    return Err("HEIC 图片尺寸无效".into());
                }
                width = u32::from_be_bytes(property.data[4..8].try_into().unwrap()) as u64;
                height = u32::from_be_bytes(property.data[8..12].try_into().unwrap()) as u64;
            } else if property.kind == *b"irot" || property.kind == *b"imir" {
                if property.data.len() != 1 {
                    return Err("HEIC 图片方向无效".into());
                }
                if property.kind == *b"imir" {
                    filters.push(
                        if property.data[0] & 1 == 0 {
                            "hflip"
                        } else {
                            "vflip"
                        }
                        .into(),
                    );
                } else {
                    match property.data[0] & 3 {
                        1 => filters.push("transpose=cclock".into()),
                        2 => {
                            filters.push("hflip".into());
                            filters.push("vflip".into());
                        }
                        3 => filters.push("transpose=clock".into()),
                        _ => {}
                    }
                }
            }
            association += 1;
        }
        entry += 1;
    }
    if reader.err.is_some()
        || config.len() < 23
        || width == 0
        || height == 0
        || width > 4096
        || height > 4096
    {
        return Err("HEIC 编码信息或图片尺寸无效".into());
    }
    Ok((config, filters))
}

/// Go heifItemData：iloc 抽取 itemID 的分片数据；method 0 取原文件、1 取 idat 内联；
/// 分片可指定基址/偏移/长度（0 = 到末尾），总长受 20MB 封顶。
fn heif_item_data(
    data: &[u8],
    item_id: u64,
    file: &[u8],
    inline: &[u8],
) -> Result<Vec<u8>, String> {
    let mut reader = HeifReader { data, err: None };
    let version = reader.uint(1);
    reader.take(3);
    let lengths = reader.uint(1);
    let offsets = reader.uint(1);
    let (offset_size, length_size) = ((lengths >> 4) as i64, (lengths & 15) as i64);
    let (base_size, mut index_size) = ((offsets >> 4) as i64, 0i64);
    if version > 0 {
        index_size = (offsets & 15) as i64;
    }
    let count_size = if version == 2 { 4 } else { 2 };
    let count = reader.uint(count_size);
    if reader.err.is_some()
        || version > 2
        || count > 4096
        || offset_size > 8
        || length_size > 8
        || base_size > 8
        || index_size > 8
    {
        return Err("HEIC 图片位置无效".into());
    }
    let mut result: Vec<u8> = Vec::new();
    let mut entry = 0u64;
    while entry < count && reader.err.is_none() {
        let id = reader.uint(count_size);
        let mut method = 0u64;
        if version > 0 {
            method = reader.uint(2) & 15;
        }
        let reference = reader.uint(2);
        let base = reader.uint(base_size);
        let extents = reader.uint(2);
        if extents > 4096 || (id == item_id && (reference != 0 || method > 1)) {
            return Err("HEIC 不支持外部图片引用".into());
        }
        let mut extent = 0u64;
        while extent < extents && reader.err.is_none() {
            reader.uint(index_size);
            let offset = reader.uint(offset_size);
            let length = reader.uint(length_size);
            if id != item_id || reader.err.is_some() {
                extent += 1;
                continue;
            }
            let source = if method == 1 { inline } else { file };
            if base > source.len() as u64 || offset > source.len() as u64 - base {
                return Err("HEIC 图片偏移越界".into());
            }
            let start = base + offset;
            let mut length = length;
            if length == 0 {
                length = source.len() as u64 - start;
            }
            if length > source.len() as u64 - start
                || length > (NATIVE_COVER_MAX_BYTES - result.len() as i64) as u64
            {
                return Err("HEIC 图片长度越界".into());
            }
            result.extend_from_slice(&source[start as usize..(start + length) as usize]);
            extent += 1;
        }
        entry += 1;
    }
    if reader.err.is_some() || result.is_empty() {
        return Err("HEIC 图片数据缺失".into());
    }
    Ok(result)
}

/// Go heifAnnexB：hvcC 的数组 NAL（补 4 字节起始码）+ item 按 lengthSize 切分。
fn heif_annex_b(config: &[u8], item: &[u8]) -> Result<Vec<u8>, String> {
    if config.len() < 23 || config[0] != 1 {
        return Err("HEIC 解码配置无效".into());
    }
    let mut result: Vec<u8> = Vec::new();
    fn append_nal(result: &mut Vec<u8>, data: &[u8]) -> Result<(), String> {
        if data.len() < 2 || data.len() as i64 > NATIVE_COVER_MAX_BYTES - 4 - result.len() as i64 {
            return Err("HEIC 编码数据长度无效".into());
        }
        result.extend_from_slice(&[0, 0, 0, 1]);
        result.extend_from_slice(data);
        Ok(())
    }
    let mut reader = HeifReader {
        data: &config[23..],
        err: None,
    };
    let mut array = 0i64;
    while array < config[22] as i64 && reader.err.is_none() {
        reader.uint(1);
        let count = reader.uint(2);
        if count > 4096 {
            return Err("HEIC 解码配置过大".into());
        }
        let mut index = 0u64;
        while index < count && reader.err.is_none() {
            let size = reader.uint(2);
            append_nal(&mut result, reader.take(size as i64))?;
            index += 1;
        }
        array += 1;
    }
    if reader.err.is_some() || !reader.data.is_empty() || result.is_empty() {
        return Err("HEIC 解码配置不完整".into());
    }
    let mut reader = HeifReader {
        data: item,
        err: None,
    };
    let length_size = (config[21] & 3) as i64 + 1;
    let mut count = 0i64;
    while !reader.data.is_empty() {
        let size = reader.uint(length_size);
        if reader.err.is_some() || size > reader.data.len() as u64 || count >= 4096 {
            return Err("HEIC 图片编码不完整".into());
        }
        append_nal(&mut result, reader.take(size as i64))?;
        count += 1;
    }
    Ok(result)
}

/// Port of `PortHeicIsImage` (`core/portapi_heif.go:13`).
pub fn port_heic_is_image(data_hex: String) -> Result<bool, String> {
    Ok(is_heic_image(&go_hex_decode(data_hex.as_bytes())))
}

/// Port of `PortHeicExtract` (`core/portapi_heif.go:18`).
pub fn port_heic_extract(data_hex: String) -> Result<String, String> {
    let (data, filters) = extract_heic_image(&go_hex_decode(data_hex.as_bytes()))?;
    let filters_json: Vec<String> = filters.iter().map(|f| format!("\"{f}\"")).collect();
    Ok(format!(
        "{{\"data\":\"{}\",\"filters\":[{}]}}",
        hex_encode(&data),
        filters_json.join(",")
    ))
}
