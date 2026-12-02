// 真果·鉴 详情→播放器「影院门户」转场着色器。
// 设计借鉴 Marco Movie player_enter.frag（GPL-3.0，仅参考数值与视觉设计，
// 本文件为净室自写实现）：
//   1) 背景页轻微后缩（1.0→0.91）+ 透视倾斜 + 电影感暗角渐黑；
//   2) 海报从原位矩形飞向安全区内居中的 16:9 门户矩形，圆角同步收拢；
//   3) 海报按 BoxFit.cover 裁切，杜绝 2:3 拉伸到 16:9；
//   4) 圆角矩形 SDF 抗锯齿遮罩 + 门户边缘细金属框；
//   5) 进度 0.68→1.0 整体溶解，露出底下已就绪的播放画面。
// 坐标契约：FlutterFragCoord().xy 与所有矩形 uniform 均为 CustomPainter
// 逻辑像素（lp），严禁预乘 devicePixelRatio。
// 输出契约：严格预乘 RGBA（rgb * alpha）。
#include <flutter/runtime_effect.glsl>

// 浮点槽位 0..14（共 15 个）
uniform vec2 uViewport;         // 0..1: 画布逻辑尺寸（宽, 高）
uniform float uProgress;        // 2: 归一化进度 [0,1]（进入 0→1，退出 1→0）
uniform float uRecedeTilt;      // 3: 透视倾斜量 0.10 * sin(pi * uProgress)
uniform vec4 uPosterOrigin;     // 4..7: 海报源矩形 (left, top, width, height) lp
uniform vec4 uSafePadding;      // 8..11: 安全区边距 (left, top, right, bottom) lp
uniform float uPosterRadius;    // 12: 海报初始圆角 lp
uniform float uPosterAvailable; // 13: 1.0 表示海报纹理就绪，0.0 抑制前景门户
uniform float uPosterAspect;    // 14: 海报宽高比 width / max(height, 1)

// 采样器槽位 0..1（共 2 个）
uniform sampler2D uBackdropTex; // 0: 详情页降采样截图
uniform sampler2D uPosterTex;   // 1: 海报纹理（缺省时为 1x1 透明占位）

out vec4 fragColor;

vec4 sampleBackdrop(vec2 normUv) {
    vec2 uv = clamp(normUv, vec2(0.0), vec2(1.0));
#ifdef IMPELLER_TARGET_OPENGLES
    // OpenGL ES 后端纹理原点在左下，翻转 Y 对齐 Flutter 坐标。
    uv.y = 1.0 - uv.y;
#endif
    return texture(uBackdropTex, uv);
}

vec4 samplePoster(vec2 normUv) {
    // 解码位图纹理（instantiateImageCodec / RenderImage.clone）各后端均为
    // 左上原点；OpenGL ES 下同样不做 Y 翻转。
    vec2 uv = clamp(normUv, vec2(0.0), vec2(1.0));
    return texture(uPosterTex, uv);
}

void main() {
    vec2 viewport = max(uViewport, vec2(1.0));
    vec2 fragCoord = FlutterFragCoord().xy;
    vec2 p = fragCoord / viewport;
    float progress = clamp(uProgress, 0.0, 1.0);

    // 1) 详情页轻微透视后缩 + 电影感暗角压暗至纯黑。
    float scaleBg = mix(1.0, 0.91, smoothstep(0.0, 0.85, progress));
    float perspDenom = max(0.35, 1.0 - uRecedeTilt * (p.y - 0.5));
    float perspX = (p.x - 0.5) / perspDenom + 0.5;
    vec2 bgUv = (vec2(perspX, p.y) - 0.5) / max(scaleBg, 0.001) + 0.5;

    // 边界抗锯齿：后缩露出的边缘用 1px 渐变收口，避免硬切边。
    vec2 fw = vec2(1.0) / viewport;
    vec2 edgeAa = smoothstep(-fw, fw, bgUv) * (1.0 - smoothstep(1.0 - fw, 1.0 + fw, bgUv));
    float inBounds = mix(1.0, edgeAa.x * edgeAa.y, smoothstep(0.0, 0.05, progress));

    float bgDim = 1.0 - smoothstep(0.10, 0.88, progress);
    vec2 centered = (p - 0.5) * 2.0;
    float vignette = 1.0 - smoothstep(0.35, 1.35, length(centered)) * (0.55 * progress);
    vec4 bgSample = sampleBackdrop(bgUv);
    vec3 bgRgb = bgSample.rgb * inBounds * bgDim * clamp(vignette, 0.0, 1.0);

    // 2) 目标门户：安全区内居中的 16:9 矩形。
    vec2 safeOrigin = uSafePadding.xy;
    vec2 safeSize = max(viewport - uSafePadding.xy - uSafePadding.zw, vec2(1.0));
    float safeAspect = safeSize.x / safeSize.y;
    float targetAspect = 16.0 / 9.0;
    vec2 targetSize = safeAspect > targetAspect
        ? vec2(safeSize.y * targetAspect, safeSize.y)
        : vec2(safeSize.x, safeSize.x / targetAspect);
    vec2 targetPos = safeOrigin + (safeSize - targetSize) * 0.5;
    vec4 targetRect = vec4(targetPos, targetSize);

    float rectT = smoothstep(0.0, 0.82, progress);
    vec4 curRect = mix(uPosterOrigin, targetRect, rectT);
    vec2 curSize = max(curRect.zw, vec2(1.0));
    float maxRadius = 0.5 * min(curSize.x, curSize.y);
    float r = clamp(
        mix(uPosterRadius, 0.0, smoothstep(0.15, 0.75, progress)),
        0.0,
        maxRadius
    );

    // 3) 海报按 BoxFit.cover 裁切（消除 2:3 → 16:9 拉伸变形）。
    vec2 localUv = (fragCoord - curRect.xy) / curSize;
    float rectAspect = curSize.x / curSize.y;
    float safePosterAspect = max(uPosterAspect, 0.0001);
    vec2 coverScale = rectAspect > safePosterAspect
        ? vec2(1.0, safePosterAspect / rectAspect)
        : vec2(rectAspect / safePosterAspect, 1.0);
    vec2 posterUv = clamp((localUv - 0.5) * coverScale + 0.5, vec2(0.0), vec2(1.0));
    float posterFade = 1.0 - smoothstep(0.45, 0.80, progress);
    float posterReady = step(0.5, uPosterAvailable);
    vec4 posterSample = posterReady > 0.5 ? samplePoster(posterUv) : vec4(0.0);
    vec3 posterRgb = posterSample.rgb * posterFade;

    // 4) 圆角矩形 SDF 抗锯齿遮罩 + 门户边缘细金属框。
    vec2 rectHalfSize = curSize * 0.5;
    vec2 rectCenter = curRect.xy + rectHalfSize;
    vec2 q = abs(fragCoord - rectCenter) - rectHalfSize + vec2(r);
    float sdf = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
    float mask = 1.0 - smoothstep(-0.75, 0.75, sdf);

    // 边框亮带：只在门户中段出现，首尾自动消退。
    float rimBand = (1.0 - smoothstep(0.0, 1.75, abs(sdf)))
        * sin(3.14159265 * progress)
        * (1.0 - smoothstep(0.55, 0.85, progress));
    vec3 portalRgb = clamp(posterRgb + vec3(0.16, 0.18, 0.22) * rimBand, vec3(0.0), vec3(1.0));

    // 海报纹理缺席时绝不拿不透明占位板遮挡背景截图。
    float portalPresence = step(1.0, uPosterOrigin.z)
        * step(1.0, uPosterOrigin.w)
        * posterReady;
    float effectiveMask = mask * portalPresence;

    // 预乘合成：outPremul = fgPremul + bgPremul * (1.0 - fgPremul.a)。
    vec4 bgPremul = vec4(clamp(bgRgb, vec3(0.0), vec3(1.0)), 1.0);
    vec4 fgPremul = vec4(portalRgb * effectiveMask, effectiveMask);
    vec4 composed = fgPremul + bgPremul * (1.0 - fgPremul.a);

    // 5) 终段交接（0.68→1.0）：整体溶解，露出底下已起播的视频画面。
    float handoffAlpha = 1.0 - smoothstep(0.68, 1.0, progress);
    fragColor = vec4(composed.rgb * handoffAlpha, handoffAlpha);
}
