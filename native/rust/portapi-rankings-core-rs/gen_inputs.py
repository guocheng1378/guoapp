#!/usr/bin/env python3
"""生成第 41 单元定向用例：榜单核心集群（portapi-rankings-core-rs）。"""
import json

cases = []
def add(fn, *args):
    cases.append({"fn": fn, "args": list(args)})

# ============ PortRankingBoards：全表输出 ============
add("PortRankingBoards")

# ============ PortFindRankingBoard：42 个 ID 全命中 + 未命中族 ============
board_ids = [
    "douban-realtime", "douban-weekly", "douban-top250", "douban-showing",
    "douban-latest", "douban-tv-hot", "douban-tv-domestic", "douban-tv-american",
    "douban-tv-japanese", "douban-tv-korean", "douban-show-domestic",
    "douban-show-foreign",
    "hongguo-hot", "hongguo-real", "hongguo-comic", "hongguo-ai",
    "huangdou-all", "huangdou-mogai", "huangdou-search", "huangdou-favorite",
    "huangdou-finish",
    "huangguo-hot", "huangguo-recommend", "huangguo-potential",
    "huangju-hot", "huangju-new",
    "yeguo-recommend",
    "dongpiandi-hot", "dongpiandi-short-drama", "dongpiandi-series",
    "dongpiandi-movie", "dongpiandi-anime", "dongpiandi-variety",
    "yingshigongchang-new",
    "yunzhui-daily-drama", "yunzhui-daily-movie", "yunzhui-daily-variety",
    "yunzhui-daily-short", "yunzhui-total-drama", "yunzhui-total-movie",
    "yunzhui-total-variety", "yunzhui-total-short",
]
for bid in board_ids:
    add("PortFindRankingBoard", bid)
# 未命中：未知 / 大小写不同 / 空串 / 前缀 / 特殊字符
for miss in ["douban", "DOUBAN-REALTIME", "", "douban-realtime ", "hongguo-hot ",
             "huangguo-hot2", "中文", "a:b", "null"]:
    add("PortFindRankingBoard", miss)

# ============ PortSinglePageRankingBoard：黄果判定 + 错型族 ============
def board_json(**kw):
    base = {"id": "x", "source": "douban", "name": "n", "description": "",
            "path": "", "upstreamKey": "", "ttlNanos": 0}
    base.update(kw)
    for key in [k for k, v in base.items() if v is None]:
        del base[key]
    return json.dumps(base, ensure_ascii=False)

# 黄果三榜 → true；其余站源 → false
for src in ["huangguoai", "douban", "hongguo", "huangdou", "huangju", "yeguo",
            "dongpiandi", "yingshigongchang", "yunzhui", "", "huangguo", "HUANGGUOAI"]:
    add("PortSinglePageRankingBoard", board_json(source=src))
# 真实黄果榜（含 path/description）
add("PortSinglePageRankingBoard",
    board_json(id="huangguo-hot", source="huangguoai", name="热播榜",
               description="黄果站点热播 TOP 20；每日更新。", path="ranks/hot"))
# 字段缺失 / 空对象 / 未知字段
add("PortSinglePageRankingBoard", "{}")
add("PortSinglePageRankingBoard", json.dumps({"source": "huangguoai", "extra": 1}))
# source 错型：数字 / null / 对象 / 数组
add("PortSinglePageRankingBoard", board_json(source=1))
add("PortSinglePageRankingBoard", board_json(source=None))
add("PortSinglePageRankingBoard", board_json(source={"a": 1}))
add("PortSinglePageRankingBoard", board_json(source=["huangguoai"]))
# ttlNanos 错型：字符串 / 小数 / 指数越界 / 负数（合法）/ 越界整数
add("PortSinglePageRankingBoard", board_json(ttlNanos="12"))
add("PortSinglePageRankingBoard", board_json(ttlNanos=1.5))
add("PortSinglePageRankingBoard", '{"id":"","source":"huangguoai","ttlNanos":1e400}')
add("PortSinglePageRankingBoard", board_json(ttlNanos=-3600000000000))
add("PortSinglePageRankingBoard", board_json(ttlNanos=9223372036854775808))
add("PortSinglePageRankingBoard", board_json(ttlNanos=3600000000000))
# 顶层错型：数组 / 字符串 / 数字 / 布尔 / null
add("PortSinglePageRankingBoard", "[]")
add("PortSinglePageRankingBoard", '"huangguoai"')
add("PortSinglePageRankingBoard", "42")
add("PortSinglePageRankingBoard", "true")
add("PortSinglePageRankingBoard", "null")
# 语法错误
add("PortSinglePageRankingBoard", "{")
add("PortSinglePageRankingBoard", "")
# 重复键：后者覆盖（先 douban 后 huangguoai → true；反之 → false）
add("PortSinglePageRankingBoard",
    '{"source":"douban","source":"huangguoai"}')
add("PortSinglePageRankingBoard",
    '{"source":"huangguoai","source":"douban"}')

# ============ PortRankingDramaWithoutImages：去图 + 错型族 ============
def drama_json(**kw):
    base = {"id": "d1", "source": "yunzhui", "title": "剧名", "name": "别名",
            "cover": "c.jpg", "coverUrl": "cu.jpg", "cover_url": "cs.jpg",
            "image": "i.jpg", "imageUrl": "iu.jpg", "image_url": "is.jpg",
            "img": "im.jpg", "pic": "p.jpg", "picture": "pc.jpg",
            "poster": "po.jpg", "thumb": "t.jpg", "thumbnail": "th.jpg",
            "totalEpisode": 24, "heat": "8864", "actors": ["张三", "李四"]}
    base.update(kw)
    for key in [k for k, v in base.items() if v is None]:
        del base[key]
    return json.dumps(base, ensure_ascii=False)

# 带全图 → 12 图字段全 null，其余保留
add("PortRankingDramaWithoutImages", drama_json())
# 无图字段 / 空对象 / 顶层 null
add("PortRankingDramaWithoutImages", drama_json(cover=None, coverUrl=None,
    cover_url=None, image=None, imageUrl=None, image_url=None, img=None,
    pic=None, picture=None, poster=None, thumb=None, thumbnail=None))
add("PortRankingDramaWithoutImages", "{}")
add("PortRankingDramaWithoutImages", "null")
# 顶层错型：字符串 / 数字 / 布尔 / 数组
add("PortRankingDramaWithoutImages", '"drama"')
add("PortRankingDramaWithoutImages", "42")
add("PortRankingDramaWithoutImages", "true")
add("PortRankingDramaWithoutImages", "[]")
# 字段错型（save-and-continue：首个错误胜出，字段保持零值）
add("PortRankingDramaWithoutImages", drama_json(title=1))
add("PortRankingDramaWithoutImages", drama_json(vip="yes"))
add("PortRankingDramaWithoutImages", drama_json(tags={"a": 1}))
add("PortRankingDramaWithoutImages", drama_json(sortMetadata=1))
add("PortRankingDramaWithoutImages", drama_json(heat=8864))
# actors 兼容族：对象数组取名字 / 字符串（错型不报错）/ null / 混合
add("PortRankingDramaWithoutImages",
    drama_json(actors=[{"name": "张三", "id": "z"}, {"name": "李四"}]))
add("PortRankingDramaWithoutImages", drama_json(actors="张三"))
add("PortRankingDramaWithoutImages", drama_json(actors=None))
add("PortRankingDramaWithoutImages", drama_json(actors=1))
# 语法错误
add("PortRankingDramaWithoutImages", "{")
# 未知字段忽略
add("PortRankingDramaWithoutImages", '{"id":"x","unknown":{"a":1}}')

# ============ PortProviderRankingPageFrom：组装 + 页码边界 + 错型族 ============
def item(i, heat=None, with_images=True):
    d = {"id": f"d{i}", "source": "yunzhui", "title": f"剧{i}", "name": f"名{i}"}
    if with_images:
        d["cover"] = f"c{i}.jpg"
        d["poster"] = f"p{i}.jpg"
    if heat is not None:
        d["heat"] = heat
    return d

# 空数组 / 顶层 null
add("PortProviderRankingPageFrom", "[]", 1)
add("PortProviderRankingPageFrom", "null", 1)
# 19 / 20 / 21 条（hasMore 边界）
for n in [19, 20, 21]:
    items = [item(i, heat=str(100 + i)) for i in range(n)]
    add("PortProviderRankingPageFrom", json.dumps(items), 1)
# 页码边界：0 / -1 / 2 / 大数 / 溢出回绕
items = [item(i, heat=str(i)) for i in range(3)]
for page in [0, -1, 2, 100, 9223372036854775807, -9223372036854775808]:
    add("PortProviderRankingPageFrom", json.dumps(items), page)
# heat 缺失（metric 省略）/ heat 空串
add("PortProviderRankingPageFrom",
    json.dumps([item(0), item(1, heat=""), item(2, heat="8864")]), 1)
# 元素 null（零值不报错）/ 元素错型（字符串 → aux 匿名结构体错误）
add("PortProviderRankingPageFrom", "[null,{}]", 1)
add("PortProviderRankingPageFrom", '["x"]', 1)
add("PortProviderRankingPageFrom", "[42]", 1)
# 元素字段错型：首个错误胜出（错型元素在前 / 在后）
add("PortProviderRankingPageFrom",
    json.dumps([item(0), {"title": 1}]), 1)
add("PortProviderRankingPageFrom",
    json.dumps([{"title": 1}, item(0)]), 1)
# actors 兼容族（对象数组 / 字符串）
add("PortProviderRankingPageFrom",
    json.dumps([item(0, heat="1")]), 1)
add("PortProviderRankingPageFrom",
    json.dumps([{**item(0), "actors": [{"name": "张三"}]}]), 1)
# 顶层错型：对象 / 字符串 / 数字
add("PortProviderRankingPageFrom", "{}", 1)
add("PortProviderRankingPageFrom", '"x"', 1)
add("PortProviderRankingPageFrom", "42", 1)
# 语法错误
add("PortProviderRankingPageFrom", "[", 1)
add("PortProviderRankingPageFrom", "", 1)

with open("inputs.jsonl", "w") as f:
    for case in cases:
        f.write(json.dumps(case, ensure_ascii=False) + "\n")
print(f"{len(cases)} cases written")
