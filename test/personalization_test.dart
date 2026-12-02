import 'package:duanju_app/local_store.dart';
import 'package:duanju_app/personalization_preferences.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

void main() {
  group('PersonalizationPreferences 序列化', () {
    test('toJson/fromJson round-trip 保留全部字段与分类覆盖', () {
      const prefs = PersonalizationPreferences(
        posterTap: posterTapPlay,
        playMode: playModeClassic,
        launchResume: true,
        detailAutoPlay: true,
        backBehavior: backBehaviorExit,
        autoSkip: false,
        dataSaver: true,
        doubleTapSeek: false,
        longPressSpeed: false,
        swipeLock: false,
        perClass: {
          'shortDrama': SourcePersonalization(
            posterTap: posterTapDetail,
            playMode: playModeFeed,
            quality: 1080,
            preload: false,
            danmaku: false,
            speed: 1.5,
          ),
        },
      );
      final restored = PersonalizationPreferences.fromJson(prefs.toJson());
      expect(restored.posterTap, posterTapPlay);
      expect(restored.playMode, playModeClassic);
      expect(restored.launchResume, isTrue);
      expect(restored.detailAutoPlay, isTrue);
      expect(restored.backBehavior, backBehaviorExit);
      expect(restored.autoSkip, isFalse);
      expect(restored.dataSaver, isTrue);
      expect(restored.doubleTapSeek, isFalse);
      expect(restored.longPressSpeed, isFalse);
      expect(restored.swipeLock, isFalse);
      final source = restored.perClass['shortDrama'];
      expect(source, isNotNull);
      expect(source!.posterTap, posterTapDetail);
      expect(source.playMode, playModeFeed);
      expect(source.quality, 1080);
      expect(source.preload, isFalse);
      expect(source.danmaku, isFalse);
      expect(source.speed, 1.5);
    });

    test('空 JSON 回落全默认', () {
      final prefs = PersonalizationPreferences.fromJson(const {});
      expect(prefs.posterTap, posterTapDetail);
      expect(prefs.playMode, playModeAuto);
      expect(prefs.launchResume, isFalse);
      expect(prefs.detailAutoPlay, isFalse);
      expect(prefs.backBehavior, backBehaviorDetail);
      expect(prefs.autoSkip, isTrue);
      expect(prefs.dataSaver, isFalse);
      expect(prefs.doubleTapSeek, isTrue);
      expect(prefs.longPressSpeed, isTrue);
      expect(prefs.swipeLock, isTrue);
      expect(prefs.perClass, isEmpty);
    });
  });

  group('宽容回退', () {
    test('未知枚举回落默认，不判废整份偏好', () {
      final prefs = PersonalizationPreferences.fromJson({
        'posterTap': 'fly',
        'playMode': 'theater',
        'backBehavior': 'nowhere',
        'launchResume': 'yes-not-a-bool',
        'autoSkip': null,
      });
      expect(prefs.posterTap, posterTapDetail);
      expect(prefs.playMode, playModeAuto);
      expect(prefs.backBehavior, backBehaviorDetail);
      expect(prefs.launchResume, isFalse);
      expect(prefs.autoSkip, isTrue);
    });

    test('分类覆盖的坏枚举与越界值视为未设置', () {
      final prefs = PersonalizationPreferences.fromJson({
        'perClass': {
          'shortDrama': {
            'posterTap': 'zoom',
            'playMode': 'cinema',
            'quality': 99999,
            'speed': 1.33,
          },
        },
      });
      final source = prefs.perClass['shortDrama'];
      expect(source, isNotNull);
      expect(source!.posterTap, isNull);
      expect(source.playMode, isNull);
      expect(source.quality, isNull);
      expect(source.speed, isNull);
    });
  });

  group('分类生效值', () {
    const prefs = PersonalizationPreferences(
      posterTap: posterTapDetail,
      playMode: playModeAuto,
      perClass: {
        'shortDrama': SourcePersonalization(
          posterTap: posterTapPlay,
          playMode: playModeClassic,
          preload: false,
          danmaku: false,
        ),
      },
    );

    test('有覆盖用覆盖，没覆盖跟随全局', () {
      expect(prefs.posterTapFor('shortDrama'), posterTapPlay);
      expect(prefs.playModeFor('shortDrama'), playModeClassic);
      expect(prefs.posterTapFor('huangguo'), posterTapDetail);
      expect(prefs.playModeFor('huangguo'), playModeAuto);
    });

    test('覆盖项为可空：null 表示跟随播放偏好的全局值', () {
      expect(prefs.preloadOverrideFor('shortDrama'), isFalse);
      expect(prefs.preloadOverrideFor('huangguo'), isNull);
      expect(prefs.danmakuOverrideFor('shortDrama'), isFalse);
      expect(prefs.danmakuOverrideFor('huangguo'), isNull);
      expect(prefs.speedOverrideFor('shortDrama'), isNull);
      expect(prefs.qualityOverrideFor('shortDrama'), isNull);
    });

    test('clear 清掉单项后回落全局；全清后 isEmpty', () {
      const source = SourcePersonalization(
        posterTap: posterTapPlay,
        playMode: playModeClassic,
        quality: 720,
      );
      final clearedPoster = source.clear(posterTap: true);
      expect(clearedPoster.posterTap, isNull);
      expect(clearedPoster.playMode, playModeClassic);
      expect(clearedPoster.isEmpty, isFalse);
      final clearedAll = clearedPoster.clear(
        playMode: true,
        quality: true,
      );
      expect(clearedAll.isEmpty, isTrue);
    });
  });

  group('省流模式 effectiveQuality', () {
    test('分类覆盖优先，省流把高于 720p 的请求压到 720p', () {
      const prefs = PersonalizationPreferences(
        dataSaver: true,
        perClass: {
          'shortDrama': SourcePersonalization(quality: 1080),
        },
      );
      // 分类覆盖 1080 也被省流压到 720。
      expect(prefs.effectiveQuality('shortDrama', 720), 720);
      // 全局 1080 → 720。
      expect(prefs.effectiveQuality('huangguo', 1080), 720);
      // 0（自动）与更低值不动。
      expect(prefs.effectiveQuality('huangguo', 0), 0);
      expect(prefs.effectiveQuality('huangguo', 480), 480);
    });

    test('省流关闭时只做分类覆盖', () {
      const prefs = PersonalizationPreferences(
        perClass: {'shortDrama': SourcePersonalization(quality: 4320)},
      );
      expect(prefs.effectiveQuality('shortDrama', 720), 4320);
      expect(prefs.effectiveQuality('huangguo', 1080), 1080);
    });
  });

  group('LocalStore 接线', () {
    test('setPersonalization 落盘后 getter 读回一致，重启仍恢复', () async {
      SharedPreferences.setMockInitialValues({});
      final preferences = await SharedPreferences.getInstance();
      final store = LocalStore(preferences);
      addTearDown(store.dispose);

      // 默认值：未设置时全默认。
      expect(store.personalization.posterTap, posterTapDetail);
      expect(store.personalization.dataSaver, isFalse);

      await store.setPersonalization(
        const PersonalizationPreferences(
          posterTap: posterTapPlay,
          dataSaver: true,
          perClass: {
            'shortDrama': SourcePersonalization(playMode: playModeClassic),
          },
        ),
      );
      expect(store.personalization.posterTap, posterTapPlay);
      expect(store.personalization.dataSaver, isTrue);
      expect(
        store.personalization.playModeFor('shortDrama'),
        playModeClassic,
      );

      // 重启（新实例读同一份快照）仍恢复。
      final reloaded = LocalStore(preferences);
      addTearDown(reloaded.dispose);
      expect(reloaded.personalization.posterTap, posterTapPlay);
      expect(reloaded.personalization.dataSaver, isTrue);
      expect(
        reloaded.personalization.playModeFor('shortDrama'),
        playModeClassic,
      );
    });

    test('落盘的坏数据宽容回退，不抛异常', () async {
      // 快照在构造时同步建立：坏数据要先写进 mock，再建 store。
      SharedPreferences.setMockInitialValues({
        'personalization': '{"posterTap": 42, "perClass": "not-a-map"}',
      });
      final preferences = await SharedPreferences.getInstance();
      final store = LocalStore(preferences);
      addTearDown(store.dispose);
      expect(store.personalization.posterTap, posterTapDetail);
      expect(store.personalization.perClass, isEmpty);
    });
  });
}
