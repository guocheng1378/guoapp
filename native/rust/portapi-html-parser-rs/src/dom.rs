//! Port of `x/net/html` 的 node.go（节点与栈）与 const.go 的 isSpecialElementMap。
//!
//! Go 用指针互链的 Node；Rust 侧用 arena（Vec<NodeData>）+ 索引承载，
//! 节点身份比较（==）对应索引比较，scopeMarker 是固定索引 0 的单例。

/// 节点类型，数值与 Go iota 一致（用于 JSON 输出）。
pub type NodeType = i32;
pub const ERROR_NODE: NodeType = 0;
pub const TEXT_NODE: NodeType = 1;
pub const DOCUMENT_NODE: NodeType = 2;
pub const ELEMENT_NODE: NodeType = 3;
pub const COMMENT_NODE: NodeType = 4;
pub const DOCTYPE_NODE: NodeType = 5;
pub const RAW_NODE: NodeType = 6;
pub const SCOPE_MARKER_NODE: NodeType = 7;

/// 固定索引：scopeMarker 单例（Go 的包级 var scopeMarker）。
pub const SCOPE_MARKER: usize = 0;

#[derive(Clone)]
pub struct Attribute {
    pub namespace: String,
    pub key: Vec<u8>,
    pub val: Vec<u8>,
}

#[derive(Clone)]
pub struct NodeData {
    pub parent: Option<usize>,
    pub first_child: Option<usize>,
    pub last_child: Option<usize>,
    pub prev_sibling: Option<usize>,
    pub next_sibling: Option<usize>,
    pub ntype: NodeType,
    /// 元素为标签名、文本为内容；字节承载，输出时经 go_lossy。
    pub data: Vec<u8>,
    /// 仅 "" / "math" / "svg"。
    pub namespace: String,
    pub attrs: Vec<Attribute>,
}

impl NodeData {
    pub fn new(ntype: NodeType, data: Vec<u8>) -> Self {
        NodeData {
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            ntype,
            data,
            namespace: String::new(),
            attrs: Vec::new(),
        }
    }
}

/// 节点 arena；索引即节点身份。
#[derive(Default)]
pub struct Arena {
    nodes: Vec<NodeData>,
}

impl Arena {
    pub fn with_scope_marker() -> Self {
        let mut a = Arena::default();
        // 索引 0：scopeMarker 单例。
        a.nodes.push(NodeData::new(SCOPE_MARKER_NODE, Vec::new()));
        a
    }

    pub fn alloc(&mut self, n: NodeData) -> usize {
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    pub fn get(&self, i: usize) -> &NodeData {
        &self.nodes[i]
    }

    pub fn get_mut(&mut self, i: usize) -> &mut NodeData {
        &mut self.nodes[i]
    }

    /// Port of `Node.InsertBefore`。
    pub fn insert_before(&mut self, n: usize, new_child: usize, old_child: Option<usize>) {
        if self.get(new_child).parent.is_some()
            || self.get(new_child).prev_sibling.is_some()
            || self.get(new_child).next_sibling.is_some()
        {
            panic!("html: InsertBefore called for an attached child Node");
        }
        let (prev, next) = match old_child {
            Some(oc) => (self.get(oc).prev_sibling, Some(oc)),
            None => (self.get(n).last_child, None),
        };
        if let Some(p) = prev {
            self.get_mut(p).next_sibling = Some(new_child);
        } else {
            self.get_mut(n).first_child = Some(new_child);
        }
        if let Some(nx) = next {
            self.get_mut(nx).prev_sibling = Some(new_child);
        } else {
            self.get_mut(n).last_child = Some(new_child);
        }
        let c = self.get_mut(new_child);
        c.parent = Some(n);
        c.prev_sibling = prev;
        c.next_sibling = next;
    }

    /// Port of `Node.AppendChild`。
    pub fn append_child(&mut self, n: usize, c: usize) {
        if self.get(c).parent.is_some()
            || self.get(c).prev_sibling.is_some()
            || self.get(c).next_sibling.is_some()
        {
            panic!("html: AppendChild called for an attached child Node");
        }
        let last = self.get(n).last_child;
        if let Some(l) = last {
            self.get_mut(l).next_sibling = Some(c);
        } else {
            self.get_mut(n).first_child = Some(c);
        }
        self.get_mut(n).last_child = Some(c);
        let cd = self.get_mut(c);
        cd.parent = Some(n);
        cd.prev_sibling = last;
    }

    /// Port of `Node.RemoveChild`。
    pub fn remove_child(&mut self, n: usize, c: usize) {
        if self.get(c).parent != Some(n) {
            panic!("html: RemoveChild called for a non-child Node");
        }
        if self.get(n).first_child == Some(c) {
            let next = self.get(c).next_sibling;
            self.get_mut(n).first_child = next;
        }
        if let Some(next) = self.get(c).next_sibling {
            let prev = self.get(c).prev_sibling;
            self.get_mut(next).prev_sibling = prev;
        }
        if self.get(n).last_child == Some(c) {
            let prev = self.get(c).prev_sibling;
            self.get_mut(n).last_child = prev;
        }
        if let Some(prev) = self.get(c).prev_sibling {
            let next = self.get(c).next_sibling;
            self.get_mut(prev).next_sibling = next;
        }
        let cd = self.get_mut(c);
        cd.parent = None;
        cd.prev_sibling = None;
        cd.next_sibling = None;
    }

    /// Port of `reparentChildren`：把 src 的全部子节点移交给 dst。
    pub fn reparent_children(&mut self, dst: usize, src: usize) {
        loop {
            let child = self.get(src).first_child;
            match child {
                None => break,
                Some(c) => {
                    self.remove_child(src, c);
                    self.append_child(dst, c);
                }
            }
        }
    }

    /// Port of `Node.clone`：克隆不含父子兄弟链接。
    pub fn clone_node(&mut self, n: usize) -> usize {
        let mut m = NodeData::new(self.get(n).ntype, self.get(n).data.clone());
        m.attrs = self.get(n).attrs.clone();
        self.alloc(m)
    }
}

/// Port of `nodeStack`（元素为 arena 索引）。
#[derive(Default, Clone)]
pub struct NodeStack(pub Vec<usize>);

impl NodeStack {
    /// pop：空栈时对齐 Go 的 index out of range [-1] panic。
    pub fn pop(&mut self) -> usize {
        match self.0.pop() {
            Some(n) => n,
            None => panic!("runtime error: index out of range [-1]"),
        }
    }

    pub fn top(&self) -> Option<usize> {
        self.0.last().copied()
    }

    /// index：栈顶方向首个身份相等的节点下标，无则 -1。
    pub fn index(&self, n: usize) -> i64 {
        for i in (0..self.0.len()).rev() {
            if self.0[i] == n {
                return i as i64;
            }
        }
        -1
    }

    /// contains：DataAtom == a 且 Namespace == ""（此处以标签名字节比较）。
    pub fn contains(&self, arena: &Arena, tag: &[u8]) -> bool {
        self.0
            .iter()
            .any(|&n| arena.get(n).data == tag && arena.get(n).namespace.is_empty())
    }

    /// insert：在 i 处插入节点。
    pub fn insert(&mut self, i: usize, n: usize) {
        self.0.insert(i, n);
    }

    /// remove：按身份移除，不存在则无操作。
    pub fn remove(&mut self, n: usize) {
        let i = self.index(n);
        if i == -1 {
            return;
        }
        self.0.remove(i as usize);
    }

    /// Go 的 p.oe = p.oe[:i] 截断。
    pub fn truncate(&mut self, i: usize) {
        self.0.truncate(i);
    }
}

// ---- const.go：特殊元素表 ----

/// const.go isSpecialElementMap（字节序排序，供二分查找）。
const SPECIAL_ELEMENTS: &[&[u8]] = &[
    b"address",
    b"applet",
    b"area",
    b"article",
    b"aside",
    b"base",
    b"basefont",
    b"bgsound",
    b"blockquote",
    b"body",
    b"br",
    b"button",
    b"caption",
    b"center",
    b"col",
    b"colgroup",
    b"dd",
    b"details",
    b"dir",
    b"div",
    b"dl",
    b"dt",
    b"embed",
    b"fieldset",
    b"figcaption",
    b"figure",
    b"footer",
    b"form",
    b"frame",
    b"frameset",
    b"h1",
    b"h2",
    b"h3",
    b"h4",
    b"h5",
    b"h6",
    b"head",
    b"header",
    b"hgroup",
    b"hr",
    b"html",
    b"iframe",
    b"img",
    b"input",
    b"keygen",
    b"li",
    b"link",
    b"listing",
    b"main",
    b"marquee",
    b"menu",
    b"meta",
    b"nav",
    b"noembed",
    b"noframes",
    b"noscript",
    b"object",
    b"ol",
    b"p",
    b"param",
    b"plaintext",
    b"pre",
    b"script",
    b"section",
    b"select",
    b"source",
    b"style",
    b"summary",
    b"table",
    b"tbody",
    b"td",
    b"template",
    b"textarea",
    b"tfoot",
    b"th",
    b"thead",
    b"title",
    b"tr",
    b"track",
    b"ul",
    b"wbr",
    b"xmp",
];

/// Port of `isSpecialElement`。
pub fn is_special_element(arena: &Arena, element: usize) -> bool {
    let e = arena.get(element);
    match e.namespace.as_str() {
        "" | "html" => SPECIAL_ELEMENTS.binary_search(&e.data.as_slice()).is_ok(),
        "math" => matches!(
            e.data.as_slice(),
            b"mi" | b"mo" | b"mn" | b"ms" | b"mtext" | b"annotation-xml"
        ),
        "svg" => matches!(e.data.as_slice(), b"foreignObject" | b"desc" | b"title"),
        _ => false,
    }
}
