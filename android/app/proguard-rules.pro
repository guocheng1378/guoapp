# R8 保留规则：兜底保护所有插件的类名与成员。
#
# 背景：Flutter 插件在运行时可能按硬编码 JVM 签名反射查找方法（JNI/JNIgen 绑定、
# 插件注册通道等），R8 重命名会破坏签名导致 NoSuchMethodError。上游 FFmpegKit
# 插件 2.3.2 起已自带 com.antonkarpenko.ffmpegkit.** 的 consumer-rules，这里
# 覆盖其余全部插件包名；这些类本身很小，保留不影响整体压缩收益。
# 新增插件时同步在此登记其安卓包名。

-keep class io.flutter.plugins.** { *; }
-keep class com.alexmercerind.media_kit_video.** { *; }
-keep class com.alexmercerind.media_kit.** { *; }
-keep class com.pravera.flutter_foreground_task.** { *; }
-keep class com.mr.flutter.plugin.filepicker.** { *; }
-keep class com.haberey.flutter.nsd_android.** { *; }

# 反射与注解处理依赖的属性信息
-keepattributes Signature, InnerClasses, EnclosingMethod, *Annotation*

# 混淆后缺失引用只告警不失败（第三方 SDK 内部 dontwarn 已由各自 rules 声明）
-dontwarn java.lang.invoke.StringConcatFactory
