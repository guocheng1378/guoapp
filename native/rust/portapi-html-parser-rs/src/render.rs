//! Port of `x/net/html` 的 render.go（Render 树渲染回 HTML）。

use crate::dom::*;
use crate::tokenizer::{escape_bytes, escape_comment_bytes};

/// render.go plaintextAbort：渲染 <plaintext> 后不再输出任何闭合标签。
const PLAINTEXT_ABORT: &str = "html: internal error (plaintext abort)";

/// Port of `Render`：输出到字节缓冲，plaintextAbort 归零为成功。
pub fn render(arena: &Arena, n: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    match render1(arena, &mut out, n) {
        Ok(()) => Ok(out),
        Err(e) if e == PLAINTEXT_ABORT => Ok(out),
        Err(e) => Err(e),
    }
}

/// Port of `render1`。
fn render1(arena: &Arena, w: &mut Vec<u8>, n: usize) -> Result<(), String> {
    let node = arena.get(n);
    match node.ntype {
        ERROR_NODE => return Err("html: cannot render an ErrorNode node".to_string()),
        TEXT_NODE => {
            w.extend_from_slice(&escape_bytes(&node.data));
            return Ok(());
        }
        DOCUMENT_NODE => {
            let mut c = node.first_child;
            while let Some(ci) = c {
                render1(arena, w, ci)?;
                c = arena.get(ci).next_sibling;
            }
            return Ok(());
        }
        ELEMENT_NODE => {} // 继续走开标签渲染。
        COMMENT_NODE => {
            w.extend_from_slice(b"<!--");
            w.extend_from_slice(&escape_comment_bytes(&node.data));
            w.extend_from_slice(b"-->");
            return Ok(());
        }
        DOCTYPE_NODE => {
            w.extend_from_slice(b"<!DOCTYPE ");
            w.extend_from_slice(&escape_bytes(&node.data));
            if !node.attrs.is_empty() {
                let mut p: Vec<u8> = Vec::new();
                let mut s: Vec<u8> = Vec::new();
                for a in &node.attrs {
                    match a.key.as_slice() {
                        b"public" => p = a.val.clone(),
                        b"system" => s = a.val.clone(),
                        _ => {}
                    }
                }
                if !p.is_empty() {
                    w.extend_from_slice(b" PUBLIC ");
                    write_quoted(w, &p);
                    if !s.is_empty() {
                        w.push(b' ');
                        write_quoted(w, &s);
                    }
                } else if !s.is_empty() {
                    w.extend_from_slice(b" SYSTEM ");
                    write_quoted(w, &s);
                }
            }
            w.push(b'>');
            return Ok(());
        }
        RAW_NODE => {
            w.extend_from_slice(&node.data);
            return Ok(());
        }
        _ => return Err("html: unknown node type".to_string()),
    }

    // 渲染 <xxx> 开标签。
    w.push(b'<');
    w.extend_from_slice(&node.data);
    for a in &node.attrs {
        w.push(b' ');
        if !a.namespace.is_empty() {
            w.extend_from_slice(a.namespace.as_bytes());
            w.push(b':');
        }
        w.extend_from_slice(&a.key);
        w.extend_from_slice(b"=\"");
        w.extend_from_slice(&escape_bytes(&a.val));
        w.push(b'"');
    }
    if VOID_ELEMENTS.binary_search(&node.data.as_slice()).is_ok() {
        if node.first_child.is_some() {
            return Err(format!(
                "html: void element <{}> has child nodes",
                String::from_utf8_lossy(&node.data)
            ));
        }
        w.extend_from_slice(b"/>");
        return Ok(());
    }
    w.push(b'>');

    // pre/listing/textarea 首子文本以 \n 开头时补一个换行防忽略。
    if let Some(c) = node.first_child {
        let cd = arena.get(c);
        if cd.ntype == TEXT_NODE && cd.data.first() == Some(&b'\n') {
            match node.data.as_slice() {
                b"pre" | b"listing" | b"textarea" => w.push(b'\n'),
                _ => {}
            }
        }
    }

    // 渲染子节点。
    if child_text_nodes_are_literal(node) {
        let mut c = node.first_child;
        while let Some(ci) = c {
            let cd = arena.get(ci);
            if cd.ntype == TEXT_NODE {
                w.extend_from_slice(&cd.data);
            } else {
                render1(arena, w, ci)?;
            }
            c = arena.get(ci).next_sibling;
        }
        if node.data == b"plaintext" {
            // <plaintext> 必须是文件最后一个元素，无闭合标签。
            return Err(PLAINTEXT_ABORT.to_string());
        }
    } else {
        let mut c = node.first_child;
        while let Some(ci) = c {
            render1(arena, w, ci)?;
            c = arena.get(ci).next_sibling;
        }
    }

    // 渲染 </xxx> 闭标签。
    w.extend_from_slice(b"</");
    w.extend_from_slice(&node.data);
    w.push(b'>');
    Ok(())
}

/// Port of `childTextNodesAreLiteral`。
fn child_text_nodes_are_literal(n: &NodeData) -> bool {
    if !n.namespace.is_empty() {
        return false;
    }
    matches!(
        n.data.as_slice(),
        b"iframe"
            | b"noembed"
            | b"noframes"
            | b"noscript"
            | b"plaintext"
            | b"script"
            | b"style"
            | b"xmp"
    )
}

/// Port of `writeQuoted`：默认双引号，内容含双引号时改单引号。
fn write_quoted(w: &mut Vec<u8>, s: &[u8]) {
    let q: u8 = if s.contains(&b'"') { b'\'' } else { b'"' };
    w.push(q);
    w.extend_from_slice(s);
    w.push(q);
}

/// render.go voidElements（字节序排序，供二分查找）。
const VOID_ELEMENTS: &[&[u8]] = &[
    b"area", b"base", b"br", b"col", b"embed", b"hr", b"img", b"input", b"keygen", b"link",
    b"meta", b"param", b"source", b"track", b"wbr",
];
