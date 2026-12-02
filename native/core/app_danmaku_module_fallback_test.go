package core

import (

)

// TestNativeDanmakuFallsBackWhenModuleErrors 验证在线模块覆盖红果后，
// 模块 danmaku 执行失败（站点签名/窗口格式抖动）时必须回退内置 Go 直连，
// 而不是让整段弹幕失效。这是覆盖安装后「弹幕用不了」的回归守卫。
