#!/usr/bin/env python3
# 生成 dongpiandi 纯函数集群的定向用例（inputs.jsonl）。
# 覆盖：真实 API 形态、any 字段类型分支、线路影子结构 official 字段、
# 批次/彩蛋语义、周表排序与星期标签、解码失败路径。
import json

cases = []
def add(fn, *args):
    cases.append({"fn": fn, "args": list(args)})

def j(obj):
    return json.dumps(obj, ensure_ascii=False)

# ---------- 线路（影子结构，official 显式） ----------
def line(**kw):
    base = {
        "id": "line-1", "provider_id": "p1", "provider_name": "官方",
        "play_from": "official", "label": "1080P-官方D",
        "url": "https://cdn.example.com/video.m3u8", "url_kind": "m3u8",
        "token_scenario": "", "resolved": True, "resolve_mode": "direct",
        "resolve_required": False, "default_priority": True,
        "selected": False, "preference_weight": 100, "official": True,
    }
    base.update(kw)
    return base

lines_basic = [line(), line(official=False, preference_weight=500, selected=True,
                            url="https://cdn.example.com/v2.mp4", url_kind="mp4")]
lines_unresolved = [line(resolved=False, url="resolve://ticket-abc", url_kind="page")]
lines_empty_url = [line(url="")]
lines_mixed = [
    line(id="a", official=False, resolved=True, preference_weight=900,
         url="http://a.example.com/x.m3u8"),
    line(id="b", official=True, resolved=True, preference_weight=-50,
         url="https://b.example.com/y.M3U8"),
    line(id="c", official=False, resolved=True, preference_weight=900,
         selected=True, url="https://c.example.com/z.mp4", url_kind="mp4"),
]
lines_page = [line(url="https://m.example.com/play/1", url_kind="page")]
lines_query = [line(url="https://cdn.example.com/v.m3u8?token=abc&sign=def")]
lines_upper = [line(url="HTTPS://CDN.EXAMPLE.COM/V.M3U8")]
lines_noscheme = [line(url="//cdn.example.com/v.m3u8")]
lines_resolve_prefix = [line(url="resolve://x", resolved=True)]

for i, ls in enumerate([lines_basic, lines_unresolved, lines_empty_url,
                        lines_mixed, lines_page, lines_query, lines_upper,
                        lines_noscheme, lines_resolve_prefix, []]):
    ls_json = j(ls)
    add("PortDongpiandiKeepOfficialOnly", ls_json, True)
    add("PortDongpiandiKeepOfficialOnly", ls_json, False)
    add("PortDongpiandiPickM3U8", ls_json)
    for l in ls:
        lj = j(l)
        add("PortDongpiandiLineScore", lj)
        add("PortDongpiandiDirectMediaLine", lj)
        add("PortDongpiandiLineMedia", lj)
        add("PortDongpiandiSpeedKey", lj)
    # 单线路包装
    if ls:
        one = j([ls[0]])
        add("PortDongpiandiKeepOfficialOnly", one, True)
        add("PortDongpiandiPickM3U8", one)

# 解码失败路径
for bad in ["", "[]", "null", "{}", "[{]", "not json", "[1,2]", '[{"id":5}]',
            '[{"resolved":"yes"}]', '[{"preference_weight":"x"}]']:
    add("PortDongpiandiKeepOfficialOnly", bad, True)
    add("PortDongpiandiPickM3U8", bad)
    add("PortDongpiandiLineScore", bad)
    add("PortDongpiandiDirectMediaLine", bad)
    add("PortDongpiandiLineMedia", bad)
    add("PortDongpiandiSpeedKey", bad)

# LineQuality：清晰度解析
for label in ["1080P-官方D", "720p", "4K", "2160P", "1080", "p1080", "480P-线路1",
              "144P", "4321P", "4320P", "5281P", "蓝光", "超清1080P", "abc1234p",
              "", "10000P", "99P", "1440P-官方"]:
    add("PortDongpiandiLineQuality", label)

# ---------- any 字段：score / heat ----------
for v in [8.6, 10, 10.5, 0, -3, 9.99, 0.001, 100, 1e-3, 5.0, "8.6", "", "0",
          None, True, False, [], {}, 1e2, 10.4999]:
    add("PortDongpiandiScore", j(v))
    add("PortDongpiandiHeat", j(v))
for v in [9999, 10000, 15000.5, 99999999, 1e8, 250000000.75, 1e9, "12345",
          " 6789 ", "12abc", "inf", "Inf", "-inf", "NaN", "1e400", "-1e400",
          "0x10", "1_000", "  ", "9e5", "2.5万", "3亿"]:
    add("PortDongpiandiHeat", j(v))

# ---------- EpisodeNumber ----------
for v in [3.9, 0.5, 1e7, 9999999.9, 1e6, 0, -3, "5", " 5 ", "5 ", "abc", "0",
          "-3", "007", "1e3", None, True, 99999999999999999999, "99999999999999999999"]:
    add("PortDongpiandiEpisodeNumber", j(v), 42)
add("PortDongpiandiEpisodeNumber", "null", 0)
add("PortDongpiandiEpisodeNumber", "null", -7)

# ---------- 分集结构：彩蛋 / 批次 ----------
def ep(**kw):
    base = {"id": "e1", "key": "ep1", "title": "第1集", "number": 1,
            "token": "t1", "playback_count": 0, "playback_url": "",
            "episode_track": "main"}
    base.update(kw)
    return base

eps_main = [ep(id="e1", key="ep1"), ep(id="e2", key="ep2", episode_track="main")]
eps_extras = [ep(id="e1", key="special-easter-egg-1", title="花絮"),
              ep(id="e2", key="part-2", title="陪看"),
              ep(id="e3", key="ep3", title="第3集彩蛋", episode_track="extras"),
              ep(id="e4", key="ep4", episode_track="Extras"),
              ep(id="e5", key="ep5", episode_track="MAIN")]
eps_track_unknown = [ep(id="e1", key="ep1", episode_track="unknown"),
                     ep(id="e2", key="special-x"),
                     ep(id="e3", key="part-y"),
                     ep(id="e4", key="ep4", title="大结局彩蛋")]
eps_null_track = [ep(id="e1", key="ep1", episode_track=None),
                  ep(id="e2", key="ep2", episode_track=123),
                  ep(id="e3", key="ep3", episode_track={"t": 1}),
                  ep(id="e4", key="ep4", episode_track=["extras"])]
eps_batch = [ep(id="b1", key="range-0001-0020", title="第1-20集"),
             ep(id="b2", key="range-0021-0040", title="第21~40集"),
             ep(id="b3", key="range-0041-0060", title="第41至60集")]
eps_batch_edge = [ep(id="b1", key="range-0001-10000", title="x"),
                  ep(id="b2", key="range-0050-0010", title="y"),
                  ep(id="b3", key="range-1-2", title="z"),
                  ep(id="b4", key="range-abc-def", title="w"),
                  ep(id="b5", key="range-00001-99999", title="v"),
                  ep(id="b6", key="ep6", title="第1-20集"),
                  ep(id="b7", key="ep7", title="第1~5集"),
                  ep(id="b8", key="ep8", title="第1-集"),
                  ep(id="b9", key="ep9", title="1-20")]

for i, eps in enumerate([eps_main, eps_extras, eps_track_unknown, eps_null_track,
                         eps_batch, eps_batch_edge, []]):
    ejs = j(eps)
    add("PortDongpiandiExtraEpisodeCount", ejs)
    add("PortDongpiandiBatchTotal", ejs)
    for total in [0, 4, 31, 30, 100]:
        add("PortDongpiandiTrimExtras", total, ejs)
    for e in eps:
        ej = j(e)
        add("PortDongpiandiEpisodeIsExtra", ej)
for bad in ["", "null", "[{]", "not json", "[1]", '[{"key":5}]']:
    add("PortDongpiandiExtraEpisodeCount", bad)
    add("PortDongpiandiBatchTotal", bad)
    add("PortDongpiandiTrimExtras", 10, bad)
    add("PortDongpiandiEpisodeIsExtra", bad)

# 嫁金钗真值：total=31 = 17 正片 + 3 陪看 + 11 彩蛋
jiajinchai = ([ep(id=f"m{i}", key=f"ep{i}", episode_track="main") for i in range(17)]
              + [ep(id=f"p{i}", key=f"part-{i}", title="陪看") for i in range(3)]
              + [ep(id=f"x{i}", key=f"special-easter-egg-{i}", title="彩蛋") for i in range(11)])
add("PortDongpiandiTrimExtras", 31, j(jiajinchai))
add("PortDongpiandiExtraEpisodeCount", j(jiajinchai))
# 飞狗MOCO：total=30 已是正片，数组 31 = 30 正片 + 1 彩蛋
feigou = ([ep(id=f"m{i}", key=f"ep{i}", episode_track="main") for i in range(30)]
          + [ep(id="x0", key="special-x", title="彩蛋")])
add("PortDongpiandiTrimExtras", 30, j(feigou))

# ---------- CardEpisodes / DisplayEpisodes / ReleaseStatus ----------
for kind in ["short_drama", "series", "SHORT_DRAMA", " short_drama ", "movie", ""]:
    for ge in [0, 19, 35, 70, 87, 6]:
        for remark in ["更新至19集", "全20集", "更新至6集", "更新至35集", "", "高清"]:
            add("PortDongpiandiCardEpisodes", kind, ge, remark)
for batch, total, epc, status in [(0, 20, 19, "ongoing"), (20, 87, 6, "finished"),
                                  (0, 80, 0, "unknown"), (0, 74, 74, "ongoing"),
                                  (0, 0, 5, "ongoing"), (1, 0, 0, "")]:
    add("PortDongpiandiDisplayEpisodes", batch, total, epc, status)
for status, completed, progress in [
        ("completed", False, ""), ("ONGOING", False, ""), (" finished ", True, ""),
        ("over", False, "更新至1集"), ("airing", False, ""), ("unknown", False, "更新至74集"),
        ("", True, ""), ("", False, "更新至4集 / 共80集"), ("", False, "全20集"),
        ("", False, "高清"), ("", False, "已完结"), ("", False, "大结局"),
        ("", False, "未完结"), ("", False, "连载中"), ("", False, "第99集全"),
        ("", False, "预告"), ("", False, ""), ("serializing", False, "已完结")]:
    add("PortDongpiandiReleaseStatus", status, completed, progress)

# ---------- KindLabel / ContentKind ----------
for kind in ["short_drama", "series", "movie", "anime", "variety", "other", "",
             "SHORT_DRAMA", " short_drama ", "Series"]:
    add("PortDongpiandiKindLabel", kind)
    add("PortDongpiandiContentKind", kind)

# ---------- SkipPreset ----------
for preset in [{"source": "community", "intro_end_seconds": 113.4,
                "outro_from_end_seconds": 0, "sample_count": 5},
               {"intro_end_seconds": 0, "outro_from_end_seconds": 30.5},
               {"intro_end_seconds": 0, "outro_from_end_seconds": 0},
               {"intro_end_seconds": -5, "outro_from_end_seconds": -1},
               {}, {"intro_end_seconds": 0.001},
               {"intro_end_seconds": "x"}, {"intro_end_seconds": None},
               {"intro_end_seconds": 1e308}, {"intro_end_seconds": True}]:
    add("PortDongpiandiSkipPresetValid", j(preset))
for bad in ["", "null", "not json", "[1]"]:
    add("PortDongpiandiSkipPresetValid", bad)

# ---------- CalendarEpisode / WeekdayLabel ----------
for label in ["第12集", "第 12 集", "更新至74集", "全20集", "更新至2026-10-19 第2期 加更",
              "第12345集", "第0集", "彩蛋", "", "第1期", "更新至1集", "全 5 集",
              "更新至99集", "第9999集", "第10000集", "更新至12345集", "第-1集",
              "abc第42话def", "第42期", "全0集"]:
    add("PortDongpiandiCalendarEpisode", label)
for date in ["2026-11-24", "2026-11-25", "2026-11-22", "2024-02-29", "2023-02-29",
             "0000-01-01", "0001-01-01", "1970-01-01", " 2026-11-24 ", "2026-13-01",
             "2026-1-5", "2026-11-31", "9999-12-31", "2026-00-10", "2026-11-00",
             "2026/11/24", "", "2026-11-24T00:00:00Z", " 2026-11-24T00:00:00Z",
             "2400-02-29", "2000-02-29", "1900-02-29"]:
    add("PortDongpiandiWeekdayLabel", date)

# ---------- DramaFromCard ----------
def card(**kw):
    base = {
        "id": "12345", "title": "嫁金钗", "normalized_title": "嫁金钗",
        "content_kind": "short_drama", "year": 2025, "area": "内地",
        "language": "zh", "genres": ["古装", "爱情"], "actors": ["张三", "李四"],
        "directors": ["王五"], "poster_url": "https://example.com/p.jpg",
        "score": 8.6, "remarks": "更新至19集", "playback_entry": None,
        "playback_count": 123456,
        "playback_groups": [{"id": "g1", "label": "正片", "type": "m3u8",
                             "episode_count": 35}],
        "heat_value": 123456789,
    }
    base.update(kw)
    return base

add("PortDongpiandiDramaFromCard", j(card()))
add("PortDongpiandiDramaFromCard", j(card(score="8.6")))
add("PortDongpiandiDramaFromCard", j(card(score=None)))
add("PortDongpiandiDramaFromCard", j(card(score=0)))
add("PortDongpiandiDramaFromCard", j(card(score=10)))
add("PortDongpiandiDramaFromCard", j(card(score=10.5)))
add("PortDongpiandiDramaFromCard", j(card(score=-1)))
add("PortDongpiandiDramaFromCard", j(card(score=True)))
add("PortDongpiandiDramaFromCard", j(card(score=[])))
add("PortDongpiandiDramaFromCard", j(card(heat_value=0)))
add("PortDongpiandiDramaFromCard", j(card(heat_value=9999)))
add("PortDongpiandiDramaFromCard", j(card(heat_value=1e8)))
add("PortDongpiandiDramaFromCard", j(card(heat_value=250000000)))
add("PortDongpiandiDramaFromCard", j(card(heat_value="2.3万")))
add("PortDongpiandiDramaFromCard", j(card(heat_value=None)))
add("PortDongpiandiDramaFromCard", j(card(heat_value=True)))
add("PortDongpiandiDramaFromCard", j(card(year=0)))
add("PortDongpiandiDramaFromCard", j(card(year=2026)))
add("PortDongpiandiDramaFromCard", j(card(genres=[])))
add("PortDongpiandiDramaFromCard", j(card(genres=["", "  ", "古装", "古装", " x ",
                                                    "爱" * 49, "爱" * 48, "剧情"])))
add("PortDongpiandiDramaFromCard", j(card(actors=[])))
add("PortDongpiandiDramaFromCard", j(card(remarks="")))
add("PortDongpiandiDramaFromCard", j(card(remarks="全20集")))
add("PortDongpiandiDramaFromCard", j(card(remarks="高清")))
add("PortDongpiandiDramaFromCard", j(card(content_kind="series")))
add("PortDongpiandiDramaFromCard", j(card(content_kind="")))
add("PortDongpiandiDramaFromCard", j(card(content_kind="variety")))
add("PortDongpiandiDramaFromCard", j(card(playback_groups=[])))
add("PortDongpiandiDramaFromCard", j(card(playback_groups=[
    {"id": "g1", "episode_count": 10}, {"id": "g2", "episode_count": 25}])))
add("PortDongpiandiDramaFromCard", j(card(playback_groups=[
    {"id": "g1", "episode_count": 0}])))
add("PortDongpiandiDramaFromCard", j(card(title="")))
add("PortDongpiandiDramaFromCard", j(card(title="  ")))
add("PortDongpiandiDramaFromCard", j(card(title="剧" * 300)))
add("PortDongpiandiDramaFromCard", j(card(title=" 前后空白 ")))
add("PortDongpiandiDramaFromCard", j(card(poster_url="")))
add("PortDongpiandiDramaFromCard", j(card(id="")))
add("PortDongpiandiDramaFromCard", j(card(id=" 88 ")))
# 解码失败 / 类型错误
for bad in ["", "null", "not json", "[1]", '{"year":"abc"}', '{"genres":"x"}',
            '{"actors":[1]}', '{"playback_count":1.5}', '{"playback_count":"x"}',
            '{"year":1.5}', '{"score":"ok"}', '{"playback_groups":{"id":"g"}}',
            '{"directors":[null]}', '{"normalized_title":5}']:
    add("PortDongpiandiDramaFromCard", bad)

# ---------- DramaFromCalendarItem ----------
def cal_item(**kw):
    base = {
        "id": "", "variant_id": "v-88", "title": "仙帝传承",
        "poster_url": "https://example.com/x.jpg",
        "latest_episode_label": "更新至4集 / 共80集", "season_label": "第2季",
        "content_kind": "series", "available_at": "2026-11-24",
        "heat_score": 98765, "year": 2026,
        "forecast": {"label": "今晚更新", "kind": "ai", "confidence": "high",
                     "predicted": True, "target_date": "2026-11-25"},
    }
    base.update(kw)
    return base

add("PortDongpiandiDramaFromCalendarItem", j(cal_item()), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item()), "电视剧")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(id="v-99")), "短剧")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(latest_episode_label="全20集")), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(latest_episode_label="")), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(latest_episode_label="高清")), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(heat_score="2.3万")), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(heat_score=None)), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(heat_score=1e8)), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(heat_score=True)), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(forecast={"label": ""})), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(title="  剧名  ")), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(title="", variant_id="")), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(poster_url="")), "")
add("PortDongpiandiDramaFromCalendarItem", j(cal_item(season_label="")), "")
for bad in ["", "null", "not json", '{"year":"x"}', '{"heat_score":{}}',
            '{"forecast":"x"}', '{"forecast":null}']:
    add("PortDongpiandiDramaFromCalendarItem", bad, "短剧")

# ---------- CalendarDays ----------
def cal_resp(days, categories=None):
    if categories is None:
        categories = [{"key": "series", "label": "电视剧"},
                      {"key": "anime", "label": "动漫"},
                      {"key": "variety", "label": "综艺"},
                      {"key": "movie", "label": "电影"}]
    return {"title": "追剧周表", "categories": categories, "days": days,
            "snapshot": {"generated_at": "2026-11-24T08:00:00+08:00",
                         "week_start_date": "2026-11-23"}}

def day(date, groups):
    return {"date": date, "groups": groups}

item_a = j(cal_item())  # 复用条目形态
item_a = json.loads(item_a)
item_b = json.loads(j(cal_item(variant_id="v-77", title="故纵",
                               latest_episode_label="更新至74集",
                               content_kind="series")))
item_c = json.loads(j(cal_item(variant_id="v-66", title="颜不由心",
                               latest_episode_label="全20集",
                               content_kind="short_drama")))
item_noid = json.loads(j(cal_item(variant_id="", title="无ID")))
item_notitle = json.loads(j(cal_item(variant_id="v-55", title="  ")))
item_dup = json.loads(j(cal_item()))  # 与 item_a 同 variant_id

add("PortDongpiandiCalendarDays", j(cal_resp([
    day("2026-11-24", {"series": {"more_url": "", "preview": [item_a, item_dup]},
                       "movie": {"more_url": "", "preview": [item_b]}}),
    day("2026-11-23", {"variety": {"more_url": "", "preview": [item_c]}}),
])))
add("PortDongpiandiCalendarDays", j(cal_resp([
    day("2026-11-24", {"unknown_kind": {"preview": [item_a]},
                       "anime": {"preview": [item_b]},
                       "zzz": {"preview": [item_c]},
                       "aaa": {"preview": []}}),
])))
add("PortDongpiandiCalendarDays", j(cal_resp([
    day("2026-11-25", {"series": {"preview": [item_a]}}),
    day("2026-11-20", {"series": {"preview": [item_b]}}),
    day("2026-11-24", {"series": {"preview": [item_c]}}),
])))
add("PortDongpiandiCalendarDays", j(cal_resp([
    day("2026-11-24", {"series": {"preview": [item_noid, item_notitle]}}),
    day("", {"series": {"preview": [item_a]}}),
    day("2026-11-25", {}),
])))
add("PortDongpiandiCalendarDays", j(cal_resp([])))
add("PortDongpiandiCalendarDays", j(cal_resp(
    [], categories=[{"key": "", "label": "x"}, {"key": "movie", "label": "电影"}])))
add("PortDongpiandiCalendarDays", j(cal_resp([
    day("2026-11-24", {"movie": {"preview": [item_a]},
                       "series": {"preview": [item_b]}}),
])))
for bad in ["", "null", "not json", '{"days":"x"}', '{"days":[null]}',
            '{"days":[{"date":5}]}', '{"categories":{}}']:
    add("PortDongpiandiCalendarDays", bad)

with open("inputs.jsonl", "w", encoding="utf-8") as f:
    for c in cases:
        f.write(json.dumps(c, ensure_ascii=False) + "\n")
print(f"{len(cases)} cases written")
