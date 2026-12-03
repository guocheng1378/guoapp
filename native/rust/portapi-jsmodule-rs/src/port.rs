//! The Rust port of `core/portapi_jsmodule.go`.
//!
//! 第 79 单元：JS 模块运行时层（goja → rquickjs/QuickJS）。桥接口径见 Go 文件头：
//! - 全部导出单值返回，业务错误以 "ERR:" 前缀内联（Err 会被桥接 unwrap panic）；
//! - JS 引擎错误文本不承诺跨引擎一致，统一归一为「错误类名」；
//! - PortJsHostEval 输出 = json.Marshal(value.Export())：goja 数字导出整数域
//!   |x| ≤ 2^53 走 int64、其余 float64，[]byte/Uint8Array 走 base64，对象键序
//!   为字节序；NaN/±Inf 与函数值报 "json: unsupported *"；
//! - fetch 族原语在录制中不可调用（downloader 恒 nil）：Go 侧 panic 逃逸，
//!   Rust 侧用 thread-local panic 标记 + 哨兵异常把 panic 带出 QuickJS C 栈，
//!   在 ctx.with 之外重放（panic 穿越宿主闭包会 abort）。

#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use go_compat::gob64::b64_decode_std;
use go_compat::gocrypto::{
    aes_decrypt_block, aes_encrypt_block, aes_expand_key, base64_std, gcm_open_aad, gcm_seal,
    go_hex_decode, hex_encode, md5,
};
use go_compat::gofmt::go_g_format;
use go_compat::gostruct::{decode_bool, decode_int, decode_string, err_field, err_top};
use go_compat::gotime::{civil_from_days, format_rfc3339};
use go_compat::json as gojson;
use go_compat::json::{Kind, Node, go_float_json, go_quote};
use go_compat::stdlib::{
    go_f64_to_i64, go_parse_f64, resolve_reference, url_hostname_bytes, url_parse,
    valid_optional_port,
};
use p256::{PublicKey, SecretKey};
use portapi_html_parser_rs::dom::{Arena, ELEMENT_NODE, TEXT_NODE};
use portapi_html_parser_rs::parse::parse_with_options;
use portapi_html_parser_rs::tokenizer::go_lossy;
use portapi_jsmanifest_rs::port::{
    ManifestRuntime, manifest_lane_of_raw, manifest_preserve_integers_raw,
    port_manifest_runtime_decode,
};
use rquickjs::{
    Coerced, Ctx, Exception, Filter, Function, Object, TypedArray, Value,
    function::{Args, Rest},
};
use sha2::Digest;

// ---------- 常量（与 Go js_module_host.go 一致） ----------

/// 单模块共享缓存的最大条目数。
const MODULE_CACHE_ENTRIES: usize = 512;
/// 单条缓存的最大字节数。
const MODULE_CACHE_VALUE_BYTES: usize = 1 << 20;
/// HKDF 派生字节数的上限。
const MODULE_DERIVED_BYTES: usize = 1024;
/// parseHtml 的输入上限。
const MODULE_HTML_BYTES: usize = 8 << 20;
/// 预约票据的有效期：超时未消费即作废。
const MODULE_RESERVE_TTL: Duration = Duration::from_secs(30);
/// Go panic 恢复形态的运行时错误文本（fetch 族 nil downloader）。
const RUNTIME_ERR_MSG: &str = "runtime error: invalid memory address or nil pointer dereference";
/// 哨兵异常名：宿主闭包用它把 panic 标记带出 QuickJS C 栈。
const SENTINEL_NAME: &str = "__rust_panic__";

// ---------- panic 标记（thread-local，宿主闭包 → port 函数） ----------

thread_local! {
    static PANIC_MSG: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// 宿主闭包在 Go 侧会 panic 的位置先打标记，再抛哨兵异常。
fn set_panic(msg: &str) {
    PANIC_MSG.with(|p| *p.borrow_mut() = Some(msg.to_string()));
}

/// port 函数在 ctx.with 返回后取走标记：有值即 Go 侧发生了 panic。
fn take_panic() -> Option<String> {
    PANIC_MSG.with(|p| p.borrow_mut().take())
}

/// 测试库静默 panic 输出（call_json 会捕获 panic 载荷，无需打印）。
fn silence_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|_| {}));
    });
}

// ---------- 实例注册表 ----------

/// 模块实例的可变状态：共享缓存与预约票据表。
#[derive(Default)]
struct ModuleState {
    /// key → (值, 过期时间 None=不过期)。
    caches: HashMap<String, (String, Option<Instant>)>,
    /// lane → (票据数, 过期时间)。
    reservations: HashMap<String, (i64, Instant)>,
    /// 单调递增的票据号。
    reserve_ticket: u64,
}

/// 一个模块实例：QuickJS 上下文 + 共享状态 + 展示名。
/// Context 是引用计数句柄（Clone 廉价），state 在 Arc<Mutex> 后共享。
/// state 由 build_host_object 的宿主闭包直接持有（对齐 Go jsModule 持有 state），
/// 实例本身不再读取，保留字段以维持 Free 即整体释放的生命周期语义。
#[derive(Clone)]
struct ModuleInstance {
    ctx: rquickjs::Context,
    #[allow(dead_code)]
    state: Arc<Mutex<ModuleState>>,
    /// manifest.displayName()（错误消息用）。
    name: String,
}

/// 句柄 → 实例表（录制/对拍单线程使用，防御性加锁；LazyLock 规避 const 限制）。
static INSTANCES: LazyLock<Mutex<HashMap<String, ModuleInstance>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
/// 实例句柄序号（仅成功创建时占号）。
static SEQ: AtomicUsize = AtomicUsize::new(0);

/// 加锁（防毒化：panic 穿越时仍可继续）。
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------- 错误归一助手 ----------

/// 提取 JS 引擎错误类名（"TypeError: ... at 1:2" → "TypeError"）。
fn js_engine_err_class(msg: &str) -> String {
    if let Some(idx) = msg.find(':')
        && idx > 0
    {
        return msg[..idx].to_string();
    }
    msg.to_string()
}

/// 归一模块调用错误：panic 恢复形态丢弃 Go panic 细节，JS 异常形态保留类名。
fn js_module_call_err(msg: &str) -> String {
    const MARKER: &str = "失败：";
    if msg.starts_with("模块 ")
        && let Some(idx) = msg.find(MARKER)
    {
        let rest = &msg[idx + MARKER.len()..];
        return format!(
            "{} {}",
            &msg[..idx + MARKER.len()],
            js_engine_err_class(rest)
        );
    }
    if msg.starts_with("json: unsupported type") {
        return "json: unsupported type".to_string();
    }
    if msg.starts_with("json: unsupported value") {
        return "json: unsupported value".to_string();
    }
    js_engine_err_class(msg)
}

/// 构造带名字的 Error 并抛出（goja NewGoError 形态：类名 GoError）。
fn throw_named_error(ctx: &Ctx<'_>, name: &str, msg: &str) -> rquickjs::Error {
    let src = format!(
        "(function(){{var e=new Error({});e.name={};return e;}})()",
        go_quote(msg),
        go_quote(name)
    );
    match ctx.eval::<Value<'_>, _>(src) {
        Ok(v) => ctx.throw(v),
        // eval 失败退化为抛 undefined（类名归一后仍是 name）。
        Err(_) => ctx.throw(Value::new_undefined(ctx.clone())),
    }
}

/// 抛 GoError（宿主 Go 错误经 goja 转换后的类名）。
fn throw_go_error(ctx: &Ctx<'_>, msg: &str) -> rquickjs::Error {
    throw_named_error(ctx, "GoError", msg)
}

/// 抛哨兵异常（宿主 panic 路径：先打标记再抛，JS try/catch 捕不掉）。
fn throw_sentinel(ctx: &Ctx<'_>) -> rquickjs::Error {
    set_panic(RUNTIME_ERR_MSG);
    throw_named_error(ctx, SENTINEL_NAME, RUNTIME_ERR_MSG)
}

/// 异常文本：Error 对象 → "name: message"；其余 → ToString + " at <eval>"
/// （goja 对非 Error 抛出值的呈现形态）。
fn exception_text(_ctx: &Ctx<'_>, value: &Value<'_>) -> String {
    if let Some(obj) = value.clone().into_object()
        && let Some(exc) = Exception::from_object(obj)
    {
        let name = exc
            .as_object()
            .get::<_, Option<Coerced<String>>>("name")
            .ok()
            .flatten()
            .map(|c| c.0)
            .unwrap_or_else(|| "Error".to_string());
        let msg = exc.message().unwrap_or_default();
        return format!("{name}: {msg}");
    }
    // 非 Error 对象/原始值：goja 以 String() + 位置栈呈现。
    let text = value
        .get::<Coerced<String>>()
        .map(|c| c.0)
        .unwrap_or_default();
    format!("{text} at <eval>")
}

// ---------- 数字格式（Go json.Marshal / %v 口径） ----------

/// goja 数字导出的 json.Marshal 文本：整数域 |x| ≤ 2^53 走 int64，-0 → "-0"。
fn go_number_export(x: f64) -> Result<String, String> {
    if x.is_nan() {
        return Err("json: unsupported value: NaN".to_string());
    }
    if x.is_infinite() {
        return Err(format!(
            "json: unsupported value: {}",
            if x > 0.0 { "+Inf" } else { "-Inf" }
        ));
    }
    if x == 0.0 && x.is_sign_negative() {
        return Ok("-0".to_string());
    }
    if x.fract() == 0.0 && x.abs() <= 9_007_199_254_740_992.0 {
        return Ok(format!("{}", x as i64));
    }
    go_float_json(x).ok_or_else(|| "json: unsupported value: out of range".to_string())
}

/// Go %v 对 float64 的输出（%g 最短表示；NaN/±Inf/-0 特判）。
fn go_number_sprint(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "+Inf" } else { "-Inf" }.to_string();
    }
    if x == 0.0 && x.is_sign_negative() {
        return "-0".to_string();
    }
    if x.fract() == 0.0 && x.abs() <= 9_007_199_254_740_992.0 {
        return format!("{}", x as i64);
    }
    go_g_format(x)
}

// ---------- JS 值读取助手 ----------

/// JS 字符串值（ToString 强转，goja value.String() 口径）。
fn coerced_string(value: &Value<'_>) -> String {
    value
        .get::<Coerced<String>>()
        .map(|c| c.0)
        .unwrap_or_default()
}

/// 缺失/undefined/null → ""，其余 ToString（jsArgString 口径）。
fn js_arg_string(args: &Rest<Value<'_>>, index: usize) -> String {
    match args.0.get(index) {
        Some(v) if !v.is_undefined() && !v.is_null() => coerced_string(v),
        _ => String::new(),
    }
}

/// goja ToInteger：ToNumber 后向零截断（NaN→0，字符串按数值解析）。
fn js_to_integer(value: &Value<'_>) -> i64 {
    if let Some(b) = value.as_bool() {
        return i64::from(b);
    }
    if value.is_null() || value.is_undefined() {
        return 0;
    }
    if let Some(n) = value.as_number() {
        return go_f64_to_i64(n);
    }
    if value.is_string() {
        let s = coerced_string(value);
        return go_parse_f64(&s).map(go_f64_to_i64).unwrap_or(0);
    }
    0
}

/// 缺失/undefined → fallback，其余 ToInteger（jsArgInt 口径；null → 0）。
fn js_arg_int(args: &Rest<Value<'_>>, index: usize, fallback: i64) -> i64 {
    match args.0.get(index) {
        Some(v) if !v.is_undefined() => js_to_integer(v),
        _ => fallback,
    }
}

/// jsBytes：undefined/null → 空；ArrayBuffer/Uint8Array → 原始字节；
/// 字符串 → UTF-8 字节；数组形态 → length + 逐下标 ToInteger 截断 u8。
fn js_bytes<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> Vec<u8> {
    if value.is_undefined() || value.is_null() {
        return Vec::new();
    }
    if let Some(ab) = rquickjs::ArrayBuffer::from_value(value.clone()) {
        return ab.as_bytes().map(<[u8]>::to_vec).unwrap_or_default();
    }
    if let Ok(ta) = TypedArray::<u8>::from_value(value.clone()) {
        return ta.as_bytes().map(<[u8]>::to_vec).unwrap_or_default();
    }
    if let Some(s) = value.clone().into_string() {
        return s.to_string().map(|v| v.into_bytes()).unwrap_or_default();
    }
    if let Some(obj) = value.as_object() {
        let length = obj
            .get::<_, Value>("length")
            .ok()
            .and_then(|v| v.as_number())
            .map(go_f64_to_i64)
            .unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..length.max(0) {
            let item: Value = obj
                .get(i.to_string())
                .unwrap_or_else(|_| Value::new_undefined(ctx.clone()));
            out.push(js_to_integer(&item) as u8);
        }
        return out;
    }
    Vec::new()
}

/// 字节结果 → Uint8Array（宿主闭包返回值口径）。
fn bytes_value<'js>(ctx: &Ctx<'js>, data: Vec<u8>) -> rquickjs::Result<Value<'js>> {
    TypedArray::<u8>::new(ctx.clone(), data).map(|t| t.into_value())
}

/// 字符串结果 → JS 字符串。
fn str_value<'js>(ctx: &Ctx<'js>, s: &str) -> rquickjs::Result<Value<'js>> {
    rquickjs::String::from_str(ctx.clone(), s).map(|s| s.into_value())
}

// ---------- JSON 节点 → JS 值 ----------

/// Go json 解码出的 any → goja ToValue（数字经 float64，重复键后者覆盖）。
fn node_to_js<'js>(ctx: &Ctx<'js>, node: &Node) -> rquickjs::Result<Value<'js>> {
    match node.kind {
        Kind::Null => Ok(Value::new_null(ctx.clone())),
        Kind::Bool => Ok(Value::new_bool(ctx.clone(), node.bool_val)),
        Kind::Number => Ok(Value::new_number(ctx.clone(), node.num)),
        Kind::String => str_value(ctx, &node.str_val),
        Kind::Array => {
            let arr = rquickjs::Array::new(ctx.clone())?;
            for (i, item) in node.arr.iter().enumerate() {
                arr.set(i, node_to_js(ctx, item)?)?;
            }
            Ok(arr.into_value())
        }
        Kind::Object => {
            let obj = Object::new(ctx.clone())?;
            for (key, item) in &node.obj {
                obj.set(key.clone(), node_to_js(ctx, item)?)?;
            }
            Ok(obj.into_value())
        }
    }
}

/// serde_json::Value → JS 值（parseHtml/manifest.config 的树）。
fn json_value_to_js<'js>(ctx: &Ctx<'js>, v: &serde_json::Value) -> rquickjs::Result<Value<'js>> {
    match v {
        serde_json::Value::Null => Ok(Value::new_null(ctx.clone())),
        serde_json::Value::Bool(b) => Ok(Value::new_bool(ctx.clone(), *b)),
        // serde_json::Number 的 as_f64 对整数也返回 Some（转 f64）。
        serde_json::Value::Number(n) => Ok(Value::new_number(
            ctx.clone(),
            n.as_f64().unwrap_or_default(),
        )),
        serde_json::Value::String(s) => str_value(ctx, s),
        serde_json::Value::Array(items) => {
            let arr = rquickjs::Array::new(ctx.clone())?;
            for (i, item) in items.iter().enumerate() {
                arr.set(i, json_value_to_js(ctx, item)?)?;
            }
            Ok(arr.into_value())
        }
        serde_json::Value::Object(map) => {
            let obj = Object::new(ctx.clone())?;
            for (key, item) in map {
                obj.set(key.clone(), json_value_to_js(ctx, item)?)?;
            }
            Ok(obj.into_value())
        }
    }
}

// ---------- go_json_marshal（json.Marshal(value.Export()) 口径） ----------

/// 把 JS 值按 Go json.Marshal(Export()) 序列化；错误文本与 Go 一致（前缀）。
fn go_json_marshal<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> Result<String, String> {
    // undefined/null → Export nil → "null"。
    if value.is_undefined() || value.is_null() {
        return Ok("null".to_string());
    }
    if let Some(b) = value.as_bool() {
        return Ok(if b { "true" } else { "false" }.to_string());
    }
    if let Some(n) = value.as_number() {
        return go_number_export(n);
    }
    if value.is_string() {
        let s = value
            .clone()
            .into_string()
            .and_then(|s| s.to_string().ok())
            .ok_or_else(|| "json: unsupported value".to_string())?;
        return Ok(go_quote(&s));
    }
    // ArrayBuffer / Uint8Array → Go []byte → base64 字符串。
    if let Some(ab) = rquickjs::ArrayBuffer::from_value(value.clone()) {
        return Ok(base64_std(ab.as_bytes().unwrap_or(&[])));
    }
    if let Ok(ta) = TypedArray::<u8>::from_value(value.clone()) {
        return Ok(base64_std(ta.as_bytes().unwrap_or(&[])));
    }
    if value.is_function() {
        return Err("json: unsupported type: func()".to_string());
    }
    // BigInt → goja 导出 int64（超宽按十进制字符串兜底）。
    if value.as_big_int().is_some() {
        if let Some(v) = value
            .clone()
            .into_big_int()
            .and_then(|big| big.to_i64().ok())
        {
            return Ok(format!("{v}"));
        }
        let digits = coerced_string(value);
        return Ok(digits);
    }
    // Symbol → goja 导出描述串（录制口径）。
    if let Some(sym) = value.as_symbol() {
        let desc = sym
            .description()
            .ok()
            .and_then(|d| d.into_string().and_then(|s| s.to_string().ok()))
            .unwrap_or_default();
        return Ok(go_quote(&desc));
    }
    if let Some(arr) = value.as_array() {
        let len = arr.len();
        let mut out = String::from("[");
        for i in 0..len {
            if i > 0 {
                out.push(',');
            }
            let item: Value = arr
                .get(i)
                .unwrap_or_else(|_| Value::new_undefined(ctx.clone()));
            out.push_str(&go_json_marshal(ctx, &item)?);
        }
        out.push(']');
        return Ok(out);
    }
    if let Some(obj) = value.as_object() {
        // Date → goja 导出 time.Time → RFC3339（本地时区）。
        if let Ok(f) = obj.get::<_, Value>("getTime")
            && let Ok(get_time) = Function::from_value(f.clone())
        {
            let args = Args::new_unsized(ctx.clone());
            let ms = get_time
                .call_arg::<Value>(args)
                .ok()
                .and_then(|v| v.as_number())
                .unwrap_or(0.0) as i64;
            let secs = ms.div_euclid(1000);
            let nanos = (ms.rem_euclid(1000) * 1_000_000) as u32;
            let (offset, _) = local_time_info(secs);
            return Ok(format!("\"{}\"", format_rfc3339(secs, nanos, offset)));
        }
        // 普通对象：own enumerable string keys，字节序排序（Go map 键序）。
        let mut keys: Vec<String> = obj
            .own_keys::<String>(Filter::default())
            .filter_map(|k| k.ok())
            .collect();
        keys.sort();
        let mut out = String::from("{");
        for (i, key) in keys.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&go_quote(key));
            out.push(':');
            let item: Value = obj
                .get(key.clone())
                .unwrap_or_else(|_| Value::new_undefined(ctx.clone()));
            out.push_str(&go_json_marshal(ctx, &item)?);
        }
        out.push('}');
        return Ok(out);
    }
    Err("json: unsupported type".to_string())
}

// ---------- %v 序列化（fmt.Sprint(Export()) 口径） ----------

/// JS 值 Export() 后的 %v 文本（host.chapterId 逐参拼接用）。
fn js_value_sprint<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> String {
    if value.is_undefined() || value.is_null() {
        return "<nil>".to_string();
    }
    if let Some(b) = value.as_bool() {
        return if b { "true" } else { "false" }.to_string();
    }
    if let Some(n) = value.as_number() {
        return go_number_sprint(n);
    }
    if let Some(s) = value.clone().into_string() {
        return s.to_string().unwrap_or_default();
    }
    if let Some(ab) = rquickjs::ArrayBuffer::from_value(value.clone()) {
        return slice_sprint_bytes(ab.as_bytes().unwrap_or(&[]));
    }
    if let Ok(ta) = TypedArray::<u8>::from_value(value.clone()) {
        return slice_sprint_bytes(ta.as_bytes().unwrap_or(&[]));
    }
    if value.is_function() {
        return "func()".to_string();
    }
    if let Some(big) = value.as_big_int() {
        if let Ok(v) = big.clone().to_i64() {
            return format!("{v}");
        }
        return coerced_string(value);
    }
    if let Some(sym) = value.as_symbol() {
        return sym
            .description()
            .ok()
            .and_then(|d| d.into_string().and_then(|s| s.to_string().ok()))
            .unwrap_or_default();
    }
    if let Some(arr) = value.as_array() {
        let len = arr.len();
        let mut parts = Vec::with_capacity(len);
        for i in 0..len {
            let item: Value = arr
                .get(i)
                .unwrap_or_else(|_| Value::new_undefined(ctx.clone()));
            parts.push(js_value_sprint(ctx, &item));
        }
        return format!("[{}]", parts.join(" "));
    }
    if let Some(obj) = value.as_object() {
        // Date → time.Time 的 %v："2006-01-02 15:04:05.999999999 -0700 MST"。
        if let Ok(f) = obj.get::<_, Value>("getTime")
            && let Ok(get_time) = Function::from_value(f.clone())
        {
            let args = Args::new_unsized(ctx.clone());
            let ms = get_time
                .call_arg::<Value>(args)
                .ok()
                .and_then(|v| v.as_number())
                .unwrap_or(0.0) as i64;
            return time_sprint(ms);
        }
        let mut keys: Vec<String> = obj
            .own_keys::<String>(Filter::default())
            .filter_map(|k| k.ok())
            .collect();
        keys.sort();
        let mut parts = Vec::with_capacity(keys.len());
        for key in &keys {
            let item: Value = obj
                .get(key.clone())
                .unwrap_or_else(|_| Value::new_undefined(ctx.clone()));
            parts.push(format!("{key}:{}", js_value_sprint(ctx, &item)));
        }
        return format!("map[{}]", parts.join(" "));
    }
    "<nil>".to_string()
}

/// Go %v 对 []byte 的输出："[1 2 3]"。
fn slice_sprint_bytes(data: &[u8]) -> String {
    let parts: Vec<String> = data.iter().map(|b| format!("{b}")).collect();
    format!("[{}]", parts.join(" "))
}

/// time.Time 的 %v（本地时区；UTC 城市名兜底）。
fn time_sprint(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let nanos = (ms.rem_euclid(1000) * 1_000_000) as u32;
    let (offset, abbrev) = local_time_info(secs);
    let local = secs + offset as i64;
    let (y, m, d) = civil_from_days(local.div_euclid(86400));
    let rem = local.rem_euclid(86400);
    let mut out = format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    );
    if nanos > 0 {
        let mut frac = format!("{nanos:09}");
        while frac.ends_with('0') {
            frac.pop();
        }
        out.push('.');
        out.push_str(&frac);
    }
    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.abs();
    let zone = if offset == 0 {
        "UTC".to_string()
    } else {
        abbrev
    };
    out.push_str(&format!(
        " {sign}{:02}{:02} {}",
        abs / 3600,
        (abs % 3600) / 60,
        zone
    ));
    out
}

/// JSON 节点（[]any 形态）的 %v 文本（PortJsChapterId 逐参拼接用）。
fn node_sprint(node: &Node) -> String {
    match node.kind {
        Kind::Null => "<nil>".to_string(),
        Kind::Bool => {
            if node.bool_val {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        // JSON 数字经 float64 → %v → %g。
        Kind::Number => go_g_format(node.num),
        Kind::String => node.str_val.clone(),
        Kind::Array => {
            let parts: Vec<String> = node.arr.iter().map(node_sprint).collect();
            format!("[{}]", parts.join(" "))
        }
        Kind::Object => {
            let mut keys: Vec<&String> = node.obj.iter().map(|(k, _)| k).collect();
            keys.sort();
            let mut parts = Vec::with_capacity(keys.len());
            for key in keys {
                let item = &node.obj.iter().find(|(k, _)| k == key).unwrap().1;
                parts.push(format!("{key}:{}", node_sprint(item)));
            }
            format!("map[{}]", parts.join(" "))
        }
    }
}

// ---------- 本地时区（Go time.Local 初始化顺序） ----------

/// 取某时刻的 (UTC 偏移秒, 时区缩写)：TZ 环境变量优先（去前导冒号），
/// 其次 /etc/localtime；加载失败一律按 UTC。
fn local_time_info(secs: i64) -> (i32, String) {
    let path = match std::env::var("TZ") {
        Ok(tz) if !tz.is_empty() => {
            let tz = tz.trim_start_matches(':');
            if tz.is_empty() || tz.eq_ignore_ascii_case("UTC") {
                return (0, "UTC".to_string());
            }
            format!("/usr/share/zoneinfo/{tz}")
        }
        _ => "/etc/localtime".to_string(),
    };
    tzif_lookup(&path, secs).unwrap_or((0, "UTC".to_string()))
}

/// 读取 TZif 头：返回 (版本字节, 6 个计数字段)。
fn read_tzif_header(data: &[u8], pos: &mut usize) -> Option<(u8, [usize; 6])> {
    if data.len() < *pos + 44 || &data[*pos..*pos + 4] != b"TZif" {
        return None;
    }
    let version = data[*pos + 4];
    let mut counts = [0usize; 6];
    for (i, c) in counts.iter_mut().enumerate() {
        let o = *pos + 20 + i * 4;
        *c = u32::from_be_bytes(data[o..o + 4].try_into().ok()?) as usize;
    }
    *pos += 44;
    Some((version, counts))
}

/// TZif 数据块字节数（transitions + 索引 + 类型 + 缩写 + 闰秒 + 标志位）。
fn tzif_block_len(counts: &[usize; 6], time_size: usize) -> usize {
    let (isutcnt, isstdcnt, leapcnt, timecnt, typecnt, charcnt) = (
        counts[0], counts[1], counts[2], counts[3], counts[4], counts[5],
    );
    timecnt * time_size
        + timecnt
        + typecnt * 6
        + charcnt
        + leapcnt * (time_size + 4)
        + isstdcnt
        + isutcnt
}

/// 解析 TZif 数据块，返回 at 时刻的 (偏移, 缩写)。
fn parse_tzif_block(
    data: &[u8],
    pos: &mut usize,
    counts: [usize; 6],
    time_size: usize,
    at: i64,
) -> Option<(i32, String)> {
    let (_isutcnt, _isstdcnt, _leapcnt, timecnt, typecnt, charcnt) = (
        counts[0], counts[1], counts[2], counts[3], counts[4], counts[5],
    );
    let block = tzif_block_len(&counts, time_size);
    if data.len() < *pos + block {
        return None;
    }
    // 转换时刻表。
    let mut times = Vec::with_capacity(timecnt);
    for i in 0..timecnt {
        let o = *pos + i * time_size;
        times.push(if time_size == 8 {
            i64::from_be_bytes(data[o..o + 8].try_into().ok()?)
        } else {
            i32::from_be_bytes(data[o..o + 4].try_into().ok()?) as i64
        });
    }
    let idx_base = *pos + timecnt * time_size;
    let idxs: Vec<usize> = (0..timecnt).map(|i| data[idx_base + i] as usize).collect();
    let type_base = idx_base + timecnt;
    let abbrev_base = type_base + typecnt * 6;
    let mut offsets = Vec::with_capacity(typecnt);
    let mut isdst = Vec::with_capacity(typecnt);
    let mut abbrevs = Vec::with_capacity(typecnt);
    for i in 0..typecnt {
        let o = type_base + i * 6;
        offsets.push(i32::from_be_bytes(data[o..o + 4].try_into().ok()?));
        isdst.push(data[o + 4] != 0);
        // 缩写：NUL 结尾字符串。
        let start = abbrev_base + data[o + 5] as usize;
        let end = data[start..abbrev_base + charcnt]
            .iter()
            .position(|&b| b == 0)
            .map(|p| start + p)
            .unwrap_or(abbrev_base + charcnt);
        abbrevs.push(String::from_utf8_lossy(&data[start..end]).to_string());
    }
    *pos += block;
    let pick = |i: usize| -> (i32, String) {
        match offsets.get(i) {
            Some(&o) => (o, abbrevs.get(i).cloned().unwrap_or_default()),
            None => (0, String::new()),
        }
    };
    if timecnt == 0 {
        return Some(pick(0));
    }
    if at < times[0] {
        // Go 语义：早于首条转换用首个非 DST 类型。
        for i in 0..typecnt {
            if !isdst[i] {
                return Some((offsets[i], abbrevs[i].clone()));
            }
        }
        return Some(pick(idxs[0]));
    }
    if at >= times[timecnt - 1] {
        // 晚于末条转换用 POSIX 尾注（v2+），否则末条类型。
        if let Some(pair) = parse_posix_footer(data, pos) {
            return Some(pair);
        }
        return Some(pick(idxs[timecnt - 1]));
    }
    // 二分：最后一个 ≤ at 的转换。
    let mut lo = 0usize;
    let mut hi = timecnt - 1;
    while lo < hi {
        let mid = (lo + hi + 1).div_ceil(2);
        if times[mid] <= at {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Some(pick(idxs[lo]))
}

/// 解析 POSIX 尾注（std 名 + [+-]hh[:mm[:ss]]，DST 规则忽略）。
/// POSIX 偏移 = 本地加该值得到 UTC，取负即 UTC 偏移。
fn parse_posix_footer(data: &[u8], pos: &mut usize) -> Option<(i32, String)> {
    if data.get(*pos) != Some(&b'\n') {
        return None;
    }
    let start = *pos + 1;
    let end = start + data[start..].iter().position(|&b| b == b'\n')?;
    *pos = end + 1;
    let tz = std::str::from_utf8(&data[start..end]).ok()?;
    let b = tz.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'<') {
        i = b.iter().position(|&c| c == b'>')? + 1;
    } else {
        while i < b.len() && b[i].is_ascii_alphabetic() {
            i += 1;
        }
    }
    if i == 0 {
        return None;
    }
    let name = tz[..i].trim_matches(['<', '>']).to_string();
    if i >= b.len() {
        return Some((0, name));
    }
    let mut j = i;
    let mut sign = 1i64;
    if b[j] == b'+' {
        j += 1;
    } else if b[j] == b'-' {
        sign = -1;
        j += 1;
    }
    let mut fields: Vec<i64> = Vec::new();
    let mut cur = 0i64;
    while j < b.len() {
        match b[j] {
            b'0'..=b'9' => {
                cur = cur * 10 + (b[j] - b'0') as i64;
                j += 1;
            }
            b':' => {
                fields.push(cur);
                cur = 0;
                j += 1;
            }
            _ => break,
        }
    }
    fields.push(cur);
    let h = fields.first().copied().unwrap_or(0);
    let m = fields.get(1).copied().unwrap_or(0);
    let s = fields.get(2).copied().unwrap_or(0);
    Some(((-sign * (h * 3600 + m * 60 + s)) as i32, name))
}

/// TZif 文件查询入口（v1 用 32 位块，v2+ 用 64 位块）。
fn tzif_lookup(path: &str, at: i64) -> Option<(i32, String)> {
    let data = std::fs::read(path).ok()?;
    let mut pos = 0usize;
    let (version, counts) = read_tzif_header(&data, &mut pos)?;
    if version >= b'2' {
        // 跳过 v1 数据块，解析 64 位块。
        pos += tzif_block_len(&counts, 4);
        let (_, counts2) = read_tzif_header(&data, &mut pos)?;
        parse_tzif_block(&data, &mut pos, counts2, 8, at)
    } else {
        parse_tzif_block(&data, &mut pos, counts, 4, at)
    }
}

// ---------- 纯计算原语（Go 主体移植） ----------

/// decodeModuleBase64：补齐 padding 并兼容 url-safe 字符；空串 → 空字节。
fn decode_module_base64(text: &str) -> Result<Vec<u8>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let text = text.replace('-', "+").replace('_', "/");
    let padded = match text.len() % 4 {
        0 => text,
        2 => format!("{text}=="),
        3 => format!("{text}="),
        _ => return Err(()),
    };
    b64_decode_std(padded.as_bytes()).map_err(|_| ())
}

/// jsAESCBCEncrypt：密钥长度无效或向量非 16 字节 → nil；恒补 PKCS#7（pad ∈ 1..=16）。
fn aes_cbc_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if !matches!(key.len(), 16 | 24 | 32) || iv.len() != 16 {
        return None;
    }
    let mut padded = data.to_vec();
    let pad = 16 - padded.len() % 16;
    padded.extend(std::iter::repeat_n(pad as u8, pad));
    let rounds = aes_expand_key(key);
    let mut prev = iv.to_vec();
    for chunk in padded.chunks_mut(16) {
        let block: &mut [u8; 16] = match chunk.try_into() {
            Ok(b) => b,
            Err(_) => return None,
        };
        for i in 0..16 {
            block[i] ^= prev[i];
        }
        aes_encrypt_block(&rounds, block);
        prev = block.to_vec();
    }
    Some(padded)
}

/// jsAESCBCDecrypt：数据须非空且块对齐；pad ∈ (0,16] 且 ≤ len 才截断。
fn aes_cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if !matches!(key.len(), 16 | 24 | 32)
        || iv.len() != 16
        || data.is_empty()
        || !data.len().is_multiple_of(16)
    {
        return None;
    }
    let rounds = aes_expand_key(key);
    let mut out = data.to_vec();
    let mut prev = iv.to_vec();
    for chunk in out.chunks_mut(16) {
        // 先存密文块再覆盖（CBC 链式依赖）。
        let cipher_block = chunk.to_vec();
        let block: &mut [u8; 16] = match chunk.try_into() {
            Ok(b) => b,
            Err(_) => return None,
        };
        aes_decrypt_block(&rounds, block);
        for i in 0..16 {
            block[i] ^= prev[i];
        }
        prev = cipher_block;
    }
    if let Some(&last) = out.last() {
        let pad = last as usize;
        if pad > 0 && pad <= 16 && pad <= out.len() {
            out.truncate(out.len() - pad);
        }
    }
    Some(out)
}

/// jsGzipCompress：标准 gzip（默认压缩级；字节级输出不承诺跨实现一致）。
fn gzip_compress(data: &[u8]) -> Vec<u8> {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    if enc.write_all(data).is_err() {
        return Vec::new();
    }
    enc.finish().unwrap_or_default()
}

/// jsGzipDecompress：多成员 gzip，读满 8MB 为止；失败返回空。
fn gzip_decompress(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let dec = flate2::read::MultiGzDecoder::new(data);
    if dec.take(8 << 20).read_to_end(&mut out).is_err() {
        return Vec::new();
    }
    out
}

/// HMAC-SHA256（RFC 2104）：key 超 64 字节先散列，短则补零。
fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&sha2::Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let mut inner = sha2::Sha256::new();
    inner.update(&ipad);
    inner.update(data);
    let inner = inner.finalize();
    let mut outer = sha2::Sha256::new();
    outer.update(&opad);
    outer.update(inner);
    outer.finalize().into()
}

/// HKDF-SHA256：Extract = HMAC(salt, ikm)（空 salt 按全零块），Expand 逐块拼接。
fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8], length: usize) -> Vec<u8> {
    let prk = hmac_sha256(salt, ikm);
    let mut okm = Vec::with_capacity(length);
    let mut t: Vec<u8> = Vec::new();
    let mut counter = 1u8;
    while okm.len() < length {
        let mut input = t.clone();
        input.extend_from_slice(info);
        input.push(counter);
        t = hmac_sha256(&prk, &input).to_vec();
        okm.extend_from_slice(&t);
        counter += 1;
    }
    okm.truncate(length);
    okm
}

/// hostEcdhP256：私钥 + 对端公钥 → 共享密钥（32 字节 x 坐标）。
fn ecdh_p256(private: &[u8], peer_public: &[u8]) -> Result<Vec<u8>, ()> {
    let secret_key = SecretKey::from_slice(private).map_err(|_| ())?;
    let public_key = PublicKey::from_sec1_bytes(peer_public).map_err(|_| ())?;
    let shared = p256::ecdh::diffie_hellman(secret_key.to_nonzero_scalar(), public_key.as_affine());
    Ok(shared.raw_secret_bytes().to_vec())
}

/// /dev/urandom 读取（失败交由调用方兜底）。
fn read_urandom(buf: &mut [u8]) -> Result<(), ()> {
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(buf))
        .map_err(|_| ())
}

// ---------- providerMedia（Go json 解码 + JS 形态互转） ----------

/// providerMedia 的端口侧视图（credentials 为未导出字段，Go json 忽略）。
#[derive(Default, Clone)]
struct ProviderMedia {
    url: String,
    label: String,
    referer: String,
    /// time.Duration（纳秒）。
    duration_ns: i64,
    playlist: String,
    hls_key: Vec<u8>,
    cenc_key: Vec<u8>,
    quality: i64,
    variants: Vec<ProviderMedia>,
}

/// Go json 解码 providerMedia（字段名 ASCII 折叠匹配，重复键后者覆盖）。
fn decode_provider_media(node: &Node, path: &str) -> Result<ProviderMedia, String> {
    let mut out = ProviderMedia::default();
    match node.kind {
        Kind::Null => Ok(out),
        Kind::Object => {
            for (key, val) in &node.obj {
                let lower = key.to_ascii_lowercase();
                match lower.as_str() {
                    "url" => out.url = decode_string(val, &format!("{path}.url"))?,
                    "label" => out.label = decode_string(val, &format!("{path}.label"))?,
                    "referer" => out.referer = decode_string(val, &format!("{path}.referer"))?,
                    "playlist" => out.playlist = decode_string(val, &format!("{path}.playlist"))?,
                    "duration" => {
                        out.duration_ns =
                            decode_int(val, &format!("{path}.duration"), "time.Duration")?
                    }
                    "quality" => out.quality = decode_int(val, &format!("{path}.quality"), "int")?,
                    "hlskey" => out.hls_key = decode_media_bytes(val, &format!("{path}.hlsKey"))?,
                    "cenckey" => {
                        out.cenc_key = decode_media_bytes(val, &format!("{path}.cencKey"))?
                    }
                    "variants" => match val.kind {
                        Kind::Null => {}
                        Kind::Array => {
                            for (i, item) in val.arr.iter().enumerate() {
                                out.variants.push(decode_provider_media(
                                    item,
                                    &format!("{path}.Variants.{i}"),
                                )?);
                            }
                        }
                        _ => {
                            return Err(err_field(
                                val,
                                &format!("{path}.Variants"),
                                "[]core.providerMedia",
                            ));
                        }
                    },
                    "official" => {
                        let _official = decode_bool(val, &format!("{path}.official"))?;
                    }
                    // credentials 等未导出字段被 Go json 忽略。
                    _ => {}
                }
            }
            Ok(out)
        }
        _ => Err(err_top(node, "core.providerMedia")),
    }
}

/// []byte 字段：字符串按标准 base64 解码（错误为 Go base64 原文），非字符串报型错。
fn decode_media_bytes(node: &Node, path: &str) -> Result<Vec<u8>, String> {
    match node.kind {
        Kind::Null => Ok(Vec::new()),
        Kind::String => b64_decode_std(node.str_val.as_bytes())
            .map_err(|pos| format!("illegal base64 data at input byte {pos}")),
        _ => Err(err_field(node, path, "[]uint8")),
    }
}

/// jsMediaMap：providerMedia → JS 对象形态（与 resolveMedia 同构）。
/// hlsKey/cencKey 在 Go 侧为 []byte（JS 可见为 Uint8Array、JSON 为 base64）；
/// 端口侧仅在 JSON 输出消费（prepareWebMedia 成功路径不含密钥字段），用 base64 串。
fn js_media_map(media: &ProviderMedia) -> serde_json::Value {
    let mut obj = serde_json::Map::new();
    obj.insert("url".into(), media.url.clone().into());
    obj.insert("referer".into(), media.referer.clone().into());
    obj.insert("playlist".into(), media.playlist.clone().into());
    obj.insert("quality".into(), media.quality.into());
    obj.insert("durationMs".into(), (media.duration_ns / 1_000_000).into());
    if !media.hls_key.is_empty() {
        obj.insert("hlsKey".into(), base64_std(&media.hls_key).into());
    }
    if !media.cenc_key.is_empty() {
        obj.insert("cencKey".into(), base64_std(&media.cenc_key).into());
    }
    if !media.variants.is_empty() {
        obj.insert(
            "variants".into(),
            serde_json::Value::Array(media.variants.iter().map(js_media_map).collect()),
        );
    }
    serde_json::Value::Object(obj)
}

/// jsProviderMediaFromValue：JS media 对象 → providerMedia（seen > 8 截断为零值）。
fn js_provider_media_from_value<'js>(
    ctx: &Ctx<'js>,
    value: &Value<'js>,
    seen: usize,
) -> ProviderMedia {
    let mut out = ProviderMedia::default();
    if value.is_undefined() || value.is_null() || seen > 8 {
        return out;
    }
    let Some(obj) = value.as_object() else {
        return out;
    };
    let get = |key: &str| -> String {
        obj.get::<_, Value>(key)
            .ok()
            .filter(|v| !v.is_undefined() && !v.is_null())
            .map(|v| coerced_string(&v))
            .unwrap_or_default()
    };
    out.url = get("url");
    out.referer = get("referer");
    out.label = get("label");
    let duration = get("durationMs");
    if !duration.is_empty() {
        // strconv.ParseInt（十进制带符号）。
        if let Ok(ms) = duration.parse::<i64>() {
            out.duration_ns = ms.saturating_mul(1_000_000);
        }
    }
    let quality = get("quality");
    if !quality.is_empty()
        && let Ok(q) = quality.parse::<i64>()
    {
        out.quality = q;
    }
    // credentials 子对象仅影响取流上下文，端口侧不消费。
    if let Ok(variants) = obj.get::<_, Value>("variants")
        && let Some(arr) = variants.as_array()
    {
        let len = arr.len();
        for i in 0..len {
            let item: Value = arr
                .get(i)
                .unwrap_or_else(|_| Value::new_undefined(ctx.clone()));
            out.variants
                .push(js_provider_media_from_value(ctx, &item, seen + 1));
        }
    }
    out
}

// ---------- HTML 树（moduleHTMLTree） ----------

/// moduleHTMLTree：html.Node → JS 侧可遍历的树（serde_json 键自动排序，
/// 与 Go json.Marshal(map) 一致；attrs 重复键后者覆盖）。
fn module_html_tree(arena: &Arena, node: usize) -> serde_json::Value {
    let data = arena.get(node);
    let mut out = serde_json::Map::new();
    match data.ntype {
        TEXT_NODE => {
            out.insert("text".into(), go_lossy(&data.data).into());
            return out.into();
        }
        ELEMENT_NODE => {
            out.insert("tag".into(), go_lossy(&data.data).into());
            if !data.attrs.is_empty() {
                let mut attrs = serde_json::Map::new();
                for attribute in &data.attrs {
                    attrs.insert(go_lossy(&attribute.key), go_lossy(&attribute.val).into());
                }
                out.insert("attrs".into(), attrs.into());
            }
        }
        _ => {}
    }
    let mut children = Vec::new();
    let mut child = data.first_child;
    while let Some(c) = child {
        let cd = arena.get(c);
        if cd.ntype == TEXT_NODE || cd.ntype == ELEMENT_NODE {
            children.push(module_html_tree(arena, c));
        }
        child = cd.next_sibling;
    }
    if !children.is_empty() {
        out.insert("children".into(), children.into());
    }
    out.into()
}

// ---------- 宿主对象（hostObject） ----------

/// 取第 i 个参数（缺失 → undefined）。
fn arg<'js>(ctx: &Ctx<'js>, args: &Rest<Value<'js>>, i: usize) -> Value<'js> {
    args.0
        .get(i)
        .cloned()
        .unwrap_or_else(|| Value::new_undefined(ctx.clone()))
}

/// 原始值 → 对象（Go ToObject 语义：Object(value) 包装）。
fn wrap_object<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> Option<Object<'js>> {
    if let Some(o) = value.clone().into_object() {
        return Some(o);
    }
    let ctor: Function = ctx.globals().get("Object").ok()?;
    let wrapped: Value = ctor.call((value,)).ok()?;
    wrapped.into_object()
}

/// 构建宿主对象：全部 host 原语（闭包捕获清单与共享状态）。
fn build_host_object<'js>(
    ctx: &Ctx<'js>,
    manifest: &Arc<ManifestRuntime>,
    state: &Arc<Mutex<ModuleState>>,
) -> rquickjs::Result<Object<'js>> {
    let obj = Object::new(ctx.clone())?;
    // source：模块 ID（字符串属性）。
    obj.set("source", manifest.id.as_str())?;
    // retries/maxPages：固定值函数。
    for (name, value) in [("retries", 3), ("maxPages", 50)] {
        obj.set(
            name,
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>, _args: Rest<Value<'js>>| -> rquickjs::Result<Value<'js>> {
                    Ok(Value::new_int(ctx, value))
                },
            )?,
        )?;
    }
    // baseUrl：宿主覆盖优先，端口侧恒为清单基址。
    let base = manifest.base.clone();
    obj.set(
        "baseUrl",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, _args: Rest<Value<'js>>| str_value(&ctx, &base),
        )?,
    )?;
    // manifest：清单字段视图（config 经 JSON 节点转换）。
    let m_manifest = manifest.clone();
    obj.set(
        "manifest",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, _args: Rest<Value<'js>>| -> rquickjs::Result<Value<'js>> {
                let m = &m_manifest;
                let payload = Object::new(ctx.clone())?;
                payload.set("id", m.id.as_str())?;
                payload.set("name", m.name.as_str())?;
                payload.set("version", m.version.as_str())?;
                payload.set("base", m.base.as_str())?;
                payload.set("referer", m.referer.as_str())?;
                payload.set("category", m.category.as_str())?;
                if let Some(adult) = m.adult {
                    payload.set("adult", adult)?;
                }
                if let Some(config) = &m.config {
                    payload.set("config", node_to_js(&ctx, config)?)?;
                }
                Ok(payload.into_value())
            },
        )?,
    )?;

    // ---- 散列与编码原语 ----
    obj.set(
        "md5",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let data = js_bytes(&ctx, &arg(&ctx, &args, 0));
            bytes_value(&ctx, md5(&data).to_vec())
        }),
    )?;
    obj.set(
        "sha256",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            use sha2::Digest;
            let data = js_bytes(&ctx, &arg(&ctx, &args, 0));
            bytes_value(&ctx, sha2::Sha256::digest(&data).to_vec())
        }),
    )?;
    obj.set(
        "sha512",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            use sha2::Digest;
            let data = js_bytes(&ctx, &arg(&ctx, &args, 0));
            bytes_value(&ctx, sha2::Sha512::digest(&data).to_vec())
        }),
    )?;
    obj.set(
        "hmacSha256",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let key = js_bytes(&ctx, &arg(&ctx, &args, 0));
            let data = js_bytes(&ctx, &arg(&ctx, &args, 1));
            bytes_value(&ctx, hmac_sha256(&key, &data).to_vec())
        }),
    )?;
    obj.set(
        "gzipCompress",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let data = js_bytes(&ctx, &arg(&ctx, &args, 0));
            bytes_value(&ctx, gzip_compress(&data))
        }),
    )?;
    obj.set(
        "gzipDecompress",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let data = js_bytes(&ctx, &arg(&ctx, &args, 0));
            bytes_value(&ctx, gzip_decompress(&data))
        }),
    )?;
    obj.set(
        "hexEncode",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let data = js_bytes(&ctx, &arg(&ctx, &args, 0));
            str_value(&ctx, &hex_encode(&data))
        }),
    )?;
    // hexDecode：Go hex.DecodeString 遇非法字符返回已解码前缀（错误被忽略）。
    obj.set(
        "hexDecode",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let text = js_arg_string(&args, 0);
            bytes_value(&ctx, go_hex_decode(text.trim().as_bytes()))
        }),
    )?;
    obj.set(
        "base64Encode",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let data = js_bytes(&ctx, &arg(&ctx, &args, 0));
            str_value(&ctx, &base64_std(&data))
        }),
    )?;
    // base64Decode：错误 → null（Go 忽略错误后为 nil 切片），空串 → 空数组。
    obj.set(
        "base64Decode",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let text = js_arg_string(&args, 0);
            match decode_module_base64(&text) {
                Ok(data) => bytes_value(&ctx, data),
                Err(()) => Ok(Value::new_null(ctx)),
            }
        }),
    )?;
    obj.set(
        "utf8Encode",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let text = js_arg_string(&args, 0);
            bytes_value(&ctx, text.into_bytes())
        }),
    )?;
    // utf8Decode：ToValidUTF8（连续无效段整体替换为一个 U+FFFD）。
    obj.set(
        "utf8Decode",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let data = js_bytes(&ctx, &arg(&ctx, &args, 0));
            str_value(&ctx, &String::from_utf8_lossy(&data))
        }),
    )?;
    // randomBytes：<0 或 >65536 → 16。
    obj.set(
        "randomBytes",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let size = js_arg_int(&args, 0, 16);
            let size = if !(0..=(1 << 16)).contains(&size) {
                16
            } else {
                size as usize
            };
            let mut buf = vec![0u8; size];
            if read_urandom(&mut buf).is_err() {
                buf.fill(0);
            }
            bytes_value(&ctx, buf)
        }),
    )?;
    obj.set(
        "aesCbcEncrypt",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let key = js_bytes(&ctx, &arg(&ctx, &args, 0));
            let iv = js_bytes(&ctx, &arg(&ctx, &args, 1));
            let data = js_bytes(&ctx, &arg(&ctx, &args, 2));
            match aes_cbc_encrypt(&key, &iv, &data) {
                Some(out) => bytes_value(&ctx, out),
                None => Ok(Value::new_null(ctx)),
            }
        }),
    )?;
    obj.set(
        "aesCbcDecrypt",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let key = js_bytes(&ctx, &arg(&ctx, &args, 0));
            let iv = js_bytes(&ctx, &arg(&ctx, &args, 1));
            let data = js_bytes(&ctx, &arg(&ctx, &args, 2));
            match aes_cbc_decrypt(&key, &iv, &data) {
                Some(out) => bytes_value(&ctx, out),
                None => Ok(Value::new_null(ctx)),
            }
        }),
    )?;

    // ---- 目录上下文原语（端口侧恒定值） ----
    obj.set(
        "isKnown",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, _args: Rest<Value<'js>>| {
            Ok::<_, rquickjs::Error>(Value::new_bool(ctx, false))
        }),
    )?;
    obj.set(
        "preserveIntegers",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let text = js_arg_string(&args, 0);
            str_value(&ctx, &manifest_preserve_integers_raw(&text))
        }),
    )?;
    obj.set(
        "catalogContext",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, _args: Rest<Value<'js>>| {
            let payload = Object::new(ctx.clone())?;
            payload.set("background", false)?;
            payload.set("more", false)?;
            Ok::<_, rquickjs::Error>(payload.into_value())
        }),
    )?;
    obj.set(
        "reportProgress",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, _args: Rest<Value<'js>>| {
            Ok::<_, rquickjs::Error>(Value::new_undefined(ctx))
        }),
    )?;
    // reserve：按 lane 记账并返回票据号（lane 缺省用域名）。
    let s_state = state.clone();
    obj.set(
        "reserve",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let address = js_arg_string(&args, 0);
            let lane = match args.0.get(1) {
                Some(v) if !v.is_undefined() && !v.is_null() => coerced_string(v),
                _ => String::new(),
            };
            let mut st = lock(&s_state);
            let lane = if lane.trim().is_empty() {
                manifest_lane_of_raw(&address)
            } else {
                lane
            };
            let now = Instant::now();
            // 驱逐过期票据。
            st.reservations.retain(|_, (_, expires)| now < *expires);
            let entry = st
                .reservations
                .entry(lane)
                .or_insert_with(|| (0, now + MODULE_RESERVE_TTL));
            if entry.0 == 0 {
                entry.1 = now + MODULE_RESERVE_TTL;
            }
            entry.0 += 1;
            st.reserve_ticket += 1;
            Ok::<_, rquickjs::Error>(Value::new_number(ctx, st.reserve_ticket as f64))
        }),
    )?;
    obj.set(
        "finishMedia",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            Ok::<_, rquickjs::Error>(arg(&ctx, &args, 0))
        }),
    )?;

    // ---- HTML / 地址原语 ----
    obj.set(
        "parseHtml",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let text = js_arg_string(&args, 0);
            if text.len() > MODULE_HTML_BYTES {
                return Err(throw_go_error(&ctx, "网页内容过大"));
            }
            // Go html.Parse 带 recover；Rust 侧 catch_unwind 防 panic 穿越宿主闭包。
            let input = text.into_bytes();
            let parsed = std::panic::catch_unwind(move || parse_with_options(input, true));
            let parser = match parsed {
                Ok(Ok(p)) => p,
                _ => return Err(throw_go_error(&ctx, "网页无法解析")),
            };
            let tree = module_html_tree(&parser.arena, parser.doc);
            json_value_to_js(&ctx, &tree)
        }),
    )?;
    obj.set(
        "resolveUrl",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let base_url = js_arg_string(&args, 0);
            let reference = js_arg_string(&args, 1);
            let base = match url_parse(&base_url) {
                Ok(b) => b,
                Err(()) => return Err(throw_go_error(&ctx, "地址无效")),
            };
            let reference_url = match url_parse(&reference) {
                Ok(r) => r,
                Err(()) => return Err(throw_go_error(&ctx, "地址无效")),
            };
            str_value(
                &ctx,
                &resolve_reference(&base, &reference_url).to_url_string(),
            )
        }),
    )?;

    // ---- 网页取流原语（downloader 恒 nil：错误/panic 路径） ----
    obj.set(
        "prepareWebMedia",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let media_value = arg(&ctx, &args, 0);
            let media = js_provider_media_from_value(&ctx, &media_value, 0);
            // Go：call.Argument(1).String()，缺失参数 → "undefined"。
            let mut name = match args.0.get(1) {
                Some(v) => coerced_string(v),
                None => "undefined".to_string(),
            };
            if name.is_empty() {
                // 展示名在闭包外不可得，退化为清单名（由 build 时捕获）。
                name = FALLBACK_NAME.with(|n| n.borrow().clone());
            }
            let trimmed = media.url.trim().to_string();
            let ok = url_parse(&trimmed).ok().is_some_and(|u| {
                (u.scheme == "http" || u.scheme == "https")
                    && !url_hostname_bytes(&u.host).is_empty()
                    && u.user.is_none()
            });
            if !ok {
                return Err(throw_go_error(
                    &ctx,
                    &format!("{name}未返回有效播放地址，请刷新详情后重试"),
                ));
            }
            let parsed = url_parse(&trimmed).map_err(|_| throw_go_error(&ctx, "地址无效"))?;
            // m3u8 路径走 downloader（nil panic）。
            if String::from_utf8_lossy(&parsed.path)
                .to_lowercase()
                .ends_with(".m3u8")
            {
                return Err(throw_sentinel(&ctx));
            }
            let tree = js_media_map(&media);
            json_value_to_js(&ctx, &tree)
        }),
    )?;
    obj.set(
        "fetchPlaylist",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let argument = arg(&ctx, &args, 0);
            let address = match argument.clone().into_object() {
                // Go：Export().(map[string]any) —— 数组不是 map，走 String()。
                Some(obj) if !argument.is_array() => obj
                    .get::<_, Value>("url")
                    .ok()
                    .filter(|v| v.is_string())
                    .and_then(|v| v.clone().into_string())
                    .and_then(|s| s.to_string().ok())
                    .unwrap_or_default(),
                _ => coerced_string(&argument),
            };
            if address.is_empty() {
                return Err::<Value<'js>, _>(throw_go_error(&ctx, "fetchPlaylist 缺少 url"));
            }
            Err(throw_sentinel(&ctx))
        }),
    )?;
    obj.set(
        "preferredSite",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, _args: Rest<Value<'js>>| {
            str_value(&ctx, "")
        }),
    )?;
    obj.set(
        "log",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, _args: Rest<Value<'js>>| {
            Ok::<_, rquickjs::Error>(Value::new_undefined(ctx))
        }),
    )?;
    // saveState/loadState：模块目录未初始化（端口侧 jsModuleRootPath 为空）。
    obj.set(
        "saveState",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let key = js_arg_string(&args, 0);
            let _ = js_arg_string(&args, 1);
            let trimmed = key.trim();
            // 对齐 Go 侧 jsStatePath 口径：只拒路径分隔符与 NUL（键拼成单个
            // 文件名，不含分隔符无法穿越）。此前照抄 Go 修复前的原始字符串
            // 字面量，把 . x 0 一并误拒；Go 侧已两轮修正，这里同步收敛。
            if trimmed.is_empty()
                || trimmed
                    .chars()
                    .any(|c| matches!(c, '/' | '\\' | '\0'))
            {
                return Err::<Value<'js>, _>(throw_go_error(&ctx, "状态键无效"));
            }
            Err(throw_go_error(&ctx, "模块目录未初始化"))
        }),
    )?;
    obj.set(
        "loadState",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, _args: Rest<Value<'js>>| {
            str_value(&ctx, "")
        }),
    )?;

    // ---- 加密原语 ----
    obj.set(
        "aesGcmSeal",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let key = js_bytes(&ctx, &arg(&ctx, &args, 0));
            let nonce = js_bytes(&ctx, &arg(&ctx, &args, 1));
            let plain = js_bytes(&ctx, &arg(&ctx, &args, 2));
            let aad = js_bytes(&ctx, &arg(&ctx, &args, 3));
            if !matches!(key.len(), 16 | 24 | 32) {
                return Err(throw_go_error(&ctx, "AES 密钥长度无效"));
            }
            if nonce.len() != 12 {
                return Err(throw_go_error(&ctx, "AES-GCM 随机数长度无效"));
            }
            match gcm_seal(&key, &nonce, &plain, &aad) {
                Ok(sealed) => bytes_value(&ctx, sealed),
                Err(()) => Err(throw_go_error(&ctx, "AES-GCM 加密失败")),
            }
        }),
    )?;
    obj.set(
        "aesGcmOpen",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let key = js_bytes(&ctx, &arg(&ctx, &args, 0));
            let nonce = js_bytes(&ctx, &arg(&ctx, &args, 1));
            let sealed = js_bytes(&ctx, &arg(&ctx, &args, 2));
            let aad = js_bytes(&ctx, &arg(&ctx, &args, 3));
            if !matches!(key.len(), 16 | 24 | 32) {
                return Err(throw_go_error(&ctx, "AES 密钥长度无效"));
            }
            if nonce.len() != 12 {
                return Err(throw_go_error(&ctx, "AES-GCM 随机数长度无效"));
            }
            match gcm_open_aad(&key, &nonce, &sealed, &aad) {
                Ok(plain) => bytes_value(&ctx, plain),
                Err(()) => Err(throw_go_error(&ctx, "AES-GCM 校验失败")),
            }
        }),
    )?;
    // ecdhP256KeyPair：随机 32 字节私钥（拒绝零值/超阶则重试）。
    obj.set(
        "ecdhP256KeyPair",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, _args: Rest<Value<'js>>| {
            let mut private = [0u8; 32];
            let secret_key = loop {
                if read_urandom(&mut private).is_err() {
                    return Err(throw_go_error(&ctx, "ECDH 密钥生成失败"));
                }
                if let Ok(sk) = SecretKey::from_slice(&private) {
                    break sk;
                }
            };
            let pair = Object::new(ctx.clone())?;
            pair.set(
                "privateKey",
                TypedArray::<u8>::new(ctx.clone(), private.to_vec())?.into_value(),
            )?;
            pair.set(
                "publicKey",
                TypedArray::<u8>::new(
                    ctx.clone(),
                    secret_key.public_key().to_sec1_bytes().to_vec(),
                )?
                .into_value(),
            )?;
            Ok(pair.into_value())
        }),
    )?;
    obj.set(
        "ecdhP256",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let private = js_bytes(&ctx, &arg(&ctx, &args, 0));
            let peer_public = js_bytes(&ctx, &arg(&ctx, &args, 1));
            match ecdh_p256(&private, &peer_public) {
                Ok(secret) => bytes_value(&ctx, secret),
                // Go 的「ECDH 协商失败」在 Rust 侧不可达（不检查低阶点）。
                Err(()) => Err(throw_go_error(&ctx, "ECDH 私钥无效")),
            }
        }),
    )?;
    obj.set(
        "hkdfSha256",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let ikm = js_bytes(&ctx, &arg(&ctx, &args, 0));
            let salt = js_bytes(&ctx, &arg(&ctx, &args, 1));
            let info = js_bytes(&ctx, &arg(&ctx, &args, 2));
            let length = js_arg_int(&args, 3, 0);
            if length < 1 || length > MODULE_DERIVED_BYTES as i64 {
                return Err(throw_go_error(&ctx, "HKDF 长度无效"));
            }
            bytes_value(&ctx, hkdf_sha256(&ikm, &salt, &info, length as usize))
        }),
    )?;

    // ---- 标识与地址原语 ----
    let m_id = manifest.id.clone();
    obj.set(
        "chapterId",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let mut parts = vec![m_id.clone()];
            for value in args.0.iter() {
                parts.push(js_value_sprint(&ctx, value).trim().to_string());
            }
            str_value(&ctx, &parts.join(":"))
        }),
    )?;
    let m_id = manifest.id.clone();
    obj.set(
        "dramaId",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let id = js_arg_string(&args, 0);
            let id = id.trim();
            if id.contains(':') {
                str_value(&ctx, id)
            } else {
                str_value(&ctx, &format!("{m_id}:{id}"))
            }
        }),
    )?;
    obj.set(
        "parseUrl",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let raw = js_arg_string(&args, 0);
            let parsed = match url_parse(&raw) {
                Ok(p) => p,
                // 解析失败返回空表（Go hostParseUrl 的口径）。
                Err(()) => return Ok::<_, rquickjs::Error>(Object::new(ctx)?.into_value()),
            };
            let payload = Object::new(ctx.clone())?;
            // port：host 最后一个冒号后段且为合法端口形态。
            let port = match parsed.host.iter().rposition(|&b| b == b':') {
                Some(idx) if valid_optional_port(&parsed.host[idx..]) => {
                    String::from_utf8_lossy(&parsed.host[idx + 1..]).to_string()
                }
                _ => String::new(),
            };
            payload.set("scheme", parsed.scheme.as_str())?;
            payload.set("host", String::from_utf8_lossy(&parsed.host).to_string())?;
            payload.set("hostname", url_hostname_bytes(&parsed.host))?;
            payload.set("port", port)?;
            payload.set("path", String::from_utf8_lossy(&parsed.path).to_string())?;
            payload.set("query", parsed.raw_query.clone())?;
            payload.set(
                "fragment",
                String::from_utf8_lossy(&parsed.fragment).to_string(),
            )?;
            payload.set("href", parsed.to_url_string())?;
            Ok(payload.into_value())
        }),
    )?;
    // exclusive：串行执行回调；非函数 → undefined；异常 → GoError 包原文本。
    obj.set(
        "exclusive",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let func = match args
                .0
                .first()
                .and_then(|v| Function::from_value(v.clone()).ok())
            {
                Some(f) => f,
                None => return Ok(Value::new_undefined(ctx)),
            };
            let fargs = Args::new_unsized(ctx.clone());
            match func.call_arg::<Value>(fargs) {
                Ok(value) => Ok(value),
                Err(_) => {
                    let caught = ctx.catch();
                    let text = exception_text(&ctx, &caught);
                    Err(throw_go_error(&ctx, &text))
                }
            }
        }),
    )?;

    // ---- 共享缓存 ----
    let s_state = state.clone();
    obj.set(
        "cacheGet",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let key = js_arg_string(&args, 0);
            let mut st = lock(&s_state);
            if let Some((value, expires)) = st.caches.get(&key).cloned() {
                if let Some(exp) = expires
                    && Instant::now() >= exp
                {
                    st.caches.remove(&key);
                    return Ok(Value::new_null(ctx));
                }
                return str_value(&ctx, &value);
            }
            Ok(Value::new_null(ctx))
        }),
    )?;
    let s_state = state.clone();
    obj.set(
        "cacheSet",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let key = js_arg_string(&args, 0);
            let ttl_ms = js_arg_int(&args, 2, 0);
            let value = match args.0.get(1) {
                Some(v) if !v.is_undefined() && !v.is_null() => coerced_string(v),
                _ => String::new(),
            };
            let mut st = lock(&s_state);
            if value.is_empty() {
                st.caches.remove(&key);
                return Ok(Value::new_undefined(ctx));
            }
            if value.len() > MODULE_CACHE_VALUE_BYTES {
                return Err(throw_go_error(&ctx, "缓存内容过大"));
            }
            if !st.caches.contains_key(&key) && st.caches.len() >= MODULE_CACHE_ENTRIES {
                // 先驱逐过期项，再逐个驱逐带过期项直到低于上限。
                let now = Instant::now();
                st.caches.retain(|_, (_, e)| e.is_none_or(|exp| now < exp));
                if st.caches.len() >= MODULE_CACHE_ENTRIES {
                    let expiring: Vec<String> = st
                        .caches
                        .iter()
                        .filter(|(_, (_, e))| e.is_some())
                        .map(|(k, _)| k.clone())
                        .collect();
                    for k in expiring {
                        if st.caches.len() < MODULE_CACHE_ENTRIES {
                            break;
                        }
                        st.caches.remove(&k);
                    }
                }
                if st.caches.len() >= MODULE_CACHE_ENTRIES {
                    return Err(throw_go_error(&ctx, "不过期的缓存项过多"));
                }
            }
            let expires = if ttl_ms > 0 {
                Some(Instant::now() + Duration::from_millis(ttl_ms as u64))
            } else {
                None
            };
            st.caches.insert(key, (value, expires));
            Ok::<_, rquickjs::Error>(Value::new_undefined(ctx))
        }),
    )?;
    obj.set(
        "sleep",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let ms = js_arg_int(&args, 0, 0);
            if ms > 0 {
                std::thread::sleep(Duration::from_millis(ms as u64));
            }
            Ok::<_, rquickjs::Error>(Value::new_undefined(ctx))
        }),
    )?;

    // ---- fetch 族（downloader 恒 nil：调用即 panic） ----
    obj.set(
        "fetch",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, _args: Rest<Value<'js>>| {
            Err::<Value<'js>, _>(throw_sentinel(&ctx))
        }),
    )?;
    obj.set(
        "fetchText",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, args: Rest<Value<'js>>| {
            let argument = arg(&ctx, &args, 0);
            let address = match argument.clone().into_object() {
                // Go：Export().(map[string]any) —— 数组不是 map。
                Some(obj) if !argument.is_array() => obj
                    .get::<_, Value>("url")
                    .ok()
                    .filter(|v| v.is_string())
                    .and_then(|v| v.clone().into_string())
                    .and_then(|s| s.to_string().ok())
                    .unwrap_or_default(),
                _ => js_arg_string(&args, 0),
            };
            if address.is_empty() {
                return Err::<Value<'js>, _>(throw_go_error(&ctx, "fetchText 缺少 url"));
            }
            Err(throw_sentinel(&ctx))
        }),
    )?;
    Ok(obj)
}

// prepareWebMedia 闭包内取展示名的兜底（build 时写入清单名）。
thread_local! {
    static FALLBACK_NAME: RefCell<String> = const { RefCell::new(String::new()) };
}

// ---------- 桥接导出（实例生命周期） ----------

/// Port of `PortJsModuleNew` (`core/portapi_jsmodule.go:67`).
pub fn port_js_module_new(manifest_json: String, script: String) -> Result<String, String> {
    // 清单解码：错误以 Go json 文本内联。
    let manifest = match port_manifest_runtime_decode(&manifest_json) {
        Ok(m) => Arc::new(m),
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    silence_panics();
    let ctx = match rquickjs::Runtime::new().and_then(|rt| rquickjs::Context::full(&rt)) {
        Ok(c) => c,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let state = Arc::new(Mutex::new(ModuleState::default()));
    FALLBACK_NAME.with(|n| *n.borrow_mut() = manifest.name.clone());
    let load_manifest = manifest.clone();
    let setup = ctx.with(|ctx| -> Result<(), String> {
        let host = build_host_object(&ctx, &manifest, &state).map_err(|e| e.to_string())?;
        ctx.globals().set("host", host).map_err(|e| e.to_string())?;
        // 模块包装：CommonJS 形态（与 Go 一致）。
        let wrapped = format!(
            "(function(){{var module={{exports:{{}}}};(function(module,exports){{\n{script}\n}})(module,module.exports);return module.exports;}})()"
        );
        match ctx.eval::<Value<'_>, _>(wrapped) {
            Ok(value) => {
                ctx.globals()
                    .set("__exports", value)
                    .map_err(|e| e.to_string())?;
                Ok(())
            }
            Err(_) => {
                let caught = ctx.catch();
                let text = exception_text(&ctx, &caught);
                Err(format!(
                    "模块 {} 加载失败: {}",
                    load_manifest.id,
                    js_engine_err_class(&text)
                ))
            }
        }
    });
    // 宿主闭包 panic（脚本加载期调用 fetch 族）：Go 侧 panic 会穿透
    // newJSModuleRuntime 向上传播，端口以 Err 上抛，由桥接包装层
    // （go/core.go status==1 → panic）还原为 Go panic 语义。
    if let Some(msg) = take_panic() {
        return Err(msg);
    }
    match setup {
        Ok(()) => {
            let n = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
            let handle = format!("m{n}");
            lock(&INSTANCES).insert(
                handle.clone(),
                ModuleInstance {
                    ctx,
                    state,
                    name: manifest.name.clone(),
                },
            );
            Ok(handle)
        }
        Err(msg) => Ok(format!("ERR:{msg}")),
    }
}

/// Port of `PortJsModuleFree` (`core/portapi_jsmodule.go:88`).
/// 录制口径：ok 为字符串 "OK"（非 null），签名用 Result<String, String>。
pub fn port_js_module_free(handle: String) -> Result<String, String> {
    let mut map = lock(&INSTANCES);
    if map.remove(&handle).is_some() {
        Ok("OK".to_string())
    } else {
        Ok("ERR:实例不存在".to_string())
    }
}

/// Port of `PortJsModuleCall` (`core/portapi_jsmodule.go:100`).
pub fn port_js_module_call(
    handle: String,
    r#fn: String,
    args_json: String,
) -> Result<String, String> {
    let instance = { lock(&INSTANCES).get(&handle).cloned() };
    let Some(instance) = instance else {
        return Ok("ERR:实例不存在".to_string());
    };
    // 参数解析：空串 → 空表；顶层非数组 → Go err_top 文本。
    let mut arg_nodes: Vec<Node> = Vec::new();
    if !args_json.is_empty() {
        let node = match gojson::parse(args_json.as_bytes()) {
            Ok(n) => n,
            Err(e) => return Ok(format!("ERR:{e}")),
        };
        match node.kind {
            Kind::Null => {}
            Kind::Array => arg_nodes = node.arr,
            _ => return Ok(format!("ERR:{}", err_top(&node, "[]interface {}"))),
        }
    }
    let display = instance.name.clone();
    let fn_name = r#fn.clone();
    let result = instance.ctx.with(|ctx| -> Result<String, String> {
        // 取导出对象（原始值经 Object 包装，Go ToObject 口径）。
        let exports_value: Value = ctx
            .globals()
            .get("__exports")
            .unwrap_or_else(|_| Value::new_undefined(ctx.clone()));
        let exports = match wrap_object(&ctx, exports_value) {
            Some(o) => o,
            None => return Err(format!("模块 {display} 未实现 {fn_name}")),
        };
        let func = match exports
            .get::<_, Value>(fn_name.clone())
            .ok()
            .and_then(|v| Function::from_value(v).ok())
        {
            Some(f) => f,
            None => return Err(format!("模块 {display} 未实现 {fn_name}")),
        };
        let mut fargs = Args::new_unsized(ctx.clone());
        for node in &arg_nodes {
            let value = node_to_js(&ctx, node).map_err(|e| e.to_string())?;
            fargs.push_arg(value).map_err(|e| e.to_string())?;
        }
        match func.call_arg::<Value>(fargs) {
            Ok(value) => {
                // undefined/null → "null"（与 call 的 result 解码口径一致）。
                if value.is_undefined() || value.is_null() {
                    return Ok("null".to_string());
                }
                // 序列化错误同样过归一（Go: jsModuleCallErr(err.Error())）。
                go_json_marshal(&ctx, &value).map_err(|e| js_module_call_err(&e))
            }
            Err(_) => {
                let caught = ctx.catch();
                // 宿主 panic：按 Go recover 形态包装（丢弃 panic 细节）。
                if let Some(msg) = take_panic() {
                    return Err(js_module_call_err(&format!(
                        "模块 {display} 执行 {fn_name} 失败：{msg}"
                    )));
                }
                let text = exception_text(&ctx, &caught);
                let class = js_engine_err_class(&text);
                if class == "runtime error" {
                    return Err(js_module_call_err(&format!(
                        "模块 {display} 执行 {fn_name} 失败：{text}"
                    )));
                }
                Err(js_module_call_err(&text))
            }
        }
    });
    // JS try/catch 捕掉哨兵时：调用已返回 Ok，但 panic 仍按 Go 语义收口为错误。
    if let Some(msg) = take_panic() {
        return Ok(format!(
            "ERR:{}",
            js_module_call_err(&format!("模块 {display} 执行 {fn_name} 失败：{msg}"))
        ));
    }
    match result {
        Ok(out) => Ok(out),
        Err(msg) => Ok(format!("ERR:{msg}")),
    }
}

/// Port of `PortJsModuleHasExport` (`core/portapi_jsmodule.go:123`).
/// 录制口径：ok 为字符串 "true"/"false"（带引号），签名用 Result<String, String>。
pub fn port_js_module_has_export(handle: String, name: String) -> Result<String, String> {
    let instance = { lock(&INSTANCES).get(&handle).cloned() };
    let Some(instance) = instance else {
        return Ok("ERR:实例不存在".to_string());
    };
    let result = instance.ctx.with(|ctx| -> Result<bool, String> {
        let exports_value: Value = ctx
            .globals()
            .get("__exports")
            .unwrap_or_else(|_| Value::new_undefined(ctx.clone()));
        let exports = wrap_object(&ctx, exports_value).ok_or_else(|| "exports".to_string())?;
        let value: Value = exports
            .get(name)
            .unwrap_or_else(|_| Value::new_undefined(ctx.clone()));
        Ok(Function::from_value(value).is_ok())
    });
    if let Some(msg) = take_panic() {
        panic!("{msg}");
    }
    match result {
        Ok(true) => Ok("true".to_string()),
        Ok(false) => Ok("false".to_string()),
        Err(_) => Ok("false".to_string()),
    }
}

/// Port of `PortJsHostEval` (`core/portapi_jsmodule.go:133`).
pub fn port_js_host_eval(handle: String, expr: String) -> Result<String, String> {
    let instance = { lock(&INSTANCES).get(&handle).cloned() };
    let Some(instance) = instance else {
        return Ok("ERR:实例不存在".to_string());
    };
    let result = instance.ctx.with(|ctx| -> Result<String, String> {
        match ctx.eval::<Value<'_>, _>(expr) {
            Ok(value) => {
                if value.is_undefined() || value.is_null() {
                    return Ok("null".to_string());
                }
                // 序列化错误过归一（Go: jsModuleCallErr(err.Error())）。
                go_json_marshal(&ctx, &value).map_err(|e| js_module_call_err(&e))
            }
            Err(_) => {
                let caught = ctx.catch();
                let text = exception_text(&ctx, &caught);
                Err(js_engine_err_class(&text))
            }
        }
    });
    // 宿主闭包 panic（fetch 族）：在 C 栈外重放（call_json 捕获为 panic 记录）。
    if let Some(msg) = take_panic() {
        panic!("{msg}");
    }
    match result {
        Ok(out) => Ok(out),
        Err(msg) => Ok(format!("ERR:{msg}")),
    }
}

// ---------- 纯函数直通导出 ----------

/// 字节入参（wire 层 i64 列）→ u8。
fn to_bytes(data: &[i64]) -> Vec<u8> {
    data.iter().map(|&b| b as u8).collect()
}

/// 字节出参 → i64 列。
fn to_i64s(data: Vec<u8>) -> Vec<i64> {
    data.into_iter().map(i64::from).collect()
}

/// Port of `PortJsMd5` (`core/portapi_jsmodule.go:153`).
pub fn port_js_md5(data: Vec<i64>) -> Result<Vec<i64>, String> {
    Ok(to_i64s(md5(&to_bytes(&data)).to_vec()))
}

/// Port of `PortJsSha256` (`core/portapi_jsmodule.go:158`).
pub fn port_js_sha256(data: Vec<i64>) -> Result<Vec<i64>, String> {
    use sha2::Digest;
    Ok(to_i64s(sha2::Sha256::digest(to_bytes(&data)).to_vec()))
}

/// Port of `PortJsSha512` (`core/portapi_jsmodule.go:164`).
pub fn port_js_sha512(data: Vec<i64>) -> Result<Vec<i64>, String> {
    use sha2::Digest;
    Ok(to_i64s(sha2::Sha512::digest(to_bytes(&data)).to_vec()))
}

/// Port of `PortJsHmacSha256` (`core/portapi_jsmodule.go:170`).
pub fn port_js_hmac_sha256(key: Vec<i64>, data: Vec<i64>) -> Result<Vec<i64>, String> {
    Ok(to_i64s(
        hmac_sha256(&to_bytes(&key), &to_bytes(&data)).to_vec(),
    ))
}

/// Port of `PortJsGzipDecompress` (`core/portapi_jsmodule.go:180`).
/// 解压错误文本为 Go compress/gzip 私有（不进对拍），统一返回空切片。
pub fn port_js_gzip_decompress(data: Vec<i64>) -> Result<Vec<i64>, String> {
    let plain = gzip_decompress(&to_bytes(&data));
    if plain.is_empty() && !to_bytes(&data).is_empty() {
        // Go：解压失败返回空切片；空输入同样返回空切片（NewReader 报错）。
        return Ok(Vec::new());
    }
    Ok(to_i64s(plain))
}

/// Port of `PortJsGzipRoundtrip` (`core/portapi_jsmodule.go:185`).
/// 录制口径：compress → decompress 回读原文。
pub fn port_js_gzip_roundtrip(data: Vec<i64>) -> Result<Vec<i64>, String> {
    let raw = to_bytes(&data);
    let compressed = gzip_compress(&raw);
    if compressed.is_empty() && !raw.is_empty() {
        return Ok(Vec::new());
    }
    Ok(to_i64s(gzip_decompress(&compressed)))
}

/// Port of `PortJsAesGcmSeal` (`core/portapi_jsmodule.go:194`).
/// 密钥/随机数长度错误文本为 Go crypto 私有（不进对拍），统一返回空切片。
pub fn port_js_aes_gcm_seal(
    key: Vec<i64>,
    nonce: Vec<i64>,
    plain: Vec<i64>,
    aad: Vec<i64>,
) -> Result<Vec<i64>, String> {
    let sealed = gcm_seal(
        &to_bytes(&key),
        &to_bytes(&nonce),
        &to_bytes(&plain),
        &to_bytes(&aad),
    );
    match sealed {
        Ok(out) => Ok(to_i64s(out)),
        Err(()) => Ok(Vec::new()),
    }
}

/// Port of `PortJsAesGcmOpen` (`core/portapi_jsmodule.go:199`).
pub fn port_js_aes_gcm_open(
    key: Vec<i64>,
    nonce: Vec<i64>,
    sealed: Vec<i64>,
    aad: Vec<i64>,
) -> Result<Vec<i64>, String> {
    let plain = gcm_open_aad(
        &to_bytes(&key),
        &to_bytes(&nonce),
        &to_bytes(&sealed),
        &to_bytes(&aad),
    );
    match plain {
        Ok(out) => Ok(to_i64s(out)),
        Err(()) => Ok(Vec::new()),
    }
}

/// Port of `PortJsEcdhP256` (`core/portapi_jsmodule.go:204`).
/// 密钥无效文本为 Go crypto/ecdh 私有（不进对拍），统一返回空切片。
pub fn port_js_ecdh_p256(private: Vec<i64>, peer_public: Vec<i64>) -> Result<Vec<i64>, String> {
    match ecdh_p256(&to_bytes(&private), &to_bytes(&peer_public)) {
        Ok(secret) => Ok(to_i64s(secret)),
        Err(()) => Ok(Vec::new()),
    }
}

/// Port of `PortJsHkdf` (`core/portapi_jsmodule.go:209`).
/// 长度无效返回空切片。
pub fn port_js_hkdf(
    ikm: Vec<i64>,
    salt: Vec<i64>,
    info: Vec<i64>,
    length: i64,
) -> Result<Vec<i64>, String> {
    if length < 1 || length > MODULE_DERIVED_BYTES as i64 {
        return Ok(Vec::new());
    }
    Ok(to_i64s(hkdf_sha256(
        &to_bytes(&ikm),
        &to_bytes(&salt),
        &to_bytes(&info),
        length as usize,
    )))
}

/// Port of `PortJsChapterId` (`core/portapi_jsmodule.go:214`).
pub fn port_js_chapter_id(source_id: String, args_json: String) -> Result<String, String> {
    let mut parts = vec![source_id];
    if !args_json.is_empty() {
        let node = match gojson::parse(args_json.as_bytes()) {
            Ok(n) => n,
            Err(e) => return Ok(format!("ERR:{e}")),
        };
        match node.kind {
            Kind::Null => {}
            Kind::Array => {
                for item in &node.arr {
                    parts.push(node_sprint(item).trim().to_string());
                }
            }
            _ => return Ok(format!("ERR:{}", err_top(&node, "[]interface {}"))),
        }
    }
    Ok(parts.join(":"))
}

/// Port of `PortJsDramaId` (`core/portapi_jsmodule.go:225`).
pub fn port_js_drama_id(source_id: String, id: String) -> Result<String, String> {
    let id = id.trim();
    if id.contains(':') {
        return Ok(id.to_string());
    }
    Ok(format!("{source_id}:{id}"))
}

/// Port of `PortJsParseUrl` (`core/portapi_jsmodule.go:230`).
pub fn port_js_parse_url(raw: String) -> Result<String, String> {
    let parsed = match url_parse(&raw) {
        Ok(p) => p,
        // 解析失败返回空表（Go hostParseUrl 的口径）。
        Err(()) => return Ok("{}".to_string()),
    };
    let port = match parsed.host.iter().rposition(|&b| b == b':') {
        Some(idx) if valid_optional_port(&parsed.host[idx..]) => {
            String::from_utf8_lossy(&parsed.host[idx + 1..]).to_string()
        }
        _ => String::new(),
    };
    let mut out = serde_json::Map::new();
    out.insert("scheme".into(), parsed.scheme.clone().into());
    out.insert(
        "host".into(),
        String::from_utf8_lossy(&parsed.host).to_string().into(),
    );
    out.insert("hostname".into(), url_hostname_bytes(&parsed.host).into());
    out.insert("port".into(), port.into());
    out.insert(
        "path".into(),
        String::from_utf8_lossy(&parsed.path).to_string().into(),
    );
    out.insert("query".into(), parsed.raw_query.clone().into());
    out.insert(
        "fragment".into(),
        String::from_utf8_lossy(&parsed.fragment).to_string().into(),
    );
    out.insert("href".into(), parsed.to_url_string().into());
    Ok(serde_json::Value::Object(out).to_string())
}

/// Port of `PortJsResolveUrl` (`core/portapi_jsmodule.go:235`).
pub fn port_js_resolve_url(base_url: String, r#ref: String) -> Result<String, String> {
    let base = match url_parse(&base_url) {
        Ok(b) => b,
        Err(()) => return Ok("ERR:地址无效".to_string()),
    };
    let reference = match url_parse(&r#ref) {
        Ok(r) => r,
        Err(()) => return Ok("ERR:地址无效".to_string()),
    };
    Ok(resolve_reference(&base, &reference).to_url_string())
}

/// Port of `PortJsParseHtml` (`core/portapi_jsmodule.go:240`).
pub fn port_js_parse_html(text: String) -> Result<String, String> {
    if text.len() > MODULE_HTML_BYTES {
        return Ok("ERR:网页内容过大".to_string());
    }
    silence_panics();
    let input = text.into_bytes();
    let parsed = std::panic::catch_unwind(move || parse_with_options(input, true));
    let parser = match parsed {
        Ok(Ok(p)) => p,
        _ => return Ok("ERR:网页无法解析".to_string()),
    };
    Ok(module_html_tree(&parser.arena, parser.doc).to_string())
}

/// Port of `PortJsMediaMap` (`core/portapi_jsmodule.go:245`).
pub fn port_js_media_map(media_json: String) -> Result<String, String> {
    let node = match gojson::parse(media_json.as_bytes()) {
        Ok(n) => n,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    let media = match decode_provider_media(&node, "providerMedia") {
        Ok(m) => m,
        Err(e) => return Ok(format!("ERR:{e}")),
    };
    Ok(js_media_map(&media).to_string())
}
