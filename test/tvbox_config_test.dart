import 'dart:convert';

import 'package:duanju_app/custom_sources.dart';
import 'package:duanju_app/tvbox_config.dart';
import 'package:flutter_test/flutter_test.dart';

String _config(Object sites, Object lives) =>
    jsonEncode({'sites': sites, 'lives': lives});

String _reason(TvboxImportPlan plan, String label) => plan.notices
    .firstWhere((notice) => notice.label == label,
        orElse: () => const TvboxNotice('', ''))
    .reason;

void main() {
  group('CustomSourceSpec.normalizeUrl', () {
    test('strips the full CMS api path so Go does not append it twice', () {
      const cases = <String, String>{
        'https://host.example/api.php/provide/vod/?ac=videolist':
            'https://host.example',
        'https://host.example/api.php/provide/vod?at=json':
            'https://host.example',
        'https://host.example/cms/api.php/provide/vod':
            'https://host.example/cms',
        'https://host.example/provide/vod/': 'https://host.example',
        'http://host.example:8080/api.php/provide/vod?ac=list':
            'http://host.example:8080',
      };
      cases.forEach((input, expected) {
        expect(CustomSourceSpec.normalizeUrl(input), expected,
            reason: 'input=$input');
        // 归一化必须幂等（Go 核心会再做一次）。
        expect(CustomSourceSpec.normalizeUrl(expected), expected);
      });
    });

    test('keeps subdirectory installs and plain roots', () {
      expect(CustomSourceSpec.normalizeUrl('https://host.example/maccms/'),
          'https://host.example/maccms');
      expect(CustomSourceSpec.normalizeUrl('  https://host.example/  '),
          'https://host.example');
      expect(CustomSourceSpec.normalizeUrl('https://host.example'),
          'https://host.example');
    });

    test('returns invalid urls unchanged for validate to reject', () {
      expect(CustomSourceSpec.normalizeUrl('ftp://host.example/vod'),
          'ftp://host.example/vod');
      expect(CustomSourceSpec.normalizeUrl('api.example.com/vod'),
          'api.example.com/vod');
    });
  });

  group('TvboxConfigParser sites', () {
    test('imports CMS sites and skips spider/embedded sources with reasons', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'cms1',
              'name': '我的影视',
              'type': 1,
              'api': 'https://cms.example.com/api.php/provide/vod/?ac=videolist',
              'categories': ['电影', '电视剧'],
            },
            {
              'key': 'short',
              'name': '短剧站',
              'type': 0,
              'api': 'https://short.example.com',
              'categories': ['短剧'],
            },
            {
              'key': 'spider',
              'name': '爬虫源',
              'type': 3,
              'api': 'csp_MySpider',
              'jar': './jar/custom.jar',
            },
          ],
          [
            {
              'name': '我的直播',
              'type': 0,
              'url': 'https://live.example.com/a.m3u',
              'epg': 'https://epg.example.com/e.xml',
            },
            {'name': '备用', 'url': 'https://live.example.com/b.txt'},
            {
              'name': '内嵌',
              'channels': [
                {
                  'name': 'CCTV1',
                  'urls': ['https://x.example.com/y.m3u8'],
                },
              ],
            },
          ],
        ),
      );

      expect(plan.sites, hasLength(2));
      expect(plan.sites[0].url, 'https://cms.example.com');
      expect(plan.sites[0].category, 'video');
      expect(plan.sites[1].url, 'https://short.example.com');
      expect(plan.sites[1].category, 'shortDrama');
      expect(
        [for (final entry in plan.liveSources) entry.url],
        containsAll(<String>[
          'https://live.example.com/a.m3u',
          'https://live.example.com/b.txt',
        ]),
      );
      expect(plan.liveSources.any((entry) => entry.isInline), isTrue);
      expect(_reason(plan, '短剧站'), contains('XML'));
      expect(_reason(plan, '爬虫源'), contains('爬虫 jar'));
      expect(_reason(plan, '内嵌'), contains('内联订阅'));
      expect(_reason(plan, '我的直播'), contains('EPG'));
      expect(plan.notices.any((n) => n.label == '直播订阅'), isTrue,
          reason: '需提示支持的订阅正文格式');
    });

    test('extracts typeId from ext object/json string/plain number/query', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'name': 'A',
              'api': 'https://a.example.com/api.php/provide/vod/?t=12',
              'ext': {'type_id': 12},
            },
            {
              'name': 'B',
              'api': 'https://b.example.com',
              'ext': '{"type_id":7}',
            },
            {
              'name': 'C',
              'api': 'https://c.example.com/',
              'ext': 'type_id=9',
            },
            {'name': 'D', 'api': 'https://d.example.com', 'ext': '5'},
            {
              'name': 'E',
              'api': 'https://e.example.com/?t=21',
            },
          ],
          <Object?>[],
        ),
      );
      expect(
        [for (final site in plan.sites) site.typeId],
        ['12', '7', '9', '5', '21'],
      );
      expect(
        [for (final site in plan.sites) site.url],
        [
          'https://a.example.com',
          'https://b.example.com',
          'https://c.example.com',
          'https://d.example.com',
          'https://e.example.com',
        ],
      );
    });

    test('skips non-CMS and non-http entries', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {'name': '非CMS', 'api': 'https://x.example.com/api/v1/vod'},
            {'name': 'csp', 'api': 'csp_Xxx'},
            {'name': '无api'},
            {'name': '静态', 'api': 'https://x.example.com/list.json'},
          ],
          <Object?>[],
        ),
      );
      expect(plan.sites, isEmpty);
      expect(_reason(plan, '非CMS'), contains('非苹果 CMS'));
      expect(_reason(plan, 'csp'), contains('爬虫标记'));
      expect(_reason(plan, '无api'), contains('没有 http(s)'));
      expect(_reason(plan, '静态'), contains('非苹果 CMS'));
      expect(plan.isEmpty, isTrue);
    });

    test('deduplicates sites by normalized url', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {'name': '一', 'api': 'https://x.example.com'},
            {
              'name': '二',
              'api': 'https://x.example.com/api.php/provide/vod/?ac=videolist',
            },
          ],
          <Object?>[],
        ),
      );
      expect(plan.sites, hasLength(1));
      expect(_reason(plan, '二'), contains('重复'));
    });

    test('sanitizes names and maps adult/ua notices', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {'name': '名' * 40, 'api': 'https://long.example.com'},
            {'api': 'https://blank.example.com'},
            {
              'name': '成人站',
              'api': 'https://adult.example.com',
              'categories': ['成人', '福利'],
              'ua': 'Mozilla/5.0',
            },
          ],
          <Object?>[],
        ),
      );
      expect(plan.sites[0].name.runes.length, 32);
      expect(plan.sites[1].name, 'TVBox 站点 2');
      expect(plan.sites[2].category, 'adult');
      expect(plan.sites[2].headers['User-Agent'], 'Mozilla/5.0');
      expect(_reason(plan, '成人站'), contains('默认隐藏'));
      expect(plan.notices.any((n) => n.reason.contains('已携带')), isTrue);
    });
  });

  group('TvboxConfigParser config shapes', () {
    test('accepts JSONC comments and string lives', () {
      const text = '''
      {
        // 站点
        "sites": [{"name": "注释源", "api": "https://c.example.com"}],
        /* 直播 */
        "lives": ["https://live.example.com/a.m3u"],
        "spider": "https://jar.example.com/x.jar",
        "parse": {"a": 1}
      }
      ''';
      final plan = TvboxConfigParser.parse(text);
      expect(plan.sites.single.name, '注释源');
      expect(
        [for (final entry in plan.liveSources) entry.url],
        ['https://live.example.com/a.m3u'],
      );
      expect(_reason(plan, 'spider'), contains('爬虫 jar'));
      expect(plan.notices.any((n) => n.label == '其它配置'), isTrue);
    });

    test('deduplicates live urls and ignores epg/proxy-only entries', () {
      final plan = TvboxConfigParser.parse(
        _config(
          <Object?>[],
          [
            {'name': 'a', 'url': 'https://live.example.com/a.m3u', 'type': 1},
            'https://live.example.com/a.m3u',
            {'name': 'b', 'url': 'ftp://live.example.com/b.m3u'},
            {'name': 'c', 'epg': 'https://epg.example.com/e.xml'},
          ],
        ),
      );
      expect(
        [for (final entry in plan.liveSources) entry.url],
        ['https://live.example.com/a.m3u'],
      );
      expect(_reason(plan, 'a'), contains('代理型'));
      expect(_reason(plan, 'b'), contains('不是 http(s)'));
      expect(_reason(plan, 'c'), contains('没有订阅链接'));
    });

    test('rejects non-config input with actionable messages', () {
      expect(() => TvboxConfigParser.parse(''),
          throwsA(isA<TvboxConfigException>()));
      expect(() => TvboxConfigParser.parse('{}'),
          throwsA(isA<TvboxConfigException>()));
      expect(() => TvboxConfigParser.parse('[]'),
          throwsA(isA<TvboxConfigException>()));
      // 地址拉取由导入对话框负责；解析器只做兜底提示（内容取回但非 JSON）。
      expect(
        () => TvboxConfigParser.parse('https://x.example.com/config.json'),
        throwsA(isA<TvboxConfigException>()
            .having((e) => e.message, 'message', contains('接口地址'))),
      );
      final encoded = 'eyJzaXRlcyI6W10sImxpdmVzIjpbXX0=${'A' * 60}';
      expect(
        () => TvboxConfigParser.parse(encoded),
        throwsA(isA<TvboxConfigException>()
            .having((e) => e.message, 'message', contains('加密'))),
      );
    });
  });

  group('P1: per-source headers and inline channels', () {
    test('site ua/header in object, JSON string and key:value forms', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'name': '对象头',
              'api': 'https://a.example.com',
              'header': {'Referer': 'https://a.example.com/'},
              'ua': 'UA-Object',
            },
            {
              'name': 'JSON头',
              'api': 'https://b.example.com',
              'header': '{"User-Agent":"UA-Json","Cookie":"sid=1"}',
            },
            {
              'name': '行头',
              'api': 'https://c.example.com',
              'headers': 'Referer: https://c.example.com/\nX-Token: abc',
            },
          ],
          <Object?>[],
        ),
      );
      expect(plan.sites, hasLength(3));
      expect(plan.sites[0].headers, {
        'User-Agent': 'UA-Object',
        'Referer': 'https://a.example.com/',
      });
      expect(plan.sites[1].headers,
          {'User-Agent': 'UA-Json', 'Cookie': 'sid=1'});
      expect(plan.sites[2].headers,
          {'Referer': 'https://c.example.com/', 'X-Token': 'abc'});
    });

    test('embedded channels become an inline subscription with JSON payload',
        () {
      final plan = TvboxConfigParser.parse(
        _config(
          <Object?>[],
          [
            {
              'name': '央视组',
              'channels': [
                {
                  'name': 'CCTV1',
                  'urls': [
                    'https://cdn.example.com/1.m3u8',
                    'https://cdn.example.com/1b.m3u8',
                  ],
                },
                {
                  'name': 'CCTV5',
                  'url': 'https://cdn.example.com/5.m3u8',
                },
                {'name': '坏频道'},
              ],
            },
          ],
        ),
      );
      final inline = plan.liveSources.single;
      expect(inline.isInline, isTrue);
      expect(inline.displayLabel, '央视组');
      final decoded = jsonDecode(inline.payload) as Map<String, dynamic>;
      final channels = decoded['channels'] as List;
      expect(channels, hasLength(2));
      expect((channels.first as Map)['name'], 'CCTV1');
      expect((channels.first as Map)['urls'], hasLength(2));
      expect(inline.toPayload()['payload'], inline.payload);
    });

    test('live subscription carries its ua/header', () {
      final plan = TvboxConfigParser.parse(
        _config(
          <Object?>[],
          [
            {
              'name': '带防盗链',
              'url': 'https://live.example.com/a.m3u',
              'ua': 'okhttp/4.9',
              'header': {'Referer': 'https://live.example.com/'},
            },
          ],
        ),
      );
      final entry = plan.liveSources.single;
      expect(entry.headers,
          {'User-Agent': 'okhttp/4.9', 'Referer': 'https://live.example.com/'});
      expect(entry.toPayload()['headers'], entry.headers);
    });

    test('too many headers are truncated to the core limit', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'name': '多头',
              'api': 'https://many.example.com',
              'header': {
                for (var i = 0; i < 12; i++) 'X-H$i': 'v$i',
              },
            },
          ],
          <Object?>[],
        ),
      );
      expect(plan.sites.single.headers, hasLength(8));
    });
  });

  group('TvboxConfigParser XBPQ sites', () {
    final rule = <String, dynamic>{
      '主页url': 'https://home.example.com',
      '分类url': 'https://home.example.com/api.php/v1.type?TypeId={cateId}',
      '数组': '\$["list"]',
      '搜索url': 'https://home.example.com/search?wd={wd}',
    };

    test('imports inline rule objects and keeps the rule home url', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'xbpq1',
              'name': '规则站',
              'api': 'csp_XBPQ',
              'ext': rule,
            },
          ],
          <Object?>[],
        ),
      );
      final site = plan.sites.single;
      expect(site.url, 'https://home.example.com');
      expect(site.extUrl, isEmpty);
      // 规则原样序列化成 JSON 字符串，随自定义站源下发 Go 核心。
      expect(jsonDecode(site.rule), rule);
      expect(
        plan.notices.any((notice) => notice.reason.contains('XBPQ 规则源')),
        isTrue,
      );
    });

    test('imports rule JSON strings and keeps headers', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'xbpq2',
              'name': '字符串规则站',
              'api': 'CSP_XBPQ',
              'ua': 'okhttp/4.9',
              'ext': jsonEncode(rule),
            },
          ],
          <Object?>[],
        ),
      );
      final site = plan.sites.single;
      expect(site.url, 'https://home.example.com');
      expect(jsonDecode(site.rule), rule);
      expect(site.headers['User-Agent'], 'okhttp/4.9');
    });

    test('marks ext urls for download and uses the origin as fallback url',
        () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'xbpq3',
              'name': '网址规则站',
              'api': 'csp_XBPQ',
              'ext': 'https://rules.example.com/xbpq/abc.json',
            },
          ],
          <Object?>[],
        ),
      );
      final site = plan.sites.single;
      expect(site.extUrl, 'https://rules.example.com/xbpq/abc.json');
      expect(site.url, 'https://rules.example.com');
      expect(site.rule, isEmpty);
    });

    test('resolves relative ext paths against the config base url', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'xbpq4',
              'name': '相对路径规则站',
              'api': 'csp_XBPQ',
              'ext': 'xbpq/abc.json',
            },
          ],
          <Object?>[],
        ),
        baseUrl: 'https://config.example.com/tvbox/aiwex.json',
      );
      final site = plan.sites.single;
      expect(site.extUrl, 'https://config.example.com/tvbox/xbpq/abc.json');
      expect(site.url, 'https://config.example.com');
    });

    test('skips relative ext paths without a base url and explains why', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'xbpq5',
              'name': '无来源相对路径',
              'api': 'csp_XBPQ',
              'ext': 'xbpq/abc.json',
            },
          ],
          <Object?>[],
        ),
      );
      expect(plan.sites, isEmpty);
      expect(plan.notices.single.reason, contains('接口地址导入才能解析'));
    });

    test('skips missing ext and non-rule JSON with reasons', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {'key': 'xbpq6', 'name': '缺规则', 'api': 'csp_XBPQ'},
            {
              'key': 'xbpq7',
              'name': '坏规则',
              'api': 'csp_XBPQ',
              'ext': '{not-json',
            },
            {
              'key': 'xbpq8',
              'name': '非规则',
              'api': 'csp_XBPQ',
              'ext': {'foo': 'bar'},
            },
          ],
          <Object?>[],
        ),
      );
      expect(plan.sites, isEmpty);
      expect(plan.notices[0].reason, contains('缺少 ext 规则'));
      expect(plan.notices[1].reason, contains('不是有效的 XBPQ 规则 JSON'));
      expect(plan.notices[2].reason, contains('不是可识别的 XBPQ 规则'));
    });

    test('still skips other csp_ spiders as before', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {'key': 'csp1', 'name': '其它爬虫', 'api': 'csp_Allocator'},
          ],
          <Object?>[],
        ),
      );
      expect(plan.sites, isEmpty);
      expect(plan.notices.single.reason, contains('csp_'));
    });
  });

  group('TvboxConfigParser drpy sites', () {
    // 最小 drpy 脚本：只要含任一环节函数定义即视为内联脚本。
    const inlineScript = 'function home() { return {class: []}; }\n'
        'function search(wd) { return {list: []}; }';

    test('imports inline scripts and falls back to the config origin as url',
        () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'drpy1',
              'name': '内联脚本站',
              'api': 'csp_drpy',
              'ext': inlineScript,
            },
          ],
          <Object?>[],
        ),
        baseUrl: 'https://config.example.com/tvbox/aiwex.json',
      );
      final site = plan.sites.single;
      expect(site.script, inlineScript);
      expect(site.scriptUrl, isEmpty);
      expect(site.url, 'https://config.example.com');
      expect(site.typeId, isEmpty);
      expect(
        plan.notices.single.reason,
        contains('已识别为 drpy 脚本源'),
      );
    });

    test('recognises drpy0/drpy2 api variants case-insensitively', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'drpy2',
              'name': '大写变体',
              'api': 'DRPY2',
              'ext': inlineScript,
            },
          ],
          <Object?>[],
        ),
        baseUrl: 'https://config.example.com/tvbox/aiwex.json',
      );
      expect(plan.sites.single.script, inlineScript);
    });

    test('imports rule-object style inline scripts (var rule = {...})', () {
      const ruleScript = 'var rule = {\n'
          '  title: "规则站",\n'
          '  host: "https://www.example.com",\n'
          '  url: "/list-fyclass.html",\n'
          '};';
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'drpy8',
              'name': '规则对象站',
              'api': 'csp_drpy',
              'ext': ruleScript,
            },
          ],
          <Object?>[],
        ),
        baseUrl: 'https://config.example.com/tvbox/aiwex.json',
      );
      final site = plan.sites.single;
      expect(site.script, ruleScript);
      expect(site.scriptUrl, isEmpty);
    });

    test('decodes base64-encoded inline scripts before storing', () {
      final encoded =
          base64.encode(utf8.encode('var rule = { title: "x", host: "https://www.example.com" };'));
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'drpy9',
              'name': '编码脚本站',
              'api': 'csp_drpy',
              'ext': encoded,
            },
          ],
          <Object?>[],
        ),
        baseUrl: 'https://config.example.com/tvbox/aiwex.json',
      );
      final site = plan.sites.single;
      expect(site.script, contains('var rule'));
      expect(site.scriptUrl, isEmpty);
    });

    test('recognises drpy loader api (runtime script url) with ext script url',
        () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'drpy10',
              'name': '加载器写法站',
              'api': 'https://mirror.example.com/libs/drpy2.min.js',
              'ext': 'https://scripts.example.com/drpy/gaotian.js',
            },
          ],
          <Object?>[],
        ),
        baseUrl: 'https://config.example.com/tvbox/aiwex.json',
      );
      final site = plan.sites.single;
      expect(site.scriptUrl, 'https://scripts.example.com/drpy/gaotian.js');
      expect(site.script, isEmpty);
      expect(site.url, 'https://scripts.example.com');
    });

    test('marks script urls for download and uses the origin as site url', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'drpy3',
              'name': '脚本网址站',
              'api': 'csp_drpy',
              'ext': 'https://scripts.example.com/drpy/demo.js',
            },
          ],
          <Object?>[],
        ),
      );
      final site = plan.sites.single;
      expect(site.scriptUrl, 'https://scripts.example.com/drpy/demo.js');
      expect(site.script, isEmpty);
      expect(site.url, 'https://scripts.example.com');
      expect(plan.notices.single.reason, contains('自动下载'));
    });

    test('resolves relative script paths against the config base url', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {
              'key': 'drpy4',
              'name': '相对路径脚本站',
              'api': 'csp_drpy',
              'ext': 'drpy/demo.js',
            },
          ],
          <Object?>[],
        ),
        baseUrl: 'https://config.example.com/tvbox/aiwex.json',
      );
      final site = plan.sites.single;
      expect(site.scriptUrl, 'https://config.example.com/tvbox/drpy/demo.js');
      expect(site.url, 'https://config.example.com');
    });

    test('skips missing and unrecognisable ext with reasons', () {
      final plan = TvboxConfigParser.parse(
        _config(
          [
            {'key': 'drpy5', 'name': '缺脚本', 'api': 'csp_drpy'},
            {
              'key': 'drpy6',
              'name': '坏脚本',
              'api': 'csp_drpy',
              'ext': {'foo': 'bar'},
            },
            {
              'key': 'drpy7',
              'name': '无来源内联',
              'api': 'csp_drpy',
              'ext': inlineScript,
            },
          ],
          <Object?>[],
        ),
      );
      expect(plan.sites, isEmpty);
      expect(plan.notices[0].reason, contains('缺少 ext 脚本'));
      expect(plan.notices[1].reason, contains('ext 不是 drpy 脚本'));
      // 内联脚本本身可识别，但配置无来源时兜底不出站点地址。
      expect(plan.notices[2].reason, contains('没有可用的站点地址'));
    });
  });
}
