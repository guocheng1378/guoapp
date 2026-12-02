//! 差分测试：逐行读入 JSON 转义的字符串，解码后用 go-compat parse 校验。
//! 输出错误消息原文（Go 错误消息不含原始换行，行协议安全）。
use go_compat::json::Kind;
use std::io::BufRead;

fn main() {
    let stdin = std::io::stdin();
    let out = std::io::stdout();
    let mut w = std::io::BufWriter::new(out.lock());
    for line in stdin.lock().lines() {
        let line = line.unwrap();
        // 行本身是 JSON 字符串字面量，用对齐层自身解码
        let raw = match go_compat::json::parse(line.as_bytes()) {
            Ok(n) => n.str_val,
            Err(_) => {
                writeln!(w, "BADINPUT").unwrap();
                continue;
            }
        };
        // 模拟 Go `Unmarshal into any`：先整树语法解析（语法错误优先），
        // 再把数字逐个转成 float64 —— 溢出（±Inf）在这一步报错。
        let result = match go_compat::json::parse(raw.as_bytes()) {
            Ok(node) => check_any_number(&node, "", false)
                .err()
                .unwrap_or_else(|| "OK".to_string()),
            Err(e) => e,
        };
        use std::io::Write;
        writeln!(w, "{result}").unwrap();
    }
}

/// 递归检查 any 解码中的数字溢出，路径与 Go jsonv2 的 v1 兼容消息一致：
/// 顶层 → "Go value"；末段为对象字段 → "Go struct field .path"；末段为数组下标 → ".path"。
fn check_any_number(
    node: &go_compat::json::Node,
    path: &str,
    last_is_field: bool,
) -> Result<(), String> {
    match node.kind {
        Kind::Number => {
            // num 为 ±Inf 说明字面量超出 float64 表示范围（下溢为 0 不报错）
            if node.num.is_infinite() {
                if path.is_empty() {
                    return Err(format!(
                        "json: cannot unmarshal number {} into Go value of type float64",
                        node.lit
                    ));
                }
                if last_is_field {
                    return Err(format!(
                        "json: cannot unmarshal number {} into Go struct field {} of type float64",
                        node.lit, path
                    ));
                }
                return Err(format!(
                    "json: cannot unmarshal number {} into {} of type float64",
                    node.lit, path
                ));
            }
            Ok(())
        }
        // 按文档顺序递归：Go 转换按出现顺序进行，首个溢出即报错
        Kind::Array => {
            for (i, child) in node.arr.iter().enumerate() {
                let p = format!("{}.{}", path, i);
                check_any_number(child, &p, false)?;
            }
            Ok(())
        }
        Kind::Object => {
            for (k, child) in node.obj.iter() {
                let p = format!("{}.{}", path, k);
                check_any_number(child, &p, true)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}
