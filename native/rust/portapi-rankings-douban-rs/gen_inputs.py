#!/usr/bin/env python3
"""生成第 40 单元定向用例：豆瓣榜单解析集群（portapi-rankings-douban-rs）。"""
import json, html

cases = []
def add(fn, *args):
    cases.append({"fn": fn, "args": list(args)})

# ============ 豆瓣辅助函数 ============

# doubanCardSubtitleYear：年份段 / 字节切分 / 多字节 / 边界
for s in ["2026 / 德国 法国 / 科幻 惊悚", "2026/德国", "2026", " 2026 x", "202", "",
          "abcd", "科幻 / 惊悚", "20/26", "9999 /", "20260", "１２３４ / 日剧",
          "2026-05 / 美国", "abc / def", "  ", "20 6 / x", "0000 / x", "12.3 / x",
          "剧情 / 2026", "2026 / / /", "中文字幕"]:
    add("PortDoubanCardSubtitleYear", s)

# doubanCountLabel：档位边界 / 负数 / 大数
for n in [0, 1, 42, 9999, 10000, 10001, 12345, 99999, 100000, 9999999,
          99999999, 100000000, 100000001, 123456789, 999999999,
          9876543210, -1, -20000, 1500000000]:
    add("PortDoubanCountLabel", n)

# doubanStatusRetryable：403/429/5xx 及边界
for c in [200, 301, 400, 401, 402, 403, 404, 418, 429, 430, 499, 500, 502, 599, 600, -1, 0]:
    add("PortDoubanStatusRetryable", c)

# ============ 豆瓣榜单解析 ============

def douban_body(items, start=None, total=None, extra_keys=None):
    """构造豆瓣 rexxar 响应体。"""
    obj = {}
    if start is not None:
        obj["start"] = start
    if total is not None:
        obj["total"] = total
    if items is not None:
        obj["subject_collection_items"] = items
    if extra_keys:
        obj.update(extra_keys)
    return json.dumps(obj, ensure_ascii=False)

def douban_item(id="7123456", title="肖申克的救赎", rank_value=0, cover_url="",
                card_subtitle="1994 / 美国 / 剧情 犯罪", description="简介文字",
                pic=None, cover=None, rating=None, tags=None):
    row = {"id": id, "title": title, "rank_value": rank_value,
           "cover_url": cover_url, "card_subtitle": card_subtitle,
           "description": description}
    if pic is not None:
        row["pic"] = pic
    if cover is not None:
        row["cover"] = cover
    if rating is not None:
        row["rating"] = rating
    if tags is not None:
        row["tags"] = tags
    return row

# 基本成功：评分 + 人数 + 年份 + 标签 + cover_url
add("PortParseDoubanRanking", douban_body(
    [douban_item(rating={"value": 9.7, "count": 1234567},
                 tags=[{"name": "剧情", "type": "0"}, {"name": "犯罪", "type": "0"}],
                 cover_url="https://img1.doubanio.com/view/photo/a.jpg")],
    start=0, total=20), 1)
# 页 2：start=20，rank_value 顺延
add("PortParseDoubanRanking", douban_body(
    [douban_item(id="8", title="第二页", rank_value=21,
                 rating={"value": 8.5, "count": 99999})],
    start=20, total=40), 2)
# 封面三档回退：cover.url / pic.large / pic.normal / 全空
add("PortParseDoubanRanking", douban_body(
    [douban_item(cover={"url": "https://img.doubanio.com/cover.jpg"})], start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body(
    [douban_item(pic={"large": "https://img.doubanio.com/large.jpg", "normal": "https://img.doubanio.com/normal.jpg"})],
    start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body(
    [douban_item(pic={"large": "", "normal": "https://img.doubanio.com/normal.jpg"})],
    start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body(
    [douban_item(pic={"large": "", "normal": ""}, cover={"url": ""})], start=0, total=20), 1)
# 评分格式：无人数 / value=0 / 负分 / 年份缺失 / 暂无评分
add("PortParseDoubanRanking", douban_body(
    [douban_item(rating={"value": 8.0, "count": 0})], start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body(
    [douban_item(rating={"value": 0, "count": 100}, card_subtitle="")], start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body(
    [douban_item(rating={"value": -3.5, "count": 5})], start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body(
    [douban_item(rating={"value": 9.99, "count": 100000}, card_subtitle="2026 / 美国")],
    start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body(
    [douban_item(card_subtitle="2026 / 美国")], start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body(
    [douban_item(card_subtitle="")], start=0, total=20), 1)
# 标签：空名也收 / 无 tags → null / 空数组 → null
add("PortParseDoubanRanking", douban_body(
    [douban_item(tags=[{"name": "", "type": "0"}, {"name": "剧情", "type": "0"}])],
    start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body([douban_item(tags=[])], start=0, total=20), 1)
# 条目级降级：空标题 / 空 id / 重复 id / rank 跳变与重置
add("PortParseDoubanRanking", douban_body(
    [douban_item(title="  "), douban_item(id="", title="x"),
     douban_item(id="9", title="有效")], start=0, total=20), 1)
dup = [douban_item(id="9", title="甲"), douban_item(id="9", title="乙")]
add("PortParseDoubanRanking", douban_body(dup, start=0, total=20), 1)
# rank<=0 → (page-1)*20+index+1
add("PortParseDoubanRanking", douban_body(
    [douban_item(id="1", title="甲", rank_value=-5),
     douban_item(id="2", title="乙", rank_value=0)], start=0, total=20), 1)
# rank 递减跳过；rank==1 且 previous>1 重置
add("PortParseDoubanRanking", douban_body(
    [douban_item(id="1", title="甲", rank_value=3),
     douban_item(id="2", title="乙", rank_value=2)], start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body(
    [douban_item(id="1", title="甲", rank_value=5),
     douban_item(id="2", title="乙", rank_value=1)], start=0, total=20), 1)
# 空页：hasMore → 格式错误；无 hasMore → 空页成功
add("PortParseDoubanRanking", douban_body([], start=0, total=40), 1)
add("PortParseDoubanRanking", douban_body([], start=0, total=0), 1)
# 顶层 null / 非对象 / 尾部垃圾 / start 不匹配 / total<0
add("PortParseDoubanRanking", "null", 1)
add("PortParseDoubanRanking", "[1,2]", 1)
add("PortParseDoubanRanking", '"str"', 1)
add("PortParseDoubanRanking", "42", 1)
add("PortParseDoubanRanking", '{"start":0,"total":0} trailing', 1)
add("PortParseDoubanRanking", douban_body([], start=0, total=20), 2)
add("PortParseDoubanRanking", douban_body([], start=40, total=20), 1)
add("PortParseDoubanRanking", douban_body([], start=0, total=-1), 1)
# 字段类型错误：start 字符串 / rank_value 浮点 / rating.value 字符串 / tags 元素字符串 / pic 字符串
add("PortParseDoubanRanking", '{"start":"0","total":0}', 1)
add("PortParseDoubanRanking", douban_body([{"id": "1", "rank_value": 1.5}], start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body([{"id": "1", "rating": {"value": "8.5"}}], start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body([{"id": "1", "tags": ["剧情"]}], start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body([{"id": "1", "pic": "x"}], start=0, total=20), 1)
add("PortParseDoubanRanking", douban_body([{"id": "1", "cover": 5}], start=0, total=20), 1)
# 大数：start/rank_value 溢出（ParseInt 范围错）→ 格式错误
add("PortParseDoubanRanking", '{"start":99999999999999999999,"total":0}', 1)
add("PortParseDoubanRanking", douban_body([{"id": "1", "rank_value": 1e30}], start=0, total=20), 1)
# 大浮点：rating.value 上溢（ParseFloat ErrRange）→ 格式错误
add("PortParseDoubanRanking", douban_body([{"id": "1", "rating": {"value": 1e400}}], start=0, total=20), 1)
# 大整数 rank_value（合法 int64）→ 负数 rank → 重算
add("PortParseDoubanRanking", douban_body([{"id": "1", "rank_value": 9223372036854775807}], start=0, total=20), 1)
# 大数 count：人评价档位
add("PortParseDoubanRanking", douban_body(
    [douban_item(rating={"value": 9.0, "count": 987654321})], start=0, total=20), 1)
# 大数 start（合法 int64，wrapping HasMore）
add("PortParseDoubanRanking", '{"start":9223372036854775807,"total":9223372036854775807,"subject_collection_items":[]}', 1)
# 大小写折叠键名
add("PortParseDoubanRanking", '{"START":0,"TOTAL":0,"Subject_Collection_Items":[{"ID":"1","Title":"甲","Rank_Value":1}]}', 1)
# 未知字段忽略
add("PortParseDoubanRanking", douban_body(
    [{"id": "1", "title": "甲", "unknown_field": "x"}], start=0, total=20,
    extra_keys={"unknown": 1}), 1)
# 空串 body
add("PortParseDoubanRanking", "", 1)

with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for c in cases:
        f.write(json.dumps(c, ensure_ascii=False) + "\n")
print(f"{len(cases)} cases")
