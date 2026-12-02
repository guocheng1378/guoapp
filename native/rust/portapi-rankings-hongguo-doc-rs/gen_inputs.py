#!/usr/bin/env python3
"""生成第 40 单元定向用例：红果榜单文档回退（portapi-rankings-hongguo-doc-rs）。"""
import json, html

cases = []
def add(fn, *args):
    cases.append({"fn": fn, "args": list(args)})

# ============ 红果 URLPage / DramaID ============

for addr in ["https://hongguoduanju.com/rank/hot-drama", "https://hongguoduanju.com/rank/hot-drama/",
             "https://hongguoduanju.com/rank/hot-drama?page=2", "https://hongguoduanju.com/rank/hot-drama?page=500",
             "https://hongguoduanju.com/rank/hot-drama?page=501", "https://hongguoduanju.com/rank/hot-drama?page=0",
             "https://hongguoduanju.com/rank/hot-drama?page=-1", "https://hongguoduanju.com/rank/hot-drama?page=abc",
             "https://hongguoduanju.com/rank/hot-drama?page=1.5", "https://hongguoduanju.com/rank/hot-drama?page=+3",
             "https://hongguoduanju.com/rank/hot-drama?page=99999999999999999999",
             "https://hongguoduanju.com/rank/hot-drama?page=", "https://hongguoduanju.com/rank/hot-drama?page=2;evil",
             "https://hongguoduanju.com/rank/hot-drama?PAGE=2", "https://hongguoduanju.com/rank/hot-drama?a=1&page=3&page=4",
             "https://hongguoduanju.com/rank/hot-drama?page=%32", "https://hongguoduanju.com/rank/hot-drama?page=2%ZZ",
             "https://hongguoduanju.com/rank/hot-drama?pag%65=2", "https://www.hongguoduanju.com/rank/hot-drama?page=3",
             "https://hongguoduanju.com:443/rank/hot-drama", "https://hongguoduanju.com./rank/hot-drama",
             "HTTP://HONGGUODUANJU.Com/rank/hot-drama", "//hongguoduanju.com/rank/hot-drama",
             "/rank/hot-drama", "/rank/hot-drama?page=7", "/rank/other", "/rank/hot-drama/x",
             "/rank%2Fhot-drama", "/rank/hot%2Ddrama", "https://user:pass@hongguoduanju.com/rank/hot-drama",
             "https://evil.com/rank/hot-drama", "https://[::1]:8080/rank/hot-drama",
             "https://hongguoduanju.com/rank/hot-drama#frag", "://bad", "",
             "https://hongguoduanju.com/rank/hot-drama?page=9223372036854775807",
             "https://hongguoduanju.com/rank/hot-drama?page=-9223372036854775809"]:
    add("PortHongguoRankingURLPage", addr, "hot-drama")

for addr in ["https://hongguoduanju.com/detail?series_id=123", "/detail?series_id=456",
             "https://www.hongguoduanju.com/detail?series_id=0123",
             "https://hongguoduanju.com/detail?series_id=abc", "https://hongguoduanju.com/detail",
             "https://hongguoduanju.com/detail?series_id=", "https://hongguoduanju.com/detail?series_id=1&x=2",
             "https://hongguoduanju.com/detail/?series_id=1", "https://hongguoduanju.com/details?series_id=1",
             "https://evil.com/detail?series_id=1", "/detail?series_id=" + "9" * 32,
             "/detail?series_id=" + "9" * 33, "https://user@hongguoduanju.com/detail?series_id=1",
             "https://hongguoduanju.com/detail?series%5Fid=1", "https://hongguoduanju.com/detail?series_id=%31",
             "https://hongguoduanju.com/detail?series_id=1;evil", "/detail?SERIES_ID=1",
             "https://hongguoduanju.com/detail?series_id=-5", "https://hongguoduanju.com/detail#series_id=1"]:
    add("PortHongguoRankingDramaID", addr)

# ============ 红果总派发（文档回退） ============

PATH = "hot-drama"
UPSTREAM = "hongguo"

def loader_script(path=PATH, page=1, updated="10月1日更新", with_content=False):
    """router data：仅 loader 元数据（无 content）→ JSON 路径 found=false。"""
    key = f"rank_{path}/page"
    loader = {"rankKey": UPSTREAM if path == PATH else "real", "pageNum": page}
    if updated is not None:
        loader["updatedText"] = updated
    if with_content:
        loader["content"] = {}
    return '<script>window._ROUTER_DATA={"loaderData":{"' + key + '":' + json.dumps(loader, ensure_ascii=False) + '}}}</script>'

def canonical_html(path=PATH, page=1, rel=True):
    href = f"https://hongguoduanju.com/rank/{path}" + (f"?page={page}" if page > 1 else "")
    rel_attr = ' rel="canonical"' if rel else ""
    return f'<link{rel_attr} href="{href}">'

def nav_html(page=1, path=PATH, next_page=None, current_text=None, extra_links=None):
    """榜单分页 nav：aria-current 节点 + 可选 next 链接。"""
    inner = f'<span aria-current="page">{current_text if current_text is not None else page}</span>'
    if next_page is not None:
        href = f"https://hongguoduanju.com/rank/{path}?page={next_page}"
        inner += f'<a href="{href}" rel="next">下一页</a>'
    if extra_links:
        inner += extra_links
    return f'<nav aria-label="榜单分页">{inner}</nav>'

def article_html(series_id="123", title="剧名", rank_text="1", heading="h2",
                 cover="https://p3-sign.douyinpic.com/img/x.jpeg", heat="12.3万热度",
                 score="评分9.0", tags=("剧情", "成长"), desc="这是一段简介",
                 label_prefix="rank-title-"):
    label = f"{label_prefix}{series_id}"
    img = f'<img src="{cover}">' if cover is not None else ""
    tag_html = "".join(f"<span>{t}</span>" for t in tags)
    parts = [f'<article aria-labelledby="{label}">']
    parts.append(f'<a href="https://hongguoduanju.com/detail?series_id={series_id}" aria-label="查看第{rank_text}名">'
                 f'{img}<span>{rank_text}</span></a>')
    parts.append(f'<a href="https://hongguoduanju.com/detail?series_id={series_id}">'
                 f'<{heading} id="{label}">{title}</{heading}></a>')
    if heat is not None:
        parts.append(f"<span>{heat}</span>")
    if score is not None:
        parts.append(f"<span>{score}</span>")
    if tag_html:
        parts.append(f"<p>{tag_html}</p>")
    if desc is not None:
        parts.append(f"<p>{desc}</p>")
    parts.append("</article>")
    return "".join(parts)

def ol_html(articles):
    return '<ol aria-label="热播榜">' + "".join(articles) + "</ol>"

def jsonld_script(items, url=None, ty="ItemList", raw=None):
    if raw is not None:
        return f'<script type="application/ld+json">{raw}</script>'
    obj = {"@type": ty, "url": url or f"https://hongguoduanju.com/rank/{PATH}?page=1",
           "itemListElement": items}
    return f'<script type="application/ld+json">{json.dumps(obj, ensure_ascii=False)}</script>'

def ld_item(pos, name, sid):
    return {"position": pos, "name": name, "url": f"https://hongguoduanju.com/detail?series_id={sid}"}

# —— JSONLD 成功路径（无 ol）——
body = canonical_html() + nav_html() + jsonld_script(
    [ld_item(1, "剧A", "111"), ld_item(2, "剧B ", "222")])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# JSONLD：相对 URL / 名字带转义
body = canonical_html() + nav_html() + jsonld_script(
    [ld_item(1, '剧 "甲" & <乙>', "111"), {"position": 2, "name": "剧C", "url": "/detail?series_id=333"}])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# JSONLD：@type 不匹配 → 回退 ol
body = (canonical_html() + nav_html() + jsonld_script([ld_item(1, "剧A", "111")], ty="BreadcrumbList")
        + ol_html([article_html()]))
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# JSONLD：url 页码不匹配 → 回退 ol
body = (canonical_html() + nav_html()
        + jsonld_script([ld_item(1, "剧A", "111")], url=f"https://hongguoduanju.com/rank/{PATH}?page=9")
        + ol_html([article_html()]))
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# JSONLD：items 空 / >20 → 回退 ol
body = canonical_html() + nav_html() + jsonld_script([]) + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
many = [ld_item(i, f"剧{i}", str(100 + i)) for i in range(1, 22)]
body = canonical_html() + nav_html() + jsonld_script(many) + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# JSONLD：解码失败（截断 JSON）→ 回退 ol
body = (canonical_html() + nav_html()
        + '<script type="application/ld+json">{"@type":"ItemList","url":</script>'
        + ol_html([article_html()]))
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# JSONLD：尾部垃圾 → 解码错误 → 回退 ol
body = (canonical_html() + nav_html()
        + jsonld_script(None, raw=json.dumps({"@type": "ItemList", "url": f"https://hongguoduanju.com/rank/{PATH}?page=1",
                                              "itemListElement": [ld_item(1, "剧A", "111")]}, ensure_ascii=False) + " garbage")
        + ol_html([article_html()]))
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# JSONLD：无效详情 URL（series_id 非数字）→ 条目 id 空 → 校验失败 → 格式错误
body = canonical_html() + nav_html() + jsonld_script(
    [{"position": 1, "name": "剧A", "url": "https://hongguoduanju.com/detail?series_id=abc"}])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# JSONLD：重复 id → 格式错误
body = canonical_html() + nav_html() + jsonld_script([ld_item(1, "剧A", "111"), ld_item(2, "剧B", "111")])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# JSONLD：rank 非递增 → 格式错误
body = canonical_html() + nav_html() + jsonld_script([ld_item(2, "剧A", "111"), ld_item(2, "剧B", "222")])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# JSONLD：position 溢出（ParseInt 范围错）→ 解码失败 → 回退 ol
body = (canonical_html() + nav_html()
        + jsonld_script([{"position": 1e30, "name": "剧A", "url": "/detail?series_id=111"}])
        + ol_html([article_html()]))
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)

# —— ol/article 成功路径 ——
body = canonical_html() + nav_html() + ol_html([article_html(), article_html(series_id="456", title="第二部", rank_text="2")])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# h3 标题 / 无封面 / 无热度 / 无评分 / 无标签 / 无简介
body = canonical_html() + nav_html() + ol_html([
    article_html(series_id="789", title="极简条目", rank_text="1", heading="h3",
                 cover=None, heat=None, score=None, tags=(), desc=None)])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 热度/评分变体
for heat in ["9999热度", "1.5亿热度", "12万热度", "12.3万", "12.3万热度 ", "热度", "0热度"]:
    body = canonical_html() + nav_html() + ol_html([article_html(heat=heat)])
    add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
for score in ["评分9.0", "评分 9.0", "评分", "评分满分", "9.0分"]:
    body = canonical_html() + nav_html() + ol_html([article_html(score=score)])
    add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 标签变体：空 span / 超长 span / 含热度 / 双子节点 span / 混合
body = canonical_html() + nav_html() + ol_html([article_html(tags=("", "剧情"))])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
body = canonical_html() + nav_html() + ol_html([article_html(tags=("这" * 21,))])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
body = canonical_html() + nav_html() + ol_html([article_html(tags=("1.2万热度",))])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
body = canonical_html() + nav_html() + ol_html([article_html(tags=())])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 封面变体：// 协议 / 非法 src / 多 img 取首个有效
body = canonical_html() + nav_html() + ol_html([article_html(cover="//p3-sign.douyinpic.com/img/y.jpeg")])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
body = canonical_html() + nav_html() + ol_html([article_html(cover="not a url")])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# rank 文本变体：01 / +2 / 非数字 / 0 / 负数
for rt in ["01", "+2", "abc", "0", "-3", "1 2"]:
    body = canonical_html() + nav_html() + ol_html([article_html(rank_text=rt)])
    add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 标题变体：空 / >200 rune / 带空格折叠
body = canonical_html() + nav_html() + ol_html([article_html(title="  ")])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
body = canonical_html() + nav_html() + ol_html([article_html(title="长" * 201)])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
body = canonical_html() + nav_html() + ol_html([article_html(title="长" * 200)])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
body = canonical_html() + nav_html() + ol_html([article_html(title="甲 乙  丙")])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 无效 article：id 非数字 / 双标题 / 父非链接 / 链接 id 不匹配
body = canonical_html() + nav_html() + ol_html([article_html(series_id="abc")])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
dup_head = ('<article aria-labelledby="rank-title-123">'
            '<a href="https://hongguoduanju.com/detail?series_id=123"><h2 id="rank-title-123">甲</h2></a>'
            '<h2 id="rank-title-123">乙</h2></article>')
body = canonical_html() + nav_html() + ol_html([dup_head])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
no_parent_link = ('<article aria-labelledby="rank-title-123">'
                  '<h2 id="rank-title-123">甲</h2></article>')
body = canonical_html() + nav_html() + ol_html([no_parent_link])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
wrong_link = ('<article aria-labelledby="rank-title-123">'
              '<a href="https://hongguoduanju.com/detail?series_id=999" aria-label="查看第1名"><span>1</span></a>'
              '<a href="https://hongguoduanju.com/detail?series_id=123"><h2 id="rank-title-123">甲</h2></a></article>')
body = canonical_html() + nav_html() + ol_html([wrong_link])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# ol 无 article → continue → items 空 → incomplete
body = canonical_html() + nav_html() + '<ol aria-label="空榜"><li>没有内容</li></ol>'
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 两个 ol 都有 article → 第二个 ol 时 items 非空 → 格式错误
two_ols = ol_html([article_html()]) + ol_html([article_html(series_id="456")])
body = canonical_html() + nav_html() + two_ols
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# >20 articles → 格式错误
many_articles = [article_html(series_id=str(100 + i), title=f"剧{i}", rank_text=str(i)) for i in range(1, 22)]
body = canonical_html() + nav_html() + ol_html(many_articles)
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)

# —— canonical / loader / 分页校验 ——
# loader 存在（无 canonical）→ identified=true
body = loader_script() + nav_html() + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# loader + canonical 同时存在
body = loader_script() + canonical_html() + nav_html() + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 无 loader 无 canonical → incomplete
body = nav_html() + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# canonical 页码不匹配 → 格式错误
body = canonical_html(page=2) + nav_html() + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# canonical 链接无效（路径不匹配）→ 格式错误
body = '<link rel="canonical" href="https://hongguoduanju.com/rank/other">' + nav_html() + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 两个 canonical，第二个页码错 → 格式错误
body = canonical_html() + canonical_html(page=3) + nav_html() + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 分页 nav 缺失 / 双 nav → incomplete
body = canonical_html() + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
body = canonical_html() + nav_html() + nav_html() + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# aria-current 文本不匹配 / 缺失 / 多个 → 格式错误
body = canonical_html() + nav_html(current_text="9") + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
body = canonical_html() + '<nav aria-label="榜单分页"><a href="https://hongguoduanju.com/rank/hot-drama">首页</a></nav>' + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
body = (canonical_html() + '<nav aria-label="榜单分页"><span aria-current="page">1</span><span aria-current="page">1</span></nav>'
        + ol_html([article_html()]))
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# rel=next 页码不匹配 → 格式错误；正确 → hasMore
body = canonical_html() + nav_html(next_page=5) + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# hasMore 但条目数 != 20 → incomplete
body = canonical_html() + nav_html(next_page=2) + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 无 next 且 maximumPage != page（额外链接指向更后页）→ 格式错误
extra = f'<a href="https://hongguoduanju.com/rank/{PATH}?page=9">尾页</a>'
body = canonical_html() + nav_html(extra_links=extra) + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 分页内链接无效 → 格式错误
bad_link = '<a href="https://evil.com/rank/hot-drama">坏链</a>'
body = canonical_html() + nav_html(extra_links=bad_link) + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 页 2：canonical ?page=2 + current=2 + rank 21 起
body = (canonical_html(page=2) + nav_html(page=2, next_page=3)
        + ol_html([article_html(series_id="201", title="第21名", rank_text="21"),
                   article_html(series_id="202", title="第22名", rank_text="22")]))
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 页 2 但 rank 从 1 起（previous=20）→ 格式错误
body = (canonical_html(page=2) + nav_html(page=2)
        + ol_html([article_html(series_id="201", title="错位", rank_text="1")]))
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# updatedText 透传（loader 提供时出现在输出）
body = loader_script(updated="11月5日已更新") + canonical_html() + nav_html() + ol_html([article_html()])
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# loader 存在但 rankKey 不匹配 → JSON 路径格式错误（无回退）
body = ('<script>window._ROUTER_DATA={"loaderData":{"rank_hot-drama/page":{"rankKey":"other","pageNum":1}}}</script>'
        + nav_html() + ol_html([article_html()]))
add("PortParseHongguoRanking", body, PATH, UPSTREAM, 1)
# 空 body / 纯文本
add("PortParseHongguoRanking", "", PATH, UPSTREAM, 1)
add("PortParseHongguoRanking", "plain text", PATH, UPSTREAM, 1)
# JSON 路径成功（复用第 13 单元 fixture 形态，验证派发不进文档回退）
deferred = ('<script data-script-src="modern-run-router-data-fn" data-fn-name="r" data-fn-args=\''
            + html.escape(json.dumps(["rank_hot-drama/page", "content",
                                      {"isSuccess": True, "rankList": [{"id": "7681903520873729048", "seriesId": "7681903520873729048", "rank": 1, "title": "甲", "heatText": "1.2亿热度"}],
                                       "pagination": {"pageNum": 1, "totalPages": 2}}], ensure_ascii=False),
                          quote=True) + "'></script>")
add("PortParseHongguoRanking", deferred, PATH, UPSTREAM, 1)

with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for c in cases:
        f.write(json.dumps(c, ensure_ascii=False) + "\n")
print(f"{len(cases)} cases")

with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for c in cases:
        f.write(json.dumps(c, ensure_ascii=False) + "\n")
print(f"{len(cases)} cases")
