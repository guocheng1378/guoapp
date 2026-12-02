#!/usr/bin/env python3
"""生成红果榜单定向用例（对齐 Go 测试 rankingFixture / rankingMergedFixture）。"""
import json, html, sys

def rows_for(page):
    return [
        {"id": "7681903520873729048", "seriesId": "7681903520873729048", "rank": (page-1)*20+1,
         "title": '甲 & <乙> "丙"', "heatText": "1.2亿热度",
         "episodeVids": ["1111111111111111111", "2222222222222222222"]},
        {"id": "7680883072278989849", "seriesId": "7680883072278989849", "rank": (page-1)*20+3,
         "title": "另一部", "heatText": "9000万热度"},
    ]

def fixture(path, upstream, page, rows=None, updated="9月13日已更新"):
    if rows is None:
        rows = rows_for(page)
    key = f"rank_{path}/page"
    loader = json.dumps({"loaderData": {key: {"rankKey": upstream, "pageNum": page,
                                              "updatedText": updated, "content": {}}}},
                        ensure_ascii=False)
    args = json.dumps([key, "content", {"isSuccess": True, "rankList": rows,
                                        "pagination": {"pageNum": page, "totalPages": 2}}],
                      ensure_ascii=False)
    return ('<script>window._ROUTER_DATA=' + loader + '</script>'
            "<script data-script-src='modern-run-router-data-fn' data-fn-name='r' data-fn-args='"
            + html.escape(args, quote=True) + "'></script>")

def merged_fixture(path, upstream, page, rows):
    key = f"rank_{path}/page"
    base = fixture(path, upstream, page, rows)
    base = base.split("</script>")[0] + "</script>"
    content = json.dumps({"isSuccess": True, "rankList": rows,
                          "pagination": {"pageNum": page, "totalPages": 2}}, ensure_ascii=False)
    args = json.dumps([key, [{"key": "content", "routerDataFnName": "p",
                              "routerDataFnArgs": [content]}]], ensure_ascii=False)
    return (base + '<script data-script-src="modern-run-window-fn" data-fn-name="mergeLoaderData" data-fn-args="'
            + html.escape(args, quote=True) + '"></script>')

cases = []
def add(fn, *args):
    cases.append({"fn": fn, "args": list(args)})

# —— 内联 router data 路径 ——
for page in (1, 2, 3):
    add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", page), "hot-drama", "hongguo", page)
    add("PortParseHongguoRankingData", fixture("hot-real-drama", "real", page), "hot-real-drama", "real", page)
# 带转义文本与评分的行
rows = rows_for(1)
rows[0]["title"] = "甲 &amp; <乙> \"丙\" '丁' / 戊"
rows[0]["scoreText"] = "评分9.0"
rows[0]["tags"] = ["剧情", "成长"]
rows[0]["description"] = "文字简介 & 内容"
add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", 1, rows), "hot-drama", "hongguo", 1)
add("PortParseHongguoRankingData", merged_fixture("hot-drama", "hongguo", 1, rows), "hot-drama", "hongguo", 1)
# cover 形态：字符串 / // 协议 / map / 数组 / null / 空串 / 超长
cover_variants = ["https://p3-sign.douyinpic.com/img/x.jpeg", "//p3-sign.douyinpic.com/img/y.jpeg",
                  {"url": "https://example.com/a.jpg"}, ["", "https://example.com/b.jpg"],
                  None, "", "https://user:pass@example.com/c.jpg", "/api/ui/image?url=https://e.com/d.jpg",
                  "not a url", "https://example.com/" + "x"*9000]
for i, cv in enumerate(cover_variants):
    r = rows_for(1)
    r[0]["cover"] = cv
    add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", 1, r), "hot-drama", "hongguo", 1)
# —— merge loader 路径 ——
add("PortParseHongguoRankingData", merged_fixture("hot-drama", "hongguo", 1, rows_for(1)), "hot-drama", "hongguo", 1)
add("PortParseHongguoRankingData", merged_fixture("hot-comic-drama", "comic", 2, rows_for(2)), "hot-comic-drama", "comic", 2)
# merge loader：坏 route / 坏 fn 名 / 坏 content / 重复行
base = merged_fixture("hot-drama", "hongguo", 1, rows_for(1))
add("PortParseHongguoRankingData", base.replace('data-fn-name="mergeLoaderData"', 'data-fn-name="unrelated"'), "hot-drama", "hongguo", 1)
add("PortParseHongguoRankingData", base.replace('data-script-src="modern-run-window-fn"', 'data-script-src="unrelated"'), "hot-drama", "hongguo", 1)
add("PortParseHongguoRankingData", base.replace("hot-drama/page", "hot-ai-drama/page"), "hot-drama", "hongguo", 1)
add("PortParseHongguoRankingData", base.replace("routerDataFnArgs", "unrelatedArgs"), "hot-drama", "hongguo", 1)
add("PortParseHongguoRankingData", base.replace("isSuccess", "unknownStatus"), "hot-drama", "hongguo", 1)
dup = rows_for(1)
dup[1]["id"] = dup[0]["id"]; dup[1]["seriesId"] = dup[0]["seriesId"]
add("PortParseHongguoRankingData", merged_fixture("hot-drama", "hongguo", 1, dup), "hot-drama", "hongguo", 1)
# —— 延迟脚本路径（无 router data、无 merge loader）——
args = json.dumps(["rank_hot-drama/page", "content", {"isSuccess": True, "rankList": rows_for(1),
                "pagination": {"pageNum": 1, "totalPages": 2}}], ensure_ascii=False)
deferred = ("<script data-script-src='modern-run-router-data-fn' data-fn-name='r' data-fn-args='"
            + html.escape(args, quote=True) + "'></script>")
add("PortParseHongguoRankingData", deferred, "hot-drama", "hongguo", 1)
# 延迟 merge（routerDataFnName != p）+ 内联 fixture：merge 不生效，走延迟脚本
deferred_merge = ('<script data-script-src="modern-run-window-fn" data-fn-name="mergeLoaderData" data-fn-args="'
                  + html.escape(json.dumps(["rank_hot-drama/page", [{"key": "content", "routerDataFnName": "s",
                                              "routerDataFnArgs": []}]]), quote=True) + '"></script>')
add("PortParseHongguoRankingData", deferred_merge + fixture("hot-drama", "hongguo", 1, rows_for(1)), "hot-drama", "hongguo", 1)
# —— 失败路径 ——
add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", 1), "hot-drama", "hongguo", 2)   # 页码不匹配
add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", 1), "hot-ai-drama", "ai", 1)     # path 不匹配
add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", 1), "hot-drama", "real", 1)      # upstreamKey 不匹配
bad_rank = rows_for(1); bad_rank[1]["rank"] = 1
add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", 1, bad_rank), "hot-drama", "hongguo", 1)
big_rank = rows_for(1); big_rank[1]["rank"] = 21
add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", 1, big_rank), "hot-drama", "hongguo", 1)
no_title = rows_for(1); no_title[0]["title"] = "  "
add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", 1, no_title), "hot-drama", "hongguo", 1)
mismatch = rows_for(1); mismatch[0]["seriesId"] = "9999999999999999999"
add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", 1, mismatch), "hot-drama", "hongguo", 1)
nonnum = rows_for(1); nonnum[0]["id"] = "abc"; nonnum[0]["seriesId"] = ""
add("PortParseHongguoRankingData", fixture("hot-drama", "hongguo", 1, nonnum), "hot-drama", "hongguo", 1)
# totalPages 边界：>500 / <page
tp = json.dumps({"isSuccess": True, "rankList": rows_for(1), "pagination": {"pageNum": 1, "totalPages": 501}}, ensure_ascii=False)
add("PortParseHongguoRankingData", '<script>window._ROUTER_DATA={"loaderData":{"rank_hot-drama/page":{"rankKey":"hongguo","pageNum":1,"content":'+tp+'}}}</script>', "hot-drama", "hongguo", 1)
# isSuccess=false / rankList=null → 文档回退（found=false）
add("PortParseHongguoRankingData", '<script>window._ROUTER_DATA={"loaderData":{"rank_hot-drama/page":{"rankKey":"hongguo","pageNum":1,"content":{"isSuccess":false,"rankList":[{"id":"1","rank":1,"title":"x"}],"pagination":{"pageNum":1,"totalPages":2}}}}}</script>', "hot-drama", "hongguo", 1)
add("PortParseHongguoRankingData", '<script>window._ROUTER_DATA={"loaderData":{"rank_hot-drama/page":{"rankKey":"hongguo","pageNum":1,"content":{"isSuccess":true,"rankList":null,"pagination":{"pageNum":1,"totalPages":2}}}}}</script>', "hot-drama", "hongguo", 1)
# 空行 + hasMore → failure；空行 + 无 hasMore → 空页成功
add("PortParseHongguoRankingData", '<script>window._ROUTER_DATA={"loaderData":{"rank_hot-drama/page":{"rankKey":"hongguo","pageNum":1,"content":{"isSuccess":true,"rankList":[],"pagination":{"pageNum":1,"totalPages":2}}}}}</script>', "hot-drama", "hongguo", 1)
add("PortParseHongguoRankingData", '<script>window._ROUTER_DATA={"loaderData":{"rank_hot-drama/page":{"rankKey":"hongguo","pageNum":1,"content":{"isSuccess":true,"rankList":[],"pagination":{"pageNum":1,"totalPages":1}}}}}</script>', "hot-drama", "hongguo", 1)
# router data 数字字面量边界（pageNum 字符串 vs 数字、大数、浮点）
add("PortParseRouterData", 'window._ROUTER_DATA={"a":1,"b":1.5,"c":1e21,"d":-0,"e":0.1,"f":[1,2,{"x":1e400}]} trailing')
add("PortParseRouterData", 'x=1; _ROUTER_DATA = {"n": 123456789012345678901234567890} ;')
add("PortParseRouterData", 'window._ROUTER_DATA=[1,2]')
add("PortParseRouterData", 'window._ROUTER_DATA=null')
add("PortParseRouterData", 'window._ROUTER_DATA={"deep":{"deeper":{"content":{"k":"v"}}}}')
add("PortParseRouterData", '')
add("PortParseRouterData", 'window._ROUTER_DATA={"a":01}')
# —— mapString / mapStringSlice 定向 ——
item = json.dumps({"s": " x ", "empty": "  ", "b": True, "n": 42, "f": 1.5, "big": 10**25,
                   "tags": " 剧情 /成长 ，热血、", "list": ["a", 1, True, None, "a"],
                   "nested": {"k": "v"}}, ensure_ascii=False)
for keys in (["s"], ["empty", "s"], ["missing", "s"], ["b"], ["n"], ["f"], ["big"], ["tags"], ["list"], []):
    add("PortMapString", item, json.dumps(keys))
    add("PortMapStringSlice", item, json.dumps(keys))
add("PortMapString", "null", '["s"]')
add("PortMapString", "5", '["s"]')
add("PortMapStringSlice", '"str"', '["tags"]')
# —— coverPathFromAny / hongguoCoverAddress 定向 ——
for v in ['"https://e.com/a.jpg"', '"//e.com/a.jpg"', '"/api/ui/image?url=https%3A%2F%2Fe.com%2Fa.jpg"',
          '"/api/ui/image?url="', '"/rel/path.jpg"', '"rel.jpg"', '""', "null", "123", "true",
          '{"url":"//e.com/b.jpg"}', '{"src":"","pic":"https://e.com/c.jpg"}',
          '["",{"cover":"https://e.com/d.jpg"}]', '{"url":"not%20a%20url"}', '{"url":"https://e.com/p?x=1#f"}']:
    add("PortCoverPathFromAny", v)
for v in ['["https://e.com/a.jpg"]', '["//e.com/a.jpg","https://e.com/b.jpg"]', '["  https://e.com/c.jpg  "]',
          '["ftp://e.com/d.jpg"]', '["https://"]', '["https://user:x@e.com/e.jpg"]', '[""]', "null",
          '["https://e.com/" + "x"*9000]', '["https://e.com/a.jpg?x=" + "y"*9000]']:
    add("PortHongguoCoverAddress", v)

with open(sys.argv[1] if len(sys.argv) > 1 else "inputs.jsonl", "w") as f:
    for c in cases:
        f.write(json.dumps(c, ensure_ascii=False) + "\n")
print(f"{len(cases)} cases")
