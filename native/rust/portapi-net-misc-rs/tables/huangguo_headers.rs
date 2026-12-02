//! huangguoBrowserHeaders 的固定 12 头 + Header-Order: 基线表
//! （network_browser.go:157-192 的字面量部分，纯数据无逻辑）。

use go_compat::gohttp::HeaderMap;

/// 固定请求头基线：12 个头 + HeaderOrderKey（键序即发送序）。
pub fn default_headers() -> HeaderMap {
    vec![
        (
            "sec-ch-ua".to_string(),
            Some(vec![
                "\"Chromium\";v=\"150\", \"Google Chrome\";v=\"150\", \"Not_A Brand\";v=\"24\""
                    .to_string(),
            ]),
        ),
        ("sec-ch-ua-mobile".to_string(), Some(vec!["?0".to_string()])),
        (
            "sec-ch-ua-platform".to_string(),
            Some(vec!["\"macOS\"".to_string()]),
        ),
        (
            "upgrade-insecure-requests".to_string(),
            Some(vec!["1".to_string()]),
        ),
        (
            "user-agent".to_string(),
            Some(vec!["Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36".to_string()]),
        ),
        (
            "accept".to_string(),
            Some(vec!["text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8".to_string()]),
        ),
        ("sec-fetch-site".to_string(), Some(vec!["same-origin".to_string()])),
        ("sec-fetch-mode".to_string(), Some(vec!["navigate".to_string()])),
        ("sec-fetch-user".to_string(), Some(vec!["?1".to_string()])),
        ("sec-fetch-dest".to_string(), Some(vec!["document".to_string()])),
        (
            "accept-language".to_string(),
            Some(vec!["zh-CN,zh;q=0.9".to_string()]),
        ),
        (
            "Header-Order:".to_string(),
            Some(vec![
                "sec-ch-ua".to_string(),
                "sec-ch-ua-mobile".to_string(),
                "sec-ch-ua-platform".to_string(),
                "upgrade-insecure-requests".to_string(),
                "user-agent".to_string(),
                "accept".to_string(),
                "sec-fetch-site".to_string(),
                "sec-fetch-mode".to_string(),
                "sec-fetch-user".to_string(),
                "sec-fetch-dest".to_string(),
                "referer".to_string(),
                "accept-encoding".to_string(),
                "accept-language".to_string(),
                "cookie".to_string(),
            ]),
        ),
    ]
}
