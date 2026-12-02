#!/usr/bin/env python3
"""生成黄豆榜单定向用例（对齐 Go 测试 provider_rankings_stations_test.go）。"""
import json, sys

cases = []
def add(fn, *args):
    cases.append({"fn": fn, "args": list(args)})

def row(i, page=1, **kw):
    base = {"id": f"rp_100{i}", "name": f"剧{i}", "img": f"https://e.com/{i}.jpg",
            "hot_rate": f"{1000+i}", "click": str(500+i)}
    base.update(kw)
    return base

def payload(rows, wrap="data"):
    inner = {"list": rows}
    body = {wrap: inner} if wrap else inner
    return json.dumps(body, ensure_ascii=False)

# 正常两页
add("PortParseHuangdouRanking", payload([row(i) for i in range(20)]), 1)
add("PortParseHuangdouRanking", payload([row(i) for i in range(20)]), 2)
add("PortParseHuangdouRanking", payload([row(i) for i in range(5)]), 1)
# >20 行 / 无 list / 顶层 list / data 缺失 / 无效 JSON
add("PortParseHuangdouRanking", payload([row(i) for i in range(21)]), 1)
add("PortParseHuangdouRanking", json.dumps({"data": {}}), 1)
add("PortParseHuangdouRanking", json.dumps({"list": [row(1)]}), 1)
add("PortParseHuangdouRanking", json.dumps({"error": "not a list"}), 1)
add("PortParseHuangdouRanking", "null", 1)
add("PortParseHuangdouRanking", "5", 1)
add("PortParseHuangdouRanking", '{"list":[]} trailing garbage', 1)
# 无效条目：空 id / 坏 id 字符 / 重复 / 空标题 / drama_id 回退
add("PortParseHuangdouRanking", payload([row(1), {"id": "", "name": "x"}]), 1)
add("PortParseHuangdouRanking", payload([{"id": "bad id!", "name": "x"}]), 1)
add("PortParseHuangdouRanking", payload([{"drama_id": "2001", "name": "x"}]), 1)
add("PortParseHuangdouRanking", payload([{"id": "3001"}, {"id": "3001", "name": "y"}]), 1)
add("PortParseHuangdouRanking", payload([{"id": "4001", "title": "  "}]), 1)
add("PortParseHuangdouRanking", payload([{"id": "4001", "name": 5}]), 1)
add("PortParseHuangdouRanking", payload(["str", row(2)]), 1)
# 条目字段全形态（drama 组装）
rich = {"id": "rp_9001", "name": "富字段剧", "title": "标题回退", "t": "t回退",
        "img_y": "https://e.com/y.jpg", "img_x": "https://e.com/x.jpg", "img": "https://e.com/i.jpg",
        "cover": "https://e.com/c.jpg", "pic": "https://e.com/p.jpg",
        "update_label": "更新至12集", "corner": "VIP",
        "episode_count": "24", "category": "言情", "category_name": "古风", "categoryName": "都市",
        "description": "简介<b>加粗</b>", "summary": "摘要", "tags": " 热血 /恋爱 ，",
        "hot_rate": "9.9万", "click": "12345", "issue_date": "2024-03-05",
        "is_vip": "true", "pay_type": "free", "vip_episodes": [1, 2, 3, 0, -1, 10001],
        "episodes": [{"type": "vip"}, {"type": "free"}, {"type": 5}, "x", 5]}
add("PortHuangdouDramaFromMap", json.dumps(rich, ensure_ascii=False))
add("PortHuangdouDramaFromMap", json.dumps({"id": "rp_9002", "update_label": "全24集"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9003", "update_label": "未完结"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9004", "update_label": "大结局"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9005", "update_label": "已完结"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9006", "update_label": "连载中"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9007", "corner": "完结"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9008", "episode_count": "18"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9009", "issue_date": "2024-03-05T10:00:00+08:00"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9010", "issue_date": "2024-13-05"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9011", "issue_date": "1999-01-01"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9012", "issue_date": "2100-12-31"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9013", "issue_date": "2101-01-01"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9014", "issue_date": "2024-02-29"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9015", "issue_date": "2023-02-29"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9016", "click": "6.7万"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9017", "click": "8888次播放"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9018", "click": "-5"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9019", "click": "0"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9020", "click": "1e3"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9021", "click": "NaN"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9022", "click": "0x10"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9023", "tags": ["a", 1, True, None]}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9024", "tags": "a,b/c，d、e"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "9025", "tags": 5}))
add("PortHuangdouDramaFromMap", json.dumps({"id": 9026, "name": True}))
add("PortHuangdouDramaFromMap", json.dumps({"drama_id": "9027"}))
add("PortHuangdouDramaFromMap", json.dumps({"id": "  ", "drama_id": " 9028 "}))
add("PortHuangdouDramaFromMap", "null")
add("PortHuangdouDramaFromMap", "5")
add("PortHuangdouDramaFromMap", '"str"')
# VIP 标记全路径
add("PortHuangdouVIPFlag", json.dumps({"is_vip": "true"}))
add("PortHuangdouVIPFlag", json.dumps({"is_vip": "1"}))
add("PortHuangdouVIPFlag", json.dumps({"is_vip": "Y"}))
add("PortHuangdouVIPFlag", json.dumps({"is_vip": "false"}))
add("PortHuangdouVIPFlag", json.dumps({"is_vip": "0"}))
add("PortHuangdouVIPFlag", json.dumps({"is_vip": "n"}))
add("PortHuangdouVIPFlag", json.dumps({"isVip": True}))
add("PortHuangdouVIPFlag", json.dumps({"is_vip": "x", "pay_type": "vip"}))
add("PortHuangdouVIPFlag", json.dumps({"is_vip": "x", "pay_type": "free"}))
add("PortHuangdouVIPFlag", json.dumps({"vip_episodes": [0, 3]}))
add("PortHuangdouVIPFlag", json.dumps({"vip_episodes": [0]}))
add("PortHuangdouVIPFlag", json.dumps({"vip_episodes": ["3"]}))
add("PortHuangdouVIPFlag", json.dumps({"episodes": [{"type": "VIP"}]}))
add("PortHuangdouVIPFlag", json.dumps({"episodes": [{"type": "free"}]}))
add("PortHuangdouVIPFlag", json.dumps({"episodes": [{"type": "vip"}], "is_vip": "false"}))
add("PortHuangdouVIPFlag", json.dumps({"episodes": {"list": [{"type": "vip"}]}}))
add("PortHuangdouVIPFlag", json.dumps({}))
add("PortHuangdouVIPFlag", "null")
# normalizeViews / normalizeDate / releaseStatus 定向
for s in ["", "  ", "6.7万", "6.7W", "8888次播放", "次播放", "-5", "0", "1e3", "NaN", "0x10", "abc", "12.5", "1_0"]:
    add("PortNormalizeViews", s)
for s in ["", "2024-03-05", "2024-3-5", "20240305", "x 2024-03-05 y", "2024-13-05", "2024-00-10",
          "2024-03-05T10:00:00Z", "2024-03-05T10:00:00+08:00", "2024-03-05T10:00:00.123456789-05:00",
          "2024-03-05T10:00:00", "2024-02-29", "2023-02-29", "1999-01-01", "2100-12-31", "2101-01-01",
          "0001-01-01T00:00:00Z", "2024-03-05 10:00:00Z", "2024-03-05t10:00:00z",
          "2024-03-05T24:00:00Z", "2024-03-05T10:60:00Z", "2024-03-05T10:00:00+25:00"]:
    add("PortRankingReleaseDate", s)
for s in ["", "2024-03-05", "2024-3-5", "abc 2024-3-5 xyz 2025-1-1", "2024-13-05", "2024-00-10",
          "2100-12-31", "2101-01-01", "1999-12-31", "2024-02-30", "2024-04-31", "0000-01-01",
          "2024-1-01", "2024-01-1", "20241-01-01", "x2024-01-01"]:
    add("PortNormalizeDate", s)
for s in ["", "未完结", "更新至12集", "连载", "全24集", "全 24 集", "24集全", "已完结", "大结局",
          "完结", "x完结y", "全24集未完结", "VIP", "全0集"]:
    add("PortReleaseStatusFromRemark", s)

with open(sys.argv[1] if len(sys.argv) > 1 else "inputs.jsonl", "w") as f:
    for c in cases:
        f.write(json.dumps(c, ensure_ascii=False) + "\n")
print(f"{len(cases)} cases")
