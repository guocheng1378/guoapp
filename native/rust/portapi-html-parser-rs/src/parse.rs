//! Port of `x/net/html` 的 parse.go（HTML5 树构建状态机）与 doctype.go 的 parseDoctype（字节版）。
//!
//! 语义对齐要点：
//! - Go 指针节点 → arena 索引；节点身份比较即索引比较；
//! - 插入模式为函数指针 → 枚举 + run_im 分派；nil 插入模式调用对齐 Go 的 nil deref panic 文案；
//! - atom 比较全部换成标签名字节比较（tokenizer 的 Data 即小写标签名，与 atom 命中/未命中一致）；
//! - parse() 的 recover → catch_unwind，panic 文案逐字对齐 Go；
//! - 字符串操作全部字节承载（TrimLeft/Replace/EqualFold 等），输出时 go_lossy。

use crate::dom::*;
use crate::foreign::{
    BREAKOUT, MATH_ML_ATTRIBUTE_ADJUSTMENTS, SVG_ATTRIBUTE_ADJUSTMENTS, SVG_TAG_NAME_ADJUSTMENTS,
    adjust_attribute_names, adjust_foreign_attributes, html_integration_point,
    math_ml_text_integration_point,
};
use crate::render::render;
use crate::tokenizer::{
    COMMENT_TOKEN, DOCTYPE_TOKEN, END_TAG_TOKEN, ERR_EOF, ERROR_TOKEN, SELF_CLOSING_TAG_TOKEN,
    START_TAG_TOKEN, TEXT_TOKEN, Token, TokenType, Tokenizer, equal_fold, go_lossy, go_quote,
    go_to_lower_bytes, is_ws,
};

/// parse.go whitespace。
pub const WHITESPACE: &[u8] = b" \t\r\n\x0c";
const WHITESPACE_OR_NUL: &[u8] = b" \t\r\n\x0c\x00";

fn trim_left_ws(s: &[u8]) -> &[u8] {
    let mut i = 0;
    while i < s.len() && is_ws(s[i]) {
        i += 1;
    }
    &s[i..]
}

fn trim_ws(s: &[u8]) -> &[u8] {
    let start = trim_left_ws(s).len();
    let mut end = s.len();
    while end > start && is_ws(s[end - 1]) {
        end -= 1;
    }
    &s[start..end]
}

/// Go strings.EqualFold 的字节版：逐 rune 简单折叠比较。
pub fn equal_fold_bytes(a: &[u8], b: &[u8]) -> bool {
    let sa = go_lossy(a);
    let sb = go_lossy(b);
    equal_fold(&sa, &sb)
}

/// Go strings.Replace(s, "\x00", "", -1)。
fn remove_nul(s: &[u8]) -> Vec<u8> {
    s.iter().copied().filter(|&c| c != 0).collect()
}

/// Go strings.Replace(s, "\x00", "\ufffd", -1)。
fn nul_to_replacement(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for &c in s {
        if c == 0 {
            out.extend_from_slice("\u{FFFD}".as_bytes());
        } else {
            out.push(c);
        }
    }
    out
}

// ---- doctype.go parseDoctype（字节版） ----

/// doctype.go quirkyIDs：导致怪异模式的公共标识符前缀（小写）。
const QUIRKY_IDS: &[&str] = &[
    "+//silmaril//dtd html pro v0r11 19970101//",
    "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
    "-//as//dtd html 3.0 aswedit + extensions//",
    "-//ietf//dtd html 2.0 level 1//",
    "-//ietf//dtd html 2.0 level 2//",
    "-//ietf//dtd html 2.0 strict level 1//",
    "-//ietf//dtd html 2.0 strict level 2//",
    "-//ietf//dtd html 2.0 strict//",
    "-//ietf//dtd html 2.0//",
    "-//ietf//dtd html 2.1e//",
    "-//ietf//dtd html 3.0//",
    "-//ietf//dtd html 3.2 final//",
    "-//ietf//dtd html 3.2//",
    "-//ietf//dtd html 3//",
    "-//ietf//dtd html level 0//",
    "-//ietf//dtd html level 1//",
    "-//ietf//dtd html level 2//",
    "-//ietf//dtd html level 3//",
    "-//ietf//dtd html strict level 0//",
    "-//ietf//dtd html strict level 1//",
    "-//ietf//dtd html strict level 2//",
    "-//ietf//dtd html strict level 3//",
    "-//ietf//dtd html strict//",
    "-//ietf//dtd html//",
    "-//metrius//dtd metrius presentational//",
    "-//microsoft//dtd internet explorer 2.0 html strict//",
    "-//microsoft//dtd internet explorer 2.0 html//",
    "-//microsoft//dtd internet explorer 2.0 tables//",
    "-//microsoft//dtd internet explorer 3.0 html strict//",
    "-//microsoft//dtd internet explorer 3.0 html//",
    "-//microsoft//dtd internet explorer 3.0 tables//",
    "-//netscape comm. corp.//dtd html//",
    "-//netscape comm. corp.//dtd strict html//",
    "-//o'reilly and associates//dtd html 2.0//",
    "-//o'reilly and associates//dtd html extended 1.0//",
    "-//o'reilly and associates//dtd html extended relaxed 1.0//",
    "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
    "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
    "-//spyglass//dtd html 2.0 extended//",
    "-//sq//dtd html 2.0 hotmetal + extensions//",
    "-//sun microsystems corp.//dtd hotjava html//",
    "-//sun microsystems corp.//dtd hotjava strict html//",
    "-//w3c//dtd html 3 1995-03-24//",
    "-//w3c//dtd html 3.2 draft//",
    "-//w3c//dtd html 3.2 final//",
    "-//w3c//dtd html 3.2//",
    "-//w3c//dtd html 3.2s draft//",
    "-//w3c//dtd html 4.0 frameset//",
    "-//w3c//dtd html 4.0 transitional//",
    "-//w3c//dtd html experimental 19960712//",
    "-//w3c//dtd html experimental 970421//",
    "-//w3c//dtd w3 html//",
    "-//w3o//dtd w3 html 3.0//",
    "-//webtechs//dtd mozilla html 2.0//",
    "-//webtechs//dtd mozilla html//",
];

/// parseDoctype 的返回类型：(名称小写字节, quirks, 属性 key/val)。
pub type DoctypeInfo = (Vec<u8>, bool, Vec<(Vec<u8>, Vec<u8>)>);

/// Port of `parseDoctype`（字节版）：返回 (名称小写字节, quirks, 属性 key/val)。
pub fn parse_doctype_bytes(s: &[u8]) -> DoctypeInfo {
    let mut quirks = false;
    let mut attrs: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();

    // 找名称。
    let space = s.iter().position(|&c| is_ws(c)).unwrap_or(s.len());
    let raw_name = &s[..space];
    // 与 "html" 的比较区分大小写。
    if raw_name != b"html" {
        quirks = true;
    }
    let data = go_to_lower_bytes(raw_name).into_bytes();
    let mut rest = trim_left_ws(&s[space..]).to_vec();

    if rest.len() < 6 {
        // 不可能以 "PUBLIC" 或 "SYSTEM" 开头，忽略余下。
        if quirks || !rest.is_empty() {
            return (data, true, attrs);
        }
        return (data, false, attrs);
    }

    // Go s[:6] 按字节切，多字节字符可被拆开。
    let mut key = go_to_lower_bytes(&rest[..6]).into_bytes();
    rest = rest[6..].to_vec();
    while key == b"public" || key == b"system" {
        rest = trim_left_ws(&rest).to_vec();
        if rest.is_empty() {
            break;
        }
        let quote = rest[0];
        if quote != b'"' && quote != b'\'' {
            break;
        }
        rest = rest[1..].to_vec();
        let q = rest.iter().position(|&c| c == quote);
        let id;
        match q {
            None => {
                id = rest.clone();
                rest = Vec::new();
            }
            Some(qi) => {
                id = rest[..qi].to_vec();
                rest = rest[qi + 1..].to_vec();
            }
        }
        attrs.push((key.clone(), id));
        if key == b"public" {
            key = b"system".to_vec();
        } else {
            key = Vec::new();
        }
    }

    if !key.is_empty() || !rest.is_empty() {
        quirks = true;
    } else if !attrs.is_empty() {
        if attrs[0].0 == b"public" {
            let public = go_to_lower_bytes(&attrs[0].1);
            match public.as_str() {
                "-//w3o//dtd w3 html strict 3.0//en//"
                | "-/w3d/dtd html 4.0 transitional/en"
                | "html" => {
                    quirks = true;
                }
                _ => {
                    for q in QUIRKY_IDS {
                        if public.starts_with(q) {
                            quirks = true;
                            break;
                        }
                    }
                }
            }
            // 以下两个公共 ID 仅在无系统 ID 时导致怪异模式。
            if attrs.len() == 1
                && (public.starts_with("-//w3c//dtd html 4.01 frameset//")
                    || public.starts_with("-//w3c//dtd html 4.01 transitional//"))
            {
                quirks = true;
            }
        }
        if attrs
            .last()
            .filter(|last| last.0 == b"system")
            .filter(|last| {
                equal_fold_bytes(
                    &last.1,
                    b"http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd",
                )
            })
            .is_some()
        {
            quirks = true;
        }
    }

    (data, quirks, attrs)
}

// ---- 插入模式 ----

/// parse.go insertionMode 函数指针 → 枚举。
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum InsertionMode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InSelect,
    InSelectInTable,
    InTemplate,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
    IgnoreTheRemainingTokens,
}

/// parse.go scope。
#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
    Default,   // 0
    ListItem,  // 1
    Button,    // 2
    Table,     // 3
    TableRow,  // 4
    TableBody, // 5
    Select,    // 6
}

impl Scope {
    fn go_value(self) -> i64 {
        match self {
            Scope::Default => 0,
            Scope::ListItem => 1,
            Scope::Button => 2,
            Scope::Table => 3,
            Scope::TableRow => 4,
            Scope::TableBody => 5,
            Scope::Select => 6,
        }
    }
}

/// parse.go defaultScopeStopTags（按命名空间）。
fn default_scope_stop_tags(ns: &str) -> &'static [&'static [u8]] {
    match ns {
        "" => &[
            b"applet",
            b"caption",
            b"html",
            b"table",
            b"td",
            b"th",
            b"marquee",
            b"object",
            b"template",
        ],
        "math" => &[b"annotation-xml", b"mi", b"mn", b"mo", b"ms", b"mtext"],
        "svg" => &[b"desc", b"foreignObject", b"title"],
        _ => &[],
    }
}

/// 解析器内部的 token：attrs 带命名空间（外来内容调整会就地改写）。
#[derive(Clone)]
pub struct PTok {
    pub tt: TokenType,
    pub data: Vec<u8>,
    pub attrs: Vec<Attribute>,
}

impl PTok {
    fn from_token(t: &Token) -> Self {
        PTok {
            tt: t.tt,
            data: t.data.clone(),
            attrs: t
                .attrs
                .iter()
                .map(|(k, v)| Attribute {
                    namespace: String::new(),
                    key: k.clone(),
                    val: v.clone(),
                })
                .collect(),
        }
    }
}

pub struct Parser {
    pub tokenizer: Tokenizer,
    pub tok: PTok,
    pub has_self_closing_token: bool,
    pub doc: usize,
    pub oe: NodeStack,
    pub afe: NodeStack,
    pub head: Option<usize>,
    pub form: Option<usize>,
    pub scripting: bool,
    pub frameset_ok: bool,
    pub template_stack: Vec<InsertionMode>,
    pub im: InsertionMode,
    pub original_im: Option<InsertionMode>,
    pub foster_parenting: bool,
    pub quirks: bool,
    pub fragment: bool,
    pub context: Option<usize>,
    pub arena: Arena,
}

impl Parser {
    pub fn new(input: Vec<u8>, context_tag: &str, scripting: bool, fragment: bool) -> Self {
        let mut arena = Arena::with_scope_marker();
        let doc = arena.alloc(NodeData::new(DOCUMENT_NODE, Vec::new()));
        let tokenizer = Tokenizer::new(input, context_tag, false, 0);
        Parser {
            tokenizer,
            tok: PTok {
                tt: ERROR_TOKEN,
                data: Vec::new(),
                attrs: Vec::new(),
            },
            has_self_closing_token: false,
            doc,
            oe: NodeStack::default(),
            afe: NodeStack::default(),
            head: None,
            form: None,
            scripting,
            frameset_ok: !fragment,
            template_stack: Vec::new(),
            im: InsertionMode::Initial,
            original_im: None,
            foster_parenting: false,
            quirks: false,
            fragment,
            context: None,
            arena,
        }
    }

    // ---- 基础栈操作 ----

    /// Port of `parser.top`。
    pub fn top(&self) -> usize {
        self.oe.top().unwrap_or(self.doc)
    }

    /// Port of `indexOfElementInScope`。
    pub fn index_of_element_in_scope(&self, s: Scope, match_tags: &[&[u8]]) -> i64 {
        for i in (0..self.oe.0.len()).rev() {
            let node = self.arena.get(self.oe.0[i]);
            let tag = node.data.clone();
            if node.namespace.is_empty() {
                for t in match_tags {
                    if tag == *t {
                        return i as i64;
                    }
                }
                match s {
                    Scope::Default => {} // No-op.
                    Scope::ListItem => {
                        if tag == b"ol" || tag == b"ul" {
                            return -1;
                        }
                    }
                    Scope::Button => {
                        if tag == b"button" {
                            return -1;
                        }
                    }
                    Scope::Table => {
                        if tag == b"html" || tag == b"table" || tag == b"template" {
                            return -1;
                        }
                    }
                    Scope::Select => {
                        if tag != b"optgroup" && tag != b"option" {
                            return -1;
                        }
                    }
                    _ => panic!(
                        "html: internal error: indexOfElementInScope unknown scope: {}",
                        s.go_value()
                    ),
                }
            }
            match s {
                Scope::Default | Scope::ListItem | Scope::Button => {
                    for t in default_scope_stop_tags(&node.namespace) {
                        if tag == *t {
                            return -1;
                        }
                    }
                }
                _ => {}
            }
        }
        -1
    }

    /// Port of `popUntil`。
    pub fn pop_until(&mut self, s: Scope, match_tags: &[&[u8]]) -> bool {
        let i = self.index_of_element_in_scope(s, match_tags);
        if i != -1 {
            self.oe.truncate(i as usize);
            return true;
        }
        false
    }

    /// Port of `elementInScope`。
    pub fn element_in_scope(&self, s: Scope, match_tags: &[&[u8]]) -> bool {
        self.index_of_element_in_scope(s, match_tags) != -1
    }

    /// Port of `clearStackToContext`。
    pub fn clear_stack_to_context(&mut self, s: Scope) {
        for i in (0..self.oe.0.len()).rev() {
            let tag = self.arena.get(self.oe.0[i]).data.clone();
            match s {
                Scope::Table => {
                    if tag == b"html" || tag == b"table" || tag == b"template" {
                        self.oe.truncate(i + 1);
                        return;
                    }
                }
                Scope::TableRow => {
                    if tag == b"html" || tag == b"tr" || tag == b"template" {
                        self.oe.truncate(i + 1);
                        return;
                    }
                }
                Scope::TableBody => {
                    if tag == b"html"
                        || tag == b"tbody"
                        || tag == b"tfoot"
                        || tag == b"thead"
                        || tag == b"template"
                    {
                        self.oe.truncate(i + 1);
                        return;
                    }
                }
                _ => panic!(
                    "html: internal error: clearStackToContext unknown scope: {}",
                    s.go_value()
                ),
            }
        }
    }

    /// Port of `parseGenericRawTextElement`。
    pub fn parse_generic_raw_text_element(&mut self) {
        self.add_element();
        self.original_im = Some(self.im);
        self.im = InsertionMode::Text;
    }

    /// Port of `generateImpliedEndTags`。
    pub fn generate_implied_end_tags(&mut self, exceptions: &[&[u8]]) {
        let mut i: i64 = self.oe.0.len() as i64 - 1;
        'loop_: while i >= 0 {
            let n = self.oe.0[i as usize];
            let nd = self.arena.get(n);
            if nd.ntype != ELEMENT_NODE {
                break;
            }
            let matched = matches!(
                nd.data.as_slice(),
                b"dd"
                    | b"dt"
                    | b"li"
                    | b"optgroup"
                    | b"option"
                    | b"p"
                    | b"rb"
                    | b"rp"
                    | b"rt"
                    | b"rtc"
            );
            if matched {
                for except in exceptions {
                    if nd.data == *except {
                        break 'loop_;
                    }
                }
                i -= 1;
                continue;
            }
            break;
        }
        self.oe.truncate((i + 1) as usize);
    }

    /// Port of `addChild`。
    pub fn add_child(&mut self, n: usize) {
        if self.should_foster_parent() {
            self.foster_parent(n);
        } else {
            let top = self.top();
            self.arena.append_child(top, n);
        }
        if self.arena.get(n).ntype == ELEMENT_NODE {
            self.insert_open_element(n);
        }
    }

    /// Port of `insertOpenElement`。
    pub fn insert_open_element(&mut self, n: usize) {
        self.oe.0.push(n);
        if self.oe.0.len() > 512 {
            panic!("html: open stack of elements exceeds 512 nodes");
        }
    }

    /// Port of `shouldFosterParent`。
    pub fn should_foster_parent(&self) -> bool {
        if self.foster_parenting {
            let top = self.top();
            let tag = self.arena.get(top).data.clone();
            if tag == b"table"
                || tag == b"tbody"
                || tag == b"tfoot"
                || tag == b"thead"
                || tag == b"tr"
            {
                return true;
            }
        }
        false
    }

    /// Port of `fosterParent`。
    pub fn foster_parent(&mut self, n: usize) {
        let mut table: Option<usize> = None;
        let mut i: i64 = -1;
        for idx in (0..self.oe.0.len()).rev() {
            i = idx as i64;
            if self.arena.get(self.oe.0[idx]).data == b"table" {
                table = Some(self.oe.0[idx]);
                break;
            }
        }
        let mut template: Option<usize> = None;
        let mut j: i64 = -1;
        for idx in (0..self.oe.0.len()).rev() {
            j = idx as i64;
            if self.arena.get(self.oe.0[idx]).data == b"template" {
                template = Some(self.oe.0[idx]);
                break;
            }
        }

        if let Some(t) = template
            && (table.is_none() || j > i)
        {
            self.arena.append_child(t, n);
            return;
        }

        let parent = match table {
            None => {
                // The foster parent is the html element.
                if self.oe.0.is_empty() {
                    panic!("runtime error: index out of range [0] with length 0");
                }
                self.oe.0[0]
            }
            Some(t) => match self.arena.get(t).parent {
                Some(p) => p,
                None => {
                    if i <= 0 {
                        panic!("runtime error: index out of range [{}]", i - 1);
                    }
                    self.oe.0[(i - 1) as usize]
                }
            },
        };

        let prev: Option<usize> = match table {
            Some(t) => self.arena.get(t).prev_sibling,
            None => self.arena.get(parent).last_child,
        };
        if let Some(p) = prev
            && self.arena.get(p).ntype == TEXT_NODE
            && self.arena.get(n).ntype == TEXT_NODE
        {
            let nd = self.arena.get(n).data.clone();
            self.arena.get_mut(p).data.extend_from_slice(&nd);
            return;
        }

        self.arena.insert_before(parent, n, table);
    }

    /// Port of `addText`。
    pub fn add_text(&mut self, text: &[u8]) {
        if text.is_empty() {
            return;
        }
        if self.should_foster_parent() {
            let n = self.arena.alloc(NodeData::new(TEXT_NODE, text.to_vec()));
            self.foster_parent(n);
            return;
        }
        let t = self.top();
        if let Some(last) = self.arena.get(t).last_child
            && self.arena.get(last).ntype == TEXT_NODE
        {
            self.arena.get_mut(last).data.extend_from_slice(text);
            return;
        }
        let n = self.arena.alloc(NodeData::new(TEXT_NODE, text.to_vec()));
        self.add_child(n);
    }

    /// Port of `addElement`。
    pub fn add_element(&mut self) {
        let n = NodeData {
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            ntype: ELEMENT_NODE,
            data: self.tok.data.clone(),
            namespace: String::new(),
            attrs: self.tok.attrs.clone(),
        };
        let idx = self.arena.alloc(n);
        self.add_child(idx);
    }

    /// Port of `addFormattingElement`（Noah's Ark 条款）。
    pub fn add_formatting_element(&mut self) {
        let tag = self.tok.data.clone();
        let attr = self.tok.attrs.clone();
        self.add_element();

        let mut identical_elements = 0;
        'find: for i in (0..self.afe.0.len()).rev() {
            let n = self.afe.0[i];
            let nd = self.arena.get(n);
            if nd.ntype == SCOPE_MARKER_NODE {
                break;
            }
            if nd.ntype != ELEMENT_NODE {
                continue;
            }
            if !nd.namespace.is_empty() {
                continue;
            }
            if nd.data != tag {
                continue;
            }
            if nd.attrs.len() != attr.len() {
                continue;
            }
            for t0 in &nd.attrs {
                let mut matched = false;
                for t1 in &attr {
                    if t0.key == t1.key && t0.namespace == t1.namespace && t0.val == t1.val {
                        matched = true;
                        break;
                    }
                }
                if !matched {
                    continue 'find;
                }
            }
            identical_elements += 1;
            if identical_elements >= 3 {
                self.afe.remove(n);
            }
        }

        let top = self.top();
        self.afe.0.push(top);
    }

    /// Port of `clearActiveFormattingElements`。
    pub fn clear_active_formatting_elements(&mut self) {
        loop {
            let n = self.afe.pop();
            if self.afe.0.is_empty() || self.arena.get(n).ntype == SCOPE_MARKER_NODE {
                return;
            }
        }
    }

    /// Port of `reconstructActiveFormattingElements`。
    pub fn reconstruct_active_formatting_elements(&mut self) {
        let n0 = match self.afe.top() {
            None => return,
            Some(n) => n,
        };
        if self.arena.get(n0).ntype == SCOPE_MARKER_NODE || self.oe.index(n0) != -1 {
            return;
        }
        let mut n = n0;
        let mut i: i64 = self.afe.0.len() as i64 - 1;
        while self.arena.get(n).ntype != SCOPE_MARKER_NODE && self.oe.index(n) == -1 {
            if i == 0 {
                i = -1;
                break;
            }
            i -= 1;
            n = self.afe.0[i as usize];
        }
        loop {
            i += 1;
            let clone = self.arena.clone_node(self.afe.0[i as usize]);
            self.add_child(clone);
            self.afe.0[i as usize] = clone;
            if i as usize == self.afe.0.len() - 1 {
                break;
            }
        }
    }

    /// Port of `acknowledgeSelfClosingTag`。
    pub fn acknowledge_self_closing_tag(&mut self) {
        self.has_self_closing_token = false;
    }

    /// Port of `setOriginalIM`。
    pub fn set_original_im(&mut self) {
        if self.original_im.is_some() {
            panic!("html: bad parser state: originalIM was set twice");
        }
        self.original_im = Some(self.im);
    }

    /// Port of `resetInsertionMode`。
    pub fn reset_insertion_mode(&mut self) {
        for i in (0..self.oe.0.len()).rev() {
            let mut n = self.oe.0[i];
            let last = i == 0;
            if last && let Some(ctx) = self.context {
                n = ctx;
            }
            let tag = self.arena.get(n).data.clone();
            let ns_empty = self.arena.get(n).namespace.is_empty();

            match tag.as_slice() {
                b"select" => {
                    if !last {
                        let first = self.oe.0[0];
                        let mut ancestor = n;
                        while ancestor != first {
                            let idx = self.oe.index(ancestor);
                            if idx <= 0 {
                                panic!("runtime error: index out of range [{}]", idx - 1);
                            }
                            ancestor = self.oe.0[(idx - 1) as usize];
                            let atag = self.arena.get(ancestor).data.clone();
                            if atag == b"template" {
                                self.im = InsertionMode::InSelect;
                                return;
                            } else if atag == b"table" {
                                self.im = InsertionMode::InSelectInTable;
                                return;
                            }
                        }
                    }
                    self.im = InsertionMode::InSelect;
                }
                b"td" | b"th" => self.im = InsertionMode::InCell,
                b"tr" => self.im = InsertionMode::InRow,
                b"tbody" | b"thead" | b"tfoot" => self.im = InsertionMode::InTableBody,
                b"caption" => self.im = InsertionMode::InCaption,
                b"colgroup" => self.im = InsertionMode::InColumnGroup,
                b"table" => self.im = InsertionMode::InTable,
                b"template" => {
                    if !ns_empty {
                        continue;
                    }
                    match self.template_stack.last() {
                        Some(im) => self.im = *im,
                        None => panic!(
                            "runtime error: invalid memory address or nil pointer dereference"
                        ),
                    }
                }
                b"head" => self.im = InsertionMode::InHead,
                b"body" => self.im = InsertionMode::InBody,
                b"frameset" => self.im = InsertionMode::InFrameset,
                b"html" => {
                    if self.head.is_none() {
                        self.im = InsertionMode::BeforeHead;
                    } else {
                        self.im = InsertionMode::AfterHead;
                    }
                }
                _ => {
                    if last {
                        self.im = InsertionMode::InBody;
                        return;
                    }
                    continue;
                }
            }
            return;
        }
    }

    /// Port of `parseImpliedToken`。
    pub fn parse_implied_token(&mut self, t: TokenType, data: &[u8]) {
        let real_token = self.tok.clone();
        let self_closing = self.has_self_closing_token;
        self.tok = PTok {
            tt: t,
            data: data.to_vec(),
            attrs: Vec::new(),
        };
        self.has_self_closing_token = false;
        self.parse_current_token();
        self.tok = real_token;
        self.has_self_closing_token = self_closing;
    }

    /// Port of `parseCurrentToken`。
    pub fn parse_current_token(&mut self) {
        if self.tok.tt == SELF_CLOSING_TAG_TOKEN {
            self.has_self_closing_token = true;
            self.tok.tt = START_TAG_TOKEN;
        }
        let mut consumed = false;
        while !consumed {
            if self.in_foreign_content() {
                consumed = self.parse_foreign_content();
            } else {
                consumed = self.run_im(self.im);
            }
        }
        if self.has_self_closing_token {
            // This is a parse error, but ignore it.
            self.has_self_closing_token = false;
        }
    }

    /// Port of `parse`：循环到 EOF；panic 由外层 catch_unwind 转 Err。
    pub fn parse(&mut self) -> Result<(), String> {
        loop {
            // CDATA sections are allowed only in foreign content.
            let n = self.oe.top();
            self.tokenizer.allow_cdata = match n {
                Some(n) => !self.arena.get(n).namespace.is_empty(),
                None => false,
            };
            // Read and parse the next token.
            self.tokenizer.next_token();
            let tok = self.tokenizer.token();
            self.tok = PTok::from_token(&tok);
            let mut eof = false;
            if self.tok.tt == ERROR_TOKEN {
                match self.tokenizer.err {
                    Some(e) if e != ERR_EOF => return Err(e.to_string()),
                    Some(_) => eof = true,
                    None => {}
                }
            }
            self.parse_current_token();
            if eof {
                return Ok(());
            }
        }
    }

    /// Port of `adjustedCurrentNode`。
    pub fn adjusted_current_node(&self) -> usize {
        if let Some(ctx) = self.context
            && self.oe.0.len() == 1
            && self.fragment
        {
            return ctx;
        }
        match self.oe.top() {
            Some(n) => n,
            None => panic!("runtime error: invalid memory address or nil pointer dereference"),
        }
    }

    /// Port of `inForeignContent`。
    pub fn in_foreign_content(&self) -> bool {
        if self.oe.0.is_empty() {
            return false;
        }
        let n = self.adjusted_current_node();
        let node = self.arena.get(n);
        if node.namespace.is_empty() {
            return false;
        }
        if math_ml_text_integration_point(&self.arena, n) {
            if self.tok.tt == START_TAG_TOKEN
                && self.tok.data != b"mglyph"
                && self.tok.data != b"malignmark"
            {
                return false;
            }
            if self.tok.tt == TEXT_TOKEN {
                return false;
            }
        }
        if node.namespace == "math"
            && node.data == b"annotation-xml"
            && self.tok.tt == START_TAG_TOKEN
            && self.tok.data == b"svg"
        {
            return false;
        }
        if html_integration_point(&self.arena, n)
            && (self.tok.tt == START_TAG_TOKEN || self.tok.tt == TEXT_TOKEN)
        {
            return false;
        }
        if self.tok.tt == ERROR_TOKEN {
            return false;
        }
        true
    }

    /// Port of `parseForeignContent`。
    pub fn parse_foreign_content(&mut self) -> bool {
        match self.tok.tt {
            TEXT_TOKEN => {
                if self.frameset_ok {
                    // Go: p.framesetOK = strings.TrimLeft(string(p.tok.Data), whitespaceOrNUL) == ""。
                    self.frameset_ok = self
                        .tok
                        .data
                        .iter()
                        .position(|&c| !WHITESPACE_OR_NUL.contains(&c))
                        .is_none();
                }
                self.tok.data = nul_to_replacement(&self.tok.data);
                let d = self.tok.data.clone();
                self.add_text(&d);
            }
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
            }
            START_TAG_TOKEN => {
                if !self.fragment {
                    let mut b = BREAKOUT.binary_search(&self.tok.data.as_slice()).is_ok();
                    if self.tok.data == b"font" {
                        'loop_: for attr in &self.tok.attrs {
                            match attr.key.as_slice() {
                                b"color" | b"face" | b"size" => {
                                    b = true;
                                    break 'loop_;
                                }
                                _ => {}
                            }
                        }
                    }
                    if b {
                        for i in (0..self.oe.0.len()).rev() {
                            let n = self.oe.0[i];
                            let nd = self.arena.get(n);
                            if nd.namespace.is_empty()
                                || html_integration_point(&self.arena, n)
                                || math_ml_text_integration_point(&self.arena, n)
                            {
                                self.oe.truncate(i + 1);
                                break;
                            }
                        }
                        return false;
                    }
                }
                let current = self.adjusted_current_node();
                let ns = self.arena.get(current).namespace.clone();
                match ns.as_str() {
                    "math" => {
                        adjust_attribute_names(&mut self.tok.attrs, MATH_ML_ATTRIBUTE_ADJUSTMENTS);
                    }
                    "svg" => {
                        // Adjust SVG tag names.
                        if let Ok(i) = SVG_TAG_NAME_ADJUSTMENTS
                            .binary_search_by(|(k, _)| k.cmp(&self.tok.data.as_slice()))
                        {
                            self.tok.data = SVG_TAG_NAME_ADJUSTMENTS[i].1.to_vec();
                        }
                        adjust_attribute_names(&mut self.tok.attrs, SVG_ATTRIBUTE_ADJUSTMENTS);
                    }
                    _ => panic!("html: bad parser state: unexpected namespace"),
                }
                adjust_foreign_attributes(&mut self.tok.attrs);
                let namespace = ns;
                self.add_element();
                let top = self.top();
                self.arena.get_mut(top).namespace = namespace.clone();
                if !namespace.is_empty() {
                    // Don't let the tokenizer go into raw text mode in foreign content.
                    self.tokenizer.raw_tag = String::new();
                }
                if self.has_self_closing_token {
                    self.oe.pop();
                    self.acknowledge_self_closing_tag();
                }
            }
            END_TAG_TOKEN => {
                let last = *self.oe.0.last().unwrap();
                let last_data = self.arena.get(last).data.clone();
                if equal_fold_bytes(&last_data, &self.tok.data) {
                    self.oe.truncate(self.oe.0.len() - 1);
                    return true;
                }
                for i in (0..self.oe.0.len()).rev() {
                    let d = self.arena.get(self.oe.0[i]).data.clone();
                    if equal_fold_bytes(&d, &self.tok.data) {
                        self.oe.truncate(i);
                        return true;
                    }
                    if i > 0 && self.arena.get(self.oe.0[i - 1]).namespace.is_empty() {
                        break;
                    }
                }
                return self.run_im(self.im);
            }
            _ => {} // Ignore the token.
        }
        true
    }

    /// Port of `copyAttributes`：src 的属性补到 dst（按 key 去重）。
    pub fn copy_attributes(&mut self, dst: usize, src: &PTok) {
        if src.attrs.is_empty() {
            return;
        }
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for a in &self.arena.get(dst).attrs {
            seen.push(a.key.clone());
        }
        for t in &src.attrs {
            if !seen.contains(&t.key) {
                self.arena.get_mut(dst).attrs.push(t.clone());
                seen.push(t.key.clone());
            }
        }
    }

    /// 按插入模式分派（Go 的函数指针调用）。
    pub fn run_im(&mut self, im: InsertionMode) -> bool {
        match im {
            InsertionMode::Initial => self.initial_im(),
            InsertionMode::BeforeHtml => self.before_html_im(),
            InsertionMode::BeforeHead => self.before_head_im(),
            InsertionMode::InHead => self.in_head_im(),
            InsertionMode::InHeadNoscript => self.in_head_noscript_im(),
            InsertionMode::AfterHead => self.after_head_im(),
            InsertionMode::InBody => self.in_body_im(),
            InsertionMode::Text => self.text_im(),
            InsertionMode::InTable => self.in_table_im(),
            InsertionMode::InCaption => self.in_caption_im(),
            InsertionMode::InColumnGroup => self.in_column_group_im(),
            InsertionMode::InTableBody => self.in_table_body_im(),
            InsertionMode::InRow => self.in_row_im(),
            InsertionMode::InCell => self.in_cell_im(),
            InsertionMode::InSelect => self.in_select_im(),
            InsertionMode::InSelectInTable => self.in_select_in_table_im(),
            InsertionMode::InTemplate => self.in_template_im(),
            InsertionMode::AfterBody => self.after_body_im(),
            InsertionMode::InFrameset => self.in_frameset_im(),
            InsertionMode::AfterFrameset => self.after_frameset_im(),
            InsertionMode::AfterAfterBody => self.after_after_body_im(),
            InsertionMode::AfterAfterFrameset => self.after_after_frameset_im(),
            InsertionMode::IgnoreTheRemainingTokens => true,
        }
    }

    /// Section 12.2.6.4.1.
    fn initial_im(&mut self) -> bool {
        match self.tok.tt {
            TEXT_TOKEN => {
                let d = trim_left_ws(&self.tok.data).to_vec();
                if d.is_empty() {
                    return true;
                }
                self.tok.data = d;
            }
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                let doc = self.doc;
                self.arena.append_child(doc, n);
                return true;
            }
            DOCTYPE_TOKEN => {
                let (data, quirks, attrs) = parse_doctype_bytes(&self.tok.data);
                let mut node = NodeData::new(DOCTYPE_NODE, data);
                node.attrs = attrs
                    .into_iter()
                    .map(|(k, v)| Attribute {
                        namespace: String::new(),
                        key: k,
                        val: v,
                    })
                    .collect();
                let n = self.arena.alloc(node);
                let doc = self.doc;
                self.arena.append_child(doc, n);
                self.quirks = quirks;
                self.im = InsertionMode::BeforeHtml;
                return true;
            }
            _ => {}
        }
        self.quirks = true;
        self.im = InsertionMode::BeforeHtml;
        false
    }

    /// Section 12.2.6.4.2.
    fn before_html_im(&mut self) -> bool {
        match self.tok.tt {
            DOCTYPE_TOKEN => return true,
            TEXT_TOKEN => {
                let d = trim_left_ws(&self.tok.data).to_vec();
                if d.is_empty() {
                    return true;
                }
                self.tok.data = d;
            }
            START_TAG_TOKEN => {
                if self.tok.data == b"html" {
                    self.add_element();
                    self.im = InsertionMode::BeforeHead;
                    return true;
                }
            }
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"head" | b"body" | b"html" | b"br" => {
                    self.parse_implied_token(START_TAG_TOKEN, b"html");
                    return false;
                }
                _ => return true,
            },
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                let doc = self.doc;
                self.arena.append_child(doc, n);
                return true;
            }
            _ => {}
        }
        self.parse_implied_token(START_TAG_TOKEN, b"html");
        false
    }

    /// Section 12.2.6.4.3.
    fn before_head_im(&mut self) -> bool {
        match self.tok.tt {
            TEXT_TOKEN => {
                let d = trim_left_ws(&self.tok.data).to_vec();
                if d.is_empty() {
                    return true;
                }
                self.tok.data = d;
            }
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"head" => {
                    self.add_element();
                    self.head = Some(self.top());
                    self.im = InsertionMode::InHead;
                    return true;
                }
                b"html" => return self.in_body_im(),
                _ => {}
            },
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"head" | b"body" | b"html" | b"br" => {
                    self.parse_implied_token(START_TAG_TOKEN, b"head");
                    return false;
                }
                _ => return true,
            },
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
                return true;
            }
            DOCTYPE_TOKEN => return true,
            _ => {}
        }
        self.parse_implied_token(START_TAG_TOKEN, b"head");
        false
    }

    /// Section 12.2.6.4.4.
    fn in_head_im(&mut self) -> bool {
        match self.tok.tt {
            TEXT_TOKEN => {
                let s = trim_left_ws(&self.tok.data);
                if s.len() < self.tok.data.len() {
                    // Add the initial whitespace to the current node.
                    let ws_len = self.tok.data.len() - s.len();
                    let ws = self.tok.data[..ws_len].to_vec();
                    let rest = s.to_vec();
                    self.add_text(&ws);
                    if rest.is_empty() {
                        return true;
                    }
                    self.tok.data = rest;
                }
            }
            START_TAG_TOKEN => {
                match self.tok.data.as_slice() {
                    b"html" => return self.in_body_im(),
                    b"base" | b"basefont" | b"bgsound" | b"link" | b"meta" => {
                        self.add_element();
                        self.oe.pop();
                        self.acknowledge_self_closing_tag();
                        return true;
                    }
                    b"noscript" => {
                        if self.scripting {
                            self.parse_generic_raw_text_element();
                            return true;
                        }
                        self.add_element();
                        self.im = InsertionMode::InHeadNoscript;
                        // Don't let the tokenizer go into raw text mode when scripting is disabled.
                        self.tokenizer.raw_tag = String::new();
                        return true;
                    }
                    b"script" | b"title" => {
                        self.add_element();
                        self.set_original_im();
                        self.im = InsertionMode::Text;
                        return true;
                    }
                    b"noframes" | b"style" => {
                        self.parse_generic_raw_text_element();
                        return true;
                    }
                    b"head" => return true,
                    b"template" => {
                        // 与外来内容混用 template 时忽略余下输入。
                        for i in 0..self.oe.0.len() {
                            if !self.arena.get(self.oe.0[i]).namespace.is_empty() {
                                self.im = InsertionMode::IgnoreTheRemainingTokens;
                                return true;
                            }
                        }
                        self.add_element();
                        self.afe.0.push(SCOPE_MARKER);
                        self.frameset_ok = false;
                        self.im = InsertionMode::InTemplate;
                        self.template_stack.push(InsertionMode::InTemplate);
                        return true;
                    }
                    _ => {}
                }
            }
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"head" => {
                    self.oe.pop();
                    self.im = InsertionMode::AfterHead;
                    return true;
                }
                b"body" | b"html" | b"br" => {
                    self.parse_implied_token(END_TAG_TOKEN, b"head");
                    return false;
                }
                b"template" => {
                    if !self.oe.contains(&self.arena, b"template") {
                        return true;
                    }
                    self.generate_implied_end_tags(&[]);
                    for i in (0..self.oe.0.len()).rev() {
                        let n = self.oe.0[i];
                        let nd = self.arena.get(n);
                        if nd.namespace.is_empty() && nd.data == b"template" {
                            self.oe.truncate(i);
                            break;
                        }
                    }
                    self.clear_active_formatting_elements();
                    self.template_stack.pop();
                    self.reset_insertion_mode();
                    return true;
                }
                _ => return true,
            },
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
                return true;
            }
            DOCTYPE_TOKEN => return true,
            _ => {}
        }
        self.parse_implied_token(END_TAG_TOKEN, b"head");
        false
    }

    /// Section 12.2.6.4.5.
    fn in_head_noscript_im(&mut self) -> bool {
        match self.tok.tt {
            DOCTYPE_TOKEN => return true,
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"html" => return self.in_body_im(),
                b"basefont" | b"bgsound" | b"link" | b"meta" | b"noframes" | b"style" => {
                    return self.in_head_im();
                }
                b"head" => return true,
                b"noscript" => {
                    self.tokenizer.raw_tag = String::new();
                    return true;
                }
                _ => {}
            },
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"noscript" | b"br" => {}
                _ => return true,
            },
            TEXT_TOKEN => {
                let s = trim_left_ws(&self.tok.data);
                if s.is_empty() {
                    return self.in_head_im();
                }
            }
            COMMENT_TOKEN => return self.in_head_im(),
            _ => {}
        }
        self.oe.pop();
        if self.arena.get(self.top()).data != b"head" {
            panic!("html: the new current node will be a head element.");
        }
        self.im = InsertionMode::InHead;
        self.tok.data == b"noscript"
    }

    /// Section 12.2.6.4.6.
    fn after_head_im(&mut self) -> bool {
        match self.tok.tt {
            TEXT_TOKEN => {
                let s = trim_left_ws(&self.tok.data);
                if s.len() < self.tok.data.len() {
                    let ws_len = self.tok.data.len() - s.len();
                    let ws = self.tok.data[..ws_len].to_vec();
                    let rest = s.to_vec();
                    self.add_text(&ws);
                    if rest.is_empty() {
                        return true;
                    }
                    self.tok.data = rest;
                }
            }
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"html" => return self.in_body_im(),
                b"body" => {
                    self.add_element();
                    self.frameset_ok = false;
                    self.im = InsertionMode::InBody;
                    return true;
                }
                b"frameset" => {
                    self.add_element();
                    self.im = InsertionMode::InFrameset;
                    return true;
                }
                b"base" | b"basefont" | b"bgsound" | b"link" | b"meta" | b"noframes"
                | b"script" | b"style" | b"template" | b"title" => {
                    let head = self.head.unwrap();
                    self.insert_open_element(head);
                    let r = self.in_head_im();
                    self.oe.remove(head);
                    return r;
                }
                b"head" => return true,
                _ => {}
            },
            END_TAG_TOKEN => {
                match self.tok.data.as_slice() {
                    b"body" | b"html" | b"br" => {} // Drop down to creating an implied <body> tag.
                    b"template" => return self.in_head_im(),
                    _ => return true,
                }
            }
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
                return true;
            }
            DOCTYPE_TOKEN => return true,
            _ => {}
        }
        self.parse_implied_token(START_TAG_TOKEN, b"body");
        self.frameset_ok = true;
        // Go: parseImpliedToken 已改写 p.tok；ErrorToken 时停止解析。
        self.tok.tt == ERROR_TOKEN
    }

    /// Section 12.2.6.4.7.
    fn in_body_im(&mut self) -> bool {
        match self.tok.tt {
            TEXT_TOKEN => {
                let mut d = self.tok.data.clone();
                if let Some(n) = self.oe.top() {
                    let nd = self.arena.get(n);
                    if (nd.data == b"pre" || nd.data == b"listing") && nd.first_child.is_none() {
                        // Ignore a newline at the start of a <pre> block.
                        if d.first() == Some(&b'\r') {
                            d.remove(0);
                        }
                        if d.first() == Some(&b'\n') {
                            d.remove(0);
                        }
                    }
                }
                d = remove_nul(&d);
                if d.is_empty() {
                    return true;
                }
                self.reconstruct_active_formatting_elements();
                self.add_text(&d);
                if self.frameset_ok && !trim_left_ws(&d).is_empty() {
                    self.frameset_ok = false;
                }
            }
            START_TAG_TOKEN => {
                return self.in_body_start_tag();
            }
            END_TAG_TOKEN => {
                return self.in_body_end_tag();
            }
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
            }
            ERROR_TOKEN => {
                // TODO: remove this divergence from the HTML5 spec.
                if !self.template_stack.is_empty() {
                    self.im = InsertionMode::InTemplate;
                    return false;
                }
                for i in 0..self.oe.0.len() {
                    let tag = self.arena.get(self.oe.0[i]).data.clone();
                    match tag.as_slice() {
                        b"dd" | b"dt" | b"li" | b"optgroup" | b"option" | b"p" | b"rb" | b"rp"
                        | b"rt" | b"rtc" | b"tbody" | b"td" | b"tfoot" | b"th" | b"thead"
                        | b"tr" | b"body" | b"html" => {}
                        _ => return true,
                    }
                }
            }
            _ => {}
        }
        true
    }

    /// inBodyIM 的 StartTagToken 分支。
    fn in_body_start_tag(&mut self) -> bool {
        match self.tok.data.as_slice() {
            b"html" => {
                if self.oe.contains(&self.arena, b"template") {
                    return true;
                }
                let first = self.oe.0[0];
                let tok = self.tok.clone();
                self.copy_attributes(first, &tok);
            }
            b"base" | b"basefont" | b"bgsound" | b"link" | b"meta" | b"noframes" | b"script"
            | b"style" | b"template" | b"title" => return self.in_head_im(),
            b"body" => {
                if self.oe.contains(&self.arena, b"template") {
                    return true;
                }
                if self.oe.0.len() >= 2 {
                    let body = self.oe.0[1];
                    let bd = self.arena.get(body);
                    if bd.ntype == ELEMENT_NODE && bd.data == b"body" {
                        self.frameset_ok = false;
                        let tok = self.tok.clone();
                        self.copy_attributes(body, &tok);
                    }
                }
            }
            b"frameset" => {
                if !self.frameset_ok
                    || self.oe.0.len() < 2
                    || self.arena.get(self.oe.0[1]).data != b"body"
                {
                    return true;
                }
                let body = self.oe.0[1];
                if let Some(par) = self.arena.get(body).parent {
                    self.arena.remove_child(par, body);
                }
                self.oe.truncate(1);
                self.add_element();
                self.im = InsertionMode::InFrameset;
                return true;
            }
            b"address" | b"article" | b"aside" | b"blockquote" | b"center" | b"details"
            | b"dialog" | b"dir" | b"div" | b"dl" | b"fieldset" | b"figcaption" | b"figure"
            | b"footer" | b"header" | b"hgroup" | b"main" | b"menu" | b"nav" | b"ol" | b"p"
            | b"search" | b"section" | b"summary" | b"ul" => {
                self.pop_until(Scope::Button, &[b"p"]);
                self.add_element();
            }
            b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" => {
                self.pop_until(Scope::Button, &[b"p"]);
                if let Some(n) = self.oe.top() {
                    let tag = self.arena.get(n).data.clone();
                    if matches!(
                        tag.as_slice(),
                        b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6"
                    ) {
                        self.oe.pop();
                    }
                }
                self.add_element();
            }
            b"pre" | b"listing" => {
                self.pop_until(Scope::Button, &[b"p"]);
                self.add_element();
                self.frameset_ok = false;
            }
            b"form" => {
                if self.form.is_some() && !self.oe.contains(&self.arena, b"template") {
                    return true;
                }
                self.pop_until(Scope::Button, &[b"p"]);
                self.add_element();
                if !self.oe.contains(&self.arena, b"template") {
                    self.form = Some(self.top());
                }
            }
            b"li" => {
                self.frameset_ok = false;
                for i in (0..self.oe.0.len()).rev() {
                    let node = self.oe.0[i];
                    let tag = self.arena.get(node).data.clone();
                    match tag.as_slice() {
                        b"li" => {
                            self.oe.truncate(i);
                        }
                        b"address" | b"div" | b"p" => continue,
                        _ => {
                            if !is_special_element(&self.arena, node) {
                                continue;
                            }
                        }
                    }
                    break;
                }
                self.pop_until(Scope::Button, &[b"p"]);
                self.add_element();
            }
            b"dd" | b"dt" => {
                self.frameset_ok = false;
                for i in (0..self.oe.0.len()).rev() {
                    let node = self.oe.0[i];
                    let tag = self.arena.get(node).data.clone();
                    match tag.as_slice() {
                        b"dd" | b"dt" => {
                            self.oe.truncate(i);
                        }
                        b"address" | b"div" | b"p" => continue,
                        _ => {
                            if !is_special_element(&self.arena, node) {
                                continue;
                            }
                        }
                    }
                    break;
                }
                self.pop_until(Scope::Button, &[b"p"]);
                self.add_element();
            }
            b"plaintext" => {
                self.pop_until(Scope::Button, &[b"p"]);
                self.add_element();
            }
            b"button" => {
                self.pop_until(Scope::Default, &[b"button"]);
                self.reconstruct_active_formatting_elements();
                self.add_element();
                self.frameset_ok = false;
            }
            b"a" => {
                for i in (0..self.afe.0.len()).rev() {
                    let n = self.afe.0[i];
                    if self.arena.get(n).ntype == SCOPE_MARKER_NODE {
                        break;
                    }
                    let nd = self.arena.get(n);
                    if nd.ntype == ELEMENT_NODE && nd.data == b"a" {
                        let tok_data = self.tok.data.clone();
                        self.in_body_end_tag_formatting(b"a", &tok_data);
                        self.oe.remove(n);
                        self.afe.remove(n);
                        break;
                    }
                }
                self.reconstruct_active_formatting_elements();
                self.add_formatting_element();
            }
            b"b" | b"big" | b"code" | b"em" | b"font" | b"i" | b"s" | b"small" | b"strike"
            | b"strong" | b"tt" | b"u" => {
                self.reconstruct_active_formatting_elements();
                self.add_formatting_element();
            }
            b"nobr" => {
                self.reconstruct_active_formatting_elements();
                if self.element_in_scope(Scope::Default, &[b"nobr"]) {
                    let tok_data = self.tok.data.clone();
                    self.in_body_end_tag_formatting(b"nobr", &tok_data);
                    self.reconstruct_active_formatting_elements();
                }
                self.add_formatting_element();
            }
            b"applet" | b"marquee" | b"object" => {
                self.reconstruct_active_formatting_elements();
                self.add_element();
                self.afe.0.push(SCOPE_MARKER);
                self.frameset_ok = false;
            }
            b"table" => {
                if !self.quirks {
                    self.pop_until(Scope::Button, &[b"p"]);
                }
                self.add_element();
                self.frameset_ok = false;
                self.im = InsertionMode::InTable;
                return true;
            }
            b"area" | b"br" | b"embed" | b"img" | b"input" | b"keygen" | b"wbr" => {
                self.reconstruct_active_formatting_elements();
                self.add_element();
                self.oe.pop();
                self.acknowledge_self_closing_tag();
                if self.tok.data == b"input" {
                    for t in &self.tok.attrs {
                        if t.key == b"type" && equal_fold_bytes(&t.val, b"hidden") {
                            // Skip setting framesetOK = false
                            return true;
                        }
                    }
                }
                self.frameset_ok = false;
            }
            b"param" | b"source" | b"track" => {
                self.add_element();
                self.oe.pop();
                self.acknowledge_self_closing_tag();
            }
            b"hr" => {
                self.pop_until(Scope::Button, &[b"p"]);
                self.add_element();
                self.oe.pop();
                self.acknowledge_self_closing_tag();
                self.frameset_ok = false;
            }
            b"image" => {
                self.tok.data = b"img".to_vec();
                return false;
            }
            b"textarea" => {
                self.add_element();
                self.set_original_im();
                self.frameset_ok = false;
                self.im = InsertionMode::Text;
            }
            b"xmp" => {
                self.pop_until(Scope::Button, &[b"p"]);
                self.reconstruct_active_formatting_elements();
                self.frameset_ok = false;
                self.parse_generic_raw_text_element();
            }
            b"iframe" => {
                self.frameset_ok = false;
                self.parse_generic_raw_text_element();
            }
            b"noembed" => {
                self.parse_generic_raw_text_element();
            }
            b"noscript" => {
                if self.scripting {
                    self.parse_generic_raw_text_element();
                    return true;
                }
                self.reconstruct_active_formatting_elements();
                self.add_element();
                self.tokenizer.raw_tag = String::new();
            }
            b"select" => {
                self.reconstruct_active_formatting_elements();
                self.add_element();
                self.frameset_ok = false;
                self.im = InsertionMode::InSelect;
                return true;
            }
            b"optgroup" | b"option" => {
                if let Some(n) = self.oe.top()
                    && self.arena.get(n).data == b"option"
                {
                    self.oe.pop();
                }
                self.reconstruct_active_formatting_elements();
                self.add_element();
            }
            b"rb" | b"rtc" => {
                if self.element_in_scope(Scope::Default, &[b"ruby"]) {
                    self.generate_implied_end_tags(&[]);
                }
                self.add_element();
            }
            b"rp" | b"rt" => {
                if self.element_in_scope(Scope::Default, &[b"ruby"]) {
                    self.generate_implied_end_tags(&[&b"rtc"[..]]);
                }
                self.add_element();
            }
            b"math" | b"svg" => {
                self.reconstruct_active_formatting_elements();
                if self.tok.data == b"math" {
                    adjust_attribute_names(&mut self.tok.attrs, MATH_ML_ATTRIBUTE_ADJUSTMENTS);
                } else {
                    adjust_attribute_names(&mut self.tok.attrs, SVG_ATTRIBUTE_ADJUSTMENTS);
                }
                adjust_foreign_attributes(&mut self.tok.attrs);
                self.add_element();
                let top = self.top();
                let ns = self.tok.data.clone();
                self.arena.get_mut(top).namespace = String::from_utf8_lossy(&ns).into_owned();
                if self.has_self_closing_token {
                    self.oe.pop();
                    self.acknowledge_self_closing_tag();
                }
                return true;
            }
            b"caption" | b"col" | b"colgroup" | b"frame" | b"head" | b"tbody" | b"td"
            | b"tfoot" | b"th" | b"thead" | b"tr" => {} // Ignore the token.
            _ => {
                self.reconstruct_active_formatting_elements();
                self.add_element();
            }
        }
        true
    }

    /// inBodyIM 的 EndTagToken 分支。
    fn in_body_end_tag(&mut self) -> bool {
        match self.tok.data.as_slice() {
            b"body" => {
                if self.element_in_scope(Scope::Default, &[b"body"]) {
                    self.im = InsertionMode::AfterBody;
                }
            }
            b"html" => {
                if self.element_in_scope(Scope::Default, &[b"body"]) {
                    self.parse_implied_token(END_TAG_TOKEN, b"body");
                    return false;
                }
                return true;
            }
            b"address" | b"article" | b"aside" | b"blockquote" | b"button" | b"center"
            | b"details" | b"dialog" | b"dir" | b"div" | b"dl" | b"fieldset" | b"figcaption"
            | b"figure" | b"footer" | b"header" | b"hgroup" | b"listing" | b"main" | b"menu"
            | b"nav" | b"ol" | b"pre" | b"search" | b"section" | b"summary" | b"ul" => {
                let tag = self.tok.data.clone();
                self.pop_until(Scope::Default, &[&tag]);
            }
            b"form" => {
                if self.oe.contains(&self.arena, b"template") {
                    let i = self.index_of_element_in_scope(Scope::Default, &[b"form"]);
                    if i == -1 {
                        return true;
                    }
                    self.generate_implied_end_tags(&[]);
                    if self.arena.get(self.oe.0[i as usize]).data != b"form" {
                        return true;
                    }
                    self.pop_until(Scope::Default, &[b"form"]);
                } else {
                    let node = self.form;
                    self.form = None;
                    let i = self.index_of_element_in_scope(Scope::Default, &[b"form"]);
                    if node.is_none() || i == -1 || self.oe.0[i as usize] != node.unwrap() {
                        return true;
                    }
                    self.generate_implied_end_tags(&[]);
                    self.oe.remove(node.unwrap());
                }
            }
            b"p" => {
                if !self.element_in_scope(Scope::Button, &[b"p"]) {
                    self.parse_implied_token(START_TAG_TOKEN, b"p");
                }
                self.pop_until(Scope::Button, &[b"p"]);
            }
            b"li" => {
                self.pop_until(Scope::ListItem, &[b"li"]);
            }
            b"dd" | b"dt" => {
                let tag = self.tok.data.clone();
                self.pop_until(Scope::Default, &[&tag]);
            }
            b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" => {
                self.pop_until(Scope::Default, &[b"h1", b"h2", b"h3", b"h4", b"h5", b"h6"]);
            }
            b"a" | b"b" | b"big" | b"code" | b"em" | b"font" | b"i" | b"nobr" | b"s" | b"small"
            | b"strike" | b"strong" | b"tt" | b"u" => {
                let tag = self.tok.data.clone();
                self.in_body_end_tag_formatting(&tag, &tag);
            }
            b"applet" | b"marquee" | b"object" => {
                let tag = self.tok.data.clone();
                if self.pop_until(Scope::Default, &[&tag]) {
                    self.clear_active_formatting_elements();
                }
            }
            b"br" => {
                self.tok.tt = START_TAG_TOKEN;
                return false;
            }
            b"template" => return self.in_head_im(),
            _ => {
                let tag = self.tok.data.clone();
                self.in_body_end_tag_other(&tag, &tag);
            }
        }
        true
    }

    /// Port of `inBodyEndTagFormatting`（adoption agency 算法）。
    pub fn in_body_end_tag_formatting(&mut self, tag_atom: &[u8], tag_name: &[u8]) {
        // Steps 1-2
        if let Some(current) = self.oe.top() {
            let cd = self.arena.get(current);
            if cd.data == tag_name && self.afe.index(current) == -1 {
                self.oe.pop();
                return;
            }
        }

        // Steps 3-5. The outer loop.
        for _ in 0..8 {
            // Step 6. Find the formatting element.
            let mut formatting_element: Option<usize> = None;
            for j in (0..self.afe.0.len()).rev() {
                let n = self.afe.0[j];
                if self.arena.get(n).ntype == SCOPE_MARKER_NODE {
                    break;
                }
                if self.arena.get(n).data == tag_atom {
                    formatting_element = Some(n);
                    break;
                }
            }
            let formatting_element = match formatting_element {
                None => {
                    self.in_body_end_tag_other(tag_atom, tag_name);
                    return;
                }
                Some(fe) => fe,
            };

            // Step 7. Ignore the tag if formatting element is not in the stack of open elements.
            let fe_index = self.oe.index(formatting_element);
            if fe_index == -1 {
                self.afe.remove(formatting_element);
                return;
            }
            // Step 8. Ignore the tag if formatting element is not in the scope.
            if !self.element_in_scope(Scope::Default, &[tag_atom]) {
                return;
            }

            // Steps 10-11. Find the furthest block.
            let mut furthest_block: Option<usize> = None;
            for k in fe_index as usize..self.oe.0.len() {
                if is_special_element(&self.arena, self.oe.0[k]) {
                    furthest_block = Some(self.oe.0[k]);
                    break;
                }
            }
            let furthest_block = match furthest_block {
                None => {
                    let mut e = self.oe.pop();
                    while e != formatting_element {
                        e = self.oe.pop();
                    }
                    self.afe.remove(e);
                    return;
                }
                Some(fb) => fb,
            };

            // Steps 12-13. Find the common ancestor and bookmark node.
            let common_ancestor = self.oe.0[fe_index as usize - 1];
            let mut bookmark = self.afe.index(formatting_element);

            // Step 14. The inner loop. Find the lastNode to reparent.
            let mut last_node = furthest_block;
            let mut node = furthest_block;
            let mut x = self.oe.index(node);
            // Step 14.1.
            let mut j = 0;
            loop {
                // Step 14.2.
                j += 1;
                // Step 14.3.
                x -= 1;
                node = self.oe.0[x as usize];
                // Step 14.4. Go to the next step if node is formatting element.
                if node == formatting_element {
                    break;
                }
                // Step 14.5.
                let ni = self.afe.index(node);
                if j > 3 && ni > -1 {
                    self.afe.remove(node);
                    if ni <= bookmark {
                        bookmark -= 1;
                    }
                    continue;
                }
                // Step 14.6.
                if self.afe.index(node) == -1 {
                    self.oe.remove(node);
                    continue;
                }
                // Step 14.7.
                let clone = self.arena.clone_node(node);
                let ai = self.afe.index(node) as usize;
                self.afe.0[ai] = clone;
                let oi = self.oe.index(node) as usize;
                self.oe.0[oi] = clone;
                node = clone;
                // Step 14.8.
                if last_node == furthest_block {
                    bookmark = self.afe.index(node) + 1;
                }
                // Step 14.9.
                if let Some(par) = self.arena.get(last_node).parent {
                    self.arena.remove_child(par, last_node);
                }
                self.arena.append_child(node, last_node);
                // Step 14.10.
                last_node = node;
            }

            // Step 15. Reparent lastNode to the common ancestor,
            // or for misnested table nodes, to the foster parent.
            if let Some(par) = self.arena.get(last_node).parent {
                self.arena.remove_child(par, last_node);
            }
            let ca_tag = self.arena.get(common_ancestor).data.clone();
            match ca_tag.as_slice() {
                b"table" | b"tbody" | b"tfoot" | b"thead" | b"tr" => {
                    self.foster_parent(last_node);
                }
                _ => {
                    self.arena.append_child(common_ancestor, last_node);
                }
            }

            // Steps 16-18. Reparent nodes from the furthest block's children
            // to a clone of the formatting element.
            let clone = self.arena.clone_node(formatting_element);
            self.arena.reparent_children(clone, furthest_block);
            self.arena.append_child(furthest_block, clone);

            // Step 19. Fix up the list of active formatting elements.
            let old_loc = self.afe.index(formatting_element);
            if old_loc != -1 && old_loc < bookmark {
                bookmark -= 1;
            }
            self.afe.remove(formatting_element);
            self.afe.insert(bookmark as usize, clone);

            // Step 20. Fix up the stack of open elements.
            self.oe.remove(formatting_element);
            let fi = self.oe.index(furthest_block);
            self.oe.insert((fi + 1) as usize, clone);
        }
    }

    /// Port of `inBodyEndTagOther`。
    pub fn in_body_end_tag_other(&mut self, tag_atom: &[u8], tag_name: &[u8]) {
        for i in (0..self.oe.0.len()).rev() {
            let n = self.oe.0[i];
            let nd = self.arena.get(n);
            if nd.data == tag_atom && (tag_atom == tag_name || nd.data == tag_name) {
                self.oe.truncate(i);
                break;
            }
            if is_special_element(&self.arena, n) {
                break;
            }
        }
    }

    /// Section 12.2.6.4.8.
    fn text_im(&mut self) -> bool {
        match self.tok.tt {
            ERROR_TOKEN => {
                self.oe.pop();
            }
            TEXT_TOKEN => {
                let mut d = self.tok.data.clone();
                if let Some(n) = self.oe.top() {
                    let nd = self.arena.get(n);
                    if nd.data == b"textarea" && nd.first_child.is_none() {
                        // Ignore a newline at the start of a <textarea> block.
                        if d.first() == Some(&b'\r') {
                            d.remove(0);
                        }
                        if d.first() == Some(&b'\n') {
                            d.remove(0);
                        }
                    }
                }
                if d.is_empty() {
                    return true;
                }
                self.add_text(&d);
                return true;
            }
            END_TAG_TOKEN => {
                self.oe.pop();
            }
            _ => {}
        }
        self.im = self.original_im.unwrap_or_else(|| {
            panic!("runtime error: invalid memory address or nil pointer dereference")
        });
        self.original_im = None;
        self.tok.tt == END_TAG_TOKEN
    }

    /// Section 12.2.6.4.9.
    fn in_table_im(&mut self) -> bool {
        match self.tok.tt {
            TEXT_TOKEN => {
                self.tok.data = remove_nul(&self.tok.data);
                if let Some(n) = self.oe.top() {
                    let tag = self.arena.get(n).data.clone();
                    if matches!(
                        tag.as_slice(),
                        b"table" | b"tbody" | b"tfoot" | b"thead" | b"tr"
                    ) && trim_ws(&self.tok.data).is_empty()
                    {
                        let d = self.tok.data.clone();
                        self.add_text(&d);
                        return true;
                    }
                }
            }
            START_TAG_TOKEN => {
                match self.tok.data.as_slice() {
                    b"caption" => {
                        self.clear_stack_to_context(Scope::Table);
                        self.afe.0.push(SCOPE_MARKER);
                        self.add_element();
                        self.im = InsertionMode::InCaption;
                        return true;
                    }
                    b"colgroup" => {
                        self.clear_stack_to_context(Scope::Table);
                        self.add_element();
                        self.im = InsertionMode::InColumnGroup;
                        return true;
                    }
                    b"col" => {
                        self.parse_implied_token(START_TAG_TOKEN, b"colgroup");
                        return false;
                    }
                    b"tbody" | b"tfoot" | b"thead" => {
                        self.clear_stack_to_context(Scope::Table);
                        self.add_element();
                        self.im = InsertionMode::InTableBody;
                        return true;
                    }
                    b"td" | b"th" | b"tr" => {
                        self.parse_implied_token(START_TAG_TOKEN, b"tbody");
                        return false;
                    }
                    b"table" => {
                        if self.pop_until(Scope::Table, &[b"table"]) {
                            self.reset_insertion_mode();
                            return false;
                        }
                        return true;
                    }
                    b"style" | b"script" | b"template" => return self.in_head_im(),
                    b"input" => {
                        for t in &self.tok.attrs {
                            if t.key == b"type" && equal_fold_bytes(&t.val, b"hidden") {
                                self.add_element();
                                self.oe.pop();
                                return true;
                            }
                        }
                        // Otherwise drop down to the default action.
                    }
                    b"form" => {
                        if self.oe.contains(&self.arena, b"template") || self.form.is_some() {
                            return true;
                        }
                        self.add_element();
                        self.form = Some(self.oe.pop());
                    }
                    b"select" => {
                        self.reconstruct_active_formatting_elements();
                        if let Some(n) = self.top_of_stack_is_tableish() {
                            self.foster_parenting = true;
                            let _ = n;
                        }
                        self.add_element();
                        self.foster_parenting = false;
                        self.frameset_ok = false;
                        self.im = InsertionMode::InSelectInTable;
                        return true;
                    }
                    _ => {}
                }
            }
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"table" => {
                    if self.pop_until(Scope::Table, &[b"table"]) {
                        self.reset_insertion_mode();
                    }
                    return true;
                }
                b"body" | b"caption" | b"col" | b"colgroup" | b"html" | b"tbody" | b"td"
                | b"tfoot" | b"th" | b"thead" | b"tr" => return true,
                b"template" => return self.in_head_im(),
                _ => {}
            },
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
                return true;
            }
            DOCTYPE_TOKEN => return true,
            ERROR_TOKEN => return self.in_body_im(),
            _ => {}
        }

        self.foster_parenting = true;
        let r = self.in_body_im();
        self.foster_parenting = false;
        r
    }

    /// inTableIM select 分支的辅助：top 是否 table/tbody/tfoot/thead/tr。
    fn top_of_stack_is_tableish(&self) -> Option<usize> {
        let n = self.oe.top()?;
        let tag = self.arena.get(n).data.clone();
        if matches!(
            tag.as_slice(),
            b"table" | b"tbody" | b"tfoot" | b"thead" | b"tr"
        ) {
            Some(n)
        } else {
            None
        }
    }

    /// Section 12.2.6.4.11.
    fn in_caption_im(&mut self) -> bool {
        match self.tok.tt {
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"caption" | b"col" | b"colgroup" | b"tbody" | b"td" | b"tfoot" | b"thead"
                | b"tr" => {
                    if !self.pop_until(Scope::Table, &[b"caption"]) {
                        return true;
                    }
                    self.clear_active_formatting_elements();
                    self.im = InsertionMode::InTable;
                    return false;
                }
                b"select" => {
                    self.reconstruct_active_formatting_elements();
                    self.add_element();
                    self.frameset_ok = false;
                    self.im = InsertionMode::InSelectInTable;
                    return true;
                }
                _ => {}
            },
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"caption" => {
                    if self.pop_until(Scope::Table, &[b"caption"]) {
                        self.clear_active_formatting_elements();
                        self.im = InsertionMode::InTable;
                    }
                    return true;
                }
                b"table" => {
                    if !self.pop_until(Scope::Table, &[b"caption"]) {
                        return true;
                    }
                    self.clear_active_formatting_elements();
                    self.im = InsertionMode::InTable;
                    return false;
                }
                b"body" | b"col" | b"colgroup" | b"html" | b"tbody" | b"td" | b"tfoot" | b"th"
                | b"thead" | b"tr" => return true,
                _ => {}
            },
            _ => {}
        }
        self.in_body_im()
    }

    /// Section 12.2.6.4.12.
    fn in_column_group_im(&mut self) -> bool {
        match self.tok.tt {
            TEXT_TOKEN => {
                let s = trim_left_ws(&self.tok.data);
                if s.len() < self.tok.data.len() {
                    let ws_len = self.tok.data.len() - s.len();
                    let ws = self.tok.data[..ws_len].to_vec();
                    let rest = s.to_vec();
                    self.add_text(&ws);
                    if rest.is_empty() {
                        return true;
                    }
                    self.tok.data = rest;
                }
            }
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
                return true;
            }
            DOCTYPE_TOKEN => return true,
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"html" => return self.in_body_im(),
                b"col" => {
                    self.add_element();
                    self.oe.pop();
                    self.acknowledge_self_closing_tag();
                    return true;
                }
                b"template" => return self.in_head_im(),
                _ => {}
            },
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"colgroup" => {
                    if let Some(n) = self.oe.top()
                        && self.arena.get(n).data == b"colgroup"
                    {
                        self.oe.pop();
                        self.im = InsertionMode::InTable;
                    }
                    return true;
                }
                b"col" => return true,
                b"template" => return self.in_head_im(),
                _ => {}
            },
            ERROR_TOKEN => return self.in_body_im(),
            _ => {}
        }
        if let Some(n) = self.oe.top() {
            if self.arena.get(n).data != b"colgroup" {
                return true;
            }
        } else {
            panic!("runtime error: invalid memory address or nil pointer dereference");
        }
        self.oe.pop();
        self.im = InsertionMode::InTable;
        false
    }

    /// Section 12.2.6.4.13.
    fn in_table_body_im(&mut self) -> bool {
        match self.tok.tt {
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"tr" => {
                    self.clear_stack_to_context(Scope::TableBody);
                    self.add_element();
                    self.im = InsertionMode::InRow;
                    return true;
                }
                b"td" | b"th" => {
                    self.parse_implied_token(START_TAG_TOKEN, b"tr");
                    return false;
                }
                b"caption" | b"col" | b"colgroup" | b"tbody" | b"tfoot" | b"thead" => {
                    if self.pop_until(Scope::Table, &[b"tbody", b"thead", b"tfoot"]) {
                        self.im = InsertionMode::InTable;
                        return false;
                    }
                    return true;
                }
                _ => {}
            },
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"tbody" | b"tfoot" | b"thead" => {
                    let tag = self.tok.data.clone();
                    if self.element_in_scope(Scope::Table, &[&tag]) {
                        self.clear_stack_to_context(Scope::TableBody);
                        self.oe.pop();
                        self.im = InsertionMode::InTable;
                    }
                    return true;
                }
                b"table" => {
                    if self.pop_until(Scope::Table, &[b"tbody", b"thead", b"tfoot"]) {
                        self.im = InsertionMode::InTable;
                        return false;
                    }
                    return true;
                }
                b"body" | b"caption" | b"col" | b"colgroup" | b"html" | b"td" | b"th" | b"tr" => {
                    return true;
                }
                _ => {}
            },
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
                return true;
            }
            _ => {}
        }
        self.in_table_im()
    }

    /// Section 13.2.6.4.14.
    fn in_row_im(&mut self) -> bool {
        match self.tok.tt {
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"td" | b"th" => {
                    self.clear_stack_to_context(Scope::TableRow);
                    self.add_element();
                    self.afe.0.push(SCOPE_MARKER);
                    self.im = InsertionMode::InCell;
                    return true;
                }
                b"caption" | b"col" | b"colgroup" | b"tbody" | b"tfoot" | b"thead" | b"tr" => {
                    if self.element_in_scope(Scope::Table, &[b"tr"]) {
                        self.clear_stack_to_context(Scope::TableRow);
                        self.oe.pop();
                        self.im = InsertionMode::InTableBody;
                        return false;
                    }
                    return true;
                }
                _ => {}
            },
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"tr" => {
                    if self.element_in_scope(Scope::Table, &[b"tr"]) {
                        self.clear_stack_to_context(Scope::TableRow);
                        self.oe.pop();
                        self.im = InsertionMode::InTableBody;
                        return true;
                    }
                    return true;
                }
                b"table" => {
                    if self.element_in_scope(Scope::Table, &[b"tr"]) {
                        self.clear_stack_to_context(Scope::TableRow);
                        self.oe.pop();
                        self.im = InsertionMode::InTableBody;
                        return false;
                    }
                    return true;
                }
                b"tbody" | b"tfoot" | b"thead" => {
                    let tag = self.tok.data.clone();
                    if self.element_in_scope(Scope::Table, &[&tag])
                        && self.element_in_scope(Scope::Table, &[b"tr"])
                    {
                        self.clear_stack_to_context(Scope::TableRow);
                        self.oe.pop();
                        self.im = InsertionMode::InTableBody;
                        return false;
                    }
                    return true;
                }
                b"body" | b"caption" | b"col" | b"colgroup" | b"html" | b"td" | b"th" => {
                    return true;
                }
                _ => {}
            },
            _ => {}
        }
        self.in_table_im()
    }

    /// Section 12.2.6.4.15.
    fn in_cell_im(&mut self) -> bool {
        match self.tok.tt {
            START_TAG_TOKEN => {
                match self.tok.data.as_slice() {
                    b"caption" | b"col" | b"colgroup" | b"tbody" | b"td" | b"tfoot" | b"th"
                    | b"thead" | b"tr" => {
                        if self.pop_until(Scope::Table, &[b"td", b"th"]) {
                            // Close the cell and reprocess.
                            self.clear_active_formatting_elements();
                            self.im = InsertionMode::InRow;
                            return false;
                        }
                        return true;
                    }
                    b"select" => {
                        self.reconstruct_active_formatting_elements();
                        self.add_element();
                        self.frameset_ok = false;
                        self.im = InsertionMode::InSelectInTable;
                        return true;
                    }
                    _ => {}
                }
            }
            END_TAG_TOKEN => {
                match self.tok.data.as_slice() {
                    b"td" | b"th" => {
                        let tag = self.tok.data.clone();
                        if !self.pop_until(Scope::Table, &[&tag]) {
                            return true;
                        }
                        self.clear_active_formatting_elements();
                        self.im = InsertionMode::InRow;
                        return true;
                    }
                    b"body" | b"caption" | b"col" | b"colgroup" | b"html" => return true,
                    b"table" | b"tbody" | b"tfoot" | b"thead" | b"tr" => {
                        let tag = self.tok.data.clone();
                        if !self.element_in_scope(Scope::Table, &[&tag]) {
                            return true;
                        }
                        // Close the cell and reprocess.
                        if self.pop_until(Scope::Table, &[b"td", b"th"]) {
                            self.clear_active_formatting_elements();
                        }
                        self.im = InsertionMode::InRow;
                        return false;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        self.in_body_im()
    }

    /// Section 12.2.6.4.16.
    fn in_select_im(&mut self) -> bool {
        match self.tok.tt {
            TEXT_TOKEN => {
                let d = remove_nul(&self.tok.data);
                self.add_text(&d);
            }
            START_TAG_TOKEN => {
                match self.tok.data.as_slice() {
                    b"html" => return self.in_body_im(),
                    b"option" => {
                        if let Some(n) = self.oe.top()
                            && self.arena.get(n).data == b"option"
                        {
                            self.oe.pop();
                        }
                        self.add_element();
                    }
                    b"optgroup" => {
                        if let Some(n) = self.oe.top()
                            && self.arena.get(n).data == b"option"
                        {
                            self.oe.pop();
                        }
                        if let Some(n) = self.oe.top()
                            && self.arena.get(n).data == b"optgroup"
                        {
                            self.oe.pop();
                        }
                        self.add_element();
                    }
                    b"select" => {
                        if !self.pop_until(Scope::Select, &[b"select"]) {
                            return true;
                        }
                        self.reset_insertion_mode();
                    }
                    b"input" | b"keygen" | b"textarea" => {
                        if self.element_in_scope(Scope::Select, &[b"select"]) {
                            self.parse_implied_token(END_TAG_TOKEN, b"select");
                            return false;
                        }
                        // In order to properly ignore <textarea>, we need to change the tokenizer mode.
                        self.tokenizer.raw_tag = String::new();
                        return true;
                    }
                    b"script" | b"template" => return self.in_head_im(),
                    b"iframe" | b"noembed" | b"noframes" | b"noscript" | b"plaintext"
                    | b"style" | b"title" | b"xmp" => {
                        self.tokenizer.raw_tag = String::new();
                        return true;
                    }
                    _ => {}
                }
            }
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"option" => {
                    if let Some(n) = self.oe.top()
                        && self.arena.get(n).data == b"option"
                    {
                        self.oe.pop();
                    }
                }
                b"optgroup" => {
                    let mut i = self.oe.0.len() - 1;
                    if self.arena.get(self.oe.0[i]).data == b"option" {
                        i -= 1;
                    }
                    if self.arena.get(self.oe.0[i]).data == b"optgroup" {
                        self.oe.truncate(i);
                    }
                }
                b"select" => {
                    if !self.pop_until(Scope::Select, &[b"select"]) {
                        return true;
                    }
                    self.reset_insertion_mode();
                }
                b"template" => return self.in_head_im(),
                _ => {}
            },
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
            }
            DOCTYPE_TOKEN => return true,
            ERROR_TOKEN => return self.in_body_im(),
            _ => {}
        }
        true
    }

    /// Section 12.2.6.4.17.
    fn in_select_in_table_im(&mut self) -> bool {
        if self.tok.tt == START_TAG_TOKEN || self.tok.tt == END_TAG_TOKEN {
            match self.tok.data.as_slice() {
                b"caption" | b"table" | b"tbody" | b"tfoot" | b"thead" | b"tr" | b"td" | b"th" => {
                    if self.tok.tt == END_TAG_TOKEN
                        && !self.element_in_scope(Scope::Table, &[&self.tok.data])
                    {
                        return true;
                    }
                    for i in (0..self.oe.0.len()).rev() {
                        if self.arena.get(self.oe.0[i]).data == b"select" {
                            self.oe.truncate(i);
                            break;
                        }
                    }
                    self.reset_insertion_mode();
                    return false;
                }
                _ => {}
            }
        }
        self.in_select_im()
    }

    /// Section 12.2.6.4.18.
    fn in_template_im(&mut self) -> bool {
        match self.tok.tt {
            TEXT_TOKEN | COMMENT_TOKEN | DOCTYPE_TOKEN => return self.in_body_im(),
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"base" | b"basefont" | b"bgsound" | b"link" | b"meta" | b"noframes"
                | b"script" | b"style" | b"template" | b"title" => return self.in_head_im(),
                b"caption" | b"colgroup" | b"tbody" | b"tfoot" | b"thead" => {
                    self.template_stack.pop();
                    self.template_stack.push(InsertionMode::InTable);
                    self.im = InsertionMode::InTable;
                    return false;
                }
                b"col" => {
                    self.template_stack.pop();
                    self.template_stack.push(InsertionMode::InColumnGroup);
                    self.im = InsertionMode::InColumnGroup;
                    return false;
                }
                b"tr" => {
                    self.template_stack.pop();
                    self.template_stack.push(InsertionMode::InTableBody);
                    self.im = InsertionMode::InTableBody;
                    return false;
                }
                b"td" | b"th" => {
                    self.template_stack.pop();
                    self.template_stack.push(InsertionMode::InRow);
                    self.im = InsertionMode::InRow;
                    return false;
                }
                _ => {
                    self.template_stack.pop();
                    self.template_stack.push(InsertionMode::InBody);
                    self.im = InsertionMode::InBody;
                    return false;
                }
            },
            END_TAG_TOKEN => match self.tok.data.as_slice() {
                b"template" => return self.in_head_im(),
                _ => return true,
            },
            ERROR_TOKEN => {
                if !self.oe.contains(&self.arena, b"template") {
                    return true;
                }
                self.generate_implied_end_tags(&[]);
                for i in (0..self.oe.0.len()).rev() {
                    let n = self.oe.0[i];
                    let nd = self.arena.get(n);
                    if nd.namespace.is_empty() && nd.data == b"template" {
                        self.oe.truncate(i);
                        break;
                    }
                }
                self.clear_active_formatting_elements();
                self.template_stack.pop();
                self.reset_insertion_mode();
                return false;
            }
            _ => {} // Ignore the token.
        }
        false
    }

    /// Section 12.2.6.4.19.
    fn after_body_im(&mut self) -> bool {
        match self.tok.tt {
            ERROR_TOKEN => return true,
            TEXT_TOKEN => {
                let s = trim_left_ws(&self.tok.data);
                if s.is_empty() {
                    return self.in_body_im();
                }
            }
            START_TAG_TOKEN => {
                if self.tok.data == b"html" {
                    return self.in_body_im();
                }
            }
            END_TAG_TOKEN => {
                if self.tok.data == b"html" {
                    if !self.fragment {
                        self.im = InsertionMode::AfterAfterBody;
                    }
                    return true;
                }
            }
            COMMENT_TOKEN => {
                // The comment is attached to the <html> element.
                if self.oe.0.is_empty() || self.arena.get(self.oe.0[0]).data != b"html" {
                    panic!(
                        "html: bad parser state: <html> element not found, in the after-body insertion mode"
                    );
                }
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                let html = self.oe.0[0];
                self.arena.append_child(html, n);
                return true;
            }
            _ => {}
        }
        self.im = InsertionMode::InBody;
        false
    }

    /// Section 12.2.6.4.20.
    fn in_frameset_im(&mut self) -> bool {
        match self.tok.tt {
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
            }
            TEXT_TOKEN => {
                // Ignore all text but whitespace.
                let s: Vec<u8> = self
                    .tok
                    .data
                    .iter()
                    .copied()
                    .filter(|&c| matches!(c, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r'))
                    .collect();
                if !s.is_empty() {
                    self.add_text(&s);
                }
            }
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"html" => return self.in_body_im(),
                b"frameset" => {
                    self.add_element();
                }
                b"frame" => {
                    self.add_element();
                    self.oe.pop();
                    self.acknowledge_self_closing_tag();
                }
                b"noframes" => return self.in_head_im(),
                _ => {}
            },
            END_TAG_TOKEN
                if self.tok.data == b"frameset"
                    && self.arena.get(self.oe.top().unwrap()).data != b"html" =>
            {
                self.oe.pop();
                if self.arena.get(self.oe.top().unwrap()).data != b"frameset" {
                    self.im = InsertionMode::AfterFrameset;
                    return true;
                }
            }
            _ => {} // Ignore the token.
        }
        true
    }

    /// Section 12.2.6.4.21.
    fn after_frameset_im(&mut self) -> bool {
        match self.tok.tt {
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                self.add_child(n);
            }
            TEXT_TOKEN => {
                let s: Vec<u8> = self
                    .tok
                    .data
                    .iter()
                    .copied()
                    .filter(|&c| matches!(c, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r'))
                    .collect();
                if !s.is_empty() {
                    self.add_text(&s);
                }
            }
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"html" => return self.in_body_im(),
                b"noframes" => return self.in_head_im(),
                _ => {}
            },
            END_TAG_TOKEN if self.tok.data == b"html" => {
                self.im = InsertionMode::AfterAfterFrameset;
                return true;
            }
            _ => {} // Ignore the token.
        }
        true
    }

    /// Section 12.2.6.4.22.
    fn after_after_body_im(&mut self) -> bool {
        match self.tok.tt {
            ERROR_TOKEN => return true,
            TEXT_TOKEN => {
                let s = trim_left_ws(&self.tok.data);
                if s.is_empty() {
                    return self.in_body_im();
                }
            }
            START_TAG_TOKEN => {
                if self.tok.data == b"html" {
                    return self.in_body_im();
                }
            }
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                let doc = self.doc;
                self.arena.append_child(doc, n);
                return true;
            }
            DOCTYPE_TOKEN => return self.in_body_im(),
            _ => {}
        }
        self.im = InsertionMode::InBody;
        false
    }

    /// Section 12.2.6.4.23.
    fn after_after_frameset_im(&mut self) -> bool {
        match self.tok.tt {
            COMMENT_TOKEN => {
                let n = self
                    .arena
                    .alloc(NodeData::new(COMMENT_NODE, self.tok.data.clone()));
                let doc = self.doc;
                self.arena.append_child(doc, n);
            }
            TEXT_TOKEN => {
                let s: Vec<u8> = self
                    .tok
                    .data
                    .iter()
                    .copied()
                    .filter(|&c| matches!(c, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r'))
                    .collect();
                if !s.is_empty() {
                    self.tok.data = s;
                    return self.in_body_im();
                }
            }
            START_TAG_TOKEN => match self.tok.data.as_slice() {
                b"html" => return self.in_body_im(),
                b"noframes" => return self.in_head_im(),
                _ => {}
            },
            DOCTYPE_TOKEN => return self.in_body_im(),
            _ => {} // Ignore the token.
        }
        true
    }
}

/// Port of `iter.go Descendants`：深度优先先序遍历。
pub fn descendants(arena: &Arena, n: usize, out: &mut Vec<usize>) {
    let mut c = arena.get(n).first_child;
    while let Some(ci) = c {
        out.push(ci);
        descendants(arena, ci, out);
        c = arena.get(ci).next_sibling;
    }
}

/// Port of `ParseWithOptions`：整棵树解析（panic 由调用方 catch_unwind 转 Err）。
pub fn parse_with_options(input: Vec<u8>, scripting: bool) -> Result<Parser, String> {
    let mut p = Parser::new(input, "", scripting, false);
    p.parse()?;
    Ok(p)
}

/// Port of `ParseFragmentWithOptions`：返回 (parser, 结果节点列表)。
pub fn parse_fragment_with_options(
    input: Vec<u8>,
    context_tag: &str,
    scripting: bool,
) -> Result<(Parser, Vec<usize>), String> {
    let mut p = Parser::new(input, context_tag, scripting, true);
    let context: Option<usize> = if !context_tag.is_empty() {
        let mut nd = NodeData::new(ELEMENT_NODE, context_tag.as_bytes().to_vec());
        // 与 Go 一致：DataAtom = a.Lookup(tag)（未知标签为 0，此处以空 namespace 承载）。
        nd.namespace = String::new();
        Some(p.arena.alloc(nd))
    } else {
        None
    };
    p.context = context;

    // Go: if context != nil && context.Namespace != "" { NewTokenizer } else { NewTokenizerFragment }。
    // 本移植的 context.Namespace 恒为 ""，恒走 NewTokenizerFragment（构造时已按 context_tag 初始化）。

    let root = p.arena.alloc(NodeData::new(ELEMENT_NODE, b"html".to_vec()));
    let doc = p.doc;
    p.arena.append_child(doc, root);
    p.oe = NodeStack(vec![root]);
    if let Some(ctx) = context
        && p.arena.get(ctx).data == b"template"
    {
        p.template_stack.push(InsertionMode::InTemplate);
    }
    p.reset_insertion_mode();

    if let Some(mut n) = context {
        loop {
            let nd = p.arena.get(n);
            if nd.ntype == ELEMENT_NODE && nd.data == b"form" {
                p.form = Some(n);
                break;
            }
            match nd.parent {
                Some(par) => n = par,
                None => break,
            }
        }
    }

    p.parse()?;

    let parent = if context.is_some() { root } else { doc };
    let mut result = Vec::new();
    let mut c = p.arena.get(parent).first_child;
    while let Some(ci) = c {
        let next = p.arena.get(ci).next_sibling;
        p.arena.remove_child(parent, ci);
        result.push(ci);
        c = next;
    }
    Ok((p, result))
}

// ---- 导出包装（与 Go 包装 portapi_html_parser.go 输出一致） ----

/// Go recover() 得到的 panic 值转消息（String/&str，与 fmt.Errorf("%s", panicErr) 一致）。
fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".to_string())
}

/// 静默 panic 输出：catch_unwind 捕获的 panic 不打印到 stderr。
fn silence_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|_| {}));
    });
}

/// 解析整棵树（panic → Err），供各导出共用。
fn parse_tree_catched(s: &str, scripting: bool) -> Result<Parser, String> {
    silence_panic_hook();
    let input = s.as_bytes().to_vec();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        parse_with_options(input, scripting)
    }))
    .unwrap_or_else(|payload| Err(panic_message(payload)))
}

/// Port of `PortHtmlParseRender`：ParseWithOptions + Render，输出 {"html":...,"err":...}。
pub fn port_html_parse_render(s: String, scripting: bool) -> Result<String, String> {
    let mut out = String::from("{\"html\":");
    match parse_tree_catched(&s, scripting) {
        Err(e) => {
            out.push_str(&go_quote(""));
            out.push_str(&format!(",\"err\":{}}}", go_quote(&e)));
        }
        Ok(p) => match render(&p.arena, p.doc) {
            Err(e) => {
                out.push_str(&go_quote(""));
                out.push_str(&format!(",\"err\":{}}}", go_quote(&e)));
            }
            Ok(html) => {
                out.push_str(&go_quote(&go_lossy(&html)));
                out.push_str(&format!(",\"err\":{}}}", go_quote("")));
            }
        },
    }
    Ok(out)
}

/// 树节点结构化输出（对齐 Go portTreeNode：ns/attrs/children 空时省略）。
fn write_tree(out: &mut String, arena: &Arena, n: usize) {
    let nd = arena.get(n);
    out.push_str(&format!(
        "{{\"type\":{},\"data\":{}",
        nd.ntype,
        go_quote(&go_lossy(&nd.data))
    ));
    if !nd.namespace.is_empty() {
        out.push_str(&format!(",\"ns\":{}", go_quote(&nd.namespace)));
    }
    if !nd.attrs.is_empty() {
        out.push_str(",\"attrs\":[");
        for (i, a) in nd.attrs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "[{},{},{}]",
                go_quote(&a.namespace),
                go_quote(&go_lossy(&a.key)),
                go_quote(&go_lossy(&a.val))
            ));
        }
        out.push(']');
    }
    if let Some(c) = nd.first_child {
        out.push_str(",\"children\":[");
        let mut first = true;
        let mut cur = Some(c);
        while let Some(ci) = cur {
            if !first {
                out.push(',');
            }
            first = false;
            write_tree(out, arena, ci);
            cur = arena.get(ci).next_sibling;
        }
        out.push(']');
    }
    out.push('}');
}

/// Port of `PortHtmlParseTree`：输出整棵节点树的结构 JSON {"tree":...,"err":...}。
pub fn port_html_parse_tree(s: String, scripting: bool) -> Result<String, String> {
    let mut out = String::from("{\"tree\":");
    match parse_tree_catched(&s, scripting) {
        Err(e) => {
            out.push_str("null");
            out.push_str(&format!(",\"err\":{}}}", go_quote(&e)));
        }
        Ok(p) => {
            write_tree(&mut out, &p.arena, p.doc);
            out.push_str(&format!(",\"err\":{}}}", go_quote("")));
        }
    }
    Ok(out)
}

/// Port of `PortHtmlParseFragmentRender`：逐根 Render，输出 {"htmls":...,"err":...}。
pub fn port_html_parse_fragment_render(
    s: String,
    context_tag: String,
    scripting: bool,
) -> Result<String, String> {
    silence_panic_hook();
    let mut out = String::from("{\"htmls\":");
    let input = s.as_bytes().to_vec();
    let ctx = context_tag.clone();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        parse_fragment_with_options(input, &ctx, scripting)
    }))
    .unwrap_or_else(|payload| Err(panic_message(payload)));
    match result {
        Err(e) => {
            out.push_str("null");
            out.push_str(&format!(",\"err\":{}}}", go_quote(&e)));
        }
        Ok((p, nodes)) => {
            // Go 的 out.Htmls 为 nil 时 json.Marshal 输出 null。
            let mut items = String::new();
            let mut err = String::new();
            for (i, &n) in nodes.iter().enumerate() {
                match render(&p.arena, n) {
                    Err(e) => {
                        err = e;
                        break;
                    }
                    Ok(html) => {
                        if i > 0 {
                            items.push(',');
                        }
                        items.push_str(&go_quote(&go_lossy(&html)));
                    }
                }
            }
            if items.is_empty() {
                out.push_str("null");
            } else {
                out.push('[');
                out.push_str(&items);
                out.push(']');
            }
            out.push_str(&format!(",\"err\":{}}}", go_quote(&err)));
        }
    }
    Ok(out)
}

/// Port of `PortHtmlIterate`：Descendants 深度优先先序遍历，输出 {"seq":...,"err":...}。
pub fn port_html_iterate(s: String, scripting: bool) -> Result<String, String> {
    let mut out = String::from("{\"seq\":");
    match parse_tree_catched(&s, scripting) {
        Err(e) => {
            out.push_str("null");
            out.push_str(&format!(",\"err\":{}}}", go_quote(&e)));
        }
        Ok(p) => {
            let mut seq = Vec::new();
            descendants(&p.arena, p.doc, &mut seq);
            out.push('[');
            for (i, &n) in seq.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let nd = p.arena.get(n);
                out.push_str(&format!(
                    "{{\"type\":{},\"data\":{}",
                    nd.ntype,
                    go_quote(&go_lossy(&nd.data))
                ));
                if !nd.namespace.is_empty() {
                    out.push_str(&format!(",\"ns\":{}", go_quote(&nd.namespace)));
                }
                out.push('}');
            }
            out.push(']');
            out.push_str(&format!(",\"err\":{}}}", go_quote("")));
        }
    }
    Ok(out)
}
